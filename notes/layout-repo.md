# Layout: tests, demo files, packaging and docs

What each integration test file covers, and what the other files in the repository are for (`showcase.md`, `data/`, `fuzz/`, CI workflows, scripts, the documentation files).

- `tests/` - integration tests split by topic:
  - `ci_scripts.rs` - the CI pipelines: the FreeBSD package checksum
    check of `scripts/fetch-freebsd-gtk.py` (through `python3`, skipped
    without it), that `release.yaml` keeps its supply-chain checks, and
    that its FreeBSD link flags are target-scoped (no step-wide
    `RUSTFLAGS`); the weekly check's workflow (triggers, permissions, image
    and cargo-deny version shared with `release.yaml`, no actions, only
    `GITHUB_TOKEN`) and `scripts/advisory-issue.py` (report
    reading, escaping, refusing untrusted reports, the issue decisions, and
    an end-to-end run against a stand-in `gh`)
  - `render.rs` - the renderer: one group of tests per block type
    (paragraphs, headings, lists, block quotes, code blocks, rules, tables,
    math, Mermaid) and per inline style (emphasis, strong, strikethrough,
    inline code, links, images), plus standalone-image detection (including
    list items, block quotes, a formula or image next to the image, and
    trailing text), image resolution, image placeholders and
    the Pango markup for table cells
  - `links.rs` - link resolution (web, mail, local, relative, Markdown,
    anchor, ignored schemes, a `file:` URL with a host), image destination
    resolution (local, remote, unsupported, percent-decoding), fragment
    decoding, heading slugs (including dropping a trailing hyphen), finding
    the headings of a text block, the anchor registry, `file_uri`,
    `LinkRanges`, and the links inside label text
  - `graphics.rs` - rasterizing, math and mhchem, Mermaid diagrams (several
    types, labels, scale, errors), image decoding (PNG, JPEG, SVG,
    premultiplication, Exif orientation, no enlargement at a device scale,
    zoom, the inline cap and shrinking, and a raster image embedded in an
    SVG), the size limit (ten screens, `zoom_limit`, oversized SVGs,
    formulas, PNGs and a PNG bomb refused, zoom stopping at the limit for
    formulas, diagrams and images), the memory budget (the default, and one
    from the settings refusing images, SVG files, formulas and diagrams,
    kept apart from the default in the cache), filling in whole documents,
    that the showcase fixture renders, and that the root `showcase.md`
    renders with no fallbacks at all (every formula and diagram `Ok`)
  - `layout.rs` - the `md_viewer::layout` functions
  - `search.rs` - the find bar's matcher and navigation helpers (modes,
    smart case, ignore case, regex, Unicode folding)
  - `progressive.rs` - numbering and placing graphics (including images:
    text-only, non-local skipped, standalone flag), `Progress`,
    `zoom_order`, `Phase`, worker counts and the `Pool` (delivers every
    result, stops when cancelled or dropped)
  - `zoom.rs` - zoom steps, clamping, scroll accumulation, the home level
    and the zoom CSS
  - `settings.rs` - the settings: defaults, round trip, bad and
    out-of-range values, text that is not a key file, `initial_zoom`,
    `budget_bytes`, `physical_factor`, creating the file on first run,
    leaving existing (valid, invalid, unreadable) files untouched, a file
    that cannot be created, and saving
  - `cli.rs` - the binary end to end, each run with its own empty
    `XDG_CONFIG_HOME`: `--version`, `--help` and argument errors always
    (creating no settings file); with a display (`DISPLAY`/`WAYLAND_DISPLAY` set) also an
    unreadable file (status 1), the empty start window (no `FILE`),
    opening both fixtures, the root `showcase.md` and a large generated
    document, and closing that one while it is still loading, checking
    that the viewer stays up, prints no GTK criticals and exits 0 on
    SIGTERM; the first run creating the settings file, and a hand-written
    one being used and left alone (an unreadable one reported once).
    Without a display those tests print "skipped" and pass
  - `desktop.rs` - the files in `data/`: the `.desktop` file agrees with
    `APP_ID`, `APP_NAME` and `MARKDOWN_MIME_TYPES` and passes
    `desktop-file-validate` (skipped if not installed), the icons render at
    their sizes (the symbolic one with fills only), and both the `.deb`
    assets and the FreeBSD staging in `release.yaml` install every file
  - `fixtures/showcase.md` - a terse document using every supported
    feature (paragraph images inline and standalone, and an image in a table
    cell) plus one deliberately broken diagram; the tests' copy, with exact
    expected counts (the human demo is the root `showcase.md`)
  - `fixtures/cat.svg` - a small local image the showcase fixture references,
    so the image path (resolve, decode, render) is exercised end to end
  - `fixtures/fallbacks.md` - formulas and diagrams that fail to render and
    math in aligned table cells, for the GUI's fallback paths
  - `fixtures/cargo-deny-advisories.json` - a trimmed real
    `cargo deny --format json check advisories` report (cargo-deny 0.22.2:
    two vulnerabilities, one with and one without a fix, a yanked crate, a
    log line and the summary) for the issue script's tests
  - `hidden.rs` - the `md_viewer::hidden` helpers and that code and inline
    code keep (copy) or write out (display) their hidden characters
  - `document_io.rs` - reading a document from disk, including failure paths,
    the window title, and the opening decisions (`Origin`, `open_target`,
    `chooser_folder`)
  - `menu.rs` - the right-click menu's items per surface and when they are
    enabled
  - `version.rs` - that `VERSION` is one `X.Y.Z` line, that `version()`
    reports it, and that the copy in `Cargo.toml` matches it
