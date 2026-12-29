//! Offscreen rendering and scripted interaction: runs the UI without creating
//! a window and renders frames with wgpu into PNGs.
//!
//! `mtzd-voxel --screenshot out.png [file] [--size 1800x900] [--frames 40] [--scale 1.25]`
//! `mtzd-voxel --script script.txt|- [file] [--size …] [--scale …]`
//!
//! UI state can be preset with MTZD_TOOL / MTZD_TAB / MTZD_PALETTE /
//! MTZD_WELCOME (see `App::dev_setup`).
//!
//! Script commands (one per line, `#` comments). Coordinates are logical
//! screen points; prefix a command with `w` (`wmove`, `wclick`, `wdrag`) to
//! give world voxel coordinates (X Y Z) instead:
//! ```text
//! frames N | wait MS       run N idle frames | pump frames for MS of wall-clock time
//! tool NAME | select all|0,2 (objects from the top) | cmd NAME (Cmd debug name or label)
//! color HEX [secondary] | brush [SHAPE] [SIZE] | tab GROUP INDEX
//! view front|back|left|right|top|bottom|iso | orbit YAW PITCH DIST [X Y Z]
//! open FILE | save FILE | export FILE.glb
//! move X Y | down [right|middle] | up [right|middle] | click X Y [right] | dblclick X Y
//! drag X1 Y1 X2 Y2 [steps] (left button) | tap X Y (press + release in one frame)
//! wmove X Y Z | wclick X Y Z | wdrag X1 Y1 Z1 X2 Y2 Z2 [steps]
//! mods shift alt ctrl | mods none    (held for following pointer events)
//! key NAME [ctrl] [shift] [alt] | type TEXT
//! shot out.png | dump | voxels   (state / every voxel and painted face, with colours)
//! paintfaces on|off | axis plane auto|x|y|z | axis sketch x|y|z (same as the keys)
//! editsketch [ID]          enter sketch mode on a sketch (default: the first)
//! hdri PATH [background]   load an HDRI into the Render Turnaround dialog
//! ```

use glam::IVec3;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui_wgpu::{self, wgpu};

use crate::app::App;
use crate::ui::theme;

pub struct Options {
    pub out: PathBuf,
    pub file: Option<PathBuf>,
    pub size: [u32; 2],
    pub frames: u32,
    pub scale: f32,
    pub script: Option<String>,
}

