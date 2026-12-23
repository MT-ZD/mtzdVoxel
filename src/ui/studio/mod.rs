//! Studio docks: Properties on the right, full height, and
//! [Objects | Sketches | History] on the left beside the Tools column.
//! Properties is one scrolling inspector: tool options, then the scale and
//! the active object.

pub mod history;
pub mod layers;
pub mod objects;
pub mod properties;
pub mod sketches;

use egui::{Rect, Stroke, Ui, pos2};

use super::theme::{self, TAB_H};
use super::widgets;
use crate::app::App;

pub const PROPERTIES: usize = 0;
pub const OBJECTS: usize = 1;
pub const GROUPS: [&[&str]; 2] = [&["Properties"], &["Objects", "Sketches", "History"]];

impl App {

    /// Bring the Colour panel to the front.
    pub fn show_colour(&mut self) {
        self.ui.show_studio = true;
        // The colour row lives in Properties (with the colour tools).
        self.ui.tab[PROPERTIES] = 0;
        self.ui.collapsed[PROPERTIES] = false;
    }
}

/// Right dock: Properties, full height.
pub fn show(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::new().fill(theme::BG_PANEL);
    egui::Panel::right("studio").default_size(app.settings.studio_width.clamp(260.0, 520.0)).size_range(260.0..=520.0).resizable(true).frame(frame).show(ui, |ui| {
        let full = ui.max_rect();
        app.settings.studio_width = full.width().round();
        ui.expand_to_include_rect(full);
        ui.painter().vline(full.left() + 0.5, full.y_range(), Stroke::new(1.0, theme::SEPARATOR));
        group(app, ui, PROPERTIES, Rect::from_min_max(pos2(full.left() + 1.0, full.top()), full.max));
    });
}

/// Left dock beside the Tools column: Objects, Sketches and History.
pub fn show_left(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::new().fill(theme::BG_PANEL);
    egui::Panel::left("organizer").default_size(app.settings.left_width.clamp(190.0, 420.0)).size_range(190.0..=420.0).resizable(true).frame(frame).show(ui, |ui| {
        let full = ui.max_rect();
        app.settings.left_width = full.width().round();
        ui.expand_to_include_rect(full);
        ui.painter().vline(full.right() - 0.5, full.y_range(), Stroke::new(1.0, theme::SEPARATOR));
        group(app, ui, OBJECTS, Rect::from_min_max(full.min, pos2(full.right() - 1.0, full.bottom())));
    });
}

fn group(app: &mut App, ui: &mut Ui, g: usize, rect: Rect) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    ui.spacing_mut().item_spacing.y = 0.0;
    // The Pixel mode's left dock: Layers and History.
    let pixel = app.mode == crate::pixel::Mode::Pixel;
    let tabs: &[&str] = if pixel && g == OBJECTS { &["Layers", "History"] } else { GROUPS[g] };
    let mut tab = if pixel && g == OBJECTS { app.ui.pixel_tab } else { app.ui.tab[g] };
    let mut collapsed = app.ui.collapsed[g];
    widgets::tab_group_header(ui, tabs, &mut tab, &mut collapsed);
    if pixel && g == OBJECTS {
        app.ui.pixel_tab = tab.min(1);
    } else {
        app.ui.tab[g] = tab.min(GROUPS[g].len() - 1);
    }
    // Each dock shows one group at full height: nothing to collapse into.
    app.ui.collapsed[g] = false;
    ui.spacing_mut().item_spacing.y = theme::SP1;
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + TAB_H), rect.max);
    let mut b = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
    b.set_clip_rect(body.intersect(ui.clip_rect()));
    let tab = app.ui.tab[g];
    if pixel && g == OBJECTS {
        let t = app.ui.pixel_tab;
        egui::ScrollArea::vertical().id_salt(("px_scroll", t)).auto_shrink([false, false]).max_height(body.height()).show(&mut b, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 8)).show(ui, |ui| {
                ui.set_width(body.width() - 16.0);
                if t == 0 { layers::show(app, ui) } else { history::show(app, ui) }
            });
        });
        return;
    }
    if g == OBJECTS && tab == 0 {
        // Objects manage their own scrolling (rows + drag reorder).
        egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 6)).show(&mut b, |ui| {
            ui.set_min_height(body.height() - 12.0);
            ui.set_width(body.width() - 12.0);
            objects::show(app, ui);
        });
        return;
    }
    egui::ScrollArea::vertical().id_salt(("studio_scroll", g, tab)).auto_shrink([false, false]).max_height(body.height()).show(&mut b, |ui| {
        egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 6, bottom: 16 }).show(ui, |ui| {
            ui.set_width(body.width() - 32.0);
            match (g, tab) {
                (PROPERTIES, _) => properties::show(app, ui),
                (_, 1) => sketches::show(app, ui),
                _ => history::show(app, ui),
            }
        });
    });
}

