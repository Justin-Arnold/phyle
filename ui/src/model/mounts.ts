// Where removable drives get mounted, so a folder that's missing because its
// drive isn't mounted can be found again: `/run/media/<user>/<label>`,
// `/media/<user>/<label>` or `/media/<label>`, and `/mnt/<label>`.

import { isSameOrInside } from './paths';

/** A drive as far as finding it goes: its label, and where it's mounted, if anywhere. */
export interface MountableDrive {
  readonly name: string;
  readonly path: string;
  readonly isMounted: boolean;
}

/**
 * The mount folder `path` lies in, and the drive label it's named for; null
 * when `path` isn't under a place drives are mounted.
 */
export function mountPointOf(path: string): { readonly folder: string; readonly label: string } | null {
  const parts = path.split('/').filter(Boolean);
  const [top, second, third, fourth] = parts;
  if (top === 'run' && second === 'media' && third && fourth) {
    return { folder: `/run/media/${third}/${fourth}`, label: fourth };
  }
  if (top === 'media' && second) {
    // `/media/<user>/<label>` on most systems, `/media/<label>` on some.
    return third
      ? { folder: `/media/${second}/${third}`, label: third }
      : { folder: `/media/${second}`, label: second };
  }
  if (top === 'mnt' && second) {
    return { folder: `/mnt/${second}`, label: second };
  }
  return null;
}

/**
 * The unmounted drive that `path` most likely lives on: one whose last mount
 * folder holds `path`, else one whose label names its mount folder. Null when
 * none fits, or the drive that fits is already mounted.
 */
export function driveFor<Drive extends MountableDrive>(path: string, drives: readonly Drive[]): Drive | null {
  const byFolder = drives.find((drive) => drive.path !== '' && isSameOrInside(path, drive.path));
  if (byFolder) {
    return byFolder.isMounted ? null : byFolder;
  }
  const mount = mountPointOf(path);
  if (mount === null) {
    return null;
  }
  const byLabel = drives.filter((drive) => !drive.isMounted && drive.name === mount.label);
  // Two unmounted drives with the same label can't be told apart.
  return byLabel.length === 1 ? (byLabel[0] ?? null) : null;
}
