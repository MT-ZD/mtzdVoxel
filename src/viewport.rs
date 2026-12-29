//! The 3D viewport: camera navigation, picking, tool interaction, ghost
//! previews and overlays. Rendering itself is `render` (GPU); this module
//! builds the `SceneFrame` it draws.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use glam::{DVec2, IVec3, Vec2, Vec3};

use crate::app::{App, Drag, PolyDraft, Tool};
use crate::camera::{Camera, Ray, ViewPreset};
use crate::mesher::{self, Face};
use crate::render::{DrawItem, Line, SceneFrame, ViewportCallback};
use crate::sketch::{Shape, SketchPlane};
use crate::tools::{self, Op};
use crate::ui::theme;
use crate::voxel::{Hit, PlaneKey, Volume};

/// A surface under the pointer (world cells).
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    /// The object hit; `None` for the ground plane.
    pub obj: Option<u64>,
    pub hit: Hit,
    /// World point of the hit (voxel units).
    pub point: Vec3,
}

impl Pick {
    pub fn ground(&self) -> bool {
        self.obj.is_none()
    }
}

/// Cast a ray against every visible object, then the ground (y = 0).
pub fn pick(app: &App, ray: &Ray) -> Option<Pick> {
    pick_in(&app.doc, ray)
}

/// `pick` against a given document (strokes pick against the document as
/// it was when they started).
pub fn pick_in(doc: &crate::document::Document, ray: &Ray) -> Option<Pick> {
    let mut best: Option<Pick> = None;
    for o in doc.objects.iter().filter(|o| o.visible) {
        let origin = ray.origin - o.offset.as_vec3();
        if let Some(mut h) = crate::voxel::raycast(&o.vol, origin, ray.dir, 1e6) {
            if best.as_ref().is_none_or(|b| h.t < b.hit.t) {
                h.cell += o.offset;
                if let Some(k) = &mut h.plane {
                    k.pos += o.offset;
                }
                best = Some(Pick { obj: Some(o.id), hit: h, point: ray.at(h.t) });
            }
        }
    }
    if best.is_none() {
        if let Some(t) = ray.hit_plane(Vec3::Y, 0.0) {
            let p = ray.at(t);
            let cell = IVec3::new(p.x.floor() as i32, -1, p.z.floor() as i32);
            best = Some(Pick { obj: None, hit: Hit { cell, normal: IVec3::Y, t, plane: None }, point: p });
        }
    }
    best
}

fn axis_of(n: IVec3) -> usize {
    if n.x != 0 {
        0
    } else if n.y != 0 {
        1
    } else {
        2
    }
}

/// A world point snapped to the sketch grid (`step` voxels; 0 = free).
pub fn snap_point(p: Vec3, step: f64) -> Vec3 {
    if step <= 0.0 {
        return p;
    }
    let s = step as f32;
    (p / s).round() * s
}

// ---------------------------------------------------------------------------
// Ghost previews
// ---------------------------------------------------------------------------

/// Meshes of a temporary volume, cached by a key of their inputs.
#[derive(Default)]
pub struct Ghost {
    key: u64,
    pub chunks: Vec<(IVec3, Arc<Vec<Face>>, u64)>,
    pub cells: usize,
}

#[derive(Default)]
pub struct Ghosts {
    pub brush: Ghost,
    pub extrude: Ghost,
    /// What the bucket would recolour.
    pub fill: Ghost,
    /// Selected voxels (Select tool, Voxels mode).
    pub selection: Ghost,
    /// The layer Build Up would add.
    pub layer: Ghost,
    /// The faces the Paint brush would recolour, in the paint colour.
    pub paint: Ghost,
}

impl Ghosts {
    /// Hide every hover preview (the selection stays).
    pub fn clear_all(&mut self) {
        self.brush.clear();
        self.extrude.clear();
        self.fill.clear();
        self.layer.clear();
        self.paint.clear();
    }
}

fn hash_of(h: impl Hash) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    h.hash(&mut s);
    s.finish()
}

impl Ghost {
    /// Rebuild when `key` changed. `build` fills a volume (world cells).
    fn update(&mut self, key: u64, build: impl FnOnce(&mut Volume)) {
        if self.key == key && key != 0 {
            return;
        }
        self.key = key;
        let mut v = Volume::default();
        build(&mut v);
        self.cells = v.voxel_count() + v.plane_count();
        use rayon::prelude::*;
        let keys: Vec<IVec3> = v.chunks.keys().copied().collect();
        self.chunks = keys
            .into_par_iter()
            .map(|k| {
                let faces = mesher::mesh_chunk(&mesher::neighbourhood(&v, k));
                (k, Arc::new(faces), crate::voxel::next_rev())
            })
            .collect();
    }

    /// Rebuild from a list of faces: (world cell, direction, is a plane).
    fn update_faces(&mut self, key: u64, build: impl FnOnce() -> Vec<(IVec3, usize, bool)>) {
        if self.key == key && key != 0 {
            return;
        }
        self.key = key;
        let faces = build();
        self.cells = faces.len();
        let mut by_chunk: HashMap<IVec3, Vec<Face>> = HashMap::new();
        for (p, d, plane) in faces {
            let l = IVec3::new(p.x.rem_euclid(crate::voxel::CS), p.y.rem_euclid(crate::voxel::CS), p.z.rem_euclid(crate::voxel::CS));
            let w0 = l.x as u32 | (l.y as u32) << 5 | (l.z as u32) << 10 | (d as u32) << 15 | 0xFF << 18 | (plane as u32) << 26;
            by_chunk.entry(crate::voxel::chunk_of(p)).or_default().push([w0, crate::voxel::rgb(255, 255, 255)]);
        }
        self.chunks = by_chunk.into_iter().map(|(k, f)| (k, Arc::new(f), crate::voxel::next_rev())).collect();
    }

    fn clear(&mut self) {
        if self.key != 0 {
            *self = Ghost::default();
        }
    }

    fn items(&self, slot: u64, tint: [f32; 4]) -> impl Iterator<Item = DrawItem> + '_ {
        self.chunks.iter().enumerate().map(move |(i, (k, faces, generation))| DrawItem {
            key: u64::MAX - slot * 1_000_000 - i as u64,
            generation: *generation,
            faces: faces.clone(),
            origin: (*k * crate::voxel::CS).as_vec3(),
            tint,
            extra: [0.0, 1.0, 1.0, 0.0],
        })
    }
}

// ---------------------------------------------------------------------------
// Viewport
// ---------------------------------------------------------------------------

/// Pointer press bookkeeping for buttons that orbit on drag and click
/// otherwise (right button opens the context menu).
#[derive(Clone, Copy)]
struct Press {
    button: PointerButton,
    at: Pos2,
    moved: bool,
    /// Depth of the surface under the pointer at the press (panning keeps
    /// it under the pointer).
    depth: Option<f32>,
}

/// Smooth camera transitions (view presets, framing).
#[derive(Clone, Copy)]
pub struct CamAnim {
    from: Camera,
    to: Camera,
    start: f64,
}

const ANIM_SECS: f64 = 0.28;

impl App {
    /// Move the camera to `to` with a short animation.
    pub fn animate_camera(&mut self, to: Camera) {
        self.ui.cam_anim = Some(CamAnim { from: self.camera, to, start: self.now });
    }

    pub fn view_preset(&mut self, p: ViewPreset) {
        let mut to = self.camera;
        to.set_preset(p);
        // Turn the short way round.
        let tau = std::f32::consts::TAU;
        to.yaw = self.camera.yaw + (to.yaw - self.camera.yaw + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
        self.animate_camera(to);
    }

    pub fn frame_animated(&mut self, selection: bool) {
        let keep = self.camera;
        self.frame_view(selection);
        let to = self.camera;
        self.camera = keep;
        self.animate_camera(to);
    }

    fn tick_camera(&mut self, ctx: &egui::Context) {
        let Some(a) = self.ui.cam_anim else { return };
        let t = ((self.now - a.start) / ANIM_SECS).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - t).powi(3);
        let l = |x: f32, y: f32| x + (y - x) * e;
        self.camera = Camera {
            target: a.from.target.lerp(a.to.target, e),
            yaw: l(a.from.yaw, a.to.yaw),
            pitch: l(a.from.pitch, a.to.pitch),
            distance: (a.from.distance.ln() + (a.to.distance.ln() - a.from.distance.ln()) * e).exp(),
            ..a.to
        };
        if t >= 1.0 {
            self.ui.cam_anim = None;
        } else {
            ctx.request_repaint();
        }
    }

    pub fn ray_at_pub(&self, p: Pos2) -> Ray {
        self.ray_at(p)
    }

    fn ray_at(&self, p: Pos2) -> Ray {
        let r = self.viewport_rect;
        let uv = Vec2::new((p.x - r.left()) / r.width().max(1.0), (p.y - r.top()) / r.height().max(1.0));
        self.camera.ray(uv, r.width().max(1.0) / r.height().max(1.0))
    }

    pub fn project(&self, w: Vec3) -> Option<Pos2> {
        let r = self.viewport_rect;
        let (uv, z) = self.camera.project(w, r.width().max(1.0) / r.height().max(1.0))?;
        (z <= 1.0).then(|| pos2(r.left() + uv.x * r.width(), r.top() + uv.y * r.height()))
    }

    /// The plane of the active sketch.
    pub fn sketch_plane(&self, _p: Option<&Pick>) -> Option<SketchPlane> {
        self.sketch.active.and_then(|id| self.doc.sketch(id)).map(|s| s.plane)
    }

    /// Pointer on a sketch plane (snapped).
    fn on_plane(&self, plane: SketchPlane, ray: &Ray) -> Option<DVec2> {
        let t = ray.hit_plane(plane.normal(), plane.offset as f32).or_else(|| {
            // Looking from behind the plane.
            ray.hit_plane(-plane.normal(), -(plane.offset as f32))
        })?;
        let p = plane.to_sketch(ray.at(t));
        Some(crate::sketch::snap(p, self.sketch.snap))
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let rect = ui.max_rect();
    app.viewport_rect = rect;
    let ctx = ui.ctx().clone();
    app.tick_camera(&ctx);
    if !app.view_ready && rect.width() > 10.0 {
        app.frame_view(false);
        app.view_ready = true;
    }
    // Bring meshes up to date.
    let live: Vec<u64> = app.doc.objects.iter().map(|o| o.id).collect();
    app.meshes.retain_objects(&live);
    let mut meshed = 0;
    for o in &app.doc.objects {
        meshed += app.meshes.sync(o.id, &o.vol);
    }
    app.last_meshed = meshed;

    let resp = ui.interact(rect, ui.id().with("viewport"), Sense::click_and_drag());
    let hover_pos = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p) && resp.hovered() || !matches!(app.drag, Drag::None));
    let ray = hover_pos.map(|p| app.ray_at(p));
    app.hover = ray.as_ref().and_then(|r| pick(app, r));
    app.ui.hover_ref = ray.as_ref().and_then(|r| reference_hit(app, r)).filter(|t| app.hover.is_none_or(|h| h.obj.is_none() || *t < h.hit.t));

    // Constraint glyphs and dimension labels (laid out last frame) come
    // before shapes.
    if matches!(app.drag, Drag::None) {
        app.sketch.con_hover = if app.tool == Tool::SketchSelect { hover_pos.and_then(|p| app.sketch.glyphs.iter().rev().find(|(_, r)| r.expand(2.0).contains(p)).map(|(i, _)| *i)) } else { None };
    }
    // Move gizmo under the pointer.
    app.ui.gizmo_hover = if matches!(app.drag, Drag::None) && app.tool == Tool::Select { hover_pos.and_then(|p| app.gizmo_part_at(p)) } else { None };
    if matches!(app.drag, Drag::None) {
        let hit = if app.tool == Tool::SketchSelect && app.sketch.con_hover.is_none() { hover_pos.and_then(|p| sketch_hit(app, p, app.sketch.con_tool.is_none())) } else { None };
        app.sketch.hover = hit.and_then(|h| h.shape.map(|s| (s, h.handle)));
        app.sketch.hover_elem = hit.and_then(|h| h.elem);
    }
    app.sketch_dof();
    let gizmo = gizmo_rect(rect);
    let over_gizmo = hover_pos.is_some_and(|p| gizmo.contains(p)) && matches!(app.drag, Drag::None);
    let pie = app.ui.pie.is_some();
    if !pie {
        navigation(app, ui, &resp, rect, over_gizmo);
    }
    if !over_gizmo && !pie {
        tool_input(app, ui, &resp, ray.as_ref());
    }
    // Double-click a dimension to type its value.
    if resp.double_clicked() {
        if let Some(i) = app.sketch.con_hover.filter(|i| app.active_sketch().and_then(|s| s.constraints.get(*i)).is_some_and(|c| c.value().is_some())) {
            app.open_dimension(i);
        }
    }
    let shift = ui.input(|i| i.modifiers.shift && !i.modifiers.alt);
    let picks = matches!(app.drag, Drag::None) && picks_colour(app, ui.input(|i| i.modifiers));
    let erase = ui.input(|i| i.modifiers.command);
    update_ghosts(app, shift, picks, erase);
    cursor_icon(app, ui, &resp);

    // Render.
    let ppp = ctx.pixels_per_point();
    let size_px = [(rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32];
    let frame = build_frame(app, size_px);
    ui.painter().add(eframe::egui_wgpu::Callback::new_paint_callback(rect, ViewportCallback { frame: Arc::new(frame) }));

    overlay_2d(app, ui, rect);
    app.update_stray();
    stray_overlay(app, ui, rect);
    if app.ui.surface_pick {
        surface_pick_banner(app, ui, rect);
    }
    if matches!(app.drag, Drag::Fly) {
        fly_hint(app, ui, rect);
    }
    if let Some(p) = app.ui.pointer.filter(|_| picks && !over_gizmo && !app.ui.surface_pick) {
        let c = sample_colour(app, app.hover.as_ref()).map(|c| crate::document::Rgba::from_voxel(c).to_color32(1.0));
        crate::ui::widgets::eyedropper_cursor(ui, p, c);
    }
    draw_gizmo(app, ui, gizmo);
    sketch_banner(app, ui, rect);
    if ui.data(|d| d.get_temp::<bool>(egui::Id::new("vp_ctx")).unwrap_or(false)) {
        ui.data_mut(|d| d.remove::<bool>(egui::Id::new("vp_ctx")));
        if let Some(p) = hover_pos.or(resp.interact_pointer_pos()) {
            app.ui.ctx_menu = Some(crate::ui::CtxMenu { pos: p, objects: false, opened_frame: true, pick: app.hover });
        }
    }
    if app.ui.cam_anim.is_some() || meshed > 0 {
        ctx.request_repaint();
    }
}

/// Stray voxels: a pulsing ring on each (seen through the model, as they
/// may be tiny or hidden), an arrow at the edge for those out of view, and
/// a banner to select or delete them.
fn stray_overlay(app: &mut App, ui: &mut Ui, rect: Rect) {
    let cells = app.stray_voxels();
    if cells.is_empty() {
        return;
    }
    const COL: Color32 = Color32::from_rgb(0xFF, 0x3D, 0xF0);
    let painter = ui.painter_at(rect);
    let t = ui.input(|i| i.time) as f32;
    let pulse = (t * 4.0).sin() * 0.5 + 0.5;
    // Keep clear of the banner along the bottom.
    let inner = Rect::from_min_max(rect.min + vec2(18.0, 18.0), rect.max - vec2(18.0, 56.0));
    let mut edge: Vec<Pos2> = Vec::new();
    for (id, c) in cells.iter().take(2000) {
        let Some(o) = app.doc.get(*id) else { continue };
        let w = (*c + o.offset).as_vec3() + Vec3::splat(0.5);
        let seen = app.project(w);
        match seen.filter(|p| inner.contains(*p)) {
            Some(p) => {
                // At least a ring of 9 px, else the voxel's own size.
                let px = app.project(w + app.camera.right() * 0.5).map_or(0.0, |q| (q - p).length());
                let r = px.max(9.0) + 3.0 * pulse;
                painter.circle_stroke(p, r + 1.0, Stroke::new(3.5, Color32::from_black_alpha(140)));
                painter.circle_stroke(p, r, Stroke::new(2.0, COL));
                painter.circle_filled(p, 2.0, COL);
            }
            None => {
                // In front: towards where it projects; behind: by its side
                // of the camera.
                let d = w - app.camera.eye();
                let dir = seen.map_or(vec2(d.dot(app.camera.right()), -d.dot(app.camera.up())), |p| p - inner.center());
                let dir = if dir.length() < 1e-4 { vec2(0.0, 1.0) } else { dir.normalized() };
                // Where the ray from the centre leaves the inner rect.
                let c = inner.center();
                let k = ((inner.width() * 0.5) / dir.x.abs().max(1e-4)).min((inner.height() * 0.5) / dir.y.abs().max(1e-4));
                let p = c + dir * k;
                if !edge.iter().any(|q| q.distance(p) < 14.0) {
                    edge.push(p);
                    let n = vec2(-dir.y, dir.x);
                    let tip = p + dir * (4.0 + 3.0 * pulse);
                    let pts = vec![tip, tip - dir * 16.0 + n * 5.5, tip - dir * 16.0 - n * 5.5];
                    let shaft = [tip - dir * 14.0, tip - dir * 26.0];
                    painter.line_segment(shaft, Stroke::new(5.0, Color32::from_black_alpha(140)));
                    painter.line_segment(shaft, Stroke::new(2.5, COL));
                    painter.add(egui::Shape::convex_polygon(pts, COL, Stroke::new(1.5, Color32::from_black_alpha(160))));
                }
            }
        }
    }
    ui.ctx().request_repaint();
    if !matches!(app.drag, Drag::None) {
        return;
    }
    let n = cells.len();
    let pos = rect.center_bottom() - vec2(0.0, 12.0);
    egui::Area::new(egui::Id::new("stray_banner")).order(egui::Order::Foreground).pivot(Align2::CENTER_BOTTOM).fixed_pos(pos).show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(0x2A, 0x14, 0x2A, 235))
            .stroke(Stroke::new(1.0, COL.gamma_multiply(0.6)))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let text = format!("{}  {n} stray voxel{}", egui_phosphor::regular::CROSSHAIR, if n == 1 { "" } else { "s" });
                    crate::ui::widgets::tip(
                        ui.label(egui::RichText::new(text).size(theme::FONT_MD).color(COL)),
                        &format!("Loose bits of up to {} voxels away from the rest of their object, e.g. a slip of the brush. The size and the highlight are in Preferences", app.settings.stray_size),
                        None,
                    );
                    ui.add_space(4.0);
                    if crate::ui::widgets::tip(ui.button(format!("{}  Select", egui_phosphor::regular::SELECTION)), "Select them (and show them) to check before deleting", None).clicked() {
                        app.select_stray();
                    }
                    if crate::ui::widgets::tip(ui.button(format!("{}  Delete", egui_phosphor::regular::TRASH)), "Delete them all (undo brings them back)", None).clicked() {
                        app.delete_stray();
                    }
                    if crate::ui::widgets::tip(ui.button(egui_phosphor::regular::EYE_SLASH), "Stop highlighting stray voxels (View menu turns it back on)", None).clicked() {
                        app.settings.stray_highlight = false;
                    }
                });
            });
    });
}

