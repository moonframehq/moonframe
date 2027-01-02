# moonframe.dev

The project's website: static HTML, no build step.

```text
site/                 what is published (tools/cloudflare.py lays it out)
  index.html          moonframe.dev product homepage
  front.css, front.js homepage layout and the Simple to Lumen transition
  library/index.html  developer tour, components, examples and installation
  header.css          shared site-wide masthead styles used by every moonframe.dev page
  home.css, home.js   library styles and script (the plates, viewer, install pickers, hero demo)
  vision/             Moonframe v2 vision & five pillars (Monograph layout + interactive plates)
  moondata/             Moondata overview, Studio screenshots and interactive plan comparison
  lumen/              Lumen preview, offline chat benchmarks and their replay tool
  app-links.js        the #app-<id> links that open an app in the viewer
  film.js             the tour film's player
  docs/index.html     docs.moonframe.dev (a Worker of its own)
  docs/docs.css, docs/docs.js   the docs' styles and script, shared with the guides
  docs/guide.css      extra styles for a guide generated from Markdown
  404.html            shown for a missing page; docs/404.html does it for the docs
  llms.txt            for coding agents: how to start a Moonframe app in the user's project
  components-browser.js, data/components.js   the Components browser on the library page
  img/                thumbnails (WebP, transparent corners) and img/full/ PNGs for the viewer
  img/components/     each component's preview, cut from the app's Components window
  film/               homepage illustrations, the library tour film, preview loop, posters and chapters
mockups/              the ten design directions the site was picked from, for reference
tools/downloads.py   the /download/ redirects to the newest release, written as the site is deployed
tools/components-data.py   regenerates data/components.js from app/components/*.luau
tools/component-shots.py   screenshots each component's preview into img/components/
tools/og-images.py   renders the social cards from og/card.html and writes the Open Graph and X tags
tools/film/          draws and encodes the tour film (gen.mjs, render.sh)
```

Preview locally with any static server, from `site/`:

```sh
cd website/site && python3 -m http.server 8000
```

Run `python3 website/tools/apps.py` to refresh the primary navigation across
the site. The homepage forwards old developer links such as `/#components`
and `/#app-cairn` to the same fragments under `/library/`.

The silent homepage films illustrate Simple building Star Hop and Lumen
fixing its scoring. The transition in `site/front.js` crops the game from
Simple’s gallery at 25.58 seconds and Lumen’s first frame. Check both crops
when replacing a film. The illustrations play once when in view. Reduced
motion and data saver users can start them manually.

The [Lumen benchmarks](site/lumen/) show the same agent roster for the Sheprd
helper, direct terminals, typing and paging. Raw data and drivers live in
[the terminal folder](site/lumen/tui/). Run `python3 website/tools/test-lumen-tui.py`
to verify the roster and the published measurements. The separate native
protocol tests include just the clients with verified read drivers.

The earlier VM results link to an offline [interactive study](site/lumen/study/).
The replay ZIP includes the raw observations, functional checks, evaluator patch,
checksums and instructions. Apply the patch before running the Sheprd evaluator.
It gives Pi and Pi-Bolt distinct entries while using the same Pi RPC bridge.
Only the selected executable is mounted for each chat. Build the helper
separately using the included Moonkit and Sheprd patches.

The [matched-tool study](site/lumen/tools/) runs after each main batch on
the same boot. Its replay ZIP includes the tool inventory, the six-tool
build patch, both raw batches and an offline verifier. Run `python3 -B verify.py`
in the extracted directory. Refresh the inventory and results with the main
study so the binaries and boot IDs stay aligned. Tool counts are first-request
observations from separate probes. Timed chats never invoke a tool.

