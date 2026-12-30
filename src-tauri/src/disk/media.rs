//! Similarity is review-only. Decode a verified open descriptor with
//! network and playlist input disabled. Never submit a similarity to Jobs.
use super::{expired, fingerprint, Progress, Row, Scans, Tree, Volumes};
use crate::error::{Error, ErrorKind, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct MediaSearch(pub Scans);

#[derive(Serialize, specta::Type)]
pub struct MediaMatches {
    pub pairs: Vec<MediaPair>,
    pub checked: usize,
    pub skipped: Vec<String>,
    pub omitted: usize,
    pub limited: bool,
}

#[derive(Serialize, specta::Type)]
pub struct MediaPair {
    pub left: Row,
    pub right: Row,
    pub score: u32,
    pub start_left: f64,
    pub start_right: f64,
    pub reason: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Photo,
    Music,
    Video,
}
impl Kind {
    fn accepts(self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            return false;
        };
        let ext = ext.to_ascii_lowercase();
        match self {
            Self::Photo => matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp"),
            Self::Music => matches!(
                ext.as_str(),
                "mp3" | "wav" | "flac" | "m4a" | "ogg" | "opus"
            ),
            Self::Video => matches!(ext.as_str(), "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v"),
        }
    }
    fn frame(self) -> usize {
        match self {
            Self::Photo => 16 * 16 * 3,
            Self::Video => 8 * 8 * 3,
            Self::Music => 64,
        }
    }
    fn rate(self) -> usize {
        match self {
            Self::Photo => 1,
            Self::Video => 2,
            Self::Music => 4,
        }
    }
}

fn decode(exe: &Path, input: File, kind: Kind, progress: &Progress) -> Option<Vec<u8>> {
    let mut cmd = Command::new(exe);
    cmd.stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "134217728",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-filter_complex_threads",
            "1",
            "-protocol_whitelist",
            "fd",
            "-format_whitelist",
            "mov,matroska,webm,flac,wav,mp3,ogg,avi,png_pipe,jpeg_pipe,webp_pipe",
            "-i",
            "fd:",
            "-an",
            "-sn",
            "-dn",
        ]);
    match kind{
        Kind::Photo=>cmd.args(["-vf","format=rgb24,scale=16:16:flags=area","-frames:v","1","-pix_fmt","rgb24"]),
        Kind::Video=>cmd.args(["-vf","fps=2,scale=8:8:flags=area","-pix_fmt","rgb24"]),
        Kind::Music=>cmd.args(["-filter_complex","[0:a:0]aformat=channel_layouts=mono,aresample=8192,showfreqs=s=128x64:mode=bar:colors=white:ascale=log:win_size=2048:overlap=0:rate=4,scale=64:1:flags=area,format=gray"]),
    };
    let mut child = cmd
        .args(["-threads", "1", "-f", "rawvideo", "pipe:1"])
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let max = kind.frame() * kind.rate() * 7200;
    let reader = std::thread::spawn(move || {
        let mut samples = Vec::new();
        stdout.take(max as u64 + 1).read_to_end(&mut samples).ok()?;
        Some(samples)
    });
    let start = Instant::now();
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None)
                if !progress.stop.load(Ordering::Relaxed)
                    && start.elapsed() < Duration::from_secs(120) =>
            {
                std::thread::sleep(Duration::from_millis(15));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let frames = reader.join().ok()??;
    (success
        && !frames.is_empty()
        && frames.len() <= max
        && frames.len().is_multiple_of(kind.frame()))
    .then_some(frames)
}

