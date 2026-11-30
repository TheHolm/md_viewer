//! Fuzzes Mermaid diagram layout: any source lays out or fails without
//! panicking (rasterizing is covered by the `rasterize` target).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let _ = md_viewer::graphics::mermaid_svg(source);
});
