# Phyle Disk

Phyle Disk is an experimental desktop application on `feature/disk-management`.
Use the regular checkout for release work. Building the branch, rebasing it onto
local `dev` and changing the installed launcher are independent operations.
There is no automatic update or rebase.

## Local installation

The first launcher was built at `2cdda2b`. It opens Disk Explorer with the
tree, treemap, Largest Files, preview and cleanup list. Later tools on this
branch need a newer build.

Phyle Disk has a separate identity, `xyz.lab118.phyle.disk`. Settings, the
jobs database, keyring entries and instance locks are separate. Regular Phyle
keeps the desktop file manager service and remains the folder handler.

**Both applications use the real filesystem and desktop Trash.** A separate
profile does not isolate file operations. Start with a disposable folder.
For a network share, mount it first and select its mount point. Select nested
mounts separately. A protected or incomplete folder can still be explored.

1. Choose a location and scan. Hidden entries are included. Space on disk and
   logical size can differ for sparse files and shared blocks.
2. Use the tree or treemap to focus a folder. Open Largest Files to rank files
   across that subtree. Space previews a selected file.
3. Press C to collect items for review. The list lasts until the app exits.
   Pick one action for the checked items. A move uses one destination.
4. If an operation is interrupted, open the Log and choose **Review remaining**.
   Check any changed paths and unavailable drives. Submitted jobs have a
   journal. Unsubmitted selections do not.

Moving to Trash can leave the space occupied on the same drive. Permanent
deletion has a separate confirmation. A failed Trash operation never switches
to permanent deletion. The shared Trash browser is a separate Files feature.

## Tools after the first build

- **Duplicate Finder** compares files, identical trees and overlapping folders.
  Mark a reference library before comparing. Review the proposed copies to
  keep. Hard links to the same file cannot serve as independent backups.
- **Junk Finder** explains the evidence and likely effect of removal.
  Uncertain findings and managed package files are review-only.
- **Nix** shows profiles, generations, project roots and closures. A closure
  size includes dependencies other roots can share. Removing a generation
  drops a rollback choice. [Garbage collection](https://nix.dev/manual/nix/2.36/command-ref/nix-store/gc.html)
  affects the shared store in a separate operation. System generations and
  project roots are read-only. Checking dead paths may clear stale registrations.
- **Applications** distinguishes a desktop open request from a window seen by
  the optional [Hyprland](https://wiki.hypr.land/ipc/) helper. Tracking starts
  off. Enabling it adds a user autostart entry and saves only app IDs and UTC
  dates. Pause stops observation. Erase clears Phyle's dates. Missing evidence
  remains unknown. Changes to supported user installations use the owning
  [Nix profile](https://nix.dev/manual/nix/2.36/command-ref/new-cli/nix3-profile-remove.html)
  or [Flatpak](https://docs.flatpak.org/en/latest/flatpak-command-reference.html).
  Review remaining data separately.
- **Similar Media** compares local colour samples, audio spectra or video
  frames. The decoder reads an open file through an [FFmpeg descriptor](https://ffmpeg.org/ffmpeg-protocols.html#fd).
  Keep both dismisses a pair. Similarity has no cleanup action. The current
  limits are 256 attempted files, 100 returned pairs, about 64 MiB of stored
  samples and a two-minute decoding timeout per file. Use a narrower folder
  if results are limited. Centre crops cover 50% or 75% on both axes.
  Excerpts must span the shorter recording and last at least ten seconds.

## Verification

Build without changing any launcher.

```sh
nix build --no-link .#phyle-disk
```

For the extra tests, enter `nix develop` and set `PHYLE_FFMPEG` to an absolute
path to FFmpeg with the fd protocol and showfreqs filter available.

```sh
export PHYLE_DISK=1
bash scripts/test-disk-media.sh
cargo test --manifest-path src-tauri/Cargo.toml --locked --lib -- \
  disk::tests::large_scan_and_cancellation --ignored --nocapture
```

A development run with 50,000 empty files returned the first 200 ranked rows
in 603 ms. The test process peaked at 83 MiB. These numbers exclude creating
the files and rendering the page.

The synthetic media run compared four inputs per type. It found all nine
expected pairs with no unrelated matches. It located the two 14-second
excerpts at five seconds. Normalizing colour before resampling fixed a missed
75% crop. One local run took 126 ms for photos, 153 ms for music and 124 ms
for videos. The largest individual process peaked at 74 MiB. Those examples
do not establish accuracy on a personal library.

Before release, repeat with a removable drive and a disposable mounted share,
including disconnects during moves. Verify app removal and retained documents
in a disposable login. Test desktop autostart on a fresh session. Administrative
NixOS changes need authenticated operations and verified boot choices before
they can be enabled.
