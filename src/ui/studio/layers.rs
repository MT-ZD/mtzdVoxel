//! Layers panel (Pixel mode): the stack of the patch being edited, top
//! layer first, with visibility, opacity and the layer operations.

use egui::{Color32, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icon;

use crate::app::App;
use crate::ui::theme::{self, TEXT_DIM};
use crate::ui::widgets;

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(stack) = app.pixel_stack().cloned() else {
        widgets::empty_state(ui, icon::STACK, "No patch", "Right-click a flat surface and choose Edit in Pixel Mode, or point at it and press Shift+Tab.");
        return;
    };
    // Toolbar row.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let n = stack.layers.len();
        let a = stack.active;
        let btn = |ui: &mut Ui, glyph: &str, enabled: bool, tip: &str, key: Option<&str>| widgets::tip(widgets::icon_button_sized(ui, glyph, enabled, false, vec2(24.0, 24.0), 15.0), tip, key).clicked();
        if btn(ui, icon::PLUS, true, "New layer", Some(&format!("{}+Shift+N", crate::commands::CTRL_NAME))) {
            app.edit_pixel_stack("New Layer", |s| {
                s.add_layer();
                true
            });
        }
        if btn(ui, icon::COPY, true, "Duplicate layer", None) {
            app.edit_pixel_stack("Duplicate Layer", |s| {
                s.duplicate_layer();
                true
            });
        }
        if btn(ui, icon::ARROW_UP, a + 1 < n, "Move layer up", None) {
            app.edit_pixel_stack("Move Layer", |s| s.move_layer(1));
        }
        if btn(ui, icon::ARROW_DOWN, a > 0, "Move layer down", None) {
            app.edit_pixel_stack("Move Layer", |s| s.move_layer(-1));
        }
        if btn(ui, icon::ARROW_LINE_DOWN, a > 0, "Merge down", Some(&format!("{}+E", crate::commands::CTRL_NAME))) {
            app.edit_pixel_stack("Merge Down", |s| s.merge_down());
        }
        if btn(ui, icon::TRASH, n > 1, "Delete layer", None) {
            app.edit_pixel_stack("Delete Layer", |s| s.delete_layer());
        }
    });
    ui.add_space(6.0);
    // Opacity of the active layer.
    if let Some(l) = stack.layers.get(stack.active) {
        let mut op = l.opacity * 100.0;
        if widgets::slider_row(ui, "Opacity", &mut op, 0.0..=100.0, "%") {
            let v = (op / 100.0).clamp(0.0, 1.0);
            // One drag of the slider is one undo step.
            if !app.pixel.opacity_edit {
                app.checkpoint("Layer Opacity");
                app.pixel.opacity_edit = true;
            }
            if let Some(s) = app.pixel_stack_mut() {
                let i = s.active;
                s.layers[i].opacity = v;
            }
            app.sync_pixel();
        }
        if !ui.input(|i| i.pointer.any_down()) {
            app.pixel.opacity_edit = false;
        }
    }
    ui.add_space(6.0);
    // Rows, top layer first.
    let mut action: Option<Action> = None;
    for i in (0..stack.layers.len()).rev() {
        let l = &stack.layers[i];
        let active = i == stack.active;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
        let p = ui.painter();
        let bg = if active { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { Color32::TRANSPARENT };
        p.rect_filled(rect, 5.0, bg);
        if active {
            p.rect_stroke(rect, 5.0, Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        }
        // Eye.
        let eye = egui::Rect::from_center_size(rect.left_center() + vec2(16.0, 0.0), vec2(22.0, 22.0));
        let er = ui.interact(eye, ui.id().with(("px_eye", l.id)), Sense::click());
        ui.painter().text(eye.center(), egui::Align2::CENTER_CENTER, if l.visible { icon::EYE } else { icon::EYE_SLASH }, egui::FontId::proportional(15.0), if er.hovered() { theme::TEXT } else { TEXT_DIM });
        let on_eye = er.hovered();
        if widgets::tip(er, if l.visible { "Hide layer" } else { "Show layer" }, None).clicked() {
            action = Some(Action::Toggle(i));
        }
        // Thumbnail.
        let th = egui::Rect::from_min_size(rect.left_top() + vec2(32.0, 4.0), vec2(32.0, 32.0));
        thumbnail(ui, th, &stack, i);
        // Name (double-click renames).
        let text_pos = th.right_center() + vec2(8.0, 0.0);
        let renaming = app.pixel.renaming.as_ref().is_some_and(|(r, _)| *r == i);
        if renaming {
            let r = egui::Rect::from_min_max(text_pos - vec2(0.0, 11.0), rect.right_center() + vec2(-8.0, 11.0));
            let mut text = app.pixel.renaming.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
            let te = ui.put(r, egui::TextEdit::singleline(&mut text).desired_width(r.width()));
            te.request_focus();
            let done = te.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter));
            let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
            app.pixel.renaming = Some((i, text.clone()));
            if cancel {
                app.pixel.renaming = None;
            } else if done {
                app.pixel.renaming = None;
                if !text.trim().is_empty() && text.trim() != l.name {
                    action = Some(Action::Rename(i, text.trim().to_string()));
                }
            }
        } else {
            let col = if l.visible { theme::TEXT } else { TEXT_DIM };
            ui.painter().text(text_pos - vec2(0.0, 6.0), egui::Align2::LEFT_CENTER, &l.name, egui::FontId::proportional(theme::FONT_MD), col);
            let sub = if l.opacity < 1.0 { format!("{}%", (l.opacity * 100.0).round()) } else { String::new() };
            ui.painter().text(text_pos + vec2(0.0, 9.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(theme::FONT_SM), TEXT_DIM);
        }
        if resp.double_clicked() {
            app.pixel.renaming = Some((i, l.name.clone()));
        } else if resp.clicked() && !on_eye && !active {
            action = Some(Action::Select(i));
        }
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(stack.layers.len() > 1, egui::Button::new(format!("{}  Flatten", icon::STACK_SIMPLE))).on_hover_text("Merge every layer into one").clicked() {
            app.edit_pixel_stack("Flatten", |s| {
                s.flatten();
                true
            });
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new(format!("{}  Layers live until the model changes", icon::INFO)).size(theme::FONT_SM).color(theme::TEXT_FAINT))
        .on_hover_text("The model always shows the layers flattened. Changing the model there another way (adding voxels, painting in 3D) flattens them.");
    match action {
        Some(Action::Toggle(i)) => app.edit_pixel_stack("Layer Visibility", |s| {
            s.layers[i].visible = !s.layers[i].visible;
            true
        }),
        Some(Action::Select(i)) => {
            // Picking a layer isn't an edit: no undo step.
            if let Some(s) = app.pixel_stack_mut() {
                s.active = i;
            }
        }
        Some(Action::Rename(i, name)) => app.edit_pixel_stack("Rename Layer", |s| {
            s.layers[i].name = name;
            true
        }),
        None => {}
    }
}

enum Action {
    Toggle(usize),
    Select(usize),
    Rename(usize, String),
}

/// A layer's pixels scaled into `r` over a checkerboard.
fn thumbnail(ui: &Ui, r: egui::Rect, stack: &crate::pixel::Stack, i: usize) {
    let p = ui.painter().with_clip_rect(r);
    crate::color::checkerboard(&p, r, 4.0);
    let (w, h) = (stack.w(), stack.h());
    let l = &stack.layers[i];
    // Sample a grid of at most 32 × 32 cells (nearest).
    let s = (32.0 / w.max(h) as f32).min(8.0);
    let (tw, th) = (w as f32 * s, h as f32 * s);
    let o = r.center() - vec2(tw, th) / 2.0;
    let n = 32.min(w.max(h));
    let step = w.max(h) as f32 / n as f32;
    for yi in 0..n {
        for xi in 0..n {
            let (x, y) = ((xi as f32 * step) as u32, (yi as f32 * step) as u32);
            if x >= w || y >= h {
                continue;
            }
            let c = l.px[(y * w + x) as usize];
            if c[3] == 0 {
                continue;
            }
            let cell = egui::Rect::from_min_size(o + vec2(x as f32 * s, y as f32 * s), vec2(step * s + 0.5, step * s + 0.5));
            p.rect_filled(cell, 0.0, Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]));
        }
    }
    p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_black_alpha(160)), egui::StrokeKind::Inside);
}
