//! Pixel mode colour adjustments and effects (see `crate::fx`): a small
//! window with the effect's settings, previewed live on the canvas and the
//! model, limited to the selection. OK (Enter) keeps the result as one
//! undo step, Cancel (Esc) puts the layer back.

use std::sync::Arc;

use egui::{RichText, Ui};

use super::theme;
use super::widgets;
use crate::app::App;
use crate::fx::{Fx, Params};
use crate::pixel::{Px, Sel};

/// An effect being set up.
pub struct FxSession {
    pub fx: Fx,
    pub params: Params,
    pub stack: u64,
    pub layer: u64,
    /// The layer before (Cancel puts it back).
    pub base: Arc<Vec<Px>>,
    pub sel: Option<Sel>,
    pub preview: bool,
    /// The layer pixels last shown (anything else changed it: closed).
    pub shown: Option<Arc<Vec<Px>>>,
}

/// Open effect `fx` on the active layer (the selection, or all of it).
pub fn open(app: &mut App, fx: Fx) {
    if app.pixel.fx.is_some() {
        ok(app);
    }
    super::pixel_canvas::drop_floating(app);
    let Some(s) = app.pixel_stack() else { return };
    let Some(layer) = s.layers.get(s.active) else { return };
    if !layer.visible {
        app.notify("The active layer is hidden: show it to change it");
        return;
    }
    let (stack, lid, base) = (s.id, layer.id, layer.px.clone());
    let mut params = app.pixel.fx_params.clone();
    // Replace starts from the brush colours, as in Aseprite; the outline
    // colour is remembered (black at first).
    params.from = app.primary.to_u8();
    params.to = app.secondary.to_u8();
    app.checkpoint(fx.name());
    app.pixel.fx = Some(FxSession { fx, params, stack, layer: lid, base, sel: app.pixel.sel.clone(), preview: true, shown: None });
    update(app);
}

/// Show the effect with its current settings (or the layer as it was,
/// with Preview off).
pub fn update(app: &mut App) {
    let palette: Vec<Px> = app.doc.palette.iter().map(|c| c.to_u8()).collect();
    let Some(s) = app.pixel_stack() else { return };
    let (w, h) = (s.w(), s.h());
    let Some(f) = &app.pixel.fx else { return };
    let px = if f.preview {
        let sel = f.sel.clone();
        let inside = move |x: i32, y: i32| sel.as_ref().is_none_or(|s| s.contains(x, y));
        Arc::new(crate::fx::apply(f.fx, &f.params, &f.base, w, h, &inside, &palette))
    } else {
        f.base.clone()
    };
    let px = super::pixel_canvas::masked(app, px);
    if let Some(f) = app.pixel.fx.as_mut() {
        f.shown = Some(px.clone());
    }
    super::pixel_canvas::set_layer(app, px);
    app.sync_pixel();
}

/// Keep the result.
pub fn ok(app: &mut App) {
    if app.pixel.fx.as_ref().is_some_and(|f| !f.preview) {
        if let Some(f) = app.pixel.fx.as_mut() {
            f.preview = true;
        }
        update(app);
    }
    let Some(f) = app.pixel.fx.take() else { return };
    app.pixel.fx_params = f.params.clone();
    if f.shown.as_ref().is_none_or(|p| **p == *f.base) {
        app.history.undo.pop();
    }
}

/// Put the layer back.
pub fn cancel(app: &mut App) {
    let Some(f) = app.pixel.fx.take() else { return };
    app.pixel.fx_params = f.params.clone();
    super::pixel_canvas::set_layer(app, f.base.clone());
    app.sync_pixel();
    app.history.undo.pop();
}

/// An effect whose layer changed some other way (undo, another tab) is
/// dropped as it is.
pub fn check(app: &mut App) {
    let Some(f) = &app.pixel.fx else { return };
    let ok = app.pixel.stack == Some(f.stack) && app.pixel_stack().and_then(|s| s.layers.get(s.active)).is_some_and(|l| l.id == f.layer && f.shown.as_ref().is_some_and(|p| Arc::ptr_eq(p, &l.px)));
    if !ok {
        app.pixel.fx = None;
    }
}

/// Canvas clicks while Replace Colour is open pick its colours (left:
/// what to replace, right: with what).
pub fn pick(app: &mut App, at: [i32; 2], secondary: bool) {
    let Some(s) = app.pixel_stack() else { return };
    let (w, h) = (s.w() as i32, s.h() as i32);
    let Some(f) = app.pixel.fx.as_mut() else { return };
    if f.fx != Fx::ReplaceColour || at[0] < 0 || at[1] < 0 || at[0] >= w || at[1] >= h {
        return;
    }
    let c = f.base[(at[1] * w + at[0]) as usize];
    if secondary {
        f.params.to = c;
    } else {
        f.params.from = c;
    }
    update(app);
}

