//! Document previews (recent files, file manager thumbnails): an isometric
//! picture of the visible objects drawn on the CPU with tiny-skia, so it
//! works without a GPU or a window.

use glam::Vec2;
#[cfg(test)]
use glam::IVec3;
use resvg::tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

use crate::document::Document;
use crate::mesher::{DIRS, tangents};

pub const SIZE: u32 = 256;

/// Isometric projection of a voxel-space point (x right-down, z left-down, y up).
fn iso(p: glam::Vec3) -> Vec2 {
    Vec2::new((p.x - p.z) * 0.866, (p.x + p.z) * 0.5 - p.y)
}

/// A PNG preview of the document, or None when it is empty.
pub fn render(doc: &Document) -> Option<Vec<u8>> {
    // Faces facing the viewer: +X, +Y, +Z.
    let mut faces: Vec<(f32, [Vec2; 4], [u8; 3])> = Vec::new();
    let total: usize = doc.objects.iter().filter(|o| o.visible).map(|o| o.vol.voxel_count()).sum();
    // Very large models: sample every n-th voxel layer for speed.
    let step = if total > 400_000 { ((total as f32 / 400_000.0).cbrt().ceil()) as i32 } else { 1 };
    for o in doc.objects.iter().filter(|o| o.visible) {
        o.vol.for_each(|p, c| {
            if step > 1 && (p.x % step != 0 || p.y % step != 0 || p.z % step != 0) {
                return;
            }
            let _ = c;
            for d in [0usize, 2, 4] {
                let [r, g, b, _] = crate::voxel::unpack(o.vol.face_color(p, d));
                if o.vol.solid(p + DIRS[d] * step) {
                    continue;
                }
                let axis = d / 2;
                let (u, v) = tangents(axis);
                let s = step as f32;
                let mut du = glam::Vec3::ZERO;
                du[u] = s;
                let mut dv = glam::Vec3::ZERO;
                dv[v] = s;
                let mut corner = (p + o.offset).as_vec3();
                corner[axis] += s;
                let q = [iso(corner), iso(corner + du), iso(corner + du + dv), iso(corner + dv)];
                let shade = match axis {
                    1 => 1.0,
                    0 => 0.78,
                    _ => 0.6,
                };
                let k = |x: u8| (x as f32 * shade) as u8;
                let pc = p + o.offset;
                faces.push(((pc.x + pc.y + pc.z) as f32 + axis as f32 * 0.01, q, [k(r), k(g), k(b)]));
            }
        });
    }
    if faces.is_empty() {
        return None;
    }
    faces.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for (_, q, _) in &faces {
        for p in q {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
    }
    let size = SIZE as f32;
    let k = (size * 0.86) / (hi - lo).max_element().max(1e-3);
    let off = Vec2::splat(size * 0.5) - (lo + hi) * 0.5 * k;
    let mut pix = Pixmap::new(SIZE, SIZE)?;
    pix.fill(Color::from_rgba8(0x26, 0x26, 0x28, 255));
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    for (_, q, c) in &faces {
        let mut pb = PathBuilder::new();
        let pt = |p: Vec2| p * k + off;
        let a = pt(q[0]);
        pb.move_to(a.x, a.y);
        for p in &q[1..] {
            let b = pt(*p);
            pb.line_to(b.x, b.y);
        }
        pb.close();
        let Some(path) = pb.finish() else { continue };
        paint.set_color_rgba8(c[0], c[1], c[2], 255);
        pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    let img = image::RgbaImage::from_raw(SIZE, SIZE, pix.take())?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_of_a_cube() {
        let mut d = Document::new(16);
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    d.objects[0].vol.set(IVec3::new(x, y, z), crate::voxel::rgb(200, 100, 50));
                }
            }
        }
        let png = render(&d).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        // The centre is covered by the cube's top face colour.
        let c = img.get_pixel(SIZE / 2, SIZE / 2);
        assert!(c[0] > 150, "{c:?}");
        assert!(render(&Document::new(16)).is_none());
    }
}
