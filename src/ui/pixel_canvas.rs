//! Pixel mode canvas: the patch as a 2D image with its layers, drawn
//! over the voxels' own colours (faces) or a checkerboard (planes), with
//! the surrounding model faded around it and a live 3D preview in a corner.

use std::sync::Arc;

use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::theme;
use super::widgets;
use crate::app::App;
use crate::commands::Press;
use crate::commands::PixelCmd;
use crate::pixel::{Canvas, Clip, Drag, Floating, IRect, Mode, Px, Textures, Tool, XfBox, XfKind, MARGIN};

/// Zoom steps (screen points per pixel).
const ZOOMS: [f32; 14] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 20.0, 24.0, 32.0, 40.0, 48.0, 64.0];

fn hash_of(h: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut s = std::collections::hash_map::DefaultHasher::new();
    h.hash(&mut s);
    s.finish()
}

pub fn show(app: &mut App, ui: &mut Ui) {
    app.check_pixel_stack();
    if app.mode != Mode::Pixel {
        return;
    }
    let full = ui.max_rect();
    app.normalize_panes();
    let rects = pane_rects(app, full);
    if rects.len() <= 1 {
        show_focused(app, ui, full, 0);
    } else {
        let focused = app.focused_pane();
        let before = (app.pixel.stack, app.pixel.panes.len());
        for (i, r) in rects.iter().enumerate() {
            let changed = if i == focused {
                show_focused(app, ui, *r, i);
                false
            } else {
                show_passive(app, ui, *r, i)
            };
            if changed || (app.pixel.stack, app.pixel.panes.len()) != before {
                ui.ctx().request_repaint();
                break;
            }
        }
        dividers(app, ui, full, &rects);
    }
    tab_drop(app, ui, &rects);
}

/// The panes' rectangles, side by side (1 px apart).
fn pane_rects(app: &App, full: Rect) -> Vec<Rect> {
    let mut x = full.left();
    let n = app.pixel.panes.len();
    app.pixel
        .panes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let w = if i + 1 == n { full.right() - x } else { (full.width() * p.frac).round() };
            let r = Rect::from_min_max(pos2(x, full.top()), pos2(x + w - if i + 1 == n { 0.0 } else { 1.0 }, full.bottom()));
            x += w;
            r
        })
        .collect()
}

/// Lines between panes, dragged to resize them.
fn dividers(app: &mut App, ui: &mut Ui, full: Rect, rects: &[Rect]) {
    let min = (180.0 / full.width()).min(0.4);
    for i in 0..rects.len().saturating_sub(1) {
        let x = rects[i].right() + 0.5;
        ui.painter().vline(x, full.y_range(), Stroke::new(1.0, theme::SEPARATOR));
        let hit = Rect::from_x_y_ranges(x - 3.0..=x + 3.0, full.y_range());
        let r = ui.interact(hit, ui.id().with(("px_divider", i)), Sense::drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            ui.painter().vline(x, full.y_range(), Stroke::new(2.0, theme::ACCENT_DIM));
        }
        if r.dragged() {
            let d = r.drag_delta().x / full.width();
            let (a, b) = (app.pixel.panes[i].frac, app.pixel.panes[i + 1].frac);
            let d = d.clamp(min - a, b - min);
            app.pixel.panes[i].frac = a + d;
            app.pixel.panes[i + 1].frac = b - d;
        }
    }
}

/// Where a tab dragged to `p` would go.
fn drop_target(app: &App, rects: &[Rect], p: Pos2, sid: u64) -> Option<(crate::pixel::TabDrop, Rect)> {
    use crate::pixel::TabDrop;
    let (i, r) = rects.iter().enumerate().find(|(_, r)| r.contains(p))?;
    let canvas = Rect::from_min_max(pos2(r.left(), r.top() + theme::TAB_H + 4.0), r.max);
    let from = app.pixel.tabs.iter().find(|t| t.stack == sid)?.pane;
    let alone = app.pixel.tabs.iter().filter(|t| t.pane == from).count() == 1;
    let t = (p.x - r.left()) / r.width();
    let (drop, area) = if p.y < canvas.top() || (0.3..=0.7).contains(&t) {
        (TabDrop::Into(i), canvas)
    } else if t > 0.7 {
        (TabDrop::Split { pane: i, right: true }, Rect::from_min_max(pos2(canvas.center().x, canvas.top()), canvas.max))
    } else {
        (TabDrop::Split { pane: i, right: false }, Rect::from_min_max(canvas.min, pos2(canvas.center().x, canvas.bottom())))
    };
    let useless = match drop {
        TabDrop::Into(p) => p == from,
        TabDrop::Split { pane, .. } => pane == from && alone,
    };
    (!useless).then_some((drop, area))
}

/// A tab being dragged: shows where it would go (the right or left part
/// of a pane splits the view, the middle or its tabs moves it there) and
/// moves it on release.
fn tab_drop(app: &mut App, ui: &mut Ui, rects: &[Rect]) {
    let Some(sid) = app.pixel.tab_drag else { return };
    let (p, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
    let target = p.and_then(|p| drop_target(app, rects, p, sid));
    if !down {
        app.pixel.tab_drag = None;
        if let Some((d, _)) = target {
            app.move_pixel_tab(sid, d);
            ui.ctx().request_repaint();
        }
        return;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("px_tab_drop")));
    if let Some((_, area)) = target {
        painter.rect(area.shrink(4.0), 6.0, theme::ACCENT.gamma_multiply(0.18), Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
    }
    if let (Some(p), Some(t)) = (p, app.pixel.tabs.iter().find(|t| t.stack == sid)) {
        let name = app.doc.get(t.patch.obj).map(|o| o.name.clone()).unwrap_or_default();
        let g = painter.layout_no_wrap(format!("{name} · {}", t.patch.describe()), FontId::proportional(theme::FONT_SM), theme::TEXT);
        let r = Rect::from_min_size(p + vec2(12.0, 8.0), g.size() + vec2(16.0, 8.0));
        painter.rect_filled(r, 4.0, theme::BG_ACTIVE);
        painter.galley(r.min + vec2(8.0, 4.0), g, theme::TEXT);
    }
}

/// A pane without the focus: its tab drawn as last seen; a click there
/// moves the focus to it, scrolling zooms it. True when the focus or the
/// tabs changed.
fn show_passive(app: &mut App, ui: &mut Ui, full: Rect, pane: usize) -> bool {
    let strip = Rect::from_min_size(full.min, vec2(full.width(), theme::TAB_H + 4.0));
    if tab_strip(app, ui, strip, pane) {
        return true;
    }
    let rect = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
    let Some(sid) = app.pixel.panes.get(pane).map(|p| p.shown) else { return false };
    let Some(vi) = app.pixel.tabs.iter().position(|t| t.stack == sid) else { return false };
    let Some(stack) = app.doc.pixel.iter().find(|s| s.id == sid).cloned() else { return false };
    let Some(obj) = app.doc.get(stack.patch.obj) else { return false };
    let (w, h) = (stack.w(), stack.h());
    let size = vec2(w as f32, h as f32);
    let ctx = ui.ctx().clone();
    let slot = app.pixel.tex_cache.remove(&sid);
    let t = ensure_textures(&ctx, slot, &stack, obj, None, None);
    app.pixel.tex_cache.insert(sid, t);
    let v = &mut app.pixel.tabs[vi];
    if v.fit && rect.width() > 10.0 {
        let fit = ((rect.width() - 60.0) / size.x).min((rect.height() - 60.0) / size.y);
        v.zoom = ZOOMS.iter().copied().rfind(|z| *z <= fit).unwrap_or(1.0);
        v.pan = egui::Vec2::ZERO;
        v.fit = false;
    }
    let resp = ui.interact(rect, ui.id().with(("pixel_pane", pane)), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
    if resp.hovered() {
        let wheel: f32 = ui.input(|i| i.raw.events.iter().filter_map(|e| if let egui::Event::MouseWheel { delta, .. } = e { Some(delta.y + delta.x) } else { None }).sum());
        if let (true, Some(p)) = (wheel != 0.0, pointer) {
            let v = &mut app.pixel.tabs[vi];
            (v.zoom, v.pan) = zoomed(v.zoom, v.pan, rect, p, wheel > 0.0);
        }
        if ui.input(|i| i.pointer.any_pressed()) && app.pixel.tab_drag.is_none() {
            app.open_pixel_stack(sid);
            return true;
        }
    }
    let v = &app.pixel.tabs[vi];
    let (zoom, pan, sel) = (v.zoom, v.pan, v.sel.clone());
    let img_rect = Rect::from_center_size(rect.center() + pan, size * zoom);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::CANVAS);
    if let Some(t) = app.pixel.tex_cache.get(&sid) {
        draw_image(app, &painter, t, img_rect, rect, zoom, w, h);
    }
    if let Some(sel) = &sel {
        draw_sel(&painter, img_rect, zoom, sel, h);
    }
    let mut info = format!("{} · {}×{} · {}%", stack.patch.describe(), w, h, (zoom * 100.0).round());
    if let Some(s) = &sel {
        info += &sel_caption(s, w, h);
    }
    painter.text(rect.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, info, FontId::proportional(theme::FONT_SM), theme::TEXT_FAINT);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        painter.text(rect.center_bottom() - vec2(0.0, 12.0), Align2::CENTER_BOTTOM, "Click to edit here", FontId::proportional(theme::FONT_SM), theme::TEXT_DIM);
    }
    false
}

/// The checkerboard, model colours, layers and grid of a canvas.
#[allow(clippy::too_many_arguments)]
fn draw_image(app: &App, painter: &egui::Painter, t: &Textures, img_rect: Rect, rect: Rect, zoom: f32, w: u32, h: u32) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let m = t.margin as f32 * zoom;
    painter.image(t.around.id(), img_rect.expand(m), uv, Color32::from_white_alpha(80));
    // Transparency: a checkerboard (a square every 2 pixels when zoomed
    // in, so it never looks like painted pixels), the model's own
    // colours faded over it, then the layers.
    let cell = (zoom * 0.5).max(4.0).min(12.0);
    crate::color::checkerboard(&painter.with_clip_rect(img_rect.intersect(rect)), img_rect, cell);
    if app.settings.pixel_underlay {
        painter.image(t.under.id(), img_rect, uv, Color32::from_white_alpha(110));
    }
    painter.image(t.blocked.id(), img_rect, uv, Color32::WHITE);
    painter.image(t.layers.id(), img_rect, uv, Color32::WHITE);
    if app.settings.pixel_depth_shade {
        painter.image(t.depth.id(), img_rect, uv, Color32::WHITE);
    }
    painter.rect_stroke(img_rect, 0.0, Stroke::new(1.0, Color32::from_black_alpha(200)), egui::StrokeKind::Outside);
    // Pixel grid, if on and the pixels are big enough.
    if app.settings.pixel_grid && zoom >= 4.0 {
        let c = Color32::from_white_alpha(if zoom >= 16.0 { 22 } else { 14 });
        let vis = img_rect.intersect(rect);
        for x in 1..w {
            let sx = img_rect.left() + x as f32 * zoom;
            if sx >= vis.left() && sx <= vis.right() {
                painter.vline(sx, vis.y_range(), Stroke::new(1.0, c));
            }
        }
        for y in 1..h {
            let sy = img_rect.top() + y as f32 * zoom;
            if sy >= vis.top() && sy <= vis.bottom() {
                painter.hline(vis.x_range(), sy, Stroke::new(1.0, c));
            }
        }
    }
}

