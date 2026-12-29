//! Status bar: tool hint with live modifier-key hints, document size,
//! cursor position and colour, and toasts.

use egui::{Align2, Color32, CornerRadius, RichText, Sense, Stroke, Ui, vec2};

use super::theme::{self, ACCENT, TEXT_DIM, TEXT_FAINT};
use crate::app::{App, Tool};

/// Modifier hints for the current tool: (key, meaning).
fn modifier_hints(t: Tool) -> &'static [(&'static str, &'static str)] {
    match t {
        Tool::Select => &[("Shift", "add to selection"), (crate::commands::CTRL_NAME, "remove from selection")],
        Tool::Fill => &[("Shift", "contiguous ↔ every match"), ("Alt", "pick colour")],
        Tool::Build | Tool::Paint | Tool::Plane => &[("Alt", "pick colour")],
        _ => &[],
    }
}

fn pixel_hints(t: crate::pixel::Tool) -> &'static [(&'static str, &'static str)] {
    use crate::pixel::Tool;
    match t {
        Tool::Pencil | Tool::Eraser => &[("Shift", "line from the last point"), ("Alt", "pick colour")],
        Tool::Line => &[("Shift", "45° steps"), ("Alt", "pick colour")],
        Tool::Rect | Tool::Ellipse => &[("Shift", "square / circle"), ("Alt", "pick colour")],
        Tool::Fill => &[("Shift", "contiguous ↔ every match"), ("Alt", "pick colour")],
        _ => &[],
    }
}

fn key_chip(ui: &mut Ui, key: &str, text: &str, held: bool) {
    let font = egui::FontId::proportional(10.5);
    let g = ui.painter().layout_no_wrap(key.to_string(), font.clone(), Color32::WHITE);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 10.0, 16.0), Sense::hover());
    let (bg, fg) = if held { (ACCENT, Color32::WHITE) } else { (theme::BG_HOVER, TEXT_DIM) };
    ui.painter().rect_filled(rect, CornerRadius::same(3), bg);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, key, font, fg);
    ui.label(RichText::new(text).size(theme::FONT_SM).color(if held { theme::TEXT } else { TEXT_DIM }));
    ui.add_space(6.0);
}

/// Frame pacing for diagnosing slowdowns (shown with MTZD_PERF=1): the
/// time between frames (what you feel) and the CPU time of the last frame
/// (the app's own work), over the last 60 frames.
#[derive(Default)]
pub struct Perf {
    dts: std::collections::VecDeque<f32>,
    cpu: std::collections::VecDeque<f32>,
}

impl Perf {
    pub fn record(&mut self, dt: f32, cpu: Option<f32>) {
        for (q, v) in [(&mut self.dts, Some(dt)), (&mut self.cpu, cpu)] {
            if let Some(v) = v {
                if q.len() == 60 {
                    q.pop_front();
                }
                q.push_back(v * 1000.0);
            }
        }
    }

