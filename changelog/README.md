# Phyle release notes

Add one `MAJOR.MINOR.PATCH.json` file with the version bump. Keep drafts out of this directory. The site and Settings → About bundle every entry. The app shows a notice only when the major or minor number increases.

Use the public release date (YYYY-MM-DD), a short title and at least one change. See [0.1.0](0.1.0.json) and [0.1.1](0.1.1.json). Group changes under `features`, `improvements` or `fixes`. Give each change a title and description in plain text. Show how to use a feature and include a site-relative `docs` link. Links are optional for improvements and fixes.

From the repository root with Node 22.18 or later:

```sh
npm run changelog:check
npm --prefix site run build
node --experimental-strip-types scripts/changelog.mjs docs
node --experimental-strip-types scripts/changelog.mjs preview 0.1.1
```

Replace the preview version with the one you’re preparing. Pushing a matching `vMAJOR.MINOR.PATCH` tag publishes those notes to GitHub. The workflow checks the app versions and latest entry before publishing and leaves existing releases alone.