/// A stack's textures, rebuilt when its layers or the model change.
fn ensure_textures(ctx: &egui::Context, slot: Option<Textures>, stack: &crate::pixel::Stack, obj: &crate::document::Object, mask: Option<Arc<Vec<bool>>>, floating_rev: Option<u64>) -> Textures {
    let (w, h) = (stack.w(), stack.h());
    let layer_key: Vec<(usize, bool, u32)> = stack.layers.iter().map(|l| (Arc::as_ptr(&l.px) as usize, l.visible, l.opacity.to_bits())).collect();
    let key = hash_of((&layer_key, obj.vol.rev, stack.id, w, h, floating_rev));
    if let Some(t) = slot.as_ref().filter(|t| t.key == key) {
        return t.clone();
    }
    let mask = mask.or_else(|| crate::pixel::paint_mask(stack, &obj.vol).map(Arc::new));
    {
        let opts = egui::TextureOptions::NEAREST;
        let img = |w: u32, h: u32, px: Vec<u8>| egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
        // Paint from before cells lost their face doesn't show.
        let mut comp_px = stack.composite();
        if let Some(m) = &mask {
            for (p, ok) in comp_px.iter_mut().zip(m.iter()) {
                if !ok {
                    *p = [0; 4];
                }
            }
        }
        let comp: Vec<u8> = comp_px.into_iter().flatten().collect();
        let under = stack.patch.underlay(&obj.vol);
        // Projections: deeper faces shaded over everything, so steps and
        // holes show.
        let mut depth = vec![0u8; (w * h * 4) as usize];
        if matches!(stack.patch.kind, crate::patch::Kind::Project { .. }) {
            for y in 0..h {
                for x in 0..w {
                    if let Some(d) = stack.patch.depth_at(&obj.vol, x, y).filter(|d| *d > 0) {
                        depth[((y * w + x) * 4 + 3) as usize] = (30 + 18 * d).min(150) as u8;
                    }
                }
            }
        }
        // Cells that can't hold colour (no face there): diagonal hatching,
        // a few texels per cell (fewer on big patches).
        let k = if w.max(h) <= 512 { 6 } else if w.max(h) <= 1024 { 3 } else { 1 };
        let mut blocked = vec![0u8; (w * k * h * k * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if stack.patch.paintable(&obj.vol, x, y) {
                    continue;
                }
                for j in 0..k {
                    for i in 0..k {
                        let (tx, ty) = (x * k + i, y * k + j);
                        let stripe = k == 1 || (tx + ty) % k < k.div_ceil(3);
                        let c = if stripe { [70, 70, 76, 255] } else { [22, 22, 25, 255] };
                        let o = ((ty * w * k + tx) * 4) as usize;
                        blocked[o..o + 4].copy_from_slice(&c);
                    }
                }
            }
        }
        let m = MARGIN;
        let mut big = stack.patch;
        big.origin = [big.origin[0] - m as i32, big.origin[1] - m as i32];
        big.size = [w + 2 * m, h + 2 * m];
        let mut around = big.render(&obj.vol);
        for y in 0..h {
            for x in 0..w {
                around.put_pixel(x + m, y + m, image::Rgba([0; 4]));
            }
        }
        let (aw, ah) = around.dimensions();
        let t = match slot {
            Some(mut t) => {
                t.layers.set(img(w, h, comp), opts);
                t.under.set(img(w, h, under.into_raw()), opts);
                t.around.set(img(aw, ah, around.into_raw()), opts);
                t.blocked.set(img(w * k, h * k, blocked), opts);
                t.depth.set(img(w, h, depth), opts);
                t.key = key;
                t
            }
            None => Textures {
                key,
                layers: ctx.load_texture("px_layers", img(w, h, comp), opts),
                under: ctx.load_texture("px_under", img(w, h, under.into_raw()), opts),
                around: ctx.load_texture("px_around", img(aw, ah, around.into_raw()), opts),
                blocked: ctx.load_texture("px_blocked", img(w * k, h * k, blocked), opts),
                depth: ctx.load_texture("px_depth", img(w, h, depth), opts),
                margin: m,
            },
        };
        t
    }
}

/// The focused pane: the live editor.
fn show_focused(app: &mut App, ui: &mut Ui, full: Rect, pane: usize) {
    let strip = Rect::from_min_size(full.min, vec2(full.width(), theme::TAB_H + 4.0));
    if tab_strip(app, ui, strip, pane) {
        ui.ctx().request_repaint();
        return;
    }
    let rect = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
    if let Some(note) = app.pixel.clip_note.take() {
        ui.ctx().copy_text(note);
    }
    check_floating(app);
    super::pixel_fx::check(app);
    super::pixel_fx::window(app, ui.ctx(), rect);
    // Another tool applies what's floating.
    if app.pixel.floating.is_some() && app.pixel.tool != Tool::Select && matches!(app.pixel.drag, Drag::None) {
        drop_floating(app);
    }
    let Some(mut stack) = app.pixel_stack().cloned() else { return };
    // Floating pixels are drawn whole on top; their layer shows what's under.
    let floating_rev = app.pixel.floating.as_ref().map(|f| f.rev);
    if let Some(f) = &app.pixel.floating {
        if let Some(l) = stack.layers.get_mut(stack.active).filter(|l| f.shown.as_ref().is_some_and(|p| Arc::ptr_eq(p, &l.px))) {
            l.px = f.base.clone();
        }
    }
    if app.mode != Mode::Pixel {
        return;
    }
    let mask = app.pixel_mask();
    let Some(obj) = app.doc.get(stack.patch.obj) else { return };
    let (w, h) = (stack.w(), stack.h());
    let ctx = ui.ctx().clone();
    let slot = app.pixel.textures.take();
    let t = ensure_textures(&ctx, slot, &stack, obj, mask.clone(), floating_rev);
    app.pixel.textures = Some(t);

    // Fit on open.
    let size = vec2(w as f32, h as f32);
    if app.pixel.fit && rect.width() > 10.0 {
        // Clear of the 3D preview in the corner.
        // (Narrow split panes use all their width; the preview overlaps.)
        let room = if app.pixel.show_preview && rect.width() > 900.0 { rect.width() - preview_rect(rect).width() - 24.0 } else { rect.width() };
        let fit = ((room - 80.0) / size.x).min((rect.height() - 80.0) / size.y);
        app.pixel.zoom = ZOOMS.iter().copied().rfind(|z| *z <= fit).unwrap_or(1.0);
        app.pixel.pan = vec2((room - rect.width()) / 2.0, 0.0);
        app.pixel.fit = false;
    }
    let preview = if app.pixel.show_preview { Some(preview_rect(rect)) } else { None };
    let resp = ui.interact(rect, ui.id().with("pixel_canvas"), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let over_preview = pointer.zip(preview).is_some_and(|(p, r)| r.contains(p));
    input(app, ui, &resp, rect, pointer.filter(|_| !over_preview), over_preview);

    // Draw.
    let zoom = app.pixel.zoom;
    let img_rect = Rect::from_center_size(rect.center() + app.pixel.pan, size * zoom);
    let painter = ui.painter_at(rect);
    if let Some(t) = &app.pixel.textures {
        draw_image(app, &painter, t, img_rect, rect, zoom, w, h);
    }
    let px_rect = |x: i32, y: i32| Rect::from_min_size(img_rect.min + vec2(x as f32, y as f32) * zoom, vec2(zoom, zoom));
    // Mirror lines.
    let mirror_col = theme::ACCENT.gamma_multiply(0.7);
    if app.pixel.mirror[0] {
        painter.vline(img_rect.center().x, img_rect.y_range(), Stroke::new(1.0, mirror_col));
    }
    if app.pixel.mirror[1] {
        painter.hline(img_rect.x_range(), img_rect.center().y, Stroke::new(1.0, mirror_col));
    }
    // What's in view (pastes land there).
    let vis = img_rect.intersect(rect);
    if vis.is_positive() {
        let a = to_px(img_rect, zoom, vis.min);
        let b = to_px(img_rect, zoom, vis.max);
        let r = IRect { x0: a[0], y0: a[1], x1: b[0] + 1, y1: b[1] + 1 }.clip(w, h);
        app.pixel.visible = (!r.is_empty()).then_some(r);
    }
    // The selection, with any tool (marching ants along its edge); while
    // its pixels float, their box instead.
    if app.pixel.floating.is_none() {
        if let Some(sel) = &app.pixel.sel {
            draw_sel(&painter, img_rect, zoom, sel, h);
        }
    }
    // A selection being dragged.
    match &app.pixel.drag {
        Drag::Select { start, .. } => {
            if let Some(s) = pointer.map(|p| IRect::from_corners(*start, to_px(img_rect, zoom, p)).clip(w, h)).filter(|s| !s.is_empty()) {
                let r = Rect::from_min_max(px_rect(s.x0, s.y0).min, px_rect(s.x1 - 1, s.y1 - 1).max);
                ants(&painter, &[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()]);
                if let Some(p) = pointer {
                    size_tag(&painter, p, format!("{} × {}", s.width(), s.height()));
                }
            }
        }
        Drag::Lasso { pts, .. } => {
            let mut line: Vec<Pos2> = pts.iter().map(|p| img_rect.min + vec2(p[0], p[1]) * zoom).collect();
            if let Some(first) = line.first().copied() {
                ants(&painter, &line);
                // The closing edge, fainter.
                line = vec![*line.last().unwrap(), first];
                painter.add(egui::Shape::dashed_line(&line, Stroke::new(1.0, Color32::from_white_alpha(140)), 3.0, 5.0));
                // The size of the box around it.
                let (lo, hi) = pts.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                let r = IRect { x0: lo[0].floor() as i32, y0: lo[1].floor() as i32, x1: hi[0].floor() as i32 + 1, y1: hi[1].floor() as i32 + 1 }.clip(w, h);
                if let (Some(p), false) = (pointer, r.is_empty()) {
                    size_tag(&painter, p, format!("{} × {}", r.width(), r.height()));
                }
            }
        }
        _ => {
            let p = pointer.filter(|p| rect.contains(*p) && !over_preview);
            draw_xf(app, ui, &painter, img_rect, zoom, p);
            // What a transform is doing, beside the pointer.
            if let (Drag::Xf { kind, .. }, Some(f), Some(p)) = (&app.pixel.drag, &app.pixel.floating, pointer) {
                let [x0, y0, x1, y1] = f.bx.rect;
                let text = match kind {
                    XfKind::Scale(..) => format!("{} × {}", (x1 - x0).abs().round(), (y1 - y0).abs().round()),
                    XfKind::Move => format!("{}, {}", x0.min(x1).round(), y0.min(y1).round()),
                    XfKind::Rotate => format!("{}°", f.bx.angle.to_degrees().round()),
                };
                size_tag(&painter, p, text);
            }
        }
    }
    // The ruler (while its tool is on).
    if let (Tool::Ruler, Some(r)) = (app.pixel.tool, app.pixel.ruler) {
        draw_ruler(&painter, img_rect, zoom, &r, app.doc.vpm);
    }
    // Brush outline, and the Shift+click line it would draw.
    let tool = app.pixel.tool;
    if let Some(p) = pointer.filter(|p| rect.contains(*p) && !over_preview) {
        let at = to_px(img_rect, zoom, p);
        let col = app.primary.to_color32(1.0);
        let shift = ui.input(|i| i.modifiers.shift && !i.modifiers.alt);
        let mut cells: Vec<[i32; 2]> = Vec::new();
        let picks = matches!(app.pixel.drag, Drag::None) && picking(app, ui.input(|i| i.modifiers));
        if picks {
            let c = sample(app, at).map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]));
            crate::ui::widgets::eyedropper_cursor(ui, p, c);
        } else if tool.has_size() && matches!(app.pixel.drag, Drag::None) {
            let line_from = app.pixel.last.filter(|_| shift && matches!(tool, Tool::Pencil | Tool::Eraser));
            let path = match line_from {
                Some(a) => crate::pixel::line_points(a, at),
                None => vec![at],
            };
            let mut seen = std::collections::HashSet::new();
            for q in path {
                for (dx, dy) in crate::pixel::footprint(app.pixel.size, app.pixel.round) {
                    for m in mirrored([q[0] + dx, q[1] + dy], w, h, app.pixel.mirror) {
                        if seen.insert(m) {
                            cells.push(m);
                        }
                    }
                }
            }
            let fill = if tool == Tool::Eraser { Color32::from_white_alpha(60) } else { col.gamma_multiply(0.75) };
            if cells.len() <= 20000 {
                // Not over cells that can't hold colour.
                let blocked = |c: &[i32; 2]| mask.as_ref().is_some_and(|m| c[0] >= 0 && c[1] >= 0 && (c[0] as u32) < w && (c[1] as u32) < h && !m[(c[1] as u32 * w + c[0] as u32) as usize]);
                for c in cells.iter().filter(|c| !blocked(c)) {
                    painter.rect_filled(px_rect(c[0], c[1]), 0.0, fill);
                }
            }
        }
        if tool == Tool::Ruler {
            // The pixel corner the ruler snaps to.
            let q = img_rect.min + vec2(((p.x - img_rect.min.x) / zoom).round(), ((p.y - img_rect.min.y) / zoom).round()) * zoom;
            painter.circle_stroke(q, 4.0, Stroke::new(2.5, Color32::from_black_alpha(170)));
            painter.circle_stroke(q, 4.0, Stroke::new(1.2, Color32::from_rgb(0xff, 0xd0, 0x40)));
        } else if (0..w as i32).contains(&at[0]) && (0..h as i32).contains(&at[1]) {
            painter.rect_stroke(px_rect(at[0], at[1]), 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Outside);
        }
        let _ = cells;
    }
    // Caption.
    let mut info = format!("{} · {}×{} · {}%", stack.patch.describe(), w, h, (zoom * 100.0).round());
    if let Some(f) = &app.pixel.floating {
        let [x0, y0, x1, y1] = f.bx.rect;
        info += &format!(" · floating {}×{} at {}, {}", (x1 - x0).abs().round(), (y1 - y0).abs().round(), x0.min(x1).round(), y0.min(y1).round());
    } else if let Some(s) = &app.pixel.sel {
        info += &sel_caption(s, w, h);
    }
    painter.text(rect.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, info, FontId::proportional(theme::FONT_SM), theme::TEXT_DIM);
    if let Some(l) = stack.layers.get(stack.active).filter(|l| !l.visible) {
        painter.text(rect.center_top() + vec2(0.0, 12.0), Align2::CENTER_TOP, format!("{} is hidden", l.name), FontId::proportional(theme::FONT_MD), Color32::from_rgb(0xF0, 0xB4, 0x29));
    }
    if let Some(r) = preview {
        crate::viewport::show_preview(app, ui, r);
        painter.rect_stroke(r, 6.0, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Outside);
        painter.text(r.left_top() + vec2(8.0, 6.0), Align2::LEFT_TOP, "3D", FontId::proportional(theme::FONT_SM), theme::TEXT_DIM);
        if over_preview {
            let hint = "Drag orbit · Shift pan · Scroll zoom · Double-click reset";
            let mut job = egui::text::LayoutJob::simple(hint.into(), FontId::proportional(theme::FONT_SM - 1.0), theme::TEXT, r.width() - 28.0);
            job.halign = egui::Align::Center;
            let g = painter.layout_job(job);
            // Centre-aligned galleys are laid out around x = 0.
            let at = pos2(r.center().x, r.bottom() - g.size().y - 8.0);
            painter.rect_filled(Rect::from_center_size(pos2(r.center().x, at.y + g.size().y / 2.0), g.size()).expand2(vec2(6.0, 3.0)), 4.0, Color32::from_black_alpha(170));
            painter.galley(at, g, theme::TEXT);
        }
    }
}

