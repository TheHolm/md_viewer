//! Fuzzes image file decoding (PNG, JPEG, GIF, WebP and SVG files, chosen by
//! content and by name): any bytes decode or fail without panicking, and
//! within the size limits.
#![no_main]

use libfuzzer_sys::fuzz_target;
use md_viewer::graphics::{decode_image, RasterSettings};

fuzz_target!(|data: &[u8]| {
    let dir = std::env::temp_dir().join(format!("md_viewer-fuzz-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let name = if data.first().is_some_and(|b| b & 1 == 1) {
        "image.svg"
    } else {
        "image.png"
    };
    let path = dir.join(name);
    if std::fs::write(&path, data).is_err() {
        return;
    }
    let settings = RasterSettings {
        max_px: [2000, 2000],
        ..RasterSettings::default()
    };
    if let Ok(image) = decode_image(&path, &settings) {
        assert!(image.width <= 2000 && image.height <= 2000);
        assert_eq!(
            image.pixels.len(),
            (image.width * image.height * 4) as usize
        );
    }
});
