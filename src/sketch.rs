//! CAD-style sketches: closed profiles drawn on an axis-aligned grid plane,
//! rasterised to voxel cells and extruded (add, cut, paint) or turned into
//! planes. Overlapping profiles combine even-odd, so a circle drawn inside a
//! rectangle makes a hole.
//!
//! Sketch coordinates (u, v) are voxel units on the plane, with u along axis
//! (normal + 1) % 3 and v along (normal + 2) % 3 (the same tangents faces use).

use glam::{DVec2, IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::mesher::tangents;
use crate::voxel::{Color, PlaneKey, Volume};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SketchPlane {
    /// Normal axis: 0 X, 1 Y, 2 Z.
    pub axis: u8,
    /// Grid coordinate of the plane along the normal.
    pub offset: i32,
}

impl SketchPlane {
    #[cfg(test)]
    pub const GROUND: SketchPlane = SketchPlane { axis: 1, offset: 0 };

    pub fn normal(&self) -> Vec3 {
        let mut n = Vec3::ZERO;
        n[self.axis as usize] = 1.0;
        n
    }

    pub fn axes(&self) -> (usize, usize) {
        tangents(self.axis as usize)
    }

    /// World (voxel-space) point of sketch coordinates.
    pub fn to_world(&self, p: DVec2) -> Vec3 {
        let (u, v) = self.axes();
        let mut w = Vec3::ZERO;
        w[self.axis as usize] = self.offset as f32;
        w[u] = p.x as f32;
        w[v] = p.y as f32;
        w
    }

    pub fn to_sketch(&self, w: Vec3) -> DVec2 {
        let (u, v) = self.axes();
        DVec2::new(w[u] as f64, w[v] as f64)
    }

    /// The voxel cell at sketch cell (i, j), `layer` cells along the normal
    /// (0 is the first layer on the positive side).
    pub fn cell(&self, c: IVec2, layer: i32) -> IVec3 {
        let (u, v) = self.axes();
        let mut p = IVec3::ZERO;
        p[self.axis as usize] = self.offset + layer;
        p[u] = c.x;
        p[v] = c.y;
        p
    }

    pub fn name(&self) -> String {
        let a = self.axis as usize;
        format!("{} = {}", crate::axes::name(a), self.offset * crate::axes::sign(a))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Rect { a: DVec2, b: DVec2 },
    Circle { c: DVec2, r: f64 },
    /// Closed polygon.
    Polygon { pts: Vec<DVec2> },
}

impl Shape {
    pub fn contains(&self, p: DVec2) -> bool {
        match self {
            Shape::Rect { a, b } => {
                let (lo, hi) = (a.min(*b), a.max(*b));
                p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y
            }
            Shape::Circle { c, r } => (p - *c).length_squared() <= r * r,
            Shape::Polygon { pts } => {
                let mut inside = false;
                let n = pts.len();
                for i in 0..n {
                    let (a, b) = (pts[i], pts[(i + n - 1) % n]);
                    if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                        inside = !inside;
                    }
                }
                inside
            }
        }
    }

    pub fn bounds(&self) -> (DVec2, DVec2) {
        match self {
            Shape::Rect { a, b } => (a.min(*b), a.max(*b)),
            Shape::Circle { c, r } => (*c - DVec2::splat(*r), *c + DVec2::splat(*r)),
            Shape::Polygon { pts } => pts.iter().fold((DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p))),
        }
    }

    /// Outline as a closed point loop (for drawing).
    pub fn outline(&self) -> Vec<DVec2> {
        match self {
            Shape::Rect { a, b } => vec![*a, DVec2::new(b.x, a.y), *b, DVec2::new(a.x, b.y)],
            Shape::Circle { c, r } => {
                let n = ((r * 6.0) as usize).clamp(24, 160);
                (0..n).map(|i| *c + DVec2::from_angle(i as f64 / n as f64 * std::f64::consts::TAU) * *r).collect()
            }
            Shape::Polygon { pts } => pts.clone(),
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Shape::Rect { .. } => "Rectangle",
            Shape::Circle { .. } => "Circle",
            Shape::Polygon { .. } => "Polygon",
        }
    }

}