/// The open patches as tabs: click switches, × or middle-click closes,
/// + goes to the model to pick another surface. True when the active tab
/// changed (or closed) this frame.
fn tab_strip(app: &mut App, ui: &mut Ui, strip: Rect, pane: usize) -> bool {
    // Tabs whose object is gone close.
    let gone: Vec<u64> = app.pixel.tabs.iter().filter(|t| app.doc.get(t.patch.obj).is_none()).map(|t| t.stack).collect();
    for sid in &gone {
        app.close_pixel_tab(*sid);
    }
    if !gone.is_empty() {
        return true;
    }
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 0.0, theme::BG_HEADER);
    painter.hline(strip.x_range(), strip.bottom() - 0.5, Stroke::new(1.0, theme::SEPARATOR));
    let font = FontId::proportional(theme::FONT_SM);
    let mut x = strip.left() + 6.0;
    let (mut open, mut close) = (None, None);
    let tabs: Vec<(u64, String, String)> = app
        .pixel
        .tabs
        .iter()
        .filter(|t| t.pane == pane || app.pixel.panes.len() <= 1)
        .map(|t| {
            let name = app.doc.get(t.patch.obj).map(|o| o.name.clone()).unwrap_or_default();
            (t.stack, format!("{name} · {}", t.patch.describe()), format!("{} × {} px", t.patch.size[0], t.patch.size[1]))
        })
        .collect();
    let avail = strip.width() - 12.0 - 30.0;
    let tab_w = (avail / tabs.len().max(1) as f32).clamp(90.0, 240.0);
    for (i, (sid, label, size)) in tabs.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, strip.top() + 4.0), vec2(tab_w, theme::TAB_H));
        x += tab_w + 2.0;
        let resp = ui.interact(r, ui.id().with(("px_tab", sid)), Sense::click_and_drag());
        if resp.drag_started() {
            app.pixel.tab_drag = Some(*sid);
        }
        let dragged = app.pixel.tab_drag == Some(*sid);
        let focused = app.pixel.stack == Some(*sid);
        // The tab its pane shows (with the focus: the active tab).
        let active = focused || app.pixel.panes.get(pane).is_some_and(|p| p.shown == *sid && app.pixel.panes.len() > 1);
        let fill = if active { theme::BG_PANEL } else if resp.hovered() { theme::BG_HOVER } else { Color32::TRANSPARENT };
        painter.rect_filled(r, egui::CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, if dragged { theme::BG_ACTIVE } else { fill });
        if active {
            painter.hline(r.x_range(), r.top() + 0.5, Stroke::new(2.0, if focused { theme::ACCENT } else { theme::TEXT_FAINT }));
        }
        // The close button, on the active / hovered tab.
        let xr = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(16.0, 16.0));
        let x_hot = ui.rect_contains_pointer(xr);
        let text_w = r.width() - 16.0 - if active || resp.hovered() { 18.0 } else { 0.0 };
        let mut job = egui::text::LayoutJob::simple_singleline(label.clone(), font.clone(), if active { theme::TEXT } else { theme::TEXT_DIM });
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        let g = painter.layout_job(job);
        painter.galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
        if active || resp.hovered() {
            if x_hot {
                painter.rect_filled(xr, 3.0, theme::BG_ACTIVE);
            }
            painter.text(xr.center(), Align2::CENTER_CENTER, egui_phosphor::regular::X, FontId::proportional(11.0), if x_hot { theme::TEXT } else { theme::TEXT_DIM });
        }
        let resp = if app.pixel.tab_drag.is_none() { resp.on_hover_text(format!("{label}\n{size}\nDrag to the side of the canvas to split the view")) } else { resp };
        if resp.middle_clicked() || (resp.clicked() && x_hot) {
            close = Some(*sid);
        } else if resp.clicked() && !focused {
            open = Some(*sid);
        }
        let _ = i;
    }
    // + : back to the model to pick another surface.
    let pr = Rect::from_min_size(pos2(x + 2.0, strip.top() + 5.0), vec2(24.0, theme::TAB_H - 2.0));
    let presp = ui.interact(pr, ui.id().with(("px_tab_add", pane)), Sense::click());
    if presp.hovered() {
        painter.rect_filled(pr, 4.0, theme::BG_HOVER);
    }
    painter.text(pr.center(), Align2::CENTER_CENTER, egui_phosphor::regular::PLUS, FontId::proportional(13.0), if presp.hovered() { theme::TEXT } else { theme::TEXT_DIM });
    if widgets::tip_long(presp, "Open another surface", None, "Click a surface in the model to open it in a new tab (or point at it there and press Shift+Tab)").clicked() {
        app.start_surface_pick();
        return true;
    }
    if let Some(sid) = close {
        app.close_pixel_tab(sid);
        return true;
    }
    if let Some(sid) = open {
        app.open_pixel_stack(sid);
        return true;
    }
    false
}

fn preview_rect(rect: Rect) -> Rect {
    let w = (rect.width() * 0.28).clamp(160.0, 320.0);
    Rect::from_min_size(pos2(rect.right() - w - 12.0, rect.bottom() - w * 0.75 - 12.0), vec2(w, w * 0.75))
}

fn to_px(img: Rect, zoom: f32, p: Pos2) -> [i32; 2] {
    let d = (p - img.min) / zoom;
    [d.x.floor() as i32, d.y.floor() as i32]
}

fn mirrored(p: [i32; 2], w: u32, h: u32, m: [bool; 2]) -> Vec<[i32; 2]> {
    let (mx, my) = (w as i32 - 1 - p[0], h as i32 - 1 - p[1]);
    let mut v = vec![p];
    if m[0] {
        v.push([mx, p[1]]);
    }
    if m[1] {
        v.push([p[0], my]);
    }
    if m[0] && m[1] {
        v.push([mx, my]);
    }
    v
}

fn zoom_step(z: f32, up: bool) -> f32 {
    if up { ZOOMS.iter().copied().find(|s| *s > z + 0.01).unwrap_or(z) } else { ZOOMS.iter().copied().rfind(|s| *s < z - 0.01).unwrap_or(z) }
}

/// Zoom one step about screen point `at`.
fn zoom_at(app: &mut App, rect: Rect, at: Pos2, up: bool) {
    (app.pixel.zoom, app.pixel.pan) = zoomed(app.pixel.zoom, app.pixel.pan, rect, at, up);
}

/// A zoom and pan one step in or out about screen point `at` (the pixel
/// under it stays where it is).
fn zoomed(z0: f32, pan: egui::Vec2, rect: Rect, at: Pos2, up: bool) -> (f32, egui::Vec2) {
    let z1 = zoom_step(z0, up);
    let c = rect.center() + pan;
    (z1, pan + (at - c) * (1.0 - z1 / z0))
}

