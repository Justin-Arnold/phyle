import type { CleanupReview_Serialize } from '@/api/bindings';
import { useDialogs } from './dialogs';

/** Isolate each bidirectional segment. Escape control characters so a
 * filename cannot introduce its own line or reorder the review. */
export function displayPath(path: string) {
  return path.split('/').map(part => {
    const safe = JSON.stringify(part).slice(1,-1).replace(/[\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/gu,
      c => '\\u' + c.charCodeAt(0).toString(16));
    const visible = safe.replace(/^ +| {2,}| +$/gu, spaces => '\\u0020'.repeat(spaces.length));
    return /[^\u0020-\u007e]/u.test(visible) ? '\u2068'+visible+'\u2069' : visible;
  }).join('/');
}

export const actionName = {
  move: 'Move',
  trash: 'Move to Trash',
  permanent: 'Delete permanently',
};

export async function confirmCleanup(review: CleanupReview_Serialize, interrupted = false) {
  const { ready, held, action, destination } = review;
  const danger = action === 'permanent';
  const lines = [
    destination ? 'Destination · ' + displayPath(destination) : '',
    danger ? 'This bypasses Trash and cannot be undone.' : '',
    action === 'trash' ? 'Items stay on disk until Trash is emptied. Unsupported locations will be skipped.' : '',
    ready.length ? ready.map(displayPath).join('\n') : '',
    held.length ? 'Held for review\n' + held.map(displayPath).join('\n') : '',
  ];
  const label = actionName[action];
  const count = ready.length + (ready.length === 1 ? ' item' : ' items');
  const ok = await useDialogs().confirm({
    title: ready.length ? (interrupted ? 'Review remaining · ' : '') + label + ' · ' + count : 'No items ready',
    description: lines.filter(Boolean).join('\n\n') || 'All items were completed. Dismiss this job to close it.',
    confirmLabel: ready.length ? label : 'Close',
    danger: danger && ready.length > 0,
  });
  return ready.length > 0 && ok;
}
