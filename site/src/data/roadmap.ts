import type { Notes, Release } from '../../../changelog/model';

export type Status = 'released' | 'in-progress' | 'planned' | 'later';

interface ReleaseItem {
	/** A draft change can replace this plan by referring to its id. */
	id?: string;
	/** A short lead-in, shown in a stronger weight. */
	lead?: string;
	text: string;
	href?: string;
}

interface Milestone {
	slug: string;
	version: string;
	name: string;
	summary: string;
	items: ReleaseItem[];
}

export const statusLabels: Record<Status, string> = {
	released: 'Released',
	'in-progress': 'In progress',
	planned: 'Planned',
	later: 'Not scheduled',
};

interface ItemGroup {
	label: string;
	mark: 'ready' | 'planned' | 'released' | 'later';
	items: ReleaseItem[];
}

// The roadmap tracks minor versions. A patch never reopens a released milestone.
export function buildRoadmap(published: Release[], drafts: Notes[]) {
	return milestones.map(({ items, ...milestone }) => {
		const version = milestone.version + '.0';
		const release = published.find(r => r.version === version);
		const draft = drafts.find(d => d.version === version);
		const status: Status = milestone.slug === 'later' ? 'later'
			: release ? 'released' : draft ? 'in-progress' : 'planned';
		const groups: ItemGroup[] = [];
		const changes = (release ?? draft)?.groups.flatMap(g => g.items) ?? [];
		const completed = changes.map(({ title, docs }) => ({
			text: title,
			href: release ? docs : docs?.replace(/^\/docs\//, '/docs/preview/'),
		}));

		if (status === 'later') {
			groups.push({ label: 'Ideas, not scheduled', mark: 'later', items });
		} else if (release) {
			// Keep the original tour for 0.1. Later milestones show only what shipped.
			groups.push({ label: 'What it brings', mark: 'released', items: milestone.version === '0.1' ? items : completed });
		} else {
			const done = new Set<string>();
			for (const { roadmap } of changes) {
				if (!roadmap) continue;
				if (!items.some(item => item.id === roadmap) || done.has(roadmap)) {
					throw new Error(`Unknown or duplicate roadmap item in ${version}: ${roadmap}`);
				}
				done.add(roadmap);
			}
			if (draft) groups.push({ label: 'Ready in Preview', mark: 'ready', items: completed });
			const remaining = items.filter(item => !item.id || !done.has(item.id));
			if (remaining.length) {
				groups.push({ label: draft ? 'Still planned' : 'What’s planned', mark: 'planned', items: remaining });
			}
		}
		return { ...milestone, status, groups, previewVersion: draft?.version };
	});
}

const milestones: Milestone[] = [
	{
		slug: 'v0-1',
		version: '0.1',
		name: 'First release',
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
		summary:
			'More room for folder names, a choice of window buttons and quicker ways to organise your files.',
		items: [
			{ id: 'right-click-favourites', text: 'Add or remove a favourite from the right-click menu, beside the tag colours.' },
			{ id: 'new-file-folder', text: 'New File and New Folder inside the folder you right-clicked.' },
			{
				id: 'open-with',
				text: 'Open With suggests the apps meant for the file first, with their icons, and “Show other apps” for the rest.',
			},
			{
				id: 'sidebar-sections',
				text: 'Collapse sections per workspace, rename groups and manage shortcuts from sidebar menus.',
			},
			{ id: 'rename-favourites', text: 'Rename individual favourites.' },
			{ id: 'window-buttons', text: 'Preview and choose macOS, GNOME or Windows style for the window buttons.' },
			{ id: 'column-widths', text: 'Column widths for each pane on its own.' },
			{ id: 'mouse-navigation', text: 'The mouse’s back and forward buttons.' },
			{
				id: 'browse-in-step',
				lead: 'Browse in step:',
				text: 'a toggle that makes the other pane follow you into the same folder, handy for a local folder and its copy on the NAS.',
			},
			{ id: 'pin-tools', text: 'Pin your own tools to the toolbar.' },
			{ id: 'clear-log', text: 'Clear the Log.' },
			{
				id: 'smaller-fixes',
				lead: 'Smaller fixes:',
				text: 'starter favourites from your own folders, more terminals recognised, and pane shortcuts that no longer clash with the desktop’s.',
			},
		],
	},
	{
		slug: 'v0-3',
		version: '0.3',
		name: 'Your layout',
		summary:
			'Shortcuts you can change, columns you choose per pane, group by, views that stay with each folder, text size, a light theme and more palettes, and your own icons.',
		items: [
			{ id: 'shortcuts', lead: 'Change any shortcut:', text: 'record a new key, see clashes, reset one or all.' },
			{
				id: 'pane-columns',
				lead: 'Choose the columns for each pane:',
				text: 'Kind, Extension, Created, Permissions, Owner and Tags.',
			},
			{ id: 'group-by', text: 'Group files by kind, extension, size, date or tag, in list and grid views.' },
			{ id: 'folder-views', text: 'A view that stays with each folder.' },
			{ id: 'text-size', text: 'Text size, with Ctrl+Plus, Ctrl+Minus and Ctrl+0.' },
			{
				id: 'search-options',
				lead: 'A menu on the search box:',
				text: 'this folder or subfolders too, and match names, extensions, contents or tags.',
			},
			{ id: 'sidebar-tags', text: 'Tags in the sidebar.' },
			{
				id: 'themes',
				text: 'A light theme, more palettes, and following the desktop’s light or dark mode and accent colour.',
			},
			{ id: 'custom-icons', text: 'Your own icons for favourites, groups, remotes and folders.' },
		],
	},
	{
		slug: 'v0-4',
		version: '0.4',
		name: 'Files over time',
		summary: 'A Trash you can browse and empty, two-way sync, and saved syncs.',
		items: [
			{
				id: 'trash',
				lead: 'Trash below File System in the sidebar.',
				text: 'See where each item came from and when it was deleted, with Restore, Delete forever and Empty Trash.',
			},
			{
				id: 'two-way-sync',
				lead: 'Two-way sync:',
				text: 'it copies what’s missing and the newer copy each way, and never deletes. Exclude patterns, compare by date and size or by checksum, and hidden files on or off.',
			},
			{ id: 'saved-syncs', text: 'Saved syncs, run when you choose, from their own group in the sidebar.' },
			{ id: 'preview-editor', text: 'Edit small text files right in the preview, local or remote.' },
		],
	},
	{
		slug: 'v0-5',
		version: '0.5',
		name: 'File tools and terminal',
		summary: 'Convert media, find what’s filling your disk and run commands without leaving Phyle.',
		items: [
			{
				id: 'conversion',
				lead: 'Convert to… from the right-click menu:',
				text: 'images first (PNG, JPEG, WebP, AVIF), then audio and video. Each conversion runs in the queue.',
			},
			{
				id: 'disk-cleanup',
				lead: 'Disk cleanup:',
				text: 'what’s taking the space in a folder, as a map or bars; the largest files; duplicates; free space shown on drives.',
			},
			{
				id: 'built-in-terminal',
				lead: 'Open a built-in terminal',
				text: 'in the current local folder and use your usual shell. You can still open your external terminal.',
			},
			{
				id: 'custom-tool-terminal',
				text: 'Choose which Custom Tools run in the built-in terminal. Follow their output live, answer prompts or stop a command.',
			},
		],
	},
	{
		slug: 'v0-6',
		version: '0.6',
		name: 'Tools: clips and signatures',
		summary: 'Trim clips and sign PDFs.',
		items: [
			{
				id: 'trim-media',
				lead: 'Trim audio and video:',
				text: 'set the in and out points in the preview, and Phyle saves the clip as a new file, without re-encoding where the cuts allow.',
			},
			{
				id: 'sign-pdfs',
				lead: 'Sign PDFs:',
				text: 'draw, type or pick an image of your signature, place it on the page, and save a signed copy.',
			},
		],
	},
	{
		slug: 'v0-7',
		version: '0.7',
		name: 'Polish',
		summary: 'Motion, real thumbnails, and a NAS that stays browsable during a big copy.',
		items: [
			{
				id: 'animations',
				lead: 'Animations:',
				text: 'folders sliding open and shut, then tabs, panels and menus, all following your desktop’s reduce-motion setting.',
			},
			{ id: 'thumbnails', text: 'Real thumbnails, shared with other apps, including video and PDF.' },
			{ id: 'remote-thumbnails', text: 'Thumbnails for remote files without downloading the whole file.' },
			{
				id: 'transfer-connections',
				text: 'Separate connections for browsing and for transfers, so a remote stays browsable while a big copy runs.',
			},
		],
	},
	{
		slug: 'v0-8',
		version: '0.8',
		name: 'Performance',
		summary: 'Find files sooner and keep browsing while Phyle copies files, scans a disk or loads thumbnails.',
		items: [
			{
				id: 'benchmarks',
				lead: 'A repeatable benchmark suite',
				text: 'will measure speed, memory use and responsiveness. Compare results with earlier releases and other tools.',
			},
			{
				id: 'scheduling',
				text: 'Give browsing priority over background jobs and limit how much work runs at once on each hard drive, SSD or network share.',
			},
			{
				id: 'search-index',
				text: 'Search folders in parallel and update the filename index as files change. Choose how much disk space the index can use.',
			},
			{
				id: 'parallel-file-operations',
				text: 'Process files in parallel where it helps with copying, checksums, folder comparisons, sync and archives.',
			},
			{
				id: 'parallel-disk-scans',
				text: 'Speed up disk scans and checks for duplicates and similar photos, music and videos.',
			},
			{
				id: 'large-folders',
				text: 'Limit how much memory thumbnails use and keep scrolling and selection responsive in large folders.',
			},
		],
	},
	{
		slug: 'v0-9',
		version: '0.9',
		name: 'For everyone',
		summary: 'Screen-reader support, clear errors and an easy way to report bugs.',
		items: [
			{ id: 'accessibility', text: 'Works with screen readers, with stronger contrast and forced colours.' },
			{
				id: 'diagnostics',
				lead: 'Clear errors:',
				text: 'a window that explains a failed start, a proper log, and Copy diagnostics, Open log folder and Report a bug in About.',
			},
			{
				id: 'keyring-fallback',
				text: 'Saved remotes on desktops without a keyring, remembering the password for the session.',
			},
			{ id: 'admin-prompt', text: 'Admin actions through the desktop’s own password prompt, beside sudo.' },
			{ id: 'settings-backup', lead: 'Settings:', text: 'reset to defaults, forget all data, and export and import.' },
			{ id: 'welcome', text: 'A short welcome on first run, with “Make Phyle the default file manager”.' },
		],
	},
	{
		slug: 'v0-10',
		version: '0.10',
		name: 'Stability',
		summary: 'Test how Phyle holds up over long sessions and how it recovers when a job goes wrong.',
		items: [
			{
				id: 'endurance',
				text: 'Run large batches for hours and check for memory leaks, open files and connections left behind.',
			},
			{
				id: 'job-conflicts',
				text: 'Check what happens when several jobs try to copy, move or change the same files at once.',
			},
			{
				id: 'interruption-recovery',
				text: 'Test recovery after a restart, a full disk, an unplugged drive or a lost network connection.',
			},
			{
				id: 'data-integrity',
				text: 'Verify file contents after transfers and retries, and check that Phyle flags incomplete work.',
			},
			{
				id: 'performance-regressions',
				text: 'Run the 0.8 benchmarks again and fix slowdowns before 1.0.',
			},
		],
	},
	{
		slug: 'v1-0',
		version: '1.0',
		name: 'Packages',
		summary: 'Packages for Debian and Ubuntu, Fedora and Arch, and an AppImage.',
		items: [
			{
				id: 'packages',
				text: 'A .deb for Debian and Ubuntu, an .rpm for Fedora, phyle-bin on the AUR for Arch, and an AppImage for any distribution, beside Nix.',
			},
			{ id: 'checksums', text: 'Download packages and verify their checksums on GitHub Releases.' },
			{
				id: 'update-notice',
				text: 'A notice when an update is out, at most once a day, which you can turn off (and which is off for Nix installs).',
			},
			{ id: 'documentation', text: 'Full docs and troubleshooting.' },
			{
				id: 'locale',
				text: 'In English, and at home on systems set to other languages: their own folder names, number formats and messages.',
			},
		],
	},
	{
		slug: 'later',
		version: 'Later',
		name: 'After 1.0',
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
