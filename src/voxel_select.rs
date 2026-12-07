//! Voxel selection (Select tool in Voxels mode): box and click selection
//! (only visible voxels, or everything inside the box with X-ray), moving,
//! copying, nudging and deleting the selected voxels.

use std::collections::{HashMap, HashSet};

use egui::Rect;
use glam::{IVec3, Vec3};

use crate::app::App;
use crate::document::Document;
use crate::voxel::{Color, Volume};

/// How a box or click combines with the current selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelMode {
    Replace,
    Add,
    Remove,
}

impl SelMode {
    pub fn from_mods(m: egui::Modifiers) -> SelMode {
        if m.shift {
            SelMode::Add
        } else if m.command {
            SelMode::Remove
        } else {
            SelMode::Replace
        }
    }
}

/// A voxel's colour and its painted faces, lifted out for moving.
struct Lifted {
    obj: u64,
    cell: IVec3,
    color: Color,
    faces: [Color; 6],
}

/// Apply `f` (a whole-volume transform) to the voxels `cells`, keeping them
/// centred where they were. Returns where they ended up.
pub fn transform_cells(doc: &mut Document, cells: &[(u64, IVec3)], f: impl Fn(&Volume) -> Volume) -> Vec<(u64, IVec3)> {
    let mut by_obj: HashMap<u64, Vec<IVec3>> = HashMap::new();
    for (id, c) in cells {
        by_obj.entry(*id).or_default().push(*c);
    }
    let mut sel = Vec::new();
    for (id, list) in by_obj {
        let Some(o) = doc.get_mut(id) else { continue };
        let mut tmp = Volume::default();
        for l in lift_from(&o.vol, &list) {
            tmp.set(l.0, l.1);
            for (d, c) in l.2.iter().enumerate() {
                if *c != 0 {
                    tmp.set_face(l.0, d, *c);
                }
            }
        }
        let Some((olo, ohi)) = tmp.bounds() else { continue };
        let t = f(&tmp);
        let Some((nlo, nhi)) = t.bounds() else { continue };
        let off = ((olo + ohi) - (nlo + nhi)).div_euclid(IVec3::splat(2));
        for c in &list {
            o.vol.set(*c, 0);
        }
        t.for_each(|p, col| {
            let q = p + off;
            o.vol.set(q, col);
            for d in 0..6 {
                let fc = t.face_color(p, d);
                if fc != col {
                    o.vol.set_face(q, d, fc);
                }
            }
            sel.push((id, q));
        });
    }
    sel
}

/// (cell, colour, painted faces) of solid `cells` in `vol`.
fn lift_from(vol: &Volume, cells: &[IVec3]) -> Vec<(IVec3, Color, [Color; 6])> {
    cells
        .iter()
        .filter_map(|c| {
            let color = vol.get(*c);
            if color >> 24 == 0 {
                return None;
            }
            let mut faces = [0; 6];
            for (d, f) in faces.iter_mut().enumerate() {
                let fc = vol.face_color(*c, d);
                *f = if fc != color { fc } else { 0 };
            }
            Some((*c, color, faces))
        })
        .collect()
}

fn lift(doc: &Document, cells: &[(u64, IVec3)]) -> Vec<Lifted> {
    cells
        .iter()
        .filter_map(|&(obj, cell)| {
            let o = doc.get(obj)?;
            let color = o.vol.get(cell);
            if color >> 24 == 0 {
                return None;
            }
            let mut faces = [0; 6];
            for (d, f) in faces.iter_mut().enumerate() {
                let c = o.vol.face_color(cell, d);
                *f = if c != color { c } else { 0 };
            }
            Some(Lifted { obj, cell, color, faces })
        })
        .collect()
}

/// `base` with the voxels `cells` moved by `d` (copied when `copy`): the
/// new volumes of the objects involved.
fn moved_volumes(base: &Document, cells: &[(u64, IVec3)], d: IVec3, copy: bool) -> Vec<(u64, Volume)> {
    let lifted = lift(base, cells);
    let mut vols: HashMap<u64, Volume> = HashMap::new();
    for l in &lifted {
        vols.entry(l.obj).or_insert_with(|| base.get(l.obj).map(|o| o.vol.clone()).unwrap_or_default());
    }
    if !copy {
        for l in &lifted {
            if let Some(v) = vols.get_mut(&l.obj) {
                v.set(l.cell, 0);
            }
        }
    }
    for l in &lifted {
        if let Some(v) = vols.get_mut(&l.obj) {
            let p = l.cell + d;
            v.set(p, l.color);
            for (dir, c) in l.faces.iter().enumerate() {
                if *c != 0 {
                    v.set_face(p, dir, *c);
                }
            }
        }
    }
    vols.into_iter().collect()
}

