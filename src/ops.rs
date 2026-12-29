//! Object-level operations (the Object menu and the Objects panel).

use glam::IVec3;

use crate::app::App;
use crate::document::Object;
use crate::voxel::Volume;

impl App {
    pub fn new_object(&mut self) {
        self.checkpoint("New Object");
        let id = self.doc.alloc_id();
        let name = self.doc.fresh_name("Object");
        let at = self.active_id().and_then(|a| self.doc.index_of(a)).map(|i| i + 1).unwrap_or(self.doc.objects.len());
        self.doc.objects.insert(at, Object::new(id, name));
        self.selected = vec![id];
    }

    pub fn duplicate_objects(&mut self) {
        let ids = self.selected.clone();
        if ids.is_empty() {
            return;
        }
        self.checkpoint("Duplicate");
        let mut new_sel = Vec::new();
        for id in ids {
            let Some(i) = self.doc.index_of(id) else { continue };
            let mut o = self.doc.objects[i].clone();
            o.id = self.doc.alloc_id();
            o.name = format!("{} copy", o.name);
            new_sel.push(o.id);
            self.doc.objects.insert(i + 1, o);
        }
        self.selected = new_sel;
    }

    pub fn delete_objects(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        self.checkpoint("Delete Object");
        let ids = std::mem::take(&mut self.selected);
        self.doc.objects.retain(|o| !ids.contains(&o.id));
        self.select_default_object();
    }

    /// Merge the selected objects into the active one.
    pub fn merge_objects(&mut self) {
        let Some(target) = self.active_id() else { return };
        let others: Vec<u64> = self.selected.iter().copied().filter(|id| *id != target).collect();
        if others.is_empty() {
            return;
        }
        self.checkpoint("Merge Objects");
        let toff = self.doc.get(target).unwrap().offset;
        for id in &others {
            let Some(o) = self.doc.get(*id).cloned() else { continue };
            let d = o.offset - toff;
            let t = self.doc.get_mut(target).unwrap();
            o.vol.for_each(|p, c| {
                t.vol.set(p + d, c);
            });
            o.vol.for_each_plane(|k, c| {
                t.vol.set_plane(crate::voxel::PlaneKey { axis: k.axis, pos: k.pos + d }, c);
            });
            o.vol.for_each_face(|p, dir, c| {
                t.vol.set_face(p + d, dir, c);
            });
        }
        self.doc.objects.retain(|o| !others.contains(&o.id));
        self.selected = vec![target];
    }

    pub fn toggle_visible(&mut self, id: u64) {
        self.checkpoint("Visibility");
        if let Some(o) = self.doc.get_mut(id) {
            o.visible = !o.visible;
        }
    }

    pub fn toggle_locked(&mut self, id: u64) {
        self.checkpoint("Lock");
        if let Some(o) = self.doc.get_mut(id) {
            o.locked = !o.locked;
        }
    }

    /// Replace the volume of every selected, unlocked object.
    pub fn transform_objects(&mut self, label: &str, f: impl Fn(&Volume) -> Volume) {
        let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
        if ids.is_empty() {
            return;
        }
        self.checkpoint(label);
        for id in ids {
            if let Some(o) = self.doc.get_mut(id) {
                o.vol = f(&o.vol);
            }
        }
    }

    /// Rotate / flip the selected objects, about their custom origins.
    pub fn turn_objects(&mut self, label: &str, t: crate::tools::Turn) {
        let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
        if ids.is_empty() {
            return;
        }
        self.checkpoint(label);
        for id in ids {
            if let Some(o) = self.doc.get_mut(id) {
                o.transform(&t);
            }
        }
    }

