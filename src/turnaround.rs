//! Turnaround clips: the model spinning a full turn, rendered offscreen
//! (on a worker thread with its own GPU device) and encoded as WebM or
//! animated WebP, with
//! alpha or over a colour / HDRI background, lit by the studio light or an
//! HDRI (diffuse image-based lighting).
//!
//! The camera keeps the elevation chosen and orbits the model; the HDRI
//! turns with it, so the background stays put and the light sweeps across
//! the model as on a turntable.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use eframe::egui_wgpu::wgpu;
use glam::{IVec3, Vec3, Vec4Swizzles};

use crate::camera::Camera;
use crate::document::Document;
use crate::render::{DrawItem, Gpu, SceneFrame};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    Transparent,
    Colour([u8; 3]),
    Hdri,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    /// VP9 video (alpha as a second stream).
    WebM,
    /// Animated WebP (loops; plays in browsers, chat apps, image viewers).
    WebP,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::WebM => "webm",
            Format::WebP => "webp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::WebM => "WebM video",
            Format::WebP => "Animated WebP",
        }
    }

    pub fn available(self) -> Result<(), String> {
        match self {
            Format::WebM => crate::webm::available(),
            Format::WebP => crate::webp::available(),
        }
    }
}

/// What the model spins around (a vertical axis through it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spin {
    /// The average position of the voxels: lopsided models don't wobble.
    CentreOfMass,
    /// The middle of the bounding box.
    Bounds,
}

/// Where the frames go.
enum Sink {
    WebM(crate::webm::Encoder),
    WebP(crate::webp::Encoder),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub format: Format,
    pub spin: Spin,
    pub size: [u32; 2],
    pub seconds: f32,
    pub fps: u32,
    /// 1..=100.
    pub quality: u8,
    /// Camera elevation (degrees above the horizon).
    pub pitch: f32,
    /// Closer than the fit (1 = the whole model in view all the way round,
    /// 2 = twice as big).
    pub zoom: f32,
    /// Where the turn starts (camera yaw, degrees).
    pub start_yaw: f32,
    /// The model turns clockwise seen from above.
    pub clockwise: bool,
    pub ortho: bool,
    /// Voxel edge lines.
    pub edges: bool,
    pub background: Background,
    /// Light the model with the HDRI (else the studio light).
    pub hdri_light: bool,
    pub hdri: Option<PathBuf>,
    /// HDRI turn (degrees).
    pub hdri_rotation: f32,
    /// HDRI brightness (stops).
    pub exposure: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            format: Format::WebM,
            spin: Spin::CentreOfMass,
            size: [1024, 1024],
            seconds: 4.0,
            fps: 30,
            quality: 70,
            pitch: 20.0,
            zoom: 1.0,
            start_yaw: 40.0,
            clockwise: false,
            ortho: false,
            edges: false,
            background: Background::Transparent,
            hdri_light: true,
            hdri: None,
            hdri_rotation: 0.0,
            exposure: 0.0,
        }
    }
}

impl Options {
    pub fn frames(&self) -> usize {
        ((self.seconds * self.fps as f32).round() as usize).max(1)
    }

    /// The HDRI is used (for light or background) and loaded.
    fn ibl(&self, env: Option<&Env>) -> bool {
        self.hdri_light && env.is_some()
    }
}

// ---------------------------------------------------------------------------
// HDRI

/// An equirectangular HDR environment (linear RGB, Y up).
pub struct Env {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
    /// Box-filtered copy for the lighting integral.
    small: (usize, usize, Vec<[f32; 3]>),
}

