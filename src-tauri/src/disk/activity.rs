//! A separate opt-in process. Only app IDs and UTC dates survive an event.
//! A paused or missing consent file always wins over the login entry.
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::{
    fs::{DirBuilderExt, OpenOptionsExt},
    net::UnixStream,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use super::applications::location;
use crate::error::{Error, ErrorKind, Result};
use crate::launch::desktop_entry::DesktopEntry;
use serde::Serialize;

const ENTRY: &str = "xyz.lab118.phyle.disk.activity.desktop";
const FLAG: &str = "--track-app-use";
type Dates = BTreeMap<String, String>;

#[derive(Serialize, specta::Type)]
pub struct Tracking {
    pub enabled: bool,
    pub paused: bool,
    pub running: bool,
    pub supported: bool,
    pub installed: bool,
    pub records: usize,
}

struct Settings {
    dir: PathBuf,
    login: PathBuf,
    bin: PathBuf,
}

fn denied(message: &str) -> Error {
    Error::new(ErrorKind::Unsupported, message)
}

fn socket() -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let instance = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if !runtime.is_absolute()
        || instance.is_empty()
        || instance.contains('/')
        || instance.starts_with('.')
    {
        return None;
    }
    let path = runtime.join("hypr").join(instance).join(".socket2.sock");
    path.exists().then_some(path)
}

fn create(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
}

fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
    let mut f = create(&temp)?;
    f.write_all(data)?;
    fs::rename(temp, path)
}

impl Settings {
    fn get() -> Result<Self> {
        if !crate::identity::DISK {
            return Err(denied("Open Phyle Disk first."));
        }
        let home = crate::paths::home()?;
        Ok(Self {
            dir: location("XDG_STATE_HOME", &home, ".local/state")
                .join(crate::identity::APP_ID)
                .join("activity"),
            login: location("XDG_CONFIG_HOME", &home, ".config")
                .join("autostart")
                .join(ENTRY),
            bin: home.join(".local/share/phyle-disk/current/bin/phyle-disk"),
        })
    }
    fn state(&self) -> String {
        fs::read_to_string(self.dir.join("consent")).unwrap_or_default()
    }
    fn data(&self) -> PathBuf {
        self.dir.join("last-seen.json")
    }
    fn records(&self) -> Dates {
        fs::read(self.data())
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default()
    }
    fn lock(&self) -> io::Result<File> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.dir.join("session.lock"))?;
        lock.try_lock()?;
        Ok(lock)
    }
    fn running(&self) -> bool {
        File::open(self.dir.join("session.lock"))
            .is_ok_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)))
    }
    fn installed(&self) -> bool {
        self.bin.is_file()
            && self
                .bin
                .parent()
                .and_then(Path::parent)
                .is_some_and(|root| root.join("share/phyle-disk/activity-v1").is_file())
    }
    fn status(&self) -> Tracking {
        let state = self.state();
        Tracking {
            enabled: matches!(state.as_str(), "on" | "paused"),
            paused: state == "paused",
            running: self.running(),
            supported: socket().is_some(),
            installed: self.installed(),
            records: self.records().len(),
        }
    }
    fn desktop(&self) -> io::Result<String> {
        let exe = self
            .bin
            .to_str()
            .filter(|p| !p.contains(['\\', '"', '\n', '\r', '%', '$', '\x60']))
            .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(format!("[Desktop Entry]\nType=Application\nName=Phyle Disk app activity\nExec=\"{exe}\" {FLAG}\nNoDisplay=true\n"))
    }
    fn login(&self, enable: bool) -> io::Result<()> {
        let content = self.desktop()?;
        match fs::read_to_string(&self.login) {
            Ok(s) if s == content => {
                if !enable {
                    fs::remove_file(&self.login)?
                }
            }
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if enable {
                    fs::create_dir_all(self.login.parent().unwrap())?;
                    create(&self.login)?.write_all(content.as_bytes())?;
                }
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }
    fn stop(&self, action: &str) -> io::Result<()> {
        let state = if action == "pause" || (action == "erase" && !self.state().is_empty()) {
            "paused"
        } else {
            ""
        };
        write_private(&self.dir.join("consent"), state.as_bytes())?;
        for _ in 0..30 {
            if !self.running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _held = self.lock()?;
        if action == "off" {
            self.login(false)?
        }
        if action == "erase" && self.data().try_exists()? {
            fs::remove_file(self.data())?
        }
        Ok(())
    }
    fn start(&self) -> io::Result<()> {
        self.login(true)?;
        write_private(&self.dir.join("consent"), b"on")?;
        if self.running() {
            return Ok(());
        }
        let mut child = Command::new(&self.bin)
            .arg(FLAG)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        for _ in 0..30 {
            if self.running() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::other("The session helper did not connect."))
    }
}

pub fn records() -> Dates {
    Settings::get().map(|s| s.records()).unwrap_or_default()
}

pub fn control(action: &str) -> Result<Tracking> {
    static CONTROL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _serial = CONTROL.lock().unwrap();
    let settings = Settings::get()?;
    if action == "status" {
        return Ok(settings.status());
    }
    let fail = |e| Error::io("Change app activity tracking", &settings.dir, e);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&settings.dir)
        .map_err(fail)?;
    match action {
        "off" | "erase" => settings.stop(action).map_err(fail)?,
        "pause" if settings.state() == "on" => settings.stop(action).map_err(fail)?,
        "on" if settings.installed() && socket().is_some() => {
            if let Err(e) = settings.start() {
                let _ = settings.stop("off");
                return Err(fail(e));
            }
        }
        _ => {
            return Err(denied(
                "Tracking needs an installed Phyle Disk helper and a Hyprland session.",
            ))
        }
    }
    Ok(settings.status())
}

