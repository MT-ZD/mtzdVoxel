//! Vertical Tools column. The sketch tools share a grouped button; its
//! flyout docks beside the column (corner triangle, right-click or
//! press-and-hold), Affinity style.

use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as icon;

use super::theme;
use super::widgets;
use crate::app::{App, Tool};
use crate::commands::Cmd;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Sketch,
}

impl Group {
    pub fn tools(self) -> Vec<Tool> {
        match self {
            Group::Sketch => vec![Tool::SketchRect, Tool::SketchCircle, Tool::SketchPolygon],
        }
    }

    fn title(self) -> &'static str {
        match self {
            Group::Sketch => "Sketch tools",
        }
    }
}

fn tool_tip(r: egui::Response, t: Tool, extra: &str) -> egui::Response {
    let sc = Cmd::Tool(t).meta().keys.iter().map(crate::commands::format_shortcut).collect::<Vec<_>>().join(" / ");
    let body = if extra.is_empty() { t.hint().to_string() } else { format!("{}\n{extra}", t.hint()) };
    widgets::tip_long(r, t.name(), (!sc.is_empty()).then_some(sc.as_str()), &body)
}

fn group_sep(ui: &mut Ui) {
    ui.add_space(3.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.left() + 7.0..=r.right() - 7.0, r.top(), Stroke::new(1.0, theme::BORDER));
    ui.add_space(4.0);
}

/// Width of the Tools column with labels.
pub const LABELLED_W: f32 = 158.0;

/// A group of tools: a titled divider with labels, a plain one without.
fn section(ui: &mut Ui, labels: bool, title: &str, first: bool) {
    if !labels {
        if !first {
            group_sep(ui);
        }
        return;
    }
    ui.add_space(if first { 0.0 } else { 6.0 });
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    ui.painter().text(r.left_center() + vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, title.to_uppercase(), egui::FontId::proportional(9.5), theme::TEXT_FAINT);
}