fn input(app: &mut App, ui: &Ui, resp: &egui::Response, rect: Rect, pointer: Option<Pos2>, over_preview: bool) {
    let (scroll, space, mods) = ui.input(|i| {
        // Wheel notches (not smoothed), one zoom step each.
        let wheel: f32 = i.raw.events.iter().filter_map(|e| if let egui::Event::MouseWheel { delta, .. } = e { Some(delta.y + delta.x) } else { None }).sum();
        (wheel, i.key_down(egui::Key::Space), i.modifiers)
    });
    // The 3D preview, navigated like the viewport: drag orbits, Shift or
    // middle drag pans, scroll zooms, double-click resets the view.
    if over_preview || matches!(app.pixel.drag, Drag::Orbit | Drag::PreviewPan) {
        let d = ui.input(|i| i.pointer.delta());
        let h = preview_rect(rect).height();
        match app.pixel.drag {
            Drag::Orbit | Drag::PreviewPan => {
                // Shift switches between orbit and pan mid-drag, as in the viewport.
                let pan = matches!(app.pixel.drag, Drag::PreviewPan) != mods.shift;
                if pan {
                    app.pixel.preview_cam.pan_at(d.x, d.y, h, None);
                } else {
                    app.pixel.preview_cam.orbit(d.x, d.y);
                }
                if !ui.input(|i| i.pointer.any_down()) {
                    app.pixel.drag = Drag::None;
                }
                ui.ctx().set_cursor_icon(if pan { egui::CursorIcon::Grabbing } else { egui::CursorIcon::AllScroll });
                return;
            }
            _ => {}
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        if ui.input(|i| i.pointer.button_double_clicked(PointerButton::Primary)) {
            app.pixel.preview_cam = app.preview_camera();
            return;
        }
        if ui.input(|i| i.pointer.button_pressed(PointerButton::Middle)) {
            app.pixel.drag = Drag::PreviewPan;
        } else if ui.input(|i| i.pointer.any_pressed()) {
            app.pixel.drag = Drag::Orbit;
        }
        // Smooth scrolling (trackpads too), toward the target.
        let (smooth, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let f = (-smooth * 0.0024).exp() / pinch;
        if f != 1.0 {
            app.pixel.preview_cam.zoom(f, None);
        }
        return;
    }
    if scroll != 0.0 && resp.hovered() {
        if let Some(p) = pointer {
            zoom_at(app, rect, p, scroll > 0.0);
        }
    }
    let zoom_delta = ui.input(|i| i.zoom_delta());
    if zoom_delta != 1.0 && resp.hovered() {
        if let Some(p) = pointer {
            zoom_at(app, rect, p, zoom_delta > 1.0);
        }
    }
    // Panning: middle drag, or Space + drag.
    if matches!(app.pixel.drag, Drag::Pan) {
        app.pixel.pan += ui.input(|i| i.pointer.delta());
        if !ui.input(|i| i.pointer.any_down()) {
            app.pixel.drag = Drag::None;
        }
        return;
    }
    let pressed = |b| ui.input(|i| i.pointer.button_pressed(b));
    if resp.hovered() && matches!(app.pixel.drag, Drag::None) && (pressed(PointerButton::Middle) || (space && pressed(PointerButton::Primary))) {
        app.pixel.drag = Drag::Pan;
        return;
    }
    let Some(stack) = app.pixel_stack() else { return };
    let size = vec2(stack.w() as f32, stack.h() as f32);
    let img_rect = Rect::from_center_size(rect.center() + app.pixel.pan, size * app.pixel.zoom);
    let zoom = app.pixel.zoom;
    let at = pointer.map(|p| (to_px(img_rect, zoom, p), [(p.x - img_rect.min.x) / zoom, (p.y - img_rect.min.y) / zoom]));
    if matches!(app.pixel.drag, Drag::None) {
        if !resp.hovered() {
            return;
        }
        // An effect is being set up: clicks only pick Replace Colour's colours.
        if app.pixel.fx.is_some() {
            for b in [PointerButton::Primary, PointerButton::Secondary] {
                if let (true, Some((at, _))) = (pressed(b), at) {
                    super::pixel_fx::pick(app, at, b == PointerButton::Secondary);
                }
            }
            return;
        }
        // Right-click with Select (or over floating pixels): the menu.
        if pressed(PointerButton::Secondary) && (app.pixel.tool == Tool::Select || app.pixel.floating.is_some()) {
            if let Some(p) = pointer {
                app.ui.ctx_menu = Some(crate::ui::CtxMenu { pos: p, objects: false, opened_frame: true, pick: None });
            }
            return;
        }
        for b in [PointerButton::Primary, PointerButton::Secondary] {
            if pressed(b) {
                if let Some((at, atf)) = at {
                    press(app, at, atf, b, mods);
                }
                return;
            }
        }
        return;
    }
    if let Some((at, atf)) = at {
        drag_to(app, at, atf, mods);
    }
    if !ui.input(|i| i.pointer.any_down()) {
        release(app);
    }
}

/// The active layer's pixels, if it can be edited.
fn layer_px(app: &App) -> Option<Arc<Vec<Px>>> {
    let s = app.pixel_stack()?;
    s.layers.get(s.active).map(|l| l.px.clone())
}

/// How a mark is made: erasing ignores the ink; shading goes `forward`
/// (left button) or back, each pixel once per `touched` stroke.
struct Mark<'a> {
    erase: bool,
    forward: bool,
    touched: Option<&'a mut Vec<bool>>,
}

impl Mark<'_> {
    fn plain() -> Mark<'static> {
        Mark { erase: false, forward: true, touched: None }
    }
}

/// Change the active layer's pixels through a `Canvas` (with the tool's
/// ink, brush tip and mirroring), then update the model.
fn paint(app: &mut App, clip: bool, mark: Mark, f: impl FnOnce(&mut Canvas)) {
    let sel = if clip { app.pixel.sel.clone() } else { None };
    let (mirror, round) = (app.pixel.mirror, app.pixel.round);
    let ink = if mark.erase { crate::pixel::Ink::Simple } else { app.pixel.ink };
    let ramp = app.shade_ramp();
    let mask = app.pixel_mask();
    let Some(s) = app.pixel_stack_mut() else { return };
    let (w, h) = (s.w(), s.h());
    let Some(l) = s.layers.get_mut(s.active) else { return };
    let px = Arc::make_mut(&mut l.px);
    let mut own: Vec<bool>;
    let touched = match mark.touched {
        Some(t) => Some(t),
        None if ink == crate::pixel::Ink::Shading => {
            own = vec![false; px.len()];
            Some(&mut own)
        }
        None => None,
    };
    let mut c = Canvas::new(px, w, h);
    c.clip = sel;
    c.mirror = mirror;
    c.round = round;
    c.ink = ink;
    c.ramp = &ramp;
    c.forward = mark.forward;
    c.touched = touched;
    c.mask = mask.as_deref().map(|m| m.as_slice());
    f(&mut c);
    app.sync_pixel();
}

/// Pencil / eraser path through `pts` (pixel-perfect: the inner corner of
/// an L-shaped step is put back), extending `trail`.
fn stroke(cv: &mut Canvas, pts: &[[i32; 2]], trail: &mut Vec<[i32; 2]>, base: &[Px], size: u32, perfect: bool, c: Px) {
    for p in pts {
        if trail.last() == Some(p) {
            continue;
        }
        cv.dab(p[0], p[1], size, c);
        trail.push(*p);
        let n = trail.len();
        if perfect && size == 1 && n >= 3 {
            let (a, b, d) = (trail[n - 3], trail[n - 2], trail[n - 1]);
            let diagonal = (a[0] - d[0]).abs() == 1 && (a[1] - d[1]).abs() == 1;
            let corner = (b[0] == a[0] && b[1] == d[1]) || (b[1] == a[1] && b[0] == d[0]);
            if diagonal && corner {
                cv.restore(b[0], b[1], base);
                trail.remove(n - 2);
                // The end pixel may share a mirror image with the corner.
                cv.dab(d[0], d[1], size, c);
            }
        }
    }
}

/// Replace the active layer's pixels.
/// `px` without colour where there's no face to hold it.
pub(crate) fn masked(app: &mut App, mut px: Arc<Vec<Px>>) -> Arc<Vec<Px>> {
    if let Some(m) = app.pixel_mask() {
        if px.iter().zip(m.iter()).any(|(p, ok)| !ok && p[3] != 0) {
            for (p, ok) in Arc::make_mut(&mut px).iter_mut().zip(m.iter()) {
                if !ok {
                    *p = [0; 4];
                }
            }
        }
    }
    px
}

pub(crate) fn set_layer(app: &mut App, px: Arc<Vec<Px>>) {
    let px = masked(app, px);
    if let Some(s) = app.pixel_stack_mut() {
        let i = s.active;
        if let Some(l) = s.layers.get_mut(i) {
            l.px = px;
        }
    }
}

pub(crate) fn press(app: &mut App, at: [i32; 2], atf: [f32; 2], b: PointerButton, mods: egui::Modifiers) {
    let tool = app.pixel.tool;
    if tool == Tool::Ruler {
        ruler_press(app, atf, b);
        return;
    }
    let colour = |app: &App| {
        let c = if b == PointerButton::Secondary { app.secondary } else { app.primary };
        c.to_u8()
    };
    // The transform box: handles scale, outside the corners turns, inside
    // moves; anywhere else applies what's floating.
    let mode = crate::pixel::SelMode::from_mods(mods);
    // (Shift / Alt inside the box mean a new selection mode; on a handle
    // they shape the drag.)
    if tool.selects() && b == PointerButton::Primary {
        if let Some(kind) = xf_box(app).and_then(|bx| xf_hit(&bx, atf, app.pixel.zoom)).filter(|k| *k != XfKind::Move || mode == crate::pixel::SelMode::Replace) {
            xf_start(app, kind, atf, mods);
            return;
        }
    }
    drop_floating(app);
    // Alt picks a colour with the drawing tools.
    if picking(app, mods) {
        pick(app, at, b);
        return;
    }
    let Some(stack) = app.pixel_stack() else { return };
    if !tool.selects() && stack.layers.get(stack.active).is_some_and(|l| !l.visible) {
        app.notify("The active layer is hidden: show it to draw on it");
        return;
    }
    let Some(base) = layer_px(app) else { return };
    match tool {
        Tool::Pencil | Tool::Eraser => {
            app.checkpoint(tool.name());
            let erase = tool == Tool::Eraser;
            let c = if erase { [0; 4] } else { colour(app) };
            let (size, perfect) = (app.pixel.size, app.pixel.pixel_perfect);
            let pts = match app.pixel.last.filter(|_| mods.shift) {
                Some(a) => crate::pixel::line_points(a, at),
                None => vec![at],
            };
            let forward = b == PointerButton::Primary;
            let mut touched = vec![false; base.len()];
            let mut trail = Vec::new();
            paint(app, true, Mark { erase, forward, touched: Some(&mut touched) }, |cv| stroke(cv, &pts, &mut trail, &base, size, perfect && pts.len() == 1, c));
            app.pixel.drag = Drag::Paint { base, last: at, color: c, trail, forward, touched };
            app.pixel.last = Some(at);
        }
        Tool::Line | Tool::Rect | Tool::Ellipse => {
            app.checkpoint(tool.name());
            app.pixel.shape_forward = b == PointerButton::Primary;
            app.pixel.drag = Drag::Shape { base, start: at, color: colour(app) };
            drag_to(app, at, atf, mods);
        }
        Tool::Fill => {
            app.checkpoint("Fill");
            let c = colour(app);
            // Shift flips Contiguous / Every match for this click.
            let contiguous = app.pixel.contiguous != mods.shift;
            let sample = if app.pixel.fill_all { app.pixel_stack().map(|s| s.composite()) } else { None };
            let forward = b == PointerButton::Primary;
            paint(app, true, Mark { forward, ..Mark::plain() }, |cv| cv.fill(at[0], at[1], c, contiguous, sample.as_deref()));
            if layer_px(app).is_some_and(|p| *p == *base) {
                app.history.undo.pop();
            }
        }
        Tool::Select | Tool::Lasso | Tool::Wand => {
            // A new selection replaces the old one (kept for Reselect).
            if mode == crate::pixel::SelMode::Replace {
                if let Some(s) = app.pixel.sel.take() {
                    app.pixel.last_sel = Some(s);
                }
            }
            match tool {
                Tool::Select => {
                    app.pixel.select_end = Some(at);
                    app.pixel.drag = Drag::Select { start: at, mode };
                }
                Tool::Lasso => app.pixel.drag = Drag::Lasso { pts: vec![atf], mode },
                _ => {
                    let Some(stack) = app.pixel_stack() else { return };
                    let (w, h) = (stack.w(), stack.h());
                    let sample = if app.pixel.fill_all { stack.composite() } else { (*base).clone() };
                    let m = crate::pixel::same_colour(&sample, w, h, at[0], at[1], app.pixel.contiguous);
                    app.pixel.sel = crate::pixel::Sel::combine(app.pixel.sel.as_ref(), m, mode, w, h);
                }
            }
        }
        Tool::Picker | Tool::Ruler => {}
    }
}

/// Make the colour shown at `at` the primary (or secondary) colour.
/// Whether a click would pick a colour (the eyedropper, or Alt held).
fn picking(app: &App, mods: egui::Modifiers) -> bool {
    app.pixel.tool == Tool::Picker || mods.alt && !app.pixel.tool.selects()
}

