// Which icon an item shows: a file or folder in a listing, a place in the
// sidebar, a device. The icons are Lucide's, named here so tests and the
// `data-icon` attribute can say which one a row has.

import {
  ArrowUpDown,
  ChevronLeft,
  ChevronRight,
  Columns3,
  Download,
  File,
  FileArchive,
  FileCode,
  FileImage,
  FileMusic,
  FileText,
  FileVideo,
  Film,
  Folder,
  FolderSymlink,
  FolderUp,
  HardDrive,
  House,
  Image,
  LayoutGrid,
  Link,
  List,
  Lock,
  MapPin,
  Monitor,
  Music,
  Plus,
  Search,
  Server,
  Star,
  Usb,
  X,
  type IconNode,
} from 'lucide';
import { archiveFormatOf } from './archives';
import { parseLocation } from './paths';
import { previewKind, textLanguage } from './previewKind';

export const ICONS = {
  'arrow-up-down': ArrowUpDown,
  'chevron-left': ChevronLeft,
  'chevron-right': ChevronRight,
  'columns-3': Columns3,
  download: Download,
  file: File,
  'file-archive': FileArchive,
  'file-code': FileCode,
  'file-image': FileImage,
  'file-music': FileMusic,
  'file-text': FileText,
  'file-video': FileVideo,
  film: Film,
  folder: Folder,
  'folder-symlink': FolderSymlink,
  'folder-up': FolderUp,
  'hard-drive': HardDrive,
  house: House,
  image: Image,
  'layout-grid': LayoutGrid,
  link: Link,
  list: List,
  lock: Lock,
  'map-pin': MapPin,
  monitor: Monitor,
  music: Music,
  plus: Plus,
  search: Search,
  server: Server,
  star: Star,
  usb: Usb,
  x: X,
} as const satisfies Record<string, IconNode>;

export type IconName = keyof typeof ICONS;

/** Text with a highlight language reads as code, except prose such as Markdown. */
const PROSE_LANGUAGES = new Set(['markdown']);

/** A file or folder's icon, from its kind and the ending of its name. */
export function entryIcon(entry: { readonly name: string; readonly kind: string; readonly isSymlink?: boolean }): IconName {
  if (entry.kind === 'directory') {
    return entry.isSymlink ? 'folder-symlink' : 'folder';
  }
  if (entry.kind === 'symlink') {
    return 'link';
  }
  if (archiveFormatOf(entry.name) !== null) {
    return 'file-archive';
  }
  switch (previewKind(entry)) {
    case 'image':
      return 'file-image';
    case 'video':
      return 'file-video';
    case 'audio':
      return 'file-music';
    case 'pdf':
      return 'file-text';
    case 'text': {
      const language = textLanguage(entry.name);
      return language !== null && !PROSE_LANGUAGES.has(language) ? 'file-code' : 'file-text';
    }
    default:
      return 'file';
  }
}

/** The home folders with icons of their own, by their path inside home ('' for home itself). */
const HOME_FOLDERS: Readonly<Record<string, IconName>> = {
  '': 'house',
  Desktop: 'monitor',
  Documents: 'file-text',
  Downloads: 'download',
  Music: 'music',
  Pictures: 'image',
  Videos: 'film',
};

/**
 * A folder's icon in the sidebar, from where it is: the root, home and its
 * usual folders, a remote, or a plain folder. `~` paths count as inside home
 * even before `home` is known.
 */
export function placeIcon(path: string, home: string): IconName {
  if (path === '~' || path.startsWith('~/')) {
    return HOME_FOLDERS[path.slice(2)] ?? 'folder';
  }
  const location = parseLocation(path, home || undefined);
  if (location?.kind === 'remote') {
    return 'server';
  }
  if (location?.kind !== 'local') {
    return 'folder';
  }
  if (location.path === '/') {
    return 'hard-drive';
  }
  const inside = home !== '' && (location.path === home || location.path.startsWith(`${home}/`));
  return inside ? (HOME_FOLDERS[location.path.slice(home.length + 1)] ?? 'folder') : 'folder';
}

/** A drive's icon: locked, removable, or a disk. */
export function deviceIcon(drive: { readonly needsUnlock: boolean; readonly isRemovable: boolean }): IconName {
  if (drive.needsUnlock) {
    return 'lock';
  }
  return drive.isRemovable ? 'usb' : 'hard-drive';
}

/**
 * The icon at the start of a path's breadcrumbs, for where the trail begins:
 * home, the disk's root, a remote, or an archive.
 */
export function trailIcon(path: string, home: string): IconName {
  const location = parseLocation(path, home || undefined);
  switch (location?.kind) {
    case 'remote':
      return 'server';
    case 'archive':
      return 'file-archive';
    case 'local': {
      const inside = home !== '' && (location.path === home || location.path.startsWith(`${home}/`));
      return inside ? 'house' : 'hard-drive';
    }
    default:
      return 'folder';
  }
}
