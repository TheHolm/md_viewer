//! Sizing and styling decisions for the GUI, as plain functions.
//!
//! `main.rs` only applies these to GTK widgets; keeping the arithmetic here
//! means it is covered by tests that need no display.

use crate::Align;

/// The left and right margin of the document, in pixels.
pub const DOCUMENT_MARGIN: i32 = 16;

/// The padding around a diagram on its card (`.md-diagram` in the GUI's
/// CSS), plus the card's border, on each side, in pixels.
pub const DIAGRAM_PADDING: i32 = 13;

/// The narrowest a table may be made, in pixels, however narrow the view.
pub const MIN_TABLE_WIDTH: i32 = 100;

/// The narrowest a diagram may be scaled to, in pixels.
pub const MIN_DIAGRAM_WIDTH: i32 = 50;

/// How far a code card is indented per level of block quote or list it is
/// nested in, in pixels.
pub const CODE_INDENT: i32 = 28;

/// Whether the key named `name` (GDK's key name, as `gdk::Key::name`
/// gives it) scrolls the document: the arrows up and down, Page Up/Down,
/// Home, End and Space, also on the keypad. Pressing one lets go of the
/// spot held after a zoom, as the user is scrolling.
pub fn is_scroll_key(name: &str) -> bool {
    matches!(
        name,
        "Up" | "Down"
            | "Page_Up"
            | "Page_Down"
            | "Prior"
            | "Next"
            | "Home"
            | "End"
            | "space"
            | "KP_Up"
            | "KP_Down"
            | "KP_Page_Up"
            | "KP_Page_Down"
            | "KP_Prior"
            | "KP_Next"
            | "KP_Home"
            | "KP_End"
            | "KP_Space"
    )
}

/// Whether a primary-button release that ends click number `presses` of a
/// series opens the link under it: only a single click does. The second
/// release of a double click (which selects a word in text) must not open
/// the link again.
pub fn opens_link(presses: i32) -> bool {
    presses == 1
}

/// Whether a primary-button click on a selectable label completes a link
/// click: it was pressed on the link `pressed` (its destination, `None`
/// off a link), released on the link `released`, the same one, and the
/// press-and-release left nothing selected. A drag that selects text, or one
/// that ends on another link or off the link, is not a click.
pub fn link_click_completes(
    pressed: Option<&str>,
    released: Option<&str>,
    has_selection: bool,
) -> bool {
    !has_selection && pressed.is_some() && pressed == released
}

/// How long the copy button of a code card shows its check mark after
/// copying, in milliseconds.
pub const COPY_FEEDBACK_MS: u64 = 1500;

/// How many window heights past the bottom of the view a document keeps
/// rendered, so there is content waiting before more is asked for.
pub const FRONTIER_LOOKAHEAD: f64 = 2.0;

/// How many graphics are submitted at once as the rendering frontier
/// advances (once per frame while more is needed).
pub const FRONTIER_BATCH: usize = 64;

/// The height of a find-bar scrollbar mark, in pixels.
pub const SEARCH_MARK_HEIGHT: f64 = 4.0;

/// Where a scrollbar mark sits on a track `track_height` pixels high for a
/// match `fraction` of the way through the document (0.0 = top, 1.0 =
/// bottom): the y of its top, clamped so the mark stays fully inside the
/// track.
pub fn search_mark_y(fraction: f64, track_height: f64, mark_height: f64) -> f64 {
    let room = (track_height - mark_height).max(0.0);
    (fraction * room).clamp(0.0, room)
}

/// The body font size assumed when the view does not report one, in pixels.
pub const DEFAULT_FONT_PX: f32 = 15.0;

/// The width available to an anchored widget in a view `view_width` pixels
/// wide: the view minus both document margins and a little slack for the
/// text view's own borders, but never less than [`MIN_TABLE_WIDTH`].
pub fn available_width(view_width: i32) -> i32 {
    (view_width - 2 * DOCUMENT_MARGIN - 8).max(MIN_TABLE_WIDTH)
}

