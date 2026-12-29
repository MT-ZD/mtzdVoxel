//! Properties inspector: options of the active tool (brush shape tiles,
//! size, mirroring, extrude settings), then the document scale and the
//! active object.

use egui::{Color32, Id, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as icon;

use crate::app::{App, Tool};
use crate::sketch::ExtrudeMode;
use crate::tools::BrushShape;
use crate::ui::theme::{self, TEXT_DIM, TEXT_FAINT};
use crate::ui::widgets::{self, Num};

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.mode == crate::pixel::Mode::Pixel {
        pixel_options(app, ui);
        return;
    }
    tool_options(app, ui);
    ui.add_space(8.0);
    document_settings(app, ui);
    ui.add_space(8.0);
    reference_settings(app, ui);
    ui.add_space(8.0);
    object_settings(app, ui);
}

fn heading(ui: &mut Ui, glyph: &str, title: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(14.0).color(theme::ACCENT));
        ui.label(RichText::new(title).size(theme::FONT_LG).strong());
    });
    ui.add_space(4.0);
}

/// Width of one of `n` tiles in a row with `gap` between them: as wide as
/// `max`, narrower when the panel is.
pub fn tile_w(ui: &Ui, n: usize, max: f32, gap: f32) -> f32 {
    let n = n.max(1) as f32;
    ((ui.available_width() - gap * (n - 1.0)) / n).floor().clamp(24.0, max)
}

fn small(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::FONT_SM).color(TEXT_DIM)).wrap());
}

// ---------------------------------------------------------------------------
// Tool options
// ---------------------------------------------------------------------------

fn tool_options(app: &mut App, ui: &mut Ui) {
    let t = app.tool;
    heading(ui, t.icon(), t.name());
    match t {
        Tool::Build | Tool::Erase | Tool::Paint | Tool::Plane => brush_options(app, ui),
        Tool::Fill => {
            paint_target(app, ui);
            widgets::prop_row(ui, "Region", |ui| {
                widgets::segmented(ui, &mut app.fill_contiguous, &[(true, "Contiguous"), (false, "Every match")]);
            });
            small(
                ui,
                match (app.fill_contiguous, app.paint_faces) {
                    (true, true) => "Recolours the connected faces of one colour on the side you click. Shift+click replaces that colour on every face of the object.",
                    (true, false) => "Recolours the colour you click across the connected surface, around corners (or planes on one grid line); paint of other colours stays. Shift+click replaces that colour everywhere in the object.",
                    (false, true) => "Replaces the clicked colour on every face of the object (any side, any piece) and its planes. Shift+click fills only the connected area.",
                    (false, false) => "Replaces the clicked colour in every voxel and plane of the object. Shift+click fills only the connected area.",
                },
            );
            pixel_callout(app, ui);
            colour_row(app, ui);
        }
        Tool::BuildUp => {
            small(ui, "Click a face: the flat patch of connected faces of the same colour grows by one layer, in the colour of each face. Drag outward to add more layers, inward to dig in; right-click removes a layer. Hover to preview.");
        }
        Tool::QuickSketch => {
            let mut paint = app.quick_paint;
            widgets::segmented_tips(
                ui,
                &mut paint,
                &[
                    (false, "Build", "The rectangle grows into layers of voxels (or digs into the face)"),
                    (true, "Paint", "The rectangle paints the surface under it in the primary colour; no voxels are added or removed"),
                ],
                0.0,
            );
            app.quick_paint = paint;
            ui.add_space(4.0);
            if app.quick_paint {
                paint_target(app, ui);
                small(ui, if app.paint_faces {
                    "Click a corner on the model, then the opposite corner (or drag between them): the faces of the surface you clicked take the primary colour, bumps and dips on it included (not surfaces above it). Shift draws a square; Esc or right-click cancels."
                } else {
                    "Click a corner on the model, then the opposite corner (or drag between them): the voxels of the surface you clicked take the primary colour (bumps and dips on it too). Then move the pointer into the face to paint deeper layers (or type a number); click to apply. Shift draws a square; Esc or right-click cancels."
                });
            } else {
                small(ui, "Click a corner on a face or the ground, then the opposite corner (or drag between them). Then move the pointer to raise the rectangle in layers of the primary colour, or into the face to dig; click to apply. Shift draws a square; type a number for an exact height; Esc or right-click cancels. No sketch is kept.");
            }
            colour_row(app, ui);
        }
        Tool::Picker => small(ui, "Click a voxel or plane to make its colour the primary colour."),
        Tool::Select => {
            select_target(app, ui);
            ui.add_space(4.0);
            if app.select_voxels {
                let cells = app.live_voxel_selection();
                let n = cells.len();
                if n > 0 {
                    ui.label(RichText::new(format!("{} selected", app.describe_voxels(&cells))).size(theme::FONT_SM));
                }
                small(ui, if app.ui.xray {
                    "X-ray is on: the box selects every voxel inside it, hidden ones too."
                } else {
                    "The box selects the voxels you can see; turn on X-ray (Z) to select through the model."
                });
                small(ui, &format!("Drag a box to select (Shift adds, {} removes; click picks one). Shift+D duplicates and moves. Shift+P separates them into a new object. Arrows nudge, Page Up/Down vertical, Del deletes, Esc deselects. Right-drag orbits.", crate::commands::CTRL_NAME));
                ui.horizontal(|ui| {
                    if ui.add_enabled(n > 0, egui::Button::new(format!("{}  Delete", icon::TRASH))).clicked() {
                        app.delete_voxels();
                    }
                    if ui.add_enabled(n > 0, egui::Button::new("Deselect")).clicked() {
                        app.set_voxel_selection(Vec::new());
                    }
                });
                ui.horizontal(|ui| {
                    use crate::commands::Cmd;
                    let b = egui::Button::new(format!("{}  Separate", icon::SCISSORS));
                    if widgets::tip(ui.add_enabled(n > 0, b), "Rip the selected voxels out into a new object, in place", Cmd::SeparateVoxels.shortcut_text().as_deref()).clicked() {
                        app.separate_voxels(false);
                    }
                    let b = egui::Button::new(format!("{}  Copy to object", icon::COPY));
                    if widgets::tip(ui.add_enabled(n > 0, b), "Copy the selected voxels into a new object, in place, keeping the originals", Cmd::CopyVoxelsToObject.shortcut_text().as_deref()).clicked() {
                        app.separate_voxels(true);
                    }
                });
                origin_row(app, ui, n > 0);
            } else {
                small(ui, &format!("Click an object, or the size reference, or drag a box to select (Shift adds, {} removes). Arrow keys nudge by a voxel, Shift by a meter, Page Up/Down vertically. M switches to voxel box selection.", crate::commands::CTRL_NAME));
            }
            ui.add_space(6.0);
            transform_rows(app, ui);
            ui.add_space(6.0);
            ui.label(RichText::new("MOVE").size(10.5).color(TEXT_DIM));
            move_help(ui);
        }
        Tool::SketchSelect | Tool::SketchRect | Tool::SketchCircle | Tool::SketchPolygon => sketch_options(app, ui),
        Tool::Extrude => extrude_options(app, ui),
        Tool::Orbit => small(ui, "Drag to orbit, Shift+drag to pan, scroll to zoom. The middle and right buttons orbit with any tool; Space+drag pans."),
    }
}

