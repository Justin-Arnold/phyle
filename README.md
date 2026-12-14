# Phyle

Phyle is a dual-pane file manager for Linux, built for working across your own
machine, NAS shares and remote servers from one keyboard-friendly window.

It is early, personal software: it runs well on NixOS with Hyprland, and the
rest of Linux is best effort.

## What it does

- Two panes with tabs, list, grid and column views, and keyboard shortcuts
  to copy, move, rename and delete. The interface uses Vue, TypeScript and
  the dark [Gneiss](https://github.com/gneiss-theme/gneiss) palette.
- A shared Rust provider layer for local folders, archives and remote storage.
  Listings stream in batches. If a listing fails partway through, the entries
  that arrived stay visible.
- Native SFTP and SMB clients. Save connections to SFTP, SMB, FTP, WebDAV
  and S3-compatible storage in the sidebar. Add an SMB server on its own
  to browse its shares as folders.
- Network discovery in the sidebar. Phyle looks for SMB and SSH services
  on the local network over mDNS while discovery is on.
- A transfer queue in Rust. Queue copies and moves, pause and resume them,
  and keep browsing while they run.
- A sync window for two local folders. Compare them, choose what to copy
  and sync in one direction at a time.
- Previews for images, video, audio, PDFs and text.
- Browse zip, tar and 7z archives like folders.
- Search by file name or contents. Tag files and star folders in the toolbar
  to keep them in the sidebar.
- Run your own commands on selected files and open your terminal in the
  current folder.

## Where it's going

On the way to 1.0:

- **Everyday** — Add favourites from the right-click menu. Improve the menu’s
  New File and New Folder actions. Have Open With suggest the right apps.
  Fold and arrange the sidebar.
- **Your layout** — Change shortcuts, choose columns per pane and group files.
  Keep a view for each folder. Choose text size, a light theme, more palettes
  and your own icons.
- **Files over time** — Browse and empty the Trash. Sync in both directions
  and save syncs for later.
- **Tools** — Convert images, audio and video. Trim clips and sign PDFs.
  Find what’s filling your disk, large files and duplicates.
- **For everyone** — Packages for Debian and Ubuntu, Fedora and Arch, and an
  AppImage. Screen-reader support, clear errors and an easy way to report bugs.

## Running it

With Nix:

```sh
nix run github:Justin-Arnold/phyle
```

From a checkout, `nix develop` gives a shell with Node, Rust and the
WebKitGTK libraries, then:

```sh
npm ci
npm run tauri dev
```

Without Nix you need Node 22, Rust 1.95+, and the WebKitGTK 4.1 and GTK 3
development packages. From the checkout, run the same two npm commands above.

## Checks

```sh
npm run ui:check
npm run ui:test:browser
npm run build
cd src-tauri && cargo fmt --check && cargo clippy -- -D warnings && cargo test --lib
nix flake check
```

## Where it keeps things

- Settings, favorites, tags and saved connections: an SQLite database in
  `$XDG_DATA_HOME/xyz.lab118.phyle/`.
- Passwords and keys for saved connections: the desktop keyring (Secret
  Service), under `xyz.lab118.phyle.connections.v1`. Never in the database.

## License

MIT. See [LICENSE](LICENSE).