/// The size to request for a table scroller, and the width its table is laid
/// out at, for a view `view_width` wide. `minimum` and `natural` are the
/// table's narrowest width (every cell wrapped as far as its longest word
/// allows) and its widest useful one (every cell on one line), and
/// `height_at(width)` is the table's height when laid out `width` wide.
///
/// The table uses the room to cut its height, and never more than that:
/// it starts from the natural width capped at the available width (a small
/// table keeps its natural width and is not stretched), then takes the
/// narrowest width, at least `minimum`, that is no taller. A table that
/// still does not fit scrolls horizontally: the scroller is capped at the
/// available width while the table keeps the returned width.
///
/// Returns `((scroller width, height), table width)`.
pub fn table_fit(
    minimum: i32,
    natural: i32,
    view_width: i32,
    mut height_at: impl FnMut(i32) -> i32,
) -> ((i32, i32), i32) {
    let available = available_width(view_width);
    let minimum = minimum.min(natural.max(1));
    let widest = natural.min(available).max(minimum);
    let height = height_at(widest);
    let (mut low, mut high) = (minimum, widest);
    while low < high {
        let middle = low + (high - low) / 2;
        if height_at(middle) <= height {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    // Wrapping is not strictly monotonic: keep the answer only if it holds.
    let width = if height_at(low) <= height {
        low
    } else {
        widest
    };
    ((width.min(available), height), width)
}

/// The width of a code card nested `indent` levels deep in a view
/// `view_width` pixels wide: the available width minus its indentation,
/// but never less than [`MIN_TABLE_WIDTH`]. Longer lines scroll sideways
/// inside the card.
pub fn code_card_width(view_width: i32, indent: usize) -> i32 {
    let indent = i32::try_from(indent).unwrap_or(i32::MAX / CODE_INDENT);
    (available_width(view_width) - indent * CODE_INDENT).max(MIN_TABLE_WIDTH)
}

/// How many pixels a document scrolls for a scroll of `dy` that a table
/// passes on to it: `dy` itself for smooth (touchpad, `pixels`) scrolling;
/// for a mouse wheel, `dy` clicks of GTK's own step, the page height to the
/// power 2/3.
pub fn scroll_pixels(dy: f64, pixels: bool, page_size: f64) -> f64 {
    if pixels {
        dy
    } else {
        dy * page_size.max(0.0).powf(2.0 / 3.0)
    }
}

/// True when the rendering frontier must advance: the rendered content's
/// bottom (`content_bottom`) is higher than `viewport_bottom` plus
/// `lookahead` window heights (`page_size`). A window not laid out yet
/// (`page_size` is zero) never needs more - it is re-checked once it is.
pub fn needs_more(
    content_bottom: f64,
    viewport_bottom: f64,
    page_size: f64,
    lookahead: f64,
) -> bool {
    page_size > 0.0 && content_bottom < viewport_bottom + lookahead * page_size
}

/// Where the top of the window is within the line under it, as a fraction
/// of the line's height (0.0 = the line's top), so the same spot can be
/// brought back after a zoom changes the line's size. A line without height
/// gives 0.0.
pub fn anchor_fraction(top: f64, line_top: f64, line_height: f64) -> f64 {
    if line_height > 0.0 {
        ((top - line_top) / line_height).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The scroll position that puts the spot [`anchor_fraction`] described
/// back at the top of the window, for the line's new position and height.
pub fn anchored_scroll(line_top: f64, line_height: f64, fraction: f64) -> f64 {
    line_top + fraction * line_height.max(0.0)
}

/// How long the view keeps the anchored spot in place after the last zoom
/// step or re-rendered picture, in milliseconds.
pub const ANCHOR_HOLD_MS: u64 = 400;

/// The size to request for a diagram picture of logical size `width` x
/// `height`: unchanged if it fits next to its card padding, otherwise scaled
/// down (keeping the aspect ratio) to the available width. Diagrams are never
/// scaled up.
pub fn diagram_size(width: f32, height: f32, view_width: i32) -> (i32, i32) {
    let room = (available_width(view_width) - 2 * DIAGRAM_PADDING).max(MIN_DIAGRAM_WIDTH) as f32;
    let factor = if width > 0.0 {
        (room / width).min(1.0)
    } else {
        1.0
    };
    (
        (width * factor).round() as i32,
        (height * factor).round() as i32,
    )
}

/// Converts a Pango font size into logical pixels. `size` is in Pango units
/// (1/1024); an absolute size is already in pixels, otherwise it is in
/// points, which are relative to 96 dpi. Returns `None` for a missing (zero
/// or negative) size.
pub fn font_size_px(size: i32, absolute: bool, pango_scale: i32) -> Option<f32> {
    let size = size as f32 / pango_scale as f32;
    let px = if absolute { size } else { size * 96.0 / 72.0 };
    (px > 0.0).then_some(px)
}

/// Converts a colour channel from 0.0-1.0 to 0-255, clamping out-of-range
/// values.
pub fn color_channel(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Converts an 8-bit colour channel (0-255) to Pango's 16-bit range
/// (0-65535), which `pango::AttrColor` uses. 255 maps to 65535 (not 255,
/// which would be nearly black).
pub fn pango_channel(value: u8) -> u16 {
    u16::from(value) * 257
}

/// Parses a `#rrggbb` colour into Pango's 16-bit channels, or `None` when
/// the string is not a valid hex colour.
pub fn pango_color(hex: &str) -> Option<(u16, u16, u16)> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let value = |range: std::ops::Range<usize>| {
        u8::from_str_radix(hex.get(range)?, 16)
            .ok()
            .map(pango_channel)
    };
    Some((value(0..2)?, value(2..4)?, value(4..6)?))
}

/// Parses a percentage like `"15%"` into Pango's 16-bit alpha channel
/// (0-65535); anything unparseable is fully transparent.
pub fn percent_alpha(percent: &str) -> u16 {
    let value = percent
        .trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .unwrap_or(0.0);
    (value.clamp(0.0, 100.0) / 100.0 * 65535.0).round() as u16
}

/// The font scale of a heading level (1 largest); levels past 6 use the
/// level 6 scale.
pub fn heading_scale(level: u8) -> f64 {
    match level {
        0 | 1 => 2.0,
        2 => 1.6,
        3 => 1.3,
        4 => 1.15,
        5 => 1.0,
        _ => 0.9,
    }
}

/// The text `rise` (in Pango units) that lowers an inline formula reaching
/// `depth` logical pixels below the baseline, so its baseline lines up with
/// the text's.
pub fn math_rise(depth: f32, pango_scale: i32) -> i32 {
    -(depth * pango_scale as f32).round() as i32
}

/// Where text sits horizontally for a column alignment: 0.0 left, 0.5
/// centred, 1.0 right. Unaligned columns are left-aligned.
pub fn align_fraction(alignment: Align) -> f32 {
    match alignment {
        Align::None | Align::Left => 0.0,
        Align::Center => 0.5,
        Align::Right => 1.0,
    }
}

/// The CSS classes of the table cell at `row` (0 = header) and `column` of
/// a table with `columns` columns and `rows` rows including the header: every
/// cell is `md-cell`; the header row is `md-header`; every second body row is
/// `md-stripe`; cells in the last column and last row drop their right and
/// bottom borders.
pub fn cell_classes(row: usize, column: usize, columns: usize, rows: usize) -> Vec<&'static str> {
    let mut classes = vec!["md-cell"];
    if row == 0 {
        classes.push("md-header");
    } else if row.is_multiple_of(2) {
        classes.push("md-stripe");
    }
    if column + 1 == columns {
        classes.push("md-last-column");
    }
    if row + 1 == rows {
        classes.push("md-last-row");
    }
    classes
}

/// How tall a line of text is, as a multiple of its font size (generous:
/// Pango's line height for common fonts is about 1.2).
const LINE_HEIGHT_FACTOR: f64 = 1.5;

/// The largest zoom at which the document's largest text (a level 1
/// heading, `base_px` at 100%) stays within `max_px` (device pixels) at
/// device `scale`: text obeys the same size limit as graphics. Never less
/// than 1.0; infinite for an empty size.
pub fn text_zoom_limit(base_px: f32, scale: f32, max_px: [u32; 2]) -> f64 {
    let line =
        f64::from(base_px) * heading_scale(1) * LINE_HEIGHT_FACTOR * f64::from(scale.max(1.0));
    if !(line.is_finite() && line > 0.0) {
        return f64::INFINITY;
    }
    (f64::from(max_px[1]) / line).max(1.0)
}

/// How far, in pixels, the span `top..bottom` lies outside the band
/// `view_top..view_bottom` widened by `margin` on both sides: 0 when they
/// overlap. Used to keep graphics near the view and drop far ones.
pub fn distance_from_view(
    top: f64,
    bottom: f64,
    view_top: f64,
    view_bottom: f64,
    margin: f64,
) -> f64 {
    let (low, high) = (view_top - margin, view_bottom + margin);
    if bottom < low {
        low - bottom
    } else if top > high {
        top - high
    } else {
        0.0
    }
}

/// How many window heights above and below the view graphics are kept
/// (never dropped to save memory, and drawn again ahead of scrolling).
pub const KEEP_SCREENS: f64 = 1.0;

/// The side of the spinner drawn in a `width` x `height` area while a
/// graphic is dropped: at most 32 pixels and the shorter side, nothing when
/// that is under 8 pixels.
pub fn spinner_size(width: f64, height: f64) -> f64 {
    let size = width.min(height).min(32.0);
    if size >= 8.0 {
        size
    } else {
        0.0
    }
}

/// How many frames in a row with nothing to resize (and no held spot) stop
/// the view's frame callback until something changes again.
pub const IDLE_FRAMES: u32 = 3;

/// The least time between two refreshes of an active search while a
/// document is still loading.
pub const SEARCH_REFRESH_MS: u64 = 200;

/// When to refresh an active search after blocks were appended, given the
/// time `since` the last refresh (`None` if there was none) and whether the
/// whole document is on the page (`done`): `None` for now, otherwise how
/// long to wait so refreshes are at least [`SEARCH_REFRESH_MS`] apart.
pub fn refresh_delay(
    since: Option<std::time::Duration>,
    done: bool,
) -> Option<std::time::Duration> {
    let interval = std::time::Duration::from_millis(SEARCH_REFRESH_MS);
    match since {
        _ if done => None,
        None => None,
        Some(since) if since >= interval => None,
        Some(since) => Some(interval - since),
    }
}

/// The height of a text line relative to the text size, for sizing the
/// spinner that stands in for a graphic still being rendered.
pub const LINE_HEIGHT: f64 = 1.2;

/// The side, in logical pixels, of the square spinner standing in for a
/// graphic still being rendered when its block goes on the page: `lines`
/// text lines of `font_px` at `zoom`. Its real size is only known once it
/// arrives, so the page below it may move then.
pub fn pending_size(font_px: f32, zoom: f32, lines: f64) -> f64 {
    f64::from(font_px) * f64::from(zoom) * LINE_HEIGHT * lines
}
