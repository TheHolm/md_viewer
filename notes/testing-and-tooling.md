# Testing and tooling

Driving the GUI headless (Xvfb, xdotool, screenshots), the GUI tests' settings handling, fuzzing, and looking at rendered graphics.

- Driving a headless GUI for manual checks: `xdotool` works against the
  Xvfb display (`xdotool mousemove 400 500 click 5` scrolls,
  `keydown ctrl click 4 keyup ctrl` zooms in, `key ctrl+0`); combine with
  `import` screenshots. The automated tests cannot press keys, so zoom and
  the copy button are checked this way.

- Headless GUI runs: start `Xvfb :77 &` and run with `DISPLAY=:77
  GDK_BACKEND=x11 GSK_RENDERER=cairo`. GTK then warns that it cannot
  acquire a session bus (no `dbus-launch`); that warning is harmless, and
  the CLI tests only reject `CRITICAL` and panics.

- Screenshot of a headless run: start the viewer in the background, wait a
  few seconds, `DISPLAY=:77 import -window root /tmp/shot.png`
  (ImageMagick).

- Stopping a viewer started in the background: use `pkill -x md_viewer`.
  `pkill -f md_viewer` also matches the shell running the command (its
  command line contains the pattern) and kills or hangs it.

- Settings and the GUI tests: the in-process GUI tests never run
  `connect_startup`, so `Prefs` stays in memory (`path` is `None`) and
  nothing is ever written to the user's settings; `prefs_checks` points it
  at a temporary folder to check saving, then back. GLib caches
  `user_config_dir()` once per process, so a test cannot redirect it by
  setting `XDG_CONFIG_HOME` after GLib has read it; `tests/cli.rs` sets it
  for each child process instead.

## Fuzzing

`fuzz/` is a cargo-fuzz crate (its own workspace, not built by `cargo
test`) with targets `render`, `links`, `decode_image`, `rasterize`, `math`
and `mermaid`. It needs a nightly toolchain:

```sh
cargo +nightly fuzz run render fuzz/corpus/render -- -max_total_time=600
```

(seed `fuzz/corpus/<target>/` with a few real inputs, e.g. the repository's
`.md` files for `render`). The corpus and crash artifacts are not committed.

## Checking graphics visually

To look at every formula and diagram of a document exactly as the app
renders them, without the GUI: create a scratch crate outside the repository
(e.g. under `/tmp`) that depends on `md_viewer` by path, build it with
`CARGO_TARGET_DIR` pointing at the repository's `target/` to reuse the
build, and in it call `open_document` + `graphics::render_document` (e.g.
with `scale: 2.0`), walk the blocks and write each `Image` as a PPM
(premultiplied RGBA composited on white: `channel + 255 - alpha`). Convert
and stack them with ImageMagick (`magick a.ppm b.ppm -append out.png`) and
view the PNGs. Never commit the scratch crate.
