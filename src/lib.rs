//! Non-GUI logic for `md_viewer`: reading a document from disk and rendering
//! Markdown into a list of blocks.
//!
//! Everything here is independent of GTK so it can be exercised by the
//! integration tests in `tests/` without a display. The GUI in `main.rs` only
//! walks the blocks in order: text blocks are inserted into a text buffer with
//! one text tag per [`Style`], and tables become grid widgets.

mod casefold;
pub mod graphics;
pub mod hidden;
pub mod layout;
pub mod links;
pub mod menu;
pub mod progressive;
pub mod search;
pub mod settings;
pub mod zoom;

use graphics::Rendered;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::fs;
use std::io;
use std::path::Path;

/// The application name shown in the window title.
pub const APP_NAME: &str = "MD Viewer";

/// The application ID registered with GTK. Desktops match a window to its
/// `<APP_ID>.desktop` file (and through that to its icon, also named
/// `APP_ID`) by this ID, so it must agree with the files in `data/`.
pub const APP_ID: &str = "io.github.TheHolm.md_viewer";

/// The author's name as shown in the Preferences dialog.
pub const AUTHOR: &str = "TheHolm";

/// The project's GitHub page, shown as plain text (not a link) at the bottom
/// of the Preferences dialog. The viewer never fetches or opens it.
pub const REPO_URL: &str = "https://github.com/TheHolm/md_viewer";

/// The MIME types of Markdown documents, as offered by the file chooser and
/// listed in the `.desktop` file's `MimeType=` key.
pub const MARKDOWN_MIME_TYPES: [&str; 2] = ["text/markdown", "text/x-markdown"];

/// File name patterns of Markdown documents, for the file chooser's filter
/// on systems whose MIME database does not know the types above.
pub const MARKDOWN_PATTERNS: [&str; 2] = ["*.md", "*.markdown"];

/// Where a document being opened came from, which decides how a failure to
/// open it is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The `FILE` argument on the command line.
    CommandLine,
    /// A file picked in the GUI's file chooser.
    Chooser,
}

impl Origin {
    /// True if failing to open the document should end the program (the
    /// message goes to stderr and the exit status is 1), as for a bad
    /// command line argument; false if it is shown in a dialog and the
    /// application keeps running.
    pub fn exits_on_error(self) -> bool {
        self == Origin::CommandLine
    }
}

/// Which window a document picked in the file chooser is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The window the chooser was opened from.
    SameWindow,
    /// A new window, leaving the current document where it is.
    NewWindow,
}

/// Decides where a chosen document opens: every document gets its own
/// window, except that an empty window (one started without a file) is
/// reused, so no blank window is left behind.
pub fn open_target(window_has_document: bool) -> Target {
    if window_has_document {
        Target::NewWindow
    } else {
        Target::SameWindow
    }
}

/// The folder the file chooser starts in: the folder of the document shown
/// in the window, made absolute (a bare file name means the current
/// directory). `None` for an empty window, so the chooser picks its default.
pub fn chooser_folder(document: Option<&Path>) -> Option<std::path::PathBuf> {
    let document = std::path::absolute(document?).ok()?;
    document.parent().map(Path::to_path_buf)
}

/// The raw contents of the repository's `VERSION` file, embedded at compile
/// time (cargo rebuilds the crate whenever the file changes).
const VERSION_FILE: &str = include_str!("../VERSION");

/// Returns the application version, read from the `VERSION` file at the
/// repository root - the single source of the version. Surrounding
/// whitespace (the trailing newline) is stripped.
pub fn version() -> &'static str {
    VERSION_FILE.trim()
}

/// The line at the bottom of the Preferences dialog: the application name,
/// its version, the author and the project's address, as plain text.
pub fn about_line() -> String {
    format!("{APP_NAME} v{} · by {AUTHOR} · {REPO_URL}", version())
}

/// The most levels of indentation written for nested lists (and block
/// quotes, for code cards): deeper items line up at this depth. Without a
/// cap, every item of an N-deep list would carry N indentation steps, so
/// the text (and its memory) would grow with the square of the depth.
pub const MAX_LIST_INDENT: usize = 4;

/// The text a horizontal rule is rendered as.
pub const RULE_TEXT: &str = "────────────────────────────────────────";

/// A visual style applied to a piece of rendered text.
///
/// Each style corresponds to exactly one GTK text tag, named by
/// [`Style::tag_name`]. A span may carry several styles at once (for example
/// strong text inside a heading).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Style {
    /// A heading of the given level, 1 (largest) to 6 (smallest).
    Heading(u8),
    /// Emphasised (italic) text.
    Emphasis,
    /// Strong (bold) text.
    Strong,
    /// Struck-through text.
    Strikethrough,
    /// An inline code span.
    Code,
    /// The contents of a fenced or indented code block.
    CodeBlock,
    /// Text inside a block quote.
    Quote,
    /// The text of a link.
    Link,
    /// An image placeholder (`[image: <alt text>]`).
    Image,
    /// A horizontal rule.
    Rule,
}

impl Style {
    /// Every style, so the GUI can create one text tag for each up front.
    pub const ALL: [Style; 15] = [
        Style::Heading(1),
        Style::Heading(2),
        Style::Heading(3),
        Style::Heading(4),
        Style::Heading(5),
        Style::Heading(6),
        Style::Emphasis,
        Style::Strong,
        Style::Strikethrough,
        Style::Code,
        Style::CodeBlock,
        Style::Quote,
        Style::Link,
        Style::Image,
        Style::Rule,
    ];

    /// The name of the GTK text tag implementing this style.
    ///
    /// Heading levels outside 1-6 cannot be produced by the renderer; they are
    /// clamped to the nearest valid level.
    pub fn tag_name(self) -> &'static str {
        match self {
            Style::Heading(level) => match level {
                0 | 1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            },
            Style::Emphasis => "emphasis",
            Style::Strong => "strong",
            Style::Strikethrough => "strikethrough",
            Style::Code => "code",
            Style::CodeBlock => "code-block",
            Style::Quote => "quote",
            Style::Link => "link",
            Style::Image => "image",
            Style::Rule => "rule",
        }
    }
}

/// A piece of rendered text and the styles that apply to all of it.
///
/// `styles` is kept sorted and free of duplicates, so two spans with the same
/// set of styles compare equal regardless of the order the styles were
/// applied in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// The text to display.
    pub text: String,
    /// The styles applied to `text`, sorted and deduplicated.
    pub styles: Vec<Style>,
    /// The destination of the link this text is part of, if any. Only used
    /// by the GUI to make the text clickable; it does not affect rendering.
    pub link: Option<String>,
}

/// A formula: `$…$` (inline) or `$$…$$` (display) LaTeX, including mhchem.
#[derive(Debug, Clone, PartialEq)]
pub struct Math {
    /// The LaTeX source, without the dollar signs.
    pub tex: String,
    /// True for display math (`$$…$$`), shown centred on a line of its own.
    pub display: bool,
    /// The rendered formula, filled in by [`graphics::render_document`];
    /// `None` straight after [`render`].
    pub image: Option<Rendered>,
}

