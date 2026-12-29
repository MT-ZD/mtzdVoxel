//! Render Turnaround dialog: a live preview (scrub the angle), size and
//! timing, camera, lighting (studio or HDRI) and background (transparent,
//! colour or the HDRI), then a WebM rendered on a worker thread with a
//! progress bar.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use egui::{RichText, Ui, vec2};
use egui_phosphor::regular as icon;

use super::dialogs::{modal, modal_title};
use super::theme::{self, TEXT_DIM, TEXT_FAINT};
use super::widgets;
use crate::app::App;
use crate::turnaround::{Background, Env, Format, Options, Progress, Scene, Spin};

type Slot<T> = Arc<Mutex<Option<T>>>;

#[derive(Default)]
pub struct TurnaroundState {
    pub open: bool,
    opts: Options,
    /// The view the options were last seeded from (first open).
    seeded: bool,
    /// Preview angle (0..1 of the turn).
    scrub: f32,
    env: Option<(PathBuf, Arc<Env>)>,
    env_loading: Option<(PathBuf, Slot<Result<Env, String>>)>,
    env_error: Option<String>,
    /// Meshes for the preview, keyed by the document state.
    scene: Option<(u64, Arc<Scene>)>,
    preview: Option<egui::TextureHandle>,
    /// What the shown / pending preview was made from.
    preview_key: Option<String>,
    preview_job: Option<(String, Slot<Result<(Option<Arc<Scene>>, image::RgbaImage), String>>)>,
    preview_error: Option<String>,
    job: Option<(PathBuf, Arc<Progress>)>,
    last_dir: Option<PathBuf>,
    /// Render only the selected objects (else every visible one).
    selection_only: bool,
}

/// The selected objects that would show up in a render.
fn renderable_selection(app: &App) -> Vec<u64> {
    app.selected.iter().copied().filter(|id| app.doc.get(*id).is_some_and(|o| o.visible && !o.vol.is_empty())).collect()
}

/// Rendering just the selection (asked for, and something to render).
fn just_selection(app: &App) -> bool {
    app.ui.turnaround.selection_only && !renderable_selection(app).is_empty()
}

/// The document to render: all of it, or only the selected objects.
fn source_doc(app: &App) -> crate::document::Document {
    let mut doc = app.doc.clone();
    if just_selection(app) {
        let keep = renderable_selection(app);
        doc.objects.retain(|o| keep.contains(&o.id));
    }
    doc
}

/// Changes when what would be rendered changes.
fn source_key(app: &App) -> u64 {
    let mut k = crate::ui::export::doc_key(app);
    if just_selection(app) {
        for id in renderable_selection(app) {
            k = k.wrapping_mul(1_000_003) ^ id;
        }
        k ^= 0x5e1ec7;
    }
    k
}

impl TurnaroundState {
    /// Load an HDRI now (scripts; the dialog loads on a thread).
    pub fn set_env(&mut self, path: &std::path::Path, background: bool) -> Result<(), String> {
        let env = Env::load(path)?;
        self.env = Some((path.to_path_buf(), Arc::new(env)));
        self.opts.hdri_light = true;
        if background {
            self.opts.background = Background::Hdri;
        }
        Ok(())
    }
}

