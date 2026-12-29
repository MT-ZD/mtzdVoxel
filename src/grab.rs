//! Moving things, Blender style: G grabs the selection (objects, or the
//! selected voxels in Voxels mode) and it follows the pointer until a click
//! or Enter; X / Y / Z lock an axis, Shift+X / Y / Z a plane, typed numbers
//! give an exact distance, Esc or right-click cancels. The move gizmo
//! (arrows, plane squares, centre) does the same with a drag.

use egui::{Align2, Color32, FontId, Pos2, Stroke, vec2};
use glam::{IVec3, Vec3};

use crate::app::{App, Drag, Tool};
use crate::camera::Ray;
use crate::document::Document;


/// What a grab moves.
#[derive(Clone)]
pub enum Target {
    /// Objects with their offsets before the move.
    Objects(Vec<(u64, IVec3)>),
    /// Selected voxels (local cells); `copy` leaves the originals.
    Voxels { cells: Vec<(u64, IVec3)>, copy: bool },
    /// The size reference, from this position.
    Reference(IVec3),
}

/// How the move is constrained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    /// On the ground (or the upright plane facing the camera when looking
    /// along the ground).
    Free,
    /// Along one axis.
    Axis(usize),
    /// In the plane with this normal axis.
    Plane(usize),
}

pub struct Grab {
    pub target: Target,
    pub base: Box<Document>,
    /// Pivot (world, voxel units) before the move.
    pub origin: Vec3,
    /// The pointer ray when the grab started.
    pub start_ray: Ray,
    pub lock: Lock,
    pub delta: IVec3,
    /// Started with G: ends with a click / Enter (a gizmo drag ends on release).
    pub modal: bool,
    /// Typed distance.
    pub typed: String,
}

/// A part of the move gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Axis(usize),
    Plane(usize),
    Center,
    /// Rotation ring about an axis.
    Ring(usize),
}

/// A rotation in progress (dragging a gizmo ring): quarter turns only.
pub struct Rotate {
    pub target: Target,
    pub base: Box<Document>,
    pub origin: Vec3,
    pub axis: usize,
    pub start_angle: f32,
    /// Quarter turns (counter-clockwise looking down the axis).
    pub steps: i32,
    /// Where the selected voxels are in the preview.
    pub preview: Vec<(u64, IVec3)>,
    /// Started with R: follows the pointer around the pivot on screen and
    /// ends with a click / Enter (a ring drag ends on release).
    pub modal: bool,
    /// Typed angle in degrees (R mode).
    pub typed: String,
}

/// Ring radius relative to the arrow length.
const RING: f32 = 1.3;

fn unit(a: usize) -> Vec3 {
    let mut e = Vec3::ZERO;
    e[a] = 1.0;
    e
}

fn hit_any(ray: &Ray, n: Vec3, d: f32) -> Option<Vec3> {
    ray.hit_plane(n, d).or_else(|| ray.hit_plane(-n, -d)).map(|t| ray.at(t))
}

/// Parameter along `origin + s·dir` of its point closest to `ray`.
pub fn axis_param_at(origin: Vec3, dir: Vec3, ray: &Ray) -> Option<f32> {
    let w = origin - ray.origin;
    let (b, d, e) = (dir.dot(ray.dir), dir.dot(w), ray.dir.dot(w));
    let (a, c) = (dir.length_squared(), ray.dir.length_squared());
    let den = a * c - b * b;
    if den.abs() < 1e-6 {
        return None;
    }
    Some((b * e - c * d) / den)
}

