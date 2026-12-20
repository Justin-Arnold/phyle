import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, expect, it } from 'vitest';
import { useSurface } from './surface';
import { useDisk } from './disk';
import { useCollection } from './collection';

beforeEach(() => { setActivePinia(createPinia()); });

it('keeps the scan, last tool and collection when switching back to Files', () => {
  const surface = useSurface();
  const disk = useDisk();
  const list = useCollection();
  surface.showDisk();
  disk.tool = 'Junk Finder';
  disk.scanning = true;
  list.checked.add('/sample');
  list.open = true;
  expect(surface.cleanup).toBe(true);
  surface.showFiles();
  expect([disk.visible, list.open, surface.files]).toEqual([false, false, true]);
  surface.showDisk();
  expect(disk.visible).toBe(true);
  expect(disk.tool).toBe('Junk Finder');
  expect(disk.scanning).toBe(true);
  expect(list.checked.has('/sample')).toBe(true);
});