impl Env {
    /// Load a Radiance .hdr or OpenEXR (or any image, taken as sRGB).
    pub fn load(path: &Path) -> Result<Env, String> {
        let img = image::open(path).map_err(|e| format!("Couldn't read the HDRI: {e}"))?;
        let hdr = matches!(img, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_));
        let rgb = img.into_rgb32f();
        let (w, h) = (rgb.width() as usize, rgb.height() as usize);
        if w < 2 || h < 1 {
            return Err("The HDRI is empty".into());
        }
        let lin = |v: f32| if hdr { v } else if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let px: Vec<[f32; 3]> = rgb.pixels().map(|p| [lin(p[0]).max(0.0), lin(p[1]).max(0.0), lin(p[2]).max(0.0)]).collect();
        // Box-filter down to at most 256×128 (keeping every pixel's energy,
        // so a small bright sun still counts).
        let (sw, sh) = (w.min(256), h.min(128));
        let mut small = vec![[0.0f32; 3]; sw * sh];
        let mut count = vec![0u32; sw * sh];
        for y in 0..h {
            let sy = y * sh / h;
            for x in 0..w {
                let i = sy * sw + x * sw / w;
                let p = px[y * w + x];
                small[i][0] += p[0];
                small[i][1] += p[1];
                small[i][2] += p[2];
                count[i] += 1;
            }
        }
        for (s, c) in small.iter_mut().zip(&count) {
            let c = (*c).max(1) as f32;
            *s = [s[0] / c, s[1] / c, s[2] / c];
        }
        Ok(Env { w, h, px, small: (sw, sh, small) })
    }

    /// Radiance seen in direction `d` (bilinear).
    fn sample(&self, d: Vec3) -> [f32; 3] {
        let u = 0.5 + d.x.atan2(-d.z) / std::f32::consts::TAU;
        let v = d.y.clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
        let fx = u * self.w as f32 - 0.5;
        let fy = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let xi = |x: f32| (x as i64).rem_euclid(self.w as i64) as usize;
        let (xa, xb) = (xi(x0), xi(x0 + 1.0));
        let (ya, yb) = (y0 as usize, (y0 as usize + 1).min(self.h - 1));
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        let mut out = [0.0; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let top = p(xa, ya)[c] * (1.0 - tx) + p(xb, ya)[c] * tx;
            let bot = p(xa, yb)[c] * (1.0 - tx) + p(xb, yb)[c] * tx;
            *o = top * (1.0 - ty) + bot * ty;
        }
        out
    }

    /// Diffuse irradiance as 9 SH coefficients (the shader's basis and
    /// order), divided by π, with the environment turned by `yaw` radians.
    fn sh(&self, yaw: f32) -> [[f32; 4]; 9] {
        let (w, h, px) = (&self.small.0, &self.small.1, &self.small.2);
        let mut c = [[0.0f32; 4]; 9];
        let (s, co) = yaw.sin_cos();
        let dphi = std::f32::consts::TAU / *w as f32;
        let dtheta = std::f32::consts::PI / *h as f32;
        for y in 0..*h {
            let theta = (y as f32 + 0.5) * dtheta;
            let dw = theta.sin() * dtheta * dphi;
            for x in 0..*w {
                let phi = ((x as f32 + 0.5) / *w as f32 - 0.5) * std::f32::consts::TAU;
                let d = Vec3::new(theta.sin() * phi.sin(), theta.cos(), -theta.sin() * phi.cos());
                // Turn the environment: a pixel at d now lies at R·d.
                let d = Vec3::new(d.x * co + d.z * s, d.y, -d.x * s + d.z * co);
                let b = basis(d);
                let p = px[y * *w + x];
                for (k, bk) in b.iter().enumerate() {
                    for ch in 0..3 {
                        c[k][ch] += p[ch] * bk * dw;
                    }
                }
            }
        }
        // Convolve with the cosine lobe (A_l) and divide by π.
        for (k, ck) in c.iter_mut().enumerate() {
            let a = match k {
                0 => 1.0,
                1..=3 => 2.0 / 3.0,
                _ => 0.25,
            };
            for v in ck.iter_mut().take(3) {
                *v *= a;
            }
        }
        c
    }
}

/// Real SH basis up to l = 2 (normalisation constants included).
fn basis(n: Vec3) -> [f32; 9] {
    [
        0.282095,
        0.488603 * n.y,
        0.488603 * n.z,
        0.488603 * n.x,
        1.092548 * n.x * n.y,
        1.092548 * n.y * n.z,
        0.315392 * (3.0 * n.z * n.z - 1.0),
        1.092548 * n.x * n.z,
        0.546274 * (n.x * n.x - n.y * n.y),
    ]
}

// ---------------------------------------------------------------------------
// Rendering

fn gpu_device() -> Result<&'static (wgpu::Device, wgpu::Queue), String> {
    static DEV: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    DEV.get_or_init(|| {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).map_err(|e| format!("No GPU for rendering: {e}"))?;
        let limits = adapter.limits();
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() })).map_err(|e| format!("GPU device: {e}"))
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// The scene to spin: chunk meshes of the visible objects.
pub struct Scene {
    items: Vec<DrawItem>,
    lo: Vec3,
    hi: Vec3,
    /// Average voxel centre (world).
    centroid: Vec3,
    vpm: u32,
}

