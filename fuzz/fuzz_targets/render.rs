//! Fuzzes the Markdown renderer: any text renders without panicking, every
//! text block's label text can be built, images resolve against a document
//! path, and the graphics jobs and heading anchors can be listed.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::path::Path;

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let mut blocks = md_viewer::render(source);
    md_viewer::resolve_images(&mut blocks, Path::new("/fuzz/doc.md"));
    for block in &blocks {
        if let md_viewer::Block::Text(inlines) = block {
            let _ = md_viewer::label_text(inlines);
        }
    }
    let _ = md_viewer::progressive::jobs(&mut blocks);
    let _ = md_viewer::links::heading_blocks(&blocks);
});
