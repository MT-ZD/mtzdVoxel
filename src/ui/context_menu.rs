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
        self.ui.ctx_menu = Some(CtxMenu { pos, objects: from_layers, opened_frame: true });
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
    let objects = app.ui.ctx_menu.as_ref().map(|m| m.objects).unwrap_or(false);
    if !objects {
        if app.sketch.active.is_some() {
            cmd_items(ui, app, &[Cmd::ApplyExtrude, Cmd::FinishSketch, Cmd::DeleteSketch]);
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
    cmd_items(ui, app, &[Cmd::NewObject, Cmd::Duplicate, Cmd::MergeObjects, Cmd::Delete]);
    ui.separator();
    submenu(ui, icon::ARROWS_CLOCKWISE, "Transform", |ui| {
        ui.set_min_width(220.0);
        cmd_items(ui, app, &[Cmd::RotateX, Cmd::RotateY, Cmd::RotateZ]);
        ui.separator();
        cmd_items(ui, app, &[Cmd::FlipX, Cmd::FlipY, Cmd::FlipZ]);
        ui.separator();
        cmd_items(ui, app, &[Cmd::DropToGround, Cmd::Hollow]);
    });
    ui.separator();
    cmd_items(ui, app, &[Cmd::ToggleHidden, Cmd::ToggleLocked, Cmd::Rename]);
}
