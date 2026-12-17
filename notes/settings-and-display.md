# Settings, monitors and themes

Monitor scales, the physical-size factor, light/dark switching.

- Monitors and scales (as GNOME does it): on Wayland each monitor has its
  own scale (100%/200% by default, 125%/150%/175% with fractional scaling)
  and a window keeps its logical size on every monitor; a window across two
  monitors gets the scale of the one it is mostly on. X11 has one global
  scale. GTK's `Widget::scale_factor` rounds a fractional scale up (1.25 and
  1.5 both give 2) and only notifies when that integer changes, so the
  viewer reads `gdk::Surface::scale` (`screen_scale`) and follows the
  surface's `notify::scale` and `enter-monitor` (`DocWindow::follow_monitor`,
  connected on realize). `Session::rescale` keeps every graphic's logical
  size and re-renders with the new device pixels, works the zoom limit out
  again (it can rise), and does not zoom the window out when the new limit
  is below the zoom (`Zoom::set_ceiling_keeping_level`, until the user next
  zooms); the window finding its first monitor is not a move and zooms out
  as usual. The unit tests turn following off (`follows_monitor`) and call
  `rescale` directly; a real monitor move is only checked by hand.

- "Physical size" is an extra factor on the zoom, not a zoom of its own:
  the page is drawn at `DocWindow::effective_zoom` (`Zoom::level` times
  `DocWindow::physical`), which is what reaches the zoom CSS,
  `RasterSettings::zoom` and `Session::zoom_to`/`shown_zoom`, while the
  indicator and the remembered zoom use the window's own level. The
  document's limits (`Session::zoom_limit`, `Image::max_zoom`) are for the
  page as drawn, so `limit_zoom` divides them by the factor; `Zoom`'s
  ceiling never goes below 1.0, so at a factor above 1 a graphic may still
  be asked for beyond its limit, and is drawn at its `max_zoom` instead.

- A light/dark switch (`adw::StyleManager`'s `dark` or `high-contrast`
  notify, watched once in `Prefs::watch_theme`) is announced before GTK has
  recomputed the styles, so `view.color()` still gives the old colour then;
  `DocWindow::follow_theme` checks it every `THEME_POLL_MS` (at most
  `THEME_POLL_TRIES` times) and calls `Session::recolor` once it changed.
