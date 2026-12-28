# Release Notes

History of tagged `md_viewer` releases. Each entry has a **User-facing
changes** summary (what also appears in the GitHub Release body) and a
**Details** section with the low-level technical narrative. New entries are
added at the top. `scripts/extract-release-notes.sh` prints just one release's
section for the GitHub Release body.

## v0.11.2 — Dependency security update

### User-facing changes

- Updated a third-party library to replace a version that was withdrawn
  upstream. The viewer behaves exactly as in v0.11.1.

### Details

- The weekly `advisories` GitHub Actions check (`.github/workflows/advisories.yml`)
  caught `field-offset` 0.3.6, pulled in transitively through `gtk4`,
  being yanked from crates.io (along with 0.3.2 through 0.3.7; the
  maintainer published 0.3.8 the same day). Fixed with a targeted
  `cargo update -p field-offset` (0.3.6 -> 0.3.8); nothing in `Cargo.toml`'s
  dependencies changed.

## v0.11.1 — Dependency security updates

### User-facing changes

- Updated third-party libraries to fix three security advisories in the
  JSON parser used by the formula and diagram renderers (RUSTSEC-2026-0649,
  RUSTSEC-2026-0650, RUSTSEC-2026-0659) and to replace library versions
  that were withdrawn upstream. The viewer behaves exactly as in v0.11.0;
  this release also publishes the v0.11.0 features, whose packages were
  never built.

### Details

- The v0.11.0 tag pipeline stopped at `cargo deny check` (step `test`), so
  no v0.11.0 packages were published: advisories and yanks published after
  the v0.11.0 merge hit crates in `Cargo.lock`. Nothing in `Cargo.toml`'s
  dependencies changed; only the lock was updated, with a targeted
  `cargo update -p` of the flagged crates:
  - `serde_json` 1.0.154 -> 1.0.157 (RUSTSEC-2026-0649: RawValue from a Map
    skipped JSON validation; RUSTSEC-2026-0650: stack overflow via nested
    RawValue bypassing the depth limit; RUSTSEC-2026-0659: non-UTF-8 error
    message for `bool` map keys). It comes in through mathra and merman
    (dugong, merman-core, merman-render, htmlize).
  - `serde`, `serde_core`, `serde_derive` 1.0.229 -> 1.0.230 (yanked; the
    three pin each other exactly, so they move together).
  - `pin-project-lite` 0.2.17 -> 0.2.19 (yanked; via glib/gio's
    futures-util).
- The `sha2 v0.11.2` yanked warning in the CI log came from cargo-deny's own
  lock during `cargo install cargo-deny --locked`, not from ours (we lock
  `sha2` 0.11.1), and does not fail the pipeline.

## v0.11.0 — Right-click menu

### User-facing changes

