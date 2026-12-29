//! Voxel editing operations behind the tools: brush footprints, stamping,
//! planes, flood fill and whole-object transforms. All work on a `Volume`
//! in object-local cells.

use std::collections::{HashSet, VecDeque};

use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::voxel::{Color, PlaneKey, Volume};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BrushShape {
    #[default]
    Cube,
    Sphere,
    Cylinder,
    Diamond,
}

impl BrushShape {
    pub const ALL: [BrushShape; 4] = [BrushShape::Cube, BrushShape::Sphere, BrushShape::Cylinder, BrushShape::Diamond];

    pub fn label(self) -> &'static str {
        match self {
            BrushShape::Cube => "Cube",
            BrushShape::Sphere => "Sphere",
            BrushShape::Cylinder => "Cylinder",
            BrushShape::Diamond => "Diamond",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brush {
    pub shape: BrushShape,
    /// Diameter in voxels.
    pub size: i32,
    /// Mirror strokes across the world X / Y / Z = 0 planes.
    pub mirror: [bool; 3],
}

impl Default for Brush {
    fn default() -> Self {
        Brush { shape: BrushShape::Cube, size: 1, mirror: [false; 3] }
    }
}

/// Inclusive cell range of a brush of `size` around `c`.
fn range(size: i32) -> (i32, i32) {
    let s = size.max(1);
    (-(s - 1) / 2, s / 2)
}

/// Cells covered by a brush centred on `c`. `axis` is the normal axis of
/// the surface it is used on (cylinders stand along it).
pub fn footprint(b: &Brush, c: IVec3, axis: usize) -> Vec<IVec3> {
    let (lo, hi) = range(b.size);
    let mid = (lo + hi) as f32 / 2.0;
    let r = b.size.max(1) as f32 / 2.0;
    let mut out = Vec::new();
    for z in lo..=hi {
        for y in lo..=hi {
            for x in lo..=hi {
                let d = glam::Vec3::new(x as f32 - mid, y as f32 - mid, z as f32 - mid);
                let inside = match b.shape {
                    BrushShape::Cube => true,
                    BrushShape::Sphere => d.length_squared() <= r * r + 0.25,
                    BrushShape::Cylinder => {
                        let (u, v) = crate::mesher::tangents(axis);
                        d[u] * d[u] + d[v] * d[v] <= r * r + 0.25
                    }
                    BrushShape::Diamond => d.x.abs() + d.y.abs() + d.z.abs() <= r + 0.25,
                };
                if inside {
                    out.push(c + IVec3::new(x, y, z));
                }
            }
        }
    }
    out
}

/// A 2-D footprint on a plane (plane brushes): cells (u, v) around `c`.
pub fn footprint_2d(b: &Brush) -> Vec<IVec2> {
    let (lo, hi) = range(b.size);
    let mid = (lo + hi) as f32 / 2.0;
    let r = b.size.max(1) as f32 / 2.0;
    let mut out = Vec::new();
    for v in lo..=hi {
        for u in lo..=hi {
            let (du, dv) = (u as f32 - mid, v as f32 - mid);
            let inside = match b.shape {
                BrushShape::Cube => true,
                BrushShape::Sphere | BrushShape::Cylinder => du * du + dv * dv <= r * r + 0.25,
                BrushShape::Diamond => du.abs() + dv.abs() <= r + 0.25,
            };
            if inside {
                out.push(IVec2::new(u, v));
            }
        }
    }
    out
}

/// Mirror copies of world cells for the brush's symmetry settings.
pub fn mirrored(b: &Brush, cells: &[IVec3]) -> Vec<IVec3> {
    let mut out: Vec<IVec3> = cells.to_vec();
    for axis in 0..3 {
        if b.mirror[axis] {
            let n = out.len();
            for i in 0..n {
                let mut p = out[i];
                p[axis] = -1 - p[axis];
                out.push(p);
            }
        }
    }
    out.sort_by_key(|p| (p.x, p.y, p.z));
    out.dedup();
    out
}

/// Same for plane cells (the plane coordinate mirrors as a grid line).
pub fn mirrored_planes(b: &Brush, keys: &[PlaneKey]) -> Vec<PlaneKey> {
    let mut out: Vec<PlaneKey> = keys.to_vec();
    for axis in 0..3 {
        if b.mirror[axis] {
            let n = out.len();
            for i in 0..n {
                let mut k = out[i];
                k.pos[axis] = if k.axis as usize == axis { -k.pos[axis] } else { -1 - k.pos[axis] };
                out.push(k);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Erase,
    Paint,
}

/// Apply `op` to cells (object-local). Add only fills empty cells. Returns
/// the number changed.
pub fn stamp(vol: &mut Volume, cells: &[IVec3], op: Op, color: Color) -> usize {
    let mut n = 0;
    for p in cells {
        let changed = match op {
            Op::Add => !vol.solid(*p) && vol.set(*p, color),
            Op::Erase => vol.set(*p, 0),
            Op::Paint => vol.solid(*p) && vol.set(*p, color),
        };
        n += changed as usize;
    }
    n
}

/// Apply `op` to plane cells. Add creates them.
pub fn stamp_planes(vol: &mut Volume, keys: &[PlaneKey], op: Op, color: Color) -> usize {
    let mut n = 0;
    for k in keys {
        let has = vol.plane(*k) >> 24 != 0;
        let changed = match op {
            Op::Add => vol.set_plane(*k, color),
            Op::Erase => has && vol.set_plane(*k, 0),
            Op::Paint => has && vol.set_plane(*k, color),
        };
        n += changed as usize;
    }
    n
}

/// Paint face `dir` of each solid cell whose face is exposed. Returns the
/// number of faces changed.
pub fn stamp_faces(vol: &mut Volume, cells: &[IVec3], dir: usize, color: Color) -> usize {
    let n = crate::mesher::DIRS[dir];
    let mut changed = 0;
    for p in cells {
        if vol.solid(*p) && !vol.solid(*p + n) && vol.set_face(*p, dir, color) {
            changed += 1;
        }
    }
    changed
}

/// The connected same-coloured exposed faces facing `dir` on the layer
/// of `start` (a flat region of one side of the model).
pub fn fill_region_faces(vol: &Volume, start: IVec3, dir: usize, limit: usize) -> Vec<IVec3> {
    let n = crate::mesher::DIRS[dir];
    let exposed = |p: IVec3| vol.solid(p) && !vol.solid(p + n);
    if !exposed(start) {
        return Vec::new();
    }
    let target = vol.face_color(start, dir);
    let (u, v) = crate::mesher::tangents(dir / 2);
    let mut seen = HashSet::from([start]);
    let mut q = VecDeque::from([start]);
    let mut region = Vec::new();
    while let Some(p) = q.pop_front() {
        region.push(p);
        if region.len() >= limit {
            break;
        }
        for (a, s) in [(u, 1), (u, -1), (v, 1), (v, -1)] {
            let mut m = p;
            m[a] += s;
            if !seen.contains(&m) && exposed(m) && vol.face_color(m, dir) == target {
                seen.insert(m);
                q.push_back(m);
            }
        }
    }
    region
}

/// Build Up: grow the face patch `region` (cells facing `dir`) by `layers`
/// voxels outward, each column in the colour its face shows; negative
/// `layers` removes that many layers from the patch inward.
pub fn build_up(vol: &mut Volume, region: &[IVec3], dir: usize, layers: i32) {
    let n = crate::mesher::DIRS[dir];
    if layers > 0 {
        let cols: Vec<Color> = region.iter().map(|c| vol.face_color(*c, dir)).collect();
        for (c, col) in region.iter().zip(cols) {
            for i in 1..=layers {
                let p = *c + n * i;
                if !vol.solid(p) {
                    vol.set(p, col);
                }
            }
        }
    } else {
        for c in region {
            for i in 0..-layers {
                vol.set(*c - n * i, 0);
            }
        }
    }
}

/// Recolour the faces of `fill_region_faces`. Returns the number changed.
pub fn flood_fill_faces(vol: &mut Volume, start: IVec3, dir: usize, color: Color, limit: usize) -> usize {
    if vol.face_color(start, dir) == color {
        return 0;
    }
    let region = fill_region_faces(vol, start, dir, limit);
    for p in &region {
        vol.set_face(*p, dir, color);
    }
    region.len()
}

/// Contiguous voxel fill: the voxels on the model's surface that show the
/// colour of face `dir` of `start` (their own colour or paint) on an
/// exposed face, connected across the surface: through shared faces and
/// edges, so it turns corners, but never through the hidden inside.
pub fn fill_region(vol: &Volume, start: IVec3, dir: usize, limit: usize) -> Vec<IVec3> {
    let target = vol.face_color(start, dir);
    if target >> 24 == 0 {
        return Vec::new();
    }
    let shows = |p: IVec3| vol.solid(p) && crate::mesher::DIRS.iter().enumerate().any(|(d, n)| !vol.solid(p + *n) && vol.face_color(p, d) == target);
    let mut seen = HashSet::from([start]);
    let mut q = VecDeque::from([start]);
    let mut region = Vec::new();
    while let Some(p) = q.pop_front() {
        region.push(p);
        if region.len() >= limit {
            break;
        }
        // Face and edge neighbours (18).
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let d = IVec3::new(x, y, z);
                    let k = x.abs() + y.abs() + z.abs();
                    if k == 0 || k == 3 {
                        continue;
                    }
                    let n = p + d;
                    if !seen.contains(&n) && shows(n) {
                        seen.insert(n);
                        q.push_back(n);
                    }
                }
            }
        }
    }
    region
}

/// Recolour `fill_region`: the colour shown on face `dir` of `start` turns
/// into `color` on those voxels (their own colour and matching paint;
/// faces painted other colours keep their paint). Returns the number of
/// voxels changed.
pub fn flood_fill(vol: &mut Volume, start: IVec3, dir: usize, color: Color, limit: usize) -> usize {
    let target = vol.face_color(start, dir);
    if target == color {
        return 0;
    }
    let region = fill_region(vol, start, dir, limit);
    let mut n = 0;
    for p in &region {
        if recolour_voxel(vol, *p, target, color) {
            n += 1;
        }
    }
    n
}

/// The connected same-coloured plane cells on the grid line of `start`.
pub fn fill_region_planes(vol: &Volume, start: PlaneKey, limit: usize) -> Vec<PlaneKey> {
    let target = vol.plane(start);
    if target >> 24 == 0 {
        return Vec::new();
    }
    let (u, v) = crate::mesher::tangents(start.axis as usize);
    let mut seen = HashSet::from([start]);
    let mut q = VecDeque::from([start]);
    let mut region = Vec::new();
    while let Some(k) = q.pop_front() {
        region.push(k);
        if region.len() >= limit {
            break;
        }
        for (a, s) in [(u, 1), (u, -1), (v, 1), (v, -1)] {
            let mut n = k;
            n.pos[a] += s;
            if !seen.contains(&n) && vol.plane(n) == target {
                seen.insert(n);
                q.push_back(n);
            }
        }
    }
    region
}

/// Recolour connected plane cells of the same colour on one grid plane.
pub fn flood_fill_planes(vol: &mut Volume, start: PlaneKey, color: Color, limit: usize) -> usize {
    if vol.plane(start) == color {
        return 0;
    }
    let region = fill_region_planes(vol, start, limit);
    for k in &region {
        vol.set_plane(*k, color);
    }
    region.len()
}

/// Everything of one colour in a volume (replace colour).
#[derive(Default)]
pub struct Matches {
    pub cells: Vec<IVec3>,
    pub planes: Vec<PlaneKey>,
    pub faces: Vec<(IVec3, usize)>,
}

impl Matches {
    pub fn len(&self) -> usize {
        self.cells.len() + self.planes.len() + self.faces.len()
    }
}

/// The colour a fill at this hit would replace: the plane cell, or the
/// colour shown on the clicked face (painted or the voxel's own).
pub fn fill_target(vol: &Volume, cell: IVec3, dir: usize, plane: Option<PlaneKey>) -> Color {
    match plane {
        Some(k) => vol.plane(k),
        None => vol.face_color(cell, dir),
    }
}

/// Swap colour `from` for `to` on one voxel: its own colour if it is
/// `from`, and any face painted `from`. Faces painted other colours keep
/// their paint (recolouring a voxel would otherwise drop it).
pub fn recolour_voxel(vol: &mut Volume, p: IVec3, from: Color, to: Color) -> bool {
    let base = vol.get(p);
    if base >> 24 == 0 {
        return false;
    }
    let faces: [Color; 6] = std::array::from_fn(|d| vol.face_color(p, d));
    let mut changed = false;
    if base == from {
        vol.set(p, to);
        for (d, f) in faces.iter().enumerate() {
            if *f != from {
                vol.set_face(p, d, *f);
            }
        }
        changed = true;
    } else {
        for (d, f) in faces.iter().enumerate() {
            if *f == from {
                changed |= vol.set_face(p, d, to);
            }
        }
    }
    changed
}

/// Whether voxel `p` shows `c` anywhere: its colour or a painted face.
fn voxel_has(vol: &Volume, p: IVec3, base: Color, c: Color) -> bool {
    base == c || (0..6).any(|d| vol.face_color(p, d) == c)
}

/// Every place showing `target`, connected or not: plane cells, plus
/// voxels (or, with `faces`, the exposed faces of any side).
pub fn colour_matches(vol: &Volume, target: Color, faces: bool, limit: usize) -> Matches {
    let mut m = Matches::default();
    if target >> 24 == 0 {
        return m;
    }
    vol.for_each_plane(|k, c| {
        if c == target && m.len() < limit {
            m.planes.push(k);
        }
    });
    vol.for_each(|p, c| {
        if m.len() >= limit {
            return;
        }
        if !faces {
            if voxel_has(vol, p, c, target) {
                m.cells.push(p);
            }
            return;
        }
        for (d, n) in crate::mesher::DIRS.iter().enumerate() {
            if !vol.solid(p + *n) && vol.face_color(p, d) == target {
                m.faces.push((p, d));
            }
        }
    });
    m
}

/// Replace colour: recolour every match of `target`. Returns the number changed.
pub fn replace_colour(vol: &mut Volume, target: Color, faces: bool, color: Color, limit: usize) -> usize {
    if target == color {
        return 0;
    }
    let m = colour_matches(vol, target, faces, limit);
    for p in &m.cells {
        recolour_voxel(vol, *p, target, color);
    }
    for k in &m.planes {
        vol.set_plane(*k, color);
    }
    for (p, d) in &m.faces {
        vol.set_face(*p, *d, color);
    }
    m.len()
}

/// Rebuild a volume through a cell mapping (flip / rotate). Planes map
/// through `plane_map`.
/// Painted faces follow their voxel; `normal` maps face directions.
fn remap(vol: &Volume, cell: impl Fn(IVec3) -> IVec3, plane: impl Fn(PlaneKey) -> PlaneKey, normal: impl Fn(IVec3) -> IVec3) -> Volume {
    let mut out = Volume::default();
    vol.for_each(|p, c| {
        out.set(cell(p), c);
    });
    vol.for_each_plane(|k, c| {
        out.set_plane(plane(k), c);
    });
    vol.for_each_face(|p, d, c| {
        let n = normal(crate::mesher::DIRS[d]);
        if let Some(nd) = crate::mesher::DIRS.iter().position(|x| *x == n) {
            out.set_face(cell(p), nd, c);
        }
    });
    out
}

/// A quarter turn or mirror of a whole volume, with the matching map for
/// points (custom origins).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// `n` quarter turns about `axis`, as `rotate90`.
    Rotate(usize, i32),
    Flip(usize),
}

impl Turn {
    pub fn apply(&self, vol: &Volume) -> Volume {
        match *self {
            Turn::Flip(a) => flip(vol, a),
            Turn::Rotate(a, n) => {
                let mut v = vol.clone();
                for _ in 0..n.rem_euclid(4) {
                    v = rotate90(&v, a);
                }
                v
            }
        }
    }

