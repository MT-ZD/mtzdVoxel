//! Triangle counts for the status bar: what the viewport draws (two per
//! visible face) and what a glTF export would contain (greedy-meshed),
//! the latter worked out on a background thread shortly after each edit.

use std::sync::mpsc::{Receiver, channel};

use crate::app::App;

#[derive(Default)]
pub struct TriStats {
    /// Document key of the export count, and the count.
    export: Option<(u64, usize)>,
    /// Running job: its key and where the result arrives.
    job: Option<(u64, Receiver<usize>)>,
    /// Key last seen and when it changed (to wait for edits to settle).
    seen: Option<(u64, std::time::Instant)>,
}

impl App {
    fn tri_key(&self) -> u64 {
        // The export settings change the count too (atlas vs vertex colours).
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&format!("{:?}", self.ui.export.opts), &mut h);
        let mut k = self.doc.vpm as u64 ^ std::hash::Hasher::finish(&h);
        for o in &self.doc.objects {
            k = k.wrapping_mul(1_000_003) ^ o.vol.rev ^ (o.visible as u64) << 63;
        }
        k
    }

    /// (viewport triangles, export triangles once known).
    pub fn tri_counts(&mut self) -> (usize, Option<usize>) {
        let mesh: usize = self
            .doc
            .objects
            .iter()
            .filter(|o| o.visible)
            .filter_map(|o| self.meshes.objects.get(&o.id))
            .map(|m| m.chunks.values().map(|e| e.faces.len()).sum::<usize>())
            .sum::<usize>()
            * 2;
        let key = self.tri_key();
        let t = &mut self.tris;
        if t.seen.is_none_or(|(k, _)| k != key) {
            t.seen = Some((key, std::time::Instant::now()));
        }
        let settled = t.seen.is_some_and(|(_, at)| at.elapsed().as_secs_f64() > 0.4);
        if let Some((k, rx)) = &t.job {
            match rx.try_recv() {
                Ok(n) => {
                    t.export = Some((*k, n));
                    t.job = None;
                }
                // Nothing to export (or it failed): 0, and don't wait forever.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    t.export = Some((*k, 0));
                    t.job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let fresh = t.export.as_ref().is_some_and(|(k, _)| *k == key);
        // Start a count once edits have paused for a moment.
        if !fresh && t.job.as_ref().is_none_or(|(k, _)| *k != key) && settled && t.job.is_none() {
            let (tx, rx) = channel();
            let doc = self.doc.clone();
            // The export dialog's settings, so the count matches its summary.
            let opts = self.ui.export.opts.clone();
            std::thread::spawn(move || {
                if let Ok((_, s)) = crate::export::build(&doc, &opts) {
                    let _ = tx.send(s.triangles);
                }
            });
            t.job = Some((key, rx));
        }
        if !fresh {
            self.egui_ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        // The last count stays up while a new one is worked out.
        (mesh, self.tris.export.as_ref().map(|(_, n)| *n))
    }
}
