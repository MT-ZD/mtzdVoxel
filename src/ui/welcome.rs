//! Start screen and the New Document dialog: document presets (with
//! proportional previews) and recent documents with thumbnails.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{Align2, Color32, CornerRadius, Id, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, vec2};
use egui_phosphor::regular as icon;

use super::theme::{self, ACCENT, TEXT_DIM, TEXT_FAINT};
use super::widgets::{self, Num};
use crate::app::App;

/// (name, voxels per meter, what it suits)
pub const PRESETS: [(&str, u32, &str); 6] = [
    ("Coarse", 4, "Terrain, large blocks"),
    ("Blocky", 8, "Buildings, level kits"),
    ("Standard", 16, "Props, characters"),
    ("Fine", 32, "Detailed props"),
    ("Detail", 64, "Small items, weapons"),
    ("Micro", 128, "Hand-held trinkets"),
];

/// Recent-file thumbnails (None: not a previewable file).
#[derive(Default)]
struct Previews(HashMap<PathBuf, Option<TextureHandle>>);

impl App {
    /// Create the document described by the New Document settings.
    pub fn create_new_document(&mut self) {
        self.ui.new_doc.open = false;
        self.ui.welcome_open = false;
        self.tab_for_new();
        self.new_document();
    }
}

/// Presets grid, size fields and background: shared by the start screen
/// and the New Document dialog. Returns true when the user asks to create.
pub fn new_doc_form(app: &mut App, ui: &mut Ui, list_h: f32) -> bool {
    let mut create = false;
    ui.spacing_mut().scroll.dormant_background_opacity = 0.0;
    ui.spacing_mut().scroll.active_background_opacity = 0.0;
    egui::ScrollArea::vertical().id_salt("tpl_scroll").auto_shrink([false, true]).max_height(list_h).show(ui, |ui| {
        ui.label(RichText::new("Voxel scale").size(theme::FONT_SM).color(TEXT_FAINT));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (name, vpm, hint) in PRESETS {
                let sel = app.ui.new_doc.vpm == vpm;
                let (rect, resp) = ui.allocate_exact_size(vec2(124.0, 118.0), Sense::click());
                let p = ui.painter();
                let bg = if sel { theme::ACCENT_DIM } else if resp.hovered() { theme::BG_HOVER } else { theme::BG_INPUT };
                p.rect_filled(rect, CornerRadius::same(6), bg);
                if sel {
                    p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                }
                // One meter as a square cut into voxels.
                let cell = egui::Rect::from_center_size(rect.center_top() + vec2(0.0, 34.0), vec2(44.0, 44.0));
                p.rect_filled(cell, CornerRadius::same(2), Color32::from_rgb(0xEF, 0x7D, 0x57));
                let n = vpm.min(32);
                let line = Stroke::new(if n > 16 { 0.5 } else { 1.0 }, Color32::from_black_alpha(if n > 16 { 70 } else { 110 }));
                for i in 1..n {
                    let t = i as f32 / n as f32;
                    p.vline(cell.left() + cell.width() * t, cell.y_range(), line);
                    p.hline(cell.x_range(), cell.top() + cell.height() * t, line);
                }
                p.rect_stroke(cell, CornerRadius::same(2), Stroke::new(1.0, Color32::from_black_alpha(140)), StrokeKind::Inside);
                p.text(rect.center_bottom() - vec2(0.0, 40.0), Align2::CENTER_CENTER, name, egui::FontId::proportional(12.5), theme::TEXT);
                p.text(rect.center_bottom() - vec2(0.0, 25.0), Align2::CENTER_CENTER, format!("{vpm} vox/m · {}", crate::document::fmt_meters(1.0 / vpm as f64)), egui::FontId::proportional(10.5), TEXT_DIM);
                p.text(rect.center_bottom() - vec2(0.0, 11.0), Align2::CENTER_CENTER, hint, egui::FontId::proportional(10.0), TEXT_FAINT);
                if resp.clicked() {
                    app.ui.new_doc.vpm = vpm;
                }
                if resp.double_clicked() {
                    create = true;
                }
            }
        });
    });
    ui.add_space(6.0);
    let st = &mut app.ui.new_doc;
    ui.horizontal(|ui| {
        let mut v = st.vpm as f64;
        widgets::num_field(ui, "Voxels per meter", &mut v, Num::default().range(1.0, 1024.0).decimals(0), 200.0);
        st.vpm = v.round().clamp(1.0, 1024.0) as u32;
        ui.label(RichText::new(format!("One voxel is {}", crate::document::fmt_meters(1.0 / st.vpm as f64))).size(theme::FONT_SM).color(TEXT_FAINT));
    });
    create
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.ui.welcome_open {
        return;
    }
    let screen = ctx.content_rect();
    // Backdrop that swallows clicks.
    egui::Area::new(Id::new("welcome_backdrop")).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(150));
        if resp.clicked() {
            app.ui.welcome_open = false;
        }
    });
    let size = vec2(960.0f32.min(screen.width() - 40.0), 620.0f32.min(screen.height() - 40.0));
    egui::Area::new(Id::new("welcome")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        egui::Frame::new()
            .fill(theme::BG_PANEL)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(8))
            .shadow(ui.visuals().window_shadow)
            .inner_margin(egui::Margin::same(18))
            .show(ui, |ui| {
                ui.set_width(size.x - 36.0);
                ui.set_height(size.y - 36.0);
                ui.horizontal(|ui| {
                    crate::logo::show(ui, 24.0);
                    ui.add_space(4.0);
                    crate::logo::word_mark(ui, 13.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::tip(widgets::mini_icon(ui, icon::X, TEXT_DIM), "Close (Esc)", None).clicked() {
                            app.ui.welcome_open = false;
                        }
                    });
                });
                ui.add_space(10.0);
                let avail = ui.available_size();
                ui.horizontal_top(|ui| {
                    let col = ui.vertical(|ui| {
                        ui.set_width(avail.x * 0.6 + 10.0);
                        ui.set_height(avail.y);
                        ui.label(RichText::new("NEW DOCUMENT").size(10.5).color(TEXT_DIM));
                        ui.add_space(4.0);
                        let mut create = new_doc_form(app, ui, avail.y - 120.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(14.0);
                                if widgets::primary_button(ui, &format!("{}  Create", icon::PLUS)).clicked() {
                                    create = true;
                                }
                            });
                        });
                        if create {
                            app.create_new_document();
                        }
                    });
                    let sc = ui.spacing().scroll;
                    let x = col.response.rect.right() - sc.bar_outer_margin - 1.5;
                    ui.painter().vline(x, col.response.rect.y_range(), Stroke::new(1.0, theme::SEPARATOR));
                    ui.add_space(20.0 - ui.spacing().item_spacing.x);
                    ui.vertical(|ui| {
                        ui.set_height(avail.y);
                        recent(app, ui);
                    });
                });
            });
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.ui.welcome_open = false;
    }
}

