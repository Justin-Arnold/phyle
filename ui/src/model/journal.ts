// Lines logged to the backend's journal: what `journal_log` is sent. The
// backend writes jobs itself; the interface logs only what it does at once,
// such as a rename.
//
// Text is cleaned before it is sent: control characters become spaces,
// anything that looks like a credential is dropped, and each field is cut to
// the journal's limit in UTF-8 bytes. The backend refuses lines that break
// these rules, so they are kept here rather than left to fail there.

import type { LogLine_Deserialize } from '@/api/bindings';

/** The most UTF-8 bytes each field may hold. */
export const JOURNAL_LIMITS = {
  operation: 96,
  label: 240,
  detail: 4096,
  path: 4096,
} as const;

/** The label used when a line's own can't be kept; the journal needs one. */
export const FALLBACK_LABEL = 'File operation';
/** The operation used when a line's own can't be kept. */
export const FALLBACK_OPERATION = 'operation';

/** Something done at once to log, such as a rename. */
export interface JournalLogLine {
  readonly operation: string;
  readonly label: string;
  readonly detail?: string;
  /** Whether it failed; it's logged as done otherwise. */
  readonly failed?: boolean;
  /** The item it was done to. */
  readonly path?: string | null;
}

/** The line `journal_log` is sent for `line`, cleaned. */
export function journalLogLine(line: JournalLogLine): LogLine_Deserialize {
  const path = journalText(line.path, JOURNAL_LIMITS.path);
  return {
    operation: journalIdentifier(line.operation, JOURNAL_LIMITS.operation, FALLBACK_OPERATION),
    label: journalText(line.label, JOURNAL_LIMITS.label, FALLBACK_LABEL),
    detail: journalText(line.detail, JOURNAL_LIMITS.detail),
    path: path || null,
    failed: line.failed ?? false,
  };
}

/**
 * `value` as a journal identifier: each run of characters other than
 * letters, digits, `_`, `.`, `:` and `-` becomes one `-`, dashes at the ends
 * are dropped, and it is cut to `maxBytes`. `fallback` when nothing is left.
 */
export function journalIdentifier(value: unknown, maxBytes: number, fallback: string): string {
  const text = typeof value === 'string' ? value : '';
  const kept = text
    .trim()
    .replace(/[^a-zA-Z0-9_.:-]+/g, '-')
    .replace(/^-+|-+$/g, '');
  // Every character left is ASCII, so each is one byte.
  return (kept || fallback).slice(0, maxBytes);
}

/**
 * `value` as journal text: control characters become spaces, the ends are
 * trimmed, and it is cut to `maxBytes` of UTF-8 without splitting a
 * character. `fallback` when it isn't a string, is empty, or looks like a
 * credential.
 */
export function journalText(value: unknown, maxBytes: number, fallback = ''): string {
  if (typeof value !== 'string') {
    return fallback;
  }
  const text = wellFormed(value).replace(/\p{Cc}/gu, ' ').trim();
  if (!text || looksLikeCredential(text)) {
    return fallback;
  }
  const cut = truncateUtf8(text, maxBytes).trim();
  // Cutting a URL short can change what its query names, so check again.
  return cut && !looksLikeCredential(cut) ? cut : fallback;
}

/** `text` cut to at most `maxBytes` of UTF-8, never inside a character. */
export function truncateUtf8(text: string, maxBytes: number): string {
  // No UTF-16 unit takes more than three bytes.
  if (text.length * 3 <= maxBytes) {
    return text;
  }
  let bytes = 0;
  let end = 0;
  for (const character of text) {
    const size = utf8Size(character.codePointAt(0) ?? 0);
    if (bytes + size > maxBytes) {
      break;
    }
    bytes += size;
    end += character.length;
  }
  return text.slice(0, end);
}

function utf8Size(codePoint: number): number {
  if (codePoint < 0x80) {
    return 1;
  }
  if (codePoint < 0x800) {
    return 2;
  }
  return codePoint < 0x10000 ? 3 : 4;
}

/** `text` with each unpaired surrogate replaced, since the backend can't read them. */
function wellFormed(text: string): string {
  return text.replace(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g, '�');
}

/** A URL with a password: `scheme://user:password@`. */
const urlWithPassword = /[a-z][a-z0-9+.-]*:\/\/[^\s/?#@]*:[^\s/?#@]+@/i;
/**
 * An HTTP authorization value. `Bearer` takes a token of 16 or more token
 * characters (JWTs and the like); `Basic` takes base64, which has no dots, so
 * a name such as "Basic Income.pdf" isn't one.
 */
const authorizationValue =
  /(?:^|\s)(?:bearer\s+[A-Za-z0-9._~+/-]{16,}=*|basic\s+[A-Za-z0-9+/]{8,}={0,2})(?=$|[\s"',;])/i;
/** A secret given as `name=value` or `name: value`, the name maybe quoted or part of `access_token`. */
const secretAssignment =
  /(?<![a-z0-9])(?:password|passwd|passphrase|secret|token|api[-_ ]?key|access[-_ ]?key|private[-_ ]?key)["']?\s*[:=]\s*\S+/i;
/** The first line of a PEM private key. */
const pemPrivateKey = /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----/;
/** A URL with an authority part, anywhere in the text. */
const urlInText = /[a-z][a-z0-9+.-]*:\/\/\S+/gi;

/**
 * Whether `text` looks like it holds a credential: a URL with a password,
 * an HTTP bearer or basic value, a `password=` or `token:` style
 * assignment, a PEM private key, or a URL whose query names a secret (the
 * backend refuses those too).
 */
export function looksLikeCredential(text: string): boolean {
  return (
    urlWithPassword.test(text) ||
    authorizationValue.test(text) ||
    secretAssignment.test(text) ||
    pemPrivateKey.test(text) ||
    urlCarriesSecret(text)
  );
}

/** Whether the text as a whole, or a URL in it, has a password or a query key naming a secret. */
function urlCarriesSecret(text: string): boolean {
  const candidates = [text, ...(text.match(urlInText) ?? [])];
  return candidates.some((candidate) => {
    let url: URL;
    try {
      url = new URL(candidate);
    } catch {
      return false;
    }
    return url.password !== '' || [...url.searchParams.keys()].some(namesSecret);
  });
}

/**
 * Whether a URL query key names a secret, by the backend's rule: it holds
 * password, passphrase, token or secret, has passwd as a word, is key, sig,
 * authorization or one of a few API key names, or ends in `_key` and isn't a
 * public key. Keys are compared lowercase with other characters as `_`.
 */
function namesSecret(key: string): boolean {
  const snake = key.trim().replace(/[^A-Za-z0-9]/g, '_').toLowerCase();
  const bare = snake.replaceAll('_', '');
  return (
    snake.split('_').includes('passwd') ||
    ['password', 'passphrase', 'token', 'secret'].some((word) => bare.includes(word)) ||
    ['key', 'authorization', 'auth_header', 'server_side_encryption_customer_key_md5', 'sig'].includes(snake) ||
    ['apikey', 'applicationkey', 'privatekey', 'tempurlkey'].includes(bare) ||
    bare.endsWith('customerkey') ||
    snake.includes('private_key') ||
    snake.includes('signature') ||
    (snake.endsWith('_key') && !snake.endsWith('public_key'))
  );
}