/// Pixel mode: the tool's options, colours, and the patch.
fn pixel_options(app: &mut App, ui: &mut Ui) {
    let t = app.pixel.tool;
    heading_tip(ui, t.icon(), t.name(), t.hint());
    use crate::pixel::{Ink, Tool as P};
    if t.has_size() {
        widgets::prop_row(ui, "Size", |ui| {
            widgets::segmented_tips(ui, &mut app.pixel.size, &[(1, "1", ""), (2, "2", ""), (3, "3", ""), (4, "4", ""), (6, "6", ""), (8, "8", "")], 0.0);
        });
        widgets::prop_row(ui, "Tip", |ui| {
            widgets::segmented_tips(ui, &mut app.pixel.round, &[(false, icon::SQUARE, "Square tip"), (true, icon::CIRCLE, "Round tip")], 0.0);
            if matches!(t, P::Pencil | P::Eraser) {
                ui.add_space(8.0);
                widgets::tip(ui.checkbox(&mut app.pixel.pixel_perfect, "Pixel perfect"), "Size 1 strokes drop the inner corner of each L-shaped step, for clean one-pixel lines", None);
            }
        });
    }
    if t.has_fill() {
        widgets::prop_row(ui, "Style", |ui| {
            widgets::segmented(ui, &mut app.pixel.filled, &[(false, "Outline"), (true, "Filled")]);
        });
    }
    if matches!(t, P::Pencil | P::Line | P::Rect | P::Ellipse | P::Fill) {
        widgets::prop_row(ui, "Ink", |ui| {
            widgets::segmented_tips(
                ui,
                &mut app.pixel.ink,
                &[
                    (Ink::Simple, Ink::Simple.label(), "Opaque colours replace the pixels; translucent ones blend over them"),
                    (Ink::LockAlpha, Ink::LockAlpha.label(), "Only recolours pixels that aren't transparent, and keeps their transparency"),
                    (Ink::Shading, Ink::Shading.label(), "Steps each pixel along the palette: left button forward, right button back. Shift+click swatches to pick the ramp"),
                ],
                0.0,
            );
        });
    }
    if t == P::Fill || t == P::Wand {
        widgets::prop_row(ui, "Region", |ui| {
            widgets::segmented(ui, &mut app.pixel.contiguous, &[(true, "Contiguous"), (false, "Every match")]);
        });
        widgets::prop_row(ui, "Sample", |ui| {
            widgets::segmented(ui, &mut app.pixel.fill_all, &[(false, "Layer"), (true, "All layers")]);
        });
    }
    if t == P::Picker {
        widgets::prop_row(ui, "Sample", |ui| {
            widgets::segmented(ui, &mut app.pixel.pick_layer, &[(false, "All layers"), (true, "Layer")]);
        });
    }
    if t.selects() {
        let before = app.settings.pixel_rotsprite;
        widgets::prop_row(ui, "Turning", |ui| {
            widgets::segmented_tips(
                ui,
                &mut app.settings.pixel_rotsprite,
                &[
                    (false, "Fast", "Nearest neighbour: quick, but edges get jagged"),
                    (true, "RotSprite", "Smooth pixel-art rotation: enlarges with Scale2x first so lines stay clean"),
                ],
                0.0,
            );
        });
        if before != app.settings.pixel_rotsprite {
            crate::ui::pixel_canvas::set_smooth(app, app.settings.pixel_rotsprite);
        }
        small(ui, "Shift adds, Alt subtracts, both intersect · handles scale and turn · right-click for flip, rotate and more");
    }
    colour_row(app, ui);
    let Some(s) = app.pixel_stack() else { return };
    let (patch, n) = (s.patch, s.layers.len());
    let name = app.doc.get(patch.obj).map(|o| o.name.clone()).unwrap_or_default();
    widgets::section_icon(ui, "pixel_patch", icon::CHECKERBOARD, "Patch", |_| {}, |ui| {
        let r = ui.add(egui::Label::new(RichText::new(format!("{name} · {} · {} × {} px · {n} layer{}", patch.describe(), patch.size[0], patch.size[1], if n == 1 { "" } else { "s" })).size(theme::FONT_SM).color(TEXT_DIM)).wrap());
        r.on_hover_text(match patch.kind {
            crate::patch::Kind::Faces { .. } | crate::patch::Kind::Project { .. } => "Transparent pixels show the voxels' own colours; dark cells have no face to paint.",
            crate::patch::Kind::Planes => "Transparent pixels remove planes; painting anywhere adds them.",
        });
    });
}

/// Tool heading whose hint shows on hover (the status bar has it too).
fn heading_tip(ui: &mut Ui, glyph: &str, title: &str, tip: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(14.0).color(theme::ACCENT));
        ui.label(RichText::new(title).size(theme::FONT_LG).strong()).on_hover_text(tip);
    });
    ui.add_space(4.0);
}

/// The colours: primary / secondary chips (X swaps) and the eyedropper,
/// then the palette, the document's colours and the picker as sections.
fn colour_row(app: &mut App, ui: &mut Ui) {
    ui.add_space(8.0);
    let flash = ((app.now - app.ui.swap_flash) / 0.6).clamp(0.0, 1.0) as f32;
    if flash < 1.0 {
        ui.ctx().request_repaint();
    }
    ui.horizontal(|ui| {
        // Aseprite-style overlapping squares: the primary in front.
        let (r, resp) = ui.allocate_exact_size(vec2(44.0, 36.0), Sense::click());
        let fg = Rect::from_min_size(r.min, vec2(26.0, 26.0));
        let bg = Rect::from_min_size(r.min + vec2(14.0, 10.0), vec2(26.0, 26.0));
        let p = ui.painter();
        for (rect, c) in [(bg, app.secondary), (fg, app.primary)] {
            crate::color::checkerboard(&p.with_clip_rect(rect), rect, 6.0);
            p.rect_filled(rect, 4.0, c.to_color32(1.0));
            p.rect_stroke(rect, 4.0, Stroke::new(1.0, Color32::from_black_alpha(200)), egui::StrokeKind::Outside);
            p.rect_stroke(rect, 4.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
        }
        if flash < 1.0 {
            p.rect_stroke(r.expand(2.0), 6.0, Stroke::new(2.0, theme::ACCENT.gamma_multiply(1.0 - flash)), egui::StrokeKind::Inside);
        }
        let on_bg = resp.interact_pointer_pos().is_some_and(|q| !fg.contains(q));
        if widgets::tip(resp, "Primary (front) and secondary colour: click the secondary to swap", Some("X")).clicked() && on_bg {
            let ctx = ui.ctx().clone();
            app.run_cmd(crate::commands::Cmd::SwapColors, &ctx);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(2.0);
            ui.label(RichText::new(app.primary.to_hex()).size(theme::FONT_SM).color(theme::TEXT));
            ui.label(RichText::new(app.secondary.to_hex()).size(theme::FONT_SM).color(TEXT_FAINT));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            eyedropper_button(app, ui);
            if widgets::tip(widgets::mini_icon(ui, icon::ARROWS_LEFT_RIGHT, TEXT_DIM), "Swap colours", Some("X")).clicked() {
                let ctx = ui.ctx().clone();
                app.run_cmd(crate::commands::Cmd::SwapColors, &ctx);
            }
        });
    });
    ui.add_space(8.0);
    crate::ui::swatches::palette_section(app, ui);
    crate::ui::swatches::document_section(app, ui);
    widgets::section_icon(ui, "colour_picker", icon::EYEDROPPER_SAMPLE, "Colour picker", |_| {}, |ui| {
        crate::color::color_picker(ui, &mut app.primary, Id::new("props_primary_picker"));
    });
}