/// The preview's size: the output's aspect within 360×360.
fn preview_size(o: &Options) -> [u32; 2] {
    let [w, h] = o.size;
    let s = 360.0 / w.max(h) as f32;
    [((w as f32 * s) as u32 / 2 * 2).max(2), ((h as f32 * s) as u32 / 2 * 2).max(2)]
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.ui.turnaround.open {
        return;
    }
    let st = &mut app.ui.turnaround;
    if !st.seeded {
        // Start from the current view.
        st.opts.pitch = app.camera.pitch.to_degrees().clamp(-30.0, 80.0).round();
        st.opts.start_yaw = app.camera.yaw.to_degrees().round();
        st.opts.ortho = app.camera.ortho;
        st.seeded = true;
    }
    poll_env(app);
    poll_preview(app, ctx);
    let rendering = app.ui.turnaround.job.is_some();
    let mut close = false;
    let mut start = false;
    let r = modal("turnaround_dialog").show(ctx, |ui| {
        ui.set_width(780.0);
        modal_title(ui, icon::FILM_STRIP, "Render Turnaround");
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(372.0);
                preview(app, ui);
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(390.0);
                ui.add_enabled_ui(!rendering, |ui| settings(app, ui));
            });
        });
        ui.add_space(8.0);
        ui.separator();
        if let Some((path, p)) = &app.ui.turnaround.job {
            let (done, total) = (p.done.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed).max(1));
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).text(format!("Frame {done} of {total} → {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())));
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Stop").clicked() {
                        p.cancel.store(true, Ordering::Relaxed);
                    }
                });
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            let o = &app.ui.turnaround.opts;
            let n = o.frames();
            let alpha = if o.background == Background::Transparent { " · with alpha" } else { "" };
            let what = match o.format {
                Format::WebM => "WebM (VP9)",
                Format::WebP if o.quality >= 100 => "Animated WebP (lossless)",
                Format::WebP => "Animated WebP",
            };
            let objs = if just_selection(app) { format!(" · {} selected object{}", renderable_selection(app).len(), if renderable_selection(app).len() == 1 { "" } else { "s" }) } else { String::new() };
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}  {what} · {}×{} · {n} frames at {} fps{alpha}{objs}", icon::FILM_STRIP, o.size[0], o.size[1], o.fps)).size(theme::FONT_SM).color(TEXT_DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ok = o.format.available().is_ok() && (o.background != Background::Hdri || app.ui.turnaround.env.is_some());
                    if ui.add_enabled_ui(ok, |ui| widgets::primary_button(ui, &format!("{}  Render…", icon::FILM_STRIP))).inner.clicked() {
                        start = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            if let Err(e) = app.ui.turnaround.opts.format.available() {
                ui.label(RichText::new(e).size(theme::FONT_SM).color(theme::DANGER));
            }
        }
    });
    if r.should_close() && !rendering {
        close = true;
    }
    if start {
        start_render(app);
    }
    if close {
        app.ui.turnaround.open = false;
    }
    finish_job(app);
}

fn start_render(app: &mut App) {
    let format = app.ui.turnaround.opts.format;
    let name = format!("{}-turnaround.{}", app.doc_name(), format.ext());
    let mut dlg = rfd::FileDialog::new().add_filter(format.label(), &[format.ext()]).set_file_name(name);
    if let Some(dir) = app.ui.turnaround.last_dir.clone().or(app.file_path.as_ref().and_then(|p| p.parent().map(|p| p.to_path_buf()))) {
        dlg = dlg.set_directory(dir);
    }
    let Some(p) = dlg.save_file() else { return };
    let p = p.with_extension(format.ext());
    let doc = source_doc(app);
    let st = &mut app.ui.turnaround;
    st.last_dir = p.parent().map(|d| d.to_path_buf());
    let env = st.env.as_ref().map(|(_, e)| e.clone());
    let progress = crate::turnaround::spawn(doc, st.opts.clone(), env, p.clone());
    st.job = Some((p, progress));
}

fn finish_job(app: &mut App) {
    let done = app.ui.turnaround.job.as_ref().and_then(|(_, p)| p.result.lock().unwrap().take());
    if let Some(r) = done {
        app.ui.turnaround.job = None;
        match r {
            Ok(msg) => app.notify(msg),
            Err(e) if e == "Cancelled" => app.notify("Render stopped"),
            Err(e) => app.notify(format!("Render failed: {e}")),
        }
    }
}

fn poll_env(app: &mut App) {
    let st = &mut app.ui.turnaround;
    let Some((path, slot)) = &st.env_loading else { return };
    let Some(r) = slot.lock().unwrap().take() else { return };
    let path = path.clone();
    st.env_loading = None;
    match r {
        Ok(env) => {
            st.env = Some((path, Arc::new(env)));
            st.env_error = None;
        }
        Err(e) => st.env_error = Some(e),
    }
}