    /// Where local point `p` (continuous voxel units) lands, for a volume
    /// with bounds `lo..hi` before the turn.
    pub fn map_point(&self, lo: IVec3, hi: IVec3, p: Vec3) -> Vec3 {
        let (lo, hi) = (lo.as_vec3(), hi.as_vec3());
        match *self {
            Turn::Flip(a) => {
                let mut q = p;
                q[a] = lo[a] + hi[a] - p[a];
                q
            }
            Turn::Rotate(axis, n) => {
                let (a, b) = crate::mesher::tangents(axis);
                let (mut p, mut hi) = (p, hi);
                for _ in 0..n.rem_euclid(4) {
                    // Same as rotate90's cells: (pa, pb) -> (-pb, pa), kept
                    // at the minimum corner.
                    let mut q = p;
                    q[a] = lo[a] + (hi[b] - p[b]);
                    q[b] = lo[b] + (p[a] - lo[a]);
                    let mut h = hi;
                    h[a] = lo[a] + (hi[b] - lo[b]);
                    h[b] = lo[b] + (hi[a] - lo[a]);
                    p = q;
                    hi = h;
                }
                p
            }
        }
    }
}

/// Mirror across the object's centre along `axis`.
pub fn flip(vol: &Volume, axis: usize) -> Volume {
    let Some((lo, hi)) = vol.bounds() else { return vol.clone() };
    let s = lo[axis] + hi[axis] - 1;
    remap(
        vol,
        |mut p| {
            p[axis] = s - p[axis];
            p
        },
        |mut k| {
            k.pos[axis] = if k.axis as usize == axis { s + 1 - k.pos[axis] } else { s - k.pos[axis] };
            k
        },
        |mut n| {
            n[axis] = -n[axis];
            n
        },
    )
}

/// Rotate 90° about `axis` (counter-clockwise looking down the axis),
/// keeping the minimum corner in place.
pub fn rotate90(vol: &Volume, axis: usize) -> Volume {
    let Some((lo, hi)) = vol.bounds() else { return vol.clone() };
    let (a, b) = crate::mesher::tangents(axis);
    // (pa, pb) -> (-pb, pa) around the box, then shifted back to lo.
    let size_b = hi[b] - lo[b];
    let cell = move |p: IVec3| {
        let mut q = p;
        q[a] = lo[a] + (size_b - 1 - (p[b] - lo[b]));
        q[b] = lo[b] + (p[a] - lo[a]);
        q
    };
    let normal = move |n: IVec3| {
        let mut q = n;
        q[a] = -n[b];
        q[b] = n[a];
        q
    };
    remap(vol, cell, move |k| {
        let ax = k.axis as usize;
        let mut q = k.pos;
        if ax == axis {
            q = cell(k.pos);
            PlaneKey { axis: k.axis, pos: q }
        } else if ax == a {
            // A plane normal to a becomes normal to b.
            q[a] = lo[a] + (size_b - 1 - (k.pos[b] - lo[b]));
            q[b] = lo[b] + (k.pos[a] - lo[a]);
            PlaneKey { axis: b as u8, pos: q }
        } else {
            // Normal to b becomes normal to a; its grid line flips.
            q[a] = lo[a] + (size_b - (k.pos[b] - lo[b]));
            q[b] = lo[b] + (k.pos[a] - lo[a]);
            PlaneKey { axis: a as u8, pos: q }
        }
    }, normal)
}


/// Remove interior voxels, keeping a shell `thickness` thick.
pub fn hollow(vol: &Volume, thickness: i32) -> Volume {
    let mut out = vol.clone();
    let t = thickness.max(1);
    let mut remove = Vec::new();
    vol.for_each(|p, _| {
        let mut buried = true;
        'outer: for dz in -t..=t {
            for dy in -t..=t {
                for dx in -t..=t {
                    if dx.abs() + dy.abs() + dz.abs() > t {
                        continue;
                    }
                    if !vol.solid(p + IVec3::new(dx, dy, dz)) {
                        buried = false;
                        break 'outer;
                    }
                }
            }
        }
        if buried {
            remove.push(p);
        }
    });
    for p in remove {
        out.set(p, 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::rgb;

    #[test]
    fn footprints() {
        let b = Brush { size: 3, ..Default::default() };
        assert_eq!(footprint(&b, IVec3::ZERO, 1).len(), 27);
        let s = Brush { size: 5, shape: BrushShape::Sphere, ..Default::default() };
        let n = footprint(&s, IVec3::ZERO, 1).len();
        assert!((60..=90).contains(&n), "{n}");
        let even = Brush { size: 2, ..Default::default() };
        assert_eq!(footprint(&even, IVec3::ZERO, 1).len(), 8);
    }

    #[test]
    fn mirror_x() {
        let b = Brush { mirror: [true, false, false], ..Default::default() };
        let m = mirrored(&b, &[IVec3::new(2, 0, 0)]);
        assert_eq!(m, vec![IVec3::new(-3, 0, 0), IVec3::new(2, 0, 0)]);
    }

    #[test]
    fn fill_and_flip() {
        let mut v = Volume::default();
        for x in 0..4 {
            v.set(IVec3::new(x, 0, 0), rgb(1, 1, 1));
        }
        v.set(IVec3::new(5, 0, 0), rgb(1, 1, 1));
        assert_eq!(flood_fill(&mut v, IVec3::ZERO, 2, rgb(2, 2, 2), 1000), 4);
        let f = flip(&v, 0);
        assert_eq!(f.get(IVec3::ZERO), rgb(1, 1, 1));
        assert_eq!(f.get(IVec3::new(5, 0, 0)), rgb(2, 2, 2));
    }

    #[test]
    fn turns_map_points_like_cells() {
        // A cell's centre maps to the centre of the cell it moves to.
        let mut v = Volume::default();
        v.set(IVec3::new(1, 2, 3), rgb(1, 1, 1));
        v.set(IVec3::new(4, 2, 5), rgb(2, 2, 2));
        v.set(IVec3::new(2, 6, 3), rgb(3, 3, 3));
        let (lo, hi) = v.bounds().unwrap();
        for t in [Turn::Rotate(0, 1), Turn::Rotate(1, 1), Turn::Rotate(2, 3), Turn::Rotate(1, 2), Turn::Flip(0), Turn::Flip(2)] {
            let out = t.apply(&v);
            let q = t.map_point(lo, hi, IVec3::new(4, 2, 5).as_vec3() + Vec3::splat(0.5));
            let c = (q - Vec3::splat(0.5)).round().as_ivec3();
            assert_eq!(out.get(c), rgb(2, 2, 2), "{t:?}");
        }
    }

    #[test]
    fn face_paint_and_fill() {
        let mut v = Volume::default();
        for x in 0..4 {
            for z in 0..3 {
                v.set(IVec3::new(x, 0, z), rgb(1, 1, 1));
            }
        }
        // Top faces only; the side faces keep the voxel colour.
        assert_eq!(stamp_faces(&mut v, &[IVec3::new(0, 0, 0), IVec3::new(1, 0, 0)], 2, rgb(9, 0, 0)), 2);
        assert_eq!(v.face_color(IVec3::new(0, 0, 0), 2), rgb(9, 0, 0));
        assert_eq!(v.face_color(IVec3::new(0, 0, 0), 1), rgb(1, 1, 1));
        // The rest of the top in one fill: 12 faces minus the 2 painted.
        assert_eq!(flood_fill_faces(&mut v, IVec3::new(3, 0, 2), 2, rgb(0, 9, 0), 1000), 10);
        // Replace colour reaches pieces that don't touch.
        let mut w = Volume::default();
        w.set(IVec3::ZERO, rgb(1, 1, 1));
        w.set(IVec3::new(5, 0, 0), rgb(1, 1, 1));
        w.set(IVec3::new(9, 0, 0), rgb(2, 2, 2));
        assert_eq!(replace_colour(&mut w, rgb(1, 1, 1), false, rgb(3, 3, 3), 1000), 2);
        assert_eq!(w.get(IVec3::new(5, 0, 0)), rgb(3, 3, 3));
        assert_eq!(w.get(IVec3::new(9, 0, 0)), rgb(2, 2, 2));
        // Painted faces of other colours survive a voxel replace; faces
        // painted the colour change with it.
        let mut u = Volume::default();
        u.set(IVec3::ZERO, rgb(5, 5, 5));
        u.set(IVec3::X, rgb(5, 5, 5));
        u.set(IVec3::new(4, 0, 0), rgb(6, 6, 6));
        u.set_face(IVec3::ZERO, 2, rgb(7, 7, 7));
        u.set_face(IVec3::new(4, 0, 0), 2, rgb(5, 5, 5));
        assert_eq!(replace_colour(&mut u, rgb(5, 5, 5), false, rgb(8, 8, 8), 1000), 3);
        assert_eq!(u.get(IVec3::ZERO), rgb(8, 8, 8));
        assert_eq!(u.face_color(IVec3::ZERO, 2), rgb(7, 7, 7), "other paint kept");
        assert_eq!(u.face_color(IVec3::new(4, 0, 0), 2), rgb(8, 8, 8), "matching paint swapped");
        assert_eq!(u.get(IVec3::new(4, 0, 0)), rgb(6, 6, 6));
        // So does a contiguous voxel fill.
        assert_eq!(flood_fill(&mut u, IVec3::ZERO, 3, rgb(9, 9, 9), 1000), 2);
        assert_eq!(u.face_color(IVec3::ZERO, 2), rgb(7, 7, 7));
        assert_eq!(u.face_color(IVec3::ZERO, 3), rgb(9, 9, 9));
        // Clicking paint fills the connected paint, around corners, not
        // the voxels' own colour under it.
        let mut cube = Volume::default();
        for x in 0..3 {
            for y in 0..3 {
                for z in 0..3 {
                    cube.set(IVec3::new(x, y, z), rgb(1, 1, 1));
                }
            }
        }
        cube.set_face(IVec3::new(1, 2, 1), 2, rgb(4, 4, 4)); // top middle
        cube.set_face(IVec3::new(2, 2, 1), 2, rgb(4, 4, 4)); // top edge
        cube.set_face(IVec3::new(2, 2, 1), 0, rgb(4, 4, 4)); // around the corner (+X side)
        cube.set_face(IVec3::new(2, 1, 1), 0, rgb(4, 4, 4));
        cube.set_face(IVec3::new(0, 0, 0), 1, rgb(4, 4, 4)); // far away, not connected
        assert_eq!(fill_region(&cube, IVec3::new(1, 2, 1), 2, 1000).len(), 3);
        flood_fill(&mut cube, IVec3::new(1, 2, 1), 2, rgb(6, 6, 6), 1000);
        assert_eq!(cube.face_color(IVec3::new(2, 1, 1), 0), rgb(6, 6, 6));
        assert_eq!(cube.face_color(IVec3::new(0, 0, 0), 1), rgb(4, 4, 4));
        assert_eq!(cube.get(IVec3::new(1, 2, 1)), rgb(1, 1, 1), "the colour under the paint stays");
        // The inside doesn't connect two separate surfaces of one colour.
        let mut h = Volume::default();
        for x in 0..5 {
            h.set(IVec3::new(x, 0, 0), rgb(1, 1, 1));
        }
        h.set_face(IVec3::new(2, 0, 0), 2, rgb(3, 3, 3));
        h.set_face(IVec3::new(2, 0, 0), 3, rgb(3, 3, 3));
        h.set_face(IVec3::new(2, 0, 0), 4, rgb(3, 3, 3));
        h.set_face(IVec3::new(2, 0, 0), 5, rgb(3, 3, 3));
        assert_eq!(fill_region(&h, IVec3::ZERO, 2, 1000).len(), 2, "a painted band splits the bar");
        // Faces: only the sides showing the colour, on every piece.
        w.set_face(IVec3::new(9, 0, 0), 2, rgb(3, 3, 3));
        assert_eq!(replace_colour(&mut w, rgb(3, 3, 3), true, rgb(4, 4, 4), 1000), 6 + 6 + 1);
        assert_eq!(w.face_color(IVec3::new(9, 0, 0), 2), rgb(4, 4, 4));
        assert_eq!(w.face_color(IVec3::new(9, 0, 0), 3), rgb(2, 2, 2));
        assert_eq!(v.face_count(), 12);
        // Buried faces aren't paintable.
        v.set(IVec3::new(0, 1, 0), rgb(1, 1, 1));
        assert_eq!(stamp_faces(&mut v, &[IVec3::new(0, 0, 0)], 2, rgb(5, 5, 5)), 0);
    }

    #[test]
    fn faces_follow_flip_and_rotate() {
        let mut v = Volume::default();
        v.set(IVec3::new(0, 0, 0), rgb(1, 1, 1));
        v.set(IVec3::new(1, 0, 0), rgb(1, 1, 1));
        v.set_face(IVec3::new(1, 0, 0), 0, rgb(9, 9, 9)); // +X face of the right voxel
        let f = flip(&v, 0);
        assert_eq!(f.face_color(IVec3::new(0, 0, 0), 1), rgb(9, 9, 9));
        let r = rotate90(&v, 1);
        assert_eq!(r.face_count(), 1);
        let mut seen = None;
        r.for_each_face(|p, d, _| seen = Some((p, d)));
        let (p, d) = seen.unwrap();
        // +X turns into a Z direction about Y.
        assert!(d == 4 || d == 5, "{d}");
        assert!(r.solid(p));
    }

    #[test]
    fn rotate_keeps_count() {
        let mut v = Volume::default();
        for x in 0..5 {
            v.set(IVec3::new(x, 0, 0), rgb(1, 1, 1));
        }
        v.set_plane(PlaneKey { axis: 0, pos: IVec3::new(5, 0, 0) }, rgb(3, 3, 3));
        let r = rotate90(&v, 1);
        assert_eq!(r.voxel_count(), 5);
        assert_eq!(r.plane_count(), 1);
        let (lo, hi) = r.bounds().unwrap();
        let size = hi - lo;
        assert_eq!(size.x, 1);
    }

    #[test]
    fn hollow_cube() {
        let mut v = Volume::default();
        for z in 0..5 {
            for y in 0..5 {
                for x in 0..5 {
                    v.set(IVec3::new(x, y, z), rgb(1, 1, 1));
                }
            }
        }
        assert_eq!(hollow(&v, 1).voxel_count(), 125 - 27);
    }
}