/// One-shot eyedropper next to the colour chips: the next click on the
/// model picks a colour, then the previous tool comes back.
pub fn eyedropper_button(app: &mut App, ui: &mut Ui) {
    let on = app.tool == Tool::Picker;
    let (er, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(er, 5.0, if on { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
    if on {
        p.rect_stroke(er, 5.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
    }
    p.text(er.center(), egui::Align2::CENTER_CENTER, icon::EYEDROPPER, egui::FontId::proportional(16.0), if on { theme::ACCENT } else if resp.hovered() { theme::TEXT } else { TEXT_DIM });
    if widgets::tip_long(resp, "Pick colour from model", Some("I"), "Click a voxel, face or plane to make its colour the primary colour, then return to the previous tool. Alt+click does the same with the brush tools.").clicked() {
        app.set_tool(Tool::Picker);
    }
}

/// Direction tiles: follow the clicked face, or a fixed X / Y / Z normal.
fn axis_tiles(ui: &mut Ui, value: &mut Option<u8>, what: &str, auto: bool) -> bool {
    let mut changed = false;
    let w = tile_w(ui, if auto { 4 } else { 3 }, 52.0, 6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        // Display order X, Y, Z (Z up).
        for opt in [None, Some(0u8), Some(2), Some(1)] {
            if opt.is_none() && !auto {
                continue;
            }
            let sel = *value == opt;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 6.0, if sel { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
            if sel {
                p.rect_stroke(r, 6.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let c = r.center() - vec2(0.0, 5.0);
            let s = 10.0;
            let iso = |x: f32, y: f32, z: f32| -> Pos2 { pos2(c.x + (x - z) * s * 0.866, c.y + (x + z) * s * 0.5 - y * s) };
            let label = match opt {
                None => {
                    // A cube with its clicked face highlighted.
                    let col = Color32::from_gray(0x90);
                    shape_glyph(p, Rect::from_center_size(c, vec2(34.0, 34.0)), BrushShape::Cube, col);
                    p.text(c + vec2(6.0, 4.0), egui::Align2::CENTER_CENTER, icon::CURSOR_CLICK, egui::FontId::proportional(13.0), Color32::WHITE);
                    "Auto"
                }
                Some(a) => {
                    let quad = match a {
                        0 => [iso(0.0, -1.0, -1.0), iso(0.0, 1.0, -1.0), iso(0.0, 1.0, 1.0), iso(0.0, -1.0, 1.0)],
                        1 => [iso(-1.0, 0.0, -1.0), iso(1.0, 0.0, -1.0), iso(1.0, 0.0, 1.0), iso(-1.0, 0.0, 1.0)],
                        _ => [iso(-1.0, -1.0, 0.0), iso(1.0, -1.0, 0.0), iso(1.0, 1.0, 0.0), iso(-1.0, 1.0, 0.0)],
                    };
                    let col = crate::axes::color(a as usize);
                    p.add(egui::Shape::convex_polygon(quad.to_vec(), col.gamma_multiply(if sel { 0.9 } else { 0.6 }), Stroke::new(1.0, col)));
                    crate::axes::name(a as usize)
                }
            };
            p.text(r.center_bottom() - vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(10.0), if sel { theme::TEXT } else { TEXT_DIM });
            let tip = match opt {
                None => format!("{what} on the face you click"),
                Some(a) => {
                    let n = crate::axes::name(a as usize);
                    format!("{what} on the {} (normal along {n}) · key {n}", crate::axes::plane_name(a as usize))
                }
            };
            if widgets::tip(resp, &tip, None).clicked() && !sel {
                *value = opt;
                changed = true;
            }
        }
    });
    changed
}

/// Voxel / face target tiles for Paint and Fill.
fn paint_target(app: &mut App, ui: &mut Ui) {
    let w = tile_w(ui, 2, 78.0, 6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for faces in [false, true] {
            let sel = app.paint_faces == faces;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 6.0, if sel { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
            if sel {
                p.rect_stroke(r, 6.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let c = r.center() - vec2(0.0, 6.0);
            let s = 7.0; // the cube spans 4·s: keep it above the label, inside the tile
            let iso = |x: f32, y: f32, z: f32| -> Pos2 { pos2(c.x + (x - z) * s * 0.866, c.y + (x + z) * s * 0.5 - y * s) };
            let col = app.primary.to_color32(1.0);
            let grey = Color32::from_gray(0x80);
            let (top, left, right) = if faces { (col, grey.gamma_multiply(0.75), grey.gamma_multiply(0.55)) } else { (col, col.gamma_multiply(0.72), col.gamma_multiply(0.5)) };
            let poly = |pts: Vec<Pos2>, fill: Color32| p.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.0, Color32::from_black_alpha(90))));
            poly(vec![iso(-1.0, 1.0, -1.0), iso(1.0, 1.0, -1.0), iso(1.0, 1.0, 1.0), iso(-1.0, 1.0, 1.0)], top);
            poly(vec![iso(-1.0, 1.0, 1.0), iso(1.0, 1.0, 1.0), iso(1.0, -1.0, 1.0), iso(-1.0, -1.0, 1.0)], left);
            poly(vec![iso(1.0, 1.0, -1.0), iso(1.0, 1.0, 1.0), iso(1.0, -1.0, 1.0), iso(1.0, -1.0, -1.0)], right);
            p.text(r.center_bottom() - vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, if faces { "Faces" } else { "Voxels" }, egui::FontId::proportional(10.0), if sel { theme::TEXT } else { TEXT_DIM });
            let tip = if faces { "Paint single faces: only the side you click changes" } else { "Paint whole voxels (every side)" };
            if widgets::tip(resp, tip, None).clicked() {
                app.paint_faces = faces;
            }
        }
    });
}

/// Set the object origin (pivot) at the selection: its middle or the
/// middle of its bottom; clear it.
fn origin_row(app: &mut App, ui: &mut Ui, enabled: bool) {
    use crate::commands::Cmd;
    let what = if app.select_voxels { "the selected voxels" } else { "the object" };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 22.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, "ORIGIN", egui::FontId::proportional(10.5), TEXT_DIM);
        let tip = format!("Put the object's origin (pivot) in the middle of {what}: the export places the model there and rotations turn about it");
        let b = egui::Button::new(format!("{}  Centre", icon::CROSSHAIR)).min_size(vec2(0.0, 22.0));
        if widgets::tip(ui.add_enabled(enabled && Cmd::SetOrigin.enabled(app), b), &tip, Cmd::SetOrigin.shortcut_text().as_deref()).clicked() {
            app.set_origin(false);
        }
        let tip = format!("Put the object's origin at the middle of the bottom of {what} (where it stands)");
        let b = egui::Button::new(format!("{}  Bottom", icon::ALIGN_BOTTOM_SIMPLE)).min_size(vec2(0.0, 22.0));
        if widgets::tip(ui.add_enabled(enabled && Cmd::SetOriginBottom.enabled(app), b), &tip, None).clicked() {
            app.set_origin(true);
        }
        if Cmd::ClearOrigin.enabled(app) {
            let b = egui::Button::new(icon::X).min_size(vec2(22.0, 22.0));
            if widgets::tip(ui.add(b), "Clear the origin: exports use the pivot from the export settings", None).clicked() {
                app.clear_origin();
            }
        }
    });
}

/// Rotate 90° / flip the selection (voxels in Voxels mode, else objects),
/// one button per display axis in its colour.
fn transform_rows(app: &mut App, ui: &mut Ui) {
    use crate::commands::Cmd;
    let has = if app.select_voxels { !app.vox_sel.is_empty() } else { app.active().is_some() };
    if !has {
        return;
    }
    let what = if app.select_voxels { "selection" } else { "object" };
    // Display X, Y, Z → (rotate, flip) commands on the internal axes.
    let cmds = [(Cmd::RotateX, Cmd::FlipX, 0usize), (Cmd::RotateZ, Cmd::FlipZ, 2), (Cmd::RotateY, Cmd::FlipY, 1)];
    for (title, rotate) in [("ROTATE 90°", true), ("FLIP", false)] {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(64.0, 22.0), Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(10.5), TEXT_DIM);
            for (rc, fc, axis) in cmds {
                let cmd = if rotate { rc } else { fc };
                let name = crate::axes::name(axis);
                let col = crate::axes::color(axis);
                let label = format!("{} {name}", if rotate { icon::ARROW_CLOCKWISE } else { icon::FLIP_HORIZONTAL });
                let b = egui::Button::new(RichText::new(label).color(col)).min_size(vec2(44.0, 22.0));
                let tip = if rotate { format!("Rotate the {what} 90° about {name}") } else { format!("Flip the {what} along {name}") };
                if widgets::tip(ui.add_enabled(cmd.enabled(app), b), &tip, cmd.shortcut_text().as_deref()).clicked() {
                    let ctx = ui.ctx().clone();
                    app.run_cmd(cmd, &ctx);
                }
            }
        });
    }
    // Objects: stand them on the floor, centred on the origin.
    if !app.select_voxels {
        origin_row(app, ui, true);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(64.0, 22.0), Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, "PLACE", egui::FontId::proportional(10.5), TEXT_DIM);
            let cmd = Cmd::DropToGround;
            let b = egui::Button::new(format!("{}  Centre on floor", icon::ALIGN_BOTTOM)).min_size(vec2(140.0, 22.0));
            let tip = if app.selected.len() > 1 { "Stand the selected objects on the floor, centred on the origin (they move together)" } else { "Stand the object on the floor, centred on the origin" };
            if widgets::tip(ui.add_enabled(cmd.enabled(app), b), tip, cmd.shortcut_text().as_deref()).clicked() {
                app.drop_to_ground();
            }
        });
    }
}

