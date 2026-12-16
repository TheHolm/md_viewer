//! Integration tests for the GUI's sizing and styling decisions
//! (`md_viewer::layout`).

use md_viewer::layout::{
    align_fraction, available_width, cell_classes, color_channel, diagram_size, distance_from_view,
    font_size_px, heading_scale, math_rise, needs_more, pango_channel, pango_color, percent_alpha,
    refresh_delay, spinner_size, table_fit, text_zoom_limit, DIAGRAM_PADDING, DOCUMENT_MARGIN,
    FRONTIER_LOOKAHEAD, IDLE_FRAMES, KEEP_SCREENS, MIN_DIAGRAM_WIDTH, MIN_TABLE_WIDTH,
};
use md_viewer::Align;

/// Pango's fixed-point scale (`pango::SCALE`), so these tests need no GTK.
const PANGO_SCALE: i32 = 1024;

/// The rendering frontier advances while the rendered content does not reach
/// the requested lookahead past the bottom of the view.
#[test]
fn needs_more_by_distance() {
    // A window 500 px tall, viewport bottom at 500; with a 2x lookahead more
    // is needed until the content reaches 1500.
    assert!(needs_more(100.0, 500.0, 500.0, 2.0));
    assert!(needs_more(1499.0, 500.0, 500.0, 2.0));
    assert!(!needs_more(1500.0, 500.0, 500.0, 2.0));
    assert!(!needs_more(2000.0, 500.0, 500.0, 2.0));
}

/// A window not laid out yet (no page height) never needs more; it is
/// re-checked once it is laid out.
#[test]
fn needs_more_requires_a_window() {
    assert!(!needs_more(0.0, 0.0, 0.0, 2.0));
    assert!(!needs_more(10.0, 0.0, 0.0, 2.0));
}

/// The lookahead constant is a positive number of window heights.
#[test]
fn frontier_lookahead_is_positive() {
    assert!(FRONTIER_LOOKAHEAD > 0.0);
}

/// The available width is the view minus both margins and some slack.
#[test]
fn available_width_subtracts_margins() {
    assert_eq!(available_width(800), 800 - 2 * DOCUMENT_MARGIN - 8);
}

/// A very narrow (or not yet allocated) view still leaves a usable width.
#[test]
fn available_width_has_a_floor() {
    assert_eq!(available_width(0), MIN_TABLE_WIDTH);
    assert_eq!(available_width(-1), MIN_TABLE_WIDTH);
    assert_eq!(available_width(50), MIN_TABLE_WIDTH);
}

/// Text of `chars` characters in a table, wrapped as the grid would: lines
/// of at most `width` (one character is one pixel), words of 10, so the
/// narrowest is 10 and one line is `chars`. The height is 20 per line.
fn wrapped_height(chars: i32, width: i32) -> i32 {
    let words = chars / 10;
    let per_line = (width / 10).max(1);
    20 * ((words + per_line - 1) / per_line)
}

/// A small table keeps its natural width and height: it is not stretched
/// to the window.
#[test]
fn table_fit_does_not_stretch_a_small_table() {
    let (size, table) = table_fit(10, 300, 1200, |w| wrapped_height(300, w));
    assert_eq!(size, (300, 20));
    assert_eq!(table, 300);
}

/// A long cell uses the room to lose height, but not a pixel more than
/// that: 600 characters is 60 words of 10, so the width is the narrowest
/// one that gives the height the window allows, however wide the window.
#[test]
fn table_fit_takes_only_the_width_that_saves_height() {
    let height = |w| wrapped_height(600, w);
    // A wide window: everything on one line, and no wider.
    let (size, table) = table_fit(10, 600, 5000, height);
    assert_eq!((size, table), ((600, 20), 600));
    // 260 available: 26 words a line is 3 lines, which 20 words a line
    // (200 wide) gives as well, so the table is 200 wide, not 260.
    let (size, table) = table_fit(10, 600, 300, height);
    assert_eq!((size, table), ((200, 60), 200));
    // 360 available: 2 lines, which 30 words a line (300) gives too.
    let (size, table) = table_fit(10, 600, 400, height);
    assert_eq!((size, table), ((300, 40), 300));
}