impl Scene {
    pub fn new(doc: &Document) -> Result<Scene, String> {
        let mut cache = crate::mesher::MeshCache::default();
        let mut items = Vec::new();
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        let (mut sum, mut count) = (glam::DVec3::ZERO, 0u64);
        for o in doc.objects.iter().filter(|o| o.visible && !o.vol.is_empty()) {
            cache.sync(o.id, &o.vol);
            let off = o.offset.as_dvec3() + glam::DVec3::splat(0.5);
            o.vol.for_each(|p, _| {
                sum += p.as_dvec3() + off;
                count += 1;
            });
            if let Some((a, b)) = o.world_bounds() {
                lo = lo.min(a);
                hi = hi.max(b);
            }
            for (k, e) in &cache.objects[&o.id].chunks {
                if e.faces.is_empty() {
                    continue;
                }
                items.push(DrawItem { key: items.len() as u64 + 1, generation: 1, faces: e.faces.clone(), origin: (o.offset + *k * crate::voxel::CS).as_vec3(), tint: [1.0; 4], extra: [0.0; 4] });
            }
        }
        if items.is_empty() {
            return Err("Nothing to render: the visible objects are empty".into());
        }
        let centroid = if count > 0 { (sum / count as f64).as_vec3() } else { (lo + hi).as_vec3() * 0.5 };
        Ok(Scene { items, lo: lo.as_vec3(), hi: hi.as_vec3(), centroid, vpm: doc.vpm })
    }
}

/// Camera of frame `i`, framed so the model fits all the way round.
fn camera_for(scene: &Scene, opts: &Options, aspect: f32, i: usize, n: usize) -> Camera {
    // The spin axis is vertical: only its X / Z come from the centre of
    // mass; the height stays mid-bounds so the framing is balanced.
    let mid = (scene.lo + scene.hi) * 0.5;
    let target = match opts.spin {
        Spin::Bounds => mid,
        Spin::CentreOfMass => Vec3::new(scene.centroid.x, mid.y, scene.centroid.z),
    };
    let pitch = opts.pitch.clamp(-89.0, 89.0).to_radians();
    let dir = if opts.clockwise { -1.0 } else { 1.0 };
    let yaw0 = opts.start_yaw.to_radians();
    let mut cam = Camera { target, yaw: yaw0, pitch, distance: 10.0, ortho: opts.ortho, fov: 30f32.to_radians() };
    let corners: Vec<Vec3> = (0..8).map(|k| Vec3::new(if k & 1 == 0 { scene.lo.x } else { scene.hi.x }, if k & 2 == 0 { scene.lo.y } else { scene.hi.y }, if k & 4 == 0 { scene.lo.z } else { scene.hi.z })).collect();
    let fits = |cam: &mut Camera, d: f32| {
        cam.distance = d;
        (0..48).all(|s| {
            cam.yaw = yaw0 + s as f32 / 48.0 * std::f32::consts::TAU;
            let vp = cam.view_proj(aspect);
            corners.iter().all(|c| {
                let p = vp * c.extend(1.0);
                p.w > 1e-4 && (p.xy() / p.w).abs().max_element() <= 0.86
            })
        })
    };
    let r = (scene.hi - scene.lo).length().max(1.0);
    let (mut a, mut b) = (r * 0.05, r * 60.0);
    for _ in 0..40 {
        let m = (a + b) * 0.5;
        if fits(&mut cam, m) { b = m } else { a = m }
    }
    cam.distance = b / opts.zoom.clamp(0.25, 8.0);
    cam.yaw = yaw0 + dir * i as f32 / n as f32 * std::f32::consts::TAU;
    cam
}

/// A frame as premultiplied sRGB RGBA bytes.
fn render_raw(gpu: &mut Gpu, scene: &Scene, opts: &Options, env: Option<&Env>, cam: &Camera) -> Result<Vec<u8>, String> {
    let (device, queue) = gpu_device()?;
    let [w, h] = opts.size;
    let aspect = w as f32 / h as f32;
    let mut globals = SceneFrame::globals(cam.view_proj(aspect), cam.eye(), [w, h], cam.ortho, if opts.edges { 1.0 } else { 0.0 }, scene.vpm, (1, 0.0), cam.distance);
    if let (true, Some(env)) = (opts.ibl(env), env) {
        globals.env = env.sh(env_yaw(opts, cam));
        globals.light = [1.0, 2f32.powf(opts.exposure), 1.0, 0.0];
    }
    let frame = SceneFrame { size_px: [w, h], globals, opaque: scene.items.clone(), ghosts: Vec::new(), lines: Vec::new(), lines_top: Vec::new(), tris: Vec::new(), grid: false, xray: false, clear: [0.0; 4] };
    let mut encoder = device.create_command_encoder(&Default::default());
    gpu.prepare_frame(device, queue, &mut encoder, &frame);
    let tex = gpu.resolved().ok_or("no frame")?;
    let row = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    encoder.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } }, extent);
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
    let data = slice.get_mapped_range().map_err(|e| format!("{e:?}"))?;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        px.extend_from_slice(&data[y * row as usize..y * row as usize + (w * 4) as usize]);
    }
    Ok(px)
}