impl Math {
    /// Creates a not-yet-rendered formula.
    pub fn new(tex: &str, display: bool) -> Self {
        Math {
            tex: tex.to_string(),
            display,
            image: None,
        }
    }

    /// The source as written in Markdown (with its dollar signs), shown in
    /// place of a formula that could not be rendered.
    pub fn source(&self) -> String {
        let fence = if self.display { "$$" } else { "$" };
        format!("{fence}{}{fence}", self.tex)
    }

    /// The note shown after the source of a formula that could not be
    /// rendered, saying why: on a line of its own under display math, a
    /// short one on the same line after inline math.
    pub fn failure_note(&self, reason: &str) -> String {
        if self.display {
            format!("\n⚠ formula could not be rendered: {reason}")
        } else {
            format!(" ⚠ {reason}")
        }
    }
}

/// Where an image's destination points after it has been resolved against the
/// document being viewed. Images are only ever loaded from local files:
/// network access is deliberately not supported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageState {
    /// Not resolved yet (straight after [`render`]); never loaded.
    Unresolved,
    /// A local file to load.
    Local(std::path::PathBuf),
    /// A network destination (`http`, `https`), which is not supported.
    Remote,
    /// An unsupported destination (an empty source, or a scheme such as
    /// `data:`), with the reason to show instead of the image.
    Unsupported(String),
}

/// An image: `![alt](path)`, shown in place of the Markdown.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRef {
    /// The destination as written in Markdown (a path or a URL), kept for the
    /// placeholder and the tooltip.
    pub src: String,
    /// The alt text, shown when the image cannot be displayed.
    pub alt: String,
    /// The loaded image, filled in by [`graphics::render_document`] or the
    /// GUI's worker pool; `None` straight after [`render`].
    pub image: Option<Rendered>,
    /// Where `src` points.
    pub state: ImageState,
    /// The destination of the link the image is part of, if any (`[![alt](src)](dest)`).
    /// Only used by the GUI to make the picture clickable; it does not affect
    /// rendering.
    pub link: Option<String>,
}

impl ImageRef {
    /// Creates a not-yet-resolved image, not inside a link.
    pub fn new(src: &str, alt: &str) -> Self {
        ImageRef {
            src: src.to_string(),
            alt: alt.to_string(),
            image: None,
            state: ImageState::Unresolved,
            link: None,
        }
    }

    /// Why the image is shown as its placeholder rather than drawn, or
    /// `None` when it is drawn (a local file rendered successfully): network
    /// loading is not supported, the destination is unsupported (with its
    /// reason), it was never resolved, rendering failed (with the error), or
    /// it is not rendered yet.
    pub fn failure_reason(&self) -> Option<&str> {
        match &self.state {
            ImageState::Remote => Some(NETWORK_UNSUPPORTED),
            ImageState::Unsupported(reason) => Some(reason),
            ImageState::Unresolved => Some("not resolved"),
            ImageState::Local(_) => match &self.image {
                Some(Ok(_)) => None,
                Some(Err(reason)) => Some(reason),
                None => Some("not rendered"),
            },
        }
    }

    /// The text shown in place of the image: `[image: <alt>]`, with `reason`
    /// added when there is one (`[image: <alt> — <reason>]`).
    pub fn placeholder(&self, reason: Option<&str>) -> String {
        match reason {
            Some(reason) if !reason.is_empty() => format!("[image: {} — {reason}]", self.alt),
            _ => format!("[image: {}]", self.alt),
        }
    }
}

/// Why a network image is not shown: the viewer never fetches anything.
pub const NETWORK_UNSUPPORTED: &str = "network loading is not supported";

/// One element of flowing text: a run of styled text, a formula or an image.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// Styled text.
    Text(Span),
    /// A formula.
    Math(Math),
    /// An image.
    Image(ImageRef),
}

impl Inline {
    /// The text this inline element displays: a span's text, a formula's
    /// Markdown source, or an image's alt text.
    pub fn text(&self) -> String {
        match self {
            Inline::Text(span) => span.text.clone(),
            Inline::Math(math) => math.source(),
            Inline::Image(image) => image.alt.clone(),
        }
    }
}

/// True if the inline at `index` in `inlines` is an image alone on its line:
/// only whitespace, and possibly the list marker that begins the line, share
/// it, so it can be shown on a line of its own, scaled to the window width,
/// instead of inline with text. A block quote adds no marker text, so an image
/// alone in one is standalone too.
pub fn image_is_standalone(inlines: &[Inline], index: usize) -> bool {
    let index = index.min(inlines.len());
    // Gather the text on the image's line before it. A newline ends the line;
    // another formula or image on the line means it is not alone.
    let mut prefix = String::new();
    'before: for inline in inlines[..index].iter().rev() {
        match inline {
            Inline::Text(span) => {
                for ch in span.text.chars().rev() {
                    if ch == '\n' {
                        break 'before;
                    }
                    prefix.push(ch);
                }
            }
            Inline::Math(_) | Inline::Image(_) => return false,
        }
    }
    let prefix: String = prefix.chars().rev().collect();
    if !line_prefix_is_marker(&prefix) {
        return false;
    }
    // Look forward the same way: only whitespace up to the newline (anything
    // after it is on the next line).
    'after: for inline in inlines[index.saturating_add(1).min(inlines.len())..].iter() {
        match inline {
            Inline::Text(span) => {
                for ch in span.text.chars() {
                    if ch == '\n' {
                        break 'after;
                    }
                    if !ch.is_whitespace() {
                        return false;
                    }
                }
            }
            Inline::Math(_) | Inline::Image(_) => return false,
        }
    }
    true
}

/// True if `prefix` (the text on an image's line before it) is empty or is
/// only indentation and a list marker: a bullet (`•`), an ordered number
/// (`12.`), and/or a task marker (`[x]`/`[ ]`), in any combination.
fn line_prefix_is_marker(prefix: &str) -> bool {
    let rest = prefix.trim_start();
    if rest.is_empty() {
        return true;
    }
    if let Some(after) = rest.strip_prefix('•') {
        return marker_tail_is_empty(after.trim_start());
    }
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 && rest[digits..].starts_with('.') {
        return marker_tail_is_empty(rest[digits + 1..].trim_start());
    }
    strip_task_marker(rest).is_some_and(|after| after.trim_start().is_empty())
}

/// True if `tail`, what follows a bullet or ordered marker, is empty or is a
/// task marker followed by nothing.
fn marker_tail_is_empty(tail: &str) -> bool {
    match strip_task_marker(tail) {
        Some(after) => after.trim_start().is_empty(),
        None => tail.is_empty(),
    }
}

/// Strips a leading task-list marker (`[x]` or `[ ]`) and returns the rest.
fn strip_task_marker(text: &str) -> Option<&str> {
    text.strip_prefix("[x]")
        .or_else(|| text.strip_prefix("[ ]"))
}

/// The horizontal alignment of a table column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// No alignment was given (shown left-aligned).
    None,
    /// `:---`
    Left,
    /// `:---:`
    Center,
    /// `---:`
    Right,
}

