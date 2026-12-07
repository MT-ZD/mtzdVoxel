//! Sketches panel: every sketch with its plane and shapes. Click makes it
//! the active sketch (drawn into and extruded); the eye shows or hides it.

use egui::{Align2, Color32, CornerRadius, Sense, Ui, vec2};
use egui_phosphor::regular as icon;

use crate::app::{App, Tool};
use crate::commands::Cmd;
use crate::ui::theme::{self, TEXT, TEXT_DIM, TEXT_FAINT};
use crate::ui::widgets;

const ROW_H: f32 = 30.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.doc.sketches.is_empty() {
        widgets::empty_state(ui, icon::PENCIL_RULER, "No sketches", "Use the sketch tools (R, C, N) on a face or the ground, then extrude the profile (T).");
        return;
    }
    let mut action: Option<Box<dyn FnOnce(&mut App)>> = None;
    ui.spacing_mut().item_spacing.y = 1.0;
    for s in app.doc.sketches.iter().rev() {
        let id = s.id;
        let active = app.sketch.active == Some(id);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(4), if active { theme::ACCENT_DIM } else if resp.hovered() { theme::BG_HOVER } else { Color32::TRANSPARENT });
        p.text(egui::pos2(rect.left() + 16.0, rect.center().y), Align2::CENTER_CENTER, icon::PENCIL_RULER, egui::FontId::proportional(15.0), if active { Color32::from_rgb(0xFF, 0xB0, 0x20) } else { TEXT_DIM });
        p.text(egui::pos2(rect.left() + 32.0, rect.center().y - 6.0), Align2::LEFT_CENTER, &s.name, egui::FontId::proportional(theme::FONT_MD), if s.visible || active { TEXT } else { TEXT_DIM });
        let kinds: Vec<&str> = s.shapes.iter().map(|sh| sh.kind_name()).collect();
        let sub = format!("{} · {}", s.plane.name(), if kinds.is_empty() { "empty".to_string() } else { kinds.join(", ") });
        let sub_rect = egui::Rect::from_min_max(egui::pos2(rect.left() + 32.0, rect.top()), egui::pos2(rect.right() - 54.0, rect.bottom()));
        p.with_clip_rect(sub_rect).text(egui::pos2(rect.left() + 32.0, rect.center().y + 7.0), Align2::LEFT_CENTER, sub, egui::FontId::proportional(10.0), TEXT_FAINT);
        let eye = egui::Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), vec2(20.0, 20.0));
        let del = egui::Rect::from_center_size(egui::pos2(rect.right() - 40.0, rect.center().y), vec2(20.0, 20.0));
        let er = ui.interact(eye, ui.id().with(("sk_eye", id)), Sense::click());
        let dr = ui.interact(del, ui.id().with(("sk_del", id)), Sense::click());
        let p = ui.painter();
        p.text(eye.center(), Align2::CENTER_CENTER, if s.visible { icon::EYE } else { icon::EYE_SLASH }, egui::FontId::proportional(14.0), if er.hovered() { TEXT } else { TEXT_DIM });
        if resp.hovered() || dr.hovered() {
            p.text(del.center(), Align2::CENTER_CENTER, icon::TRASH_SIMPLE, egui::FontId::proportional(13.0), if dr.hovered() { theme::DANGER } else { TEXT_DIM });
        }
        if widgets::tip(er, "Show / hide", None).clicked() {
            action = Some(Box::new(move |app: &mut App| {
                if let Some(s) = app.doc.sketch_mut(id) {
                    s.visible = !s.visible;
                }
            }));
        } else if widgets::tip(dr, "Delete sketch", None).clicked() {
            action = Some(Box::new(move |app: &mut App| {
                app.checkpoint("Delete Sketch");
                app.doc.sketches.retain(|s| s.id != id);
                if app.sketch.active == Some(id) {
                    app.sketch.active = None;
                }
            }));
        } else if widgets::tip(resp, "Edit sketch", Some("E extrudes it")).clicked() {
            action = Some(Box::new(move |app: &mut App| app.edit_sketch(id)));
        }
    }
    if let Some(a) = action {
        a(app);
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        crate::ui::toolbar::cmd_button(ui, app, Cmd::NewSketch);
        crate::ui::toolbar::cmd_button(ui, app, Cmd::Tool(Tool::Extrude));
    });
}
