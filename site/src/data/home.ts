import type { ShotKey } from './shots';


export const places = [
	'Laptop',
	'Home NAS · SMB',
	'Rented server · SFTP',
	'S3 bucket',
	'USB drive',
	'WebDAV',
	'Backblaze B2',
	'FTP and FTPS',
	'S3-compatible storage',
	'OpenStack Swift',
];

export interface TourStep {
	id: string;
	keys: string[][];
	kicker: string;
	title: string;
	body: string;
	points: string[];
	shot: ShotKey;
}

export const tour: TourStep[] = [
	{
		id: 'panes',
		keys: [['Tab']],
		kicker: 'Switch panes',
		title: 'Two panes, each with its own tabs.',
		body: 'Every pane keeps its own tabs, history and sort. Drag a tab across to the other side. Pick list, grid or columns for each tab.',
		points: [
			'In list view, folders open in place, so you can see inside several at once',
			'Up to 64 tabs per pane, and the session comes back when you reopen Phyle',
			'Ctrl+L takes a typed path: absolute, ~, relative or file://',
		],
		shot: 'panes',
	},
	{
		id: 'remotes',
		keys: [],
		kicker: 'Remote storage',
		title: 'The NAS and the bucket sit right beside your laptop.',
		body: 'Saved connections live in the sidebar under names you choose, each showing whether it’s connected, idle or has a problem. A remote folder browses, copies, renames and previews like a local one.',
		points: [
			'Copy straight from one remote to another, such as an S3 bucket to the NAS',
			'Big remote folders show their first files right away',
			'Search remote folders by name and by contents',
		],
		shot: 'remote',
	},
	{
		id: 'queue',
		keys: [['F5'], ['F6']],
		kicker: 'Copy and move',
		title: 'Big copies queue up. You keep working.',
		body: 'F5 copies and F6 moves the selection to the other pane. Each job shows its progress, speed and time left, in the Work tab and a strip along the bottom.',
		points: [
			'Pause, even halfway through a file, then resume, retry or start a queued job now',
			'Jobs on the same disk or server wait their turn; jobs on different ones run side by side',
			'Jobs cut short by a crash come back as interrupted, ready to resume',
		],
		shot: 'transfers',
	},
	{
		id: 'compare',
		keys: [['F9']],
		kicker: 'Compare and sync',
		title: 'See what changed, then sync one way.',
		body: 'Compare two local folders, like a thesis and its copy on a USB drive. Every row says whether it’s only on one side, newer on one side, or differs.',
		points: [
			'Compare by type, size and date, or byte by byte',
			'Tick the rows to include, then sync left to right or right to left',
			'The sync runs as a job in the queue, and its copies can be undone',
		],
		shot: 'compare',
	},
	{
		id: 'preview',
		keys: [['F3'], ['Space']],
		kicker: 'Preview and Quick Look',
		title: 'Look inside before you open anything.',
		body: 'The preview panel shows images, video, audio, PDFs and about 90 kinds of text and code with highlighting, for local files, remote files and files inside archives.',
		points: [
			'Info shows dimensions, a folder’s size, and a git repository’s branch and status',
			'Compute, paste or compare a SHA-256 checksum with the file in the other pane',
			'Space opens Quick Look; the arrow keys step through files',
		],
		shot: 'preview',
	},
];

export type PlaceIcon = 'laptop' | 'server' | 'bucket' | 'usb' | 'folder' | 'network';

export interface Work {
	kind: string;
	/** one of the app's tag colours */
	tag: 'orange' | 'yellow' | 'green' | 'frost' | 'purple' | 'gray';
	from: { icon: PlaceIcon; name: string };
	to: { icon: PlaceIcon; name: string };
	/** which way files travel: one way, both ways, or side by side */
	flow: 'to' | 'both' | 'beside';
	who: string;
	how: string;
}

