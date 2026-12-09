import { describe, expect, it } from 'vitest';
import { canDropInto, dropMode, passedDragThreshold } from './drop';

describe('canDropInto', () => {
  const dragged = ['/home/j/a.txt', '/home/j/photos'];

  it('accepts another folder', () => {
    expect(canDropInto('/home/j/docs', dragged)).toBe(true);
    expect(canDropInto('/tmp', dragged)).toBe(true);
  });

  it('refuses a dragged folder and anything inside it', () => {
    expect(canDropInto('/home/j/photos', dragged)).toBe(false);
    expect(canDropInto('/home/j/photos/2026', dragged)).toBe(false);
  });

  it('refuses the folder every item is already in', () => {
    expect(canDropInto('/home/j', dragged)).toBe(false);
    expect(canDropInto('/home/j', ['/home/j/a.txt', '/home/k/b.txt'])).toBe(true);
  });

  it('does not mistake a similar name for a parent', () => {
    expect(canDropInto('/home/j/photos-old', dragged)).toBe(true);
  });

  it('refuses an empty drag or an empty target', () => {
    expect(canDropInto('/tmp', [])).toBe(false);
    expect(canDropInto('', dragged)).toBe(false);
  });
});

describe('dropMode', () => {
  const none = { ctrl: false, alt: false, shift: false };

  it('moves on one device and copies across devices by default', () => {
    expect(dropMode(none, true)).toBe('move');
    expect(dropMode(none, false)).toBe('copy');
  });

  it('lets Ctrl or Alt force a copy and Shift force a move', () => {
    expect(dropMode({ ...none, ctrl: true }, true)).toBe('copy');
    expect(dropMode({ ...none, alt: true }, true)).toBe('copy');
    expect(dropMode({ ...none, shift: true }, false)).toBe('move');
  });
});

describe('passedDragThreshold', () => {
  it('needs the pointer to travel a few pixels', () => {
    expect(passedDragThreshold(10, 10, 12, 13)).toBe(false);
    expect(passedDragThreshold(10, 10, 14, 13)).toBe(true);
  });
});
