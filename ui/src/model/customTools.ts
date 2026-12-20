// Which custom tools fit a selection, and the folder a tool runs from.

import type { Entry } from './entry';
import { extensionOf, parentOf, parseLocation } from './paths';
import type { CustomTool } from './settings';

/**
 * The enabled tools that fit every selected item: by kind (files, folders
 * or both), and for files, by extension when the tool lists any.
 */
export function toolsFor(tools: readonly CustomTool[], entries: readonly Pick<Entry, 'name' | 'kind'>[]): CustomTool[] {
  if (entries.length === 0) {
    return [];
  }
  return tools.filter((tool) => {
    if ((tool.input ?? 'selection') !== 'selection' || !tool.enabled || tool.command.trim() === '' || tool.name.trim() === '') {
      return false;
    }
    return entries.every((entry) => {
      const isFolder = entry.kind === 'directory';
      if ((isFolder && tool.appliesTo === 'files') || (!isFolder && tool.appliesTo === 'folders')) {
        return false;
      }
      if (isFolder || tool.extensions.length === 0) {
        return true;
      }
      return tool.extensions.includes(extensionOf(entry.name));
    });
  });
}

/** The folder all `paths` share as their parent, or `fallback` when they differ. */
export function commonParent(paths: readonly string[], fallback: string): string {
  const parents = new Set(paths.map((path) => parentOf(path)));
  const [only] = parents;
  return parents.size === 1 && only ? only : fallback;
}

export type ToolEntry = Pick<Entry, 'name' | 'kind' | 'path'>;

export function inputProblem(tool: CustomTool): string {
  if (tool.input !== 'none') return '';
  if (/%(paths?|name|parent)%/.test(tool.command)) return 'No input commands cannot use path placeholders.';
  const cwd = tool.workingDirectory;
  return cwd && !cwd.startsWith('/') && cwd !== '~' && !cwd.startsWith('~/')
    ? 'Use a local folder starting with / or ~/' : '';
}

/** Resolve a complete request or reject the entire selection. Never filter out individual paths. */
export function toolTarget(tool: CustomTool, entries: readonly ToolEntry[], folder: string) {
  const input = tool.input ?? 'selection';
  const command = tool.command.trim();
  if (!tool.enabled || !tool.name.trim() || !command || inputProblem(tool)) return null;
  if (input === 'none') return { command, input, cwd: tool.workingDirectory || null, paths: [] as string[] };
  const location = parseLocation(folder);
  if (!location || location.kind === 'archive') return null;
  if (input === 'folder') {
    return location.kind === 'local' ? { command, input, cwd: folder, paths: [] as string[] } : null;
  }
  if (!toolsFor([tool], entries).length) return null;
  const paths = entries.map(item => item.path);
  if (!entries.every(item => parseLocation(item.path)?.kind === location.kind &&
      (location.kind !== 'remote' || item.kind === 'file'))) return null;
  return { command, input, cwd: location.kind === 'remote' ? null : commonParent(paths, folder), paths };
}
