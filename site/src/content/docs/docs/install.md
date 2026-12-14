---
title: Install, in full
description: Install Phyle with Nix, update it, remove it, try it without installing, and add it to NixOS or Home Manager.
---

Phyle installs with **Nix** today, on NixOS or any Linux with Nix and flakes. Packages for other distributions come with 1.0.

There is no binary cache, so Nix builds Phyle from source the first time, which takes several minutes. Later runs are instant. Everything on this page was checked on Nix 2.35 with the flake at 0.1.0.

## Install

This is the real install: Phyle stays in your profile, with its menu entry and icon.

```sh
nix profile add github:Justin-Arnold/phyle
```

On Nix from before the `add` rename, the same command is `nix profile install`. Newer Nix still accepts `install`, with a warning.

```sh
nix profile install github:Justin-Arnold/phyle
```

## Update

```sh
nix profile upgrade phyle
```

## Remove

```sh
nix profile remove phyle
```

## Try it without installing

This runs Phyle once and installs nothing. It’s a way to try it, not a way to install it.

```sh
nix run github:Justin-Arnold/phyle
```

## If flakes aren’t turned on

Add `--extra-experimental-features 'nix-command flakes'` after `nix`:

```sh
nix --extra-experimental-features 'nix-command flakes' profile add github:Justin-Arnold/phyle
```

Or turn them on for good with this line in `~/.config/nix/nix.conf`:

```ini
experimental-features = nix-command flakes
```

## On NixOS, with flakes

There is no NixOS or Home Manager module: you add the package.

In `flake.nix`, add Phyle as an input:

```nix
inputs.phyle = {
  url = "github:Justin-Arnold/phyle";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

In a NixOS module (pass `inputs` through `specialArgs`):

```nix
environment.systemPackages = [
  inputs.phyle.packages.${pkgs.stdenv.hostPlatform.system}.default
];
```

### Optional extras on NixOS

```nix
# make Phyle the default file manager
xdg.mime.defaultApplications."inode/directory" = "Phyle.desktop";

# the Network section finds servers by mDNS; the firewall drops the replies without this
networking.firewall.allowedUDPPorts = [ 5353 ];
```

## With Home Manager

The same package, in `home.packages`:

```nix
home.packages = [
  inputs.phyle.packages.${pkgs.stdenv.hostPlatform.system}.default
];
```

## Update a flake install

Update the input, then rebuild your system or home configuration as you usually do:

```sh
nix flake update phyle
```

## What you get

- the `phyle` command;
- a menu entry (`Phyle.desktop`) and the icon;
- AppStream metadata;
- the D-Bus service for “Show in folder”.

The package brings its own GStreamer plugins for video and audio previews.

## What the system should have

- **A Secret Service keyring** (GNOME Keyring, KeePassXC or similar), to save passwords for remotes. A fallback for desktops without one is planned for 0.8.
- **`udisksctl`** (UDisks2), to mount and eject drives.
- **`sudo`**, for the “try with sudo” fallback.

## Coming with 1.0: packages

Packages and GitHub Releases start at 1.0. Until then, Phyle is Nix only.

| Where | Package | Status |
|---|---|---|
| Debian and Ubuntu | a `.deb` | From 1.0 |
| Fedora | an `.rpm` | From 1.0 |
| Arch | `phyle-bin` on the AUR | From 1.0 |
| Any distribution | an AppImage | From 1.0 |
| Flathub | Not planned: its sandbox gets in the way of sudo, terminals and custom tools | No |

:::note
Building Phyle from a checkout is for working on Phyle, not a way to install it. See [Building from source](/docs/building-from-source/).
:::
