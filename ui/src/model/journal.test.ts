import { describe, expect, it } from 'vitest';
import type { JournalEntry_Serialize, JournalUpdate_Deserialize } from '@/api/bindings';
import { emptyJobs, emptyProgress, jobsReducer, type Job } from './jobs';
import {
  FALLBACK_LABEL,
  jobFromJournal,
  jobsFromJournal,
  journalIdentifier,
  journalLogUpdate,
  journalQueueUpdate,
  journalText,
  JOURNAL_LIMITS,
  looksLikeCredential,
  nextJournalTime,
  truncateUtf8,
  type JournalPut,
} from './journal';

function utf8Bytes(text: string): number {
  return new TextEncoder().encode(text).byteLength;
}

function runningJob(fields: Partial<Job> = {}): Job {
  return {
    id: 'copy-1733550000000-1',
    operation: 'copy',
    label: 'Copying 3 items',
    detail: 'To /mnt/backup',
    status: 'running',
    counting: false,
    failed: [],
    canRetry: false,
    canRetryAsRoot: false,
    progress: {
      ...emptyProgress(),
      processedBytes: 400,
      totalBytes: 1000,
      processedEntries: 1,
      totalEntries: 3,
      currentPath: '/home/justin/big.iso',
      currentBytes: 100,
      currentTotalBytes: 400,
      bytesPerSecond: 5000,
      sampledAt: 1_000,
      sampledBytes: 400,
    },
    createdAt: 1_000,
    updatedAt: 2_000,
    finishedAt: null,
    ...fields,
  };
}

/** The entry the backend stores and lists for `put`. */
function stored(put: JournalPut): JournalEntry_Serialize {
  return { ...put };
}

describe('journalQueueUpdate', () => {
  it('writes a job in the journal’s shape', () => {
    expect(journalQueueUpdate(runningJob(), 5_000)).toEqual({
      id: 'copy-1733550000000-1',
      operation: 'copy',
      label: 'Copying 3 items',
      detail: 'To /mnt/backup',
      status: 'running',
      createdAt: 1_000,
      updatedAt: 5_000,
      finishedAt: null,
      payload: { kind: 'queue', path: '/home/justin/big.iso' },
      progress: {
        progress: 0.4,
        currentProgress: 0.25,
        processedBytes: 400,
        totalBytes: 1000,
        processedEntries: 1,
        totalEntries: 3,
        currentBytes: 100,
        currentTotalBytes: 400,
      },
    });
  });

  it('is something journal_put takes', () => {
    const sent: JournalUpdate_Deserialize = journalQueueUpdate(runningJob(), 5_000);
    expect(sent.id).toBe('copy-1733550000000-1');
  });

  it('leaves the path out when there is none, and unknown fractions null', () => {
    const job = runningJob({ progress: emptyProgress() });
    const put = journalQueueUpdate(job, 5_000);
    expect(put.payload).toEqual({ kind: 'queue' });
    expect(put.progress).toEqual({
      progress: null,
      currentProgress: null,
      processedBytes: 0,
      totalBytes: 0,
      processedEntries: 0,
      totalEntries: 0,
      currentBytes: 0,
      currentTotalBytes: 0,
    });
  });

  it('finishes a finished job at its update time', () => {
    const put = journalQueueUpdate(runningJob({ status: 'completed', finishedAt: 4_000 }), 5_000);
    expect(put).toMatchObject({ status: 'completed', updatedAt: 5_000, finishedAt: 5_000 });
    expect(put.progress).toMatchObject({ progress: 1 });
  });

  it('writes whole, non-negative counts', () => {
    const job = runningJob({
      progress: { ...emptyProgress(), processedBytes: 10.6, totalBytes: -5, processedEntries: Number.NaN, totalEntries: Infinity },
    });
    expect(journalQueueUpdate(job, 0).progress).toMatchObject({
      processedBytes: 11,
      totalBytes: 0,
      processedEntries: 0,
      totalEntries: 0,
    });
  });
});

