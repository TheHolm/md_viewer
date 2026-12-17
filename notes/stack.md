# Stack

The language, toolchain and crates the viewer is built on, and why.

- Rust 2021 edition, toolchain 1.98 (the version CI builds with)
- `gtk4` 0.11 (feature `v4_18`) - GUI toolkit
- `adw` / libadwaita 0.9 (feature `v1_7`) - GNOME application shell
- `glib-unix` - GLib's Unix API (SIGINT/SIGTERM handling)

The GTK/libadwaita feature levels are pinned to the oldest target, Debian
trixie (GTK 4.18, libadwaita 1.7); Ubuntu 26.04 and FreeBSD 15 ship newer.
Raise them only when every target platform ships the newer version.
- `pulldown-cmark` - CommonMark parser (with the tables, strikethrough,
  task list and math extensions enabled)
- `mathra` - LaTeX math (including mhchem `\ce{}`/`\pu{}`) to SVG, pure Rust,
  with its own bundled math font
- `merman` (features `svg`, `all-diagrams`) - Mermaid diagrams to SVG, pure
  Rust; used through its resvg-safe pipeline (labels as SVG text)
- `resvg` (features `text`, `system-fonts`, `raster-images`; not
  `memmap-fonts`, see "Fonts" in `graphics.md`) - rasterizes
  every SVG; SVG text uses the system fonts, and raster images embedded in
  an SVG are decoded too
- `rustix` (`fs` only) - `fstatfs` without unsafe code, to refuse files on
  kernel file systems
- `image` (default features off; `png`, `jpeg`, `gif`, `webp`) - decodes
  local image files for `![alt](path)`, pure Rust. Animated GIFs show only
  their first frame; `.svg` image files are rasterized with the resvg path
  instead
- `regex` - the find bar's regular-expression mode, pure Rust
- `url` - resolving and percent-decoding link destinations, pure Rust
- `clap` - command line argument parsing (the `FILE` argument)
- `tempfile` (dev-dependency) - temporary files for integration tests

Everything that renders formulas and diagrams is pure Rust: no JavaScript,
web view or extra system library. Keep it that way unless the user decides
otherwise - it is what keeps the FreeBSD cross-build simple.
