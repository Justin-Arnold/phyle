---
title: Getting started
description: Install Phyle, open it, and find your way around its two panes in a few minutes.
---

Phyle is a keyboard-friendly dual-pane file manager for Linux, with saved connections to NAS shares, SFTP hosts and cloud storage. Here is the short way in.

## 1. Install it

Phyle installs with Nix today, on NixOS or any Linux with Nix and flakes:

```sh
nix profile add github:Justin-Arnold/phyle
```

The first time, Nix builds Phyle from source, which takes several minutes. [Install, in full](/docs/install/) covers updating, removing, NixOS and Home Manager.

## 2. Open it

Open Phyle from your app menu, or run it from a terminal:

```sh
phyle
```

`phyle <path>` opens a folder, or shows a file in its folder.

## 3. Find your way around

Both panes open at your home folder.

- **The sidebar** on the left shows Locations, Network, Devices, Favourites, Recent and Remote Storage.
- **The preview panel** is on the right. <kbd>F3</kbd> shows it, and <kbd>Ctrl+Q</kbd> hides it.
- <kbd>Tab</kbd> switches between the panes. <kbd>Enter</kbd> opens, and <kbd>Backspace</kbd> goes up a folder.

## 4. Copy and move

Select files and press <kbd>F5</kbd> to copy them to the other pane, or <kbd>F6</kbd> to move them. Copies and moves run as jobs in a queue, so you can keep working while they run.

## 5. Add a server

Press the **+** on the sidebar’s Remote Storage section, pick a kind (SFTP, SMB, FTP, WebDAV, S3, B2 or Swift), and fill it in. Phyle checks the connection, then keeps the server in the sidebar under a name you choose. [Remotes](/docs/remotes/) has what each kind asks for.

## 6. Find anything else

- <kbd>F1</kbd> lists every shortcut. They are all in [Keyboard shortcuts](/docs/keyboard-shortcuts/) too.
- <kbd>Ctrl+Shift+P</kbd> finds any command.
- <kbd>Ctrl+,</kbd> opens Settings.

:::note[Early software]
Phyle is at 0.1. It runs well on NixOS with Hyprland; the rest of Linux is best effort. The [roadmap](/roadmap/) shows what comes next, on the way to 1.0.
:::
