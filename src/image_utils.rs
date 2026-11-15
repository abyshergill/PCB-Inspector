use anyhow::{anyhow, Context, Result};
use image::{DynamicImage, GrayImage, RgbImage};
use std::path::Path;

/// Normalizes any decoded image to 8-bit RGB. 16-bit data is range-scaled
/// (not truncated) like the original application did.
pub fn ensure_rgb(img: DynamicImage) -> RgbImage {
    match img {
        DynamicImage::ImageRgb8(i) => i,
        DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgba8(_) | DynamicImage::ImageLumaA8(_) => img.to_rgb8(),
        DynamicImage::ImageLuma16(i) => {
            let (min, max) = i.iter().fold((u16::MAX, 0u16), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            let scale = |v: u16| -> u8 {
                if max <= min {
                    (v as u32).min(255) as u8 // constant frame: clip instead of wrapping
                } else {
                    ((v - min) as f32 / (max - min) as f32 * 255.0).round() as u8
                }
            };
            let gray = GrayImage::from_fn(i.width(), i.height(), |x, y| image::Luma([scale(i.get_pixel(x, y).0[0])]));
            DynamicImage::ImageLuma8(gray).to_rgb8()
        }
        other => {
            // 16-bit RGB(A), 32-bit float, ...: scale the whole range to 8-bit.
            let wide = other.to_rgb32f();
            let (min, max) = wide.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            let span = if max > min { max - min } else { 1.0 };
            let (w, h) = (wide.width(), wide.height());
            let data: Vec<u8> = wide
                .iter()
                .map(|&v| (((v - min) / span) * 255.0).round().clamp(0.0, 255.0) as u8)
                .collect();
            RgbImage::from_raw(w, h, data).expect("buffer size matches")
        }
    }
}

/// Reads an image file (any supported format, non-ASCII paths included).
pub fn read_image(path: impl AsRef<Path>) -> Option<RgbImage> {
    image::open(path.as_ref()).ok().map(ensure_rgb)
}

pub fn read_image_checked(path: impl AsRef<Path>) -> Result<RgbImage> {
    let p = path.as_ref();
    let img = image::open(p).with_context(|| format!("cannot load image {}", p.display()))?;
    Ok(ensure_rgb(img))
}

/// Writes an image; the format follows the extension (default JPEG).
pub fn write_image(path: impl AsRef<Path>, img: &RgbImage) -> Result<()> {
    let p = path.as_ref();
    if p.extension().is_none() {
        return Err(anyhow!("output path {} has no file extension", p.display()));
    }
    img.save(p).with_context(|| format!("could not write image to {}", p.display()))
}

pub fn to_gray(img: &RgbImage) -> GrayImage {
    image::imageops::grayscale(img)
}

pub fn is_image_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| crate::config::IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}
