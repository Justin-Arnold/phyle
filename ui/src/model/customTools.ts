// Which custom tools fit a selection, and the folder a tool runs from.

import type { Entry } from './entry';
import { extensionOf, parentOf } from './paths';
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
    if (!tool.enabled || tool.command.trim() === '' || tool.name.trim() === '') {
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
