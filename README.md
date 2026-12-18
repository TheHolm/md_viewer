# md_viewer

A simple GTK4/libadwaita program for viewing Markdown documents. It opens a
file, renders it read-only in a scrollable window, and never modifies it.

# THIS IS VIBE CODED GARBAGE, USE AT YOUR OWN RISK

I did not check what is in the code at all, so who knows what it is really doing.

# How to use

```
md_viewer [FILE]
```

Without a file the window offers an "Open…" button. The Open button in the
header bar (or Ctrl+O) picks another document, which opens in a new window;
Ctrl+W closes a window.

Zoom with Ctrl+mouse wheel, Ctrl+plus / Ctrl+minus (Ctrl+0 returns to the
default zoom, 100% unless changed in Preferences) or a touchpad pinch, from
50% to 300%: text, tables, code, formulas and diagrams all grow, and the
part you are reading stays in place. The header bar shows the zoom when it
is not the default (click it to reset). Nothing is
drawn larger than ten screens: a document with a very large picture stops
zooming in where that picture reaches the limit (the zoom then shows
"(max)"), and a graphic too large even at 100% shows "too large" in its
place.

Find text with Ctrl+F or `/`: matches are highlighted in the text, tables
and code, marked on the scrollbar, and a matching label inside a diagram
highlights the whole diagram. Image alt text is searchable too: a
standalone or table-cell picture is outlined on a match, and an inline
picture is counted and marked on the scrollbar (but not outlined, since it
is drawn inline with the text). Search covers the whole document from the
moment it opens, even the parts not yet rendered; while content is still
being drawn (diagram labels and the sources of formulas that could not be
rendered appear as they are drawn), the match count is followed by "…" until
every result is in. Step through matches with Enter / `n` / `N`
(or Ctrl+G / Ctrl+Shift+G) and the up/down buttons in the find bar. Escape
closes the bar but keeps the highlights so `n`/`N` still work; a second
Escape clears the search. A button next to the search field switches
between smart case (the default), ignore case and regular expressions.

Large documents appear quickly: the first screen is shown as soon as it is
ready (a spinner fills the window until then), and the rest is added below
while a small spinner in the header bar turns. Very large documents render
only what is near the view: formulas and diagrams far below the window are
drawn as you scroll to them instead of all at once. Formulas and diagrams
are drawn on all CPU cores. Installed from a package, MD Viewer is also in
the desktop's app grid and in "Open With" for Markdown files.

The document is shown with headings, emphasis, strong text, strikethrough,
inline code, block quotes, ordered/unordered and task lists, horizontal
rules, and:

* **Code blocks** as cards with their language and a copy-to-clipboard
  button; long lines scroll sideways. Characters that are invisible or
  reorder the text (bidirectional controls, zero-width and control
  characters) are shown written out as `<U+202E>` in code, and a code block
  containing any says so ("⚠ hidden characters"); the copy button copies
  the code exactly as written.
* **Tables** as real grids: shaded header, striped rows, column alignment,
  formatting inside cells, and long cells wrapped. Tables wider than the
  window scroll sideways.
* **Math** in LaTeX: `$…$` inline and `$$…$$` on its own line, as in KaTeX.
* **Chemistry** with mhchem inside math: `$\ce{2H2 + O2 -> 2H2O}$`,
  `$\pu{123 kJ/mol}$`.
* **Mermaid diagrams** in ` ```mermaid ` code blocks: flowcharts, sequence
  diagrams, Gantt charts, pie charts, class and state diagrams and the other
  Mermaid diagram types.
* **Clickable links** in text and table cells: web links open in the
  browser and `mailto:` links in the mail client (the viewer itself never
  fetches anything from the network), Markdown files open in the viewer,
  relative paths resolve against the document, and `#fragment` links scroll
  to the matching heading. Local images, PDFs, plain text, audio and video
  in common formats open in their application; any other local file asks
  first, saying why it is potentially dangerous. So do web links that hide
  their real site behind a user name or lead to your own computer or local
  network, and `mailto:` links that ask the mail client to attach a file.
  Other link types (`javascript:`, `data:`, `ftp:`, ...) are never opened.
  Hovering a link says what clicking it does.