/// A draggable point of a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// Rectangle corner 0..4 (lo-lo, hi-lo, hi-hi, lo-hi).
    Corner(u8),
    /// Rectangle edge 0..4 (bottom, right, top, left).
    Edge(u8),
    Center,
    Radius,
    Vertex(usize),
    /// Middle of the polygon edge from vertex i to i+1 (dragging inserts a vertex).
    Mid(usize),
}

impl Shape {
    /// Handles and their positions.
    pub fn handles(&self) -> Vec<(Handle, DVec2)> {
        match self {
            Shape::Rect { a, b } => {
                let (lo, hi) = (a.min(*b), a.max(*b));
                let c = [lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)];
                let mut v: Vec<(Handle, DVec2)> = (0..4).map(|i| (Handle::Corner(i as u8), c[i])).collect();
                v.extend((0..4).map(|i| (Handle::Edge(i as u8), (c[i] + c[(i + 1) % 4]) * 0.5)));
                v.push((Handle::Center, (lo + hi) * 0.5));
                v
            }
            Shape::Circle { c, r } => vec![(Handle::Center, *c), (Handle::Radius, *c + DVec2::new(*r, 0.0))],
            Shape::Polygon { pts } => {
                let n = pts.len();
                let mut v: Vec<(Handle, DVec2)> = pts.iter().enumerate().map(|(i, p)| (Handle::Vertex(i), *p)).collect();
                v.extend((0..n).map(|i| (Handle::Mid(i), (pts[i] + pts[(i + 1) % n]) * 0.5)));
                v
            }
        }
    }

    /// `orig` with handle `h` dragged to `p`.
    pub fn drag_handle(orig: &Shape, h: Handle, p: DVec2) -> Shape {
        match (orig, h) {
            (Shape::Rect { a, b }, Handle::Corner(i)) => {
                let (mut lo, mut hi) = (a.min(*b), a.max(*b));
                match i {
                    0 => lo = p,
                    1 => (hi.x, lo.y) = (p.x, p.y),
                    2 => hi = p,
                    _ => (lo.x, hi.y) = (p.x, p.y),
                }
                Shape::Rect { a: lo, b: hi }
            }
            (Shape::Rect { a, b }, Handle::Edge(i)) => {
                let (mut lo, mut hi) = (a.min(*b), a.max(*b));
                match i {
                    0 => lo.y = p.y,
                    1 => hi.x = p.x,
                    2 => hi.y = p.y,
                    _ => lo.x = p.x,
                }
                Shape::Rect { a: lo, b: hi }
            }
            (Shape::Rect { a, b }, Handle::Center) => {
                let d = p - (*a + *b) * 0.5;
                Shape::Rect { a: *a + d, b: *b + d }
            }
            (Shape::Circle { r, .. }, Handle::Center) => Shape::Circle { c: p, r: *r },
            (Shape::Circle { c, .. }, Handle::Radius) => Shape::Circle { c: *c, r: (p - *c).length().max(0.5) },
            (Shape::Polygon { pts }, Handle::Vertex(i)) => {
                let mut pts = pts.clone();
                if let Some(q) = pts.get_mut(i) {
                    *q = p;
                }
                Shape::Polygon { pts }
            }
            (Shape::Polygon { pts }, Handle::Mid(i)) => {
                let mut pts = pts.clone();
                pts.insert((i + 1).min(pts.len()), p);
                Shape::Polygon { pts }
            }
            (s, _) => s.clone(),
        }
    }

    pub fn translate(&mut self, d: DVec2) {
        match self {
            Shape::Rect { a, b } => {
                *a += d;
                *b += d;
            }
            Shape::Circle { c, .. } => *c += d,
            Shape::Polygon { pts } => pts.iter_mut().for_each(|p| *p += d),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    pub id: u64,
    pub name: String,
    pub plane: SketchPlane,
    pub shapes: Vec<Shape>,
    pub visible: bool,
    /// Relations and dimensions between the shapes' points and edges.
    #[serde(default)]
    pub constraints: Vec<crate::constraints::Constraint>,
    /// Construction shapes (by index): guides for constraints, drawn
    /// dashed, never part of the profile. Shorter than `shapes` when the
    /// last shapes are ordinary.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub construction: Vec<bool>,
}

impl Sketch {
    pub fn is_construction(&self, i: usize) -> bool {
        self.construction.get(i).copied().unwrap_or(false)
    }

    pub fn set_construction(&mut self, i: usize, on: bool) {
        if self.construction.len() <= i {
            if !on {
                return;
            }
            self.construction.resize(i + 1, false);
        }
        self.construction[i] = on;
        while self.construction.last() == Some(&false) {
            self.construction.pop();
        }
    }

    /// Add a shape (construction or not); returns its index.
    pub fn push_shape(&mut self, shape: Shape, construction: bool) -> usize {
        self.shapes.push(shape);
        let i = self.shapes.len() - 1;
        self.set_construction(i, construction);
        i
    }

    /// Remove shape `i` (the caller fixes up the constraints).
    pub fn remove_shape(&mut self, i: usize) -> Shape {
        if i < self.construction.len() {
            self.construction.remove(i);
        }
        self.shapes.remove(i)
    }

    /// The shapes that make the profile (not construction).
    pub fn profile(&self) -> impl Iterator<Item = &Shape> {
        self.shapes.iter().enumerate().filter(|(i, _)| !self.is_construction(*i)).map(|(_, s)| s)
    }

    /// Whether there's anything to extrude.
    pub fn has_profile(&self) -> bool {
        self.profile().next().is_some()
    }

    /// Cells whose centres are inside an odd number of profiles.
    pub fn cells(&self) -> Vec<IVec2> {
        if !self.has_profile() {
            return Vec::new();
        }
        let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
        for s in self.profile() {
            let (a, b) = s.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        let (i0, j0) = (lo.x.floor() as i32, lo.y.floor() as i32);
        let (i1, j1) = (hi.x.ceil() as i32, hi.y.ceil() as i32);
        // Refuse absurd areas (a typo in a dimension field).
        if (i1 - i0) as i64 * (j1 - j0) as i64 > 16_000_000 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for j in j0..j1 {
            for i in i0..i1 {
                let p = DVec2::new(i as f64 + 0.5, j as f64 + 0.5);
                let n = self.profile().filter(|s| s.contains(p)).count();
                if n % 2 == 1 {
                    out.push(IVec2::new(i, j));
                }
            }
        }
        out
    }
}

/// What an extrusion does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ExtrudeMode {
    /// Fill the cells with the colour.
    #[default]
    Add,
    /// Remove voxels.
    Cut,
    /// Recolour existing voxels only.
    Paint,
    /// Zero-thickness plane cells on the sketch plane.
    Plane,
    /// Zero-thickness planes along the outline, `depth` layers tall.
    Walls,
}

impl ExtrudeMode {
    pub const ALL: [ExtrudeMode; 5] = [ExtrudeMode::Add, ExtrudeMode::Cut, ExtrudeMode::Paint, ExtrudeMode::Plane, ExtrudeMode::Walls];

    pub fn label(self) -> &'static str {
        match self {
            ExtrudeMode::Add => "Add",
            ExtrudeMode::Cut => "Cut",
            ExtrudeMode::Paint => "Paint",
            ExtrudeMode::Plane => "Plane",
            ExtrudeMode::Walls => "Walls",
        }
    }
}

