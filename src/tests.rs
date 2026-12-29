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
    // Already there: no undo step.
    let n = a.history.undo.len();
    a.drop_to_ground();
    assert_eq!(a.history.undo.len(), n);
    // Two objects move as one, keeping their arrangement.
    a.new_object();
    let other = a.doc.objects.last().unwrap().id;
    a.doc.get_mut(other).unwrap().vol.set(IVec3::new(10, 5, 4), crate::voxel::rgb(9, 9, 9));
    a.selected = vec![id, other];
    a.drop_to_ground();
    let (b1, b2) = (a.doc.get(id).unwrap().world_bounds().unwrap(), a.doc.get(other).unwrap().world_bounds().unwrap());
    assert_eq!(b2.0 - b1.0, IVec3::new(11, 5, 4), "kept apart as before");
    assert_eq!(b1.0.min(b2.0).y, 0);
    assert_eq!((b1.0.x.min(b2.0.x) + b1.1.x.max(b2.1.x)).div_euclid(2), 0);
    a.undo();
    a.selected = vec![id];
    a.doc.objects.retain(|o| o.id == id);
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

#[cfg(unix)]
#[test]
fn aseprite_live_link() {
    use crate::voxel::{PlaneKey, rgb};
    let mut a = app();
    let id = a.new_sketch(SketchPlane { axis: 2, offset: 10 });
    a.doc.sketch_mut(id).unwrap().shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(2.0, 3.0) });
    a.extrude = crate::sketch::Extrude { mode: ExtrudeMode::Plane, ..Default::default() };
    a.apply_extrude();
    let obj = a.doc.objects[0].id;
    a.doc.objects[0].offset = IVec3::new(5, 0, 0);
    let k = { let mut v = None; a.doc.objects[0].vol.for_each_plane(|k, _| v = Some(k)); v.unwrap() };
    let world = PlaneKey { axis: k.axis, pos: k.pos + IVec3::new(5, 0, 0) };
    let mut normal = IVec3::ZERO;
    normal[k.axis as usize] = 1;
    let hit = crate::voxel::Hit { cell: world.pos, normal, t: 1.0, plane: Some(world) };
    // A stand-in for Aseprite that exits straight away.
    a.settings.aseprite_path = "/bin/true".into();
    a.edit_in_aseprite(&crate::viewport::Pick { obj: Some(obj), hit, point: glam::Vec3::ZERO });
    assert_eq!(a.aseprite.len(), 1);
    let path = a.aseprite[0].path.clone();
    let mut img = image::open(&path).unwrap().into_rgba8();
    assert_eq!(img.dimensions(), (2, 3));
    // "Save in Aseprite": paint one pixel, clear another.
    img.put_pixel(0, 0, image::Rgba([1, 2, 3, 255]));
    img.put_pixel(1, 2, image::Rgba([0, 0, 0, 0]));
    std::thread::sleep(std::time::Duration::from_millis(20));
    img.save(&path).unwrap();
    let ctx = egui::Context::default();
    a.now = 10.0;
    a.poll_aseprite(&ctx);
    let vol = &a.doc.objects[0].vol;
    assert_eq!(vol.plane_count(), 5);
    let mut cols = Vec::new();
    vol.for_each_plane(|_, c| cols.push(c));
    assert!(cols.contains(&rgb(1, 2, 3)));
    // Polling again without a new save changes nothing; undo restores.
    a.now = 11.0;
    a.poll_aseprite(&ctx);
    assert_eq!(a.history.undo.last().unwrap().label, "Aseprite Texture");
    a.undo();
    assert_eq!(a.doc.objects[0].vol.plane_count(), 6);
    a.stop_aseprite(|_| true);
    assert!(!path.exists());
}

#[test]
fn pixel_mode_layers_and_flatten_on_model_edit() {
    use crate::pixel::Mode;
    use crate::voxel::rgb;
    let mut a = app();
    let grey = rgb(90, 90, 90);
    for x in 0..8 {
        for z in 0..4 {
            a.doc.objects[0].vol.set(IVec3::new(x, 0, z), grey);
        }
    }
    let obj = a.doc.objects[0].id;
    let top = crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell: IVec3::new(2, 0, 1), normal: IVec3::Y, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    assert!(a.enter_pixel(&top));
    assert_eq!(a.mode, Mode::Pixel);
    assert_eq!(a.pixel_stack().unwrap().patch.size, [8, 4]);
    a.edit_pixel_stack("New Layer", |s| {
        s.add_layer();
        true
    });
    a.edit_pixel_stack("Paint", |s| {
        let i = s.active;
        std::sync::Arc::make_mut(&mut s.layers[i].px)[0] = [255, 0, 0, 255];
        true
    });
    let red_faces = |a: &App| {
        let mut n = 0;
        a.doc.objects[0].vol.for_each_face(|_, _, c| n += (c == rgb(255, 0, 0)) as usize);
        n
    };
    assert_eq!(red_faces(&a), 1);
    // Leaving and coming back keeps the layers.
    a.exit_pixel();
    assert!(a.enter_pixel(&top));
    assert_eq!(a.pixel_stack().unwrap().layers.len(), 2);
    // Undo the paint and the new layer; the model follows.
    a.undo();
    assert_eq!(red_faces(&a), 0);
    a.undo();
    assert_eq!(a.pixel_stack().unwrap().layers.len(), 1);
    a.redo();
    a.redo();
    assert_eq!(red_faces(&a), 1);
    // Changing the model under the layers flattens them on the way in.
    a.exit_pixel();
    a.doc.objects[0].vol.set(IVec3::new(8, 0, 0), grey);
    assert!(a.enter_pixel(&top));
    let s = a.pixel_stack().unwrap();
    assert_eq!(s.layers.len(), 1);
    assert_eq!(s.patch.size, [9, 4]);
    assert_eq!(red_faces(&a), 1);
    assert_eq!(a.doc.pixel.len(), 1);
}

