# Search

The find bar: case folding, regex over embedded objects, buffer offsets versus byte offsets, refreshing while loading, and the window's find shortcuts.

- While a document loads, an active search is refreshed at most every
  `layout::SEARCH_REFRESH_MS` (200 ms), at once when the last block is on
  the page, and before stepping to another match (`request_refresh`).

- Case-insensitive search uses Unicode full case folding: `src/casefold.rs`
  is the `C` and `F` lines of the UCD's `CaseFolding.txt`, generated once
  (one `(char, &str)` pair per line, sorted, binary-searched; a character
  not listed folds to itself). Do not mix it with `char::to_lowercase`:
  folding maps Cherokee small letters to the capitals, the opposite of
  lowercasing, so a mix would never match them. To update, regenerate the
  table from a newer `CaseFolding.txt` (fetched by hand, outside the
  viewer) and update the version in its header.

- The window's find shortcuts (`handle_key`: `/`, `n`, `N`, Escape) run in
  the capture phase over the whole window, so they step aside
  (`keys_belong_elsewhere`) while an `adw` dialog is shown in the window
  (`visible_dialog`) or the focus is in a popover; otherwise they would
  take Escape from the dialog and the menus.

- Regex search runs on each piece of text between U+FFFC object
  placeholders (`search::regex_ranges`), so `.`/`\W`/`\S` never match an
  embedded object and no match spans one. A leading byte-order mark is
  stripped in `render`. `ImageRef::failure_reason` is the one place an
  image placeholder's reason comes from (text view and table cells).

- Text buffer offsets count characters, but `search::Matcher::find` returns
  byte ranges; `search::char_ranges` maps them. Pango `AttrList` indices
  (used to highlight table and code labels) are byte offsets into the
  label's text, so the byte ranges are used directly there.

- A search started while a document is still loading only covers what is on
  the page so far; `append_ready` re-runs it as blocks arrive, so the count
  and marks grow until loading finishes.
