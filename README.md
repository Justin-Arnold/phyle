# Phyle

Phyle is a dual-pane file manager for Linux, built for working across your own
machine, NAS shares and remote servers from one keyboard-friendly window.

It is early, personal software: it runs well on NixOS with Hyprland, and the
rest of Linux is best effort.

## What it does

- Two panes with tabs, list/grid/column views, and keyboard shortcuts for
  copy, move, rename and delete between them.
- Saved connections to remote storage (SFTP, SMB, FTP, WebDAV and
  S3-compatible), shown in the sidebar alongside local folders. An SMB
  server can be added alone, its shares the folders at its top.
- Quick Look–style previews for images, video, audio, PDF and text.
- Browsing into zip, tar and 7z archives as if they were folders.
- Folder compare, fast file and content search, tags and favorites.
- Custom tools: your own commands, run on the selected files.
- "Open terminal here", using your own terminal.

## Where it's going

- A provider layer in Rust, so local folders, archives and remotes all list
  and transfer the same way, and one unreadable entry never blanks a folder.
- Native SFTP and SMB clients with streaming listings, real pause and resume,
  and a transfer queue owned by the backend; rclone for cloud drives.
- A new interface in Vue and TypeScript: a design system on the
  [Gneiss](https://github.com/gneiss-theme/gneiss) palette that can follow the
  desktop theme, and a keymap you can edit.
- A sync window for comparing and syncing folders across connections.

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

Without Nix you need Node 22, Rust 1.85+, and the WebKitGTK 4.1 and GTK 3
development packages.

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

Copyright © 2026 Justin Arnold.

Phyle is free and open source under the [GNU General Public License, version 3 only](LICENSE)
(`GPL-3.0-only`). You can use, modify and share Phyle, including commercially.
If you distribute a modified version, keep the copyright and license notices,
identify your changes and their dates, and license the fork under GPLv3.
When distributing binaries, make the corresponding source available to
recipients under the terms of the GPL. Private changes can stay private.

[Phyle 0.1.0](https://github.com/Justin-Arnold/phyle/blob/v0.1.0/LICENSE) and
[0.1.1](https://github.com/Justin-Arnold/phyle/blob/v0.1.1/LICENSE) remain under
their original MIT terms. See [NOTICE](NOTICE) for the attribution and the
original MIT notice.
