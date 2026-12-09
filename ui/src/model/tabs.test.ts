import { describe, expect, it } from 'vitest';
import {
  TAB_LIMIT,
  activateTab,
  addTab,
  closeOtherTabs,
  closeTab,
  cycleTab,
  moveTab,
  otherTabs,
  singleTab,
  type TabOrder,
} from './tabs';

const order = (ids: string[], active: string): TabOrder => ({ ids, active });

describe('addTab', () => {
  it('adds after the active tab and shows it', () => {
    expect(addTab(order(['a', 'b', 'c'], 'a'), 'x')).toEqual(order(['a', 'x', 'b', 'c'], 'x'));
  });

  it('can add after another tab, at a position, or without showing it', () => {
    expect(addTab(order(['a', 'b'], 'a'), 'x', { after: 'b' })).toEqual(order(['a', 'b', 'x'], 'x'));
    expect(addTab(order(['a', 'b'], 'a'), 'x', { at: 0 })).toEqual(order(['x', 'a', 'b'], 'x'));
    expect(addTab(order(['a', 'b'], 'a'), 'x', { activate: false })).toEqual(order(['a', 'x', 'b'], 'a'));
  });

  it('leaves a full pane and a repeated id alone', () => {
    const full = order(Array.from({ length: TAB_LIMIT }, (_, index) => `t${index}`), 't0');
    expect(addTab(full, 'x')).toBe(full);
    const two = order(['a', 'b'], 'a');
    expect(addTab(two, 'b')).toBe(two);
  });
});

describe('closeTab', () => {
  it('never closes the last tab', () => {
    expect(closeTab(singleTab('a'), 'a')).toBeNull();
  });

  it('shows the tab to the right of the one closed, or the left at the end', () => {
    expect(closeTab(order(['a', 'b', 'c'], 'b'), 'b')).toEqual(order(['a', 'c'], 'c'));
    expect(closeTab(order(['a', 'b', 'c'], 'c'), 'c')).toEqual(order(['a', 'b'], 'b'));
  });

  it('keeps the shown tab when another closes', () => {
    expect(closeTab(order(['a', 'b', 'c'], 'a'), 'c')).toEqual(order(['a', 'b'], 'a'));
  });

  it('ignores an unknown tab', () => {
    const tabs = order(['a', 'b'], 'a');
    expect(closeTab(tabs, 'z')).toBe(tabs);
  });
});

describe('moving between tabs', () => {
  it('cycles both ways and wraps', () => {
    const tabs = order(['a', 'b', 'c'], 'c');
    expect(cycleTab(tabs, 1).active).toBe('a');
    expect(cycleTab(tabs, -1).active).toBe('b');
    expect(cycleTab(singleTab('a'), 1)).toEqual(singleTab('a'));
  });

  it('activates only tabs it has', () => {
    const tabs = order(['a', 'b'], 'a');
    expect(activateTab(tabs, 'b').active).toBe('b');
    expect(activateTab(tabs, 'z')).toBe(tabs);
    expect(activateTab(tabs, 'a')).toBe(tabs);
  });
});

describe('moveTab', () => {
  it('reorders, clamping the position', () => {
    expect(moveTab(order(['a', 'b', 'c'], 'a'), 'a', 2).ids).toEqual(['b', 'c', 'a']);
    expect(moveTab(order(['a', 'b', 'c'], 'a'), 'c', -5).ids).toEqual(['c', 'a', 'b']);
  });

  it('leaves the order when nothing moves', () => {
    const tabs = order(['a', 'b'], 'a');
    expect(moveTab(tabs, 'a', 0)).toBe(tabs);
    expect(moveTab(tabs, 'z', 1)).toBe(tabs);
  });
});

describe('closeOtherTabs', () => {
  it('keeps and shows one tab', () => {
    const tabs = order(['a', 'b', 'c'], 'a');
    expect(closeOtherTabs(tabs, 'b')).toEqual(singleTab('b'));
    expect(otherTabs(tabs, 'b')).toEqual(['a', 'c']);
  });
});