/// How to move: G and the gizmo, with their modifier keys as chips.
fn move_help(ui: &mut Ui) {
    let rows: [(&str, &str); 6] = [("G", "move · click or Enter confirms, Esc cancels"), ("R", "rotate in 90° steps (circle the mouse; X / Y / Z axis, type degrees)"), ("X Y Z", "lock to an axis (again: free)"), ("Shift + X Y Z", "lock to a plane"), ("0-9", "type an exact distance (with an axis; - flips)"), ("Gizmo", "drag an arrow, square or the centre; a ring turns")];
    for (k, t) in rows {
        ui.horizontal(|ui| {
            let g = ui.painter().layout_no_wrap(k.to_string(), egui::FontId::proportional(10.5), theme::TEXT);
            let (r, _) = ui.allocate_exact_size(vec2(g.size().x.max(14.0) + 10.0, 18.0), Sense::hover());
            ui.painter().rect_filled(r, 4.0, theme::BG_INPUT);
            ui.painter().galley(r.center() - g.size() * 0.5, g, theme::TEXT);
            ui.label(RichText::new(t).size(theme::FONT_SM).color(TEXT_DIM));
        });
    }
}

/// Select tool target: whole objects, or voxels (box selection).
fn select_target(app: &mut App, ui: &mut Ui) {
    let w = tile_w(ui, 2, 78.0, 6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for voxels in [false, true] {
            let sel = app.select_voxels == voxels;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 6.0, if sel { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
            if sel {
                p.rect_stroke(r, 6.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let c = r.center() - vec2(0.0, 6.0);
            let grey = Color32::from_gray(0x90);
            if voxels {
                // A row of small cubes with one on top; the middle column
                // selected inside a box. Sized to stay inside the tile.
                let s = 7.0;
                let c = c + vec2(0.0, 3.0);
                for (i, (dx, dy)) in [(-1.0f32, 0.0f32), (1.0, 0.0), (0.0, 0.0), (0.0, -1.0)].iter().enumerate() {
                    let q = c + vec2(dx * s * 1.25, dy * s * 1.0);
                    let col = if i >= 2 { theme::ACCENT } else { grey };
                    shape_glyph(p, Rect::from_center_size(q, vec2(s * 1.6, s * 1.6)), BrushShape::Cube, col);
                }
                let b = Rect::from_center_size(c + vec2(0.0, -s * 0.5), vec2(s * 1.5, s * 2.5));
                p.rect_stroke(b, 1.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Outside);
            } else {
                shape_glyph(p, Rect::from_center_size(c, vec2(26.0, 26.0)), BrushShape::Cube, if sel { theme::ACCENT } else { grey });
            }
            p.text(r.center_bottom() - vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, if voxels { "Voxels" } else { "Objects" }, egui::FontId::proportional(10.0), if sel { theme::TEXT } else { TEXT_DIM });
            let tip = if voxels { "Box-select voxels and move them" } else { "Select and move whole objects" };
            if widgets::tip(resp, tip, Some(if voxels { "M" } else { "V" })).clicked() {
                app.select_voxels = voxels;
            }
        }
    });
}

/// A small isometric picture of a brush shape.
fn shape_glyph(p: &egui::Painter, r: Rect, shape: BrushShape, col: Color32) {
    let c = r.center();
    // The iso cube spans 4·s high and 3.5·s wide: keep it inside `r`.
    let s = (r.height() / 4.6).min(r.width() / 4.0);
    let top = col;
    let left = col.gamma_multiply(0.72);
    let right = col.gamma_multiply(0.5);
    let iso = |x: f32, y: f32, z: f32| -> Pos2 { pos2(c.x + (x - z) * s * 0.866, c.y + (x + z) * s * 0.5 - y * s) };
    let poly = |pts: Vec<Pos2>, fill: Color32| p.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.0, Color32::from_black_alpha(90))));
    match shape {
        BrushShape::Cube => {
            poly(vec![iso(-1.0, 1.0, -1.0), iso(1.0, 1.0, -1.0), iso(1.0, 1.0, 1.0), iso(-1.0, 1.0, 1.0)], top);
            poly(vec![iso(-1.0, 1.0, 1.0), iso(1.0, 1.0, 1.0), iso(1.0, -1.0, 1.0), iso(-1.0, -1.0, 1.0)], left);
            poly(vec![iso(1.0, 1.0, -1.0), iso(1.0, 1.0, 1.0), iso(1.0, -1.0, 1.0), iso(1.0, -1.0, -1.0)], right);
        }
        BrushShape::Sphere => {
            p.circle_filled(c, s * 1.75, left);
            p.circle_filled(c + vec2(-s * 0.45, -s * 0.5), s * 0.9, top);
            p.circle_stroke(c, s * 1.75, Stroke::new(1.0, Color32::from_black_alpha(90)));
        }
        BrushShape::Cylinder => {
            let rx = s * 1.6;
            let ry = s * 0.7;
            let h = s * 1.7;
            let body = Rect::from_min_max(pos2(c.x - rx, c.y - h * 0.5), pos2(c.x + rx, c.y + h * 0.5));
            p.rect_filled(body, 0.0, left);
            p.add(egui::Shape::ellipse_filled(pos2(c.x, body.bottom()), vec2(rx, ry), left));
            p.add(egui::Shape::ellipse_filled(pos2(c.x, body.top()), vec2(rx, ry), top));
        }
        BrushShape::Diamond => {
            let t = iso(0.0, 1.9, 0.0);
            let b = iso(0.0, -1.9, 0.0);
            let (l, f, rr) = (iso(-1.4, 0.0, 1.4), iso(1.4, 0.0, 1.4), iso(1.4, 0.0, -1.4));
            poly(vec![t, l, f], top);
            poly(vec![t, f, rr], top.gamma_multiply(0.85));
            poly(vec![b, f, l], left);
            poly(vec![b, rr, f], right);
        }
    }
}