impl From<Alignment> for Align {
    /// Converts the parser's alignment into the library's own type, so the
    /// parser crate does not leak into the public API.
    fn from(alignment: Alignment) -> Self {
        match alignment {
            Alignment::None => Align::None,
            Alignment::Left => Align::Left,
            Alignment::Center => Align::Center,
            Alignment::Right => Align::Right,
        }
    }
}

/// The content of one table cell: styled inline elements.
pub type Cell = Vec<Inline>;

/// A table, with every row padded to the same number of columns.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The alignment of each column; as long as every row.
    pub alignments: Vec<Align>,
    /// The header row. Its cells additionally carry [`Style::Strong`].
    pub header: Vec<Cell>,
    /// The body rows.
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    /// The number of columns.
    pub fn columns(&self) -> usize {
        self.alignments.len()
    }
}

/// A Mermaid diagram (a fenced code block tagged `mermaid`).
#[derive(Debug, Clone, PartialEq)]
pub struct Diagram {
    /// The Mermaid source, without the fences.
    pub source: String,
    /// The rendered diagram, filled in by [`graphics::render_document`];
    /// `None` straight after [`render`].
    pub image: Option<Rendered>,
}

impl Diagram {
    /// Creates a not-yet-rendered diagram.
    pub fn new(source: &str) -> Self {
        Diagram {
            source: source.to_string(),
            image: None,
        }
    }
}

/// True if a fenced code block's info string (` ```mermaid `, possibly
/// followed by attributes) marks it as a Mermaid diagram. Case-insensitive.
pub fn is_mermaid_info(info: &str) -> bool {
    info.split(|c: char| c.is_whitespace() || c == '{' || c == ',')
        .next()
        .is_some_and(|language| language.eq_ignore_ascii_case("mermaid"))
}

/// A fenced or indented code block (other than a Mermaid diagram), shown as
/// a card with its language and a copy button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// The language named after the opening fence (` ```rust ` gives
    /// `rust`), if any; indented code blocks have none.
    pub language: Option<String>,
    /// The code exactly as written, without the final newline.
    pub text: String,
    /// How many levels of block quote and list the block is nested in; the
    /// card is indented by that many steps.
    pub indent: usize,
}

impl CodeBlock {
    /// The text the copy button puts on the clipboard: the code exactly as
    /// written, without a trailing newline.
    pub fn clipboard_text(&self) -> &str {
        &self.text
    }
}

/// The language a fenced code block's info string names: its first word
/// (up to whitespace, `{` or `,`), or `None` if there is none.
pub fn code_language(info: &str) -> Option<String> {
    info.split(|c: char| c.is_whitespace() || c == '{' || c == ',')
        .next()
        .filter(|language| !language.is_empty())
        .map(str::to_string)
}

/// One block of a rendered document.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Flowing text, including the newlines that separate it from the blocks
    /// before and after it.
    Text(Vec<Inline>),
    /// A table, shown as a grid widget on a line of its own.
    Table(Table),
    /// A Mermaid diagram, shown as a picture on a line of its own.
    Mermaid(Diagram),
    /// A code block, shown as a card on a line of its own.
    Code(CodeBlock),
}

/// The colour of link text, as `#rrggbb`.
pub const LINK_COLOR: &str = "#3584e4";

/// The colour of de-emphasised text (quotes, image placeholders, rules).
pub const MUTED_COLOR: &str = "#808080";

/// The background colour of inline code; drawn at [`CODE_BACKGROUND_ALPHA`]
/// so it works on light and dark backgrounds.
pub const CODE_BACKGROUND: &str = "#808080";

/// The opacity of the inline code background, as a Pango percentage.
pub const CODE_BACKGROUND_ALPHA: &str = "15%";

/// Escapes `text` for use inside Pango markup.
pub fn escape_markup(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\'' => escaped.push_str("&#39;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

/// Converts inline elements into Pango markup, for widgets that show text
/// with a label rather than a text buffer (table cells).
///
/// Each span becomes one `<span>` element carrying the attributes of all its
/// styles; unstyled spans are emitted as escaped text. Styles that only make
/// sense for whole blocks (headings, quotes, code blocks, rules) get the
/// closest inline equivalent.
pub fn pango_markup(inlines: &[Inline]) -> String {
    let mut markup = String::new();
    for inline in inlines {
        let span = match inline {
            Inline::Text(span) => span.clone(),
            // A label cannot show the rendered formula; show its source.
            Inline::Math(math) => Span {
                text: math.source(),
                styles: vec![Style::Code],
                link: None,
            },
            // A label cannot show the image; show its placeholder.
            Inline::Image(image) => Span {
                text: image.placeholder(None),
                styles: vec![Style::Image],
                link: None,
            },
        };
        let text = escape_markup(&span.text);
        let attributes: Vec<String> = span.styles.iter().map(|s| markup_attributes(*s)).collect();
        if attributes.is_empty() {
            markup.push_str(&text);
        } else {
            markup.push_str(&format!("<span {}>{text}</span>", attributes.join(" ")));
        }
    }
    markup
}

/// A run of label text that shares the same styles, addressed by byte
/// offsets into the label's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledRun {
    /// The byte range into the label's text.
    pub range: std::ops::Range<usize>,
    /// The styles that apply to the whole run.
    pub styles: Vec<Style>,
}

/// A link inside a label's text: a byte range into the text and the
/// destination to open when it is clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelLink {
    /// The byte range into the label's text.
    pub range: std::ops::Range<usize>,
    /// The link destination.
    pub dest: String,
}

/// The plain text of a set of inlines, plus the style runs needed to render
/// it with Pango attributes (instead of markup).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelText {
    /// The text to display (and to search).
    pub text: String,
    /// The style runs over `text`.
    pub runs: Vec<StyledRun>,
    /// The links over `text`, for click handling.
    pub links: Vec<LabelLink>,
}

/// Flattens `inlines` into plain text plus style runs, for a label styled
/// with Pango attributes rather than markup. A formula is shown as its
/// source in code style, like [`pango_markup`].
pub fn label_text(inlines: &[Inline]) -> LabelText {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut links = Vec::new();
    for inline in inlines {
        let (span_text, styles, link) = match inline {
            Inline::Text(span) => (span.text.clone(), span.styles.clone(), span.link.clone()),
            Inline::Math(math) => (math.source(), vec![Style::Code], None),
            // A label cannot show the image; show its placeholder with the
            // reason, keeping any link so the placeholder stays clickable.
            Inline::Image(image) => (
                image.placeholder(image.failure_reason()),
                vec![Style::Image],
                image.link.clone(),
            ),
        };
        let start = text.len();
        text.push_str(&span_text);
        let end = text.len();
        if !styles.is_empty() && start < end {
            runs.push(StyledRun {
                range: start..end,
                styles,
            });
        }
        if let Some(dest) = link {
            if start < end {
                links.push(LabelLink {
                    range: start..end,
                    dest,
                });
            }
        }
    }
    LabelText { text, runs, links }
}

