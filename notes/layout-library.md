# Layout: the library (`src/*.rs` except `main.rs`)

What each module of the `md_viewer` library does (`lib.rs`, `graphics`, `progressive`, `settings`, `zoom`, `layout`, `search`, `menu`, `hidden`, `links`). The GUI is in `layout-gui.md`.

- `src/lib.rs` - all non-GUI logic, exposed publicly so the GUI and the
  integration tests share exactly one implementation: the app version
  (`version`, the `VERSION` file embedded at compile time), the application
  ID (`APP_ID`, which the `.desktop` file and icons are named after), the
  Markdown MIME types and file patterns (`MARKDOWN_MIME_TYPES`,
  `MARKDOWN_PATTERNS`), the decisions made when opening a document
  (`Origin`, `open_target`, `chooser_folder`), reading the document
  (`read_document`, and `open_document` = read + render), the error text for an unreadable file (`error_message`), the
  window title (`window_title`), the Markdown renderer (`render`) and Pango
  markup for table cells (`pango_markup`, `escape_markup`, and the shared
  colour constants), plus `label_text` (flattens inlines into plain text
  and `StyledRun`s so labels can be styled with Pango attributes instead of
  markup). `render` turns Markdown into a `Vec<Block>`:
  `Block::Text` (flowing `Inline`s: `Inline::Text(Span)` - text plus its
  `Style`s and an optional link destination - `Inline::Math(Math)` and
  `Inline::Image(ImageRef)`),
  `Block::Table(Table)` (per-column
  `Align`, header and rows of `Cell`s, i.e. `Vec<Inline>`) and
  `Block::Mermaid(Diagram)` and `Block::Code(CodeBlock)` (language from
  `code_language`, verbatim text, nesting `indent`; `clipboard_text` is what
  the copy button copies). `Math`, `Diagram` and `ImageRef` carry an `image`
  that is `None` after `render` and filled in by `graphics::render_document`
  or the GUI's worker pool. An `ImageRef` keeps its source as written, its
  alt text and the link destination it is the content of (`link`, `None`
  when it is not inside a link, used to make the picture clickable), plus an
  `ImageState`: `Unresolved` (straight after `render`),
  `Local(path)`, `Remote` (a network URL, never loaded) or
  `Unsupported(reason)`. `resolve_images` (called by `open_document` and the
  GUI, which know the document path) fills the state in with
  `links::resolve_image`; `image_is_standalone(inlines, index)` says whether
  an image is alone on its line, after any list marker (see the
  merged-paragraphs note in `images.md`). `ImageRef::placeholder`
  builds the `[image: alt — reason]` text.
  `Style::tag_name` names each style's text tag; `Style::ALL` lists every
  style so all tags can be created up front. Private helpers (`Renderer`,
  `TableBuilder`, `push_inline`, `trailing_newlines`, `normalize`) have unit
  tests in the same file.
- `src/graphics.rs` (`md_viewer::graphics`) - turning formulas, diagrams and
  images into pixels: `math_svg`/`render_math` (mathra; math at `MATH_SCALE` =
  1.21x the text size like KaTeX, in the text colour, with its depth below
  the baseline), `mermaid_svg`/`render_mermaid` (merman), `rasterize` (resvg
  into premultiplied RGBA `Image`s at a device scale; the system font
  database is loaded once and generic `sans-serif` is pointed at an
  installed family, GNOME's Adwaita Sans first, see `pick_family`),
  `decode_image`/`load_image` for local image files (PNG/JPEG/GIF first
  frame/WebP through the `image` crate, `.svg` through `rasterize`; Exif
  orientation is applied, straight alpha is premultiplied; raster images
  keep the file's own pixels - never enlarged for HiDPI, which adds no
  detail and multiplied the memory - and one file pixel is one logical
  pixel; an inline image is shrunk to the pixels it is drawn with; the
  logical size grows with the zoom like math and diagrams) and
  `render_document`, which fills in every graphic of a rendered document one
  after another. `rasterize` also collects every SVG text node into
  `Image::labels` (usvg expands `<use>`, so a diagram's labels are found at
  their drawn positions); math clears them because it draws outlines. `RasterSettings` carries the text size, device scale (fractional with fractional scaling), text
  colour, zoom (math is typeset at `font_px * zoom`, diagrams drawn
  `zoom` times their natural size) and the size limit `max_px`.
  The size limit: nothing is ever drawn larger than `SCREEN_MULTIPLE` (10)
  times the screen in device pixels (`max_px_for`; `FALLBACK_MAX_PX` before
  the window is on a monitor, and in tests). `zoom_limit` checks a
  graphic's size at 100% before anything is allocated (in floating point,
  so a huge SVG size is not wrapped into a bogus "no area" error): over the
  limit it is refused with "too large (...)", shown in its place; otherwise
  `Image::max_zoom` is the largest zoom it fits at, and asked for more it is
  drawn at that zoom, never larger. A raster file is checked from its
  header (Exif orientation applied) before its pixels are decoded, with
  `image::Limits` as a backstop, so a decompression bomb costs nothing.
  Files are read through `md_viewer::read_limited`: regular files only
  (checked before opening, so a FIFO cannot block and `/dev/zero` cannot
  fill memory), not on a kernel file system (`kernel_file_system`: proc,
  sysfs, debugfs, ... on Linux by magic number, procfs/devfs/fdescfs/
  linprocfs/linsysfs on FreeBSD by name, checked on the opened file) and at
  most `MAX_FILE_BYTES` (64 MiB). This covers the
  document, image files and the files an SVG file's `<image href>` names;
  those resolve against the SVG's folder (`svg_options_for`, a custom
  usvg `ImageHrefResolver`), and formulas and diagrams cannot refer to files
  at all. Raster images embedded in an SVG (files or `data:` URLs) are
  checked from their header against the size limit and
  `EMBEDDED_MAX_PIXELS` (64 Mpx) before resvg decodes them, and an SVG
  embedded in an embedded SVG is left out (`one_nested_svg`, a thread-local
  flag): usvg parses embedded SVGs recursively with no depth limit, and a
  stack overflow aborts the process. Render workers run with
  `progressive::WORKER_STACK_BYTES` (16 MiB) of stack for the same reason.
