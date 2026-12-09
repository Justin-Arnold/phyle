/** A tool run on the selection from the file menu. */
export interface CustomTool {
  readonly id: string;
  readonly name: string;
  /** The command, with the selected paths passed to it. */
  readonly command: string;
  readonly enabled: boolean;
  readonly appliesTo: 'both' | 'files' | 'folders';
  /** Lowercase extensions without the dot; empty means any file. */
  readonly extensions: readonly string[];
}

/** Parts of Phyle that can be turned on or off, in Settings > Features. */
export interface Features {
  /** Named snapshots of both panes, picked from the sidebar's footer. */
  readonly workspaces: boolean;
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
  readonly alternateRows: boolean;
  readonly restoreSession: boolean;
  readonly confirmDelete: boolean;
  readonly deleteMode: 'trash' | 'permanent';
  /** The window buttons: the desktop's layout, close alone, all three, or none. */
  readonly windowButtons: 'desktop' | 'close' | 'all' | 'none';
  /** The side the chosen window buttons sit on, unless they follow the desktop. */
  readonly windowControls: 'left' | 'right';
  readonly parallelTransfers: 'auto' | 'off';
  /** The editor command, with %path% for the file; '' uses the default app. */
  readonly editorCommand: string;
  /** The terminal command, with {dir} for the folder; '' tries the usual terminals. */
  readonly terminalCommand: string;
  readonly customTools: readonly CustomTool[];
  readonly features: Features;
  readonly columnWidths: { readonly name: number; readonly size: number; readonly modified: number };
}

export const COLUMN_LIMITS = {
  name: { min: 160, max: 900, initial: 180 },
  size: { min: 72, max: 180, initial: 88 },
  modified: { min: 104, max: 280, initial: 126 },
} as const;

export const MAX_CUSTOM_TOOLS = 24;

export const defaultSettings: Settings = {
  appearance: 'system',
  palette: 'gneiss',
  accent: '',
  defaultView: 'list',
  dateFormat: 'system',
  showHidden: false,
  // Off: the list reads cleaner without stripes; Settings > Files turns them on.
  alternateRows: false,
  restoreSession: true,
  confirmDelete: true,
  deleteMode: 'trash',
  windowButtons: 'desktop',
  windowControls: 'left',
  parallelTransfers: 'auto',
  editorCommand: '',
  terminalCommand: '',
  customTools: [],
  features: { workspaces: false },
  columnWidths: {
    name: COLUMN_LIMITS.name.initial,
    size: COLUMN_LIMITS.size.initial,
    modified: COLUMN_LIMITS.modified.initial,
  },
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

function width(value: unknown, limits: { min: number; max: number; initial: number }): number {
  const number = typeof value === 'number' && Number.isFinite(value) ? Math.round(value) : limits.initial;
  return Math.min(limits.max, Math.max(limits.min, number));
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
    alternateRows: flag(fields.alternateRows, defaultSettings.alternateRows),
    restoreSession: flag(fields.restoreSession, defaultSettings.restoreSession),
    confirmDelete: flag(fields.confirmDelete, defaultSettings.confirmDelete),
    deleteMode: oneOf(fields.deleteMode, ['trash', 'permanent'], defaultSettings.deleteMode),
    windowButtons: oneOf(fields.windowButtons, ['desktop', 'close', 'all', 'none'], defaultSettings.windowButtons),
    windowControls: oneOf(fields.windowControls, ['left', 'right'], defaultSettings.windowControls),
    parallelTransfers: oneOf(fields.parallelTransfers, ['auto', 'off'], defaultSettings.parallelTransfers),
    editorCommand: text(fields.editorCommand, 600),
    terminalCommand: text(fields.terminalCommand, 600),
    customTools: customTools(fields.customTools),
    features: { workspaces: flag(features.workspaces, defaultSettings.features.workspaces) },
    columnWidths: {
      name: width(widths.name, COLUMN_LIMITS.name),
      size: width(widths.size, COLUMN_LIMITS.size),
      modified: width(widths.modified, COLUMN_LIMITS.modified),
    },
  };
}

/**
 * Settings carried over from the current interface's `app:settings`, which
 * names its fields differently. Used once, when the new interface has none.
 */
export function settingsFromCurrentUi(old: unknown): Settings {
  const fields = isFields(old) ? old : {};
  const widths = isFields(fields.listColumnWidths) ? fields.listColumnWidths : {};
  return readSettings({
    appearance: fields.appearanceMode,
    palette: fields.colorScheme,
    accent: fields.accentColor,
    defaultView: fields.defaultViewMode,
    dateFormat: fields.dateFormat,
    showHidden: fields.showHiddenFiles,
    alternateRows: fields.alternateRowColors,
    restoreSession: fields.restoreSession,
    confirmDelete: fields.confirmDelete,
    deleteMode: fields.deleteMode,
    windowControls: fields.windowControlsPosition,
    parallelTransfers: fields.transferParallelism,
    editorCommand: fields.editorCommand,
    terminalCommand: fields.terminalCommand,
    customTools: fields.customTools,
    columnWidths: { name: widths.name, size: widths.size, modified: widths.modifiedAt },
  });
}
