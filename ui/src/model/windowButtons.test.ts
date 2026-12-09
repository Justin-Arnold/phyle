import { describe, expect, it } from 'vitest';
import { parseButtonLayout, windowButtons } from './windowButtons';

describe('parseButtonLayout', () => {
  it('reads each side of the colon in order', () => {
    expect(parseButtonLayout('appmenu:close')).toEqual({ left: [], right: ['close'] });
    expect(parseButtonLayout('close,minimize,maximize:')).toEqual({ left: ['close', 'minimize', 'maximize'], right: [] });
    expect(parseButtonLayout('menu:minimize,maximize,close')).toEqual({ left: [], right: ['minimize', 'maximize', 'close'] });
    expect(parseButtonLayout('close:maximize')).toEqual({ left: ['close'], right: ['maximize'] });
  });

  it('puts everything on the left without a colon', () => {
    expect(parseButtonLayout('close,maximize')).toEqual({ left: ['close', 'maximize'], right: [] });
  });

  it('skips other items, blanks and spaces, and keeps a repeated button where it first appears', () => {
    expect(parseButtonLayout(' icon , close :spacer,minimize, close,,bogus')).toEqual({ left: ['close'], right: ['minimize'] });
  });

  it('gives no buttons for an empty layout', () => {
    expect(parseButtonLayout('')).toEqual({ left: [], right: [] });
    expect(parseButtonLayout('appmenu:')).toEqual({ left: [], right: [] });
  });
});

describe('windowButtons', () => {
  it('follows the desktop, with close on the right when it gives no layout', () => {
    expect(windowButtons({ windowButtons: 'desktop', windowControls: 'left' }, 'close,minimize:')).toEqual({
      left: ['close', 'minimize'],
      right: [],
    });
    expect(windowButtons({ windowButtons: 'desktop', windowControls: 'left' }, null)).toEqual({ left: [], right: ['close'] });
  });

  it('puts the chosen buttons on the chosen side, close outermost', () => {
    expect(windowButtons({ windowButtons: 'all', windowControls: 'left' }, 'appmenu:close')).toEqual({
      left: ['close', 'minimize', 'maximize'],
      right: [],
    });
    expect(windowButtons({ windowButtons: 'all', windowControls: 'right' }, null)).toEqual({
      left: [],
      right: ['minimize', 'maximize', 'close'],
    });
    expect(windowButtons({ windowButtons: 'close', windowControls: 'left' }, null)).toEqual({ left: ['close'], right: [] });
  });

  it('draws none when none are wanted', () => {
    expect(windowButtons({ windowButtons: 'none', windowControls: 'right' }, 'appmenu:close')).toEqual({ left: [], right: [] });
  });
});
