export type ToolMode = 'direct' | 'terminal' | 'capture';
export type TerminalHold = 'never' | 'onFailure' | 'always';
export type ToolInput = 'selection' | 'folder' | 'none';

/** Old tools default to running directly on selected items. */
export interface CustomTool {
  readonly id: string;
  readonly name: string;
  /** The command, with the selected paths passed to it. */
  readonly command: string;
  readonly enabled: boolean;
  readonly input?: ToolInput;
  readonly mode?: ToolMode;
  readonly hold?: TerminalHold;
  readonly workingDirectory?: string;
  readonly appliesTo: 'both' | 'files' | 'folders';
  /** Lowercase extensions without the dot; empty means any file. */
  readonly extensions: readonly string[];
}

/** Parts of Phyle that can be turned on or off, in Settings > Features. */
export interface Features {
  /** Named snapshots of both panes, picked from the sidebar's footer. */
  readonly workspaces: boolean;
  /** The sidebar's Network section: servers on the local network, found by mDNS. On unless turned off. */
  readonly network: boolean;
}

export type FeatureId = keyof Features;

/** The new interface's settings, as kept under the `ui:settings` key. */
export interface Settings {
  readonly appearance: 'system' | 'light' | 'dark';
  readonly palette: string;
  /** A hex colour, or '' for the palette's own accent. */
  readonly accent: string;
  readonly defaultView: 'list' | 'grid' | 'columns';
  readonly dateFormat: 'system' | 'iso' | 'european' | 'us' | 'long';
  readonly showHidden: boolean;
  readonly showFavoriteFileLabel: boolean;
  readonly favoriteFileAction: 'show' | 'open';
  readonly alternateRows: boolean;
  readonly restoreSession: boolean;
  readonly confirmDelete: boolean;
  readonly deleteMode: 'trash' | 'permanent';
  readonly windowButtonStyle: 'macos' | 'gnome' | 'windows';
  /** The window buttons: the desktop's layout, close alone, all three, or none. */
  readonly windowButtons: 'desktop' | 'close' | 'all' | 'none';
  /** The side the chosen window buttons sit on, unless they follow the desktop. */
  readonly windowControls: 'left' | 'right';
  readonly parallelTransfers: 'auto' | 'off';
  /** The editor command, with %path% for the file; '' uses the default app. */
  readonly editorCommand: string;
  /** The terminal command, with {dir} for the folder; '' tries the usual terminals. */
  readonly terminalCommand: string;
  readonly outputSpill: boolean;
  readonly outputDisk: number;
  readonly outputPerRun: number;
  readonly outputSession: number;
  readonly customTools: readonly CustomTool[];
  readonly features: Features;
  readonly columnWidths: { readonly left: ColumnWidths; readonly right: ColumnWidths };
}

export interface ColumnWidths {
  readonly size: number;
  readonly modified: number;
}

export const COLUMN_LIMITS = {
  size: { min: 72, max: 180, initial: 88 },
  modified: { min: 104, max: 280, initial: 126 },
} as const;

/** The space beside Name includes the chevron, icon, tag, padding and gaps.
 * Keep 132px for the name. Hiding each column removes its 8px gap too. */
export function fitColumns(width: number, preferred: ColumnWidths): ColumnWidths {
  const available = width - 108 - 132;
  const { size, modified } = COLUMN_LIMITS;
  const minimum = size.min + modified.min;
  if (available < minimum) {
    return { size: available + 8 >= size.min ? Math.min(available + 8, preferred.size) : 0, modified: 0 };
  }
  const wanted = preferred.size + preferred.modified;
  if (available >= wanted) {
    return preferred;
  }
  // Share spare pixels in proportion to the extra width each column wants.
  const ratio = (available - minimum) / (wanted - minimum);
  const fitted = size.min + Math.round((preferred.size - size.min) * ratio);
  return { size: fitted, modified: available - fitted };
}

export const MAX_CUSTOM_TOOLS = 24;

export const defaultSettings: Settings = {
  appearance: 'system',
  palette: 'gneiss',
  accent: '',
  defaultView: 'list',
  dateFormat: 'system',
  showHidden: false,
  showFavoriteFileLabel: true,
  favoriteFileAction: 'show',
  // Off: the list reads cleaner without stripes; Settings > Files turns them on.
  alternateRows: false,
  restoreSession: true,
  confirmDelete: true,
  deleteMode: 'trash',
  windowButtonStyle: 'macos',
  windowButtons: 'desktop',
  windowControls: 'left',
  parallelTransfers: 'auto',
  editorCommand: '',
  terminalCommand: '',
  outputSpill: false,
  outputDisk: 200,
  outputPerRun: 10,
  outputSession: 50,
  customTools: [],
  features: { workspaces: false, network: true },
  columnWidths: { left: readWidths({}), right: readWidths({}) },
};

type Fields = Record<string, unknown>;

const isFields = (value: unknown): value is Fields => typeof value === 'object' && value !== null && !Array.isArray(value);

function oneOf<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return typeof value === 'string' && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

const flag = (value: unknown, fallback: boolean) => (typeof value === 'boolean' ? value : fallback);

function text(value: unknown, limit: number): string {
  return typeof value === 'string' ? value.slice(0, limit) : '';
}

