# BUGS.md

Known bugs and limitations of `md_viewer`: things that are wrong or behave
badly. Add an entry when you find a problem you are not fixing right away;
remove it when it is fixed (and mention the fix in `RELEASE_NOTES.md`).
Planned features are not bugs: they go in the TODO list in `README.md`.
Background on the rendering crates is in `notes/` (see `notes/index.md`).

## Bugs

- mathra and merman are young crates: output is close to, but not identical
  with, KaTeX and mermaid.js. Known differences: mathra has no automatic
  line breaking and no mhchem text mode; long Gantt date axes crowd, and
  label sizes depend on the installed fonts. Rendering bugs there are upstream issues.
- mathra silently accepts unknown LaTeX commands (they come out invisible,
  with no error), so a misspelled command is neither reported nor shown as
  the fallback source.
- Table cells containing math or images are not one label filling the cell,
  so a drag that starts in their padding or empty space selects nothing
  (text cells select from anywhere).
- Select All in a table cell that holds formulas or images draws the whole
  cell tinted rather than selecting text (GTK can select only one label at
  a time, and such a cell is several), the tint goes at the next click in
  the document, and Copy takes only the cell's text: a drawn formula or
  picture contributes nothing to it.
- A text selection cannot run from one table cell into the next: each cell
  is its own widget.
- Table cells containing math or images do not wrap (they are a row of labels
  and pictures, not one wrapping label).
- The menu key, Shift+F10 and a touch long press still open GTK's own
  context menu on the text and on selectable labels (table cells, code
  cards); only the mouse's right button gets the viewer's menu.
- A graphic still missing after one second (`progressive::STALL_MS`) goes
  on the page as a spinner of a guessed size (one or two text lines
  square), so the page below it moves when the graphic arrives; until then
  a block waits up to a second for its graphics, holding back the blocks
  after it. Scrolling to the end of a loading document stops at what is
  there so far.
- A read that never returns (a file on a stalled mount) keeps its worker
  thread, or the thread checking a linked file, for as long as it hangs:
  it cannot be interrupted. Each rendering run starts at most
  `MAX_EXTRA_WORKERS` (16) workers in place of stuck ones, but every zoom
  or rescale starts a new run, and a stuck graphic's spinner stays until the
  read returns or the window closes. On Linux, a thread waiting for a FUSE
  file system keeps the process alive after its windows close (it shows
  as a zombie) until the file system answers or is unmounted: the kernel
  waits for the file system's answer to a request it has already sent.

### Left from the security reviews

- Rendering a formula or an SVG has no time limit (diagram layout has
  `graphics::DIAGRAM_DEADLINE`), and a cancelled job keeps running until it
  finishes: zooming repeatedly over a slow graphic piles up busy worker
  threads until they finish. Each graphic's size is limited, which bounds
  most of the work, but SVG filters (a large blur) can still take seconds.
- Hidden characters are only written out in code, names and destinations:
  a bidirectional control in ordinary text (a paragraph, a link's text, a
  table cell) still reorders what is shown. (Accepted: it changes how text
  looks, not what a click does; link text that names a site is checked
  against where the link goes.)
- The release pipeline's container images are referred to by tag, not by
  digest, and the FreeBSD package catalogue (`packagesite.pkg`) is trusted
  as fetched over HTTPS, without checking its signature; each package is
  checked against the catalogue's checksum.
- `SHA256SUMS` is not signed, so it only catches corrupted downloads, not
  a tampered release.
- tiny-skia 0.12 panics on some paths with extreme coordinates
  (`assertion failed: edges[curr_idx].last_y >= curr_y` in `scan/path.rs`,
  an `unwrap` on `None` in `alpha_runs.rs`), found by fuzzing the SVG
  rasterizer. The panic is caught around each renderer, so such a graphic
  shows "renderer failed"; it is an upstream bug. (Arcs large enough to
  cause it are refused before parsing, see `MAX_ARC_SEGMENTS`; other huge
  coordinates still reach it.)
- Two font crates resvg depends on are marked unmaintained by RustSec
  (`rustybuzz`, RUSTSEC-2026-0206; `ttf-parser`, RUSTSEC-2026-0192), with no
  maintained release to move to yet; `cargo audit bin` reports them as
  warnings and `deny.toml` does not fail a release on them. They parse font
  files from the system, not from documents.
