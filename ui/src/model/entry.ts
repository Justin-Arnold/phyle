/** What a listed item is. A symlink's kind is `symlink` unless the backend resolved it. */
export type EntryKind = 'directory' | 'file' | 'symlink' | 'other';

/** One item in a folder listing, as the backend sends it. */
export interface Entry {
  /** The item's own name, with no folder part. */
  name: string;
  /** The item's full location: a local path, or an `archive://` or `remote://` URI. */
  path: string;
  kind: EntryKind;
  /** Size in bytes; null when unknown or for folders. */
  size: number | null;
  /** Last change time in whole seconds since the Unix epoch; null when unknown. */
  modifiedAt: number | null;
  isHidden: boolean;
  isSymlink: boolean;
  isReadonly: boolean;
  /** The colour of the item's tag, or null when it has none. */
  tagColor: string | null;
  /** Why the item couldn't be read, when the listing partly failed. */
  error?: string;
}
