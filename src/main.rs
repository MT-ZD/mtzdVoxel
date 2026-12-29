//! mtzdVoxel: a GPU-accelerated voxel modeller.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod aseprite;
mod palette_io;
mod patch;
mod fx;
mod pixel;
mod quick_sketch;
mod stray;
mod turnaround;
mod webm;
mod webp;
mod axes;
mod camera;
mod color;
mod commands;
mod constraints;
mod document;
mod export;
mod grab;
mod headless;
mod io;
mod logo;
mod mesher;
mod ops;
mod platform;
mod preview;
mod recent;
mod render;
mod session;
mod settings;
mod sketch;
mod sketch_ops;
mod tabs;
mod thumbnail;
mod tools;
mod tri_stats;
mod update;
mod ui;
mod viewport;
mod voxel;
mod voxel_select;
mod voxelize;

/// The window's context, for waking it from other threads.
struct Wake(std::sync::OnceLock<egui::Context>);

impl Wake {
    fn set(&self, ctx: egui::Context) {
        let _ = self.0.set(ctx);
    }
    // Used by the Linux single-instance listener.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn with_ctx(&self, f: impl FnOnce(&egui::Context)) {
        if let Some(c) = self.0.get() {
            f(c);
        }
    }
}

static WAKE: Wake = Wake(std::sync::OnceLock::new());

