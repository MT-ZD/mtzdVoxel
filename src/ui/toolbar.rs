//! Main toolbar with frequent operations.

use egui::{Color32, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icon;

use super::menubar;
use super::theme::{self, TEXT_DIM};
use super::widgets;
use crate::app::App;
use crate::commands::Cmd;

/// Icon button bound to a command (enabled state + tooltip with shortcut).
pub fn cmd_button(ui: &mut Ui, app: &mut App, cmd: Cmd) -> egui::Response {
    let enabled = cmd.enabled(app);
    let on = matches!(cmd.checked(app), Some(true)) && !matches!(cmd, Cmd::Tool(_));
    let r = widgets::icon_button_sized(ui, cmd.icon(), enabled, on, vec2(26.0, 26.0), theme::ICON);
    let r = widgets::tip(r, cmd.label(), cmd.shortcut_text().as_deref());
    if r.clicked() {
        let ctx = ui.ctx().clone();
        app.run_cmd(cmd, &ctx);
    }
    r
}

/// Model / Pixel mode buttons (Affinity style); Shift+Tab switches.
fn mode_switcher(app: &mut App, ui: &mut Ui) {
    use crate::pixel::Mode;
    // A labelled two-way switch: which mode you're in is always plain.
    let model = app.mode == Mode::Model;
    let font = egui::FontId::proportional(theme::FONT_MD);
    let items = [(true, icon::CUBE, "Model"), (false, icon::CHECKERBOARD, "Pixel")];
    let widths: Vec<f32> = items.iter().map(|(_, _, l)| ui.painter().layout_no_wrap(l.to_string(), font.clone(), theme::TEXT).size().x + 40.0).collect();
    let (outer, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 4.0, 28.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(outer, 7.0, theme::BG_INPUT);
    p.rect_stroke(outer, 7.0, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
    let mut x = outer.left() + 2.0;
    for ((is_model, glyph, label), w) in items.into_iter().zip(widths) {
        let r = egui::Rect::from_min_size(egui::pos2(x, outer.top() + 2.0), vec2(w, outer.height() - 4.0));
        x += w;
        let resp = ui.interact(r, ui.id().with(("mode", label)), Sense::click());
        let on = model == is_model;
        if on {
            p.rect_filled(r, 5.0, theme::ACCENT);
        } else if resp.hovered() {
            p.rect_filled(r, 5.0, theme::BG_HOVER);
        }
        let fg = if on { Color32::WHITE } else if resp.hovered() { theme::TEXT } else { TEXT_DIM };
        p.text(r.left_center() + vec2(16.0, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(14.0), fg);
        p.text(r.left_center() + vec2(28.0, 0.0), egui::Align2::LEFT_CENTER, label, font.clone(), fg);
        let resp = if is_model {
            widgets::tip_long(resp, "Model mode", Some("Shift+Tab"), "Build and shape the voxels in 3D")
        } else {
            widgets::tip_long(resp, "Pixel mode", Some("Shift+Tab"), "Paint a flat surface or plane as a 2D image, with layers and pixel tools. Opens the surfaces you had open, or lets you click one")
        };
        if resp.clicked() && !on {
            if is_model {
                app.exit_pixel();
            } else {
                app.show_pixel_mode();
            }
        }
    }
    ui.add_space(6.0);
}

/// Pixel mode toolbar: mirroring, fit and the 3D preview.
fn pixel_buttons(app: &mut App, ui: &mut Ui) {
    let size = vec2(26.0, 26.0);
    let s = &mut app.pixel;
    let r = widgets::icon_button_sized(ui, icon::FLIP_HORIZONTAL, true, s.mirror[0], size, theme::ICON);
    if widgets::tip(r, "Mirror left / right", None).clicked() {
        s.mirror[0] = !s.mirror[0];
    }
    let r = widgets::icon_button_sized(ui, icon::FLIP_VERTICAL, true, s.mirror[1], size, theme::ICON);
    if widgets::tip(r, "Mirror top / bottom", None).clicked() {
        s.mirror[1] = !s.mirror[1];
    }
    widgets::vsep(ui);
    let r = widgets::icon_button_sized(ui, icon::CUBE_TRANSPARENT, true, app.settings.pixel_underlay, size, theme::ICON);
    if widgets::tip_long(r, "Model colours under transparency", None, "Transparent pixels show the checkerboard with the voxels' own colours faded over it (what the model shows there). Off: just the checkerboard").clicked() {
        app.settings.pixel_underlay = !app.settings.pixel_underlay;
    }
    if app.pixel_stack().is_some_and(|s| matches!(s.patch.kind, crate::patch::Kind::Project { .. })) {
        let r = widgets::icon_button_sized(ui, icon::STACK, true, app.settings.pixel_depth_shade, size, theme::ICON);
        if widgets::tip_long(r, "Shade projection depth", None, "Faces further back are shaded darker so steps and holes show. Off: the true colours").clicked() {
            app.settings.pixel_depth_shade = !app.settings.pixel_depth_shade;
        }
    }
    let r = widgets::icon_button_sized(ui, icon::GRID_FOUR, true, app.settings.pixel_grid, size, theme::ICON);
    if widgets::tip(r, "Pixel grid", Some(&format!("{}+'", crate::commands::CTRL_NAME))).clicked() {
        app.settings.pixel_grid = !app.settings.pixel_grid;
    }
    let s = &mut app.pixel;
    let r = widgets::icon_button_sized(ui, icon::ARROWS_OUT, true, false, size, theme::ICON);
    if widgets::tip(r, "Fit to window", Some("F")).clicked() {
        s.fit = true;
    }
    let r = widgets::icon_button_sized(ui, icon::CUBE_FOCUS, true, s.show_preview, size, theme::ICON);
    if widgets::tip(r, "3D preview", None).clicked() {
        s.show_preview = !s.show_preview;
    }
}

/// Toolbar dropdown: icon + caret opening a menu.
fn dropdown_button(ui: &mut Ui, glyph: &str, tooltip: &str, add: impl FnOnce(&mut Ui)) {
    let text = RichText::new(format!("{glyph} {}", icon::CARET_DOWN)).size(theme::ICON);
    let r = ui.menu_button(text, |ui| {
        ui.set_min_width(230.0);
        add(ui)
    });
    widgets::tip(r.response, tooltip, None);
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(8, 0));
    egui::Panel::top("toolbar").exact_size(theme::TOOLBAR_H).frame(frame).show(ui, |ui| {
        let full = ui.max_rect();
        ui.painter().hline(full.x_range(), full.bottom() - 0.5, Stroke::new(1.0, theme::SEPARATOR));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            {
                let v = &mut ui.style_mut().visuals.widgets;
                v.inactive.weak_bg_fill = Color32::TRANSPARENT;
                v.inactive.bg_stroke = Stroke::NONE;
                v.hovered.bg_stroke = Stroke::NONE;
                v.open.bg_stroke = Stroke::NONE;
            }
            mode_switcher(app, ui);
            widgets::vsep(ui);
            cmd_button(ui, app, Cmd::Undo);
            cmd_button(ui, app, Cmd::Redo);
            widgets::vsep(ui);
            if app.mode == crate::pixel::Mode::Pixel {
                pixel_buttons(app, ui);
                return;
            }
            cmd_button(ui, app, Cmd::NewObject);
            cmd_button(ui, app, Cmd::Duplicate);
            cmd_button(ui, app, Cmd::MergeObjects);
            widgets::vsep(ui);
            cmd_button(ui, app, Cmd::RotateY);
            cmd_button(ui, app, Cmd::FlipX);
            cmd_button(ui, app, Cmd::FlipZ);
            cmd_button(ui, app, Cmd::DropToGround);
            widgets::vsep(ui);
            cmd_button(ui, app, Cmd::MirrorX);
            cmd_button(ui, app, Cmd::MirrorZ);
            widgets::vsep(ui);
            cmd_button(ui, app, Cmd::FrameAll);
            dropdown_button(ui, icon::CAMERA, "View", |ui| {
                for v in Cmd::VIEWS {
                    menubar::cmd_item(ui, app, Cmd::View(v));
                }
            });
            cmd_button(ui, app, Cmd::ToggleOrtho);
            cmd_button(ui, app, Cmd::ToggleGrid);
            cmd_button(ui, app, Cmd::ToggleEdges);
            cmd_button(ui, app, Cmd::ToggleXray);
            cmd_button(ui, app, Cmd::ToggleReference);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let r = widgets::primary_button(ui, &format!("{}  Export glTF", icon::EXPORT));
                if widgets::tip(r, "Export glTF…", Cmd::Export.shortcut_text().as_deref()).clicked() {
                    let ctx = ui.ctx().clone();
                    app.run_cmd(Cmd::Export, &ctx);
                }
                ui.add_space(6.0);
                // Quick actions launcher.
                let label = RichText::new(format!("{}  Quick actions", icon::LIGHTNING)).size(theme::FONT_SM).color(TEXT_DIM);
                let b = egui::Button::new(label)
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .shortcut_text(RichText::new(format!("{}+K", crate::commands::CTRL_NAME)).size(theme::FONT_SM).color(theme::TEXT_FAINT))
                    .min_size(vec2(180.0, 24.0));
                if ui.add(b).clicked() {
                    app.ui.open_palette();
                }
            });
        });
    });
}