/// When extra width does not reduce the height, it is not used.
#[test]
fn table_fit_stops_widening_when_the_height_stops_falling() {
    // Tall until 200 wide, then one step down, then flat.
    let height = |w: i32| if w < 200 { 80 } else { 40 };
    let ((size, h), table) = table_fit(10, 900, 5000, height);
    assert_eq!((size, h, table), (200, 40, 200));
}

/// A table whose narrowest layout is wider than the view keeps that width
/// (it scrolls) while the scroller is capped at the available width.
#[test]
fn table_fit_scrolls_when_the_minimum_is_too_wide() {
    let ((size, h), table) = table_fit(900, 1500, 500, |_| 40);
    assert_eq!(table, 900);
    assert_eq!((size, h), (available_width(500), 40));
}

/// A narrow or unallocated view never takes a table below its minimum.
#[test]
fn table_fit_never_goes_below_the_minimum() {
    let (_, table) = table_fit(120, 400, 0, |w| wrapped_height(400, w));
    assert!(table >= 120);
}

/// A minimum above the natural width (a measuring quirk) is clamped.
#[test]
fn table_fit_clamps_a_minimum_above_the_natural_width() {
    let (_, table) = table_fit(500, 300, 1000, |_| 20);
    assert_eq!(table, 300);
}

/// A diagram that fits is shown at its natural size, never scaled up.
#[test]
fn diagram_size_fits() {
    assert_eq!(diagram_size(200.0, 100.0, 800), (200, 100));
}

/// A diagram wider than the view is scaled down, keeping its aspect ratio,
/// so it fits next to its card padding.
#[test]
fn diagram_size_scaled_down() {
    let room = available_width(800) - 2 * DIAGRAM_PADDING;
    let (width, height) = diagram_size(2000.0, 500.0, 800);
    assert_eq!(width, room);
    assert_eq!(height, (500.0 * room as f32 / 2000.0).round() as i32);
}

/// However narrow the view, a diagram is not shrunk below a minimum width.
#[test]
fn diagram_size_has_a_floor() {
    let floor = (MIN_TABLE_WIDTH - 2 * DIAGRAM_PADDING).max(MIN_DIAGRAM_WIDTH);
    assert_eq!(diagram_size(1000.0, 1000.0, 0).0, floor);
}

/// A zero-width diagram does not divide by zero.
#[test]
fn diagram_size_zero_width() {
    assert_eq!(diagram_size(0.0, 10.0, 800), (0, 10));
}

/// Absolute font sizes are pixels; point sizes are converted at 96 dpi.
#[test]
fn font_size_conversion() {
    assert_eq!(
        font_size_px(15 * PANGO_SCALE, true, PANGO_SCALE),
        Some(15.0)
    );
    assert_eq!(
        font_size_px(12 * PANGO_SCALE, false, PANGO_SCALE),
        Some(16.0)
    );
}

/// A font without a size gives `None`, so the default is used.
#[test]
fn font_size_missing() {
    assert_eq!(font_size_px(0, false, PANGO_SCALE), None);
    assert_eq!(font_size_px(-5, true, PANGO_SCALE), None);
}

/// Colour channels map 0.0-1.0 to 0-255, rounding and clamping.
#[test]
fn color_channels() {
    assert_eq!(color_channel(0.0), 0);
    assert_eq!(color_channel(1.0), 255);
    assert_eq!(color_channel(0.5), 128);
    assert_eq!(color_channel(-1.0), 0);
    assert_eq!(color_channel(2.0), 255);
}

/// `pango_channel` widens an 8-bit channel to Pango's 16-bit range: 255
/// becomes full (65535), not near-black.
#[test]
fn pango_channel_widens() {
    assert_eq!(pango_channel(0), 0);
    assert_eq!(pango_channel(255), 65535);
    assert_eq!(pango_channel(128), 32896);
    assert_eq!(pango_channel(1), 257);
}