/// How far the HDRI is turned for this camera: it follows the camera, so
/// the background holds still while the model turns.
fn env_yaw(opts: &Options, cam: &Camera) -> f32 {
    opts.hdri_rotation.to_radians() - cam.yaw
}

fn srgb_to_lin(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn lin_to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

fn aces(x: f32) -> f32 {
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// The finished frame (straight-alpha RGBA): the render over the
/// background, or alone with its alpha.
fn compose(raw: &[u8], opts: &Options, env: Option<&Env>, cam: &Camera) -> Vec<u8> {
    use rayon::prelude::*;
    let [w, h] = opts.size;
    let mut out = vec![0u8; raw.len()];
    let srgb: Vec<f32> = (0..=255u8).map(srgb_to_lin).collect();
    let inv = cam.view_proj(w as f32 / h as f32).inverse();
    let exposure = 2f32.powf(opts.exposure);
    let (ys, yc) = env_yaw(opts, cam).sin_cos();
    out.par_chunks_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            let p = &raw[i..i + 4];
            let a = p[3] as f32 / 255.0;
            let o = &mut row[x * 4..x * 4 + 4];
            let bg: Option<[f32; 3]> = match (opts.background, env) {
                (Background::Transparent, _) => None,
                (Background::Colour(c), _) => Some([srgb[c[0] as usize], srgb[c[1] as usize], srgb[c[2] as usize]]),
                (Background::Hdri, Some(env)) => {
                    let ndc = glam::Vec2::new((x as f32 + 0.5) / w as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / h as f32 * 2.0);
                    let a0 = inv * ndc.extend(0.0).extend(1.0);
                    let b0 = inv * ndc.extend(1.0).extend(1.0);
                    let d = (b0.xyz() / b0.w - a0.xyz() / a0.w).normalize();
                    // Into the environment's own frame (inverse of its turn).
                    let d = Vec3::new(d.x * yc - d.z * ys, d.y, d.x * ys + d.z * yc);
                    let r = env.sample(d);
                    Some([aces(r[0] * exposure), aces(r[1] * exposure), aces(r[2] * exposure)])
                }
                (Background::Hdri, None) => Some([0.0; 3]),
            };
            match bg {
                None => {
                    if a <= 0.0 {
                        o.copy_from_slice(&[0, 0, 0, 0]);
                    } else {
                        for c in 0..3 {
                            o[c] = lin_to_srgb(srgb[p[c] as usize] / a);
                        }
                        o[3] = p[3];
                    }
                }
                Some(b) => {
                    for c in 0..3 {
                        o[c] = lin_to_srgb(srgb[p[c] as usize] + b[c] * (1.0 - a));
                    }
                    o[3] = 255;
                }
            }
        }
    });
    out
}

/// One frame of the turnaround (for the preview).
pub fn still(scene: &Scene, opts: &Options, env: Option<&Env>, i: usize) -> Result<image::RgbaImage, String> {
    let (device, _) = gpu_device()?;
    let mut gpu = Gpu::new(device, wgpu::TextureFormat::Rgba8Unorm, 1);
    let cam = camera_for(scene, opts, opts.size[0] as f32 / opts.size[1] as f32, i, opts.frames());
    let raw = render_raw(&mut gpu, scene, opts, env, &cam)?;
    image::RgbaImage::from_raw(opts.size[0], opts.size[1], compose(&raw, opts, env, &cam)).ok_or("bad frame".into())
}

/// Progress of a render on the worker thread.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub cancel: AtomicBool,
    pub result: Mutex<Option<Result<String, String>>>,
}

