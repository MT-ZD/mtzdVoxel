//! Quick Sketch: a rectangle drawn straight onto a face (or the ground)
//! that turns into a Build Up at once, without entering sketch mode.
//!
//! Click a corner, then the opposite corner (or drag between them); the
//! rectangle then follows the pointer in height: out of the face adds
//! layers in the primary colour, into it digs. A click applies, Esc or a
//! right click cancels; typing a number sets the height exactly.
//!
//! Paint mode recolours instead: the clicked surface under the rectangle
//! (with bumps and dips on it) takes the primary colour, as faces
//! (done at the second corner) or as voxels, the height stage then setting
//! how many layers deep.

use glam::{IVec3, Vec3};

use crate::app::{App, Drag};
use crate::camera::Ray;
use crate::mesher::DIRS;
use crate::voxel::{Color, Volume};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage {
    /// Placing the opposite corner.
    Rect,
    /// Setting the height (layers; negative digs).
    Height,
}

pub struct Quick {
    pub obj: u64,
    /// Face direction (index into `DIRS`).
    pub dir: usize,
    /// First and opposite corner: world cells of the surface layer (the
    /// voxels whose `dir` face was clicked; y = -1 for the ground).
    pub a: IVec3,
    pub b: IVec3,
    pub stage: Stage,
    pub layers: i32,
    /// Where the height drag measures from (world point on the face).
    pub grab: Vec3,
    /// The pointer moved while the button was down (a drag sets the
    /// opposite corner on release).
    pub dragged: bool,
    /// Typed height.
    pub typed: String,
    pub color: Color,
    /// Paint mode: recolour instead of building; `faces` paints only the
    /// faces looking along the normal.
    pub paint: bool,
    pub faces: bool,
    pub base: Box<crate::document::Document>,
}

impl Quick {
    pub fn axis(&self) -> usize {
        self.dir / 2
    }

    pub fn normal(&self) -> IVec3 {
        DIRS[self.dir]
    }

    /// World coordinate of the face plane along the normal's axis.
    pub fn face(&self) -> f32 {
        let a = self.axis();
        (self.a[a] + if self.normal()[a] > 0 { 1 } else { 0 }) as f32
    }

    /// Corners of the rectangle (inclusive world cells).
    pub fn bounds(&self) -> (IVec3, IVec3) {
        (self.a.min(self.b), self.a.max(self.b))
    }

    /// The surface cells under the rectangle (world).
    pub fn region(&self) -> Vec<IVec3> {
        let (lo, hi) = self.bounds();
        let mut out = Vec::new();
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    out.push(IVec3::new(x, y, z));
                }
            }
        }
        out
    }

    /// The rectangle's two sides in display order (X, Y, Z with Z up,
    /// leaving out the normal's axis).
    pub fn sides(&self) -> (i32, i32) {
        let (lo, hi) = self.bounds();
        let d = hi - lo + IVec3::ONE;
        let disp = [(0, d.x), (2, d.z), (1, d.y)];
        let v: Vec<i32> = disp.iter().filter(|(a, _)| *a != self.axis()).map(|(_, n)| *n).collect();
        (v[0], v[1])
    }

    /// What the overlay says beside the pointer.
    pub fn label(&self) -> String {
        let (w, h) = self.sides();
        match self.stage {
            Stage::Rect => format!("{w} × {h}"),
            Stage::Height if self.paint => {
                let typed = if self.typed.is_empty() { String::new() } else { format!("  [{}]", self.typed) };
                format!("{w} × {h} · paint {} deep{typed}", self.layers.abs())
            }
            Stage::Height => {
                let what = if self.layers > 0 { format!("+{}", self.layers) } else { format!("−{}", -self.layers) };
                let typed = if self.typed.is_empty() { String::new() } else { format!("  [{}]", self.typed) };
                format!("{w} × {h} · {what} layer{}{typed}", if self.layers.abs() == 1 { "" } else { "s" })
            }
        }
    }
}