describe('journalLogUpdate', () => {
  it('writes a finished operation in the journal’s shape', () => {
    const line = {
      id: 'rename-7',
      operation: 'rename',
      label: 'Renamed notes.txt',
      status: 'completed',
      path: '/home/justin/notes.md',
      createdAt: 900,
    } as const;
    expect(journalLogUpdate(line, 1_000)).toEqual({
      id: 'rename-7',
      operation: 'rename',
      label: 'Renamed notes.txt',
      detail: '',
      status: 'completed',
      createdAt: 900,
      updatedAt: 1_000,
      finishedAt: 1_000,
      payload: { kind: 'log', path: '/home/justin/notes.md' },
      progress: {},
    });
  });

  it('creates a line without a creation time at its update time', () => {
    const put = journalLogUpdate({ id: 'x', operation: 'delete', label: 'Deleted', status: 'failed' }, 1_000);
    expect(put).toMatchObject({ createdAt: 1_000, updatedAt: 1_000, finishedAt: 1_000, payload: { kind: 'log' } });
  });

  it('only logs finished statuses', () => {
    for (const status of ['queued', 'pending', 'running', 'pausing', 'paused', 'cancelling'] as const) {
      expect(journalLogUpdate({ id: 'x', operation: 'copy', label: 'Copy', status }, 0)).toBeNull();
    }
    for (const status of ['completed', 'failed', 'cancelled', 'interrupted'] as const) {
      expect(journalLogUpdate({ id: 'x', operation: 'copy', label: 'Copy', status }, 0)?.status).toBe(status);
    }
  });
});

describe('timestamps', () => {
  it('takes now when nothing was written before', () => {
    expect(nextJournalTime(undefined, 100)).toBe(100);
    expect(nextJournalTime(null, 100)).toBe(100);
  });

  it('never goes back for an id', () => {
    expect(nextJournalTime(50, 100)).toBe(100);
    expect(nextJournalTime(100, 100)).toBe(101);
    expect(nextJournalTime(500, 100)).toBe(501);
  });

  it('uses whole milliseconds', () => {
    expect(nextJournalTime(undefined, 100.6)).toBe(101);
    expect(nextJournalTime(Number.NaN, 100)).toBe(100);
    expect(nextJournalTime(-5, 100)).toBe(100);
  });

  it('stamps each write later than the last', () => {
    const job = runningJob();
    const first = journalQueueUpdate(job, 5_000);
    const second = journalQueueUpdate(job, 5_000, first.updatedAt);
    const third = journalQueueUpdate(job, 4_000, second.updatedAt);
    expect([first.updatedAt, second.updatedAt, third.updatedAt]).toEqual([5_000, 5_001, 5_002]);
  });

  it('never updates before the job was created', () => {
    const put = journalQueueUpdate(runningJob({ createdAt: 9_000 }), 5_000);
    expect(put).toMatchObject({ createdAt: 9_000, updatedAt: 9_000 });
  });
});

describe('limits', () => {
  it('cuts each field to its limit in UTF-8 bytes', () => {
    expect(JOURNAL_LIMITS).toEqual({ id: 160, operation: 96, label: 240, detail: 4096, path: 4096 });
    const put = journalQueueUpdate(
      runningJob({
        id: 'i'.repeat(200),
        operation: 'o'.repeat(200),
        label: 'é'.repeat(200),
        detail: '€'.repeat(2000),
        progress: { ...emptyProgress(), currentPath: `/${'😀'.repeat(1100)}` },
      }),
      0,
    );
    expect(put.id).toBe('i'.repeat(160));
    expect(put.operation).toBe('o'.repeat(96));
    expect(put.label).toBe('é'.repeat(120));
    expect(utf8Bytes(put.label)).toBe(240);
    expect(put.detail).toBe('€'.repeat(1365));
    expect(utf8Bytes(put.detail)).toBe(4095);
    // One byte for the slash, then whole four-byte characters.
    expect(put.payload.path).toBe(`/${'😀'.repeat(1023)}`);
    expect(utf8Bytes(put.payload.path ?? '')).toBe(4093);
  });

  it('keeps text that fits exactly', () => {
    expect(truncateUtf8('a'.repeat(240), 240)).toBe('a'.repeat(240));
    expect(truncateUtf8(`${'a'.repeat(238)}é`, 240)).toBe(`${'a'.repeat(238)}é`);
    expect(truncateUtf8(`${'a'.repeat(239)}é`, 240)).toBe('a'.repeat(239));
  });

  it('never splits a character', () => {
    for (let limit = 0; limit < 12; limit += 1) {
      const cut = truncateUtf8('a€😀b€', limit);
      expect(utf8Bytes(cut)).toBeLessThanOrEqual(limit);
      expect(cut).not.toContain('�');
      expect('a€😀b€'.startsWith(cut)).toBe(true);
    }
  });

  it('trims what the cut leaves at the end', () => {
    expect(journalText(`${'a'.repeat(239)} b`, 240)).toBe('a'.repeat(239));
  });
});

