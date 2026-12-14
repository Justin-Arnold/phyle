# Phyle site

From the repository root, preview the static build with Node 22.23.4 or later.

```sh
cd site && npm ci && npm run build && npm run preview
```

Set the full URL, including any path prefix, in astro.config.mjs.
The build uses the app icon and Gneiss stylesheet from this checkout.

## Refresh the screenshots

From the repository root, use the app’s development shell and dependencies.

```sh
nix develop
npm ci
node site/capture.mjs
```

Playwright opens the real UI with the fixtures in ui/src/testing/site.ts.
Check the three PNGs in site/public for clipped text and identifying details
before committing them.
