//! The document palette, Aseprite style: left-click a swatch for the
//! primary colour, right-click for the secondary; Shift+click selects a
//! range (the Shading ink's ramp); drag to reorder; add, replace and remove
//! entries; presets, palette files and sorting from the menu.

use egui::{Color32, Rect, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icon;

use super::theme;
use super::widgets;
use crate::app::App;
use crate::document::Rgba;
use crate::palette_io::{self, Sort};
use crate::pixel::Px;

impl App {
    /// The selected palette range (low, high), if more than one entry.
    pub fn palette_range(&self) -> Option<(usize, usize)> {
        let (a, b) = self.ui.pal_sel?;
        let (lo, hi) = (a.min(b), a.max(b));
        (hi > lo && hi < self.doc.palette.len()).then_some((lo, hi))
    }

    /// Colours the Shading ink steps through: the selected range, or the
    /// whole palette.
    pub fn shade_ramp(&self) -> Vec<Px> {
        let p = &self.doc.palette;
        let cols = match self.palette_range() {
            Some((lo, hi)) => &p[lo..=hi],
            None => &p[..],
        };
        cols.iter().map(|c| c.to_u8()).collect()
    }

    /// Primary colour to the previous / next palette entry.
    pub fn step_palette(&mut self, d: i32) {
        let n = self.doc.palette.len() as i32;
        if n == 0 {
            return;
        }
        let hex = self.primary.to_hex();
        let i = self.doc.palette.iter().position(|c| c.to_hex() == hex).map(|i| i as i32).unwrap_or(if d > 0 { -1 } else { n });
        let j = (i + d).clamp(0, n - 1) as usize;
        self.primary = self.doc.palette[j];
        self.ui.pal_sel = Some((j, j));
    }

    /// Change the palette as one undo step.
    fn edit_palette(&mut self, label: &str, f: impl FnOnce(&mut Vec<Rgba>)) {
        let mut p = self.doc.palette.clone();
        f(&mut p);
        p.truncate(palette_io::MAX);
        if p != self.doc.palette {
            self.checkpoint(label);
            self.doc.palette = p;
        }
    }
}

const SW: f32 = 20.0;
const GAP: f32 = 3.0;

/// The palette section: the header holds the entry buttons and the menu.
pub fn palette_section(app: &mut App, ui: &mut Ui) {
    let n = app.doc.palette.len();
    let cell = std::cell::RefCell::new(app);
    widgets::section_icon(
        ui,
        "palette",
        icon::PALETTE,
        &format!("Palette  {n}"),
        |ui| header_buttons(&mut cell.borrow_mut(), ui),
        |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            grid(&mut cell.borrow_mut(), ui)
        },
    );
}

fn header_buttons(app: &mut App, ui: &mut Ui) {
    let n = app.doc.palette.len();
    let range = app.ui.pal_sel.map(|(a, b)| (a.min(b), a.max(b))).filter(|(_, hi)| *hi < n);
    ui.spacing_mut().item_spacing.x = 1.0;
    let btn = |ui: &mut Ui, glyph: &str, enabled: bool, tip: &str| widgets::tip(widgets::icon_button_sized(ui, glyph, enabled, false, vec2(22.0, 22.0), 14.0), tip, None);
    menu(app, ui);
    if btn(ui, icon::MINUS, range.is_some(), "Remove the selected colours").clicked() {
        if let Some((lo, hi)) = range {
            app.edit_palette("Remove Colours", |p| {
                p.drain(lo..=hi);
            });
            app.ui.pal_sel = None;
        }
    }
    let one = range.filter(|(lo, hi)| lo == hi).map(|r| r.0);
    if btn(ui, icon::PENCIL_SIMPLE, one.is_some(), "Set the selected colour to the primary colour").clicked() {
        if let Some(i) = one {
            let c = app.primary;
            app.edit_palette("Edit Colour", |p| p[i] = c.with_alpha(1.0));
        }
    }
    if btn(ui, icon::PLUS, n < palette_io::MAX, "Add the primary colour (after the selection)").clicked() {
        let c = app.primary.with_alpha(1.0);
        let at = range.map(|r| r.1 + 1).unwrap_or(n).min(n);
        app.edit_palette("Add Colour", |p| p.insert(at, c));
        app.ui.pal_sel = Some((at, at));
    }
}

