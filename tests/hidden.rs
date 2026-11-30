//! Integration tests for `md_viewer::hidden`: finding invisible and
//! reordering characters, writing them out for display, and listing them
//! for a code card's warning.

use md_viewer::hidden::{
    code_display, display_safe, hidden_in_code, hidden_kind, hidden_name, hidden_summary,
    hidden_warning, HiddenKind,
};
use md_viewer::{render, Block, Inline, Style};

/// Control characters (C0, DEL, C1), bidirectional controls and invisible
/// characters are told apart; ordinary letters, spaces, emoji and
/// right-to-left letters are not hidden.
#[test]
fn kinds_of_hidden_characters() {
    for c in [
        '\u{0}', '\t', '\n', '\r', '\u{1b}', '\u{7f}', '\u{85}', '\u{9b}',
    ] {
        assert_eq!(hidden_kind(c), Some(HiddenKind::Control), "{c:?}");
    }
    for c in [
        '\u{61c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}',
    ] {
        assert_eq!(hidden_kind(c), Some(HiddenKind::Bidi), "{c:?}");
    }
    for c in [
        '\u{ad}',
        '\u{34f}',
        '\u{115f}',
        '\u{1160}',
        '\u{17b4}',
        '\u{180e}',
        '\u{200b}',
        '\u{200d}',
        '\u{2028}',
        '\u{2029}',
        '\u{2060}',
        '\u{2064}',
        '\u{3164}',
        '\u{feff}',
        '\u{ffa0}',
        '\u{fff9}',
        '\u{e0001}',
        '\u{e007f}',
    ] {
        assert_eq!(hidden_kind(c), Some(HiddenKind::Invisible), "{c:?}");
    }
    for c in ['a', ' ', 'é', 'ש', '😀', '\u{a0}', '\u{fe0f}'] {
        assert_eq!(hidden_kind(c), None, "{c:?}");
    }
}

/// Every hidden character, newlines and tabs included, is written out as
/// its code point; everything else is kept.
#[test]
fn display_safe_writes_out_hidden_characters() {
    assert_eq!(display_safe("plain name.md"), "plain name.md");
    assert_eq!(
        display_safe("invoice\u{202e}fdp.exe"),
        "invoice<U+202E>fdp.exe"
    );
    assert_eq!(display_safe("a\nb\tc"), "a<U+000A>b<U+0009>c");
    assert_eq!(display_safe("x\u{e0041}"), "x<U+E0041>");
    assert_eq!(display_safe("über 😀"), "über 😀");
}

/// Code may hold tabs, newlines and Windows line endings; any other hidden
/// character is listed once, in the order it first appears.
#[test]
fn hidden_characters_in_code() {
    assert!(hidden_in_code("fn main() {\n\tprintln!(\"hi\");\r\n}\n").is_empty());
    assert_eq!(
        hidden_in_code("if a \u{202e}\u{2066}// ok\u{2069}\u{202e} {\x1b[2J\r"),
        vec!['\u{202e}', '\u{2066}', '\u{2069}', '\u{1b}', '\r']
    );
    assert_eq!(hidden_in_code("rm\u{200b} -rf\u{200b}"), vec!['\u{200b}']);
}

/// Each listed character is named with its code point, and the warning
/// says why it matters.
#[test]
fn summary_and_warning_name_the_characters() {
    assert_eq!(
        hidden_summary(&['\u{202e}', '\u{1b}', '\u{3}']),
        "U+202E right-to-left override\nU+001B escape\nU+0003 control character"
    );
    assert_eq!(hidden_name('\u{200b}'), "zero width space");
    let warning = hidden_warning(&['\u{200b}']);
    assert!(warning.contains("what you see may not be what you copy"));
    assert!(warning.ends_with("U+200B zero width space"));
}

/// A rendered code block keeps its hidden characters, so the warning finds
/// them and the copy button copies them exactly.
#[test]
fn rendered_code_keeps_hidden_characters() {
    let blocks = render("```sh\necho safe\u{202e}\u{1b}[8m; rm -rf ~\n```\n");
    let Some(Block::Code(code)) = blocks.first() else {
        panic!("a code block: {blocks:?}");
    };
    assert_eq!(
        code.clipboard_text(),
        "echo safe\u{202e}\u{1b}[8m; rm -rf ~"
    );
    assert_eq!(hidden_in_code(&code.text), vec!['\u{202e}', '\u{1b}']);
}

/// Code is shown with its hidden characters written out, keeping tabs,
/// newlines and Windows line endings.
#[test]
fn code_display_writes_out_hidden_characters() {
    assert_eq!(code_display("a\tb\r\nc\n"), "a\tb\r\nc\n");
    assert_eq!(
        code_display("x\u{202e}y\u{1b}[2J\r"),
        "x<U+202E>y<U+001B>[2J<U+000D>"
    );
    assert_eq!(code_display("über 😀"), "über 😀");
}

/// Inline code is rendered with its hidden characters written out, so a
/// bidirectional control in it cannot reorder the rest of the line.
#[test]
fn inline_code_writes_out_hidden_characters() {
    let blocks = render("Run `ls\u{202e}` now.");
    let Some(Block::Text(inlines)) = blocks.first() else {
        panic!("a text block: {blocks:?}");
    };
    let code: Vec<&str> = inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::Text(span) if span.styles.contains(&Style::Code) => Some(span.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(code, vec!["ls<U+202E>"]);
}
