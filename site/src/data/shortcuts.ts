/*
 * Phyle's default keys, one action per row. Each was checked against Phyle's
 * facts and against the app's own command list (ui/src/commands/): sorting, for
 * one, is Ctrl+F3 to Ctrl+F7, since plain F4 to F7 edit, copy, move and make a
 * folder.
 *
 * `keys` is a list of alternatives; each alternative is the keys pressed
 * together. [['Ctrl', 'Z']] is one combination; [['F3'], ['Alt', 'Enter']] is
 * F3 or Alt+Enter.
 */

export type Combo = string[];

export interface Shortcut {
	action: string;
	keys: Combo[];
	/** Words to show beside the keys, or instead of them. */
	note?: string;
	/** The keys are a set that all do the job, listed without "or" between them. */
	list?: boolean;
}

export interface ShortcutGroup {
	id: string;
	title: string;
	rows: Shortcut[];
}

export const shortcutGroups: ShortcutGroup[] = [
	{
		id: 'window',
		title: 'Window',
		rows: [
			{ action: 'Command palette', keys: [['Ctrl', 'Shift', 'P']] },
			{ action: 'Keyboard shortcuts', keys: [['F1']] },
			{ action: 'Settings', keys: [['Ctrl', ',']] },
			{ action: 'Show or hide the sidebar', keys: [['Ctrl', 'B']] },
			{ action: 'Rename the focused sidebar shortcut or custom group', keys: [['F2']] },
			{ action: 'Show the preview panel', keys: [['F3'], ['Alt', 'Enter']] },
			{ action: 'Show or hide the preview panel', keys: [['Ctrl', 'Q']] },
			{ action: 'Swap the panes', keys: [['Ctrl', 'U']] },
			{ action: 'Go to the left pane', keys: [['Alt', 'F1']] },
			{ action: 'Go to the right pane', keys: [['Alt', 'F2']] },
			{ action: 'Switch pane', keys: [['Tab']] },
			{ action: 'Compare and sync folders', keys: [['F9']] },
			{ action: 'Undo', keys: [['Ctrl', 'Z']] },
			{ action: 'Redo', keys: [['Ctrl', 'Shift', 'Z'], ['Ctrl', 'Y']] },
		],
	},
	{
		id: 'search',
		title: 'Search',
		rows: [
			{ action: 'Search names', keys: [['Ctrl', 'P']] },
			{ action: 'Search file contents', keys: [['Ctrl', 'Shift', 'F']] },
			{ action: 'Search this folder (filter)', keys: [['Ctrl', 'F'], ['Ctrl', 'S'], ['Alt', 'F7']] },
		],
	},
	{
		id: 'navigation',
		title: 'Navigation',
		rows: [
			{ action: 'Open', keys: [['Enter']] },
			{ action: 'Parent folder', keys: [['Backspace'], ['Ctrl', 'PageUp']] },
			{ action: 'Open the focused folder or archive', keys: [['Ctrl', 'PageDown']] },
			{ action: 'Back', keys: [['Alt', '←'], ['Ctrl', '[']] },
			{ action: 'Forward', keys: [['Alt', '→'], ['Ctrl', ']']] },
			{ action: 'Type a path', keys: [['Ctrl', 'L']] },
			{ action: 'Go to the root folder', keys: [['Ctrl', '\\']] },
			{ action: 'Refresh', keys: [['Ctrl', 'R']] },
			{ action: 'Show or hide hidden files', keys: [['Ctrl', '.']] },
			{ action: 'Expand a folder (list view)', keys: [['→']] },
			{ action: 'Collapse a folder (list view)', keys: [['←']] },
			{ action: 'Open the focused folder in the left pane', keys: [['Ctrl', '←']] },
			{ action: 'Open the focused folder in the right pane', keys: [['Ctrl', '→']] },
			{ action: 'Open a terminal here', keys: [['Ctrl', '`']] },
			{ action: 'Quick Look', keys: [['Space']] },
		],
	},
	{
		id: 'tabs',
		title: 'Tabs',
		rows: [
			{ action: 'New tab', keys: [['Ctrl', 'T']] },
			{ action: 'Close tab', keys: [['Ctrl', 'W']] },
			{ action: 'Next tab', keys: [['Ctrl', 'Tab']] },
			{ action: 'Previous tab', keys: [['Ctrl', 'Shift', 'Tab']] },
			{ action: 'Open the focused folder in a new tab', keys: [['Ctrl', '↑']] },
		],
	},
	{
		id: 'views-and-sorting',
		title: 'Views and sorting',
		rows: [
			{ action: 'Grid view', keys: [['Ctrl', 'F1']] },
			{ action: 'List view', keys: [['Ctrl', 'F2']] },
			{ action: 'Sort by name', keys: [['Ctrl', 'F3']] },
			{ action: 'Sort by extension', keys: [['Ctrl', 'F4']] },
			{ action: 'Sort by date', keys: [['Ctrl', 'F5']] },
			{ action: 'Sort by size', keys: [['Ctrl', 'F6']] },
			{ action: 'Unsorted', keys: [['Ctrl', 'F7']] },
		],
	},
	{
		id: 'selection',
		title: 'Selection',
		rows: [
			{
			  action: 'Move the cursor',
			  keys: [['↑'], ['↓'], ['PageUp'], ['PageDown'], ['Home'], ['End']],
			  note: '← and → too, in grid view',
			  list: true,
			},
			{ action: 'Extend the selection', keys: [], note: 'Shift with the keys above' },
			{ action: 'Select and move down', keys: [['Insert']] },
			{ action: 'Select all', keys: [['Ctrl', 'A'], ['Num +'], ['+']] },
			{ action: 'Select none', keys: [['Num −'], ['Num /'], ['−'], ['/']] },
			{ action: 'Invert selection', keys: [['Num *'], ['*']] },
			{ action: 'Select files with this extension', keys: [['Alt', 'Num +']] },
			{ action: 'Deselect files with this extension', keys: [['Alt', 'Num −']] },
		],
	},
	{
		id: 'files',
		title: 'Files',
		rows: [
			{ action: 'Copy to the other pane', keys: [['F5']] },
			{ action: 'Move to the other pane', keys: [['F6']] },
			{ action: 'Copy here under a new name', keys: [['Shift', 'F5']] },
			{ action: 'Rename', keys: [['F2'], ['Shift', 'F6'], ['Ctrl', 'M']] },
			{ action: 'Batch rename', keys: [['Shift', 'F2']] },
			{ action: 'New folder', keys: [['F7']] },
			{ action: 'New folder in the other pane', keys: [['Shift', 'F7']] },
			{ action: 'Edit', keys: [['F4']] },
			{ action: 'Delete', keys: [['Delete'], ['F8']] },
			{ action: 'Menu for the selection', keys: [['Shift', 'F10'], ['Menu']] },
		],
	},
	{
		id: 'clipboard',
		title: 'Clipboard',
		rows: [
			{ action: 'Copy', keys: [['Ctrl', 'C'], ['Ctrl', 'Insert']] },
			{ action: 'Cut', keys: [['Ctrl', 'X']] },
			{ action: 'Paste', keys: [['Ctrl', 'V'], ['Shift', 'Insert']] },
			{ action: 'Copy the name', keys: [['Ctrl', 'Enter']] },
			{ action: 'Copy the full path', keys: [['Ctrl', 'Shift', 'Enter']] },
		],
	},
];

/** Names for the keys whose cap shows a symbol, so a screen reader says the word. */
export const keyNames: Record<string, string> = {
	'←': 'Left arrow',
	'→': 'Right arrow',
	'↑': 'Up arrow',
	'↓': 'Down arrow',
	',': 'comma',
	'.': 'period',
	'`': 'backtick',
	'\\': 'backslash',
	'[': 'left bracket',
	']': 'right bracket',
	'+': 'plus',
	'−': 'minus',
	'/': 'slash',
	'*': 'asterisk',
	'Num +': 'Numpad plus',
	'Num −': 'Numpad minus',
	'Num /': 'Numpad slash',
	'Num *': 'Numpad asterisk',
};
