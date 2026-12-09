// Ready-made editor commands for the settings window. The backend fills
// %path% with the file's path, as one word even when it has spaces, and runs
// the command from the file's folder. An empty command opens files in their
// default app instead.

/** What the backend replaces with the file's path in the editor command. */
export const PATH_PLACEHOLDER = '%path%';

export interface EditorPreset {
  readonly id: string;
  readonly name: string;
  readonly command: string;
  /** Said under the field when the preset is chosen. */
  readonly note?: string;
}

const IN_A_TERMINAL =
  'Opens through xdg-terminal-exec. Put your own terminal in its place if that isn’t installed, such as “kitty”.';

export const EDITOR_PRESETS: readonly EditorPreset[] = [
  { id: 'vscode', name: 'VS Code', command: 'code %path%' },
  { id: 'vscodium', name: 'VSCodium', command: 'codium %path%' },
  { id: 'zed', name: 'Zed', command: 'zeditor %path%', note: 'Installs from zed.dev name the command “zed”.' },
  { id: 'sublime', name: 'Sublime Text', command: 'subl %path%' },
  { id: 'kate', name: 'Kate', command: 'kate %path%' },
  { id: 'gnome-text-editor', name: 'GNOME Text Editor', command: 'gnome-text-editor %path%' },
  { id: 'gedit', name: 'gedit', command: 'gedit %path%' },
  { id: 'neovim', name: 'Neovim in a terminal', command: 'xdg-terminal-exec nvim %path%', note: IN_A_TERMINAL },
  { id: 'helix', name: 'Helix in a terminal', command: 'xdg-terminal-exec hx %path%', note: IN_A_TERMINAL },
];

/** The preset an editor command is, ignoring space around it; null for a command of one's own or none. */
export function presetFor(command: string): EditorPreset | null {
  const trimmed = command.trim();
  return EDITOR_PRESETS.find((preset) => preset.command === trimmed) ?? null;
}
