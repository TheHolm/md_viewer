# Project overview and target platforms

What `md_viewer` is, and which platforms it is built for.

`md_viewer` is a small GTK4/libadwaita desktop application for viewing
Markdown documents. It is a viewer only: it opens the file given on the
command line (or picked with the file chooser), renders it read-only in a
scrollable window, and never writes to it. The only file it ever writes is
its own settings file (`$XDG_CONFIG_HOME/md_viewer/settings.ini`, created
with the defaults on first run and saved when a setting changes, see
`src/settings.rs`). The window title is "MD Viewer" (prefixed with the open file's name)
and the application ID is `io.github.TheHolm.md_viewer`. The package,
library and binary are all named `md_viewer`. The version is
declared in the `VERSION` file at the repository root, the single source of
the version (see `versioning.md`).

The viewer never fetches anything from the network, and the code must not
be able to: see "Hard decisions" in `AGENTS.md`, enforced by
`tests/no_network.rs`. Web links are only handed to the browser.

## Target platforms

Linux desktops with GTK4 and libadwaita, and FreeBSD. Tagged releases build
and publish three packages, all amd64, and **all three are required** - a
failure in any of them fails the release:

- Debian trixie `.deb`
- Ubuntu 26.04 `.deb`
- FreeBSD 15 `.pkg` (cross-compiled on Linux against a FreeBSD sysroot)

The FreeBSD package is cross-built and checked for content in CI but never
run there; runtime verification on a real FreeBSD system is a manual step.