/// Whether a press of `b` at the current hover position moves the camera
/// instead of using the tool.
fn button_navigates(app: &App, b: PointerButton, space: bool) -> bool {
    let on_surface = app.hover.is_some_and(|h| h.obj.is_some());
    match b {
        PointerButton::Middle => true,
        // Right button flies (or orbits); Build Up digs with it on a
        // surface; with flying off, Build and Plane erase with it there.
        PointerButton::Secondary => {
            let tool_uses = if app.settings.right_drag_fly { app.tool == Tool::BuildUp } else { matches!(app.tool, Tool::Build | Tool::Plane | Tool::BuildUp) };
            !(tool_uses && on_surface)
        }
        PointerButton::Primary => {
            space
                || app.tool == Tool::Orbit

                || (app.tool == Tool::SketchSelect && app.sketch.hover.is_none() && app.sketch.hover_elem.is_none() && app.sketch.con_hover.is_none())
                || (app.tool == Tool::Extrude && !near_extrude_handle(app))
        }
        _ => false,
    }
}

fn near_extrude_handle(app: &App) -> bool {
    extrude_handle_at(app).is_some()
}

/// The arrow under the pointer: Some(false) the main one, Some(true) the
/// one against the normal. Tips win over shafts.
fn extrude_handle_at(app: &App) -> Option<bool> {
    let p = app.ui.pointer?;
    let arrows = extrude_handles(app);
    arrows.iter().find(|(_, tip, _)| p.distance(*tip) < 12.0).or_else(|| arrows.iter().find(|(_, tip, base)| dist_to_segment(p, *base, *tip) < 12.0)).map(|a| a.0)
}

fn navigation(app: &mut App, ui: &Ui, resp: &egui::Response, rect: Rect, over_gizmo: bool) {
    let press_id = egui::Id::new("vp_press");
    let mut press: Option<Press> = ui.data(|d| d.get_temp(press_id));
    let (pressed, released, delta, pos, mods, space) = ui.input(|i| {
        let mut pr = None;
        let mut rl = Vec::new();
        for e in &i.events {
            if let egui::Event::PointerButton { button, pressed, pos, .. } = e {
                if *pressed {
                    pr = Some((*button, *pos));
                } else {
                    rl.push(*button);
                }
            }
        }
        (pr, rl, i.pointer.delta(), i.pointer.hover_pos(), i.modifiers, i.key_down(egui::Key::Space))
    });
    if let Some((b, p)) = pressed {
        if resp.hovered() && rect.contains(p) && !over_gizmo && matches!(app.drag, Drag::None) && button_navigates(app, b, space) {
            // (Capped: ground near the horizon would make panning fling.)
            let depth = app.hover.map(|h| app.camera.depth_of(h.point)).filter(|d| *d > 0.0).map(|d| d.min(app.camera.distance * 3.0));
            press = Some(Press { button: b, at: p, moved: false, depth });
            app.ui.cam_anim = None;
        }
    }
    let flying = press.as_ref().is_some_and(|p| p.button == PointerButton::Secondary) && app.settings.right_drag_fly;
    if let Some(pr) = press.as_mut().filter(|_| flying) {
        // Flying starts once the mouse moves or a fly key is pressed (a
        // plain right-click still opens the menu).
        let keys = ui.input(|i| FLY_KEYS.iter().any(|k| i.key_down(*k)));
        if !matches!(app.drag, Drag::Fly) && (keys || pos.is_some_and(|p| p.distance(pr.at) > 3.0)) {
            pr.moved = true;
            app.drag = Drag::Fly;
            app.camera.ortho = false;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CursorVisible(false));
        }
        if matches!(app.drag, Drag::Fly) {
            fly(app, ui);
        }
        if released.contains(&pr.button) {
            if !pr.moved {
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("vp_ctx"), true));
            }
            press = None;
            if matches!(app.drag, Drag::Fly) {
                app.drag = Drag::None;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::CursorGrab(egui::CursorGrab::None));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::CursorVisible(true));
            }
        }
    } else if let Some(pr) = &mut press {
        if pos.is_some_and(|p| p.distance(pr.at) > 3.0) {
            pr.moved = true;
        }
        if pr.moved {
            if mods.shift || (pr.button == PointerButton::Primary && space) {
                app.camera.pan_at(delta.x, delta.y, rect.height(), pr.depth);
                app.drag = Drag::Pan;
            } else {
                app.camera.orbit(delta.x, delta.y);
                app.drag = Drag::Orbit;
            }
        }
        if released.contains(&pr.button) {
            if !pr.moved && pr.button == PointerButton::Secondary {
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("vp_ctx"), true));
            }
            press = None;
            if matches!(app.drag, Drag::Orbit | Drag::Pan) {
                app.drag = Drag::None;
            }
        }
    }
    ui.ctx().data_mut(|d| match press {
        Some(p) => {
            d.insert_temp(press_id, p);
        }
        None => d.remove::<Press>(press_id),
    });
    // Zoom: wheel / pinch toward the surface under the pointer.
    if resp.hovered() && !matches!(app.drag, Drag::Fly) {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let mut f = 1.0;
        if scroll.abs() > 0.0 {
            f *= (-scroll * 0.0024).exp();
        }
        if (zoom - 1.0).abs() > 1e-4 {
            f /= zoom;
        }
        if (f - 1.0).abs() > 1e-5 {
            let anchor = app.hover.map(|h| h.point);
            app.ui.cam_anim = None;
            app.camera.zoom(f, anchor);
        }
    }
}

/// Keys that fly the camera while the right button is held.
pub const FLY_KEYS: [egui::Key; 6] = [egui::Key::W, egui::Key::A, egui::Key::S, egui::Key::D, egui::Key::Q, egui::Key::E];

/// One frame of flying: the mouse turns the view about the eye, W A S D
/// move along it, Q / E down and up; Shift is faster, Alt slower; the
/// wheel sets the speed.
fn fly(app: &mut App, ui: &Ui) {
    let (raw, delta, dt, scroll, mods, keys) = ui.input(|i| {
        let raw = i.raw.events.iter().filter_map(|e| if let egui::Event::MouseMoved(d) = e { Some(*d) } else { None }).fold(egui::Vec2::ZERO, |a, b| a + b);
        let any_raw = i.raw.events.iter().any(|e| matches!(e, egui::Event::MouseMoved(_)));
        let wheel: f32 = i.raw.events.iter().filter_map(|e| if let egui::Event::MouseWheel { delta, unit, .. } = e { Some(if *unit == egui::MouseWheelUnit::Line { delta.y } else { delta.y / 50.0 }) } else { None }).sum();
        (any_raw.then_some(raw), i.pointer.delta(), i.stable_dt.min(0.1), wheel, i.modifiers, FLY_KEYS.map(|k| i.key_down(k)))
    });
    // Raw mouse motion (the cursor is locked); else the pointer's.
    let d = raw.unwrap_or(delta);
    let cam = &mut app.camera;
    let eye = cam.eye();
    cam.yaw -= d.x * 0.0045;
    cam.pitch = (cam.pitch + d.y * 0.0045).clamp(-1.55, 1.55);
    cam.target = eye - cam.back() * cam.distance;
    if scroll != 0.0 {
        app.settings.fly_speed = (app.settings.fly_speed * 1.2f32.powf(scroll)).clamp(0.25, 200.0);
    }
    let [w, a, s, dk, q, e] = keys.map(|k| k as i32 as f32);
    let fwd = -cam.back();
    let v = fwd * (w - s) + cam.right() * (dk - a) + Vec3::Y * (e - q);
    if v.length_squared() > 0.0 {
        let boost = if mods.shift { 3.0 } else if mods.alt { 0.3 } else { 1.0 };
        let speed = app.settings.fly_speed * app.doc.vpm as f32 * boost;
        cam.target += v.normalize() * speed * dt;
    }
    app.ui.cam_anim = None;
    ui.ctx().request_repaint();
}

/// Tool interaction with the primary button, and right-button erasing.
fn tool_input(app: &mut App, ui: &Ui, resp: &egui::Response, ray: Option<&Ray>) {
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let (pressed, released, mods, space) = ui.input(|i| {
        let mut pr = Vec::new();
        let mut rl = Vec::new();
        for e in &i.events {
            if let egui::Event::PointerButton { button, pressed, .. } = e {
                if *pressed {
                    pr.push(*button);
                } else {
                    rl.push(*button);
                }
            }
        }
        (pr, rl, i.modifiers, i.key_down(egui::Key::Space))
    });
    // Keep the sketch cursor up to date.
    if app.tool.is_sketch() {
        let plane = app.sketch_plane(app.hover.as_ref());
        app.sketch.cursor = plane.zip(ray).and_then(|(pl, r)| app.on_plane(pl, r));
        app.sketch.snap_to = None;
        if matches!(app.tool, Tool::SketchRect | Tool::SketchCircle | Tool::SketchPolygon) {
            if let (Some(grid), Some(p)) = (app.sketch.cursor, pointer) {
                let (at, snap) = draw_cursor(app, p, grid, mods);
                app.sketch.cursor = Some(at);
                app.sketch.snap_to = snap;
                app.sketch.hover_elem = snap;
            }
        }
    }
    if matches!(app.drag, Drag::Orbit | Drag::Pan | Drag::Fly) {
        return;
    }
    // R rotation follows the pointer: left click confirms, right click cancels.
    if let Drag::Rotate(r) = &app.drag {
        if r.modal {
            if pressed.contains(&PointerButton::Primary) {
                app.finish_rotate(false);
            } else if pressed.contains(&PointerButton::Secondary) {
                app.finish_rotate(true);
            } else {
                app.update_rotate(None, pointer);
            }
            return;
        }
    }
    // Quick Sketch: clicks place the corners and apply, right click cancels.
    if matches!(app.drag, Drag::Quick(_)) {
        if pressed.contains(&PointerButton::Secondary) {
            app.quick_finish(true);
            return;
        }
        if let Some(r) = ray {
            app.quick_update(r, mods.shift);
        }
        if pressed.contains(&PointerButton::Primary) {
            app.quick_click();
        } else if released.contains(&PointerButton::Primary) {
            app.quick_release();
        }
        return;
    }
    // A G grab follows the pointer: left click confirms, right click cancels.
    if let Drag::Grab(g) = &app.drag {
        if g.modal {
            if pressed.contains(&PointerButton::Primary) {
                app.finish_grab(false);
            } else if pressed.contains(&PointerButton::Secondary) {
                app.finish_grab(true);
            } else if let Some(r) = ray {
                app.update_grab(r, false);
            }
            return;
        }
    }
    if matches!(app.drag, Drag::None) && resp.hovered() {
        if let Some(r) = ray {
            for b in &pressed {
                if button_navigates(app, *b, space) {
                    // A click on empty space drops the shape selection.
                    if app.tool == Tool::SketchSelect && *b == PointerButton::Primary && !mods.shift && !space {
                        app.sketch.selected.clear();
                        app.sketch.elems.clear();
                        app.sketch.con_sel = None;
                    }
                    continue;
                }
                let Some(pos) = pointer else { break };
                if app.ui.surface_pick {
                    // Picking the surface for the Pixel mode: left picks, right cancels.
                    match (b, app.hover.filter(|p| p.obj.is_some())) {
                        (PointerButton::Primary, Some(p)) => {
                            if app.enter_pixel(&p) {
                                app.ui.surface_pick = false;
                            }
                        }
                        (PointerButton::Secondary, _) => app.ui.surface_pick = false,
                        _ => {}
                    }
                    break;
                }
                match b {
                    PointerButton::Primary => press(app, r, pos, mods),
                    PointerButton::Secondary if app.tool == Tool::BuildUp => start_build_up(app, r, PointerButton::Secondary),
                    PointerButton::Secondary => start_stroke(app, r, pos, Tool::Erase, PointerButton::Secondary),
                    _ => {}
                }
                break;
            }
        }
    } else if let Some(r) = ray {
        if !matches!(app.drag, Drag::None) {
            drag_to(app, r, pointer, mods);
        }
    }
    let ends = match &app.drag {
        Drag::Stroke(s) => released.contains(&s.button),
        Drag::Grab(g) => !g.modal && released.contains(&PointerButton::Primary),
        Drag::Rotate(r) => !r.modal && released.contains(&PointerButton::Primary),
        Drag::BuildUp { button, .. } => released.contains(button),
        Drag::None | Drag::Quick(_) => false,
        _ => released.contains(&PointerButton::Primary),
    };
    if ends {
        release(app, mods);
    }
}

fn press(app: &mut App, ray: &Ray, pos: Pos2, mods: egui::Modifiers) {
    let pick = app.hover;
    // Alt picks a colour with the colour tools.
    if mods.alt && app.tool != Tool::Picker && picks_colour(app, mods) {
        pick_colour(app, pick.as_ref());
        return;
    }
    match app.tool {
        Tool::Select => {
            // The move gizmo, the size reference, else a selection box
            // (a click selects what's under the pointer).
            if let Some(part) = app.ui.gizmo_hover {
                let lock = match part {
                    crate::grab::Part::Axis(a) => crate::grab::Lock::Axis(a),
                    crate::grab::Part::Plane(a) => crate::grab::Lock::Plane(a),
                    crate::grab::Part::Center => crate::grab::Lock::Free,
                    crate::grab::Part::Ring(a) => {
                        app.start_rotate(a, *ray);
                        return;
                    }
                };
                app.start_grab(lock, false, *ray, false);
                return;
            }
            // The size reference: select it; dragging moves it.
            if app.ui.hover_ref.is_some() {
                app.ref_selected = true;
                app.start_grab(crate::grab::Lock::Free, false, *ray, false);
                return;
            }
            app.ref_selected = false;
            app.drag = Drag::BoxSelect { start: pos, mode: crate::voxel_select::SelMode::from_mods(mods) };
        }
        Tool::Paint if mods.shift => paint_line(app, ray, pos),
        // Ctrl+click erases with Build and Plane (the right button flies).
        Tool::Build | Tool::Plane if mods.command => start_stroke(app, ray, pos, Tool::Erase, PointerButton::Primary),
        Tool::Build | Tool::Erase | Tool::Paint | Tool::Plane => start_stroke(app, ray, pos, app.tool, PointerButton::Primary),
        Tool::BuildUp => start_build_up(app, ray, PointerButton::Primary),
        Tool::QuickSketch => app.quick_start(),
        Tool::Fill => {
            let Some(p) = pick else { return };
            let Some(id) = p.obj else { return };
            if app.doc.get(id).is_some_and(|o| o.locked) {
                app.notify("The object is locked");
                return;
            }
            app.checkpoint("Fill");
            let color = app.primary.voxel();
            let faces = app.paint_faces;
            // Shift flips Contiguous / Every match for this click.
            let every = app.fill_contiguous == mods.shift;
            let o = app.doc.get_mut(id).unwrap();
            let plane = p.hit.plane.map(|k| PlaneKey { axis: k.axis, pos: k.pos - o.offset });
            let (cell, dir) = (p.hit.cell - o.offset, dir_index(p.hit.normal));
            let n = match plane {
                _ if every => {
                    let target = tools::fill_target(&o.vol, cell, dir, plane);
                    tools::replace_colour(&mut o.vol, target, app.paint_faces, color, 16_000_000)
                }
                Some(k) => tools::flood_fill_planes(&mut o.vol, k, color, 4_000_000),
                None if faces => tools::flood_fill_faces(&mut o.vol, cell, dir, color, 4_000_000),
                None => tools::flood_fill(&mut o.vol, cell, dir, color, 4_000_000),
            };
            if n == 0 {
                app.history.undo.pop();
            } else if every {
                app.notify(format!("Replaced the colour in {n} {}", if faces { "faces and planes" } else { "cells" }));
            } else {
                app.notify(format!("Filled {n} {}", if faces { "faces" } else { "cells" }));
            }
        }
        Tool::Picker => pick_colour(app, pick.as_ref()),
        Tool::SketchSelect => {
            if let Some(ci) = app.sketch.con_hover {
                app.sketch.con_sel = Some(ci);
                app.sketch.elems.clear();
                return;
            }
            let elem = app.sketch.hover_elem;
            app.sketch.press_elem = elem;
            // The constraint tool: every click picks.
            if app.sketch.con_tool.is_some() {
                match elem {
                    Some(e) => app.constraint_tool_pick(e),
                    None => app.constraint_tool_empty_click(),
                }
                return;
            }
            app.sketch.con_sel = None;
            let hover = app.sketch.hover;
            if mods.shift || mods.command {
                // Shift / Ctrl-click adds a point, edge or circle to the
                // picks (or takes it out); inside a shape it toggles it.
                if let Some(e) = elem {
                    if let Some(i) = app.sketch.elems.iter().position(|x| *x == e) {
                        app.sketch.elems.remove(i);
                    } else {
                        app.sketch.elems.push(e);
                    }
                } else if let Some((idx, _)) = hover {
                    if let Some(i) = app.sketch.selected.iter().position(|s| *s == idx) {
                        app.sketch.selected.remove(i);
                    } else {
                        app.sketch.selected.push(idx);
                    }
                }
                return;
            }
            let (Some((idx, handle)), Some(plane)) = (hover, app.sketch_plane(None)) else {
                // The origin or an axis: picked straight away (they don't move).
                app.sketch.elems = elem.into_iter().collect();
                app.sketch.selected.clear();
                return;
            };
            if elem.is_some() || !app.sketch.selected.contains(&idx) {
                app.sketch.selected = vec![idx];
            }
            let Some(start) = app.on_plane(plane, ray) else { return };
            let Some(sk) = app.sketch.active.and_then(|id| app.doc.sketch(id)) else { return };
            let ids: Vec<usize> = if elem.is_some() { vec![idx] } else { app.sketch.selected.clone() };
            let orig: Vec<(usize, Shape)> = ids.into_iter().filter_map(|i| sk.shapes.get(i).map(|s| (i, s.clone()))).collect();
            app.checkpoint("Edit Shape");
            app.drag = Drag::ShapeEdit { handle: handle.map(|h| (idx, h)), start, orig, changed: false };
        }
        Tool::SketchRect | Tool::SketchCircle | Tool::SketchPolygon => {
            let Some(plane) = app.sketch.active.and_then(|id| app.doc.sketch(id)).map(|s| s.plane) else {
                // No plane yet: this click places the sketch's origin.
                if let Some(p) = pick {
                    app.sketch.anchor = Some(snap_point(p.point, app.sketch.snap));
                    app.notify("Press X, Y or Z to choose the sketch plane");
                }
                return;
            };
            let Some(at) = app.sketch.cursor.or_else(|| app.on_plane(plane, ray)) else { return };
            let snap = app.sketch.snap_to;
            if app.tool == Tool::SketchPolygon {
                let first = app.sketch.poly.as_ref().filter(|p| p.pts.len() >= 3).map(|p| p.pts[0]);
                let closes = first.is_some_and(|f| app.project(plane.to_world(f)).zip(app.project(plane.to_world(at))).is_some_and(|(a, b)| a.distance(b) < 9.0));
                if closes {
                    finish_polygon(app);
                } else {
                    let poly = app.sketch.poly.get_or_insert_with(PolyDraft::default);
                    if poly.pts.last() != Some(&at) {
                        poly.pts.push(at);
                        poly.snaps.push(snap);
                    }
                }
            } else if app.sketch.draft.is_some() {
                // Second click: place it.
                app.place_draft();
            } else {
                // First click: start it (a drag places it on release).
                // Typing starts in the side named first in X, Y, Z order.
                let (u, v) = plane.axes();
                let order = |a: usize| crate::axes::ORDER.iter().position(|x| *x == a);
                let field = if app.tool == Tool::SketchRect && order(v) < order(u) { 1 } else { 0 };
                app.sketch.draft = Some(crate::app::ShapeDraft { start: at, fields: Default::default(), field, press_at: pos, snap });
                app.drag = Drag::Shape;
            }
        }
        Tool::Extrude => {
            if let Some(back) = extrude_handle_at(app) {
                let grab = axis_param(app, ray).unwrap_or(0.0);
                let start_depth = if back && app.extrude.sides == crate::sketch::Sides::Two { app.extrude.depth2 } else { app.extrude.depth };
                app.drag = Drag::Extrude { start_depth, grab, back };
            }
        }
        Tool::Orbit => {}
    }
}

