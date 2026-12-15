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
- `src/pages/`: Home, Install, Roadmap and the 404 page.
- `src/content/docs/docs/`: the docs pages.
- `src/data/`: the content for Home, the roadmap, the shortcuts, and every install command.
- `src/lib/code-block.mjs`: the one code block used everywhere, by `src/components/CodeBlock.astro` and by fenced code in the docs.
- `DECISIONS.md`: the calls made while building it, and why.

Nothing here deploys the site.
