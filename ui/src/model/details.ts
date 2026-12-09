// Words for the details the preview panel shows about an item: its type,
// an image's shape, a recording's length, how many lines a text has.

import { extensionOf } from './paths';
import { previewKind } from './previewKind';

const KIND_WORDS = { image: 'image', video: 'video', audio: 'audio', pdf: 'PDF document', text: 'text' } as const;

/** "Folder", "PNG image", "Markdown text", "ZIP file", "File". */
export function typeLabel(entry: { readonly name: string; readonly kind: string; readonly isSymlink?: boolean }): string {
  if (entry.kind === 'directory') {
    return entry.isSymlink ? 'Link to a folder' : 'Folder';
  }
  if (entry.kind === 'symlink') {
    return 'Link';
  }
  const extension = extensionOf(entry.name).toUpperCase();
  const kind = previewKind(entry);
  if (kind === 'pdf') {
    return KIND_WORDS.pdf;
  }
  if (kind === 'image' || kind === 'video' || kind === 'audio' || kind === 'text') {
    return extension ? `${extension} ${KIND_WORDS[kind]}` : `${KIND_WORDS[kind][0]?.toUpperCase()}${KIND_WORDS[kind].slice(1)}`;
  }
  return extension ? `${extension} file` : 'File';
}

function divisor(a: number, b: number): number {
  return b === 0 ? a : divisor(b, a % b);
}

/** "1920 × 1080 (16:9, 2.1 MP)"; the ratio only when it reduces to small numbers. */
export function imageShape(width: number, height: number): string {
  if (width <= 0 || height <= 0) {
    return '';
  }
  const common = divisor(width, height);
  const ratioW = width / common;
  const ratioH = height / common;
  const ratio = ratioW <= 32 && ratioH <= 32 ? `${ratioW}:${ratioH}` : `${(width / height).toFixed(2)}:1`;
  const megapixels = (width * height) / 1_000_000;
  const mp = megapixels >= 0.1 ? `, ${megapixels.toFixed(1)} MP` : '';
  return `${width} × ${height} (${ratio}${mp})`;
}

/** "0:42", "12:05", "1:02:09". Nothing for an unknown or endless length. */
export function formatDuration(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) {
    return '';
  }
  const whole = Math.round(seconds);
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  const rest = String(whole % 60).padStart(2, '0');
  return hours > 0 ? `${hours}:${String(minutes).padStart(2, '0')}:${rest}` : `${minutes}:${rest}`;
}

/** How many lines a text has; a last line without a newline counts too. */
export function lineCount(text: string): number {
  if (text === '') {
    return 0;
  }
  let lines = 1;
  for (let at = text.indexOf('\n'); at !== -1; at = text.indexOf('\n', at + 1)) {
    lines += 1;
  }
  return text.endsWith('\n') ? lines - 1 : lines;
}