#[test]
fn pixel_mode_tabs() {
    use crate::pixel::Mode;
    use crate::voxel::rgb;
    let mut a = app();
    for x in 0..8 {
        for y in 0..3 {
            for z in 0..4 {
                a.doc.objects[0].vol.set(IVec3::new(x, y, z), rgb(90, 90, 90));
            }
        }
    }
    let obj = a.doc.objects[0].id;
    let pick = |cell: IVec3, normal: IVec3| crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell, normal, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    let top = pick(IVec3::new(2, 2, 1), IVec3::Y);
    let side = pick(IVec3::new(2, 1, 3), IVec3::Z);
    assert!(a.enter_pixel(&top));
    let first = a.pixel.stack.unwrap();
    a.pixel.zoom = 24.0;
    a.pixel.fit = false;
    // Another surface opens in a second tab; the first keeps its view.
    a.exit_pixel();
    assert!(a.enter_pixel(&side));
    let second = a.pixel.stack.unwrap();
    assert_ne!(first, second);
    assert_eq!(a.pixel.tabs.iter().map(|t| t.stack).collect::<Vec<_>>(), [first, second]);
    a.open_pixel_stack(first);
    assert_eq!(a.pixel.zoom, 24.0);
    // The same surface again is the same tab.
    a.exit_pixel();
    assert!(a.enter_pixel(&top));
    assert_eq!(a.pixel.tabs.len(), 2);
    // Closing the active tab shows the other; closing the last leaves the mode.
    a.close_pixel_tab(first);
    assert_eq!(a.pixel.stack, Some(second));
    assert_eq!(a.mode, Mode::Pixel);
    a.close_pixel_tab(second);
    assert_eq!(a.mode, Mode::Model);
    assert!(a.pixel.tabs.is_empty());
}

#[test]
fn pixel_copy_paste_between_tabs() {
    use crate::commands::Press;
    use crate::pixel::IRect;
    use crate::voxel::rgb;
    use egui::{Key, Modifiers};
    let mut a = app();
    for x in 0..8 {
        for y in 0..3 {
            for z in 0..4 {
                a.doc.objects[0].vol.set(IVec3::new(x, y, z), rgb(90, 90, 90));
            }
        }
    }
    let obj = a.doc.objects[0].id;
    let pick = |cell: IVec3, normal: IVec3| crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell, normal, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    let key = |a: &mut App, key: Key, mods: Modifiers| crate::ui::pixel_canvas::dispatch(a, Press { key, physical: None, mods });
    // Paint two red pixels on the top, copy them.
    assert!(a.enter_pixel(&pick(IVec3::new(2, 2, 1), IVec3::Y)));
    a.edit_pixel_stack("Paint", |s| {
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        px[0] = [255, 0, 0, 255];
        px[1] = [255, 0, 0, 255];
        true
    });
    a.pixel.sel = Some(crate::pixel::Sel::rect(IRect { x0: 0, y0: 0, x1: 2, y1: 1 }, a.pixel_stack().unwrap().w()));
    assert!(key(&mut a, Key::C, Modifiers::COMMAND));
    assert_eq!(a.pixel.clip.as_ref().map(|c| (c.w, c.h)), Some((2, 1)));
    // Paste on the side, in another tab, and move it one pixel right.
    a.exit_pixel();
    assert!(a.enter_pixel(&pick(IVec3::new(2, 1, 3), IVec3::Z)));
    let red = |a: &App| a.pixel_stack().unwrap().composite().iter().filter(|p| p[0] == 255 && p[1] == 0).count();
    assert_eq!(red(&a), 0);
    assert!(key(&mut a, Key::V, Modifiers::COMMAND));
    assert!(a.pixel.floating.is_some());
    assert_eq!(red(&a), 2);
    key(&mut a, Key::ArrowRight, Modifiers::NONE);
    let s = a.pixel_stack().unwrap();
    let w = s.w() as usize;
    let c = s.composite();
    assert!(c[0][0] != 255 && c[1][0] == 255 && c[2][0] == 255);
    let _ = w;
    // Esc takes it away; paste again and Enter keeps it.
    key(&mut a, Key::Escape, Modifiers::NONE);
    assert_eq!(red(&a), 0);
    key(&mut a, Key::V, Modifiers::COMMAND);
    key(&mut a, Key::Enter, Modifiers::NONE);
    assert!(a.pixel.floating.is_none());
    assert_eq!(red(&a), 2);
    // The model shows it, and one undo removes it.
    let model_red = |a: &App| {
        let mut n = 0;
        a.doc.objects[0].vol.for_each_face(|_, _, c| n += (c == rgb(255, 0, 0)) as usize);
        n
    };
    assert_eq!(model_red(&a), 4);
    a.undo();
    assert_eq!(model_red(&a), 2);
}

