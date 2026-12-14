# Decisions

The calls made while building this site from three drafts: draft C as the base,
with draft A's docs, roadmap look and "not one kind of work" section, and draft
F's dusk scene, colour and Install page. Every claim on the site comes from
Phyle's facts and roadmap; anything not out yet is marked as planned.

## Structure

- **One setting for the address.** `site.config.mjs` holds the site URL and the
  base path. Everything else reads them: `href()` in `src/lib/url.ts` for pages
  and components, and `src/plugins/rehype-base-links.mjs` for links written in
  the docs. Building with `BASE_PATH = '/phyle/'` was checked: every link,
  asset and anchor still resolves.
- **One code block.** `src/lib/code-block.mjs` renders every block on the site,
  both `<CodeBlock>` in pages and fenced code in the docs (through
  `src/plugins/rehype-code-blocks.mjs`). Each block has a title, the language
  and a copy button. Starlight's own code frames are turned off. The renderer
  fails the build if a block contains an en or em dash, a curly quote, a
  non-breaking space or a minus sign, so a command can't be mistyped.
- **One list of commands.** `src/data/install.ts` holds every command and
  snippet. Home, Install and the docs import them from there and can't drift
  apart.
- **Shortcuts come from the app.** `src/data/shortcuts.ts` was checked key by key
  against the app's command definitions. Sorting is Ctrl+F3 to Ctrl+F7, not
  the bare function keys the base draft showed.
- **Docs.** The docs draft's pages, structure and level of detail, in the base
  draft's type and colour. Its separate contributing section became one page,
  "Building from source", so it isn't mistaken for an install path.

## Look

- **Colour is the app's own theme, Gneiss**: neutral greys from `#1c1c1c`, Nord's
  frost for the active pane and links, and green, yellow and purple for meaning
  (released, planned, the purple glow at dusk). Red is only for errors. No blue
  backgrounds.
- **The dusk scene is part of the hero, not a second hero.** Draft F's pixel-art
  scene (`art/dusk.png`) is recoloured into Gneiss by `scripts/dusk.mjs`, then
  drawn behind the "Here. F5 There." title. It's split into two halves pinned
  to the edges, so on a phone the valley closes up and the mountains stay big.
  It's one 15 KB file, scaled in whole pixels. A single meteor crosses once.
  Install reuses the scene, shorter.
- **Type stays Bricolage Grotesque, IBM Plex Sans and JetBrains Mono**, all
  served from this site.
- **The active-pane bar** (a frost bar on top, as in the app) marks the current
  nav link, the docs sidebar entry, the selected roadmap release, and code
  blocks and cards on hover or focus.

## Pages

- **Home is lean.** The install command sits in the hero. Draft A's "not one
  kind of work" section replaces the base draft's audience cards. The roadmap
  teaser names the next release and links each stop to its own roadmap panel.
- **Home on a phone is its own page, not the desktop one squeezed down**: about
  7,700 px tall at 390, down from about 13,100.
  - The tour is a row of cards you swipe sideways, each with its kicker, title
    and a short body; the bullet points wait for a bigger screen.
  - Tour step 01 has no screenshot below 64rem, since the hero shows the same
    window a screen above.
  - Three kinds of work show, and a button opens the other three. Without
    JavaScript, all six show.
  - The storage kinds are a two-column list of names, as "The small things" is.
  - The table of facts is left out: the line under the hero's lede says the
    same in short.
  - Four shortcuts, then a link to the rest. Less air between sections.
- **Every screenshot opens full size.** Each one (but the copies hidden from
  screen readers) links to its 3200 px WebP, so on a phone, where the window is
  drawn too small to read, a tap shows it sharp. A "Full size" tag marks it:
  always on a touch screen, on hover or focus with a mouse.
- **Commands wrap only at spaces.** Each word of a shell line is its own
  unbreakable box, so `github:Justin-Arnold/phyle` never splits at its hyphen
  and a command wraps the same way everywhere. A word wider than the whole line
  can still break, rather than run off the screen.
