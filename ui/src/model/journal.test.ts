import { describe, expect, it } from 'vitest';
import type { LogLine_Deserialize } from '@/api/bindings';
import {
  FALLBACK_LABEL,
  journalIdentifier,
  journalLogLine,
  journalText,
  JOURNAL_LIMITS,
  looksLikeCredential,
  truncateUtf8,
} from './journal';

function utf8Bytes(text: string): number {
  return new TextEncoder().encode(text).byteLength;
}

describe('journalLogLine', () => {
  it('writes a line in the shape journal_log takes', () => {
    const line: LogLine_Deserialize = journalLogLine({
      operation: 'rename',
      label: 'Renamed to “b.txt”',
      path: '/home/justin/b.txt',
    });
    expect(line).toEqual({
      operation: 'rename',
      label: 'Renamed to “b.txt”',
      detail: '',
      path: '/home/justin/b.txt',
      failed: false,
    });
  });

  it('says when it failed, and leaves out a path it can’t keep', () => {
    const line = journalLogLine({ operation: 'edit-sync', label: 'Upload failed', failed: true, path: '  ' });
    expect(line.failed).toBe(true);
    expect(line.path).toBeNull();
  });
});

describe('limits', () => {
  it('cuts each field to its limit in UTF-8 bytes', () => {
    expect(JOURNAL_LIMITS).toEqual({ operation: 96, label: 240, detail: 4096, path: 4096 });
    const put = journalLogLine({
      operation: 'o'.repeat(200),
      label: 'é'.repeat(200),
      detail: '€'.repeat(2000),
      path: `/${'😀'.repeat(1100)}`,
    });
    expect(put.operation).toBe('o'.repeat(96));
    expect(put.label).toBe('é'.repeat(120));
    expect(utf8Bytes(put.label)).toBe(240);
    expect(put.detail).toBe('€'.repeat(1365));
    expect(utf8Bytes(put.detail ?? '')).toBe(4095);
    // One byte for the slash, then whole four-byte characters.
    expect(put.path).toBe(`/${'😀'.repeat(1023)}`);
    expect(utf8Bytes(put.path ?? '')).toBe(4093);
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
    expect(journalLogLine({ operation: '', label: 'Renamed' }).operation).toBe('operation');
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
    const put = journalLogLine({
      operation: 'rename',
      label: 'Copy to sftp://justin:hunter2@nas/',
      detail: 'token=abc',
      path: 'https://example.com/a?sig=abc',
    });
    expect(put.label).toBe(FALLBACK_LABEL);
    expect(put.detail).toBe('');
    expect(put.path).toBeNull();
  });
});