/// Index into `DIRS` of a face normal.
pub fn dir_index(n: IVec3) -> usize {
    mesher::DIRS.iter().position(|d| *d == n).unwrap_or(2)
}

/// Shift+click with Paint: a straight line from where the last Paint stroke
/// ended to the pointer, following the surface under the line on screen.
/// Without an earlier stroke on this object it's an ordinary click.
fn paint_line(app: &mut App, ray: &Ray, pos: Pos2) {
    let from = paint_line_start(app);
    start_stroke(app, ray, pos, Tool::Paint, PointerButton::Primary);
    let Some(from) = from else { return };
    if let Drag::Stroke(s) = &mut app.drag {
        // Undo the plain dab start_stroke made, then sample from the start.
        s.last = None;
        s.last_pos = Some(from);
    }
    stroke_to(app, ray, pos);
}

/// Screen point a Shift+click Paint line starts from, if there is one.
pub fn paint_line_start(app: &App) -> Option<Pos2> {
    let (obj, p) = app.last_paint?;
    let target = app.hover.and_then(|h| h.obj)?;
    (target == obj && app.doc.get(obj).is_some()).then(|| app.project(p)).flatten()
}

/// Begin a Build / Erase / Paint / Plane stroke at the pointer.
fn start_stroke(app: &mut App, ray: &Ray, pos: Pos2, tool: Tool, button: PointerButton) {
    let Some(p) = app.hover else { return };
    let obj = match tool {
        Tool::Build | Tool::Plane => {
            if app.active().is_some_and(|o| o.locked) {
                app.notify("The object is locked");
                return;
            }
            app.checkpoint(tool.name());
            app.target_object()
        }
        _ => {
            let Some(id) = p.obj else { return };
            if app.doc.get(id).is_some_and(|o| o.locked) {
                app.notify("The object is locked");
                return;
            }
            app.checkpoint(tool.name());
            id
        }
    };
    // Planes stay on the grid line they start on; voxel strokes follow the
    // surface as it was when the stroke began.
    let lock = (tool == Tool::Plane).then(|| {
        let k = plane_target(app, &p);
        let a = k.axis as usize;
        crate::app::Lock { axis: a, coord: k.pos[a], face: k.pos[a] as f32, planes: true }
    });
    let base = (tool != Tool::Plane).then(|| app.history.undo.last().map(|s| s.doc.clone()).unwrap_or_else(|| app.doc.clone()));
    app.drag = Drag::Stroke(crate::app::Stroke { tool, button, obj, lock, base, last: None, last_pos: None, last_point: None, changed: 0 });
    stroke_to(app, ray, pos);
}

/// Faces (world cell, direction, is a plane) a Paint dab at `p` would
/// recolour; mirrors the rules of `stamp_at`.
fn paint_faces_preview(vol: &Volume, off: IVec3, p: &Pick, brush: &tools::Brush, faces_mode: bool) -> Vec<(IVec3, usize, bool)> {
    let mut out = Vec::new();
    if let Some(k) = p.hit.plane {
        let axis = k.axis as usize;
        let (u, v) = mesher::tangents(axis);
        let keys: Vec<PlaneKey> = tools::footprint_2d(brush)
            .into_iter()
            .map(|f| {
                let mut pos = k.pos;
                pos[u] += f.x;
                pos[v] += f.y;
                PlaneKey { axis: k.axis, pos }
            })
            .collect();
        for q in tools::mirrored_planes(brush, &keys) {
            if vol.plane(PlaneKey { axis: q.axis, pos: q.pos - off }) >> 24 != 0 {
                out.push((q.pos, axis * 2, true));
            }
        }
        return out;
    }
    let dir = dir_index(p.hit.normal);
    let cells = tools::footprint(brush, p.hit.cell, dir / 2);
    if faces_mode {
        for m in 0..8usize {
            let flips = [m & 1 != 0, m & 2 != 0, m & 4 != 0];
            if (0..3).any(|a| flips[a] && !brush.mirror[a]) {
                continue;
            }
            let mut d = mesher::DIRS[dir];
            let mut mc = cells.clone();
            for a in 0..3 {
                if flips[a] {
                    d[a] = -d[a];
                    mc.iter_mut().for_each(|q| q[a] = -1 - q[a]);
                }
            }
            for q in mc {
                let l = q - off;
                if vol.solid(l) && !vol.solid(l + d) {
                    out.push((q, dir_index(d), false));
                }
            }
        }
    } else {
        for q in tools::mirrored(brush, &cells) {
            let l = q - off;
            if !vol.solid(l) {
                continue;
            }
            for (d, n) in mesher::DIRS.iter().enumerate() {
                if !vol.solid(l + *n) {
                    out.push((q, d, false));
                }
            }
        }
    }
    out
}

/// The face patch Build Up would grow from the hovered face: (object,
/// local cells, direction).
fn build_up_region(app: &App) -> Option<(u64, Vec<IVec3>, usize, Vec3)> {
    let p = app.hover?;
    let id = p.obj?;
    let o = app.doc.get(id)?;
    if p.hit.plane.is_some() || o.locked {
        return None;
    }
    let dir = dir_index(p.hit.normal);
    let region = tools::fill_region_faces(&o.vol, p.hit.cell - o.offset, dir, 1_000_000);
    (!region.is_empty()).then_some((id, region, dir, p.point))
}

fn start_build_up(app: &mut App, _ray: &Ray, button: PointerButton) {
    let Some((obj, region, dir, grab)) = build_up_region(app) else {
        if app.hover.is_some_and(|p| p.obj.is_some_and(|id| app.doc.get(id).is_some_and(|o| o.locked))) {
            app.notify("The object is locked");
        }
        return;
    };
    let start = if button == PointerButton::Secondary { -1 } else { 1 };
    app.checkpoint(if start > 0 { "Build Up" } else { "Dig In" });
    let base = Box::new(app.doc.clone());
    if let Some(o) = app.doc.get_mut(obj) {
        tools::build_up(&mut o.vol, &region, dir, start);
    }
    app.drag = Drag::BuildUp { base, obj, region, dir, grab, start, layers: start, button };
}

/// Whether a click picks a colour: the eyedropper, or Alt with a colour tool.
fn picks_colour(app: &App, mods: egui::Modifiers) -> bool {
    app.tool == Tool::Picker || mods.alt && matches!(app.tool, Tool::Build | Tool::Paint | Tool::Fill | Tool::Plane)
}

/// The colour of the voxel face or plane under the pointer.
fn sample_colour(app: &App, pick: Option<&Pick>) -> Option<u32> {
    let p = pick?;
    let o = p.obj.and_then(|id| app.doc.get(id))?;
    let c = match p.hit.plane {
        Some(k) => o.vol.plane(PlaneKey { axis: k.axis, pos: k.pos - o.offset }),
        None => o.vol.face_color(p.hit.cell - o.offset, dir_index(p.hit.normal)),
    };
    (c >> 24 != 0).then_some(c)
}

fn pick_colour(app: &mut App, pick: Option<&Pick>) {
    if let Some(c) = sample_colour(app, pick) {
        app.primary = crate::document::Rgba::from_voxel(c);
        app.cancel_picker();
    }
}

/// The plane cell a Plane-tool stroke starts on.
fn plane_target(app: &App, p: &Pick) -> PlaneKey {
    let hit_axis = axis_of(p.hit.normal);
    let axis = app.plane_axis.map(|a| a as usize).unwrap_or(hit_axis);
    if let Some(k) = p.hit.plane.filter(|k| k.axis as usize == axis) {
        return k;
    }
    if axis == hit_axis && p.hit.plane.is_none() {
        let mut pos = p.hit.place_cell();
        if p.ground() {
            pos[axis] = 0;
        } else {
            let n = p.hit.normal[axis];
            let face = p.hit.cell[axis] + if n > 0 { 1 } else { 0 };
            pos[axis] = face + n * app.plane_lift;
        }
        return PlaneKey { axis: axis as u8, pos };
    }
    // A plane across the clicked surface: through the nearest grid line,
    // covering the cell on the open side of the surface.
    let q = p.point + p.hit.normal.as_vec3() * 0.01;
    let mut pos = q.floor().as_ivec3();
    pos[axis] = p.point[axis].round() as i32;
    PlaneKey { axis: axis as u8, pos }
}

/// Drag plane for moving objects: horizontal through the grab point, or
/// vertical facing the camera (axis index 3).
use crate::grab::axis_param_at;

fn drag_to(app: &mut App, ray: &Ray, pointer: Option<Pos2>, _mods: egui::Modifiers) {
    match &mut app.drag {
        Drag::Stroke(_) => {
            if let Some(p) = pointer {
                stroke_to(app, ray, p);
            }
        }
        Drag::Grab(_) => app.update_grab(ray, false),
        Drag::Rotate(_) => app.update_rotate(Some(ray), pointer),
        Drag::ShapeEdit { handle, start, orig, changed } => {
            let (handle, start, orig, was) = (*handle, *start, orig.clone(), *changed);
            let Some(plane) = app.sketch_plane(None) else { return };
            let Some(p) = app.on_plane(plane, ray) else { return };
            if p == start && !was {
                // Not moved yet (a click picks the point or edge instead).
                return;
            }
            let Some(id) = app.sketch.active else { return };
            // Dragging a polygon edge's middle inserts a vertex there; then
            // keep dragging that vertex.
            if let Some((i, crate::sketch::Handle::Mid(m))) = handle {
                let Some(sk) = app.doc.sketch_mut(id) else { return };
                let Some(Shape::Polygon { pts }) = sk.shapes.get_mut(i) else { return };
                let at = (m + 1).min(pts.len());
                pts.insert(at, p);
                crate::constraints::insert_vertex(&mut sk.constraints, i, at);
                let inserted = sk.shapes[i].clone();
                app.drag = Drag::ShapeEdit { handle: Some((i, crate::sketch::Handle::Vertex(at))), start, orig: vec![(i, inserted)], changed: true };
                return;
            }
            let before = app.active_sketch().map(|s| s.shapes.clone());
            let ok = match handle {
                Some((i, h)) => {
                    let edits: Vec<(usize, Shape, Vec<usize>)> = orig.iter().filter(|(j, _)| *j == i).map(|(j, o)| (*j, Shape::drag_handle(o, h, p), crate::constraints::handle_params(o, h))).collect();
                    app.edit_shapes(&edits)
                }
                None => {
                    let ids: Vec<usize> = orig.iter().map(|(i, _)| *i).collect();
                    app.translate_shapes(&ids, &orig, p - start)
                }
            };
            if !ok && !was && app.toast.as_ref().is_none_or(|t| !t.0.starts_with("Held")) {
                app.notify("Held in place by its constraints (delete a lock or dimension to move it)");
            }
            let moved = app.active_sketch().map(|s| s.shapes.clone()) != before;
            if moved && !was {
                if let Drag::ShapeEdit { changed, .. } = &mut app.drag {
                    *changed = true;
                }
            }
        }
        Drag::BuildUp { grab, dir, start, layers, .. } => {
            let (grab, dir, start, old) = (*grab, *dir, *start, *layers);
            let n = mesher::DIRS[dir].as_vec3();
            let Some(s) = axis_param_at(grab, n, ray) else { return };
            // Dragging back past the start digs in instead (never zero).
            let mut l = (start + s.round() as i32).clamp(-256, 256);
            if l == 0 {
                l = if s > 0.0 { 1 } else { -1 };
            }
            if l != old {
                let Drag::BuildUp { base, obj, region, button, .. } = std::mem::replace(&mut app.drag, Drag::None) else { return };
                if let (Some(o), Some(b)) = (app.doc.get_mut(obj), base.get(obj)) {
                    o.vol = b.vol.clone();
                    tools::build_up(&mut o.vol, &region, dir, l);
                }
                app.drag = Drag::BuildUp { base, obj, region, dir, grab, start, layers: l, button };
            }
        }
        Drag::Extrude { start_depth, grab, back } => {
            let (sd, g, back) = (*start_depth, *grab, *back);
            if let Some(t) = axis_param(app, ray) {
                use crate::sketch::Sides;
                // The back arrow grows against the normal.
                let step = (t - g).round() as i32;
                let d = sd + if back { -step } else { step };
                let ex = &mut app.extrude;
                match ex.sides {
                    _ if ex.mode == crate::sketch::ExtrudeMode::Plane => ex.depth = 0,
                    Sides::Two if back => ex.depth2 = d.max(0),
                    Sides::Two => ex.depth = d.max(0),
                    Sides::Symmetric => ex.depth = d.max(1),
                    Sides::One => ex.depth = d,
                }
            }
        }
        _ => {}
    }
}

fn release(app: &mut App, _mods: egui::Modifiers) {
    let drag = std::mem::replace(&mut app.drag, Drag::None);
    match drag {
        Drag::Stroke(s) => {
            if s.tool == Tool::Paint {
                if let Some(p) = s.last_point {
                    app.last_paint = Some((s.obj, p));
                }
            }
            if s.changed == 0 {
                app.history.undo.pop();
                // A Build on nothing may have created an empty object.
                app.doc.objects.retain(|o| o.id != s.obj || !o.vol.is_empty() || app.history.undo.iter().any(|h| h.doc.get(o.id).is_some()));
                if app.history.undo.is_empty() && app.history.redo.is_empty() {
                    app.dirty = false;
                }
            }
        }
        Drag::BoxSelect { start, mode } => {
            // Released outside the viewport: the box ends at its edge.
            let end = app.ui.pointer_raw.map(|p| app.viewport_rect.clamp(p)).unwrap_or(start);
            match (start.distance(end) < 4.0, app.select_voxels) {
                (true, true) => app.click_select(mode),
                (false, true) => app.box_select(Rect::from_two_pos(start, end), mode),
                (true, false) => app.click_select_object(mode),
                (false, false) => app.box_select_objects(Rect::from_two_pos(start, end), mode),
            }
        }
        Drag::Grab(g) => {
            app.drag = Drag::Grab(g);
            app.finish_grab(false);
        }
        Drag::Rotate(r) => {
            app.drag = Drag::Rotate(r);
            app.finish_rotate(false);
        }
        Drag::ShapeEdit { changed: false, handle, .. } => {
            app.history.undo.pop();
            // A click picks the point, edge or circle (inside a shape: none).
            let _ = handle;
            app.sketch.elems = app.sketch.press_elem.into_iter().collect();
        }
        Drag::Shape => {
            // Dragged out in one go: place on release. A click (no real
            // movement) leaves the draft open for typing or a second click.
            let dragged = app.sketch.draft.as_ref().zip(app.ui.pointer).is_some_and(|(d, p)| d.press_at.distance(p) > 6.0);
            if dragged {
                app.place_draft();
            }
        }
        _ => {}
    }
}

pub fn finish_polygon(app: &mut App) {
    let Some(poly) = app.sketch.poly.take() else { return };
    // Drop repeated points (keeping what each snapped to).
    let mut pts: Vec<DVec2> = Vec::new();
    let mut snaps = Vec::new();
    for (i, p) in poly.pts.iter().enumerate() {
        if pts.last() != Some(p) {
            pts.push(*p);
            snaps.push(poly.snaps.get(i).copied().flatten());
        }
    }
    if pts.len() < 3 {
        return;
    }
    if let Some(id) = app.sketch.active {
        app.checkpoint("Sketch Polygon");
        let construction = app.sketch.construction;
        let Some(s) = app.doc.sketch_mut(id) else { return };
        let i = s.push_shape(Shape::Polygon { pts }, construction);
        s.visible = true;
        let inferred = snaps.iter().enumerate().filter_map(|(k, e)| e.map(|e| (crate::constraints::Pt::Vertex(k), e))).collect::<Vec<_>>();
        app.add_inferred(i, &inferred);
    }
}

/// Where the stroke is now: (world cell or plane cell, surface direction,
/// on a plane). The first stamp goes exactly where the pointer's pick
/// is; later ones stay on the stroke's layer.
fn stroke_target(app: &App, ray: &Ray) -> Option<(IVec3, usize, bool)> {
    let Drag::Stroke(s) = &app.drag else { return None };
    if let (Some(l), Some(_)) = (s.lock, s.last) {
        let mut n = Vec3::ZERO;
        n[l.axis] = 1.0;
        let t = ray.hit_plane(n, l.face).or_else(|| ray.hit_plane(-n, -l.face))?;
        let mut cell = ray.at(t).floor().as_ivec3();
        cell[l.axis] = l.coord;
        // Faces keep the direction of the first hit.
        let dir = app.hover.map(|p| dir_index(p.hit.normal)).filter(|d| d / 2 == l.axis).unwrap_or(l.axis * 2);
        return Some((cell, dir, l.planes));
    }
    let p = match &s.base {
        Some(doc) => pick_in(doc, ray)?,
        None => app.hover?,
    };
    let dir = dir_index(p.hit.normal);
    match s.tool {
        Tool::Build => Some((p.hit.place_cell(), dir, false)),
        Tool::Plane => {
            let k = plane_target(app, &p);
            Some((k.pos, k.axis as usize * 2, true))
        }
        _ => {
            if p.obj != Some(s.obj) {
                return None;
            }
            match p.hit.plane {
                Some(k) => Some((k.pos, k.axis as usize * 2, true)),
                None => Some((p.hit.cell, dir, false)),
            }
        }
    }
}

/// Continue the stroke to pointer position `pos`: voxel strokes sample
/// the pointer path every few points so fast drags leave no gaps; plane
/// strokes interpolate along their grid line.
fn stroke_to(app: &mut App, ray: &Ray, pos: Pos2) {
    let Drag::Stroke(s) = &app.drag else { return };
    let samples: Vec<Pos2> = match (s.lock, s.last_pos) {
        (None, Some(a)) => {
            let n = (a.distance(pos) / 3.0).ceil().max(1.0) as usize;
            (1..=n).map(|i| a + (pos - a) * (i as f32 / n as f32)).collect()
        }
        _ => vec![pos],
    };
    for sp in samples {
        let r = if sp == pos { *ray } else { app.ray_at(sp) };
        stamp_at(app, &r);
    }
    if let Drag::Stroke(s) = &mut app.drag {
        s.last_pos = Some(pos);
    }
}