/// One swatch, with the primary (top-left) / secondary (bottom-right)
/// corner markers.
fn draw_swatch(ui: &Ui, r: Rect, c: Rgba, hovered: bool, selected: bool, ph: &str, sh: &str) {
    let p = ui.painter();
    p.rect_filled(r, 2.0, c.to_color32(1.0));
    let stroke = if selected { Stroke::new(2.0, Color32::WHITE) } else if hovered { Stroke::new(1.0, Color32::from_white_alpha(180)) } else { Stroke::new(1.0, Color32::from_black_alpha(120)) };
    p.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Inside);
    let hex = c.to_hex();
    let contrast = if c.luma() > 0.55 { Color32::BLACK } else { Color32::WHITE };
    if hex == ph {
        p.add(egui::Shape::convex_polygon(vec![r.left_top(), r.left_top() + vec2(8.0, 0.0), r.left_top() + vec2(0.0, 8.0)], contrast, Stroke::NONE));
    }
    if hex == sh {
        p.add(egui::Shape::convex_polygon(vec![r.right_bottom(), r.right_bottom() - vec2(8.0, 0.0), r.right_bottom() - vec2(0.0, 8.0)], contrast.gamma_multiply(0.7), Stroke::NONE));
    }
}

/// Grid layout for `n` swatches across the available width.
fn layout(ui: &mut Ui, n: usize) -> (Rect, usize, usize) {
    let cols = (((ui.available_width() + GAP) / (SW + GAP)).floor() as usize).max(1);
    let rows = n.div_ceil(cols).max(1);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (SW + GAP) - GAP), Sense::hover());
    (area, cols, rows)
}

fn grid(app: &mut App, ui: &mut Ui) {
    let n = app.doc.palette.len();
    let range = app.ui.pal_sel.map(|(a, b)| (a.min(b), a.max(b))).filter(|(_, hi)| *hi < n);
    let (area, cols, rows) = layout(ui, n);
    let rect_of = |i: usize| Rect::from_min_size(area.min + vec2((i % cols) as f32 * (SW + GAP), (i / cols) as f32 * (SW + GAP)), vec2(SW, SW));
    let (ph, sh) = (app.primary.to_hex(), app.secondary.to_hex());
    let mut clicked: Option<(usize, bool, bool)> = None;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for i in 0..n {
        let r = rect_of(i);
        let resp = ui.interact(r, ui.id().with(("swatch", i)), Sense::click_and_drag());
        let c = app.doc.palette[i];
        let selected = range.is_some_and(|(lo, hi)| i >= lo && i <= hi);
        draw_swatch(ui, r, c, resp.hovered(), selected, &ph, &sh);
        if resp.drag_started() {
            app.ui.pal_drag = Some(i);
        }
        let resp = widgets::tip(resp, &format!("{i}  {}", c.to_hex()), None);
        if resp.clicked() {
            clicked = Some((i, false, ui.input(|i| i.modifiers.shift)));
        } else if resp.secondary_clicked() {
            clicked = Some((i, true, false));
        }
    }
    // Reordering: an insertion bar where the swatch would land.
    if let Some(from) = app.ui.pal_drag {
        let to = pointer.map(|p| {
            let col = (((p.x - area.left()) / (SW + GAP)).round() as usize).min(cols);
            let row = (((p.y - area.top()) / (SW + GAP)).floor().max(0.0) as usize).min(rows - 1);
            (row * cols + col).min(n)
        });
        if let Some(to) = to.filter(|_| n > 0) {
            let (x, r) = if to < n { (rect_of(to).left() - GAP / 2.0, rect_of(to)) } else { (rect_of(n - 1).right() + GAP / 2.0, rect_of(n - 1)) };
            ui.painter().vline(x, r.y_range(), Stroke::new(2.0, theme::ACCENT));
        }
        if !ui.input(|i| i.pointer.any_down()) {
            app.ui.pal_drag = None;
            if let Some(to) = to.filter(|t| *t != from && *t != from + 1) {
                app.edit_palette("Reorder Palette", |p| {
                    let c = p.remove(from);
                    let at = if to > from { to - 1 } else { to };
                    p.insert(at, c);
                });
                let at = if to > from { to - 1 } else { to };
                app.ui.pal_sel = Some((at, at));
            }
        }
    }
    if let Some((i, secondary, extend)) = clicked {
        let c = app.doc.palette[i];
        if secondary {
            app.secondary = c;
        } else {
            app.primary = c;
            app.ui.pal_sel = match (extend, app.ui.pal_sel) {
                (true, Some((a, _))) => Some((a, i)),
                _ => Some((i, i)),
            };
        }
    }
    if let Some((lo, hi)) = app.palette_range() {
        ui.label(RichText::new(format!("{} colours selected: the Shading ramp", hi - lo + 1)).size(theme::FONT_SM).color(theme::TEXT_FAINT));
    }
}


