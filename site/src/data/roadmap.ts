// From ROADMAP.md. Everything after 0.1 is planned: the order is set, the dates aren't.
export type Status = 'released' | 'planned' | 'later';

export interface Release {
	version: string;
	slug: string;
	name: string;
	status: Status;
	statusLabel: string;
	summary: string;
	items: string[];
	themes: string[];
}

export const releases: Release[] = [
	{
		version: '0.1',
		slug: 'v0-1',
		name: 'Today',
		status: 'released',
		statusLabel: 'Released',
		summary:
			'Two panes with tabs, local and remote storage side by side, a transfer queue, compare and sync, archives, previews and search.',
		themes: ['Panes', 'Remotes', 'Queue', 'Compare', 'Preview', 'Search'],
		items: [
			'Two panes, each with its own tabs, in list, grid or column view',
			'SFTP, SMB, FTP and FTPS, WebDAV, S3, Backblaze B2 and OpenStack Swift, saved in the sidebar',
			'Copies and moves as jobs in a queue: pause, resume, retry, and come back after a crash',
			'Compare two local folders and sync one way, with undo',
			'Open, extract and create zip, tar, tar.gz, tar.zst and 7z archives',
			'Previews for images, video, audio, PDFs and about 90 kinds of text and code',
			'Fuzzy name search and content search, local and remote',
			'Tags, batch rename, permissions, custom tools and a command palette',
		],
	},
	{
		version: '0.2',
		slug: 'v0-2',
		name: 'Everyday',
		status: 'planned',
		statusLabel: 'Planned',
		summary:
			'Favourites, new files and folders, and Open With from the right-click menu, with Open With suggesting the right apps. A sidebar you can fold and arrange.',
		themes: ['Right-click menu', 'Sidebar', 'Browse in step'],
		items: [
			'Add or remove a favourite from the right-click menu, beside the tag colours',
			'New File and New Folder inside the folder you right-clicked',
			'Open With suggests the apps meant for the file first, with their icons, and “Show other apps” for the rest',
			'Sidebar sections that fold, and a right-click menu on them: New group, Connect to server, Add current folder',
			'Rename favourites and groups',
			'A style for the window buttons: round, GNOME or Windows',
			'Column widths for each pane on its own',
			'The mouse’s back and forward buttons',
			'Browse in step: a toggle that makes the other pane follow you into the same folder, handy for a local folder and its copy on the NAS',
			'Pin your own tools to the toolbar',
			'Clear the Log',
			'Smaller fixes: starter favourites from your own folders, more terminals recognised (Ptyxis, GNOME Console, Xfce Terminal, Tilix), and pane shortcuts that no longer clash with the desktop’s',
		],
	},
	{
		version: '0.3',
		slug: 'v0-3',
		name: 'Your layout',
		status: 'planned',
		statusLabel: 'Planned',
		summary:
			'Shortcuts you can change, columns you choose per pane, group by, views that stay with each folder, text size, a light theme and more palettes, and your own icons.',
		themes: ['Shortcuts', 'Columns', 'Light theme'],
		items: [
			'Change any shortcut: record a new key, see clashes, reset one or all',
			'Choose the columns for each pane: Kind, Extension, Created, Permissions, Owner and Tags',
			'Group files by kind, extension, size, date or tag, in list and grid views',
			'A view that stays with each folder',
			'Text size, with Ctrl+Plus, Ctrl+Minus and Ctrl+0',
			'A menu on the search box: this folder or subfolders too, and match names, extensions, contents or tags',
			'Tags in the sidebar',
			'A light theme, more palettes, and following the desktop’s light or dark mode and accent colour',
			'Your own icons for favourites, groups, remotes and folders',
		],
	},
	{
		version: '0.4',
		slug: 'v0-4',
		name: 'Files over time',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'A Trash you can browse and empty, two-way sync, and saved syncs.',
		themes: ['Trash', 'Two-way sync', 'Saved syncs'],
		items: [
			'A Trash view: where each item came from and when it was deleted, with Restore, Delete forever and Empty Trash',
			'Two-way sync: it copies what’s missing and the newer copy each way, and never deletes. Exclude patterns, compare by date and size or by checksum, and hidden files on or off',
			'Saved syncs, run when you choose, from their own group in the sidebar',
			'Edit small text files right in the preview, local or remote',
		],
	},
	{
		version: '0.5',
		slug: 'v0-5',
		name: 'Tools: convert and clean up',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Convert images, audio and video, and find what’s filling your disk.',
		themes: ['Convert', 'Disk cleanup'],
		items: [
			'Convert to… from the right-click menu: images first (PNG, JPEG, WebP, AVIF), then audio and video. Each conversion runs in the queue',
			'Disk cleanup: what’s taking the space in a folder, as a map or bars; the largest files; duplicates; free space shown on drives',
		],
	},
	{
		version: '0.6',
		slug: 'v0-6',
		name: 'Tools: clips and signatures',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Trim clips and sign PDFs.',
		themes: ['Trim', 'Sign PDFs'],
		items: [
			'Trim audio and video: set the in and out points in the preview, and Phyle saves the clip as a new file, without re-encoding where the cuts allow',
			'Sign PDFs: draw, type or pick an image of your signature, place it on the page, and save a signed copy',
		],
	},
	{
		version: '0.7',
		slug: 'v0-7',
		name: 'Polish',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Motion, real thumbnails, and a NAS that stays browsable during a big copy.',
		themes: ['Motion', 'Thumbnails', 'Connections'],
		items: [
			'Animations: folders sliding open and shut, then tabs, panels and menus, all following your desktop’s reduce-motion setting',
			'Real thumbnails, shared with other apps, including video and PDF',
			'Thumbnails for remote files without downloading the whole file',
			'Separate connections for browsing and for transfers, so a remote stays browsable while a big copy runs',
		],
	},
	{
		version: '0.8',
		slug: 'v0-8',
		name: 'For everyone',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Screen-reader support, clear errors and an easy way to report bugs.',
		themes: ['Screen readers', 'Clear errors', 'No keyring needed'],
		items: [
			'Works with screen readers, with stronger contrast and forced colours',
			'Clear errors: a window that explains a failed start, a proper log, and Copy diagnostics, Open log folder and Report a bug in About',
			'Saved remotes on desktops without a keyring, remembering the password for the session',
			'Admin actions through the desktop’s own password prompt, beside sudo',
			'Settings: reset to defaults, forget all data, and export and import',
			'A short welcome on first run, with “Make Phyle the default file manager”',
		],
	},
	{
		version: '1.0',
		slug: 'v1-0',
		name: 'Packages',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Packages for Debian and Ubuntu, Fedora and Arch, and an AppImage.',
		themes: ['.deb', '.rpm', 'AUR', 'AppImage'],
		items: [
			'A .deb for Debian and Ubuntu, an .rpm for Fedora, phyle-bin on the AUR for Arch, and an AppImage for any distribution, beside Nix',
			'Every release on GitHub Releases, with checksums and a changelog',
			'A notice when an update is out, at most once a day, which you can turn off (and which is off for Nix installs)',
			'Full docs and troubleshooting',
			'In English, and at home on systems set to other languages: their own folder names, number formats and messages',
		],
	},
	{
		version: 'Later',
		slug: 'later',
		name: 'After 1.0',
		status: 'later',
		statusLabel: 'Not scheduled',
		summary: 'After 1.0, not scheduled.',
		themes: [],
		items: [
			'Translations',
			'Certificate-based PDF signatures',
			'Cloud drives',
			'More than one window',
			'Git actions',
			'Transfer speed limits',
			'More batch-rename rules',
			'Media columns such as dimensions and duration',
		],
	},
];
