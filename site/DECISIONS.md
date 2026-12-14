# Decisions

Phyle’s two panes organise the site. The active pane has a thin frost line,
so the reader can see which release, link or code block is in use.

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
  snippet. Home, Install and the docs import them from there.
- **Shortcuts come from the app.** `src/data/shortcuts.ts` was checked key by key
  against the app's command definitions. Sorting is Ctrl+F3 to Ctrl+F7, not
  the bare function keys the base draft showed.
- **Docs navigation.** The header reserves the menu button’s width and gap
  below 50rem. At 50rem the menu disappears as the full navigation appears.
  The search hint has two separate keys. Its accessible name uses the same
  platform-specific labels with spaces between them.

## Look and motion

- **Home.** “Work on your files wherever they live.” stays still as the dusk
  scene settles behind it. The command and window follow in that order.
  The scene uses the app’s Gneiss colours and the original pixel art. Its
  two halves stay pinned to the edges so the valley narrows on a phone.
  The meteor crosses once. Install and Roadmap open on plain neutral grey.
- **Two panes.** The introduction pairs local folders and remote storage
  with a command for trying Phyle. The buttons divide the command’s width
  equally and stack when the labels need room. The tour carries the examples.
  A first-person note about everyday use and plans for 0.2 closes the page
  beside the support details. The phone keeps the note and drops the table.
- **Type.** Bricolage Grotesque, IBM Plex Sans and JetBrains Mono are local.
  Roadmap alone preloads Latin Plex Sans 600 and variable JetBrains Mono
  in addition to the three shared faces. Both are visible in the first
  screen. The docs sidebar uses the shared 500 weight for the active link.
- **Entrances.** Install introduces the title before the first step. Roadmap
  introduces the title before its panes. Docs keep the navigation still as
  the article appears. Entrances use 280 ms ease-out with transforms and
  opacity. Buttons respond in 160 ms. The address field types one pass.
  Reduced motion shows the settled state immediately.
- **Tour.** The active screenshot follows the step at the middle of the
  screen. A 16:10 frame fits below the fixed header with space for all five
  progress marks. The window extends at most one column gap past the content
  edge so the two panes stay together on wide screens. A 1600 px ceiling
  preserves 2× detail. Lazy pictures use their rendered width to choose a source.
  Narrow and very short screens use inline pictures. Phones swipe between
  steps and omit the first picture because the hero already shows it.

## Pages

- **Every screenshot opens full size.** Each inline picture links to its 3200 px WebP.
  A tap opens a sharp copy on a phone. A "Full size" tag marks it:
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
- **Roadmap.** Versions and list text stay neutral. A grey selection with a
  frost line marks the active release. A separate inset outline shows keyboard
  focus. The detail pane pairs the status with a green tick for released,
  a half-filled box for in progress, an empty frost box for planned or a
  dashed box for unscheduled. Only statuses in the data appear in the legend.
  The release list turns into a five-column grid on phones.
- **Deep links work without JavaScript.** Each release is a real anchor
  (`/roadmap/#v0-4`). Without JavaScript, CSS shows the panel named by the
  address (`:target`), or 0.1 when there is none. With JavaScript, the same
  markup becomes ARIA tabs with arrow keys, Home and End.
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
