//! Sparse voxel storage. A `Volume` is a map of 32³ chunks shared through
//! `Arc`, so cloning a document for undo is cheap and an edit copies only the
//! chunks it touches. Each chunk also holds the planes (zero-thickness,
//! one-voxel squares) whose grid position falls inside it.
//!
//! Coordinates are integer voxel cells: cell (x, y, z) spans
//! [x, x+1) × [y, y+1) × [z, z+1) in voxel units, Y up.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{IVec3, Vec3};

pub const CS: i32 = 32;
pub const CS3: usize = (CS * CS * CS) as usize;

/// Packed RGBA (r in the low byte). Alpha 0 means empty.
pub type Color = u32;

pub fn pack(c: [u8; 4]) -> Color {
    u32::from_le_bytes(c)
}

pub fn unpack(c: Color) -> [u8; 4] {
    c.to_le_bytes()
}

/// An opaque colour from RGB bytes.
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    pack([r, g, b, 255])
}

static REV: AtomicU64 = AtomicU64::new(1);

/// A fresh revision number (mesh caches compare them).
pub fn next_rev() -> u64 {
    REV.fetch_add(1, Ordering::Relaxed)
}

pub fn chunk_of(p: IVec3) -> IVec3 {
    IVec3::new(p.x.div_euclid(CS), p.y.div_euclid(CS), p.z.div_euclid(CS))
}

fn local(p: IVec3) -> usize {
    let l = IVec3::new(p.x.rem_euclid(CS), p.y.rem_euclid(CS), p.z.rem_euclid(CS));
    idx(l.x, l.y, l.z)
}

#[inline]
pub fn idx(x: i32, y: i32, z: i32) -> usize {
    (x + (y + z * CS) * CS) as usize
}

/// A plane cell: axis 0/1/2 (X/Y/Z) is its normal, `pos[axis]` the grid
/// line it lies on and the other two components the cell it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlaneKey {
    pub axis: u8,
    pub pos: IVec3,
}

impl PartialOrd for PlaneKey {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for PlaneKey {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.axis, self.pos.to_array()).cmp(&(o.axis, o.pos.to_array()))
    }
}

impl PlaneKey {
    fn local_key(&self) -> u32 {
        (local(self.pos) as u32) | ((self.axis as u32) << 15)
    }

    fn from_local(chunk: IVec3, k: u32) -> PlaneKey {
        let i = (k & 0x7FFF) as i32;
        let l = IVec3::new(i % CS, (i / CS) % CS, i / (CS * CS));
        PlaneKey { axis: (k >> 15) as u8, pos: chunk * CS + l }
    }

    /// The two cells on either side of the plane.
    pub fn sides(&self) -> (IVec3, IVec3) {
        let mut a = self.pos;
        a[self.axis as usize] -= 1;
        (a, self.pos)
    }
}

#[derive(Clone)]
pub struct Chunk {
    pub data: Box<[Color]>,
    /// Solid voxel count.
    pub count: u32,
    /// Planes keyed by local index | axis << 15.
    pub planes: BTreeMap<u32, Color>,
    /// Painted faces keyed by local index * 8 + direction (see
    /// `mesher::DIRS`); faces not in here show the voxel's colour.
    pub faces: BTreeMap<u32, Color>,
    pub rev: u64,
}

impl Chunk {
    fn new() -> Chunk {
        Chunk { data: vec![0; CS3].into_boxed_slice(), count: 0, planes: BTreeMap::new(), faces: BTreeMap::new(), rev: next_rev() }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0 && self.planes.is_empty()
    }

    /// A chunk from raw cells (`CS3` long) and planes.
    pub fn from_parts(mut data: Vec<Color>, planes: BTreeMap<u32, Color>, mut faces: BTreeMap<u32, Color>) -> Chunk {
        data.resize(CS3, 0);
        let mut count = 0;
        for v in data.iter_mut() {
            if *v >> 24 == 0 {
                *v = 0;
            } else {
                count += 1;
            }
        }
        faces.retain(|k, _| data.get((*k / 8) as usize).is_some_and(|v| *v != 0) && k % 8 < 6);
        Chunk { data: data.into_boxed_slice(), count, planes, faces, rev: next_rev() }
    }
}

#[derive(Clone, Default)]
pub struct Volume {
    pub chunks: HashMap<IVec3, Arc<Chunk>>,
    /// Changes on every edit (mesh caches compare it).
    pub rev: u64,
}

impl Volume {
    pub fn get(&self, p: IVec3) -> Color {
        match self.chunks.get(&chunk_of(p)) {
            Some(c) => c.data[local(p)],
            None => 0,
        }
    }