/// One tool: an icon button, or a row with the icon, name and key.
fn tool_item(ui: &mut Ui, labels: bool, glyph: &str, name: &str, key: &str, selected: bool) -> egui::Response {
    if !labels {
        return widgets::tool_button(ui, glyph, selected);
    }
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click_and_drag());
    let p = ui.painter();
    let bg = if selected {
        theme::ACCENT.gamma_multiply(0.22)
    } else if resp.hovered() {
        theme::BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, theme::radius(), bg);
    if selected {
        p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 5.0), vec2(3.0, r.height() - 10.0)), 1.5, theme::ACCENT);
    }
    let fg = if selected || resp.hovered() { Color32::WHITE } else { theme::TEXT };
    p.text(r.left_center() + vec2(16.0, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(16.0), if selected { theme::ACCENT } else { fg });
    p.text(r.left_center() + vec2(32.0, 0.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(theme::FONT_MD), fg);
    if !key.is_empty() {
        let kr = Rect::from_min_size(r.right_center() - vec2(22.0, 8.0), vec2(16.0, 16.0));
        p.rect_stroke(kr, 3.0, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
        p.text(kr.center(), egui::Align2::CENTER_CENTER, key, egui::FontId::proportional(9.5), theme::TEXT_DIM);
    }
    resp.on_hover_cursor(egui::CursorIcon::Default)
}

/// A model tool's first shortcut, if it's a single key.
fn model_key(t: Tool) -> String {
    Cmd::Tool(t).meta().keys.first().map(crate::commands::format_shortcut).filter(|k| k.chars().count() <= 2).unwrap_or_default()
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let labels = app.settings.tool_labels;
    let frame = egui::Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(5, 8));
    let w = if labels { LABELLED_W } else { theme::TOOLS_W };
    egui::Panel::left("tools").exact_size(w).resizable(false).frame(frame).show(ui, |ui| {
        let full = ui.max_rect().expand2(vec2(5.0, 8.0));
        ui.painter().vline(full.right() - 0.5, full.y_range(), Stroke::new(1.0, theme::SEPARATOR));
        // Labels on / off, at the bottom.
        let toggle = Rect::from_min_size(pos2(full.left() + 5.0, full.bottom() - 34.0), vec2(30.0, 26.0));
        let tr = ui.interact(toggle, ui.id().with("tool_labels"), Sense::click());
        if tr.hovered() {
            ui.painter().rect_filled(toggle, theme::radius(), theme::BG_HOVER);
        }
        ui.painter().text(toggle.center(), egui::Align2::CENTER_CENTER, if labels { icon::CARET_DOUBLE_LEFT } else { icon::CARET_DOUBLE_RIGHT }, egui::FontId::proportional(13.0), if tr.hovered() { theme::TEXT } else { theme::TEXT_DIM });
        if widgets::tip(tr, if labels { "Hide tool names" } else { "Show tool names" }, None).clicked() {
            app.settings.tool_labels = !labels;
        }
        let layout = if labels { egui::Layout::top_down(egui::Align::Min) } else { egui::Layout::top_down(egui::Align::Center) };
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.y = if labels { 1.0 } else { 3.0 };
            let simple = |ui: &mut Ui, app: &mut App, t: Tool| {
                let r = tool_item(ui, labels, t.icon(), t.name(), &model_key(t), app.tool == t);
                if tool_tip(r, t, "").clicked() {
                    app.set_tool(t);
                }
            };
            if app.mode == crate::pixel::Mode::Pixel {
                use crate::pixel::Tool as P;
                for (i, t) in P::ALL.into_iter().enumerate() {
                    match i {
                        0 => section(ui, labels, "Draw", true),
                        2 => section(ui, labels, "Shapes", false),
                        5 => section(ui, labels, "Fill & pick", false),
                        7 => section(ui, labels, "Select", false),
                        10 => section(ui, labels, "Measure", false),
                        _ => {}
                    }
                    let key = format!("{:?}", t.key());
                    let r = tool_item(ui, labels, t.icon(), t.name(), &key, app.pixel.tool == t);
                    if widgets::tip_long(r, t.name(), Some(&key), t.hint()).clicked() {
                        app.pixel.tool = t;
                    }
                }
                ui.add_space(10.0);
                color_chips(app, ui);
                return;
            }
            if app.tool.is_sketch() {
                // Sketch mode: only the sketch tools, with their mode keys.
                let keyed = |ui: &mut Ui, app: &mut App, t: Tool, key: &str| {
                    let r = tool_item(ui, labels, t.icon(), t.name(), key, app.tool == t);
                    if widgets::tip_long(r, t.name(), Some(key), t.hint()).clicked() {
                        app.set_tool(t);
                    }
                };
                section(ui, labels, "Sketch", true);
                keyed(ui, app, Tool::SketchSelect, "V");
                section(ui, labels, "Draw", false);
                keyed(ui, app, Tool::SketchRect, "R");
                keyed(ui, app, Tool::SketchCircle, "C");
                keyed(ui, app, Tool::SketchPolygon, "P");
                section(ui, labels, "Finish", false);
                let r = tool_item(ui, labels, Tool::Extrude.icon(), "Extrude", "E", false);
                if widgets::tip_long(r, "Extrude", Some("E"), "Extrude the sketch: add, cut, paint or make planes").clicked() {
                    app.set_tool(Tool::Extrude);
                }
                let r = tool_item(ui, labels, icon::CHECK, "Finish Sketch", "", false);
                if widgets::tip_long(r, "Finish Sketch", Some("Esc"), "Leave sketch mode; the sketch stays in the Sketches panel").clicked() {
                    app.exit_sketch_mode();
                }
                return;
            }
            section(ui, labels, "Select", true);
            simple(ui, app, Tool::Select);
            section(ui, labels, "Voxels", false);
            simple(ui, app, Tool::Build);
            simple(ui, app, Tool::BuildUp);
            simple(ui, app, Tool::QuickSketch);
            simple(ui, app, Tool::Erase);
            section(ui, labels, "Colour", false);
            simple(ui, app, Tool::Paint);
            simple(ui, app, Tool::Fill);
            if labels {
                // Pixel mode, from here: pick a surface to paint in 2D.
                let r = tool_item(ui, labels, icon::CHECKERBOARD, "Paint as Pixels", "", false);
                if widgets::tip_long(r, "Paint as Pixels", Some("Shift+Tab"), "Click a flat surface or plane to open it in the Pixel mode: a 2D canvas with layers and pixel tools").clicked() {
                    app.start_surface_pick();
                }
                let r = tool_item(ui, labels, icon::PROJECTOR_SCREEN, "Paint Whole Side", "", false);
                if widgets::tip_long(r, "Paint Whole Side (projection)", None, "Paint the selected object from the side facing you as one 2D image: every pixel lands on the first face seen from that side, across steps and separate parts").clicked() {
                    app.run_cmd(crate::commands::Cmd::ProjectSide, ui.ctx());
                }
            }
            section(ui, labels, "Shapes", false);
            simple(ui, app, Tool::Plane);
            if labels {
                // Every sketch tool in the list (no flyout needed).
                for t in Group::Sketch.tools() {
                    simple(ui, app, t);
                }
            } else {
                let shown = if app.tool.is_sketch() { app.tool } else { app.sketch_tool };
                tool_group(app, ui, Group::Sketch, shown);
            }
            simple(ui, app, Tool::Extrude);
            section(ui, labels, "View", false);
            simple(ui, app, Tool::Orbit);
            ui.add_space(10.0);
            color_chips(app, ui);
        });
    });
}

