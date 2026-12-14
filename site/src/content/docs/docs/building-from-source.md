---
title: Building from source
description: For contributors. How to start a development build of Phyle from a checkout. This is not a way to install Phyle.
---

:::caution[Not an install]
A development build is for working on Phyle. To use Phyle, [install it with Nix](/docs/install/).
:::

## With Nix

In a checkout of [the source](https://github.com/Justin-Arnold/phyle), `nix develop` gives a shell with Node, Rust and the WebKitGTK libraries:

```sh
nix develop
```

Then install the dependencies and start a development build:

```sh
npm ci
npm run tauri dev
```

## Without Nix

You need:

- Node 22;
- Rust 1.95 or newer;
- the WebKitGTK 4.1 and GTK 3 development packages.

Then, in the checkout, the same two commands: `npm ci`, then `npm run tauri dev`.