/// Render the whole turnaround into `out` (.webm), reporting progress.
pub fn render(doc: &Document, opts: &Options, env: Option<&Env>, out: &Path, progress: &Progress) -> Result<String, String> {
    let alpha = opts.background == Background::Transparent;
    let [w, h] = opts.size;
    if w % 2 == 1 || h % 2 == 1 {
        return Err("The size must be even".into());
    }
    if opts.background == Background::Hdri && env.is_none() {
        return Err("Pick an HDRI file for the background".into());
    }
    let scene = Scene::new(doc)?;
    let (device, _) = gpu_device()?;
    let mut gpu = Gpu::new(device, wgpu::TextureFormat::Rgba8Unorm, 1);
    let n = opts.frames();
    progress.total.store(n, Ordering::Relaxed);
    let mut sink = match opts.format {
        Format::WebM => Sink::WebM(crate::webm::Encoder::new(w, h, opts.fps, opts.quality, alpha)?),
        Format::WebP => Sink::WebP(crate::webp::Encoder::new(w, h, opts.fps, opts.quality)?),
    };
    let aspect = w as f32 / h as f32;
    for i in 0..n {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let cam = camera_for(&scene, opts, aspect, i, n);
        let raw = render_raw(&mut gpu, &scene, opts, env, &cam)?;
        let px = compose(&raw, opts, env, &cam);
        match &mut sink {
            Sink::WebM(e) => e.push(&px)?,
            Sink::WebP(e) => e.push(&px)?,
        }
        progress.done.store(i + 1, Ordering::Relaxed);
    }
    let bytes = match sink {
        Sink::WebM(e) => e.finish(),
        Sink::WebP(e) => e.finish()?,
    };
    std::fs::write(out, &bytes).map_err(|e| format!("Couldn't write {}: {e}", out.display()))?;
    Ok(format!("Rendered {n} frames ({:.1} MB) to {}", bytes.len() as f64 / 1e6, out.display()))
}

/// Start a render on a worker thread.
pub fn spawn(doc: Document, opts: Options, env: Option<Arc<Env>>, out: PathBuf) -> Arc<Progress> {
    let p = Arc::new(Progress::default());
    let q = p.clone();
    std::thread::spawn(move || {
        let r = render(&doc, &opts, env.as_deref(), &out, &q);
        *q.result.lock().unwrap() = Some(r);
    });
    p
}

