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

/// The volume's voxels grouped into face-connected parts, biggest first.
pub fn loose_parts(vol: &Volume) -> Vec<Vec<IVec3>> {
    let mut left: HashSet<IVec3> = HashSet::new();
    vol.for_each(|p, _| {
        left.insert(p);
    });
    let mut cells: Vec<IVec3> = left.iter().copied().collect();
    cells.sort_by_key(|c| (c.y, c.z, c.x));
    let mut parts = Vec::new();
    for start in cells {
        if !left.remove(&start) {
            continue;
        }
        let (mut part, mut stack) = (Vec::new(), vec![start]);
        while let Some(c) = stack.pop() {
            part.push(c);
            for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                if left.remove(&(c + d)) {
                    stack.push(c + d);
                }
            }
        }
        parts.push(part);
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    parts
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
        let picked = self.box_pick(r);
        let n = picked.len();
        self.combine_selection(picked, mode);
        if n == 0 && mode == SelMode::Replace {
            self.notify(if xray { "No voxels in the box" } else { "No visible voxels in the box (Z: X-ray selects through)" });
        }
    }

    /// The voxels a box select over `r` would take.
    pub fn box_pick(&self, r: Rect) -> Vec<(u64, IVec3)> {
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
        if xray {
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
        }
    }

    /// Size of the box around `cells` in voxels, in display order
    /// (X, Y, Z with Z up).
    pub fn voxel_extent(&self, cells: &[(u64, IVec3)]) -> Option<IVec3> {
        let mut it = cells.iter().filter_map(|(id, c)| Some(*c + self.doc.get(*id)?.offset));
        let first = it.next()?;
        let (lo, hi) = it.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        let d = hi - lo + IVec3::ONE;
        Some(IVec3::new(d.x, d.z, d.y))
    }

    /// "12 voxels · 4 × 3 × 1" for a set of voxels.
    pub fn describe_voxels(&self, cells: &[(u64, IVec3)]) -> String {
        let n = cells.len();
        let mut s = format!("{n} voxel{}", if n == 1 { "" } else { "s" });
        if let Some(d) = self.voxel_extent(cells) {
            s += &format!(" · {} × {} × {}", d.x, d.y, d.z);
        }
        s
    }

    /// Objects a box over `r` would take (Objects mode).
    pub fn box_pick_objects(&self, r: Rect) -> Vec<u64> {
        self.doc
            .objects
            .iter()
            .filter(|o| o.visible)
            .filter_map(|o| {
                let (lo, hi) = o.world_bounds()?;
                let q = self.project((lo + hi).as_vec3() * 0.5)?;
                r.contains(q).then_some(o.id)
            })
            .collect()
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
        let inside = self.box_pick_objects(r);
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

    /// Rip the selected voxels (with their painted faces) out into a new
    /// object per source object, in place; `copy` leaves the originals.
    /// The new objects become selected, and so do their voxels, so they can
    /// be moved straight away. A source left empty is removed.
    pub fn separate_voxels(&mut self, copy: bool) {
        let cells: Vec<(u64, IVec3)> = self.live_voxel_selection().into_iter().filter(|(id, _)| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
        if cells.is_empty() {
            self.notify("Select some voxels first (Select tool in Voxels mode)");
            return;
        }
        self.checkpoint(if copy { "Copy to New Object" } else { "Separate Voxels" });
        let mut by_obj: Vec<(u64, Vec<IVec3>)> = Vec::new();
        for (id, c) in cells {
            match by_obj.iter_mut().find(|(o, _)| *o == id) {
                Some((_, v)) => v.push(c),
                None => by_obj.push((id, vec![c])),
            }
        }
        let (mut new_ids, mut new_sel, mut removed, mut n) = (Vec::new(), Vec::new(), 0, 0);
        for (id, list) in by_obj {
            let Some(i) = self.doc.index_of(id) else { continue };
            let name = self.doc.fresh_name(&format!("{} part", self.doc.objects[i].name));
            let mut part = crate::document::Object::new(self.doc.alloc_id(), name);
            let src = &self.doc.objects[i];
            part.offset = src.offset;
            for (c, color, faces) in lift_from(&src.vol, &list) {
                part.vol.set(c, color);
                for (d, f) in faces.iter().enumerate() {
                    if *f != 0 {
                        part.vol.set_face(c, d, *f);
                    }
                }
                new_sel.push((part.id, c));
                n += 1;
            }
            new_ids.push(part.id);
            let src = &mut self.doc.objects[i];
            if !copy {
                for c in &list {
                    src.vol.set(*c, 0);
                }
            }
            let empty = src.vol.is_empty();
            self.doc.objects.insert(i + 1, part);
            if empty {
                self.doc.objects.remove(i);
                removed += 1;
            }
        }
        self.selected = new_ids.clone();
        self.set_voxel_selection(new_sel);
        self.dirty = true;
        let what = if new_ids.len() == 1 { "a new object" } else { "new objects" };
        let verb = if copy { "Copied" } else { "Separated" };
        let vox = if n == 1 { "1 voxel".to_string() } else { format!("{n} voxels") };
        self.notify(if removed > 0 { format!("{verb} {vox} into {what} (the emptied object was removed)") } else { format!("{verb} {vox} into {what}") });
    }

    /// Split every selected, unlocked object into one object per loose part
    /// (voxels joined face to face). The biggest part stays in the original
    /// object, keeping its name and origin; the rest become new objects in
    /// place, carrying their painted faces and any planes touching them.
    pub fn split_loose_parts(&mut self) {
        let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| !o.locked && !o.vol.is_empty())).collect();
        if ids.is_empty() {
            self.notify("Select an unlocked object with voxels first");
            return;
        }
        let plans: Vec<(u64, Vec<Vec<IVec3>>)> = ids.iter().filter_map(|id| Some((*id, loose_parts(&self.doc.get(*id)?.vol)))).filter(|(_, p)| p.len() > 1).collect();
        if plans.is_empty() {
            self.notify(if ids.len() == 1 { "This object is already in one piece" } else { "These objects are already in one piece each" });
            return;
        }
        self.checkpoint("Split Loose Parts");
        let mut result = ids.clone();
        let mut made = 0;
        for (id, parts) in plans {
            let Some(i) = self.doc.index_of(id) else { continue };
            let owner: HashMap<IVec3, usize> = parts.iter().enumerate().skip(1).flat_map(|(k, cells)| cells.iter().map(move |c| (*c, k - 1))).collect();
            let base = format!("{} part", self.doc.objects[i].name);
            let mut new: Vec<crate::document::Object> = Vec::new();
            for cells in &parts[1..] {
                let taken = |n: &String| self.doc.objects.iter().any(|o| &o.name == n) || self.doc.sketches.iter().any(|s| &s.name == n) || new.iter().any(|o| &o.name == n);
                let name = (1..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap();
                let mut part = crate::document::Object::new(self.doc.alloc_id(), name);
                let src = &self.doc.objects[i];
                part.offset = src.offset;
                for (c, color, faces) in lift_from(&src.vol, cells) {
                    part.vol.set(c, color);
                    for (d, f) in faces.iter().enumerate() {
                        if *f != 0 {
                            part.vol.set_face(c, d, *f);
                        }
                    }
                }
                new.push(part);
            }
            let src = &mut self.doc.objects[i];
            let mut planes = Vec::new();
            src.vol.for_each_plane(|k, c| {
                let (a, b) = k.sides();
                if let Some(&p) = owner.get(&a).or(owner.get(&b)) {
                    planes.push((k, c, p));
                }
            });
            for (k, c, p) in planes {
                src.vol.set_plane(k, 0);
                new[p].vol.set_plane(k, c);
            }
            for c in owner.keys() {
                src.vol.set(*c, 0);
            }
            made += new.len();
            for (n, part) in new.into_iter().enumerate() {
                result.push(part.id);
                self.doc.objects.insert(i + 1 + n, part);
            }
        }
        self.selected = result;
        self.set_voxel_selection(Vec::new());
        self.dirty = true;
        self.notify(format!("Split off {made} loose part{}", if made == 1 { "" } else { "s" }));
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

    #[test]
    fn split_loose_parts_keeps_the_biggest() {
        let mut a = App::new(egui::Context::default(), None);
        let id = a.doc.objects[0].id;
        a.doc.objects[0].offset = IVec3::new(0, 0, 4);
        let v = &mut a.doc.objects[0].vol;
        for x in 0..3 {
            v.set(IVec3::new(x, 0, 0), crate::voxel::rgb(10, 20, 30));
        }
        v.set(IVec3::new(5, 0, 0), crate::voxel::rgb(1, 2, 3));
        v.set_face(IVec3::new(5, 0, 0), 2, crate::voxel::rgb(200, 0, 0));
        v.set(IVec3::new(6, 1, 0), crate::voxel::rgb(4, 5, 6)); // edge contact only: its own part
        let k = crate::voxel::PlaneKey { axis: 1, pos: IVec3::new(5, 1, 0) };
        v.set_plane(k, crate::voxel::rgb(9, 9, 9));
        a.selected = vec![id];
        a.split_loose_parts();
        assert_eq!(a.doc.objects.len(), 3);
        assert_eq!(a.doc.objects[0].id, id);
        assert_eq!(a.doc.objects[0].vol.voxel_count(), 3);
        assert_eq!(a.doc.objects[0].vol.plane_count(), 0);
        let p = a.doc.objects.iter().find(|o| o.vol.solid(IVec3::new(5, 0, 0))).unwrap();
        assert_eq!(p.offset, IVec3::new(0, 0, 4), "stays in place");
        assert_eq!(p.vol.voxel_count(), 1);
        assert_eq!(p.vol.face_color(IVec3::new(5, 0, 0), 2), crate::voxel::rgb(200, 0, 0));
        assert_eq!(p.vol.plane(k), crate::voxel::rgb(9, 9, 9), "the plane goes with the voxel it touches");
        assert_eq!(a.selected.len(), 3);
        assert_eq!(a.doc.voxel_count(), 5);
        a.undo();
        assert_eq!(a.doc.objects.len(), 1);
    }

    #[test]
    fn separate_rips_voxels_into_a_new_object() {
        let mut a = App::new(egui::Context::default(), None);
        let id = a.doc.objects[0].id;
        a.doc.objects[0].offset = IVec3::new(3, 0, 0);
        let v = &mut a.doc.objects[0].vol;
        v.set(IVec3::ZERO, crate::voxel::rgb(10, 20, 30));
        v.set(IVec3::X, crate::voxel::rgb(1, 2, 3));
        v.set_face(IVec3::X, 2, crate::voxel::rgb(200, 0, 0));
        a.set_voxel_selection(vec![(id, IVec3::X)]);
        a.separate_voxels(false);
        assert_eq!(a.doc.objects.len(), 2);
        let part = &a.doc.objects[1];
        assert_eq!(a.selected, vec![part.id]);
        assert_eq!(part.offset, IVec3::new(3, 0, 0), "stays where it was");
        assert_eq!(part.vol.get(IVec3::X), crate::voxel::rgb(1, 2, 3));
        assert_eq!(part.vol.face_color(IVec3::X, 2), crate::voxel::rgb(200, 0, 0));
        assert_eq!(part.vol.voxel_count(), 1);
        assert!(!a.doc.objects[0].vol.solid(IVec3::X));
        assert!(a.doc.objects[0].vol.solid(IVec3::ZERO));
        assert_eq!(a.vox_sel, vec![(part.id, IVec3::X)]);
        // Copy keeps the original; ripping everything removes the source.
        let pid = part.id;
        a.separate_voxels(true);
        assert_eq!(a.doc.objects.len(), 3);
        assert!(a.doc.get(pid).unwrap().vol.solid(IVec3::X));
        a.set_voxel_selection(vec![(id, IVec3::ZERO)]);
        a.separate_voxels(false);
        assert!(a.doc.get(id).is_none());
        assert_eq!(a.doc.objects.len(), 3);
        a.undo();
        assert!(a.doc.get(id).is_some());
    }
}