- `showcase.md` - the demo for humans (`cargo run -- showcase.md`): a
  humorous coffee-machine incident report using every supported feature -
  all heading levels, inline styles, nested lists and quotes, task lists,
  code, four tables (aligned, wrapping, math, chemistry and image
  placeholders in cells), paragraph images (inline and standalone),
  inline and display math including differential equations, mhchem, and
  flowchart, sequence, Gantt, pie, class and state diagrams. Everything in
  it must render (no fallbacks; `root_showcase_renders` enforces this);
  failure paths belong in `tests/fixtures/fallbacks.md`. Check new math or
  diagrams in it visually, since mathra also returns `Ok` for unknown
  commands
- `data/` - desktop integration, installed by both packages:
  `io.github.TheHolm.md_viewer.desktop` (listed in the app grid, offered for
  `text/markdown`) and the icons under `icons/hicolor/` (`scalable/apps`,
  full colour, and `symbolic/apps`, fills only). GNOME matches a window to
  the `.desktop` file by the application ID, so every name here must be
  `APP_ID`
- `VERSION` - the app version, one `X.Y.Z` line; the single source of the
  version
- `Cargo.toml` - package metadata (its `version` is a copy of `VERSION`),
  dependencies, the `tempfile` dev-dependency and the `cargo-deb` metadata
  (including `assets`: the binary, docs and every file in `data/`)
- `fuzz/` - cargo-fuzz targets (see "Fuzzing" in `testing-and-tooling.md`), a workspace of its own
- `deny.toml` - the `cargo deny` configuration the release pipeline checks:
  security advisories and yanked crates, allowed licences (AGPL-compatible),
  crates.io only, and the networking crates of `tests/no_network.rs` banned
  (that test checks the two lists agree)
- `.woodpecker/release.yaml` - the Woodpecker CI workflow: on `v*` tags it
  first checks the tag and `Cargo.toml` against `VERSION`, then (step
  `test`) runs `cargo fmt --check`, `cargo deny check` and `cargo test
  --locked` under `xvfb-run`, then builds (all with `--locked`) a Debian trixie `.deb`, an Ubuntu 26.04 `.deb` and a FreeBSD `.pkg`,
  then publishes them to the GitHub mirror's Releases (needs a
  `github_token` secret in Woodpecker). Every package step is required and
  checks that its package contains the binary, the `.desktop` file and the
  icon.
- `.github/workflows/advisories.yml` - the weekly dependency security check,
  run by GitHub Actions on the GitHub mirror only (see
  `ci-and-packaging.md`): `cargo deny check advisories` on `master` weekly,
  by hand and on pushes changing `Cargo.lock` or `deny.toml`, with the
  result kept in one GitHub issue labelled `cargo-deny`
- `scripts/` - CI helpers: `check-version.sh` (checks `VERSION` is `X.Y.Z`,
  that `Cargo.toml` matches it and, given a tag, that the tag is
  `v<VERSION>`), `build-freebsd-pkg.py` (writes a `.pkg` from a staged
  install tree; its version defaults to `VERSION`), `fetch-freebsd-gtk.py` (downloads the GTK4/libadwaita
  FreeBSD cross sysroot from `pkg.freebsd.org`), `extract-release-notes.sh`
  (renders one release's section as a GitHub Release body) and
  `advisory-issue.py` (turns a cargo-deny JSON report into the weekly
  check's GitHub issue through `gh`)
- `AGENTS.md` - rules for coding agents working on this repository
- `notes/` - persistent facts and knowledge about the project, one file per
  topic; `notes/index.md` lists them
- `BUGS.md` - known bugs and limitations (planned features go in the
  README's TODO list instead)
- `RELEASE_NOTES.md` - per-version release notes; the matching `## vX.Y.Z`
  section is what a release publishes
- `README.md` - user-facing usage, build instructions and the TODO list of
  planned features
- `LICENSE` - AGPL v3
