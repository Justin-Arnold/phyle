import { Channel } from '@tauri-apps/api/core';
import { call } from '@/api/call';
import { commands, events, type ListingBatch_Deserialize, type ListingBatch_Serialize } from '@/api/bindings';
import { SYNTHETIC_ROOT, gather, stoppedListing, type FolderSource, type Listing } from './folderSource';
import { syntheticSource } from './synthetic';

let listings = 0;

/**
 * Listings from the backend. Paths under `SYNTHETIC_ROOT` go to the generated
 * folders instead, so measurements can use the same listing everywhere.
 */
export function backendSource(): FolderSource {
  const synthetic = syntheticSource();
  const isSynthetic = (path: string) => path === SYNTHETIC_ROOT || path.startsWith(`${SYNTHETIC_ROOT}/`);

  const source: FolderSource = {
    home: () => call(commands.folderHome()),
    stream(path, sudoPassword, onBatch, quiet = false): Listing {
      if (isSynthetic(path)) {
        return synthetic.stream(path, sudoPassword, onBatch);
      }
      listings += 1;
      const id = `list-${Date.now().toString(36)}-${listings}`;
      let finished = false;
      let settle: (error?: unknown) => void = () => {};
      const done = new Promise<void>((resolve, reject) => {
        settle = (error) => {
          if (finished) {
            return;
          }
          finished = true;
          if (error === undefined) {
            resolve();
          } else {
            reject(error);
          }
        };
      });
      // Settled either way, so a stopped listing nobody awaits isn't an unhandled rejection.
      done.catch(() => {});
      // The command's answer can overtake the channel's last messages, so the
      // listing ends on the message marked done and takes only errors from the answer.
      const batches = new Channel<ListingBatch_Deserialize>((message) => {
        // The bindings type a channel by what Rust could read; what arrives is
        // what the backend writes, with every field.
        const batch = message as ListingBatch_Serialize;
        if (finished) {
          return;
        }
        if (batch.entries.length > 0) {
          onBatch(batch.entries);
        }
        if (batch.done) {
          settle();
        }
      });
      call(commands.folderList(path, sudoPassword, id, batches, quiet)).catch((error: unknown) => settle(error));
      return {
        done,
        stop() {
          if (finished) {
            return;
          }
          settle(stoppedListing(path));
          void call(commands.folderListStop(id)).catch(() => {});
        },
      };
    },
    list: (path, sudoPassword = null, options = {}) =>
      gather((onBatch) => source.stream(path, sudoPassword, onBatch), options.signal),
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
  return source;
}
