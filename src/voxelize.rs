//! Mesh to voxels, for starting a model from other geometry (the Godot
//! addon sends CSG shapes this way): `mtzd-voxel --voxelize IN.obj OUT.mvox
//! [--vpm N] [--name NAME]`.
//!
//! The input is an OBJ in meters, Y up, with optional vertex colours
//! (`v x y z r g b`). A cell is solid when its centre is inside the mesh
//! (winding along vertical columns), and every exposed face takes the colour
//! of the nearest surface that faces the same way.

use std::collections::HashMap;

use glam::{IVec3, Vec3};

use crate::document::{Document, Rgba};
use crate::mesher::DIRS;
use crate::voxel::{Color, Volume};

/// Largest model side, in cells.
const MAX_SIDE: i32 = 1024;

pub struct Tri {
    pub p: [Vec3; 3],
    pub color: [u8; 3],
}

impl Tri {
    fn normal(&self) -> Vec3 {
        (self.p[1] - self.p[0]).cross(self.p[2] - self.p[0])
    }
}

/// Triangles of an OBJ (polygons are fanned). Vertex colours of a face are
/// averaged; faces without any are light grey.
pub fn parse_obj(text: &str) -> Result<Vec<Tri>, String> {
    let mut verts: Vec<(Vec3, Option<Vec3>)> = Vec::new();
    let mut tris = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut w = line.split_whitespace();
        match w.next() {
            Some("v") => {
                let f: Vec<f32> = w.map(|s| s.parse::<f32>()).collect::<Result<_, _>>().map_err(|e| format!("line {}: {e}", n + 1))?;
                if f.len() < 3 {
                    return Err(format!("line {}: a vertex needs x y z", n + 1));
                }
                let c = (f.len() >= 6).then(|| Vec3::new(f[3], f[4], f[5]));
                verts.push((Vec3::new(f[0], f[1], f[2]), c));
            }
            Some("f") => {
                let mut idx = Vec::new();
                for s in w {
                    let i: i64 = s.split('/').next().unwrap_or("").parse().map_err(|_| format!("line {}: bad face index {s}", n + 1))?;
                    let i = if i < 0 { verts.len() as i64 + i } else { i - 1 };
                    if i < 0 || i as usize >= verts.len() {
                        return Err(format!("line {}: face index {s} out of range", n + 1));
                    }
                    idx.push(i as usize);
                }
                for k in 1..idx.len().saturating_sub(1) {
                    let v = [verts[idx[0]], verts[idx[k]], verts[idx[k + 1]]];
                    let cols: Vec<Vec3> = v.iter().filter_map(|v| v.1).collect();
                    let c = if cols.is_empty() { Vec3::splat(0.8) } else { cols.iter().sum::<Vec3>() / cols.len() as f32 };
                    let c8 = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
                    tris.push(Tri { p: [v[0].0, v[1].0, v[2].0], color: [c8(c.x), c8(c.y), c8(c.z)] });
                }
            }
            _ => {}
        }
    }
    Ok(tris)
}