#[test]
fn pixel_transforms_mask_and_saved_tabs() {
    use crate::pixel::{IRect, Mode};
    use crate::ui::pixel_canvas::{transform, Xform};
    use crate::voxel::rgb;
    let mut a = app();
    // An L-shaped top: 4 × 3 with one corner cell missing.
    for x in 0..4 {
        for z in 0..3 {
            if (x, z) != (3, 2) {
                a.doc.objects[0].vol.set(IVec3::new(x, 0, z), rgb(90, 90, 90));
            }
        }
    }
    let obj = a.doc.objects[0].id;
    let pick = |cell: IVec3, normal: IVec3| crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell, normal, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    assert!(a.enter_pixel(&pick(IVec3::new(1, 0, 1), IVec3::Y)));
    let (w, h) = { let s = a.pixel_stack().unwrap(); (s.w() as usize, s.h() as usize) };
    assert_eq!((w, h), (4, 3));
    let mask = a.pixel_mask().unwrap();
    assert_eq!(mask.iter().filter(|m| !**m).count(), 1);
    // Painting everything leaves the cell with no face empty.
    a.edit_pixel_stack("Paint", |s| {
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        for p in px.iter_mut() {
            *p = [0, 0, 0, 0];
        }
        true
    });
    a.pixel.tool = crate::pixel::Tool::Fill;
    crate::ui::pixel_canvas::dispatch(&mut a, crate::commands::Press { key: egui::Key::A, physical: None, mods: egui::Modifiers::COMMAND });
    a.pixel.sel = None;
    let blocked = mask.iter().position(|m| !*m).unwrap();
    {
        // Through the canvas: a filled rectangle over the whole patch.
        let s = a.pixel_stack_mut().unwrap();
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        let mut c = crate::pixel::Canvas::new(px, 4, 3);
        c.mask = Some(&mask);
        c.rect(IRect { x0: 0, y0: 0, x1: 4, y1: 3 }, true, 1, [255, 0, 0, 255]);
    }
    let px = a.pixel_stack().unwrap().layers[0].px.clone();
    assert_eq!(px[blocked][3], 0);
    assert_eq!(px.iter().filter(|p| p[3] == 255).count(), 11);
    // Flip a selected pixel; rotate a 2 × 1 strip about its centre.
    a.edit_pixel_stack("Clear", |s| {
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        for p in px.iter_mut() {
            *p = [0; 4];
        }
        px[0] = [9, 9, 9, 255];
        true
    });
    a.pixel.sel = Some(crate::pixel::Sel::rect(IRect { x0: 0, y0: 0, x1: 2, y1: 1 }, a.pixel_stack().unwrap().w()));
    transform(&mut a, Xform::FlipH);
    let px = a.pixel_stack().unwrap().layers[0].px.clone();
    assert!(px[0][3] == 0 && px[1][3] == 255);
    transform(&mut a, Xform::RotCw);
    let f = a.pixel.floating.as_ref().unwrap();
    assert_eq!((f.sw, f.sh), (1, 2));
    crate::ui::pixel_canvas::drop_floating(&mut a);
    let px = a.pixel_stack().unwrap().layers[0].px.clone();
    // The strip turned: the painted pixel is now in column 0 or 1, row 1.
    assert_eq!(px.iter().filter(|p| p[3] == 255).count(), 1);
    assert!(px[w][3] == 255 || px[w + 1][3] == 255 || px[1][3] == 255 || px[0][3] == 255);
    // Open tabs are saved and come back on load, in the Pixel mode.
    a.edit_pixel_stack("New Layer", |s| {
        s.add_layer();
        true
    });
    let sid = a.pixel.stack.unwrap();
    let path = std::env::temp_dir().join("mtzd_tabs_test.mvox");
    // (Not save_to / open_path: they touch the recent files list.)
    a.store_pixel_tabs();
    crate::io::save(&a.doc, &path, None).unwrap();
    let mut b = app();
    b.set_document(crate::io::load(&path).unwrap(), Some(path.clone()));
    b.restore_pixel_tabs();
    assert_eq!(b.mode, Mode::Pixel);
    assert_eq!(b.pixel.stack, Some(sid));
    assert_eq!(b.pixel.tabs.len(), 1);
    let _ = std::fs::remove_file(&path);
}