fn shape_tiles(app: &mut App, ui: &mut Ui) {
    let w = tile_w(ui, BrushShape::ALL.len(), 52.0, 6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for s in BrushShape::ALL {
            let sel = app.brush.shape == s;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 6.0, if sel { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
            if sel {
                p.rect_stroke(r, 6.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            shape_glyph(p, r, s, if sel { app.primary.to_color32(1.0) } else { Color32::from_gray(0xB8) });
            if widgets::tip(resp, s.label(), None).clicked() {
                app.brush.shape = s;
            }
        }
    });
}

fn brush_options(app: &mut App, ui: &mut Ui) {
    if app.tool == Tool::Paint {
        paint_target(app, ui);
        ui.add_space(4.0);
    }
    if app.tool == Tool::Plane {
        ui.label(RichText::new("DIRECTION").size(10.5).color(TEXT_DIM));
        axis_tiles(ui, &mut app.plane_axis, "Planes", true);
        ui.add_space(4.0);
    }
    shape_tiles(app, ui);
    ui.add_space(6.0);
    let mut size = app.brush.size as f32;
    if widgets::slider_row(ui, "Size", &mut size, 1.0..=64.0, " vox") {
        app.brush.size = size.round() as i32;
    }
    ui.label(RichText::new(format!("{} across", app.doc.fmt_len(app.brush.size as f64))).size(theme::FONT_SM).color(TEXT_FAINT));
    widgets::prop_row(ui, "Mirror", |ui| {
        for i in crate::axes::ORDER {
            let axis = &crate::axes::name(i);
            let on = app.brush.mirror[i];
            let b = egui::Button::new(RichText::new(*axis).size(theme::FONT_SM).color(if on { Color32::WHITE } else { TEXT_DIM })).fill(if on { theme::ACCENT_DIM } else { theme::BG_INPUT }).min_size(vec2(28.0, 20.0));
            if widgets::tip(ui.add(b), &format!("Mirror across {axis} = 0"), None).clicked() {
                app.brush.mirror[i] = !on;
            }
        }
    });
    if app.tool == Tool::Build {
        small(ui, if app.settings.right_drag_fly {
            "Strokes follow the surface as it was when you pressed, so they never pile up toward you. Ctrl+click or Ctrl+drag erases."
        } else {
            "Strokes follow the surface as it was when you pressed, so they never pile up toward you. Right-click or right-drag on voxels erases."
        });
    }
    if app.tool == Tool::Erase {
        small(ui, "A stroke removes the surface under the pointer as it was when you pressed; holding still never digs deeper. Click again to go further.");
    }
    if app.tool == Tool::Plane {
        let mut lift = app.plane_lift as f64;
        if widgets::num_field(ui, "Lift", &mut lift, Num::default().range(0.0, 16.0).decimals(0).suffix(" vox"), 140.0).changed() {
            app.plane_lift = lift as i32;
        }
        small(ui, "How far from a voxel face a new plane sits (0 = flat on it, covering the face). Planes have no thickness and export double-sided.");
    }
    if app.tool == Tool::Paint {
        pixel_callout(app, ui);
    }
    if app.tool != Tool::Erase {
        colour_row(app, ui);
    }
}

/// Points the colour tools at the Pixel mode.
fn pixel_callout(app: &mut App, ui: &mut Ui) {
    ui.add_space(6.0);
    egui::Frame::new().fill(theme::ACCENT.gamma_multiply(0.12)).stroke(Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.35))).corner_radius(6).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::CHECKERBOARD).size(16.0).color(theme::ACCENT));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new("Detailed painting?").size(theme::FONT_MD).strong());
                small(ui, "Open a surface as a flat pixel canvas with layers, shapes and pixel tools.");
            });
        });
        ui.add_space(2.0);
        let r = ui.add(egui::Button::new(format!("{}  Paint as Pixels", icon::CURSOR_CLICK)).min_size(vec2(ui.available_width(), 24.0)));
        if widgets::tip(r, "Then click a surface", Some("Shift+Tab over it")).clicked() {
            app.start_surface_pick();
        }
    });
}

fn sketch_options(app: &mut App, ui: &mut Ui) {
    ui.label(RichText::new("SKETCH PLANE").size(10.5).color(TEXT_DIM));
    let current = app.sketch.active.and_then(|id| app.doc.sketch(id)).map(|s| s.plane.axis);
    let mut axis = current;
    if axis_tiles(ui, &mut axis, "Sketch", false) {
        if let Some(a) = axis {
            app.choose_sketch_axis(a);
        }
    }
    if current.is_none() {
        let step = if app.sketch.anchor.is_none() { "1. Click a face or the ground where the sketch starts." } else { "2. Press X, Y or Z (or click a tile) to put the plane through that point." };
        small(ui, step);
    }
    ui.add_space(4.0);
    widgets::prop_row(ui, "Snap", |ui| {
        let mut s = app.sketch.snap;
        if widgets::segmented(ui, &mut s, &[(1.0, "1 vox"), (0.5, "½ vox"), (0.0, "Free")]) {
            app.sketch.snap = s;
        }
    });
    if matches!(app.tool, Tool::SketchRect | Tool::SketchCircle | Tool::SketchPolygon) {
        widgets::prop_row(ui, "Draw", |ui| {
            widgets::segmented(ui, &mut app.sketch.construction, &[(false, "Profile"), (true, "Construction")]);
        });
        small(ui, "Construction shapes are dashed guides for constraints and dimensions; they're never extruded. K switches.");
    }
    if app.tool == Tool::SketchSelect {
        shape_editor(app, ui);
        ui.add_space(6.0);
    }
    if app.sketch.active.is_some() {
        constraints_section(app, ui);
        ui.add_space(6.0);
    }
    match app.sketch.active.and_then(|id| app.doc.sketch(id)).cloned() {
        Some(s) => {
            ui.label(RichText::new(format!("{} on {} · {} shape{}", s.name, s.plane.name(), s.shapes.len(), if s.shapes.len() == 1 { "" } else { "s" })).size(theme::FONT_SM));
            small(ui, "Overlapping shapes cut holes into each other. V edits shapes, E extrudes, F looks at the sketch, Esc leaves sketch mode.");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, &format!("{}  Extrude…", icon::ARROW_FAT_LINE_UP)).clicked() {
                    app.set_tool(Tool::Extrude);
                }
                let r = ui.button(format!("{}  Make Plane", icon::SQUARE_HALF));
                if widgets::tip(r, "Fill the profile with zero-thickness planes", None).clicked() && !s.shapes.is_empty() {
                    let keep = app.extrude;
                    app.extrude.mode = ExtrudeMode::Plane;
                    app.apply_extrude();
                    app.extrude = keep;
                }
                if ui.button("Finish").clicked() {
                    app.finish_sketch();
                }
            });
        }
        None => {}
    }
}

