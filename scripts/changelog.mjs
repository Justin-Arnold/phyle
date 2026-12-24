import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { compareVersions, isVersion, readDraft, readRelease, releaseDate, siteUrl } from '../changelog/model.ts';

const root = new URL('../', import.meta.url);
const read = path => readFileSync(new URL(path, root), 'utf8');
const json = path => JSON.parse(read(path));

function notes(draft) {
  const suffix = draft ? '.draft.json' : '.json';
  const parse = draft ? readDraft : readRelease;
  return readdirSync(new URL('changelog/', root))
    .filter(file => file.endsWith('.json') && file.endsWith('.draft.json') === draft)
    .map(file => parse(file.slice(0, -suffix.length), json('changelog/' + file)))
    .sort((a, b) => compareVersions(b.version, a.version));
}

export const history = () => notes(false);
export const drafts = () => notes(true);

export function checkTag(tag, versions, releases) {
  const version = tag.slice(1);
  if (!tag.startsWith('v') || !isVersion(version) || versions.some(v => v !== version)) {
    throw new Error('Expected a vMAJOR.MINOR.PATCH tag matching package.json, Tauri and Cargo: ' + tag);
  }
  if (releases[0]?.version !== version) {
    throw new Error('Latest changelog entry must match ' + tag);
  }
}

export function markdown(release) {
  const lines = ['# ' + release.title, '', releaseDate(release.date)];
  for (const { label, items } of release.groups) {
    lines.push('', '## ' + label, '');
    for (const item of items) {
      const link = item.docs ? ' [Learn more](' + siteUrl(item.docs) + ')' : '';
      lines.push('- **' + item.title + '** — ' + item.description + link);
    }
  }
  return lines.join('\n') + '\n';
}

// Use the generated site so a renamed heading fails the check too.
export function checkDocs(releases, html) {
  for (const release of releases) {
    for (const { items } of release.groups) {
      for (const { docs } of items) {
        if (!docs) continue;
        const [path, anchor] = docs.split('#');
        const page = html(path);
        if (!page || (anchor && !page.includes('id="' + anchor + '"'))) {
          throw new Error('Broken changelog link: ' + docs);
        }
      }
    }
  }
}

function main(command, arg) {
  const releases = history();
  if (command === 'preview') {
    const release = releases.find(r => r.version === arg);
    if (!release) throw new Error('No changelog for ' + arg);
    process.stdout.write(markdown(release));
    return;
  }
  if (command === 'docs') {
    // Dated entries can still be awaiting publication. Match the actual
    // changelog built by Pages when choosing which edition to check.
    const changelog = read('site/dist/changelog/index.html');
    for (const entry of [...releases, ...drafts()]) {
      const published = changelog.includes('id="v' + entry.version + '"');
      checkDocs([entry], path => {
        const target = published ? path : path.replace(/^\/docs\//, '/docs/preview/');
        return read('site/dist' + target + 'index.html');
      });
    }
    return;
  }
  const versions = [
    json('package.json').version,
    json('src-tauri/tauri.conf.json').version,
    read('src-tauri/Cargo.toml').match(/^version\s*=\s*"([^"]+)"/m)?.[1],
  ];
  if (command === 'check') {
    checkTag('v' + versions[0], versions, releases);
  } else if (command === 'release' && arg) {
    checkTag(arg, versions, releases);
    process.stdout.write(markdown(releases[0]));
  } else {
    throw new Error('Expected check, docs, preview VERSION or release TAG');
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(...process.argv.slice(2));
}
