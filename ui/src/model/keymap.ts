/**
 * Keyboard shortcuts as data: chords such as `Ctrl+Shift+P`, bindings of
 * chords to command ids, and a keymap that resolves a key press to the
 * command it runs in the contexts that are active.
 */

/** A key with the modifiers held. */
export interface Chord {
  readonly ctrl: boolean;
  readonly alt: boolean;
  readonly shift: boolean;
  readonly meta: boolean;
  /** The key's name: `P`, `F5`, `ArrowLeft`, `Space`, `.`, `Num+` and so on. Letters are capitals. */
  readonly key: string;
}

/** The parts of a KeyboardEvent that chordFromEvent reads. */
export interface KeyEventLike {
  readonly key: string;
  readonly code: string;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly shiftKey: boolean;
  readonly metaKey: boolean;
  readonly isComposing?: boolean;
}

/** One command and the chords that run it. */
export interface Binding {
  readonly command: string;
  readonly keys: readonly string[];
  /** Where the binding applies: `pane`, `!input`, `pane && !dialog`. Everywhere when left out. */
  readonly when?: string;
}

/** One binding of one chord, as the keymap keeps it. */
export interface KeymapEntry {
  readonly command: string;
  /** The `when` expression, normalised; '' for everywhere. */
  readonly when: string;
  readonly terms: readonly WhenTerm[];
  /** Position among all the chords bound, for ties. */
  readonly order: number;
}

/** One term of a `when` expression: a context, or its absence when negated. */
export interface WhenTerm {
  readonly context: string;
  readonly negated: boolean;
}

/** Bindings of one chord with the same `when`; the last command wins. */
export interface KeymapConflict {
  readonly chord: string;
  readonly when: string;
  readonly commands: readonly string[];
}

export interface Keymap {
  /** Entries for each chord label, the one that wins first. */
  readonly byChord: ReadonlyMap<string, readonly KeymapEntry[]>;
  /** Chord labels for each command, in binding order. */
  readonly byCommand: ReadonlyMap<string, readonly string[]>;
}

export interface CreatedKeymap {
  readonly keymap: Keymap;
  readonly conflicts: readonly KeymapConflict[];
}

/** Names of keys other than single characters, keyed by their lower-case form. */
const namedKeys: ReadonlyMap<string, string> = new Map(
  [
    'Enter',
    'Escape',
    'Tab',
    'Backspace',
    'Delete',
    'Insert',
    'Home',
    'End',
    'PageUp',
    'PageDown',
    'ArrowUp',
    'ArrowDown',
    'ArrowLeft',
    'ArrowRight',
    'Space',
    'ContextMenu',
    'Num+',
    'Num-',
    'Num*',
    'Num/',
    'Num.',
    ...Array.from({ length: 24 }, (_, index) => `F${index + 1}`),
  ].map((name) => [name.toLowerCase(), name]),
);

/** Other spellings that parseChord accepts, keyed by their lower-case form. */
const keyAliases: ReadonlyMap<string, string> = new Map([
  ['esc', 'Escape'],
  ['return', 'Enter'],
  ['del', 'Delete'],
  ['ins', 'Insert'],
  ['pgup', 'PageUp'],
  ['pgdn', 'PageDown'],
  ['up', 'ArrowUp'],
  ['down', 'ArrowDown'],
  ['left', 'ArrowLeft'],
  ['right', 'ArrowRight'],
  ['menu', 'ContextMenu'],
]);

type Modifier = 'ctrl' | 'alt' | 'shift' | 'meta';

/** Modifier spellings that parseChord accepts, keyed by their lower-case form. */
const modifierNames: ReadonlyMap<string, Modifier> = new Map([
  ['ctrl', 'ctrl'],
  ['control', 'ctrl'],
  ['alt', 'alt'],
  ['shift', 'shift'],
  ['meta', 'meta'],
  ['super', 'meta'],
]);

/** Modifier labels, in the order chords are written. */
const modifierLabels: readonly (readonly [Modifier, string])[] = [
  ['ctrl', 'Ctrl'],
  ['alt', 'Alt'],
  ['shift', 'Shift'],
  ['meta', 'Meta'],
];