- Memory: `Image::pixels` is an `Arc<Vec<u8>>` shared by the cache, the
  document and the GTK texture (`SharedPixels`, `glib::Bytes::from_owned`,
  no copy); a block's results are cleared from the parsed document once it
  is on the page (`progressive::clear_graphics`). The cache maps are also
  bounded in bytes (`CACHE_BYTES`, 96 MiB each). Each document has a budget
  of `DOCUMENT_BUDGET` (1 GiB) of pixels on the page: a graphic needing more
  at 100% is refused ("memory limit (...)"); otherwise, when the page holds
  more, `Session::enforce_budget` drops the graphics farthest from the view
  (`progressive::plan_budget`, never within `layout::KEEP_SCREENS` screens of
  it): their texture is freed and a spinner of the same size stands in
  (`ScaledTexture::show_spinner`, an `adw::SpinnerPaintable`), so nothing
  moves. `Session::redraw_near` asks the pool for dropped graphics coming
  near the view again (`Slot::held`: `Drawn`, `Dropped`, `Requested(run)`; a
  request from a run cancelled by a zoom is made again). Both run after each
  poll and, via `schedule_budget`, once idle after the adjustment's
  `changed`/`value-changed` signals. A zoom re-renders only drawn graphics.
  The budget does not limit the zoom. Diagram labels are measured with the
  same font files resvg draws them with (merman's `native-fonts`,
  `native_fonts`/`font_files`; merman's built-in estimates if no font files
  can be loaded). `Graphic` names one formula, diagram or image; `Cache` (one
  shared instance, `Cache::shared`) keeps rendered formulas by source and
  settings, laid-out diagram SVG by source, and decoded images by path and
  settings, each map emptied when it reaches its limit. An image `Graphic`
  carries an `inline` flag: inline images are capped to a few lines high
  (`cap_inline`), standalone ones keep their natural size (the GUI then fits
  them to the window like a diagram).
- `src/progressive.rs` (`md_viewer::progressive`) - progressive, parallel
  loading: `for_each_graphic`/`jobs`/`place` number the graphics in
  document order and store results (formulas and images everywhere, in text
  and table cells, plus diagrams; non-local images are skipped; an image in a
  table cell is always inline, one in a text block is standalone when alone
  on its line);
  `Progress` decides which blocks may go
  on the page (strictly in order, each once complete) and what to re-render
  after a zoom (`reset_unshown`, bounded by the frontier so far-off graphics
  stay unrendered); `zoom_order`; `Phase` (FirstScreen,
  Background, Done); `Pool`, the worker threads (a shared queue taken from
  the front, plus a condition variable the workers wait on when it empties,
  so `Pool::submit` can add more jobs for lazy rendering; cancelled on
  `cancel` or drop, which wakes the waiters; a result finished at that
  moment may still arrive, so the GUI tags runs with a generation).
