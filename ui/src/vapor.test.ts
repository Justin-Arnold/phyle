import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const sources = fileURLToPath(new URL('.', import.meta.url));

// Components that render normally rather than in Vapor, each with the reason,
// while a Vapor problem is investigated or reported upstream.
const normalRendering = new Map<string, string>();

function components(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) {
      return components(path);
    }
    return entry.name.endsWith('.vue') ? [path] : [];
  });
}

describe('components', () => {
  it('are compiled in Vapor unless listed with a reason', () => {
    const missing = components(sources)
      .map((path) => relative(sources, path))
      .filter((name) => !normalRendering.has(name))
      .filter((name) => !/<script setup vapor lang="ts">/.test(readFileSync(join(sources, name), 'utf8')));

    expect(missing).toEqual([]);
  });
});