fn window_class(line: &str) -> Option<&str> {
    let (event, fields) = line.split_once(">>")?;
    match event {
        "activewindow" => fields.split_once(',').map(|(class, _)| class),
        "openwindow" => fields.split(',').nth(2),
        _ => None,
    }
}

fn identifiers(entries: Vec<DesktopEntry>) -> HashMap<String, Option<String>> {
    let mut map = HashMap::new();
    let mut counts = HashMap::new();
    for entry in &entries {
        *counts.entry(entry.id.clone()).or_insert(0) += 1;
    }
    for entry in entries {
        let id = entry.id.trim_end_matches(".desktop");
        let key = fs::read_to_string(entry.file).ok().and_then(|text| {
            text.lines()
                .find_map(|s| s.strip_prefix("StartupWMClass=").map(str::to_owned))
        });
        for name in [Some(id), key.as_deref()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
        {
            let value = (counts[&entry.id] == 1).then(|| id.to_string());
            map.entry(name.to_ascii_lowercase())
                .and_modify(|old| {
                    if old != &value {
                        *old = None
                    }
                })
                .or_insert(value);
        }
    }
    map
}

fn observe(
    settings: &Settings,
    socket: UnixStream,
    ids: HashMap<String, Option<String>>,
) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_millis(300)))?;
    let _held = settings.lock()?;
    let mut dates = settings.records();
    let mut input = BufReader::new(socket);
    let mut line = String::new();
    while settings.state() == "on" {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(e) => return Err(e),
            Ok(_) => (),
        }
        let Some(Some(id)) =
            window_class(&line).and_then(|class| ids.get(&class.to_ascii_lowercase()))
        else {
            continue;
        };
        let date = gtk::glib::DateTime::now_utc()
            .and_then(|t| t.format("%F"))
            .map_err(io::Error::other)?
            .to_string();
        if dates.get(id) != Some(&date) && settings.state() == "on" {
            dates.insert(id.clone(), date);
            write_private(&settings.data(), &serde_json::to_vec(&dates)?)?;
        }
    }
    Ok(())
}

pub fn helper() -> bool {
    if !crate::identity::DISK
        || !std::env::args_os()
            .skip(1)
            .eq([std::ffi::OsString::from(FLAG)])
    {
        return false;
    }
    if let Ok(settings) = Settings::get() {
        if settings.state() == "on" {
            if let Some(stream) = socket().and_then(|path| UnixStream::connect(path).ok()) {
                let Ok(home) = crate::paths::home() else {
                    return true;
                };
                let profile = location("XDG_STATE_HOME", &home, ".local/state")
                    .join("nix/profiles/profile/share/applications");
                let ids = identifiers(DesktopEntry::installations(&profile));
                let _ = observe(&settings, stream, ids);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    #[test]
    fn off_by_default_pause_erase_and_logout_do_not_retain_titles() {
        let d = Scratch::new("activity");
        let s = Settings {
            dir: d.to_path_buf(),
            login: d.join(ENTRY),
            bin: d.join("phyle-disk"),
        };
        assert!(!s.status().enabled);
        assert!(!s.data().exists());
        assert!(!s.login.exists());
        s.login(true).unwrap();
        write_private(&s.dir.join("consent"), b"on").unwrap();
        let (mut sender, receiver) = UnixStream::pair().unwrap();
        let ids = HashMap::from([
            ("editor".into(), Some("org.example.Editor".into())),
            ("ambiguous".into(), None),
        ]);
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| observe(&s, receiver, ids).unwrap());
            sender.write_all(b"activewindow>>Ambiguous,Do not record\nopenwindow>>abc,1,Editor,Private document\n").unwrap();
            for _ in 0..100 {
                if s.data().exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(s.running());
            assert_eq!(s.records().len(), 1);
            let text = fs::read_to_string(s.data()).unwrap();
            assert!(text.contains("org.example.Editor") && !text.contains("Private"));
            s.stop("pause").unwrap();
            worker.join().unwrap();
        });
        assert!(s.status().paused && !s.running());
        s.stop("erase").unwrap();
        assert!(s.records().is_empty());
        s.stop("off").unwrap();
        assert!(!s.login.exists());
        fs::write(&s.login, "someone else").unwrap();
        assert!(s.login(true).is_err());
        assert_eq!(fs::read_to_string(&s.login).unwrap(), "someone else");
    }
}