/// Primary / secondary colour chips with swap and reset (Affinity style).
fn color_chips(app: &mut App, ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 40.0), Sense::hover());
    let sec = Rect::from_min_size(rect.min + vec2(11.0, 13.0), vec2(18.0, 18.0));
    let pri = Rect::from_min_size(rect.min + vec2(1.0, 3.0), vec2(18.0, 18.0));
    let chip = |ui: &mut Ui, r: Rect, c: crate::document::Rgba, id: &str| {
        let resp = ui.interact(r, ui.id().with(id), Sense::click());
        let p = ui.painter();
        if c.a < 1.0 {
            crate::color::checkerboard(&p.with_clip_rect(r), r, 4.0);
        }
        p.rect_filled(r, 3.0, c.to_color32(1.0));
        p.rect_stroke(r, 3.0, Stroke::new(1.5, if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0x16) }), egui::StrokeKind::Outside);
        resp
    };
    let s = chip(ui, sec, app.secondary, "chip_sec");
    let p = chip(ui, pri, app.primary, "chip_pri");
    if widgets::tip(p, "Primary colour", None).clicked() || widgets::tip(s, "Secondary colour", Some("X swaps")).clicked() {
        app.show_colour();
    }
    let sw = Rect::from_center_size(pos2(rect.right() - 4.0, rect.top() + 6.0), vec2(12.0, 12.0));
    let r = ui.interact(sw, ui.id().with("chip_swap"), Sense::click());
    ui.painter().text(sw.center(), egui::Align2::CENTER_CENTER, icon::ARROWS_LEFT_RIGHT, egui::FontId::proportional(10.0), if r.hovered() { Color32::WHITE } else { theme::TEXT_DIM });
    if widgets::tip(r, "Swap colours", Some("X")).clicked() {
        std::mem::swap(&mut app.primary, &mut app.secondary);
    }
}

fn tool_group(app: &mut App, ui: &mut Ui, group: Group, shown: Tool) {
    let tools = group.tools();
    let open = app.ui.tool_flyout == Some(group);
    let active = tools.contains(&app.tool);
    let r = widgets::tool_button(ui, shown.icon(), active);
    app.ui.flyout_anchor.retain(|(g, _)| *g != group);
    app.ui.flyout_anchor.push((group, r.rect));
    // Flyout indicator (accent while open).
    let rect = r.rect;
    let a = pos2(rect.right() - 3.0, rect.bottom() - 3.0);
    let col = if open { theme::ACCENT } else { theme::TEXT_DIM };
    ui.painter().add(egui::Shape::convex_polygon(vec![a, a - vec2(5.0, 0.0), a - vec2(0.0, 5.0)], col, Stroke::NONE));
    let held = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.press_start_time().map(|t| i.time - t > 0.35).unwrap_or(false));
    let hold_key = ui.id().with(("flyout_held", group as u8));
    let was_held = ui.data(|d| d.get_temp::<bool>(hold_key).unwrap_or(false));
    if held && !was_held {
        app.ui.tool_flyout = Some(group);
    }
    ui.data_mut(|d| d.insert_temp(hold_key, held));
    let extra = if open { "Click again to close the flyout" } else if active { "Click to show the other tools" } else { "Click again (or right-click) for more" };
    let r = tool_tip(r, shown, extra);
    if r.secondary_clicked() {
        app.ui.tool_flyout = if open { None } else { Some(group) };
    } else if r.clicked() && !was_held {
        if active {
            app.ui.tool_flyout = if open { None } else { Some(group) };
        } else {
            app.set_tool(shown);
        }
    }
}

/// Flyout beside the Tools column: the group's tools in a row.
pub fn flyout(app: &mut App, ctx: &egui::Context) {
    let Some(group) = app.ui.tool_flyout else { return };
    let anchor = app.ui.flyout_anchor.iter().find(|(g, _)| *g == group).map(|(_, r)| *r);
    let pos = anchor.map(|r| pos2(r.right() + 10.0, r.top() - 4.0)).unwrap_or(pos2(50.0, 120.0));
    let frame = egui::Frame::new()
        .fill(theme::BG_PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(4))
        .shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) });
    let resp = egui::Area::new(egui::Id::new("tool_flyout")).order(egui::Order::Foreground).fixed_pos(pos).constrain_to(ctx.content_rect()).show(ctx, |ui| {
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                for t in group.tools() {
                    let r = widgets::tool_button(ui, t.icon(), app.tool == t);
                    if tool_tip(r, t, "").clicked() {
                        app.set_tool(t);
                        app.ui.tool_flyout = None;
                    }
                }
            });
        });
    });
    let area = resp.response.rect;
    widgets::tip(resp.response, group.title(), None);
    // Clicking elsewhere closes it.
    if ctx.input(|i| i.pointer.any_pressed()) {
        let p = ctx.input(|i| i.pointer.interact_pos());
        let on_anchor = anchor.zip(p).map(|(a, p)| a.contains(p)).unwrap_or(false);
        if let Some(p) = p {
            if !area.contains(p) && !on_anchor {
                app.ui.tool_flyout = None;
            }
        }
    }
}