/// `pango_color` parses `#rrggbb` into Pango's 16-bit channels.
#[test]
fn pango_color_parses() {
    assert_eq!(pango_color("#808080"), Some((32896, 32896, 32896)));
    assert_eq!(pango_color("#3584e4"), Some((13621, 33924, 58596)));
    assert_eq!(pango_color("#000000"), Some((0, 0, 0)));
    assert_eq!(pango_color("#ffffff"), Some((65535, 65535, 65535)));
    assert_eq!(pango_color("808080"), None);
    assert_eq!(pango_color("#12345"), None);
    assert_eq!(pango_color("#zzzzzz"), None);
}

/// `percent_alpha` converts a percentage to Pango's 16-bit alpha, and the
/// inline code background alpha resolves to the same value as its markup.
#[test]
fn percent_alpha_converts() {
    assert_eq!(percent_alpha("0%"), 0);
    assert_eq!(percent_alpha("100%"), 65535);
    assert_eq!(percent_alpha("15%"), 9830);
    assert_eq!(percent_alpha("garbage"), 0);
    assert_eq!(percent_alpha(md_viewer::CODE_BACKGROUND_ALPHA), 9830);
}

/// Heading scales shrink with the level and clamp past level 6.
#[test]
fn heading_scales() {
    let scales: Vec<f64> = (1..=6).map(heading_scale).collect();
    assert!(
        scales.windows(2).all(|pair| pair[0] > pair[1]),
        "{scales:?}"
    );
    assert_eq!(heading_scale(0), heading_scale(1));
    assert_eq!(heading_scale(9), heading_scale(6));
}

/// A formula's depth below the baseline becomes a negative rise in Pango
/// units; a formula without depth is not moved.
#[test]
fn math_rise_lowers_formula() {
    assert_eq!(math_rise(2.0, PANGO_SCALE), -2048);
    assert_eq!(math_rise(0.0, PANGO_SCALE), 0);
}

/// Column alignments map to horizontal positions; unaligned is left.
#[test]
fn align_fractions() {
    assert_eq!(align_fraction(Align::None), 0.0);
    assert_eq!(align_fraction(Align::Left), 0.0);
    assert_eq!(align_fraction(Align::Center), 0.5);
    assert_eq!(align_fraction(Align::Right), 1.0);
}

/// Header, striped and plain body cells, and the last column and row, get
/// the right classes in a 2-column table with a header and three body rows.
#[test]
fn cell_class_assignment() {
    assert_eq!(cell_classes(0, 0, 2, 4), vec!["md-cell", "md-header"]);
    assert_eq!(
        cell_classes(0, 1, 2, 4),
        vec!["md-cell", "md-header", "md-last-column"]
    );
    assert_eq!(cell_classes(1, 0, 2, 4), vec!["md-cell"]);
    assert_eq!(cell_classes(2, 0, 2, 4), vec!["md-cell", "md-stripe"]);
    assert_eq!(
        cell_classes(3, 1, 2, 4),
        vec!["md-cell", "md-last-column", "md-last-row"]
    );
}

/// A header-only table's header row is also its last row.
#[test]
fn cell_classes_header_only() {
    assert_eq!(
        cell_classes(0, 0, 1, 1),
        vec!["md-cell", "md-header", "md-last-column", "md-last-row"]
    );
}

/// A code card fills the available width minus its indentation, with a
/// floor for deeply nested cards in narrow windows.
#[test]
fn code_card_widths() {
    use md_viewer::layout::{available_width, code_card_width, CODE_INDENT, MIN_TABLE_WIDTH};
    assert_eq!(code_card_width(800, 0), available_width(800));
    assert_eq!(
        code_card_width(800, 2),
        available_width(800) - 2 * CODE_INDENT
    );
    assert_eq!(code_card_width(150, 3), MIN_TABLE_WIDTH);
    assert_eq!(code_card_width(800, usize::MAX), MIN_TABLE_WIDTH);
}

