# CI and packaging

FreeBSD package checksums, cargo auditable with cargo deb, cross-build flags,
why `cargo deny` can fail a tag on unchanged code, and the weekly advisories
check on GitHub Actions.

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

- The weekly advisories check (`.github/workflows/advisories.yml`) runs on
  GitHub Actions on the GitHub mirror, not on Woodpecker (which ignores
  `.github/`; builds and releases stay there). It runs on `ubuntu-latest`
  inside the `rust:1.98-trixie` container and installs the cargo-deny of
  `release.yaml`, so its verdict is the release gate's; keep the image and
  version in step (`tests/ci_scripts.rs` checks it). It uses no actions
  at all: the checkout is a plain `git fetch --depth 1` of `$GITHUB_SHA`
  from the public mirror (with `safe.directory`, as the workspace is
  mounted with another owner), and there is no cache, so cargo-deny is
  installed afresh each run (about three minutes) and no outside code runs.
  It writes its JSON report to stderr, not stdout.
- `scripts/advisory-issue.py` keeps one open issue labelled `cargo-deny`
  (opened, commented on when its hidden fingerprint changes, closed by a
  passing run) using only the built-in `GITHUB_TOKEN` and Debian trixie's
  `gh` 2.46. It refuses a report it cannot trust (no summary line, failing
  status without findings, summary count mismatch) and leaves the issue
  alone, so a run that could not fetch the advisory database never closes
  it. The issue is public: only the advisory ID, title (escaped), crate,
  version and fix go into it, never log lines or CI values.
- The workflow must never push code or open pull requests: the Gitea push
  mirror overwrites GitHub. For the same reason Dependabot security updates
  stay off.
- GitHub disables a scheduled workflow after 60 days without repository
  activity (with an email first); re-enable it in the mirror's Actions tab.
  It needs Actions and Issues enabled on the mirror; the `if:
  github.repository` guard keeps forks from running it.
- The mirror's Actions settings, as tight as the workflow allows: "Allow
  TheHolm actions and reusable workflows" (enough because the workflow uses
  no actions; adding one needs this setting and the test changed),
  "Require actions to be pinned to a full-length commit SHA" on, workflow
  permissions read-only by default (the workflow asks for `issues: write`
  itself), Actions may not create or approve pull requests, and Issues
  enabled under Features.
