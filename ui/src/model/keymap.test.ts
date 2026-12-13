import { describe, expect, it } from 'vitest';
import {
  chordFromEvent,
  createKeymap,
  formatChord,
  keysFor,
  parseChord,
  resolve,
  type Binding,
  type KeyEventLike,
} from './keymap';

function press(key: string, code: string, held: Partial<KeyEventLike> = {}): KeyEventLike {
  return { key, code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...held };
}

function label(event: KeyEventLike): string | null {
  const chord = chordFromEvent(event);
  return chord === null ? null : formatChord(chord);
}

function contexts(...names: string[]): ReadonlySet<string> {
  return new Set(names);
}

describe('parseChord and formatChord', () => {
  it.each(['Ctrl+Shift+P', 'F5', 'Alt+ArrowLeft', 'Ctrl+.', 'Shift+F10', 'Ctrl+`', 'Ctrl++', 'Num+', 'Ctrl+Num.', 'Space', '?'])(
    'reads and writes %s',
    (text) => {
      expect(formatChord(parseChord(text))).toBe(text);
    },
  );

  it('reads the modifiers and key', () => {
    expect(parseChord('Ctrl+Alt+Shift+Meta+K')).toEqual({ ctrl: true, alt: true, shift: true, meta: true, key: 'K' });
    expect(parseChord('F5')).toEqual({ ctrl: false, alt: false, shift: false, meta: false, key: 'F5' });
  });

  it('normalises case, modifier order and spelling', () => {
    expect(formatChord(parseChord('shift+ctrl+p'))).toBe('Ctrl+Shift+P');
    expect(formatChord(parseChord('meta+shift+alt+control+x'))).toBe('Ctrl+Alt+Shift+Meta+X');
    expect(formatChord(parseChord('Super+arrowleft'))).toBe('Meta+ArrowLeft');
    expect(formatChord(parseChord('  alt+left '))).toBe('Alt+ArrowLeft');
    expect(formatChord(parseChord('esc'))).toBe('Escape');
    expect(formatChord(parseChord('Shift+Del'))).toBe('Shift+Delete');
    expect(formatChord(parseChord('f12'))).toBe('F12');
    expect(formatChord(parseChord('num/'))).toBe('Num/');
  });

  it('writes Linux labels, never Mac glyphs', () => {
    const written = formatChord(parseChord('Meta+Alt+Shift+Ctrl+Enter'));
    expect(written).toBe('Ctrl+Alt+Shift+Meta+Enter');
    expect(written).not.toMatch(/[⌘⌥⇧⌃]/);
  });

  it.each([
    ['', 'empty'],
    ['   ', 'blank'],
    ['Ctrl+', 'a modifier with no key'],
    ['Shift', 'a bare modifier'],
    ['Ctrl+Shift', 'only modifiers'],
    ['Ctrl+Ctrl+A', 'a repeated modifier'],
    ['Hyper+A', 'an unknown modifier'],
    ['A+B', 'two keys'],
    ['Foo', 'an unknown key'],
    ['F25', 'a function key past F24'],
    ['Ctrl+ P', 'a space inside'],
    ['Shift+/', 'Shift with a character that has no capital'],
    ['Shift+1', 'Shift with a digit'],
  ])('throws on %j (%s)', (text) => {
    expect(() => parseChord(text)).toThrow();
  });
});