- `src/settings.rs` (`md_viewer::settings`) - the persistent settings,
  pure apart from the file: `Settings` (colour scheme, default zoom, remember
  last zoom and the last zoom, "physical size", memory budget in MiB),
  `parse` (a GLib `KeyFile`; never fails, each bad key takes its default,
  values clamped/snapped) and `serialize` (written by hand, every key with a
  comment), `initial_zoom`, `budget_bytes`, `physical_factor` (logical
  pixels per inch over 96, from the monitor's width in mm; 1.0 below
  `MIN_MONITOR_MM`, clamped to 0.5-2.0), `config_path`, `load_or_create`
  (reads through `read_limited`; a missing file is created with the
  defaults; an existing one is never rewritten on startup, even if
  invalid) and `save` (temporary file in the same folder, then rename).
  The GUI side is `Prefs` in `main.rs`: one per thread (`prefs()`), loaded
  in `connect_startup` (after clap, so `--help` creates nothing), applying
  each change to every registered window (`Prefs::update`) and saving
  `SAVE_DELAY_MS` after the last change and at `shutdown` (`flush`). The
  Preferences dialog (`preferences_dialog`, an `adw::PreferencesDialog`,
  `win.preferences`, Ctrl+, and the header bar's main menu) changes them
  through `Prefs::update`. Its footer (`about_line`, `AUTHOR`, `REPO_URL`
  from `lib.rs`) is one dimmed, selectable `gtk4::Label` of plain text, with
  the address written out rather than linked (a `LinkButton` sits on its own
  line and the viewer opens nothing). The address is GitHub's; `origin` is a
  private Gitea server and must not appear in the code.
- `src/zoom.rs` (`md_viewer::zoom`) - zoom levels (`STEPS`, 50%-300%),
  `Zoom` (step in/out, reset to its `home` level, free `set` for pinches, `scroll` accumulating
  wheel clicks and stopping at the ends, the document's `ceiling` that every
  change is clamped to, and the header bar `indicator` text),
  `wheel_clicks` (touchpad pixels to clicks) and the zoom CSS.
- `src/layout.rs` (`md_viewer::layout`) - the GUI's sizing and styling
  arithmetic as plain functions, so it is tested without a display: the
  width available to anchored widgets, table and diagram sizes, Pango font
  size to pixels, colour channels, heading scales, the baseline `rise` of
  inline math, column alignment and table cell CSS classes, code card
  widths, scroll distances passed on from tables, the zoom anchor
  arithmetic and a few GUI timings. `main.rs` only applies the results to
  widgets.
- `src/search.rs` (`md_viewer::search`) - the find bar's matching, pure
  and tested: `SearchMode` (smart case, ignore case, regex), `Matcher`
  (a query compiled once; `find` returns byte ranges; Unicode full case
  folding, from the table in `src/casefold.rs`, maps each folded byte back
  to its source character, and
  zero-width regex matches are skipped), `char_ranges` (byte to
  character-offset ranges for the text buffer) and the match navigation
  helpers (`next_index`, `first_at_or_after`).
- `src/menu.rs` (`md_viewer::menu`) - the right-click menu's content, pure
  and tested: `Surface` (text, cell, code card, picture), `Context` (what
  is under the pointer: a link, an image, a selection), `Item`, `items`
  (the menu's items, in order) and `enabled`. `main.rs` builds the popover from
  it (`Session::show_context_menu`).
- `src/hidden.rs` (`md_viewer::hidden`) - characters that are invisible or
  reorder text (C0/C1 controls and DEL, bidirectional controls, zero-width
  and other invisible characters, `hidden_kind`), pure and tested:
  `display_safe` writes every one as `<U+XXXX>` (for file names, paths and
  destinations in tooltips, dialogs, error messages and the window title),
  `code_display` does the same for code but keeps tabs, newlines and CRLF
  (inline code is written out by the renderer; code cards show and search
  `code_display` while the copy button copies `clipboard_text` exactly),
  and `hidden_in_code`/`hidden_summary`/`hidden_warning` list them for a
  code card's "⚠ hidden characters" badge.
- `src/links.rs` (`md_viewer::links`) - clickable links and image
  destinations, pure and tested:
  `resolve_link` (a destination resolved against the document into a web,
  local-file, Markdown-file or same-document-anchor target), `resolve_image`
  (`http`/`https` -> `Remote`, `file:`/paths -> `Local`, anything else ->
  `Unsupported` with a reason), `heading_starts` (the headings inside a
  text block: a text block holds many headings, paragraphs and lists, so a
  heading is a run of spans with the same `Style::Heading`, plus formulas
  or images next to it), `heading_slug` and `github_slug` (heading anchors: ours collapses
  whitespace runs, GitHub's keeps one hyphen per whitespace character),
  `Anchors` (the registry the GUI fills as blocks are appended, adding the
  duplicate `-N` suffixes in document order; fragments are percent-decoded
  by `resolve_link`, so `#%C3%BCber` finds `über`), `file_uri`, and
  `LinkRanges` (the
  character ranges of the clickable text, accumulated as blocks are
  appended).
