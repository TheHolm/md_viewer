# Loading, scrolling and process lifecycle

The frame callback, the held scroll spot after a zoom, render jobs and their locations, slow graphics and waiting blocks, and signal handling at startup.

- The frame callback (`Session::wake_ticks`) runs only while there is
  work: it stops after `layout::IDLE_FRAMES` frames that resize nothing
  with no held spot, and is woken by the adjustments' `changed` signals
  (the view's width shows in the horizontal one), new blocks, redrawn
  graphics and `hold_anchor`.

- The spot held after a zoom (`hold_anchor`) is let go of on user input
  only: Ctrl-less wheel scrolling (the window's scroll controller), a
  scrolling key (`layout::is_scroll_key`), a press on the vertical
  scrollbar and a touch drag (`Session::release_anchor_on_input`, named
  `RELEASE_CONTROLLER` so the tests find and emit them). Do not release on
  `value-changed`: GTK moves the value itself while a zoom resizes the page.

- Each `Job` carries a `progressive::Location` (table cell as row and
  column, index among the inlines), so `place` stores a result without
  walking the document; keep `for_each_graphic`'s order and the locations
  in step (`every_location_reaches_its_graphic`).

- Slow graphics: once the next block has waited `progressive::STALL_MS`
  (1 s) with all of its graphics submitted, `Session::force_stalled` puts it
  on the page anyway (`Progress::force_next`); each missing graphic is a
  `ScaledTexture::pending` spinner (`layout::pending_size`) with
  `Held::Pending`, filled in by `redraw_slot` when its result arrives (or
  `Held::Failed` with the reason, `ScaledTexture::show_failure`, sized to
  the message). `restart_run` re-renders pending graphics, not failed ones.
  `Pool::rescue` (called every poll) starts a worker for each one busy
  with a single job for `STALL_MS` while jobs are queued, at most
  `MAX_EXTRA_WORKERS` beyond the pool's own; a worker that finishes while
  more non-stuck workers run than the pool needs stops. The pool's spawner
  holds the `deliver` callback, so `Pool::cancel` drops it (else the
  results channel would never close).

- Budget for waiting graphics: a result for a block not on the page yet
  goes through `progressive::store_waiting` with the page's bytes and the
  other waiting results (`Session::waiting_bytes`); over the budget it is
  stored without pixels (`without_pixels`, `has_pixels`), goes on the page
  as a spinner of its real size with `Held::Dropped`, and is drawn by
  `redraw_near` like any dropped graphic.

- Signal handlers are installed in `main` before `app.run`, not in
  `startup`: on a busy machine GTK's start can take over a second, and a
  SIGTERM before the handler exists kills the process (status 143), which
  `tests/cli.rs` saw on a loaded VM.
