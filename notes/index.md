# Notes index

Persistent facts and hard-won knowledge about `md_viewer`, one file per
topic, for anyone (human or agent) working on it. Rules for agents are in
`AGENTS.md`; known bugs and gaps are in `BUGS.md`.

**Search here first.** Each line below says what a file covers, so you can
find the right one (or `grep -r` this folder) without reading them all.

The topics are not fixed: agents add, split, merge, rename and remove files
as the knowledge changes. Whenever you do, update this index in the same
change (one line per file, a one-line description of what it holds), and
fix every reference to a file you moved. Keep each file about one topic and
small enough to read at once; when one grows past a few hundred lines or
turns into a mix, split it. Put a new fact in the file whose topic it
belongs to, and create a new file when none does.

## Orientation

- [overview.md](overview.md) - what the viewer is, its read-only and
  no-network promises, the supported platforms and release packages
- [stack.md](stack.md) - the language, toolchain and every crate used, and
  why (pure Rust rendering, GTK/libadwaita feature levels)
- [rendering-model.md](rendering-model.md) - how Markdown becomes the page,
  as the user sees it: lists, tables, math, code cards, loading, zoom,
  images, links, search
- [versioning.md](versioning.md) - where the version lives and how to
  change it
- [commands.md](commands.md) - build, run, test, coverage, packaging and
  release commands; build dependencies

## Code and repository map

- [layout-gui.md](layout-gui.md) - the GUI in `src/main.rs`: windows,
  sessions, progressive rendering, zoom, tables, search wiring
- [layout-library.md](layout-library.md) - the library modules (`lib.rs`,
  `graphics`, `progressive`, `settings`, `zoom`, `layout`, `search`, `menu`,
  `hidden`, `links`) and what each does
- [layout-repo.md](layout-repo.md) - what each test file covers, the demo
  and fixture files, `data/`, `fuzz/`, the CI workflows, scripts and the
  documentation files

## Features and gotchas by topic

- [gtk-quirks.md](gtk-quirks.md) - GTK 4 / Pango / text view behaviours
  that cost time: scroll policies, coordinates, selectable labels,
  controllers, markup vs attributes
- [right-click-menu.md](right-click-menu.md) - the viewer's context menu:
  event capture, Select All and Copy scopes, popover traps
- [links.md](links.md) - link safety rules, anchors and slugs, scrolling to
  not-yet-rendered headings, click handling, file checks
- [search.md](search.md) - case folding, regex over embedded objects,
  offsets, refreshing while loading, find shortcuts
- [images.md](images.md) - local image decoding, premultiplication, cache
  key, inline vs standalone, images in links and cells
- [graphics.md](graphics.md) - formulas (mathra) and diagrams (merman):
  quirks, which font draws what, font loading, timings
- [memory-budget.md](memory-budget.md) - the per-document pixel budget,
  dropped graphics, caches and their locking
- [loading-and-scrolling.md](loading-and-scrolling.md) - frame callback,
  held scroll spot, render jobs, slow graphics, startup signal handling
- [safety-and-limits.md](safety-and-limits.md) - hostile-input defences:
  no-network test, limited reads, size caps, deadlines, SVG cost check
- [settings-and-display.md](settings-and-display.md) - monitor scales,
  physical-size factor, light/dark switching
- [ci-and-packaging.md](ci-and-packaging.md) - FreeBSD package checksums,
  cargo auditable with cargo deb, cross-build flags, `cargo deny` failing
  a tag on advisories published after the merge, the weekly advisories
  check on GitHub Actions and its issue
- [testing-and-tooling.md](testing-and-tooling.md) - headless GUI runs
  (Xvfb, xdotool, screenshots), GUI tests and settings, fuzzing, checking
  graphics visually
