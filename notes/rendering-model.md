# Rendering model

How Markdown becomes what is on the page: blocks, lists, tables, math, code cards, loading, zoom, diagrams, images, links and search, as seen by the user.

- `render` never fails: anything it does not understand (raw HTML, footnote
  references) is shown as plain text rather than dropped.
- Blocks are separated by one blank line; list items by a single newline.
- List items are prefixed with `• ` (unordered) or `N. ` (ordered), indented
  four spaces per nesting level; task list items additionally get `[x] ` or
  `[ ] `.
- Tables are `Block::Table`s shown as grid widgets: bold, shaded header row,
  striped body rows, per-column alignment, inline styles kept in cells, long
  cells word-wrapped to the table's width (see `layout::table_fit`: the room
  of the window is used to cut the table's height, never more, and a small
  table is not stretched), rows padded to the same column count. A table
  that cannot fit even with every cell wrapped as far as its longest word
  scrolls horizontally. A text cell's label fills the whole cell (the
  padding is the label's, `.md-cell-text`), so a drag starting anywhere in
  the cell selects its text.
- Math: `$…$` is inline, `$$…$$` is display math on its own centred line
  (inline inside a table cell). Only the dollar syntax is supported, not
  `\(…\)` or `\[…\]`. A lone `$`, `\$` and dollars in code are text.
  mhchem's `\ce{}` and `\pu{}` work inside math.
- Other code blocks (fenced or indented) are `Block::Code` cards: the
  language from the info string's first word in a small header, a copy
  button that copies the code exactly (no trailing newline) and shows a
  check mark for `COPY_FEEDBACK_MS`, monospace text whose long lines scroll
  sideways. A card always starts on its own line (in a list item, on the
  line after the marker) and is indented `CODE_INDENT` px per enclosing list
  or quote. A text selection cannot run from the surrounding text into a
  card (it is a separate widget).
- Loading is progressive: text is not shown before the graphics in it,
  but blocks appear in document order as soon as they are complete (a block
  still waiting after a second goes on the page with spinners for its
  missing graphics, which appear when ready and may move the page below
  them); the
  page is revealed (behind a spinner until then) once the first screen is
  full, and a header bar spinner shows until everything is on the page and
  while a zoom re-renders.
- Zoom (50%-300%) scales text, tables, code cards, math and diagrams;
  graphics are re-rendered sharp at the new size, visible ones first. The
  zoom belongs to the window and carries over to the next document opened
  in it. A new window opens at the settings' default zoom (Ctrl+0 and the
  indicator return to it: `Zoom`'s home level), or at the zoom last chosen
  when "remember last zoom" is on (`Prefs::note_zoom`, only for changes the
  user makes: `DocWindow::change_zoom`, not the ceiling's
  `apply_zoom(.., false)`). A document can lower the maximum:
  the window's zoom stops where anything on the page (any graphic, or the
  largest heading) would exceed the size limit (ten screens, see
  `graphics`). Graphics are measured as they render, so a graphic arriving
  later can lower the ceiling below the current zoom; the window then zooms
  out to it (`Session::note_limit`/`report_limit` -> `DocWindow::limit_zoom`,
  reported after a poll so nothing is borrowed). The header bar shows the
  zoom percentage when it is not the default ("(max)" at the ceiling);
  clicking it resets the zoom.
- A fenced code block whose info string starts with `mermaid`
  (case-insensitive) is a `Block::Mermaid` diagram, drawn on a white card
  in both themes (Mermaid's colours assume a light background).
- A formula or diagram that cannot be rendered is shown as its source in
  code style; display math and diagrams add a line with the reason, inline
  math a short "⚠ reason" after it (`Math::failure_note`). Nothing is ever
  dropped.
- Images: `![alt](path)` in a paragraph is loaded from a local file
  (resolved against the document, `file:` URLs allowed) and drawn. An image
  alone on its line (or after a list marker) is a standalone picture, scaled
  to the window width like a diagram; one among text is an inline paintable
  capped to a few lines high and sitting on the baseline. Raster formats go
  through the `image` crate (Exif orientation applied, the file's own
  pixels, scaled by the screen when drawn), `.svg` through resvg (including
  raster images embedded in the SVG). A picture larger than the size limit
  shows `[image: <alt> — too large (...)]`. Network destinations (`http`/`https`) are
  never fetched - that is deliberately not supported and not planned - and
  an empty source, unsupported scheme, missing file or unreadable format
  shows `[image: <alt> — <reason>]`. An image in a table cell is drawn inline
  (at about the line height) in the cell's row of labels and pictures.
- Adjacent text with identical styles is merged into one span.
- Links: a `Span` carries its destination, so the GUI makes the text
  clickable without re-parsing. A single click opens it (web/`mailto:` and
  non-Markdown local files via `GtkUriLauncher`, Markdown files in a new
  viewer window, relative paths resolved against the document); a
  `#fragment` scrolls to the matching heading, found by its slug
  (`heading_slug`) or its GitHub spelling (`github_slug`; duplicates get
  `-1`, `-2`, ... in each). Every heading has its
  own anchor, registered at its first character as its text block is
  appended (`links::heading_starts`). What a click does is decided by
  `links::link_action` (see `links.md`):
  other schemes are refused, empty destinations ignored, and a
  formula that is a link's only content is not clickable (it is drawn as
  pixels). An image that is a link's content *is* clickable: a standalone or
  table-cell picture gets a click controller on its box, an inline one a
  link range over its buffer character. Hovering a link shows what a click
  does (`links::link_tooltip`) in a tooltip: both the
  text view and table-cell labels use `query-tooltip` (whose coordinates are
  widget-space, the same as `dest_at`/`label_link_at`) and set plain tooltip
  text, so destinations containing markup characters are safe.
- Search matches the rendered document *and* the parsed text of blocks not
  yet rendered: the whole text buffer (including fallback sources),
  table-cell text, code-card text, the labels inside diagrams and image alt
  text, plus `search::document_units`'s span runs, cells, code and alt for
  blocks still off the page; formula source is not searchable (a rendered
  formula is pixels). Matches are found per source and kept in document
  order by buffer offset (with `i32::MAX` and block order for unrendered
  ones); a diagram match highlights its whole card, an image alt-text match
  highlights a standalone or table-cell picture's box (an inline image's alt
  text only counts and marks the scrollbar), and a match in an unrendered
  block is counted but not highlighted until it is rendered. The find bar's
  count is followed by "…" while any block is still off the page.
