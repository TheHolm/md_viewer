# Right-click menu

How the viewer's own context menu takes over the right button, what Select All and Copy act on, and the GTK traps met building it.

- Right click (`Session::install_context_menu`): GTK's own popups on a
  selectable label or the text view open from their press gestures, and a
  gesture on the widget cannot beat them (see the selectable-label note in `gtk-quirks.md`), so a
  capture-phase `EventControllerLegacy` on the document's `ScrolledWindow`
  takes the secondary-button press and release and returns `Stop`: nothing
  below ever sees them. (`xdotool click 3` on Xvfb checks it.) The widget
  under the pointer is `scrolled.pick(..)`, classified by
  `Session::menu_target` walking up its parents to the first
  `md-image`/`md-diagram` card (picture), `md-code` card, `md-cell` cell, or
  the text view; other things (scrollbars) are passed on untouched. Select
  All and Copy act on the *cell* or card, never beyond it. A plain cell, and
  a code card, is one label: `select_region(0, -1)`. GTK allows only one
  selected label at a time (a selected label owns the primary selection and
  taking it deselects the previous owner, silently, in
  `gtk_label_content_detach`), so a cell that is a row of several labels
  and pictures (`md-cell-rich`) cannot be selected that way: Select All
  *marks* it (`md-cell-selected`, `Session::select_cell`), until any
  primary press in the document (`install_context_menu`'s `GestureClick`) or
  another Select All, and Copy then takes the text of all its labels. Copy
  Code presses the card's own copy button, so it copies exactly what that
  does. Copy Link copies the destination as written (never resolved or
  fetched). Labels' and linked pictures' links are kept per widget in
  `Session::widget_links` because the menu has to find the link under the
  pointer. The menu key, Shift+F10 and a touch long press are not handled
  (see `BUGS.md`).

- Right-click gotchas: (1) a `PopoverMenu` built from a model with
  *sections* was cut short in GTK 4.18 (the last item half hidden, or whole
  sections missing), so the menu is one flat list of items; (2) never
  release the primary selection and take it again at once (`place_cursor`
  on a text view that has a selection, then selecting a label): the X
  server's late "lost selection" notice deselects the new one, so the new
  selection is made first and the text view's collapsed after
  (`collapse_text_selection`); (3) `TextView::iter_at_location` rounds to
  the nearest character boundary, so an inline picture under the pointer can
  be the character *before* the iterator (`inline_picture_at` checks both);
  (4) a screenshot (`import`) taken while a popover is open can come out
  late or empty on Xvfb: retry it.