/// The Pango markup attributes implementing `style`.
fn markup_attributes(style: Style) -> String {
    match style {
        Style::Heading(_) | Style::Strong => "weight=\"bold\"".to_string(),
        Style::Emphasis => "style=\"italic\"".to_string(),
        Style::Strikethrough => "strikethrough=\"true\"".to_string(),
        Style::Code | Style::CodeBlock => {
            format!(
                "font_family=\"monospace\" background=\"{CODE_BACKGROUND}\" \
                 bgalpha=\"{CODE_BACKGROUND_ALPHA}\""
            )
        }
        Style::Quote | Style::Image => format!("style=\"italic\" foreground=\"{MUTED_COLOR}\""),
        Style::Link => format!("underline=\"single\" foreground=\"{LINK_COLOR}\""),
        Style::Rule => format!("foreground=\"{MUTED_COLOR}\""),
    }
}

/// The largest file the viewer reads: a document, an image, or an image an
/// SVG refers to. Far beyond any real Markdown file or picture, and small
/// enough that reading one cannot exhaust memory.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Reads the file at `path`, refusing anything that is not a regular file
/// (a FIFO would block the reader forever, a device like `/dev/zero` never
/// ends), a file on a kernel file system (see [`kernel_file_system`]) and
/// anything larger than `limit` bytes. The type and size are checked before
/// the file is opened and again on the opened file, and at most `limit + 1`
/// bytes are read, so a file growing meanwhile is refused too. Errors are
/// `InvalidInput` with a message saying why.
pub fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = open_checked(path, limit)?;
    if let Some(name) = kernel_file_system(&file) {
        return Err(refused(format!("file is on a kernel file system ({name})")));
    }
    read_open(file, limit)
}

/// An `InvalidInput` error saying why a file is refused.
fn refused(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// The "file too large" error for a file of `size` bytes over `limit`.
fn too_large(size: u64, limit: u64) -> io::Error {
    refused(format!(
        "file too large ({}, limit {})",
        size_text(size),
        size_text(limit)
    ))
}

/// Opens `path` for [`read_limited`] after checking that it is a regular
/// file of at most `limit` bytes, then checks the opened file again (the
/// path may have been replaced in between).
fn open_checked(path: &Path, limit: u64) -> io::Result<fs::File> {
    let check = |metadata: &fs::Metadata| {
        if !metadata.is_file() {
            return Err(refused("not a regular file".to_string()));
        }
        if metadata.len() > limit {
            return Err(too_large(metadata.len(), limit));
        }
        Ok(())
    };
    check(&fs::metadata(path)?)?;
    let file = open_nonblocking(path)?;
    check(&file.metadata()?)?;
    Ok(file)
}

/// Reads the opened `file`, at most `limit` bytes (reading one more to tell
/// whether it holds more than it said).
fn read_open(file: fs::File, limit: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let size = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(usize::try_from(size.min(limit)).unwrap_or(0));
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(too_large(bytes.len() as u64, limit));
    }
    Ok(bytes)
}

/// The name of the kernel file system the opened `file` is on, or `None`
/// for an ordinary one. Files there (`/proc`, `/sys`, debugfs, ...) report
/// a size of 0 but can read without end (`/proc/self/pagemap`) or describe
/// the running system (`/proc/self/environ`); no document or picture has a
/// reason to be there. Checked on the opened file, so the path cannot be
/// swapped after the check.
pub fn kernel_file_system(file: &fs::File) -> Option<&'static str> {
    kernel_file_system_of(file)
}

/// [`kernel_file_system`] on Linux: by file system magic number (see
/// `statfs(2)`).
#[cfg(target_os = "linux")]
fn kernel_file_system_of(file: &fs::File) -> Option<&'static str> {
    let stat = rustix::fs::fstatfs(file).ok()?;
    // The type is a signed kernel long; the magic numbers are 32-bit.
    linux_kernel_file_system(stat.f_type as u64 & 0xffff_ffff)
}

/// The name of the Linux kernel file system with the `statfs` magic number
/// `magic`, `None` for any other file system.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_kernel_file_system(magic: u64) -> Option<&'static str> {
    match magic {
        0x9fa0 => Some("proc"),
        0x6265_6572 => Some("sysfs"),
        0x6462_6720 => Some("debugfs"),
        0x7472_6163 => Some("tracefs"),
        0x7363_6673 => Some("securityfs"),
        0x6367_7270 => Some("cgroup2"),
        0x0027_e0eb => Some("cgroup"),
        0x6265_6570 => Some("configfs"),
        0xcafe_4a11 => Some("bpf"),
        0xde5e_81e4 => Some("efivarfs"),
        0x6165_676c => Some("pstore"),
        0x1cd1 => Some("devpts"),
        _ => None,
    }
}

/// [`kernel_file_system`] on FreeBSD: by file system type name.
#[cfg(target_os = "freebsd")]
fn kernel_file_system_of(file: &fs::File) -> Option<&'static str> {
    let stat = rustix::fs::fstatfs(file).ok()?;
    let name: Vec<u8> = stat
        .f_fstypename
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    ["procfs", "linprocfs", "linsysfs", "devfs", "fdescfs"]
        .into_iter()
        .find(|known| known.as_bytes() == name.as_slice())
}

/// [`kernel_file_system`] elsewhere: not known, nothing is refused.
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
fn kernel_file_system_of(_file: &fs::File) -> Option<&'static str> {
    None
}