describe('identifiers', () => {
  it('keeps only letters, digits, _ . : and -', () => {
    expect(journalIdentifier('copy:job_1.2-x', 160, 'fallback')).toBe('copy:job_1.2-x');
    expect(journalIdentifier('copy job #1/ä', 160, 'fallback')).toBe('copy-job-1');
    expect(journalIdentifier('  --copy--  ', 160, 'fallback')).toBe('copy');
  });

  it('falls back when nothing is left', () => {
    expect(journalIdentifier('ä ö', 160, 'fallback')).toBe('fallback');
    expect(journalIdentifier(42, 160, 'fallback')).toBe('fallback');
    const put = journalQueueUpdate(runningJob({ id: '///', operation: '' }), 0);
    expect(put.id).toBe('operation-1000');
    expect(put.operation).toBe('operation');
  });
});

describe('text', () => {
  it('turns control characters into spaces', () => {
    expect(journalText('one\ttwo\nthree\r\u0000four\u007ffive\u0085six', 100)).toBe('one two three  four five six');
    expect(journalText('\n  padded \t', 100)).toBe('padded');
  });

  it('replaces unpaired surrogates', () => {
    expect(journalText('bad\uD800name', 100)).toBe('bad�name');
    expect(journalText('ok😀', 100)).toBe('ok😀');
  });

  it('falls back for empty text and non-strings', () => {
    expect(journalText('   ', 100, 'none')).toBe('none');
    expect(journalText(null, 100, 'none')).toBe('none');
    expect(journalText(5, 100)).toBe('');
  });

  const credentials = [
    'sftp://justin:hunter2@nas/share',
    'Copy from https://:s3cret@example.com/file',
    'Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc',
    'Authorization: Basic dXNlcjpwYXNz',
    'password=hunter2',
    'PASSWORD = hunter2',
    'Retry with token: abc123',
    'access_token=abc123',
    'api-key: abc123',
    '{"password": "hunter2"}',
    'passphrase=correct horse',
    '-----BEGIN OPENSSH PRIVATE KEY----- b3BlbnNzaC1rZXktdjEAAAAA',
    '-----BEGIN PRIVATE KEY-----',
    'remote://s3/bucket/file.bin?X-Amz-Signature=abc',
    'https://example.com/download?sig=abc',
    'https://example.com/download?api_key=abc',
  ];

  it.each(credentials)('drops text that looks like a credential: %s', (text) => {
    expect(looksLikeCredential(text)).toBe(true);
    expect(journalText(text, 4096)).toBe('');
  });

  const harmless = [
    'sftp://justin@nas/share',
    'Copying 3 items to /mnt/backup',
    '/home/justin/tokens/report.pdf',
    'Copy basic.txt',
    'Copy Basic Income.pdf',
    'Move Bearer Bonds 2026 report.pdf',
    'https://example.com/keys?public_key=abc',
    'https://example.com/page?q=password',
    '-----BEGIN CERTIFICATE-----',
    'remote://nas/photos/2026',
  ];

  it.each(harmless)('keeps text that does not: %s', (text) => {
    expect(looksLikeCredential(text)).toBe(false);
    expect(journalText(text, 4096)).toBe(text);
  });

  it('drops a credential past the limit, not just the part kept', () => {
    const detail = `${'a'.repeat(4500)} password=hunter2`;
    expect(journalText(detail, JOURNAL_LIMITS.detail)).toBe('');
  });

  it('drops credentials from every field it writes', () => {
    const put = journalQueueUpdate(
      runningJob({
        label: 'Copy to sftp://justin:hunter2@nas/',
        detail: 'token=abc',
        progress: { ...emptyProgress(), currentPath: 'https://example.com/a?sig=abc' },
      }),
      0,
    );
    expect(put.label).toBe(FALLBACK_LABEL);
    expect(put.detail).toBe('');
    expect(put.payload).toEqual({ kind: 'queue' });
  });
});

