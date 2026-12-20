import { useSurface } from '@/stores/surface';
import type { Bookmark_Serialize } from '@/api/bindings';
import { fullLocation, nameOf, parentOf } from '@/model/paths';
import { useLaunching } from '@/stores/launching';
import { useNotices } from '@/stores/notices';
import { usePane } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';

/** A middle click always stays in Phyle, even when plain clicks launch an app. */
export function openFavorite(favorite: Bookmark_Serialize, action: 'show' | 'open' | 'new-tab' | 'default'): void {
  const workspace = useWorkspace();
  if (!favorite.isFile) {
    workspace.openHere(favorite.path, action === 'new-tab');
    return;
  }
  const path = fullLocation(favorite.path, workspace.home);
  const choice = action === 'default' ? useSettings().settings.favoriteFileAction : action;
  if (choice === 'open') {
    void useLaunching().open({ kind: 'file', name: nameOf(path), path });
    return;
  }
  const folder = parentOf(path);
  if (!folder) {
    useNotices().show('Couldn’t find the containing folder.', 'error');
    return;
  }
  useSurface().showFiles();
  const pane = usePane(workspace.activePane);
  if (choice === 'new-tab') {
    pane.newTab({ path: folder }, { reveal: { path, kind: 'file' } });
  } else {
    void pane.open(folder, { reveal: { path, kind: 'file' } });
  }
  workspace.focusPane(workspace.activePane);
}