- Text on the page has no size limit of its own beyond the document's
  (64 MiB): a document of that much plain text is slow to lay out.

- After a zoom, re-rendered pictures can differ from the stretched ones by
  a pixel or so (rounding), so the page may shift very slightly while the
  sharp pictures arrive; the line at the top of the window is held in
  place for a moment, but not after the user scrolls.

- The memory budget is enforced on the GUI thread, after results arrive:
  the render workers do not reserve their bytes before allocating, so while
  rendering the document can briefly hold up to one graphic per worker
  over the budget (accepted as not a problem).
- An image file changed on disk shows the change only when the document is
  reopened or zoomed (nothing watches the file), and a change to a file an
  SVG image refers to (`<image href>`) is not noticed at all until restart.
- Raising the memory budget in Preferences does not bring back a graphic
  already refused as too large for the old budget ("object memory limit");
  it renders when the document is reopened.
- A failed or stalled graphic's message ("renderer failed", a late failure
  after a spinner) keeps the text colour it was laid out in after a
  light/dark switch; formulas and "memory limit" messages are redrawn.
- Regex mode's `(?i)` uses the regex crate's simple case folding (`ß`
  does not match `ss` there, unlike in the other modes).

## Limitations

- Heading anchors are matched in two spellings: ours (runs of whitespace
  collapse to one hyphen, a trailing hyphen is dropped; GitLab's rule is
  close to it) and GitHub's (`Install - Linux` is `install---linux`).
  Combining marks are dropped in both, so a heading in a script that uses
  them (Devanagari vowel signs, for instance) has a different anchor than
  on GitHub.

- Lists (and, for code cards, block quotes) are indented at most
  `MAX_LIST_INDENT` (4) levels; deeper items line up at the fourth level.

- merman's diagram engines make the binary much larger (about 26.5 MB
  stripped in 0.4.0, 24.7 MB in 0.3.0, about 1.3 MB for 0.1.0).
- A text selection cannot run from the text into a code card or out of it:
  each card is its own widget.
- The `.desktop` file and icons are only installed by the packages; a binary
  built from source shows a generic icon under GNOME unless they are copied
  into `~/.local/share` (see the README).
- Search does not cover the source of a rendered formula (it is drawn as
  pixels); only the fallback source shown for a formula that could not be
  rendered is searchable.
- Network images (`http`/`https`) are not supported, and that is not
  planned: the viewer deliberately loads nothing over the network. Such an
  image shows a placeholder saying so.
- An animated GIF shows only its first frame.
- Nothing is drawn larger than ten screens. A graphic too large even at 100%
  is refused ("too large" in its place); a very large one lowers the
  document's maximum zoom, so the whole page stops zooming in where that
  graphic reaches the limit. At a ceiling of exactly 100% the zoom indicator
  is hidden (as at every 100%), so nothing says why zooming in does nothing.
- A standalone raster image keeps the file's full resolution even though
  it is shown at the window width.
- A match inside a diagram highlights the whole diagram card, not the exact
  label characters. Likewise a match on a standalone or table-cell image's
  alt text highlights the whole picture, and a match on an inline image's alt
  text only counts and marks the scrollbar (an inline picture is a paintable,
  not a widget, so there is nothing to highlight).
- A search started while a document is still loading covers the whole
  document's text, but the sources of rendered formulas and diagram labels
  only become searchable once they are drawn, so a search for those can gain
  results as blocks are appended; the find bar shows "…" meanwhile.
- A match in a block not yet rendered has no position on the page: it is
  counted and can be navigated to (which renders up to its block and scrolls
  there), but it is not highlighted or marked on the scrollbar until the
  block is drawn. Stepping through a match that was just rendered may not
  keep it selected.
- A formula that is a link's only content is not clickable (it is drawn as
  pixels, so there is no text to hit); the link still has the link style.

## Testing gaps

- Tooltips computed on hover (`query-tooltip` on the text view, table-cell
  labels and linked pictures) cannot be triggered by the tests (a
  `GtkTooltip` cannot be created outside GTK's own tooltip handling); the
  tests call `Session::link_tooltip` directly, including the background
  file check and its result, and the hover is checked by hand.
- A real stalled mount (a FUSE file whose read hangs) is only tested by
  hand; the GUI unit tests drive a stalled block by hand (forcing it,
  delivering a late result and a late failure) and `Pool::rescue` is
  unit-tested with a job that blocks.

- Real clicks on a table cell's link (press, drag, release through GTK's
  event dispatch) cannot be synthesised by the tests; the decision logic
  (`label_click_target`, `layout::link_click_completes`) is tested, but the
  event controller itself and `event_label_point` are not (GTK has no
  public way to construct a button event). The clicks were checked by hand
  with `xdotool` on Xvfb (a click opens, a drag selects and opens nothing,
  a click after a selection opens); the pointer cursor after a click is
  only checked by hand.

