# Commands

Build, run, test, coverage, packaging and release commands, and the build dependencies.

- Build/check: `cargo build`
- Run: `cargo run -- [FILE]` (requires a GTK4/libadwaita desktop session)
- Test: `cargo test`
- Format check: `cargo fmt --check`
- Version check: `bash scripts/check-version.sh [vX.Y.Z]` (run before
  tagging; pass the tag you are about to create)
- Coverage: `cargo llvm-cov --tests` (requires the `llvm-tools` component and
  the `cargo-llvm-cov` subcommand). Run it with a display so the GUI is
  covered too; headless, e.g. `Xvfb :77 & DISPLAY=:77 GDK_BACKEND=x11
  GSK_RENDERER=cairo cargo llvm-cov --tests`. With a display line coverage
  is about 94%: the library (`lib.rs`, `graphics.rs`, `links.rs`,
  `progressive.rs`, `search.rs`, `zoom.rs`, `layout.rs`, `hidden.rs`) is about 98-100%,
  and `main.rs` is about 90%. The library's few uncovered lines are
  defensive branches that cannot be reached (no fonts installed, a `file:`
  URL with a host, parser events for extensions that are not enabled, a
  raster format other than PNG/JPEG/GIF/WebP referenced from an SVG - the
  `Some(_) => None` arm of `graphics::embedded_image`, see
  `images.md` - and `Option` arms that cannot be
  `None`). Almost all of `main.rs`'s remainder
  is interactive GUI wiring that needs input events or a live window - the
  file chooser and error dialogs, primary-button clicks, hover tooltips,
  monitor changes, the right-click controller's event closure and
  `event_widget_point`, and handing links to other applications - so it is
  checked by hand (or with `xdotool` on Xvfb, see `testing-and-tooling.md`); the rest are
  defensive arms, such as a `ScaledTexture` with neither texture, message
  nor spinner, which no constructor or setter leaves it in. Controller
  signals the tests can emit (motion, a non-primary release, key presses)
  are emitted in `main.rs`'s `gtk_helpers` checks. The display-independent helpers
  (`label_attributes` and friends) and the GTK-helper checks (`tag_for`/
  `create_tags`, `code_card`, `ScaledTexture::scale_size`,
  `label_link_at`) are unit-tested in `main.rs`'s test module
- Debian package: `cargo deb` (requires the `cargo-deb` subcommand)
- FreeBSD package: cross-build with `cargo build --release --target
  x86_64-unknown-freebsd` against a FreeBSD sysroot, then
  `python3 scripts/build-freebsd-pkg.py`
- Release: pushing a `v*` tag runs `.woodpecker/release.yaml`, which builds and
  publishes the packages (the tag needs a matching `## vX.Y.Z` entry in
  `RELEASE_NOTES.md`)

Build dependencies on Debian/Ubuntu:

```
apt-get install pkg-config libgtk-4-dev libadwaita-1-dev
```

One-time coverage tooling setup:

```
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
```
