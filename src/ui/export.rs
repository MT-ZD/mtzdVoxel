//! glTF export dialog: format, texturing, pivot and meshing options, with
//! the resulting triangle count and texture size.

use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use super::dialogs::{footer, modal, modal_title};
use super::theme::{self, TEXT_DIM, TEXT_FAINT};
use super::widgets;
use crate::app::App;
use crate::export::{ExportOptions, ExportStats, Format, Pivot, TextureMode};

#[derive(Default)]
pub struct ExportState {
    pub open: bool,
    pub opts: ExportOptions,
    /// Where the last export went (Export Again writes there).
    pub last_path: Option<std::path::PathBuf>,
    /// Stats for (options, document key).
    stats: Option<(ExportOptions, u64, Result<ExportStats, String>)>,
}

/// Changes whenever any object's voxels, visibility or position change.
pub(crate) fn doc_key(app: &App) -> u64 {
    let mut k = app.doc.vpm as u64;
    for o in &app.doc.objects {
        k = k.wrapping_mul(1_000_003) ^ o.vol.rev ^ (o.visible as u64) << 63 ^ (o.offset.x as u64) << 20 ^ (o.offset.y as u64) << 40 ^ o.offset.z as u64;
    }
    k
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.ui.export.open {
        app.ui.export.stats = None;
        return;
    }
    let mut action = None;
    let r = modal("export_dialog").show(ctx, |ui| {
        ui.set_width(460.0);
        modal_title(ui, icon::EXPORT, "Export glTF");
        settings(app, ui);
        ui.add_space(8.0);
        summary(app, ui);
        action = footer(ui, &[], &["Cancel"], "Export…");
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            action = Some("Export…".into());
        }
    });
    if r.should_close() && action.is_none() {
        action = Some("Cancel".into());
    }
    match action.as_deref() {
        Some("Export…") => {
            let opts = app.ui.export.opts.clone();
            let ext = opts.format.ext();
            let name = format!("{}.{ext}", app.doc_name());
            let mut dlg = rfd::FileDialog::new().add_filter(opts.format.label(), &[ext]).set_file_name(name);
            if let Some(dir) = app.ui.export.last_path.as_ref().and_then(|p| p.parent()).or(app.file_path.as_ref().and_then(|p| p.parent())) {
                dlg = dlg.set_directory(dir);
            }
            if let Some(p) = dlg.save_file() {
                let p = p.with_extension(ext);
                app.export_to(&p);
                app.ui.export.open = false;
            }
        }
        Some(_) => app.ui.export.open = false,
        None => {}
    }
}

fn settings(app: &mut App, ui: &mut Ui) {
    let o = &mut app.ui.export.opts;
    widgets::prop_row(ui, "Format", |ui| {
        widgets::segmented(ui, &mut o.format, &[(Format::Glb, "GLB"), (Format::Gltf, "glTF embedded"), (Format::GltfSeparate, "glTF + .bin + .png")]);
    });
    widgets::prop_row(ui, "Colour", |ui| {
        widgets::segmented(ui, &mut o.texture, &[(TextureMode::Atlas, "Texture + UVs"), (TextureMode::VertexColors, "Vertex colours")]);
    });
    let hint = match o.texture {
        TextureMode::Atlas => "Faces merge into large quads; single-coloured quads share one texel per colour, multi-coloured ones get a texel per voxel face. Use nearest filtering.",
        TextureMode::VertexColors => "No texture: colours are stored per vertex. Only faces of the same colour merge.",
    };
    ui.label(RichText::new(hint).size(theme::FONT_SM).color(TEXT_FAINT));
    if o.texture == TextureMode::Atlas {
        ui.checkbox(&mut o.padding, "Pad texture islands (for mipmaps or linear filtering)");
        ui.checkbox(&mut o.power_of_two, "Power-of-two texture size");
    }
    ui.add_space(4.0);
    widgets::prop_row(ui, "Pivot", |ui| {
        widgets::segmented(ui, &mut o.pivot, &[(Pivot::BottomCenter, "Bottom centre"), (Pivot::Center, "Centre"), (Pivot::Origin, "World origin")]);
    });
    ui.checkbox(&mut o.greedy, "Merge coplanar faces (greedy meshing)");
    ui.checkbox(&mut o.merge, "Merge all objects into one mesh");
    ui.checkbox(&mut o.include_hidden, "Include hidden objects");
    ui.label(RichText::new(format!("Units are meters: one voxel is {} ({} per meter).", crate::document::fmt_meters(1.0 / app.doc.vpm as f64), app.doc.vpm)).size(theme::FONT_SM).color(TEXT_DIM));
}

fn summary(app: &mut App, ui: &mut Ui) {
    let key = doc_key(app);
    let opts = app.ui.export.opts.clone();
    let stale = !matches!(&app.ui.export.stats, Some((o, k, _)) if *o == opts && *k == key);
    if stale {
        let r = crate::export::build(&app.doc, &opts).map(|(_, s)| s);
        app.ui.export.stats = Some((opts, key, r));
    }
    let Some((_, _, r)) = &app.ui.export.stats else { return };
    let text = match r {
        Ok(s) => {
            let atlas = s.atlas.map(|[w, h]| format!(" · {w}×{h} texture")).unwrap_or_default();
            format!("{} object{} · {} triangles · {} vertices{atlas}", s.objects, if s.objects == 1 { "" } else { "s" }, s.triangles, s.vertices)
        }
        Err(e) => e.clone(),
    };
    egui::Frame::new().fill(theme::BG_INPUT).corner_radius(theme::radius()).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(format!("{}  {text}", icon::CUBE)).size(theme::FONT_SM).color(if r.is_ok() { theme::TEXT } else { theme::DANGER }));
    });
}
