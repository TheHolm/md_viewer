//! Integration tests for the right-click menu's content (`md_viewer::menu`):
//! which items each kind of thing under the pointer gets and when they can be
//! used.

use md_viewer::menu::{enabled, items, Context, Item, Surface};

/// A context over `surface`, optionally over a link, a picture (with or
/// without its pixels) and a selection.
fn context(surface: Surface, link: bool, image: Option<bool>, selection: bool) -> Context {
    Context {
        surface,
        link,
        image,
        selection,
    }
}

/// The menu of each surface, with and without a link, in order.
#[test]
fn menus_by_surface() {
    use Item::*;
    let cases = [
        (Surface::Text, false, None, vec![Copy, SelectAll]),
        (
            Surface::Text,
            true,
            None,
            vec![Copy, SelectAll, OpenLink, CopyLink],
        ),
        (
            Surface::Text,
            true,
            Some(true),
            vec![Copy, SelectAll, CopyImage, OpenLink, CopyLink],
        ),
        (Surface::Cell, false, None, vec![Copy, SelectAll]),
        (
            Surface::Cell,
            true,
            None,
            vec![Copy, SelectAll, OpenLink, CopyLink],
        ),
        (Surface::Code, false, None, vec![Copy, SelectAll, CopyCode]),
        (Surface::Picture, false, Some(true), vec![CopyImage]),
        (
            Surface::Picture,
            true,
            Some(true),
            vec![CopyImage, OpenLink, CopyLink],
        ),
    ];
    for (surface, link, image, expected) in cases {
        let found = items(&context(surface, link, image, false));
        assert_eq!(found, expected, "{surface:?} link={link} image={image:?}");
    }
}

/// Copy needs a selection; Copy Image needs the pixels; the rest always
/// work.
#[test]
fn enabled_items() {
    let selected = context(Surface::Cell, false, None, true);
    let unselected = context(Surface::Cell, false, None, false);
    assert!(enabled(Item::Copy, &selected));
    assert!(!enabled(Item::Copy, &unselected));
    assert!(enabled(Item::SelectAll, &unselected));
    assert!(enabled(Item::CopyCode, &unselected));
    let ready = context(Surface::Picture, false, Some(true), false);
    let waiting = context(Surface::Picture, false, Some(false), false);
    assert!(enabled(Item::CopyImage, &ready));
    assert!(!enabled(Item::CopyImage, &waiting));
    assert!(enabled(Item::OpenLink, &waiting));
    assert!(enabled(Item::CopyLink, &waiting));
}

/// Every item has its own label and action name.
#[test]
fn item_names() {
    let every = [
        Item::Copy,
        Item::SelectAll,
        Item::CopyCode,
        Item::CopyImage,
        Item::OpenLink,
        Item::CopyLink,
    ];
    let labels: Vec<_> = every.iter().map(|item| item.label()).collect();
    let actions: Vec<_> = every.iter().map(|item| item.action()).collect();
    for names in [labels, actions] {
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
    }
}
