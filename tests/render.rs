//! Integration tests for the Markdown renderer (`md_viewer::render`), grouped
//! by block type and by inline style.

use md_viewer::{
    code_language, image_is_standalone, is_mermaid_info, label_text, render, resolve_images, Align,
    Block, Cell, CodeBlock, Diagram, ImageRef, Inline, Math, Span, Style, Table, RULE_TEXT,
};

/// Renders `source` and flattens every text block into one list of spans,
/// skipping non-text blocks and formulas; most tests only care about
/// flowing text.
fn r(source: &str) -> Vec<Span> {
    render(source)
        .into_iter()
        .filter_map(|block| match block {
            Block::Text(inlines) => Some(inlines),
            _ => None,
        })
        .flatten()
        .filter_map(|inline| match inline {
            Inline::Text(span) => Some(span),
            Inline::Math(_) | Inline::Image(_) => None,
        })
        .collect()
}

/// Concatenates the text of every span, i.e. what the user sees.
fn plain_text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// Describes a whole rendered document as text: text blocks verbatim, each
/// table as `<table>`, each diagram as `<mermaid>` and each code block as
/// `<code>`, to check how they sit between other blocks.
fn outline(source: &str) -> String {
    render(source)
        .iter()
        .map(|block| match block {
            Block::Text(inlines) => inlines.iter().map(Inline::text).collect(),
            Block::Table(_) => "<table>".to_string(),
            Block::Mermaid(_) => "<mermaid>".to_string(),
            Block::Code(_) => "<code>".to_string(),
        })
        .collect()
}

/// Every code block in the rendered `source`, in order.
fn code_blocks(source: &str) -> Vec<CodeBlock> {
    render(source)
        .into_iter()
        .filter_map(|block| match block {
            Block::Code(code) => Some(code),
            _ => None,
        })
        .collect()
}

/// Builds the code block a test expects.
fn code(language: Option<&str>, text: &str, indent: usize) -> CodeBlock {
    CodeBlock {
        language: language.map(str::to_string),
        text: text.to_string(),
        indent,
    }
}

/// Returns the only table in the rendered `source`, panicking otherwise.
fn only_table(source: &str) -> Table {
    let tables: Vec<Table> = render(source)
        .into_iter()
        .filter_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 1, "expected exactly one table");
    tables.into_iter().next().unwrap()
}

