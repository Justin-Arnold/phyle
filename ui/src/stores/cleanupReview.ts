import type { CleanupReview_Serialize } from '@/api/bindings';
import { useDialogs } from './dialogs';

export const actionName = {
  move: 'Move',
  trash: 'Move to Trash',
  permanent: 'Delete permanently',
};

export async function confirmCleanup(review: CleanupReview_Serialize, interrupted = false) {
  const { ready, held, action, destination } = review;
  const danger = action === 'permanent';
  const lines = [
    destination ? 'Destination · ' + destination : '',
    danger ? 'This bypasses Trash and cannot be undone.' : '',
    action === 'trash' ? 'Items stay on disk until Trash is emptied. Unsupported locations will be skipped.' : '',
    ready.length ? ready.join('\n') : '',
    held.length ? 'Held for review\n' + held.join('\n') : '',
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