/// Closest point to `p` on triangle `abc` (Ericson, Real-Time Collision Detection).
fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Voxelize `tris` (meters) at `vpm` cells per meter.
pub fn voxelize(tris: &[Tri], vpm: u32) -> Result<Volume, String> {
    let k = vpm as f32;
    let tris: Vec<Tri> = tris.iter().map(|t| Tri { p: t.p.map(|p| p * k), color: t.color }).filter(|t| t.normal().length_squared() > 1e-12).collect();
    if tris.is_empty() {
        return Err("the mesh has no triangles".into());
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for t in &tris {
        for p in t.p {
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    let (clo, chi) = (lo.floor().as_ivec3(), hi.ceil().as_ivec3());
    let size = chi - clo;
    if size.max_element() > MAX_SIDE {
        return Err(format!("{}×{}×{} cells is too big (at most {MAX_SIDE} a side): lower the voxels per meter", size.x, size.z, size.y));
    }
    let rgb = |c: [u8; 3]| crate::voxel::rgb(c[0], c[1], c[2]);

    // Vertical columns through cell centres (nudged off exact edges), each
    // collecting (height, +1 entering / -1 leaving, triangle).
    let (w, d) = (size.x.max(1) as usize, size.z.max(1) as usize);
    let mut cols: Vec<Vec<(f32, i32, u32)>> = vec![Vec::new(); w * d];
    let (jx, jz) = (0.5 + 1.37e-4, 0.5 + 2.71e-4);
    for (ti, t) in tris.iter().enumerate() {
        let n = t.normal();
        if n.y.abs() < 1e-9 {
            continue;
        }
        let [a, b, c] = t.p;
        let x0 = ((a.x.min(b.x).min(c.x) - jx).ceil() as i32).max(clo.x);
        let x1 = ((a.x.max(b.x).max(c.x) - jx).floor() as i32).min(chi.x - 1);
        let z0 = ((a.z.min(b.z).min(c.z) - jz).ceil() as i32).max(clo.z);
        let z1 = ((a.z.max(b.z).max(c.z) - jz).floor() as i32).min(chi.z - 1);
        let edge = |p: Vec3, q: Vec3, x: f32, z: f32| (q.x - p.x) * (z - p.z) - (q.z - p.z) * (x - p.x);
        for x in x0..=x1 {
            for z in z0..=z1 {
                let (px, pz) = (x as f32 + jx, z as f32 + jz);
                let (e0, e1, e2) = (edge(a, b, px, pz), edge(b, c, px, pz), edge(c, a, px, pz));
                if !((e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0)) {
                    continue;
                }
                // Height of the plane at (px, pz).
                let y = a.y - (n.x * (px - a.x) + n.z * (pz - a.z)) / n.y;
                let s = if n.y < 0.0 { 1 } else { -1 };
                cols[(x - clo.x) as usize * d + (z - clo.z) as usize].push((y, s, ti as u32));
            }
        }
    }
    let mut vol = Volume::default();
    for (i, col) in cols.iter_mut().enumerate() {
        if col.is_empty() {
            continue;
        }
        col.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (x, z) = (clo.x + (i / d) as i32, clo.z + (i % d) as i32);
        let mut wind = 0;
        for j in 0..col.len() {
            let before = wind;
            wind += col[j].1;
            if before <= 0 && wind > 0 {
                // Entering: fill up to where the winding drops back to 0.
                let mut e = j + 1;
                let mut ww = wind;
                while e < col.len() {
                    ww += col[e].1;
                    if ww <= 0 {
                        break;
                    }
                    e += 1;
                }
                let top = col.get(e).map_or(chi.y as f32, |h| h.0);
                let color = rgb(tris[col[j].2 as usize].color);
                for y in ((col[j].0 - 0.5).ceil() as i32)..=((top - 0.5).floor() as i32) {
                    if !vol.solid(IVec3::new(x, y, z)) {
                        vol.set(IVec3::new(x, y, z), color);
                    }
                }
            }
        }
    }

    // Colour exposed faces from the nearest triangle facing the same way.
    const B: i32 = 4;
    let mut grid: HashMap<IVec3, Vec<u32>> = HashMap::new();
    for (ti, t) in tris.iter().enumerate() {
        let (mut a, mut b) = (t.p[0], t.p[0]);
        for p in t.p {
            a = a.min(p);
            b = b.max(p);
        }
        let ga = ((a - 1.5) / B as f32).floor().as_ivec3();
        let gb = ((b + 1.5) / B as f32).floor().as_ivec3();
        for x in ga.x..=gb.x {
            for y in ga.y..=gb.y {
                for z in ga.z..=gb.z {
                    grid.entry(IVec3::new(x, y, z)).or_default().push(ti as u32);
                }
            }
        }
    }
    let normals: Vec<Vec3> = tris.iter().map(|t| t.normal().normalize()).collect();
    let mut cells = Vec::new();
    vol.for_each(|p, _| cells.push(p));
    for p in cells {
        let mut faces = [0 as Color; 6];
        for (dir, n) in DIRS.iter().enumerate() {
            if vol.solid(p + *n) {
                continue;
            }
            let centre = p.as_vec3() + 0.5 + n.as_vec3() * 0.5;
            let Some(near) = grid.get(&(centre / B as f32).floor().as_ivec3()) else { continue };
            let mut best = (f32::MAX, None);
            for &ti in near {
                let t = &tris[ti as usize];
                let dist = (closest(centre, t.p[0], t.p[1], t.p[2]) - centre).length();
                // Surfaces facing away count as further.
                let facing = normals[ti as usize].dot(n.as_vec3());
                let score = dist + if facing > 0.3 { 0.0 } else { 2.0 };
                if score < best.0 {
                    best = (score, Some(t.color));
                }
            }
            if let (_, Some(c)) = best {
                faces[dir] = rgb(c);
            }
        }
        // The voxel takes its most common face colour; the rest are painted.
        let mut count: Vec<(Color, usize)> = Vec::new();
        for f in faces.iter().filter(|f| **f != 0) {
            match count.iter_mut().find(|c| c.0 == *f) {
                Some(c) => c.1 += 1,
                None => count.push((*f, 1)),
            }
        }
        let Some(base) = count.iter().max_by_key(|c| c.1).map(|c| c.0) else { continue };
        vol.set(p, base);
        for (dir, f) in faces.iter().enumerate() {
            if *f != 0 && *f != base {
                vol.set_face(p, dir, *f);
            }
        }
    }
    Ok(vol)
}

/// A one-object document from an OBJ file. Its colours go to the front of
/// the palette.
pub fn document(obj: &str, vpm: u32, name: &str) -> Result<Document, String> {
    let tris = parse_obj(obj)?;
    let mut doc = Document::new(vpm);
    let vol = voxelize(&tris, doc.vpm)?;
    let mut seen: Vec<Rgba> = Vec::new();
    for t in &tris {
        let c = Rgba::from_u8([t.color[0], t.color[1], t.color[2], 255]);
        if !seen.contains(&c) && seen.len() < 16 {
            seen.push(c);
        }
    }
    let to_hex = |c: &Rgba| c.to_hex();
    let fresh: Vec<Rgba> = seen.into_iter().filter(|c| !doc.palette.iter().any(|p| to_hex(p) == to_hex(c))).collect();
    doc.palette.splice(0..0, fresh);
    let o = &mut doc.objects[0];
    o.vol = vol;
    if !name.trim().is_empty() {
        o.name = name.trim().to_string();
    }
    Ok(doc)
}

/// `--voxelize IN.obj OUT.mvox [--vpm N] [--name NAME]`.
pub fn run(args: &[String]) -> Result<String, String> {
    let usage = "usage: mtzd-voxel --voxelize IN.obj OUT.mvox [--vpm N] [--name NAME]";
    let (Some(input), Some(out)) = (args.first(), args.get(1)) else { return Err(usage.into()) };
    let mut vpm = 16;
    let mut name = String::new();
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--vpm" => {
                vpm = args.get(i + 1).and_then(|v| v.parse().ok()).filter(|v| (1..=1024).contains(v)).ok_or("--vpm needs 1–1024")?;
                i += 1;
            }
            "--name" => {
                name = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            o => return Err(format!("unknown option {o}\n{usage}")),
        }
        i += 1;
    }
    let text = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let doc = document(&text, vpm, &name)?;
    crate::io::save(&doc, std::path::Path::new(out), None)?;
    Ok(format!("{} voxels", doc.voxel_count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An axis-aligned box as OBJ, faces wound outward, one colour per face.
    fn box_obj(a: Vec3, b: Vec3, top: &str, side: &str) -> String {
        let mut s = String::new();
        let corners = |i: usize| Vec3::new(if i & 1 != 0 { b.x } else { a.x }, if i & 2 != 0 { b.y } else { a.y }, if i & 4 != 0 { b.z } else { a.z });
        // (corner indices CCW seen from outside, colour)
        let quads = [([2, 6, 7, 3], top), ([0, 1, 5, 4], side), ([0, 2, 3, 1], side), ([4, 5, 7, 6], side), ([0, 4, 6, 2], side), ([1, 3, 7, 5], side)];
        for (q, col) in quads {
            for i in q {
                let p = corners(i);
                s += &format!("v {} {} {} {col}\n", p.x, p.y, p.z);
            }
            s += "f -4 -3 -2 -1\n";
        }
        s
    }

    #[test]
    fn box_fills_and_colours() {
        // 1 m × 0.5 m × 0.25 m at 16 vox/m: 16 × 8 × 4 cells.
        let obj = box_obj(Vec3::ZERO, Vec3::new(1.0, 0.5, 0.25), "0 0 1", "1 0 0");
        let doc = document(&obj, 16, "Box").unwrap();
        let o = &doc.objects[0];
        assert_eq!(o.name, "Box");
        assert_eq!(o.vol.voxel_count(), 16 * 8 * 4);
        assert_eq!(o.vol.bounds(), Some((IVec3::ZERO, IVec3::new(16, 8, 4))));
        let blue = crate::voxel::rgb(0, 0, 255);
        let red = crate::voxel::rgb(255, 0, 0);
        // A top corner voxel: blue on top, red on its sides.
        let p = IVec3::new(0, 7, 0);
        assert_eq!(o.vol.face_color(p, 2), blue);
        assert_eq!(o.vol.face_color(p, 1), red);
        assert_eq!(o.vol.face_color(IVec3::new(5, 3, 0), 5), red);
        assert_eq!(doc.palette[0].to_hex(), "#0000FF");
    }

    #[test]
    fn hole_through_a_box() {
        // A box with a square hole cut down through it (CSG subtraction):
        // outer 8×8, inner 4×4 hole, 2 tall, as the outer box plus an
        // inward-facing inner box.
        let mut obj = box_obj(Vec3::ZERO, Vec3::new(0.5, 0.125, 0.5), "1 1 1", "1 1 1");
        let inner = box_obj(Vec3::new(0.125, -0.1, 0.125), Vec3::new(0.375, 0.3, 0.375), "1 1 1", "1 1 1");
        // Reverse the inner box's winding so it subtracts.
        for l in inner.lines() {
            if let Some(f) = l.strip_prefix("f ") {
                let mut v: Vec<&str> = f.split_whitespace().collect();
                v.reverse();
                obj += &format!("f {}\n", v.join(" "));
            } else {
                obj += &format!("{l}\n");
            }
        }
        let vol = voxelize(&parse_obj(&obj).unwrap(), 16).unwrap();
        assert_eq!(vol.voxel_count(), (64 - 16) * 2);
        assert!(!vol.solid(IVec3::new(4, 0, 4)));
    }
}