/// Every inline element of every text block of the rendered `source`.
fn inlines(source: &str) -> Vec<Inline> {
    render(source)
        .into_iter()
        .filter_map(|block| match block {
            Block::Text(inlines) => Some(inlines),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Every formula in the rendered `source`, in order.
fn formulas(source: &str) -> Vec<Math> {
    inlines(source)
        .into_iter()
        .filter_map(|inline| match inline {
            Inline::Math(math) => Some(math),
            _ => None,
        })
        .collect()
}

/// The visible text of a table cell.
fn cell_text(cell: &Cell) -> String {
    cell.iter().map(Inline::text).collect()
}

/// The visible text of every cell of a row.
fn row_text(row: &[Cell]) -> Vec<String> {
    row.iter().map(cell_text).collect()
}

/// Returns the styles of the span whose text is exactly `text`, panicking with
/// the full span list if there is no such span.
fn styles_of(spans: &[Span], text: &str) -> Vec<Style> {
    spans
        .iter()
        .find(|span| span.text == text)
        .unwrap_or_else(|| panic!("no span {text:?} in {spans:#?}"))
        .styles
        .clone()
}

/// Builds a span, for brevity in exact-output assertions.
fn span(text: &str, styles: &[Style]) -> Span {
    Span {
        text: text.to_string(),
        styles: styles.to_vec(),
        link: None,
    }
}

/// The link destination of the span whose text is exactly `text`, if any.
fn link_of(spans: &[Span], text: &str) -> Option<String> {
    spans
        .iter()
        .find(|span| span.text == text)
        .and_then(|span| span.link.clone())
}

/// Builds a span carrying a link destination, for exact-output assertions.
fn link_span(text: &str, styles: &[Style], dest: &str) -> Span {
    Span {
        text: text.to_string(),
        styles: styles.to_vec(),
        link: Some(dest.to_string()),
    }
}

/// Builds a cell holding one span, for exact-output assertions.
fn cell(text: &str, styles: &[Style]) -> Cell {
    vec![Inline::Text(span(text, styles))]
}

// --- Document level -------------------------------------------------------

/// An empty document renders to no spans at all.
#[test]
fn empty_document() {
    assert!(r("").is_empty());
}

/// Whitespace-only input renders to no visible text.
#[test]
fn whitespace_only_document() {
    assert_eq!(plain_text(&r("   \n\n  \n")), "");
}

/// Adjacent text with identical styles is merged into a single span, so plain
/// text broken across source lines is one span.
#[test]
fn adjacent_identical_styles_are_merged() {
    assert_eq!(r("one\ntwo"), vec![span("one two", &[])]);
}

/// The output never ends with a trailing newline.
#[test]
fn no_trailing_newline() {
    assert!(!plain_text(&r("# a\n\ntext\n\n")).ends_with('\n'));
}

// --- Paragraphs -----------------------------------------------------------

/// Paragraphs are separated by exactly one blank line.
#[test]
fn paragraphs_separated_by_blank_line() {
    assert_eq!(plain_text(&r("first\n\n\n\nsecond")), "first\n\nsecond");
}

/// A soft line break inside a paragraph becomes a space.
#[test]
fn soft_break_becomes_space() {
    assert_eq!(plain_text(&r("a\nb")), "a b");
}

/// A hard line break (two trailing spaces, or a backslash) is kept as a
/// newline.
#[test]
fn hard_break_becomes_newline() {
    assert_eq!(plain_text(&r("a  \nb")), "a\nb");
    assert_eq!(plain_text(&r("a\\\nb")), "a\nb");
}

// --- Headings -------------------------------------------------------------

/// Each ATX heading level maps to the matching `Heading` style.
#[test]
fn heading_levels() {
    for level in 1..=6u8 {
        let source = format!("{} Title", "#".repeat(level as usize));
        assert_eq!(r(&source), vec![span("Title", &[Style::Heading(level)])]);
    }
}

/// Setext headings are recognised too.
#[test]
fn setext_heading() {
    assert_eq!(
        styles_of(&r("Title\n====="), "Title"),
        vec![Style::Heading(1)]
    );
    assert_eq!(
        styles_of(&r("Title\n-----"), "Title"),
        vec![Style::Heading(2)]
    );
}

/// Inline styles inside a heading combine with the heading style.
#[test]
fn heading_with_inline_style() {
    let spans = r("## A **b**");
    assert_eq!(styles_of(&spans, "A "), vec![Style::Heading(2)]);
    assert_eq!(
        styles_of(&spans, "b"),
        vec![Style::Heading(2), Style::Strong]
    );
}

/// A heading is separated from the following paragraph by a blank line and
/// the paragraph does not inherit the heading style.
#[test]
fn heading_then_paragraph() {
    assert_eq!(
        r("# T\nbody"),
        vec![span("T", &[Style::Heading(1)]), span("\n\nbody", &[])]
    );
}

// --- Lists ----------------------------------------------------------------

/// Unordered list items get a bullet and are separated by single newlines.
#[test]
fn unordered_list() {
    assert_eq!(plain_text(&r("- a\n- b\n* c")), "• a\n• b\n\n• c");
}

/// Ordered list items are numbered from the list's start number.
#[test]
fn ordered_list_numbering() {
    assert_eq!(plain_text(&r("1. a\n1. b\n1. c")), "1. a\n2. b\n3. c");
    assert_eq!(plain_text(&r("7. a\n8. b")), "7. a\n8. b");
}

/// Nested list items are indented four spaces per level, and numbering of the
/// outer list continues after the nested list.
#[test]
fn nested_lists() {
    let source = "1. a\n   - b\n     - c\n2. d";
    assert_eq!(plain_text(&r(source)), "1. a\n    • b\n        • c\n2. d");
}

/// Indentation stops at `MAX_LIST_INDENT` (4) levels: deeper items line up
/// there, so a list nested thousands deep (`- - - ... x` on one line) costs
/// text linear in its depth, not quadratic; code cards stop at that depth
/// too.
#[test]
fn deep_lists_are_capped() {
    assert_eq!(md_viewer::MAX_LIST_INDENT, 4);
    let deep = |depth: usize| plain_text(&r(&format!("{}x", "- ".repeat(depth))));
    let six = deep(6);
    let lines: Vec<&str> = six.lines().collect();
    assert_eq!(lines.len(), 6);
    assert_eq!(lines[3], format!("{}• ", " ".repeat(12)));
    assert_eq!(lines[4], format!("{}• ", " ".repeat(16)));
    assert_eq!(lines[5], format!("{}• x", " ".repeat(16)));
    let depth = 3000;
    let text = deep(depth);
    assert!(text.len() < depth * 25, "{} bytes", text.len());
    let mut nested = String::new();
    for level in 0..6 {
        nested += &format!("{}- l{level}\n", "  ".repeat(level));
    }
    let fence = "  ".repeat(6);
    nested += &format!("\n{fence}```\n{fence}y\n{fence}```\n");
    assert_eq!(code_blocks(&nested), vec![code(None, "y", 4)]);
}

/// A byte-order mark at the start of a file is skipped, so the first line
/// can still be a heading, a list item or a code fence; one later in the
/// text is kept as it is.
#[test]
fn leading_byte_order_mark_is_skipped() {
    let heading = r("\u{feff}# Title");
    assert_eq!(plain_text(&heading), "Title");
    assert_eq!(heading[0].styles, vec![Style::Heading(1)]);
    assert_eq!(plain_text(&r("\u{feff}- a")), "• a");
    assert_eq!(
        code_blocks("\u{feff}```sh\nls\n```"),
        vec![code(Some("sh"), "ls", 0)]
    );
    assert_eq!(plain_text(&r("a\u{feff}b")), "a\u{feff}b");
}

/// Task list items show `[x]` or `[ ]` after the bullet.
#[test]
fn task_list() {
    assert_eq!(
        plain_text(&r("- [x] done\n- [ ] todo")),
        "• [x] done\n• [ ] todo"
    );
}

/// A loose list (blank lines between items) still separates items by a
/// single newline.
#[test]
fn loose_list() {
    assert_eq!(plain_text(&r("- a\n\n- b")), "• a\n• b");
}

/// A second paragraph inside a list item starts on a new, indented line.
#[test]
fn list_item_with_two_paragraphs() {
    assert_eq!(plain_text(&r("- a\n\n  more\n- b")), "• a\n    more\n• b");
}

/// A list is separated from surrounding paragraphs by blank lines.
#[test]
fn list_between_paragraphs() {
    assert_eq!(
        plain_text(&r("before\n\n- a\n\nafter")),
        "before\n\n• a\n\nafter"
    );
}

/// Inline styles inside list items are preserved; the marker is unstyled.
#[test]
fn list_item_with_inline_style() {
    let spans = r("- **x**");
    assert_eq!(styles_of(&spans, "• "), Vec::<Style>::new());
    assert_eq!(styles_of(&spans, "x"), vec![Style::Strong]);
}

// --- Block quotes ---------------------------------------------------------

/// Block quote text carries the `Quote` style.
#[test]
fn block_quote() {
    assert_eq!(r("> quoted"), vec![span("quoted", &[Style::Quote])]);
}

/// Paragraphs inside a block quote are separated by a blank line and text
/// after the quote is no longer quoted.
#[test]
fn block_quote_paragraphs_and_end() {
    let spans = r("> a\n>\n> b\n\nafter");
    assert_eq!(plain_text(&spans), "a\n\nb\n\nafter");
    assert_eq!(styles_of(&spans, "a"), vec![Style::Quote]);
    assert_eq!(styles_of(&spans, "b"), vec![Style::Quote]);
    assert_eq!(styles_of(&spans, "\n\nafter"), Vec::<Style>::new());
}

/// Nested quotes keep the single `Quote` style (styles are deduplicated).
#[test]
fn nested_block_quote() {
    assert_eq!(r("> > deep"), vec![span("deep", &[Style::Quote])]);
}

// --- Code blocks ----------------------------------------------------------

/// A fenced code block becomes a code card: its text verbatim (line breaks,
/// indentation, Markdown not interpreted) without the final newline, and
/// the language named after the fence.
#[test]
fn fenced_code_block() {
    let source = "```rust\nfn main() {\n    *x*\n}\n```";
    assert_eq!(
        render(source),
        vec![Block::Code(code(
            Some("rust"),
            "fn main() {\n    *x*\n}",
            0
        ))]
    );
}

/// A fence without an info string has no language.
#[test]
fn fenced_code_block_without_language() {
    assert_eq!(code_blocks("```\nx\n```"), vec![code(None, "x", 0)]);
}

/// The language is the info string's first word; attributes after it are
/// ignored.
#[test]
fn code_language_first_word() {
    assert_eq!(code_language("rust").as_deref(), Some("rust"));
    assert_eq!(code_language("sh title=x").as_deref(), Some("sh"));
    assert_eq!(
        code_language("python{.numbered}").as_deref(),
        Some("python")
    );
    assert_eq!(code_language("c++,linenos").as_deref(), Some("c++"));
    assert_eq!(code_language(""), None);
    assert_eq!(code_language(" rust"), None);
}

/// An indented code block is a code card without a language.
#[test]
fn indented_code_block() {
    assert_eq!(code_blocks("    a\n    b"), vec![code(None, "a\nb", 0)]);
}

/// Tabs, trailing spaces and blank lines inside the code are kept exactly;
/// only the one newline before the closing fence is dropped.
#[test]
fn code_block_text_verbatim() {
    let source = "```\n\tindented  \n\nlast\n\n```";
    assert_eq!(
        code_blocks(source),
        vec![code(None, "\tindented  \n\nlast\n", 0)]
    );
}

/// The copy button copies exactly the code block's text.
#[test]
fn code_block_clipboard_text() {
    let block = code(Some("sh"), "echo hi\necho bye", 0);
    assert_eq!(block.clipboard_text(), "echo hi\necho bye");
}

/// An empty code block is still a (blank) code card.
#[test]
fn empty_code_block() {
    assert_eq!(code_blocks("```py\n```"), vec![code(Some("py"), "", 0)]);
}

/// A code card is separated from surrounding text by blank lines, like a
/// table.
#[test]
fn code_block_between_paragraphs() {
    assert_eq!(outline("a\n\n```\ncode\n```\n\nb"), "a\n\n<code>\n\nb");
}

/// A code block inside a block quote is indented one level; the quote's
/// text around it keeps its style.
#[test]
fn code_block_in_quote() {
    assert_eq!(code_blocks("> ```\n> x\n> ```"), vec![code(None, "x", 1)]);
    assert_eq!(
        styles_of(&r("> a\n>\n> ```\n> x\n> ```\n>\n> b"), "b"),
        vec![Style::Quote]
    );
}

/// A code block in a list item starts on its own line after the item's
/// marker, is indented by the list depth, and the list carries on after it.
#[test]
fn code_block_in_list() {
    let source = "- item\n\n  ```\n  x\n  ```\n- next";
    assert_eq!(code_blocks(source), vec![code(None, "x", 1)]);
    assert_eq!(outline(source), "• item\n<code>\n• next");
    let nested = "- a\n  - b\n\n    ```\n    y\n    ```";
    assert_eq!(code_blocks(nested), vec![code(None, "y", 2)]);
}

/// A code block as the first thing in a list item goes on the line after
/// the marker, not next to it.
#[test]
fn code_block_first_in_list_item() {
    assert_eq!(outline("- ```\n  x\n  ```"), "• \n<code>");
}

// --- Horizontal rules -----------------------------------------------------

/// A thematic break renders as the rule text with the `Rule` style, separated
/// by blank lines.
#[test]
fn horizontal_rule() {
    let spans = r("a\n\n---\n\nb");
    assert_eq!(plain_text(&spans), format!("a\n\n{RULE_TEXT}\n\nb"));
    assert_eq!(styles_of(&spans, RULE_TEXT), vec![Style::Rule]);
}

// --- Tables ---------------------------------------------------------------

/// A table becomes a structured block: header, rows and per-column
/// alignment; header cells are strong.
#[test]
fn table_structure_and_alignment() {
    let table = only_table("| l | c | r | n |\n|:--|:-:|--:|---|\n| 1 | 22 | 333 | 4 |");
    assert_eq!(
        table,
        Table {
            alignments: vec![Align::Left, Align::Center, Align::Right, Align::None],
            header: vec![
                cell("l", &[Style::Strong]),
                cell("c", &[Style::Strong]),
                cell("r", &[Style::Strong]),
                cell("n", &[Style::Strong]),
            ],
            rows: vec![vec![
                cell("1", &[]),
                cell("22", &[]),
                cell("333", &[]),
                cell("4", &[]),
            ]],
        }
    );
}

/// Rows with missing cells are padded out to the full column count with
/// empty cells.
#[test]
fn table_short_row() {
    let table = only_table("| a | b |\n|---|---|\n| x |");
    assert_eq!(table.columns(), 2);
    assert_eq!(row_text(&table.rows[0]), vec!["x", ""]);
    assert!(table.rows[0][1].is_empty());
}

/// A table with a header only has no body rows.
#[test]
fn table_header_only() {
    let table = only_table("| a | b |\n|---|---|");
    assert_eq!(row_text(&table.header), vec!["a", "b"]);
    assert!(table.rows.is_empty());
}

/// Inline styles inside cells are kept: strong, emphasis, code,
/// strikethrough, and the header's own strong style on top.
#[test]
fn table_cells_keep_inline_styles() {
    let table = only_table("| *h* |\n|---|\n| **a** `b` ~~c~~ |");
    assert_eq!(
        table.header[0],
        cell("h", &[Style::Emphasis, Style::Strong])
    );
    assert_eq!(
        table.rows[0][0],
        vec![
            Inline::Text(span("a", &[Style::Strong])),
            Inline::Text(span(" ", &[])),
            Inline::Text(span("b", &[Style::Code])),
            Inline::Text(span(" ", &[])),
            Inline::Text(span("c", &[Style::Strikethrough])),
        ]
    );
}

/// A link in a cell shows its text with the link style (not its
/// destination), and an image is an image element.
#[test]
fn table_cells_with_links_and_images() {
    let table = only_table("| a |\n|---|\n| [c](u) ![d](i) |");
    assert_eq!(
        table.rows[0][0],
        vec![
            Inline::Text(link_span("c", &[Style::Link], "u")),
            Inline::Text(span(" ", &[])),
            Inline::Image(image("i", "d")),
        ]
    );
}

/// A table is a block of its own, separated from surrounding paragraphs by
/// blank lines, and its cell text does not leak into the text blocks.
#[test]
fn table_between_paragraphs() {
    assert_eq!(
        outline("before\n\n| a |\n|---|\n| b |\n\nafter"),
        "before\n\n<table>\n\nafter"
    );
}

/// Two consecutive tables are separate blocks with a blank line between.
#[test]
fn consecutive_tables() {
    assert_eq!(
        outline("| a |\n|---|\n\n| b |\n|---|"),
        "<table>\n\n<table>"
    );
}

/// A document that is only a table renders to just the table block.
#[test]
fn table_only_document() {
    assert_eq!(render("| a |\n|---|\n| b |").len(), 1);
}

/// A table inside a list item stays in the list: the marker comes first.
#[test]
fn table_in_list_item() {
    assert_eq!(
        outline("- item\n\n  | a |\n  |---|\n  | b |"),
        "• item\n    <table>"
    );
}

// --- Emphasis, strong, strikethrough -------------------------------------

/// `*x*` and `_x_` are emphasis.
#[test]
fn emphasis() {
    assert_eq!(styles_of(&r("a *b* c"), "b"), vec![Style::Emphasis]);
    assert_eq!(styles_of(&r("a _b_ c"), "b"), vec![Style::Emphasis]);
}

/// `**x**` and `__x__` are strong.
#[test]
fn strong() {
    assert_eq!(styles_of(&r("**b**"), "b"), vec![Style::Strong]);
    assert_eq!(styles_of(&r("__b__"), "b"), vec![Style::Strong]);
}

/// `~~x~~` is struck through.
#[test]
fn strikethrough() {
    assert_eq!(styles_of(&r("~~b~~"), "b"), vec![Style::Strikethrough]);
}

/// Nested inline styles accumulate and are removed again when they end.
#[test]
fn nested_inline_styles() {
    let spans = r("***a*** ~~**b**~~ c");
    assert_eq!(styles_of(&spans, "a"), vec![Style::Emphasis, Style::Strong]);
    assert_eq!(
        styles_of(&spans, "b"),
        vec![Style::Strong, Style::Strikethrough]
    );
    assert_eq!(styles_of(&spans, " c"), Vec::<Style>::new());
}

// --- Inline code ----------------------------------------------------------

/// Inline code carries the `Code` style and is not interpreted as Markdown.
#[test]
fn inline_code() {
    let spans = r("use `*raw*` here");
    assert_eq!(plain_text(&spans), "use *raw* here");
    assert_eq!(styles_of(&spans, "*raw*"), vec![Style::Code]);
}

/// Inline code inside strong text carries both styles.
#[test]
fn inline_code_in_strong() {
    assert_eq!(
        styles_of(&r("**`x`**"), "x"),
        vec![Style::Strong, Style::Code]
    );
}

// --- Links ----------------------------------------------------------------

/// A link shows its text with the `Link` style and keeps its destination; the
/// URL is not shown.
#[test]
fn link_text() {
    let spans = r("see [docs](https://example.com) now");
    assert_eq!(plain_text(&spans), "see docs now");
    assert_eq!(styles_of(&spans, "docs"), vec![Style::Link]);
    assert_eq!(
        link_of(&spans, "docs").as_deref(),
        Some("https://example.com")
    );
}

/// An autolink shows the URL itself as the link text and destination.
#[test]
fn autolink() {
    let spans = r("<https://example.com>");
    assert_eq!(styles_of(&spans, "https://example.com"), vec![Style::Link]);
    assert_eq!(
        link_of(&spans, "https://example.com").as_deref(),
        Some("https://example.com")
    );
}

/// A link with empty text shows its destination instead, so it is not
/// silently dropped, and it stays clickable.
#[test]
fn empty_link_shows_destination() {
    let spans = r("[](https://example.com)");
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].text, "https://example.com");
    assert_eq!(spans[0].styles, vec![Style::Link]);
    assert_eq!(spans[0].link.as_deref(), Some("https://example.com"));
}

/// Styled text inside a link carries both styles and the destination.
#[test]
fn styled_link_text() {
    let spans = r("[*a*](u)");
    assert_eq!(styles_of(&spans, "a"), vec![Style::Emphasis, Style::Link]);
    assert_eq!(link_of(&spans, "a").as_deref(), Some("u"));
}

/// Adjacent text inside one link merges into a single span carrying the
/// destination; different destinations stay separate spans.
#[test]
fn link_destinations_do_not_merge_across_links() {
    let spans = r("[a](u)[b](v)");
    assert_eq!(spans.len(), 2);
    assert_eq!(link_of(&spans, "a").as_deref(), Some("u"));
    assert_eq!(link_of(&spans, "b").as_deref(), Some("v"));
}

// --- Images ---------------------------------------------------------------

/// Builds an unresolved image, for exact-output assertions.
fn image(src: &str, alt: &str) -> ImageRef {
    ImageRef::new(src, alt)
}

/// An image renders as an image element carrying its source and alt text,
/// not as text.
#[test]
fn image_carries_source_and_alt() {
    assert_eq!(
        inlines("![a cat](cat.png)"),
        vec![Inline::Image(image("cat.png", "a cat"))]
    );
}

/// An image without alt text still carries an empty alt.
#[test]
fn image_without_alt() {
    assert_eq!(
        inlines("![](cat.png)"),
        vec![Inline::Image(image("cat.png", ""))]
    );
}

/// An image alone in a paragraph is standalone, so the GUI can scale it to
/// the window width.
#[test]
fn image_alone_is_standalone() {
    let blocks = render("![x](i.png)");
    let inlines = match &blocks[0] {
        Block::Text(inlines) => inlines,
        other => panic!("expected a text block, got {other:?}"),
    };
    assert!(image_is_standalone(inlines, 0));
}

/// An image alone on its line is standalone even when a later paragraph
/// shares the same text block (consecutive paragraphs stay one block).
#[test]
fn image_alone_before_text_is_standalone() {
    let blocks = render("![x](i.png)\n\nnext paragraph");
    let inlines = match &blocks[0] {
        Block::Text(inlines) => inlines,
        other => panic!("expected a text block, got {other:?}"),
    };
    let at = inlines
        .iter()
        .position(|inline| matches!(inline, Inline::Image(_)))
        .unwrap();
    assert!(image_is_standalone(inlines, at));
}

/// An image among text is inline, not standalone.
#[test]
fn image_with_text_is_inline() {
    let blocks = render("see ![x](i.png) here");
    let inlines = match &blocks[0] {
        Block::Text(inlines) => inlines,
        other => panic!("expected a text block, got {other:?}"),
    };
    let at = inlines
        .iter()
        .position(|inline| matches!(inline, Inline::Image(_)))
        .unwrap();
    assert!(!image_is_standalone(inlines, at));
}

/// Whether the first image in `source` is standalone, per the GUI's line rule.
fn first_image_standalone(source: &str) -> bool {
    let blocks = render(source);
    let inlines = match &blocks[0] {
        Block::Text(inlines) => inlines,
        other => panic!("expected a text block for {source:?}, got {other:?}"),
    };
    let at = inlines
        .iter()
        .position(|inline| matches!(inline, Inline::Image(_)))
        .expect("no image in the rendered source");
    image_is_standalone(inlines, at)
}

/// An image alone in a list item, after the bullet/number/task marker (and at
/// any nesting depth), or alone in a block quote, is standalone.
#[test]
fn image_alone_in_list_item_is_standalone() {
    for source in [
        "- ![x](i.png)",
        "1. ![x](i.png)",
        "- [x] ![x](i.png)",
        "- [ ] ![x](i.png)",
        "10. [x] ![x](i.png)",
        "- a\n    - ![x](i.png)",
        "> ![x](i.png)",
    ] {
        assert!(first_image_standalone(source), "{source:?} is standalone");
    }
}

/// Text after the marker keeps a list item's image inline.
#[test]
fn image_with_text_in_list_item_is_inline() {
    for source in [
        "- see ![x](i.png)",
        "1. see ![x](i.png)",
        "- [x] see ![x](i.png)",
    ] {
        assert!(
            !first_image_standalone(source),
            "{source:?} should stay inline"
        );
    }
}

/// Whether the image at `ordinal` (0-based, among images in the rendered
/// source) is standalone.
fn nth_image_standalone(source: &str, ordinal: usize) -> bool {
    let inlines = inlines(source);
    let at = inlines
        .iter()
        .enumerate()
        .filter(|(_, inline)| matches!(inline, Inline::Image(_)))
        .nth(ordinal)
        .map(|(index, _)| index)
        .expect("not enough images in the rendered source");
    image_is_standalone(&inlines, at)
}

/// A formula or another image sharing the image's line makes it inline, not
/// standalone, whether it comes before or after.
#[test]
fn image_next_to_math_or_image_is_inline() {
    // A formula before the image (its only other line content).
    assert!(!first_image_standalone("$x$ ![a](i.png)"));
    // A formula after the image.
    assert!(!first_image_standalone("![a](i.png) $x$"));
    // Another image before the second one, and after the first.
    assert!(!nth_image_standalone("![a](i.png) ![b](j.png)", 1));
    assert!(!nth_image_standalone("![a](i.png) ![b](j.png)", 0));
}

/// Non-whitespace text after the image keeps it inline even with nothing
/// before it on the line (the standalone check looks both ways).
#[test]
fn image_with_trailing_text_is_inline() {
    assert!(!first_image_standalone("![a](i.png)x"));
    assert!(!first_image_standalone("![a](i.png) trailing"));
}

/// An image inside a link is the link's content (so the bare destination is
/// not shown as text) and carries the link so the picture is clickable.
#[test]
fn image_in_link() {
    let rendered = inlines("[![x](i.png)](u)");
    let Inline::Image(image) = &rendered[0] else {
        panic!("expected an image");
    };
    assert_eq!(image.src, "i.png");
    assert_eq!(image.alt, "x");
    assert_eq!(image.link.as_deref(), Some("u"));
}

/// `placeholder` adds a reason to the `[image: …]` text, so the network case
/// can say why nothing was loaded.
#[test]
fn image_placeholder_text() {
    let image = ImageRef::new("x", "a cat");
    assert_eq!(image.placeholder(None), "[image: a cat]");
    assert_eq!(
        image.placeholder(Some("network loading is not supported")),
        "[image: a cat — network loading is not supported]"
    );
}

/// `resolve_images` marks relative destinations local, resolves them against
/// the document's folder, and flags network and other schemes as unsupported.
#[test]
fn resolves_image_destinations() {
    let mut blocks = render("![a](one.png) ![b](https://x/y.png) ![c](data:x)");
    resolve_images(&mut blocks, std::path::Path::new("/docs/notes.md"));
    let images: Vec<&ImageRef> = inlines_of(&blocks)
        .into_iter()
        .filter_map(|inline| match inline {
            Inline::Image(image) => Some(image),
            _ => None,
        })
        .collect();
    use md_viewer::ImageState;
    assert_eq!(
        images[0].state,
        ImageState::Local(std::path::PathBuf::from("/docs/one.png"))
    );
    assert_eq!(images[1].state, ImageState::Remote);
    assert!(matches!(images[2].state, ImageState::Unsupported(_)));
}

/// The inlines of `blocks` (all text blocks), by reference.
fn inlines_of(blocks: &[Block]) -> Vec<&Inline> {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Text(inlines) => Some(inlines),
            _ => None,
        })
        .flatten()
        .collect()
}

