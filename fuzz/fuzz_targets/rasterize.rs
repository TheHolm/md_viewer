//! Fuzzes SVG rasterizing (as for formulas, diagrams and SVG images): any
//! text rasterizes or fails without panicking or overflowing the stack.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(svg) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(image) = md_viewer::graphics::rasterize(svg, 15.0, 1.0) {
        assert_eq!(
            image.pixels.len(),
            (image.width * image.height * 4) as usize
        );
    }
});