/// Colours used in the document, most used first: click for the primary
/// colour, right-click for the secondary.
pub fn document_section(app: &mut App, ui: &mut Ui) {
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for o in &app.doc.objects {
            (o.id, o.vol.rev).hash(&mut h);
        }
        h.finish()
    };
    let cols = match &app.ui.doc_colours {
        Some((k, c)) if *k == key => c.clone(),
        _ => {
            let c = std::sync::Arc::new(palette_io::used(&app.doc));
            app.ui.doc_colours = Some((key, c.clone()));
            c
        }
    };
    let missing = cols.iter().filter(|c| !app.doc.palette.iter().any(|p| p.to_hex() == c.to_hex())).count();
    let cell = std::cell::RefCell::new(app);
    widgets::section_icon(
        ui,
        "doc_colours",
        icon::CUBE,
        &format!("Document colours  {}", cols.len()),
        |ui| {
            let app = &mut *cell.borrow_mut();
            let r = widgets::icon_button_sized(ui, icon::PLUS, missing > 0, false, vec2(22.0, 22.0), 14.0);
            if widgets::tip(r, &format!("Add to the palette ({missing} not in it)"), None).clicked() {
                app.edit_palette("Add Used Colours", |p| {
                    for c in cols.iter() {
                        if !p.iter().any(|q| q.to_hex() == c.to_hex()) {
                            p.push(*c);
                        }
                    }
                });
            }
        },
        |ui| {
            let app = &mut *cell.borrow_mut();
            if cols.is_empty() {
                ui.label(RichText::new("Nothing painted yet").size(theme::FONT_SM).color(theme::TEXT_FAINT));
                return;
            }
            let (area, ncols, _) = layout(ui, cols.len());
            let (ph, sh) = (app.primary.to_hex(), app.secondary.to_hex());
            for (i, c) in cols.iter().enumerate() {
                let r = Rect::from_min_size(area.min + vec2((i % ncols) as f32 * (SW + GAP), (i / ncols) as f32 * (SW + GAP)), vec2(SW, SW));
                let resp = ui.interact(r, ui.id().with(("doc_swatch", i)), Sense::click());
                draw_swatch(ui, r, *c, resp.hovered(), false, &ph, &sh);
                let in_palette = app.doc.palette.iter().any(|p| p.to_hex() == c.to_hex());
                let resp = widgets::tip(resp, &format!("{}{}", c.to_hex(), if in_palette { "" } else { "  (not in the palette)" }), None);
                if resp.clicked() {
                    app.primary = *c;
                } else if resp.secondary_clicked() {
                    app.secondary = *c;
                }
            }
        },
    );
}

/// The palette menu: presets, files, sorting, colours from the model.
fn menu(app: &mut App, ui: &mut Ui) {
    let r = ui.menu_button(RichText::new(icon::DOTS_THREE).size(15.0), |ui| {
        ui.set_min_width(220.0);
        ui.menu_button(format!("{}  Presets", icon::SWATCHES), |ui| {
            for (name, cols) in palette_io::PRESETS {
                if ui.button(format!("{name}  ({})", cols.len())).clicked() {
                    let p = palette_io::preset(name);
                    app.edit_palette("Load Palette", |cur| *cur = p);
                    app.ui.pal_sel = None;
                    ui.close();
                }
            }
        });
        if ui.button(format!("{}  Load Palette…", icon::FOLDER_OPEN)).on_hover_text("GIMP .gpl, Lospec .hex, JASC .pal, or the colours of an image").clicked() {
            ui.close();
            let f = rfd::FileDialog::new().add_filter("Palettes and images", &["gpl", "hex", "pal", "txt", "png", "gif", "bmp", "jpg", "jpeg"]).pick_file();
            if let Some(f) = f {
                match palette_io::load(&f) {
                    Ok(p) => {
                        let n = p.len();
                        app.edit_palette("Load Palette", |cur| *cur = p);
                        app.ui.pal_sel = None;
                        app.notify(format!("Loaded {n} colours"));
                    }
                    Err(e) => app.notify(format!("Couldn't load the palette: {e}")),
                }
            }
        }
        if ui.button(format!("{}  Save Palette As…", icon::FLOPPY_DISK)).clicked() {
            ui.close();
            let f = rfd::FileDialog::new().add_filter("GIMP palette", &["gpl"]).add_filter("Hex list", &["hex"]).set_file_name("palette.gpl").save_file();
            if let Some(f) = f {
                match palette_io::save(&f, &app.doc.palette) {
                    Ok(()) => app.notify(format!("Saved {}", f.display())),
                    Err(e) => app.notify(format!("Couldn't save the palette: {e}")),
                }
            }
        }
        ui.separator();
        ui.menu_button(format!("{}  Sort", icon::SORT_ASCENDING), |ui| {
            for (s, label) in [(Sort::Hue, "By hue"), (Sort::Lightness, "By lightness"), (Sort::Saturation, "By saturation"), (Sort::Reverse, "Reverse")] {
                if ui.button(label).clicked() {
                    app.edit_palette("Sort Palette", |p| palette_io::sort(p, s));
                    app.ui.pal_sel = None;
                    ui.close();
                }
            }
        });
        if ui.button(format!("{}  Remove Duplicates", icon::COPY)).clicked() {
            app.edit_palette("Remove Duplicates", |p| {
                let mut seen = std::collections::HashSet::new();
                p.retain(|c| seen.insert(c.to_hex()));
            });
            ui.close();
        }
    });
    widgets::tip(r.response, "Palette menu", None);
}
