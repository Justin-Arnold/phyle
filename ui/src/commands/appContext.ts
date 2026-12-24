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
    toggleSidebar: () => useLayout().toggleSidebar(),
    search: (match) => useSearch().show(match),
    showShortcuts: () => useHelp().showShortcuts(),
    showPreview: () => useLayout().showPreview(),
    togglePreview: () => useLayout().togglePreview(),
    swapPanes: () => workspace.swapPanes(),
    toggleBrowsing: () => workspace.toggleBrowsing(),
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