/// Numeric editing of the selected sketch shapes (CAD style).
fn shape_editor(app: &mut App, ui: &mut Ui) {
    use crate::sketch::Shape;
    let Some(sk) = app.sketch.active.and_then(|id| app.doc.sketch(id)).cloned() else { return };
    let sel: Vec<usize> = app.sketch.selected.iter().copied().filter(|i| *i < sk.shapes.len()).collect();
    if sel.is_empty() {
        small(ui, &format!("Click a point, line or circle to pick it, inside a shape to select it; Shift adds. Drag to move; {}+A selects all.", crate::commands::CTRL_NAME));
        return;
    }
    ui.add_space(4.0);
    // Profile or construction (dashed guides, never extruded).
    let all = sel.iter().all(|i| sk.is_construction(*i));
    let any = sel.iter().any(|i| sk.is_construction(*i));
    widgets::prop_row(ui, "Use as", |ui| {
        let mut c = all;
        let changed = widgets::segmented(ui, &mut c, &[(false, "Profile"), (true, "Construction")]);
        if changed {
            app.checkpoint(if c { "Construction" } else { "Not Construction" });
            if let Some(s) = app.doc.sketch_mut(sk.id) {
                for i in &sel {
                    s.set_construction(*i, c);
                }
            }
        }
        if any && !all {
            ui.label(RichText::new("mixed").size(theme::FONT_SM).color(TEXT_FAINT));
        }
    });
    // Fields use the display axes (Z up): their names, signs and order.
    let (u, v) = sk.plane.axes();
    let (nu, nv) = (crate::axes::name(u), crate::axes::name(v));
    let (su, sv) = (crate::axes::sign(u) as f64, crate::axes::sign(v) as f64);
    let to_d = |p: glam::DVec2| glam::DVec2::new(p.x * su, p.y * sv);
    let v_first = crate::axes::ORDER.iter().position(|a| *a == v) < crate::axes::ORDER.iter().position(|a| *a == u);
    if sel.len() == 1 {
        let i = sel[0];
        let shape = sk.shapes[i].clone();
        ui.label(RichText::new(shape.kind_name().to_uppercase()).size(10.5).color(TEXT_DIM));
        let num = Num::default().decimals(1).suffix(" vox");
        let mut new = shape.clone();
        let field = |ui: &mut Ui, label: &str, v: &mut f64, min: f64| -> bool {
            let mut x = *v;
            let ch = widgets::num_field(ui, label, &mut x, num.range(min, 1e6), 118.0).changed();
            if ch {
                *v = x;
            }
            ch
        };
        // A display point as two fields in display order.
        let pair = |ui: &mut Ui, q: &mut glam::DVec2| -> bool {
            let mut ch = false;
            if v_first {
                ch |= field(ui, nv, &mut q.y, -1e6);
                ch |= field(ui, nu, &mut q.x, -1e6);
            } else {
                ch |= field(ui, nu, &mut q.x, -1e6);
                ch |= field(ui, nv, &mut q.y, -1e6);
            }
            ch
        };
        match &shape {
            Shape::Rect { a, b } => {
                let (da, db) = (to_d(*a), to_d(*b));
                let (lo, hi) = (da.min(db), da.max(db));
                let mut pos = lo;
                let (mut w, mut h) = (hi.x - lo.x, hi.y - lo.y);
                let mut ch = false;
                ui.horizontal(|ui| ch |= pair(ui, &mut pos));
                ui.horizontal(|ui| {
                    if v_first {
                        ch |= field(ui, &format!("{nv} size"), &mut h, 0.5);
                        ch |= field(ui, &format!("{nu} size"), &mut w, 0.5);
                    } else {
                        ch |= field(ui, &format!("{nu} size"), &mut w, 0.5);
                        ch |= field(ui, &format!("{nv} size"), &mut h, 0.5);
                    }
                });
                ui.label(RichText::new(format!("{} × {}", app.doc.fmt_len(w), app.doc.fmt_len(h))).size(theme::FONT_SM).color(TEXT_FAINT));
                if ch {
                    let (p0, p1) = (to_d(pos), to_d(pos + glam::DVec2::new(w, h)));
                    new = Shape::Rect { a: p0.min(p1), b: p0.max(p1) };
                }
            }
            Shape::Circle { c, r } => {
                let mut q = to_d(*c);
                let mut d = r * 2.0;
                let mut ch = false;
                ui.horizontal(|ui| ch |= pair(ui, &mut q));
                ch |= field(ui, "Ø", &mut d, 1.0);
                ui.label(RichText::new(format!("Ø {}", app.doc.fmt_len(d))).size(theme::FONT_SM).color(TEXT_FAINT));
                if ch {
                    new = Shape::Circle { c: to_d(q), r: d / 2.0 };
                }
            }
            Shape::Polygon { pts } => {
                let mut pts = pts.clone();
                let mut ch = false;
                for (k, q) in pts.iter_mut().enumerate().take(32) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{}", k + 1)).size(theme::FONT_SM).color(TEXT_FAINT));
                        let mut d = to_d(*q);
                        if pair(ui, &mut d) {
                            *q = to_d(d);
                            ch = true;
                        }
                    });
                }                if ch {
                    new = Shape::Polygon { pts };
                }
            }
        }
        if new != shape {
            let label = "Edit Shape";
            let fresh = app.history.undo.last().map(|s| s.label != label).unwrap_or(true) || !ui.input(|i| i.pointer.any_down());
            if fresh {
                app.checkpoint(label);
            }
            // The typed values are held; constrained geometry follows.
            let (old_p, new_p) = (crate::constraints::params(&shape), crate::constraints::params(&new));
            let held: Vec<usize> = if old_p.len() == new_p.len() { (0..new_p.len()).filter(|k| old_p[*k] != new_p[*k]).collect() } else { (0..new_p.len()).collect() };
            if !app.edit_shapes(&[(i, new, held)]) {
                if fresh {
                    app.history.undo.pop();
                }
                app.notify("The constraints don't allow that value");
            }
        }
    } else {
        ui.label(RichText::new(format!("{} shapes selected", sel.len())).size(theme::FONT_SM));
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if widgets::tip(ui.button(format!("{}  Duplicate", icon::COPY_SIMPLE)), "Duplicate shapes", Some(&format!("{}+D", crate::commands::CTRL_NAME))).clicked() {
            app.duplicate_shapes();
        }
        if widgets::tip(ui.button(format!("{}  Delete", icon::TRASH)), "Delete shapes", Some("Del")).clicked() {
            app.delete_shapes();
        }
    });
}