// The score is an agreement measure on sampled values, not a probability.
// Ignore silent audio, flat colours and repeated static slates.
fn similarity(a: &[u8], b: &[u8], audio: bool) -> f64 {
    if audio {
        let n = a.len() as f64;
        let mut x = 0.;
        let mut y = 0.;
        let mut xx = 0.;
        let mut yy = 0.;
        let mut xy = 0.;
        for (&i, &j) in a.iter().zip(b) {
            let (i, j) = (i as f64, j as f64);
            x += i;
            y += j;
            xx += i * i;
            yy += j * j;
            xy += i * j;
        }
        let vx = xx - x * x / n;
        let vy = yy - y * y / n;
        if vx < 16. * n || vy < 16. * n {
            return 0.;
        }
        return ((xy - x * y / n) / (vx * vy).sqrt()).clamp(0., 1.);
    }
    let mut diff = 0;
    let mut spread = 0;
    for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
        diff += x.abs_diff(y) as usize;
        if i >= 3 {
            spread += x.abs_diff(a[i - 3]) as usize;
        }
    }
    if spread < a.len() * 3 {
        return 0.;
    }
    (1. - diff as f64 / (a.len() as f64 * 128.)).max(0.)
}

struct Match {
    score: f64,
    left: f64,
    right: f64,
    reason: String,
}

fn photo(a: &[u8], b: &[u8], partial: bool, threshold: f64) -> Option<Match> {
    let mut score = similarity(a, b, false);
    let mut reason = "Colour and layout across the full image".to_string();
    if partial && score < threshold {
        for (source, other, label) in [(a, b, "left"), (b, a, "right")] {
            for side in [12_usize, 8] {
                let offset = (16 - side) / 2;
                let mut total = 0.;
                let mut spread = 0;
                for y in 0..side {
                    for x in 0..side {
                        let src = ((offset + y) * 16 + offset + x) * 3;
                        let x0 = x * 16 / side;
                        let y0 = y * 16 / side;
                        let x1 = ((x + 1) * 16).div_ceil(side);
                        let y1 = ((y + 1) * 16).div_ceil(side);
                        // A 75% crop straddles sample boundaries. Weight the
                        // covered area instead of rounding each edge down.
                        let coverage = |start: usize, cell: usize| {
                            ((start + 1) * 16).min((cell + 1) * side)
                                - (start * 16).max(cell * side)
                        };
                        for k in 0..3 {
                            let mut sum = 0;
                            for j in y0..y1 {
                                for i in x0..x1 {
                                    sum += other[(j * 16 + i) * 3 + k] as usize
                                        * coverage(x, i)
                                        * coverage(y, j);
                                }
                            }
                            let avg = (sum + 128) / 256;
                            total += (source[src + k] as usize).abs_diff(avg) as f64;
                            if x > 0 {
                                spread += source[src + k].abs_diff(source[src + k - 3]) as usize
                            }
                        }
                    }
                }
                let value = 1. - total / (side * side * 3 * 128) as f64;
                if value > score && spread > side * side * 9 {
                    score = value;
                    reason = format!(
                        "Centre {}% of the {label} image matches the other image",
                        side * 100 / 16
                    );
                }
            }
        }
    }
    (score >= threshold).then_some(Match {
        score,
        left: 0.,
        right: 0.,
        reason,
    })
}

