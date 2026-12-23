//! A flat patch of a model as an image: the connected planes on one grid
//! plane, or the connected exposed voxel faces of one side, one pixel per
//! cell, seen from the side it was picked on and turned to match the camera
//! (to the nearest 90°). Used by Edit in Aseprite and the Pixel mode.
//! Transparent pixels remove planes / reset painted faces; opaque pixels
//! outside the planes add planes, which shapes cut-outs.

use std::collections::{HashSet, VecDeque};

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::mesher::DIRS;
use crate::voxel::{Color, PlaneKey, Volume};

/// Largest patch side, in cells.
pub const MAX_SIDE: i32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Planes,
    /// Faces looking along `DIRS[dir]`.
    Faces { dir: usize },
    /// The whole object seen from side `DIRS[dir]`: each pixel is the
    /// first face met coming from that side (projection painting).
    Project { dir: usize },
}

/// Where the image sits in an object (object-local cells).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub obj: u64,
    pub kind: Kind,
    /// Normal axis.
    pub axis: usize,
    /// For planes the grid line, for faces the voxel layer.
    pub layer: i32,
    /// Side it's seen from (+1 / -1 along `axis`).
    pub side: i32,
    /// In-plane unit axis that points up in the image.
    pub up: IVec3,
    /// Image origin (u, v of pixel 0, 0) and size.
    pub origin: [i32; 2],
    pub size: [u32; 2],
    /// Projections: how many layers deep to look from `layer` (the
    /// outermost) inward.
    #[serde(default)]
    pub depth: u32,
}

/// Image axes for a patch: (u axis, u sign, v axis, v sign), so `up` points
/// up in the image and it's unmirrored seen from `side`.
pub fn frame(axis: usize, side: i32, up: IVec3) -> (usize, i32, usize, i32) {
    let mut n = IVec3::ZERO;
    n[axis] = side;
    let right = up.cross(n);
    let of = |v: IVec3| {
        let a = (0..3).find(|i| v[*i] != 0).unwrap_or(0);
        (a, v[a].signum())
    };
    let (ua, us) = of(right);
    let (va, vs) = of(-up);
    (ua, us, va, vs)
}

/// The in-plane axis (normal `axis`) closest to the camera's up `hint`,
/// i.e. the camera's roll rounded to 90°. Edge-on views fall back to Y up
/// (or -Z for horizontal planes, the top view's up).
pub fn round_up(axis: usize, hint: Vec3) -> IVec3 {
    let mut h = hint;
    h[axis] = 0.0;
    let mut up = IVec3::ZERO;
    if h.length_squared() < 1e-6 {
        if axis == 1 { up.z = -1 } else { up.y = 1 }
        return up;
    }
    let a = (0..3).filter(|i| *i != axis).max_by(|i, j| h[*i].abs().total_cmp(&h[*j].abs())).unwrap();
    up[a] = if h[a] < 0.0 { -1 } else { 1 };
    up
}

impl Patch {
    pub fn uv(&self, c: IVec3) -> [i32; 2] {
        let (ua, us, va, vs) = frame(self.axis, self.side, self.up);
        [c[ua] * us, c[va] * vs]
    }

    /// Cell of pixel (x, y).
    pub fn cell(&self, x: u32, y: u32) -> IVec3 {
        let (ua, us, va, vs) = frame(self.axis, self.side, self.up);
        let mut c = IVec3::ZERO;
        c[self.axis] = self.layer;
        c[ua] = (self.origin[0] + x as i32) * us;
        c[va] = (self.origin[1] + y as i32) * vs;
        c
    }

    pub fn plane(&self, x: u32, y: u32) -> PlaneKey {
        PlaneKey { axis: self.axis as u8, pos: self.cell(x, y) }
    }

    pub fn exposed(&self, vol: &Volume, c: IVec3, dir: usize) -> bool {
        vol.solid(c) && !vol.solid(c + DIRS[dir])
    }

    /// Patch around what the picked cells cover (object-local).
    fn around(obj: u64, kind: Kind, axis: usize, layer: i32, side: i32, up: Vec3, cells: &[IVec3]) -> Option<Patch> {
        let mut p = Patch { obj, kind, axis, layer, side, up: round_up(axis, up), origin: [0; 2], size: [0; 2], depth: 0 };
        let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
        for c in cells {
            let uv = p.uv(*c);
            for i in 0..2 {
                lo[i] = lo[i].min(uv[i]);
                hi[i] = hi[i].max(uv[i]);
            }
        }
        if cells.is_empty() {
            return None;
        }
        p.origin = lo;
        p.size = [(hi[0] - lo[0] + 1).min(MAX_SIDE) as u32, (hi[1] - lo[1] + 1).min(MAX_SIDE) as u32];
        Some(p)
    }