// --- Things shown as plain text ------------------------------------------

/// Inline HTML is shown verbatim as plain text.
#[test]
fn inline_html_is_plain_text() {
    assert_eq!(r("a <b>b</b> c"), vec![span("a <b>b</b> c", &[])]);
}

/// An HTML block is shown verbatim as plain text, without its trailing
/// newline, separated from other blocks by blank lines.
#[test]
fn html_block_is_plain_text() {
    assert_eq!(
        plain_text(&r("a\n\n<div>\nx\n</div>\n\nb")),
        "a\n\n<div>\nx\n</div>\n\nb"
    );
}

/// Without the footnote extension, `[^1]: …` is a CommonMark link reference
/// definition: invisible itself, but it makes `[text][^1]` a link.
#[test]
fn footnote_definition_is_link_reference() {
    let spans = r("see [docs][^1]\n\n[^1]: https://example.com");
    assert_eq!(plain_text(&spans), "see docs");
    assert_eq!(styles_of(&spans, "docs"), vec![Style::Link]);
}

/// Footnote syntax (the extension is not enabled) is shown as plain text.
#[test]
fn footnote_reference_is_plain_text() {
    assert_eq!(plain_text(&r("text[^1]")), "text[^1]");
}

// --- Style tag names ------------------------------------------------------