/// The Select tool's transform box: lifting, cancelling, scaling with a
/// handle, turning, Delete, Reselect, and Esc staying in the mode.
#[test]
fn pixel_transform_box() {
    use crate::commands::Press;
    use crate::pixel::{IRect, Mode, Tool};
    use crate::ui::pixel_canvas::{dispatch, drag_to, press, release};
    use crate::voxel::rgb;
    use egui::{Key, Modifiers, PointerButton};
    let mut a = app();
    // A 6 × 4 top with one cell missing at (5, 3).
    for x in 0..6 {
        for z in 0..4 {
            if (x, z) != (5, 3) {
                a.doc.objects[0].vol.set(IVec3::new(x, 0, z), rgb(90, 90, 90));
            }
        }
    }
    let obj = a.doc.objects[0].id;
    let pick = crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell: IVec3::new(1, 0, 1), normal: IVec3::Y, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    assert!(a.enter_pixel(&pick));
    let w = a.pixel_stack().unwrap().w() as usize;
    assert_eq!(w, 6);
    let key = |a: &mut App, key: Key, mods: Modifiers| dispatch(a, Press { key, physical: None, mods });
    let layer = |a: &App| a.pixel_stack().unwrap().layers[0].px.clone();
    let red = [255, 0, 0, 255];
    a.edit_pixel_stack("Paint", |s| {
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        px[0] = red;
        px[1] = red;
        true
    });
    let before = layer(&a);
    a.pixel.tool = Tool::Select;
    a.pixel.sel = Some(crate::pixel::Sel::rect(IRect { x0: 0, y0: 0, x1: 2, y1: 1 }, a.pixel_stack().unwrap().w()));
    // Drag from inside: lifts and moves; Esc puts the pixels back.
    let drag = |a: &mut App, from: [f32; 2], to: [f32; 2], mods: Modifiers| {
        press(a, [from[0] as i32, from[1] as i32], from, PointerButton::Primary, mods);
        drag_to(a, [to[0] as i32, to[1] as i32], to, mods);
        release(a);
    };
    drag(&mut a, [0.5, 0.5], [2.5, 1.5], Modifiers::NONE);
    assert!(a.pixel.floating.is_some());
    let px = layer(&a);
    assert!(px[0][3] == 0 && px[w + 2] == red && px[w + 3] == red);
    key(&mut a, Key::Escape, Modifiers::NONE);
    assert!(a.pixel.floating.is_none());
    assert_eq!(*layer(&a), *before);
    assert_eq!(a.pixel.sel.as_ref().map(|s| s.r), Some(IRect { x0: 0, y0: 0, x1: 2, y1: 1 }));
    // Esc again deselects, and once more stays in the mode.
    key(&mut a, Key::Escape, Modifiers::NONE);
    assert_eq!(a.pixel.sel, None);
    key(&mut a, Key::Escape, Modifiers::NONE);
    assert_eq!(a.mode, Mode::Pixel);
    // Reselect brings it back.
    key(&mut a, Key::D, Modifiers::COMMAND.plus(Modifiers::SHIFT));
    assert_eq!(a.pixel.sel.as_ref().map(|s| s.r), Some(IRect { x0: 0, y0: 0, x1: 2, y1: 1 }));
    // The bottom-right handle doubles it (nearest neighbour): 4 × 2 of red.
    a.pixel.zoom = 20.0;
    drag(&mut a, [2.0, 1.0], [4.0, 2.0], Modifiers::NONE);
    let f = a.pixel.floating.as_ref().unwrap();
    assert_eq!(f.bx.rect, [0.0, 0.0, 4.0, 2.0]);
    let px = layer(&a);
    assert_eq!(px.iter().filter(|p| **p == red).count(), 8);
    // Moved onto the cell with no face: the layer can't hold it there, the
    // floating pixels still have it, and moving back shows it again.
    drag(&mut a, [1.0, 1.0], [3.0, 3.0], Modifiers::NONE);
    assert_eq!(a.pixel.floating.as_ref().unwrap().bx.rect, [2.0, 2.0, 6.0, 4.0]);
    assert_eq!(layer(&a)[3 * w + 5][3], 0);
    assert_eq!(layer(&a).iter().filter(|p| **p == red).count(), 7);
    key(&mut a, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(layer(&a).iter().filter(|p| **p == red).count(), 8);
    // Turning by a quarter (just outside the top-right corner, Shift snaps).
    let f = a.pixel.floating.as_ref().unwrap();
    let c = f.bx.centre();
    let tr = f.bx.corners()[1];
    let from = [tr[0] + 0.5, tr[1] - 0.5];
    let d = [from[0] - c[0], from[1] - c[1]];
    let to = [c[0] - d[1], c[1] + d[0]];
    drag(&mut a, from, to, Modifiers::SHIFT);
    let f = a.pixel.floating.as_ref().unwrap();
    assert!((f.bx.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{}", f.bx.angle);
    assert_eq!((f.out.0.width(), f.out.0.height()), (2, 4));
    // Delete takes the floating pixels away and keeps the hole.
    key(&mut a, Key::Delete, Modifiers::NONE);
    assert!(a.pixel.floating.is_none());
    let px = layer(&a);
    assert!(px[0][3] == 0 && px[1][3] == 0 && !px.iter().any(|p| *p == red));
    // One undo brings back the two pixels.
    a.undo();
    assert_eq!(*layer(&a), *before);
}

/// Selections of any shape: modes, lasso, wand, invert; a shaped lift
/// moves only its pixels; fills stay inside.
#[test]
fn pixel_shaped_selections() {
    use crate::commands::Press;
    use crate::pixel::{IRect, Sel, SelMode, Tool};
    use crate::ui::pixel_canvas::{dispatch, drag_to, press, release};
    use crate::voxel::rgb;
    use egui::{Key, Modifiers, PointerButton};
    let mut a = app();
    for x in 0..8 {
        for z in 0..8 {
            a.doc.objects[0].vol.set(IVec3::new(x, 0, z), rgb(90, 90, 90));
        }
    }
    let obj = a.doc.objects[0].id;
    let pick = crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell: IVec3::new(1, 0, 1), normal: IVec3::Y, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    assert!(a.enter_pixel(&pick));
    let (w, h) = (8u32, 8u32);
    assert_eq!(a.pixel_stack().unwrap().w(), w);
    let key = |a: &mut App, key: Key, mods: Modifiers| dispatch(a, Press { key, physical: None, mods });
    let count = |a: &App| a.pixel.sel.as_ref().map(|s| s.to_mask(h).iter().filter(|b| **b).count()).unwrap_or(0);
    // Modes on plain masks.
    let r = |x0, y0, x1, y1| Sel::rect(IRect { x0, y0, x1, y1 }, w).to_mask(h);
    let s = Sel::combine(None, r(0, 0, 4, 4), SelMode::Replace, w, h);
    let s = Sel::combine(s.as_ref(), r(2, 2, 6, 6), SelMode::Add, w, h).unwrap();
    assert_eq!(s.to_mask(h).iter().filter(|b| **b).count(), 16 + 16 - 4);
    assert_eq!(s.r, IRect { x0: 0, y0: 0, x1: 6, y1: 6 });
    assert!(s.mask.is_some());
    let t = Sel::combine(Some(&s), r(0, 0, 3, 3), SelMode::Subtract, w, h).unwrap();
    assert!(!t.contains(1, 1) && t.contains(3, 3));
    let i = Sel::combine(Some(&s), r(3, 3, 8, 8), SelMode::Intersect, w, h).unwrap();
    assert_eq!(i.r, IRect { x0: 3, y0: 3, x1: 6, y1: 6 });
    assert!(i.mask.is_none());
    // Drags with modifiers: Shift adds a second rectangle.
    a.pixel.tool = Tool::Select;
    a.pixel.zoom = 40.0;
    let drag = |a: &mut App, from: [f32; 2], to: [f32; 2], mods: Modifiers| {
        press(a, [from[0] as i32, from[1] as i32], from, PointerButton::Primary, mods);
        drag_to(a, [to[0] as i32, to[1] as i32], to, mods);
        release(a);
    };
    drag(&mut a, [0.5, 0.5], [1.5, 1.5], Modifiers::NONE);
    assert_eq!(count(&a), 4);
    drag(&mut a, [4.5, 4.5], [5.5, 5.5], Modifiers::SHIFT);
    assert_eq!(count(&a), 8);
    drag(&mut a, [0.5, 0.5], [0.5, 1.5], Modifiers::ALT);
    assert_eq!(count(&a), 6);
    // Invert, and back.
    key(&mut a, Key::I, Modifiers::COMMAND.plus(Modifiers::SHIFT));
    assert_eq!(count(&a), 64 - 6);
    key(&mut a, Key::I, Modifiers::COMMAND.plus(Modifiers::SHIFT));
    assert_eq!(count(&a), 6);
    // Lasso: a triangle.
    key(&mut a, Key::D, Modifiers::COMMAND);
    a.pixel.tool = Tool::Lasso;
    press(&mut a, [0, 0], [0.0, 0.0], PointerButton::Primary, Modifiers::NONE);
    for p in [[8.0, 0.0], [0.0, 8.0], [0.0, 0.0]] {
        drag_to(&mut a, [p[0] as i32, p[1] as i32], p, Modifiers::NONE);
    }
    release(&mut a);
    // Pixel centres strictly inside x + y < 8: 28 of them.
    assert_eq!(count(&a), 28);
    // Magic wand: paint a red L, click it.
    let red = [255, 0, 0, 255];
    a.edit_pixel_stack("Paint", |s| {
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        for i in [0, 1, 2, 8, 16] {
            px[i] = red;
        }
        px[7] = red;
        true
    });
    a.pixel.tool = Tool::Wand;
    a.pixel.contiguous = true;
    press(&mut a, [0, 0], [0.5, 0.5], PointerButton::Primary, Modifiers::NONE);
    release(&mut a);
    assert_eq!(count(&a), 5);
    a.pixel.contiguous = false;
    a.pixel.sel = None;
    press(&mut a, [0, 0], [0.5, 0.5], PointerButton::Primary, Modifiers::NONE);
    release(&mut a);
    assert_eq!(count(&a), 6);
    // Moving the L moves only its pixels; the grey around stays.
    a.pixel.contiguous = true;
    a.pixel.sel = None;
    press(&mut a, [0, 0], [0.5, 0.5], PointerButton::Primary, Modifiers::NONE);
    release(&mut a);
    key(&mut a, Key::ArrowRight, Modifiers::NONE);
    key(&mut a, Key::ArrowDown, Modifiers::NONE);
    key(&mut a, Key::Enter, Modifiers::NONE);
    let px = a.pixel_stack().unwrap().layers[0].px.clone();
    for i in [9, 10, 11, 17, 25] {
        assert_eq!(px[i], red, "{i}");
    }
    assert_eq!(px[0][3], 0);
    assert_eq!(px[12], [90, 90, 90, 255]);
    assert_eq!(count(&a), 5);
    // A fill stays inside the shaped selection.
    a.pixel.tool = Tool::Fill;
    a.primary = crate::document::Rgba::from_u8([0, 0, 255, 255]);
    a.pixel.contiguous = false;
    press(&mut a, [1, 1], [1.5, 1.5], PointerButton::Primary, Modifiers::NONE);
    release(&mut a);
    let px = a.pixel_stack().unwrap().layers[0].px.clone();
    assert_eq!(px.iter().filter(|p| **p == [0, 0, 255, 255]).count(), 5);
}

/// A projection paints the first face seen from a side, across steps.
#[test]
fn projection_paints_a_whole_side() {
    use crate::voxel::rgb;
    let mut a = app();
    // A 4 × 4 floor, with a 2 × 4 step on its left half, and a hole.
    for x in 0..4 {
        for z in 0..4 {
            if (x, z) == (3, 3) {
                continue;
            }
            a.doc.objects[0].vol.set(IVec3::new(x, 0, z), rgb(90, 90, 90));
            if x < 2 {
                a.doc.objects[0].vol.set(IVec3::new(x, 1, z), rgb(90, 90, 90));
            }
        }
    }
    let obj = a.doc.objects[0].id;
    // From the top (+Y internal).
    assert!(a.enter_projection(obj, 2));
    let s = a.pixel_stack().unwrap();
    assert_eq!((s.w(), s.h()), (4, 4));
    assert!(s.patch.describe().contains("Top"));
    let mask = a.pixel_mask().unwrap();
    assert_eq!(mask.iter().filter(|m| !**m).count(), 1);
    a.edit_pixel_stack("Paint", |s| {
        let px = std::sync::Arc::make_mut(&mut s.layers[0].px);
        for p in px.iter_mut() {
            *p = [255, 0, 0, 255];
        }
        true
    });
    // Both levels got their top faces painted: 8 on the step, 7 below.
    let mut tops = Vec::new();
    a.doc.objects[0].vol.for_each_face(|c, d, col| {
        if d == 2 && col == rgb(255, 0, 0) {
            tops.push(c);
        }
    });
    assert_eq!(tops.len(), 15);
    assert!(tops.contains(&IVec3::new(0, 1, 0)) && tops.contains(&IVec3::new(3, 0, 0)));
    // Opening it again reuses the stack.
    let sid = a.pixel.stack;
    a.exit_pixel();
    assert!(a.enter_projection(obj, 2));
    assert_eq!(a.pixel.stack, sid);
}

#[test]
fn scale2x_smooths_diagonals() {
    let (k, o) = ([0u8, 0, 0, 255], [0u8; 4]);
    // A 2 × 2 diagonal.
    let src = [k, o, o, k];
    let out = crate::pixel::scale2x(&src, 2, 2);
    assert_eq!(out.len(), 16);
    // The inner corners next to the diagonal fill in.
    assert_eq!(out[1 * 4 + 2], k);
    assert_eq!(out[2 * 4 + 1], k);
    let (n, big, m) = crate::pixel::rotsprite_source(&src, None, 2, 2);
    assert_eq!((n, big.len(), m.len()), (8, 256, 256));
}

/// Recolouring: the effect shows live, stays inside the selection, Cancel
/// (Esc) puts the layer back, OK (Enter) keeps it as one undo step.
#[test]
fn pixel_effects_preview_live() {
    use crate::commands::{Press, PixelCmd};
    use crate::fx::Fx;
    use crate::pixel::{IRect, Sel};
    use crate::ui::{pixel_canvas, pixel_fx};
    use crate::voxel::rgb;
    use egui::{Key, Modifiers};
    let mut a = app();
    for x in 0..4 {
        for z in 0..4 {
            a.doc.objects[0].vol.set(IVec3::new(x, 0, z), rgb(90, 90, 90));
        }
    }
    let obj = a.doc.objects[0].id;
    let pick = crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell: IVec3::new(1, 0, 1), normal: IVec3::Y, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
    assert!(a.enter_pixel(&pick));
    let w = a.pixel_stack().unwrap().w();
    let red = [200, 0, 0, 255];
    a.edit_pixel_stack("Paint", |s| {
        for p in std::sync::Arc::make_mut(&mut s.layers[0].px).iter_mut() {
            *p = red;
        }
        true
    });
    let layer = |a: &App| a.pixel_stack().unwrap().layers[0].px.clone();
    let key = |a: &mut App, key: Key| pixel_canvas::dispatch(a, Press { key, physical: None, mods: Modifiers::NONE });
    let before = layer(&a);
    let undo0 = a.history.undo.len();
    // Only the left column is selected.
    a.pixel.sel = Some(Sel::rect(IRect { x0: 0, y0: 0, x1: 1, y1: 4 }, w));
    // Ctrl+I: Invert Colours, previewed at once.
    pixel_canvas::dispatch(&mut a, Press { key: Key::I, physical: None, mods: Modifiers::COMMAND });
    assert!(a.pixel.fx.is_some());
    let px = layer(&a);
    assert_eq!(px[0], [55, 255, 255, 255]);
    assert_eq!(px[1], red, "outside the selection");
    // Other commands wait while it's open.
    assert!(!pixel_canvas::cmd_enabled(&a, PixelCmd::Clear));
    key(&mut a, Key::Escape);
    assert!(a.pixel.fx.is_none());
    assert_eq!(*layer(&a), *before);
    assert_eq!(a.history.undo.len(), undo0);
    // Hue / Saturation: changing a setting updates the preview; Enter keeps it.
    pixel_canvas::run(&mut a, PixelCmd::Effect(Fx::HueSaturation));
    a.pixel.fx.as_mut().unwrap().params.hue = 120.0;
    pixel_fx::update(&mut a);
    let px = layer(&a);
    assert!(px[0][1] > 150 && px[0][0] < 50, "red turned green: {:?}", px[0]);
    assert_eq!(px[w as usize], [px[0][0], px[0][1], px[0][2], 255]);
    assert_eq!(px[1], red);
    key(&mut a, Key::Enter);
    assert!(a.pixel.fx.is_none());
    assert_eq!(a.history.undo.len(), undo0 + 1);
    assert_eq!(a.pixel.fx_params.hue, 120.0, "settings remembered");
    a.undo();
    assert_eq!(*layer(&a), *before);
    // Replace Colour with nothing to replace leaves no undo step.
    a.pixel.sel = None;
    pixel_canvas::run(&mut a, PixelCmd::Effect(Fx::ReplaceColour));
    a.pixel.fx.as_mut().unwrap().params.from = [1, 2, 3, 255];
    pixel_fx::update(&mut a);
    let n = a.history.undo.len();
    pixel_fx::ok(&mut a);
    assert_eq!(a.history.undo.len(), n - 1);
    // Clicking the canvas picks the colour to replace.
    pixel_canvas::run(&mut a, PixelCmd::Effect(Fx::ReplaceColour));
    a.pixel.fx.as_mut().unwrap().params.to = [0, 0, 255, 255];
    pixel_fx::pick(&mut a, [2, 2], false);
    assert!(layer(&a).iter().all(|p| *p == [0, 0, 255, 255]));
    pixel_fx::cancel(&mut a);
    assert_eq!(*layer(&a), *before);
}

/// Pixel tabs side by side: dragging a tab to a pane's side splits the
/// view, into a pane moves it there, closing a pane's last tab removes the
/// pane, and the layout is saved with the document.
#[test]
fn pixel_split_panes() {
    use crate::pixel::{Mode, TabDrop};
    use crate::voxel::rgb;
    let mut a = app();
    for x in 0..4 {
        for y in 0..2 {
            for z in 0..4 {
                a.doc.objects[0].vol.set(IVec3::new(x, y, z), rgb(90, 90, 90));
            }
        }
    }
    let obj = a.doc.objects[0].id;
    let open = |a: &mut App, cell: IVec3, normal: IVec3| {
        let pick = crate::viewport::Pick { obj: Some(obj), hit: crate::voxel::Hit { cell, normal, t: 1.0, plane: None }, point: glam::Vec3::ZERO };
        assert!(a.enter_pixel(&pick));
        a.pixel.stack.unwrap()
    };
    let top = open(&mut a, IVec3::new(1, 1, 1), IVec3::Y);
    let side = open(&mut a, IVec3::new(3, 1, 1), IVec3::X);
    let front = open(&mut a, IVec3::new(1, 1, 3), IVec3::Z);
    assert_eq!(a.pixel.panes.len(), 1);
    // Split: the side tab goes right, and has the focus.
    a.move_pixel_tab(side, TabDrop::Split { pane: 0, right: true });
    assert_eq!(a.pixel.panes.len(), 2);
    assert_eq!(a.pixel.stack, Some(side));
    assert_eq!(a.focused_pane(), 1);
    assert_eq!(a.pixel.panes[0].shown, front, "the left pane shows the tab that was active");
    assert!((a.pixel.panes.iter().map(|p| p.frac).sum::<f32>() - 1.0).abs() < 1e-4);
    // Splitting a pane with only that tab beside itself does nothing.
    a.move_pixel_tab(side, TabDrop::Split { pane: 1, right: false });
    assert_eq!(a.pixel.panes.len(), 2);
    // A third pane, left of everything.
    a.move_pixel_tab(top, TabDrop::Split { pane: 0, right: false });
    assert_eq!(a.pixel.panes.iter().map(|p| p.shown).collect::<Vec<_>>(), vec![top, front, side]);
    // Clicking another pane's tab moves the focus there; edits go to it.
    a.open_pixel_stack(front);
    assert_eq!(a.focused_pane(), 1);
    a.pixel.zoom = 3.0;
    a.open_pixel_stack(side);
    assert_eq!(a.pixel.tabs.iter().find(|t| t.stack == front).unwrap().zoom, 3.0, "each pane keeps its view");
    // Moving a pane's only tab into another removes the pane.
    a.move_pixel_tab(top, TabDrop::Into(2));
    assert_eq!(a.pixel.panes.len(), 2);
    assert_eq!(a.pixel.panes[1].shown, top);
    assert_eq!(a.pixel.stack, Some(top));
    // Saved and loaded with the layout.
    let path = std::env::temp_dir().join("mtzd_panes_test.mvox");
    a.store_pixel_tabs();
    crate::io::save(&a.doc, &path, None).unwrap();
    let mut b = app();
    b.set_document(crate::io::load(&path).unwrap(), Some(path.clone()));
    b.restore_pixel_tabs();
    let _ = std::fs::remove_file(&path);
    assert_eq!(b.mode, Mode::Pixel);
    assert_eq!(b.pixel.panes.len(), 2);
    assert_eq!(b.pixel.stack, Some(top));
    assert_eq!(b.pixel.panes.iter().map(|p| p.shown).collect::<Vec<_>>(), vec![front, top]);
    // Closing the focused pane's tabs falls back to its neighbour, then
    // to the other pane.
    b.close_pixel_tab(top);
    assert_eq!(b.pixel.stack, Some(side));
    b.close_pixel_tab(side);
    assert_eq!(b.pixel.panes.len(), 1);
    assert_eq!(b.pixel.stack, Some(front));
}

/// Construction shapes: toggled on the selection (or for new shapes),
/// kept with their shapes through delete, duplicate, undo and saving, and
/// left out of extrusion.
#[test]
fn sketch_construction_shapes() {
    use crate::commands::Cmd;
    let mut a = app();
    let id = a.new_sketch(SketchPlane { axis: 1, offset: 0 });
    a.sketch.active = Some(id);
    {
        let s = a.doc.sketch_mut(id).unwrap();
        s.shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(4.0, 4.0) });
        s.shapes.push(Shape::Circle { c: DVec2::new(2.0, 2.0), r: 8.0 });
        s.shapes.push(Shape::Rect { a: DVec2::new(10.0, 0.0), b: DVec2::new(12.0, 2.0) });
    }
    let cells = |a: &App| a.doc.sketch(id).unwrap().cells().len();
    assert!(cells(&a) > 20);
    // K on the circle: only the two rectangles are left in the profile.
    a.sketch.selected = vec![1];
    a.run_cmd(Cmd::ToggleConstruction, &egui::Context::default());
    assert_eq!(Cmd::ToggleConstruction.checked(&a), Some(true));
    assert_eq!(cells(&a), 16 + 4);
    // Deleting the first shape keeps the flag on the circle.
    a.sketch.selected = vec![0];
    a.delete_shapes();
    let s = a.doc.sketch(id).unwrap();
    assert!(s.is_construction(0) && !s.is_construction(1));
    // A duplicate of the circle is construction too.
    a.sketch.selected = vec![0];
    a.duplicate_shapes();
    assert!(a.doc.sketch(id).unwrap().is_construction(2));
    // Saved and loaded.
    let path = std::env::temp_dir().join("mtzd_construction_test.mvox");
    crate::io::save(&a.doc, &path, None).unwrap();
    let d = crate::io::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(d.sketches[0].construction, vec![true, false, true]);
    // Undo back to before the toggle.
    a.undo();
    a.undo();
    a.undo();
    assert!(!a.doc.sketch(id).unwrap().is_construction(1));
    // Nothing selected: new shapes are drawn as construction.
    a.sketch.selected.clear();
    a.toggle_construction();
    assert!(a.sketch.construction);
}

#[test]
fn sketch_constraints_across_shapes() {
    use crate::constraints::{Constraint, EdgeRef, Elem, Kind, PointRef, Pt, ORIGIN};
    let mut a = app();
    let id = a.new_sketch(SketchPlane { axis: 1, offset: 0 });
    a.sketch.active = Some(id);
    {
        let s = a.doc.sketch_mut(id).unwrap();
        s.shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(10.0, 4.0) });
        s.shapes.push(Shape::Circle { c: DVec2::new(20.0, 9.0), r: 3.0 });
        s.shapes.push(Shape::Polygon { pts: vec![DVec2::new(30.0, 0.0), DVec2::new(40.0, 2.0), DVec2::new(34.0, 8.0)] });
    }
    let sk = |a: &App| a.doc.sketch(id).unwrap().clone();
    let p = |shape, pt| Elem::Point(PointRef { shape, pt });
    // Point of the polygon onto the rectangle's top edge (point on line).
    a.sketch.elems = vec![p(2, Pt::Vertex(0)), Elem::Edge(EdgeRef { shape: 0, edge: 2 })];
    assert!(a.add_constraint(Kind::Coincident));
    assert!(matches!(sk(&a).constraints.last(), Some(Constraint::PointOnLine { .. })));
    let Shape::Polygon { pts } = &sk(&a).shapes[2] else { panic!() };
    assert!((pts[0].y - 4.0).abs() < 1e-6, "{pts:?}");
    // The rectangle's corner onto the origin.
    a.sketch.elems = vec![p(ORIGIN, Pt::Center), p(0, Pt::Corner(0))];
    assert!(a.add_constraint(Kind::Coincident));
    // Circle tangent to the rectangle's right edge.
    a.sketch.elems = vec![Elem::Edge(EdgeRef { shape: 0, edge: 1 }), Elem::Curve(1)];
    assert!(a.add_constraint(Kind::Tangent));
    let s = sk(&a);
    let (Shape::Circle { c, r }, Shape::Rect { b: rb, .. }) = (&s.shapes[1], &s.shapes[0]) else { panic!() };
    assert!(((c.x - rb.x).abs() - r).abs() < 1e-6, "{c} {r} {rb}");
    // The rectangle stayed on the origin and kept its size.
    assert_eq!(s.shapes[0], Shape::Rect { a: DVec2::ZERO, b: DVec2::new(10.0, 4.0) });
    // Polygon vertices 1 and 2 mirrored across the sketch's second axis.
    a.sketch.elems = vec![p(2, Pt::Vertex(1)), p(2, Pt::Vertex(2)), Elem::Edge(EdgeRef { shape: ORIGIN, edge: 1 })];
    assert!(a.add_constraint(Kind::Symmetric));
    let Shape::Polygon { pts } = &sk(&a).shapes[2] else { panic!() };
    assert!((pts[1].x + pts[2].x).abs() < 1e-5 && (pts[1].y - pts[2].y).abs() < 1e-5, "{pts:?}");
    // Every constraint still holds, and the origin survives deleting a shape.
    let n = sk(&a).constraints.len();
    a.sketch.selected = vec![1];
    a.delete_shapes();
    let s = sk(&a);
    assert!(s.constraints.len() < n);
    assert!(s.constraints.iter().any(|c| c.shapes().contains(&ORIGIN)));
}

