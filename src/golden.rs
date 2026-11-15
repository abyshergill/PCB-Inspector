//! Golden Image builder: aligns N reference photos to the first one and
//! averages them into a noise-reduced baseline.

use crate::image_utils::{read_image_checked, to_gray, write_image};
use anyhow::{bail, Result};
use image::{imageops, GrayImage, RgbImage};
use std::path::{Path, PathBuf};

pub const RECOMMENDED_MIN_IMAGES: usize = 5;

pub struct GoldenImageBuilder {
    image_paths: Vec<PathBuf>,
}

/// Normalized correlation of `a(x,y)` with `b(x+dx, y+dy)` over the overlap.
fn shifted_ncc(a: &GrayImage, b: &GrayImage, dx: i32, dy: i32) -> f64 {
    let (w, h) = (a.width() as i32, a.height() as i32);
    let (x0, x1) = (0.max(-dx), w.min(w - dx));
    let (y0, y1) = (0.max(-dy), h.min(h - dy));
    if x1 - x0 < w / 2 || y1 - y0 < h / 2 {
        return f64::MIN; // too little overlap to trust
    }
    let (mut sa, mut sb, mut n) = (0f64, 0f64, 0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            sa += a.get_pixel(x as u32, y as u32).0[0] as f64;
            sb += b.get_pixel((x + dx) as u32, (y + dy) as u32).0[0] as f64;
            n += 1.0;
        }
    }
    let (ma, mb) = (sa / n, sb / n);
    let (mut vaa, mut vbb, mut vab) = (0f64, 0f64, 0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            let da = a.get_pixel(x as u32, y as u32).0[0] as f64 - ma;
            let db = b.get_pixel((x + dx) as u32, (y + dy) as u32).0[0] as f64 - mb;
            vaa += da * da;
            vbb += db * db;
            vab += da * db;
        }
    }
    if vaa < 1e-9 || vbb < 1e-9 {
        return f64::MIN;
    }
    vab / (vaa.sqrt() * vbb.sqrt())
}

fn pyramid(img: &GrayImage) -> Vec<GrayImage> {
    let mut levels = vec![img.clone()];
    while levels.last().unwrap().width().max(levels.last().unwrap().height()) > 200 && levels.len() < 6 {
        let l = levels.last().unwrap();
        let (nw, nh) = ((l.width() / 2).max(1), (l.height() / 2).max(1));
        levels.push(imageops::resize(l, nw, nh, imageops::FilterType::Triangle));
    }
    levels
}

/// Coarse-to-fine integer translation estimate so that
/// `ref(x,y) ≈ img(x+dx, y+dy)`. Returns (0,0) when nothing correlates.
pub fn estimate_shift(reference: &GrayImage, img: &GrayImage) -> (i32, i32) {
    let (pr, pi) = (pyramid(reference), pyramid(img));
    let top = pr.len() - 1;
    let (mut dx, mut dy) = (0i32, 0i32);
    for level in (0..=top).rev() {
        let radius = if level == top { 12 } else { 2 };
        let (cx, cy) = (dx, dy);
        let mut best = (f64::MIN, cx, cy);
        for sy in -radius..=radius {
            for sx in -radius..=radius {
                let s = shifted_ncc(&pr[level], &pi[level], cx + sx, cy + sy);
                if s > best.0 {
                    best = (s, cx + sx, cy + sy);
                }
            }
        }
        if best.0 == f64::MIN {
            return (0, 0);
        }
        dx = best.1;
        dy = best.2;
        if level > 0 {
            dx *= 2;
            dy *= 2;
        }
    }
    (dx, dy)
}

/// Shifts a colour frame by (dx, dy) with edge replication.
fn apply_shift(img: &RgbImage, dx: i32, dy: i32) -> RgbImage {
    let (w, h) = (img.width() as i32, img.height() as i32);
    RgbImage::from_fn(w as u32, h as u32, |x, y| {
        let sx = (x as i32 + dx).clamp(0, w - 1) as u32;
        let sy = (y as i32 + dy).clamp(0, h - 1) as u32;
        *img.get_pixel(sx, sy)
    })
}

impl GoldenImageBuilder {
    pub fn new(paths: &[impl AsRef<Path>]) -> Result<Self> {
        if paths.is_empty() {
            bail!("At least one reference image is required.");
        }
        Ok(Self { image_paths: paths.iter().map(|p| p.as_ref().to_path_buf()).collect() })
    }

    pub fn load_images(&self) -> Result<Vec<RgbImage>> {
        let mut failed = Vec::new();
        let mut images = Vec::new();
        for p in &self.image_paths {
            match read_image_checked(p) {
                Ok(i) => images.push(i),
                Err(_) => failed.push(p.display().to_string()),
            }
        }
        if !failed.is_empty() {
            bail!("These reference images failed to load:\n{}", failed.join("\n"));
        }
        Ok(images)
    }

    /// Averaged RGB golden image.
    pub fn build(&self) -> Result<RgbImage> {
        let images = self.load_images()?;
        let reference = &images[0];
        if images.len() == 1 {
            return Ok(reference.clone());
        }
        let (w, h) = reference.dimensions();
        let ref_gray = to_gray(reference);
        let mut acc: Vec<f32> = reference.as_raw().iter().map(|&v| v as f32).collect();
        for img in &images[1..] {
            let img = if img.dimensions() != (w, h) {
                imageops::resize(img, w, h, imageops::FilterType::Triangle)
            } else {
                img.clone()
            };
            let (dx, dy) = estimate_shift(&ref_gray, &to_gray(&img));
            let aligned = apply_shift(&img, dx, dy);
            for (a, &v) in acc.iter_mut().zip(aligned.as_raw()) {
                *a += v as f32;
            }
        }
        let n = images.len() as f32;
        let data: Vec<u8> = acc.iter().map(|&v| (v / n).round().clamp(0.0, 255.0) as u8).collect();
        Ok(RgbImage::from_raw(w, h, data).expect("size matches"))
    }

    pub fn save(&self, output: impl AsRef<Path>) -> Result<()> {
        let g = self.build()?;
        write_image(output, &g)
    }
}