/// Everything the preview depends on.
fn preview_key(app: &App) -> String {
    let st = &app.ui.turnaround;
    let mut o = st.opts.clone();
    o.size = preview_size(&o);
    format!("{:?}|{}|{}|{:?}", o, st.scrub, source_key(app), st.env.as_ref().map(|(p, _)| p))
}

fn poll_preview(app: &mut App, ctx: &egui::Context) {
    let key = preview_key(app);
    let doc_key = source_key(app);
    let source = source_doc(app);
    let st = &mut app.ui.turnaround;
    if let Some((k, slot)) = &st.preview_job {
        let Some(r) = slot.lock().unwrap().take() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            return;
        };
        let k = k.clone();
        st.preview_job = None;
        match r {
            Ok((scene, img)) => {
                if let Some(s) = scene {
                    st.scene = Some((doc_key, s));
                }
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                match &mut st.preview {
                    Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                    None => st.preview = Some(ctx.load_texture("turnaround_preview", ci, egui::TextureOptions::LINEAR)),
                }
                st.preview_error = None;
            }
            Err(e) => st.preview_error = Some(e),
        }
        st.preview_key = Some(k);
    }
    if st.preview_key.as_deref() == Some(key.as_str()) || st.job.is_some() {
        return;
    }
    // A new preview on the worker.
    let mut opts = st.opts.clone();
    opts.size = preview_size(&opts);
    let frame = ((st.scrub * opts.frames() as f32) as usize).min(opts.frames() - 1);
    let env = st.env.as_ref().map(|(_, e)| e.clone());
    let scene = st.scene.as_ref().filter(|(k, _)| *k == doc_key).map(|(_, s)| s.clone());
    let doc = if scene.is_none() { Some(source) } else { None };
    let slot: Slot<_> = Arc::new(Mutex::new(None));
    let out = slot.clone();
    std::thread::spawn(move || {
        let r = (|| {
            let (scene, fresh) = match scene {
                Some(s) => (s, false),
                None => (Arc::new(Scene::new(doc.as_ref().unwrap())?), true),
            };
            let img = crate::turnaround::still(&scene, &opts, env.as_deref(), frame)?;
            Ok((fresh.then_some(scene), img))
        })();
        *out.lock().unwrap() = Some(r);
    });
    app.ui.turnaround.preview_job = Some((key, slot));
    ctx.request_repaint_after(std::time::Duration::from_millis(30));
}

fn preview(app: &mut App, ui: &mut Ui) {
    let st = &mut app.ui.turnaround;
    let (rect, _) = ui.allocate_exact_size(vec2(372.0, 372.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    // Checkerboard: shows what's transparent.
    let cell = 12.0;
    p.rect_filled(rect, 6.0, egui::Color32::from_gray(0x3a));
    let (nx, ny) = ((rect.width() / cell) as i32 + 1, (rect.height() / cell) as i32 + 1);
    for y in 0..ny {
        for x in 0..nx {
            if (x + y) % 2 == 0 {
                let r = egui::Rect::from_min_size(rect.min + vec2(x as f32 * cell, y as f32 * cell), vec2(cell, cell)).intersect(rect);
                p.rect_filled(r, 0.0, egui::Color32::from_gray(0x4a));
            }
        }
    }
    if let Some(t) = &st.preview {
        let s = t.size_vec2();
        let k = (rect.width() / s.x).min(rect.height() / s.y);
        let r = egui::Rect::from_center_size(rect.center(), s * k);
        p.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, egui::Color32::from_white_alpha(30)), egui::StrokeKind::Outside);
    }
    if let Some(e) = &st.preview_error {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::proportional(theme::FONT_SM), theme::DANGER);
    } else if st.preview_job.is_some() && st.preview.is_none() {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, "Rendering preview…", egui::FontId::proportional(theme::FONT_SM), TEXT_DIM);
    }
    ui.add_space(4.0);
    let mut deg = st.scrub * 360.0;
    if widgets::slider_row(ui, "Angle", &mut deg, 0.0..=359.0, "°") {
        st.scrub = (deg / 360.0).clamp(0.0, 0.999);
    }
    ui.label(RichText::new("Scrub through the turn to check the framing and light.").size(theme::FONT_SM).color(TEXT_FAINT));
}

