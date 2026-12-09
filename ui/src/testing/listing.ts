// Answering `folder_list` in a test's IPC mock as the backend does: the
// entries through the call's channel, then a last message marked done.

/** The channel a `folder_list` call carries, as the IPC mock hands it over. */
export interface ListingChannel {
  onmessage: (message: { entries: readonly unknown[]; done: boolean }) => void;
}

/** Sends `entries` through the call's channel soon after, then done. */
export function answerListing(args: Record<string, unknown>, entries: readonly unknown[]): Promise<null> {
  const channel = args.batches as ListingChannel;
  return Promise.resolve().then(() => {
    if (entries.length > 0) {
      channel.onmessage({ entries, done: false });
    }
    channel.onmessage({ entries: [], done: true });
    return null;
  });
}
