import { call } from '@/api/call';
import { commands, events } from '@/api/bindings';
import { SYNTHETIC_ROOT, type FolderSource } from './folderSource';
import { syntheticSource } from './synthetic';

/**
 * Listings from the backend. Paths under `SYNTHETIC_ROOT` go to the generated
 * folders instead, so measurements can use the same listing everywhere.
 */
export function backendSource(): FolderSource {
  const synthetic = syntheticSource();
  const isSynthetic = (path: string) => path === SYNTHETIC_ROOT || path.startsWith(`${SYNTHETIC_ROOT}/`);

  return {
    home: () => call(commands.folderHome()),
    list: (path, sudoPassword = null) =>
      isSynthetic(path) ? synthetic.list(path) : call(commands.folderList(path, sudoPassword)),
    async watch(paths) {
      await call(commands.watchFolders(paths.filter((path) => !isSynthetic(path))));
    },
    onChanged(listener) {
      let stop: (() => void) | null = null;
      let stopped = false;
      void events.watchChanged
        .listen((event) => listener(event.payload.path))
        .then((unlisten) => {
          if (stopped) {
            unlisten();
          } else {
            stop = unlisten;
          }
        });
      return () => {
        stopped = true;
        stop?.();
      };
    },
  };
}