describe('chordFromEvent', () => {
  it('makes letters capitals, with or without Shift', () => {
    expect(label(press('p', 'KeyP'))).toBe('P');
    expect(label(press('P', 'KeyP', { shiftKey: true }))).toBe('Shift+P');
    expect(label(press('P', 'KeyP', { ctrlKey: true, shiftKey: true }))).toBe('Ctrl+Shift+P');
  });

  it('treats Caps Lock letters like plain ones', () => {
    expect(label(press('P', 'KeyP'))).toBe('P');
  });

  it('writes modifiers in order', () => {
    expect(label(press('k', 'KeyK', { metaKey: true, shiftKey: true, altKey: true, ctrlKey: true }))).toBe(
      'Ctrl+Alt+Shift+Meta+K',
    );
  });

  it('reads named keys', () => {
    expect(label(press('F5', 'F5'))).toBe('F5');
    expect(label(press('F10', 'F10', { shiftKey: true }))).toBe('Shift+F10');
    expect(label(press('ArrowLeft', 'ArrowLeft', { altKey: true }))).toBe('Alt+ArrowLeft');
    expect(label(press('Enter', 'NumpadEnter'))).toBe('Enter');
    expect(label(press(' ', 'Space', { shiftKey: true }))).toBe('Shift+Space');
  });

  it('reads punctuation', () => {
    expect(label(press('.', 'Period', { ctrlKey: true }))).toBe('Ctrl+.');
    expect(label(press('`', 'Backquote', { ctrlKey: true }))).toBe('Ctrl+`');
  });

  it('drops Shift from characters that have no capital', () => {
    expect(label(press('?', 'Slash', { shiftKey: true }))).toBe('?');
    expect(label(press('+', 'Equal', { ctrlKey: true, shiftKey: true }))).toBe('Ctrl++');
  });

  it('tells the numpad operators from the main keyboard', () => {
    expect(label(press('+', 'NumpadAdd'))).toBe('Num+');
    expect(label(press('-', 'NumpadSubtract'))).toBe('Num-');
    expect(label(press('*', 'NumpadMultiply'))).toBe('Num*');
    expect(label(press('/', 'NumpadDivide'))).toBe('Num/');
    expect(label(press('.', 'NumpadDecimal'))).toBe('Num.');
    expect(label(press(',', 'NumpadDecimal'))).toBe('Num.');
    expect(label(press('-', 'Minus'))).toBe('-');
    expect(label(press('/', 'Slash'))).toBe('/');
    expect(label(press('*', 'Digit8', { shiftKey: true }))).toBe('*');
  });

  it('keeps Shift on numpad operators', () => {
    expect(label(press('+', 'NumpadAdd', { shiftKey: true }))).toBe('Shift+Num+');
  });

  it('reads the numpad decimal key as Delete with Num Lock off', () => {
    expect(label(press('Delete', 'NumpadDecimal'))).toBe('Delete');
  });

  it('matches parseChord for the same key', () => {
    expect(chordFromEvent(press('p', 'KeyP', { ctrlKey: true, shiftKey: true }))).toEqual(parseChord('Ctrl+Shift+P'));
    expect(chordFromEvent(press('+', 'NumpadAdd'))).toEqual(parseChord('Num+'));
  });

  it.each(['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'CapsLock'])('gives null for a bare %s press', (key) => {
    expect(chordFromEvent(press(key, `${key}Left`, { shiftKey: key === 'Shift', ctrlKey: key === 'Control' }))).toBeNull();
  });

  it('gives null for dead, unidentified and composing keys', () => {
    expect(chordFromEvent(press('Dead', 'BracketLeft'))).toBeNull();
    expect(chordFromEvent(press('Unidentified', ''))).toBeNull();
    expect(chordFromEvent(press('Process', 'KeyA'))).toBeNull();
    expect(chordFromEvent({ ...press('a', 'KeyA'), isComposing: true })).toBeNull();
  });

  it('gives the Latin letter for a non-Latin layout with Ctrl held', () => {
    expect(label(press('с', 'KeyC', { ctrlKey: true }))).toBe('Ctrl+C');
    expect(label(press('с', 'KeyC'))).toBe('С');
  });

  it('keeps the character for punctuation on a letter key', () => {
    expect(label(press(',', 'KeyM', { ctrlKey: true }))).toBe('Ctrl+,');
  });
});