    /// The patch of the planes connected to `start` (any colour).
    pub fn of_planes(obj: u64, vol: &Volume, start: PlaneKey, side: i32, up: Vec3) -> Option<Patch> {
        let axis = start.axis as usize;
        let (u, v) = crate::mesher::tangents(axis);
        let cells = flood(start.pos, |c| vol.plane(PlaneKey { axis: start.axis, pos: c }) >> 24 != 0, u, v);
        Patch::around(obj, Kind::Planes, axis, start.pos[axis], side, up, &cells)
    }

    /// The patch of the exposed faces connected to voxel `start`'s face `dir`.
    pub fn of_faces(obj: u64, vol: &Volume, start: IVec3, dir: usize, up: Vec3) -> Option<Patch> {
        let axis = dir / 2;
        let n = DIRS[dir];
        let (u, v) = crate::mesher::tangents(axis);
        let cells = flood(start, |c| vol.solid(c) && !vol.solid(c + n), u, v);
        Patch::around(obj, Kind::Faces { dir }, axis, start[axis], n[axis], up, &cells)
    }

    /// The whole object seen from side `dir` (object-local), oriented with `up`.
    pub fn projection(obj: u64, vol: &Volume, dir: usize, up: Vec3) -> Option<Patch> {
        let (lo, hi) = vol.bounds()?;
        let axis = dir / 2;
        let side = DIRS[dir][axis];
        let layer = if side > 0 { hi[axis] - 1 } else { lo[axis] };
        let corners: Vec<IVec3> = (0..8).map(|i| IVec3::new(if i & 1 == 0 { lo.x } else { hi.x - 1 }, if i & 2 == 0 { lo.y } else { hi.y - 1 }, if i & 4 == 0 { lo.z } else { hi.z - 1 })).collect();
        let mut p = Patch::around(obj, Kind::Project { dir }, axis, layer, side, up, &corners)?;
        p.depth = (hi[axis] - lo[axis]) as u32;
        Some(p)
    }

    /// The voxel whose face pixel (x, y) shows, if any (faces and projections).
    pub fn face_cell(&self, vol: &Volume, x: u32, y: u32) -> Option<IVec3> {
        match self.kind {
            Kind::Planes => None,
            Kind::Faces { dir } => {
                let c = self.cell(x, y);
                self.exposed(vol, c, dir).then_some(c)
            }
            Kind::Project { .. } => {
                let mut c = self.cell(x, y);
                for _ in 0..self.depth {
                    if vol.solid(c) {
                        return Some(c);
                    }
                    c[self.axis] -= self.side;
                }
                None
            }
        }
    }

    /// Projections: how many layers in from the outermost the face at
    /// pixel (x, y) is.
    pub fn depth_at(&self, vol: &Volume, x: u32, y: u32) -> Option<u32> {
        let c = self.face_cell(vol, x, y)?;
        Some(((self.layer - c[self.axis]) * self.side).max(0) as u32)
    }

    /// The face direction of faces and projections.
    pub fn dir(&self) -> Option<usize> {
        match self.kind {
            Kind::Planes => None,
            Kind::Faces { dir } | Kind::Project { dir } => Some(dir),
        }
    }

    /// The patch under a pick (world coordinates) in object `o`, oriented
    /// with `up` (usually the camera's up).
    pub fn at_pick(o: &crate::document::Object, pick: &crate::viewport::Pick, up: Vec3) -> Option<Patch> {
        match pick.hit.plane {
            Some(mut k) => {
                k.pos -= o.offset;
                Patch::of_planes(o.id, &o.vol, k, pick.hit.normal[k.axis as usize].signum(), up)
            }
            None => {
                let dir = DIRS.iter().position(|d| *d == pick.hit.normal)?;
                Patch::of_faces(o.id, &o.vol, pick.hit.cell - o.offset, dir, up)
            }
        }
    }

    /// The patch as RGBA pixels.
    pub fn render(&self, vol: &Volume) -> image::RgbaImage {
        image::RgbaImage::from_fn(self.size[0], self.size[1], |x, y| {
            let c = match (self.kind, self.dir()) {
                (Kind::Planes, _) => vol.plane(self.plane(x, y)),
                (_, dir) => self.face_cell(vol, x, y).map(|c| vol.face_color(c, dir.unwrap_or(0))).unwrap_or(0),
            };
            image::Rgba(if c >> 24 == 0 { [0; 4] } else { crate::voxel::unpack(c) })
        })
    }