describe('jobsFromJournal', () => {
  // Entries as earlier versions of Phyle wrote them, as `journal_list` returns them.
  const earlierEntries: JournalEntry_Serialize[] = [
    {
      id: 'copy-1733550000000-a1',
      operation: 'copy',
      label: 'Copying 3 items',
      detail: '/home/justin/iso → /mnt/backup',
      status: 'running',
      payload: { kind: 'queue', path: '/home/justin/iso/big.iso' },
      progress: {
        progress: 0.42,
        currentProgress: 0.5,
        processedBytes: 420,
        totalBytes: 1000,
        processedEntries: 1,
        totalEntries: 3,
        currentBytes: 50,
        currentTotalBytes: 100,
      },
      createdAt: 1_733_550_000_000,
      updatedAt: 1_733_550_004_000,
      finishedAt: null,
    },
    {
      id: 'move-1733550100000-b2',
      operation: 'move',
      label: 'Moving 1 item',
      detail: '',
      status: 'interrupted',
      payload: { kind: 'queue' },
      progress: {
        progress: null,
        currentProgress: null,
        processedBytes: 0,
        totalBytes: 0,
        processedEntries: 0,
        totalEntries: 1,
        currentBytes: 0,
        currentTotalBytes: 0,
      },
      createdAt: 1_733_550_100_000,
      updatedAt: 1_733_550_200_000,
      finishedAt: 1_733_550_200_000,
    },
    {
      id: 'rename-1733549000000',
      operation: 'rename',
      label: 'Renamed notes.txt',
      detail: 'notes.txt → notes.md',
      status: 'completed',
      payload: { kind: 'log', path: '/home/justin/notes.md' },
      progress: {},
      createdAt: 1_733_549_000_000,
      updatedAt: 1_733_549_000_000,
      finishedAt: 1_733_549_000_000,
    },
    {
      id: 'delete-1733549500000',
      operation: 'delete',
      label: 'Delete failed',
      detail: 'Permission denied',
      status: 'failed',
      payload: { kind: 'log' },
      progress: {},
      createdAt: 1_733_549_500_000,
      updatedAt: 1_733_549_500_001,
      finishedAt: 1_733_549_500_001,
    },
    {
      id: 'archive-1733550300000',
      operation: 'archive',
      label: 'Compressing photos',
      detail: '',
      status: 'paused',
      payload: { kind: 'queue', path: '/home/justin/photos/a.jpg' },
      progress: {
        progress: 0.1,
        currentProgress: null,
        processedBytes: 10,
        totalBytes: 100,
        processedEntries: 2,
        totalEntries: 20,
        currentBytes: 0,
        currentTotalBytes: 0,
      },
      createdAt: 1_733_550_300_000,
      updatedAt: 1_733_550_310_000,
      finishedAt: null,
    },
    {
      id: 'copy-1733550400000-c3',
      operation: 'copy',
      label: 'Copying 2 items',
      detail: '',
      status: 'cancelled',
      payload: { kind: 'queue' },
      progress: {
        progress: 0.5,
        currentProgress: 1,
        processedBytes: 5,
        totalBytes: 10,
        processedEntries: 1,
        totalEntries: 2,
        currentBytes: 5,
        currentTotalBytes: 5,
      },
      createdAt: 1_733_550_400_000,
      updatedAt: 1_733_550_401_000,
      finishedAt: 1_733_550_401_000,
    },
  ];

  it('parses the entries earlier versions wrote', () => {
    const jobs = jobsFromJournal(earlierEntries);
    expect(jobs.map((job) => [job.id, job.status])).toEqual([
      ['rename-1733549000000', 'completed'],
      ['delete-1733549500000', 'failed'],
      ['copy-1733550000000-a1', 'interrupted'],
      ['move-1733550100000-b2', 'interrupted'],
      ['archive-1733550300000', 'interrupted'],
      ['copy-1733550400000-c3', 'cancelled'],
    ]);

    expect(jobs[2]).toEqual({
      id: 'copy-1733550000000-a1',
      operation: 'copy',
      label: 'Copying 3 items',
      detail: '/home/justin/iso → /mnt/backup',
      status: 'interrupted',
      progress: {
        ...emptyProgress(),
        processedBytes: 420,
        totalBytes: 1000,
        processedEntries: 1,
        totalEntries: 3,
        currentPath: '/home/justin/iso/big.iso',
        currentBytes: 50,
        currentTotalBytes: 100,
      },
      counting: false,
      createdAt: 1_733_550_000_000,
      updatedAt: 1_733_550_004_000,
      finishedAt: 1_733_550_004_000,
      failed: [],
      canRetry: false,
      canRetryAsRoot: false,
    });

    expect(jobs[0]).toMatchObject({
      operation: 'rename',
      label: 'Renamed notes.txt',
      detail: 'notes.txt → notes.md',
      progress: { ...emptyProgress(), currentPath: '/home/justin/notes.md' },
      finishedAt: 1_733_549_000_000,
    });
    expect(jobs[4]?.progress.processedEntries).toBe(2);
    expect(jobs[5]?.finishedAt).toBe(1_733_550_401_000);
  });

  it('restores statuses it does not know as interrupted', () => {
    const jobs = jobsFromJournal([
      { id: 'a', operation: 'copy', label: 'A', status: 'exploded', createdAt: 1, updatedAt: 1 },
      { id: 'b', operation: 'copy', label: 'B', status: ' COMPLETED ', createdAt: 2, updatedAt: 2 },
      { id: 'c', operation: 'copy', label: 'C', createdAt: 3, updatedAt: 3 },
    ]);
    expect(jobs.map((job) => job.status)).toEqual(['interrupted', 'completed', 'interrupted']);
  });

  it('skips entries without a usable id, and repeats', () => {
    const jobs = jobsFromJournal([
      null,
      'copy',
      [],
      { operation: 'copy' },
      { id: '???', operation: 'copy' },
      { id: 'a', operation: 'copy', label: 'First', createdAt: 1 },
      { id: 'a', operation: 'copy', label: 'Second', createdAt: 2 },
    ]);
    expect(jobs.map((job) => job.label)).toEqual(['First']);
    expect(jobsFromJournal({ id: 'a' })).toEqual([]);
  });

  it('fills in what a damaged entry lacks', () => {
    const job = jobFromJournal({
      id: 'a b',
      label: 'Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc',
      payload: { kind: 'queue', path: 7 },
      progress: { processedBytes: -1, totalBytes: '10', processedEntries: 2.4 },
      createdAt: -5,
      updatedAt: 50,
      finishedAt: 10,
    });
    expect(job).toEqual({
      id: 'a-b',
      operation: 'operation',
      label: FALLBACK_LABEL,
      detail: '',
      status: 'interrupted',
      progress: { ...emptyProgress(), processedEntries: 2 },
      counting: false,
      createdAt: 50,
      updatedAt: 50,
      finishedAt: 50,
      failed: [],
      canRetry: false,
      canRetryAsRoot: false,
    });
  });

  it('reads no counts from a log line', () => {
    const job = jobFromJournal({ id: 'a', status: 'completed', payload: { kind: 'log' }, progress: { processedBytes: 9 } });
    expect(job?.progress.processedBytes).toBe(0);
  });
});

