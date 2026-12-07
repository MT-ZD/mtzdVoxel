//! Quick tool pie (Q), in the spirit of Krita's pop-up palette and
//! Blender's pie menus: tools on a ring around the pointer, a donut in the
//! middle pointing at the one the pointer is heading for, the current
//! colours inside it.
//!
//! Hold Q, flick toward a tool and let go; or tap Q and click a tool.
//! Number keys pick directly; Esc or right-click closes it.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};

use super::theme::{self, TEXT, TEXT_DIM};
use crate::app::{App, Tool};

/// Tools on the ring, clockwise from the top.
pub const ITEMS: [Tool; 8] = [Tool::Build, Tool::BuildUp, Tool::Paint, Tool::Fill, Tool::SketchRect, Tool::Plane, Tool::Erase, Tool::Select];

const RING: f32 = 108.0;
const DISC: f32 = 158.0;
const BUTTON: f32 = 27.0;
/// Pointer this close to the centre picks nothing.
const DEAD: f32 = 20.0;

#[derive(Clone, Copy, Debug)]
pub struct Pie {
    pub center: Pos2,
    pub opened: f64,
    /// Q is still held since opening (release picks).
    pub held: bool,
}

impl App {
    /// Open the pie at the pointer (or the middle of the viewport).
    pub fn open_pie(&mut self, ctx: &egui::Context) {
        let at = ctx.input(|i| i.pointer.hover_pos()).filter(|p| self.viewport_rect.contains(*p)).unwrap_or(self.viewport_rect.center());
        // Keep the whole disc inside the viewport.
        let r = self.viewport_rect.shrink(DISC + 30.0);
        let center = if r.is_positive() { r.clamp(at) } else { self.viewport_rect.center() };
        self.ui.pie = Some(Pie { center, opened: self.now, held: true });
    }

    fn pick_from_pie(&mut self, i: usize) {
        self.ui.pie = None;
        if let Some(t) = ITEMS.get(i) {
            // Sketch: the last sketch shape tool used.
            let t = if *t == Tool::SketchRect { self.sketch_tool } else { *t };
            self.set_tool(t);
        }
    }
}

fn angle_of(i: usize) -> f32 {
    -FRAC_PI_2 + i as f32 * TAU / ITEMS.len() as f32
}

fn dir(a: f32) -> Vec2 {
    vec2(a.cos(), a.sin())
}