impl App {
    /// Selected voxels that still exist (undo may have removed some).
    pub fn live_voxel_selection(&self) -> Vec<(u64, IVec3)> {
        self.vox_sel.iter().copied().filter(|(id, c)| self.doc.get(*id).is_some_and(|o| o.vol.solid(*c))).collect()
    }

    pub fn set_voxel_selection(&mut self, mut cells: Vec<(u64, IVec3)>) {
        cells.sort_unstable_by_key(|(id, c)| (*id, c.x, c.y, c.z));
        cells.dedup();
        self.vox_sel = cells;
        self.vox_sel_rev += 1;
    }

    fn combine_selection(&mut self, cells: Vec<(u64, IVec3)>, mode: SelMode) {
        let next = match mode {
            SelMode::Replace => cells,
            SelMode::Add => {
                let mut v = self.live_voxel_selection();
                v.extend(cells);
                v
            }
            SelMode::Remove => {
                let drop: HashSet<(u64, IVec3)> = cells.into_iter().collect();
                self.live_voxel_selection().into_iter().filter(|c| !drop.contains(c)).collect()
            }
        };
        self.set_voxel_selection(next);
    }

    /// Select the voxels whose centres fall inside screen rectangle `r`:
    /// all of them with X-ray, otherwise only the ones in view.
    pub fn box_select(&mut self, r: Rect, mode: SelMode) {
        let xray = self.ui.xray;
        let mut cand: Vec<(u64, IVec3, egui::Pos2)> = Vec::new();
        for o in self.doc.objects.iter().filter(|o| o.visible && !o.locked) {
            let off = o.offset;
            o.vol.for_each(|p, _| {
                // Inner voxels can't be seen without X-ray.
                if !xray && [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z].iter().all(|d| o.vol.solid(p + *d)) {
                    return;
                }
                if let Some(q) = self.project((p + off).as_vec3() + Vec3::splat(0.5)) {
                    if r.contains(q) {
                        cand.push((o.id, p, q));
                    }
                }
            });
        }
        let picked: Vec<(u64, IVec3)> = if xray {
            cand.into_iter().map(|(id, p, _)| (id, p)).collect()
        } else {
            // Visible: the first thing a ray through the voxel's centre hits.
            use rayon::prelude::*;
            let rays: Vec<_> = cand.iter().map(|(id, p, q)| (*id, *p, self.ray_at_pub(*q))).collect();
            let doc = &self.doc;
            rays.into_par_iter()
                .filter(|(id, p, ray)| crate::viewport::pick_in(doc, ray).is_some_and(|h| h.obj == Some(*id) && h.hit.plane.is_none() && doc.get(*id).is_some_and(|o| h.hit.cell - o.offset == *p)))
                .map(|(id, p, _)| (id, p))
                .collect()
        };
        let n = picked.len();
        self.combine_selection(picked, mode);
        if n == 0 && mode == SelMode::Replace {
            self.notify(if xray { "No voxels in the box" } else { "No visible voxels in the box (Z: X-ray selects through)" });
        }
    }

    /// Click: the voxel under the pointer (toggles with Shift).
    pub fn click_select(&mut self, mode: SelMode) {
        let hit = self.hover.and_then(|p| {
            let id = p.obj?;
            let o = self.doc.get(id)?;
            (p.hit.plane.is_none() && !o.locked).then(|| (id, p.hit.cell - o.offset))
        });
        match (hit, mode) {
            (Some(c), SelMode::Add) => {
                let mut v = self.live_voxel_selection();
                if let Some(i) = v.iter().position(|x| *x == c) {
                    v.remove(i);
                } else {
                    v.push(c);
                }
                self.set_voxel_selection(v);
            }
            (Some(c), m) => self.combine_selection(vec![c], m),
            (None, SelMode::Replace) => self.set_voxel_selection(Vec::new()),
            (None, _) => {}
        }
    }

    /// Click in Objects mode: the object under the pointer (Shift toggles,
    /// Ctrl removes); empty space clears the selection.
    pub fn click_select_object(&mut self, mode: SelMode) {
        let hit = self.hover.and_then(|p| p.obj);
        match (hit, mode) {
            (Some(id), SelMode::Add) => {
                if let Some(i) = self.selected.iter().position(|s| *s == id) {
                    self.selected.remove(i);
                } else {
                    self.selected.insert(0, id);
                }
            }
            (Some(id), SelMode::Remove) => self.selected.retain(|s| *s != id),
            (Some(id), SelMode::Replace) => self.selected = vec![id],
            (None, SelMode::Replace) => self.selected.clear(),
            (None, _) => {}
        }
    }

