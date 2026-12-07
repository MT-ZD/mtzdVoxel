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

pub fn show(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(5, 8));
    egui::Panel::left("tools").exact_size(theme::TOOLS_W).resizable(false).frame(frame).show(ui, |ui| {
        let full = ui.max_rect().expand2(vec2(5.0, 8.0));
        ui.painter().vline(full.right() - 0.5, full.y_range(), Stroke::new(1.0, theme::SEPARATOR));
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let simple = |ui: &mut Ui, app: &mut App, t: Tool| {
                let r = widgets::tool_button(ui, t.icon(), app.tool == t);
                if tool_tip(r, t, "").clicked() {
                    app.set_tool(t);
                }
            };
            if app.tool.is_sketch() {
                // Sketch mode: only the sketch tools, with their mode keys.
                let keyed = |ui: &mut Ui, app: &mut App, t: Tool, key: &str| {
                    let r = widgets::tool_button(ui, t.icon(), app.tool == t);
                    if widgets::tip_long(r, t.name(), Some(key), t.hint()).clicked() {
                        app.set_tool(t);
                    }
                };
                keyed(ui, app, Tool::SketchSelect, "V");
                group_sep(ui);
                keyed(ui, app, Tool::SketchRect, "R");
                keyed(ui, app, Tool::SketchCircle, "C");
                keyed(ui, app, Tool::SketchPolygon, "P");
                group_sep(ui);
                let r = widgets::tool_button(ui, Tool::Extrude.icon(), false);
                if widgets::tip_long(r, "Extrude", Some("E"), "Extrude the sketch: add, cut, paint or make planes").clicked() {
                    app.set_tool(Tool::Extrude);
                }
                let r = widgets::tool_button(ui, egui_phosphor::regular::CHECK, false);
                if widgets::tip_long(r, "Finish Sketch", Some("Esc"), "Leave sketch mode; the sketch stays in the Sketches panel").clicked() {
                    app.exit_sketch_mode();
                }
                return;
            }
            simple(ui, app, Tool::Select);
            group_sep(ui);
            simple(ui, app, Tool::Build);
            simple(ui, app, Tool::BuildUp);
            simple(ui, app, Tool::Erase);
            simple(ui, app, Tool::Paint);
            simple(ui, app, Tool::Fill);
            group_sep(ui);
            simple(ui, app, Tool::Plane);
            let shown = if app.tool.is_sketch() { app.tool } else { app.sketch_tool };
            tool_group(app, ui, Group::Sketch, shown);
            simple(ui, app, Tool::Extrude);
            group_sep(ui);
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