/// Every style has a distinct tag name, so each maps to its own GTK tag.
#[test]
fn tag_names_are_unique() {
    let mut names: Vec<&str> = Style::ALL.iter().map(|style| style.tag_name()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), Style::ALL.len());
}

/// `Style::ALL` covers every heading level the renderer can produce, so the
/// GUI never applies a tag it did not create.
#[test]
fn all_styles_cover_headings() {
    for level in 1..=6u8 {
        assert!(Style::ALL.contains(&Style::Heading(level)));
    }
}

/// Out-of-range heading levels are clamped to the nearest valid tag.
#[test]
fn heading_tag_names_clamp() {
    assert_eq!(Style::Heading(0).tag_name(), "h1");
    assert_eq!(Style::Heading(1).tag_name(), "h1");
    assert_eq!(Style::Heading(6).tag_name(), "h6");
    assert_eq!(Style::Heading(9).tag_name(), "h6");
}

// --- Math -----------------------------------------------------------------

/// `$…$` is inline math, kept in the flow of the paragraph's text.
#[test]
fn inline_math() {
    assert_eq!(
        inlines("a $x^2$ b"),
        vec![
            Inline::Text(span("a ", &[])),
            Inline::Math(Math::new("x^2", false)),
            Inline::Text(span(" b", &[])),
        ]
    );
}

