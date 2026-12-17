# Links and anchors

Link safety rules, anchors and heading slugs, scrolling to headings not yet on the page, click handling and file checks for links.

- Link safety (`links::link_action`, `local_file_risk`, `mail_risk`,
  `web_risk`, `link_tooltip`): `http`/`https` go to the browser (a remote
  `.md` too: the viewer never fetches), `mailto:` to the mail client, local
  Markdown opens in the viewer, other schemes and `file://host/...` are
  refused with the reason in the tooltip. A web link with a user name
  before the host, or to `localhost`, a single-label name, a `.local`/
  `.lan`/`.internal`/`.home.arpa` name or a loopback, private, link-local,
  CGNAT (`100.64/10`), unique-local or IPv4-mapped address, and a `mailto:`
  link with any parameter other than `to`, `cc`, `bcc`, `subject` and
  `body` (keys percent-decoded and case-folded, so `%61ttach` is caught) or
  a `?` hidden in its address, are `LinkAction::AskUri`. A local
  non-Markdown file opens directly only if it is a regular, non-executable
  file whose type by name and by content (GIO's `content_type_guess`, the
  first 4 KiB read through `read_head`, which does not block on a FIFO) is
  on the explicit `SAFE_TYPES` list (common image, audio and video formats,
  PDF, plain text: whole MIME families are not trusted, they include
  PostScript and playlists), and GIO does not call it executable
  (`text/plain` itself is exempt: GIO counts every text type as a possible
  script); otherwise it is `AskFile`. Both ask with
  `DocWindow::confirm_open`, an `adw::AlertDialog` with the reason, what is
  opened (`shown_path`/`shown_uri`, hidden characters written out), Cancel
  as the default and "Open Anyway" as destructive. Every link's
  tooltip says what a click does. Gotcha: an `AlertDialog` heading that
  wraps makes libadwaita print "Trying to measure GtkLabel ... needs at
  least" warnings, so the heading is kept short ("Open Dangerous
  Content?"); the body carries the reason.

- Headings not on the page yet: `links::heading_blocks` maps every
  heading's anchor (same suffixes as `Anchors`) to its block when the
  document opens, so `Session::scroll_to_anchor` renders up to the block
  (`render_to`) and scrolls once the heading is appended; an anchor naming
  no heading leaves nothing pending, and `#` scrolls to the top.

- `Anchors` keeps two maps, our slugs and GitHub's, each with its own `-N`
  duplicate counter; `lookup` tries ours first, so adding the GitHub
  spelling never changes where an existing link goes.

- Link click handlers (text view, table-cell labels, linked pictures) act
  on a single click only (`layout::opens_link(n_press)`): the second
  release of a double click would open the link again.

- A linked local file is looked at (`file_facts`: `stat`, GIO type
  sniffing of its first 4 KiB) off the GUI thread, on a thread of its own
  (`file_facts_in_background`; the result comes back through
  `MainContext::invoke` with the callback in a `glib::thread_guard::
  ThreadGuard`), because a file on a stalled mount can block any time.
  Do not use `gio::spawn_blocking` for that: its thread pool is shared
  with (and rate-limits) GIO's own I/O and the document loading, so a few
  hung reads would stall them. Tooltips cache the result per path
  (`Session::file_checks`, "Checking the file…" meanwhile, then
  `trigger_tooltip_query`); a click always checks again before acting.

- Heading anchors are numbered in linear time (`links::Slugs` remembers
  the next `-N` per base slug); trying `-1`, `-2`, ... from the start was
  quadratic.

- Link text naming a site (`links::shown_host`: a web address, `www.`, or
  a domain ending in one of `SITE_SUFFIXES`; deliberately short, so
  `setup.py` and `README.md` are not domains) is checked against where a
  web link goes (`shown_text_risk`, `link_action_shown`): the GUI passes
  the link's text (`Session::link_at`, `label_link_at`, a picture's alt
  text) to `click_link_shown` and `link_tooltip_shown`. Hosts compare in
  their `xn--` form, so a look-alike name never matches.
