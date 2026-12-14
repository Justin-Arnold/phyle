---
title: Remotes
description: Connect Phyle to SFTP, SMB, FTP and FTPS, WebDAV, S3, Backblaze B2 and OpenStack Swift, and work with remote folders like local ones.
---

A remote is a saved connection to storage somewhere else: a NAS, a server you rent, a bucket. Phyle keeps each one in the sidebar under Remote Storage, and opens it in a pane like any folder.

## Add a remote

1. Press the **+** on the sidebar’s Remote Storage section. This opens **Connect to Server**.
2. Pick the tab for the kind of storage, and fill it in.
3. Give the connection a name for the sidebar.

Phyle checks the connection, then keeps the server in the sidebar under that name.

### The Server Address tab

If you have an address, the Server Address tab takes it directly, such as:

- `smb://nas/share`
- `sftp://`
- `ftp://` and `ftps://`
- `davs://` and `https://`
- `s3://`
- `b2://`

## What each kind asks for

### SFTP

- **Server.** A host alias from your SSH config works.
- **Port:** 22.
- **User name.** Leave it empty to use your SSH settings.
- **How to sign in:** your SSH settings, a password, a key file, or an SSH agent key. With your SSH settings, host aliases from `~/.ssh/config`, jump hosts and proxy commands work.
- **Starting folder.** Leave it empty for the whole server.

### SMB

For Windows and NAS shares.

- **Server**
- **Share.** Leave it empty to see all the server’s shares as folders.
- **Folder**
- **User name.** Leave it empty for guest.
- **Password**
- **Domain**
- **Port:** 445.

### FTP and FTPS

- **Server**
- **Encrypt the connection** (FTPS), on by default.
- **User name.** Leave it empty for anonymous.
- **Password**
- **Folder**
- **Port:** 21.

### WebDAV

For Nextcloud and other web folders.

- **Web address**
- **User name**
- **Password**

### S3 and S3-compatible storage

- **Bucket**
- **Region**
- **Endpoint**, for S3-compatible services such as MinIO or R2.
- **Access key ID and secret.** Leave both empty to use the machine’s AWS settings.
- **Folder**

### Backblaze B2

- **Bucket** and **bucket ID**
- **Application key ID** and **key**
- **Folder**

### OpenStack Swift

- **Storage URL**
- **Container**
- **Auth token**
- **Folder**

## Where passwords go

Passwords and keys go to the desktop keyring (Secret Service), under `xyz.lab118.phyle.connections.v1`, never into Phyle’s database. Saving a password needs a Secret Service keyring, such as GNOME Keyring or KeePassXC.

:::note[Planned for 0.8]
Saved remotes on desktops without a keyring, remembering the password for the session.
:::

## SFTP host keys

SFTP checks the server’s key against `~/.ssh/known_hosts`.

- A **new server** shows its key’s fingerprint and asks before trusting it. The key is then added to `known_hosts`, where `ssh` trusts it too.
- A **changed key** is refused.

## Status in the sidebar

Each saved connection shows its status in the sidebar, checked in the background: connected, idle, or a problem.

## Working with remote folders

Remote folders browse, copy, move, rename, delete and preview like local ones.

- **Copy between remotes.** Copy straight from one remote to another, such as an S3 bucket to the NAS.
- **Big folders.** Listings arrive in batches, so a big remote folder shows its first files right away. If a listing fails partway, what arrived stays on screen.
- **Search.** Search works on remote folders too, by name and by contents.
- **Permissions** can be changed on SFTP, as on local files.
- **Archives.** Extract here works on remote archives too.
- **Custom tools** work on remote files: Phyle downloads them first and sends changes back.

## Deleting is permanent

:::caution
Remote items have no Trash: deleting one is permanent. Phyle always asks first.
:::

## Network discovery

The sidebar’s **Network** section lists SMB and SSH servers found on the local network by mDNS. Click one to connect over SMB or SFTP. It’s on unless you turn it off in Settings › Features.

On NixOS, the firewall drops the mDNS replies unless you open UDP port 5353. See [Install, in full](/docs/install/#optional-extras-on-nixos).