/// Which way an extrusion goes from the sketch plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Sides {
    /// `depth` layers along the normal (negative: the other way).
    #[default]
    One,
    /// `depth` layers to each side.
    Symmetric,
    /// `depth` along the normal and `depth2` against it.
    Two,
}

impl Sides {
    pub const ALL: [Sides; 3] = [Sides::One, Sides::Symmetric, Sides::Two];

    pub fn label(self) -> &'static str {
        match self {
            Sides::One => "One side",
            Sides::Symmetric => "Symmetric",
            Sides::Two => "Two sides",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extrude {
    pub mode: ExtrudeMode,
    /// Layers along the normal; negative goes the other way (one side).
    pub depth: i32,
    pub sides: Sides,
    /// Layers against the normal, for two sides.
    pub depth2: i32,
}

impl Default for Extrude {
    fn default() -> Self {
        Extrude { mode: ExtrudeMode::Add, depth: 4, sides: Sides::One, depth2: 4 }
    }
}

impl Extrude {
    /// The normal layers covered, relative to the plane.
    pub fn layers(&self) -> std::ops::Range<i32> {
        let d = self.depth;
        match self.sides {
            Sides::Symmetric => {
                let a = d.abs().max(1);
                -a..a
            }
            Sides::Two => {
                let (a, b) = (d.max(0), self.depth2.max(0));
                if a + b == 0 { 0..1 } else { -b..a }
            }
            Sides::One if d >= 0 => 0..d.max(1),
            Sides::One => d..0,
        }
    }
}

/// Apply an extrusion of `sketch` to `vol` (in the object's local cells;
/// `offset` is the object's position). Returns the number of cells changed.
pub fn apply(vol: &mut Volume, offset: IVec3, sketch: &Sketch, ex: &Extrude, color: Color) -> usize {
    let cells = sketch.cells();
    let mut n = 0;
    if ex.mode == ExtrudeMode::Plane {
        for c in cells {
            let p = sketch.plane.cell(c, 0) - offset;
            if vol.set_plane(PlaneKey { axis: sketch.plane.axis, pos: p }, color) {
                n += 1;
            }
        }
        return n;
    }
    if ex.mode == ExtrudeMode::Walls {
        // A plane on every edge between a profile cell and an outside cell.
        let set: std::collections::HashSet<IVec2> = cells.iter().copied().collect();
        let (u, v) = sketch.plane.axes();
        for c in &cells {
            for (du, dv) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if set.contains(&(*c + IVec2::new(du, dv))) {
                    continue;
                }
                let (pa, line) = if du != 0 { (u, c.x + du.max(0)) } else { (v, c.y + dv.max(0)) };
                for l in ex.layers() {
                    let mut p = sketch.plane.cell(*c, l);
                    p[pa] = line;
                    if vol.set_plane(PlaneKey { axis: pa as u8, pos: p - offset }, color) {
                        n += 1;
                    }
                }
            }
        }
        return n;
    }
    for c in &cells {
        for l in ex.layers() {
            let p = sketch.plane.cell(*c, l) - offset;
            let changed = match ex.mode {
                ExtrudeMode::Add => vol.set(p, color),
                ExtrudeMode::Cut => vol.set(p, 0),
                ExtrudeMode::Paint => vol.solid(p) && vol.set(p, color),
                ExtrudeMode::Plane | ExtrudeMode::Walls => false,
            };
            n += changed as usize;
        }
    }
    n
}

/// Snap a sketch point to the voxel grid (`step` voxels; 0 = free).
pub fn snap(p: DVec2, step: f64) -> DVec2 {
    if step <= 0.0 { p } else { (p / step).round() * step }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::rgb;

    fn sk(shapes: Vec<Shape>) -> Sketch {
        Sketch { id: 1, name: "S".into(), plane: SketchPlane::GROUND, shapes, visible: true, constraints: Vec::new(), construction: Vec::new() }
    }

    #[test]
    fn construction_shapes_are_not_extruded() {
        let mut s = sk(vec![Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(2.0, 2.0) }]);
        let c = s.push_shape(Shape::Circle { c: DVec2::new(1.0, 1.0), r: 10.0 }, true);
        assert_eq!(s.cells().len(), 4, "the construction circle neither adds nor cuts");
        s.set_construction(c, false);
        assert!(s.construction.is_empty());
        assert!(s.cells().len() > 4);
        s.set_construction(0, true);
        s.set_construction(1, true);
        assert!(!s.has_profile());
        assert!(s.cells().is_empty());
        s.remove_shape(0);
        assert_eq!(s.construction, vec![true]);
    }