The icons show each harness's main source language, including TypeScript for
the ahead-of-time compiled Pi-Bolt. The Rust, TypeScript and Zig marks come
from [Simple Icons 16.38.1](https://github.com/simple-icons/simple-icons/tree/16.38.1/icons)
(CC0). The homepage tints the SVGs by language. The standalone study embeds
the same paths and colors them to match each agent's line.

Refresh the study HTML, CSV, JSON and ZIP together from one verified journal.
Run all harnesses in every round, including when adding a new harness. Update
the homepage table, copy and `evals.md` to match. Keep the earlier five-round
tmpfs test separate.
From `website/site/lumen/`, `python3 replay.py --summary runs.csv` still reports
the earlier numbers.

Run `python3 website/tools/test-lumen.py` from the root to check the study,
homepage and interactive charts at phone and desktop widths. Set `CHROME` to
a Chrome or Chromium executable if neither is on your PATH.

After adding or changing components, refresh the browser's data from the
repo root:

```sh
python3 website/tools/components-data.py
```

then re-capture the previews of the ones you changed (macOS, needs Screen
Recording permission; with no names it captures every component, which
takes a while):

```sh
uv run --with pillow website/tools/component-shots.py NAME ...
```

A component without a picture shows a pointer to the app instead.

## The desktop collection

The Apps link opens [the collection](https://moonframe.dev/apps/). Each
featured app has a static page at `/<id>/`. Edit `website/apps.json` in
display order, then regenerate with Python 3.11 or newer from the repo root.
Each app's `headline` follows its name in the page and social card title, and
`summary` (at most 155 characters) is its description there: both say what the
app is.

```sh
python3 website/tools/apps.py
python3 website/tools/apps.py --check
```

The generator writes the directory, product HTML and `site/data/releases.js`.
CI runs the offline `--check` to catch stale output and missing media.

Download links never change, so no release needs an edit here:
`/download/<id>/mac`, `windows`, `windows-zip`, `linux` and `linux-arm` go to
the app's files in its newest release in production (`apps-v` or `<id>-v` for
the bundled ones, `<id>-v` for the products of `apps/`), and `/download/<id>/notes` to that
release's page. `tools/downloads.py` writes those redirects into
`site/_redirects` whenever the site is deployed (`site.yml`), and
`release.yml` deploys it again after each release. They are not
committed, so a local server does not have them.

The library page picker takes its names and casks from the same manifests as
the release workflow.

- For a bundled app, use the folder name under `examples/`. For a
  product of `apps/`, use its folder there, set `title`, and name its files in
  `PRODUCTS` of `tools/downloads.py`.
- Until an app is first released, its download links go to the list of releases.
- Supply `site/img/<id>.webp` for the directory. A screen lists its label,
  image path and alt text. Paths start at the app folder or at the site
  root. The first screen is the default unless `cover` names another.
- `live` (a `title`, `intro` and `note`) runs the app on its page in place of the pictures, which
  move below it: `site/<id>/live/`. Only Simple has one, from
  [tools/simple](tools/simple/README.md).
- List three features, setup requirements and a first-use or data note.
  A captioned MP4 and its displayed length go in `video` and `duration`.
  With `live`, `film` (`video`, `poster`, `captions`, `duration`, `note`) plays
  one on the page, above it.
  Without a movie, the tour steps through the screenshots.
- The shipped Commonplace movie and extra screenshots come from
  `docs/screenshots/apps/`. Moonmap's images come from
  `moonframehq/moonmap` at v1.0.1 under `docs/screenshots/`. Keep the
  site's copies in sync when refreshing the catalog.
- Preview from the root of `site/` over HTTP. The pages share
  `apps/collection.css`, `apps/seal.svg` and `apps/gallery.js`.

## The plugin list

`site/plugins.json` is what **Plugins…** in every Moonframe app reads, from
<https://moonframe.dev/plugins.json>. [docs/plugins.md](../docs/plugins.md)
has the fields and what a review looks at. Check it with

```sh
python3 website/tools/plugins.py            # the fields, as CI does
python3 website/tools/plugins.py --fetch    # and that each commit is a plugin
```

## Linking to an app

Each plate has an anchor, `#app-<id>`, with the id from `APPS` in
`site/home.js`: <https://moonframe.dev/library/#app-chorus>, for example.
`site/app-links.js` opens a link like that on the app's screenshot in the
viewer, over the plates. The address bar follows the viewer as it steps
through apps, and its Copy link button copies the current one.

## Renderer screenshots

The library page's **GPUI by default. Rune, experimentally.** section uses
`img/rune-*.webp` and full-size `img/full/rune-*.png`. These are captures
from Rune's own headless renderer, explicitly labelled as such. See
[tools/rune-shots.md](tools/rune-shots.md) for the source revisions,
sample-data apps and reproduction commands.

## Patterns

Patterns are hidden from the site for now: nothing links to them, and
`tools/cloudflare.py` sends `/patterns/` to the docs home. To bring them back,
remove that redirect and restore the links in `site/library/index.html`,
`site/docs/index.html` and `site/llms.txt`.

`site/docs/patterns/` reads
`site/docs/patterns/data.js`, generated from the real Luau pattern definitions
and preview mods. The docs offer a searchable category grid and a side-by-side
preview/code detail page, with deep links to each pattern.

```sh
python3 scripts/patterns-data.py
just patterns-check
just pattern-shots  # macOS; exports the app's own GPU frame
```

Previews are real native screenshots in `site/docs/patterns/previews/`, in
light and dark variants. The website identifies them as screenshots; the
interactive previews run in the independent app opened by `just patterns`.
See [the pattern guide](../docs/patterns.md) for authoring and distribution.

The social title, description and image alt text live in `PAGES` in
`tools/og-images.py`; the tool writes them into each page's
`<!-- social -->` block, so edit them there, not in the page (the page's
`<title>` is separate). After changing that copy or `og/card.html`,
re-render the cards (needs Chrome or Chromium; set `CHROME` if it isn't
found):

```sh
python3 website/tools/og-images.py
```

Each card is named by a hash of its bytes (`social/home-1a2b3c4d5e.png`), so
a changed card gets a new URL and social sites fetch it instead of a cached
copy. Old cards are kept, so links shared before a change keep their image;
delete one only once nothing should point at it.

The app pages use a screenshot as their card, with a hash of the file as its
version (`/moonmap/directions.png?v=1a2b3c4d5e`). After replacing one, run
`python3 website/tools/apps.py`: it updates the version in the generated pages
and in the ones written by hand, such as Moonmail's and Moondata's. CI's
`--check` fails while a version is stale.

## The tour film

The film in the tour section is a stylised motion graphic, drawn by
`tools/film/gen.mjs` around the real screenshots and rendered by
`tools/film/render.sh` into `site/film/`. When a feature lands that it should
show, or a screenshot it uses changes, follow
[tools/film/README.md](tools/film/README.md): how the film is built, how to
add a scene, what to check, and the chapter times to move with it.

## Hosting

Two Cloudflare Workers hold only static files: `moonframe-dev` serves
`moonframe.dev` and `moonframe-docs` serves `docs.moonframe.dev`.
`tools/cloudflare.py` lays out their folders from `site/`, whose `_headers` and
`_redirects` they use.

The [`Deploy website` workflow](../.github/workflows/site.yml) runs on pushes
to `main` that change `website/site/`, the tools it runs, or the workflow itself.
It uploads the committed static files without a build step:

```sh
python3 website/tools/cloudflare.py
wrangler deploy --config website/cloudflare/wrangler.site.jsonc
wrangler deploy --config website/cloudflare/wrangler.docs.jsonc
```

In the GitHub repository's **Settings → Environments → website**, restrict
deployment branches to `main` and add environment secrets
`CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`. The deploy job uses this
environment, and fails without them. Production uploads are serialized.
Regenerate and commit any generated pages
or assets before pushing; changes to source tools or mockups alone do not
trigger deployment.

These live in the Cloudflare zone, not in this repository: a redirect rule from
`www.moonframe.dev` to `moonframe.dev`, Always Use HTTPS, and records that say the
domain neither receives nor sends email.