/// Stamp the brush where `ray` points.
fn stamp_at(app: &mut App, ray: &Ray) {
    let Drag::Stroke(s) = &app.drag else { return };
    let (tool, obj, last, locked) = (s.tool, s.obj, s.last, s.lock.is_some());
    let Some((cell, dir, on_plane)) = stroke_target(app, ray) else { return };
    if last == Some(cell) {
        return;
    }
    let path: Vec<IVec3> = match last {
        Some(a) if locked => {
            let d = cell - a;
            let n = d.abs().max_element().max(1);
            (1..=n).map(|i| a + (d.as_vec3() * (i as f32 / n as f32)).round().as_ivec3()).collect()
        }
        _ => vec![cell],
    };
    let brush = app.brush;
    let color = app.primary.voxel();
    let faces = app.paint_faces && tool == Tool::Paint;
    let op = match tool {
        Tool::Build | Tool::Plane => Op::Add,
        Tool::Erase => Op::Erase,
        _ => Op::Paint,
    };
    let Some(o) = app.doc.get_mut(obj) else { return };
    let off = o.offset;
    let axis = dir / 2;
    let changed = if on_plane {
        let (u, v) = mesher::tangents(axis);
        let mut keys = Vec::new();
        for c in &path {
            for f in tools::footprint_2d(&brush) {
                let mut pos = *c;
                pos[u] += f.x;
                pos[v] += f.y;
                keys.push(PlaneKey { axis: axis as u8, pos });
            }
        }
        let keys: Vec<PlaneKey> = tools::mirrored_planes(&brush, &keys).into_iter().map(|k| PlaneKey { axis: k.axis, pos: k.pos - off }).collect();
        tools::stamp_planes(&mut o.vol, &keys, op, color)
    } else {
        let mut cells = Vec::new();
        for c in &path {
            cells.extend(tools::footprint(&brush, *c, axis));
        }
        if faces {
            // Each mirror copy paints the mirrored face direction.
            let mut n = 0;
            for m in 0..8usize {
                let flips = [m & 1 != 0, m & 2 != 0, m & 4 != 0];
                if (0..3).any(|a| flips[a] && !brush.mirror[a]) {
                    continue;
                }
                let mut d = mesher::DIRS[dir];
                let mut mc = cells.clone();
                for a in 0..3 {
                    if flips[a] {
                        d[a] = -d[a];
                        mc.iter_mut().for_each(|q| q[a] = -1 - q[a]);
                    }
                }
                mc.iter_mut().for_each(|q| *q -= off);
                n += tools::stamp_faces(&mut o.vol, &mc, dir_index(d), color);
            }
            n
        } else {
            let cells: Vec<IVec3> = tools::mirrored(&brush, &cells).into_iter().map(|p| p - off).collect();
            tools::stamp(&mut o.vol, &cells, op, color)
        }
    };
    let mut point = cell.as_vec3() + 0.5;
    if on_plane {
        point[axis] = cell[axis] as f32;
    } else {
        point += mesher::DIRS[dir].as_vec3() * 0.5;
    }
    if let Drag::Stroke(s) = &mut app.drag {
        s.last = Some(cell);
        s.last_point = Some(point);
        s.changed += changed;
    }
}

/// Sketch mode banner at the top of the viewport: which sketch and plane,
/// the mode keys, Look At and Finish.
fn sketch_banner(app: &mut App, ui: &mut Ui, rect: Rect) {
    if !(app.tool.is_sketch() || (app.tool == Tool::Extrude && app.sketch.active.is_some())) {
        return;
    }
    let sk = app.sketch.active.and_then(|id| app.doc.sketch(id)).map(|s| (s.name.clone(), s.plane.axis));
    let title = match &sk {
        Some((name, a)) => format!("{}  {name} · {}", egui_phosphor::regular::PENCIL_RULER, crate::axes::plane_name(*a as usize)),
        None => format!("{}  New sketch", egui_phosphor::regular::PENCIL_RULER),
    };
    let keys = if app.tool == Tool::Extrude { "Drag the arrow · Enter apply · Esc back to the sketch" } else if sk.is_none() { "Click a point · X / Y / Z plane" } else { "V edit · R C P draw · D dimension · O coincident · T tangent · A align · L lock · E extrude · Esc exit" };
    let pos = rect.center_top() + vec2(0.0, 10.0);
    egui::Area::new(egui::Id::new("sketch_banner")).order(egui::Order::Foreground).pivot(Align2::CENTER_TOP).fixed_pos(pos).show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(0x2B, 0x22, 0x14, 235))
            .stroke(Stroke::new(1.0, Color32::from_rgb(0x8A, 0x5A, 0x14)))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("SKETCH").size(10.5).strong().color(Color32::from_rgb(0xFF, 0xB0, 0x20)));
                    ui.label(egui::RichText::new(title).size(theme::FONT_MD).color(theme::TEXT));
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(keys).size(theme::FONT_SM).color(theme::TEXT_DIM));
                    ui.add_space(6.0);
                    if sk.is_some() && crate::ui::widgets::tip(ui.button(egui_phosphor::regular::EYE), "Look at the sketch", Some("F")).clicked() {
                        look_at_sketch(app);
                    }
                    if crate::ui::widgets::tip(ui.button(format!("{}  Finish", egui_phosphor::regular::CHECK)), "Leave sketch mode", Some("Esc")).clicked() {
                        app.exit_sketch_mode();
                    }
                });
            });
    });
    // The constraint tool's prompt: what to pick next.
    if let Some(kind) = app.sketch.con_tool.filter(|_| app.tool == Tool::SketchSelect) {
        let n = app.sketch.elems.len();
        let ready = app.active_sketch().is_some_and(|sk| n > 0 && crate::constraints::Picked { shapes: &sk.shapes, elems: &app.sketch.elems, selected: &[] }.state(kind) == crate::constraints::PickState::ReadyMore);
        let text = if ready { format!("{n} picked · Enter or click empty space applies · or pick one more") } else if n > 0 { format!("{n} picked · pick {}", kind.prompt()) } else { format!("Pick {}", kind.prompt()) };
        egui::Area::new(egui::Id::new("con_tool_banner")).order(egui::Order::Foreground).pivot(Align2::CENTER_TOP).fixed_pos(pos + vec2(0.0, 40.0)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(0x14, 0x22, 0x30, 240)).stroke(Stroke::new(1.0, CONSTRAINT)).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    paint_glyph(ui.painter(), r, kind, CONSTRAINT, None);
                    ui.label(egui::RichText::new(kind.name()).size(theme::FONT_MD).strong().color(theme::TEXT));
                    ui.label(egui::RichText::new(text).size(theme::FONT_SM).color(theme::TEXT_DIM));
                    if crate::ui::widgets::tip(ui.button("Done"), "Stop adding this constraint", Some("Esc")).clicked() {
                        app.end_constraint_tool();
                    }
                });
            });
        });
    }
}

// ---------------------------------------------------------------------------
// Sketch shape editing
// ---------------------------------------------------------------------------

/// What's under the pointer in the active sketch.
#[derive(Clone, Copy, Debug)]
pub struct SketchHit {
    /// The point, edge, circle rim or axis (constraint target).
    pub elem: Option<crate::constraints::Elem>,
    /// Its shape (None for the origin and axes).
    pub shape: Option<usize>,
    /// The handle a drag moves.
    pub handle: Option<crate::sketch::Handle>,
    /// The pointer moved onto the element (sketch coordinates).
    pub at: DVec2,
}

/// Points per sketch unit at a sketch point, and where screen point `p`
/// meets the active sketch's plane.
fn sketch_at(app: &App, p: Pos2) -> Option<(DVec2, f64)> {
    let plane = app.sketch_plane(None)?;
    let ray = app.ray_at(p);
    let t = ray.hit_plane(plane.normal(), plane.offset as f32).or_else(|| ray.hit_plane(-plane.normal(), -(plane.offset as f32)))?;
    let px = app.project(ray.at(t)).zip(app.project(ray.at(t) + plane_tangent(plane))).map(|(a, b)| a.distance(b)).unwrap_or(10.0).max(0.01);
    Some((plane.to_sketch(ray.at(t)), px as f64))
}

