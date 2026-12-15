// The road to 1.0, release by release, from Phyle's roadmap. Everything after 0.1
// is planned: the order is set, the dates aren't. The 0.1 items are what Phyle
// does today, each with the docs page that covers it.
//
// A release's status sets its mark on the roadmap:
// - released: a filled, ticked box (green);
// - in-progress: a half-filled box (frost). Nothing is in progress today;
//   set a release to it when work on it starts;
// - planned: an empty box (frost);
// - later: a dashed box (grey), for ideas after 1.0.
export type Status = 'released' | 'in-progress' | 'planned' | 'later';

export interface ReleaseItem {
	/** A short lead-in, shown in a stronger weight. */
	lead?: string;
	text: string;
	href?: string;
}

export interface Release {
	slug: string;
	version: string;
	name: string;
	status: Status;
	statusLabel: string;
	summary: string;
	items: ReleaseItem[];
}

export const statusLabels: Record<Status, string> = {
	released: 'Released',
	'in-progress': 'In progress',
	planned: 'Planned',
	later: 'Not scheduled',
};

export const releases: Release[] = [
	{
		slug: 'v0-1',
		version: '0.1',
		name: 'Today',
		status: 'released',
		statusLabel: 'Released',
		summary:
			'Two panes with tabs, local and remote storage side by side, a transfer queue, compare and sync, archives, previews and search.',
		items: [
			{
				lead: 'Two panes, each with its own tabs,',
				text: 'in list, grid or column view, with folders that open in place.',
				href: '/docs/panes-and-navigation/',
			},
			{
				lead: 'Remote storage beside local folders:',
				text: 'SFTP, SMB, FTP and FTPS, WebDAV, S3, Backblaze B2 and OpenStack Swift.',
				href: '/docs/remotes/',
			},
			{
				lead: 'A transfer queue:',
				text: 'copies and moves run as jobs you can pause, resume, cancel and retry.',
				href: '/docs/transfers-and-tools/',
			},
			{
				lead: 'Compare and sync',
				text: 'for two local folders, one way at a time.',
				href: '/docs/transfers-and-tools/#compare-and-sync-folders',
			},
			{
				lead: 'Archives',
				text: 'that open like folders: zip, tar, tar.gz, tar.zst and 7z.',
				href: '/docs/transfers-and-tools/#archives',
			},
			{
				lead: 'Previews',
				text: 'of images, video, audio, PDFs and about 90 kinds of text and code file.',
				href: '/docs/transfers-and-tools/#previews',
			},
			{
				lead: 'Search',
				text: 'by name and by contents, in local and remote folders.',
				href: '/docs/transfers-and-tools/#search',
			},
		],
	},
	{
		slug: 'v0-2',
		version: '0.2',
		name: 'Everyday',
		status: 'planned',
		statusLabel: 'Planned',
		summary:
			'Favourites, new files and folders, and Open With from the right-click menu, with Open With suggesting the right apps. A sidebar you can fold and arrange.',
		items: [
			{ text: 'Add or remove a favourite from the right-click menu, beside the tag colours.' },
			{ text: 'New File and New Folder inside the folder you right-clicked.' },
			{
				text: 'Open With suggests the apps meant for the file first, with their icons, and “Show other apps” for the rest.',
			},
			{
				text: 'Sidebar sections that fold, and a right-click menu on them: New group, Connect to server, Add current folder.',
			},
			{ text: 'Rename favourites and groups.' },
			{ text: 'Preview and choose macOS, GNOME or Windows style for the window buttons.' },
			{ text: 'Column widths for each pane on its own.' },
			{ text: 'The mouse’s back and forward buttons.' },
			{
				lead: 'Browse in step:',
				text: 'a toggle that makes the other pane follow you into the same folder, handy for a local folder and its copy on the NAS.',
			},
			{ text: 'Pin your own tools to the toolbar.' },
			{ text: 'Clear the Log.' },
			{
				lead: 'Smaller fixes:',
				text: 'starter favourites from your own folders, more terminals recognised, and pane shortcuts that no longer clash with the desktop’s.',
			},
		],
	},
	{
		slug: 'v0-3',
		version: '0.3',
		name: 'Your layout',
		status: 'planned',
		statusLabel: 'Planned',
		summary:
			'Shortcuts you can change, columns you choose per pane, group by, views that stay with each folder, text size, a light theme and more palettes, and your own icons.',
		items: [
			{ lead: 'Change any shortcut:', text: 'record a new key, see clashes, reset one or all.' },
			{
				lead: 'Choose the columns for each pane:',
				text: 'Kind, Extension, Created, Permissions, Owner and Tags.',
			},
			{ text: 'Group files by kind, extension, size, date or tag, in list and grid views.' },
			{ text: 'A view that stays with each folder.' },
			{ text: 'Text size, with Ctrl+Plus, Ctrl+Minus and Ctrl+0.' },
			{
				lead: 'A menu on the search box:',
				text: 'this folder or subfolders too, and match names, extensions, contents or tags.',
			},
			{ text: 'Tags in the sidebar.' },
			{
				text: 'A light theme, more palettes, and following the desktop’s light or dark mode and accent colour.',
			},
			{ text: 'Your own icons for favourites, groups, remotes and folders.' },
		],
	},
	{
		slug: 'v0-4',
		version: '0.4',
		name: 'Files over time',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'A Trash you can browse and empty, two-way sync, and saved syncs.',
		items: [
			{
				lead: 'A Trash view:',
				text: 'where each item came from and when it was deleted, with Restore, Delete forever and Empty Trash.',
			},
			{
				lead: 'Two-way sync:',
				text: 'it copies what’s missing and the newer copy each way, and never deletes. Exclude patterns, compare by date and size or by checksum, and hidden files on or off.',
			},
			{ text: 'Saved syncs, run when you choose, from their own group in the sidebar.' },
			{ text: 'Edit small text files right in the preview, local or remote.' },
		],
	},
	{
		slug: 'v0-5',
		version: '0.5',
		name: 'Tools: convert and clean up',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Convert images, audio and video, and find what’s filling your disk.',
		items: [
			{
				lead: 'Convert to… from the right-click menu:',
				text: 'images first (PNG, JPEG, WebP, AVIF), then audio and video. Each conversion runs in the queue.',
			},
			{
				lead: 'Disk cleanup:',
				text: 'what’s taking the space in a folder, as a map or bars; the largest files; duplicates; free space shown on drives.',
			},
		],
	},
	{
		slug: 'v0-6',
		version: '0.6',
		name: 'Tools: clips and signatures',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Trim clips and sign PDFs.',
		items: [
			{
				lead: 'Trim audio and video:',
				text: 'set the in and out points in the preview, and Phyle saves the clip as a new file, without re-encoding where the cuts allow.',
			},
			{
				lead: 'Sign PDFs:',
				text: 'draw, type or pick an image of your signature, place it on the page, and save a signed copy.',
			},
		],
	},
	{
		slug: 'v0-7',
		version: '0.7',
		name: 'Polish',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Motion, real thumbnails, and a NAS that stays browsable during a big copy.',
		items: [
			{
				lead: 'Animations:',
				text: 'folders sliding open and shut, then tabs, panels and menus, all following your desktop’s reduce-motion setting.',
			},
			{ text: 'Real thumbnails, shared with other apps, including video and PDF.' },
			{ text: 'Thumbnails for remote files without downloading the whole file.' },
			{
				text: 'Separate connections for browsing and for transfers, so a remote stays browsable while a big copy runs.',
			},
		],
	},
	{
		slug: 'v0-8',
		version: '0.8',
		name: 'For everyone',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Screen-reader support, clear errors and an easy way to report bugs.',
		items: [
			{ text: 'Works with screen readers, with stronger contrast and forced colours.' },
			{
				lead: 'Clear errors:',
				text: 'a window that explains a failed start, a proper log, and Copy diagnostics, Open log folder and Report a bug in About.',
			},
			{
				text: 'Saved remotes on desktops without a keyring, remembering the password for the session.',
			},
			{ text: 'Admin actions through the desktop’s own password prompt, beside sudo.' },
			{ lead: 'Settings:', text: 'reset to defaults, forget all data, and export and import.' },
			{ text: 'A short welcome on first run, with “Make Phyle the default file manager”.' },
		],
	},
	{
		slug: 'v1-0',
		version: '1.0',
		name: 'Packages',
		status: 'planned',
		statusLabel: 'Planned',
		summary: 'Packages for Debian and Ubuntu, Fedora and Arch, and an AppImage.',
		items: [
			{
				text: 'A .deb for Debian and Ubuntu, an .rpm for Fedora, phyle-bin on the AUR for Arch, and an AppImage for any distribution, beside Nix.',
			},
			{ text: 'Download packages and verify their checksums on GitHub Releases.' },
			{
				text: 'A notice when an update is out, at most once a day, which you can turn off (and which is off for Nix installs).',
			},
			{ text: 'Full docs and troubleshooting.' },
			{
				text: 'In English, and at home on systems set to other languages: their own folder names, number formats and messages.',
			},
		],
	},
	{
		slug: 'later',
		version: 'Later',
		name: 'After 1.0',
		status: 'later',
		statusLabel: 'Not scheduled',
		summary: 'After 1.0, and not scheduled. None of these has a release yet.',
		items: [
			{ text: 'Translations.' },
			{ text: 'Certificate-based PDF signatures.' },
			{ text: 'Cloud drives.' },
			{ text: 'More than one window.' },
			{ text: 'Git actions.' },
			{ text: 'Transfer speed limits.' },
			{ text: 'More batch-rename rules.' },
			{ text: 'Media columns such as dimensions and duration.' },
		],
	},
];