#[test]
fn sketch_constraint_tool_picks_then_applies() {
    use crate::constraints::{Constraint, EdgeRef, Elem, Kind, PointRef, Pt};
    let mut a = app();
    let id = a.new_sketch(SketchPlane { axis: 1, offset: 0 });
    a.sketch.active = Some(id);
    a.set_tool(crate::app::Tool::SketchSelect);
    {
        let s = a.doc.sketch_mut(id).unwrap();
        s.shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(10.0, 4.0) });
        s.shapes.push(Shape::Rect { a: DVec2::new(14.0, 1.0), b: DVec2::new(18.0, 6.0) });
        s.shapes.push(Shape::Circle { c: DVec2::new(30.0, 3.0), r: 2.0 });
        s.shapes.push(Shape::Circle { c: DVec2::new(40.0, 3.0), r: 4.0 });
    }
    // O with nothing picked: the tool starts and waits.
    a.constraint_command(Kind::Coincident);
    assert_eq!(a.sketch.con_tool, Some(Kind::Coincident));
    assert!(a.doc.sketch(id).unwrap().constraints.is_empty());
    // Two corners of different rectangles: applied at the second pick.
    a.constraint_tool_pick(Elem::Point(PointRef { shape: 1, pt: Pt::Corner(0) }));
    assert!(a.doc.sketch(id).unwrap().constraints.is_empty());
    a.constraint_tool_pick(Elem::Point(PointRef { shape: 0, pt: Pt::Corner(2) }));
    let s = a.doc.sketch(id).unwrap();
    assert_eq!(s.constraints.len(), 1);
    assert_eq!(s.shapes[1], Shape::Rect { a: DVec2::new(10.0, 4.0), b: DVec2::new(14.0, 9.0) });
    // The tool stays; two circles make them concentric.
    assert_eq!(a.sketch.con_tool, Some(Kind::Coincident));
    a.constraint_tool_pick(Elem::Curve(2));
    a.constraint_tool_pick(Elem::Curve(3));
    let s = a.doc.sketch(id).unwrap();
    assert_eq!(s.constraints.len(), 2);
    let (Shape::Circle { c: c2, .. }, Shape::Circle { c: c3, .. }) = (&s.shapes[2], &s.shapes[3]) else { panic!() };
    assert!((*c2 - *c3).length() < 1e-6);
    // Dimension tool: an edge alone could still become a distance or an
    // angle, so it waits; Enter applies the length.
    a.end_constraint_tool();
    a.constraint_command(Kind::Dimension);
    a.constraint_tool_pick(Elem::Edge(EdgeRef { shape: 0, edge: 0 }));
    assert_eq!(a.doc.sketch(id).unwrap().constraints.len(), 2);
    assert!(a.apply_constraint_tool());
    assert!(matches!(a.doc.sketch(id).unwrap().constraints.last(), Some(Constraint::DistU { d, .. }) if (*d - 10.0).abs() < 1e-9));
    // A pick that doesn't fit starts over from itself.
    a.sketch.dim_edit = None;
    a.end_constraint_tool();
    a.constraint_command(Kind::Tangent);
    a.constraint_tool_pick(Elem::Point(PointRef { shape: 0, pt: Pt::Corner(0) }));
    assert!(a.sketch.elems.is_empty());
}