fn sequence(
    a: &[u8],
    b: &[u8],
    kind: Kind,
    partial: bool,
    threshold: f64,
    progress: &Progress,
) -> Option<Match> {
    let frame = kind.frame();
    let rate = kind.rate();
    let (short, long, reverse) = if a.len() <= b.len() {
        (a, b, false)
    } else {
        (b, a, true)
    };
    let frames = short.len() / frame;
    let extra = (long.len() - short.len()) / frame;
    let excerpt = extra > rate;
    if frames < rate * 5 || (excerpt && (!partial || frames < rate * 10)) {
        return None;
    }
    let audio = kind == Kind::Music;
    fn at(s: &[u8], i: usize, frame: usize) -> &[u8] {
        &s[i * frame..(i + 1) * frame]
    }
    let first = at(short, 0, frame);
    if (1..frames)
        .step_by(rate)
        .all(|i| first == at(short, i, frame))
    {
        return None;
    }
    let mut best = None;
    let mut high = threshold;
    // A match must span the shorter recording. Two full episodes with a
    // shared intro cannot qualify on the strength of that intro alone.
    for offset in 0..=extra {
        if progress.stop.load(Ordering::Relaxed) {
            return None;
        }
        let sample = |i: usize| similarity(at(short, i, frame), at(long, i + offset, frame), audio);
        let mut sum = 0.;
        for j in 0..12 {
            sum += sample(j * frames / 12);
            if sum + ((11 - j) as f64) < (threshold - 0.08) * 12. {
                break;
            }
        }
        if sum < (threshold - 0.08) * 12. {
            continue;
        }
        let n = frames.min(180);
        let mut total = 0.;
        let mut good = 0;
        for j in 0..n {
            let v = sample(j * frames / n);
            total += v;
            if v > threshold - 0.13 {
                good += 1;
            }
        }
        let score = total / n as f64;
        if score >= high && good * 10 >= n * 9 {
            high = score;
            let start = offset as f64 / rate as f64;
            let what = if audio {
                "Audio spectrum"
            } else {
                "Video frames"
            };
            let scope = if excerpt {
                "excerpt"
            } else {
                "whole recording"
            };
            best = Some(Match {
                score,
                left: if reverse { start } else { 0. },
                right: if reverse { 0. } else { start },
                reason: format!("{what} · {scope} · {} s compared", frames / rate),
            });
            if score > 0.9999 {
                break;
            }
        }
    }
    best
}

