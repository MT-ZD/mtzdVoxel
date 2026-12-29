//! Small windows: unsaved-changes and recovery prompts, preferences,
//! keyboard shortcuts, about.

use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use super::theme::{self, ACCENT, TEXT_DIM};
use crate::app::App;
use super::widgets;
use crate::commands::{Category, Cmd};

/// A modal with the app's dialog frame: roomy margins, rounded corners and
/// a soft shadow.
pub fn modal(id: &str) -> egui::Modal {
    let frame = egui::Frame::new()
        .fill(theme::BG_PANEL)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin { left: 22, right: 22, top: 20, bottom: 18 })
        .shadow(egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: egui::Color32::from_black_alpha(130) });
    egui::Modal::new(egui::Id::new(id)).frame(frame)
}

fn footer_button(ui: &mut Ui, label: &str, primary: bool) -> egui::Response {
    let text = RichText::new(label).size(theme::FONT_MD);
    let b = if primary {
        egui::Button::new(text.color(egui::Color32::WHITE)).fill(ACCENT).stroke(egui::Stroke::NONE)
    } else {
        egui::Button::new(text)
    };
    ui.add(b.corner_radius(6).min_size(egui::vec2(76.0, 30.0)))
}

/// Standard dialog footer: secondary actions left, primary action right.
pub fn footer(ui: &mut Ui, left: &[&str], right: &[&str], primary: &str) -> Option<String> {
    let mut out = None;
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for l in left {
            if footer_button(ui, l, false).clicked() {
                out = Some(l.to_string());
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if footer_button(ui, primary, true).clicked() {
                out = Some(primary.to_string());
            }
            for r in right {
                if footer_button(ui, r, false).clicked() {
                    out = Some(r.to_string());
                }
            }
        });
    });
    out
}

pub fn modal_title(ui: &mut Ui, glyph: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new(glyph).size(20.0).color(ACCENT));
        ui.label(RichText::new(title).size(15.0).strong());
    });
    ui.add_space(10.0);
}

/// Body text of a modal: dimmed, wrapped, comfortable line spacing.
pub fn modal_text(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::FONT_MD).color(TEXT_DIM).line_height(Some(19.0)));
}

/// Unsaved-changes prompt and crash-recovery offer.
fn prompts(app: &mut App, ctx: &egui::Context) {
    if let Some(action) = app.session.prompt.clone() {
        let name = app.file_path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into());
        let mut answer: Option<Option<bool>> = None;
        let r = modal("unsaved_prompt").show(ctx, |ui| {
            ui.set_width(380.0);
            modal_title(ui, icon::WARNING_CIRCLE, &format!("Save changes to “{name}”?"));
            modal_text(ui, &format!("Your changes will be lost if you don't save them before {}.", action.verb()));
            match footer(ui, &["Don't Save"], &["Cancel"], "Save").as_deref() {
                Some("Save") => answer = Some(Some(true)),
                Some("Don't Save") => answer = Some(Some(false)),
                Some(_) => answer = Some(None),
                None => {}
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                answer = Some(Some(true));
            }
        });
        if r.should_close() && answer.is_none() {
            answer = Some(None);
        }
        if let Some(a) = answer {
            app.answer_prompt(a, ctx);
        }
        return;
    }
    if let Some(rec) = app.session.recovery.clone() {
        let mut choice = None;
        modal("recovery_prompt").show(ctx, |ui| {
            ui.set_width(380.0);
            modal_title(ui, icon::LIFEBUOY, "Recover unsaved work?");
            let what = rec.original.as_ref().and_then(|p| p.file_name()).map(|n| format!("“{}”", n.to_string_lossy())).unwrap_or_else(|| "an untitled document".into());
            let ago = rec.modified.elapsed().map(|d| fmt_ago(d.as_secs())).unwrap_or_default();
            modal_text(ui, &format!("mtzdRaster didn't close properly. An autosave of {what} from {ago} is available."));
            choice = footer(ui, &["Discard"], &["Later"], "Recover");
        });
        match choice.as_deref() {
            Some("Recover") => {
                app.session.recovery = None;
                app.recover(rec);
            }
            Some("Discard") => {
                app.session.recovery = None;
                crate::session::discard(&rec);
            }
            Some(_) => app.session.recovery = None,
            None => {}
        }
    }
}

