//! Right-click menu for the canvas and layer rows, built from commands.

use egui::{Id, Ui};
use egui_phosphor::regular as icon;

use super::CtxMenu;
use super::menubar::{cmd_items, submenu};
use crate::app::App;
use crate::commands::Cmd;

impl App {
    /// Open the context menu at a screen position.
    pub fn open_context_menu(&mut self, pos: egui::Pos2, from_layers: bool) {
        self.ui.ctx_menu = Some(CtxMenu { pos, objects: from_layers, opened_frame: true, pick: None });
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(menu) = &mut app.ui.ctx_menu else { return };
    let pos = menu.pos;
    // Ignore clicks until the button that opened the menu is released, so the
    // release doesn't count as a click outside.
    let first = menu.opened_frame;
    menu.opened_frame = menu.opened_frame && ctx.input(|i| i.pointer.any_down());
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut open = !escape;
    let layer = egui::LayerId::new(egui::Order::Foreground, Id::new("ctx_menu_layer"));
    egui::Popup::new(Id::new("ctx_menu"), ctx.clone(), egui::PopupAnchor::Position(pos), layer)
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .style(egui::containers::menu::menu_style)
        .open_bool(&mut open)
        .close_behavior(if first { egui::PopupCloseBehavior::IgnoreClicks } else { egui::PopupCloseBehavior::CloseOnClick })
        .show(|ui| {
            ui.set_min_width(230.0);
            contents(app, ui);
        });
    if !open {
        app.ui.ctx_menu = None;
    }
}

fn contents(app: &mut App, ui: &mut Ui) {
    if app.mode == crate::pixel::Mode::Pixel {
        pixel_items(app, ui);
        return;
    }
    let objects = app.ui.ctx_menu.as_ref().map(|m| m.objects).unwrap_or(false);
    if !objects {
        aseprite_items(app, ui);
        if app.sketch.active.is_some() {
            cmd_items(ui, app, &[Cmd::ToggleConstruction, Cmd::ApplyExtrude, Cmd::FinishSketch, Cmd::DeleteSketch]);
            ui.separator();
        }
        cmd_items(ui, app, &[Cmd::FrameSelection, Cmd::FrameAll]);
        submenu(ui, icon::CAMERA, "View", |ui| {
            ui.set_min_width(220.0);
            for v in Cmd::VIEWS {
                super::menubar::cmd_item(ui, app, Cmd::View(v));
            }
            ui.separator();
            cmd_items(ui, app, &[Cmd::ToggleOrtho]);
        });
        ui.separator();
    }
    if !objects && app.select_voxels && !app.vox_sel.is_empty() {
        cmd_items(ui, app, &[Cmd::SeparateVoxels, Cmd::CopyVoxelsToObject]);
        cmd_items(ui, app, &[Cmd::SetOrigin, Cmd::SetOriginBottom]);
        ui.separator();
    }
    cmd_items(ui, app, &[Cmd::NewObject, Cmd::Duplicate, Cmd::MergeObjects, Cmd::SplitLooseParts, Cmd::Delete]);
    ui.separator();
    submenu(ui, icon::ARROWS_CLOCKWISE, "Transform", |ui| {
        ui.set_min_width(220.0);
        cmd_items(ui, app, &[Cmd::RotateX, Cmd::RotateY, Cmd::RotateZ]);
        ui.separator();
        cmd_items(ui, app, &[Cmd::FlipX, Cmd::FlipY, Cmd::FlipZ]);
        ui.separator();
        cmd_items(ui, app, &[Cmd::DropToGround, Cmd::Hollow]);
        ui.separator();
        cmd_items(ui, app, &[Cmd::SetOrigin, Cmd::SetOriginBottom, Cmd::ClearOrigin]);
    });
    ui.separator();
    cmd_items(ui, app, &[Cmd::ToggleHidden, Cmd::ToggleLocked, Cmd::Rename]);
}

/// Pixel mode: the selection and clipboard.
fn pixel_items(app: &mut App, ui: &mut Ui) {
    use crate::commands::PixelCmd as P;
    let px = |c: &[P]| c.iter().map(|c| Cmd::Pixel(*c)).collect::<Vec<_>>();
    if app.pixel.floating.is_some() {
        cmd_items(ui, app, &px(&[P::Apply, P::Cancel]));
        ui.separator();
    }
    cmd_items(ui, app, &px(&[P::Cut, P::Copy, P::Paste, P::Clear]));
    ui.separator();
    super::menubar::pixel_transform_items(ui, app);
    ui.separator();
    super::menubar::pixel_colour_items(ui, app);
    ui.separator();
    cmd_items(ui, app, &px(&[P::SelectAll, P::Deselect, P::Reselect, P::Invert]));
}

/// Edit in Aseprite for the plane or flat surface under the pointer, and
/// the way to stop live links.
fn aseprite_items(app: &mut App, ui: &mut Ui) {
    let pick = app.ui.ctx_menu.as_ref().and_then(|m| m.pick).filter(|p| p.obj.is_some() && (p.hit.plane.is_some() || p.hit.normal != glam::IVec3::ZERO));
    let mut any = false;
    if let Some(p) = pick {
        let r = ui.add(item(icon::CHECKERBOARD, "Edit in Pixel Mode")).on_hover_text("Paint the connected flat patch as a 2D image with layers (Shift+Tab)");
        if r.clicked() {
            app.enter_pixel(&p);
            app.ui.ctx_menu = None;
        }
        if p.hit.plane.is_none() {
            if let Some(dir) = crate::mesher::DIRS.iter().position(|d| *d == p.hit.normal) {
                let label = format!("Paint Whole {} Side", crate::patch::side_name(dir));
                let r = ui.add(item(icon::PROJECTOR_SCREEN, &label)).on_hover_text("Paint the object from this side as one 2D image: every pixel lands on the first face seen from here");
                if r.clicked() {
                    app.enter_projection(p.obj.unwrap(), dir);
                    app.ui.ctx_menu = None;
                }
            }
        }
        let what = if p.hit.plane.is_some() { "Edit Plane in Aseprite" } else { "Edit Surface in Aseprite" };
        let r = ui.add(item(icon::PAINT_BRUSH, what)).on_hover_text(
            "Opens the connected flat patch as an image (one pixel per cell); saving in Aseprite updates the model. Transparent pixels remove planes or reset painted faces",
        );
        if r.clicked() {
            app.edit_in_aseprite(&p);
            app.ui.ctx_menu = None;
        }
        any = true;
    }
    if !app.aseprite.is_empty() {
        let n = app.aseprite.len();
        let label = format!("Stop Aseprite Link{}", if n > 1 { format!("s ({n})") } else { String::new() });
        if ui.add(item(icon::LINK_BREAK, &label)).clicked() {
            app.stop_aseprite(|_| true);
            app.ui.ctx_menu = None;
        }
        any = true;
    }
    if any {
        ui.separator();
    }
}

/// A menu row styled like the command items.
fn item(glyph: &str, label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(format!("{glyph}   {label}")).size(super::theme::FONT_MD)).min_size(egui::vec2(0.0, 22.0))
}
