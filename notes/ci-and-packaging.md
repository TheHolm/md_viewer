# CI and packaging

FreeBSD package checksums, cargo auditable with cargo deb, and cross-build flags.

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
