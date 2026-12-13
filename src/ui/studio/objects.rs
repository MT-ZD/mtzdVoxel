//! Objects panel: every voxel object as a row with a colour chip, name,
//! voxel count and visibility / lock toggles. Click selects (Shift or Ctrl
//! adds), double-click renames, drag reorders, right-click opens the menu.

use egui::{Align2, Color32, CornerRadius, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icon;

use crate::app::App;
use crate::commands::Cmd;
use crate::ui::theme::{self, TEXT, TEXT_DIM, TEXT_FAINT};
use crate::ui::widgets;

const ROW_H: f32 = 30.0;

/// Most common colour of an object (row chip), memoised by volume revision.
fn main_colour(app: &App, id: u64) -> Option<Color32> {
    let o = app.doc.get(id)?;
    let key = egui::Id::new(("obj_colour", id, o.vol.rev));
    if let Some(c) = app.egui_ctx.data(|d| d.get_temp::<Option<Color32>>(key)) {
        return c;
    }
    let mut counts: std::collections::HashMap<u32, usize> = Default::default();
    let mut n = 0;
    o.vol.for_each(|_, c| {
        n += 1;
        if n % 7 == 0 || n < 5000 {
            *counts.entry(c).or_default() += 1;
        }
    });
    let c = counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| crate::document::Rgba::from_voxel(c).to_color32(1.0));
    app.egui_ctx.data_mut(|d| d.insert_temp(key, c));
    c
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let footer_h = 30.0;
    let list_h = (ui.available_height() - footer_h - 4.0).max(60.0);
    let ids: Vec<u64> = app.doc.objects.iter().rev().map(|o| o.id).collect();
    let mut action: Option<Box<dyn FnOnce(&mut App)>> = None;
    let drag_id = egui::Id::new("obj_row_drag");
    let mut dragging: Option<u64> = ui.data(|d| d.get_temp(drag_id));
    let mut rects = Vec::new();
    egui::ScrollArea::vertical().id_salt("objects_scroll").auto_shrink([false, false]).max_height(list_h).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        if ids.is_empty() {
            widgets::empty_state(ui, icon::CUBE, "No objects", "Build voxels or add an object to start.");
        }
        for id in ids.iter().copied() {
            let Some(o) = app.doc.get(id) else { continue };
            let selected = app.selected.contains(&id);
            let active = app.selected.first() == Some(&id);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click_and_drag());
            rects.push((id, rect));
            let p = ui.painter();
            let bg = if active {
                theme::ACCENT_DIM
            } else if selected {
                theme::ACCENT_DIM.gamma_multiply(0.6)
            } else if resp.hovered() {
                theme::BG_HOVER
            } else {
                Color32::TRANSPARENT
            };
            p.rect_filled(rect, CornerRadius::same(4), bg);
            // Colour chip shaped like a cube face.
            let chip = egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0));
            match main_colour(app, id) {
                Some(c) => {
                    p.rect_filled(chip, 3.0, c);
                    p.rect_stroke(chip, 3.0, Stroke::new(1.0, Color32::from_black_alpha(120)), egui::StrokeKind::Inside);
                }
                None => {
                    p.text(chip.center(), Align2::CENTER_CENTER, icon::CUBE_TRANSPARENT, egui::FontId::proportional(15.0), TEXT_FAINT);
                }
            }
            let name_x = chip.right() + 8.0;
            // Right side: eye and lock.
            let eye = egui::Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), vec2(20.0, 20.0));
            let lock = egui::Rect::from_center_size(egui::pos2(rect.right() - 40.0, rect.center().y), vec2(20.0, 20.0));
            let er = ui.interact(eye, ui.id().with(("eye", id)), Sense::click());
            let lr = ui.interact(lock, ui.id().with(("lock", id)), Sense::click());
            let p = ui.painter();
            let dim = |h: bool, on: bool| if h { TEXT } else if on { TEXT_DIM } else { TEXT_FAINT };
            p.text(eye.center(), Align2::CENTER_CENTER, if o.visible { icon::EYE } else { icon::EYE_SLASH }, egui::FontId::proportional(14.0), dim(er.hovered(), o.visible));
            if o.locked || resp.hovered() || lr.hovered() {
                p.text(lock.center(), Align2::CENTER_CENTER, if o.locked { icon::LOCK_SIMPLE } else { icon::LOCK_SIMPLE_OPEN }, egui::FontId::proportional(13.0), dim(lr.hovered(), o.locked));
            }
            if widgets::tip(er, "Show / hide", Some("H")).clicked() {
                action = Some(Box::new(move |app: &mut App| app.toggle_visible(id)));
            }
            if widgets::tip(lr, "Lock", Some(&format!("{}+L", crate::commands::CTRL_NAME))).clicked() {
                action = Some(Box::new(move |app: &mut App| app.toggle_locked(id)));
            }
            // Name or rename field.
            let text_rect = egui::Rect::from_min_max(egui::pos2(name_x, rect.top() + 2.0), egui::pos2(lock.left() - 6.0, rect.bottom() - 2.0));
            if let Some((rid, buf)) = &mut app.renaming {
                if *rid == id {
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect.shrink2(vec2(0.0, 3.0))));
                    let te = child.add(egui::TextEdit::singleline(buf).desired_width(text_rect.width()).font(egui::FontId::proportional(theme::FONT_MD)));
                    te.request_focus();
                    let done = te.lost_focus() || child.input(|i| i.key_pressed(egui::Key::Enter));
                    let cancel = child.input(|i| i.key_pressed(egui::Key::Escape));
                    if done || cancel {
                        let new = buf.trim().to_string();
                        action = Some(Box::new(move |app: &mut App| {
                            app.renaming = None;
                            if !cancel && !new.is_empty() && app.doc.get(id).is_some_and(|o| o.name != new) {
                                app.checkpoint("Rename");
                                if let Some(o) = app.doc.get_mut(id) {
                                    o.name = new;
                                }
                            }
                        }));
                    }
                    continue;
                }
            }
            let clip = ui.painter().with_clip_rect(text_rect);
            clip.text(egui::pos2(text_rect.left(), rect.center().y - 6.0), Align2::LEFT_CENTER, &o.name, egui::FontId::proportional(theme::FONT_MD), if o.visible { TEXT } else { TEXT_DIM });
            let n = o.vol.voxel_count();
            let pl = o.vol.plane_count();
            let sub = if pl > 0 { format!("{n} voxels · {pl} planes") } else { format!("{n} voxels") };
            clip.text(egui::pos2(text_rect.left(), rect.center().y + 7.0), Align2::LEFT_CENTER, sub, egui::FontId::proportional(10.0), TEXT_FAINT);
            if resp.double_clicked() {
                let name = o.name.clone();
                action = Some(Box::new(move |app: &mut App| app.renaming = Some((id, name))));
            } else if resp.clicked() {
                let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                action = Some(Box::new(move |app: &mut App| {
                    if add {
                        if let Some(i) = app.selected.iter().position(|s| *s == id) {
                            app.selected.remove(i);
                        } else {
                            app.selected.insert(0, id);
                        }
                    } else {
                        app.selected = vec![id];
                    }
                }));
            }
            if resp.secondary_clicked() {
                let pos = resp.interact_pointer_pos().unwrap_or(rect.center());
                action = Some(Box::new(move |app: &mut App| {
                    if !app.selected.contains(&id) {
                        app.selected = vec![id];
                    }
                    app.open_context_menu(pos, true);
                }));
            }
            if resp.drag_started_by(egui::PointerButton::Primary) {
                dragging = Some(id);
            }
        }
    });
    // Drag to reorder: drop above the row under the pointer.
    if let Some(from) = dragging {
        let pointer = ui.ctx().pointer_interact_pos();
        if ui.input(|i| i.pointer.primary_down()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if let Some((_, r)) = pointer.and_then(|p| rects.iter().find(|(_, r)| r.contains(p))) {
                ui.painter().hline(r.x_range(), r.top(), Stroke::new(2.0, theme::ACCENT));
            }
        } else {
            if let Some(to) = pointer.and_then(|p| rects.iter().find(|(_, r)| r.contains(p)).map(|(id, _)| *id)) {
                if to != from {
                    action = Some(Box::new(move |app: &mut App| {
                        let (Some(a), Some(b)) = (app.doc.index_of(from), app.doc.index_of(to)) else { return };
                        app.checkpoint("Reorder");
                        let o = app.doc.objects.remove(a);
                        // Rows list top-most first: dropping on a row puts it above.
                        let b = if a < b { b } else { b + 1 };
                        app.doc.objects.insert(b.min(app.doc.objects.len()), o);
                    }));
                }
            }
            dragging = None;
        }
    }
    ui.data_mut(|d| match dragging {
        Some(i) => {
            d.insert_temp(drag_id, i);
        }
        None => d.remove::<u64>(drag_id),
    });
    if let Some(a) = action {
        a(app);
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        crate::ui::toolbar::cmd_button(ui, app, Cmd::NewObject);
        crate::ui::toolbar::cmd_button(ui, app, Cmd::MergeObjects);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            crate::ui::toolbar::cmd_button(ui, app, Cmd::Delete);
            crate::ui::toolbar::cmd_button(ui, app, Cmd::Duplicate);
        });
    });
    let _ = RichText::new("");
}
