import { commands } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { useNotices } from '@/stores/notices';
import { useFolderCompare } from '@/stores/folderCompare';
import { useHelp } from '@/stores/help';
import { usePane } from '@/stores/pane';
import { useLayout } from '@/stores/layout';
import { useLibrary } from '@/stores/library';
import { useRemoteDialog } from '@/stores/remoteDialog';
import { useSearch } from '@/stores/search';
import { useSettingsWindow } from '@/stores/settingsWindow';
import { useOperations } from '@/stores/operations';
import { useSession } from '@/stores/session';
import { usePalette } from '@/stores/palette';
import { useWorkspace } from '@/stores/workspace';
import type { AppCommandContext } from './app';

/** What app-wide commands act on, from the stores. */
export function appCommandContext(): AppCommandContext {
  const workspace = useWorkspace();
  const palette = usePalette();
  const operations = useOperations();
  return {
    focusPane: (id) => workspace.focusPane(id),
    openPalette: () => palette.show(),
    undo: () => void operations.undo(),
    redo: () => void operations.redo(),
    chooseInterface: (ui) => void chooseInterface(ui),
    toggleSidebar: () => useLayout().toggleSidebar(),
    search: (match) => useSearch().show(match),
    showShortcuts: () => useHelp().showShortcuts(),
    showPreview: () => useLayout().showPreview(),
    togglePreview: () => useLayout().togglePreview(),
    swapPanes: () => workspace.swapPanes(),
    saveWorkspace: () => void useSession().saveWorkspace(),
    newGroup: () => void useLibrary().addGroup(),
    toggleFavorite: () => {
      const location = usePane(workspace.activePane).location;
      if (location) {
        void useLibrary().toggleFavorite(location, workspace.home);
      }
    },
    connectToServer: () => useRemoteDialog().open(),
    openSettings: () => useSettingsWindow().open(),
    compareFolders: () => useFolderCompare().open(usePane('left').location, usePane('right').location),
  };
}

/** Saves the interface to start in; Rust reads it at the next launch, and `PHYLE_UI` still wins. */
async function chooseInterface(ui: 'next' | 'old'): Promise<void> {
  const notices = useNotices();
  if (!inDesktopApp()) {
    return;
  }
  try {
    await call(commands.prefsSave('ui:choice', ui));
    notices.show(`Phyle opens in the ${ui === 'next' ? 'new' : 'old'} interface from its next launch.`);
  } catch (failure) {
    notices.failed('Couldn’t save the choice', failure);
  }
}