/// The point, edge or circle of any shape (or the origin / an axis) under
/// screen point `p`; else the shape whose inside is there. Points win over
/// edges, edges over insides. `handles`: the selected shapes' extra
/// handles (edge middles, the radius) count too.
pub fn sketch_hit(app: &App, p: Pos2, handles: bool) -> Option<SketchHit> {
    use crate::constraints::{self as cs, EdgeRef, Elem, PointRef, Pt, ORIGIN};
    use crate::sketch::Handle;
    let sk = app.active_sketch()?;
    let (at, px) = sketch_at(app, p)?;
    let near = |q: DVec2| (q - at).length() * px;
    // Points (and the origin).
    let mut best: Option<(f64, SketchHit)> = None;
    let consider = |d: f64, h: SketchHit, best: &mut Option<(f64, SketchHit)>| {
        if best.as_ref().is_none_or(|b| d < b.0) {
            *best = Some((d, h));
        }
    };
    for (i, s) in sk.shapes.iter().enumerate() {
        for pt in cs::shape_points(s) {
            let Some(q) = cs::point(s, pt) else { continue };
            let d = near(q);
            if d < 9.0 {
                let handle = match pt {
                    Pt::Corner(k) => Handle::Corner(k),
                    Pt::Center => Handle::Center,
                    Pt::Vertex(k) => Handle::Vertex(k),
                };
                consider(d, SketchHit { elem: Some(Elem::Point(PointRef { shape: i, pt })), shape: Some(i), handle: Some(handle), at: q }, &mut best);
            }
        }
    }
    if near(DVec2::ZERO) < 9.0 {
        consider(near(DVec2::ZERO) - 0.5, SketchHit { elem: Some(Elem::Point(PointRef { shape: ORIGIN, pt: Pt::Center })), shape: None, handle: None, at: DVec2::ZERO }, &mut best);
    }
    if let Some((_, h)) = best {
        return Some(h);
    }
    // The selected shapes' other handles.
    if handles {
        for &i in &app.sketch.selected {
            let Some(s) = sk.shapes.get(i) else { continue };
            for (h, q) in s.handles() {
                let d = near(q);
                if d >= 8.0 {
                    continue;
                }
                let elem = match h {
                    Handle::Radius => Some(Elem::Curve(i)),
                    _ => cs::handle_elem(i, s, h),
                };
                if matches!(h, Handle::Mid(_) | Handle::Edge(_) | Handle::Radius) {
                    consider(d, SketchHit { elem, shape: Some(i), handle: Some(h), at: q }, &mut best);
                }
            }
        }
        if let Some((_, h)) = best {
            return Some(h);
        }
    }
    // Edges and circle rims.
    let seg = |a: DVec2, b: DVec2| {
        let ab = b - a;
        let t = ((at - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        a + ab * t
    };
    for (i, s) in sk.shapes.iter().enumerate() {
        if let Shape::Circle { c, r } = s {
            let d = ((at - *c).length() - r).abs() * px;
            if d < 6.0 {
                let q = *c + (at - *c).normalize_or(DVec2::X) * *r;
                consider(d, SketchHit { elem: Some(Elem::Curve(i)), shape: Some(i), handle: Some(Handle::Radius), at: q }, &mut best);
            }
            continue;
        }
        for e in 0..cs::edge_count(s) {
            let Some((a, b)) = cs::edge_points(s, e) else { continue };
            let q = seg(a, b);
            let d = near(q);
            if d < 6.0 {
                let handle = matches!(s, Shape::Rect { .. }).then_some(Handle::Edge(e as u8));
                consider(d, SketchHit { elem: Some(Elem::Edge(EdgeRef { shape: i, edge: e })), shape: Some(i), handle, at: q }, &mut best);
            }
        }
    }
    if let Some((_, h)) = best {
        return Some(h);
    }
    // Inside a shape (construction shapes only count by their outline).
    if let Some(i) = sk.shapes.iter().enumerate().rev().find(|(i, s)| !sk.is_construction(*i) && s.contains(at)).map(|(i, _)| i) {
        return Some(SketchHit { elem: None, shape: Some(i), handle: None, at });
    }
    // The axes.
    for (k, d) in [(0usize, at.y.abs() * px), (1, at.x.abs() * px)] {
        if d < 6.0 {
            let q = if k == 0 { DVec2::new(at.x, 0.0) } else { DVec2::new(0.0, at.y) };
            consider(d, SketchHit { elem: Some(Elem::Edge(EdgeRef { shape: ORIGIN, edge: k })), shape: None, handle: None, at: q }, &mut best);
        }
    }
    best.map(|(_, h)| h)
}

/// Where the drawing cursor goes: onto a nearby point, edge, circle or
/// axis (what it snapped to), else the grid. Ctrl turns snapping off.
fn draw_cursor(app: &App, p: Pos2, grid: DVec2, mods: egui::Modifiers) -> (DVec2, Option<crate::constraints::Elem>) {
    if mods.command {
        return (grid, None);
    }
    match sketch_hit(app, p, false) {
        Some(SketchHit { elem: Some(e @ crate::constraints::Elem::Edge(r)), at, .. }) => {
            // Along a line, keep to the grid: the grid point moved onto it.
            let Some((a, b)) = app.active_sketch().and_then(|s| crate::constraints::edge_at(&s.shapes, r)) else { return (at, Some(e)) };
            let d = (b - a).normalize_or_zero();
            let q = a + d * (grid - a).dot(d);
            let close = sketch_at(app, p).is_some_and(|(_, px)| (q - at).length() * px < 6.0);
            (if close { q } else { at }, Some(e))
        }
        Some(SketchHit { elem: Some(e), at, .. }) => (at, Some(e)),
        _ => (grid, None),
    }
}

/// The topmost shape whose outline or inside is under screen point `p`.
/// Construction sketch shapes.
const CONSTRUCTION: Color32 = Color32::from_rgb(0x7C, 0xB4, 0xFF);

/// A closed outline as dashes: `on` long, `off` apart (sketch units).
fn dashed(pts: &[DVec2], on: f64, off: f64) -> Vec<(DVec2, DVec2)> {
    let mut out = Vec::new();
    // Where in the dash pattern the walk is.
    let mut phase = 0.0;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let len = a.distance(b);
        let mut t = 0.0;
        while t < len {
            let (drawing, left) = if phase < on { (true, on - phase) } else { (false, on + off - phase) };
            let step = left.min(len - t);
            if drawing {
                out.push((a.lerp(b, t / len), a.lerp(b, (t + step) / len)));
            }
            t += step;
            phase = (phase + step) % (on + off);
        }
    }
    out
}

/// A unit vector along the sketch plane's first axis.
fn plane_tangent(plane: SketchPlane) -> Vec3 {
    let (u, _) = plane.axes();
    let mut t = Vec3::ZERO;
    t[u] = 1.0;
    t
}

/// Turn the camera to look straight at the active sketch.
pub fn look_at_sketch(app: &mut App) {
    let Some(sk) = app.sketch.active.and_then(|id| app.doc.sketch(id)) else { return };
    let plane = sk.plane;
    let mut to = app.camera;
    let side = app.camera.back()[plane.axis as usize] >= 0.0;
    let preset = match (plane.axis, side) {
        (0, true) => ViewPreset::Right,
        (0, false) => ViewPreset::Left,
        (1, true) => ViewPreset::Top,
        (1, false) => ViewPreset::Bottom,
        (_, true) => ViewPreset::Front,
        _ => ViewPreset::Back,
    };
    to.set_preset(preset);
    let tau = std::f32::consts::TAU;
    to.yaw = app.camera.yaw + (to.yaw - app.camera.yaw + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    // Centre on the shapes (or the origin point).
    let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for s in &sk.shapes {
        let (a, b) = s.bounds();
        lo = lo.min(a);
        hi = hi.max(b);
    }
    if !sk.shapes.is_empty() {
        to.target = plane.to_world((lo + hi) * 0.5);
        to.distance = (((hi - lo).max_element() as f32) * 1.6).max(12.0) / (to.fov * 0.5).tan() * 0.5;
    } else if let Some(a) = app.sketch.anchor {
        to.target = a;
    }
    app.animate_camera(to);
}

// ---------------------------------------------------------------------------
// Size reference
// ---------------------------------------------------------------------------

/// Nearest hit of `ray` on the visible reference's boxes.
fn reference_hit(app: &App, ray: &Ray) -> Option<f32> {
    let r = &app.doc.reference;
    if !r.visible {
        return None;
    }
    let inv = Vec3::ONE / ray.dir;
    r.world_boxes(app.doc.vpm)
        .into_iter()
        .filter_map(|(lo, hi)| {
            let t0 = (lo - ray.origin) * inv;
            let t1 = (hi - ray.origin) * inv;
            let (a, b) = (t0.min(t1).max_element(), t0.max(t1).min_element());
            (a <= b && b > 0.0).then_some(a.max(0.0))
        })
        .min_by(|a, b| a.total_cmp(b))
}

/// Translucent shaded boxes plus their edges.
fn reference_geometry(app: &App, tris: &mut Vec<crate::render::TriVertex>, lines: &mut Vec<Line>, ppp: f32) {
    let r = &app.doc.reference;
    if !r.visible {
        return;
    }
    let hot = app.tool == Tool::Select && (app.ui.hover_ref.is_some() || app.ref_selected);
    let base = if hot { [0.55, 0.75, 1.0] } else { [0.62, 0.68, 0.78] };
    let alpha = if hot { 0.42 } else { 0.26 };
    let edge = if hot { theme::ACCENT } else { Color32::from_rgba_unmultiplied(200, 210, 230, 110) };
    for (lo, hi) in r.world_boxes(app.doc.vpm) {
        let p = |x: bool, y: bool, z: bool| Vec3::new(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
        // (corners, shade) for the six sides.
        let faces = [
            ([p(false, true, false), p(true, true, false), p(true, true, true), p(false, true, true)], 1.0, Vec3::Y),
            ([p(false, false, false), p(true, false, false), p(true, false, true), p(false, false, true)], 0.45, -Vec3::Y),
            ([p(true, false, false), p(true, true, false), p(true, true, true), p(true, false, true)], 0.8, Vec3::X),
            ([p(false, false, false), p(false, true, false), p(false, true, true), p(false, false, true)], 0.8, -Vec3::X),
            ([p(false, false, true), p(true, false, true), p(true, true, true), p(false, true, true)], 0.65, Vec3::Z),
            ([p(false, false, false), p(true, false, false), p(true, true, false), p(false, true, false)], 0.65, -Vec3::Z),
        ];
        let eye = app.camera.eye();
        for (q, s, n) in faces {
            // Only the sides facing the camera: the back ones would double up.
            let centre = (q[0] + q[2]) * 0.5;
            if n.dot(eye - centre) <= 0.0 {
                continue;
            }
            let c = [base[0] * s, base[1] * s, base[2] * s, alpha];
            for i in [0, 1, 2, 0, 2, 3] {
                tris.push(crate::render::TriVertex { pos: q[i].into(), color: c });
            }
        }
        box_lines(lines, lo, hi, edge, 1.0 * ppp);
    }
}

// ---------------------------------------------------------------------------
// Extrude handle
// ---------------------------------------------------------------------------

/// World anchor of the active sketch's extrude arrow: (base, normal).
fn extrude_axis(app: &App) -> Option<(Vec3, Vec3)> {
    let s = app.sketch.active.and_then(|id| app.doc.sketch(id))?;
    if !s.has_profile() {
        return None;
    }
    let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for sh in s.profile() {
        let (a, b) = sh.bounds();
        lo = lo.min(a);
        hi = hi.max(b);
    }
    Some((s.plane.to_world((lo + hi) * 0.5), s.plane.normal()))
}

/// The arrows in world space: (back, base, tip). One side has one arrow;
/// symmetric and two-sided extrusions also get one against the normal.
fn extrude_arrows(app: &App) -> Vec<(bool, Vec3, Vec3)> {
    use crate::sketch::Sides;
    let Some((base, n)) = extrude_axis(app) else { return Vec::new() };
    let len = |d: i32| if d == 0 { 2.0 } else { d as f32 };
    let ex = &app.extrude;
    let mut out = vec![(false, base, base + n * len(ex.depth))];
    if ex.mode != crate::sketch::ExtrudeMode::Plane {
        match ex.sides {
            Sides::One => {}
            Sides::Symmetric => out.push((true, base, base - n * len(ex.depth))),
            Sides::Two => out.push((true, base, base - n * len(ex.depth2))),
        }
    }
    out
}

/// Screen points of the arrows: (back, tip, base).
fn extrude_handles(app: &App) -> Vec<(bool, Pos2, Pos2)> {
    extrude_arrows(app).into_iter().filter_map(|(back, base, tip)| Some((back, app.project(tip)?, app.project(base)?))).collect()
}

/// Parameter along the extrude axis closest to the pointer ray.
fn axis_param(app: &App, ray: &Ray) -> Option<f32> {
    let (base, n) = extrude_axis(app)?;
    // Closest points between two lines.
    let w = base - ray.origin;
    let (a, b, c) = (n.dot(n), n.dot(ray.dir), ray.dir.dot(ray.dir));
    let (d, e) = (n.dot(w), ray.dir.dot(w));
    let den = a * c - b * b;
    if den.abs() < 1e-6 {
        return None;
    }
    Some((b * e - c * d) / den)
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

// ---------------------------------------------------------------------------
// Ghosts and frame building
// ---------------------------------------------------------------------------

fn update_ghosts(app: &mut App, shift: bool, picks: bool, erase: bool) {
    // Picking a surface for the Pixel mode: the patch that would open.
    if app.ui.surface_pick {
        app.ghosts.brush.clear();
        app.ghosts.paint.clear();
        match app.hover.filter(|p| p.obj.is_some() && app.ui.pointer.is_some()) {
            Some(p) => {
                let o = app.doc.get(p.obj.unwrap()).unwrap();
                let up = app.camera.up();
                let key = hash_of((o.id, o.vol.rev, o.offset, p.hit.cell, p.hit.normal, p.hit.plane, 11u8));
                let (vol, off) = (&o.vol, o.offset);
                let patch = crate::patch::Patch::at_pick(o, &p, up);
                app.ghosts.fill.update_faces(key, || {
                    let Some(pa) = patch else { return Vec::new() };
                    let mut out = Vec::new();
                    for y in 0..pa.size[1] {
                        for x in 0..pa.size[0] {
                            if !pa.paintable(vol, x, y) {
                                continue;
                            }
                            match (pa.kind, pa.dir()) {
                                (crate::patch::Kind::Planes, _) => {
                                    let k = pa.plane(x, y);
                                    out.push((k.pos + off, k.axis as usize * 2, true));
                                }
                                (_, dir) => {
                                    if let Some(c) = pa.face_cell(vol, x, y) {
                                        out.push((c + off, dir.unwrap_or(0), false));
                                    }
                                }
                            }
                        }
                    }
                    out
                });
            }
            None => app.ghosts.fill.clear(),
        }
        return;
    }
    // Brush footprint for Build / Plane while hovering.
    let brush_preview = !picks && matches!(app.drag, Drag::None) && matches!(app.tool, Tool::Build | Tool::Plane) && app.ui.pointer.is_some();
    match (brush_preview, app.hover) {
        (true, Some(p)) => {
            let brush = app.brush;
            if app.tool == Tool::Build {
                // Ctrl: the voxels a click would erase.
                let c = if erase { p.hit.cell } else { p.hit.place_cell() };
                let axis = axis_of(p.hit.normal);
                app.ghosts.brush.update(hash_of((1u8, c, axis, brush.size, brush.shape, brush.mirror, erase)), |v| {
                    for q in tools::mirrored(&brush, &tools::footprint(&brush, c, axis)) {
                        v.set(q, crate::voxel::rgb(255, 255, 255));
                    }
                });
            } else {
                let k = plane_target(app, &p);
                let (u, w) = mesher::tangents(k.axis as usize);
                app.ghosts.brush.update(hash_of((2u8, k, brush.size, brush.shape, brush.mirror)), |v| {
                    let keys: Vec<PlaneKey> = tools::footprint_2d(&brush)
                        .into_iter()
                        .map(|f| {
                            let mut pos = k.pos;
                            pos[u] += f.x;
                            pos[w] += f.y;
                            PlaneKey { axis: k.axis, pos }
                        })
                        .collect();
                    for q in tools::mirrored_planes(&brush, &keys) {
                        v.set_plane(q, crate::voxel::rgb(255, 255, 255));
                    }
                });
            }
        }
        _ => app.ghosts.brush.clear(),
    }
    // Bucket preview: the region a click would recolour.
    let fill_preview = !picks && app.tool == Tool::Fill && matches!(app.drag, Drag::None) && app.ui.pointer.is_some();
    match (fill_preview, app.hover) {
        (true, Some(p)) if p.obj.is_some() => {
            let o = app.doc.get(p.obj.unwrap()).unwrap();
            let faces = app.paint_faces;
            let every = app.fill_contiguous == shift;
            let (vol, off) = (&o.vol, o.offset);
            const LIMIT: usize = 300_000;
            let exposed = |cells: &[IVec3], out: &mut Vec<(IVec3, usize, bool)>| {
                for c in cells {
                    for (d, n) in mesher::DIRS.iter().enumerate() {
                        if !vol.solid(*c + *n) {
                            out.push((*c + off, d, false));
                        }
                    }
                }
            };
            let plane = p.hit.plane.map(|k| PlaneKey { axis: k.axis, pos: k.pos - off });
            let (cell, dir) = (p.hit.cell - off, dir_index(p.hit.normal));
            if every {
                // Every match: keyed on the colour, so moving over the
                // same colour doesn't rescan the object. Shows the faces
                // that will change colour.
                let target = tools::fill_target(vol, cell, dir, plane);
                let key = hash_of((o.id, o.vol.rev, o.offset, target, faces, 4u8));
                app.ghosts.fill.update_faces(key, || {
                    let m = tools::colour_matches(vol, target, faces, LIMIT);
                    let mut out: Vec<_> = m.planes.iter().map(|k| (k.pos + off, k.axis as usize * 2, true)).collect();
                    out.extend(m.faces.iter().map(|(c, d)| (*c + off, *d, false)));
                    for c in &m.cells {
                        for (d, n) in mesher::DIRS.iter().enumerate() {
                            if !vol.solid(*c + *n) && vol.face_color(*c, d) == target {
                                out.push((*c + off, d, false));
                            }
                        }
                    }
                    out
                });
            } else {
                let key = hash_of((o.id, o.vol.rev, o.offset, p.hit.cell, p.hit.normal, p.hit.plane, faces, 3u8));
                app.ghosts.fill.update_faces(key, || match plane {
                    Some(k) => tools::fill_region_planes(vol, k, LIMIT).into_iter().map(|k| (k.pos + off, k.axis as usize * 2, true)).collect(),
                    None if faces => tools::fill_region_faces(vol, cell, dir, LIMIT).into_iter().map(|c| (c + off, dir, false)).collect(),
                    None => {
                        // The faces that will change: those showing the colour.
                        let target = vol.face_color(cell, dir);
                        let mut out = Vec::new();
                        exposed(&tools::fill_region(vol, cell, dir, LIMIT), &mut out);
                        out.retain(|(c, d, _)| vol.face_color(*c - off, *d) == target);
                        out
                    }
                });
            }
        }
        _ => app.ghosts.fill.clear(),
    }
    // Paint: the faces the brush would recolour.
    let paint_preview = !picks && app.tool == Tool::Paint && matches!(app.drag, Drag::None) && app.ui.pointer.is_some();
    match (paint_preview, app.hover.filter(|p| p.obj.is_some())) {
        (true, Some(p)) => {
            let id = p.obj.unwrap();
            if let Some(o) = app.doc.get(id) {
                let (vol, off) = (&o.vol, o.offset);
                let brush = app.brush;
                let faces_mode = app.paint_faces;
                // Shift: the whole straight line a click would paint.
                let line = if shift { paint_line_start(app).zip(app.ui.pointer) } else { None };
                match line {
                    Some((a, b)) => {
                        let key = hash_of((10u8, id, vol.rev, off, [a.x as i32, a.y as i32, b.x as i32, b.y as i32], brush.size, brush.shape, brush.mirror, faces_mode));
                        // Same sampling as the stroke (every 3 points along the line).
                        let n = (a.distance(b) / 3.0).ceil().max(1.0) as usize;
                        let rays: Vec<Ray> = (0..=n).map(|i| app.ray_at(a + (b - a) * (i as f32 / n as f32))).collect();
                        let doc = app.doc.clone();
                        // `o` above is this object, so it's there.
                        let (vol, off) = doc.get(id).map(|o| (&o.vol, o.offset)).expect("object under the pointer");
                        app.ghosts.paint.update_faces(key, || {
                            let mut seen = std::collections::HashSet::new();
                            let mut out = Vec::new();
                            for r in &rays {
                                let Some(q) = pick_in(&doc, r).filter(|q| q.obj == Some(id)) else { continue };
                                for f in paint_faces_preview(vol, off, &q, &brush, faces_mode) {
                                    if seen.insert(f) {
                                        out.push(f);
                                    }
                                }
                            }
                            out
                        });
                    }
                    None => {
                        let key = hash_of((9u8, id, vol.rev, off, p.hit.cell, p.hit.normal, p.hit.plane, brush.size, brush.shape, brush.mirror, faces_mode));
                        app.ghosts.paint.update_faces(key, || paint_faces_preview(vol, off, &p, &brush, faces_mode));
                    }
                }
            }
        }
        _ => app.ghosts.paint.clear(),
    }
    // Build Up: the layer a click would add.
    if app.tool == Tool::BuildUp && matches!(app.drag, Drag::None) && app.ui.pointer.is_some() {
        match build_up_region(app) {
            Some((id, region, dir, _)) => {
                let off = app.doc.get(id).map(|o| o.offset).unwrap_or_default();
                let rev = app.doc.get(id).map(|o| o.vol.rev).unwrap_or(0);
                let n = mesher::DIRS[dir];
                let start = region[0];
                app.ghosts.layer.update(hash_of((8u8, id, rev, off, start, dir)), |v| {
                    for c in &region {
                        v.set(*c + off + n, crate::voxel::rgb(255, 255, 255));
                    }
                });
            }
            None => app.ghosts.layer.clear(),
        }
    } else {
        app.ghosts.layer.clear();
    }
    // Voxel selection: the outer faces of the selected cells.
    let (cells, d) = match &app.drag {
        Drag::Grab(g) => match &g.target {
            crate::grab::Target::Voxels { cells, .. } => (Some(cells.clone()), g.delta),
            _ => (None, IVec3::ZERO),
        },
        Drag::Rotate(r) if matches!(r.target, crate::grab::Target::Voxels { .. }) => (Some(r.preview.clone()), IVec3::ZERO),
        _ => (None, IVec3::ZERO),
    };
    if app.tool == Tool::Select && app.select_voxels && (!app.vox_sel.is_empty() || cells.is_some()) {
        let offsets: Vec<IVec3> = app.doc.objects.iter().map(|o| o.offset).collect();
        let revs: Vec<u64> = app.doc.objects.iter().map(|o| o.vol.rev).collect();
        let moving = cells.is_some();
        let key = hash_of((7u8, app.vox_sel_rev, d, moving, offsets, revs));
        let world = match &cells {
            Some(c) => app.selection_world_cells(c, d),
            None => app.selection_world_cells(&app.live_voxel_selection(), IVec3::ZERO),
        };
        app.ghosts.selection.update_faces(key, || {
            let set: std::collections::HashSet<IVec3> = world.iter().copied().collect();
            let mut out = Vec::new();
            for c in &world {
                for (dir, n) in mesher::DIRS.iter().enumerate() {
                    if !set.contains(&(*c + *n)) {
                        out.push((*c, dir, false));
                    }
                }
            }
            out
        });
    } else {
        app.ghosts.selection.clear();
    }
    // Extrusion preview.
    let sk = (app.tool == Tool::Extrude).then(|| app.sketch.active.and_then(|id| app.doc.sketch(id)).cloned()).flatten();
    match sk {
        Some(sk) if sk.has_profile() => {
            let ex = app.extrude;
            let key = hash_of((format!("{:?}", sk.shapes), &sk.construction, sk.plane, ex.depth, ex.depth2, ex.sides as u8, ex.mode as u8));
            app.ghosts.extrude.update(key, |v| {
                crate::sketch::apply(v, IVec3::ZERO, &sk, &crate::sketch::Extrude { mode: if ex.mode == crate::sketch::ExtrudeMode::Plane { ex.mode } else { crate::sketch::ExtrudeMode::Add }, ..ex }, crate::voxel::rgb(255, 255, 255));
            });
        }
        _ => app.ghosts.extrude.clear(),
    }
}

fn draw_key(obj: u64, chunk: IVec3) -> u64 {
    hash_of((obj, chunk.x, chunk.y, chunk.z))
}

/// The model in a small view (the Pixel mode's 3D preview), seen with
/// the mode's own camera. No input; meshes are brought up to date.
pub fn show_preview(app: &mut App, ui: &mut Ui, rect: Rect) {
    let live: Vec<u64> = app.doc.objects.iter().map(|o| o.id).collect();
    app.meshes.retain_objects(&live);
    let mut meshed = 0;
    for o in &app.doc.objects {
        meshed += app.meshes.sync(o.id, &o.vol);
    }
    let ppp = ui.ctx().pixels_per_point();
    let size_px = [(rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32];
    let keep = (app.camera, app.viewport_rect, app.hover);
    app.camera = app.pixel.preview_cam;
    app.viewport_rect = rect;
    app.hover = None;
    let frame = build_frame(app, size_px);
    (app.camera, app.viewport_rect, app.hover) = keep;
    ui.painter().with_clip_rect(rect).add(eframe::egui_wgpu::Callback::new_paint_callback(rect, ViewportCallback { frame: Arc::new(frame) }));
    if meshed > 0 {
        ui.ctx().request_repaint();
    }
}

/// The grid's plane as (normal axis, position). The ground (Y, at 0),
/// except when looking straight from a side, where it would be edge-on:
/// then (orthographic) a wall behind the model facing the camera, as in
/// Blender.
fn grid_plane(app: &App) -> (u32, f32) {
    let b = app.camera.back();
    // Orthographic only: in perspective a wall behind the model looks
    // smaller than it, so its lines wouldn't match the voxels.
    if !app.camera.ortho || b.y.abs() > 0.05 {
        return (1, 0.0);
    }
    let axis = if b.x.abs() > 0.995 { 0 } else if b.z.abs() > 0.995 { 2 } else { return (1, 0.0) };
    // Just behind everything, seen from the camera's side.
    let (lo, hi) = app.doc.bounds().unwrap_or((IVec3::ZERO, IVec3::ZERO));
    let pos = if b[axis] > 0.0 { lo[axis].min(0) as f32 - 0.02 } else { hi[axis].max(0) as f32 + 0.02 };
    (axis as u32, pos)
}

fn build_frame(app: &App, size_px: [u32; 2]) -> SceneFrame {
    let aspect = size_px[0] as f32 / size_px[1].max(1) as f32;
    let cam = &app.camera;
    let globals = SceneFrame::globals(cam.view_proj(aspect), cam.eye(), size_px, cam.ortho, if app.ui.show_edges { 1.0 } else { 0.0 }, app.doc.vpm, grid_plane(app), cam.distance);
    let mut opaque = Vec::new();
    for o in app.doc.objects.iter().filter(|o| o.visible) {
        let Some(m) = app.meshes.objects.get(&o.id) else { continue };
        let sel = app.selected.contains(&o.id) && app.doc.objects.len() > 1;
        for (k, e) in &m.chunks {
            if e.faces.is_empty() {
                continue;
            }
            opaque.push(DrawItem {
                key: draw_key(o.id, *k),
                generation: e.generation,
                faces: e.faces.clone(),
                origin: (o.offset + *k * crate::voxel::CS).as_vec3(),
                tint: [1.0; 4],
                // X-ray: front faces only, no voxel edges, 30 % opacity.
                extra: if app.ui.xray { [if sel { 1.0 } else { 0.0 }, 0.0, 1.0, 0.3] } else { [if sel { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0] },
            });
        }
    }
    let mut ghosts = Vec::new();
    let col = crate::render::linear(app.primary.to_color32(1.0));
    // The ghost shader converts from sRGB, so pass the colour as a tint on white.
    ghosts.extend(app.ghosts.brush.items(1, [col[0], col[1], col[2], 0.55]));
    // Picking a surface for the Pixel mode: highlight, not paint.
    let fill = if app.ui.surface_pick { [0.2, 0.55, 1.0, 0.55] } else { [col[0], col[1], col[2], 0.7] };
    ghosts.extend(app.ghosts.fill.items(3, fill));
    ghosts.extend(app.ghosts.selection.items(4, [0.2, 0.55, 1.0, 0.65]));
    ghosts.extend(app.ghosts.layer.items(5, [1.0, 1.0, 1.0, 0.45]));
    ghosts.extend(app.ghosts.paint.items(6, [col[0], col[1], col[2], 0.9]));
    let tint = match app.extrude.mode {
        crate::sketch::ExtrudeMode::Cut => [0.95, 0.2, 0.2, 0.35],
        crate::sketch::ExtrudeMode::Paint => [col[0], col[1], col[2], 0.45],
        _ => [col[0], col[1], col[2], 0.5],
    };
    ghosts.extend(app.ghosts.extrude.items(2, tint));

    let mut lines = Vec::new();
    let mut lines_top = Vec::new();
    let mut tris = Vec::new();
    let ppp = size_px[0] as f32 / app.viewport_rect.width().max(1.0);
    reference_geometry(app, &mut tris, &mut lines, ppp);
    overlay_lines(app, &mut lines, &mut lines_top, ppp);
    let bg = crate::render::linear(Color32::from_rgb(0x26, 0x26, 0x28));
    SceneFrame { size_px, globals, opaque, ghosts, lines, lines_top, tris, grid: app.ui.show_grid, xray: app.ui.xray, clear: [bg[0] as f64, bg[1] as f64, bg[2] as f64, 1.0] }
}

fn box_lines(out: &mut Vec<Line>, lo: Vec3, hi: Vec3, c: Color32, w: f32) {
    let p = |x: bool, y: bool, z: bool| Vec3::new(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
    for (a, b) in [
        ((false, false, false), (true, false, false)),
        ((false, true, false), (true, true, false)),
        ((false, false, true), (true, false, true)),
        ((false, true, true), (true, true, true)),
        ((false, false, false), (false, true, false)),
        ((true, false, false), (true, true, false)),
        ((false, false, true), (false, true, true)),
        ((true, false, true), (true, true, true)),
        ((false, false, false), (false, false, true)),
        ((true, false, false), (true, false, true)),
        ((false, true, false), (false, true, true)),
        ((true, true, false), (true, true, true)),
    ] {
        out.push(Line::new(p(a.0, a.1, a.2), p(b.0, b.1, b.2), c, w));
    }
}

fn overlay_lines(app: &App, lines: &mut Vec<Line>, top: &mut Vec<Line>, ppp: f32) {
    let w = 1.5 * ppp;
    // Axis-locked move: a long line through the pivot.
    if let Some((a, b, col)) = app.grab_axis_line() {
        top.push(Line::new(a, b, col, 1.5 * ppp));
    }
    // Voxel selection bounds (Voxels mode), else selected object bounds.
    if app.tool == Tool::Select && app.select_voxels {
        let (cells, d) = match &app.drag {
            Drag::Grab(g) => match &g.target {
                crate::grab::Target::Voxels { cells, .. } => (cells.clone(), g.delta),
                _ => (Vec::new(), IVec3::ZERO),
            },
            Drag::Rotate(r) => (r.preview.clone(), IVec3::ZERO),
            _ => (app.vox_sel.clone(), IVec3::ZERO),
        };
        let world = app.selection_world_cells(&cells, d);
        if let Some((lo, hi)) = world.iter().fold(None, |acc: Option<(IVec3, IVec3)>, c| Some(acc.map_or((*c, *c + 1), |(a, b)| (a.min(*c), b.max(*c + 1))))) {
            box_lines(top, lo.as_vec3() - 0.02, hi.as_vec3() + 0.02, theme::ACCENT.gamma_multiply(0.8), w);
        }
    } else if app.tool == Tool::Select {
        for id in &app.selected {
            if let Some((lo, hi)) = app.doc.get(*id).filter(|o| o.visible).and_then(|o| o.world_bounds()) {
                box_lines(top, lo.as_vec3(), hi.as_vec3(), theme::ACCENT.gamma_multiply(0.8), w);
            }
        }
    }
    // Erase / paint footprint outline.
    // Paint / erase over a plane: outline of the plane cells the brush covers.
    let plane_hit = app.hover.filter(|p| p.obj.is_some()).and_then(|p| p.hit.plane);
    if let (true, Some(k)) = (matches!(app.tool, Tool::Erase | Tool::Paint) && app.ui.pointer.is_some(), plane_hit) {
        let axis = k.axis as usize;
        let (u, v) = mesher::tangents(axis);
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for f in tools::footprint_2d(&app.brush) {
            let (a, b) = (k.pos[u] + f.x, k.pos[v] + f.y);
            lo = (lo.0.min(a), lo.1.min(b));
            hi = (hi.0.max(a + 1), hi.1.max(b + 1));
        }
        let corner = |a: i32, b: i32| {
            let mut w = Vec3::ZERO;
            w[axis] = k.pos[axis] as f32;
            w[u] = a as f32;
            w[v] = b as f32;
            w
        };
        let q = [corner(lo.0, lo.1), corner(hi.0, lo.1), corner(hi.0, hi.1), corner(lo.0, hi.1)];
        let c = if app.tool == Tool::Erase { Color32::from_rgb(255, 90, 90) } else { Color32::WHITE };
        for i in 0..4 {
            top.push(Line::new(q[i], q[(i + 1) % 4], c, 2.0 * ppp));
        }
    }
    let face_paint = app.tool == Tool::Paint && app.paint_faces && plane_hit.is_none();
    if face_paint && app.ui.pointer.is_some() {
        if let Some(p) = app.hover.filter(|p| p.obj.is_some() && p.hit.plane.is_none()) {
            // Outline of the face(s) the brush will paint.
            let axis = axis_of(p.hit.normal);
            let cells = tools::footprint(&app.brush, p.hit.cell, axis);
            let (u, v) = mesher::tangents(axis);
            let (mut lo, mut hi) = (p.hit.cell, p.hit.cell + 1);
            for c in &cells {
                lo = lo.min(*c);
                hi = hi.max(*c + 1);
            }
            let n = p.hit.normal[axis];
            let f = (p.hit.cell[axis] + if n > 0 { 1 } else { 0 }) as f32 + n as f32 * 0.02;
            let corner = |a: i32, b: i32| {
                let mut w = Vec3::ZERO;
                w[axis] = f;
                w[u] = a as f32;
                w[v] = b as f32;
                w
            };
            let q = [corner(lo[u], lo[v]), corner(hi[u], lo[v]), corner(hi[u], hi[v]), corner(lo[u], hi[v])];
            for i in 0..4 {
                top.push(Line::new(q[i], q[(i + 1) % 4], Color32::WHITE, 2.0 * ppp));
            }
        }
    }
    if matches!(app.tool, Tool::Erase | Tool::Paint) && !face_paint && plane_hit.is_none() && app.ui.pointer.is_some() {
        if let Some(p) = app.hover.filter(|p| p.obj.is_some()) {
            let (cells, color) = (tools::footprint(&app.brush, p.hit.cell, axis_of(p.hit.normal)), if app.tool == Tool::Erase { Color32::from_rgb(255, 90, 90) } else { Color32::WHITE });
            for group in [tools::mirrored(&app.brush, &cells)] {
                if let Some((lo, hi)) = group.iter().fold(None, |acc: Option<(IVec3, IVec3)>, c| Some(acc.map_or((*c, *c + 1), |(a, b)| (a.min(*c), b.max(*c + 1))))) {
                    let pad = Vec3::splat(0.02);
                    box_lines(top, lo.as_vec3() - pad, hi.as_vec3() + pad, color, w);
                }
            }
        }
    }
    // Sketches.
    for s in app.doc.sketches.iter().filter(|s| s.visible || Some(s.id) == app.sketch.active) {
        let active = Some(s.id) == app.sketch.active;
        let c = if active { Color32::from_rgb(0xFF, 0xB0, 0x20) } else { Color32::from_rgb(0xC8, 0x90, 0x40) };
        let lift = s.plane.normal() * 0.02;
        for (si, sh) in s.shapes.iter().enumerate() {
            let pts = sh.outline();
            let selected = active && app.sketch.selected.contains(&si);
            let hovered = active && app.sketch.hover.is_some_and(|h| h.0 == si);
            // Fully constrained shapes turn green.
            let defined = active && app.sketch.dof.as_ref().is_some_and(|(_, d)| d.defined.get(si).copied().unwrap_or(false));
            // Construction shapes: dashed, in blue (green when defined).
            let construction = s.is_construction(si);
            let c = if defined { DEFINED } else if construction { CONSTRUCTION } else { c };
            let (col, w) = if selected { (Color32::WHITE, 2.6) } else if hovered { (Color32::from_rgb(0xFF, 0xD8, 0x80), 2.4) } else { (c, 2.0) };
            let segs = if construction { dashed(&pts, 0.9, 0.6) } else { (0..pts.len()).map(|i| (pts[i], pts[(i + 1) % pts.len()])).collect() };
            for (a, b) in segs {
                let (a, b) = (s.plane.to_world(a) + lift, s.plane.to_world(b) + lift);
                if active {
                    top.push(Line::new(a, b, col, w * ppp * if construction { 0.8 } else { 1.0 }));
                } else {
                    lines.push(Line::new(a, b, c, 1.5 * ppp));
                }
            }
        }
        if active && app.tool.is_sketch() {
            sketch_plane_grid(app, s.plane, top, ppp);
            // Picked edges, and the edges of the hovered / selected constraint.
            let mut hot: Vec<(crate::constraints::Elem, Color32)> = app.sketch.elems.iter().map(|e| (*e, PICK)).collect();
            for ci in [app.sketch.con_sel, app.sketch.con_hover].into_iter().flatten() {
                if let Some(c) = s.constraints.get(ci) {
                    hot.extend(c.elems().into_iter().map(|e| (e, Color32::WHITE)));
                }
            }
            hot.extend(app.sketch.hover_elem.filter(|e| !app.sketch.elems.contains(e)).map(|e| (e, HOVER_ELEM)));
            // The sketch's axes through its origin.
            let (lo, hi) = s.shapes.iter().map(|sh| sh.bounds()).fold((DVec2::splat(-16.0), DVec2::splat(16.0)), |(l, h), (a, b)| (l.min(a), h.max(b)));
            let reach = (hi - lo).max_element() * 0.6 + 8.0;
            let axis_line = |k: usize| -> (Vec3, Vec3) {
                let d = if k == 0 { DVec2::X } else { DVec2::Y };
                let from = if k == 0 { DVec2::new(lo.x.min(0.0) - reach * 0.3, 0.0) } else { DVec2::new(0.0, lo.y.min(0.0) - reach * 0.3) };
                let to = from + d * ((if k == 0 { hi.x.max(0.0) - from.x } else { hi.y.max(0.0) - from.y }) + reach * 0.3);
                (s.plane.to_world(from) + lift * 0.5, s.plane.to_world(to) + lift * 0.5)
            };
            let (ua, va) = s.plane.axes();
            for (k, world) in [(0usize, ua), (1, va)] {
                let (a, b) = axis_line(k);
                top.push(Line::new(a, b, crate::axes::color(world).gamma_multiply(0.55), 1.2 * ppp));
            }
            for (e, col) in hot {
                use crate::constraints::{Elem, ORIGIN};
                match e {
                    Elem::Edge(r) if r.shape == ORIGIN => {
                        let (a, b) = axis_line(r.edge);
                        top.push(Line::new(a + lift, b + lift, col, 3.0 * ppp));
                    }
                    Elem::Edge(r) => {
                        if let Some((a, b)) = s.shapes.get(r.shape).and_then(|sh| crate::constraints::edge_points(sh, r.edge)) {
                            top.push(Line::new(s.plane.to_world(a) + lift * 2.0, s.plane.to_world(b) + lift * 2.0, col, 4.0 * ppp));
                        }
                    }
                    Elem::Curve(i) => {
                        if let Some(sh @ Shape::Circle { .. }) = s.shapes.get(i) {
                            let pts = sh.outline();
                            for k in 0..pts.len() {
                                top.push(Line::new(s.plane.to_world(pts[k]) + lift * 2.0, s.plane.to_world(pts[(k + 1) % pts.len()]) + lift * 2.0, col, 4.0 * ppp));
                            }
                        }
                    }
                    Elem::Point(_) => {}
                }
            }
        }
    }
    // Shapes being drawn.
    if let (Some(plane), Some(cur)) = (app.sketch_plane(app.hover.as_ref()), app.sketch.cursor) {
        let c = Color32::from_rgb(0xFF, 0xD0, 0x60);
        let lift = plane.normal() * 0.02;
        let mut draft: Vec<DVec2> = Vec::new();
        let mut closed = true;
        match (&app.drag, app.tool) {
            (_, Tool::SketchRect | Tool::SketchCircle) if app.sketch.draft.is_some() => {
                if let Some((s, _)) = app.draft_shape(cur) {
                    draft = s.outline();
                }
            }
            (_, Tool::SketchPolygon) => {
                if let Some(p) = &app.sketch.poly {
                    draft = p.pts.clone();
                    draft.push(cur);
                    closed = false;
                }
            }
            _ => {}
        }
        let n = draft.len();
        for i in 0..n.saturating_sub(if closed { 0 } else { 1 }) {
            top.push(Line::new(plane.to_world(draft[i]) + lift, plane.to_world(draft[(i + 1) % n]) + lift, c, 2.0 * ppp));
        }
        if app.tool.is_sketch() {
            // Cursor cross on the plane.
            let (u, v) = (DVec2::new(0.6, 0.0), DVec2::new(0.0, 0.6));
            for d in [u, v] {
                top.push(Line::new(plane.to_world(cur - d) + lift, plane.to_world(cur + d) + lift, Color32::WHITE, 1.5 * ppp));
            }
        }
    }
    // Extrude arrow.
    if app.tool == Tool::Extrude {
        for (_, base, tip) in extrude_arrows(app) {
            top.push(Line::new(base, tip, theme::ACCENT, 3.0 * ppp));
        }
    }
}

/// Fully constrained sketch geometry.
pub const DEFINED: Color32 = Color32::from_rgb(0x7C, 0xE0, 0x8C);
/// The point / edge / circle under the pointer.
pub const HOVER_ELEM: Color32 = Color32::from_rgb(0xFF, 0xE0, 0x70);
/// Picked points and edges (constraint targets).
pub const PICK: Color32 = Color32::from_rgb(0x4F, 0xA8, 0xFF);
/// Constraint glyphs and dimensions.
pub const CONSTRAINT: Color32 = Color32::from_rgb(0xA8, 0xD4, 0xFF);

/// Faint grid around the active sketch on its plane.
fn sketch_plane_grid(app: &App, plane: SketchPlane, out: &mut Vec<Line>, ppp: f32) {
    let centre = app.sketch.cursor.unwrap_or_else(|| plane.to_sketch(app.camera.target)).round();
    let r = 12.0;
    let c = Color32::from_rgba_unmultiplied(255, 200, 120, 40);
    let lift = plane.normal() * 0.01;
    for i in -12..=12 {
        let f = i as f64;
        out.push(Line::new(plane.to_world(centre + DVec2::new(f, -r)) + lift, plane.to_world(centre + DVec2::new(f, r)) + lift, c, ppp));
        out.push(Line::new(plane.to_world(centre + DVec2::new(-r, f)) + lift, plane.to_world(centre + DVec2::new(r, f)) + lift, c, ppp));
    }
}

/// Labels and handles drawn with egui on top of the scene.
fn overlay_2d(app: &mut App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    let font = FontId::proportional(theme::FONT_SM);
    let label = |p: Pos2, text: String| {
        let g = painter.layout_no_wrap(text, font.clone(), theme::TEXT);
        let r = Rect::from_min_size(p + vec2(14.0, 10.0), g.size() + vec2(10.0, 6.0));
        painter.rect_filled(r, 4.0, Color32::from_black_alpha(190));
        painter.galley(r.min + vec2(5.0, 3.0), g, theme::TEXT);
    };
    let pointer = ui.input(|i| i.pointer.hover_pos());
    app.ui.pointer = pointer.filter(|p| rect.contains(*p));
    app.ui.pointer_raw = pointer;
    // Size fields while placing a rectangle / circle: typed values (or the
    // live size, dimmed) on the shape's edges; the active one is outlined.
    if let (Some(d), Some(cur), Some(plane)) = (app.sketch.draft.clone(), app.sketch.cursor, app.sketch_plane(None)) {
        if let Some((shape, _)) = app.draft_shape(cur) {
            let proj = |q: DVec2| app.project(plane.to_world(q));
            let (u, v) = plane.axes();
            let boxes: Vec<(&str, Option<Pos2>, f64)> = match shape {
                Shape::Rect { a, b } => {
                    let other_x = if (d.start.x - a.x).abs() < 1e-9 { b.x } else { a.x };
                    vec![
                        (crate::axes::name(u), proj(DVec2::new((a.x + b.x) * 0.5, d.start.y)), b.x - a.x),
                        (crate::axes::name(v), proj(DVec2::new(other_x, (a.y + b.y) * 0.5)), b.y - a.y),
                    ]
                }
                Shape::Circle { c, r } => {
                    let dir = (cur - c).try_normalize().unwrap_or(DVec2::X);
                    vec![("Ø", proj(c + dir * r * 0.5), r * 2.0)]
                }
                Shape::Polygon { .. } => Vec::new(),
            };
            for (i, (name, at, value)) in boxes.into_iter().enumerate() {
                let Some(at) = at else { continue };
                let typed = &d.fields[i];
                let active = d.field == i;
                let text = if typed.is_empty() { crate::sketch_ops::fmt_num(value) } else if active { format!("{typed}|") } else { typed.clone() };
                let gn = painter.layout_no_wrap(format!("{name} "), FontId::proportional(10.0), theme::TEXT_DIM);
                let gv = painter.layout_no_wrap(text, FontId::proportional(theme::FONT_MD), if typed.is_empty() { theme::TEXT_DIM } else { Color32::WHITE });
                let size = vec2(gn.size().x + gv.size().x + 12.0, gv.size().y.max(gn.size().y) + 6.0);
                let r = Rect::from_center_size(at, size);
                painter.rect_filled(r, 4.0, Color32::from_rgba_unmultiplied(0x18, 0x18, 0x1C, 235));
                painter.rect_stroke(r, 4.0, Stroke::new(if active { 1.5 } else { 1.0 }, if active { theme::ACCENT } else { Color32::from_white_alpha(50) }), egui::StrokeKind::Inside);
                let y = r.center().y;
                painter.galley(pos2(r.left() + 6.0, y - gn.size().y * 0.5), gn.clone(), theme::TEXT_DIM);
                painter.galley(pos2(r.left() + 6.0 + gn.size().x, y - gv.size().y * 0.5), gv, Color32::WHITE);
            }
            if let Some(p) = pointer {
                let many = app.tool == Tool::SketchRect;
                label(p, format!("Type a size (vox, m, cm){} · click or Enter places · Esc cancels", if many { " · Tab: next side" } else { "" }));
            }
        }
    }
    // Handles of the selected shapes, and dimensions.
    if app.tool.is_sketch() {
        if let Some(sk) = app.sketch.active.and_then(|id| app.doc.sketch(id)) {
            let hover_h = app.sketch.hover.and_then(|(i, h)| h.map(|h| (i, h)));
            let dragging = match &app.drag {
                Drag::ShapeEdit { handle, .. } => *handle,
                _ => None,
            };
            // Handles of the selected shapes, and of the hovered one (so its
            // points can be picked without selecting it first).
            let hovered = app.sketch.hover.map(|h| h.0).filter(|i| !app.sketch.selected.contains(i));
            for i in hovered.into_iter() {
                let Some(s) = sk.shapes.get(i) else { continue };
                for (h, at) in s.handles() {
                    let Some(q) = app.project(sk.plane.to_world(at)) else { continue };
                    let hot = hover_h == Some((i, h));
                    let size = if hot { 9.0 } else { 5.0 };
                    painter.rect_filled(Rect::from_center_size(q, vec2(size, size)), 1.5, if hot { theme::ACCENT } else { Color32::from_white_alpha(150) });
                }
            }
            for &i in &app.sketch.selected {
                let Some(s) = sk.shapes.get(i) else { continue };
                for (h, at) in s.handles() {
                    let Some(q) = app.project(sk.plane.to_world(at)) else { continue };
                    let hot = hover_h == Some((i, h)) || dragging == Some((i, h));
                    let mid = matches!(h, crate::sketch::Handle::Mid(_) | crate::sketch::Handle::Edge(_));
                    let size = if hot { 9.0 } else if mid { 5.0 } else { 7.0 };
                    let r = Rect::from_center_size(q, vec2(size, size));
                    if mid && !hot {
                        painter.circle(q, size * 0.5, theme::ACCENT, Stroke::new(1.0, Color32::from_black_alpha(160)));
                    } else {
                        painter.rect_filled(r, 1.5, if hot { theme::ACCENT } else { Color32::WHITE });
                        painter.rect_stroke(r, 1.5, Stroke::new(1.0, Color32::from_black_alpha(180)), egui::StrokeKind::Outside);
                    }
                }
                // Size label next to the shape.
                let (lo, hi) = s.bounds();
                if let Some(q) = app.project(sk.plane.to_world(DVec2::new(hi.x, hi.y))) {
                    let d = hi - lo;
                    let text = match s {
                        Shape::Circle { r, .. } => format!("Ø {}", app.doc.fmt_len(r * 2.0)),
                        _ => format!("{} × {}", app.doc.fmt_len(d.x), app.doc.fmt_len(d.y)),
                    };
                    label(q, text);
                }
            }
        }
    }
    if app.tool.is_sketch() {
        constraint_overlay(app, ui, rect);
    }
    // Voxel selection box.
    if let (Drag::BoxSelect { start, mode }, Some(p)) = (&app.drag, pointer) {
        let r = Rect::from_two_pos(*start, rect.clamp(p));
        let col = match mode {
            crate::voxel_select::SelMode::Remove => Color32::from_rgb(255, 110, 110),
            _ => theme::ACCENT,
        };
        painter.rect_filled(r, 0.0, col.gamma_multiply(0.12));
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
        let hint = match mode {
            crate::voxel_select::SelMode::Add => "+",
            crate::voxel_select::SelMode::Remove => "−",
            _ => "",
        };
        // What's inside, beside the pointer (worked out again only when
        // the box or the view changes).
        let key = (r, app.camera, app.ui.xray);
        let fresh = app.ui.box_info.as_ref().is_some_and(|(r0, c0, x0, _)| (*r0, *c0, *x0) == key);
        if !fresh && r.width().max(r.height()) >= 4.0 {
            let text = if app.select_voxels {
                let cells = app.box_pick(r);
                app.describe_voxels(&cells)
            } else {
                let n = app.box_pick_objects(r).len();
                format!("{n} object{}", if n == 1 { "" } else { "s" })
            };
            app.ui.box_info = Some((r, app.camera, app.ui.xray, text));
        }
        if let Some((_, _, _, text)) = app.ui.box_info.as_ref().filter(|_| r.width().max(r.height()) >= 4.0) {
            label(p, format!("{hint}{}{text}", if hint.is_empty() { "" } else { " " }));
        }
    } else {
        app.ui.box_info = None;
    }
    // Build Up layer count.
    if let (Drag::BuildUp { layers, region, .. }, Some(p)) = (&app.drag, pointer) {
        let what = if *layers > 0 { format!("+{layers} layer{}", if *layers == 1 { "" } else { "s" }) } else { format!("−{} layer{}", -layers, if *layers == -1 { "" } else { "s" }) };
        label(p, format!("{what} · {} faces", region.len()));
    }
    // Quick Sketch: the rectangle on its face (and its top while raising).
    if let Drag::Quick(q) = &app.drag {
        let (lo, hi) = q.bounds();
        let a = q.axis();
        let col = app.primary.to_color32(1.0);
        let ring = |level: f32| -> Vec<Pos2> {
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            let corner = |cu: i32, cv: i32| {
                let mut w = Vec3::ZERO;
                w[a] = level;
                w[u] = cu as f32;
                w[v] = cv as f32;
                w
            };
            [corner(lo[u], lo[v]), corner(hi[u] + 1, lo[v]), corner(hi[u] + 1, hi[v] + 1), corner(lo[u], hi[v] + 1)].into_iter().filter_map(|w| app.project(w)).collect()
        };
        let base = ring(q.face());
        if base.len() == 4 {
            if q.stage == crate::quick_sketch::Stage::Rect {
                painter.add(egui::Shape::convex_polygon(base.clone(), col.gamma_multiply(0.35), Stroke::NONE));
            }
            painter.add(egui::Shape::closed_line(base.clone(), Stroke::new(3.0, Color32::from_black_alpha(160))));
            painter.add(egui::Shape::closed_line(base, Stroke::new(1.5, theme::ACCENT)));
        }
        if q.stage == crate::quick_sketch::Stage::Height {
            // Painting goes in from the surface; building out of it.
            let top = if q.paint { ring(q.face() - q.normal()[a] as f32 * q.layers as f32) } else { ring(q.face() + q.normal()[a] as f32 * q.layers as f32) };
            if top.len() == 4 {
                painter.add(egui::Shape::dashed_line(&[top.clone(), vec![top[0]]].concat(), Stroke::new(1.5, theme::ACCENT), 4.0, 3.0));
            }
        }
        if let Some(p) = pointer {
            label(p, q.label());
        }
    } else if app.tool == Tool::QuickSketch && matches!(app.drag, Drag::None) {
        // Where the first corner would go.
        if let Some(h) = app.hover.filter(|_| pointer.is_some()) {
            let (cell, n) = if h.hit.plane.is_some() { (h.hit.cell - h.hit.normal, h.hit.normal) } else { (h.hit.cell, h.hit.normal) };
            let a = axis_of(n);
            let level = (cell[a] + if n[a] > 0 { 1 } else { 0 }) as f32;
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            let pts: Vec<Pos2> = [(0, 0), (1, 0), (1, 1), (0, 1)]
                .into_iter()
                .filter_map(|(du, dv)| {
                    let mut w = Vec3::ZERO;
                    w[a] = level;
                    w[u] = (cell[u] + du) as f32;
                    w[v] = (cell[v] + dv) as f32;
                    app.project(w)
                })
                .collect();
            if pts.len() == 4 {
                painter.add(egui::Shape::closed_line(pts, Stroke::new(1.5, theme::ACCENT)));
            }
        }
    }
    // Custom origins of the selected objects.
    for o in app.doc.objects.iter().filter(|o| o.visible && app.selected.contains(&o.id)) {
        let Some(q) = o.world_pivot().and_then(|p| app.project(p)) else { continue };
        let col = Color32::from_rgb(0xff, 0xb0, 0x40);
        painter.circle_stroke(q, 7.0, Stroke::new(3.0, Color32::from_black_alpha(160)));
        painter.circle_stroke(q, 7.0, Stroke::new(1.5, col));
        for d in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
            painter.line_segment([q - d * 11.0, q - d * 3.0], Stroke::new(1.5, col));
            painter.line_segment([q + d * 3.0, q + d * 11.0], Stroke::new(1.5, col));
        }
        painter.circle_filled(q, 2.0, col);
    }
    // The move gizmo, and the grab readout.
    app.draw_gizmo(&painter);
    if let (Some(text), Some(p)) = (app.grab_label().or(app.rotate_label()), pointer.or(Some(rect.center()))) {
        crate::grab::paint_label(&painter, p, text);
    }
    // Sketch origin: where the plane will go.
    if app.tool.is_sketch() {
        let has_plane = app.sketch_plane(None).is_some();
        let hover_pt = app.hover.map(|h| snap_point(h.point, app.sketch.snap));
        if !has_plane {
            if let Some(p) = hover_pt.and_then(|w| app.project(w)) {
                painter.circle(p, 4.0, Color32::WHITE, Stroke::new(1.5, Color32::from_black_alpha(160)));
            }
        }
        if let Some(a) = app.sketch.anchor.and_then(|w| app.project(w)) {
            painter.circle(a, 6.0, Color32::from_rgb(0xFF, 0xB0, 0x20), Stroke::new(2.0, Color32::from_black_alpha(170)));
            if !has_plane {
                // Key chips: X Y Z in the axis colours.
                let mut x = a.x + 14.0;
                for (k, c) in crate::axes::ORDER.iter().map(|a| (crate::axes::name(*a), crate::axes::color(*a))) {
                    let r = Rect::from_min_size(pos2(x, a.y - 9.0), vec2(18.0, 18.0));
                    painter.rect_filled(r, 4.0, c);
                    painter.text(r.center(), Align2::CENTER_CENTER, k, FontId::proportional(11.0), Color32::from_rgb(0x10, 0x10, 0x10));
                    x += 22.0;
                }
                let g = painter.layout_no_wrap("choose the sketch plane".into(), font.clone(), theme::TEXT);
                let r = Rect::from_min_size(pos2(x + 2.0, a.y - g.size().y / 2.0 - 3.0), g.size() + vec2(10.0, 6.0));
                painter.rect_filled(r, 4.0, Color32::from_black_alpha(190));
                painter.galley(r.min + vec2(5.0, 3.0), g, theme::TEXT);
            }
        }
    }
    // Extrude knob and depth.
    if app.tool == Tool::Extrude {
        let ex = app.extrude;
        let under = extrude_handle_at(app);
        for (back, tip, _) in extrude_handles(app) {
            let dragging = matches!(app.drag, Drag::Extrude { back: b, .. } if b == back);
            let hot = dragging || (matches!(app.drag, Drag::None) && under == Some(back));
            painter.circle(tip, if hot { 7.0 } else { 6.0 }, if hot { Color32::WHITE } else { theme::ACCENT }, Stroke::new(1.5, Color32::from_black_alpha(160)));
            let d = if back && ex.sides == crate::sketch::Sides::Two { ex.depth2 } else { ex.depth };
            let text = format!("{} ({} vox)", app.doc.fmt_len(d.abs() as f64), d.abs());
            label(tip, if back { text } else { format!("{} {text}", ex.mode.label()) });
        }
    }
    // Shift with Paint: the straight line a click would paint.
    if app.tool == Tool::Paint && matches!(app.drag, Drag::None) && ui.input(|i| i.modifiers.shift && !i.modifiers.alt) {
        if let (Some(a), Some(b)) = (paint_line_start(app), app.ui.pointer) {
            let col = app.primary.to_color32(1.0);
            painter.line_segment([a, b], Stroke::new(1.0, col.gamma_multiply(0.5)));
            painter.circle_filled(a, 3.0, col);
        }
    }
    // Brush cell readout while building.
    if let (Drag::Stroke(s), Some(p)) = (&app.drag, pointer) {
        if s.changed > 0 && app.tool == Tool::Build {
            let _ = p;
        }
    }
    // Empty document hint.
    if app.tool == Tool::Build && app.doc.sketches.is_empty() && app.doc.objects.iter().all(|o| o.vol.is_empty()) && matches!(app.drag, Drag::None) {
        let t = "Click on the grid to place voxels · Sketch tools draw profiles to extrude";
        painter.text(rect.center_bottom() - vec2(0.0, 28.0), Align2::CENTER_CENTER, t, FontId::proportional(theme::FONT_MD), theme::TEXT_DIM);
    }
    // View mode.
    let mode = format!("{} · {} vox/m{}", if app.camera.ortho { "Orthographic" } else { "Perspective" }, app.doc.vpm, if app.ui.xray { " · X-ray (Z)" } else { "" });
    painter.text(rect.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, mode, font.clone(), theme::TEXT_DIM);
}

// ---------------------------------------------------------------------------
// Constraints: glyphs, dimensions, picked points
// ---------------------------------------------------------------------------

/// Screen directions of the sketch plane's axes at sketch point `at`
/// (points per sketch unit).
fn plane_dirs(app: &App, plane: SketchPlane, at: DVec2) -> Option<(egui::Vec2, egui::Vec2)> {
    let o = app.project(plane.to_world(at))?;
    let u = app.project(plane.to_world(at + DVec2::X))? - o;
    let v = app.project(plane.to_world(at + DVec2::Y))? - o;
    Some((u, v))
}

/// Draw a constraint symbol centred in `r`. `along` is the screen direction
/// of an Align constraint's line.
pub fn paint_glyph(p: &egui::Painter, r: Rect, kind: crate::constraints::Kind, col: Color32, along: Option<egui::Vec2>) {
    use crate::constraints::Kind;
    let c = r.center();
    let s = r.width().min(r.height()) * 0.5;
    let st = Stroke::new((s * 0.16).max(1.2), col);
    match kind {
        Kind::Lock => {
            p.text(c, Align2::CENTER_CENTER, egui_phosphor::regular::LOCK_SIMPLE, FontId::proportional(s * 1.3), col);
        }
        Kind::Coincident => {
            p.circle_stroke(c, s * 0.55, st);
            p.circle_filled(c, s * 0.22, col);
        }
        Kind::Concentric => {
            p.circle_stroke(c, s * 0.35, st);
            p.circle_stroke(c, s * 0.75, st);
        }
        Kind::Align => {
            let d = along.and_then(|d| (d.length() > 1e-3).then(|| d.normalized())).unwrap_or(vec2(1.0, 0.0));
            let n = d.rot90();
            p.line_segment([c - d * s * 0.75, c + d * s * 0.75], st);
            for e in [c - d * s * 0.75, c + d * s * 0.75] {
                p.line_segment([e - n * s * 0.3, e + n * s * 0.3], st);
            }
        }
        Kind::Dimension => {
            p.text(c, Align2::CENTER_CENTER, egui_phosphor::regular::RULER, FontId::proportional(s * 1.3), col);
        }
        Kind::Equal => {
            for dy in [-0.25, 0.25] {
                p.line_segment([c + vec2(-s * 0.6, dy * s), c + vec2(s * 0.6, dy * s)], st);
            }
        }
        Kind::Parallel => {
            for dx in [-0.25, 0.25] {
                p.line_segment([c + vec2(dx * s - s * 0.25, s * 0.6), c + vec2(dx * s + s * 0.25, -s * 0.6)], st);
            }
        }
        Kind::Perpendicular => {
            p.line_segment([c + vec2(-s * 0.6, s * 0.55), c + vec2(s * 0.6, s * 0.55)], st);
            p.line_segment([c + vec2(0.0, s * 0.55), c + vec2(0.0, -s * 0.65)], st);
        }
        Kind::Tangent => {
            p.circle_stroke(c + vec2(0.0, s * 0.15), s * 0.45, st);
            p.line_segment([c + vec2(-s * 0.8, -s * 0.3), c + vec2(s * 0.8, -s * 0.3)], st);
        }
        Kind::Symmetric => {
            p.line_segment([c + vec2(0.0, -s * 0.8), c + vec2(0.0, s * 0.8)], Stroke::new(st.width * 0.7, col));
            for sx in [-1.0, 1.0] {
                let tip = c + vec2(sx * s * 0.8, 0.0);
                p.line_segment([c + vec2(sx * s * 0.2, 0.0), tip], st);
                p.line_segment([tip, tip + vec2(-sx * s * 0.3, -s * 0.3)], st);
                p.line_segment([tip, tip + vec2(-sx * s * 0.3, s * 0.3)], st);
            }
        }
        Kind::Collinear => {
            p.line_segment([c + vec2(-s * 0.85, s * 0.45), c + vec2(-s * 0.1, 0.0)], st);
            p.line_segment([c + vec2(s * 0.1, -s * 0.12), c + vec2(s * 0.85, -s * 0.57)], st);
        }
        Kind::Midpoint => {
            p.line_segment([c + vec2(-s * 0.7, s * 0.3), c + vec2(s * 0.7, s * 0.3)], st);
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -s * 0.45), c + vec2(s * 0.35, s * 0.15), c + vec2(-s * 0.35, s * 0.15)], col, Stroke::NONE));
        }
    }
}

/// Constraint glyphs, dimensions, picked points and the dimension editor.
fn constraint_overlay(app: &mut App, ui: &Ui, rect: Rect) {
    use crate::constraints::{self as cs, Constraint, Elem, Kind};
    let Some(sk) = app.active_sketch().cloned() else {
        app.sketch.glyphs.clear();
        return;
    };
    let painter = ui.painter_at(rect);
    let plane = sk.plane;
    let proj = |p: DVec2| app.project(plane.to_world(p));
    let pos = |r: cs::PointRef| cs::point_at(&sk.shapes, r);
    let mut glyphs: Vec<(usize, Rect)> = Vec::new();
    // Glyphs stack sideways when several share a spot.
    let mut stack: HashMap<(i32, i32), i32> = HashMap::new();
    let mut slot = |q: Pos2| -> Pos2 {
        let k = ((q.x / 6.0).round() as i32, (q.y / 6.0).round() as i32);
        let n = stack.entry(k).or_insert(0);
        *n += 1;
        q + vec2(12.0 + 19.0 * (*n - 1) as f32, -13.0)
    };
    let font = FontId::proportional(theme::FONT_SM);
    for (ci, c) in sk.constraints.iter().enumerate() {
        let hot = app.sketch.con_hover == Some(ci) || app.sketch.con_sel == Some(ci);
        let col = if app.sketch.con_sel == Some(ci) { Color32::WHITE } else if hot { Color32::from_rgb(0xE0, 0xF0, 0xFF) } else { CONSTRAINT };
        let kind = c.kind();
        if kind == Kind::Dimension {
            // Dimension line: the measured points pushed out to one side.
            let (path, text): (Vec<DVec2>, String) = match *c {
                Constraint::Diameter { shape, d } => {
                    let Some(Shape::Circle { c: ctr, r }) = sk.shapes.get(shape) else { continue };
                    let dir = DVec2::new(1.0, 1.0).normalize();
                    (vec![*ctr - dir * *r, *ctr + dir * *r], format!("Ø {}", crate::sketch_ops::fmt_num(d)))
                }
                Constraint::LineDistance { p, e, d } => {
                    // From the point straight to the line.
                    let (Some(pp), Some((l0, l1))) = (pos(p), cs::edge_at(&sk.shapes, e)) else { continue };
                    let dir = (l1 - l0).normalize_or_zero();
                    let foot = l0 + dir * (pp - l0).dot(dir);
                    // Extend the line to the foot when it falls outside.
                    let t = (foot - l0).dot(dir);
                    let len = (l1 - l0).length();
                    if e.shape != cs::ORIGIN && (t < 0.0 || t > len) {
                        let near = if t < 0.0 { l0 } else { l1 };
                        if let (Some(a), Some(b)) = (proj(near), proj(foot)) {
                            painter.line_segment([a, b], Stroke::new(1.0, col.gamma_multiply(0.45)));
                        }
                    }
                    (vec![foot, pp], crate::sketch_ops::fmt_num(d.abs()))
                }
                Constraint::Angle { a, b, deg } => {
                    let (Some((a0, a1)), Some((b0, b1))) = (cs::edge_at(&sk.shapes, a), cs::edge_at(&sk.shapes, b)) else { continue };
                    let (da, db) = (a1 - a0, b1 - b0);
                    let den = da.perp_dot(db);
                    // Where the lines cross (else between the edges).
                    let x = if den.abs() > 1e-9 { a0 + da * ((b0 - a0).perp_dot(db) / den) } else { (a0 + a1 + b0 + b1) * 0.25 };
                    let Some((du, dv)) = plane_dirs(app, plane, x) else { continue };
                    let unit = ((du.length() + dv.length()) * 0.5).max(1e-3) as f64;
                    // Arms point from the crossing towards each edge.
                    let arm = |p0: DVec2, p1: DVec2, d: DVec2| if ((p0 + p1) * 0.5 - x).dot(d) < 0.0 { -d } else { d };
                    let (ua, ub) = (arm(a0, a1, da).normalize_or_zero(), arm(b0, b1, db).normalize_or_zero());
                    let r = 36.0 / unit;
                    let (t0, mut t1) = (ua.y.atan2(ua.x), ub.y.atan2(ub.x));
                    while t1 - t0 > std::f64::consts::PI {
                        t1 -= std::f64::consts::TAU;
                    }
                    while t1 - t0 < -std::f64::consts::PI {
                        t1 += std::f64::consts::TAU;
                    }
                    let path = (0..=16).map(|k| {
                        let t = t0 + (t1 - t0) * k as f64 / 16.0;
                        x + DVec2::new(t.cos(), t.sin()) * r
                    }).collect();
                    (path, format!("{}°", crate::sketch_ops::fmt_num(deg.abs())))
                }
                Constraint::Distance { a, b, d } | Constraint::DistU { a, b, d } | Constraint::DistV { a, b, d } => {
                    let (Some(pa), Some(pb)) = (pos(a), pos(b)) else { continue };
                    // Side away from the shapes' middle.
                    let mids: Vec<DVec2> = c.shapes().iter().filter_map(|i| sk.shapes.get(*i)).map(|s| {
                        let (lo, hi) = s.bounds();
                        (lo + hi) * 0.5
                    }).collect();
                    let centre = mids.iter().fold(DVec2::ZERO, |acc, p| acc + *p) / mids.len().max(1) as f64;
                    let Some((du, dv)) = plane_dirs(app, plane, (pa + pb) * 0.5) else { continue };
                    let unit = ((du.length() + dv.length()) * 0.5).max(1e-3) as f64;
                    let gap = 22.0 / unit;
                    let (ea, eb) = match c {
                        Constraint::DistU { .. } => {
                            let below = centre.y >= (pa.y + pb.y) * 0.5;
                            let lvl = if below { pa.y.min(pb.y) - gap } else { pa.y.max(pb.y) + gap };
                            (DVec2::new(pa.x, lvl), DVec2::new(pb.x, lvl))
                        }
                        Constraint::DistV { .. } => {
                            let left = centre.x >= (pa.x + pb.x) * 0.5;
                            let lvl = if left { pa.x.min(pb.x) - gap } else { pa.x.max(pb.x) + gap };
                            (DVec2::new(lvl, pa.y), DVec2::new(lvl, pb.y))
                        }
                        _ => {
                            let dir = (pb - pa).normalize_or_zero();
                            let mut n = dir.perp();
                            if (centre - (pa + pb) * 0.5).dot(n) > 0.0 {
                                n = -n;
                            }
                            (pa + n * gap, pb + n * gap)
                        }
                    };
                    // Extension lines.
                    for (p, e) in [(pa, ea), (pb, eb)] {
                        if let (Some(p), Some(e)) = (proj(p), proj(e)) {
                            let d = (e - p).normalized();
                            painter.line_segment([p + d * 3.0, e + d * 4.0], Stroke::new(1.0, col.gamma_multiply(0.6)));
                        }
                    }
                    (vec![ea, eb], crate::sketch_ops::fmt_num(d.abs()))
                }
                _ => continue,
            };
            let Some(sp) = path.iter().map(|p| proj(*p)).collect::<Option<Vec<Pos2>>>() else { continue };
            if sp.len() < 2 {
                continue;
            }
            painter.add(egui::Shape::line(sp.clone(), Stroke::new(if hot { 1.8 } else { 1.2 }, col)));
            // Arrowheads.
            let (pa, pb) = (sp[0], sp[sp.len() - 1]);
            for (tip, from) in [(pa, sp[1]), (pb, sp[sp.len() - 2])] {
                let dir = (tip - from).normalized();
                let n = dir.rot90();
                painter.add(egui::Shape::convex_polygon(vec![tip, tip - dir * 7.0 + n * 3.0, tip - dir * 7.0 - n * 3.0], col, Stroke::NONE));
            }
            let text = if hot && !c.is_angle() { format!("{text} vox · {}", app.doc.fmt_len(c.value().unwrap_or(0.0))) } else { text };
            let g = painter.layout_no_wrap(text, font.clone(), if app.sketch.con_sel == Some(ci) { Color32::BLACK } else { theme::TEXT });
            let at = if sp.len() == 2 { pa + (pb - pa) * 0.5 } else { sp[sp.len() / 2] };
            let r = Rect::from_center_size(at, g.size() + vec2(10.0, 5.0));
            painter.rect_filled(r, 4.0, if app.sketch.con_sel == Some(ci) { Color32::WHITE } else { Color32::from_rgba_unmultiplied(0x14, 0x22, 0x30, 235) });
            painter.rect_stroke(r, 4.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
            let text_col = if app.sketch.con_sel == Some(ci) { Color32::BLACK } else { theme::TEXT };
            painter.galley(r.center() - g.size() * 0.5, g, text_col);
            glyphs.push((ci, r));
            continue;
        }
        // Symbol chips next to the points / edges involved.
        let mut anchors: Vec<DVec2> = Vec::new();
        for e in c.elems() {
            match e {
                Elem::Point(p) => anchors.extend(pos(p)),
                Elem::Edge(r) if r.shape == cs::ORIGIN => {
                    // Beside the point on the axis rather than at the origin.
                    if let Some(q) = c.elems().iter().find_map(|e| if let Elem::Point(p) = e { pos(*p) } else { None }) {
                        anchors.push(if r.edge == 0 { DVec2::new(q.x, 0.0) } else { DVec2::new(0.0, q.y) });
                    }
                }
                Elem::Edge(r) => anchors.extend(cs::edge_at(&sk.shapes, r).map(|(a, b)| (a + b) * 0.5)),
                Elem::Curve(i) => {
                    if let Some(Shape::Circle { c, r }) = sk.shapes.get(i) {
                        anchors.push(*c + DVec2::new(0.0, *r));
                    }
                }
            }
        }
        match *c {
            // One chip for coincident points, at the middle for an aligned pair.
            Constraint::Coincident { .. } => anchors.truncate(1),
            Constraint::AlongU { .. } | Constraint::AlongV { .. } => {
                if anchors.len() == 2 {
                    anchors = vec![(anchors[0] + anchors[1]) * 0.5];
                }
            }
            // One chip where the point meets the line / circle.
            Constraint::Midpoint { .. } | Constraint::PointOnLine { .. } | Constraint::PointOnCircle { .. } => anchors.truncate(1),
            Constraint::TangentLine { e, c: ci2 } => {
                // At the touching point.
                if let (Some((l0, l1)), Some(Shape::Circle { c, .. })) = (cs::edge_at(&sk.shapes, e), sk.shapes.get(ci2)) {
                    let dir = (l1 - l0).normalize_or_zero();
                    anchors = vec![l0 + dir * (*c - l0).dot(dir)];
                }
            }
            Constraint::TangentCircles { a, b, .. } => {
                if let (Some(Shape::Circle { c: ca, r: ra }), Some(Shape::Circle { c: cb, .. })) = (sk.shapes.get(a), sk.shapes.get(b)) {
                    let mut d = (*cb - *ca).normalize_or_zero();
                    if d == DVec2::ZERO {
                        d = DVec2::X;
                    }
                    anchors = vec![*ca + d * *ra];
                }
            }
            Constraint::Symmetric { .. } => anchors.truncate(2),
            _ => {}
        }
        let along = match *c {
            Constraint::AlongU { a, .. } | Constraint::AlongV { a, .. } => pos(a).and_then(|p| plane_dirs(app, plane, p)).map(|(u, v)| if matches!(c, Constraint::AlongU { .. }) { u } else { v }),
            _ => None,
        };
        for a in anchors {
            let Some(q) = proj(a) else { continue };
            let r = Rect::from_center_size(slot(q), vec2(17.0, 17.0));
            painter.rect_filled(r, 4.0, if app.sketch.con_sel == Some(ci) { Color32::from_rgb(0x2A, 0x50, 0x80) } else { Color32::from_rgba_unmultiplied(0x14, 0x22, 0x30, 235) });
            painter.rect_stroke(r, 4.0, Stroke::new(1.0, col.gamma_multiply(if hot { 1.0 } else { 0.6 })), egui::StrokeKind::Inside);
            paint_glyph(&painter, r.shrink(2.0), kind, col, along);
            glyphs.push((ci, r));
        }
    }
    // The origin.
    if let Some(o) = proj(DVec2::ZERO) {
        let hot = app.sketch.hover_elem == Some(Elem::Point(cs::PointRef { shape: cs::ORIGIN, pt: cs::Pt::Center }));
        painter.circle(o, if hot { 6.0 } else { 4.5 }, if hot { HOVER_ELEM } else { Color32::from_rgb(0xFF, 0xB0, 0x20) }, Stroke::new(1.5, Color32::from_black_alpha(200)));
    }
    // Every point of the sketch, small (they can all be picked); the
    // hovered one big.
    if app.tool == Tool::SketchSelect || app.sketch.snap_to.is_some() {
        for (i, s) in sk.shapes.iter().enumerate() {
            for pt in cs::shape_points(s) {
                let Some(q) = cs::point(s, pt).and_then(|q| proj(q)) else { continue };
                let hot = app.sketch.hover_elem == Some(Elem::Point(cs::PointRef { shape: i, pt }));
                if hot {
                    painter.circle(q, 6.0, HOVER_ELEM, Stroke::new(1.5, Color32::from_black_alpha(200)));
                } else {
                    painter.circle_filled(q, 2.2, Color32::from_white_alpha(170));
                }
            }
        }
    }
    // The drawing cursor's snap: a coincident / on-line marker.
    if let (Some(e), Some(c)) = (app.sketch.snap_to, app.sketch.cursor.and_then(|c| proj(c))) {
        let r = Rect::from_center_size(c + vec2(16.0, 14.0), vec2(16.0, 16.0));
        painter.rect_filled(r, 4.0, Color32::from_rgba_unmultiplied(0x14, 0x22, 0x30, 235));
        paint_glyph(&painter, r.shrink(2.0), if matches!(e, Elem::Point(_)) { Kind::Coincident } else { Kind::Tangent }, HOVER_ELEM, None);
    }
    // Picked points, and the points of the hovered / selected constraint.
    let mut pts: Vec<(DVec2, Color32)> = app.sketch.elems.iter().filter_map(|e| if let Elem::Point(p) = e { pos(*p).map(|q| (q, PICK)) } else { None }).collect();
    for ci in [app.sketch.con_sel, app.sketch.con_hover].into_iter().flatten() {
        if let Some(c) = sk.constraints.get(ci) {
            pts.extend(c.elems().into_iter().filter_map(|e| if let Elem::Point(p) = e { pos(p).map(|q| (q, Color32::WHITE)) } else { None }));
        }
    }
    for (p, col) in pts {
        if let Some(q) = proj(p) {
            painter.circle(q, 5.5, col, Stroke::new(1.5, Color32::from_black_alpha(200)));
        }
    }
    app.sketch.glyphs = glyphs;
    dimension_editor(app, ui);
}

/// The text field for typing a dimension, over its label.
fn dimension_editor(app: &mut App, ui: &Ui) {
    let Some((ci, mut text, first)) = app.sketch.dim_edit.clone() else { return };
    let Some(r) = app.sketch.glyphs.iter().find(|(i, _)| *i == ci).map(|(_, r)| *r) else {
        app.sketch.dim_edit = None;
        return;
    };
    let mut close = false;
    let mut apply = false;
    let angle = app.active_sketch().and_then(|s| s.constraints.get(ci)).is_some_and(|c| c.is_angle());
    egui::Area::new(egui::Id::new("dim_edit")).order(egui::Order::Foreground).pivot(Align2::CENTER_CENTER).fixed_pos(r.center()).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(theme::BG_INPUT).stroke(Stroke::new(1.0, theme::ACCENT)).corner_radius(5).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.add(egui::TextEdit::singleline(&mut text).desired_width(64.0).font(FontId::proportional(theme::FONT_MD)));
                ui.label(egui::RichText::new(if angle { "degrees" } else { "vox · m · cm" }).size(10.0).color(theme::TEXT_FAINT));
                if first {
                    resp.request_focus();
                    // Select everything so typing replaces the value.
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                        st.store(ui.ctx(), resp.id);
                    }
                }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if resp.lost_focus() {
                    if enter {
                        apply = true;
                        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    }
                    close = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                    apply = false;
                }
            });
        });
    });
    if apply {
        let v = if angle { crate::ui::widgets::eval_expr(&text.replace('°', "").replace(',', ".")) } else { app.parse_length(&text) };
        match v {
            Some(v) => {
                app.set_dimension(ci, v);
            }
            None if angle => app.notify("Type an angle in degrees; + − × / work (90, 180/3)"),
            None => app.notify("Type a length: voxels, or with m / cm / mm; + − × / and brackets work (1m/3, 2m + 10cm)"),
        }
    }
    app.sketch.dim_edit = if close { None } else { Some((ci, text, false)) };
}

