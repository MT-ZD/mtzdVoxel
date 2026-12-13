//! App-level tests: tool flows driven through `App` methods.

use glam::{DVec2, IVec3};

use crate::app::{App, Tool};
use crate::sketch::{ExtrudeMode, Shape, SketchPlane};

fn app() -> App {
    App::new(egui::Context::default(), None)
}

#[test]
fn sketch_extrude_undo_redo() {
    let mut a = app();
    let id = a.new_sketch(SketchPlane::GROUND);
    a.doc.sketch_mut(id).unwrap().shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(4.0, 4.0) });
    a.extrude.depth = 3;
    a.apply_extrude();
    assert_eq!(a.doc.voxel_count(), 48);
    // The sketch stays in the document, hidden.
    assert!(!a.doc.sketch(id).unwrap().visible);
    a.undo();
    assert_eq!(a.doc.voxel_count(), 0);
    a.redo();
    assert_eq!(a.doc.voxel_count(), 48);
}

#[test]
fn extrude_cut_and_plane() {
    let mut a = app();
    let id = a.new_sketch(SketchPlane::GROUND);
    a.doc.sketch_mut(id).unwrap().shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(4.0, 4.0) });
    a.extrude.depth = 4;
    a.apply_extrude();
    // Cut a hole down from the top.
    let top = a.new_sketch(SketchPlane { axis: 1, offset: 4 });
    a.doc.sketch_mut(top).unwrap().shapes.push(Shape::Rect { a: DVec2::new(1.0, 1.0), b: DVec2::new(3.0, 3.0) });
    a.extrude = crate::sketch::Extrude { mode: ExtrudeMode::Cut, depth: -2, ..Default::default() };
    a.apply_extrude();
    assert_eq!(a.doc.voxel_count(), 64 - 8);
    let pl = a.new_sketch(SketchPlane { axis: 2, offset: 10 });
    a.doc.sketch_mut(pl).unwrap().shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(2.0, 3.0) });
    a.extrude.mode = ExtrudeMode::Plane;
    a.apply_extrude();
    assert_eq!(a.doc.objects[0].vol.plane_count(), 6);
}

#[test]
fn object_ops() {
    let mut a = app();
    let id = a.target_object();
    for x in 0..3 {
        a.doc.get_mut(id).unwrap().vol.set(IVec3::new(x + 5, 2, 0), crate::voxel::rgb(9, 9, 9));
    }
    a.drop_to_ground();
    let o = a.doc.get(id).unwrap();
    assert_eq!(o.world_bounds(), Some((IVec3::new(-1, 0, 0), IVec3::new(2, 1, 1))));
    a.duplicate_objects();
    assert_eq!(a.doc.objects.len(), 2);
    a.selected = a.doc.objects.iter().map(|o| o.id).collect();
    a.merge_objects();
    assert_eq!(a.doc.objects.len(), 1);
    a.set_scale(32);
    assert_eq!(a.doc.vpm, 32);
    a.undo();
    assert_eq!(a.doc.vpm, 16);
}

#[test]
fn tool_switch_picks_sketch_for_extrude() {
    let mut a = app();
    let id = a.new_sketch(SketchPlane::GROUND);
    a.doc.sketch_mut(id).unwrap().shapes.push(Shape::Circle { c: DVec2::ZERO, r: 3.0 });
    a.finish_sketch();
    assert!(a.sketch.active.is_none());
    a.set_tool(Tool::Extrude);
    assert_eq!(a.sketch.active, Some(id));
}

/// Timing probe: `cargo test --release perf_probe -- --ignored --nocapture`.
#[test]
#[ignore]
fn perf_probe() {
    let mut a = app();
    let id = a.new_sketch(SketchPlane::GROUND);
    a.doc.sketch_mut(id).unwrap().shapes.push(Shape::Rect { a: DVec2::new(-64.0, -64.0), b: DVec2::new(64.0, 64.0) });
    a.extrude.depth = 128;
    let t = std::time::Instant::now();
    a.apply_extrude();
    println!("extrude 128³: {:?} ({} voxels)", t.elapsed(), a.doc.voxel_count());
    let t = std::time::Instant::now();
    let o = &a.doc.objects[0];
    let n = a.meshes.sync(o.id, &o.vol);
    println!("mesh {n} chunks: {:?}", t.elapsed());
    // A brush dab touching a few chunks.
    let t = std::time::Instant::now();
    let b = crate::tools::Brush { size: 9, shape: crate::tools::BrushShape::Sphere, ..Default::default() };
    let cells = crate::tools::footprint(&b, IVec3::new(0, 128, 0), 1);
    let o = a.doc.get_mut(id).map(|_| ()).unwrap_or(());
    let _ = o;
    let oid = a.doc.objects[0].id;
    crate::tools::stamp(&mut a.doc.get_mut(oid).unwrap().vol, &cells, crate::tools::Op::Erase, 0);
    let stamp = t.elapsed();
    let t = std::time::Instant::now();
    let o = &a.doc.objects[0];
    let n = a.meshes.sync(o.id, &o.vol);
    println!("dab {:?}, remesh {n} chunks: {:?}", stamp, t.elapsed());
    let t = std::time::Instant::now();
    let snap = a.doc.clone();
    println!("undo snapshot: {:?}", t.elapsed());
    drop(snap);
    let t = std::time::Instant::now();
    let (bytes, s) = crate::export::build(&a.doc, &Default::default()).unwrap();
    println!("export: {:?} ({} triangles, {} KB, atlas {:?})", t.elapsed(), s.triangles, bytes.len() / 1024, s.atlas);
    let t = std::time::Instant::now();
    let p = crate::preview::render(&a.doc).unwrap();
    println!("preview: {:?} ({} KB)", t.elapsed(), p.len() / 1024);
    let path = std::env::temp_dir().join("perf.mvox");
    let t = std::time::Instant::now();
    crate::io::save(&a.doc, &path, None).unwrap();
    println!("save: {:?} ({} KB)", t.elapsed(), std::fs::metadata(&path).unwrap().len() / 1024);
    let t = std::time::Instant::now();
    crate::io::load(&path).unwrap();
    println!("load: {:?}", t.elapsed());
}

/// Atlas size report for a saved file: `MVOX=path cargo test atlas_report -- --ignored --nocapture`.
#[test]
#[ignore]
fn atlas_report() {
    let path = std::env::var("MVOX").unwrap_or("/tmp/vox-multi.mvox".into());
    let doc = crate::io::load(std::path::Path::new(&path)).unwrap();
    for (label, padding, pot) in [("padded, power of two (before)", true, true), ("no padding, power of two", false, true), ("no padding, tight (default)", false, false)] {
        let o = crate::export::ExportOptions { padding, power_of_two: pot, ..Default::default() };
        let (_, s) = crate::export::build(&doc, &o).unwrap();
        println!("{label}: {:?}, {} triangles", s.atlas.unwrap(), s.triangles);
    }
}