/// `$$…$$` is display math; on its own paragraph it is separated from the
/// surrounding paragraphs by blank lines.
#[test]
fn display_math_paragraph() {
    assert_eq!(
        outline("before\n\n$$\\frac{a}{b}$$\n\nafter"),
        "before\n\n$$\\frac{a}{b}$$\n\nafter"
    );
    assert_eq!(formulas("$$y$$"), vec![Math::new("y", true)]);
}

/// Display math in the middle of a paragraph gets a line of its own.
#[test]
fn display_math_mid_paragraph() {
    assert_eq!(outline("a $$y$$ b"), "a \n$$y$$\n b");
}

/// Display math spanning several source lines keeps its line breaks.
#[test]
fn display_math_multiline() {
    assert_eq!(
        formulas("$$\na = b\n\\\\ c\n$$"),
        vec![Math::new("\na = b\n\\\\ c\n", true)]
    );
}

/// mhchem's `\ce{…}` is passed through to the math renderer unchanged.
#[test]
fn mhchem_formula() {
    assert_eq!(
        formulas("Water: $\\ce{2H2 + O2 -> 2H2O}$."),
        vec![Math::new("\\ce{2H2 + O2 -> 2H2O}", false)]
    );
}

/// A lone `$` (a price, say) is plain text, not the start of math.
#[test]
fn lone_dollar_is_text() {
    assert!(formulas("It costs $5.").is_empty());
    assert_eq!(plain_text(&r("It costs $5.")), "It costs $5.");
}