- **Code that scrolls sideways fades at its right edge**, and the fade goes as
  you reach the end. It follows the block's own scroll, so a block that fits
  never fades, and browsers without scroll-driven animations show no fade.
- **Install has two first-class ways in**, in this order: (1) NixOS or Home
  Manager, with the flake input; (2) any Linux with Nix, with
  `nix profile add`. `nix run` is in a dashed "Try it" box, never presented as
  the install. The 1.0 packages are listed as coming, with no commands.
  Everything else (flakes off, updating, removing, what the system needs) is in
  the docs' "Install, in full".
- **The roadmap keeps per-release tabs** in an app-like window: releases on the
  left, the selected one on the right. On a phone the releases become a
  five-across grid of stops above the panel. Marks, not bullets: a filled tick
  for out, a half-filled box for in progress, an empty box for planned, a
  dashed box for "not scheduled".
- **Deep links work without JavaScript.** Each release is a real anchor
  (`/roadmap/#v0-4`). Without JavaScript, CSS shows the panel named by the
  address (`:target`), or 0.1 when there is none. With JavaScript, the same
  markup becomes ARIA tabs with arrow keys, Home and End.

## Fixes over the base draft

- **No sideways scroll at 390 px.** Shell commands wrap with a hanging indent
  instead of overflowing, and the header fits. Checked on every page at 390,
  768 and 1440 px.
- **Contrast.** Steps of the tour that aren't current are dimmed by colour
  (`#a2a2a2`, 6.7:1), not opacity. Planned versions on the roadmap use full-
  strength text. Every page passes axe's contrast check.
- **Motion stops.** The places marquee has a pause button and pauses on hover
  or focus. The address field types each address once, then rests. The
  transfer animation in "not one kind of work" runs once when it comes into
  view and again when you point at a card. Under reduced motion none of it
  runs; the marquee becomes a static list.
- **Sharp screenshots.** Built as AVIF with a WebP fallback, from the 3200 px
  sources, at widths up to 3200 px, so 2x screens get full detail. Every image
  has `sizes`. The screenshots aren't cropped or retouched.

## Small calls

- The site header is opaque once the page scrolls, so no headline shows through
  behind the nav. At the top of the page it stays see-through over the hero.
- On a touch screen the copy buttons are 44 px, not just their touch area.
- On a phone, the docs' menu button is drawn like the search button beside it.
- Below 30rem the roadmap's title bar drops its "released · planned" count,
  which no longer fit; the tabs below show each release's state.
- The footer no longer shows the app ID, which means nothing to a visitor.
- The "Code" kind of work, where nothing travels, shows a small two-pane window
  instead of a line, with its left pane's active bar in the card's colour.
- The hero clips sideways, so its headline can't widen a phone's page in the
  moment before the display font loads.
- Motion moves only `transform` and `opacity`. The file in "not one kind of
  work" rides a run as wide as its path, so `translateX(100%)` is the far end.
  Keys are two layers, a face over a fixed dark side, and a press moves the
  face down onto it; no border changes width.
- Nothing shifts as the fonts arrive. The three faces the first screen uses are
  preloaded, and the headline's two words keep the width they have in the
  display font (`.ht-left`, `.ht-right`), so the key and "There." never move.
- Play on the places marquee means play: it overrides the pause that hover and
  focus give, until pointer and focus have both left the list.
- On the roadmap, a key that moves to another release also scrolls its tab into
  view, clear of the fixed header (End from 0.1 on a short window).
- The release list only sticks while the page scrolls in a window at least 42rem
  tall, where all of it fits under the header. In a shorter window it scrolls
  with the page, so focus can always be scrolled into view.
- Before and Next scroll once: to the top of the roadmap window if the newly
  focused tab is on screen from there, and otherwise just far enough to show
  that tab.

## Accessibility

- Real headings and landmarks, alt text on every screenshot, visible focus
  rings, AA contrast, readable without JavaScript (copy buttons are hidden then,
  since they can't work), and nothing loaded from another host.
- axe reports nothing serious on these pages. One finding remains, in Starlight's
  own search button: it shows the "Ctrl K" hint next to the word "Search",
  while its accessible name is just "Search".
