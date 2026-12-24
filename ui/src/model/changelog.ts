import { compareVersions, isVersion } from '../../../changelog/model';

export type Progress = { highest: string; since: string | null };

export function series(version: string): string {
  return version.slice(0, version.lastIndexOf('.'));
}

/** Only fresh stores have an initial baseline. Older profiles last ran 0.1.x. */
export function progressFor(installed: string, saved: unknown): Progress {
  if (saved === null) saved = { highest: '0.1.1', since: null };
  if (!saved || typeof saved !== 'object' || !('highest' in saved) || !isVersion(saved.highest) ||
      !('since' in saved) || !(saved.since === null || isVersion(saved.since))) {
    return { highest: installed, since: null };
  }
  const { highest, since } = saved;
  // A rollback must not announce an older release or forget a newer one.
  if (compareVersions(installed, highest) <= 0) return { highest, since };
  return {
    highest: installed,
    since: since ?? (series(installed) === series(highest) ? null : highest),
  };
}
