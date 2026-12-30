/** Display only. Never use the escaped label to look up a file. */
export function formatName(name: string): string {
  if (!/^[ ]| $| {2,}|[\\\p{Cf}\p{Cc}␠“”]|[^\S ]/u.test(name)) {
    return name;
  }
  return JSON.stringify(name)
    .slice(1, -1)
    .replace(/[\p{Cf}\p{Cc}␠“”]|[^\S ]/gu, (char) => {
      const code = char.codePointAt(0)!.toString(16);
      return '\\u' + (code.length > 4 ? '{' + code + '}' : code.padStart(4, '0'));
    })
    .replace(/^ +| {2,}| +$/gu, (spaces) => '␠'.repeat(spaces.length));
}

/** Isolate components independently so a right-to-left name cannot reorder a path. */
export function formatPath(path: string): string {
  return path.split('/').map((name) => {
    const visible = formatName(name);
    return /[^\x20-\x7e]/u.test(name) ? '\u2068' + visible + '\u2069' : visible;
  }).join('/');
}

const units = ['KB', 'MB', 'GB', 'TB'];

/** A size for a file list: "940 bytes", "1.5 MB". Nothing for an unknown size. */
export function formatSize(bytes: number | null): string {
  if (bytes === null || !Number.isFinite(bytes) || bytes < 0) {
    return '';
  }
  if (bytes < 1000) {
    return bytes === 1 ? '1 byte' : `${bytes} bytes`;
  }
  let value = bytes / 1000;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = value < 10 ? 1 : 0;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

/** A transfer speed: "45 MB/s". Nothing when it isn't known. */
export function formatSpeed(bytesPerSecond: number | null): string {
  if (bytesPerSecond === null || !Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) {
    return '';
  }
  return `${formatSize(Math.round(bytesPerSecond))}/s`;
}

/** Time left, rounded up: "12 s left", "3 min left", "1 h 5 min left". Nothing when it isn't known. */
export function formatTimeLeft(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) {
    return '';
  }
  if (seconds < 60) {
    return `${Math.max(1, Math.ceil(seconds))} s left`;
  }
  const minutes = Math.ceil(seconds / 60);
  if (minutes < 60) {
    return `${minutes} min left`;
  }
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest === 0 ? `${hours} h left` : `${hours} h ${rest} min left`;
}

export type DateStyle = 'system' | 'iso' | 'european' | 'us' | 'long';

const systemFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const longFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'long', timeStyle: 'short' });
const usFormat = new Intl.DateTimeFormat('en-US', {
  month: '2-digit',
  day: '2-digit',
  year: 'numeric',
  hour: 'numeric',
  minute: '2-digit',
});

const twoDigits = (value: number) => String(value).padStart(2, '0');

/**
 * A modification time, given in whole seconds since 1970 as the backend sends
 * it, in the chosen style: the system's, ISO (2026-12-07 14:05), European
 * (07.12.2026 14:05), US (12/07/2026, 2:05 PM) or long (December 7, 2026 at 2:05 PM).
 */
export function formatModified(seconds: number | null, style: DateStyle = 'system'): string {
  if (seconds === null || !Number.isFinite(seconds)) {
    return '';
  }
  const date = new Date(seconds * 1000);
  const time = `${twoDigits(date.getHours())}:${twoDigits(date.getMinutes())}`;
  switch (style) {
    case 'iso':
      return `${date.getFullYear()}-${twoDigits(date.getMonth() + 1)}-${twoDigits(date.getDate())} ${time}`;
    case 'european':
      return `${twoDigits(date.getDate())}.${twoDigits(date.getMonth() + 1)}.${date.getFullYear()} ${time}`;
    case 'us':
      return usFormat.format(date);
    case 'long':
      return longFormat.format(date);
    case 'system':
      return systemFormat.format(date);
  }
}
