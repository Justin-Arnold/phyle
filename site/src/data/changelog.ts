import { releases } from '../../../changelog';
import { href } from '../lib/url';

export const latest = releases[0]!;
export const releaseLink = (version: string) => href('/changelog/#v' + version);