/// An escaped `\$` is a literal dollar sign.
#[test]
fn escaped_dollar_is_text() {
    assert!(formulas("\\$x\\$").is_empty());
    assert_eq!(plain_text(&r("\\$x\\$")), "$x$");
}

/// Dollar signs inside inline code or code blocks are code, not math.
#[test]
fn dollars_in_code_are_not_math() {
    assert!(formulas("`$x$`").is_empty());
    assert!(formulas("```\n$x$\n```").is_empty());
}

/// Math inside a table cell stays inline in the cell, even display math.
#[test]
fn math_in_table_cell() {
    let table = only_table("| f |\n|---|\n| $x$ and $$y$$ |");
    assert_eq!(
        table.rows[0][0],
        vec![
            Inline::Math(Math::new("x", false)),
            Inline::Text(span(" and ", &[])),
            Inline::Math(Math::new("y", true)),
        ]
    );
}

/// Math inside a list item stays in the item.
#[test]
fn math_in_list_item() {
    assert_eq!(outline("- $x$ item"), "• $x$ item");
}

/// A formula that is a link's only content counts as the link's text, so
/// the link destination is not added.
#[test]
fn math_as_link_text() {
    assert_eq!(outline("[$x$](http://u)"), "$x$");
}

/// A formula right after a table or diagram starts a new text block.
#[test]
fn math_after_table_starts_text_block() {
    let blocks = render("| a |\n|---|\n\n$$x$$");
    assert!(matches!(blocks.last(), Some(Block::Text(inlines))
        if inlines.iter().any(|i| matches!(i, Inline::Math(_)))));
    assert_eq!(formulas("```mermaid\npie\n```\n$$y$$").len(), 1);
}

/// `Inline::text` gives a span's text or a formula's source.
#[test]
fn inline_text() {
    assert_eq!(Inline::Text(span("a", &[])).text(), "a");
    assert_eq!(Inline::Math(Math::new("x", false)).text(), "$x$");
}

/// `Math::source` restores the dollar signs for display as a fallback.
#[test]
fn math_source() {
    assert_eq!(Math::new("x", false).source(), "$x$");
    assert_eq!(Math::new("x", true).source(), "$$x$$");
}

/// A formula that could not be rendered says why after its source: on a
/// line of its own under display math, briefly on the same line after
/// inline math.
#[test]
fn math_failure_note() {
    assert_eq!(
        Math::new("x", true).failure_note("too large"),
        "\n⚠ formula could not be rendered: too large"
    );
    assert_eq!(
        Math::new("x", false).failure_note("too large"),
        " ⚠ too large"
    );
}

/// In Pango markup (table cells) a formula is shown as its source, in code
/// style.
#[test]
fn pango_markup_math_source() {
    let markup = md_viewer::pango_markup(&[Inline::Math(Math::new("a<b", false))]);
    assert!(markup.contains(">$a&lt;b$</span>"), "{markup}");
    assert!(markup.contains("monospace"));
}

// --- Mermaid --------------------------------------------------------------

/// Every diagram in the rendered `source`, in order.
fn diagrams(source: &str) -> Vec<Diagram> {
    render(source)
        .into_iter()
        .filter_map(|block| match block {
            Block::Mermaid(diagram) => Some(diagram),
            _ => None,
        })
        .collect()
}

/// A ` ```mermaid ` block becomes a diagram holding its source, without the
/// final newline.
#[test]
fn mermaid_block() {
    assert_eq!(
        diagrams("```mermaid\ngraph TD;\n    A-->B;\n```"),
        vec![Diagram::new("graph TD;\n    A-->B;")]
    );
}

/// A diagram is a block of its own, separated from surrounding paragraphs
/// by blank lines.
#[test]
fn mermaid_between_paragraphs() {
    assert_eq!(
        outline("before\n\n```mermaid\ngantt\n```\n\nafter"),
        "before\n\n<mermaid>\n\nafter"
    );
}

/// Other languages, unlabelled fences and indented code stay code blocks.
#[test]
fn other_code_blocks_are_not_diagrams() {
    for source in [
        "```rust\nfn main() {}\n```",
        "```\ngraph TD;\n```",
        "    graph TD;",
        "```mermaid-like\nx\n```",
    ] {
        assert!(diagrams(source).is_empty(), "{source}");
        let blocks = code_blocks(source);
        assert_eq!(blocks.len(), 1, "{source}");
        assert!(blocks[0].text.contains(match source {
            s if s.contains("fn main") => "fn main",
            s if s.contains("graph") => "graph TD;",
            _ => "x",
        }));
    }
}

/// The `mermaid` info string is case-insensitive and may carry attributes.
#[test]
fn mermaid_info_strings() {
    for info in [
        "mermaid",
        "Mermaid",
        "MERMAID",
        "mermaid {theme=dark}",
        "mermaid,x",
    ] {
        assert!(is_mermaid_info(info), "{info}");
    }
    for info in ["", "rust", "mermaidx", "graph mermaid"] {
        assert!(!is_mermaid_info(info), "{info}");
    }
}

/// A diagram's source is not interpreted as Markdown or math.
#[test]
fn mermaid_source_is_verbatim() {
    let source = "```mermaid\nA[**not bold** $x$] --> B\n```";
    assert_eq!(
        diagrams(source),
        vec![Diagram::new("A[**not bold** $x$] --> B")]
    );
}

/// An empty mermaid block is still a diagram (rendering then reports it as
/// empty), and an empty ordinary code block is still a (blank) code card
/// between its neighbours.
#[test]
fn empty_code_blocks() {
    assert_eq!(diagrams("```mermaid\n```"), vec![Diagram::new("")]);
    assert_eq!(outline("a\n\n```\n```\n\nb"), "a\n\n<code>\n\nb");
}

/// A diagram inside a block quote or list item is still a diagram.
#[test]
fn mermaid_nested() {
    assert_eq!(diagrams("> ```mermaid\n> pie\n> ```").len(), 1);
    assert_eq!(
        outline("- item\n\n  ```mermaid\n  pie\n  ```"),
        "• item\n    <mermaid>"
    );
}

