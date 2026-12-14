---
title: Panes and navigation
description: Panes and tabs, the three views, folders that open in place, the path bar, history, sorting, filtering, favourites and workspaces.
---

Phyle shows two panes side by side. Each pane is a place: a local folder, a remote server or a drive. <kbd>Tab</kbd> switches between them, and <kbd>Ctrl+U</kbd> swaps them.

## Panes and tabs

- Each pane has its own tabs, up to 64. <kbd>Ctrl+T</kbd> opens a new tab and <kbd>Ctrl+W</kbd> closes one.
- Tabs can be dragged between panes.
- Each tab keeps its own back and forward history (<kbd>Alt+←</kbd> and <kbd>Alt+→</kbd>) and its own sort.
- The session comes back when you reopen Phyle: tabs, views and the window size. You can turn this off in Settings › Startup.

## Three views

Each tab shows its folder in one of three views:

- **List**, with columns for name, size and date modified (<kbd>Ctrl+F2</kbd>);
- **Grid**, with image thumbnails (<kbd>Ctrl+F1</kbd>);
- **Columns**.

### Folders that open in place

In list view, folders open in place with their chevron or the arrow keys (<kbd>→</kbd> to expand, <kbd>←</kbd> to collapse), so you can see inside several folders at once.

## The path bar

A breadcrumb path bar shows where you are. <kbd>Ctrl+L</kbd> lets you type a path instead:

- an absolute path, such as `/etc`;
- `~` for your home folder;
- a path relative to the folder shown;
- a `file://` URL.

<kbd>Backspace</kbd> goes up a folder, and <kbd>Ctrl+\\</kbd> goes to the root folder.

## Sorting

Sort by name, extension, date modified or size, or leave it unsorted, and reverse it. Sorting is natural (2 comes before 10) and folders come first. Each tab keeps its own sort.

## Filtering and finding

- **The filter box** (“Search this folder”, <kbd>Ctrl+F</kbd>) narrows the list as you type.
- **Type a name** to jump to it.
- **Hidden files** go on or off with <kbd>Ctrl+.</kbd>.
- For more than the folder you’re in, <kbd>Ctrl+P</kbd> searches names and <kbd>Ctrl+Shift+F</kbd> searches contents.

## The sidebar

<kbd>Ctrl+B</kbd> shows or hides it.

- **Locations:** the whole file system.
- **Network:** SMB and SSH servers found on the local network by mDNS. Click one to connect over SMB or SFTP. It’s on unless turned off in Settings › Features.
- **Devices:** removable and mounted drives. Mount, unlock encrypted (LUKS) drives and eject, through `udisksctl`.
- **Favourites:** in named groups.
- **Recent:** the last folders you opened.
- **Remote Storage:** your saved connections, each with its status. See [Remotes](/docs/remotes/).
- **Workspaces**, if you turn them on.

### Favourites and groups

Favourites live in named groups that you make and reorder. New installs start with Home, Desktop, Documents and Downloads.

- The star on the toolbar adds or removes the open folder.
- Folders can be dropped onto a group.

### Workspaces

Workspaces are optional: turn them on in Settings › Features. A workspace saves both panes’ tabs under a name, so you can switch back to them later.

## Swapping panes

<kbd>Ctrl+U</kbd> swaps the two panes. <kbd>Alt+F1</kbd> and <kbd>Alt+F2</kbd> go to the left and right pane, and <kbd>Ctrl+←</kbd> or <kbd>Ctrl+→</kbd> opens the focused folder in the left or right pane.

:::note[Coming in 0.2 and 0.3]
Folding sidebar sections, renaming favourites, and Browse in step, where the other pane follows you into the same folder, are planned for 0.2. Columns you choose per pane, group by, and views that stay with each folder are planned for 0.3. See the [roadmap](/roadmap/).
:::