/** Numpad keys that differ from the main keyboard's, by KeyboardEvent.code. */
const numpadOperators: ReadonlyMap<string, string> = new Map([
  ['NumpadAdd', 'Num+'],
  ['NumpadSubtract', 'Num-'],
  ['NumpadMultiply', 'Num*'],
  ['NumpadDivide', 'Num/'],
]);

const modifierPrefix = /^([a-z]+)\+/i;

/**
 * Reads a chord written like `Ctrl+Shift+P`, `F5`, `Alt+ArrowLeft`, `Ctrl+.`
 * or `Ctrl++`. Modifiers may come in any order and any case. Shift can't go
 * with a character that has no capital, such as `/`: write the shifted
 * character, `?`, instead. Throws on anything else.
 */
export function parseChord(text: string): Chord {
  const held = { ctrl: false, alt: false, shift: false, meta: false };
  let rest = text.trim();
  for (;;) {
    const match = modifierPrefix.exec(rest);
    const modifier = modifierNames.get(match?.[1]?.toLowerCase() ?? '');
    if (match === null || modifier === undefined || match[0].length === rest.length) {
      break;
    }
    if (held[modifier]) {
      throw new Error(`The chord "${text}" names a modifier twice.`);
    }
    held[modifier] = true;
    rest = rest.slice(match[0].length);
  }
  const key = keyFromName(rest);
  if (key === null) {
    throw new Error(`The chord "${text}" has no key that Phyle knows.`);
  }
  if (held.shift && hasNoCase(key)) {
    throw new Error(`The chord "${text}" uses Shift with "${key}"; write the shifted character instead.`);
  }
  return { ...held, key };
}

/** Writes a chord as a label such as `Ctrl+Shift+P`, modifiers in the order Ctrl, Alt, Shift, Meta. */
export function formatChord(chord: Chord): string {
  const held = modifierLabels.filter(([modifier]) => chord[modifier]).map(([, label]) => label);
  return [...held, chord.key].join('+');
}

/**
 * The chord a key press makes, or null for a bare modifier, a dead key, a
 * key pressed while an input method is composing, or a key with no name
 * here. Letters come out as capitals. Shift is dropped from characters that
 * have no capital, since the character already shows it: Shift+/ is `?`.
 * The numpad's + - * / and decimal point are `Num+` and so on, apart from the
 * main keyboard's. With Ctrl, Alt or Meta held on a non-Latin layout, a
 * letter key gives its Latin letter, so Ctrl+C works there too.
 */
export function chordFromEvent(e: KeyEventLike): Chord | null {
  if (e.isComposing) {
    return null;
  }
  const key = keyFromEvent(e);
  if (key === null) {
    return null;
  }
  return {
    ctrl: e.ctrlKey,
    alt: e.altKey,
    shift: e.shiftKey && !hasNoCase(key),
    meta: e.metaKey,
    key,
  };
}

/**
 * Builds a keymap from bindings. Throws on a chord or `when` it can't read,
 * naming the command. Two bindings of a chord with the same `when` are
 * reported as a conflict; the later one wins.
 */
export function createKeymap(bindings: readonly Binding[]): CreatedKeymap {
  const byChord = new Map<string, KeymapEntry[]>();
  const byCommand = new Map<string, string[]>();
  let order = 0;

  for (const binding of bindings) {
    const { text: when, terms } = withCommand(binding.command, () => parseWhen(binding.when));
    const labels = byCommand.get(binding.command) ?? [];
    byCommand.set(binding.command, labels);
    for (const keys of binding.keys) {
      const label = formatChord(withCommand(binding.command, () => parseChord(keys)));
      const entries = byChord.get(label) ?? [];
      byChord.set(label, entries);
      entries.push({ command: binding.command, when, terms, order: order++ });
      if (!labels.includes(label)) {
        labels.push(label);
      }
    }
  }

  const conflicts: KeymapConflict[] = [];
  for (const [chord, entries] of byChord) {
    const commandsByWhen = new Map<string, string[]>();
    for (const entry of entries) {
      const commands = commandsByWhen.get(entry.when) ?? [];
      commandsByWhen.set(entry.when, commands);
      commands.push(entry.command);
    }
    for (const [when, commands] of commandsByWhen) {
      if (commands.length > 1) {
        conflicts.push({ chord, when, commands });
      }
    }
    // The most specific `when` first, then the later binding.
    entries.sort((a, b) => b.terms.length - a.terms.length || b.order - a.order);
  }

  return { keymap: { byChord, byCommand }, conflicts };
}