describe('createKeymap and resolve', () => {
  const bindings: readonly Binding[] = [
    { command: 'palette.open', keys: ['Ctrl+Shift+P'] },
    { command: 'pane.refresh', keys: ['F5', 'Ctrl+R'], when: 'pane' },
    { command: 'pane.back', keys: ['Alt+ArrowLeft', 'Backspace'], when: 'pane && !input' },
    { command: 'input.deleteBack', keys: ['Backspace'], when: 'input' },
    { command: 'dialog.close', keys: ['Escape'], when: 'dialog' },
    { command: 'pane.clearSelection', keys: ['Escape'], when: 'pane && !dialog' },
    { command: 'quickLook.close', keys: ['Escape'], when: 'quickLook' },
    { command: 'pane.selectGroup', keys: ['Num+'], when: 'pane' },
    { command: 'pane.toggleHidden', keys: ['Ctrl+.'], when: 'pane' },
  ];
  const { keymap, conflicts } = createKeymap(bindings);

  function run(chord: string, ...active: string[]): string | null {
    return resolve(keymap, parseChord(chord), contexts(...active));
  }

  it('resolves a binding with no when anywhere', () => {
    expect(run('Ctrl+Shift+P')).toBe('palette.open');
    expect(run('Ctrl+Shift+P', 'dialog', 'input')).toBe('palette.open');
  });

  it('resolves only in the contexts a when names', () => {
    expect(run('F5', 'pane')).toBe('pane.refresh');
    expect(run('F5')).toBeNull();
    expect(run('Ctrl+R', 'pane')).toBe('pane.refresh');
  });

  it('honours negated contexts', () => {
    expect(run('Alt+ArrowLeft', 'pane')).toBe('pane.back');
    expect(run('Alt+ArrowLeft', 'pane', 'input')).toBeNull();
  });

  it('picks the binding whose when matches', () => {
    expect(run('Backspace', 'pane')).toBe('pane.back');
    expect(run('Backspace', 'pane', 'input')).toBe('input.deleteBack');
  });

  it('prefers the more specific when, wherever it comes', () => {
    expect(run('Escape', 'pane')).toBe('pane.clearSelection');
    expect(run('Escape', 'pane', 'dialog')).toBe('dialog.close');
    const reversed = createKeymap([
      { command: 'specific', keys: ['F2'], when: 'pane && !input' },
      { command: 'general', keys: ['F2'], when: 'pane' },
    ]).keymap;
    expect(resolve(reversed, parseChord('F2'), contexts('pane'))).toBe('specific');
  });

  it('prefers the later binding when both are as specific', () => {
    expect(run('Escape', 'dialog', 'quickLook')).toBe('quickLook.close');
  });

  it('returns null for an unbound chord', () => {
    expect(run('Ctrl+Q', 'pane')).toBeNull();
  });

  it('resolves chords from key presses', () => {
    const chord = chordFromEvent(press('+', 'NumpadAdd'));
    expect(chord && resolve(keymap, chord, contexts('pane'))).toBe('pane.selectGroup');
    const mainPlus = chordFromEvent(press('+', 'Equal', { shiftKey: true }));
    expect(mainPlus && resolve(keymap, mainPlus, contexts('pane'))).toBeNull();
  });

  it('reports no conflicts for distinct whens', () => {
    expect(conflicts).toEqual([]);
  });

  it('reports bindings of a chord with the same when, in any order of terms', () => {
    const created = createKeymap([
      { command: 'first', keys: ['Ctrl+D'], when: 'pane && !dialog' },
      { command: 'other', keys: ['Ctrl+D'], when: 'pane' },
      { command: 'second', keys: ['ctrl+d'], when: '!dialog&&pane' },
      { command: 'everywhere', keys: ['F1'] },
      { command: 'alsoEverywhere', keys: ['F1'], when: '  ' },
    ]);
    expect(created.conflicts).toEqual([
      { chord: 'Ctrl+D', when: '!dialog && pane', commands: ['first', 'second'] },
      { chord: 'F1', when: '', commands: ['everywhere', 'alsoEverywhere'] },
    ]);
    expect(resolve(created.keymap, parseChord('Ctrl+D'), contexts('pane'))).toBe('second');
    expect(resolve(created.keymap, parseChord('F1'), contexts())).toBe('alsoEverywhere');
  });

  it('counts a repeated term once', () => {
    const created = createKeymap([
      { command: 'twice', keys: ['F3'], when: 'pane && pane' },
      { command: 'once', keys: ['F3'], when: 'pane' },
    ]);
    expect(created.conflicts).toHaveLength(1);
    expect(resolve(created.keymap, parseChord('F3'), contexts('pane'))).toBe('once');
  });

  it.each(['pane ||  input', '!!pane', 'pane &&', '&& pane', 'pane & input', 'pane input', '(pane)', 'quick-look'])(
    'throws on the when %j, naming the command',
    (when) => {
      expect(() => createKeymap([{ command: 'broken', keys: ['F4'], when }])).toThrow(/"broken"/);
    },
  );

  it('throws on a chord it cannot read, naming the command', () => {
    expect(() => createKeymap([{ command: 'broken', keys: ['Ctrl+Nope'] }])).toThrow(/"broken".*Ctrl\+Nope/);
  });
});

describe('keysFor', () => {
  const { keymap } = createKeymap([
    { command: 'pane.refresh', keys: ['F5', 'ctrl+r'], when: 'pane' },
    { command: 'pane.refresh', keys: ['Ctrl+R', 'Shift+F5'], when: 'dialog' },
    { command: 'palette.open', keys: ['Shift+Ctrl+P'] },
  ]);

  it('lists the labels in binding order, once each', () => {
    expect(keysFor(keymap, 'pane.refresh')).toEqual(['F5', 'Ctrl+R', 'Shift+F5']);
    expect(keysFor(keymap, 'palette.open')).toEqual(['Ctrl+Shift+P']);
  });

  it('lists nothing for an unbound command', () => {
    expect(keysFor(keymap, 'nothing')).toEqual([]);
  });
});