describe('round trips', () => {
  it('brings a running job back interrupted, with its counts', () => {
    const job = runningJob();
    const [back] = jobsFromJournal([stored(journalQueueUpdate(job, 5_000))]);
    expect(back).toEqual({
      ...job,
      status: 'interrupted',
      progress: { ...job.progress, bytesPerSecond: null, sampledAt: null, sampledBytes: 0 },
      updatedAt: 5_000,
      finishedAt: 5_000,
    });
  });

  it('brings a finished job back as it was', () => {
    const job = runningJob({ status: 'failed', updatedAt: 3_000, finishedAt: 3_000 });
    const back = jobFromJournal(stored(journalQueueUpdate(job, 3_000)));
    expect(back).toMatchObject({ id: job.id, status: 'failed', label: job.label, detail: job.detail, finishedAt: 3_000 });
  });

  it('brings a log line back as a finished job', () => {
    const put = journalLogUpdate(
      { id: 'mkdir-1', operation: 'mkdir', label: 'Created photos', status: 'completed', path: '/home/justin/photos', createdAt: 10 },
      20,
    );
    expect(put).not.toBeNull();
    const back = put && jobFromJournal(stored(put));
    expect(back).toEqual({
      id: 'mkdir-1',
      operation: 'mkdir',
      label: 'Created photos',
      detail: '',
      status: 'completed',
      progress: { ...emptyProgress(), currentPath: '/home/justin/photos' },
      counting: false,
      createdAt: 10,
      updatedAt: 20,
      finishedAt: 20,
      failed: [],
      canRetry: false,
      canRetryAsRoot: false,
    });
  });

  it('feeds the jobs reducer at start', () => {
    const state = jobsReducer(emptyJobs(), {
      type: 'restored',
      jobs: jobsFromJournal([stored(journalQueueUpdate(runningJob({ status: 'paused' }), 5_000))]),
    });
    expect(state.jobs.map((job) => [job.id, job.status])).toEqual([['copy-1733550000000-1', 'interrupted']]);
  });
});