// The people Phyle suits, from its facts. The "how" lines are features it has today.
export const work: Work[] = [
	{
		kind: 'Photos',
		tag: 'orange',
		from: { icon: 'laptop', name: 'Laptop' },
		to: { icon: 'server', name: 'NAS' },
		flow: 'to',
		who: 'Backing up family photos to a NAS.',
		how: 'Pick them out in the grid, by their thumbnails, and F5 sends them across.',
	},
	{
		kind: 'Audio',
		tag: 'yellow',
		from: { icon: 'laptop', name: 'Laptop' },
		to: { icon: 'server', name: 'Server' },
		flow: 'both',
		who: 'A podcaster moving big audio files between a laptop and a server.',
		how: 'Big copies run in the queue while you keep working.',
	},
	{
		kind: 'A thesis',
		tag: 'green',
		from: { icon: 'laptop', name: 'Laptop' },
		to: { icon: 'usb', name: 'USB drive' },
		flow: 'both',
		who: 'A student keeping a thesis in step with a USB drive.',
		how: 'F9 shows which files are newer on which side, and syncs the ones you tick.',
	},
	{
		kind: 'Code',
		tag: 'frost',
		from: { icon: 'folder', name: 'Project' },
		to: { icon: 'server', name: 'Server' },
		flow: 'beside',
		who: 'A developer browsing a project next to a server’s config.',
		how: 'SFTP signs in with your own SSH settings, host aliases and jump hosts included.',
	},
	{
		kind: 'Renders',
		tag: 'purple',
		from: { icon: 'bucket', name: 'S3 bucket' },
		to: { icon: 'server', name: 'NAS' },
		flow: 'to',
		who: 'A studio pulling renders down from an S3 bucket.',
		how: 'Copy straight from one remote to another: the bucket in one pane, the NAS in the other.',
	},
	{
		kind: 'A home server',
		tag: 'gray',
		from: { icon: 'laptop', name: 'Desktop' },
		to: { icon: 'network', name: 'Home server' },
		flow: 'both',
		who: 'Anyone who runs a home server and wants a real file manager for it.',
		how: 'Servers on the local network show up in the sidebar, ready to connect over SMB or SFTP.',
	},
];

export const kinds = [
	{ name: 'SFTP', detail: 'Password, key file, SSH agent, or your own SSH settings: host aliases, jump hosts and proxy commands work.' },
	{ name: 'SMB', detail: 'Windows and NAS shares. Add a server on its own to browse all its shares as folders.' },
	{ name: 'FTP and FTPS', detail: 'Encryption on by default; leave the user name empty for anonymous.' },
	{ name: 'WebDAV', detail: 'Web folders: a web address, a user name and a password.' },
	{ name: 'S3', detail: 'S3, or S3-compatible storage with your own endpoint.' },
	{ name: 'Backblaze B2', detail: 'A bucket, its ID and an application key.' },
	{ name: 'OpenStack Swift', detail: 'A storage URL, a container and an auth token.' },
];

export const addresses = ['smb://nas/share', 'sftp://', 's3://', 'davs://', 'b2://', 'ftps://', 'https://', 'ftp://'];

// `phone`: one of the few shown on a phone, which links to the rest.
export const keys = [
	{ keys: ['Tab'], label: 'Switch pane', phone: true },
	{ keys: ['F5'], label: 'Copy to the other pane', phone: true },
	{ keys: ['F6'], label: 'Move to the other pane', phone: true },
	{ keys: ['F3'], label: 'Preview panel' },
	{ keys: ['Space'], label: 'Quick Look', phone: true },
	{ keys: ['F9'], label: 'Compare and sync' },
	{ keys: ['Ctrl', 'P'], label: 'Search names' },
	{ keys: ['Ctrl', 'Shift', 'F'], label: 'Search contents' },
	{ keys: ['Ctrl', 'Shift', 'P'], label: 'Command palette' },
	{ keys: ['Ctrl', 'L'], label: 'Type a path' },
	{ keys: ['Ctrl', 'U'], label: 'Swap the panes' },
	{ keys: ['Ctrl', 'Z'], label: 'Undo' },
];

export const extras = [
	{ title: 'Archives', body: 'Open zip, tar, tar.gz, tar.zst and 7z like folders. Extract here, or create them, with an optional password for zip and 7z.' },
	{ title: 'Search', body: 'Fuzzy name search, and content search inside text, PDFs, and Office and OpenDocument files. Local searches can skip what .gitignore ignores.' },
	{ title: 'Tags', body: 'Seven colours, set from the right-click menu. They show on rows, cards, tabs and the path bar, and follow files when they move.' },
	{ title: 'Batch rename', body: 'Replace text or a regular expression, add a prefix or suffix, number, change case, with a live preview.' },
	{ title: 'Custom tools', body: 'Your own commands in the right-click menu, with %path% and %paths%. They work on remote files too.' },
	{ title: 'Undo', body: 'Up to 50 steps back for local moves, renames, copies and moves to the Trash.' },
	{ title: 'At home on the desktop', body: 'It can be your default file manager and answers “Show in folder” from browsers and other apps.' },
	{ title: 'When access is denied', body: 'Phyle offers to run that one operation with sudo, asks for the password each time, and never keeps it.' },
];
