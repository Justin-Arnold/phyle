# Phyle's website

Astro, with Starlight for the docs. Built as a static site for https://phyle.lab118.xyz (base path `/`).

```sh
npm ci
npm run dev      # http://localhost:4321
npm run build    # static site in dist/
npm run preview  # serve dist/
```

- `FACTS.md` and `ROADMAP.md`: the source for every claim on the site.
- `assets/`: the app's screenshots and icon, used as they are (resized and converted at build time).
- `src/pages/`: Home, Install, Roadmap and the 404 page.
- `src/content/docs/docs/`: the docs pages.
- `src/data/`: the content for the home page, the roadmap and the screenshots' alt text.
- `src/plugins/rehype-code-blocks.mjs` and `src/components/CodeBlock.astro`: the one code-block frame used everywhere.
- `DECISIONS.md`: the calls made while building it, and why.

Nothing here deploys the site.
