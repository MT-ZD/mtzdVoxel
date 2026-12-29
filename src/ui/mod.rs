//! Application shell (Affinity-style docked layout):
//! menu bar · toolbar · tools column · 3D viewport · studio dock · status bar,
//! plus context menus, dialogs and the quick-actions palette.

pub mod context_menu;
pub mod dialogs;
pub mod export;
pub mod turnaround;
pub mod menubar;
pub mod palette;
pub mod pixel_canvas;
pub mod pixel_fx;
pub mod pie;
pub mod statusbar;
pub mod swatches;
pub mod studio;
pub mod theme;
pub mod toolbar;
pub mod tools_panel;
pub mod welcome;
pub mod widgets;
pub mod window;

use egui::{Event, Key};
use glam::IVec3;

use crate::app::{App, Drag, Tool};
use crate::commands::{self, Cmd, Press, Scope};
use crate::platform::PlatformEvent;

pub struct PaletteState {
    pub query: String,
    pub selected: usize,
    pub just_opened: bool,
}

/// Viewport / object context menu state.
pub struct CtxMenu {
    pub pos: egui::Pos2,
    /// Opened from the Objects panel (object commands only).
    pub objects: bool,
    /// Ignore outside clicks (set while the opening button is still held).
    pub opened_frame: bool,
    /// What was under the pointer when it opened (viewport only).
    pub pick: Option<crate::viewport::Pick>,
}

/// New Document settings (on the start screen, which + / Ctrl+N open).
pub struct NewDocState {
    /// Voxels per meter.
    pub vpm: u32,
}

impl Default for NewDocState {
    fn default() -> Self {
        NewDocState { vpm: 16 }
    }
}

pub struct UiState {
    /// Active tab per studio group.
    pub tab: [usize; 2],
    /// Active tab of the left dock in the Pixel mode (Layers, History).
    pub pixel_tab: usize,
    /// Selected palette entries (anchor, end), and the swatch being dragged.
    pub pal_sel: Option<(usize, usize)>,
    pub pal_drag: Option<usize>,
    /// Waiting for a click on a surface to open it in the Pixel mode.
    pub surface_pick: bool,
    /// Colours used in the document, keyed by the objects' revisions.
    pub doc_colours: Option<(u64, std::sync::Arc<Vec<crate::document::Rgba>>)>,
    /// A text field has keyboard focus (Tab belongs to it then).
    pub text_focus: bool,
    /// Tab presses taken from egui (with their modifiers), handled as shortcuts.
    pub tabs: Vec<egui::Modifiers>,
    pub collapsed: [bool; 2],
    pub show_studio: bool,
    pub show_grid: bool,
    pub show_edges: bool,
    /// See-through models (Z).
    pub xray: bool,
    /// Move gizmo part under the pointer.
    pub gizmo_hover: Option<crate::grab::Part>,
    /// The quick tool pie (Q), when open.
    pub pie: Option<pie::Pie>,
    /// Tool group whose flyout is docked beside the Tools column.
    pub tool_flyout: Option<tools_panel::Group>,
    pub flyout_anchor: Vec<(tools_panel::Group, egui::Rect)>,
    pub palette: Option<PaletteState>,
    pub ctx_menu: Option<CtxMenu>,
    pub new_doc: NewDocState,
    pub export: export::ExportState,
    pub turnaround: turnaround::TurnaroundState,
    pub prefs_open: bool,
    pub shortcuts_open: bool,
    pub about_open: bool,
    /// Start screen with scale presets and recent documents.
    pub welcome_open: bool,
    /// Drag & drop hover position (screen).
    pub drop_hover: Option<egui::Pos2>,
    pub cam_anim: Option<crate::viewport::CamAnim>,
    /// Pointer over the viewport (screen).
    pub pointer: Option<egui::Pos2>,
    /// The pointer anywhere in the window (for drags leaving the viewport).
    pub pointer_raw: Option<egui::Pos2>,
    /// Distance along the pointer ray to the size reference, when it is
    /// in front of everything else.
    pub hover_ref: Option<f32>,
    /// When the colours were last swapped (the colour chips flash).
    pub swap_flash: f64,
    /// What the box being dragged holds: the box, camera and X-ray it was
    /// worked out for, and the text shown beside it.
    pub box_info: Option<(egui::Rect, crate::camera::Camera, bool, String)>,
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            tab: [0, 0],
            pixel_tab: 0,
            pal_sel: None,
            pal_drag: None,
            surface_pick: false,
            doc_colours: None,
            text_focus: false,
            tabs: Vec::new(),
            collapsed: [false; 2],
            show_studio: true,
            show_grid: true,
            show_edges: true,
            xray: false,
            pie: None,
            pointer_raw: None,
            gizmo_hover: None,
            tool_flyout: None,
            flyout_anchor: Vec::new(),
            palette: None,
            ctx_menu: None,
            new_doc: Default::default(),
            export: Default::default(),
            turnaround: Default::default(),
            prefs_open: false,
            shortcuts_open: false,
            about_open: false,
            welcome_open: false,
            drop_hover: None,
            cam_anim: None,
            pointer: None,
            hover_ref: None,
            swap_flash: -10.0,
            box_info: None,
        }
    }
}

