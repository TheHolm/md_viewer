# GTK, Pango and text view gotchas

Behaviours of GTK 4, Pango and libadwaita widgets that cost time to find out: event handling, coordinates, labels, text buffers, controllers.

- A `GtkScrolledWindow` with `vscrollbar_policy` `External` still counts as
  vertically scrollable and swallows mouse wheel scrolling (0.3.0's tables
  stopped the document from scrolling under the pointer). Use `Never` where
  the content's own height is right (code cards); tables need `External`
  (their height is measured for the right width by `Resizable`), so they
  pass vertical scrolls on with a capture-phase controller.

- A text view's vertical adjustment never has an `upper` below the window
  height, so "is the page taller than the window" must be measured at the
  end of the buffer (`line_yrange(end_iter)`).

- `TextView::iter_at_location` returns `None` inside the left margin (x = 0
  of `visible_rect`); use `line_at_y` to find the line at the top.

- Paintables in a text buffer (`insert_paintable`) and in a `GtkPicture`
  follow `invalidate_size`/`invalidate_contents`, so `ScaledTexture` can
  change picture and size in place.

- Hit-testing a `GtkLabel`'s Pango layout (`label_link_at`): the pointer
  position is in widget coordinates, but a label larger than its text (a
  table cell stretched by a taller neighbour in its row, `yalign` 0.5 by
  default) draws the layout at `Label::layout_offsets`; subtract them
  first, or the clickable zone, pointer cursor and tooltip sit at the
  label's top left instead of over the text. The offsets are only
  meaningful once the label is allocated, so a test must put it in a window
  and wait for a size.

- A widget's coordinate space in GTK 4 starts at its content box (CSS
  padding is already taken off): event positions and `Label::layout_offsets`
  agree, so a label with padding (the table cells' text labels) needs no
  padding added in `label_link_at`; a hit test that does adds it twice.

- The document's horizontal scroll policy is `External`, not `Never`: with
  `Never` the window's minimum width is the widest anchored widget, so a
  table or code card fitted to the window (`Resizable`, from
  `scrolled.width()`, not the view's width, which cannot get narrower than
  its children) kept the window from getting narrower. The window's own
  minimum is then the header bar's (about 480 px).

- A selectable `GtkLabel` (the table cells) claims every press with its own
  exclusive click gesture, which cancels any other gesture on it, so a
  `GestureClick` there never fires on a real click (emitting its signals in
  a test hides this). Cell links are watched with a capture-phase
  `EventControllerLegacy` (`make_label_clickable`), which sees the button
  events without claiming them, so selection by dragging still works: the
  press remembers the link, and the click completes in an idle callback
  after the label has handled the release (a plain click then leaves
  nothing selected; a drag leaves a selection and opens nothing). Event
  positions are surface coordinates (`event_label_point`). The label sets
  the "text" cursor on press, so the pointer cursor is set again afterwards.
  A double click opens the link on its first click (then selects a word).

- A GTK controller's closures must not capture the widget the controller
  is added to (widget -> controller -> closure -> widget is a cycle that is
  never freed); take it from the controller (`widget()`) or the signal's
  arguments, as `make_label_clickable` does. A window's zoom CSS provider
  is added to the display, so its close-request handler removes it.

- Pango's "show ignorables" (`PangoShowFlags::IGNORABLES`) draws
  bidirectional controls as boxes but still applies them (the text stays
  reordered, and an override in inline code reorders the rest of the line),
  so hidden characters in code are replaced by `<U+XXXX>` text instead.

- A focused `GtkSearchEntry` actually holds focus in its inner editable
  `GtkText`, not in the entry widget itself, so comparing the focus widget
  to the entry is always false and a window-level key handler steals the
  keys typed into the find bar (0.7.0 could not type `n`/`N`). Test
  structurally instead: the focus is the entry or a descendant of it
  (`focus.is_ancestor(&entry)`). `Widget::has_focus` is not reliable here:
  it requires the toplevel to have the *global* input focus, which is false
  under Xvfb with no window manager.

- `pango::Layout::xy_to_index` takes coordinates in **Pango units** (1/1024
  px), not pixels: multiply widget coordinates by `pango::SCALE` before
  hit-testing a label (see `label_link_at` in `main.rs`). Passing pixels
  makes every hit land near the first character.

- `Widget::query-tooltip` reports `x, y` in widget coordinates, and only
  fires when `has_tooltip` is true. Link hover tooltips use it on both the
  text view (`dest_at`) and the table-cell labels (`label_link_at`), with
  `Tooltip::set_text` (plain text, so URLs with markup characters are safe).

- Pango `AttrColor` channels are 16-bit (0-65535), unlike the 8-bit hex
  used by GDK/CSS; `layout::pango_channel` widens an 8-bit value by 257.
  Passing an 8-bit value straight through made the highlight background
  effectively black (matched text looked like black squares).

- Never mix `use_markup` with `GtkLabel::set_attributes`. GTK's
  `gtk_label_update_layout_attributes` merges the attribute lists with
  `_gtk_pango_attr_list_merge`, which aliases `markup_attrs` when the CSS
  style contributes no attributes and then folds the manually-set list into
  it; `set_attributes(NULL)` cannot remove them, so old highlights stuck
  around (single `c` letters stayed after the query changed). Table and
  math-cell labels therefore use plain text and one attribute list rebuilt
  from `label_text`'s `StyledRun`s plus the highlight ranges (`label_attributes`
  in `main.rs`).

- `TextBuffer::text` (`get_text`) omits the U+FFFC characters that represent
  embedded child anchors and paintables, so its indexes drift from buffer
  offsets; `TextBuffer::slice` (`get_slice`) keeps them. The find bar uses
  `slice` (`searchable_text` in `main.rs`) so highlights do not shift after
  tables, code cards, diagrams or formulas.