// --- Pango markup (table cells) ------------------------------------------

/// Plain text is escaped, and each styled span becomes a `<span>` with the
/// attributes of all its styles.
#[test]
fn pango_markup_styles_and_escaping() {
    let cell = vec![
        Inline::Text(span("a < b & \"c\"", &[])),
        Inline::Text(span("x", &[Style::Emphasis, Style::Strong])),
    ];
    assert_eq!(
        md_viewer::pango_markup(&cell),
        "a &lt; b &amp; &quot;c&quot;<span style=\"italic\" weight=\"bold\">x</span>"
    );
}

/// Every style produces markup Pango accepts: one span per style, each with
/// at least one attribute, and the text inside escaped.
#[test]
fn pango_markup_every_style() {
    for style in Style::ALL {
        let markup = md_viewer::pango_markup(&[Inline::Text(span("<t>", &[style]))]);
        assert!(markup.starts_with("<span "), "{style:?}: {markup}");
        assert!(markup.ends_with(">&lt;t&gt;</span>"), "{style:?}: {markup}");
    }
}

/// Inline code in a cell gets a monospace font and a translucent
/// background; links get the link colour and an underline.
#[test]
fn pango_markup_code_and_link() {
    let code = md_viewer::pango_markup(&[Inline::Text(span("c", &[Style::Code]))]);
    assert!(code.contains("font_family=\"monospace\""));
    assert!(code.contains(&format!("bgalpha=\"{}\"", md_viewer::CODE_BACKGROUND_ALPHA)));
    let link = md_viewer::pango_markup(&[Inline::Text(span("l", &[Style::Link]))]);
    assert!(link.contains(&format!("foreground=\"{}\"", md_viewer::LINK_COLOR)));
    assert!(link.contains("underline=\"single\""));
}

// --- Label text (plain text + style runs) ---------------------------------

/// `label_text` flattens inlines into plain text plus one style run per
/// span, addressed by byte offsets into the text.
#[test]
fn label_text_runs_and_offsets() {
    let inlines = vec![
        Inline::Text(span("a", &[Style::Strong])),
        Inline::Text(span(" ", &[])),
        Inline::Text(span("b", &[Style::Emphasis])),
    ];
    let content = label_text(&inlines);
    assert_eq!(content.text, "a b");
    assert_eq!(
        content.runs,
        vec![
            md_viewer::StyledRun {
                range: 0..1,
                styles: vec![Style::Strong],
            },
            md_viewer::StyledRun {
                range: 2..3,
                styles: vec![Style::Emphasis],
            },
        ]
    );
}

/// A formula in a label becomes its source in code style, like
/// `pango_markup`.
#[test]
fn label_text_math_source() {
    let content = label_text(&[Inline::Math(Math::new("a<b", false))]);
    assert_eq!(content.text, "$a<b$");
    assert_eq!(
        content.runs,
        vec![md_viewer::StyledRun {
            range: 0..5,
            styles: vec![Style::Code],
        }]
    );
}

/// An image in a label becomes its placeholder with the reason it is not
/// drawn, since a label cannot show it.
#[test]
fn label_text_image_placeholder() {
    let content = label_text(&[Inline::Image(image("i.png", "a cat"))]);
    assert_eq!(content.text, "[image: a cat — not resolved]");
    assert_eq!(
        content.runs,
        vec![md_viewer::StyledRun {
            range: 0..content.text.len(),
            styles: vec![Style::Image],
        }]
    );
}

/// A table cell's image placeholder says why the image is missing: a
/// missing file's error, network loading, or not rendered yet.
#[test]
fn label_text_image_reasons() {
    let mut blocks =
        render("| ![a](missing.png) | ![b](https://x.org/b.png) | ![c](c.png) |\n|---|---|---|\n");
    resolve_images(&mut blocks, std::path::Path::new("/nowhere/doc.md"));
    let Block::Table(table) = &mut blocks[0] else {
        panic!("expected a table");
    };
    let Inline::Image(missing) = &mut table.header[0][0] else {
        panic!("expected an image");
    };
    missing.image = Some(Err("missing file".to_string()));
    let text = |cell: &Cell| label_text(cell).text;
    assert_eq!(text(&table.header[0]), "[image: a — missing file]");
    assert_eq!(
        text(&table.header[1]),
        "[image: b — network loading is not supported]"
    );
    assert_eq!(text(&table.header[2]), "[image: c — not rendered]");
}

/// `failure_reason` for every state of an image, and none once drawn.
#[test]
fn image_failure_reasons() {
    use md_viewer::ImageState;
    let mut image = ImageRef::new("x.png", "x");
    assert_eq!(image.failure_reason(), Some("not resolved"));
    image.state = ImageState::Remote;
    assert_eq!(image.failure_reason(), Some(md_viewer::NETWORK_UNSUPPORTED));
    image.state = ImageState::Unsupported("data: URLs are not supported".into());
    assert_eq!(image.failure_reason(), Some("data: URLs are not supported"));
    image.state = ImageState::Local("/x.png".into());
    assert_eq!(image.failure_reason(), Some("not rendered"));
    image.image = Some(Err("broken".into()));
    assert_eq!(image.failure_reason(), Some("broken"));
    let pixels = md_viewer::graphics::rasterize(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"/>"#,
        15.0,
        1.0,
    )
    .unwrap();
    image.image = Some(Ok(pixels));
    assert_eq!(image.failure_reason(), None);
}

/// An image placeholder in a label keeps the image's link, so a placeholder
/// (a failed image that was inside a link) stays clickable.
#[test]
fn label_text_image_placeholder_link() {
    let mut image = ImageRef::new("i.png", "a cat");
    image.link = Some("https://example.com".to_string());
    let content = label_text(&[Inline::Image(image)]);
    assert_eq!(content.text, "[image: a cat — not resolved]");
    assert_eq!(
        content.links,
        vec![md_viewer::LabelLink {
            range: 0..content.text.len(),
            dest: "https://example.com".to_string(),
        }]
    );
}

/// Byte offsets stay correct across multi-byte characters.
#[test]
fn label_text_multibyte_offsets() {
    let content = label_text(&[
        Inline::Text(span("λ", &[Style::Strong])),
        Inline::Text(span("x", &[])),
    ]);
    assert_eq!(content.text, "λx");
    assert_eq!(
        content.runs,
        vec![md_viewer::StyledRun {
            range: 0..2,
            styles: vec![Style::Strong],
        }]
    );
}

/// A formula that has already been rendered is still shown as its source
/// in markup (labels cannot hold images).
#[test]
fn pango_markup_rendered_math() {
    let mut math = Math::new("x", true);
    math.image = Some(Err("unused".to_string()));
    let markup = md_viewer::pango_markup(&[Inline::Math(math)]);
    assert!(markup.contains(">$$x$$</span>"), "{markup}");
}

