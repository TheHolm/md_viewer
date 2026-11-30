//! Fuzzes LaTeX math (with mhchem): any formula renders or fails without
//! panicking, inline and display.
#![no_main]

use libfuzzer_sys::fuzz_target;
use md_viewer::graphics::{render_math, RasterSettings};

fuzz_target!(|data: &[u8]| {
    let Ok(tex) = std::str::from_utf8(data) else {
        return;
    };
    let display = tex.len() % 2 == 0;
    let _ = render_math(tex, display, &RasterSettings::default());
});