    pub fn solid(&self, p: IVec3) -> bool {
        self.get(p) >> 24 != 0
    }

    fn chunk_mut(&mut self, key: IVec3) -> &mut Chunk {
        self.rev = next_rev();
        let arc = self.chunks.entry(key).or_insert_with(|| Arc::new(Chunk::new()));
        let c = Arc::make_mut(arc);
        c.rev = next_rev();
        c
    }

    /// Set a voxel (0 clears it). Returns whether it changed.
    pub fn set(&mut self, p: IVec3, color: Color) -> bool {
        let key = chunk_of(p);
        if self.get(p) == color {
            return false;
        }
        let c = self.chunk_mut(key);
        let i = local(p);
        let was = c.data[i] >> 24 != 0;
        let now = color >> 24 != 0;
        c.data[i] = if now { color } else { 0 };
        // A recoloured or removed voxel loses its painted faces.
        if !c.faces.is_empty() {
            let k = i as u32 * 8;
            let keys: Vec<u32> = c.faces.range(k..k + 8).map(|(k, _)| *k).collect();
            for k in keys {
                c.faces.remove(&k);
            }
        }
        if was && !now {
            c.count -= 1;
        } else if !was && now {
            c.count += 1;
        }
        if c.is_empty() {
            self.chunks.remove(&key);
        }
        true
    }

    /// Colour of face `dir` (index into `mesher::DIRS`) of voxel `p`.
    pub fn face_color(&self, p: IVec3, dir: usize) -> Color {
        match self.chunks.get(&chunk_of(p)) {
            Some(c) => {
                let i = local(p);
                let v = c.data[i];
                if v == 0 || c.faces.is_empty() {
                    return v;
                }
                c.faces.get(&(i as u32 * 8 + dir as u32)).copied().unwrap_or(v)
            }
            None => 0,
        }
    }

    /// Paint one face of a solid voxel. Returns whether it changed.
    pub fn set_face(&mut self, p: IVec3, dir: usize, color: Color) -> bool {
        let base = self.get(p);
        if base == 0 || self.face_color(p, dir) == color {
            return false;
        }
        let c = self.chunk_mut(chunk_of(p));
        let k = local(p) as u32 * 8 + dir as u32;
        if color == base {
            c.faces.remove(&k);
        } else {
            c.faces.insert(k, color);
        }
        true
    }