struct Session {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    ctx: egui::Context,
    app: App,
    size: [u32; 2],
    scale: f32,
    last: Option<egui::FullOutput>,
    pos: egui::Pos2,
    mods: egui::Modifiers,
    /// Simulated time per frame (keeps double-click and tooltips deterministic).
    t: f64,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MSAA: u32 = 4;

impl Session {
    fn new(opts: &Options) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("device: {e}"))?;
        let mut renderer = egui_wgpu::Renderer::new(&device, FORMAT, egui_wgpu::RendererOptions { msaa_samples: MSAA, ..Default::default() });
        renderer.callback_resources.insert(crate::render::Gpu::new(&device, FORMAT, MSAA));
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        ctx.set_zoom_factor(opts.scale);
        let app = App::new(ctx.clone(), opts.file.clone());
        Ok(Session {
            device,
            queue,
            renderer,
            ctx,
            app,
            size: opts.size,
            scale: opts.scale,
            last: None,
            pos: egui::pos2(1.0, 1.0),
            mods: egui::Modifiers::NONE,
            t: 0.0,
        })
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.app.dev_setup();
        self.t += 1.0 / 30.0;
        let [w, h] = self.size;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32) / self.scale)),
            time: Some(self.t),
            focused: true,
            events,
            ..Default::default()
        };
        // Same input filter as the window (eframe's raw_input_hook).
        self.app.filter_raw_input(&mut raw);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.frame_ui(ui));
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        for id in &out.textures_delta.free {
            self.renderer.free_texture(id);
        }
        out.textures_delta.clear();
        self.last = Some(out);
    }

    fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    fn move_to(&mut self, p: egui::Pos2) {
        self.pos = p;
        self.frame(vec![egui::Event::PointerMoved(p)]);
    }

    fn button(&mut self, b: egui::PointerButton, pressed: bool) {
        let e = egui::Event::PointerButton { pos: self.pos, button: b, pressed, modifiers: self.mods };
        self.frame(vec![e]);
    }

    fn render(&mut self, path: &str) -> Result<(), String> {
        let out = self.last.take().ok_or("no frame")?;
        let [w, h] = self.size;
        let jobs = self.ctx.tessellate(out.shapes.clone(), out.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: out.pixels_per_point };
        self.last = Some(out);
        let device = &self.device;
        let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let make_tex = |samples: u32, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: extent,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let msaa_tex = make_tex(MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolve_tex = make_tex(1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let msaa_view = msaa_tex.create_view(&Default::default());
        let resolve_view = resolve_tex.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut cmds = self.renderer.update_buffers(device, &self.queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("headless"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&resolve_view),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            let mut pass = pass.forget_lifetime();
            self.renderer.render(&mut pass, &jobs, &screen);
        }
        let row = (w * 4).div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            resolve_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            extent,
        );
        cmds.push(encoder.finish());
        self.queue.submit(cmds);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let data = slice.get_mapped_range().map_err(|e| format!("{e:?}"))?;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            pixels.extend_from_slice(&data[y * row as usize..y * row as usize + (w * 4) as usize]);
        }
        image::RgbaImage::from_raw(w, h, pixels).ok_or("bad image")?.save(path).map_err(|e| e.to_string())
    }

    fn dump(&mut self) {
        let a = &self.app;
        let c = &a.camera;
        println!("tool {:?}  selected {:?}  vpm {}  camera target {:?} yaw {:.2} pitch {:.2} dist {:.1}{}", a.tool, a.selected, a.doc.vpm, c.target, c.yaw, c.pitch, c.distance, if c.ortho { " ortho" } else { "" });
        if let Some(m) = &a.ui.ctx_menu {
            println!("context menu open at {:?}", m.pos);
        }
        if let Some(h) = &a.hover {
            println!("hover {:?} cell {:?} normal {:?}", h.obj, h.hit.cell, h.hit.normal);
        }
        for o in a.doc.objects.iter().rev() {
            println!("  #{} '{}' offset {:?} voxels {} planes {} bounds {:?}{}{}", o.id, o.name, o.offset, o.vol.voxel_count(), o.vol.plane_count(), o.vol.bounds(), if o.visible { "" } else { " hidden" }, if o.locked { " locked" } else { "" });
        }
        for s in &a.doc.sketches {
            println!("  sketch #{} '{}' {} shapes {:?}{}", s.id, s.name, s.plane.name(), s.shapes.len(), if a.sketch.active == Some(s.id) { " active" } else { "" });
            for sh in &s.shapes {
                println!("    {sh:?}");
            }
            for c in &s.constraints {
                println!("    constraint {c:?}");
            }
            if !s.constraints.is_empty() {
                let d = crate::constraints::analyze(&s.shapes, &s.constraints);
                println!("    dof {} defined {:?}", d.free, d.defined);
            }
        }
        if !a.sketch.elems.is_empty() || a.sketch.con_sel.is_some() {
            println!("  picked {:?} constraint {:?}", a.sketch.elems, a.sketch.con_sel);
        }
        if a.select_voxels || !a.vox_sel.is_empty() {
            let sel = a.live_voxel_selection();
            let lo = sel.iter().fold(IVec3::MAX, |m, (_, c)| m.min(*c));
            let hi = sel.iter().fold(IVec3::MIN, |m, (_, c)| m.max(*c));
            println!("  voxel selection {} cells{}", sel.len(), if sel.is_empty() { String::new() } else { format!(" from {lo} to {hi}") });
        }
        if let Some(d) = &a.sketch.draft {
            println!("  draft {:?} fields {:?} field {}", d.start, d.fields, d.field);
        }
        if let Some(o) = a.gizmo_origin() {
            println!("  gizmo at {o:?} arm {:.2}", a.gizmo_len(o).unwrap_or(0.0));
        }
        println!("  reference {:?}{}", a.doc.reference.pos, if a.ref_selected { " selected" } else { "" });
        println!("  history: {:?}", a.history.undo.iter().map(|s| s.label.as_str()).collect::<Vec<_>>());
    }

    fn world_to_screen(&self, x: f32, y: f32, z: f32) -> Result<egui::Pos2, String> {
        self.app.project(glam::Vec3::new(x, y, z)).ok_or_else(|| "point is behind the camera".to_string())
    }

    fn run_line(&mut self, line: &str) -> Result<(), String> {
        let words = split_words(line);
        let Some(cmd) = words.first().map(|s| s.as_str()) else { return Ok(()) };
        let nums: Vec<f32> = words[1..].iter().filter_map(|w| w.parse().ok()).collect();
        let world = matches!(cmd, "wmove" | "wclick" | "wdrag" | "wtap");
        let base = if world { &cmd[1..] } else { cmd };
        let dims = if world { 3 } else { 2 };
        let pt = |s: &Self, i: usize| -> Result<egui::Pos2, String> {
            let i = i / 2 * dims;
            let (x, y) = (*nums.get(i).ok_or("missing x")?, *nums.get(i + 1).ok_or("missing y")?);
            if world {
                s.world_to_screen(x, y, *nums.get(i + 2).ok_or("missing z")?)
            } else {
                Ok(egui::pos2(x, y))
            }
        };
        let right = words.iter().any(|w| w == "right");
        let btn = if right {
            egui::PointerButton::Secondary
        } else if words.iter().any(|w| w == "middle") {
            egui::PointerButton::Middle
        } else {
            egui::PointerButton::Primary
        };
        match base {
            "frames" => self.frames(nums.first().copied().unwrap_or(1.0) as u32),
            // Let background work (downloads) finish: wall-clock wait while pumping frames.
            "wait" => {
                let until = std::time::Instant::now() + std::time::Duration::from_millis(nums.first().copied().unwrap_or(500.0) as u64);
                while std::time::Instant::now() < until {
                    self.frames(1);
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
            }
            "tool" => {
                let name = words.get(1).ok_or("tool name")?;
                let t = crate::commands::tool_by_name(name).ok_or(format!("unknown tool {name}"))?;
                self.app.set_tool(t);
                self.frame(Vec::new());
            }
            "select" => {
                // Objects by index from the top of the Objects panel.
                let arg = words.get(1).map(|s| s.as_str()).unwrap_or("");
                let ids: Vec<u64> = self.app.doc.objects.iter().rev().map(|o| o.id).collect();
                self.app.selected = if arg == "all" { ids } else { arg.split(',').filter_map(|i| i.parse::<usize>().ok()).filter_map(|i| ids.get(i).copied()).collect() };
                self.frame(Vec::new());
            }
            "color" => {
                let c = crate::document::Rgba::from_hex(words.get(1).ok_or("hex colour")?).ok_or("bad colour")?;
                if words.iter().any(|w| w == "secondary") {
                    self.app.secondary = c;
                } else {
                    self.app.primary = c;
                }
                self.frame(Vec::new());
            }
            "brush" => {
                for w in &words[1..] {
                    if let Some(s) = crate::tools::BrushShape::ALL.iter().find(|s| s.label().eq_ignore_ascii_case(w)) {
                        self.app.brush.shape = *s;
                    }
                }
                if let Some(w) = nums.first() {
                    self.app.brush.size = *w as i32;
                }
                self.frame(Vec::new());
            }
            "view" => {
                let name = words.get(1).ok_or("view name")?.to_lowercase();
                let v = crate::commands::Cmd::VIEWS.into_iter().find(|v| format!("{v:?}").to_lowercase() == name).ok_or(format!("unknown view {name}"))?;
                self.app.camera.set_preset(v);
                self.frame(Vec::new());
            }
            "orbit" => {
                let c = &mut self.app.camera;
                c.yaw = nums.first().copied().unwrap_or(c.yaw);
                c.pitch = nums.get(1).copied().unwrap_or(c.pitch);
                c.distance = nums.get(2).copied().unwrap_or(c.distance);
                if nums.len() >= 6 {
                    c.target = glam::Vec3::new(nums[3], nums[4], nums[5]);
                }
                self.frame(Vec::new());
            }
            "cmd" => {
                let name = words[1..].join(" ").to_lowercase();
                let c = crate::commands::Cmd::all()
                    .into_iter()
                    .find(|c| format!("{c:?}").to_lowercase() == name || c.label().to_lowercase() == name)
                    .ok_or(format!("unknown command {name}"))?;
                c.run(&mut self.app, &self.ctx.clone());
                self.frame(Vec::new());
            }
            "move" => {
                let p = pt(self, 0)?;
                self.move_to(p);
                self.frame(Vec::new());
            }
            "down" => self.button(btn, true),
            "up" => self.button(btn, false),
            "click" => {
                let p = pt(self, 0)?;
                self.move_to(p);
                self.button(btn, true);
                self.button(btn, false);
                self.frames(2);
            }
            // Press and release in the same frame (a quick real click).
            "tap" => {
                let p = pt(self, 0)?;
                self.move_to(p);
                let ev = |pressed| egui::Event::PointerButton { pos: p, button: btn, pressed, modifiers: self.mods };
                self.frame(vec![ev(true), ev(false)]);
                self.frames(2);
            }
            "dblclick" => {
                let p = egui::pos2(*nums.first().ok_or("x")?, *nums.get(1).ok_or("y")?);
                self.move_to(p);
                for _ in 0..2 {
                    self.button(egui::PointerButton::Primary, true);
                    self.button(egui::PointerButton::Primary, false);
                }
                self.frames(2);
            }
            "drag" => {
                let (a, b) = (pt(self, 0)?, pt(self, 2)?);
                let steps = nums.get(4).copied().unwrap_or(10.0).max(1.0) as usize;
                self.move_to(a);
                self.button(btn, true);
                for i in 1..=steps {
                    self.move_to(a + (b - a) * (i as f32 / steps as f32));
                }
                self.button(btn, false);
                self.frames(2);
            }
            "mods" => {
                let has = |k: &str| words.iter().any(|w| w == k);
                self.mods = egui::Modifiers { shift: has("shift"), alt: has("alt"), ctrl: has("ctrl"), command: has("ctrl"), mac_cmd: false };
                self.frame(vec![egui::Event::ModifiersChanged(self.mods)]);
            }
            "key" => {
                let name = words.get(1).ok_or("key name")?;
                let key = egui::Key::from_name(name)
                    .or_else(|| egui::Key::from_name(name.trim_start_matches("Num")))
                    .or_else(|| egui::Key::ALL.iter().copied().find(|k| format!("{k:?}").eq_ignore_ascii_case(name)))
                    .ok_or(format!("unknown key {name}"))?;
                let has = |k: &str| words.iter().any(|w| w == k);
                let modifiers = egui::Modifiers { shift: has("shift"), alt: has("alt"), ctrl: has("ctrl"), command: has("ctrl"), mac_cmd: false };
                let ev = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
                self.frame(vec![ev(true)]);
                self.frame(vec![ev(false)]);
            }
            "type" => {
                self.frame(vec![egui::Event::Text(words[1..].join(" "))]);
            }
            "shot" => {
                // Let fade-in animations finish.
                self.frames(10);
                let path = words.get(1).ok_or("shot path")?.clone();
                self.render(&path)?;
                println!("wrote {path}");
            }
            // Resize the right (Properties) panel, e.g. to its minimum.
            "panelwidth" => {
                self.app.settings.studio_width = nums.first().copied().unwrap_or(320.0);
                self.ctx.data_mut(|d| d.remove::<egui::containers::panel::PanelState>(egui::Id::new("studio")));
                self.frames(2);
            }
            "dump" => self.dump(),
            // Enter sketch mode on a sketch (by id, else the first).
            "editsketch" => {
                let id = nums.first().map(|n| *n as u64).or(self.app.doc.sketches.first().map(|s| s.id)).ok_or("no sketch")?;
                self.app.edit_sketch(id);
                self.frame(Vec::new());
            }
            // Every voxel (world cell) and painted face: small scenes only.
            "hdri" => {
                // hdri PATH [background]: the turnaround dialog's HDRI.
                let p = words.get(1).ok_or("hdri path")?;
                self.app.ui.turnaround.set_env(std::path::Path::new(p), words.iter().any(|w| w == "background"))?;
                self.frame(Vec::new());
            }
            "voxels" => {
                for o in &self.app.doc.objects {
                    let mut v = Vec::new();
                    o.vol.for_each(|p, c| v.push(((p + o.offset).to_array(), format!("{c:08x}"))));
                    v.sort();
                    println!("  #{} voxels {:?}", o.id, v);
                    let mut f = Vec::new();
                    o.vol.for_each_face(|p, d, c| f.push(((p + o.offset).to_array(), d, format!("{c:08x}"))));
                    if !f.is_empty() {
                        println!("  #{} painted faces {:?}", o.id, f);
                    }
                    let mut pl = Vec::new();
                    o.vol.for_each_plane(|k, _| pl.push((k.axis, (k.pos + o.offset).to_array())));
                    if !pl.is_empty() {
                        println!("  #{} planes {:?}", o.id, pl);
                    }
                }
            }
            "paintfaces" => {
                self.app.paint_faces = words.get(1).is_none_or(|w| w != "off");
                self.frame(Vec::new());
            }
            "axis" => {
                // axis sketch|plane auto|x|y|z
                let v = match words.get(2).map(|s| s.as_str()) {
                    Some("x") => Some(0),
                    Some("y") => Some(1),
                    Some("z") => Some(2),
                    _ => None,
                };
                if words.get(1).is_some_and(|w| w == "plane") {
                    self.app.plane_axis = v;
                } else if let Some(a) = v {
                    self.app.choose_sketch_axis(a);
                }
                self.frame(Vec::new());
            }
            // Studio tabs: tab GROUP INDEX (0 = top, 1 = bottom).
            "tab" => {
                let g = (nums.first().copied().unwrap_or(1.0) as usize).min(1);
                self.app.ui.tab[g] = nums.get(1).copied().unwrap_or(0.0) as usize;
                self.app.ui.collapsed[g] = false;
                self.frame(Vec::new());
            }
            "open" => {
                let p = words.get(1).ok_or("path")?;
                self.app.open_path(p.into());
                self.frames(4);
            }
            "save" => {
                let p = words.get(1).ok_or("path")?;
                self.app.save_to(std::path::Path::new(p));
                println!("saved {p}");
            }
            "export" => {
                let p = words.get(1).ok_or("path")?;
                self.app.export_to(std::path::Path::new(p));
                println!("{}", self.app.toast.as_ref().map(|t| t.0.clone()).unwrap_or_default());
            }
            other => return Err(format!("unknown script command `{other}`")),
        }
        Ok(())
    }
}

/// Split on whitespace, honoring double quotes.
fn split_words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn run(opts: Options) -> Result<(), String> {
    crate::recent::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
    let mut s = Session::new(&opts)?;
    if let Some(script) = &opts.script {
        let text = if script == "-" {
            let mut t = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut t).map_err(|e| e.to_string())?;
            t
        } else {
            std::fs::read_to_string(script).map_err(|e| e.to_string())?
        };
        // Let the layout settle and the view fit first.
        s.frames(12);
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            s.run_line(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        }
        return Ok(());
    }
    for _ in 0..opts.frames.max(2) {
        s.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(60));
    }
    let out = opts.out.to_string_lossy().to_string();
    s.render(&out)
}
