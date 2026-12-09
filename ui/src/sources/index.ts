import { inDesktopApp } from '@/api/window';
import type { FolderSource } from './folderSource';
import { backendSource } from './backend';
import { syntheticSource } from './synthetic';

export { SYNTHETIC_ROOT, type BatchListener, type FolderSource, type Listing, type ListOptions } from './folderSource';

let source: FolderSource | null = null;

/** The backend in Phyle's window; only the generated folders in a browser. */
export function folderSource(): FolderSource {
  source ??= inDesktopApp() ? backendSource() : syntheticSource();
  return source;
}