    /// Every painted face: (cell, direction, colour).
    pub fn for_each_face(&self, mut f: impl FnMut(IVec3, usize, Color)) {
        for (key, c) in &self.chunks {
            for (k, col) in &c.faces {
                let i = (k / 8) as i32;
                f(*key * CS + IVec3::new(i % CS, (i / CS) % CS, i / (CS * CS)), (k % 8) as usize, *col);
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn face_count(&self) -> usize {
        self.chunks.values().map(|c| c.faces.len()).sum()
    }

    /// Insert a whole chunk (loading). Empty chunks are dropped.
    pub fn insert_chunk(&mut self, key: IVec3, c: Chunk) {
        self.rev = next_rev();
        if c.is_empty() {
            self.chunks.remove(&key);
        } else {
            self.chunks.insert(key, Arc::new(c));
        }
    }

    pub fn plane(&self, k: PlaneKey) -> Color {
        self.chunks.get(&chunk_of(k.pos)).and_then(|c| c.planes.get(&k.local_key()).copied()).unwrap_or(0)
    }

    pub fn set_plane(&mut self, k: PlaneKey, color: Color) -> bool {
        if self.plane(k) == color {
            return false;
        }
        let key = chunk_of(k.pos);
        let c = self.chunk_mut(key);
        if color >> 24 == 0 {
            c.planes.remove(&k.local_key());
        } else {
            c.planes.insert(k.local_key(), color);
        }
        if c.is_empty() {
            self.chunks.remove(&key);
        }
        true
    }

    pub fn voxel_count(&self) -> usize {
        self.chunks.values().map(|c| c.count as usize).sum()
    }

    pub fn plane_count(&self) -> usize {
        self.chunks.values().map(|c| c.planes.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Every solid voxel.
    pub fn for_each(&self, mut f: impl FnMut(IVec3, Color)) {
        for (key, c) in &self.chunks {
            if c.count == 0 {
                continue;
            }
            let base = *key * CS;
            for z in 0..CS {
                for y in 0..CS {
                    for x in 0..CS {
                        let v = c.data[idx(x, y, z)];
                        if v >> 24 != 0 {
                            f(base + IVec3::new(x, y, z), v);
                        }
                    }
                }
            }
        }
    }

    /// Every plane cell.
    pub fn for_each_plane(&self, mut f: impl FnMut(PlaneKey, Color)) {
        for (key, c) in &self.chunks {
            for (k, col) in &c.planes {
                f(PlaneKey::from_local(*key, *k), *col);
            }
        }
    }

    /// Exact bounds of the content as (min cell, max cell + 1).
    pub fn bounds(&self) -> Option<(IVec3, IVec3)> {
        let mut lo = IVec3::splat(i32::MAX);
        let mut hi = IVec3::splat(i32::MIN);
        let mut any = false;
        for (key, c) in &self.chunks {
            // Whole-chunk test first: skip chunks already inside the box.
            let base = *key * CS;
            if any && base.cmpge(lo).all() && (base + CS).cmple(hi).all() {
                continue;
            }
            if c.count > 0 {
                for z in 0..CS {
                    for y in 0..CS {
                        for x in 0..CS {
                            if c.data[idx(x, y, z)] >> 24 != 0 {
                                let p = base + IVec3::new(x, y, z);
                                lo = lo.min(p);
                                hi = hi.max(p + 1);
                                any = true;
                            }
                        }
                    }
                }
            }
            for k in c.planes.keys() {
                let pk = PlaneKey::from_local(*key, *k);
                let mut a = pk.pos;
                let mut b = pk.pos + 1;
                b[pk.axis as usize] = pk.pos[pk.axis as usize];
                a[pk.axis as usize] = pk.pos[pk.axis as usize];
                lo = lo.min(a);
                hi = hi.max(b);
                any = true;
            }
        }
        any.then_some((lo, hi))
    }

    /// Coarse bounds from the chunk keys (fast; for ray clipping).
    pub fn chunk_bounds(&self) -> Option<(IVec3, IVec3)> {
        let mut it = self.chunks.keys();
        let first = *it.next()?;
        let (mut lo, mut hi) = (first, first);
        for k in it {
            lo = lo.min(*k);
            hi = hi.max(*k);
        }
        Some((lo * CS, (hi + 1) * CS))
    }
}

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The solid cell hit, or for a plane the cell the ray came from.
    pub cell: IVec3,
    /// Face normal pointing back toward the ray origin.
    pub normal: IVec3,
    pub t: f32,
    pub plane: Option<PlaneKey>,
}

impl Hit {
    /// Where a new voxel goes when building onto this hit.
    pub fn place_cell(&self) -> IVec3 {
        if self.plane.is_some() { self.cell } else { self.cell + self.normal }
    }
}

/// March a ray through the volume (DDA). `origin` and `dir` are in voxel
/// units, `dir` need not be normalised; `t` is in units of `dir`.
pub fn raycast(vol: &Volume, origin: Vec3, dir: Vec3, max_t: f32) -> Option<Hit> {
    let (lo, hi) = vol.chunk_bounds()?;
    let (lo, hi) = (lo.as_vec3() - 1.0, hi.as_vec3() + 1.0);
    // Clip the ray to the content box.
    let inv = Vec3::ONE / dir;
    let t0 = (lo - origin) * inv;
    let t1 = (hi - origin) * inv;
    let tmin = t0.min(t1).max_element().max(0.0);
    let tmax = t0.max(t1).min_element().min(max_t);
    if tmin > tmax {
        return None;
    }
    let start = origin + dir * (tmin + 1e-4);
    let mut cell = start.floor().as_ivec3();
    let step = IVec3::new(sign(dir.x), sign(dir.y), sign(dir.z));
    let next_boundary = |c: i32, s: i32| if s > 0 { (c + 1) as f32 } else { c as f32 };
    let mut t_max = Vec3::new(
        axis_t(next_boundary(cell.x, step.x), origin.x, inv.x),
        axis_t(next_boundary(cell.y, step.y), origin.y, inv.y),
        axis_t(next_boundary(cell.z, step.z), origin.z, inv.z),
    );
    let t_delta = Vec3::new((inv.x).abs(), (inv.y).abs(), (inv.z).abs());
    let mut t = tmin;
    let mut normal = IVec3::ZERO;
    if vol.solid(cell) {
        return Some(Hit { cell, normal, t, plane: None });
    }
    for _ in 0..4096 {
        let axis = if t_max.x < t_max.y { if t_max.x < t_max.z { 0 } else { 2 } } else if t_max.y < t_max.z { 1 } else { 2 };
        t = t_max[axis];
        if t > tmax {
            return None;
        }
        let from = cell;
        cell[axis] += step[axis];
        t_max[axis] += t_delta[axis];
        normal = IVec3::ZERO;
        normal[axis] = -step[axis];
        // A plane on the boundary just crossed.
        let mut pos = from;
        if step[axis] > 0 {
            pos[axis] += 1;
        }
        let pk = PlaneKey { axis: axis as u8, pos };
        if vol.plane(pk) >> 24 != 0 {
            return Some(Hit { cell: from, normal, t, plane: Some(pk) });
        }
        if vol.solid(cell) {
            return Some(Hit { cell, normal, t, plane: None });
        }
    }
    let _ = normal;
    None
}

fn sign(v: f32) -> i32 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

fn axis_t(boundary: f32, o: f32, inv: f32) -> f32 {
    if inv.is_finite() { (boundary - o) * inv } else { f32::INFINITY }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_and_cow() {
        let mut v = Volume::default();
        assert!(v.set(IVec3::new(-1, 0, 40), rgb(255, 0, 0)));
        assert_eq!(v.get(IVec3::new(-1, 0, 40)), rgb(255, 0, 0));
        let snap = v.clone();
        v.set(IVec3::new(-1, 0, 40), 0);
        assert_eq!(v.voxel_count(), 0);
        assert!(v.chunks.is_empty());
        assert_eq!(snap.voxel_count(), 1);
    }

    #[test]
    fn painted_faces() {
        let mut v = Volume::default();
        let p = IVec3::new(3, -2, 40);
        v.set(p, rgb(1, 1, 1));
        assert!(v.set_face(p, 2, rgb(9, 0, 0)));
        assert_eq!(v.face_color(p, 2), rgb(9, 0, 0));
        assert_eq!(v.face_color(p, 3), rgb(1, 1, 1));
        let mut seen = vec![];
        v.for_each_face(|q, d, c| seen.push((q, d, c)));
        assert_eq!(seen, vec![(p, 2, rgb(9, 0, 0))]);
        // Painting back to the voxel colour drops the override.
        v.set_face(p, 2, rgb(1, 1, 1));
        assert_eq!(v.face_count(), 0);
        v.set_face(p, 4, rgb(5, 5, 5));
        v.set(p, rgb(2, 2, 2));
        assert_eq!(v.face_count(), 0);
        assert!(!v.set_face(IVec3::ZERO, 0, rgb(1, 1, 1)));
    }

    #[test]
    fn planes_roundtrip() {
        let mut v = Volume::default();
        let k = PlaneKey { axis: 1, pos: IVec3::new(-3, 32, 5) };
        v.set_plane(k, rgb(1, 2, 3));
        let mut seen = vec![];
        v.for_each_plane(|k, c| seen.push((k, c)));
        assert_eq!(seen, vec![(k, rgb(1, 2, 3))]);
        assert_eq!(v.bounds(), Some((IVec3::new(-3, 32, 5), IVec3::new(-2, 32, 6))));
    }

    #[test]
    fn ray_hits_face() {
        let mut v = Volume::default();
        v.set(IVec3::new(2, 0, 0), rgb(9, 9, 9));
        let h = raycast(&v, Vec3::new(-5.0, 0.5, 0.5), Vec3::X, 100.0).unwrap();
        assert_eq!(h.cell, IVec3::new(2, 0, 0));
        assert_eq!(h.normal, IVec3::new(-1, 0, 0));
        assert_eq!(h.place_cell(), IVec3::new(1, 0, 0));
        // From above.
        let h = raycast(&v, Vec3::new(2.5, 10.0, 0.5), -Vec3::Y, 100.0).unwrap();
        assert_eq!(h.normal, IVec3::Y);
    }

    #[test]
    fn ray_hits_plane_lying_on_a_face() {
        let mut v = Volume::default();
        v.set(IVec3::new(5, 2, -1), rgb(9, 9, 9));
        let k = PlaneKey { axis: 0, pos: IVec3::new(6, 2, -1) };
        v.set_plane(k, rgb(1, 1, 1));
        let h = raycast(&v, Vec3::new(20.0, 2.5, -0.5), Vec3::new(-1.0, 0.01, 0.01).normalize(), 100.0).unwrap();
        assert_eq!(h.plane, Some(k));
    }

    #[test]
    fn ray_hits_plane() {
        let mut v = Volume::default();
        let k = PlaneKey { axis: 0, pos: IVec3::new(3, 0, 0) };
        v.set_plane(k, rgb(9, 9, 9));
        let h = raycast(&v, Vec3::new(-5.0, 0.5, 0.5), Vec3::X, 100.0).unwrap();
        assert_eq!(h.plane, Some(k));
        assert_eq!(h.cell, IVec3::new(2, 0, 0));
        let h = raycast(&v, Vec3::new(9.0, 0.5, 0.5), -Vec3::X, 100.0).unwrap();
        assert_eq!(h.cell, IVec3::new(3, 0, 0));
        assert_eq!(h.normal, IVec3::X);
    }
}
