# Layout: the GUI (`src/main.rs`)

How the GTK4/libadwaita application in `src/main.rs` is put together: windows, sessions, rendering run, zoom, search and the other widgets' wiring. The rest of the repository map is in `layout-library.md` and `layout-repo.md`.

- `src/main.rs` - the GTK4/libadwaita GUI: the application and its windows.
  Each window is a `DocWindow`: an `adw::ToolbarView` with a header bar
  (Open button on the left; the main menu button - Preferences - and a small
  loading `adw::Spinner` on the right)
  over either the empty start page (`adw::StatusPage`, shown when no `FILE`
  is given) or the document: a read-only `GtkTextView` in a
  `GtkScrolledWindow`, in a `GtkOverlay` whose `GtkRevealer` "cover" (a
  centred 48 px spinner, shown after `SPINNER_DELAY_MS`) hides the page
  until the first screen is full. The `win.open` action (Ctrl+O) runs a
  `gtk4::FileDialog`; the picked file opens in a new window, except that an
  empty window is reused (`md_viewer::open_target`). The file is read and
  parsed on `gio::spawn_blocking` before any window changes: a failure for
  the command line `FILE` goes to stderr with exit status 1, one for a
  picked file to an `adw::AlertDialog` (`md_viewer::Origin`). Ctrl+W closes
  a window. SIGINT/SIGTERM quit cleanly through the main loop.
  - Each shown document is a `Session`: it starts a `progressive::Pool`
    (one worker per CPU) over the graphics up to a *frontier*, collects
    results from an `mpsc` channel every 16 ms (`POLL_MS`, a
    `glib::timeout_add_local` that stops when idle), stores them with their
    blocks and appends each block once it and every block before it are
    complete (`progressive::Progress`). Content is only ever appended, so
    nothing on the page moves - except after a block waited more than
    `progressive::STALL_MS` for a graphic and went on the page with a
    spinner in its place (see "Slow graphics" in `loading-and-scrolling.md`). The frontier advances as the user scrolls
    near the end of what is rendered (`Session::advance_frontier`), so a very
    large document only renders the graphics near the view; the workers wait
    on a condition variable for more jobs (`Pool::submit`) instead of
    finishing. `progressive::Phase` decides the cover; the header spinner
    shows while the run has outstanding work or a re-render is pending.
  - Text goes into the buffer with one `GtkTextTag` per `Style`; formulas
    are paintables (`ScaledTexture`: a device-pixel texture drawn at its
    logical size, replaceable in place), lowered by a per-formula `rise` tag,
    display math centred; tables are a `GtkGrid` of wrapping labels in a
    horizontal `GtkScrolledWindow`; code blocks are cards (`code_card`:
    language label, copy button, monospace selectable label in a horizontal
    scroller); diagrams are a `GtkPicture` on a white card. A standalone
    image is a `GtkPicture` in a `md-image` box (so a search match can
    highlight it) registered in `Resizable` (fit to the view width); an
    inline image is an `insert_paintable` (capped by the worker), and an image
    in a table cell is an inline `GtkPicture` in the cell's row of labels and
    pictures. A network, unsupported or unreadable image becomes
    `[image: alt — reason]` text with no `Slot`. A picture that is a link's
    content is clickable (a controller on its box; an inline one via a
    `LinkRange` over its `U+FFFC`), and every picture's alt text is a search
    entry (see the search bullet). Table and
    math-cell labels are plain text (`use_markup` off) styled with a single
    Pango attribute list built from `label_text`'s style runs (see
    `src/lib.rs`), never with markup. Every graphic on
    the page has a `Slot` (its `ScaledTexture`, rise tag, picture entry,
    buffer offset) so a re-render can replace it.
  - Anchored widgets only get their minimum size, so `Resizable` (run from
    a tick callback) sizes them from their content and the view width:
    tables at the narrowest width that gives the least height, within the
    view and never wider than every cell on one line (`layout::table_fit`,
    cached per table; one that cannot fit scrolls),
    code cards as wide as the view minus their indent, diagrams and
    standalone images scaled down to fit.
  - Zoom (`md_viewer::zoom`): `win.zoom-in`/`zoom-out`/`zoom-reset`
    (Ctrl+plus/=/minus/0 and keypad), Ctrl+scroll and a pinch
    (`GestureZoom`), all on the toolbar in the capture phase. The text size
    is a per-window CSS class (`md-zoom-N`, `font-size` in px from the
    window's base font) on the text view, inherited by the cells and code
    cards. Pictures are stretched at once (`Slot::stretch`), the run is
    cancelled, and `REZOOM_DELAY_MS` after the last step all graphics are
    re-rendered at the new zoom in `progressive::zoom_order`. A mark at the
    line at the top of the window plus the fraction into it is held in
    place (`hold_anchor`/`keep_anchor`, every frame for `ANCHOR_HOLD_MS`
    after the last change; a normal scroll releases it).
  - Vertical wheel scrolling over a table is passed to the document
    (`pass_vertical_scrolls`); horizontal scrolling still scrolls the table.
  - Widget styling is the `CSS` constant; sizes and classes come from
    `md_viewer::layout`.
  - Search (Ctrl+F or `/`) shows a `GtkSearchBar` above the document with a
    search entry, count label, previous/next buttons and a mode button
    (smart case, ignore case, regex). A `Session` keeps a `Search`: the
    whole text buffer is one search source, and every table-cell label,
    code-card label, diagram (its extracted labels joined) and image (its alt
    text) is a `SearchEntry` registered as it is appended. On top of that,
    `search::document_units` lists the parsed document's render-independent
    text (span runs split around formulas and images, table cells, code,
    image alt) in document order, so a search covers blocks not yet rendered:
    matches there are counted (with the sentinel buffer offset `i32::MAX`,
    ordered by block) and, when navigated to, trigger `render_to` and a
    pending scroll. While any block is not on the page, the count label shows
    "…" (`SearchSummary::pending`). Matches are
    highlighted with text tags (buffer), a rebuilt Pango attribute list
    (labels, with their base style runs plus the highlight ranges), a CSS
    class (diagram cards and standalone/table-cell image boxes) or nothing
    visible (an inline image's alt text, whose picture is a paintable and
    only counts and marks the scrollbar); the current match scrolls into
    view, and a narrow `DrawingArea` over the scrollbar's right edge draws a
    mark per match.
    `/`, `n`, `N` and Escape are a capture-phase key controller on the
    window that lets keys through while the search entry is focused.
    Searching re-runs as blocks are appended while loading.