/// The banner while picking a surface for the Pixel mode.
/// While flying: the keys and the speed.
fn fly_hint(app: &App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    let text = format!("Flying · {:.1} m/s   W A S D move · Q / E down, up · Shift faster · Alt slower · scroll: speed", app.settings.fly_speed);
    let g = painter.layout_no_wrap(text, FontId::proportional(theme::FONT_SM), theme::TEXT);
    let r = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 24.0), g.size() + vec2(20.0, 10.0));
    painter.rect_filled(r, 6.0, Color32::from_black_alpha(190));
    painter.galley(r.min + vec2(10.0, 5.0), g, theme::TEXT);
}

fn surface_pick_banner(app: &mut App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    let text = "Click a flat surface or plane to paint it as pixels";
    let font = FontId::proportional(theme::FONT_MD);
    let g = painter.layout_no_wrap(text.into(), font, theme::TEXT);
    let pad = vec2(12.0, 7.0);
    let cancel_w = 64.0;
    let row = g.size().y + pad.y * 2.0;
    // Second row: a whole side of the object at once (a projection).
    let sides = [4usize, 5, 1, 0, 2, 3].map(|d| (d, crate::patch::side_name(d)));
    let btn_w = 54.0;
    let label = "or paint a whole side:";
    let lg = painter.layout_no_wrap(label.into(), FontId::proportional(theme::FONT_SM), theme::TEXT_DIM);
    let w = (g.size().x + pad.x * 2.0 + 20.0 + cancel_w).max(lg.size().x + pad.x * 2.0 + 8.0 + sides.len() as f32 * (btn_w + 4.0));
    let size = vec2(w, row + 30.0);
    let r = Rect::from_center_size(pos2(rect.center().x, rect.top() + 18.0 + size.y / 2.0), size);
    painter.rect_filled(r, 8.0, Color32::from_black_alpha(215));
    painter.rect_stroke(r, 8.0, Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.7)), egui::StrokeKind::Inside);
    let top = Rect::from_min_size(r.min, vec2(r.width(), row));
    painter.text(top.left_center() + vec2(pad.x + 7.0, 0.0), egui::Align2::CENTER_CENTER, egui_phosphor::regular::CHECKERBOARD, FontId::proportional(14.0), theme::ACCENT);
    painter.galley(top.left_center() + vec2(pad.x + 20.0, -g.size().y / 2.0), g, theme::TEXT);
    let cr = Rect::from_min_size(pos2(r.right() - cancel_w - 6.0, r.top() + 5.0), vec2(cancel_w, row - 10.0));
    let resp = ui.interact(cr, ui.id().with("surface_pick_cancel"), Sense::click());
    painter.rect_filled(cr, 5.0, if resp.hovered() { theme::BG_ACTIVE } else { theme::BG_HOVER });
    painter.text(cr.center(), egui::Align2::CENTER_CENTER, "Cancel  Esc", FontId::proportional(theme::FONT_SM), theme::TEXT_DIM);
    if resp.clicked() {
        app.ui.surface_pick = false;
    }
    let y = r.top() + row + 12.0;
    painter.galley(pos2(r.left() + pad.x, y - lg.size().y / 2.0), lg.clone(), theme::TEXT_DIM);
    let mut x = r.left() + pad.x + lg.size().x + 8.0;
    let target = app.active_id().or_else(|| (app.doc.objects.len() == 1).then(|| app.doc.objects[0].id));
    for (dir, name) in sides {
        let br = Rect::from_min_size(pos2(x, y - 11.0), vec2(btn_w, 22.0));
        x += btn_w + 4.0;
        let resp = ui.interact(br, ui.id().with(("surface_pick_side", dir)), Sense::click());
        painter.rect_filled(br, 5.0, if resp.hovered() { theme::BG_ACTIVE } else { theme::BG_HOVER });
        painter.text(br.center(), egui::Align2::CENTER_CENTER, name, FontId::proportional(theme::FONT_SM), if target.is_some() { theme::TEXT } else { theme::TEXT_FAINT });
        let resp = resp.on_hover_text(match target {
            Some(_) => format!("Paint the selected object seen from the {} as one image: each pixel lands on the first face seen from there", name.to_lowercase()),
            None => "Select an object first".into(),
        });
        if resp.clicked() {
            if let Some(id) = target {
                app.enter_projection(id, dir);
            }
        }
    }
}