impl App {
    /// The selection a grab would move.
    fn grab_target(&self) -> Option<(Target, Vec3)> {
        if self.ref_selected && self.doc.reference.visible && self.tool == Tool::Select {
            let boxes = self.doc.reference.world_boxes(self.doc.vpm);
            let (lo, hi) = boxes.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), (l, h)| (a.min(*l), b.max(*h)));
            return Some((Target::Reference(IVec3::from(self.doc.reference.pos)), (lo + hi) * 0.5));
        }
        if self.tool == Tool::Select && self.select_voxels {
            let cells = self.live_voxel_selection();
            let world = self.selection_world_cells(&cells, IVec3::ZERO);
            let (lo, hi) = world.iter().fold(None, |acc: Option<(IVec3, IVec3)>, c| Some(acc.map_or((*c, *c + 1), |(a, b)| (a.min(*c), b.max(*c + 1)))))?;
            return Some((Target::Voxels { cells, copy: false }, (lo + hi).as_vec3() * 0.5));
        }
        let objs: Vec<(u64, IVec3)> = self.selected.iter().filter_map(|id| self.doc.get(*id)).filter(|o| o.visible && !o.locked).map(|o| (o.id, o.offset)).collect();
        if objs.is_empty() {
            return None;
        }
        let (lo, hi) = objs
            .iter()
            .filter_map(|(id, _)| self.doc.get(*id).and_then(|o| o.world_bounds()))
            .fold(None, |acc: Option<(IVec3, IVec3)>, (a, b)| Some(acc.map_or((a, b), |(x, y)| (x.min(a), y.max(b)))))
            .unwrap_or((IVec3::ZERO, IVec3::ZERO));
        // One object with a custom origin: the gizmo (and turning) sits there.
        let centre = match objs.as_slice() {
            [(id, _)] => self.doc.get(*id).and_then(|o| o.world_pivot()),
            _ => None,
        };
        Some((Target::Objects(objs), centre.unwrap_or((lo + hi).as_vec3() * 0.5)))
    }

    /// Where the gizmo sits (None: nothing to move).
    pub fn gizmo_origin(&self) -> Option<Vec3> {
        if let Drag::Grab(g) = &self.drag {
            return Some(g.origin + g.delta.as_vec3());
        }
        if let Drag::Rotate(r) = &self.drag {
            return Some(r.origin);
        }
        if self.tool != Tool::Select || !matches!(self.drag, Drag::None) {
            return None;
        }
        self.grab_target().map(|(_, o)| o)
    }

    /// Start moving the selection. `copy` duplicates voxels first.
    pub fn start_grab(&mut self, lock: Lock, modal: bool, ray: Ray, copy: bool) -> bool {
        let Some((mut target, origin)) = self.grab_target() else {
            self.notify(if self.tool == Tool::Select && self.select_voxels { "Select some voxels first" } else { "Select an object first" });
            return false;
        };
        if let Target::Voxels { copy: c, .. } = &mut target {
            *c = copy;
        }
        let label = match (&target, copy) {
            (Target::Objects(_), _) => "Move",
            (Target::Reference(_), _) => "Move Reference",
            (_, true) => "Duplicate Voxels",
            _ => "Move Voxels",
        };
        self.checkpoint(label);
        let base = Box::new(self.doc.clone());
        self.drag = Drag::Grab(Box::new(Grab { target, base, origin, start_ray: ray, lock, delta: IVec3::ZERO, modal, typed: String::new() }));
        true
    }

    /// G: grab from the pointer (or the middle of the viewport).
    pub fn grab_key(&mut self, ctx: &egui::Context, copy: bool) {
        if !matches!(self.drag, Drag::None) || self.tool.is_sketch() {
            return;
        }
        let p = ctx.input(|i| i.pointer.hover_pos()).filter(|p| self.viewport_rect.contains(*p)).unwrap_or(self.viewport_rect.center());
        let ray = self.ray_at_pub(p);
        self.start_grab(Lock::Free, true, ray, copy);
    }

    fn grab_offset(&self, g: &Grab, ray: &Ray) -> Option<IVec3> {
        let round = |v: Vec3| IVec3::new(v.x.round() as i32, v.y.round() as i32, v.z.round() as i32);
        if let (Lock::Axis(a), Ok(v)) = (g.lock, g.typed.parse::<f32>()) {
            let mut d = IVec3::ZERO;
            // Typed in display units (Y runs opposite to the data's Z).
            d[a] = v.round() as i32 * crate::axes::sign(a);
            return Some(d);
        }
        match g.lock {
            Lock::Axis(a) => {
                let e = unit(a);
                let s = axis_param_at(g.origin, e, ray)? - axis_param_at(g.origin, e, &g.start_ray)?;
                Some(round(e * s))
            }
            Lock::Plane(n) => {
                let e = unit(n);
                let d = hit_any(ray, e, g.origin[n])? - hit_any(&g.start_ray, e, g.origin[n])?;
                let mut r = round(d);
                r[n] = 0;
                Some(r)
            }
            Lock::Free => {
                // Ground plane, or the upright plane facing the camera when
                // looking along the ground (orthographic side views).
                let b = self.camera.back();
                let n = if b.y.abs() < 0.3 {
                    if b.x.abs() > b.z.abs() { 0 } else { 2 }
                } else {
                    1
                };
                let e = unit(n);
                let d = hit_any(ray, e, g.origin[n])? - hit_any(&g.start_ray, e, g.origin[n])?;
                let mut r = round(d);
                r[n] = 0;
                Some(r)
            }
        }
    }

    fn apply_grab(&mut self, g: &Grab, d: IVec3) {
        match &g.target {
            Target::Objects(objs) => {
                for (id, orig) in objs {
                    if let Some(o) = self.doc.get_mut(*id) {
                        o.offset = *orig + d;
                    }
                }
            }
            Target::Voxels { cells, copy } => {
                let base = g.base.clone();
                self.preview_voxel_move(&base, cells, d, *copy);
            }
            Target::Reference(orig) => self.doc.reference.pos = (*orig + d).into(),
        }
    }

    /// Follow the pointer (`force`: re-apply even if the offset is the
    /// same, after the lock changed).
    pub fn update_grab(&mut self, ray: &Ray, force: bool) {
        let Drag::Grab(mut g) = std::mem::replace(&mut self.drag, Drag::None) else { return };
        let d = self.grab_offset(&g, ray).or(force.then_some(IVec3::ZERO));
        if let Some(d) = d {
            if d != g.delta || force {
                self.apply_grab(&g, d);
                g.delta = d;
            }
        }
        self.drag = Drag::Grab(g);
    }

    /// Finish (or cancel) a grab.
    pub fn finish_grab(&mut self, cancel: bool) {
        let Drag::Grab(g) = std::mem::replace(&mut self.drag, Drag::None) else { return };
        if cancel || (g.delta == IVec3::ZERO && !matches!(g.target, Target::Voxels { copy: true, .. })) {
            if cancel {
                self.doc = *g.base;
            }
            self.history.undo.pop();
            return;
        }
        if let Target::Voxels { cells, .. } = &g.target {
            self.set_voxel_selection(cells.iter().map(|(id, c)| (*id, *c + g.delta)).collect());
        }
    }

    /// Keys while grabbing: axis / plane locks, typed distance, Enter, Esc.
    /// Returns whether the key was used.
    pub fn grab_key_event(&mut self, key: egui::Key, mods: egui::Modifiers, ray: Option<Ray>) -> bool {
        use egui::Key;
        let Drag::Grab(g) = &mut self.drag else { return false };
        match key {
            Key::X | Key::Y | Key::Z => {
                let a = crate::axes::from_key(key).unwrap_or(0);
                let want = if mods.shift { Lock::Plane(a) } else { Lock::Axis(a) };
                g.lock = if g.lock == want { Lock::Free } else { want };
            }
            Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => {
                let n = format!("{key:?}").trim_start_matches("Num").to_string();
                g.typed.push_str(&n);
            }
            Key::Minus => {
                if g.typed.starts_with('-') {
                    g.typed.remove(0);
                } else {
                    g.typed.insert(0, '-');
                }
            }
            Key::Backspace => {
                g.typed.pop();
            }
            Key::Enter => {
                self.finish_grab(false);
                return true;
            }
            Key::Escape => {
                self.finish_grab(true);
                return true;
            }
            _ => return true,
        }
        // Recompute right away (the pointer may not move).
        if let Some(r) = ray {
            self.update_grab(&r, true);
        }
        true
    }

    // -----------------------------------------------------------------------
    // Gizmo
    // -----------------------------------------------------------------------

    /// Gizmo arm length in world units (about 80 points on screen).
    pub fn gizmo_len(&self, o: Vec3) -> Option<f32> {
        let a = self.project(o)?;
        let b = self.project(o + self.camera.right())?;
        Some(80.0 / a.distance(b).max(1e-3))
    }

    /// Rotation rings on screen: one closed polyline per axis.
    fn gizmo_rings(&self) -> Option<[Vec<Pos2>; 3]> {
        let o = self.gizmo_origin()?;
        let r = self.gizmo_len(o)? * RING;
        let ring = |a: usize| -> Vec<Pos2> {
            let (u, v) = crate::mesher::tangents(a);
            (0..=64)
                .filter_map(|i| {
                    let t = i as f32 / 64.0 * std::f32::consts::TAU;
                    self.project(o + (unit(u) * t.cos() + unit(v) * t.sin()) * r)
                })
                .collect()
        };
        Some([ring(0), ring(1), ring(2)])
    }

    /// Angle of the pointer ray around `axis` through `origin`.
    fn ring_angle(origin: Vec3, axis: usize, ray: &Ray) -> Option<f32> {
        let p = hit_any(ray, unit(axis), origin[axis])? - origin;
        let (u, v) = crate::mesher::tangents(axis);
        Some(p[v].atan2(p[u]))
    }

    /// Start turning the selection about `axis` (a gizmo ring drag).
    pub fn start_rotate(&mut self, axis: usize, ray: Ray) -> bool {
        let Some((target, origin)) = self.grab_target() else { return false };
        if matches!(target, Target::Reference(_)) {
            return false;
        }
        let Some(start_angle) = Self::ring_angle(origin, axis, &ray) else { return false };
        self.checkpoint(&format!("Rotate {}", crate::axes::name(axis)));
        let base = Box::new(self.doc.clone());
        let preview = match &target {
            Target::Voxels { cells, .. } => cells.clone(),
            _ => Vec::new(),
        };
        self.drag = Drag::Rotate(Box::new(Rotate { target, base, origin, axis, start_angle, steps: 0, preview, modal: false, typed: String::new() }));
        true
    }

    /// Pointer angle around the pivot on screen (counter-clockwise).
    fn screen_angle(&self, origin: Vec3, p: Pos2) -> Option<f32> {
        let c = self.project(origin)?;
        let d = p - c;
        (d.length() > 2.0).then(|| (-d.y).atan2(d.x))
    }

    /// R: turn the selection by circling the pointer around it, about Z
    /// (vertical) until X / Y / Z picks another axis.
    pub fn rotate_key(&mut self, ctx: &egui::Context) {
        if !matches!(self.drag, Drag::None) || self.tool.is_sketch() {
            return;
        }
        let Some((target, origin)) = self.grab_target() else {
            self.notify(if self.tool == Tool::Select && self.select_voxels { "Select some voxels first" } else { "Select an object first" });
            return;
        };
        if matches!(target, Target::Reference(_)) {
            self.notify("The size reference can only be moved");
            return;
        }
        let p = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(self.viewport_rect.center());
        let start_angle = self.screen_angle(origin, p).unwrap_or(0.0);
        self.checkpoint("Rotate");
        let base = Box::new(self.doc.clone());
        let preview = match &target {
            Target::Voxels { cells, .. } => cells.clone(),
            _ => Vec::new(),
        };
        self.drag = Drag::Rotate(Box::new(Rotate { target, base, origin, axis: 1, start_angle, steps: 0, preview, modal: true, typed: String::new() }));
    }

    /// Keys while turning with R: axis, typed degrees, Enter, Esc.
    pub fn rotate_key_event(&mut self, key: egui::Key, pointer: Option<Pos2>) -> bool {
        use egui::Key;
        let Drag::Rotate(r) = &mut self.drag else { return false };
        match key {
            Key::X | Key::Y | Key::Z => {
                if let Some(a) = crate::axes::from_key(key) {
                    r.axis = a;
                    // Re-apply the same turn about the new axis.
                    r.steps = i32::MIN;
                }
            }
            Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => {
                r.typed.push_str(format!("{key:?}").trim_start_matches("Num"));
            }
            Key::Minus => {
                if r.typed.starts_with('-') {
                    r.typed.remove(0);
                } else {
                    r.typed.insert(0, '-');
                }
            }
            Key::Backspace => {
                r.typed.pop();
            }
            Key::Enter => {
                self.finish_rotate(false);
                return true;
            }
            Key::Escape => {
                self.finish_rotate(true);
                return true;
            }
            _ => return true,
        }
        self.update_rotate(None, pointer);
        true
    }

    /// The document `base` with the target turned by `steps` quarter turns.
    fn apply_rotate(&mut self, r: &Rotate, steps: i32) -> Vec<(u64, IVec3)> {
        self.doc = (*r.base).clone();
        let k = steps.rem_euclid(4);
        let turn = crate::tools::Turn::Rotate(r.axis, k);
        let f = move |v: &crate::voxel::Volume| turn.apply(v);
        match &r.target {
            Target::Voxels { cells, .. } => {
                if k == 0 {
                    return cells.clone();
                }
                crate::voxel_select::transform_cells(&mut self.doc, cells, f)
            }
            Target::Objects(objs) => {
                for (id, _) in objs {
                    if let Some(o) = self.doc.get_mut(*id) {
                        o.transform(&turn);
                    }
                }
                Vec::new()
            }
            Target::Reference(_) => Vec::new(),
        }
    }

    /// Follow the pointer: a ray (ring drag) or the screen position (R).
    pub fn update_rotate(&mut self, ray: Option<&Ray>, pointer: Option<Pos2>) {
        let Drag::Rotate(mut r) = std::mem::replace(&mut self.drag, Drag::None) else { return };
        let force = r.steps == i32::MIN;
        if force {
            r.steps = 0;
            self.doc = (*r.base).clone();
        }
        let angle = if r.modal {
            // Circling counter-clockwise on screen turns counter-clockwise
            // about an axis pointing at the viewer.
            let toward = unit(r.axis).dot(self.camera.back()) >= 0.0;
            pointer.and_then(|p| self.screen_angle(r.origin, p)).map(|a| if toward { a } else { 2.0 * r.start_angle - a })
        } else {
            ray.and_then(|ray| Self::ring_angle(r.origin, r.axis, ray))
        };
        let typed = r.typed.parse::<f32>().ok().map(|deg| (deg / 90.0).round() as i32);
        if let Some(steps) = typed {
            if steps != r.steps || force {
                r.preview = self.apply_rotate(&r, steps);
                r.steps = steps;
            }
        } else if let Some(a) = angle {
            let mut d = a - r.start_angle;
            // Unwrap to (−π, π] around the last step so turns accumulate.
            let last = r.steps as f32 * std::f32::consts::FRAC_PI_2;
            while d - last > std::f32::consts::PI {
                d -= std::f32::consts::TAU;
            }
            while d - last < -std::f32::consts::PI {
                d += std::f32::consts::TAU;
            }
            let steps = (d / std::f32::consts::FRAC_PI_2).round() as i32;
            if steps != r.steps || force {
                r.preview = self.apply_rotate(&r, steps);
                r.steps = steps;
            }
        }
        self.drag = Drag::Rotate(r);
    }

    pub fn finish_rotate(&mut self, cancel: bool) {
        let Drag::Rotate(r) = std::mem::replace(&mut self.drag, Drag::None) else { return };
        if cancel || r.steps.rem_euclid(4) == 0 {
            self.doc = *r.base;
            self.history.undo.pop();
            return;
        }
        // Recompute once more for the final selection.
        let sel = self.apply_rotate(&r, r.steps);
        if matches!(r.target, Target::Voxels { .. }) {
            self.set_voxel_selection(sel);
        }
    }

    /// The readout while turning.
    pub fn rotate_label(&self) -> Option<String> {
        let Drag::Rotate(r) = &self.drag else { return None };
        let typed = if r.typed.is_empty() { String::new() } else { format!("  ·  typed {}°", r.typed) };
        let keys = if r.modal { "  ·  X / Y / Z axis · click / Enter ok · Esc cancels" } else { "" };
        Some(format!("Rotate {:+}° about {}{typed}{keys}", r.steps * 90, crate::axes::name(r.axis)))
    }

    /// Screen geometry: arrows (from, tip), plane squares, centre.
    fn gizmo_geometry(&self) -> Option<(Pos2, [(Pos2, Pos2); 3], [[Pos2; 4]; 3])> {
        let o = self.gizmo_origin()?;
        let l = self.gizmo_len(o)?;
        let c = self.project(o)?;
        let mut arrows = [(c, c); 3];
        let mut squares = [[c; 4]; 3];
        // Arrows point along the displayed (Z-up) axes.
        let dir = |a: usize| unit(a) * crate::axes::sign(a) as f32;
        for a in 0..3 {
            arrows[a] = (self.project(o + dir(a) * l * 0.2)?, self.project(o + dir(a) * l)?);
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            let q = |s: f32, t: f32| self.project(o + (dir(u) * s + dir(v) * t) * l);
            squares[a] = [q(0.25, 0.25)?, q(0.45, 0.25)?, q(0.45, 0.45)?, q(0.25, 0.45)?];
        }
        Some((c, arrows, squares))
    }

    /// The gizmo part under screen point `p`.
    pub fn gizmo_part_at(&self, p: Pos2) -> Option<Part> {
        let (c, arrows, squares) = self.gizmo_geometry()?;
        if c.distance(p) < 10.0 {
            return Some(Part::Center);
        }
        for (a, (f, t)) in arrows.iter().enumerate() {
            if dist_to_segment(p, *f, *t + (*t - *f).normalized() * 6.0) < 8.0 {
                return Some(Part::Axis(a));
            }
        }
        for (a, sq) in squares.iter().enumerate() {
            if in_quad(p, sq) {
                return Some(Part::Plane(a));
            }
        }
        // Rings (not for the size reference, which only moves).
        if !self.ref_selected {
            let rings = self.gizmo_rings()?;
            let mut best: Option<(f32, usize)> = None;
            for (a, pts) in rings.iter().enumerate() {
                for w in pts.windows(2) {
                    let d = dist_to_segment(p, w[0], w[1]);
                    if d < 6.0 && best.is_none_or(|b| d < b.0) {
                        best = Some((d, a));
                    }
                }
            }
            if let Some((_, a)) = best {
                return Some(Part::Ring(a));
            }
        }
        None
    }

    pub fn draw_gizmo(&self, painter: &egui::Painter) {
        let Some((c, arrows, squares)) = self.gizmo_geometry() else { return };
        let (hover, lock) = match &self.drag {
            Drag::Grab(g) => (None, Some(g.lock)),
            _ => (self.ui.gizmo_hover, None),
        };
        let turning = match &self.drag {
            Drag::Rotate(r) => Some(r.axis),
            _ => None,
        };
        let hot = |part: Part| {
            hover == Some(part)
                || match part {
                    Part::Ring(a) => turning == Some(a),
                    Part::Axis(a) => lock == Some(Lock::Axis(a)),
                    Part::Plane(a) => lock == Some(Lock::Plane(a)),
                    Part::Center => lock == Some(Lock::Free),
                }
        };
        // Rings first, behind the arrows.
        if !self.ref_selected {
            if let Some(rings) = self.gizmo_rings() {
                for (a, pts) in rings.iter().enumerate() {
                    if turning.is_some_and(|t| t != a) {
                        continue;
                    }
                    let h = hot(Part::Ring(a));
                    let col = crate::axes::color(a);
                    painter.add(egui::Shape::line(pts.clone(), Stroke::new(if h { 3.5 } else { 2.0 }, if h { Color32::WHITE } else { col.gamma_multiply(0.85) })));
                }
            }
        }
        if turning.is_some() {
            return;
        }
        for (a, sq) in squares.iter().enumerate() {
            let col = crate::axes::color(a);
            let h = hot(Part::Plane(a));
            painter.add(egui::Shape::convex_polygon(sq.to_vec(), col.gamma_multiply(if h { 0.8 } else { 0.35 }), Stroke::new(1.0, if h { Color32::WHITE } else { col })));
        }
        for (a, (f, t)) in arrows.iter().enumerate() {
            let h = hot(Part::Axis(a));
            let col = if h { Color32::WHITE } else { crate::axes::color(a) };
            painter.line_segment([*f, *t], Stroke::new(if h { 3.5 } else { 2.5 }, col));
            let d = (*t - *f).normalized();
            if d.length() > 0.0 {
                let n = d.rot90();
                painter.add(egui::Shape::convex_polygon(vec![*t + d * 12.0, *t + n * 5.5, *t - n * 5.5], col, Stroke::NONE));
            }
        }
        let h = hot(Part::Center);
        painter.circle(c, if h { 7.5 } else { 6.0 }, if h { Color32::WHITE } else { Color32::from_gray(0xE0) }, Stroke::new(1.5, Color32::from_black_alpha(180)));
    }

    /// The label shown while grabbing.
    pub fn grab_label(&self) -> Option<String> {
        let Drag::Grab(g) = &self.drag else { return None };
        let what = match &g.target {
            Target::Objects(o) => format!("Move {} object{}", o.len(), if o.len() == 1 { "" } else { "s" }),
            Target::Voxels { cells, copy } => format!("{} {} voxels", if *copy { "Duplicate" } else { "Move" }, cells.len()),
            Target::Reference(_) => "Move size reference".to_string(),
        };
        let lock = match g.lock {
            Lock::Free => "X / Y / Z lock an axis".to_string(),
            Lock::Axis(a) => format!("along {}", crate::axes::name(a)),
            Lock::Plane(a) => format!("in the {}", crate::axes::plane_name(a)),
        };
        let typed = if g.typed.is_empty() {
            String::new()
        } else if matches!(g.lock, Lock::Axis(_)) {
            format!("  ·  typed {}", g.typed)
        } else {
            format!("  ·  typed {} (lock an axis to use it)", g.typed)
        };
        let end = if g.modal { "  ·  click / Enter ok · Esc cancels" } else { "" };
        let d = crate::axes::to_display(g.delta);
        Some(format!("{what}  {:+} {:+} {:+}  ·  {lock}{typed}{end}", d.x, d.y, d.z))
    }

    /// A long line along the locked axis while grabbing.
    pub fn grab_axis_line(&self) -> Option<(Vec3, Vec3, Color32)> {
        let Drag::Grab(g) = &self.drag else { return None };
        let Lock::Axis(a) = g.lock else { return None };
        let len = self.camera.distance.max(20.0) * 0.8;
        let o = g.origin + g.delta.as_vec3();
        Some((o - unit(a) * len, o + unit(a) * len, crate::axes::color(a)))
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

fn in_quad(p: Pos2, q: &[Pos2; 4]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let c = (b - a).x * (p - a).y - (b - a).y * (p - a).x;
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

/// Paint the grab label near the pointer.
pub fn paint_label(painter: &egui::Painter, at: Pos2, text: String) {
    let g = painter.layout_no_wrap(text, FontId::proportional(crate::ui::theme::FONT_SM), crate::ui::theme::TEXT);
    let r = egui::Rect::from_min_size(at + vec2(16.0, 12.0), g.size() + vec2(10.0, 6.0));
    painter.rect_filled(r, 4.0, Color32::from_black_alpha(200));
    painter.galley(r.min + vec2(5.0, 3.0), g, crate::ui::theme::TEXT);
    let _ = Align2::LEFT_TOP;
}