/// Reads at most the first `len` bytes of the regular file at `path`
/// (enough to tell its type from its content), without blocking on a FIFO;
/// anything but a regular file is refused like [`read_limited`] does.
pub fn read_head(path: &Path, len: usize) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let file = open_nonblocking(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut head = Vec::with_capacity(len);
    file.take(len as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// Opens `path` for reading without blocking: opening a FIFO with no writer
/// would otherwise wait forever (the flag has no effect on reading regular
/// files, the only kind read further).
fn open_nonblocking(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}

/// A byte count for messages: whole MiB from 1 MiB up, bytes below.
fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

/// Reads the document at `path` into a string.
///
/// The file is only ever opened for reading. Fails if the file cannot be
/// read, is not a regular file, is larger than [`MAX_FILE_BYTES`] (see
/// [`read_limited`]) or is not valid UTF-8 (`InvalidData`).
pub fn read_document(path: &Path) -> io::Result<String> {
    let bytes = read_limited(path, MAX_FILE_BYTES)?;
    String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}

/// Reads the document at `path` and renders it, ready for display.
///
/// Image destinations are resolved against `path` (see [`resolve_images`]).
pub fn open_document(path: &Path) -> io::Result<Vec<Block>> {
    let text = read_document(path)?;
    let mut blocks = render(&text);
    resolve_images(&mut blocks, path);
    Ok(blocks)
}

/// Resolves every image destination in `blocks` against the document at
/// `document`, so each one knows whether it is a local file, a network
/// destination (not supported) or an unsupported scheme. Called after
/// [`render`], which has no document path, and before the images are loaded.
pub fn resolve_images(blocks: &mut [Block], document: &Path) {
    for block in blocks {
        match block {
            Block::Text(inlines) => resolve_images_in(inlines, document),
            Block::Table(table) => {
                for cell in table
                    .header
                    .iter_mut()
                    .chain(table.rows.iter_mut().flatten())
                {
                    resolve_images_in(cell, document);
                }
            }
            Block::Mermaid(_) | Block::Code(_) => {}
        }
    }
}

/// Resolves the image destinations among `inlines` (see [`resolve_images`]).
fn resolve_images_in(inlines: &mut [Inline], document: &Path) {
    for inline in inlines {
        if let Inline::Image(image) = inline {
            image.state = links::resolve_image(document, &image.src);
        }
    }
}

/// Builds the user-facing message for a document that could not be opened.
/// The path is shown with its hidden characters written out
/// ([`hidden::display_safe`]).
pub fn error_message(path: &Path, error: &io::Error) -> String {
    format!(
        "Cannot open {}: {}",
        hidden::display_safe(&path.display().to_string()),
        error
    )
}

/// Returns the window title for a document at `path`: the file name followed
/// by the application name, or just the application name if the path has no
/// file name component. Hidden characters in the name (bidirectional
/// controls, newlines, ...) are written out ([`hidden::display_safe`]), so a
/// crafted name cannot disguise itself in the title.
pub fn window_title(path: &Path) -> String {
    match path.file_name() {
        Some(name) => format!(
            "{} — {}",
            hidden::display_safe(&name.to_string_lossy()),
            APP_NAME
        ),
        None => APP_NAME.to_string(),
    }
}

/// Renders Markdown `source` into a list of blocks.
///
/// Never fails: anything the renderer does not specifically understand (raw
/// HTML, for instance) is shown as plain text rather than dropped. Blocks are
/// separated by a blank line, list items by a single newline, and adjacent
/// text with identical styles is merged into one span. See the "Rendering
/// model" section of `NOTES.md` for the full set of rules. A UTF-8
/// byte-order mark at the start is skipped (Markdown would otherwise see the
/// first line as starting with an invisible character, not a heading, list
/// or fence).
pub fn render(source: &str) -> Vec<Block> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let mut renderer = Renderer::default();
    for event in Parser::new_ext(source, options) {
        renderer.event(event);
    }
    limit_blocks(renderer.blocks)
}

/// The most cells a table may have to be shown as a grid; every cell is a
/// widget built on the GUI thread, so a crafted table of a million cells
/// would freeze the window. A larger table is shown as text instead (see
/// [`limit_blocks`]).
pub const MAX_TABLE_CELLS: usize = 10_000;

/// The most table cells a whole document may show as grids; tables after
/// that are shown as text.
pub const MAX_DOCUMENT_CELLS: usize = 100_000;

/// The most bytes of code one code card may hold (the card is a single
/// label, laid out at once); larger code is shown as text instead.
pub const MAX_CODE_CARD_BYTES: usize = 1024 * 1024;

/// The most code cards a document may have; later code blocks are shown
/// as text.
pub const MAX_CODE_CARDS: usize = 10_000;

/// Replaces the tables and code blocks that would be too costly to build
/// as widgets (over [`MAX_TABLE_CELLS`], [`MAX_DOCUMENT_CELLS`],
/// [`MAX_CODE_CARD_BYTES`] or [`MAX_CODE_CARDS`]) with text in code style
/// and a note saying why, and merges the text blocks that then follow each
/// other. The text view handles a lot of text far better than as many
/// widgets. A table's cells become one line per row, separated by ` | `;
/// code keeps its hidden characters written out, as on a card, but has no
/// copy button.
fn limit_blocks(blocks: Vec<Block>) -> Vec<Block> {
    let mut cells = 0;
    let mut cards = 0;
    let mut limited: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        let replacement = match &block {
            Block::Table(table) => {
                let count = table.columns() * (table.rows.len() + 1);
                if count > MAX_TABLE_CELLS || cells + count > MAX_DOCUMENT_CELLS {
                    let note = if count > MAX_TABLE_CELLS {
                        format!(
                            "table too large to lay out ({count} cells, limit {MAX_TABLE_CELLS})"
                        )
                    } else {
                        format!(
                            "too many table cells in this document (limit {MAX_DOCUMENT_CELLS})"
                        )
                    };
                    Some((table_as_text(table), note))
                } else {
                    cells += count;
                    None
                }
            }
            Block::Code(code) => {
                if code.text.len() > MAX_CODE_CARD_BYTES || cards >= MAX_CODE_CARDS {
                    let note = if code.text.len() > MAX_CODE_CARD_BYTES {
                        format!(
                            "code too large for a card ({}, limit {}); no copy button",
                            size_text(code.text.len() as u64),
                            size_text(MAX_CODE_CARD_BYTES as u64)
                        )
                    } else {
                        format!("too many code blocks in this document (limit {MAX_CODE_CARDS}); no copy button")
                    };
                    Some((hidden::code_display(&code.text), note))
                } else {
                    cards += 1;
                    None
                }
            }
            Block::Text(_) | Block::Mermaid(_) => None,
        };
        let block = match replacement {
            None => block,
            Some((text, note)) => Block::Text(vec![
                Inline::Text(Span {
                    text,
                    styles: vec![Style::CodeBlock],
                    link: None,
                }),
                Inline::Text(Span {
                    text: format!("\n⚠ {note}"),
                    styles: vec![Style::Image],
                    link: None,
                }),
            ]),
        };
        match (limited.last_mut(), block) {
            (Some(Block::Text(previous)), Block::Text(inlines)) => {
                for inline in inlines {
                    match inline {
                        Inline::Text(span) => {
                            push_inline(previous, &span.text, span.styles, span.link)
                        }
                        other => previous.push(other),
                    }
                }
            }
            (_, block) => limited.push(block),
        }
    }
    limited
}