/// An image in markup becomes its placeholder, since a label cannot show it.
#[test]
fn pango_markup_image_placeholder() {
    let markup = md_viewer::pango_markup(&[Inline::Image(image("i.png", "cat"))]);
    assert!(markup.contains("[image: cat]"), "{markup}");
}

/// An empty cell produces empty markup.
#[test]
fn pango_markup_empty() {
    assert_eq!(md_viewer::pango_markup(&[]), "");
}

/// `escape_markup` escapes all five XML special characters and nothing else.
#[test]
fn escape_markup_specials() {
    assert_eq!(
        md_viewer::escape_markup("<a href='x'>&\"é"),
        "&lt;a href=&#39;x&#39;&gt;&amp;&quot;é"
    );
}

/// The colour constants are valid `#rrggbb` colours.
#[test]
fn colour_constants_are_hex() {
    for colour in [
        md_viewer::LINK_COLOR,
        md_viewer::MUTED_COLOR,
        md_viewer::CODE_BACKGROUND,
    ] {
        assert_eq!(colour.len(), 7, "{colour}");
        assert!(colour.starts_with('#'));
        assert!(
            colour[1..].chars().all(|c| c.is_ascii_hexdigit()),
            "{colour}"
        );
    }
}

/// The text and styles of a rendered text block, for the size-cap tests.
fn text_spans(block: &Block) -> Vec<(String, Vec<Style>)> {
    match block {
        Block::Text(inlines) => inlines
            .iter()
            .filter_map(|inline| match inline {
                Inline::Text(span) => Some((span.text.clone(), span.styles.clone())),
                _ => None,
            })
            .collect(),
        other => panic!("a text block: {other:?}"),
    }
}

/// A table with more than `MAX_TABLE_CELLS` cells is shown as text, one
/// line per row, with a note; it merges with the text around it, and a
/// smaller table stays a grid.
#[test]
fn oversized_table_becomes_text() {
    use md_viewer::MAX_TABLE_CELLS;
    let rows = MAX_TABLE_CELLS / 2;
    let mut source = String::from("before\n\n| a | b |\n|---|---|\n");
    for i in 0..rows {
        source += &format!("| x{i} | $y$ |\n");
    }
    source += "\nafter\n";
    let blocks = render(&source);
    assert_eq!(blocks.len(), 1, "one merged text block");
    let spans = text_spans(&blocks[0]);
    let table = spans
        .iter()
        .find(|(_, styles)| styles == &vec![Style::CodeBlock])
        .expect("the table as code text");
    assert!(
        table.0.starts_with("a | b\nx0 | $y$\n"),
        "{}",
        &table.0[..40]
    );
    assert!(table.0.ends_with(&format!("x{} | $y$", rows - 1)));
    let all: String = spans.iter().map(|(text, _)| text.as_str()).collect();
    assert!(all.starts_with("before\n\n"));
    assert!(all.contains(&format!(
        "⚠ table too large to lay out ({} cells, limit {MAX_TABLE_CELLS})",
        (rows + 1) * 2
    )));
    assert!(all.ends_with("after"));
    let small = render("| a |\n|---|\n| b |\n");
    assert!(matches!(small[0], Block::Table(_)));
}

/// Tables under the per-table limit stay grids until the document has
/// shown `MAX_DOCUMENT_CELLS` cells; later ones are text.
#[test]
fn too_many_table_cells_in_a_document() {
    use md_viewer::{MAX_DOCUMENT_CELLS, MAX_TABLE_CELLS};
    let mut table = String::from("| a |\n|---|\n");
    for _ in 0..MAX_TABLE_CELLS - 1 {
        table += "| b |\n";
    }
    let tables = MAX_DOCUMENT_CELLS / MAX_TABLE_CELLS + 1;
    let source = vec![table; tables].join("\npara\n\n");
    let blocks = render(&source);
    let grids = blocks
        .iter()
        .filter(|block| matches!(block, Block::Table(_)))
        .count();
    assert_eq!(grids, tables - 1);
    let last = text_spans(blocks.last().unwrap());
    assert!(last
        .iter()
        .any(|(text, _)| text.contains("too many table cells in this document")));
}

/// Code larger than `MAX_CODE_CARD_BYTES` is shown as text with its hidden
/// characters written out and a note; smaller code stays a card.
#[test]
fn oversized_code_becomes_text() {
    use md_viewer::MAX_CODE_CARD_BYTES;
    let line = "x\u{202e}".to_string() + &"y".repeat(98) + "\n";
    let code = line.repeat(MAX_CODE_CARD_BYTES / line.len() + 1);
    let blocks = render(&format!("```\n{code}```\n"));
    assert_eq!(blocks.len(), 1);
    let spans = text_spans(&blocks[0]);
    assert!(spans[0].0.starts_with("x<U+202E>yyy"));
    assert_eq!(spans[0].1, vec![Style::CodeBlock]);
    assert!(spans[1].0.starts_with("\n⚠ code too large for a card ("));
    assert!(spans[1].0.ends_with("limit 1 MiB); no copy button"));
    assert!(matches!(render("```\nok\n```\n")[0], Block::Code(_)));
}

/// After `MAX_CODE_CARDS` code cards, further code blocks are text.
#[test]
fn too_many_code_cards_in_a_document() {
    use md_viewer::MAX_CODE_CARDS;
    let source = "```\nc\n```\n\n".repeat(MAX_CODE_CARDS + 2);
    let blocks = render(&source);
    let cards = blocks
        .iter()
        .filter(|block| matches!(block, Block::Code(_)))
        .count();
    assert_eq!(cards, MAX_CODE_CARDS);
    let all: String = text_spans(blocks.last().unwrap())
        .iter()
        .map(|(text, _)| text.clone())
        .collect();
    assert_eq!(
        all.matches("too many code blocks in this document").count(),
        2
    );
}

/// A table shown as text merges with the text block after it, formulas and
/// images included, so they still render.
#[test]
fn oversized_table_merges_with_following_math() {
    use md_viewer::MAX_TABLE_CELLS;
    let mut source = String::from("| a |\n|---|\n");
    for _ in 0..MAX_TABLE_CELLS {
        source += "| b |\n";
    }
    source += "\nThen $x^2$ and ![p](p.png).\n";
    let blocks = render(&source);
    assert_eq!(blocks.len(), 1);
    let Block::Text(inlines) = &blocks[0] else {
        panic!("a text block");
    };
    assert!(inlines
        .iter()
        .any(|inline| matches!(inline, Inline::Math(_))));
    assert!(inlines
        .iter()
        .any(|inline| matches!(inline, Inline::Image(_))));
}
