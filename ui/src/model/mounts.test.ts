import { describe, expect, it } from 'vitest';
import { driveFor, mountPointOf } from './mounts';

describe('mountPointOf', () => {
  it('finds the mount folder and label under the usual places', () => {
    expect(mountPointOf('/run/media/justin/BACKUP/photos/2026')).toEqual({ folder: '/run/media/justin/BACKUP', label: 'BACKUP' });
    expect(mountPointOf('/media/justin/USB')).toEqual({ folder: '/media/justin/USB', label: 'USB' });
    expect(mountPointOf('/media/USB')).toEqual({ folder: '/media/USB', label: 'USB' });
    expect(mountPointOf('/mnt/data/x')).toEqual({ folder: '/mnt/data', label: 'data' });
  });

  it('is null elsewhere, and for the mount places themselves', () => {
    expect(mountPointOf('/home/justin')).toBeNull();
    expect(mountPointOf('/run/media/justin')).toBeNull();
    expect(mountPointOf('/mnt')).toBeNull();
  });
});

describe('driveFor', () => {
  const backup = { name: 'BACKUP', path: '', isMounted: false };

  it('finds an unmounted drive by the label in the path', () => {
    expect(driveFor('/run/media/justin/BACKUP/photos', [backup])).toBe(backup);
  });

  it('prefers the drive whose last mount folder holds the path', () => {
    const known = { name: 'Other', path: '/run/media/justin/BACKUP', isMounted: false };
    expect(driveFor('/run/media/justin/BACKUP/photos', [backup, known])).toBe(known);
  });

  it('gives nothing when the drive is already mounted, or the label is ambiguous', () => {
    expect(driveFor('/run/media/justin/BACKUP/x', [{ ...backup, path: '/run/media/justin/BACKUP', isMounted: true }])).toBeNull();
    expect(driveFor('/run/media/justin/BACKUP/x', [backup, { ...backup }])).toBeNull();
    expect(driveFor('/home/justin/x', [backup])).toBeNull();
  });
});
