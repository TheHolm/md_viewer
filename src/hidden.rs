//! Characters that are invisible, or that change how the text around them
//! is shown, pure and tested.
//!
//! A crafted document can use them to make text look different from what it
//! is: bidirectional controls reorder what is drawn (the "Trojan Source"
//! trick), zero-width characters hide inside words, and control characters
//! such as ESC reach a terminal when copied code is pasted. The viewer shows
//! them written out as `<U+XXXX>` in code ([`code_display`]) with a warning
//! listing them ([`hidden_in_code`], [`hidden_warning`]), and writes them
//! out wherever it shows a name or destination taken from a document or the
//! file system ([`display_safe`]).

/// What kind of hidden character a character is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenKind {
    /// A C0 or C1 control character, or DEL (ESC, backspace, carriage
    /// return, ...).
    Control,
    /// A bidirectional control, which reorders the text around it.
    Bidi,
    /// A character drawn as nothing at all (zero-width space and joiners,
    /// soft hyphen, fillers, tag characters, ...).
    Invisible,
}

/// The kind of hidden character `c` is, `None` for a character drawn
/// normally. Tab and newline count as control characters here; code keeps
/// them (see [`hidden_in_code`]).
pub fn hidden_kind(c: char) -> Option<HiddenKind> {
    let code = u32::from(c);
    if c.is_control() {
        return Some(HiddenKind::Control);
    }
    match code {
        0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069 => Some(HiddenKind::Bidi),
        0x00AD
        | 0x034F
        | 0x115F
        | 0x1160
        | 0x17B4
        | 0x17B5
        | 0x180E
        | 0x200B..=0x200D
        | 0x2028
        | 0x2029
        | 0x2060..=0x2064
        | 0x3164
        | 0xFEFF
        | 0xFFA0
        | 0xFFF9..=0xFFFB
        | 0xE0000..=0xE007F => Some(HiddenKind::Invisible),
        _ => None,
    }
}

/// A short name for the hidden character `c`, for listing what a code
/// block contains.
pub fn hidden_name(c: char) -> &'static str {
    match u32::from(c) {
        0x00 => "null",
        0x07 => "bell",
        0x08 => "backspace",
        0x0D => "carriage return",
        0x1B => "escape",
        0x7F => "delete",
        0x061C => "Arabic letter mark",
        0x200E => "left-to-right mark",
        0x200F => "right-to-left mark",
        0x202A => "left-to-right embedding",
        0x202B => "right-to-left embedding",
        0x202C => "pop directional formatting",
        0x202D => "left-to-right override",
        0x202E => "right-to-left override",
        0x2066 => "left-to-right isolate",
        0x2067 => "right-to-left isolate",
        0x2068 => "first strong isolate",
        0x2069 => "pop directional isolate",
        0x00AD => "soft hyphen",
        0x200B => "zero width space",
        0x200C => "zero width non-joiner",
        0x200D => "zero width joiner",
        0x2060 => "word joiner",
        0xFEFF => "zero width no-break space",
        0x2028 => "line separator",
        0x2029 => "paragraph separator",
        // Every bidirectional control has a name above.
        _ => match hidden_kind(c) {
            Some(HiddenKind::Control) => "control character",
            Some(_) => "invisible character",
            None => "character",
        },
    }
}

/// `text` with every hidden character (newlines and tabs included) written
/// out as `<U+XXXX>`, for showing a file name, path or link destination
/// that came from a document or the file system: a crafted name cannot
/// reorder, hide or add lines to what a tooltip, dialog or window title
/// says.
pub fn display_safe(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if hidden_kind(c).is_some() {
            write_out(&mut shown, c);
        } else {
            shown.push(c);
        }
    }
    shown
}

/// Code `text` as it is shown: every hidden character [`hidden_in_code`]
/// would list is written out as `<U+XXXX>` (tabs, newlines and Windows line
/// endings are kept), so a bidirectional control cannot reorder what is
/// drawn - in the code or in the text after it - and nothing is invisible.
/// What the copy button copies is the code as written, not this.
pub fn code_display(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut shown = String::with_capacity(text.len());
    while let Some(c) = chars.next() {
        if is_hidden_in_code(c, chars.peek().copied()) {
            write_out(&mut shown, c);
        } else {
            shown.push(c);
        }
    }
    shown
}

/// Appends `c` to `shown` written out as `<U+XXXX>`.
fn write_out(shown: &mut String, c: char) {
    shown.push_str(&format!("<U+{:04X}>", u32::from(c)));
}

/// True if `c` (followed by `next`) is a hidden character in code: any
/// hidden character except a tab, a newline, or a carriage return right
/// before a newline.
fn is_hidden_in_code(c: char, next: Option<char>) -> bool {
    let ordinary = c == '\t' || c == '\n' || (c == '\r' && next == Some('\n'));
    !ordinary && hidden_kind(c).is_some()
}

/// The distinct hidden characters in the code `text`, in the order they
/// first appear. Tabs and newlines are ordinary in code, and so is a
/// carriage return right before a newline (a Windows line ending); every
/// other hidden character is listed.
pub fn hidden_in_code(text: &str) -> Vec<char> {
    let mut found = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if is_hidden_in_code(c, chars.peek().copied()) && !found.contains(&c) {
            found.push(c);
        }
    }
    found
}

/// One line per character in `chars` (as [`hidden_in_code`] lists them):
/// its code point and name, e.g. `U+202E right-to-left override`.
pub fn hidden_summary(chars: &[char]) -> String {
    chars
        .iter()
        .map(|c| format!("U+{:04X} {}", u32::from(*c), hidden_name(*c)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tooltip of a code card's warning badge: why it is there and what
/// the code contains.
pub fn hidden_warning(chars: &[char]) -> String {
    format!(
        "This code contains characters that are invisible or change how it \
         is shown, so what you see may not be what you copy:\n{}",
        hidden_summary(chars)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character with a name of its own is hidden, and the unnamed
    /// ones get their kind's name.
    #[test]
    fn named_characters_are_hidden() {
        for code in [
            0x00, 0x07, 0x08, 0x0D, 0x1B, 0x7F, 0x061C, 0x200E, 0x200F, 0x202A, 0x202B, 0x202C,
            0x202D, 0x202E, 0x2066, 0x2067, 0x2068, 0x2069, 0x00AD, 0x200B, 0x200C, 0x200D, 0x2060,
            0xFEFF, 0x2028, 0x2029,
        ] {
            let c = char::from_u32(code).unwrap();
            assert!(hidden_kind(c).is_some(), "{code:#x}");
            assert!(!hidden_name(c).ends_with("character"), "{code:#x}");
        }
        assert_eq!(hidden_name('\u{1}'), "control character");
        assert_eq!(hidden_name('\u{9b}'), "control character");
        assert_eq!(hidden_name('\u{e0041}'), "invisible character");
        assert_eq!(hidden_name('a'), "character");
    }
}