fn recent(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("RECENT").size(10.5).color(TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::flat_button(ui, Some(icon::FOLDER_OPEN), "Open…", true).clicked() {
                app.guarded(crate::session::Guarded::Open(None));
            }
        });
    });
    ui.add_space(4.0);
    let list_id = Id::new("welcome_recent");
    let list: Vec<PathBuf> = match ui.data(|d| d.get_temp::<Vec<PathBuf>>(list_id)) {
        Some(l) => l,
        None => {
            let l = crate::recent::load();
            ui.data_mut(|d| d.insert_temp(list_id, l.clone()));
            l
        }
    };
    if list.is_empty() {
        widgets::empty_state(ui, icon::CLOCK_COUNTER_CLOCKWISE, "No recent documents", "Documents you open or save\nshow up here.");
        return;
    }
    let mut open = None;
    let mut forget = None;
    egui::ScrollArea::vertical().id_salt("recent_scroll").show(ui, |ui| {
        for p in &list {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), theme::BG_HOVER);
            }
            let thumb = egui::Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(72.0, 52.0));
            preview(ui, p, thumb);
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
            let painter = ui.painter();
            painter.text(thumb.right_top() + vec2(10.0, 8.0), Align2::LEFT_TOP, name, egui::FontId::proportional(13.0), theme::TEXT);
            painter.text(thumb.right_top() + vec2(10.0, 27.0), Align2::LEFT_TOP, ellipsize(&dir, 40), egui::FontId::proportional(10.5), TEXT_DIM);
            if let Some(age) = modified_ago(p) {
                painter.text(thumb.right_top() + vec2(10.0, 42.0), Align2::LEFT_TOP, age, egui::FontId::proportional(10.5), TEXT_FAINT);
            }
            let resp = resp.on_hover_text(p.display().to_string());
            if resp.clicked() {
                open = Some(p.clone());
            }
            resp.context_menu(|ui| {
                if ui.button("Remove from list").clicked() {
                    forget = Some(p.clone());
                    ui.close();
                }
            });
        }
    });
    if let Some(p) = forget {
        crate::recent::remove(&p);
        ui.data_mut(|d| d.remove::<Vec<PathBuf>>(list_id));
    }
    if let Some(p) = open {
        app.guarded(crate::session::Guarded::Open(Some(p)));
    }
}

fn ellipsize(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n { s.to_string() } else { format!("…{}", c[c.len() - n..].iter().collect::<String>()) }
}

fn modified_ago(p: &PathBuf) -> Option<String> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    let secs = std::time::SystemTime::now().duration_since(m).ok()?.as_secs();
    Some(match secs {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86400 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86400),
    })
}

/// Thumbnail of a recent file: the embedded preview of native documents,
/// the image itself otherwise (cached as a texture).
fn preview(ui: &mut Ui, path: &PathBuf, rect: egui::Rect) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), theme::BG_INPUT);
    let id = Id::new("recent_previews");
    let cached = ui.data(|d| d.get_temp::<std::sync::Arc<std::sync::Mutex<Previews>>>(id)).unwrap_or_default();
    let mut previews = cached.lock().unwrap();
    let tex = previews
        .0
        .entry(path.clone())
        .or_insert_with(|| {
            let img = crate::io::read_preview(path).and_then(|p| image::load_from_memory(&p).ok())?;
            let img = img.thumbnail(144, 104).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some(ui.ctx().load_texture(format!("recent-{}", path.display()), ci, egui::TextureOptions::LINEAR))
        })
        .clone();
    drop(previews);
    ui.data_mut(|d| d.insert_temp(id, cached));
    let inner = rect.shrink(4.0);
    match tex {
        Some(t) => {
            let s = t.size_vec2();
            let k = (inner.width() / s.x).min(inner.height() / s.y);
            let r = egui::Rect::from_center_size(inner.center(), s * k);
            crate::color::checkerboard(&painter.with_clip_rect(r), r, 4.0);
            painter.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            painter.text(rect.center(), Align2::CENTER_CENTER, icon::FILE_IMAGE, egui::FontId::proportional(22.0), TEXT_DIM);
        }
    }
}