    /// Box in Objects mode: objects whose middle is inside the box.
    pub fn box_select_objects(&mut self, r: Rect, mode: SelMode) {
        let inside: Vec<u64> = self
            .doc
            .objects
            .iter()
            .filter(|o| o.visible)
            .filter_map(|o| {
                let (lo, hi) = o.world_bounds()?;
                let q = self.project((lo + hi).as_vec3() * 0.5)?;
                r.contains(q).then_some(o.id)
            })
            .collect();
        match mode {
            SelMode::Replace => self.selected = inside,
            SelMode::Add => {
                for id in inside {
                    if !self.selected.contains(&id) {
                        self.selected.push(id);
                    }
                }
            }
            SelMode::Remove => self.selected.retain(|s| !inside.contains(s)),
        }
    }

    /// Show `base` with the selection moved by `d` (live while dragging).
    pub fn preview_voxel_move(&mut self, base: &Document, cells: &[(u64, IVec3)], d: IVec3, copy: bool) {
        for o in &base.objects {
            if cells.iter().any(|(id, _)| *id == o.id) {
                if let Some(cur) = self.doc.get_mut(o.id) {
                    cur.vol = o.vol.clone();
                }
            }
        }
        if d == IVec3::ZERO && !copy {
            return;
        }
        for (id, v) in moved_volumes(base, cells, d, copy) {
            if let Some(o) = self.doc.get_mut(id) {
                o.vol = v;
            }
        }
    }

    /// Move (or copy) the selection by `d` as one step; consecutive nudges
    /// share an undo step.
    pub fn nudge_voxels(&mut self, d: IVec3) {
        let cells = self.live_voxel_selection();
        if cells.is_empty() {
            return;
        }
        if self.history.undo.last().map(|s| s.label != "Nudge Voxels").unwrap_or(true) || !self.history.redo.is_empty() {
            self.checkpoint("Nudge Voxels");
        }
        self.dirty = true;
        let base = self.doc.clone();
        self.preview_voxel_move(&base, &cells, d, false);
        self.set_voxel_selection(cells.into_iter().map(|(id, c)| (id, c + d)).collect());
    }

    /// Whether Rotate / Flip act on the voxel selection (else on objects).
    pub fn transforms_voxels(&self) -> bool {
        self.tool == crate::app::Tool::Select && self.select_voxels && !self.vox_sel.is_empty()
    }

    /// Rotate / flip the selected voxels with `f` (a whole-volume
    /// transform), keeping them centred where they were.
    pub fn transform_voxels(&mut self, label: &str, f: impl Fn(&Volume) -> Volume) {
        let cells = self.live_voxel_selection();
        if cells.is_empty() {
            return;
        }
        self.checkpoint(label);
        let sel = transform_cells(&mut self.doc, &cells, f);
        self.set_voxel_selection(sel);
    }

    pub fn delete_voxels(&mut self) {
        let cells = self.live_voxel_selection();
        if cells.is_empty() {
            return;
        }
        self.checkpoint("Delete Voxels");
        for (id, c) in &cells {
            if let Some(o) = self.doc.get_mut(*id) {
                o.vol.set(*c, 0);
            }
        }
        self.notify(format!("Deleted {} voxels", cells.len()));
        self.set_voxel_selection(Vec::new());
    }

    /// World cells of the selection, offset by `d` (for the highlight).
    pub fn selection_world_cells(&self, cells: &[(u64, IVec3)], d: IVec3) -> Vec<IVec3> {
        cells.iter().filter_map(|(id, c)| self.doc.get(*id).filter(|o| o.visible).map(|o| *c + o.offset + d)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_carries_colour_and_painted_faces() {
        let mut doc = Document::new(16);
        let id = doc.objects[0].id;
        let v = &mut doc.objects[0].vol;
        v.set(IVec3::ZERO, crate::voxel::rgb(10, 20, 30));
        v.set(IVec3::X, crate::voxel::rgb(1, 2, 3));
        v.set_face(IVec3::ZERO, 2, crate::voxel::rgb(200, 0, 0));
        let out = moved_volumes(&doc, &[(id, IVec3::ZERO)], IVec3::new(0, 0, 5), false);
        let v = &out[0].1;
        assert!(!v.solid(IVec3::ZERO));
        assert_eq!(v.get(IVec3::new(0, 0, 5)), crate::voxel::rgb(10, 20, 30));
        assert_eq!(v.face_color(IVec3::new(0, 0, 5), 2), crate::voxel::rgb(200, 0, 0));
        assert_eq!(v.face_color(IVec3::new(0, 0, 5), 0), crate::voxel::rgb(10, 20, 30));
        assert!(v.solid(IVec3::X));
        let out = moved_volumes(&doc, &[(id, IVec3::ZERO)], IVec3::new(0, 0, 5), true);
        assert!(out[0].1.solid(IVec3::ZERO));
    }
}
