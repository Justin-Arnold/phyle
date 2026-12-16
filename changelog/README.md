# Phyle release notes

## While working on dev

When a change is ready for Preview, add it to `changelog/MAJOR.MINOR.0.draft.json` without a release date. Each push to `dev` publishes the draft’s change titles and docs links on the roadmap. The first entry marks that milestone in progress. Keep unfinished work out of the draft.

Use the normal `/docs/` path for each feature. The roadmap links to the same topic under `/docs/preview/` until the release is public.

For a planned change, set `roadmap` to the corresponding item’s `id` in [roadmap.ts](../site/src/data/roadmap.ts), for example `"roadmap": "window-buttons"`. This moves the item from planned to ready. Omit the field for a new addition. Use the [Preview tag](../site/README.md#docs-versions) in the docs until the feature ships.

## At release

Remove `.draft` from the file name and add the date with the version bump. For example, `0.2.0.draft.json` becomes `0.2.0.json`. For a patch, add the dated file directly. The app bundles the dated entries in Settings → About and shows a notice only when the major or minor number increases.

Use the public release date (YYYY-MM-DD), a short title and at least one change. See [0.1.0](0.1.0.json) and [0.1.1](0.1.1.json). Group changes under `features`, `improvements` or `fixes`. Give each change a title and description in plain text. Show how to use a feature and include a site-relative `docs` link. Links are optional for improvements and fixes.

Run these checks from the repository root with Node 22.23.4 or later.

```sh
npm run changelog:check
npm --prefix site run build
node --experimental-strip-types scripts/changelog.mjs docs
node --experimental-strip-types scripts/changelog.mjs preview 0.1.1
```

Replace the preview version with the one you’re preparing. Pushing a matching `vMAJOR.MINOR.PATCH` tag publishes those notes to GitHub. The workflow checks the app versions and latest entry before publishing and leaves existing releases alone.

After the GitHub release is public, merge it back into `dev` and push. If the push happened first, run **Phyle site** on `dev` again to refresh the stable version.