#[test]
fn sketch_drawing_snaps_become_constraints() {
    use crate::constraints::{Constraint, EdgeRef, Elem, PointRef, Pt};
    let mut a = app();
    let id = a.new_sketch(SketchPlane { axis: 1, offset: 0 });
    a.sketch.active = Some(id);
    a.doc.sketch_mut(id).unwrap().shapes.push(Shape::Rect { a: DVec2::new(0.0, 0.0), b: DVec2::new(10.0, 4.0) });
    // A rectangle drawn from the first one's top-right corner to a point on
    // its... elsewhere (end not snapped).
    a.set_tool(crate::app::Tool::SketchRect);
    a.sketch.draft = Some(crate::app::ShapeDraft { start: DVec2::new(10.0, 4.0), fields: Default::default(), field: 0, press_at: egui::Pos2::ZERO, snap: Some(Elem::Point(PointRef { shape: 0, pt: Pt::Corner(2) })) });
    a.sketch.cursor = Some(DVec2::new(16.0, 8.0));
    a.place_draft();
    let s = a.doc.sketch(id).unwrap();
    assert_eq!(s.shapes.len(), 2);
    assert!(matches!(s.constraints.as_slice(), [Constraint::Coincident { a: PointRef { shape: 0, pt: Pt::Corner(2) }, b: PointRef { shape: 1, pt: Pt::Corner(0) } }]), "{:?}", s.constraints);
    // A circle centred on the rectangle's bottom edge.
    a.set_tool(crate::app::Tool::SketchCircle);
    a.sketch.draft = Some(crate::app::ShapeDraft { start: DVec2::new(5.0, 0.0), fields: Default::default(), field: 0, press_at: egui::Pos2::ZERO, snap: Some(Elem::Edge(EdgeRef { shape: 0, edge: 0 })) });
    a.sketch.cursor = Some(DVec2::new(7.0, 0.0));
    a.sketch.snap_to = None;
    a.place_draft();
    let s = a.doc.sketch(id).unwrap();
    assert!(matches!(s.constraints.last(), Some(Constraint::PointOnLine { p: PointRef { shape: 2, pt: Pt::Center }, .. })));
    // Undo removes the circle and its constraint together.
    a.undo();
    let s = a.doc.sketch(id).unwrap();
    assert_eq!((s.shapes.len(), s.constraints.len()), (2, 1));
}

