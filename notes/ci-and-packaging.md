# CI and packaging

FreeBSD package checksums, cargo auditable with cargo deb, cross-build flags,
and why `cargo deny` can fail a tag on unchanged code.

- FreeBSD package checksums (`scripts/fetch-freebsd-gtk.py`,
  `verify_sum`): the catalogue's `sum` is `<type>$<value>`; today's
  repositories use type 2, BLAKE2b-512 of the `.pkg` file in pkg's own
  base32 (alphabet `ybndrfg8ejkmcpqxot1uwisza345h769`, low bits first),
  which was checked against a real package. `tests/ci_scripts.rs` runs the
  script's functions through `python3`.

- `cargo auditable build` followed by `cargo deb --no-build` keeps the
  `.dep-v0` section in the packaged binary (cargo deb's strip leaves it).

- Cross-build flags go in `CARGO_TARGET_<TRIPLE>_RUSTFLAGS`, never a plain
  `RUSTFLAGS`: without `--target` (e.g. `cargo install` of a CI tool) cargo
  applies `RUSTFLAGS` to host build scripts too, and the host gcc rejects
  clang's `--target=` (the first v0.9.0 FreeBSD run failed this way).
  `tests/ci_scripts.rs` (`cross_link_flags_stay_off_host_builds`) checks it.

- `cargo deny check` reads the live RustSec database and crates.io yank
  state, so a tag can fail on advisories or yanks published after the
  branch was merged, even though nothing in the code changed (v0.11.0
  failed this way and shipped as v0.11.1). Run `cargo deny check` (same
  version as `.woodpecker/release.yaml`) on `master` right before tagging,
  and fix with a targeted `cargo update -p <crate>` rather than a blanket
  `cargo update`. A tag that already failed is not moved: the fix is a new
  patch release.
