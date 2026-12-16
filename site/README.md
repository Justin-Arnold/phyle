# Phyle's website

Astro, with Starlight for the docs. Built as a static site for https://phyle.lab118.xyz.

```sh
npm ci
npm run dev      # a dev server, with the address it prints
npm run build    # static site in dist/
npm run preview  # serve dist/
```

- `site.config.mjs`: the site's address and base path, the one place to change them.
- `assets/`: the app's screenshots and icon, used as they are (resized and converted at build time).
- `art/dusk.png` and `scripts/dusk.mjs`: the pixel-art dusk scene and the script that recolours it into `src/assets/dusk.png` (`node scripts/dusk.mjs`).
- `src/pages/`: Home, Install, Roadmap, Changelog and the 404 page.
- `src/content/docs/docs/`: the docs pages.
- `src/data/`: the content for Home, the roadmap, the shortcuts, and every install command.
- `src/lib/code-block.mjs`: the one code block used everywhere, by `src/components/CodeBlock.astro` and by fenced code in the docs.

## Docs versions

**Stable** opens at `/docs/` and follows the latest published release. **Preview** opens at `/docs/preview/` and follows the working copy on `dev`. The selector keeps readers on the same topic when possible and falls back to the selected overview. Older releases with docs appear under `/docs/MAJOR.MINOR.PATCH/`. Search indexes Stable.

Edit Preview in `src/content/docs/docs/`. Use relative links between articles so they stay in the same edition. Add `<PreviewTag version="0.2.0" />` before an unreleased feature’s instructions. It links to the Preview guide and disappears when that version is published. You can then remove it from the source.

At startup, `scripts/docs-versions.mjs` reads docs and shortcuts from release tags with dated notes. Stable shares the website’s install commands. Earlier versions use their own examples. The generated `versions/` folder is ignored by Git. If a tag is missing, run `git fetch --tags` and restart the server. The first docs are in `v0.1.1`.

## Publishing

[Phyle site](../.github/workflows/pages.yml) builds and deploys GitHub Pages on every push to `dev`. Pull requests only build and check the site. The `github-pages` environment must allow the `dev` branch.

Pages reads the latest published GitHub release for the Stable docs and changelog. The one-off Nix command follows the default branch (`main`). Upgradable Stable installs name `main` explicitly. A local build uses the newest local release tag with dated notes unless you set `PHYLE_STABLE_TAG` to a published tag such as `v0.1.1`.

The [release notes guide](../changelog/README.md) explains how a draft updates the roadmap.