* **Right-click menu**: Copy and Select All on text, table cells and code
  blocks (Select All in a cell or code block selects only that cell's or
  block's content), Copy Code on code blocks, Copy Image on pictures and
  diagrams, and Open Link / Copy Link over a link. The menu key and touch
  long press still show GTK's own menu.
* **Local images**: `![alt](path)` is loaded from disk and shown - alone on
  a line scaled to the window width, inline with the text at about the line
  height, or inside a table cell. Relative paths resolve against the
  document. An image that is a link's content is clickable, and an image's
  alt text can be found with the search bar. Network images (`http`/`https`)
  are **not supported, and never will be**: the viewer deliberately loads
  nothing over the network. An image that cannot be shown says why in its
  placeholder (`[image: <alt> — <reason>]`).

A formula or diagram that cannot be rendered is shown as its source, with
the reason. An image that cannot be loaded (missing file, unreadable format
or a network address) shows a `[image: <alt> — <reason>]` placeholder, and
raw HTML is shown as plain text.

`showcase.md` at the top of the repository shows every feature in one
(slightly silly) document - an incident report about a coffee machine, with
tables, differential equations, chemistry, and flowchart, sequence, Gantt,
pie, class and state diagrams:

```
md_viewer showcase.md
```

(`tests/fixtures/showcase.md` is a terser fixture used by the test suite.)

Everything is rendered natively in Rust (math with
[mathra](https://crates.io/crates/mathra), diagrams with
[merman](https://crates.io/crates/merman), drawn with
[resvg](https://crates.io/crates/resvg)): no browser engine or JavaScript is
involved. The output is close to KaTeX and mermaid.js but not pixel
identical.

# Settings

The main menu (the menu button at the right of the header bar) has
Preferences, also opened with Ctrl+, (comma):

* **Style**: follow the desktop's light/dark preference, or always light or
  always dark. Formulas are redrawn in the new text colour when it changes.
* **Default Zoom**: the zoom new windows open at and Ctrl+0 returns to.
* **Remember Last Zoom**: open new windows at the zoom last used instead.
* **Same Physical Size on Every Monitor**: scale the whole page by each
  monitor's pixel density (from the size in millimetres the monitor
  reports), so it is the same size on a HiDPI laptop and on an external
  monitor. Off, the page keeps its logical size, as GNOME does. Monitors
  that report no believable size are left at the logical size.
* **Memory per Document**: how much memory (in MiB, 128 to 8192, 1024 by
  default) one document's pictures may hold; pictures far from the view are
  dropped beyond it and drawn again when scrolled to.

The bottom of the dialog shows the version, the author and the project's
GitHub address on one line, as plain text (it is not a link, so the viewer
opens nothing). Changes apply at once to every open window. The settings are kept in
`$XDG_CONFIG_HOME/md_viewer/settings.ini` (usually
`~/.config/md_viewer/settings.ini`), created with the defaults on the first
run. It is a plain key file with a comment for every key, so it can be
edited by hand; a missing or invalid value takes its default, and a file
the viewer cannot read is reported on the terminal and left alone. This is
the only file the viewer ever writes.

# Target platforms

Tagged releases ship ready-to-install amd64 packages on the GitHub Releases
page:

* Debian trixie `.deb`
* Ubuntu 26.04 `.deb`
* FreeBSD 15 `.pkg`

All three are built for every release; the FreeBSD package is cross-compiled
on Linux against FreeBSD 15 packages.

Each release also has a `SHA256SUMS` file. To check a download, put it next
to the package and run (on Linux and FreeBSD alike):

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

This catches a corrupted or truncated download. It is not a signature: the
file comes from the same release page as the packages. The binaries also
carry their dependency list (built with `cargo auditable`), so
`cargo audit bin /usr/bin/md_viewer` can check an installed copy for
dependencies with known security advisories.

# Compiling

Needs Rust 1.98 or newer and the development files of GTK 4.18 and
libadwaita 1.7 or newer (the versions in Debian trixie, the oldest supported
platform). On Debian/Ubuntu:

```
sudo apt-get install pkg-config libgtk-4-dev libadwaita-1-dev
git clone git@github.com:TheHolm/md_viewer.git
cd md_viewer
cargo build --release
```

The compiled executable will be in `target/release/md_viewer`.

The packages also install a `.desktop` file and icons from `data/`; desktops
use them for the app's name and icon (GNOME shows a generic icon without
them). To get them for a binary built from source, install them for your
user:

```
install -Dm644 data/io.github.TheHolm.md_viewer.desktop -t ~/.local/share/applications
install -Dm644 data/icons/hicolor/scalable/apps/io.github.TheHolm.md_viewer.svg -t ~/.local/share/icons/hicolor/scalable/apps
install -Dm644 data/icons/hicolor/symbolic/apps/io.github.TheHolm.md_viewer-symbolic.svg -t ~/.local/share/icons/hicolor/symbolic/apps
```

The `.desktop` file runs `md_viewer`, so it must be on your `PATH`.

# Versioning

The app version lives in the `VERSION` file and nowhere else; `md_viewer
--version` prints it. `Cargo.toml` carries a copy because cargo needs one, and
`cargo test` fails if the two differ. Before tagging a release, check that
everything agrees:

```
bash scripts/check-version.sh v$(cat VERSION)
```

# Testing

The non-GUI logic (file reading and Markdown rendering) lives in a library
crate (`src/lib.rs`) so it can be tested without a display. Run the test
suite with:

```
cargo test
```

Line coverage is generated with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov):

```
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
cargo llvm-cov --tests
```

`tests/cli.rs` also starts the GUI when a display is available and skips
those tests otherwise. To cover the GUI on a headless machine, run the tests
under a virtual display:

```
Xvfb :77 &
DISPLAY=:77 GDK_BACKEND=x11 GSK_RENDERER=cairo cargo llvm-cov --tests
```

# TODO

Planned features. Known bugs are listed in `BUGS.md`.

* Automated interactive/GUI tests. Most of `main.rs` that needs input events
  (the find bar, zoom, link clicks, the copy button, the file chooser and
  error dialog) is only checked by hand today (see the testing gaps in
  `BUGS.md`). The plan is an in-process GTK harness that registers an
  `adw::Application`, opens a fixture, pumps the GLib main loop and drives
  those paths by emitting signals, plus optional `xdotool` scripts on Xvfb
  for the real event path.
* Investigate loading pictures only as the document is scrolled (and
  dropping them again far from the view), instead of keeping every
  rendered graphic: search still needs a light preload of what pictures
  contribute (diagram labels could come from the laid-out SVG alone, without
  drawing pixels).
* Reload a document when it changes on disk.
* An error popup instead of a message on STDERR for a bad `FILE` argument.
* Package as Flatpak and publish on Flathub.
* Sandbox the parsing and rendering: run it in a separate process of the
  viewer that has no network access and cannot write files or start
  programs (Landlock and seccomp on Linux, Capsicum on FreeBSD), talking to
  the window over a pipe, so a bug in a parser or decoder cannot reach the
  user's files. Killing that process would also give rendering a real time
  limit.
* A weekly dependency security check: a scheduled Woodpecker workflow
  (`.woodpecker/advisories.yaml`, triggers `cron: advisories` and `manual`)
  that runs the pinned `cargo deny check advisories` on `master` and opens
  a GitHub issue on `TheHolm/md_viewer` when a new advisory or yanked crate
  affects `Cargo.lock`, so it is found before the next tag fails. The plan:
  - The issue body is built from cargo-deny's JSON report by a script that
    keeps only the advisory ID, title, crate, version and fix; never raw
    log lines, paths, pipeline links or `CI_*` values, which contain the
    private Gitea hostname.
  - One open issue with a `cargo-deny` label: comment when the findings
    change, close it when a run passes.
  - Its own fine-grained GitHub token (Issues read/write on this repo
    only) as a Woodpecker secret limited to cron and manual events, not
    the release `github_token`.
  - Tests in `tests/ci_scripts.rs` for the triggers, the pinned and locked
    install, the token used and the sanitised issue text.
  - By hand: create the token and secret, and a Woodpecker cron job named
    exactly `advisories` on `master` (a mismatched name never runs and
    shows no error).