/// The colour the eyedropper sees at `at`.
fn sample(app: &App, at: [i32; 2]) -> Option<[u8; 4]> {
    let s = app.pixel_stack()?;
    let (w, h) = (s.w() as i32, s.h() as i32);
    if at[0] < 0 || at[1] < 0 || at[0] >= w || at[1] >= h {
        return None;
    }
    let i = (at[1] * w + at[0]) as usize;
    let c = if app.pixel.pick_layer {
        s.layers.get(s.active).map(|l| l.px[i]).unwrap_or([0; 4])
    } else {
        // Only the top pixel matters: skip the full composite.
        let mut c = [0u8; 4];
        for l in s.layers.iter().filter(|l| l.visible) {
            c = crate::pixel::over(c, l.px[i], l.opacity);
        }
        c
    };
    if c[3] == 0 && !app.pixel.pick_layer {
        // Nothing on the layers: the voxel's own colour shows.
        let o = app.doc.get(s.patch.obj)?;
        let u = s.patch.underlay(&o.vol);
        let c = u.get_pixel(at[0] as u32, at[1] as u32).0;
        return (c[3] != 0).then_some(c);
    }
    (c[3] != 0).then_some(c)
}

fn pick(app: &mut App, at: [i32; 2], b: PointerButton) {
    let Some(c) = sample(app, at) else { return };
    let rgba = crate::document::Rgba::from_u8(c);
    if b == PointerButton::Secondary {
        app.secondary = rgba;
    } else {
        app.primary = rgba;
    }
}

pub(crate) fn drag_to(app: &mut App, at: [i32; 2], atf: [f32; 2], mods: egui::Modifiers) {
    if let Drag::Ruler { end, grab, orig } = app.pixel.drag {
        ruler_drag(app, end, grab, orig, atf, mods.shift);
        return;
    }
    let tool = app.pixel.tool;
    let size = app.pixel.size;
    let filled = app.pixel.filled;
    if let Drag::Lasso { pts, .. } = &mut app.pixel.drag {
        // A point every half pixel or so.
        if pts.last().is_none_or(|l| (l[0] - atf[0]).hypot(l[1] - atf[1]) >= 0.5) {
            pts.push(atf);
        }
        return;
    }
    if let Drag::Paint { .. } = app.pixel.drag {
        let Drag::Paint { base, last, color, mut trail, forward, mut touched } = std::mem::take(&mut app.pixel.drag) else { unreachable!() };
        if last != at {
            let perfect = app.pixel.pixel_perfect;
            let pts = crate::pixel::line_points(last, at);
            let erase = tool == Tool::Eraser;
            paint(app, true, Mark { erase, forward, touched: Some(&mut touched) }, |cv| stroke(cv, &pts, &mut trail, &base, size, perfect, color));
            app.pixel.last = Some(at);
        }
        app.pixel.drag = Drag::Paint { base, last: at, color, trail, forward, touched };
        return;
    }
    match app.pixel.drag.clone() {
        Drag::Shape { base, start, color } => {
            let mut end = at;
            if mods.shift {
                let (dx, dy) = (at[0] - start[0], at[1] - start[1]);
                if tool == Tool::Line {
                    // Snap to 0°, 45° or 90°.
                    let (ax, ay) = (dx.abs(), dy.abs());
                    end = if ax > 2 * ay {
                        [at[0], start[1]]
                    } else if ay > 2 * ax {
                        [start[0], at[1]]
                    } else {
                        let d = ax.max(ay);
                        [start[0] + d * dx.signum(), start[1] + d * dy.signum()]
                    };
                } else {
                    let d = dx.abs().max(dy.abs());
                    end = [start[0] + d * if dx < 0 { -1 } else { 1 }, start[1] + d * if dy < 0 { -1 } else { 1 }];
                }
            }
            set_layer(app, base.clone());
            let forward = app.pixel.shape_forward;
            paint(app, true, Mark { forward, ..Mark::plain() }, |cv| match tool {
                Tool::Line => cv.line(start, end, size, color),
                Tool::Rect => cv.rect(IRect::from_corners(start, end), filled, size, color),
                _ => cv.ellipse(IRect::from_corners(start, end), filled, size, color),
            });
            app.pixel.last = Some(end);
        }
        Drag::Select { .. } => app.pixel.select_end = Some(at),
        Drag::Xf { kind, start, rect0, angle0, .. } => xf_drag(app, kind, start, rect0, angle0, atf, mods),
        _ => {}
    }
}

pub(crate) fn release(app: &mut App) {
    let drag = std::mem::take(&mut app.pixel.drag);
    match drag {
        Drag::Paint { base, .. } | Drag::Shape { base, .. } => {
            if layer_px(app).is_some_and(|p| *p == *base) {
                app.history.undo.pop();
            }
        }
        Drag::Select { start, mode } => {
            // Where the pointer was released (the last update moved `last`).
            let end = app.pixel.select_end.unwrap_or(start);
            let (w, h) = app.pixel_stack().map(|s| (s.w(), s.h())).unwrap_or((0, 0));
            let r = IRect::from_corners(start, end).clip(w, h);
            // A click (no drag) only deselects.
            if !r.is_empty() && start != end {
                let new = crate::pixel::Sel::rect(r, w).to_mask(h);
                app.pixel.sel = crate::pixel::Sel::combine(app.pixel.sel.as_ref(), new, mode, w, h);
            }
        }
        // A click inside the selection, not a drag: put it back and click.
        Drag::Xf { kind, start, rect0, angle0, fresh: true, mode } if app.pixel.floating.as_ref().is_some_and(|f| f.bx.rect == rect0 && f.bx.angle == angle0) => {
            cancel_floating(app);
            // Inside: a plain click selects anew (the wand) or deselects.
            if kind == XfKind::Move && mode == crate::pixel::SelMode::Replace {
                if let Some(s) = app.pixel.sel.take() {
                    app.pixel.last_sel = Some(s);
                }
            }
            if app.pixel.tool == Tool::Wand {
                if let Some(stack) = app.pixel_stack() {
                    let (w, h) = (stack.w(), stack.h());
                    let sample = if app.pixel.fill_all { stack.composite() } else { stack.layers.get(stack.active).map(|l| (*l.px).clone()).unwrap_or_default() };
                    let m = crate::pixel::same_colour(&sample, w, h, start[0].floor() as i32, start[1].floor() as i32, app.pixel.contiguous);
                    app.pixel.sel = crate::pixel::Sel::combine(app.pixel.sel.as_ref(), m, mode, w, h);
                }
            }
        }
        Drag::Lasso { pts, mode } => {
            let (w, h) = app.pixel_stack().map(|s| (s.w(), s.h())).unwrap_or((0, 0));
            if pts.len() >= 3 {
                let new = crate::pixel::polygon_mask(&pts, w, h);
                app.pixel.sel = crate::pixel::Sel::combine(app.pixel.sel.as_ref(), new, mode, w, h);
            }
        }
        _ => {}
    }
}

/// A key press in the Pixel mode: its commands, then its other keys.
/// Returns whether the key was used.
pub fn dispatch(app: &mut App, p: Press) -> bool {
    // An effect's window is open: Enter keeps it, Esc puts the layer back,
    // the view keys still work and the rest wait.
    if app.pixel.fx.is_some() {
        let plain = !p.mods.command && !p.mods.alt && !p.mods.shift;
        match p.key {
            egui::Key::Enter if plain => super::pixel_fx::ok(app),
            egui::Key::Escape if plain => super::pixel_fx::cancel(app),
            _ => {
                if let Some(c) = crate::commands::lookup_pixel(&p).filter(|c| cmd_enabled(app, *c)) {
                    run(app, c);
                } else if plain && matches!(p.key, egui::Key::F | egui::Key::Home | egui::Key::Plus | egui::Key::Equals | egui::Key::Minus) {
                    key(app, p);
                }
            }
        }
        return true;
    }
    if let Some(c) = crate::commands::lookup_pixel(&p) {
        if cmd_enabled(app, c) {
            run(app, c);
            return true;
        }
        // Not now: Enter and Esc still mean something else; the rest do nothing.
        if !matches!(c, PixelCmd::Apply | PixelCmd::Cancel) {
            return true;
        }
    }
    key(app, p)
}

/// Keys in the Pixel mode that aren't commands (see `commands::PixelCmd`).
/// Returns whether the key was used.
pub fn key(app: &mut App, p: Press) -> bool {
    use egui::Key;
    let m = p.mods;
    if m.command || m.alt {
        return false;
    }
    // Arrows move the selected pixels (Shift: 8 at a time).
    let step = if m.shift { 8 } else { 1 };
    let arrow = match p.key {
        Key::ArrowLeft => Some((-step, 0)),
        Key::ArrowRight => Some((step, 0)),
        Key::ArrowUp => Some((0, -step)),
        Key::ArrowDown => Some((0, step)),
        _ => None,
    };
    if let Some((dx, dy)) = arrow {
        if app.pixel.floating.is_some() || app.pixel.sel.is_some() {
            transform(app, Xform::Move(dx, dy));
        }
        return true;
    }
    if m.shift {
        return false;
    }
    if let Some(t) = Tool::ALL.into_iter().find(|t| t.key() == p.key) {
        app.pixel.tool = t;
        return true;
    }
    match p.key {
        Key::OpenBracket => {
            app.pixel.size = app.pixel.size.saturating_sub(1).max(1);
            true
        }
        Key::CloseBracket => {
            app.pixel.size = (app.pixel.size + 1).min(16);
            true
        }
        Key::F | Key::Home => {
            app.pixel.fit = true;
            true
        }
        Key::Plus | Key::Equals => {
            app.pixel.zoom = zoom_step(app.pixel.zoom, true);
            true
        }
        Key::Minus => {
            app.pixel.zoom = zoom_step(app.pixel.zoom, false);
            true
        }
        // Esc stops what's under way, then deselects; it never leaves the
        // mode (Shift+Tab or the Model button does).
        Key::Escape => {
            if app.pixel.tool == Tool::Ruler && app.pixel.ruler.is_some() && matches!(app.pixel.drag, Drag::None) {
                app.pixel.ruler = None;
            } else if !matches!(app.pixel.drag, Drag::None) {
                release(app);
            } else if app.pixel.floating.is_some() {
                cancel_floating(app);
            } else if app.pixel.sel.is_some() {
                deselect(app);
            }
            true
        }
        Key::Enter => {
            drop_floating(app);
            true
        }
        _ => false,
    }
}

/// Whether a Pixel mode command can run now.
pub fn cmd_enabled(app: &App, c: PixelCmd) -> bool {
    use PixelCmd as P;
    if app.mode != Mode::Pixel {
        return false;
    }
    let Some(s) = app.pixel_stack() else { return false };
    let (sel, fl, idle) = (app.pixel.sel.is_some(), app.pixel.floating.is_some(), matches!(app.pixel.drag, Drag::None));
    // While an effect is set up only the view can change.
    if app.pixel.fx.is_some() {
        return matches!(c, P::Fit | P::Grid | P::Underlay | P::DepthShade);
    }
    match c {
        P::Effect(_) => idle && s.layers.get(s.active).is_some_and(|l| l.visible),
        P::Paste => app.pixel.clip.is_some(),
        P::Clear | P::Deselect => sel || fl,
        P::Reselect => app.pixel.last_sel.is_some() && !sel && !fl,
        P::Apply | P::Cancel => fl && idle,
        P::MergeDown => s.active > 0,
        P::DeleteLayer | P::Flatten => s.layers.len() > 1,
        _ => true,
    }
}