    fn text(&self) -> String {
        let avg = |q: &std::collections::VecDeque<f32>| q.iter().sum::<f32>() / q.len().max(1) as f32;
        let max = |q: &std::collections::VecDeque<f32>| q.iter().cloned().fold(0.0, f32::max);
        format!("frame {:.1} ms (max {:.0}) · cpu {:.1} ms (max {:.0})", avg(&self.dts), max(&self.dts), avg(&self.cpu), max(&self.cpu))
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::new().fill(theme::BG_HEADER).inner_margin(egui::Margin::symmetric(10, 0));
    egui::Panel::bottom("status").exact_size(theme::STATUSBAR_H).frame(frame).show(ui, |ui| {
        let full = ui.max_rect();
        ui.painter().hline(full.x_range(), full.top() + 0.5, Stroke::new(1.0, theme::SEPARATOR));
        let inner = full.shrink2(egui::vec2(10.0, 0.0));
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut right;
            ui.spacing_mut().item_spacing.x = 14.0;
            let mono = |s: String| RichText::new(s).size(theme::FONT_SM).color(TEXT_DIM);
            if let Some(p) = &app.perf {
                ui.label(RichText::new(p.text()).size(theme::FONT_SM).color(ACCENT))
                    .on_hover_text("Time between frames and the app's CPU time per frame, over the last 60 frames (MTZD_PERF)");
            }
            if !app.aseprite.is_empty() {
                let n = app.aseprite.len();
                let text = format!("{} Aseprite live{}", egui_phosphor::regular::LINK, if n > 1 { format!(" ×{n}") } else { String::new() });
                let r = ui.add(egui::Label::new(RichText::new(text).size(theme::FONT_SM).color(ACCENT)).sense(egui::Sense::click()));
                if r.on_hover_text("Saving in Aseprite updates the model. Click to stop").clicked() {
                    app.stop_aseprite(|_| true);
                }
            }
            ui.label(mono(format!("{} vox/m · {} voxels", app.doc.vpm, app.doc.voxel_count())));
            let (mesh, export) = app.tri_counts();
            let fmt = |n: usize| {
                let s = n.to_string();
                let mut out = String::new();
                for (i, ch) in s.chars().enumerate() {
                    if i > 0 && (s.len() - i) % 3 == 0 {
                        out.push(',');
                    }
                    out.push(ch);
                }
                out
            };
            let text = match export {
                Some(e) => format!("{} tris", fmt(e)),
                None => "… tris".to_string(),
            };
            ui.label(mono(text)).on_hover_text(format!("Triangles in a glTF export with the current export settings (faces merged). The viewport draws {} (two per visible voxel face).", fmt(mesh)));
            match app.hover {
                Some(h) => {
                    let c = if matches!(app.tool, Tool::Build) { h.hit.place_cell() } else { h.hit.cell };
                    let m = |v: i32| crate::document::fmt_meters(v as f64 / app.doc.vpm as f64);
                    let c = crate::axes::to_display(c);
                    ui.label(mono(format!("X {}  Y {}  Z {}   ({}, {}, {})", c.x, c.y, c.z, m(c.x), m(c.y), m(c.z))))
                }
                None => ui.label(RichText::new("X –  Y –  Z –").size(theme::FONT_SM).color(TEXT_FAINT)),
            };
            update_chip(app, ui);
            let msg = app.toast.as_ref().filter(|(_, t)| app.now - t < 4.0).map(|(m, _)| m.clone());
            if let Some(m) = msg {
                ui.label(RichText::new(m).size(theme::FONT_SM).color(ACCENT));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        let left_rect = inner.with_max_x((right.min_rect().left() - 16.0).max(inner.left()));
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(left_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        left.set_clip_rect(left_rect.intersect(ui.clip_rect()));
        {
            let ui = &mut left;
            ui.spacing_mut().item_spacing.x = 4.0;
            let m = ui.input(|i| i.modifiers);
            let pixel = app.mode == crate::pixel::Mode::Pixel;
            if app.ui.surface_pick && !pixel {
                ui.label(RichText::new(egui_phosphor::regular::CHECKERBOARD).size(13.0).color(ACCENT));
                ui.label(RichText::new("Click a flat surface or plane to open it in the Pixel mode · Right-click or Esc cancels").size(theme::FONT_SM).color(TEXT_DIM));
                return;
            }
            let hints = if pixel { pixel_hints(app.pixel.tool) } else { modifier_hints(app.tool) };
            let any_held = hints.iter().any(|(k, _)| held(k, m));
            if pixel && !any_held {
                let t = app.pixel.tool;
                ui.label(RichText::new(t.icon()).size(13.0).color(TEXT_DIM));
                ui.add(egui::Label::new(RichText::new(t.hint()).size(theme::FONT_SM).color(TEXT_DIM)).wrap_mode(egui::TextWrapMode::Extend));
                ui.add_space(10.0);
            } else if !any_held {
                ui.label(RichText::new(app.tool.icon()).size(13.0).color(TEXT_DIM));
                let full = if app.tool == crate::app::Tool::QuickSketch && app.quick_paint {
                    if app.paint_faces { "Paint mode: click a corner on the model, then the opposite corner (or drag) · the faces under it take the primary colour · Shift: square" } else { "Paint mode: click a corner on the model, then the opposite corner (or drag) · then move into the face to paint deeper, click to apply · Shift: square" }
                } else {
                    app.tool.hint()
                };
                let hint = full.split(" · ").take(3).collect::<Vec<_>>().join(" · ");
                ui.add(egui::Label::new(RichText::new(hint).size(theme::FONT_SM).color(TEXT_DIM)).wrap_mode(egui::TextWrapMode::Extend));
                ui.add_space(10.0);
            }
            for (k, t) in hints {
                key_chip(ui, k, t, held(k, m));
            }
        }
    });
}

fn held(key: &str, m: egui::Modifiers) -> bool {
    match key {
        "Shift" => m.shift && !m.alt,
        "Alt" => m.alt && !m.shift,
        "Shift+Alt" => m.shift && m.alt,
        k if k == crate::commands::CTRL_NAME => m.command || m.ctrl,
        _ => false,
    }
}

/// An update is installed: restart into it.
fn update_chip(app: &mut App, ui: &mut Ui) {
    let crate::update::Status::Ready(tag) = &app.updater.status else { return };
    let text = format!("{}  Restart for {tag}", egui_phosphor::regular::ARROW_CIRCLE_UP);
    let r = ui.add(egui::Button::new(RichText::new(text).size(theme::FONT_SM).color(theme::SUCCESS)).frame(false));
    if super::widgets::tip(r, "The new version is installed. Restart to use it (you're asked about unsaved changes first); it also starts next time you open mtzdVoxel", None).clicked() {
        app.updater.restart = true;
        app.guarded(crate::session::Guarded::Quit);
    }
}