fn fmt_ago(s: u64) -> String {
    match s {
        0..=59 => "moments ago".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    prompts(app, ctx);
    preferences(app, ctx);
    if app.ui.shortcuts_open {
        let mut open = true;
        egui::Window::new(format!("{}  Keyboard Shortcuts", icon::KEYBOARD))
            .open(&mut open)
            .collapsible(false)
            .default_size([520.0, 560.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| shortcuts(ui));
        app.ui.shortcuts_open = open;
    }
    if app.ui.about_open {
        let mut open = true;
        egui::Window::new("About").open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                crate::logo::show(ui, 44.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("mtzdVoxel").size(16.0).strong());
                    let build = crate::update::commit().map(|c| format!(" · build {}", &c[..c.len().min(7)])).unwrap_or_default();
                    ui.label(RichText::new(format!("Version {}{build}", env!("CARGO_PKG_VERSION"))).color(TEXT_DIM));
                    let latest = match &app.updater.status {
                        crate::update::Status::UpToDate(tag) => Some(format!("Up to date ({tag})")),
                        crate::update::Status::Ready(tag) => Some(format!("{tag} installed: restart to use it")),
                        crate::update::Status::Downloading(tag) => Some(format!("Downloading {tag}…")),
                        _ => None,
                    };
                    if let Some(l) = latest {
                        ui.label(RichText::new(l).size(theme::FONT_SM).color(TEXT_DIM));
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(RichText::new("A voxel modeller for game assets: brushes, CAD sketches with\nextrude, painting, zero-thickness planes and glTF export.\nCompanion to mtzdVector.").color(TEXT_DIM));
        });
        app.ui.about_open = open;
    }
}

fn shortcuts(ui: &mut Ui) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let cats = [Category::File, Category::Edit, Category::Object, Category::Sketch, Category::View, Category::Tools, Category::Pixel, Category::Help];
        for cat in cats {
            let cmds: Vec<Cmd> = Cmd::all().into_iter().filter(|c| c.meta().category == cat && !c.meta().keys.is_empty()).collect();
            if cmds.is_empty() {
                continue;
            }
            ui.add_space(6.0);
            ui.label(RichText::new(cat.label().to_uppercase()).size(10.5).color(TEXT_DIM));
            egui::Grid::new(("sc", cat.label())).num_columns(2).spacing([24.0, 4.0]).min_col_width(220.0).show(ui, |ui| {
                for c in cmds {
                    ui.label(format!("{}   {}", c.icon(), c.label()));
                    let keys = c.meta().keys.iter().map(crate::commands::format_shortcut).collect::<Vec<_>>().join("  /  ");
                    ui.label(RichText::new(keys).monospace().color(TEXT_DIM));
                    ui.end_row();
                }
            });
        }
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Also: middle drag orbits · hold the right button to fly (look around, W A S D / Q E move, Shift faster, scroll sets the speed; Preferences can make it orbit) · Ctrl+click erases with Build and Plane · right-click without dragging opens the menu · Shift+middle drag pans · Space+drag pans · scroll zooms · arrows nudge the object (Shift: one meter) · Page Up/Down move it vertically · {}-click picks a colour · Esc finishes a sketch · Enter applies an extrude", crate::commands::ALT_NAME)).size(theme::FONT_SM).color(TEXT_DIM));
    });
}

