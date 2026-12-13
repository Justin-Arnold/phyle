import { beforeEach, describe, expect, it, vi } from 'vitest';

// The backend's answers, held until a test gives them, by the folder asked about.
const backend = vi.hoisted(() => ({
  asked: [] as [readonly string[], string][],
  answers: new Map<string, (sameDevice: boolean) => void>(),
}));

vi.mock('@/api/bindings', () => ({
  commands: {
    pathsSameDevice: (paths: string[], folder: string) => {
      backend.asked.push([paths, folder]);
      return new Promise<boolean>((resolve) => backend.answers.set(folder, resolve));
    },
  },
}));
vi.mock('@/api/call', () => ({ call: (value: unknown) => value }));

const { activeDrag, dragMode } = await import('./drag');

const none = { ctrl: false, alt: false, shift: false };
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A drag of `paths` over `folder`, as the list starts one. */
function dragging(paths: readonly string[], folder: string): void {
  activeDrag.value = { paths, source: 'left', x: 0, y: 0, target: { pane: 'right', folder, label: folder }, mode: dragMode(paths, folder, none) };
}

beforeEach(() => {
  backend.asked.length = 0;
  backend.answers.clear();
  activeDrag.value = null;
});

describe('a plain drag', () => {
  it('moves within one share of a server once the backend says so', async () => {
    const paths = ['remote://nas/Media/film.mkv'];
    const folder = 'remote://nas/Media/sub';
    dragging(paths, folder);

    expect(activeDrag.value?.mode).toBe('copy');
    expect(backend.asked).toEqual([[paths, folder]]);
    backend.answers.get(folder)?.(true);
    await settled();

    expect(activeDrag.value?.mode).toBe('move');
    expect(dragMode(paths, folder, none)).toBe('move');
    expect(dragMode(paths, folder, { ...none, ctrl: true })).toBe('copy');
    expect(backend.asked).toHaveLength(1);
  });

  it('copies between shares, and Shift still moves', async () => {
    const paths = ['remote://nas/Media/film.mkv'];
    const folder = 'remote://nas/Backup';
    dragging(paths, folder);
    backend.answers.get(folder)?.(false);
    await settled();

    expect(activeDrag.value?.mode).toBe('copy');
    expect(dragMode(paths, folder, { ...none, shift: true })).toBe('move');
  });

  it('moves local items until the backend answers, then follows it', async () => {
    const paths = ['/home/test/a.txt'];
    const folder = '/mnt/usb';
    dragging(paths, folder);

    expect(activeDrag.value?.mode).toBe('move');
    backend.answers.get(folder)?.(false);
    await settled();
    expect(activeDrag.value?.mode).toBe('copy');
  });
});