- A right click now opens the viewer's own context menu instead of GTK's
  (which popped up Copy / Select All on table cells and code blocks and
  something different on the text):
  - **Text**: Copy and Select All; over a link also Open Link and Copy
    Link; over an inline image also Copy Image.
  - **Table cells**: Copy and Select All, plus the link items over a link.
    Select All selects only the content of that cell, never the rest of
    the table or page. (In a cell holding formulas or images the whole cell
    is tinted instead, and Copy takes its text; a drawn formula contributes
    nothing to the copy.)
  - **Code blocks**: Copy and Select All (the card's code only) and Copy
    Code, which copies the whole code exactly as written, like the card's
    copy button.
  - **Pictures and diagrams**: Copy Image, plus Open Link and Copy Link for
    a picture that is a link's content.
  Open Link goes through the same safety checks as a left click. Copy Link
  copies the destination as written in the document; nothing is fetched.
- Not yet covered: the menu key, Shift+F10 and a touch long press still
  show GTK's own menus on text and selectable labels.

### Details

- `md_viewer::menu` (new, pure): `Surface`, `Context`, `Item`, `items`
  (which items a menu has, in order) and `enabled` (Copy needs a
  selection, Copy Image needs finished pixels).
- A capture-phase `EventControllerLegacy` on the document's scroller
  (`Session::install_context_menu`) takes the secondary button press and
  release before any child sees them (returning `Stop`), which is what
  keeps the labels' and text view's own popups from opening. The widget
  under the pointer (`pick`) is classified by walking up its parents
  (`Session::menu_target`): `md-image`/`md-diagram` card, `md-code` card,
  `md-cell` cell, else the text view. Anything else (the scrollbars) is
  left alone.
- The menu is a `GtkPopoverMenu` built from a flat `gio::Menu` (sections
  were cut short by GTK 4.18), with the actions in a per-popover `ctx`
  action group, parented to the scroller and unparented when closed.
- Select All in a plain cell or a code block selects its label, which also
  deselects everything else (GTK keeps one selected label, through the
  primary selection) and the text view's selection. A cell that holds
  formulas or images is a row of labels (`.md-cell-rich`) that GTK cannot
  select together, so Select All marks the cell (`md-cell-selected`, drawn
  tinted) until the next press in the document, and Copy takes all its text.
- `Session` keeps the links of each clickable label and linked picture
  (`widget_links`) so the menu can find the link under the pointer.
- `ScaledTexture::pixels` gives the `gdk::Texture` Copy Image puts on the
  clipboard (none while the picture is a spinner or a message).

## v0.10.1 — Tables

### User-facing changes

- Fixed links in table cells: the clickable area, pointer cursor and
  tooltip were at the top of the cell instead of over the link text
  whenever the row was taller than the text (for example next to a cell
  that wraps onto several lines), and clicking a link did nothing at all.
  A link now opens when the mouse button is released over it, provided the
  click selected nothing; dragging from a link selects text as in any other
  cell, and the pointer stays a hand over the link after a click.

- Tables now use the width of the window to get shorter: a cell wraps
  only as much as the window requires, instead of at about 40 characters,
  and the table follows the window as it is resized (wider windows
  unwrap cells, narrower ones wrap them more). A table never gets wider
  than it needs to lose height, and a small table is not stretched.
- A drag that starts anywhere in a table cell (its padding, or the empty
  space beside or below its text) now selects the cell's text, so all of a
  cell can be selected.
- A window with a wide table or code block can be made narrower again
  (it was stuck at about its widest width).

### Details

- Table width: `layout::table_fit` takes the table's narrowest and
  natural widths and a `height_at(width)` measure, starts from the
  natural width capped at the window and binary-searches for the
  narrowest width with the same height. `Resizable` caches the result per
  table until the view width or the table's measured widths change. The
  cells' 40-character cap (`CELL_WRAP_CHARS`) is gone.
- Cell selection: the cell's padding moved from the frame (`.md-cell`) to
  the label (`.md-cell-text > label`), which now fills the cell, as GTK
  only starts a selection on the label itself.
- Window width: the document scroller's horizontal policy is `External`
  (was `Never`, which made the window's minimum the widest widget), and
  `Resizable` is sized from the scroller's width.
- `label_link_at` gave the pointer position, which is relative to the label
  widget, straight to the label's Pango layout. A label stretched by its
  row draws the layout at an offset (`Label::layout_offsets`, from its
  alignment), so the hit zone was shifted by that offset. The offset is
  now subtracted first. Click, cursor and tooltip share the function, so
  all three are fixed.
- A table cell is a selectable `GtkLabel`, whose own click gesture claims
  every press and so cancelled the `GestureClick` the viewer put on it. The
  click is now watched by a capture-phase `EventControllerLegacy`, which sees
  the button events without claiming them. The press remembers the link
  under it; once the label has handled the release, the link opens if the
  release is on the same link and nothing is selected
  (`label_click_target`, `layout::link_click_completes`). The pointer cursor
  is set again afterwards, because the label resets it to the text cursor
  when pressed.

## v0.10.0 — Settings and a Preferences dialog

### User-facing changes

- A Preferences dialog (the new main menu button in the header bar, or
  Ctrl+,) with settings that are kept between runs:
  - **Style**: follow the desktop's light/dark preference (as before), or
    always light, or always dark.
  - **Default Zoom**: the zoom new windows open at; Ctrl+0 and clicking
    the zoom indicator return to it, and the indicator is hidden there.
  - **Remember Last Zoom**: open new windows at the zoom last used instead.
  - **Same Physical Size on Every Monitor**: scale the whole page by the
    monitor's pixel density (from the size it reports), so text and
    pictures are the same size on a HiDPI laptop and an external monitor.
  - **Memory per Document**: how much memory one document's pictures may
    hold (128 MiB to 8 GiB; 1 GiB as before by default).
  Changes apply at once to every open window.
- The bottom of the Preferences dialog quietly shows the application's
  version, the author and the project's GitHub address, as plain text on
  one dimmed line (for example `MD Viewer v0.10.0 · by TheHolm · https://...`).
- The settings are saved in `~/.config/md_viewer/settings.ini`
  (`$XDG_CONFIG_HOME`), created with the defaults on the first run. It can
  be edited by hand: every key has a comment, a missing or invalid value
  takes its default, and the viewer never rewrites a file it could not
  read. This is the only file the viewer writes; documents are still never
  modified.
- Formulas follow a switch between light and dark while a document is open
  (they used to keep the old text colour until the document was reopened).

### Details

- Version 0.9.0 → 0.10.0 (new feature: settings).
- New module `md_viewer::settings`: `Settings` (`parse`/`parse_checked`
  through a GLib `KeyFile`, `serialize`, `normalized`, `initial_zoom`,
  `budget_bytes`), `ColorScheme`, `nearest_step`, `clamp_zoom`,
  `clamp_budget`, `physical_factor` (logical pixels per inch over 96,
  rounded to hundredths, clamped to 0.5-2.0, 1.0 for a monitor narrower than
  100 mm), `config_path`, `load_or_create` (creates a missing file; never
  changes an existing one) and `save` (temporary file, then rename).
- `Zoom` has a home level (`with_home`, `home`, `set_home`, `at_home`):
  `reset` returns to it and the indicator is hidden there.
- `RasterSettings` carries the memory budget (`budget`), which is part of
  the formula and image cache keys; `graphics::zoom_limit_within` refuses
  against it (`zoom_limit` keeps the default `DOCUMENT_BUDGET`).
- GUI: `Prefs` (the shared settings: loaded in `startup` after the command
  line is parsed, so `--help`/`--version` create nothing; changes applied
  to every window and saved 500 ms after the last one and at quit),
  `preferences_dialog` (`adw::PreferencesDialog`, `win.preferences`),
  `DocWindow::effective_zoom` (zoom times the physical-size factor, with
  the document's limits divided by the factor), `Session::recolor` (after
  `adw::StyleManager`'s `dark`/`high-contrast` notify, once GTK has
  recomputed the text colour) and `Session::set_budget`. Only zoom changes
  the user makes are remembered, not a document's ceiling.
- `md_viewer::{AUTHOR, REPO_URL, about_line}` feed a footer group at the
  bottom of the Preferences dialog: one dimmed, selectable `gtk4::Label` of
  plain text (no markup, nothing clickable). Tests in `tests/version.rs`
  and `prefs_checks`.
- Tests: `tests/settings.rs`; home-level zoom tests; budget tests in
  `tests/graphics.rs`; `tests/cli.rs` runs every child with its own
  `XDG_CONFIG_HOME` and checks the file is created on first run, left alone
  when hand-written, and that an unreadable one is reported once; the GUI
  unit tests (`prefs_checks`) cover the default and remembered zoom, the
  physical-size factor, the budget, recolouring after a real dark switch,
  the dialog's rows and saving, with the settings kept in memory so the
  tests never touch the user's file.

## v0.9.0 — Safer links, visible hidden characters, hardening against crafted documents

### User-facing changes

- `mailto:` links that ask the mail client to attach a file (`attach=`,
  `attachment=`, however they are spelled) or pass anything else than the
  recipients, subject and body now ask before opening, like dangerous local
  files: such a link could make the mail client attach a private file (an
  SSH key, say) to an email.
- Web links whose address hides the real site behind a user name
  (`https://bank.example%2F@evil.example/`), and links to your own computer
  or local network (`localhost`, `192.168.x.x`, `10.x.x.x`, `.local` names,
  printers and routers by name, IPv6 local addresses) ask before opening:
  a document could otherwise make your browser send requests to services
  its author cannot reach. The tooltip of every web link now names the site
  it opens.
- Local files open without asking only for common, plain formats (PNG,
  JPEG, GIF, WebP, AVIF, BMP, PDF, plain text, and common audio and video
  formats). Other image, audio and video types - PostScript (opened by
  Ghostscript), editor formats such as XCF or PSD, playlists (which make the
  player fetch URLs) - ask first.
- Code shows characters that are invisible or that reorder the text
  (bidirectional controls such as U+202E, zero-width characters, escape and
  other control characters) written out as `<U+202E>`, so code can no longer
  look different from what it is ("Trojan Source"). A code block containing
  any of them shows "⚠ hidden characters" in its header, whose tooltip
  lists them; the copy button still copies the code exactly as written.
- File names and link destinations in tooltips, the confirmation dialog,
  error messages and the window title show such characters written out as
  well, so a crafted file name cannot disguise itself (a right-to-left
  override can make `invoice.exe` read as `invoice.pdf`).
- A graphic that takes more than a second (an image on a stalled network
  mount, a very slow diagram) no longer holds back the rest of the
  document: its part of the page appears with a spinner in its place, the
  rest keeps loading, and the picture appears when it is ready (the page
  below it may then move). Slow files no longer stop other graphics from
  rendering, and hovering or clicking a link to a file on a slow disk no
  longer freezes the window.
- A web link whose text names a different site than the one it opens -
  `[https://bank.example](https://evil.example)` - says so in its tooltip
  and asks before opening. Look-alike international names are shown in
  their `xn--` form, so they can't pass for the real name.
- Very large tables (over 10,000 cells, or once a document has shown
  100,000) and code blocks (over 1 MiB, or after 10,000 of them) are shown
  as plain text with a note, instead of freezing the window while thousands
  of widgets are built. Text is still searchable; such code has no copy
  button.
- Documents with many identical headings open quickly (100,000 `# a`
  headings used to take minutes).
- Files on kernel file systems (`/proc`, `/sys`, ...) are refused as
  documents and pictures, and the largest file read is now 64 MiB
  (was 512 MiB).
- Many large pictures in one paragraph no longer exceed the memory budget
  while the paragraph waits to be shown: those that do not fit appear as
  spinners of their size and are drawn when scrolled near, as elsewhere.
- A diagram that takes more than 30 seconds to lay out is given up and
  shown as its source ("took too long to lay out").
- Releases come with a `SHA256SUMS` file (see README).

### Details

- Version 0.8.1 → 0.9.0 (new behaviour: confirmation for web and mail
  links and for link text naming another site, the explicit list of safe
  file types, written-out hidden characters, forced blocks, size caps).
- New module `md_viewer::hidden`: `hidden_kind`, `display_safe` (every
  hidden character as `<U+XXXX>`), `code_display` (the same, keeping tabs,
  newlines and CRLF), `hidden_in_code`, `hidden_summary`, `hidden_warning`.
  The renderer writes out hidden characters in inline code; code cards show
  `code_display` (and search it) while `clipboard_text` stays exact.
  `window_title` and `error_message` use `display_safe`.
- Links: `mail_risk` (only `to`, `cc`, `bcc`, `subject`, `body`, keys
  percent-decoded and case-folded, no `?` hidden in the address) and
  `web_risk` (userinfo; loopback, private, link-local, CGNAT, unique-local
  and IPv4-mapped addresses; `localhost`, single-label, `.local`, `.lan`,
  `.internal`, `.home.arpa` names) give `LinkAction::AskUri`, confirmed by
  the same dialog as `AskFile`. `SAFE_TYPES` is an explicit list; the
  `image/`, `audio/`, `video/` prefixes are gone. Tooltips use `shown_path`
  and `shown_uri`; `checking_tooltip` is shown while a file is looked at.
- The GUI looks at a linked local file (`file_facts`) on a thread of its
  own (`file_facts_in_background`, results handed back with
  `MainContext::invoke` and a `ThreadGuard`), caches it per path for
  tooltips (`Session::file_checks`) and checks again on every click before
  acting. Linked pictures compute their tooltip on hover (`query-tooltip`)
  instead of once when built.
- Slow graphics: `progressive::STALL_MS` (1 s). `Session::force_stalled`
  puts the next block on the page with `Progress::force_next` once it has
  waited that long with all of its graphics submitted; missing graphics are
  `ScaledTexture::pending` spinners (`layout::pending_size`, one line for
  inline graphics, two for display math, diagrams and standalone images),
  `Held::Pending` until their result arrives (`Held::Failed` with the reason,
  `ScaledTexture::show_failure`, if it fails). A zoom renders pending
  graphics again. `Pool::rescue` starts a worker in place of each one busy
  with one job for `STALL_MS` while jobs wait (at most
  `MAX_EXTRA_WORKERS`, 16, beyond the pool's own); an extra worker stops
  once it is no longer needed. A cancelled pool drops its `deliver`
  callback.
- Release pipeline: a new `test` step runs `cargo fmt --check`,
  `cargo deny check` (new `deny.toml`: advisories, licences, sources and the
  same banned networking crates as `tests/no_network.rs`, which now checks
  the two lists agree) and `cargo test --locked` under `xvfb-run` before any
  package is built; all builds use `--locked`.
- Dependencies: `url` 2.5.8 → 2.5.9 (RUSTSEC-2026-0592, a stack overflow in
  `Url::origin()`, which the viewer does not call) and `pulldown-cmark`
  0.13.5 → 0.13.6 (RUSTSEC-2026-0433, quadratic parsing with wikilinks,
  which the viewer does not enable), found by the new `cargo deny` check.
- SIGINT/SIGTERM close the windows before quitting, so they disappear even
  when a thread stuck on a FUSE mount that never answers keeps the process
  alive.
Crash resistance: render workers run with a 16 MiB stack
  (`progressive::WORKER_STACK_BYTES`), and an SVG embedded in an embedded
  SVG is left out (`graphics::one_nested_svg`): usvg recursed into nested
  `data:` SVGs without limit, which could overflow the stack and abort the
  viewer. Raster images embedded in an SVG are limited to 64 megapixels
  (`EMBEDDED_MAX_PIXELS`) as well as by side.
- `read_limited` refuses files on kernel file systems
  (`md_viewer::kernel_file_system`, `fstatfs` through `rustix`, checked on
  the opened file); `MAX_FILE_BYTES` is 64 MiB.
- Caps: `MAX_TABLE_CELLS`, `MAX_DOCUMENT_CELLS`, `MAX_CODE_CARD_BYTES`,
  `MAX_CODE_CARDS`, applied by `limit_blocks` at the end of `render`.
- Heading anchors: `links::Slugs` keeps the next suffix per base slug.
- Budget: `progressive::store_waiting`, `without_pixels`, `has_pixels`;
  `Session::waiting_bytes`.
- Diagram deadline: `graphics::DIAGRAM_DEADLINE` through merman's
  `OperationControl::with_deadline`.
- Fonts are no longer memory-mapped (resvg `memmap-fonts` off; a truncated
  font file could crash the viewer with SIGBUS); the text family's files are
  read into memory once (`graphics::font_setup`, `preload_files`), which is
  faster than mapping them was.
- Links: `links::shown_host`, `shown_text_risk`, `link_action_shown`,
  `LinkRanges::range_at`; the GUI passes link text (`Session::link_at`,
  `label_link_at`, picture alt text) to `click_link_shown` and
  `link_tooltip_shown`.
- Release builds have `overflow-checks = true`.
- Release pipeline: the FreeBSD base set is checked against its pinned
  SHA-256, each FreeBSD package against the repository catalogue's checksum
  (`fetch-freebsd-gtk.py`, `verify_sum`, pkg's BLAKE2b base32 format), tools
  are installed at pinned versions, binaries are built with
  `cargo auditable` (dependency list embedded, `cargo deb --no-build`
  packages it), and `SHA256SUMS` is published. `tests/ci_scripts.rs` checks
  the checksum code and that the pipeline keeps these checks.
- `fuzz/`: cargo-fuzz targets for the renderer, links, image decoding, SVG
  rasterizing, math and Mermaid layout (run by hand with nightly). Fuzzing
  found an SVG of 600 bytes that made usvg ask for 15 GB and abort the
  viewer (an arc between points 10^60 apart): SVGs are now checked before
  parsing (`graphics::check_path_cost`, `MAX_ARC_SEGMENTS`,
  `MAX_PATH_SEGMENTS`, through `svgtypes`), also embedded ones. It also
  found tiny-skia assertion failures on extreme coordinates, which the
  viewer already catches ("renderer failed"; see BUGS.md).
- SIGINT/SIGTERM handlers are installed before GTK starts, so a signal
  during a slow start quits cleanly too.
- `rustix` 1.1.6 (RUSTSEC-2026-0486, in xattr functions the viewer does not
  use); `memmap2` is no longer a dependency.

## v0.8.1 — Heading links and a size limit for graphics

### User-facing changes

- Links to headings (`[Usage](#usage)`, a table of contents,
  `other.md#section`) now work for every heading. Before, only a heading
  that happened to sit alone between two tables, code blocks or diagrams
  could be linked to; most such links did nothing. Headings with non-ASCII
  text (`#über-uns`) can be linked too. A link to a heading further down a
  long document that is still loading now renders up to it and scrolls
  there; `#` alone goes to the top.
- Safer links. Web links (`http`/`https`, remote Markdown files included)
  open in the browser and `mailto:` links in the mail client; the viewer
  itself never fetches anything from the network. Local images, PDFs, plain
  text, audio and video open in their application; any other local file
  (programs, scripts, launchers, files marked executable, or files whose
  name does not match their content) asks first, saying why it is
  potentially dangerous, and opens only if you choose "Open Anyway". Other
  link types are never opened. Hovering a link says what clicking it does.
- Very large graphics no longer crash the viewer or eat gigabytes of
  memory. Nothing is drawn larger than ten screens: an image, SVG, formula
  or diagram too large even at 100% shows "too large" with its size in its
  place (also for inline formulas, which now say why they could not be
  drawn), and a small PNG that claims a huge size is refused without being
  decoded.
- A document with a very large picture limits how far it can be zoomed in:
  the zoom stops where the picture reaches the limit, and if such a picture
  appears while you are zoomed in further, the window zooms out to it.
- The header bar shows the zoom percentage whenever it is not 100%
  ("(max)" at the largest zoom allowed); click it to reset to 100%.
- Raster images are no longer enlarged on HiDPI screens (that added no
  detail but multiplied their memory), and a large image used inline in the
  text keeps only the pixels it is drawn with.
- A document's pictures, formulas and diagrams hold at most 1 GiB of memory:
  when a document needs more, graphics far from the view are dropped (a
  spinner of the same size stands in) and drawn again as you scroll back to
  them. A single graphic needing more than that shows "can't render: object
  memory limit reached"; when the graphics on screen alone fill the budget,
  the newest show "can't render: document memory limit reached" until there
  is room. A formula repeated many times now shares one copy of its pixels.
- An idle window no longer does work every frame, and searching while a
  large document loads no longer slows it down.
- A document, image or picture referred to by an SVG that is not a regular
  file (a pipe, a device such as `/dev/zero`) or is larger than 512 MiB is
  refused instead of hanging or exhausting memory. Pictures inside an SVG
  file now load relative to the SVG's own folder.
- A bug in one of the rendering libraries no longer stops a document from
  finishing loading: the graphic shows "renderer failed" instead.
- Moving a window to a monitor with another scale redraws its pictures,
  formulas and diagrams sharp for that monitor, at the same size (as GNOME
  does for every window); the text you are reading is never zoomed out by
  the move. With fractional scaling (125%, 150%, ...) graphics are drawn
  with exactly the pixels needed instead of at 200%, which also saves
  memory.
- An image file changed on disk, or one that was missing and now exists, is
  shown as it is now when the document is reopened or zoomed, instead of
  as it was when first loaded.
- A graphic over the document memory limit is drawn as soon as there is
  room, wherever it is on the page, instead of waiting to be scrolled to.
- "Ignore case" and smart-case search use full Unicode case folding:
  `strasse` finds `Straße`, `file` finds `ﬁle`, final `ς` matches `Σ`.
- After a zoom, scrolling with the keyboard, the scrollbar or a touch drag
  is no longer pulled back to the line held at the top of the window (only
  the mouse wheel used to let go of it).
- Lists nested very deeply are indented at most four levels, so they no
  longer take memory growing with the square of their depth.
- Documents with very many graphics finish loading faster: each result is
  stored directly instead of searching the whole document for its place.
- A large image used inline several times is shrunk once and shared.
- A file starting with a UTF-8 byte-order mark shows its first heading,
  list or code block properly instead of as plain text.
- Double-clicking a link in a table cell or on a linked picture opens it
  once, not twice.
- Escape, `n`, `N` and `/` go to an open dialog or menu instead of the
  find bar behind it (Escape now cancels the error and confirmation
  dialogs).
- An image in a table cell that cannot be shown says why, as elsewhere.
- Links to headings written for GitHub work too: `#install---linux` finds
  `## Install - Linux`, as does the viewer's own `#install--linux`.
- Regex search no longer matches the places where tables, code blocks and
  pictures sit (`.` used to count each of them).
- Closing a window no longer leaves its clickable table cells and its zoom
  style behind in memory.

### Details

- Version 0.8.0 → 0.8.1. The link confirmation dialog is new behaviour
  that would call for a minor version; it stays 0.8.1 by the maintainer's
  explicit exception.
- Hard decision recorded in `AGENTS.md` and enforced by
  `tests/no_network.rs`: the viewer never fetches anything from the
  network, and the code must not be able to (no network crates in
  `Cargo.lock`, no socket or remote-URI APIs in `src/`).
- Links: `Resolved` gained `Mail` and `Refused(reason)`;
  `links::link_action` decides what a click does and `link_tooltip` what
  the tooltip says; `local_file_risk` judges a local file from
  `FileFacts` (regular file, executable bit, GIO content type by name and
  by its first bytes via `read_head`, `content_type_can_be_executable`).
  `DocWindow::confirm_open` shows an `adw::AlertDialog`.
- `links::heading_blocks` maps anchors to blocks up front, so
  `scroll_to_anchor` can `render_to` a heading not on the page yet.
- The frame callback stops when idle (`Session::wake_ticks`,
  `layout::IDLE_FRAMES`); search refreshes are throttled while loading
  (`layout::refresh_delay`, `SEARCH_REFRESH_MS`).
- Budget: shared buffers count once and are dropped whole
  (`progressive::held_bytes`, `plan_budget`), the cache returns the entry
  a racing worker inserted first, and graphics that do not fit near the
  view show the document limit message (`Held::Limited`).
- `read_limited` opens with `O_NONBLOCK` (`libc`, now a direct dependency)
  and checks the opened file, closing the check-then-open race.
- Heading anchors were computed per text block: a block holds many
  headings, paragraphs and lists, so the one anchor registered was the slug
  of the whole block's text. `links::heading_starts` now finds each heading
  in a block (a run of spans with the same `Style::Heading`, plus adjacent
  formulas and images), the GUI registers each at the buffer offset of its
  first character, and `links::Anchors` (moved out of `main.rs`, tested)
  adds the `-1`, `-2` suffixes. `resolve_link` percent-decodes fragments
  (the URL parser encodes non-ASCII), using the `percent-encoding` crate
  that `url` already depended on.
- `graphics::zoom_limit` checks a graphic's size at 100% against
  `RasterSettings::max_px` (ten times the window's monitor in device
  pixels, `max_px_for`; `FALLBACK_MAX_PX` without a monitor) before any
  pixmap is allocated, in floating point (a huge SVG size used to wrap to a
  "no area" error). `rasterize` (SVG files, formulas, diagrams) refuses or
  caps at `Image::max_zoom`; `decode_image` checks the oriented size from
  the file header and sets `image::Limits` as a backstop, and no longer
  resizes for the device scale (the slow Lanczos resize over the whole
  file is gone; the texture is the file's pixels at scale 1). `cap_inline`
  resamples a shrunk inline image to its drawn size (at least 32 pixels on
  its shorter side). The settings key of both caches includes the limit.
- `Zoom` has a ceiling (`set_ceiling`, `max`, `at_max`) that all zoom
  changes are clamped to, and `scroll` stops at the ends instead of
  stepping once per accumulated click. The session lowers its zoom limit as
  graphics arrive (`note_limit`, also counting the largest heading via
  `layout::text_zoom_limit`) and reports it after each poll; the window
  then clamps its zoom, zooming out if needed. `Zoom::indicator` gives the
  header bar text.
- `Math::failure_note` gives the note after a formula's source, now also
  for inline math.
- `read_limited` (regular files only, at most `MAX_FILE_BYTES` = 512 MiB)
  reads the document, image files and SVG references; a custom usvg
  `ImageHrefResolver` resolves those against the SVG's folder, reads nothing
  for formulas and diagrams, and checks embedded raster headers.
- Worker pool: `Shared::cancel` sets the flag under the queue lock (a worker
  about to wait could miss it and sleep forever); panics in a renderer are
  caught (`render_caught`) and delivered as errors. Lazy rendering also
  advances on the adjustment's `value-changed`, not only `changed`.
- Memory: pixels are an `Arc<Vec<u8>>` shared by the cache, the document
  and the texture (no copies); results are cleared from the parsed document
  once their block is on the page; cache maps are bounded in bytes. A
  per-document budget (`DOCUMENT_BUDGET`) drops far graphics
  (`progressive::plan_budget`, `Session::enforce_budget`), showing an
  `adw::SpinnerPaintable` until `Session::redraw_near` re-renders them.
- Tests: heading detection and anchors (several headings per block,
  duplicates, markup, formulas, lists and quotes), fragment decoding, the
  size limit (oversized SVG, formula, diagram and PNG, a PNG bomb, Exif
  orientation, zoom stopping at the limit, the cache per limit, inline
  shrinking, no HiDPI enlargement), the zoom ceiling and indicator, a GUI
  session test of the anchors and of the zoom ceiling, and a CLI smoke test
  opening oversized graphics.
- Monitors: `screen_scale` reads `gdk::Surface::scale` (fractional) rather
  than the integer `scale_factor`, and `max_px_for` takes it as a float.
  `DocWindow::follow_monitors` connects the surface's `notify::scale` and
  `enter-monitor` on realize; `Session::rescale` takes the new scale and
  limit, works the zoom limit out again from the text and the re-rendered
  graphics, and restarts the run (`restart_run`, split out of
  `rerender`). `keep_zoom` makes the window apply a lower limit with
  `Zoom::set_ceiling_keeping_level` instead of zooming out, until the user
  zooms; a window finding its first monitor is not a move.
- The image cache key includes `graphics::file_stamp` (size, mtime,
  inode), and inserting a new version drops the old one's entry.
- `Session::redraw_near` asks for limited graphics anywhere, nearest first,
  as long as they fit in the room left after the near dropped ones.
- `src/casefold.rs`: the `C`/`F` mappings of Unicode 18.0's
  `CaseFolding.txt` (generated once), used by `search::fold` instead of
  `char::to_lowercase`.
- Tests: file stamps and the cache re-decoding a changed or new file,
  fractional `max_px_for` and rendering at a fractional scale, the
  ceiling that keeps the level, a GUI test of rescaling (logical sizes
  kept, device pixels following whole and fractional scales, no zoom-out
  on a move, the limit rising again, following the headless monitor), a
  far limited graphic drawn once there is room, and full case folding.
- `progressive::Location` (table cell as row and column, inline index)
  is recorded in each `Job`; `place(blocks, block, location, rendered)`
  goes straight to the slot instead of walking every graphic.
- `MAX_LIST_INDENT` (4) caps list indentation and code cards' `indent`.
- `Cache::inline_images` keeps shrunk inline images by image key and
  zoom (only those actually resampled), dropped with stale file versions.
- `make_label_clickable` handlers take the label from their controller
  (`widget()`) rather than capturing it, ending a label -> controller ->
  closure -> label cycle; the close-request handler removes the window's
  zoom CSS provider from the display (`remove_css`).
- `Session::release_anchor_on_input`: a capture-phase key controller
  (`layout::is_scroll_key`), a press gesture on the vertical scrollbar and
  a touch-only drag gesture let go of the held spot.
- `render` strips a leading U+FEFF; `layout::opens_link` gates every link
  click handler on a single press; `DocWindow::keys_belong_elsewhere`
  (a `visible_dialog`, or focus inside a `gtk4::Popover`) makes
  `handle_key` pass keys on; `ImageRef::failure_reason` (and
  `NETWORK_UNSUPPORTED`, moved to the library) gives placeholders their
  reason in labels too; `links::github_slug` and a second map in `Anchors`
  (ours looked up first); `search::regex_ranges` searches each piece
  between U+FFFC placeholders.
- Tests: byte-order mark handling, failure reasons and table-cell
  placeholders, GitHub slugs and anchors in both spellings (also in the
  GUI), regex pieces, single-click links, and key routing with a dialog
  and a popover (fails without the guard).
- Tests: placing by location (and refusing wrong locations), every
  location reaching its graphic in the showcase fixture, deep list caps
  (3000 levels, code cards), shared shrunk inline images, a freed
  clickable label and a closed window's zoom CSS no longer applying, the
  scroll keys, and the release controllers.

## v0.8.0 — Lazy rendering and complete search

### User-facing changes

- Very large documents render only what is near the view: graphics far below
  the window are drawn as you scroll to them, so opening a huge document no
  longer renders every formula and diagram up front. The header spinner turns
  while content near the view is being drawn and stops once enough is ready.
- Search now covers the whole document from the moment it opens, not just the
  part that has been rendered: text, table cells, code and image alt text far
  below the window are found at once. While more is still rendering (diagram
  labels and the sources of formulas that could not be rendered appear as
  they are drawn), the find bar shows "…" next to the match count until every
  result is in.

### Details

- Version 0.7.1 → 0.8.0 (new feature).
- A rendering "frontier" limits which graphics the worker pool renders: only
  the jobs up to a point a couple of screens past the bottom of the window are
  submitted, and the frontier advances (a batch of jobs at a time) as the
  user scrolls near the end of what is rendered. The worker pool no longer
  finishes when its queue empties; it waits (on a condition variable) for
  more jobs, and `Pool::submit` appends them. `Progress::reset_unshown` now
  takes the frontier, so a zoom only re-renders the graphics already on or
  near the page.
- Search is built from the parsed blocks (a canonical, ordered list of text,
  table-cell, code and image-alt units) rather than only from the appended
  buffer and widgets, so it is complete while the document is still being
  rendered. Diagram labels and formula fallback sources still only become
  searchable once they are drawn; the find bar reports that more is pending.

## v0.7.1 — Fix typing in the find bar

### User-facing changes

- Typing in the find bar no longer triggers the viewer's search shortcuts.
  Before, `n` and `N` stepped to the next/previous match instead of being
  typed, and `/` and Escape were also caught by the window's shortcut
  handler rather than handled by the text field.

### Details

- Version 0.7.0 → 0.7.1 (bugfix).
- The window has a capture-phase `EventControllerKey` (`handle_key`) that
  turns `/`, `n`, `N` and Escape into search actions, ignoring them while
  the find bar is focused. It decided that by comparing the focused widget
  to the `GtkSearchEntry` itself, but GTK focuses the entry's inner editable
  text, so the comparison never matched and the handler swallowed those keys
  while typing. The test now also accepts a focused widget that is a
  descendant of the entry (the inner text). `GtkWidget::has_focus` was not
  used because it depends on the toplevel holding global input focus, which
  is not reliably the case (for example without a window manager).

## v0.7.0 — Local images

### User-facing changes

- Images referenced by `![alt](path)` in a paragraph or a table cell are now
  loaded from disk and shown: an image alone on its line is scaled to the
  window width, one among text sits inline at about the line height, and one
  in a table cell is drawn inline in the cell. Relative paths resolve
  against the document; PNG, JPEG, GIF (first frame), WebP and SVG files
  work.
- An image that is a link's content (`[![alt](path)](dest)`) is clickable: a
  click opens the destination, with the pointer cursor and a tooltip, just
  like link text.
- An image's alt text is searchable: a match on a standalone or table-cell
  picture outlines the picture, and one on an inline picture is counted and
  marked on the scrollbar.
- Images are local-only: a network image (`http`/`https`) is **not
  supported and will not be** - the viewer loads nothing over the network -
  and says so in its placeholder.
- An image that cannot be shown (missing file, unreadable format, network
  address) appears as `[image: <alt> — <reason>]` instead of being dropped.
- Images scale with zoom like everything else, and a re-render sharpens the
  pictures after the zoom settles.
- Photos whose Exif data says which way is up (phones and cameras) are shown
  upright, raster images stay sharp on HiDPI displays, an image alone in a
  list item or block quote is scaled to the window width like any standalone
  image, and raster images embedded in an SVG file are drawn.

### Details

- Version 0.6.0 → 0.7.0 (new feature).
- The renderer no longer writes `[image: alt]` as text: it collects the alt
  text while inside `Tag::Image` and emits `Inline::Image(ImageRef)`
  (source, alt, `image`, `ImageState`). `Inline::text` is the alt text;
  `label_text`/`pango_markup` still show the placeholder, since a label
  cannot hold a picture (table cells and the GUI draw images as pictures).
- New `md_viewer::links::resolve_image` resolves a destination into
  `ImageState::Local(path)` / `Remote` / `Unsupported(reason)`; the new
  `resolve_images` walks a rendered document and fills the states in, called
  by `open_document` and the GUI (which know the document path).
  `image_is_standalone(inlines, index)` decides, line by line within the
  merged text block, whether the GUI should treat an image as a block,
  accepting a leading list marker (`• `, `12. `, `[x] `/`[ ] `) so an image
  alone in a list item counts.
- New `md_viewer::graphics::decode_image`/`load_image` decode a file into
  premultiplied RGBA with the pure-Rust `image` crate (new dependency:
  `default-features = false`, `png`, `jpeg`, `gif`, `webp`); the decoder's
  Exif orientation is applied, and raster images are rendered at the device
  scale (a Lanczos resize that keeps the logical size) so they stay sharp on
  HiDPI. `.svg` files use the existing resvg path, with resvg's
  `raster-images` feature enabled so raster images embedded in an SVG are
  drawn. Logical size grows with zoom, like math and
  diagrams. `Graphic::Image { path, inline }` joins the worker jobs; the
  shared `Cache` also keeps decoded images by path and settings, and inline
  images are capped to a few lines high.
- The renderer records an image's link destination (new `ImageRef.link`) when
  the image is a link's content, and `label_text` keeps it on the placeholder
  so even a failed image inside a link stays clickable.
- The GUI inserts a standalone image as a `GtkPicture` in a `md-image` box
  sized to the view (registered with `Resizable` alongside diagrams), an
  inline one as a buffer paintable, and a table-cell image as a picture in
  the cell's row of labels. Linked pictures get a click controller (or, for an
  inline one, a `LinkRange` over its buffer character).
  Network/unsupported/unreadable images are placeholder text and add no slot.
- Images in table cells are rendered too (`progressive::for_each_graphic`
  visits them as inline jobs). Every picture's alt text is a search entry;
  standalone and table-cell pictures outline on a match, inline ones only
  count and mark the scrollbar (a paintable is not a widget).

## v0.6.0 — Clickable links

### User-facing changes

- Links are clickable: a single click opens the destination in the text and
  in table cells, and the pointer changes to a hand over a link. Dragging to
  select still selects instead of opening. Hovering a link shows its raw
  destination in a tooltip.
- Web (`http`/`https`) and email (`mailto`) links open in the desktop's
  default handler.
- Local links open on disk: a Markdown file opens in the viewer (a new
  window), any other file opens in its default application, and relative
  paths are resolved against the document being viewed.
- `#fragment` links scroll to the matching heading in the same document;
  a Markdown link with a fragment opens that document and scrolls to the
  heading. Unsafe or unsupported destinations (`javascript:`, `data:`, ...)
  are ignored.

### Details

- Version 0.5.0 → 0.6.0 (new feature).
- `Span` gains a `link` destination, threaded through the renderer (so
  styled text inside a link, autolinks and empty links keep their
  destination, and adjacent spans only merge when their destinations match).
  `label_text` now also returns each link's byte range.
- New `md_viewer::links`: `resolve_link` (resolves a destination against the
  document into a web/local/Markdown/anchor target), `heading_slug`
  (GitHub-style heading anchors), `LinkRanges` (character ranges of the
  clickable text) and `file_uri`. The pure-Rust `url` dependency is added
  for resolution and percent-decoding.
- The GUI records link ranges while appending text and table cells, installs
  a click gesture and a motion controller on the view (and per-cell labels,
  hit-tested through the Pango layout), opens links with `GtkUriLauncher`,
  and keeps a per-session map of heading anchors (with duplicate `-N`
  suffixes) to scroll to. A fragment for a block not yet appended is
  remembered and applied when it arrives.

## v0.5.0 — Search

### User-facing changes

- Find text with Ctrl+F or `/`: matches are highlighted in the text, tables
  and code, and a match inside a diagram highlights the whole diagram.
- Step through matches with Enter / `n` / `N` (or Ctrl+G / Ctrl+Shift+G)
  and the up/down buttons in the find bar; every match is marked on the
  scrollbar, with the current one emphasised.
- Escape closes the find bar but keeps the highlights so `n`/`N` still
  work; a second Escape clears the search.
- A button next to the search field switches between smart case (the
  default), ignore case and regular expressions; an invalid pattern is
  reported in the bar.
- Fixed: highlights were offset (highlighting the wrong characters) after a
  table, code card, diagram or formula, because the buffer text searched
  omitted the embedded objects whose characters buffer offsets count.
- Fixed: matches inside tables and code cards were drawn as black squares;
  Pango colour channels are 16-bit, and the highlight colours were passed
  as 8-bit values.
- Fixed: changing the query left old single-letter highlights behind in
  table cells (e.g. every `c` stayed highlighted after searching `coffee`),
  because mixing `use_markup` with `GtkLabel::set_attributes` folds the
  highlight attributes into the label's markup list, where they cannot be
  cleared. Table and math-cell labels are now plain text styled with a
  single Pango attribute list, rebuilt for each search.

### Details

- Version 0.4.0 → 0.5.0 (new feature).
- New `md_viewer::search`: `SearchMode` (smart case, ignore case, regex),
  `Matcher` (a query compiled once; byte-range matches; Unicode case
  folding; zero-width regex matches skipped), `char_ranges` and the match
  navigation helpers. The `regex` dependency is added.
- `graphics::rasterize` now collects the SVG's text nodes into
  `Image::labels`, so the find bar can search diagram text; `render_math`
  clears them (formulas are outlines, so their TeX source is not
  searchable). A diagram match highlights its whole card.
- The GUI keeps a `Search` per `Session`: the text buffer plus one entry
  per table-cell label, code-card label and diagram, highlighted with text
  tags, a rebuilt Pango attribute list (base style runs plus highlights,
  from `label_text`) and a CSS class respectively. Marks are drawn on
  a `DrawingArea` over the scrollbar, and the search re-runs as blocks are
  appended while a document loads. The buffer is searched via
  `TextBuffer::slice`, which keeps embedded objects as U+FFFC so its
  character indexes match buffer offsets.

## v0.4.0 — Zoom, copyable code blocks, faster loading

### User-facing changes

- Zoom: Ctrl+mouse wheel, Ctrl+plus / Ctrl+minus, Ctrl+0 to reset, or a
  touchpad pinch, from 50% to 300%. Text, tables, code, formulas and
  diagrams all grow; formulas and diagrams are redrawn sharp at the new size,
  and the part being read stays in place. The zoom applies to the window
  and to the next document opened in it.
- Code blocks are cards with their language and a copy-to-clipboard button
  (it shows a check mark after copying); long lines scroll sideways.
- Large documents open much faster: formulas and diagrams are drawn on all
  CPU cores, the first screen appears as soon as it is ready (a spinner
  fills the window until then), and the rest is added below it while a
  small spinner turns in the header bar. Nothing already shown moves.
- Fixed: labels in diagrams (class and state diagrams especially) were cut
  off at their edges.
- Fixed: the mouse wheel over a table stopped the document from scrolling.
- Diagrams use GNOME's UI font (Adwaita Sans) when it is installed.

### Details

- Version 0.3.0 → 0.4.0 (new features).
- Diagram labels: merman's `native-fonts` feature measures label text with
  the same font files resvg draws it with (`graphics::native_fonts`,
  `font_files`), so a label's clipping box fits its text; merman's built-in
  estimates remain the fallback when no font files can be loaded. A unit
  test checks every label box against resvg's drawn width. Adwaita Sans
  now leads `pick_family`. Costs about 20-30% more per diagram layout and
  1.8 MB of binary.
- `Block::Code(CodeBlock)` (language, verbatim text, nesting indent) for
  fenced and indented code other than Mermaid, with `code_language` and
  `CodeBlock::clipboard_text`; a code card always starts on its own line.
  `Style::CodeBlock` is now only used for the sources of formulas and
  diagrams that could not be rendered.
- New `md_viewer::progressive`: graphics numbered in document order
  (`jobs`, `for_each_graphic`, `place`), `Progress` (blocks appended in
  order once complete), `Phase`, `zoom_order` and `Pool` (one worker thread
  per CPU over a shared queue, cancellable). `graphics::Cache` (shared)
  keeps rendered formulas and laid-out diagrams. `render_document` now uses
  the same walk. Measured on 300 graphics (release, 12 CPUs): 1.1 s one
  after another vs 0.22 s in the pool.
- New `md_viewer::zoom` (`Zoom`, `STEPS`, `wheel_clicks`, `css`) and
  `RasterSettings::zoom`; the GUI zooms text with a per-window CSS class,
  stretches pictures at once and re-renders them 150 ms after the last
  step, holding the line at the top of the window in place.
- The GUI reads and parses on the I/O pool, then builds the page from a
  `Session` that collects worker results every frame; the page sits behind
  a crossfading cover with a centred `adw::Spinner` until the first screen
  is full; a header bar spinner shows while loading or re-rendering.
- Tables pass vertical scrolling on to the document (an `External`
  scrollbar policy still swallowed the wheel); code cards use `Never`.
- Tests: new `tests/progressive.rs` and `tests/zoom.rs`; code block, layout
  and graphics (zoom, cache, fonts, label width) tests; GUI tests open a
  large generated document and close it while it is still loading.

## v0.3.0 — Open files from the GUI, app icon and menu entry

### User-facing changes

- The app has an icon and a menu entry: GNOME (and other desktops) show
  "MD Viewer" with its icon in the app grid, the dock and Alt+Tab, and it is
  offered under "Open With" for Markdown files.
- `FILE` is now optional. Started without one, the window offers an
  "Open…" button.
- An Open button in the header bar (and Ctrl+O) picks a document with the
  system file chooser. It opens in a new window; an empty window is reused.
  Ctrl+W closes a window.
- A document picked in the GUI that cannot be opened is reported in a
  dialog, and the app keeps running. A bad `FILE` on the command line still
  prints the error and exits with status 1.
- Needs GTK 4.18 and libadwaita 1.7 or newer (Debian trixie, Ubuntu 26.04
  and FreeBSD 15 all ship them).

### Details

- Dependencies: gtk4 0.9 → 0.11 (feature `v4_18`), libadwaita 0.7 → 0.9
  (`v1_7`), glib 0.20 → 0.22. The feature levels are pinned to the oldest
  target, Debian trixie. glib 0.22 moved `unix_signal_add_local` into the
  new `glib-unix` crate; `CssProvider::load_from_data` became
  `load_from_string` and `style_context().color()` became `color()`.
- `src/main.rs`: each window is a `DocWindow` (an `adw::ToolbarView` with a
  header bar over an `adw::StatusPage` start page or the document view) with
  a `win.open` action. `gtk4::FileDialog` picks the file (filtered to
  Markdown, starting in the current document's folder). The file is read on
  the I/O pool before any window changes, so a failure leaves the window as
  it was and shows an `adw::AlertDialog`. The default window icon is set to
  the application ID for desktops that use window icons.
- `src/lib.rs`: `APP_ID`, `MARKDOWN_MIME_TYPES`, `MARKDOWN_PATTERNS`,
  `Origin` (command line or chooser, and whether an error exits),
  `open_target` (reuse an empty window or open a new one) and
  `chooser_folder`.
- `data/`: `io.github.TheHolm.md_viewer.desktop`, a scalable icon and a
  symbolic icon. GNOME matches the window to the `.desktop` file by the
  application ID, which is why there was no icon before.
- Packaging: the `.deb` (cargo-deb `assets`) and the FreeBSD `.pkg` install
  them under `share/applications` and `share/icons/hicolor`; the release
  pipeline checks that both packages contain them.
- Tests: `tests/desktop.rs` (the `.desktop` file agrees with `APP_ID` and
  the MIME types, passes `desktop-file-validate` when installed, the icons
  render, and both packages install every file in `data/`); the CLI tests
  start the empty window; the opening decisions are tested in
  `tests/document_io.rs`. The chooser's response and the error dialog need
  user interaction and are checked by hand, so `main.rs` line coverage is
  about 87% (about 94% overall).

## v0.2.0 — Tables, math, chemistry and Mermaid diagrams

### User-facing changes

- Tables are real grids instead of monospace text: bold shaded header,
  striped rows, column alignment, bold/italic/code/links kept inside cells,
  long cells wrapped. Tables wider than the window scroll sideways.
- LaTeX math: `$…$` inline and `$$…$$` centred on its own line, sized like
  KaTeX and drawn in the theme's text colour (dark mode included).
- Chemistry with mhchem inside math: `\ce{…}` equations and `\pu{…}` units.
- Mermaid diagrams in ` ```mermaid ` blocks: flowcharts, sequence diagrams,
  Gantt charts, pie charts, class/state diagrams and the other Mermaid
  types, on a white card, scaled down to fit the window.
- A formula or diagram that cannot be rendered is shown as its source with
  the reason, never dropped.
- Everything renders natively (no browser engine or JavaScript); output is
  close to KaTeX and mermaid.js but not identical. The binary is larger
  (about 25 MB) because of the diagram engines.

### Details

- `src/lib.rs`: `render` now returns `Vec<Block>` (`Text`, `Table`,
  `Mermaid`) instead of a flat span list. Text blocks hold `Inline`s
  (styled `Span`s and `Math`); tables hold per-column `Align` and rows of
  styled cells. pulldown-cmark's math extension is enabled. Table cells are
  turned into Pango markup by `pango_markup`.
- `src/graphics.rs` (new): mathra typesets math (with mhchem) to SVG,
  merman lays out Mermaid through its resvg-safe pipeline, and resvg
  rasterizes both into premultiplied RGBA at the display scale, using the
  system fonts (generic sans-serif is mapped to an installed family).
  `render_document` fills in every graphic on the I/O thread pool.
- `src/main.rs`: tables are `GtkGrid`s of wrapping labels and diagrams are
  `GtkPicture`s, both anchored in the text view and sized by a tick-driven
  helper (anchored widgets otherwise only get their minimum size); formulas
  are scale-aware paintables lowered to the text baseline. Styling is a
  small CSS provider.
- New dependencies: `mathra` 1.2, `merman` 0.9 (SVG output and all diagram
  families only), `resvg` 0.48 (text and system fonts only). All pure Rust;
  no new system libraries, so CI and the FreeBSD cross-build are unchanged.
- Tests: `tests/render.rs` rewritten for the block model with table, math
  and Mermaid groups; new `tests/graphics.rs`; `tests/fixtures/showcase.md`
  covers every feature and is checked end to end.
- Coverage: the GUI's sizing and styling arithmetic moved into
  `md_viewer::layout` (tested in `tests/layout.rs`), and `tests/cli.rs`
  runs the binary: argument handling always, and with a display an
  unreadable file plus the showcase and a new `fallbacks.md` fixture.
  SIGINT/SIGTERM now quit the viewer cleanly. Line coverage with a display
  is about 98%.

## v0.1.0 — Initial release

### User-facing changes

- A GTK4/libadwaita program that opens the Markdown file given on the command
  line (`md_viewer <FILE>`) and shows it read-only in a scrollable window
  titled "<file name> — MD Viewer". The file is never modified.
- Renders headings, emphasis, strong text, strikethrough, inline code, code
  blocks, block quotes, ordered, unordered and task lists, horizontal rules,
  links (styled, not clickable) and tables (aligned monospace text). Images
  are shown as `[image: <alt text>]` placeholders and raw HTML as plain text.
- If the file cannot be opened the program prints an error and exits with
  status 1.
- Ready-to-install amd64 packages: Debian trixie `.deb`, Ubuntu 26.04 `.deb`
  and FreeBSD 15 `.pkg`.

### Details

- `src/lib.rs`: `render` drives a `pulldown-cmark` parser (tables,
  strikethrough and task list extensions) through a small `Renderer` state
  machine that outputs a flat `Vec<Span>`; each `Span` is text plus a sorted,
  deduplicated set of `Style`s, and adjacent spans with equal styles are
  merged. Tables are collected cell by cell and laid out by `layout_table`/
  `pad_cell`. Also `read_document`, `open_document`, `error_message` and
  `window_title`.
- `src/main.rs`: clap parses `FILE` before GTK starts (GTK only gets the
  program name). The window is an `adw::ApplicationWindow` with a header bar
  and a read-only `GtkTextView`, with one `GtkTextTag` per `Style`. The file
  is read and rendered on `gio::spawn_blocking`; the buffer is filled from a
  `glib::spawn_future_local` block on the main thread.
- `tests/render.rs` (one group per block type and inline style) and
  `tests/document_io.rs` (reading, failure paths, error message, window
  title), plus unit tests for the private helpers in `src/lib.rs`.
- `.woodpecker/release.yaml` builds all three packages on `v*` tags and
  publishes them to GitHub Releases; every package step is required, so a
  failing FreeBSD build fails the release.
- The `VERSION` file is the single source of the version: `md_viewer
  --version` (`md_viewer::version()`) and the FreeBSD `.pkg` read it, and
  `Cargo.toml` keeps a copy that `tests/version.rs` and
  `scripts/check-version.sh` require to match. The release pipeline runs
  `check-version.sh` first and refuses a tag that is not `v<VERSION>`.
