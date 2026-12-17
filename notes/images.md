# Images

Local image handling: formats, premultiplication, the image cache key, inline versus standalone images, images in links and table cells, merged paragraphs.

- `image::guess_format` recognises every format the `image` crate knows by
  its magic bytes, even ones whose feature is off (BMP gives `Some(Bmp)`),
  but `ImageReader::into_dimensions` needs the format's decoder, and only
  `png`, `jpeg`, `gif` and `webp` are enabled. So in
  `graphics::embedded_image` any other raster format is refused by the
  `embedded_raster_fits` size check before the `match`, and the
  `Some(_) => None` arm is unreachable (left uncovered on purpose). It is
  kept because enabling another decoder feature would make it reachable,
  and it then refuses formats usvg has no image kind for. It could be
  covered from a test only with `image::hooks` (a format-detection hook
  plus a mock decoder), which are process-wide and cannot be unregistered;
  that was judged not worth the global test state.

- The image cache key includes the file's `graphics::file_stamp` (size,
  mtime, inode; `None` when missing), taken at each lookup, so a changed or
  newly created image file is decoded again on reopen or the next zoom, and
  the entry for its old version is removed. A file an SVG file refers to is
  not stamped.

- Shrunk inline images are cached by image key and zoom
  (`Cache::inline_images`), so repeated inline uses share one buffer and
  the budget counts it once.

- Consecutive paragraphs are not separate `Block::Text`s: a blank line only
  separates blocks when a table, diagram or code card sits between them, so
  two paragraphs (and any images in them) are inlines of the same block.
  Whether an image is "alone on its line" must therefore be decided from the
  inlines around it (`image_is_standalone`), not from the block: looking back,
  stop at the first newline (that is the start of the line); looking forward,
  stop at the first newline. Stopping only when the whole inline list is
  exhausted makes every image in a merged block look inline. The text before
  the image on its line may be a list marker (`• `, `12. `, `[x] `/`[ ] `,
  with nesting indentation), which `line_prefix_is_marker` accepts so an image
  alone in a list item is standalone; a block quote adds no marker text, so
  it already works.

- `image` crate pixels are straight (non-premultiplied) RGBA, but
  `gdk::MemoryFormat::R8g8b8a8Premultiplied` is what `ScaledTexture` stores;
  `graphics::premultiply` multiplies each channel by alpha first. Skipping it
  makes transparent areas show as dark fringes.

- An image `Graphic`'s `inline` flag changes its sizing (inline is capped to
  a few lines, standalone keeps its natural size and is fit to the window by
  `Resizable`), so it is part of the job, not just the GUI: a zoom re-render
  reproduces the same size class.

- A standalone image is wrapped in a `md-image` box so a search match can
  outline it with a CSS `box-shadow`; `Resizable` still sizes the inner
  `GtkPicture` (the box sizes to it). Do not put a white card background on
  it: photos are not diagrams.

- An inline image is one `U+FFFC` buffer character, so a link over it is a
  `CharacterRange` of `offset..offset+1` in `LinkRanges`; the text view's
  `dest_at` then resolves a click on the picture. The picture itself is a
  paintable, not a widget, so an alt-text search match can only be counted
  and marked on the scrollbar, not visibly highlighted.

- A table cell that contains a *local* image must use the rich (non-wrapping)
  cell path even when the image failed to load: that image is a worker job, so
  it needs its `Slot`, and skipping the path would shift every later slot off
  its job id. A network or unsupported image has no job and can stay on the
  plain wrapping-label path.