fn main() -> eframe::Result {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Restarted after an update: let the old process finish first, so this
    // one becomes the single instance.
    if let Some(i) = args.iter().position(|a| a == "--wait-pid") {
        let pid = args.get(i + 1).and_then(|p| p.parse::<u32>().ok());
        args.drain(i..(i + 2).min(args.len()));
        if let Some(pid) = pid {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while session::pid_alive(pid) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    // Print to the terminal for command-line use (the release exe has no
    // console of its own).
    #[cfg(windows)]
    if args.iter().any(|a| a.starts_with("--")) {
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(i) = args.iter().position(|a| a == "--write-icons") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| "hicolor".into());
        if let Err(e) = platform::desktop::write_icons(&dir) {
            eprintln!("writing icons failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if args.iter().any(|a| a == "--install-desktop") {
        match platform::desktop::install() {
            Ok(r) => println!("desktop entry, icons, MIME type and thumbnailer up to date ({} written, {} old removed)", r.written, r.removed),
            Err(e) => {
                eprintln!("install failed: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--write-iconset") {
        // macOS: DIR.iconset for `iconutil -c icns` (packaging).
        let dir = std::path::PathBuf::from(args.get(i + 1).map(String::as_str).unwrap_or("AppIcon.iconset"));
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&dir)?;
            for px in [16, 32, 128, 256, 512] {
                for (scale, name) in [(1, format!("icon_{px}x{px}.png")), (2, format!("icon_{px}x{px}@2x.png"))] {
                    let png = logo::png(px * scale).ok_or_else(|| std::io::Error::other("logo didn't render"))?;
                    std::fs::write(dir.join(name), png)?;
                }
            }
            Ok(())
        };
        if let Err(e) = write() {
            eprintln!("writing the iconset failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--export") {
        // --export IN.mvox OUT.glb|OUT.gltf [options]
        let (Some(input), Some(out)) = (args.get(i + 1), args.get(i + 2)) else {
            eprintln!("usage: mtzd-voxel --export IN.mvox OUT.glb|OUT.gltf [options]\n{}", export::CLI_HELP);
            std::process::exit(2);
        };
        let out = std::path::Path::new(out);
        let mut opts = export::ExportOptions::default();
        if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("gltf")) {
            opts.format = export::Format::Gltf;
        }
        if let Err(e) = opts.apply_cli(&args[i + 3..]) {
            eprintln!("{e}\n{}", export::CLI_HELP);
            std::process::exit(2);
        }
        let code = match io::load(std::path::Path::new(input)) {
            Ok(doc) => {
                match export::export(&doc, &opts, out) {
                    Ok(s) => {
                        println!("{} objects, {} triangles", s.objects, s.triangles);
                        0
                    }
                    Err(e) => {
                        eprintln!("export failed: {e}");
                        1
                    }
                }
            }
            Err(e) => {
                eprintln!("could not open {input}: {e}");
                1
            }
        };
        std::process::exit(code);
    }
    if let Some(i) = args.iter().position(|a| a == "--voxelize") {
        // --voxelize IN.obj OUT.mvox [--vpm N] [--name NAME] (Godot CSG → model)
        match voxelize::run(&args[i + 1..]) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("voxelize failed: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--turnaround") {
        // --turnaround OUT.webm FILE [options] (see turnaround::run)
        match turnaround::run(&args[i + 1..]) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("turnaround failed: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--thumbnail") {
        if let Err(e) = thumbnail::run(&args[i + 1..]) {
            eprintln!("thumbnail failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--screenshot" || a == "--script") {
        let script = (args[i] == "--script").then(|| args.get(i + 1).cloned().unwrap_or("-".into()));
        let mut opts = headless::Options { out: args.get(i + 1).cloned().unwrap_or("shot.png".into()).into(), file: None, size: [1800, 900], frames: 40, scale: 1.25, script };
        let mut k = 0;
        while k < args.len() {
            match args[k].as_str() {
                "--screenshot" | "--script" => k += 1,
                "--size" => {
                    if let Some((a, b)) = args.get(k + 1).and_then(|s| s.split_once('x')) {
                        opts.size = [a.parse().unwrap_or(1800), b.parse().unwrap_or(900)];
                    }
                    k += 1;
                }
                "--scale" => {
                    opts.scale = args.get(k + 1).and_then(|s| s.parse().ok()).unwrap_or(1.25);
                    k += 1;
                }
                "--frames" => {
                    opts.frames = args.get(k + 1).and_then(|s| s.parse().ok()).unwrap_or(40);
                    k += 1;
                }
                f => opts.file = Some(f.into()),
            }
            k += 1;
        }
        if let Err(e) = headless::run(opts) {
            eprintln!("headless render failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    // Files to open (a file manager may pass several).
    let mut files: Vec<std::path::PathBuf> = args.iter().filter(|a| !a.starts_with("--")).map(std::path::PathBuf::from).collect();
    // A running instance opens the files instead (unless --new-window).
    // The wake-up is wired once the window's egui context exists.
    #[cfg(unix)]
    if !args.iter().any(|a| a == "--new-window") {
        if let platform::single::Role::Forwarded = platform::single::claim(&files, || WAKE.with_ctx(|c| c.request_repaint())) {
            return Ok(());
        }
    }
    let file = (!files.is_empty()).then(|| files.remove(0));
    // Wayland shows the icon and app name from the desktop entry.
    #[cfg(target_os = "linux")]
    std::thread::spawn(|| {
        if let Err(e) = platform::desktop::install() {
            eprintln!("desktop entry: {e}");
        }
    });
    let mut viewport = egui::ViewportBuilder::default();
    if let Some(icon) = logo::icon_data() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_title("mtzdVoxel")
            .with_app_id(platform::APP_ID)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            // The menu bar is the title bar (ui::window draws the frame).
            .with_decorations(false),
        renderer: eframe::Renderer::Wgpu,
        // MSAA smooths the anti-aliased overlay meshes (selection, handles).
        multisampling: 4,
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    eframe::run_native(
        "mtzd-voxel",
        options,
        Box::new(move |cc| {
            ui::theme::setup(&cc.egui_ctx);
            if let Some(rs) = &cc.wgpu_render_state {
                let info = rs.adapter.get_info();
                eprintln!("GPU: {} ({:?}, {:?}, driver {} {})", info.name, info.device_type, info.backend, info.driver, info.driver_info);
                let gpu = render::Gpu::new(&rs.device, rs.target_format, 4);
                rs.renderer.write().callback_resources.insert(gpu);
            }
            let show_welcome = file.is_none();
            let mut app = app::App::new(cc.egui_ctx.clone(), file);
            app.ui.welcome_open = show_welcome;
            app.session.recovery = session::find_recovery();
            app.apply_settings(settings::load(), &cc.egui_ctx);
            app.platform = platform::Platform::init(cc, false);
            WAKE.set(cc.egui_ctx.clone());
            update::cleanup();
            if app.settings.check_updates {
                app.updater.start(false, || WAKE.with_ctx(|c| c.request_repaint()));
            }
            for f in files {
                app.open_path(f);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests;

/// Presentation settings. MTZD_PRESENT=fifo|mailbox|immediate|novsync
/// overrides the default (vsync) for diagnosing stutter, e.g. while the
/// screen is being captured.
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut c = eframe::egui_wgpu::WgpuConfiguration::default();
    if let Ok(mode) = std::env::var("MTZD_PRESENT") {
        c.surface.present_mode = match mode.to_ascii_lowercase().as_str() {
            "fifo" | "vsync" => eframe::wgpu::PresentMode::Fifo,
            "mailbox" => eframe::wgpu::PresentMode::Mailbox,
            "immediate" => eframe::wgpu::PresentMode::Immediate,
            "novsync" => eframe::wgpu::PresentMode::AutoNoVsync,
            other => {
                eprintln!("MTZD_PRESENT: unknown mode {other} (fifo, mailbox, immediate, novsync)");
                c.surface.present_mode
            }
        };
        if let Ok(n) = std::env::var("MTZD_FRAME_LATENCY").as_deref().unwrap_or("").parse() {
            c.surface.desired_maximum_frame_latency = Some(n);
        }
        eprintln!("present mode: {:?}", c.surface.present_mode);
    }
    c
}
