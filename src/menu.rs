//! The right-click menu's content, independent of GTK.
//!
//! What is under the pointer when the button goes down is described by a
//! [`Context`]; [`items`] says which [`Item`]s the menu has and [`enabled`]
//! which of them can be used right now. The GUI in `main.rs` only turns the answer into a popover
//! and runs the actions.

/// The kind of thing the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The document's text (paragraphs, headings, lists, inline images).
    Text,
    /// A table cell.
    Cell,
    /// A code block's card.
    Code,
    /// A standalone picture or a diagram, which has no text to select.
    Picture,
}

/// What is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context {
    /// The kind of thing under the pointer.
    pub surface: Surface,
    /// Whether the pointer is over a link (or a picture that is a link's
    /// content).
    pub link: bool,
    /// A picture under the pointer inside text: `Some(true)` when it has its
    /// pixels, `Some(false)` while it shows a spinner or a message, `None`
    /// when there is no picture. For [`Surface::Picture`] it says whether the
    /// picture has its pixels.
    pub image: Option<bool>,
    /// Whether anything is selected in the thing the menu works on.
    pub selection: bool,
}

/// One entry of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// Copy the selected text.
    Copy,
    /// Select all the text of the cell, code block or document text.
    SelectAll,
    /// Copy a code block's whole code, exactly as written.
    CopyCode,
    /// Copy the picture under the pointer.
    CopyImage,
    /// Open the link under the pointer, as a click would.
    OpenLink,
    /// Copy the link's destination as written in the document.
    CopyLink,
}

impl Item {
    /// The text shown in the menu.
    pub fn label(self) -> &'static str {
        match self {
            Item::Copy => "Copy",
            Item::SelectAll => "Select All",
            Item::CopyCode => "Copy Code",
            Item::CopyImage => "Copy Image",
            Item::OpenLink => "Open Link",
            Item::CopyLink => "Copy Link",
        }
    }

    /// The item's action name inside the menu's own action group.
    pub fn action(self) -> &'static str {
        match self {
            Item::Copy => "copy",
            Item::SelectAll => "select-all",
            Item::CopyCode => "copy-code",
            Item::CopyImage => "copy-image",
            Item::OpenLink => "open-link",
            Item::CopyLink => "copy-link",
        }
    }
}

/// The items of the menu for `context`, in order: Copy and Select All for
/// anything with text, then Copy Code or Copy Image, then Open Link and Copy
/// Link over a link. A menu always has at least one item.
pub fn items(context: &Context) -> Vec<Item> {
    let mut items = Vec::new();
    match context.surface {
        Surface::Text | Surface::Cell | Surface::Code => {
            items.extend([Item::Copy, Item::SelectAll]);
        }
        Surface::Picture => {}
    }
    match context.surface {
        Surface::Code => items.push(Item::CopyCode),
        Surface::Picture => items.push(Item::CopyImage),
        Surface::Text if context.image.is_some() => items.push(Item::CopyImage),
        Surface::Text | Surface::Cell => {}
    }
    if context.link {
        items.extend([Item::OpenLink, Item::CopyLink]);
    }
    items
}

/// Whether `item` can be used for `context`: Copy needs a selection and Copy
/// Image needs the picture's pixels (not a spinner or a message); everything
/// else always works.
pub fn enabled(item: Item, context: &Context) -> bool {
    match item {
        Item::Copy => context.selection,
        Item::CopyImage => context.image == Some(true),
        Item::SelectAll | Item::CopyCode | Item::OpenLink | Item::CopyLink => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A context over `surface` with nothing else going on.
    fn plain(surface: Surface) -> Context {
        Context {
            surface,
            link: false,
            image: None,
            selection: false,
        }
    }

    /// Text and cells offer Copy and Select All, and nothing else without a
    /// link or picture.
    #[test]
    fn text_and_cell_basics() {
        for surface in [Surface::Text, Surface::Cell] {
            assert_eq!(items(&plain(surface)), vec![Item::Copy, Item::SelectAll]);
        }
    }

    /// A code block adds Copy Code.
    #[test]
    fn code_has_copy_code() {
        assert_eq!(
            items(&plain(Surface::Code)),
            vec![Item::Copy, Item::SelectAll, Item::CopyCode]
        );
    }

    /// A picture has only Copy Image: there is no text to select.
    #[test]
    fn picture_has_only_copy_image() {
        assert_eq!(items(&plain(Surface::Picture)), vec![Item::CopyImage]);
    }

    /// A link adds Open Link and Copy Link at the end, on every surface that
    /// can have one.
    #[test]
    fn link_items_come_last() {
        for surface in [Surface::Text, Surface::Cell, Surface::Picture] {
            let context = Context {
                link: true,
                ..plain(surface)
            };
            let items = items(&context);
            assert_eq!(&items[items.len() - 2..], [Item::OpenLink, Item::CopyLink]);
        }
    }

    /// Copy Image appears in text only over a picture, and Copy Link only
    /// over a link.
    #[test]
    fn optional_items() {
        let text = plain(Surface::Text);
        assert!(!items(&text).contains(&Item::CopyImage));
        assert!(!items(&text).contains(&Item::CopyLink));
        let over_image = Context {
            image: Some(false),
            ..text
        };
        assert!(items(&over_image).contains(&Item::CopyImage));
        let cell = Context {
            image: Some(true),
            ..plain(Surface::Cell)
        };
        assert!(!items(&cell).contains(&Item::CopyImage));
    }

    /// No menu is empty and no item appears twice.
    #[test]
    fn menus_are_never_empty() {
        for surface in [
            Surface::Text,
            Surface::Cell,
            Surface::Code,
            Surface::Picture,
        ] {
            for link in [false, true] {
                for image in [None, Some(false), Some(true)] {
                    let context = Context {
                        surface,
                        link,
                        image,
                        selection: false,
                    };
                    let items = items(&context);
                    assert!(!items.is_empty());
                    for (i, item) in items.iter().enumerate() {
                        assert!(!items[i + 1..].contains(item));
                    }
                }
            }
        }
    }
    /// Copy follows the selection and Copy Image the picture's pixels;
    /// everything else is always enabled.
    #[test]
    fn enabled_states() {
        let mut context = plain(Surface::Text);
        assert!(!enabled(Item::Copy, &context));
        context.selection = true;
        assert!(enabled(Item::Copy, &context));
        assert!(!enabled(Item::CopyImage, &context));
        context.image = Some(false);
        assert!(!enabled(Item::CopyImage, &context));
        context.image = Some(true);
        assert!(enabled(Item::CopyImage, &context));
        for item in [
            Item::SelectAll,
            Item::CopyCode,
            Item::OpenLink,
            Item::CopyLink,
        ] {
            assert!(enabled(item, &plain(Surface::Text)));
        }
    }

    /// Labels and action names are distinct, and the action names are valid
    /// GAction names (lower case letters and hyphens).
    #[test]
    fn names() {
        let items = [
            Item::Copy,
            Item::SelectAll,
            Item::CopyCode,
            Item::CopyImage,
            Item::OpenLink,
            Item::CopyLink,
        ];
        for (i, a) in items.iter().enumerate() {
            assert!(a
                .action()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '-'));
            for b in &items[i + 1..] {
                assert_ne!(a.label(), b.label());
                assert_ne!(a.action(), b.action());
            }
        }
    }
}
