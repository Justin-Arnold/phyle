import type { Entry } from '@/model/entry';

/**
 * Where panes get folder listings from: the backend, or the generated
 * folders under `SYNTHETIC_ROOT` that measurements and browser previews use.
 */
export interface FolderSource {
  home(): Promise<string>;
  /** Lists a folder; with `sudoPassword`, through sudo. */
  list(path: string, sudoPassword?: string | null): Promise<readonly Entry[]>;
  /** Replaces the set of folders being watched for changes. */
  watch(paths: readonly string[]): Promise<void>;
  /** Calls `listener` with a folder's path when its contents change. */
  onChanged(listener: (path: string) => void): () => void;
}

/** The root of the generated folders. No real folder lives here. */
export const SYNTHETIC_ROOT = '/phyle-synthetic';
