//! History tab: every undo step by name; click a row to jump to that state
//! (later steps stay available to redo).

use egui::{Color32, CornerRadius, RichText, Sense, Ui, vec2};
use egui_phosphor::regular as icon;

use crate::app::App;
use crate::ui::theme::{self, TEXT, TEXT_DIM, TEXT_FAINT};
use crate::ui::widgets;

/// An icon for a history label.
fn icon_for(label: &str) -> &'static str {
    let l = label.to_lowercase();
    let has = |w: &str| l.contains(w);
    if has("build") {
        icon::CUBE
    } else if has("paint") {
        icon::PAINT_BRUSH
    } else if has("erase") {
        icon::ERASER
    } else if has("fill") {
        icon::PAINT_BUCKET
    } else if has("plane") {
        icon::SQUARE_HALF
    } else if has("extrude") {
        icon::ARROW_FAT_LINE_UP
    } else if has("sketch") || has("shape") {
        icon::PENCIL_RULER
    } else if has("move") || has("nudge") || has("position") || has("centre") {
        icon::ARROWS_OUT_CARDINAL
    } else if has("rotate") {
        icon::ARROW_CLOCKWISE
    } else if has("flip") {
        icon::FLIP_HORIZONTAL
    } else if has("scale") {
        icon::RULER
    } else if has("delete") || has("clear") {
        icon::TRASH
    } else if has("merge") {
        icon::STACK_SIMPLE
    } else if has("object") || has("duplicate") {
        icon::STACK
    } else {
        icon::DOT_OUTLINE
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let undo: Vec<String> = app.history.undo.iter().map(|s| s.label.clone()).collect();
    let redo: Vec<String> = app.history.redo.iter().rev().map(|s| s.label.clone()).collect();
    if undo.is_empty() && redo.is_empty() {
        widgets::empty_state(ui, icon::CLOCK_COUNTER_CLOCKWISE, "No history yet", "Changes you make appear here.\nClick a step to go back to it.");
        return;
    }
    // Row 0 is the starting state; row i is the state after step i.
    let now = undo.len();
    let mut jump: Option<usize> = None;
    ui.spacing_mut().item_spacing.y = 1.0;
    let entries = std::iter::once("Start".to_string()).chain(undo).chain(redo);
    for (i, label) in entries.enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), theme::ROW_H + 2.0), Sense::click());
        let is_now = i == now;
        let undone = i > now;
        let bg = if is_now {
            theme::ACCENT_DIM
        } else if resp.hovered() {
            theme::BG_HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(3), bg);
        let color = if is_now { Color32::WHITE } else if undone { TEXT_FAINT } else { TEXT };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.spacing_mut().item_spacing.x = 8.0;
        let ic = if i == 0 { icon::FILE } else { icon_for(&label) };
        child.label(RichText::new(ic).size(13.0).color(if is_now { Color32::WHITE } else { TEXT_DIM }));
        child.add(egui::Label::new(RichText::new(label).size(theme::FONT_MD).color(color)).truncate().selectable(false));
        if resp.clicked() && !is_now {
            jump = Some(i);
        }
    }
    if let Some(target) = jump {
        app.history_goto(target);
    }
}