/// Constraint tiles for the current picks, the degrees of freedom left and
/// the sketch's constraint list.
fn constraints_section(app: &mut App, ui: &mut Ui) {
    use crate::constraints::{Constraint, Kind, Picked};
    let Some(sk) = app.active_sketch().cloned() else { return };
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("CONSTRAINTS").size(10.5).color(TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            match app.sketch_dof() {
                Some(d) if d.free == 0 && !sk.shapes.is_empty() => {
                    ui.label(RichText::new(format!("{}  Fully constrained", icon::CHECK_CIRCLE)).size(theme::FONT_SM).color(crate::viewport::DEFINED));
                }
                Some(d) => {
                    ui.label(RichText::new(format!("{} free", d.free)).size(theme::FONT_SM).color(TEXT_FAINT))
                        .on_hover_text("Degrees of freedom left: how many independent ways the sketch can still move or resize. Shapes with none left turn green.");
                }
                None => {}
            }
        });
    });
    let available = Picked { shapes: &sk.shapes, elems: &app.sketch.elems, selected: &app.sketch.selected }.available();
    let kinds = [Kind::Dimension, Kind::Coincident, Kind::Tangent, Kind::Symmetric, Kind::Align, Kind::Lock, Kind::Equal, Kind::Parallel, Kind::Perpendicular, Kind::Collinear, Kind::Midpoint, Kind::Concentric];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for k in kinds {
            // Bright: applies to the picks now. Every tile works: without
            // fitting picks it starts the tool (pick, it applies).
            let fits = available.contains(&k);
            let active = app.sketch.con_tool == Some(k);
            let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 6.0, if active { theme::ACCENT.gamma_multiply(0.35) } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
            if fits || active {
                p.rect_stroke(r, 6.0, Stroke::new(1.0, if active { theme::ACCENT } else { crate::viewport::CONSTRAINT.gamma_multiply(0.6) }), egui::StrokeKind::Inside);
            }
            let col = if fits || active { crate::viewport::CONSTRAINT } else { Color32::from_gray(0x8A) };
            crate::viewport::paint_glyph(p, Rect::from_center_size(r.center() - vec2(0.0, 3.0), vec2(20.0, 20.0)), k, col, None);
            if let Some(key) = k.key() {
                p.text(r.right_bottom() - vec2(4.0, 2.0), egui::Align2::RIGHT_BOTTOM, key, egui::FontId::proportional(9.0), TEXT_DIM);
            }
            let what = if fits { "applies to the picks".to_string() } else { format!("pick {}", k.prompt()) };
            if widgets::tip(resp, &format!("{} — {what}", k.name()), k.key()).clicked() {
                app.constraint_command(k);
            }
        }
    });
    let picks = app.sketch.elems.len();
    small(ui, &match app.sketch.con_tool {
        Some(k) => format!("{}: pick {}. Enter applies, Esc ends.", k.name(), k.prompt()),
        None if picks > 0 => format!("{picks} picked. Shift-click more points, lines or circles, then choose a constraint."),
        None => "Click any point, line or circle to pick it (Shift adds more), the sketch's origin and axes too. Or choose a constraint first and pick. Double-click a dimension to type a value.".to_string(),
    });
    if sk.constraints.is_empty() {
        return;
    }
    ui.add_space(4.0);
    let (u, v) = sk.plane.axes();
    let names = [crate::axes::name(0), crate::axes::name(1), crate::axes::name(2)];
    let mut delete = None;
    let mut set = None;
    let mut cycle = None;
    for (i, c) in sk.constraints.iter().enumerate() {
        let sel = app.sketch.con_sel == Some(i);
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let along = match c {
                Constraint::AlongU { .. } => Some(vec2(1.0, 0.0)),
                Constraint::AlongV { .. } => Some(vec2(0.0, 1.0)),
                _ => None,
            };
            crate::viewport::paint_glyph(ui.painter(), r, c.kind(), if sel { Color32::WHITE } else { crate::viewport::CONSTRAINT }, along);
            let label = ui.add(egui::Label::new(RichText::new(c.label((names[u], names[v]))).size(theme::FONT_SM).color(if sel { theme::TEXT } else { TEXT_DIM })).sense(Sense::click()));
            if label.clicked() {
                app.sketch.con_sel = Some(i);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::tip(widgets::mini_icon(ui, icon::TRASH_SIMPLE, TEXT_DIM), "Delete constraint", Some("Del")).clicked() {
                    delete = Some(i);
                }
                if matches!(c, Constraint::Distance { .. } | Constraint::DistU { .. } | Constraint::DistV { .. }) && widgets::tip(widgets::mini_icon(ui, icon::ARROWS_CLOCKWISE, TEXT_DIM), "Measure straight / along an axis", None).clicked() {
                    cycle = Some(i);
                }
                if let Some(mut val) = c.value() {
                    let r = ui.add(egui::DragValue::new(&mut val).speed(0.1).range(0.0..=if c.is_angle() { 360.0 } else { 1e6 }).max_decimals(3).suffix(if c.is_angle() { "°" } else { " vox" }));
                    if r.changed() {
                        set = Some((i, val));
                    }
                }
            });
        });
        if sel {
            ui.painter().rect_stroke(row.response.rect.expand(2.0), 4.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Outside);
        }
    }
    if let Some((i, v)) = set {
        app.set_dimension(i, v);
    }
    if let Some(i) = cycle {
        app.cycle_dimension(i);
    }
    if let Some(i) = delete {
        app.delete_constraint(i);
    }
}

fn extrude_options(app: &mut App, ui: &mut Ui) {
    let Some(sk) = app.sketch.active.and_then(|id| app.doc.sketch(id)).cloned() else {
        small(ui, "Pick a sketch in the Sketches panel, or draw one with the sketch tools.");
        return;
    };
    ui.label(RichText::new(format!("{} · {} cells", sk.name, sk.cells().len())).size(theme::FONT_SM));
    ui.add_space(4.0);
    widgets::prop_row(ui, "Mode", |ui| {
        let opts: Vec<(ExtrudeMode, &str)> = ExtrudeMode::ALL.iter().map(|m| (*m, m.label())).collect();
        widgets::segmented(ui, &mut app.extrude.mode, &opts);
    });
    let hint = match app.extrude.mode {
        ExtrudeMode::Plane => "Fills the profile with zero-thickness planes on the sketch plane.",
        ExtrudeMode::Walls => "Zero-thickness planes around the outline, as tall as the depth.",
        _ => "",
    };
    if !hint.is_empty() {
        small(ui, hint);
    }
    if app.extrude.mode != ExtrudeMode::Plane {
        use crate::sketch::Sides;
        widgets::prop_row(ui, "Direction", |ui| {
            let opts: Vec<(Sides, &str)> = Sides::ALL.iter().map(|s| (*s, s.label())).collect();
            widgets::segmented(ui, &mut app.extrude.sides, &opts);
        });
        let two = app.extrude.sides == Sides::Two;
        // One side may go either way; the others measure each side outward.
        let min = if app.extrude.sides == Sides::One { -4096.0 } else { 0.0 };
        let fields: &[(&str, bool)] = if two { &[("Side 1", false), ("Side 2", true)] } else { &[("Depth", false)] };
        for &(name, second) in fields {
            let v = if second { &mut app.extrude.depth2 } else { &mut app.extrude.depth };
            let mut d = *v as f64;
            let r = widgets::num_field(ui, name, &mut d, Num::default().range(min, 4096.0).decimals(0).suffix(" vox"), 150.0);
            if r.changed() {
                *v = d as i32;
            }
            ui.label(RichText::new(app.doc.fmt_len(v.abs() as f64)).size(theme::FONT_SM).color(TEXT_FAINT));
        }
        let hint = match app.extrude.sides {
            Sides::One => "",
            Sides::Symmetric => "The depth to each side of the sketch plane.",
            Sides::Two => "Side 1 goes along the arrow, side 2 the other way.",
        };
        if !hint.is_empty() {
            small(ui, hint);
        }
    }
    if app.extrude.mode != ExtrudeMode::Cut {
        colour_row(app, ui);
    }
    ui.add_space(6.0);
    let label = format!("{}  Apply {}", icon::CHECK, app.extrude.mode.label());
    if widgets::tip(widgets::primary_button(ui, &label), "Apply", Some("Enter")).clicked() {
        app.apply_extrude();
    }
}

