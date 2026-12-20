#!/usr/bin/env bash
# Run from the repository root in the development shell with PHYLE_FFMPEG
# pointing to the FFmpeg executable. Only generated media enters this test.
set -euo pipefail

ff=${PHYLE_FFMPEG:?Set PHYLE_FFMPEG to an absolute ffmpeg path}
export PHYLE_DISK=1
fixtures=$(mktemp -d)
export PHYLE_MEDIA_FIXTURES="$fixtures"
trap 'rm -rf -- "$fixtures"' EXIT
(
  cd "$fixtures"
  sample() { "$ff" -loglevel error "$@"; }
  sample -f lavfi -i 'testsrc2=s=240x180:rate=8:duration=25' -c:v mpeg4 long.mp4
  sample -i long.mp4 -ss 5 -t 14 -c:v mpeg4 short.mp4
  sample -i long.mp4 -vf scale=124:92 -q:v 5 -c:v mpeg4 resized.mp4
  sample -f lavfi -i 'testsrc=s=240x180:rate=8:duration=20' -c:v mpeg4 other.mp4
  sample -i long.mp4 -frames:v 1 photo.jpg
  sample -i photo.jpg -vf crop=180:136 -frames:v 1 crop.png
  sample -i other.mp4 -frames:v 1 other.jpg
  sample -i photo.jpg -vf scale=114:90 -q:v 8 -frames:v 1 resized.jpg
  sample -f lavfi -i 'aevalsrc=sin(440*2*PI*t+20*sin(t*3)*t)+sin(210*PI*t*(2+cos(1.1*t))):s=24000:d=25' original.wav
  sample -i original.wav -ss 5 -t 14 -c:a flac short.flac
  sample -i original.wav -c:a aac original.m4a
  sample -f lavfi -i 'aevalsrc=sin(1300*2*PI*t+65*sin(t*3)*t)+sin(410*PI*t*(2+cos(3.1*t))):s=24000:d=25' other.wav
)
cargo test --manifest-path src-tauri/Cargo.toml --locked --lib -- disk::media::tests::fixture_comparisons --ignored --nocapture