impl UiState {
    pub fn open_palette(&mut self) {
        if self.palette.is_some() {
            self.palette = None;
        } else {
            self.palette = Some(PaletteState { query: String::new(), selected: 0, just_opened: true });
        }
    }
}

impl App {
    /// Before egui sees the input: while a rectangle / circle is being
    /// placed, Tab switches its size fields instead of moving keyboard focus
    /// to some widget (which would also swallow the typing that follows).
    pub fn filter_raw_input(&mut self, raw: &mut egui::RawInput) {
        if self.sketch.draft.is_none() || !self.tool.is_sketch() {
            // Tab / Shift+Tab are shortcuts (panels, mode): egui only gets
            // them in a text field, otherwise it would move focus to a
            // button, which then keeps the keys from the canvas.
            if !self.ui.text_focus {
                // Pixel mode: Ctrl+C / X / V copy pixels. egui-winit turns
                // them into clipboard events (Paste only with text on the
                // clipboard), so they come back as key presses here.
                if self.mode == crate::pixel::Mode::Pixel {
                    let key = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
                    for e in raw.events.iter_mut() {
                        match e {
                            Event::Copy => *e = key(Key::C),
                            Event::Cut => *e = key(Key::X),
                            Event::Paste(_) => *e = key(Key::V),
                            _ => {}
                        }
                    }
                }
                let plain = |m: &egui::Modifiers| !m.command && !m.ctrl && !m.alt;
                for e in &raw.events {
                    if let Event::Key { key: Key::Tab, pressed: true, modifiers, .. } = e {
                        if plain(modifiers) {
                            self.ui.tabs.push(*modifiers);
                        }
                    }
                }
                raw.events.retain(|e| !matches!(e, Event::Key { key: Key::Tab, modifiers, .. } if plain(modifiers)));
            }
            return;
        }
        let presses = raw.events.iter().filter(|e| matches!(e, Event::Key { key: Key::Tab, pressed: true, .. })).count();
        raw.events.retain(|e| !matches!(e, Event::Key { key: Key::Tab, .. }));
        self.sketch.draft_tabs += presses as u32;
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.filter_raw_input(raw);
    }