// ---------------------------------------------------------------------------
// Document and object
// ---------------------------------------------------------------------------

fn document_settings(app: &mut App, ui: &mut Ui) {
    widgets::section_icon(ui, "doc_scale", icon::RULER, "Scale", |_| {}, |ui| {
        let mut v = app.doc.vpm as f64;
        let r = widgets::num_field(ui, "Voxels / m", &mut v, Num::default().range(1.0, 1024.0).decimals(0), 170.0);
        if r.changed() && !r.dragged() {
            app.set_scale(v as u32);
        }
        if r.drag_stopped() {
            app.set_scale(v as u32);
        }
        ui.label(RichText::new(format!("One voxel = {}", crate::document::fmt_meters(1.0 / app.doc.vpm as f64))).size(theme::FONT_SM).color(TEXT_DIM));
        if let Some((lo, hi)) = app.doc.bounds() {
            let s = crate::axes::size(hi - lo);
            ui.label(RichText::new(format!("Scene {} × {} × {}", app.doc.fmt_len(s.x as f64), app.doc.fmt_len(s.y as f64), app.doc.fmt_len(s.z as f64))).size(theme::FONT_SM).color(TEXT_DIM));
        }
    });
}

/// Picture of a reference kind (stacked cubes or a mannequin).
fn reference_glyph(p: &egui::Painter, r: Rect, kind: crate::document::RefKind, col: Color32) {
    let boxes = kind.boxes();
    // Front view: x and y in meters, 2 m tall into the tile.
    let k = (r.height() - 8.0) / 2.0;
    let base = pos2(r.center().x, r.bottom() - 4.0);
    for (a, b) in boxes {
        let rect = Rect::from_min_max(pos2(base.x + a[0] * k, base.y - b[1] * k), pos2(base.x + b[0] * k, base.y - a[1] * k));
        p.rect_filled(rect, 1.0, col);
        p.rect_stroke(rect, 1.0, Stroke::new(1.0, Color32::from_black_alpha(110)), egui::StrokeKind::Inside);
    }
}

fn reference_settings(app: &mut App, ui: &mut Ui) {
    use crate::document::RefKind;
    let visible = app.doc.reference.visible;
    let eye = if visible { icon::EYE } else { icon::EYE_SLASH };
    let mut toggle = false;
    widgets::section_icon(
        ui,
        "reference",
        icon::PERSON_SIMPLE,
        "Size Reference",
        |ui| {
            if widgets::tip(widgets::mini_icon(ui, eye, TEXT_DIM), "Show / hide", Some("Shift+H")).clicked() {
                toggle = true;
            }
        },
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for kind in [RefKind::Humanoid, RefKind::Cubes] {
                    let sel = app.doc.reference.kind == kind;
                    let (r, resp) = ui.allocate_exact_size(vec2(56.0, 64.0), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, 6.0, if sel { theme::BG_ACTIVE } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT });
                    if sel {
                        p.rect_stroke(r, 6.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
                    }
                    reference_glyph(p, r.shrink(4.0), kind, if sel { Color32::from_rgb(0x9E, 0xB4, 0xD8) } else { Color32::from_gray(0x90) });
                    if widgets::tip(resp, kind.label(), None).clicked() && !sel {
                        app.checkpoint("Reference");
                        app.doc.reference.kind = kind;
                        app.doc.reference.visible = true;
                    }
                }
            });
            small(ui, "Not editable and not exported. Drag it with the Select tool.");
            let pos = app.doc.reference.pos;
            let mut new = pos;
            position_fields(ui, glam::IVec3::from(pos), |v| new = v.into());
            if new != pos {
                if app.history.undo.last().map(|s| s.label != "Move Reference").unwrap_or(true) || !ui.input(|i| i.pointer.any_down()) {
                    app.checkpoint("Move Reference");
                }
                app.doc.reference.pos = new;
            }
        },
    );
    if toggle {
        let ctx = ui.ctx().clone();
        app.run_cmd(crate::commands::Cmd::ToggleReference, &ctx);
    }
}

/// X / Y / Z fields (display axes, Z up) for an internal position.
fn position_fields(ui: &mut Ui, pos: glam::IVec3, mut set: impl FnMut(glam::IVec3)) {
    let d = crate::axes::to_display(pos);
    let mut nd = d;
    ui.horizontal(|ui| {
        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
            let mut v = d[i] as f64;
            if widgets::num_field(ui, axis, &mut v, Num::default().decimals(0), 78.0).changed() {
                nd[i] = v as i32;
            }
        }
    });
    if nd != d {
        set(crate::axes::from_display(nd));
    }
}

fn object_settings(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.active() else { return };
    let (id, name, offset, voxels, planes, bounds) = (o.id, o.name.clone(), o.offset, o.vol.voxel_count(), o.vol.plane_count(), o.vol.bounds());
    widgets::section_icon(ui, "obj_settings", icon::CUBE, &name, |_| {}, |ui| {
        ui.label(RichText::new(format!("{voxels} voxels · {planes} planes")).size(theme::FONT_SM).color(TEXT_DIM));
        if let Some((lo, hi)) = bounds {
            let s = crate::axes::size(hi - lo);
            ui.label(RichText::new(format!("{} × {} × {} vox  ({} × {} × {})", s.x, s.y, s.z, app.doc.fmt_len(s.x as f64), app.doc.fmt_len(s.y as f64), app.doc.fmt_len(s.z as f64))).size(theme::FONT_SM).color(TEXT_DIM));
        }
        ui.add_space(4.0);
        ui.label(RichText::new("POSITION (voxels)").size(10.5).color(TEXT_DIM));
        let mut new = offset;
        position_fields(ui, offset, |v| new = v);
        if new != offset {
            if app.history.undo.last().map(|s| s.label != "Position").unwrap_or(true) || !ui.input(|i| i.pointer.any_down()) {
                app.checkpoint("Position");
            }
            if let Some(o) = app.doc.get_mut(id) {
                o.offset = new;
            }
        }
    });
}