/// Run a Pixel mode command.
pub fn run(app: &mut App, c: PixelCmd) {
    use PixelCmd as P;
    match c {
        P::Cut => cut(app),
        P::Copy => {
            copy(app);
        }
        P::Paste => paste(app),
        P::Clear => clear(app),
        P::SelectAll => {
            drop_floating(app);
            if let Some(s) = app.pixel_stack() {
                app.pixel.sel = Some(crate::pixel::Sel::rect(IRect { x0: 0, y0: 0, x1: s.w() as i32, y1: s.h() as i32 }, s.w()));
            }
        }
        P::Deselect => deselect(app),
        P::Reselect => app.pixel.sel = app.pixel.last_sel.clone(),
        P::Invert => {
            drop_floating(app);
            if let Some(s) = app.pixel_stack() {
                let (w, h) = (s.w(), s.h());
                app.pixel.sel = crate::pixel::Sel::invert(app.pixel.sel.as_ref(), w, h);
            }
        }
        P::FlipH => transform(app, Xform::FlipH),
        P::FlipV => transform(app, Xform::FlipV),
        P::RotateCw => transform(app, Xform::RotCw),
        P::RotateCcw => transform(app, Xform::RotCcw),
        P::Rotate180 => transform(app, Xform::Rot180),
        P::ShiftLeft => transform(app, Xform::Shift(-1, 0)),
        P::ShiftRight => transform(app, Xform::Shift(1, 0)),
        P::ShiftUp => transform(app, Xform::Shift(0, -1)),
        P::ShiftDown => transform(app, Xform::Shift(0, 1)),
        P::Transform => {
            if lift(app, true) {
                app.pixel.tool = Tool::Select;
            }
        }
        P::Apply => drop_floating(app),
        P::Cancel => cancel_floating(app),
        P::NewLayer | P::DuplicateLayer | P::DeleteLayer | P::MergeDown | P::Flatten => {
            drop_floating(app);
            match c {
                P::NewLayer => app.edit_pixel_stack("New Layer", |s| {
                    s.add_layer();
                    true
                }),
                P::DuplicateLayer => app.edit_pixel_stack("Duplicate Layer", |s| {
                    s.duplicate_layer();
                    true
                }),
                P::DeleteLayer => app.edit_pixel_stack("Delete Layer", |s| s.delete_layer()),
                P::MergeDown => app.edit_pixel_stack("Merge Down", |s| s.merge_down()),
                _ => app.edit_pixel_stack("Flatten", |s| {
                    s.flatten();
                    true
                }),
            }
        }
        P::Fit => app.pixel.fit = true,
        P::Grid => app.settings.pixel_grid = !app.settings.pixel_grid,
        P::Underlay => app.settings.pixel_underlay = !app.settings.pixel_underlay,
        P::DepthShade => app.settings.pixel_depth_shade = !app.settings.pixel_depth_shade,
        P::Effect(f) => super::pixel_fx::open(app, f),
    }
}

/// Drop what's floating and forget the selection (Reselect brings it back).
fn deselect(app: &mut App) {
    drop_floating(app);
    if let Some(s) = app.pixel.sel.take() {
        app.pixel.last_sel = Some(s);
    }
}

/// Changes to the selected pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Xform {
    FlipH,
    FlipV,
    RotCw,
    RotCcw,
    Rot180,
    /// Roll the pixels inside the selection, wrapping around.
    Shift(i32, i32),
    /// Move the selected pixels.
    Move(i32, i32),
}

/// Make the selected pixels (or the whole layer) float so they can be
/// moved and transformed; `hole` clears them from under (else they're a
/// copy). False if there's nothing to lift.
fn lift(app: &mut App, hole: bool) -> bool {
    if app.pixel.floating.is_some() {
        return true;
    }
    let Some(s) = app.pixel_stack() else { return false };
    let (w, h) = (s.w(), s.h());
    let Some(layer) = s.layers.get(s.active) else { return false };
    if !layer.visible {
        app.notify("The active layer is hidden: show it to change it");
        return false;
    }
    let sel = app.pixel.sel.clone();
    let r = sel.as_ref().map(|s| s.r).unwrap_or(IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }).clip(w, h);
    if r.is_empty() {
        return false;
    }
    let orig = layer.px.clone();
    let mut base = (*orig).clone();
    let mut px = Vec::with_capacity((r.width() * r.height()) as usize);
    let mut mask = Vec::with_capacity(px.capacity());
    for y in r.y0..r.y1 {
        for x in r.x0..r.x1 {
            let i = (y * w as i32 + x) as usize;
            let inside = sel.as_ref().is_none_or(|s| s.contains(x, y));
            mask.push(inside);
            px.push(if inside { base[i] } else { [0; 4] });
            if hole && inside {
                base[i] = [0; 4];
            }
        }
    }
    let shaped = sel.as_ref().is_some_and(|s| s.mask.is_some());
    let mut f = Floating::new(s.id, layer.id, orig, Arc::new(base), px, r.width() as u32, r.height() as u32, [r.x0, r.y0]);
    if shaped {
        f.src_mask = Some(mask);
    }
    f.smooth = app.settings.pixel_rotsprite;
    f.render();
    f.sel0 = sel;
    app.checkpoint("Transform Pixels");
    app.pixel.floating = Some(f);
    show_floating(app);
    true
}

/// Flip, rotate, roll or move the selected pixels; they stay floating
/// (Enter or a click outside applies, Esc puts them back).
pub fn transform(app: &mut App, op: Xform) {
    if !lift(app, true) {
        return;
    }
    let Some(f) = app.pixel.floating.as_mut() else { return };
    let (w, h) = (f.sw as usize, f.sh as usize);
    match op {
        Xform::Move(dx, dy) => {
            let r = &mut f.bx.rect;
            *r = [r[0] + dx as f32, r[1] + dy as f32, r[2] + dx as f32, r[3] + dy as f32];
        }
        _ => {
            f.src = rearrange(&f.src, w, h, op);
            f.src_mask = f.src_mask.as_ref().map(|m| rearrange(m, w, h, op));
            f.src_changed();
            if matches!(op, Xform::RotCw | Xform::RotCcw) {
                // Turned about its centre: w × h becomes h × w.
                (f.sw, f.sh) = (h as u32, w as u32);
                let c = f.bx.centre();
                let [bw, bh] = f.bx.size();
                let whole = f.bx.rect.iter().all(|v| v.fract() == 0.0);
                let (mut x0, mut y0) = (c[0] - bh / 2.0, c[1] - bw / 2.0);
                if whole {
                    (x0, y0) = (x0.floor(), y0.floor());
                }
                f.bx.rect = [x0, y0, x0 + bh, y0 + bw];
            }
        }
    }
    f.render();
    show_floating(app);
}

/// A `w` × `h` grid flipped, turned (the result is `h` × `w`) or rolled.
fn rearrange<T: Copy>(v: &[T], w: usize, h: usize, op: Xform) -> Vec<T> {
    let mut out = v.to_vec();
    match op {
        Xform::FlipH => {
            for row in out.chunks_mut(w) {
                row.reverse();
            }
        }
        Xform::FlipV => {
            for y in 0..h {
                out[y * w..(y + 1) * w].copy_from_slice(&v[(h - 1 - y) * w..(h - y) * w]);
            }
        }
        Xform::Rot180 => out.reverse(),
        Xform::RotCw | Xform::RotCcw => {
            for y in 0..h {
                for x in 0..w {
                    let (nx, ny) = if op == Xform::RotCw { (h - 1 - y, x) } else { (y, w - 1 - x) };
                    out[ny * h + nx] = v[y * w + x];
                }
            }
        }
        Xform::Shift(dx, dy) => {
            for y in 0..h {
                for x in 0..w {
                    let sx = (x as i32 - dx).rem_euclid(w as i32) as usize;
                    let sy = (y as i32 - dy).rem_euclid(h as i32) as usize;
                    out[y * w + x] = v[sy * w + sx];
                }
            }
        }
        Xform::Move(..) => {}
    }
    out
}

/// Turn floating pixels with RotSprite or not.
pub fn set_smooth(app: &mut App, on: bool) {
    if let Some(f) = app.pixel.floating.as_mut() {
        f.smooth = on;
        f.render();
        show_floating(app);
    }
}

/// Clear the pixels in `sel` on the active layer (one undo step).
fn clear_pixels(app: &mut App, sel: crate::pixel::Sel) {
    app.checkpoint("Clear Pixels");
    let before = layer_px(app);
    let r = sel.r;
    paint(app, false, Mark { erase: true, ..Mark::plain() }, |cv| {
        cv.mirror = [false; 2];
        cv.clip = Some(sel);
        cv.rect(r, true, 1, [0; 4]);
    });
    if before == layer_px(app) {
        app.history.undo.pop();
    }
}

/// Delete: the floating pixels go (a lift's hole stays), else the
/// selected pixels are cleared.
fn clear(app: &mut App) {
    if let Some(f) = app.pixel.floating.take() {
        set_layer(app, f.base.clone());
        app.sync_pixel();
        if *f.base == *f.orig {
            app.history.undo.pop();
        }
        app.pixel.sel = None;
    } else if let Some(sel) = app.pixel.sel.clone() {
        clear_pixels(app, sel);
    }
}

/// Copy the selection (or the whole canvas) of the active layer, or the
/// floating pixels as they look now.
pub fn copy(app: &mut App) -> Option<crate::pixel::Sel> {
    let clip = if let Some(f) = &app.pixel.floating {
        let b = f.out.0;
        Clip { w: b.width() as u32, h: b.height() as u32, px: f.out.1.clone(), origin: [b.x0, b.y0] }
    } else {
        let s = app.pixel_stack()?;
        let (w, h) = (s.w(), s.h());
        let sel = app.pixel.sel.clone();
        let r = sel.as_ref().map(|s| s.r).unwrap_or(IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }).clip(w, h);
        if r.is_empty() {
            return None;
        }
        let layer = s.layers.get(s.active)?;
        let mut px = Vec::with_capacity((r.width() * r.height()) as usize);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let inside = sel.as_ref().is_none_or(|s| s.contains(x, y));
                px.push(if inside { layer.px[(y * w as i32 + x) as usize] } else { [0; 4] });
            }
        }
        Clip { w: r.width() as u32, h: r.height() as u32, px, origin: [r.x0, r.y0] }
    };
    if clip.w == 0 || clip.h == 0 {
        return None;
    }
    let w = app.pixel_stack().map(|s| s.w()).unwrap_or(1);
    let r = app.pixel.sel.clone().filter(|_| app.pixel.floating.is_none()).unwrap_or_else(|| crate::pixel::Sel::rect(IRect { x0: clip.origin[0], y0: clip.origin[1], x1: clip.origin[0] + clip.w as i32, y1: clip.origin[1] + clip.h as i32 }, w));
    app.notify(format!("Copied {} × {} pixels", clip.w, clip.h));
    app.pixel.clip_note = Some(format!("mtzdVoxel pixels {} × {}", clip.w, clip.h));
    app.pixel.clip = Some(clip);
    Some(r)
}

pub fn cut(app: &mut App) {
    let had_float = app.pixel.floating.is_some();
    let Some(r) = copy(app) else { return };
    if had_float {
        clear(app);
    } else {
        clear_pixels(app, r);
        app.pixel.sel = None;
    }
}