- The link confirmation dialog's "Open Anyway" (which hands the file or
  URL to its default application) is not exercised by the tests, to launch
  nothing; the tests check that a dangerous file, web link or mail link
  shows the dialog with Cancel as the default, and that nothing else is
  launched.
- The "physical size" factor of a real monitor is only checked by hand:
  headless X reports one monitor whose millimetre size is made up. The GUI
  unit tests set the factor directly (`DocWindow::set_physical`) and check
  that the setting applies `monitor_factor`; `settings::physical_factor` is
  fully tested.
- The settings file is saved from the GUI only in the unit tests (into a
  temporary folder) and created by the binary in `tests/cli.rs`; saving at
  quit (the application's `shutdown`) runs the same `Prefs::flush` the unit
  tests call, but the signal itself is not checked.
- Moving a window to another monitor (the surface's `notify::scale` and
  `enter-monitor` signals) is not tested: headless X has one monitor and
  one scale. The GUI unit tests call `Session::rescale` directly (whole and
  fractional scales, a lower and a higher limit) and check following the
  headless monitor once.
- A real window resize is not tested (headless X without a window manager
  does not resize windows); the tests check that the width signal wakes the
  frame callback.
- The file chooser's response and the error dialog need user interaction,
  so the tests do not reach them; check them by hand after changing them.
- Zooming (Ctrl+wheel, Ctrl+plus/minus/0, pinch) and the code cards' copy
  button need input events, so the GUI tests do not reach them; the
  library logic behind them is tested, and the GUI is checked by hand (or
  with `xdotool` on Xvfb, see `notes/testing-and-tooling.md`).
- The find bar (Ctrl+F, `/`, highlighting, marks and the mode popover)
  needs input events too, so the GUI tests only confirm the viewer starts
  and exits cleanly with it installed; the matching logic is fully tested
  and the interaction is checked by hand.
- Clicking links (the view's click gesture, the pointer cursor, the hover
  tooltip, table-cell link hit-testing, `GtkUriLauncher` and
  cross-file/anchor scrolling) needs input events and a running desktop
  session, so the GUI tests do not reach it; the resolution and range logic
  is fully tested, and the interaction is checked by hand (or with `xdotool`
  on Xvfb, see `notes/testing-and-tooling.md`). That only a single click opens a link (not the
  second click of a double click) is tested through `layout::opens_link`,
  not with real clicks. The GUI unit tests do open a real document
  session and check that every heading is registered at its own buffer
  offset and that a clicked fragment is resolved and found, but not the
  scrolling itself.
- The right-click menu's event path (the capture-phase controller, `pick`
  and the popover on screen) needs real button events, which the tests
  cannot synthesise; they check the classification of widgets, the menu
  model, the actions and what they put on the clipboard, and the click
  itself is checked by hand with `xdotool click 3` on Xvfb.
- The zoom ceiling is tested end to end in the GUI unit tests (a picture
  lowering it zooms the window out, the indicator shows "(max)", zooming in
  is refused), but the indicator's click and keyboard/wheel zooming against
  the ceiling are checked by hand.
- How a loaded image is placed (standalone at the window width, inline at
  the line height, in a table cell, and its place in a zoom re-render) needs
  a display and input events, as do clicking a linked image and the
  alt-text search highlight on pictures, so the GUI tests only confirm the
  viewer starts and exits cleanly with images in the document (including a
  table cell); the decoding, sizing arithmetic, resolution, link and
  searchable-alt logic are tested, and the interaction is checked by hand.
  The pure/layout helpers around pictures are unit-tested in `main.rs`
  (text tags, code cards, `ScaledTexture::scale_size`, label link
  hit-testing), but the placement itself (`insert_image`,
  `make_picture_clickable`, `rich_cell_widget`) is only smoke-tested: the
  viewer opens a document with images and exits cleanly, without the
  placement being asserted.
