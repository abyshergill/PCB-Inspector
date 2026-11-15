//! Embedded brand assets. The icon is an SVG, rasterized on demand.

pub const ICON_SVG: &str = include_str!("../assets/icon.svg");

/// Rasterizes an SVG to `size`×`size` RGBA (premultiplied alpha).
pub fn render_svg(svg: &str, size: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let s = size as f32 / tree.size().width().max(1.0);
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pixmap.as_mut());
    Some(pixmap.data().to_vec())
}

/// Straight-alpha RGBA, as required by window icons.
pub fn render_svg_straight(svg: &str, size: u32) -> Option<Vec<u8>> {
    let mut d = render_svg(svg, size)?;
    for px in d.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(d)
}
