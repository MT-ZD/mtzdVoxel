//! Stray voxels: tiny loose parts away from an object's main body, usually
//! left by a slip of the brush. They're found per object when it changes
//! (not mid-stroke), highlighted in the viewport and can be selected or
//! deleted in one go.

use std::collections::HashMap;

use glam::IVec3;

use crate::app::{App, Drag};
use crate::voxel::Volume;

/// Objects bigger than this aren't scanned (it would stall every edit).
const MAX_SCAN: usize = 1_500_000;

#[derive(Default)]
pub struct Cache {
    /// Object id → (volume revision, size limit, stray cells).
    per_obj: HashMap<u64, (u64, u32, Vec<IVec3>)>,
}

/// Cells of the loose parts of at most `limit` voxels, when the volume also
/// has a bigger part (an object that's all small bits is left alone).
pub fn find(vol: &Volume, limit: u32) -> Vec<IVec3> {
    if vol.voxel_count() > MAX_SCAN {
        return Vec::new();
    }
    let parts = crate::voxel_select::loose_parts(vol);
    if parts.len() < 2 || parts[0].len() <= limit as usize {
        return Vec::new();
    }
    parts.into_iter().skip(1).filter(|p| p.len() <= limit as usize).flatten().collect()
}

impl App {
    /// Bring the stray voxel cache up to date (skipped while dragging, so
    /// strokes stay smooth; the result catches up on release).
    pub fn update_stray(&mut self) {
        if !self.settings.stray_highlight {
            self.stray.per_obj.clear();
            return;
        }
        if !matches!(self.drag, Drag::None) {
            return;
        }
        let limit = self.settings.stray_size.max(1);
        let live: Vec<u64> = self.doc.objects.iter().map(|o| o.id).collect();
        self.stray.per_obj.retain(|id, _| live.contains(id));
        for o in &self.doc.objects {
            let fresh = self.stray.per_obj.get(&o.id).is_some_and(|(rev, l, _)| *rev == o.vol.rev && *l == limit);
            if !fresh {
                self.stray.per_obj.insert(o.id, (o.vol.rev, limit, find(&o.vol, limit)));
            }
        }
    }

    /// Stray voxels of visible objects, as (object, local cell).
    pub fn stray_voxels(&self) -> Vec<(u64, IVec3)> {
        if !self.settings.stray_highlight {
            return Vec::new();
        }
        let mut out = Vec::new();
        for o in self.doc.objects.iter().filter(|o| o.visible) {
            if let Some((_, _, cells)) = self.stray.per_obj.get(&o.id) {
                out.extend(cells.iter().filter(|c| o.vol.solid(**c)).map(|c| (o.id, *c)));
            }
        }
        out
    }

    /// Select the stray voxels (Select tool, voxels) so they can be checked.
    pub fn select_stray(&mut self) {
        self.update_stray();
        let cells = self.stray_voxels();
        if cells.is_empty() {
            self.notify("No stray voxels");
            return;
        }
        self.set_tool(crate::app::Tool::Select);
        self.select_voxels = true;
        let mut objs: Vec<u64> = cells.iter().map(|(id, _)| *id).collect();
        objs.dedup();
        self.selected = objs;
        // Bring them into view, with some room around.
        let world: Vec<IVec3> = cells.iter().filter_map(|(id, c)| self.doc.get(*id).map(|o| *c + o.offset)).collect();
        let lo = world.iter().fold(IVec3::MAX, |m, c| m.min(*c)) - IVec3::splat(6);
        let hi = world.iter().fold(IVec3::MIN, |m, c| m.max(*c)) + IVec3::splat(7);
        self.camera.frame(lo.as_vec3(), hi.as_vec3());
        let n = cells.len();
        self.set_voxel_selection(cells);
        self.notify(format!("Selected {n} stray voxel{}", if n == 1 { "" } else { "s" }));
    }

    /// Delete the stray voxels of unlocked, visible objects.
    pub fn delete_stray(&mut self) {
        self.update_stray();
        let cells: Vec<(u64, IVec3)> = self.stray_voxels().into_iter().filter(|(id, _)| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
        if cells.is_empty() {
            self.notify("No stray voxels to delete");
            return;
        }
        self.checkpoint("Delete Stray Voxels");
        for (id, c) in &cells {
            if let Some(o) = self.doc.get_mut(*id) {
                o.vol.set(*c, 0);
            }
        }
        self.dirty = true;
        let n = cells.len();
        self.notify(format!("Deleted {n} stray voxel{}", if n == 1 { "" } else { "s" }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_small_loose_bits_only() {
        let mut a = App::new(egui::Context::default(), None);
        let c = crate::voxel::rgb(1, 2, 3);
        let v = &mut a.doc.objects[0].vol;
        for x in 0..10 {
            v.set(IVec3::new(x, 0, 0), c);
        }
        v.set(IVec3::new(40, 3, 0), c); // a slip far away
        v.set(IVec3::new(20, 0, 0), c);
        v.set(IVec3::new(21, 0, 0), c); // a 2-voxel bit
        assert_eq!(find(v, 1), vec![IVec3::new(40, 3, 0)]);
        assert_eq!(find(v, 2).len(), 3);
        a.settings.stray_size = 2;
        a.update_stray();
        assert_eq!(a.stray_voxels().len(), 3);
        a.delete_stray();
        assert_eq!(a.doc.voxel_count(), 10);
        assert!(a.stray_voxels().is_empty());
        a.undo();
        a.update_stray();
        assert_eq!(a.stray_voxels().len(), 3);
        // Nothing but small bits: not strays.
        let mut v = Volume::default();
        v.set(IVec3::ZERO, c);
        v.set(IVec3::new(5, 0, 0), c);
        assert!(find(&v, 4).is_empty());
    }
}