fn settings(app: &mut App, ui: &mut Ui) {
    let visible = app.doc.objects.iter().filter(|o| o.visible && !o.vol.is_empty()).count();
    let sel = renderable_selection(app).len();
    let st = &mut app.ui.turnaround;
    if visible > 1 {
        ui.label(RichText::new("WHAT").size(10.5).strong().color(TEXT_DIM));
        widgets::prop_row(ui, "Render", |ui| {
            let mut v = st.selection_only && sel > 0;
            let label = format!("Selection ({sel})");
            ui.add_enabled_ui(sel > 0, |ui| {
                widgets::segmented_tips(
                    ui,
                    &mut v,
                    &[(false, &format!("Whole scene ({visible})"), "Every visible object"), (true, &label, "Only the selected objects, framed on their own")],
                    0.0,
                );
            });
            if sel > 0 {
                st.selection_only = v;
            }
        });
        if sel == 0 {
            ui.label(RichText::new("Select objects (Objects panel or the Select tool) to render just those.").size(theme::FONT_SM).color(TEXT_FAINT));
        }
        ui.add_space(6.0);
    }
    let o = &mut st.opts;
    ui.label(RichText::new("OUTPUT").size(10.5).strong().color(TEXT_DIM));
    widgets::prop_row(ui, "Format", |ui| {
        widgets::segmented_tips(
            ui,
            &mut o.format,
            &[
                (Format::WebM, "WebM", "VP9 video: small files; alpha plays in Chrome, Firefox and OBS"),
                (Format::WebP, "Animated WebP", "A looping image: shows anywhere images do (browsers, Discord, docs, image viewers), alpha included; quality 100 is lossless. Bigger than WebM"),
            ],
            0.0,
        );
    });
    widgets::prop_row(ui, "Size", |ui| {
        widgets::segmented(ui, &mut o.size, &[([512, 512], "512²"), ([1024, 1024], "1024²"), ([1280, 720], "720p"), ([1920, 1080], "1080p"), ([1080, 1920], "Vertical")]);
    });
    widgets::prop_row(ui, "Length", |ui| {
        widgets::segmented(ui, &mut o.seconds, &[(2.0, "2 s"), (4.0, "4 s"), (6.0, "6 s"), (8.0, "8 s"), (12.0, "12 s")]);
    });
    widgets::prop_row(ui, "Frame rate", |ui| {
        widgets::segmented(ui, &mut o.fps, &[(24, "24"), (30, "30"), (60, "60")]);
    });
    let mut q = o.quality as f32;
    if widgets::slider_row(ui, "Quality", &mut q, 10.0..=100.0, "") {
        o.quality = q.round() as u8;
    }
    ui.add_space(6.0);
    ui.label(RichText::new("CAMERA").size(10.5).strong().color(TEXT_DIM));
    widgets::prop_row(ui, "Spin around", |ui| {
        widgets::segmented_tips(
            ui,
            &mut o.spin,
            &[
                (Spin::CentreOfMass, "Centre of mass", "The average position of the voxels: lopsided models (an L shape, a chair with a tall back) turn smoothly instead of wobbling"),
                (Spin::Bounds, "Bounding box", "The middle of the box around the model"),
            ],
            0.0,
        );
    });
    let mut z = o.zoom * 100.0;
    if widgets::slider_row(ui, "Zoom", &mut z, 50.0..=300.0, "%") {
        o.zoom = (z / 5.0).round() * 5.0 / 100.0;
    }
    if o.zoom > 1.0 {
        ui.label(RichText::new("Above 100% parts of the model can leave the frame as it turns; scrub the angle to check.").size(theme::FONT_SM).color(TEXT_FAINT));
    }
    widgets::slider_row(ui, "Elevation", &mut o.pitch, -30.0..=80.0, "°");
    widgets::slider_row(ui, "Start angle", &mut o.start_yaw, -180.0..=180.0, "°");
    widgets::prop_row(ui, "Turn", |ui| {
        widgets::segmented(ui, &mut o.clockwise, &[(false, &format!("{}  Anticlockwise", icon::ARROW_COUNTER_CLOCKWISE)), (true, &format!("{}  Clockwise", icon::ARROW_CLOCKWISE))]);
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.ortho, "Orthographic");
        ui.checkbox(&mut o.edges, "Voxel edges");
    });
    ui.add_space(6.0);
    ui.label(RichText::new("LIGHT AND BACKGROUND").size(10.5).strong().color(TEXT_DIM));
    widgets::prop_row(ui, "HDRI", |ui| {
        let name = st.env.as_ref().map(|(p, _)| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let label = if st.env_loading.is_some() { "Loading…".to_string() } else { name.unwrap_or_else(|| "None".into()) };
        ui.label(RichText::new(label).color(if st.env.is_some() { theme::TEXT } else { TEXT_DIM }));
        if ui.button(format!("{}  Choose…", icon::FOLDER_OPEN)).clicked() {
            if let Some(p) = rfd::FileDialog::new().add_filter("HDR images", &["hdr", "exr"]).add_filter("Images", &["hdr", "exr", "png", "jpg", "jpeg"]).pick_file() {
                let slot: Slot<_> = Arc::new(Mutex::new(None));
                let out = slot.clone();
                let path = p.clone();
                std::thread::spawn(move || *out.lock().unwrap() = Some(Env::load(&path)));
                st.env_loading = Some((p, slot));
                st.env_error = None;
            }
        }
        if st.env.is_some() && widgets::tip(ui.button(icon::X), "Stop using the HDRI", None).clicked() {
            st.env = None;
            if o.background == Background::Hdri {
                o.background = Background::Transparent;
            }
        }
    });
    if let Some(e) = &st.env_error {
        ui.label(RichText::new(e).size(theme::FONT_SM).color(theme::DANGER));
    }
    let has_env = st.env.is_some();
    if !has_env && st.env_loading.is_none() {
        ui.label(RichText::new("An equirectangular .hdr or .exr (e.g. from Poly Haven) lights the model and can be the background.").size(theme::FONT_SM).color(TEXT_FAINT));
    }
    widgets::prop_row(ui, "Light", |ui| {
        ui.add_enabled_ui(has_env, |ui| {
            let mut v = o.hdri_light && has_env;
            widgets::segmented_tips(ui, &mut v, &[(false, "Studio", "The viewport's light"), (true, "HDRI", "Light from the HDRI, all around (diffuse)")], 0.0);
            if has_env {
                o.hdri_light = v;
            }
        });
    });
    if has_env {
        widgets::slider_row(ui, "HDRI turn", &mut o.hdri_rotation, -180.0..=180.0, "°");
        widgets::slider_row(ui, "Exposure", &mut o.exposure, -3.0..=3.0, " EV");
    }
    widgets::prop_row(ui, "Background", |ui| {
        let mut kind = match o.background {
            Background::Transparent => 0,
            Background::Colour(_) => 1,
            Background::Hdri => 2,
        };
        let opts: Vec<(i32, &str)> = if has_env { vec![(0, "Transparent"), (1, "Colour"), (2, "HDRI")] } else { vec![(0, "Transparent"), (1, "Colour")] };
        if widgets::segmented(ui, &mut kind, &opts) {
            o.background = match kind {
                0 => Background::Transparent,
                1 => Background::Colour([0x26, 0x26, 0x28]),
                _ => Background::Hdri,
            };
        }
        if let Background::Colour(c) = &mut o.background {
            let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
            if ui.color_edit_button_srgba(&mut col).changed() {
                *c = [col.r(), col.g(), col.b()];
            }
        }
    });
    if o.background == Background::Transparent {
        let t = match o.format {
            Format::WebM => "Transparent keeps an alpha channel (WebM VP9 with alpha: Chrome, Firefox, OBS, ffmpeg with libvpx).",
            Format::WebP => "Transparent keeps an alpha channel.",
        };
        ui.label(RichText::new(t).size(theme::FONT_SM).color(TEXT_FAINT));
    }
}