/// Raise `region` (local surface cells) by `layers` along `dir` in
/// `color`, or dig `-layers` deep into it. Existing voxels stay when
/// raising.
pub fn raise(vol: &mut Volume, region: &[IVec3], dir: usize, layers: i32, color: Color) {
    let n = DIRS[dir];
    if layers > 0 {
        for c in region {
            for i in 1..=layers {
                let p = *c + n * i;
                if !vol.solid(p) {
                    vol.set(p, color);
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

/// How far a bump or a dip can be from the clicked surface and still be
/// painted with it; beyond that it's a wall, a leg or another surface.
const REACH: i32 = 8;

/// The exposed surface voxel of the column through `c` (a cell of the
/// clicked surface layer) facing `n`: `c` itself, the top of a bump on it
/// or the bottom of a dip in it, within `REACH`.
fn surface_in_column(vol: &Volume, c: IVec3, n: IVec3) -> Option<IVec3> {
    if vol.solid(c) {
        (0..=REACH).map(|i| c + n * i).find(|p| !vol.solid(*p + n))
    } else {
        (1..=REACH).map(|i| c - n * i).find(|p| vol.solid(*p))
    }
}

/// Recolour the surface of `vol` under `region` (local cells of the
/// clicked surface layer, facing `dir`), bumps and dips included: per
/// column the exposed voxel and `depth - 1` solid voxels behind it
/// (voxels), or just its `dir` face (faces). Surfaces further out (an
/// overhang, a tabletop over a shelf) are left alone. Returns how many
/// voxels / faces changed.
pub fn paint_region(vol: &mut Volume, region: &[IVec3], dir: usize, depth: i32, color: Color, faces: bool) -> usize {
    let n = DIRS[dir];
    let mut changed = 0;
    for c in region {
        let Some(first) = surface_in_column(vol, *c, n) else { continue };
        if faces {
            changed += vol.set_face(first, dir, color) as usize;
            continue;
        }
        for i in 0..depth.max(1) {
            let q = first - n * i;
            if vol.solid(q) && (vol.get(q) != color || (0..6).any(|d| vol.face_color(q, d) != color)) {
                vol.set(q, color);
                changed += 1;
            }
        }
    }
    changed
}

impl App {
    /// First click with Quick Sketch: the corner under the pointer.
    pub fn quick_start(&mut self) {
        let Some(p) = self.hover else { return };
        // A plane: the cells behind it, facing the way it was seen from.
        let (cell, normal) = if p.hit.plane.is_some() { (p.hit.cell - p.hit.normal, p.hit.normal) } else { (p.hit.cell, p.hit.normal) };
        let locked = |app: &App, id: u64| app.doc.get(id).is_some_and(|o| o.locked);
        if let Some(id) = p.obj.filter(|id| locked(self, *id)) {
            let _ = id;
            self.notify("The object is locked");
            return;
        }
        if p.obj.is_none() && self.active().is_some_and(|o| o.locked) {
            self.notify("The object is locked");
            return;
        }
        let paint = self.quick_paint;
        if paint && p.obj.is_none() {
            self.notify("Paint mode: start on the model's surface");
            return;
        }
        self.checkpoint(if paint { "Quick Paint" } else { "Quick Sketch" });
        let obj = match p.obj {
            Some(id) => id,
            None => self.target_object(),
        };
        let dir = crate::viewport::dir_index(normal);
        let base = Box::new(self.doc.clone());
        self.drag = Drag::Quick(Box::new(Quick {
            obj,
            dir,
            a: cell,
            b: cell,
            stage: Stage::Rect,
            layers: 1,
            grab: p.point,
            dragged: false,
            typed: String::new(),
            color: self.primary.voxel(),
            paint,
            faces: self.paint_faces,
            base,
        }));
        if paint {
            self.quick_apply();
        }
    }

    /// Follow the pointer: the opposite corner, or the height.
    pub fn quick_update(&mut self, ray: &Ray, square: bool) {
        let Drag::Quick(q) = &mut self.drag else { return };
        match q.stage {
            Stage::Rect => {
                let a = q.axis();
                let mut n = Vec3::ZERO;
                n[a] = 1.0;
                let Some(t) = ray.hit_plane(n, q.face()) else { return };
                let hit = ray.at(t);
                let mut b = hit.floor().as_ivec3();
                b[a] = q.a[a];
                if square {
                    // Shift: a square, as big as the longer side.
                    let d = b - q.a;
                    let m = (0..3).filter(|i| *i != a).map(|i| d[i].abs()).max().unwrap_or(0);
                    for i in (0..3).filter(|i| *i != a) {
                        b[i] = q.a[i] + if d[i] < 0 { -m } else { m };
                    }
                }
                q.grab = hit;
                if b != q.b {
                    q.b = b;
                    q.dragged = true;
                    if q.paint {
                        self.quick_apply();
                    }
                }
            }
            Stage::Height => {
                if !q.typed.is_empty() {
                    return;
                }
                let n = q.normal().as_vec3();
                let Some(s) = crate::grab::axis_param_at(q.grab, n, ray) else { return };
                if q.paint {
                    // Paint depth: deeper as the pointer goes into the face.
                    let l = (1 - s.round() as i32).clamp(1, 256);
                    if l != q.layers {
                        q.layers = l;
                        self.quick_apply();
                    }
                    return;
                }
                // Back through the face digs in (never zero layers).
                let mut l = (1 + s.round() as i32).clamp(-256, 256);
                if l == 0 {
                    l = if s > -0.5 { 1 } else { -1 };
                }
                if l != q.layers {
                    q.layers = l;
                    self.quick_apply();
                }
            }
        }
    }

    /// Show the result for the current height.
    fn quick_apply(&mut self) {
        let Drag::Quick(q) = &self.drag else { return };
        let (obj, dir, layers, color, paint) = (q.obj, q.dir, q.layers, q.color, q.paint);
        let faces = q.faces;
        let Some(b) = q.base.get(obj) else { return };
        let mut vol = b.vol.clone();
        let off = b.offset;
        let region: Vec<IVec3> = q.region().into_iter().map(|c| c - off).collect();
        if paint {
            let depth = if q.stage == Stage::Rect { 1 } else { layers };
            paint_region(&mut vol, &region, dir, depth, color, faces);
        } else {
            raise(&mut vol, &region, dir, layers, color);
        }
        if let Some(o) = self.doc.get_mut(obj) {
            o.vol = vol;
        }
    }

    /// Second corner placed: on to the height.
    fn quick_to_height(&mut self) {
        let Drag::Quick(q) = &mut self.drag else { return };
        q.stage = Stage::Height;
        q.layers = 1;
        // Measure from the face at the second corner.
        let a = q.axis();
        q.grab[a] = q.face();
        self.quick_apply();
    }

    /// A left click: fix the rectangle, then apply.
    pub fn quick_click(&mut self) {
        match &self.drag {
            // Painting faces has no depth: done at the second corner.
            Drag::Quick(q) if q.stage == Stage::Rect && q.paint && q.faces => self.quick_finish(false),
            Drag::Quick(q) if q.stage == Stage::Rect => self.quick_to_height(),
            Drag::Quick(_) => self.quick_finish(false),
            _ => {}
        }
    }

    /// Left button released: a drag sets the opposite corner.
    pub fn quick_release(&mut self) {
        if let Drag::Quick(q) = &self.drag {
            if q.stage == Stage::Rect && q.dragged {
                self.quick_click();
            }
        }
    }

    pub fn quick_finish(&mut self, cancel: bool) {
        let Drag::Quick(q) = std::mem::replace(&mut self.drag, Drag::None) else { return };
        if cancel {
            self.doc = *q.base;
            self.history.undo.pop();
            // A new object made for the sketch goes with it.
            self.selected.retain(|id| self.doc.get(*id).is_some());
            if self.selected.is_empty() {
                self.select_default_object();
            }
            return;
        }
        if !self.selected.contains(&q.obj) {
            self.selected = vec![q.obj];
        }
        let (w, h) = q.sides();
        if q.paint {
            let depth = if q.faces { String::new() } else if q.layers > 1 { format!(", {} deep", q.layers) } else { String::new() };
            self.notify(format!("Painted {w} × {h}{depth}"));
            return;
        }
        let n = q.region().len() as i32 * q.layers.abs();
        self.notify(if q.layers > 0 {
            format!("Built {w} × {h} × {} ({n} voxel{})", q.layers, if n == 1 { "" } else { "s" })
        } else {
            format!("Dug {w} × {h} × {}", -q.layers)
        });
    }

    /// Keys while quick-sketching: Esc cancels, Enter goes on / applies,
    /// digits (and -) type the height.
    pub fn quick_key(&mut self, key: egui::Key) -> bool {
        use egui::Key;
        let Drag::Quick(q) = &mut self.drag else { return false };
        match key {
            Key::Escape => self.quick_finish(true),
            Key::Enter => self.quick_click(),
            Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 | Key::Minus | Key::Backspace if q.stage == Stage::Height => {
                match key {
                    Key::Backspace => {
                        q.typed.pop();
                    }
                    Key::Minus => {
                        if q.typed.starts_with('-') {
                            q.typed.remove(0);
                        } else {
                            q.typed.insert(0, '-');
                        }
                    }
                    _ => q.typed.push_str(format!("{key:?}").trim_start_matches("Num")),
                }
                if let Ok(v) = q.typed.parse::<i32>() {
                    if v != 0 {
                        q.layers = if q.paint { v.abs().min(256) } else { v.clamp(-256, 256) };
                    }
                }
                self.quick_apply();
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_region_recolours_the_visible_surface() {
        let grey = crate::voxel::rgb(1, 1, 1);
        let red = crate::voxel::rgb(255, 0, 0);
        let mut v = Volume::default();
        for x in 0..4 {
            for y in 0..3 {
                v.set(IVec3::new(x, y, 0), grey);
            }
        }
        v.set(IVec3::new(1, 3, 0), grey); // a bump on top
        let region: Vec<IVec3> = (0..2).map(|x| IVec3::new(x, 2, 0)).collect();
        let mut f = v.clone();
        assert_eq!(paint_region(&mut f, &region, 2, 1, red, true), 2);
        assert_eq!(f.face_color(IVec3::new(1, 3, 0), 2), red, "the bump's top, not under it");
        assert_eq!(f.face_color(IVec3::new(0, 2, 0), 2), red);
        assert_eq!(f.get(IVec3::new(0, 2, 0)), grey, "faces only");
        assert_eq!(f.face_color(IVec3::new(0, 2, 0), 0), grey);
        let mut d = v.clone();
        paint_region(&mut d, &region, 2, 2, red, false);
        assert_eq!(d.get(IVec3::new(0, 2, 0)), red);
        assert_eq!(d.get(IVec3::new(0, 1, 0)), red);
        assert_eq!(d.get(IVec3::new(0, 0, 0)), grey);
        assert_eq!(d.get(IVec3::new(1, 3, 0)), red);
        assert_eq!(d.get(IVec3::new(1, 2, 0)), red);
        assert_eq!(d.get(IVec3::new(1, 1, 0)), grey);
        assert_eq!(d.get(IVec3::new(2, 2, 0)), grey);
        assert_eq!(d.voxel_count(), v.voxel_count());
        // A shelf under a tabletop: painting the shelf leaves the top alone.
        let mut t = v.clone();
        for x in 0..4 {
            t.set(IVec3::new(x, 6, 0), grey);
        }
        assert_eq!(paint_region(&mut t, &region, 2, 1, red, true), 2);
        assert_eq!(t.face_color(IVec3::new(0, 6, 0), 2), grey);
        assert_eq!(t.face_color(IVec3::new(0, 2, 0), 2), red);
        // A tall wall in the rectangle is skipped, not painted at its top.
        let mut w = Volume::default();
        for y in 0..20 {
            w.set(IVec3::new(0, y, 0), grey);
        }
        assert_eq!(paint_region(&mut w, &[IVec3::ZERO], 2, 1, red, true), 0);
    }

    #[test]
    fn raise_adds_and_digs() {
        let mut v = Volume::default();
        for x in 0..4 {
            for z in 0..4 {
                v.set(IVec3::new(x, 0, z), crate::voxel::rgb(1, 1, 1));
            }
        }
        let region: Vec<IVec3> = (0..2).flat_map(|x| (0..3).map(move |z| IVec3::new(x, 0, z))).collect();
        let red = crate::voxel::rgb(255, 0, 0);
        raise(&mut v, &region, 2, 3, red);
        assert_eq!(v.get(IVec3::new(1, 3, 2)), red);
        assert!(!v.solid(IVec3::new(2, 1, 0)));
        let mut d = v.clone();
        raise(&mut d, &region, 2, -1, red);
        assert!(!d.solid(IVec3::new(0, 0, 0)));
        assert!(d.solid(IVec3::new(3, 0, 0)));
    }
}
