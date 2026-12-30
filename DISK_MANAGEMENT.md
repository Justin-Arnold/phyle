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

If a scan fails or you stop it, the previous results stay available. The
treemap covers the visible entries loaded in the tree. Open **Other** to
review the smaller entries together. When those entries take up most of the
map, tiles use a readable grid and show their sizes as text.

Cleanup refuses paths containing the Unicode replacement character, even
when it is part of a valid filename. A Linux filename that cannot be
represented in UTF-8 can look identical to that name. Review also escapes
repeated and trailing spaces. If a file has changed, use **Scan again** on
its cleanup row, check the updated details and select it again.

Protected libraries and copies marked to keep apply to resumed cleanup
as well as new work. Library choices last for the current session. Add
them again after restarting before you review an interrupted job.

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

## Sidebar and workspace

Click anywhere on **Disk Management** or **Custom Tools** to expand or
collapse that group without changing views. Choose a disk tool to open it
in the centre of the window. To return to Files, choose a sidebar location
such as Downloads. It opens in the last active pane. Your scan and cleanup
list stay available.

The top-left button toggles the sidebar. When the sidebar is hidden, use
**Places** to choose a location or tool. Info follows the visible workspace.
Work and Log remain available. On narrower windows Phyle temporarily hides
the right panel. Toggle it to open it over the disk tool. Returning to Files
restores the previous panel layout.

## Custom tools

Use **Tools → Custom Tools → Manage tools** or open **Settings → Tools**.
Commands are available in Files. The sidebar keeps them in order and disables
incompatible commands. Choose the input independently of how the tool runs.

| Input | Example command | Behaviour |
| --- | --- | --- |
| Selection | `wc -l %paths%` | Uses marked items or the focused item. Every item must match the kind and extension filters. Also available on compatible rows. |
| Current folder | `git status --short` | Runs in the active folder without appending an argument. Use `code %path%` to pass the folder explicitly. Also available on empty space. |
| No input | `btop` | Starts in Home or a configured local folder such as `~/Projects`. Takes no path arguments. Available from the sidebar even in archives. |

Selection tools append the paths when there are no placeholders. Use
`%path%` for the first item, `%paths%` as a separate word for all items,
`%name%` for the first name and `%parent%` for the working folder.
Phyle passes arguments directly. Quotes group words. Allow only commands
you trust to run with your permissions.

Mounted shares work like local paths. On built-in remote connections, select
individual files. Phyle downloads only those files into a private working
folder and syncs saved changes back. Keep Phyle open for uploads. Selection
and Current folder are unavailable inside archives.

### Run modes

- **Direct launch** starts a separate program. Existing tools keep this mode
  and Selection input.
- **External terminal** accepts keyboard input. Choose **Never**, **On failure**
  (the default) or **Always** to control when it waits for Enter. Use the
  Terminal setting for a supported terminal such as
  `alacritty --working-directory {dir}` or `kitty --directory {dir}`.
  Leave out any command to execute. Phyle supplies it.
- **Show output in Phyle** opens a noninteractive command in the right panel.
  Output includes errors. Close the detail to let the command continue.
  Choose **View output** in Work or, after completion, in Log. **Stop** ends
  the command and children in its process group. Quitting with commands
  running asks first. Stopping can leave partial changes. Phyle never
  replays commands on restart. Direct launches and terminals stay independent.

### Output and history

For captured commands, the Log saves the name, timing and result. Expanded
arguments and output stay out of the journal. Clear Log and automatic pruning
discard each removed entry’s output. The Log shows 120 entries. Older entries keep their
output until removal or a storage limit is reached. Closing Phyle discards all session output.

Settings → Tools → Command output defaults to 10 MB per command and 50 MB
across the session. Temporary storage is off by default. Enabling it adds
a separate allowance of 200 MB by default. Phyle unlinks each private file
before writing any output. Closing the file releases its storage, including
when the process crashes. Phyle reports storage failures and keeps the latest
text in memory. A notice identifies discarded output. Use **Earlier**,
**Later** and **Latest** to read large results in pages.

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