/** The command a chord runs in the active contexts, or null when none is bound there. */
export function resolve(keymap: Keymap, chord: Chord, activeContexts: ReadonlySet<string>): string | null {
  const entries = keymap.byChord.get(formatChord(chord)) ?? [];
  const applies = (entry: KeymapEntry) =>
    entry.terms.every((term) => activeContexts.has(term.context) !== term.negated);
  return entries.find(applies)?.command ?? null;
}

/** The chord labels bound to a command, for menus, tooltips and the shortcuts help. */
export function keysFor(keymap: Keymap, command: string): readonly string[] {
  return keymap.byCommand.get(command) ?? [];
}

/** The key name a chord's text gives: a single character, or a key's name or alias in any case. */
function keyFromName(name: string): string | null {
  if ([...name].length === 1) {
    return characterKey(name);
  }
  const lower = name.toLowerCase();
  return namedKeys.get(lower) ?? keyAliases.get(lower) ?? null;
}

/** The key name of a single character: letters as capitals, other printable characters as they are. */
function characterKey(char: string): string | null {
  if (/[\p{C}\p{Z}]/u.test(char)) {
    return null;
  }
  const upper = char.toUpperCase();
  return [...upper].length === 1 ? upper : char;
}

/** True for a single character with no upper and lower case, such as `/`, `1` or `?`. */
function hasNoCase(key: string): boolean {
  return [...key].length === 1 && key.toLowerCase() === key.toUpperCase();
}

/** The key name a key press gives, or null when it has none here. */
function keyFromEvent(e: KeyEventLike): string | null {
  const numpad = numpadOperators.get(e.code);
  if (numpad !== undefined) {
    return numpad;
  }
  const isCharacter = [...e.key].length === 1;
  if (e.code === 'NumpadDecimal' && isCharacter) {
    return 'Num.';
  }
  if (e.key === ' ') {
    return 'Space';
  }
  if (!isCharacter) {
    return namedKeys.get(e.key.toLowerCase()) ?? null;
  }
  const latin = /^Key([A-Z])$/.exec(e.code)?.[1];
  const modified = e.ctrlKey || e.altKey || e.metaKey;
  if (latin !== undefined && modified && /^\p{L}$/u.test(e.key) && !/^\p{Script=Latin}$/u.test(e.key)) {
    return latin;
  }
  return characterKey(e.key);
}

/** Reads a `when` expression: contexts, each maybe negated with `!`, joined by `&&`. */
function parseWhen(text: string | undefined): { text: string; terms: WhenTerm[] } {
  const source = text?.trim() ?? '';
  if (source === '') {
    return { text: '', terms: [] };
  }
  const unique = new Map<string, WhenTerm>();
  for (const part of source.split('&&')) {
    const match = /^\s*(!?)\s*([A-Za-z][A-Za-z0-9_]*)\s*$/.exec(part);
    const context = match?.[2];
    if (match === null || context === undefined) {
      throw new Error(`The when "${text}" isn't contexts joined by &&, each maybe with a !.`);
    }
    const term = { context, negated: match[1] === '!' };
    unique.set(writeTerm(term), term);
  }
  // Sorted by context, so the same terms in any order make the same text.
  const terms = [...unique.values()].sort(compareTerms);
  return { text: terms.map(writeTerm).join(' && '), terms };
}

/** A `when` term as text: `pane` or `!pane`. */
function writeTerm(term: WhenTerm): string {
  return term.negated ? `!${term.context}` : term.context;
}

/** Orders terms by context, then the plain term before the negated one. */
function compareTerms(a: WhenTerm, b: WhenTerm): number {
  if (a.context !== b.context) {
    return a.context < b.context ? -1 : 1;
  }
  return Number(a.negated) - Number(b.negated);
}

/** Runs `read`, adding the command's name to any error it throws. */
function withCommand<T>(command: string, read: () => T): T {
  try {
    return read();
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    throw new Error(`Binding for "${command}": ${message}`, { cause: error });
  }
}