    /// Restart into an installed update (Restart in the status bar).
    fn on_exit(&mut self) {
        if self.updater.restart {
            let files: Vec<_> = self.file_path.iter().chain(self.tabs.iter().filter_map(|t| t.file_path.as_ref())).filter(|p| p.exists()).cloned().collect();
            crate::update::relaunch(&files);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(p) = &mut self.perf {
            p.record(ui.input(|i| i.unstable_dt), frame.info().cpu_usage);
        }
        self.frame_ui(ui);
        let title = format!("{}{} — mtzdVoxel", self.doc_name(), if self.dirty { " •" } else { "" });
        if self.last_title != title {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}

impl App {
    /// One UI frame, independent of the windowing backend (also used headless).
    pub fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.now = ctx.input(|i| i.time);
        self.ui.text_focus = ctx.memory(|m| m.focused()).is_some_and(|id| egui::text_edit::TextEditState::load(&ctx, id).is_some());
        #[cfg(unix)]
        for files in crate::platform::single::take_requests() {
            for f in files {
                self.open_path(f);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        self.handle_platform_events(&ctx);
        self.handle_winit_drops(&ctx);
        self.handle_keys(&ctx);
        self.poll_aseprite(&ctx);

        menubar::show(self, ui);
        toolbar::show(self, ui);
        statusbar::show(self, ui);
        tools_panel::show(self, ui);
        if self.ui.show_studio {
            studio::show_left(self, ui);
            studio::show(self, ui);
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::CANVAS)).show(ui, |ui| {
            let full = ui.available_rect_before_wrap();
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(full));
            cui.set_clip_rect(full);
            if self.mode == crate::pixel::Mode::Pixel {
                pixel_canvas::show(self, &mut cui);
            } else {
                crate::viewport::show(self, &mut cui);
            }
            if let Some(p) = self.ui.drop_hover {
                let painter = ui.painter_at(full);
                painter.rect_stroke(full.shrink(3.0), 6.0, egui::Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
                painter.text(p + egui::vec2(14.0, 14.0), egui::Align2::LEFT_TOP, "Open", egui::FontId::proportional(theme::FONT_MD), theme::TEXT);
            }
        });
        tools_panel::flyout(self, &ctx);
        context_menu::show(self, &ctx);
        pie::show(self, &ctx);
        palette::show(self, &ctx);
        dialogs::show(self, &ctx);
        welcome::show(self, &ctx);
        export::show(self, &ctx);
        turnaround::show(self, &ctx);
        window::modal_overlay(self, &ctx);
        window::frame(ui);
        self.session_tick(&ctx);
        self.update_tick();
        self.settings_tick(&ctx);
        if let Some(c) = self.pending_cmd.take() {
            if c.enabled(self) {
                c.run(self, &ctx);
            }
        }
    }

    /// Model ⇄ Pixel: into the Pixel mode on the surface under the
    /// pointer, or the last patch edited if it still exists.
    pub fn toggle_mode(&mut self) {
        if self.mode == crate::pixel::Mode::Pixel {
            self.exit_pixel();
            return;
        }
        if let Some(p) = self.hover.filter(|p| p.obj.is_some()) {
            self.enter_pixel(&p);
            return;
        }
        self.show_pixel_mode();
    }

    /// The Pixel mode as it was (its open tabs), or pick a surface first.
    pub fn show_pixel_mode(&mut self) {
        let open = self.pixel.stack.filter(|id| self.doc.pixel.iter().any(|s| s.id == *id)).or_else(|| self.pixel.tabs.last().map(|t| t.stack));
        match open {
            Some(id) => self.open_pixel_stack(id),
            None => self.start_surface_pick(),
        }
    }

    /// Go to the model and wait for a click on the surface to paint.
    pub fn start_surface_pick(&mut self) {
        if self.mode == crate::pixel::Mode::Pixel {
            self.exit_pixel();
        }
        if self.tool.is_sketch() || self.tool == Tool::Extrude {
            self.set_tool(Tool::Paint);
        }
        self.ui.surface_pick = true;
    }

    /// Shift+[ / Shift+] step the primary colour through the palette.
    fn palette_key(&mut self, p: &Press) -> bool {
        if !p.mods.shift || p.mods.command || p.mods.alt {
            return false;
        }
        // Shift turns [ ] into { } on most layouts: the physical key tells.
        let k = p.physical.unwrap_or(p.key);
        match (k, p.key) {
            (Key::OpenBracket, _) | (_, Key::OpenCurlyBracket) => self.step_palette(-1),
            (Key::CloseBracket, _) | (_, Key::CloseCurlyBracket) => self.step_palette(1),
            _ => return false,
        }
        true
    }

    /// Which scopes are blocked right now.
    fn scope_allowed(&self, ctx: &egui::Context, scope: Scope) -> bool {
        let field = ctx.egui_wants_keyboard_input();
        match scope {
            Scope::Global => true,
            Scope::NoTextField => !field,
            Scope::Canvas => !field && self.ui.palette.is_none() && self.renaming.is_none(),
        }
    }

    pub fn run_cmd(&mut self, cmd: Cmd, ctx: &egui::Context) {
        cmd.run(self, ctx);
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        // Flying (or about to, right button held): W A S D Q E steer, not shortcuts.
        if matches!(self.drag, Drag::Fly) || (self.mode == crate::pixel::Mode::Model && self.settings.right_drag_fly && ctx.input(|i| i.pointer.secondary_down()) && !self.ui.surface_pick && self.ui.ctx_menu.is_none()) {
            self.ui.tabs.clear();
            return;
        }
        let mut presses = Vec::new();
        for mods in std::mem::take(&mut self.ui.tabs) {
            presses.push(Press { key: Key::Tab, physical: Some(Key::Tab), mods });
        }
        ctx.input(|i| {
            for e in &i.events {
                if let Event::Key { key, physical_key, pressed: true, modifiers, .. } = e {
                    presses.push(Press { key: *key, physical: *physical_key, mods: *modifiers });
                }
            }
        });
        // The pie handles its own keys while open.
        if self.ui.pie.is_some() {
            return;
        }
        // Placing a rectangle / circle: typing fills its size fields, and
        // every key belongs to it (letters are units, not shortcuts).
        if self.sketch.draft.is_some() && self.tool.is_sketch() && self.scope_allowed(ctx, Scope::Canvas) {
            for _ in 0..std::mem::take(&mut self.sketch.draft_tabs) {
                self.draft_key(Key::Tab);
            }
            let text: String = ctx.input(|i| i.events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.clone()) } else { None }).collect());
            self.draft_text(&text);
            for p in presses {
                if p.mods.command {
                    continue;
                }
                self.draft_key(p.key);
            }
            return;
        }
        // Pixel mode: its own keys; of the commands only those with
        // Ctrl / Cmd (undo, save…) and the colour swap.
        if self.mode == crate::pixel::Mode::Pixel {
            for p in presses {
                if self.palette_key(&p) && self.scope_allowed(ctx, Scope::Canvas) {
                    continue;
                }
                if !self.scope_allowed(ctx, Scope::Canvas) {
                    if let Some(cmd) = commands::lookup(&p).filter(|c| self.scope_allowed(ctx, c.meta().scope)) {
                        self.run_cmd(cmd, ctx);
                    }
                    continue;
                }
                if pixel_canvas::dispatch(self, p) {
                    continue;
                }
                if let Some(cmd) = commands::lookup(&p) {
                    if (p.mods.command || matches!(cmd, Cmd::SwapColors | Cmd::Palette | Cmd::ToggleMode | Cmd::ToggleStudio)) && !matches!(cmd, Cmd::Tool(_)) {
                        self.run_cmd(cmd, ctx);
                    }
                }
            }
            return;
        }
        for p in presses {
            if self.palette_key(&p) && self.scope_allowed(ctx, Scope::Canvas) && matches!(self.drag, Drag::None) {
                continue;
            }
            // While turning with R: axis, typed degrees, Enter, Esc.
            if matches!(&self.drag, Drag::Rotate(r) if r.modal) && !p.mods.command {
                let pointer = ctx.input(|i| i.pointer.hover_pos());
                self.rotate_key_event(p.key, pointer);
                continue;
            }
            // Quick Sketch under way: Esc, Enter, the typed height.
            if matches!(self.drag, Drag::Quick(_)) && !p.mods.command {
                self.quick_key(p.key);
                continue;
            }
            // While grabbing: axis / plane locks, typed distance, Enter, Esc.
            if matches!(self.drag, Drag::Grab(_)) && !p.mods.command {
                let ray = ctx.input(|i| i.pointer.hover_pos()).map(|q| self.ray_at_pub(q));
                self.grab_key_event(p.key, p.mods, ray);
                continue;
            }
            // Shift+D in voxel selection: duplicate and grab (Blender).
            if p.key == Key::D && p.mods.shift && !p.mods.command && self.tool == Tool::Select && self.select_voxels && !self.vox_sel.is_empty() && self.scope_allowed(ctx, Scope::Canvas) {
                self.grab_key(ctx, true);
                continue;
            }
            // Sketch mode has its own keys.
            if self.tool.is_sketch() && self.scope_allowed(ctx, Scope::Canvas) && matches!(self.drag, Drag::None) && self.sketch_key(p) {
                continue;
            }
            if let Some(cmd) = commands::lookup(&p) {
                if !self.scope_allowed(ctx, cmd.meta().scope) {
                    continue;
                }
                // A tool shortcut while dragging would strand the drag.
                if matches!(cmd, Cmd::Tool(_)) && !matches!(self.drag, Drag::None) {
                    continue;
                }
                self.run_cmd(cmd, ctx);
                continue;
            }
            if !self.scope_allowed(ctx, Scope::Canvas) {
                continue;
            }
            self.special_key(p);
        }
    }