/// Scrolling passed on from a table: pixels as they are, wheel clicks in
/// GTK's step of the page height to the power 2/3.
#[test]
fn scroll_pixels_steps() {
    use md_viewer::layout::scroll_pixels;
    assert_eq!(scroll_pixels(12.5, true, 1000.0), 12.5);
    assert!((scroll_pixels(1.0, false, 1000.0) - 100.0).abs() < 1e-9);
    assert!((scroll_pixels(-2.0, false, 1000.0) + 200.0).abs() < 1e-9);
    assert_eq!(scroll_pixels(1.0, false, -5.0), 0.0);
}

/// The spot at the top of the window is remembered as a fraction of its
/// line and restored for the line's new position and size.
#[test]
fn zoom_anchor() {
    use md_viewer::layout::{anchor_fraction, anchored_scroll, ANCHOR_HOLD_MS};
    assert_eq!(anchor_fraction(150.0, 100.0, 200.0), 0.25);
    assert_eq!(anchor_fraction(100.0, 100.0, 0.0), 0.0);
    assert_eq!(anchor_fraction(50.0, 100.0, 200.0), 0.0);
    assert_eq!(anchor_fraction(400.0, 100.0, 200.0), 1.0);
    assert_eq!(anchored_scroll(300.0, 400.0, 0.25), 400.0);
    assert_eq!(anchored_scroll(300.0, -1.0, 0.5), 300.0);
    const { assert!(ANCHOR_HOLD_MS > 0) };
}

/// The copy button's check mark shows for a noticeable but short time.
#[test]
fn copy_feedback_time() {
    let millis = md_viewer::layout::COPY_FEEDBACK_MS;
    assert!((500..=5000).contains(&millis));
}

/// A scrollbar mark sits at its fraction of the track and is clamped so it
/// never spills out of the track.
#[test]
fn search_mark_positions() {
    use md_viewer::layout::{search_mark_y, SEARCH_MARK_HEIGHT};
    let mark = SEARCH_MARK_HEIGHT;
    assert_eq!(search_mark_y(0.0, 100.0, mark), 0.0);
    assert_eq!(search_mark_y(1.0, 100.0, mark), 100.0 - mark);
    assert_eq!(search_mark_y(0.5, 100.0, mark), 50.0 - mark / 2.0);
    assert_eq!(search_mark_y(1.5, 100.0, mark), 100.0 - mark);
    assert_eq!(search_mark_y(-0.5, 100.0, mark), 0.0);
    // A track shorter than the mark just pins the mark to the top.
    assert_eq!(search_mark_y(1.0, 2.0, mark), 0.0);
    assert_eq!(search_mark_y(0.0, 0.0, mark), 0.0);
}

/// Text obeys the graphics size limit too: the zoom limit is how many times
/// a level 1 heading line (twice the body size, 1.5 lines) fits the limit's
/// height, in device pixels; never below 1.0, and infinite for no text.
#[test]
fn text_zoom_limit_from_largest_heading() {
    // 15 px body: a 45 px heading line; 10,800 / 45 = 240.
    assert!((text_zoom_limit(15.0, 1.0, [19_200, 10_800]) - 240.0).abs() < 1e-9);
    assert!((text_zoom_limit(15.0, 2.0, [19_200, 10_800]) - 120.0).abs() < 1e-9);
    assert_eq!(text_zoom_limit(15.0, 1.0, [10, 10]), 1.0);
    assert_eq!(text_zoom_limit(0.0, 1.0, [10, 10]), f64::INFINITY);
    assert_eq!(text_zoom_limit(f32::NAN, 1.0, [10, 10]), f64::INFINITY);
}

