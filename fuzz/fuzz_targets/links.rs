//! Fuzzes link handling: any destination and link text resolve, get an
//! action and a tooltip without panicking, and what is shown never contains
//! a hidden character (newline, bidirectional control, ...).
#![no_main]

use libfuzzer_sys::fuzz_target;
use md_viewer::hidden::{display_safe, hidden_kind};
use md_viewer::links::{self, FileFacts};
use std::path::Path;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let (dest, shown) = text.split_once('\0').unwrap_or((text, ""));
    let document = Path::new("/fuzz/doc.md");
    let facts = |_: &Path| -> Option<FileFacts> { None };
    let resolved = links::resolve_link(document, dest);
    let action = links::link_action_shown(resolved, shown, facts);
    let tooltip = links::link_tooltip(dest, &action);
    // Tooltips separate their parts with newlines of their own; nothing
    // else hidden may get through.
    assert!(
        tooltip
            .chars()
            .all(|c| c == '\n' || hidden_kind(c).is_none()),
        "{tooltip:?}"
    );
    let _ = links::mail_risk(dest);
    let _ = links::web_risk(dest);
    let _ = links::shown_host(shown);
    let _ = links::resolve_image(document, dest);
    let _ = links::heading_slug(dest);
    let _ = links::github_slug(dest);
    assert!(display_safe(dest).chars().all(|c| hidden_kind(c).is_none()));
    let _ = md_viewer::hidden::code_display(dest);
    let _ = md_viewer::hidden::hidden_in_code(dest);
});