fn cursor_icon(app: &App, ui: &Ui, resp: &egui::Response) {
    if !resp.hovered() && matches!(app.drag, Drag::None) {
        return;
    }
    if app.ui.surface_pick && matches!(app.drag, Drag::None) {
        ui.ctx().set_cursor_icon(if app.hover.is_some_and(|p| p.obj.is_some()) { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        return;
    }
    let c = match (&app.drag, app.tool) {
        (Drag::Orbit, _) => egui::CursorIcon::AllScroll,
        (Drag::Pan, _) => egui::CursorIcon::Grabbing,
        (Drag::Grab(_), _) => egui::CursorIcon::Move,
        (Drag::Rotate(_), _) => egui::CursorIcon::Grabbing,
        (_, Tool::Select) if app.ui.gizmo_hover.is_some() => egui::CursorIcon::PointingHand,
        (Drag::BoxSelect { .. }, _) => egui::CursorIcon::Crosshair,
        (Drag::BuildUp { .. }, _) => egui::CursorIcon::ResizeVertical,
        (_, Tool::Select) if app.select_voxels => egui::CursorIcon::Crosshair,
        (_, Tool::Select) if app.ui.hover_ref.is_some() => egui::CursorIcon::Grab,
        (_, Tool::Orbit) => egui::CursorIcon::Grab,
        (_, Tool::Picker) => egui::CursorIcon::Crosshair,
        (_, t) if t.is_sketch() => egui::CursorIcon::Crosshair,
        _ => egui::CursorIcon::Default,
    };
    ui.ctx().set_cursor_icon(c);
}

// ---------------------------------------------------------------------------
// Navigation gizmo
// ---------------------------------------------------------------------------

fn gizmo_rect(rect: Rect) -> Rect {
    Rect::from_center_size(pos2(rect.right() - 58.0, rect.top() + 58.0), vec2(96.0, 96.0))
}

fn draw_gizmo(app: &mut App, ui: &Ui, r: Rect) {
    let painter = ui.painter_at(r.expand(4.0));
    let c = r.center();
    let hovered_area = ui.rect_contains_pointer(r);
    if hovered_area {
        painter.circle_filled(c, 46.0, Color32::from_white_alpha(10));
    }
    let cam = app.camera;
    let (right, up, back) = (cam.right(), cam.up(), cam.back());
    let len = 32.0;
    // Z up: display Y runs along the data's −Z (into the front view).
    let axes = [(Vec3::X, "X", crate::axes::color(0), ViewPreset::Right, ViewPreset::Left), (Vec3::NEG_Z, "Y", crate::axes::color(2), ViewPreset::Back, ViewPreset::Front), (Vec3::Y, "Z", crate::axes::color(1), ViewPreset::Top, ViewPreset::Bottom)];
    let mut items: Vec<(f32, Pos2, Color32, Option<&str>, ViewPreset, bool)> = Vec::new();
    for (a, name, col, pos_view, neg_view) in axes {
        for (s, view, positive) in [(1.0, pos_view, true), (-1.0, neg_view, false)] {
            let d = a * s;
            let p = c + vec2(d.dot(right), -d.dot(up)) * len;
            items.push((d.dot(back), p, col, positive.then_some(name), view, positive));
        }
    }
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let clicked = hovered_area && ui.input(|i| i.pointer.primary_clicked());
    let mut chosen = None;
    for (_, p, col, name, view, positive) in &items {
        if *positive {
            painter.line_segment([c, *p], Stroke::new(2.0, *col));
        }
        let rad = if *positive { 9.0 } else { 6.5 };
        let hot = pointer.is_some_and(|q| q.distance(*p) <= rad + 2.0);
        let fill = if *positive { *col } else { col.gamma_multiply(0.45) };
        painter.circle(*p, rad, fill, Stroke::new(if hot { 2.0 } else { 0.0 }, Color32::WHITE));
        if let Some(n) = name {
            painter.text(*p, Align2::CENTER_CENTER, *n, FontId::proportional(10.5), Color32::from_rgb(0x10, 0x10, 0x10));
        }
        if hot && clicked {
            chosen = Some(*view);
        }
    }
    if let Some(v) = chosen {
        app.view_preset(v);
    }
}

#[allow(dead_code)]
fn unused(_: HashMap<u8, u8>) {}