/// The distance of a span from the view widened by a margin: 0 when they
/// overlap (touching counts), otherwise the gap above or below.
#[test]
fn distance_from_view_gaps() {
    assert_eq!(distance_from_view(100.0, 200.0, 0.0, 500.0, 0.0), 0.0);
    assert_eq!(distance_from_view(600.0, 700.0, 0.0, 500.0, 0.0), 100.0);
    assert_eq!(distance_from_view(600.0, 700.0, 0.0, 500.0, 100.0), 0.0);
    assert_eq!(distance_from_view(0.0, 50.0, 1000.0, 1500.0, 500.0), 450.0);
    assert_eq!(distance_from_view(0.0, 3000.0, 1000.0, 1500.0, 0.0), 0.0);
    assert_eq!(KEEP_SCREENS, 1.0);
}

/// The spinner of a dropped graphic is at most 32 pixels and fits the
/// shorter side, and is left out of an area under 8 pixels.
#[test]
fn spinner_sizes() {
    assert_eq!(spinner_size(400.0, 300.0), 32.0);
    assert_eq!(spinner_size(400.0, 20.0), 20.0);
    assert_eq!(spinner_size(7.0, 100.0), 0.0);
}

/// The frame callback stops after a few idle frames, not at once (a
/// resize can take a frame or two to settle).
#[test]
fn idle_frames_before_stopping() {
    assert!((2..=10).contains(&IDLE_FRAMES));
}

/// A search is refreshed at once the first time, once the document is
/// fully on the page, or when the last refresh is long enough ago;
/// otherwise after the rest of the interval.
#[test]
fn refresh_delays() {
    use md_viewer::layout::SEARCH_REFRESH_MS;
    use std::time::Duration;
    let ms = Duration::from_millis;
    assert_eq!(SEARCH_REFRESH_MS, 200);
    assert_eq!(refresh_delay(None, false), None);
    assert_eq!(refresh_delay(Some(ms(50)), true), None);
    assert_eq!(refresh_delay(Some(ms(200)), false), None);
    assert_eq!(refresh_delay(Some(ms(50)), false), Some(ms(150)));
}

/// The keys that scroll the document (and so let go of the spot held after
/// a zoom), on the main block and the keypad; other keys do not.
#[test]
fn scroll_keys() {
    for key in [
        "Up",
        "Down",
        "Page_Up",
        "Page_Down",
        "Home",
        "End",
        "space",
        "KP_Up",
        "KP_Page_Down",
        "KP_End",
    ] {
        assert!(md_viewer::layout::is_scroll_key(key), "{key}");
    }
    for key in [
        "Left",
        "Right",
        "a",
        "n",
        "slash",
        "Escape",
        "Control_L",
        "Return",
    ] {
        assert!(!md_viewer::layout::is_scroll_key(key), "{key}");
    }
}

/// Only a single click opens a link, not the later clicks of a double or
/// triple click.
#[test]
fn single_clicks_open_links() {
    assert!(md_viewer::layout::opens_link(1));
    for presses in [0, 2, 3, -1] {
        assert!(!md_viewer::layout::opens_link(presses));
    }
}

/// The spinner standing in for a graphic still being rendered is a number
/// of text lines square, growing with the text size and the zoom.
#[test]
fn pending_size_is_lines_of_text() {
    use md_viewer::layout::{pending_size, LINE_HEIGHT};
    assert_eq!(pending_size(10.0, 1.0, 1.0), 10.0 * LINE_HEIGHT);
    assert_eq!(pending_size(10.0, 2.0, 2.0), 40.0 * LINE_HEIGHT);
    assert_eq!(pending_size(15.0, 0.5, 2.0), 15.0 * LINE_HEIGHT);
}

/// A link click needs a press and a release on the same link with nothing
/// selected: a drag that selects, or that ends elsewhere, does not open it.
#[test]
fn link_click_completes_only_on_the_same_link_with_no_selection() {
    use md_viewer::layout::link_click_completes as completes;
    assert!(completes(Some("a.md"), Some("a.md"), false));
    assert!(!completes(Some("a.md"), Some("a.md"), true));
    assert!(!completes(Some("a.md"), Some("b.md"), false));
    assert!(!completes(Some("a.md"), None, false));
    assert!(!completes(None, Some("a.md"), false));
    assert!(!completes(None, None, false));
}
