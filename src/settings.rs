//! Preferences and the persisted workspace (panel layout, view toggles,
//! tool colours), stored as settings.json in the data dir. Headless/test
//! runs never write it.

use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::document::Rgba;

/// Per-user data directory (settings, recent files, recovery).
pub fn data_dir() -> std::path::PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("mtzd-voxel")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Workspace.
    pub studio_width: f32,
    /// Width of the Objects / Sketches / History dock on the left.
    pub left_width: f32,
    pub dock_tabs: [usize; 2],
    pub dock_folded: [bool; 2],
    pub show_studio: bool,
    pub show_grid: bool,
    pub show_edges: bool,
    /// Pixel mode: lines between pixels (when zoomed in far enough).
    pub pixel_grid: bool,
    /// The Tools column shows each tool's name and key (else icons only).
    pub tool_labels: bool,
    /// Pixel mode: the model's own colours show faded under transparent
    /// pixels (else just the checkerboard).
    pub pixel_underlay: bool,
    /// Pixel mode, projections: deeper faces shaded darker (else true colours).
    pub pixel_depth_shade: bool,
    /// Pixel mode: turn floating pixels with RotSprite (else nearest neighbour).
    pub pixel_rotsprite: bool,
    /// Right drag flies the camera (Godot style: look around, WASD / QE to
    /// move); off: it orbits.
    pub right_drag_fly: bool,
    /// Fly speed (meters per second).
    pub fly_speed: f32,
    // Tools.
    pub primary: Rgba,
    pub secondary: Rgba,
    pub brush: crate::tools::Brush,
    // Preferences.
    /// Interface zoom (1.0 = 100 %).
    pub ui_scale: f32,
    /// Seconds between autosaves; 0 turns autosave off.
    pub autosave_secs: f64,
    /// Keep the previous version as `NAME.mvox~` when saving.
    pub keep_backup: bool,
    /// Colour picker look (wheel or square, HSL or RGB), shared by all pickers.
    pub picker: crate::color::PickerPrefs,
    /// Undo steps kept per document.
    pub undo_limit: usize,
    /// Windows and macOS builds from CI: install newer releases on start.
    pub check_updates: bool,
    /// Highlight tiny loose parts (stray voxels) in the viewport.
    pub stray_highlight: bool,
    /// Loose parts of at most this many voxels count as stray.
    pub stray_size: u32,
    /// Aseprite executable for Edit in Aseprite; empty finds it.
    pub aseprite_path: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            studio_width: 320.0,
            left_width: 230.0,
            dock_tabs: [0, 0],
            dock_folded: [false; 2],
            show_studio: true,
            show_grid: true,
            show_edges: true,
            pixel_grid: false,
            tool_labels: true,
            pixel_underlay: true,
            pixel_depth_shade: true,
            pixel_rotsprite: true,
            right_drag_fly: true,
            fly_speed: 4.0,
            primary: Rgba::from_hex("ef7d57").unwrap(),
            secondary: Rgba::from_hex("94b0c2").unwrap(),
            brush: Default::default(),
            ui_scale: 1.0,
            autosave_secs: 60.0,
            keep_backup: false,
            picker: Default::default(),
            undo_limit: 120,
            check_updates: true,
            stray_highlight: true,
            stray_size: 4,
            aseprite_path: String::new(),
        }
    }
}

fn store() -> std::path::PathBuf {
    data_dir().join("settings.json")
}

fn enabled() -> bool {
    !cfg!(test) && crate::recent::ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn load() -> Settings {
    if !enabled() {
        return Settings::default();
    }
    std::fs::read(store()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn save(s: &Settings) {
    if !enabled() {
        return;
    }
    let _ = std::fs::create_dir_all(data_dir());
    if let Ok(d) = serde_json::to_vec_pretty(s) {
        let _ = std::fs::write(store(), d);
    }
}

impl App {
    /// Apply loaded settings to the UI state (startup, or Reset).
    pub fn apply_settings(&mut self, s: Settings, ctx: &egui::Context) {
        self.ui.tab = s.dock_tabs;
        self.ui.collapsed = s.dock_folded;
        self.ui.show_studio = s.show_studio;
        self.ui.show_grid = s.show_grid;
        self.ui.show_edges = s.show_edges;
        self.primary = s.primary;
        self.secondary = s.secondary;
        self.brush = s.brush;
        crate::color::set_picker_prefs(ctx, s.picker);
        if (s.ui_scale - ctx.zoom_factor()).abs() > 1e-3 && enabled() {
            ctx.set_zoom_factor(s.ui_scale.clamp(0.5, 2.0));
        }
        self.settings = s.clone();
        self.settings_saved = s;
    }

    /// Per-frame: copy the live workspace into the settings and save when
    /// something changed (throttled).
    pub fn settings_tick(&mut self, ctx: &egui::Context) {
        let s = &mut self.settings;
        s.dock_tabs = self.ui.tab;
        s.dock_folded = self.ui.collapsed;
        s.show_studio = self.ui.show_studio;
        s.show_grid = self.ui.show_grid;
        s.show_edges = self.ui.show_edges;
        s.primary = self.primary;
        s.secondary = self.secondary;
        s.brush = self.brush;
        s.picker = crate::color::picker_prefs(ctx);
        self.history.limit = s.undo_limit.clamp(10, 1000);
        if (ctx.zoom_factor() - s.ui_scale).abs() > 1e-3 && enabled() {
            ctx.set_zoom_factor(s.ui_scale.clamp(0.5, 2.0));
        }
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        if self.settings != self.settings_saved && !pointer_down && self.now - self.settings_last_save > 1.0 {
            self.settings_last_save = self.now;
            save(&self.settings);
            self.settings_saved = self.settings.clone();
        }
    }
}