    /// What shows through where the image is transparent: for faces the
    /// voxels' own colours, for planes nothing.
    pub fn underlay(&self, vol: &Volume) -> image::RgbaImage {
        image::RgbaImage::from_fn(self.size[0], self.size[1], |x, y| {
            let c = self.face_cell(vol, x, y).map(|c| vol.get(c)).unwrap_or(0);
            image::Rgba(if c >> 24 == 0 { [0; 4] } else { crate::voxel::unpack(c) })
        })
    }

    /// Whether pixel (x, y) can hold a colour in the model: any cell for
    /// planes (painting adds them), exposed faces only for faces.
    pub fn paintable(&self, vol: &Volume, x: u32, y: u32) -> bool {
        match self.kind {
            Kind::Planes => true,
            _ => self.face_cell(vol, x, y).is_some(),
        }
    }

    /// Same place in the model (ignoring extent and orientation).
    pub fn same_surface(&self, o: &Patch) -> bool {
        self.obj == o.obj && self.kind == o.kind && self.axis == o.axis && self.layer == o.layer && self.side == o.side
    }

    /// The pixel showing object-local `cell` (on this patch's layer), if inside.
    pub fn pixel_of(&self, cell: IVec3) -> Option<[u32; 2]> {
        if cell[self.axis] != self.layer {
            return None;
        }
        let uv = self.uv(cell);
        let (x, y) = (uv[0] - self.origin[0], uv[1] - self.origin[1]);
        (x >= 0 && y >= 0 && (x as u32) < self.size[0] && (y as u32) < self.size[1]).then_some([x as u32, y as u32])
    }

    /// Write `img` back. Returns how many cells changed.
    pub fn apply(&self, vol: &mut Volume, img: &image::RgbaImage) -> usize {
        let mut n = 0;
        for y in 0..self.size[1].min(img.height()) {
            for x in 0..self.size[0].min(img.width()) {
                let p = img.get_pixel(x, y).0;
                let col: Color = if p[3] >= 128 { crate::voxel::rgb(p[0], p[1], p[2]) } else { 0 };
                let changed = match (self.kind, self.dir()) {
                    (Kind::Planes, _) => vol.set_plane(self.plane(x, y), col),
                    (_, dir) => {
                        let dir = dir.unwrap_or(0);
                        if let Some(c) = self.face_cell(vol, x, y) {
                            if col == 0 {
                                let base = vol.get(c);
                                vol.set_face(c, dir, base)
                            } else {
                                vol.set_face(c, dir, col)
                            }
                        } else {
                            false
                        }
                    }
                };
                n += changed as usize;
            }
        }
        n
    }

    pub fn describe(&self) -> String {
        let plane = crate::axes::plane_name(self.axis);
        match self.kind {
            Kind::Planes => format!("{plane} planes"),
            Kind::Faces { .. } => format!("{plane} faces"),
            Kind::Project { dir } => format!("{} projection", side_name(dir)),
        }
    }
}

/// The view a side is seen from, Blender style (front looks along +Y).
pub fn side_name(dir: usize) -> &'static str {
    let d = crate::axes::to_display(DIRS[dir]);
    match (d.x, d.y, d.z) {
        (1, _, _) => "Right",
        (-1, _, _) => "Left",
        (_, -1, _) => "Front",
        (_, 1, _) => "Back",
        (_, _, 1) => "Top",
        _ => "Bottom",
    }
}

/// Cells connected to `start` on its layer (4-neighbourhood along u, v).
fn flood(start: IVec3, inside: impl Fn(IVec3) -> bool, u: usize, v: usize) -> Vec<IVec3> {
    if !inside(start) {
        return Vec::new();
    }
    let mut seen = HashSet::from([start]);
    let mut q = VecDeque::from([start]);
    let mut out = Vec::new();
    while let Some(c) = q.pop_front() {
        out.push(c);
        if out.len() >= (MAX_SIDE * MAX_SIDE) as usize {
            break;
        }
        for (a, s) in [(u, 1), (u, -1), (v, 1), (v, -1)] {
            let mut m = c;
            m[a] += s;
            if (m[a] - start[a]).abs() < MAX_SIDE && inside(m) && seen.insert(m) {
                q.push_back(m);
            }
        }
    }
    out
}
