# Landing page

The public page of slaq. Plain static files: no build step, no dependencies
besides Google Fonts.

| File | What it is |
|---|---|
| `index.html` | The whole page: markup, styles and scripts. |
| `favicon.svg` | The mark, in the design system's colours. |
| `screenshot.webp` | `docs/screenshot.png` at 1440 px, as WebP. Regenerate it when that changes. |
| `apple-touch-icon.png`, `icon-192.png`, `icon-512.png` | `favicon.svg` rendered at those sizes, for phones and `site.webmanifest`. |
| `og.png` | The 1200×630 link preview (Slack, X, Telegram…). It repeats the headline: redo it when that changes. |
| `site.webmanifest` | Name, colours and icons for "add to home screen". |

The absolute URLs in the `<head>` (`canonical`, `og:url`, `og:image`) assume
`https://slaq.512b.it/`: change them if the page moves.

The 89% in the headline is (1000 − 113) / 1000 from the README figures; change both together.

Colours come from `design-system/slaq/MASTER.md`. The demo in the page is HTML
with made-up people, not the app: keep its names in step with the demo data
used for `docs/screenshot.png`.

## What is live in the page

- **Memory grid.** One square per MiB, with the README's figures (official
  client ~1000 MiB, slaq 113 MiB). Change `MEM` in the script if new
  measurements replace them, and the hero text with it.
- **Demo window.** Sidebar folders (each with its coloured line) under the
  "To read" and "Frequent" copies, names in their avatar's colour, a "New"
  line on opening an unread conversation, reactions, sending (with a canned
  reply), a huddle on `F2` and the Light theme mod behind a consent dialog.
  Keep `FOLDERS` in step with the folders of the README screenshot's showcase.
- **Mods sandbox.** Grants use the real capability names from
  `docs/mods/capabilities.md`. The LLM host is a placeholder
  (`llm.example.com`).
- **Download.** On load the page asks GitHub's API for the latest release and
  points the button at its `*-linux-x86_64.zip`. If the call fails, the button
  stays on the releases page.

## Try it locally

```bash
cd site && python3 -m http.server 8787
```

## Deploy

GitHub Pages, from this repository: `.github/workflows/pages.yml` uploads
`site/` on every push to `main` that touches it (or by hand, from the Actions
tab). The domain is `slaq.512b.it`, a DNS CNAME to `dangerblack.github.io`;
`site/CNAME` and the repository's Pages settings name it. Everything in
`site/` is published, this README included.

`install.sh` is the one-line installer the page offers
(`curl -fsSL https://slaq.512b.it/install.sh | sh`): it fetches the latest
release zip, checks its SHA-256, and runs the `install.sh` inside it
(`data/install.sh`). It needs a release from 0.11.17 on.