/// A table as text: one line per row (the header first), its cells' text
/// separated by ` | `.
fn table_as_text(table: &Table) -> String {
    std::iter::once(&table.header)
        .chain(&table.rows)
        .map(|row| {
            row.iter()
                .map(|cell| label_text(cell).text)
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A table being collected cell by cell until its end tag arrives.
#[derive(Debug, Default)]
struct TableBuilder {
    /// The alignment of each column, as parsed.
    alignments: Vec<Align>,
    /// The header row's cells.
    header: Vec<Cell>,
    /// The body rows' cells.
    rows: Vec<Vec<Cell>>,
    /// The cells of the row currently being collected.
    current_row: Vec<Cell>,
    /// The cell currently being collected, if inside a cell.
    current_cell: Option<Cell>,
    /// True while the header row is being collected.
    in_head: bool,
}

impl TableBuilder {
    /// Finishes the table, padding the alignments and every row to the
    /// widest row's column count.
    fn finish(self) -> Table {
        let columns = self
            .rows
            .iter()
            .map(Vec::len)
            .chain([self.header.len(), self.alignments.len()])
            .max()
            .unwrap_or(0);
        let pad = |mut row: Vec<Cell>| {
            row.resize_with(columns, Vec::new);
            row
        };
        let mut alignments = self.alignments;
        alignments.resize(columns, Align::None);
        Table {
            alignments,
            header: pad(self.header),
            rows: self.rows.into_iter().map(pad).collect(),
        }
    }
}

/// A block whose text is buffered until its end tag, so the trailing newline
/// the parser includes can be trimmed.
#[derive(Debug)]
struct BufferedBlock {
    /// The text collected so far.
    text: String,
    /// The styles applied to the whole block.
    styles: Vec<Style>,
    /// What the block becomes when it ends.
    kind: BufferedKind,
}

/// What a [`BufferedBlock`] turns into.
#[derive(Debug, PartialEq)]
enum BufferedKind {
    /// Text with the block's styles (raw HTML blocks).
    Text,
    /// A Mermaid diagram (` ```mermaid `).
    Mermaid,
    /// A code block card, with its language and nesting depth.
    Code(Option<String>, usize),
}

/// The state of an in-progress rendering of one document.
#[derive(Debug, Default)]
struct Renderer {
    /// The output produced so far.
    blocks: Vec<Block>,
    /// Styles currently in effect, innermost last.
    style_stack: Vec<Style>,
    /// One entry per open list: the next item number for ordered lists, or
    /// `None` for unordered lists.
    lists: Vec<Option<u64>>,
    /// True right after a list item's marker was written, so the item's first
    /// block continues on the marker's line instead of starting a new one.
    item_fresh: bool,
    /// The table being collected, if inside one.
    table: Option<TableBuilder>,
    /// The code or HTML block being collected, if inside one.
    block: Option<BufferedBlock>,
    /// The destination of the link being rendered and whether any of its text
    /// has been written yet, if inside a link.
    link: Option<(String, bool)>,
    /// The destination and alt text collected so far, if inside an image.
    image: Option<(String, String)>,
    /// True right after display math, so the text that follows starts on a
    /// new line.
    after_display: bool,
}

impl Renderer {
    /// Handles one parser event.
    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            // Inline code shows its hidden characters written out, so a
            // bidirectional control in it cannot reorder the line.
            Event::Code(text) => {
                self.style_stack.push(Style::Code);
                self.text(&hidden::code_display(&text));
                self.style_stack.pop();
            }
            Event::Html(text) | Event::InlineHtml(text) => self.text(&text),
            Event::InlineMath(tex) => self.math(&tex, false),
            Event::DisplayMath(tex) => self.math(&tex, true),
            Event::FootnoteReference(label) => self.text(&format!("[^{label}]")),
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.block_break();
                self.style_stack.push(Style::Rule);
                self.text(RULE_TEXT);
                self.style_stack.pop();
            }
            Event::TaskListMarker(checked) => self.text(if checked { "[x] " } else { "[ ] " }),
        }
    }

    /// Handles the start of a block or inline element.
    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.block_break(),
            Tag::Heading { level, .. } => {
                self.block_break();
                self.style_stack.push(Style::Heading(level as u8));
            }
            Tag::BlockQuote(_) => {
                self.block_break();
                self.style_stack.push(Style::Quote);
            }
            Tag::CodeBlock(kind) => {
                let kind = match &kind {
                    CodeBlockKind::Fenced(info) if is_mermaid_info(info) => BufferedKind::Mermaid,
                    CodeBlockKind::Fenced(info) => {
                        BufferedKind::Code(code_language(info), self.nesting())
                    }
                    CodeBlockKind::Indented => BufferedKind::Code(None, self.nesting()),
                };
                if matches!(kind, BufferedKind::Code(..)) {
                    self.card_break();
                } else {
                    self.block_break();
                }
                self.block = Some(BufferedBlock {
                    text: String::new(),
                    styles: Vec::new(),
                    kind,
                });
            }
            Tag::HtmlBlock => {
                self.block_break();
                self.block = Some(BufferedBlock {
                    text: String::new(),
                    styles: self.current_styles(),
                    kind: BufferedKind::Text,
                });
            }
            Tag::List(first) => {
                if self.lists.is_empty() {
                    self.block_break();
                }
                self.lists.push(first);
            }
            Tag::Item => self.start_item(),
            Tag::Table(alignments) => {
                self.block_break();
                self.table = Some(TableBuilder {
                    alignments: alignments.into_iter().map(Align::from).collect(),
                    ..TableBuilder::default()
                });
            }
            Tag::TableHead => {
                if let Some(table) = self.table.as_mut() {
                    table.in_head = true;
                }
            }
            Tag::TableRow => {}
            Tag::TableCell => {
                if let Some(table) = self.table.as_mut() {
                    table.current_cell = Some(Vec::new());
                }
            }
            Tag::Emphasis => self.style_stack.push(Style::Emphasis),
            Tag::Strong => self.style_stack.push(Style::Strong),
            Tag::Strikethrough => self.style_stack.push(Style::Strikethrough),
            Tag::Link { dest_url, .. } => {
                self.style_stack.push(Style::Link);
                self.link = Some((dest_url.to_string(), false));
            }
            Tag::Image { dest_url, .. } => {
                self.image = Some((dest_url.to_string(), String::new()));
            }
            // Extensions that are not enabled; their content still arrives as
            // ordinary events and is shown as text.
            _ => {}
        }
    }

    /// Handles the end of a block or inline element.
    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough => {
                self.style_stack.pop();
            }
            TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                if let Some(block) = self.block.take() {
                    let text = block.text.strip_suffix('\n').unwrap_or(&block.text);
                    match block.kind {
                        BufferedKind::Mermaid => {
                            self.blocks.push(Block::Mermaid(Diagram::new(text)));
                        }
                        BufferedKind::Code(language, indent) => {
                            self.blocks.push(Block::Code(CodeBlock {
                                language,
                                text: text.to_string(),
                                indent,
                            }));
                        }
                        BufferedKind::Text => self.push(text, block.styles),
                    }
                }
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::Item => self.item_fresh = false,
            TagEnd::TableCell => {
                if let Some(table) = self.table.as_mut() {
                    let cell = table.current_cell.take().unwrap_or_default();
                    table.current_row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = self.table.as_mut() {
                    table.header = std::mem::take(&mut table.current_row);
                    table.in_head = false;
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = self.table.as_mut() {
                    let row = std::mem::take(&mut table.current_row);
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.blocks.push(Block::Table(table.finish()));
                }
            }
            TagEnd::Link => {
                let link = self.link.take();
                if let Some((dest, has_text)) = link {
                    if !has_text {
                        // Show the destination itself, still carrying the
                        // link so it stays clickable.
                        self.link = Some((dest.clone(), true));
                        self.text(&dest);
                        self.link = None;
                    }
                }
                self.style_stack.pop();
            }
            TagEnd::Image => {
                if let Some((src, alt)) = self.image.take() {
                    // An image is content: a link whose only content it is
                    // must not show its bare destination. Keep the link on the
                    // image so the picture stays clickable.
                    let link = self.link.as_ref().map(|(dest, _)| dest.clone());
                    if let Some((_, has_text)) = self.link.as_mut() {
                        *has_text = true;
                    }
                    let mut image = ImageRef::new(&src, &alt);
                    image.link = link;
                    let image = Inline::Image(image);
                    if let Some(cell) = self.table.as_mut().and_then(|t| t.current_cell.as_mut()) {
                        cell.push(image);
                    } else {
                        self.push_inline_element(image);
                    }
                }
            }
            _ => {}
        }
    }

    /// Writes a list item's indentation and marker on a new line.
    fn start_item(&mut self) {
        self.ensure_newlines(1);
        let depth = self.lists.len().saturating_sub(1);
        let marker = match self.lists.last_mut() {
            Some(Some(number)) => {
                let marker = format!("{number}. ");
                *number += 1;
                marker
            }
            _ => "• ".to_string(),
        };
        let indent = "    ".repeat(depth.min(MAX_LIST_INDENT));
        self.push(&format!("{indent}{marker}"), Vec::new());
        self.item_fresh = true;
    }

    /// Routes text to the buffered block or to the output (which may be the
    /// current table cell), with the styles currently in effect.
    ///
    /// Any non-empty text written while inside a link (wherever it is routed)
    /// marks the link as having text, so its destination is not shown.
    fn text(&mut self, text: &str) {
        // Alt text is collected for the image instead of being written out.
        if let Some((_, alt)) = self.image.as_mut() {
            alt.push_str(text);
            if let Some((_, has_text)) = self.link.as_mut() {
                if !text.is_empty() {
                    *has_text = true;
                }
            }
            return;
        }
        if let Some((_, has_text)) = self.link.as_mut() {
            if !text.is_empty() {
                *has_text = true;
            }
        }
        if let Some(block) = self.block.as_mut() {
            block.text.push_str(text);
            return;
        }
        let styles = self.current_styles();
        self.push(text, styles);
    }

    /// Writes a formula. Display math outside a table cell gets a line of its
    /// own; inside a cell it stays inline (a cell is a single line of text).
    fn math(&mut self, tex: &str, display: bool) {
        if let Some((_, has_text)) = self.link.as_mut() {
            *has_text = true;
        }
        let math = Inline::Math(Math::new(tex, display));
        if let Some(cell) = self.table.as_mut().and_then(|t| t.current_cell.as_mut()) {
            cell.push(math);
            return;
        }
        if display && !self.blocks.is_empty() && trailing_newlines(&self.blocks) == 0 {
            self.push("\n", Vec::new());
        }
        self.push_inline_element(math);
        self.after_display = display;
    }

    /// Separates the block about to start from whatever came before it.
    ///
    /// The first block of a list item continues on the marker's line; any
    /// other block inside a list starts on a new line; everything else is
    /// separated by one blank line. Nothing is written before the first block
    /// of the document.
    fn block_break(&mut self) {
        if self.item_fresh {
            self.item_fresh = false;
        } else if !self.lists.is_empty() {
            self.ensure_newlines(1);
            let indent = "    ".repeat(self.lists.len().min(MAX_LIST_INDENT));
            self.push(&indent, Vec::new());
        } else {
            self.ensure_newlines(2);
        }
    }

    /// Separates a code card from whatever came before it: it always starts
    /// on a line of its own (also as the first block of a list item, rather
    /// than after the item's marker), with a blank line before it outside
    /// lists.
    fn card_break(&mut self) {
        self.item_fresh = false;
        self.ensure_newlines(if self.lists.is_empty() { 2 } else { 1 });
    }

    /// How many block quotes and lists are open around the current block.
    fn nesting(&self) -> usize {
        let quotes = self
            .style_stack
            .iter()
            .filter(|style| **style == Style::Quote)
            .count();
        (quotes + self.lists.len()).min(MAX_LIST_INDENT)
    }

    /// Makes the output end with at least `count` newlines, unless the output
    /// is still empty.
    fn ensure_newlines(&mut self, count: usize) {
        if self.blocks.is_empty() {
            return;
        }
        let have = trailing_newlines(&self.blocks);
        if have < count {
            self.push(&"\n".repeat(count - have), Vec::new());
        }
    }

    /// The styles currently in effect, sorted and deduplicated. Inside a
    /// table's header row this includes [`Style::Strong`].
    fn current_styles(&self) -> Vec<Style> {
        let mut styles = self.style_stack.clone();
        if self.table.as_ref().is_some_and(|table| table.in_head) {
            styles.push(Style::Strong);
        }
        normalize(&mut styles);
        styles
    }

    /// Appends `text` with `styles` to the current table cell if inside one,
    /// otherwise to the trailing text block (starting a new one if the last
    /// block is not text). Empty text is ignored.
    fn push(&mut self, text: &str, styles: Vec<Style>) {
        if text.is_empty() {
            return;
        }
        let link = self.link.as_ref().map(|(dest, _)| dest.clone());
        if let Some(cell) = self.table.as_mut().and_then(|t| t.current_cell.as_mut()) {
            push_inline(cell, text, styles, link);
            return;
        }
        let owned;
        let mut text = text;
        if std::mem::take(&mut self.after_display) && !text.starts_with('\n') {
            owned = format!("\n{text}");
            text = &owned;
        }
        if let Some(inlines) = self.text_block() {
            push_inline(inlines, text, styles, link);
        }
    }

    /// Appends a non-text inline element (a formula) to the trailing text
    /// block, starting a new one if needed.
    fn push_inline_element(&mut self, inline: Inline) {
        if let Some(inlines) = self.text_block() {
            inlines.push(inline);
        }
    }

    /// The trailing text block, created if the last block is not text.
    fn text_block(&mut self) -> Option<&mut Vec<Inline>> {
        if !matches!(self.blocks.last(), Some(Block::Text(_))) {
            self.blocks.push(Block::Text(Vec::new()));
        }
        match self.blocks.last_mut() {
            Some(Block::Text(inlines)) => Some(inlines),
            _ => None,
        }
    }
}