/// Paste the copied pixels onto the active layer as floating pixels:
/// where they were copied from if that's in view, else in the middle of
/// the view.
pub fn paste(app: &mut App) {
    let Some(clip) = app.pixel.clip.clone() else {
        app.notify("Nothing copied yet: select pixels and press Ctrl+C");
        return;
    };
    drop_floating(app);
    let Some(s) = app.pixel_stack() else { return };
    let Some(layer) = s.layers.get(s.active) else { return };
    if !layer.visible {
        app.notify("The active layer is hidden: show it to paste on it");
        return;
    }
    let (w, h) = (s.w() as i32, s.h() as i32);
    let full = IRect { x0: 0, y0: 0, x1: w, y1: h };
    let vis = app.pixel.visible.unwrap_or(full);
    let (cw, ch) = (clip.w as i32, clip.h as i32);
    let centre = [clip.origin[0] + cw / 2, clip.origin[1] + ch / 2];
    let pos = if vis.contains(centre[0], centre[1]) && full.contains(centre[0], centre[1]) {
        clip.origin
    } else {
        [(vis.x0 + vis.x1) / 2 - cw / 2, (vis.y0 + vis.y1) / 2 - ch / 2]
    };
    let mut f = Floating::new(s.id, layer.id, layer.px.clone(), layer.px.clone(), clip.px, clip.w, clip.h, pos);
    f.smooth = app.settings.pixel_rotsprite;
    f.sel0 = app.pixel.sel.clone();
    app.checkpoint("Paste");
    app.pixel.floating = Some(f);
    app.pixel.tool = Tool::Select;
    show_floating(app);
}

/// Put the floating pixels on their layer (clipped to the canvas and the
/// cells that can hold colour) and select their bounds.
fn show_floating(app: &mut App) {
    let Some(s) = app.pixel_stack() else { return };
    let (w, h) = (s.w(), s.h());
    let Some(f) = app.pixel.floating.as_ref() else { return };
    let px = f.composite(w, h);
    let px = masked(app, Arc::new(px));
    if let Some(f) = app.pixel.floating.as_mut() {
        f.shown = Some(px.clone());
    }
    // (The selection is made when they're applied; the box shows them.)
    app.pixel.sel = None;
    set_layer(app, px);
    app.sync_pixel();
}

/// Keep the floating pixels where they are (the layer already shows them).
pub fn drop_floating(app: &mut App) {
    if let Some(f) = app.pixel.floating.take() {
        let (w, h) = app.pixel_stack().map(|s| (s.w(), s.h())).unwrap_or((0, 0));
        app.pixel.sel = f.selection(w, h);
        // Nothing changed (put back where it was, or off the canvas).
        if f.shown.as_ref().is_some_and(|p| **p == *f.orig) {
            app.history.undo.pop();
        }
    }
}

/// Put the layer back as it was before the paste or lift.
pub fn cancel_floating(app: &mut App) {
    if let Some(f) = app.pixel.floating.take() {
        set_layer(app, f.orig.clone());
        app.sync_pixel();
        app.history.undo.pop();
        app.pixel.sel = f.sel0;
    }
}

/// Floating pixels whose layer changed some other way (undo, another tab
/// or layer) are dropped as they are.
fn check_floating(app: &mut App) {
    let Some(f) = &app.pixel.floating else { return };
    let ok = app.pixel.stack == Some(f.stack) && app.pixel_stack().and_then(|s| s.layers.get(s.active)).is_some_and(|l| l.id == f.layer && f.shown.as_ref().is_some_and(|p| Arc::ptr_eq(p, &l.px)));
    if !ok {
        app.pixel.floating = None;
    }
}

/// The transform box under the pointer: the floating pixels, or the
/// selection (with the Select tool).
fn xf_box(app: &App) -> Option<XfBox> {
    if let Some(f) = &app.pixel.floating {
        return Some(f.bx);
    }
    app.pixel.tool.selects().then(|| app.pixel.sel.as_ref().map(|s| XfBox::of(s.r))).flatten()
}

/// Handle sizes, in screen points.
const HANDLE: f32 = 7.0;
const ROTATE_ZONE: f32 = 24.0;

/// What a press at canvas point `p` would grab on box `b`.
fn xf_hit(b: &XfBox, p: [f32; 2], zoom: f32) -> Option<XfKind> {
    let l = b.to_local(p);
    let [hx, hy] = [b.size()[0] / 2.0, b.size()[1] / 2.0];
    let tol = HANDLE / zoom;
    // Edge handles only when there's room between the corners.
    let mids = b.size()[0].min(b.size()[1]) * zoom >= 4.0 * HANDLE;
    let inside = l[0].abs() <= hx && l[1].abs() <= hy;
    // A small box is mostly handles: inside it moves.
    if l[0].abs() < hx && l[1].abs() < hy && b.size()[0].min(b.size()[1]) * zoom < 4.0 * HANDLE {
        return Some(XfKind::Move);
    }
    for (sx, sy) in handles(mids) {
        let (dx, dy) = (l[0] - sx as f32 * hx, l[1] - sy as f32 * hy);
        if dx.abs() <= tol && dy.abs() <= tol {
            return Some(XfKind::Scale(sx, sy));
        }
    }
    if inside {
        return Some(XfKind::Move);
    }
    let near_corner = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().any(|(sx, sy)| {
        let (dx, dy) = (l[0] - sx * hx, l[1] - sy * hy);
        (dx * dx + dy * dy).sqrt() * zoom <= ROTATE_ZONE
    });
    near_corner.then_some(XfKind::Rotate)
}

