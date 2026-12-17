# AGENTS.md

Rules for coding agents working on this repository. The project's facts
(overview, stack, layout, rendering model, versioning, commands) and
hard-won knowledge are in the `notes/` folder, one file per topic, listed
with a one-line description each in `notes/index.md`; known bugs and gaps
are in `BUGS.md`. Before starting work read `BUGS.md` and `notes/index.md`,
then the note files that concern your task, and keep them current: record
new persistent facts and lessons in the note file whose topic they belong
to, new or fixed bugs in `BUGS.md`, and planned features in the TODO list
in `README.md` (features are not bugs: keep them out of `BUGS.md`).
Session-specific or transient details belong in none of them.

### Maintaining `notes/`

The list of topics is not fixed; agents manage it as the knowledge changes:

- Add a file when a fact fits no existing topic, split one that has grown
  past a few hundred lines or mixes topics, merge or remove files that have
  become too small or obsolete, and rename a file whose topic has shifted.
- Keep one topic per file, with a `#` title and a sentence saying what it
  covers, and plain relative links or backticked file names for references
  between notes.
- Every change to the set of files, or to what a file covers, updates
  `notes/index.md` in the same change: one line per file (`- [name.md](name.md)
  - what it holds`), grouped under headings, no file unlisted and no entry
  for a missing file. Fix every reference to a file you moved or removed
  (other notes, `BUGS.md`, source comments).
- Never leave a fact in two places; keep the one in the best-fitting file
  and link to it from elsewhere.

## Repository visibility

**This repository is pushed to a public GitHub repo.** Before committing,
pushing, or writing anything into a tracked file (code, docs, scripts, test
fixtures, commit messages), make sure it contains no sensitive or identifying
information: no real hostnames/IPs, credentials/passwords/API keys/private
keys, personal file paths, or other details tied to a particular person's or
machine's identity. Genuinely throwaway material (e.g. ad hoc scripts written
for a single session) belongs outside the repo entirely (e.g. under `/tmp`),
never committed - see the "Never commit changes unless the user explicitly
asks to commit" rule below, which exists partly for this reason.

## Hard decisions (never change)

- **The viewer never fetches anything from the network, and the code must
  not contain the ability to.** No HTTP or socket code, no network-capable
  crate or crate feature, no GIO remote URIs (`gio::File::for_uri` on
  `http:`/`ftp:`/`smb:` ..., which GVfs would fetch). Remote images and
  remote references inside SVGs stay unsupported. The only thing done with
  a web URL is handing it to the user's browser (`gtk4::UriLauncher`) when
  they click a link; the viewer itself reads only local files.
  `tests/no_network.rs` enforces this; never weaken that test.

## Conventions

- `cargo fmt` style, no external formatters
- Every function and every test is documented with a `///` doc comment
  describing its purpose and any non-obvious behavior
- All new code must be covered by tests - integration tests in `tests/` for
  public behaviour and unit tests for private helpers; never add production
  code without accompanying tests
- Keep GUI code in `main.rs` and logic in `lib.rs`; anything testable belongs
  in the library
- The viewer never modifies the documents it opens
- Commits include a detailed description of what changed and why
- When merging a branch to master that will not be tagged as a release,
  summarise all changes in the code since the branch started (or the last
  merge to master) and use that summary as the merge description
- When merging a branch to master that will be tagged as a release, the
  merge commit description contains only user-affecting changes (new
  features, bug fixes, changed behavior), with no low-level implementation
  detail. Add a new entry to `RELEASE_NOTES.md` (which holds the full
  history of releases) with that same user-facing summary plus all the
  low-level detail that would otherwise have gone in the merge commit
  description
- Only changes that leave the built binaries untouched (documentation and
  tests) may be committed directly to `master`; anything that affects the
  code or the built program is done on a branch, never on `master`
- Change the version only as described in `notes/versioning.md`
  (`VERSION` first, then the copy in `Cargo.toml`)
- Add a `## vX.Y.Z` entry to `RELEASE_NOTES.md` for each release (the release
  pipeline fails a tag with no matching entry rather than publish an empty one).
  An entry is a `## vX.Y.Z — <summary>` heading, a `### User-facing changes`
  subsection, then a `### Details` subsection; only the part above
  `### Details` is published as the release body
- Tag each release with an annotated tag (`git tag -a vX.Y.Z`) whose message
  is a single line, `vX.Y.Z — <summary>`, the summary being just a few words
  (the same text as the `RELEASE_NOTES.md` heading)
- When starting work on each new branch, ask the user whether to bump the
  version number (and if so, to what value) before writing any code
- Version numbers follow `X.Y.Z`: `X` (major) is bumped only when the user
  explicitly asks for it; `Y` (minor) is bumped when a change adds a new
  feature; `Z` (patch) is bumped for bugfixes and other changes that don't
  add, remove, or change functionality
- Never commit changes unless the user explicitly asks to commit
- Pushing to the upstream remote (`origin`), including tags, is done by the
  user; prepare commits, merges and tags locally but never push
- Before finishing a change, run `cargo fmt --check` and `cargo test`, with
  a display (see `notes/testing-and-tooling.md` for a headless one)
  so the GUI tests run instead of being skipped
