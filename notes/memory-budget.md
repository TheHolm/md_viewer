# Memory budget and caches

The per-document pixel budget, dropped and limited graphics, the shared caches and their locking, and how the budget reaches the workers.

- The budget counts each pixel buffer once (`progressive::held_bytes`, by
  `Arc` pointer; a slot's texture keeps its buffer alive, so a key is not
  reused while counted) and drops buffers whole (`plan_budget`). The cache
  returns the entry another worker inserted first (`insert_bounded`), so
  one formula shown many times shares one buffer. If what is near the view
  alone exceeds the budget, the newest graphics there show "can't render:
  document memory limit reached" (`Held::Limited`,
  `ScaledTexture::show_message`) and are asked for again once they fit.
  The budget is planned from an idle callback after layout (`schedule_budget`),
  never right after appending: lines not yet laid out report positions
  that make everything look near the view.

- Graphics over the document limit (`Held::Limited`) are asked for again
  wherever they are on the page as soon as they fit in the room left
  (`Session::redraw_near`, nearest first, after counting the dropped
  graphics near the view that are being redrawn), so the message is only
  shown while the budget really is full.

- `Session::budget` is the document budget as a field only so the GUI unit
  test can lower it (a real 1 GiB document would be too heavy for a test).

- Do not hold a `Cache` map's guard while calling `insert_bounded`: writing
  `match lock(&map).get(&key) { ... insert_bounded(&map, ...) }` keeps the
  scrutinee's guard alive for the whole `match` and deadlocks on the second
  lock. Read `.cloned()` in its own statement first (the image cache does).

- The memory budget travels with `RasterSettings::budget` to the workers
  (`graphics::zoom_limit_within` refuses a graphic over it) and is part of
  the formula and image cache keys, since a refusal is cached as an `Err`.