fn handles(mids: bool) -> impl Iterator<Item = (i8, i8)> {
    [(-1, -1), (1, -1), (1, 1), (-1, 1), (0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().filter(move |(x, y)| mids || (*x != 0 && *y != 0))
}

fn xf_cursor(kind: XfKind, angle: f32) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    match kind {
        XfKind::Move => C::Move,
        XfKind::Rotate => C::Crosshair,
        XfKind::Scale(sx, sy) => {
            let a = (sy as f32).atan2(sx as f32) + angle;
            let deg = a.to_degrees().rem_euclid(180.0);
            match ((deg + 22.5) / 45.0) as i32 % 4 {
                0 => C::ResizeHorizontal,
                1 => C::ResizeNwSe,
                2 => C::ResizeVertical,
                _ => C::ResizeNeSw,
            }
        }
    }
}

/// Follow the pointer at canvas point `p` in a transform drag.
fn xf_drag(app: &mut App, kind: XfKind, start: [f32; 2], rect0: [f32; 4], angle0: f32, p: [f32; 2], mods: egui::Modifiers) {
    let b0 = XfBox { rect: rect0, angle: angle0 };
    let mut b = b0;
    match kind {
        XfKind::Move => {
            let (mut dx, mut dy) = ((p[0] - start[0]).round(), (p[1] - start[1]).round());
            if mods.shift {
                if dx.abs() > dy.abs() {
                    dy = 0.0;
                } else {
                    dx = 0.0;
                }
            }
            b.rect = [rect0[0] + dx, rect0[1] + dy, rect0[2] + dx, rect0[3] + dy];
        }
        XfKind::Rotate => {
            let c = b0.centre();
            let a0 = (start[1] - c[1]).atan2(start[0] - c[0]);
            let a1 = (p[1] - c[1]).atan2(p[0] - c[0]);
            let mut a = angle0 + a1 - a0;
            if mods.shift {
                let step = 15f32.to_radians();
                a = (a / step).round() * step;
            }
            // Back to (-180°, 180°]; close to a right angle is one.
            a = (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            let right = std::f32::consts::FRAC_PI_2;
            let q = (a / right).round();
            if (a - q * right).abs() < 0.5f32.to_radians() {
                a = if q == 0.0 { 0.0 } else { q * right };
            }
            b.angle = a;
        }
        XfKind::Scale(hx, hy) => {
            let (l0, l) = (b0.to_local(start), b0.to_local(p));
            let d = [l[0] - l0[0], l[1] - l0[1]];
            let [w0, h0] = b0.size();
            let (mut x0, mut x1, mut y0, mut y1) = (-w0 / 2.0, w0 / 2.0, -h0 / 2.0, h0 / 2.0);
            match hx {
                1 => x1 += d[0],
                -1 => x0 += d[0],
                _ => {}
            }
            match hy {
                1 => y1 += d[1],
                -1 => y0 += d[1],
                _ => {}
            }
            if mods.alt {
                // About the centre.
                match hx {
                    1 => x0 = -x1,
                    -1 => x1 = -x0,
                    _ => {}
                }
                match hy {
                    1 => y0 = -y1,
                    -1 => y1 = -y0,
                    _ => {}
                }
            }
            if mods.shift && w0 > 0.0 && h0 > 0.0 {
                // Keep the shape: the larger change wins.
                let (kx, ky) = ((x1 - x0) / w0, (y1 - y0) / h0);
                let k = match (hx, hy) {
                    (0, _) => ky,
                    (_, 0) => kx,
                    _ => if (kx - 1.0).abs() > (ky - 1.0).abs() { kx } else { ky },
                };
                let (nw, nh) = (w0 * k, h0 * k);
                let fit = |a: &mut f32, b: &mut f32, side: i8, n: f32| match (side, mods.alt) {
                    (1, false) => *b = *a + n,
                    (-1, false) => *a = *b - n,
                    _ => {
                        let m = (*a + *b) / 2.0;
                        (*a, *b) = (m - n / 2.0, m + n / 2.0);
                    }
                };
                fit(&mut x0, &mut x1, hx, nw);
                fit(&mut y0, &mut y1, hy, nh);
            }
            let c0 = b0.centre();
            if angle0 == 0.0 {
                // Whole pixels when not turned.
                let mut r = [(c0[0] + x0).round(), (c0[1] + y0).round(), (c0[0] + x1).round(), (c0[1] + y1).round()];
                if r[2] - r[0] < 1.0 {
                    if hx < 0 { r[0] = r[2] - 1.0 } else { r[2] = r[0] + 1.0 }
                }
                if r[3] - r[1] < 1.0 {
                    if hy < 0 { r[1] = r[3] - 1.0 } else { r[3] = r[1] + 1.0 }
                }
                b.rect = r;
            } else {
                let (nw, nh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
                let m = b0.to_canvas([(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
                b.rect = [m[0] - nw / 2.0, m[1] - nh / 2.0, m[0] + nw / 2.0, m[1] + nh / 2.0];
            }
        }
    }
    let Some(f) = app.pixel.floating.as_mut() else { return };
    if f.bx != b {
        f.bx = b;
        f.render();
        show_floating(app);
    }
}

/// Start a transform drag at canvas point `p` (lifting the selection
/// first; Ctrl lifts a copy, or stamps the floating pixels and goes on
/// with a copy).
fn xf_start(app: &mut App, kind: XfKind, p: [f32; 2], mods: egui::Modifiers) {
    let copy = mods.command && kind == XfKind::Move;
    let fresh = app.pixel.floating.is_none();
    if let Some(f) = app.pixel.floating.as_mut() {
        if copy {
            if let Some(s) = f.shown.clone() {
                f.base = s;
            }
        }
    } else if !lift(app, !copy) {
        return;
    }
    let Some(f) = &app.pixel.floating else { return };
    app.pixel.drag = Drag::Xf { kind, start: p, rect0: f.bx.rect, angle0: f.bx.angle, fresh, mode: crate::pixel::SelMode::from_mods(mods) };
}

/// A black line with white dashes over it.
fn ants(painter: &egui::Painter, pts: &[Pos2]) {
    painter.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.0, Color32::BLACK)));
    painter.extend(egui::Shape::dashed_line(pts, Stroke::new(1.0, Color32::WHITE), 4.0, 4.0));
}

/// The selection's edge: runs of pixel edges between selected and
/// unselected pixels.
fn draw_sel(painter: &egui::Painter, img_rect: Rect, zoom: f32, sel: &crate::pixel::Sel, h: u32) {
    let r = sel.r;
    let at = |x: i32, y: i32| img_rect.min + vec2(x as f32, y as f32) * zoom;
    if sel.mask.is_none() {
        ants(painter, &[at(r.x0, r.y0), at(r.x1, r.y0), at(r.x1, r.y1), at(r.x0, r.y1), at(r.x0, r.y0)]);
        return;
    }
    let _ = h;
    let inside = |x: i32, y: i32| sel.contains(x, y);
    let mut runs: Vec<[Pos2; 2]> = Vec::new();
    // Horizontal edges (between rows y-1 and y).
    for y in r.y0..=r.y1 {
        let mut start = None;
        for x in r.x0..=r.x1 {
            let edge = x < r.x1 && inside(x, y - 1) != inside(x, y);
            match (edge, start) {
                (true, None) => start = Some(x),
                (false, Some(s)) => {
                    runs.push([at(s, y), at(x, y)]);
                    start = None;
                }
                _ => {}
            }
        }
    }
    // Vertical edges (between columns x-1 and x).
    for x in r.x0..=r.x1 {
        let mut start = None;
        for y in r.y0..=r.y1 {
            let edge = y < r.y1 && inside(x - 1, y) != inside(x, y);
            match (edge, start) {
                (true, None) => start = Some(y),
                (false, Some(s)) => {
                    runs.push([at(x, s), at(x, y)]);
                    start = None;
                }
                _ => {}
            }
        }
    }
    let clip = painter.clip_rect();
    for run in runs.iter().filter(|r| clip.intersects(Rect::from_two_pos(r[0], r[1]).expand(1.0))) {
        ants(painter, run);
    }
}

/// Draw the floating pixels (whole, over everything), the transform box
/// and its handles.
fn draw_xf(app: &mut App, ui: &Ui, painter: &egui::Painter, img_rect: Rect, zoom: f32, pointer: Option<Pos2>) {
    let to_screen = |p: [f32; 2]| img_rect.min + vec2(p[0], p[1]) * zoom;
    if let Some(f) = &app.pixel.floating {
        let (b, out) = &f.out;
        if b.width() > 0 && b.height() > 0 {
            let key = hash_of((f.stack, f.rev));
            if app.pixel.float_tex.as_ref().is_none_or(|t| t.0 != key) {
                let img = egui::ColorImage::from_rgba_unmultiplied([b.width() as usize, b.height() as usize], &out.iter().flatten().copied().collect::<Vec<u8>>());
                match &mut app.pixel.float_tex {
                    Some((k, t)) => {
                        t.set(img, egui::TextureOptions::NEAREST);
                        *k = key;
                    }
                    None => app.pixel.float_tex = Some((key, ui.ctx().load_texture("px_float", img, egui::TextureOptions::NEAREST))),
                }
            }
            if let Some((_, t)) = &app.pixel.float_tex {
                let r = Rect::from_min_max(to_screen([b.x0 as f32, b.y0 as f32]), to_screen([b.x1 as f32, b.y1 as f32]));
                painter.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            // Faintly hatched where there's no face: those pixels won't stay.
            if let Some(t) = &app.pixel.textures {
                painter.image(t.blocked.id(), img_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha(120));
            }
        }
    }
    if let Some(f) = &app.pixel.floating {
        let c = f.bx.corners().map(to_screen);
        ants(painter, &[c[0], c[1], c[2], c[3], c[0]]);
    }
    let Some(b) = xf_box(app) else { return };
    if !app.pixel.tool.selects() {
        return;
    }
    let [hx, hy] = [b.size()[0] / 2.0, b.size()[1] / 2.0];
    let mids = b.size()[0].min(b.size()[1]) * zoom >= 4.0 * HANDLE;
    for (sx, sy) in handles(mids) {
        let p = to_screen(b.to_canvas([sx as f32 * hx, sy as f32 * hy]));
        let r = Rect::from_center_size(p, vec2(HANDLE, HANDLE));
        painter.rect_filled(r, 1.0, Color32::WHITE);
        painter.rect_stroke(r, 1.0, Stroke::new(1.0, Color32::from_black_alpha(220)), egui::StrokeKind::Outside);
    }
    // The cursor says what a press would do.
    let kind = match &app.pixel.drag {
        Drag::Xf { kind, .. } => Some(*kind),
        Drag::None => pointer.and_then(|p| xf_hit(&b, [(p.x - img_rect.min.x) / zoom, (p.y - img_rect.min.y) / zoom], zoom)),
        _ => None,
    };
    if let Some(k) = kind {
        ui.ctx().set_cursor_icon(xf_cursor(k, b.angle));
        if k == XfKind::Rotate {
            if let Some(p) = pointer {
                let g = egui_phosphor::regular::ARROW_CLOCKWISE;
                for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
                    painter.text(p + vec2(14.0, 14.0) + d, Align2::LEFT_TOP, g, FontId::proportional(15.0), Color32::BLACK);
                }
                painter.text(p + vec2(14.0, 14.0), Align2::LEFT_TOP, g, FontId::proportional(15.0), Color32::WHITE);
                if let Drag::Xf { .. } = app.pixel.drag {
                    let deg = b.angle.to_degrees();
                    painter.text(p + vec2(32.0, 14.0), Align2::LEFT_TOP, format!("{deg:.0}°"), FontId::proportional(theme::FONT_SM), Color32::WHITE);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_perfect_drops_l_corners() {
        let base = vec![[0u8; 4]; 16];
        let mut px = base.clone();
        let mut trail = Vec::new();
        let c = [9, 9, 9, 255];
        // A stair step drawn the way a mouse produces it: right, then down.
        let pts = [[0, 0], [1, 0], [1, 1], [2, 1], [2, 2]];
        stroke(&mut Canvas::new(&mut px, 4, 4), &pts, &mut trail, &base, 1, true, c);
        let on: Vec<usize> = (0..16).filter(|i| px[*i][3] > 0).collect();
        assert_eq!(on, vec![0, 5, 10]);
        // Off: every pixel stays.
        let mut px = base.clone();
        let mut trail = Vec::new();
        stroke(&mut Canvas::new(&mut px, 4, 4), &pts, &mut trail, &base, 1, false, c);
        assert_eq!(px.iter().filter(|p| p[3] > 0).count(), 5);
    }
}

/// A small dark tag beside the pointer (a selection's size while dragging).
fn size_tag(painter: &egui::Painter, p: Pos2, text: String) {
    let g = painter.layout_no_wrap(text, FontId::proportional(theme::FONT_SM), theme::TEXT);
    let r = Rect::from_min_size(p + vec2(14.0, 10.0), g.size() + vec2(10.0, 6.0));
    painter.rect_filled(r, 4.0, Color32::from_black_alpha(190));
    painter.galley(r.min + vec2(5.0, 3.0), g, theme::TEXT);
}

/// " · selection 12×8 at 3, 4" for the caption.
fn sel_caption(s: &crate::pixel::Sel, w: u32, h: u32) -> String {
    let r = s.r.clip(w, h);
    format!(" · selection {}×{} at {}, {}", r.width(), r.height(), r.x0, r.y0)
}

// ---------------------------------------------------------------------------
// Ruler
// ---------------------------------------------------------------------------

/// How close (screen points) a press must be to grab an end or the line.
const RULER_GRAB: f32 = 8.0;

/// What a press at `p` (canvas units) picks up on the ruler: an end, or
/// the line (None inside Some).
fn ruler_hit(r: &[[f32; 2]; 2], p: [f32; 2], zoom: f32) -> Option<Option<usize>> {
    let tol = RULER_GRAB / zoom;
    let d = |a: [f32; 2]| (a[0] - p[0]).hypot(a[1] - p[1]);
    if let Some(i) = (0..2).filter(|i| d(r[*i]) <= tol).min_by(|a, b| d(r[*a]).total_cmp(&d(r[*b]))) {
        return Some(Some(i));
    }
    let (a, b) = (r[0], r[1]);
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    if len2 <= 0.0 {
        return None;
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0);
    (d([a[0] + ab[0] * t, a[1] + ab[1] * t]) <= tol).then_some(None)
}

fn ruler_press(app: &mut App, atf: [f32; 2], b: PointerButton) {
    if b == PointerButton::Secondary {
        app.pixel.ruler = None;
        return;
    }
    if let Some(r) = app.pixel.ruler {
        if let Some(end) = ruler_hit(&r, atf, app.pixel.zoom) {
            app.pixel.drag = Drag::Ruler { end, grab: atf, orig: r };
            return;
        }
    }
    let p = [atf[0].round(), atf[1].round()];
    app.pixel.ruler = Some([p, p]);
    app.pixel.drag = Drag::Ruler { end: Some(1), grab: atf, orig: [p, p] };
}

fn ruler_drag(app: &mut App, end: Option<usize>, grab: [f32; 2], orig: [[f32; 2]; 2], atf: [f32; 2], shift: bool) {
    let mut r = orig;
    match end {
        Some(i) => {
            let other = orig[1 - i];
            let mut p = [atf[0].round(), atf[1].round()];
            if shift {
                // 45° steps from the other end.
                let (dx, dy) = (p[0] - other[0], p[1] - other[1]);
                let step = std::f32::consts::FRAC_PI_4;
                let a = (dy.atan2(dx) / step).round() * step;
                let len = dx.hypot(dy);
                let (c, s) = (a.cos(), a.sin());
                p = if c.abs() < 1e-3 || s.abs() < 1e-3 {
                    [other[0] + (c * len).round(), other[1] + (s * len).round()]
                } else {
                    // Diagonal: equal steps across and down.
                    let n = (dx.abs().max(dy.abs())).round();
                    [other[0] + n * c.signum(), other[1] + n * s.signum()]
                };
            }
            r[i] = p;
        }
        None => {
            let d = [(atf[0] - grab[0]).round(), (atf[1] - grab[1]).round()];
            r = orig.map(|q| [q[0] + d[0], q[1] + d[1]]);
        }
    }
    app.pixel.ruler = Some(r);
}

/// "12 × 5 px · 13 px · 22.6°" and the size in metres.
fn ruler_text(r: &[[f32; 2]; 2], vpm: u32) -> String {
    let (dx, dy) = (r[1][0] - r[0][0], r[1][1] - r[0][1]);
    let len = dx.hypot(dy);
    // Up the image is a positive angle.
    let ang = (-dy).atan2(dx).to_degrees();
    let len_s = if (len - len.round()).abs() < 0.05 { format!("{}", len.round()) } else { format!("{len:.1}") };
    let m = |n: f32| crate::document::fmt_meters(n as f64 / vpm.max(1) as f64);
    format!("{} × {} px · {len_s} px · {ang:.1}°\n{} × {} · {}", dx.abs(), dy.abs(), m(dx.abs()), m(dy.abs()), m(len))
}

/// Draw the ruler on the canvas.
fn draw_ruler(painter: &egui::Painter, img_rect: Rect, zoom: f32, r: &[[f32; 2]; 2], vpm: u32) {
    let to = |p: [f32; 2]| img_rect.min + vec2(p[0], p[1]) * zoom;
    let (a, b) = (to(r[0]), to(r[1]));
    let col = Color32::from_rgb(0xff, 0xd0, 0x40);
    painter.line_segment([a, b], Stroke::new(3.0, Color32::from_black_alpha(170)));
    painter.line_segment([a, b], Stroke::new(1.5, col));
    // Ticks across the ends.
    let dir = (b - a).normalized();
    let n = if dir.length() > 0.0 { vec2(-dir.y, dir.x) } else { vec2(0.0, 1.0) };
    for p in [a, b] {
        painter.line_segment([p - n * 7.0, p + n * 7.0], Stroke::new(3.0, Color32::from_black_alpha(170)));
        painter.line_segment([p - n * 7.0, p + n * 7.0], Stroke::new(1.5, col));
        painter.circle_filled(p, 2.5, col);
    }
    if r[0] == r[1] {
        return;
    }
    let g = painter.layout(ruler_text(r, vpm), FontId::proportional(theme::FONT_SM), theme::TEXT, f32::INFINITY);
    // Beside the middle, off the line.
    let mid = a + (b - a) * 0.5;
    let off = n * (12.0 + g.size().y * 0.5 + g.size().x * 0.5 * n.x.abs());
    let off = if off.y > 0.0 { -off } else { off };
    let rect = Rect::from_center_size(mid + off, g.size() + vec2(10.0, 6.0));
    painter.rect_filled(rect, 4.0, Color32::from_black_alpha(200));
    painter.galley(rect.min + vec2(5.0, 3.0), g, theme::TEXT);
}
