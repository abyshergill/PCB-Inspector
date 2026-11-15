#![allow(dead_code)]
use image::{Rgb, RgbImage};

/// Deterministic textured test board (no RNG dependency).
pub fn board(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let v = ((x * 37 + y * 91 + (x * y) % 53 * 7) % 251) as u8;
        let blob = ((x / 16 + y / 16) % 3) as u8 * 40;
        Rgb([v, v.wrapping_add(blob), 255 - v])
    })
}