/// Preferences: interface size, nudge, autosave, undo, tablet, layout reset.
fn preferences(app: &mut App, ctx: &egui::Context) {
    if !app.ui.prefs_open {
        return;
    }
    let mut action = None;
    let r = modal("prefs_dialog").show(ctx, |ui| {
        ui.set_width(400.0);
        modal_title(ui, icon::GEAR_SIX, "Preferences");
        let s = &mut app.settings;
        widgets::prop_row(ui, "Interface", |ui| {
            widgets::segmented(ui, &mut s.ui_scale, &[(0.9, "90%"), (1.0, "100%"), (1.15, "115%"), (1.3, "130%"), (1.5, "150%")]);
        });
        widgets::prop_row(ui, "Autosave", |ui| {
            widgets::segmented(ui, &mut s.autosave_secs, &[(0.0, "Off"), (30.0, "30 s"), (60.0, "1 min"), (300.0, "5 min")]);
        });
        widgets::prop_row(ui, "Undo steps", |ui| {
            widgets::segmented(ui, &mut s.undo_limit, &[(30, "30"), (60, "60"), (120, "120"), (300, "300")]);
        });
        widgets::prop_row(ui, "Right drag", |ui| {
            widgets::segmented_tips(
                ui,
                &mut s.right_drag_fly,
                &[
                    (true, "Fly", "Godot style: hold the right button to look around, W A S D / Q E to move, scroll for speed. Ctrl+click erases with Build and Plane"),
                    (false, "Orbit", "The right button orbits away from voxels, and erases over them with Build and Plane"),
                ],
                0.0,
            );
        });
        widgets::prop_row(ui, "Stray voxels", |ui| {
            widgets::tip(ui.checkbox(&mut s.stray_highlight, "Highlight"), "Mark tiny loose bits away from the rest of an object (e.g. a slip of the brush) so they're easy to find and delete", None);
            ui.add_enabled_ui(s.stray_highlight, |ui| {
                ui.label("up to");
                widgets::segmented(ui, &mut s.stray_size, &[(1, "1"), (2, "2"), (4, "4"), (8, "8"), (16, "16")]);
            });
        });
        widgets::prop_row(ui, "Backup", |ui| {
            widgets::tip(ui.checkbox(&mut s.keep_backup, "Keep the previous version"), "Saving keeps the file it replaces as NAME.mvox~ next to it", None);
        });
        if crate::update::supported() {
            widgets::prop_row(ui, "Updates", |ui| {
                widgets::tip(ui.checkbox(&mut s.check_updates, "Update automatically"), "On start, download a newer release from GitHub and install it for the next start", None);
            });
        }
        widgets::prop_row(ui, "Aseprite", |ui| {
            let found = crate::aseprite::find("").map(|p| p.display().to_string());
            let hint = found.clone().unwrap_or_else(|| "Path to the aseprite executable".into());
            let r = ui.add(egui::TextEdit::singleline(&mut s.aseprite_path).hint_text(hint).desired_width(f32::INFINITY));
            widgets::tip(r, "Used by Edit in Aseprite (right-click a plane or a flat surface). Empty finds it on PATH or in the usual install folders", None);
        });
        ui.add_space(4.0);
        ui.label(RichText::new("Panel sizes, tabs, colours, view toggles and the brush are remembered between sessions.").size(theme::FONT_SM).color(theme::TEXT_FAINT));
        action = footer(ui, &["Reset Layout"], &[], "Done");
    });
    if r.should_close() && action.is_none() {
        action = Some("Done".into());
    }
    match action.as_deref() {
        Some("Reset Layout") => {
            // Workspace back to defaults; preferences stay.
            let d = crate::settings::Settings::default();
            let keep = app.settings.clone();
            let s = crate::settings::Settings { ui_scale: keep.ui_scale, autosave_secs: keep.autosave_secs, keep_backup: keep.keep_backup, undo_limit: keep.undo_limit, aseprite_path: keep.aseprite_path, ..d };
            app.apply_settings(s, ctx);
            // The studio dock remembers its width in egui's panel state.
            ctx.data_mut(|d| d.remove::<egui::containers::panel::PanelState>(egui::Id::new("studio")));
            app.notify("Panel layout reset");
        }
        Some(_) => app.ui.prefs_open = false,
        None => {}
    }
}
