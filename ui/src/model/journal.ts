// Jobs to and from the backend's journal: what `journal_put` is sent and
// what `journal_list` returns. Entries keep the shape earlier versions of
// Phyle wrote, so their entries still read:
//
// - A job's entry has the payload `{ kind: 'queue', path? }`, where `path`
//   is the item being worked on, and its counts in `progress`.
// - A finished operation's log line has the payload `{ kind: 'log', path? }`
//   and an empty `progress`. Only finished statuses are logged.
//
// Text is cleaned before it is sent: control characters become spaces,
// anything that looks like a credential is dropped, and each field is cut to
// the journal's limit in UTF-8 bytes. The backend refuses entries that break
// these rules, so they are kept here rather than left to fail there.

import {
  currentFraction,
  emptyProgress,
  isFinished,
  isJobStatus,
  jobFraction,
  type Job,
  type JobStatus,
} from './jobs';

/** The most UTF-8 bytes each field may hold. */
export const JOURNAL_LIMITS = {
  id: 160,
  operation: 96,
  label: 240,
  detail: 4096,
  path: 4096,
} as const;

/** The label used when a job's own can't be kept; the journal needs one. */
export const FALLBACK_LABEL = 'File operation';
/** The operation used when a job's own can't be kept. */
export const FALLBACK_OPERATION = 'operation';

export type JournalPayload = { kind: 'queue' | 'log'; path?: string };

/** A job's counts as its journal entry holds them. Fractions are 0 to 1, or null when unknown. */
export type JournalProgress = {
  progress: number | null;
  currentProgress: number | null;
  processedBytes: number;
  totalBytes: number;
  processedEntries: number;
  totalEntries: number;
  currentBytes: number;
  currentTotalBytes: number;
};

/** What `journal_put` is sent (a `JournalUpdate`), with every field filled in. */
export type JournalPut = {
  id: string;
  operation: string;
  label: string;
  detail: string;
  status: JobStatus;
  payload: JournalPayload;
  /** The counts for a job; empty for a log line. */
  progress: JournalProgress | Record<string, never>;
  createdAt: number;
  updatedAt: number;
  finishedAt: number | null;
};

/** A finished operation to log, such as a rename. */
export interface JournalLogLine {
  readonly id: string;
  readonly operation: string;
  readonly label: string;
  readonly detail?: string;
  readonly status: JobStatus;
  /** The item the operation worked on. */
  readonly path?: string | null;
  readonly createdAt?: number;
}

/**
 * The time to stamp the next write for an id with: `now`, or one more than
 * the previous write's time if that isn't earlier, so an id's times never go
 * back. The backend ignores a write older than the one it holds.
 */
export function nextJournalTime(previous: number | null | undefined, now: number): number {
  const at = timestamp(now) ?? 0;
  const last = timestamp(previous);
  return last === null ? at : Math.max(at, last + 1);
}

/**
 * The journal entry for `job` at `now`. `previous` is the time of the last
 * write for this job, if any.
 */
export function journalQueueUpdate(job: Job, now: number, previous?: number | null): JournalPut {
  const counts = job.progress;
  return {
    ...commonFields(job, now, previous),
    payload: withPath('queue', counts.currentPath),
    progress: {
      progress: fractionValue(jobFraction(job)),
      currentProgress: fractionValue(currentFraction(job)),
      processedBytes: count(counts.processedBytes),
      totalBytes: count(counts.totalBytes),
      processedEntries: count(counts.processedEntries),
      totalEntries: count(counts.totalEntries),
      currentBytes: count(counts.currentBytes),
      currentTotalBytes: count(counts.currentTotalBytes),
    },
  };
}

/**
 * The journal log line for a finished operation at `now`, or null when its
 * status isn't a finished one. `previous` is as for `journalQueueUpdate`.
 */
export function journalLogUpdate(
  line: JournalLogLine,
  now: number,
  previous?: number | null,
): JournalPut | null {
  if (!isFinished(line.status)) {
    return null;
  }
  return {
    ...commonFields(line, now, previous),
    payload: withPath('log', line.path),
    progress: {},
  };
}