/// The item the pointer points at.
fn aimed(center: Pos2, p: Pos2) -> Option<usize> {
    let d = p - center;
    if d.length() < DEAD {
        return None;
    }
    let a = (d.y.atan2(d.x) + FRAC_PI_2).rem_euclid(TAU);
    let step = TAU / ITEMS.len() as f32;
    Some(((a + step * 0.5) / step) as usize % ITEMS.len())
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(pie) = app.ui.pie else { return };
    let (pointer, q_down, released_q, esc, click, rclick, digit) = ctx.input(|i| {
        let digit = (0..ITEMS.len()).find(|n| {
            let k = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8][*n];
            i.key_pressed(k)
        });
        let released_q = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Q, pressed: false, .. }));
        (i.pointer.hover_pos(), i.key_down(egui::Key::Q), released_q, i.key_pressed(egui::Key::Escape), i.pointer.primary_clicked(), i.pointer.secondary_clicked(), digit)
    });
    let hot = pointer.and_then(|p| aimed(pie.center, p));
    if let Some(n) = digit {
        app.pick_from_pie(n);
        return;
    }
    if esc || rclick {
        app.ui.pie = None;
        return;
    }
    if pie.held && (released_q || !q_down) {
        // Released after aiming: pick. A quick tap keeps it open.
        let aimed_away = hot.is_some();
        if aimed_away && app.now - pie.opened > 0.05 {
            app.pick_from_pie(hot.unwrap());
            return;
        }
        if let Some(p) = app.ui.pie.as_mut() {
            p.held = false;
        }
    }

    let t = ((app.now - pie.opened) / 0.12).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    let ease = 1.0 - (1.0 - t).powi(3);
    let c = pie.center;
    let screen = ctx.content_rect();
    let mut clicked_outside = false;
    egui::Area::new(egui::Id::new("tool_pie")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        // Swallow pointer input everywhere while open.
        let bg = ui.allocate_rect(screen, Sense::click());
        let p = ui.painter();
        let k = 0.85 + 0.15 * ease;
        let alpha = ease;
        // A ring band behind the buttons, and a small disc for the donut.
        let band = (BUTTON + 8.0) * 2.0;
        p.circle_stroke(c, RING * ease, Stroke::new(band * k, Color32::from_rgba_unmultiplied(0x26, 0x26, 0x2A, (225.0 * alpha) as u8)));
        for rr in [RING * ease - band * k * 0.5, RING * ease + band * k * 0.5] {
            p.circle_stroke(c, rr, Stroke::new(1.0, Color32::from_white_alpha((45.0 * alpha) as u8)));
        }
        p.circle(c, 34.0 * k, Color32::from_rgba_unmultiplied(0x26, 0x26, 0x2A, (225.0 * alpha) as u8), Stroke::new(1.0, Color32::from_white_alpha((45.0 * alpha) as u8)));

        // Donut: the arc toward the aimed tool.
        let donut = 22.0 * k;
        p.circle_stroke(c, donut, Stroke::new(7.0, Color32::from_black_alpha((160.0 * alpha) as u8)));
        if let Some(i) = hot {
            let a0 = angle_of(i);
            let n = 20;
            let span = TAU / ITEMS.len() as f32;
            let pts: Vec<Pos2> = (0..=n).map(|s| c + dir(a0 - span * 0.5 + span * s as f32 / n as f32) * donut).collect();
            p.add(Shape::line(pts, Stroke::new(7.0, theme::ACCENT)));
        }
        // Colours inside the donut: primary over secondary.
        let sec = app.secondary.to_color32(alpha);
        let pri = app.primary.to_color32(alpha);
        p.circle_filled(c + vec2(4.0, 4.0) * k, 9.0 * k, sec);
        p.circle(c - vec2(3.0, 3.0) * k, 10.0 * k, pri, Stroke::new(1.5, Color32::from_black_alpha((180.0 * alpha) as u8)));

        // Tools.
        for (i, tool) in ITEMS.iter().enumerate() {
            let shown = if *tool == Tool::SketchRect { app.sketch_tool } else { *tool };
            let at = c + dir(angle_of(i)) * RING * ease;
            let active = app.tool == shown || (*tool == Tool::SketchRect && app.tool.is_sketch());
            let is_hot = hot == Some(i);
            let r = BUTTON * k * if is_hot { 1.12 } else { 1.0 };
            let fill = if is_hot {
                theme::ACCENT
            } else if active {
                Color32::from_rgb(0x3A, 0x4A, 0x66)
            } else {
                Color32::from_rgb(0x44, 0x44, 0x4A)
            };
            p.circle(at, r, fill.gamma_multiply(alpha), Stroke::new(if active { 2.0 } else { 1.0 }, if active { theme::ACCENT } else { Color32::from_white_alpha((40.0 * alpha) as u8) }));
            p.text(at - vec2(0.0, 3.0), Align2::CENTER_CENTER, shown.icon(), FontId::proportional(20.0 * k), if is_hot { Color32::WHITE } else { TEXT.gamma_multiply(alpha) });
            // Number chip.
            p.text(at + vec2(0.0, r * 0.62), Align2::CENTER_CENTER, format!("{}", i + 1), FontId::proportional(9.0), if is_hot { Color32::WHITE } else { TEXT_DIM.gamma_multiply(alpha) });
            // Name label outside the button, away from the centre.
            let name = match tool {
                Tool::SketchRect => "Sketch",
                Tool::Select => "Select",
                _ => shown.name(),
            };
            let d = dir(angle_of(i));
            let lp = at + d * (band * k * 0.5 + 6.0);
            let g = p.layout_no_wrap(name.to_string(), FontId::proportional(theme::FONT_SM), Color32::WHITE);
            let size = g.size() + vec2(10.0, 4.0);
            // Anchor the label on its side facing the button.
            let anchor = vec2(if d.x.abs() > 0.3 { d.x.signum() } else { 0.0 }, if d.y.abs() > 0.3 { d.y.signum() } else { 0.0 });
            let min = lp - size * 0.5 + vec2(anchor.x * size.x * 0.5, anchor.y * size.y * 0.5);
            let lr = Rect::from_min_size(pos2(min.x, min.y), size);
            if is_hot {
                p.rect_filled(lr, 4.0, theme::ACCENT);
            } else {
                p.rect_filled(lr, 4.0, Color32::from_black_alpha((150.0 * alpha) as u8));
            }
            p.galley(lr.min + vec2(5.0, 2.0), g, if is_hot { Color32::WHITE } else { TEXT.gamma_multiply(alpha) });
        }

        if bg.clicked() {
            clicked_outside = true;
        }
    });
    if click || clicked_outside {
        match hot {
            Some(i) => app.pick_from_pie(i),
            None => app.ui.pie = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_map_to_items() {
        let c = pos2(100.0, 100.0);
        assert_eq!(aimed(c, c + vec2(0.0, -50.0)), Some(0));
        assert_eq!(aimed(c, c + vec2(50.0, 0.0)), Some(2));
        assert_eq!(aimed(c, c + vec2(0.0, 50.0)), Some(4));
        assert_eq!(aimed(c, c + vec2(-50.0, 0.0)), Some(6));
        assert_eq!(aimed(c, c + vec2(-40.0, -40.0)), Some(7));
        assert_eq!(aimed(c, c + vec2(5.0, 5.0)), None);
    }
}