/// `--turnaround OUT.webm|OUT.webp FILE [--size WxH] [--seconds S] [--fps N]
/// [--quality Q] [--spin mass|bounds] [--zoom X] [--pitch DEG] [--yaw DEG] [--clockwise] [--ortho] [--edges]
/// [--hdri PATH] [--studio-light] [--rotation DEG] [--exposure STOPS]
/// [--background transparent|hdri|RRGGBB] [--still FRAME]` (a PNG of one
/// frame with --still).
pub fn run(args: &[String]) -> Result<String, String> {
    let out = PathBuf::from(args.first().ok_or("usage: mtzd-voxel --turnaround OUT.webm FILE [options]")?);
    let mut opts = Options::default();
    if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("webp")) {
        opts.format = Format::WebP;
    }
    let mut file = None;
    let mut still_frame = None;
    let mut k = 1;
    let val = |k: usize| args.get(k + 1).cloned().ok_or(format!("{} needs a value", args[k]));
    while k < args.len() {
        match args[k].as_str() {
            "--size" => {
                let v = val(k)?;
                let (a, b) = v.split_once('x').ok_or("--size WxH")?;
                opts.size = [a.parse().map_err(|_| "bad width")?, b.parse().map_err(|_| "bad height")?];
                k += 1;
            }
            "--seconds" => {
                opts.seconds = val(k)?.parse().map_err(|_| "bad seconds")?;
                k += 1;
            }
            "--fps" => {
                opts.fps = val(k)?.parse().map_err(|_| "bad fps")?;
                k += 1;
            }
            "--quality" => {
                opts.quality = val(k)?.parse().map_err(|_| "bad quality")?;
                k += 1;
            }
            "--pitch" => {
                opts.pitch = val(k)?.parse().map_err(|_| "bad pitch")?;
                k += 1;
            }
            "--zoom" => {
                opts.zoom = val(k)?.parse().map_err(|_| "bad zoom")?;
                k += 1;
            }
            "--yaw" => {
                opts.start_yaw = val(k)?.parse().map_err(|_| "bad yaw")?;
                k += 1;
            }
            "--rotation" => {
                opts.hdri_rotation = val(k)?.parse().map_err(|_| "bad rotation")?;
                k += 1;
            }
            "--exposure" => {
                opts.exposure = val(k)?.parse().map_err(|_| "bad exposure")?;
                k += 1;
            }
            "--hdri" => {
                opts.hdri = Some(val(k)?.into());
                k += 1;
            }
            "--still" => {
                still_frame = Some(val(k)?.parse::<usize>().map_err(|_| "bad frame")?);
                k += 1;
            }
            "--background" => {
                let v = val(k)?;
                opts.background = match v.as_str() {
                    "transparent" => Background::Transparent,
                    "hdri" => Background::Hdri,
                    hex => {
                        let c = crate::document::Rgba::from_hex(hex).ok_or("bad background colour")?;
                        let [r, g, b, _] = c.to_color32(1.0).to_array();
                        Background::Colour([r, g, b])
                    }
                };
                k += 1;
            }
            "--spin" => {
                opts.spin = match val(k)?.as_str() {
                    "mass" => Spin::CentreOfMass,
                    "bounds" => Spin::Bounds,
                    _ => return Err("--spin mass|bounds".into()),
                };
                k += 1;
            }
            "--clockwise" => opts.clockwise = true,
            "--ortho" => opts.ortho = true,
            "--edges" => opts.edges = true,
            "--studio-light" => opts.hdri_light = false,
            f => file = Some(PathBuf::from(f)),
        }
        k += 1;
    }
    let file = file.ok_or("no document given")?;
    let doc = crate::io::load(&file)?;
    let env = opts.hdri.as_deref().map(Env::load).transpose()?;
    if let Some(i) = still_frame {
        let scene = Scene::new(&doc)?;
        still(&scene, &opts, env.as_ref(), i)?.save(&out).map_err(|e| e.to_string())?;
        return Ok(format!("wrote {}", out.display()));
    }
    render(&doc, &opts, env.as_ref(), &out, &Progress::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spins_around_the_centre_of_mass() {
        // A 4×4×4 block with a long one-voxel arm along +X.
        let mut doc = Document::new(16);
        let c = crate::voxel::rgb(9, 9, 9);
        let v = &mut doc.objects[0].vol;
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    v.set(IVec3::new(x, y, z), c);
                }
            }
        }
        for x in 4..20 {
            v.set(IVec3::new(x, 0, 0), c);
        }
        let scene = Scene::new(&doc).unwrap();
        let mut o = Options { spin: Spin::Bounds, ..Default::default() };
        assert!((camera_for(&scene, &o, 1.0, 0, 10).target.x - 10.0).abs() < 1e-3);
        o.spin = Spin::CentreOfMass;
        let t = camera_for(&scene, &o, 1.0, 0, 10).target;
        // (64 · 2 + 16 · 12) / 80 = 4.
        assert!((t.x - 4.0).abs() < 1e-3, "{t}");
        assert!((t.y - 2.0).abs() < 1e-3, "height stays mid-bounds");
    }

    #[test]
    fn sh_of_a_uniform_sky_is_flat() {
        let small = vec![[1.0f32; 3]; 64 * 32];
        let env = Env { w: 64, h: 32, px: small.clone(), small: (64, 32, small) };
        let c = env.sh(0.3);
        // Irradiance / π of a uniform radiance 1 is 1 in every direction.
        let e = |n: Vec3| basis(n).iter().zip(&c).map(|(b, k)| b * k[0]).sum::<f32>();
        for n in [Vec3::Y, Vec3::X, -Vec3::Y, Vec3::new(0.6, 0.0, 0.8)] {
            assert!((e(n) - 1.0).abs() < 0.02, "{n} {}", e(n));
        }
    }

    #[test]
    fn sh_follows_a_bright_top() {
        // Bright upper hemisphere, dark lower: up-facing gets more light.
        let mut px = vec![[0.0f32; 3]; 64 * 32];
        for (i, p) in px.iter_mut().enumerate() {
            if i / 64 < 16 {
                *p = [2.0; 3];
            }
        }
        let env = Env { w: 64, h: 32, px: px.clone(), small: (64, 32, px) };
        let c = env.sh(0.0);
        let e = |n: Vec3| basis(n).iter().zip(&c).map(|(b, k)| b * k[0]).sum::<f32>();
        assert!(e(Vec3::Y) > 1.6 && e(-Vec3::Y) < 0.4, "{} {}", e(Vec3::Y), e(-Vec3::Y));
        assert!((e(Vec3::X) - 1.0).abs() < 0.1);
    }
}