/** The fields every entry has, cleaned and stamped. */
function commonFields(
  source: {
    readonly id: string;
    readonly operation: string;
    readonly label: string;
    readonly detail?: string;
    readonly status: JobStatus;
    readonly createdAt?: number;
  },
  now: number,
  previous: number | null | undefined,
) {
  const stamp = nextJournalTime(previous, now);
  const createdAt = timestamp(source.createdAt) ?? stamp;
  // The backend refuses an update time before the creation time.
  const updatedAt = Math.max(createdAt, stamp);
  return {
    id: journalIdentifier(source.id, JOURNAL_LIMITS.id, `operation-${createdAt}`),
    operation: journalIdentifier(source.operation, JOURNAL_LIMITS.operation, FALLBACK_OPERATION),
    label: journalText(source.label, JOURNAL_LIMITS.label, FALLBACK_LABEL),
    detail: journalText(source.detail, JOURNAL_LIMITS.detail),
    status: source.status,
    createdAt,
    updatedAt,
    finishedAt: isFinished(source.status) ? updatedAt : null,
  };
}

/** A payload of `kind`, with `path` when it can be kept. */
function withPath(kind: JournalPayload['kind'], path: string | null | undefined): JournalPayload {
  const kept = journalText(path, JOURNAL_LIMITS.path);
  return kept ? { kind, path: kept } : { kind };
}

/**
 * Jobs from what `journal_list` returned, oldest first. Entries without a
 * usable id, and repeats of an id, are skipped. A job that hadn't finished,
 * or whose status isn't known, comes back interrupted. A payload's path
 * becomes the job's current path.
 */
export function jobsFromJournal(entries: unknown): Job[] {
  if (!Array.isArray(entries)) {
    return [];
  }
  const seen = new Set<string>();
  const jobs: Job[] = [];
  for (const entry of entries) {
    const job = jobFromJournal(entry);
    if (job && !seen.has(job.id)) {
      seen.add(job.id);
      jobs.push(job);
    }
  }
  // The sort is stable, so jobs made in the same millisecond keep their order.
  return jobs.sort((left, right) => left.createdAt - right.createdAt);
}

/** The job one journal entry describes, or null when it has no usable id. */
export function jobFromJournal(entry: unknown): Job | null {
  if (!isRecord(entry)) {
    return null;
  }
  const id = journalIdentifier(entry.id, JOURNAL_LIMITS.id, '');
  if (!id) {
    return null;
  }

  const payload = isRecord(entry.payload) ? entry.payload : {};
  // Only a job's entry holds counts; a log line's progress is empty.
  const counts = payload.kind === 'queue' && isRecord(entry.progress) ? entry.progress : {};
  const createdAt =
    timestamp(entry.createdAt) ?? timestamp(entry.updatedAt) ?? timestamp(entry.finishedAt) ?? 0;
  const updatedAt = Math.max(createdAt, timestamp(entry.updatedAt) ?? createdAt);
  const finishedAt = Math.max(createdAt, timestamp(entry.finishedAt) ?? updatedAt);

  return {
    id,
    operation: journalIdentifier(entry.operation, JOURNAL_LIMITS.operation, FALLBACK_OPERATION),
    label: journalText(entry.label, JOURNAL_LIMITS.label, FALLBACK_LABEL),
    detail: journalText(entry.detail, JOURNAL_LIMITS.detail),
    status: restoredStatus(entry.status),
    progress: {
      ...emptyProgress(),
      processedBytes: count(counts.processedBytes),
      totalBytes: count(counts.totalBytes),
      processedEntries: count(counts.processedEntries),
      totalEntries: count(counts.totalEntries),
      currentPath: journalText(payload.path, JOURNAL_LIMITS.path) || null,
      currentBytes: count(counts.currentBytes),
      currentTotalBytes: count(counts.currentTotalBytes),
    },
    counting: false,
    createdAt,
    updatedAt,
    finishedAt,
    failed: [],
    canRetry: false,
    canRetryAsRoot: false,
  };
}

/** A finished status as it was; anything else, known or not, is `interrupted`. */
function restoredStatus(value: unknown): JobStatus {
  const status = typeof value === 'string' ? value.trim().toLowerCase() : '';
  return isJobStatus(status) && isFinished(status) ? status : 'interrupted';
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

/** A time in whole milliseconds, or null when `value` isn't one. */
function timestamp(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? Math.round(value) : null;
}

/** A count as a whole number that is never negative; 0 when `value` isn't one. */
function count(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0) {
    return 0;
  }
  return Math.min(Math.round(value), Number.MAX_SAFE_INTEGER);
}

/** A fraction kept within 0 to 1, or null when `value` isn't a number. */
function fractionValue(value: number | null): number | null {
  return value === null || !Number.isFinite(value) ? null : Math.min(1, Math.max(0, value));
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
