import { describe, expect, it } from 'vitest';
import { formatModified, formatName, formatPath, formatSize, formatSpeed, formatTimeLeft } from './format';

describe('filename labels', () => {
  it('marks only ambiguous spaces and distinguishes literal markers and escapes', () => {
    expect(formatName('my file.txt')).toBe('my file.txt');
    expect(formatName(' my  file.txt ')).toBe('␠my␠␠file.txt␠');
    expect(formatName('my␠␠file.txt')).toBe('my\\u2420\\u2420file.txt');
    expect(formatName('file\\n')).not.toBe(formatName('file\n'));
  });

  it('keeps the order of folders with mixed writing directions and exposes trailing spaces', () => {
    expect(formatPath('/2026/שלום/report.txt')).toBe('/2026/\u2068שלום\u2069/report.txt');
    expect(formatPath('/שלום/2026/report.txt')).toBe('/\u2068שלום\u2069/2026/report.txt');
    expect(formatPath('/data /notes')).toBe('/data␠/notes');
  });
});

describe('formatSize', () => {
  it('writes small sizes in bytes', () => {
    expect(formatSize(0)).toBe('0 bytes');
    expect(formatSize(1)).toBe('1 byte');
    expect(formatSize(999)).toBe('999 bytes');
  });

  it('uses one decimal below ten and a point, not a comma', () => {
    expect(formatSize(1_500)).toBe('1.5 KB');
    expect(formatSize(1_500_000)).toBe('1.5 MB');
    expect(formatSize(15_000_000)).toBe('15 MB');
    expect(formatSize(2_000_000_000_000)).toBe('2.0 TB');
  });

  it('writes nothing for an unknown size', () => {
    expect(formatSize(null)).toBe('');
    expect(formatSize(-1)).toBe('');
    expect(formatSize(Number.NaN)).toBe('');
  });
});

describe('formatModified', () => {
  it('reads seconds, not milliseconds', () => {
    const text = formatModified(1_767_225_600);
    expect(text).toMatch(/2026|2025/);
  });

  it('writes nothing for an unknown time', () => {
    expect(formatModified(null)).toBe('');
  });

  it('writes the ISO and European styles the same everywhere', () => {
    // Noon on 2026-12-07 in local time, so the date can't shift with the zone.
    const noon = new Date(2026, 11, 7, 12, 5).getTime() / 1000;
    expect(formatModified(noon, 'iso')).toBe('2026-12-07 12:05');
    expect(formatModified(noon, 'european')).toBe('07.12.2026 12:05');
    expect(formatModified(noon, 'us')).toMatch(/12\/07\/2026/);
    expect(formatModified(noon, 'long')).toMatch(/2026/);
  });
});

describe('formatSpeed', () => {
  it('writes a speed in the size units', () => {
    expect(formatSpeed(45_200_000)).toBe('45 MB/s');
    expect(formatSpeed(800)).toBe('800 bytes/s');
  });

  it('writes nothing for an unknown or stopped speed', () => {
    expect(formatSpeed(null)).toBe('');
    expect(formatSpeed(0)).toBe('');
    expect(formatSpeed(Number.NaN)).toBe('');
  });
});

describe('formatTimeLeft', () => {
  it('rounds up, so the last seconds never read as nothing left', () => {
    expect(formatTimeLeft(0.2)).toBe('1 s left');
    expect(formatTimeLeft(59.1)).toBe('60 s left');
    expect(formatTimeLeft(61)).toBe('2 min left');
  });

  it('writes hours with the minutes left over', () => {
    expect(formatTimeLeft(3600)).toBe('1 h left');
    expect(formatTimeLeft(3900)).toBe('1 h 5 min left');
  });

  it('writes nothing when it is not known', () => {
    expect(formatTimeLeft(null)).toBe('');
    expect(formatTimeLeft(-1)).toBe('');
  });
});