/// The effect's window.
pub fn window(app: &mut App, ctx: &egui::Context, canvas: egui::Rect) {
    let Some(f) = &app.pixel.fx else { return };
    let title = format!("{}  {}", egui_phosphor::regular::SLIDERS_HORIZONTAL, f.fx.name());
    let mut changed = false;
    let mut action = None;
    egui::Window::new(title)
        .id(egui::Id::new("pixel_fx"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .default_pos(canvas.right_top() + egui::vec2(-16.0, 40.0))
        .constrain_to(canvas)
        .show(ctx, |ui| {
            ui.set_width(300.0);
            let Some(f) = app.pixel.fx.as_mut() else { return };
            let p = &mut f.params;
            match f.fx {
                Fx::ReplaceColour => {
                    changed |= colour_row(ui, "From", &mut p.from);
                    changed |= colour_row(ui, "To", &mut p.to);
                    let mut t = p.tolerance as f32;
                    if widgets::slider_row(ui, "Tolerance", &mut t, 0.0..=255.0, "") {
                        p.tolerance = t as u8;
                        changed = true;
                    }
                    hint(ui, "Click the canvas to pick the colour to replace (right-click: the new colour)");
                }
                Fx::Invert => {
                    widgets::prop_row(ui, "Channels", |ui| {
                        for (k, n) in ["R", "G", "B", "A"].iter().enumerate() {
                            changed |= ui.checkbox(&mut p.channels[k], *n).changed();
                        }
                    });
                }
                Fx::BrightnessContrast => {
                    changed |= widgets::slider_row(ui, "Brightness", &mut p.brightness, -100.0..=100.0, "");
                    changed |= widgets::slider_row(ui, "Contrast", &mut p.contrast, -100.0..=100.0, "");
                }
                Fx::HueSaturation => {
                    changed |= widgets::slider_row(ui, "Hue", &mut p.hue, -180.0..=180.0, "°");
                    changed |= widgets::slider_row(ui, "Saturation", &mut p.saturation, -100.0..=100.0, "");
                    changed |= widgets::slider_row(ui, "Lightness", &mut p.lightness, -100.0..=100.0, "");
                    widgets::prop_row(ui, "", |ui| {
                        changed |= ui.checkbox(&mut p.colorize, "Colorize").on_hover_text("Give every pixel the same hue, keeping its lightness").changed();
                    });
                }
                Fx::Posterize => {
                    let mut l = p.levels as f32;
                    if widgets::slider_row(ui, "Levels", &mut l, 2.0..=16.0, "") {
                        p.levels = l as u32;
                        changed = true;
                    }
                }
                Fx::Outline => {
                    changed |= colour_row(ui, "Colour", &mut p.outline);
                    widgets::prop_row(ui, "Place", |ui| {
                        changed |= widgets::segmented(ui, &mut p.outside, &[(true, "Outside"), (false, "Inside")]);
                    });
                    widgets::prop_row(ui, "Shape", |ui| {
                        changed |= widgets::segmented(ui, &mut p.diagonal, &[(false, "Plus"), (true, "Square")]);
                    });
                }
                Fx::Despeckle => {
                    widgets::prop_row(ui, "Size", |ui| {
                        changed |= widgets::segmented(ui, &mut p.size, &[(3, "3 × 3"), (5, "5 × 5")]);
                    });
                    hint(ui, "Each pixel takes the middle value of those around it: lone specks go");
                }
                Fx::SnapToPalette => {
                    hint(ui, "Every pixel takes the nearest colour of the palette");
                }
            }
            ui.add_space(4.0);
            let target = match &f.sel {
                Some(_) => "Changes the selected pixels of the active layer",
                None => "Changes the whole active layer (select first to limit it)",
            };
            hint(ui, target);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut f.preview, "Preview").changed();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").on_hover_text("Esc").clicked() {
                        action = Some(false);
                    }
                    if ui.add(egui::Button::new(RichText::new("OK").strong()).fill(theme::ACCENT)).on_hover_text("Enter").clicked() {
                        action = Some(true);
                    }
                });
            });
        });
    if changed {
        update(app);
    }
    match action {
        Some(true) => ok(app),
        Some(false) => cancel(app),
        None => {}
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::FONT_SM).color(theme::TEXT_DIM)).wrap());
}

/// A colour button with its hex value.
fn colour_row(ui: &mut Ui, label: &str, c: &mut Px) -> bool {
    widgets::prop_row(ui, label, |ui| {
        let mut col = egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        let r = ui.color_edit_button_srgba(&mut col);
        let hex = if c[3] == 0 { "transparent".to_string() } else { format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]) };
        ui.label(RichText::new(hex).size(theme::FONT_SM).color(theme::TEXT_DIM));
        if r.changed() {
            *c = col.to_srgba_unmultiplied();
            true
        } else {
            false
        }
    })
}