/// Appends `text` with `styles` to `inlines`, merging it into the last
/// element when that is text with identical styles and link destination.
fn push_inline(inlines: &mut Vec<Inline>, text: &str, styles: Vec<Style>, link: Option<String>) {
    if let Some(Inline::Text(last)) = inlines.last_mut() {
        if last.styles == styles && last.link == link {
            last.text.push_str(text);
            return;
        }
    }
    inlines.push(Inline::Text(Span {
        text: text.to_string(),
        styles,
        link,
    }));
}

/// Sorts and deduplicates a style list so equal sets compare equal.
fn normalize(styles: &mut Vec<Style>) {
    styles.sort();
    styles.dedup();
}

/// Counts the newlines at the very end of the rendered output, looking back
/// across span boundaries. A trailing non-text block (a table or diagram) or
/// formula
/// counts as content, i.e. ends the count.
fn trailing_newlines(blocks: &[Block]) -> usize {
    let Some(Block::Text(inlines)) = blocks.last() else {
        return 0;
    };
    let mut count = 0;
    for inline in inlines.iter().rev() {
        let Inline::Text(span) = inline else {
            return count;
        };
        for c in span.text.chars().rev() {
            if c == '\n' {
                count += 1;
            } else {
                return count;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opening without blocking returns at once even for a FIFO with no
    /// writer (which a plain open would wait on forever), and the opened
    /// file is seen to be no regular file; a regular file opens normally.
    #[test]
    fn open_nonblocking_does_not_wait_for_a_fifo() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let opened = open_nonblocking(&fifo).unwrap();
        assert!(!opened.metadata().unwrap().is_file());
        let file = dir.path().join("file");
        fs::write(&file, "x").unwrap();
        assert!(open_nonblocking(&file)
            .unwrap()
            .metadata()
            .unwrap()
            .is_file());
    }

    /// A file that holds more than its size said when it was checked (as
    /// if it grew meanwhile) is still refused: at most `limit + 1` bytes
    /// are read. Linux `/proc` files report size 0 but have content, which
    /// stands in for a file growing after the check (`read_limited` itself
    /// refuses them, so the reading step is tested on its own).
    #[test]
    #[cfg(target_os = "linux")]
    fn read_open_refuses_a_file_that_grew() {
        let path = Path::new("/proc/self/status");
        let file = || open_checked(path, 10).unwrap();
        assert_eq!(file().metadata().unwrap().len(), 0);
        let error = read_open(file(), 10).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "file too large (11 bytes, limit 10 bytes)"
        );
        assert!(!read_open(file(), MAX_FILE_BYTES).unwrap().is_empty());
    }

    /// Every Linux kernel file system refused is known by its magic number;
    /// ordinary ones (ext4, tmpfs, btrfs) are not refused.
    #[test]
    fn linux_kernel_file_systems() {
        for (magic, name) in [
            (0x9fa0, "proc"),
            (0x6265_6572, "sysfs"),
            (0x6462_6720, "debugfs"),
            (0x7472_6163, "tracefs"),
            (0x7363_6673, "securityfs"),
            (0x6367_7270, "cgroup2"),
            (0x0027_e0eb, "cgroup"),
            (0x6265_6570, "configfs"),
            (0xcafe_4a11, "bpf"),
            (0xde5e_81e4, "efivarfs"),
            (0x6165_676c, "pstore"),
            (0x1cd1, "devpts"),
        ] {
            assert_eq!(linux_kernel_file_system(magic), Some(name));
        }
        for ordinary in [0xef53, 0x0102_1994, 0x9123_683e] {
            assert_eq!(linux_kernel_file_system(ordinary), None);
        }
    }

    /// Sizes in messages are bytes below 1 MiB, whole MiB above.
    #[test]
    fn size_text_units() {
        assert_eq!(size_text(0), "0 bytes");
        assert_eq!(size_text(1024 * 1024 - 1), "1048575 bytes");
        assert_eq!(size_text(1024 * 1024), "1 MiB");
        assert_eq!(size_text(MAX_FILE_BYTES), "64 MiB");
    }

    /// Builds a text block of unstyled spans, for brevity.
    fn text_block(parts: &[&str]) -> Block {
        Block::Text(
            parts
                .iter()
                .map(|text| {
                    Inline::Text(Span {
                        text: text.to_string(),
                        styles: Vec::new(),
                        link: None,
                    })
                })
                .collect(),
        )
    }

    /// An empty table, for blocks that are not text.
    fn empty_table() -> Block {
        Block::Table(Table {
            alignments: Vec::new(),
            header: Vec::new(),
            rows: Vec::new(),
        })
    }

    /// `trailing_newlines` counts newlines across span boundaries, stops at
    /// the first other character, and treats a trailing table as content.
    #[test]
    fn trailing_newlines_spans_boundaries() {
        assert_eq!(trailing_newlines(&[]), 0);
        assert_eq!(trailing_newlines(&[text_block(&["a"])]), 0);
        assert_eq!(trailing_newlines(&[text_block(&["a\n", "\n"])]), 2);
        assert_eq!(trailing_newlines(&[text_block(&["\n", "\n\n"])]), 3);
        assert_eq!(trailing_newlines(&[text_block(&["a\nb"])]), 0);
        assert_eq!(trailing_newlines(&[text_block(&["\n"]), empty_table()]), 0);
        let mut with_math = vec![text_block(&["\n"])];
        if let Block::Text(inlines) = &mut with_math[0] {
            inlines.push(Inline::Math(Math::new("x", false)));
            push_inline(inlines, "\n", Vec::new(), None);
        }
        assert_eq!(trailing_newlines(&with_math), 1);
    }

    /// `normalize` sorts and deduplicates so equal style sets compare equal.
    #[test]
    fn normalize_sorts_and_dedups() {
        let mut styles = vec![Style::Strong, Style::Emphasis, Style::Strong];
        normalize(&mut styles);
        assert_eq!(styles, vec![Style::Emphasis, Style::Strong]);
    }

    /// `push_inline` merges text with identical styles and starts a new
    /// element when the styles differ.
    #[test]
    fn push_inline_merges_equal_styles() {
        let mut inlines = Vec::new();
        push_inline(&mut inlines, "a", Vec::new(), None);
        push_inline(&mut inlines, "b", Vec::new(), None);
        push_inline(&mut inlines, "c", vec![Style::Strong], None);
        assert_eq!(inlines.len(), 2);
        assert_eq!(inlines[0].text(), "ab");
        assert_eq!(inlines[1].text(), "c");
    }

    /// `TableBuilder::finish` pads the alignments, the header and short rows
    /// to the widest row.
    #[test]
    fn table_builder_pads_rows() {
        let cell = |text: &str| {
            vec![Inline::Text(Span {
                text: text.to_string(),
                styles: Vec::new(),
                link: None,
            })]
        };
        let builder = TableBuilder {
            alignments: vec![Align::Right],
            header: vec![cell("h")],
            rows: vec![vec![cell("a"), cell("b"), cell("c")], vec![]],
            ..TableBuilder::default()
        };
        let table = builder.finish();
        assert_eq!(table.columns(), 3);
        assert_eq!(
            table.alignments,
            vec![Align::Right, Align::None, Align::None]
        );
        assert_eq!(table.header.len(), 3);
        assert!(table.rows.iter().all(|row| row.len() == 3));
        assert!(table.rows[1].iter().all(Vec::is_empty));
    }

    /// A table with no cells at all finishes as a zero-column table.
    #[test]
    fn table_builder_empty() {
        let table = TableBuilder::default().finish();
        assert_eq!(table.columns(), 0);
        assert!(table.header.is_empty());
    }

    /// The parser's alignments map one-to-one onto [`Align`].
    #[test]
    fn align_from_parser() {
        assert_eq!(Align::from(Alignment::None), Align::None);
        assert_eq!(Align::from(Alignment::Left), Align::Left);
        assert_eq!(Align::from(Alignment::Center), Align::Center);
        assert_eq!(Align::from(Alignment::Right), Align::Right);
    }

    /// `line_prefix_is_marker` accepts indentation and list markers in any
    /// combination, and rejects real text.
    #[test]
    fn line_prefix_markers() {
        for marker in [
            "",
            "   ",
            "• ",
            "        • ",
            "1. ",
            "   12. ",
            "• [x] ",
            "• [ ] ",
            "3. [x] ",
            "[x] ",
            "[ ] ",
        ] {
            assert!(
                line_prefix_is_marker(marker),
                "{marker:?} should be a marker"
            );
        }
        for text in ["see ", "• see ", "1. see ", "• [x] see ", "note ", "•[x]x"] {
            assert!(
                !line_prefix_is_marker(text),
                "{text:?} should not be a marker"
            );
        }
    }
}
