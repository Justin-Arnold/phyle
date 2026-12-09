import { createKeymap } from '@/model/keymap';
import type { FeatureId, Features } from '@/model/settings';
import type { PaneId } from '@/stores/pane';

/** What an app-wide command can act on. */
export interface AppCommandContext {
  focusPane(id: PaneId): void;
  openPalette(): void;
  undo(): void;
  redo(): void;
  /** Saves which interface Phyle opens in from its next launch. */
  chooseInterface(ui: 'next' | 'old'): void;
  toggleSidebar(): void;
  /** Opens search, matching names or contents. */
  search(match: 'names' | 'contents'): void;
  showShortcuts(): void;
  /** Shows the preview panel on its Info tab. */
  showPreview(): void;
  togglePreview(): void;
  swapPanes(): void;
  /** Saves both panes as a new workspace. */
  saveWorkspace(): void;
  /** Makes a new favourites group in the sidebar. */
  newGroup(): void;
  /** Adds the active pane's folder to Favorites, or removes it. */
  toggleFavorite(): void;
  /** Opens the dialog for adding a remote. */
  connectToServer(): void;
  /** Compares the two panes' folders, to sync them. */
  compareFolders(): void;
  openSettings(): void;
}

export interface AppCommand {
  readonly id: string;
  readonly title: string;
  readonly section: string;
  readonly keys: readonly string[];
  readonly when?: string;
  /** The feature the command belongs to; it's left out while that feature is off. */
  readonly feature?: FeatureId;
  run(context: AppCommandContext): void;
}

/** Commands that work anywhere in the window, not only in a pane. */
export const appCommands: readonly AppCommand[] = [
  {
    id: 'palette.open',
    title: 'Command palette',
    section: 'Window',
    keys: ['Ctrl+Shift+P'],
    run: (c) => c.openPalette(),
  },
  {
    id: 'pane.left',
    title: 'Go to the left pane',
    section: 'Window',
    keys: ['Alt+F1'],
    when: '!input',
    run: (c) => c.focusPane('left'),
  },
  {
    id: 'pane.right',
    title: 'Go to the right pane',
    section: 'Window',
    keys: ['Alt+F2'],
    when: '!input',
    run: (c) => c.focusPane('right'),
  },
  {
    id: 'edit.undo',
    title: 'Undo',
    section: 'Files',
    keys: ['Ctrl+Z'],
    when: '!input',
    run: (c) => c.undo(),
  },
  {
    id: 'edit.redo',
    title: 'Redo',
    section: 'Files',
    keys: ['Ctrl+Shift+Z', 'Ctrl+Y'],
    when: '!input',
    run: (c) => c.redo(),
  },
  {
    id: 'search.names',
    title: 'Search names',
    section: 'Search',
    keys: ['Ctrl+P'],
    run: (c) => c.search('names'),
  },
  {
    id: 'search.contents',
    title: 'Search file contents',
    section: 'Search',
    keys: ['Ctrl+Shift+F'],
    run: (c) => c.search('contents'),
  },
  {
    id: 'help.shortcuts',
    title: 'Keyboard shortcuts',
    section: 'Window',
    keys: ['F1'],
    run: (c) => c.showShortcuts(),
  },
  {
    id: 'sidebar.toggle',
    title: 'Show or hide the sidebar',
    section: 'Window',
    keys: ['Ctrl+B'],
    when: '!input',
    run: (c) => c.toggleSidebar(),
  },
  {
    id: 'preview.show',
    title: 'Show the preview panel',
    section: 'Window',
    keys: ['F3', 'Alt+Enter'],
    when: '!input',
    run: (c) => c.showPreview(),
  },
  {
    id: 'preview.toggle',
    title: 'Show or hide the preview panel',
    section: 'Window',
    keys: ['Ctrl+Q'],
    when: '!input',
    run: (c) => c.togglePreview(),
  },
  {
    id: 'pane.swap',
    title: 'Swap the panes',
    section: 'Window',
    keys: ['Ctrl+U'],
    when: '!input',
    run: (c) => c.swapPanes(),
  },
  {
    id: 'app.settings',
    title: 'Settings',
    section: 'Window',
    keys: ['Ctrl+,'],
    when: '!input',
    run: (c) => c.openSettings(),
  },
  {
    id: 'folders.compare',
    title: 'Compare and sync folders',
    section: 'Files',
    keys: [],
    run: (c) => c.compareFolders(),
  },
  {
    id: 'remote.connect',
    title: 'Connect to server…',
    section: 'Window',
    keys: [],
    run: (c) => c.connectToServer(),
  },
  {
    id: 'sidebar.new-group',
    title: 'New sidebar group',
    section: 'Window',
    keys: [],
    run: (c) => c.newGroup(),
  },
  {
    id: 'favorite.toggle',
    title: 'Add or remove the folder as a favourite',
    section: 'Window',
    keys: [],
    run: (c) => c.toggleFavorite(),
  },
  {
    id: 'workspace.save',
    title: 'Save the panes as a workspace',
    section: 'Window',
    keys: [],
    feature: 'workspaces',
    run: (c) => c.saveWorkspace(),
  },
  {
    id: 'interface.next',
    title: 'Start Phyle in the new interface',
    section: 'Window',
    keys: [],
    run: (c) => c.chooseInterface('next'),
  },
  {
    id: 'interface.old',
    title: 'Start Phyle in the old interface',
    section: 'Window',
    keys: [],
    run: (c) => c.chooseInterface('old'),
  },
];

/** Whether a command can run: it belongs to no feature, or its feature is on. */
export function commandAvailable(command: AppCommand, features: Features): boolean {
  return command.feature === undefined || features[command.feature];
}

const created = createKeymap(appCommands.map(({ id, keys, when }) => ({ command: id, keys, when })));

export const appKeymap = created.keymap;
export const appKeymapConflicts = created.conflicts;
export const appCommandById: ReadonlyMap<string, AppCommand> = new Map(appCommands.map((command) => [command.id, command]));