function boundedNumber(value: unknown, limits: { min: number; max: number; initial: number }): number {
  const number = typeof value === 'number' && Number.isFinite(value) ? Math.round(value) : limits.initial;
  return Math.min(limits.max, Math.max(limits.min, number));
}

function readWidths(fields: Fields): ColumnWidths {
  return {
    size: boundedNumber(fields.size, COLUMN_LIMITS.size),
    modified: boundedNumber(fields.modified, COLUMN_LIMITS.modified),
  };
}

function accent(value: unknown): string {
  return typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value) ? value.toLowerCase() : '';
}

/** Extensions from a list or from text such as ".jpg, PNG gif". */
export function parseExtensions(value: unknown): string[] {
  const parts = Array.isArray(value) ? value.map(String) : typeof value === 'string' ? value.split(/[,\s]+/) : [];
  const cleaned = parts.map((part) => part.trim().replace(/^\.+/, '').toLowerCase()).filter(Boolean);
  return [...new Set(cleaned)];
}

function customTools(value: unknown): CustomTool[] {
  if (!Array.isArray(value)) {
    return [];
  }
  const seen = new Set<string>();
  return value
    .filter(isFields)
    .slice(0, MAX_CUSTOM_TOOLS)
    .map((tool, index) => {
      const fallback = `tool-${index + 1}`;
      let id = text(tool.id, 80).trim().replace(/[^a-zA-Z0-9_-]/g, '-') || fallback;
      if (seen.has(id)) {
        id = `${id}-${index + 1}`;
      }
      seen.add(id);
      return {
        id,
        name: text(tool.name, 80).trim(),
        command: text(tool.command, 600).trim(),
        enabled: tool.enabled !== false,
        mode: oneOf<ToolMode>(tool.mode, ['direct', 'terminal', 'capture'], 'direct'),
        hold: oneOf<TerminalHold>(tool.hold, ['never', 'onFailure', 'always'], 'onFailure'),
        input: oneOf<ToolInput>(tool.input, ['selection', 'folder', 'none'], 'selection'),
        workingDirectory: text(tool.workingDirectory, 4096).trim(),
        appliesTo: oneOf(tool.appliesTo, ['both', 'files', 'folders'], 'both'),
        extensions: parseExtensions(tool.extensions),
      };
    });
}

/** Settings from whatever was saved, with anything missing or invalid at its default. */
export function readSettings(saved: unknown): Settings {
  const fields = isFields(saved) ? saved : {};
  const widths = isFields(fields.columnWidths) ? fields.columnWidths : {};
  const features = isFields(fields.features) ? fields.features : {};
  return {
    appearance: oneOf(fields.appearance, ['system', 'light', 'dark'], defaultSettings.appearance),
    palette: typeof fields.palette === 'string' && /^[a-z0-9-]{1,40}$/.test(fields.palette) ? fields.palette : 'gneiss',
    accent: accent(fields.accent),
    defaultView: oneOf(fields.defaultView, ['list', 'grid', 'columns'], defaultSettings.defaultView),
    dateFormat: oneOf(fields.dateFormat, ['system', 'iso', 'european', 'us', 'long'], defaultSettings.dateFormat),
    showHidden: flag(fields.showHidden, defaultSettings.showHidden),
    showFavoriteFileLabel: flag(fields.showFavoriteFileLabel, defaultSettings.showFavoriteFileLabel),
    favoriteFileAction: oneOf(fields.favoriteFileAction, ['show', 'open'], defaultSettings.favoriteFileAction),
    alternateRows: flag(fields.alternateRows, defaultSettings.alternateRows),
    restoreSession: flag(fields.restoreSession, defaultSettings.restoreSession),
    confirmDelete: flag(fields.confirmDelete, defaultSettings.confirmDelete),
    deleteMode: oneOf(fields.deleteMode, ['trash', 'permanent'], defaultSettings.deleteMode),
    windowButtonStyle: oneOf(fields.windowButtonStyle, ['macos', 'gnome', 'windows'], defaultSettings.windowButtonStyle),
    windowButtons: oneOf(fields.windowButtons, ['desktop', 'close', 'all', 'none'], defaultSettings.windowButtons),
    windowControls: oneOf(fields.windowControls, ['left', 'right'], defaultSettings.windowControls),
    parallelTransfers: oneOf(fields.parallelTransfers, ['auto', 'off'], defaultSettings.parallelTransfers),
    editorCommand: text(fields.editorCommand, 600),
    terminalCommand: text(fields.terminalCommand, 600),
    outputSpill: flag(fields.outputSpill, false),
    outputDisk: boundedNumber(fields.outputDisk, { min: 1, max: 512, initial: defaultSettings.outputDisk }),
    outputPerRun: boundedNumber(fields.outputPerRun, { min: 1, max: 256, initial: defaultSettings.outputPerRun }),
    outputSession: boundedNumber(fields.outputSession, { min: 1, max: 1024, initial: defaultSettings.outputSession }),
    customTools: customTools(fields.customTools),
    features: {
      workspaces: flag(features.workspaces, defaultSettings.features.workspaces),
      network: flag(features.network, defaultSettings.features.network),
    },
    columnWidths: {
      // Older versions saved a single flat pair shared by the two panes.
      left: readWidths(isFields(widths.left) ? widths.left : widths),
      right: readWidths(isFields(widths.right) ? widths.right : widths),
    },
  };
}