impl Tree {
    pub fn media(
        &self,
        folder: u32,
        mode: &str,
        partial: bool,
        loose: bool,
        progress: &Progress,
    ) -> Result<MediaMatches> {
        let kind = match mode {
            "Photos" => Kind::Photo,
            "Music" => Kind::Music,
            "Videos" => Kind::Video,
            _ => return Err(expired()),
        };
        let exe = Path::new(option_env!("PHYLE_FFMPEG").unwrap_or("/usr/bin/ffmpeg"));
        if !exe.is_file() {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "This build has no local media decoder.",
            ));
        }
        let root = self
            .0
            .get(folder as usize)
            .filter(|n| n.folder)
            .ok_or_else(expired)?;
        let table = Volumes::read()?;
        let mut result = MediaMatches {
            pairs: vec![],
            checked: 0,
            skipped: vec![],
            omitted: 0,
            limited: false,
        };
        let mut fingerprints: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut bytes = 0;
        let mut seen = HashSet::new();
        let threshold = match (kind, loose) {
            (Kind::Music, true) => 0.85,
            (Kind::Music, false) => 0.93,
            (_, true) => 0.88,
            (_, false) => 0.95,
        };
        for i in folder as usize + 1..root.end {
            let n = &self.0[i];
            if progress.stop.load(Ordering::Relaxed) {
                return Err(expired());
            }
            if n.folder || n.link || n.skipped > 0 || !kind.accepts(&n.path) {
                continue;
            }
            if result.checked + result.skipped.len() >= 256 || bytes >= 64 * 1024 * 1024 {
                result.omitted += 1;
                continue;
            }
            progress.count.fetch_add(1, Ordering::Relaxed);
            let read = || {
                let f = OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(&n.path)
                    .ok()?;
                let md = f.metadata().ok()?;
                if !md.is_file() {
                    return None;
                }
                let mut hash = Sha256::new();
                hash.update(table.volume(&n.path).ok()?.as_bytes());
                hash.update(fingerprint(&md));
                if Sha256::digest(hash.finalize()).as_slice() != n.stamp {
                    return None;
                }
                Some((f, md))
            };
            let Some((file, md)) = read() else {
                result.skipped.push(n.path.display().to_string());
                continue;
            };
            if !seen.insert((md.dev(), md.ino())) {
                continue;
            }
            let Some(raw) = decode(exe, file, kind, progress).filter(|_| read().is_some()) else {
                result.skipped.push(n.path.display().to_string());
                continue;
            };
            for (other, data) in &fingerprints {
                if progress.stop.load(Ordering::Relaxed) {
                    return Err(expired());
                }
                if result.pairs.len() >= 100 {
                    result.limited = true;
                    break;
                }
                let hit = match kind {
                    Kind::Photo => photo(data, &raw, partial, threshold),
                    _ => sequence(data, &raw, kind, partial, threshold, progress),
                };
                if let Some(hit) = hit {
                    result.pairs.push(MediaPair {
                        left: self.row(*other),
                        right: self.row(i),
                        score: (hit.score * 100.).round() as u32,
                        start_left: hit.left,
                        start_right: hit.right,
                        reason: hit.reason,
                    })
                }
            }
            result.checked += 1;
            bytes += raw.len();
            fingerprints.push((i, raw));
        }
        if progress.stop.load(Ordering::Relaxed) {
            return Err(expired());
        }
        result
            .pairs
            .sort_by_key(|pair| std::cmp::Reverse(pair.score));
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a generated set of disposable audio, image and video files"]
    fn fixture_comparisons() {
        let dir = std::env::var("PHYLE_MEDIA_FIXTURES").unwrap();
        let p = Progress::default();
        let tree = super::super::scan(Path::new(&dir), &p).unwrap();
        for mode in ["Photos", "Music", "Videos"] {
            let start = Instant::now();
            let report = tree.media(0, mode, true, false, &p).unwrap();
            println!(
                "{mode} in {:?}, {} checked, {} skipped",
                start.elapsed(),
                report.checked,
                report.skipped.len()
            );
            for pair in &report.pairs {
                println!(
                    "{} + {} · {} · {} · {}, {}",
                    pair.left.name,
                    pair.right.name,
                    pair.score,
                    pair.reason,
                    pair.start_left,
                    pair.start_right
                );
            }
            assert!(report.skipped.is_empty());
            assert_eq!(report.pairs.len(), 3);
            if mode != "Photos" {
                assert_eq!(
                    report
                        .pairs
                        .iter()
                        .filter(|m| m.start_left == 5. || m.start_right == 5.)
                        .count(),
                    2
                );
            }
            assert!(report
                .pairs
                .iter()
                .all(|m| !m.left.name.starts_with("other") && !m.right.name.starts_with("other")));
        }
    }
    #[test]
    fn matching_a_whole_excerpt_does_not_merge_episodes_with_the_same_opening() {
        for kind in [Kind::Video, Kind::Music] {
            let mut a = vec![];
            for i in 0..30 * kind.rate() {
                for j in 0..kind.frame() {
                    a.push(((i * 3 + j * 19 + j * i) % 255) as u8);
                }
            }
            let mut b = a.clone();
            let f = kind.frame() * kind.rate();
            b[12 * f..].fill(38);
            let p = Progress::default();
            assert!(sequence(&a, &b, kind, true, 0.9, &p).is_none());
            assert!(sequence(&a, &a[5 * f..17 * f], kind, false, 0.9, &p).is_none());
            let hit = sequence(&a, &a[5 * f..17 * f], kind, true, 0.9, &p).unwrap();
            assert_eq!(hit.left, 5.);
            assert_eq!(hit.right, 0.);
        }
    }

    #[test]
    fn rejects_flat_and_unrelated_photos_but_recognizes_center_crop() {
        let mut a = [0u8; 768];
        for (i, x) in a.iter_mut().enumerate() {
            *x = ((i * 17) % 251) as u8;
        }
        let mut b = [0u8; 768];
        for y in 0..16 {
            for x in 0..16 {
                let j = (y * 16 + x) * 3;
                let i = ((y / 2 + 4) * 16 + x / 2 + 4) * 3;
                b[j..j + 3].copy_from_slice(&a[i..i + 3]);
            }
        }
        assert!(photo(&a, &b, false, 0.95).is_none());
        assert!(photo(&a, &b, true, 0.95).is_some());
        assert!(photo(&a, &[0; 768], true, 0.95).is_none());
        assert!(photo(&[17; 768], &[17; 768], true, 0.85).is_none());
    }
}