#[test]
fn origin_at_selected_voxel_drives_rotation_and_export() {
    use crate::voxel::rgb;
    let mut a = app();
    let id = a.doc.objects[0].id;
    a.selected = vec![id];
    // An L: a bar along X with a post at its far end (the hinge).
    for x in 0..5 {
        a.doc.objects[0].vol.set(IVec3::new(x, 0, 0), rgb(9, 9, 9));
    }
    a.doc.objects[0].vol.set(IVec3::new(4, 1, 0), rgb(1, 2, 3));
    a.doc.objects[0].offset = IVec3::new(10, 0, 0);
    a.tool = Tool::Select;
    a.select_voxels = true;
    a.set_voxel_selection(vec![(id, IVec3::new(4, 1, 0))]);
    a.set_origin(false);
    assert_eq!(a.doc.objects[0].world_pivot(), Some(glam::Vec3::new(14.5, 1.5, 0.5)));
    // Turning the object keeps that voxel where it is.
    a.select_voxels = false;
    let ctx = egui::Context::default();
    for _ in 0..4 {
        crate::commands::Cmd::RotateY.run(&mut a, &ctx);
        let o = &a.doc.objects[0];
        let mut hinge = None;
        o.vol.for_each(|p, c| {
            if c == rgb(1, 2, 3) {
                hinge = Some(p + o.offset);
            }
        });
        assert_eq!(hinge, Some(IVec3::new(14, 1, 0)));
        assert_eq!(o.world_pivot(), Some(glam::Vec3::new(14.5, 1.5, 0.5)));
    }
    crate::commands::Cmd::FlipX.run(&mut a, &ctx);
    assert!(a.doc.objects[0].vol.solid(IVec3::new(14, 1, 0) - a.doc.objects[0].offset));
    // The export node sits at the origin (metres).
    let opts = crate::export::ExportOptions { format: crate::export::Format::Gltf, ..Default::default() };
    let (bytes, _) = crate::export::build(&a.doc, &opts).unwrap();
    let js: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let vpm = a.doc.vpm as f64;
    let t: Vec<f64> = js["nodes"][0]["translation"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!((t[0] - 14.5 / vpm).abs() < 1e-6 && (t[1] - 1.5 / vpm).abs() < 1e-6 && (t[2] - 0.5 / vpm).abs() < 1e-6, "{t:?}");
    a.clear_origin();
    assert!(a.doc.objects[0].pivot.is_none());
}
