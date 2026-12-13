// What a preview can show for an item, worked out from its kind and the
// extension of its name. WebKitGTK shows these image formats and plays
// these media types through GStreamer; text covers the formats people read
// as text, and the backend's text reader says when a file turns out binary.

import { extensionOf } from './paths';

export type PreviewKind = 'folder' | 'image' | 'video' | 'audio' | 'pdf' | 'text' | 'other';

const IMAGES = new Set(['png', 'jpg', 'jpeg', 'jfif', 'gif', 'webp', 'bmp', 'svg', 'avif', 'ico']);
const VIDEOS = new Set(['mp4', 'm4v', 'mkv', 'webm', 'mov', 'ogv', 'avi']);
const AUDIO = new Set(['mp3', 'm4a', 'aac', 'flac', 'ogg', 'oga', 'opus', 'wav']);
const TEXT = new Set([
  'txt', 'md', 'markdown', 'rst', 'log', 'csv', 'tsv', 'json', 'jsonc', 'json5', 'yaml', 'yml', 'toml', 'ini',
  'conf', 'cfg', 'env', 'properties', 'xml', 'html', 'htm', 'css', 'scss', 'less', 'js', 'mjs', 'cjs', 'ts',
  'tsx', 'jsx', 'vue', 'svelte', 'rs', 'py', 'rb', 'go', 'java', 'kt', 'kts', 'scala', 'c', 'h', 'cc', 'cpp',
  'hpp', 'cs', 'swift', 'dart', 'php', 'pl', 'lua', 'sh', 'bash', 'zsh', 'fish', 'nix', 'sql', 'r', 'ex',
  'exs', 'erl', 'hs', 'ml', 'clj', 'el', 'vim', 'tex', 'bib', 'cmake', 'gradle', 'diff', 'patch', 'srt', 'vtt',
]);
/** Names that are text without an extension. */
const TEXT_NAMES = new Set(['readme', 'license', 'makefile', 'dockerfile', 'containerfile', 'justfile', '.gitignore', '.env']);

export function previewKind(entry: { readonly name: string; readonly kind: string }): PreviewKind {
  if (entry.kind === 'directory') {
    return 'folder';
  }
  const extension = extensionOf(entry.name);
  if (IMAGES.has(extension)) {
    return 'image';
  }
  if (VIDEOS.has(extension)) {
    return 'video';
  }
  if (AUDIO.has(extension)) {
    return 'audio';
  }
  if (extension === 'pdf') {
    return 'pdf';
  }
  if (TEXT.has(extension) || TEXT_NAMES.has(entry.name.toLowerCase())) {
    return 'text';
  }
  return 'other';
}

/** The highlight.js language for a text file's extension, or null to show it plain. */
export function textLanguage(name: string): string | null {
  const extension = extensionOf(name);
  const languages: Record<string, string> = {
    md: 'markdown', markdown: 'markdown', json: 'json', jsonc: 'json', json5: 'json', yaml: 'yaml', yml: 'yaml',
    toml: 'ini', ini: 'ini', conf: 'ini', cfg: 'ini', properties: 'properties', xml: 'xml', html: 'xml', htm: 'xml',
    svg: 'xml', vue: 'xml', css: 'css', scss: 'scss', less: 'less', js: 'javascript', mjs: 'javascript',
    cjs: 'javascript', jsx: 'javascript', ts: 'typescript', tsx: 'typescript', rs: 'rust', py: 'python',
    rb: 'ruby', go: 'go', java: 'java', kt: 'kotlin', kts: 'kotlin', scala: 'scala', c: 'c', h: 'c', cc: 'cpp',
    cpp: 'cpp', hpp: 'cpp', cs: 'csharp', swift: 'swift', dart: 'dart', php: 'php', pl: 'perl', lua: 'lua',
    sh: 'bash', bash: 'bash', zsh: 'bash', fish: 'bash', nix: 'nix', sql: 'sql', r: 'r', ex: 'elixir',
    exs: 'elixir', erl: 'erlang', hs: 'haskell', ml: 'ocaml', clj: 'clojure', el: 'lisp', vim: 'vim',
    tex: 'latex', cmake: 'cmake', gradle: 'gradle', diff: 'diff', patch: 'diff',
  };
  const name_ = name.toLowerCase();
  if (name_ === 'makefile') {
    return 'makefile';
  }
  if (name_ === 'dockerfile' || name_ === 'containerfile') {
    return 'dockerfile';
  }
  return languages[extension] ?? null;
}