    /// Put the origin of the objects holding the selected voxels (or, with
    /// no voxel selection, of the selected objects) at the middle of the
    /// selection, or the middle of its bottom face (`bottom`).
    pub fn set_origin(&mut self, bottom: bool) {
        let cells = if self.select_voxels { self.live_voxel_selection() } else { Vec::new() };
        let (ids, lo, hi): (Vec<u64>, IVec3, IVec3) = if !cells.is_empty() {
            let world = self.selection_world_cells(&cells, IVec3::ZERO);
            let lo = world.iter().copied().reduce(IVec3::min).unwrap();
            let hi = world.iter().copied().reduce(IVec3::max).unwrap() + 1;
            let mut ids: Vec<u64> = cells.iter().map(|(id, _)| *id).collect();
            ids.dedup();
            (ids, lo, hi)
        } else {
            let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| !o.vol.is_empty())).collect();
            let Some((lo, hi)) = ids.iter().filter_map(|id| self.doc.get(*id)?.world_bounds()).reduce(|(a, b), (c, d)| (a.min(c), b.max(d))) else {
                self.notify("Select voxels (or an object) to put the origin at");
                return;
            };
            (ids, lo, hi)
        };
        let ids: Vec<u64> = ids.into_iter().filter(|id| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
        if ids.is_empty() {
            self.notify("The object is locked");
            return;
        }
        let mut p = (lo + hi).as_vec3() * 0.5;
        if bottom {
            p.y = lo.y as f32;
        }
        self.checkpoint("Set Origin");
        for id in &ids {
            if let Some(o) = self.doc.get_mut(*id) {
                o.pivot = Some(p - o.offset.as_vec3());
            }
        }
        self.dirty = true;
        let d = glam::Vec3::new(p.x, -p.z, p.y);
        self.notify(format!("Origin set at {:.1}, {:.1}, {:.1}: exports and rotations use it", d.x, d.y, d.z));
    }

    pub fn clear_origin(&mut self) {
        let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| o.pivot.is_some() && !o.locked)).collect();
        if ids.is_empty() {
            return;
        }
        self.checkpoint("Clear Origin");
        for id in ids {
            if let Some(o) = self.doc.get_mut(id) {
                o.pivot = None;
            }
        }
        self.notify("Origin cleared: exports use the pivot chosen in the export settings");
    }

    /// Move the selected objects so they stand centred on the origin.
    pub fn drop_to_ground(&mut self) {
        let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
        if ids.is_empty() {
            return;
        }
        // Several objects move together (they keep their arrangement).
        let Some((lo, hi)) = ids.iter().filter_map(|id| self.doc.get(*id)?.world_bounds()).reduce(|(a, b), (c, d)| (a.min(c), b.max(d))) else { return };
        // Centred across the floor (rounding down for odd sizes), bottom
        // on it.
        let shift = -IVec3::new((lo.x + hi.x).div_euclid(2), lo.y, (lo.z + hi.z).div_euclid(2));
        if shift == IVec3::ZERO {
            self.notify("Already centred on the origin, on the floor");
            return;
        }
        self.checkpoint("Centre on Floor");
        for id in ids {
            if let Some(o) = self.doc.get_mut(id) {
                o.offset += shift;
            }
        }
    }

    pub fn quick_export(&mut self) {
        let Some(path) = self.ui.export.last_path.clone() else {
            self.ui.export.open = true;
            return;
        };
        self.export_to(&path);
    }

    pub fn export_to(&mut self, path: &std::path::Path) {
        let mut opts = self.ui.export.opts.clone();
        let gltf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gltf"));
        opts.format = match (gltf, opts.format) {
            (false, _) => crate::export::Format::Glb,
            (true, crate::export::Format::Glb) => crate::export::Format::Gltf,
            (true, f) => f,
        };
        match crate::export::export(&self.doc, &opts, path) {
            Ok(s) => {
                self.ui.export.last_path = Some(path.to_path_buf());
                let atlas = s.atlas.map(|[w, h]| format!(", {w}×{h} texture")).unwrap_or_default();
                self.notify(format!("Exported {} ({} objects, {} triangles{atlas})", path.display(), s.objects, s.triangles));
            }
            Err(e) => self.notify(format!("Export failed: {e}")),
        }
    }
}

impl App {
    /// Change voxels per meter (the model keeps its voxels; its real size changes).
    pub fn set_scale(&mut self, vpm: u32) {
        let vpm = vpm.clamp(1, 1024);
        if vpm == self.doc.vpm {
            return;
        }
        self.checkpoint("Scale");
        self.doc.vpm = vpm;
        self.notify(format!("{vpm} voxels per meter: one voxel is {}", crate::document::fmt_meters(1.0 / vpm as f64)));
    }
}