    /// Keys while in sketch mode. Returns whether the key was used.
    ///
    /// V edit shapes · R rectangle · C circle · P / N polygon · E extrude ·
    /// X / Y / Z sketch plane · D A O L = M T S constraints (with nothing
    /// fitting picked: the constraint tool, pick until it applies, Esc
    /// ends) · K construction ·
    /// F look at the sketch · Del delete shapes or the selected constraint ·
    /// Ctrl+A select all · Ctrl+D duplicate · arrows move shapes · Esc back out.
    fn sketch_key(&mut self, p: Press) -> bool {
        let m = p.mods;
        if m.command && p.key == Key::A {
            if let Some(s) = self.sketch.active.and_then(|id| self.doc.sketch(id)) {
                self.sketch.selected = (0..s.shapes.len()).collect();
                self.set_tool(Tool::SketchSelect);
            }
            return true;
        }
        if m.command && p.key == Key::D {
            self.duplicate_shapes();
            return true;
        }
        if m.command || m.alt {
            return false;
        }
        let tool = |app: &mut App, t: Tool| {
            app.set_tool(t);
            true
        };
        match p.key {
            Key::V => tool(self, Tool::SketchSelect),
            Key::R => tool(self, Tool::SketchRect),
            Key::C => tool(self, Tool::SketchCircle),
            Key::P | Key::N => tool(self, Tool::SketchPolygon),
            Key::K => {
                self.toggle_construction();
                true
            }
            Key::E => {
                if self.sketch.active.and_then(|id| self.doc.sketch(id)).is_some_and(|s| s.has_profile()) {
                    self.set_tool(Tool::Extrude);
                } else {
                    self.notify("Draw a shape first, then E extrudes it");
                }
                true
            }
            // X / Y / Z choose (or switch) the plane until the sketch has a
            // shape; afterwards Z is the global X-ray toggle.
            Key::X | Key::Y | Key::Z if !m.shift && (self.sketch.active.is_none() || self.active_sketch().is_some_and(|s| s.shapes.is_empty())) => {
                self.choose_sketch_axis(crate::axes::from_key(p.key).unwrap_or(0) as u8);
                true
            }
            Key::X | Key::Y if !m.shift => true,
            Key::D | Key::A | Key::L | Key::O | Key::Equals | Key::M | Key::T | Key::S if !m.shift && self.sketch.active.is_some() => {
                use crate::constraints::Kind;
                let kind = match p.key {
                    Key::D => Kind::Dimension,
                    Key::A => Kind::Align,
                    Key::L => Kind::Lock,
                    Key::Equals => Kind::Equal,
                    Key::M => Kind::Midpoint,
                    Key::T => Kind::Tangent,
                    Key::S => Kind::Symmetric,
                    _ => Kind::Coincident,
                };
                self.constraint_command(kind);
                true
            }
            Key::F => {
                crate::viewport::look_at_sketch(self);
                true
            }
            Key::Delete | Key::Backspace if self.sketch.con_sel.is_some() && self.sketch.poly.is_none() => {
                if let Some(i) = self.sketch.con_sel {
                    self.delete_constraint(i);
                }
                true
            }
            Key::Delete | Key::Backspace => {
                if let Some(poly) = &mut self.sketch.poly {
                    poly.pts.pop();
                    poly.snaps.pop();
                    if poly.pts.is_empty() {
                        self.sketch.poly = None;
                    }
                } else if self.sketch.selected.is_empty() && !self.sketch.elems.is_empty() {
                    // Only the origin / axes picked: just drop the picks.
                    self.sketch.elems.clear();
                } else if !self.sketch.selected.is_empty() {
                    self.delete_shapes();
                } else if p.key == Key::Backspace {
                    // Nothing selected: remove the last shape drawn.
                    if let Some(id) = self.sketch.active {
                        if self.doc.sketch(id).is_some_and(|s| !s.shapes.is_empty()) {
                            self.checkpoint("Delete Shape");
                            if let Some(s) = self.doc.sketch_mut(id) {
                                let n = s.shapes.len() - 1;
                                s.remove_shape(n);
                                crate::constraints::remove_shapes(&mut s.constraints, &[n]);
                            }
                            self.clear_sketch_picks();
                        }
                    }
                }
                true
            }
            Key::Escape => {
                if self.sketch.poly.is_some() {
                    self.sketch.poly = None;
                } else if self.sketch.dim_edit.is_some() {
                    self.sketch.dim_edit = None;
                } else if self.sketch.con_tool.is_some() {
                    self.end_constraint_tool();
                } else if !self.sketch.elems.is_empty() || self.sketch.con_sel.is_some() {
                    self.sketch.elems.clear();
                    self.sketch.con_sel = None;
                } else if !self.sketch.selected.is_empty() {
                    self.sketch.selected.clear();
                } else if self.tool != Tool::SketchSelect && self.sketch.active.is_some() {
                    self.set_tool(Tool::SketchSelect);
                } else {
                    self.exit_sketch_mode();
                }
                true
            }
            Key::Enter if self.sketch.dim_edit.is_some() => true,
            Key::Enter if self.sketch.con_tool.is_some() => {
                if !self.apply_constraint_tool() {
                    self.end_constraint_tool();
                }
                true
            }
            Key::Enter => {
                if self.sketch.poly.is_some() {
                    crate::viewport::finish_polygon(self);
                } else if self.sketch.active.and_then(|id| self.doc.sketch(id)).is_some_and(|s| !s.shapes.is_empty()) {
                    self.set_tool(Tool::Extrude);
                }
                true
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if !self.sketch.selected.is_empty() => {
                let step = if m.shift { self.doc.vpm as f64 } else if self.sketch.snap > 0.0 { self.sketch.snap } else { 1.0 };
                let d = match p.key {
                    Key::ArrowLeft => glam::DVec2::new(-step, 0.0),
                    Key::ArrowRight => glam::DVec2::new(step, 0.0),
                    Key::ArrowUp => glam::DVec2::new(0.0, step),
                    _ => glam::DVec2::new(0.0, -step),
                };
                if self.history.undo.last().map(|s| s.label != "Nudge Shape").unwrap_or(true) || !self.history.redo.is_empty() {
                    self.checkpoint("Nudge Shape");
                }
                let sel = self.sketch.selected.clone();
                let from: Vec<(usize, crate::sketch::Shape)> = self.active_sketch().map(|s| sel.iter().filter_map(|i| s.shapes.get(*i).map(|sh| (*i, sh.clone()))).collect()).unwrap_or_default();
                if !self.translate_shapes(&sel, &from, d) {
                    self.notify("The constraints keep these shapes in place");
                }
                true
            }
            _ => false,
        }
    }

    pub fn delete_shapes(&mut self) {
        let Some(id) = self.sketch.active else { return };
        let mut sel = std::mem::take(&mut self.sketch.selected);
        if sel.is_empty() {
            return;
        }
        self.checkpoint("Delete Shape");
        sel.sort_unstable();
        sel.dedup();
        if let Some(s) = self.doc.sketch_mut(id) {
            sel.retain(|i| *i < s.shapes.len());
            for &i in sel.iter().rev() {
                s.remove_shape(i);
            }
            crate::constraints::remove_shapes(&mut s.constraints, &sel);
        }
        self.clear_sketch_picks();
    }

    pub fn duplicate_shapes(&mut self) {
        let Some(id) = self.sketch.active else { return };
        let sel = self.sketch.selected.clone();
        if sel.is_empty() {
            return;
        }
        self.checkpoint("Duplicate Shape");
        let step = if self.sketch.snap > 0.0 { self.sketch.snap } else { 1.0 } * 2.0;
        if let Some(s) = self.doc.sketch_mut(id) {
            let start = s.shapes.len();
            let mut map = Vec::new();
            for i in &sel {
                if let Some(mut sh) = s.shapes.get(*i).cloned() {
                    sh.translate(glam::DVec2::splat(step));
                    let c = s.is_construction(*i);
                    map.push((*i, s.push_shape(sh, c)));
                }
            }
            let copies = crate::constraints::copy_for(&s.constraints, &map);
            s.constraints.extend(copies);
            self.sketch.selected = (start..s.shapes.len()).collect();
            self.sketch.elems.clear();
            self.sketch.con_sel = None;
        }
    }

    /// Context-dependent keys: Escape, Enter, Backspace and arrow nudges.
    fn special_key(&mut self, p: Press) {
        let m = p.mods;
        if m.command || m.alt || (p.key == Key::Escape && self.ui.ctx_menu.is_some()) {
            return;
        }
        match p.key {
            Key::Escape => {
                if self.ui.surface_pick {
                    self.ui.surface_pick = false;
                } else if self.tool == Tool::Picker {
                    self.cancel_picker();
                } else if self.tool == Tool::Extrude && self.sketch.active.is_some() {
                    // Back to editing the sketch.
                    self.set_tool(Tool::SketchSelect);
                } else if self.sketch.poly.is_some() {
                    self.sketch.poly = None;
                } else if self.sketch.active.is_some() {
                    self.finish_sketch();
                } else if self.tool == Tool::Select && self.ref_selected {
                    self.ref_selected = false;
                } else if self.tool == Tool::Select && self.select_voxels && !self.vox_sel.is_empty() {
                    self.set_voxel_selection(Vec::new());
                } else if self.tool != Tool::Select && self.tool != Tool::Build {
                    self.set_tool(Tool::Build);
                } else {
                    self.selected.clear();
                }
            }
            Key::Enter => {
                if self.sketch.poly.is_some() {
                    crate::viewport::finish_polygon(self);
                } else if self.tool == Tool::Extrude || (self.tool.is_sketch() && self.sketch.active.is_some()) {
                    self.apply_extrude();
                }
            }
            Key::Backspace => {
                if let Some(poly) = &mut self.sketch.poly {
                    poly.pts.pop();
                    poly.snaps.pop();
                    if poly.pts.is_empty() {
                        self.sketch.poly = None;
                    }
                } else if self.tool.is_sketch() || self.tool == Tool::Extrude {
                    // Remove the last shape of the active sketch.
                    if let Some(id) = self.sketch.active {
                        if self.doc.sketch(id).is_some_and(|s| !s.shapes.is_empty()) {
                            self.checkpoint("Delete Shape");
                            if let Some(s) = self.doc.sketch_mut(id) {
                                let n = s.shapes.len() - 1;
                                s.remove_shape(n);
                                crate::constraints::remove_shapes(&mut s.constraints, &[n]);
                            }
                        }
                    }
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown => {
                let amt = if m.shift { self.doc.vpm as i32 } else { 1 };
                // Nudge along the ground axes closest to the view.
                let r = self.camera.right();
                let (rx, rz) = if r.x.abs() >= r.z.abs() { (IVec3::new(r.x.signum() as i32, 0, 0), IVec3::new(0, 0, -r.x.signum() as i32)) } else { (IVec3::new(0, 0, r.z.signum() as i32), IVec3::new(r.z.signum() as i32, 0, 0)) };
                let d = match p.key {
                    Key::ArrowLeft => -rx,
                    Key::ArrowRight => rx,
                    Key::ArrowUp => rz,
                    Key::ArrowDown => -rz,
                    Key::PageUp => IVec3::Y,
                    _ => -IVec3::Y,
                } * amt;
                if self.tool == Tool::Select && self.select_voxels {
                    self.nudge_voxels(d);
                    return;
                }
                let ids: Vec<u64> = self.selected.iter().copied().filter(|id| self.doc.get(*id).is_some_and(|o| !o.locked)).collect();
                if !ids.is_empty() {
                    // Consecutive nudges share one undo step.
                    if self.history.undo.last().map(|s| s.label != "Nudge").unwrap_or(true) || !self.history.redo.is_empty() {
                        self.checkpoint("Nudge");
                    }
                    self.dirty = true;
                    for id in ids {
                        if let Some(o) = self.doc.get_mut(id) {
                            o.offset += d;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Drain platform events (Wayland DnD).
    fn handle_platform_events(&mut self, ctx: &egui::Context) {
        let zf = ctx.zoom_factor().max(0.01);
        for e in self.platform.poll() {
            match e {
                PlatformEvent::DragHover(p) => self.ui.drop_hover = Some(egui::pos2(p.x / zf, p.y / zf)),
                PlatformEvent::DragLeave => self.ui.drop_hover = None,
                PlatformEvent::DropFiles(files, _) => {
                    self.ui.drop_hover = None;
                    self.drop_files(files);
                }
                PlatformEvent::DropData { mime, bytes, .. } => {
                    self.ui.drop_hover = None;
                    if let Some(crate::platform::clipboard::ClipContent::Files(f)) = crate::platform::clipboard::decode(&mime, bytes) {
                        self.drop_files(f);
                    }
                }
                PlatformEvent::Key { .. } => {}
            }
        }
    }

    fn drop_files(&mut self, files: Vec<std::path::PathBuf>) {
        for f in files {
            if crate::io::is_native(&f) {
                self.open_path(f);
            } else {
                self.notify(format!("Can't open {}: only .mvox documents are supported", f.display()));
            }
        }
    }

    /// winit's own file drop events (X11; also harmless elsewhere).
    fn handle_winit_drops(&mut self, ctx: &egui::Context) {
        if self.platform.wayland_dnd {
            return;
        }
        let (hovering, files, pos) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>(),
                i.pointer.hover_pos(),
            )
        });
        if hovering {
            self.ui.drop_hover = Some(pos.unwrap_or(self.viewport_rect.center()));
        } else if self.ui.drop_hover.is_some() {
            self.ui.drop_hover = None;
        }
        if !files.is_empty() {
            self.ui.drop_hover = None;
            self.drop_files(files);
        }
    }
}