    #[test]
    fn rect_cells() {
        let s = sk(vec![Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(4.0, 3.0) }]);
        assert_eq!(s.cells().len(), 12);
    }

    #[test]
    fn hole_by_even_odd() {
        let s = sk(vec![Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(10.0, 10.0) }, Shape::Rect { a: DVec2::new(2.0, 2.0), b: DVec2::new(4.0, 4.0) }]);
        assert_eq!(s.cells().len(), 96);
    }

    #[test]
    fn extrude_sides() {
        let ex = |depth, sides, depth2| Extrude { mode: ExtrudeMode::Add, depth, sides, depth2 };
        assert_eq!(ex(3, Sides::One, 9).layers(), 0..3);
        assert_eq!(ex(-3, Sides::One, 9).layers(), -3..0);
        assert_eq!(ex(3, Sides::Symmetric, 9).layers(), -3..3);
        assert_eq!(ex(3, Sides::Two, 5).layers(), -5..3);
        assert_eq!(ex(0, Sides::Two, 2).layers(), -2..0);
        assert_eq!(ex(4, Sides::Two, 0).layers(), 0..4);
        assert_eq!(ex(0, Sides::Two, 0).layers(), 0..1);
        // Old documents and settings without the new fields still load.
        let old: Extrude = serde_json::from_str(r#"{"mode":"Cut","depth":2,"symmetric":true}"#).unwrap();
        assert_eq!((old.mode, old.depth, old.sides), (ExtrudeMode::Cut, 2, Sides::One));
    }

    #[test]
    fn extrude_add_and_cut() {
        let s = sk(vec![Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(2.0, 2.0) }]);
        let mut v = Volume::default();
        let ex = Extrude { mode: ExtrudeMode::Add, depth: 3, ..Default::default() };
        assert_eq!(apply(&mut v, IVec3::ZERO, &s, &ex, rgb(1, 1, 1)), 12);
        // Ground plane: layers go up from y = 0.
        assert!(v.solid(IVec3::new(0, 2, 0)));
        assert!(!v.solid(IVec3::new(0, -1, 0)));
        let cut = Extrude { mode: ExtrudeMode::Cut, depth: 1, ..Default::default() };
        apply(&mut v, IVec3::ZERO, &s, &cut, 0);
        assert_eq!(v.voxel_count(), 8);
        let pl = Extrude { mode: ExtrudeMode::Plane, depth: 0, ..Default::default() };
        assert_eq!(apply(&mut v, IVec3::ZERO, &s, &pl, rgb(2, 2, 2)), 4);
        assert_eq!(v.plane_count(), 4);
    }

    #[test]
    fn walls_follow_the_outline() {
        let s = sk(vec![Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(3.0, 2.0) }]);
        let mut v = Volume::default();
        let ex = Extrude { mode: ExtrudeMode::Walls, depth: 2, ..Default::default() };
        // Perimeter 3+3+2+2 = 10 edges, 2 layers tall.
        assert_eq!(apply(&mut v, IVec3::ZERO, &s, &ex, rgb(1, 1, 1)), 20);
        assert_eq!(v.voxel_count(), 0);
    }

    #[test]
    fn handles_edit_shapes() {
        let r = Shape::Rect { a: DVec2::new(4.0, 4.0), b: DVec2::new(0.0, 0.0) };
        assert_eq!(Shape::drag_handle(&r, Handle::Corner(2), DVec2::new(6.0, 5.0)), Shape::Rect { a: DVec2::ZERO, b: DVec2::new(6.0, 5.0) });
        assert_eq!(Shape::drag_handle(&r, Handle::Edge(3), DVec2::new(-2.0, 9.0)), Shape::Rect { a: DVec2::new(-2.0, 0.0), b: DVec2::new(4.0, 4.0) });
        let p = Shape::Polygon { pts: vec![DVec2::ZERO, DVec2::new(4.0, 0.0), DVec2::new(0.0, 4.0)] };
        let Shape::Polygon { pts } = Shape::drag_handle(&p, Handle::Mid(0), DVec2::new(2.0, -1.0)) else { panic!() };
        assert_eq!(pts.len(), 4);
        assert_eq!(pts[1], DVec2::new(2.0, -1.0));
        let c = Shape::Circle { c: DVec2::ZERO, r: 2.0 };
        assert_eq!(Shape::drag_handle(&c, Handle::Radius, DVec2::new(0.0, 5.0)), Shape::Circle { c: DVec2::ZERO, r: 5.0 });
    }

    #[test]
    fn circle_is_round() {
        let s = sk(vec![Shape::Circle { c: DVec2::ZERO, r: 5.0 }]);
        let n = s.cells().len();
        assert!((70..=90).contains(&n), "{n}");
    }
}
