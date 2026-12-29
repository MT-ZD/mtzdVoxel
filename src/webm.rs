//! WebM (VP9) video encoding, optionally with an alpha channel, for the
//! turnaround renders.
//!
//! libvpx is loaded at run time (it ships with the Flatpak runtime and most
//! Linux systems; on macOS Homebrew's libvpx), so there's no build-time
//! dependency. Alpha follows the WebM convention Chrome, Firefox and ffmpeg
//! use: a second VP9 stream of the alpha plane (as luma) stored as
//! BlockAdditional 1 of each block, with `AlphaMode` set on the track.
//!
//! Frames are 8-bit BT.601 limited range 4:2:0; the size must be even.

use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_ulong, c_void};

// libvpx ABI (vpx_encoder.h, VPX_ENCODER_ABI_VERSION 39: libvpx 1.14+).
const ENCODER_ABI: c_int = 39;
const CFG_SIZE: usize = 504;
const IMG_FMT_I420: c_int = 258;
const VPX_Q: u32 = 3;
const DL_GOOD_QUALITY: c_ulong = 1_000_000;
const EFLAG_FORCE_KF: c_long = 1;
const FRAME_IS_KEY: u32 = 1;
const CX_FRAME_PKT: u32 = 0;
// Controls (vp8cx.h).
const SET_CPUUSED: c_int = 13;
const SET_ENABLEAUTOALTREF: c_int = 14;
const SET_CQ_LEVEL: c_int = 25;
const SET_TILE_COLUMNS: c_int = 33;
const SET_ROW_MT: c_int = 55;
// vpx_codec_enc_cfg_t field offsets.
const OFF_THREADS: usize = 4;
const OFF_W: usize = 12;
const OFF_H: usize = 16;
const OFF_TIMEBASE: usize = 28;
const OFF_PASS: usize = 40;
const OFF_LAG: usize = 44;
const OFF_END_USAGE: usize = 72;
const OFF_MIN_Q: usize = 116;
const OFF_MAX_Q: usize = 120;
const OFF_KF_MODE: usize = 160;
const OFF_KF_MAX: usize = 168;

type Iface = *const c_void;

struct Lib {
    _handle: *mut c_void,
    vp9_cx: unsafe extern "C" fn() -> Iface,
    config_default: unsafe extern "C" fn(Iface, *mut u8, c_uint) -> c_int,
    init_ver: unsafe extern "C" fn(*mut u8, Iface, *const u8, c_long, c_int) -> c_int,
    control: unsafe extern "C" fn(*mut u8, c_int, ...) -> c_int,
    img_wrap: unsafe extern "C" fn(*mut u8, c_int, c_uint, c_uint, c_uint, *mut u8) -> *mut u8,
    encode: unsafe extern "C" fn(*mut u8, *const u8, i64, c_ulong, c_long, c_ulong) -> c_int,
    get_cx_data: unsafe extern "C" fn(*mut u8, *mut *const c_void) -> *const u8,
    destroy: unsafe extern "C" fn(*mut u8) -> c_int,
    error_detail: unsafe extern "C" fn(*const u8) -> *const c_char,
    err_to_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

#[cfg(unix)]
fn load() -> Result<Lib, String> {
    let names: &[&str] = if cfg!(target_os = "macos") {
        &["libvpx.dylib", "/opt/homebrew/lib/libvpx.dylib", "/usr/local/lib/libvpx.dylib"]
    } else {
        &["libvpx.so.12", "libvpx.so.11", "libvpx.so.9", "libvpx.so"]
    };
    let handle = names
        .iter()
        .find_map(|n| {
            let c = std::ffi::CString::new(*n).ok()?;
            let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            (!h.is_null()).then_some(h)
        })
        .ok_or("WebM export needs libvpx, which wasn't found (install libvpx or ffmpeg)")?;
    let sym = |name: &str| -> Result<*mut c_void, String> {
        let c = std::ffi::CString::new(name).unwrap();
        let p = unsafe { libc::dlsym(handle, c.as_ptr()) };
        if p.is_null() { Err(format!("libvpx is missing {name}")) } else { Ok(p) }
    };
    unsafe {
        Ok(Lib {
            vp9_cx: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> Iface>(sym("vpx_codec_vp9_cx")?),
            config_default: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Iface, *mut u8, c_uint) -> c_int>(sym("vpx_codec_enc_config_default")?),
            init_ver: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8, Iface, *const u8, c_long, c_int) -> c_int>(sym("vpx_codec_enc_init_ver")?),
            control: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8, c_int, ...) -> c_int>(sym("vpx_codec_control_")?),
            img_wrap: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8, c_int, c_uint, c_uint, c_uint, *mut u8) -> *mut u8>(sym("vpx_img_wrap")?),
            encode: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8, *const u8, i64, c_ulong, c_long, c_ulong) -> c_int>(sym("vpx_codec_encode")?),
            get_cx_data: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8, *mut *const c_void) -> *const u8>(sym("vpx_codec_get_cx_data")?),
            destroy: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8) -> c_int>(sym("vpx_codec_destroy")?),
            error_detail: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const u8) -> *const c_char>(sym("vpx_codec_error_detail")?),
            err_to_string: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(c_int) -> *const c_char>(sym("vpx_codec_err_to_string")?),
            _handle: handle,
        })
    }
}

#[cfg(not(unix))]
fn load() -> Result<Lib, String> {
    Err("WebM export isn't available on this system yet".into())
}

/// Whether WebM encoding is available (libvpx found).
pub fn available() -> Result<(), String> {
    load().map(|_| ())
}

/// One libvpx VP9 encoder.
struct Vp9 {
    ctx: Box<[u64; 16]>,
    img: Box<[u64; 32]>,
    w: u32,
    h: u32,
}

fn put_u32(cfg: &mut [u8], off: usize, v: u32) {
    cfg[off..off + 4].copy_from_slice(&v.to_ne_bytes());
}

impl Vp9 {
    fn new(lib: &Lib, w: u32, h: u32, fps: u32, cq: u32, kf_max: u32) -> Result<Vp9, String> {
        let mut cfg = vec![0u64; CFG_SIZE / 8 + 8];
        let cfg_bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut cfg[..]);
        unsafe {
            let iface = (lib.vp9_cx)();
            let e = (lib.config_default)(iface, cfg_bytes.as_mut_ptr(), 0);
            if e != 0 {
                return Err(format!("VP9 setup failed: {}", err(lib, e)));
            }
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16) as u32;
            put_u32(cfg_bytes, OFF_THREADS, threads);
            put_u32(cfg_bytes, OFF_W, w);
            put_u32(cfg_bytes, OFF_H, h);
            put_u32(cfg_bytes, OFF_TIMEBASE, 1);
            put_u32(cfg_bytes, OFF_TIMEBASE + 4, fps);
            put_u32(cfg_bytes, OFF_PASS, 0);
            // No look-ahead: one packet out per frame in, so colour and
            // alpha frames pair up.
            put_u32(cfg_bytes, OFF_LAG, 0);
            put_u32(cfg_bytes, OFF_END_USAGE, VPX_Q);
            put_u32(cfg_bytes, OFF_MIN_Q, 0);
            put_u32(cfg_bytes, OFF_MAX_Q, 63);
            put_u32(cfg_bytes, OFF_KF_MODE, 1);
            put_u32(cfg_bytes, OFF_KF_MAX, kf_max);
            let mut v = Vp9 { ctx: Box::new([0; 16]), img: Box::new([0; 32]), w, h };
            let ctx = v.ctx.as_mut_ptr() as *mut u8;
            let e = (lib.init_ver)(ctx, iface, cfg_bytes.as_ptr(), 0, ENCODER_ABI);
            if e != 0 {
                return Err(format!("VP9 encoder failed to start: {} (libvpx 1.14 or newer is needed)", err(lib, e)));
            }
            (lib.control)(ctx, SET_CPUUSED, 4 as c_int);
            (lib.control)(ctx, SET_CQ_LEVEL, cq as c_int);
            (lib.control)(ctx, SET_ROW_MT, 1 as c_int);
            (lib.control)(ctx, SET_TILE_COLUMNS, (w / 512).max(1).ilog2().min(4) as c_int);
            (lib.control)(ctx, SET_ENABLEAUTOALTREF, 0 as c_int);
            Ok(v)
        }
    }

    /// Encode one I420 frame (`planes` = Y, U, V tightly packed); returns
    /// the packet and whether it's a keyframe.
    fn encode(&mut self, lib: &Lib, yuv: &mut [u8], pts: i64, force_key: bool) -> Result<(Vec<u8>, bool), String> {
        let ctx = self.ctx.as_mut_ptr() as *mut u8;
        unsafe {
            let img = (lib.img_wrap)(self.img.as_mut_ptr() as *mut u8, IMG_FMT_I420, self.w, self.h, 1, yuv.as_mut_ptr());
            if img.is_null() {
                return Err("VP9: couldn't wrap the frame".into());
            }
            let e = (lib.encode)(ctx, img, pts, 1, if force_key { EFLAG_FORCE_KF } else { 0 }, DL_GOOD_QUALITY);
            if e != 0 {
                return Err(format!("VP9 encoding failed: {}", detail(lib, ctx, e)));
            }
            let mut out = Vec::new();
            let mut key = false;
            let mut iter: *const c_void = std::ptr::null();
            loop {
                let pkt = (lib.get_cx_data)(ctx, &mut iter);
                if pkt.is_null() {
                    break;
                }
                let kind = *(pkt as *const u32);
                if kind != CX_FRAME_PKT {
                    continue;
                }
                let buf = *(pkt.add(8) as *const *const u8);
                let sz = *(pkt.add(16) as *const usize);
                let flags = *(pkt.add(40) as *const u32);
                out.extend_from_slice(std::slice::from_raw_parts(buf, sz));
                key |= flags & FRAME_IS_KEY != 0;
            }
            Ok((out, key))
        }
    }

    fn close(&mut self, lib: &Lib) {
        unsafe {
            (lib.destroy)(self.ctx.as_mut_ptr() as *mut u8);
        }
    }
}

fn err(lib: &Lib, e: c_int) -> String {
    unsafe { CStr::from_ptr((lib.err_to_string)(e)).to_string_lossy().into_owned() }
}

fn detail(lib: &Lib, ctx: *const u8, e: c_int) -> String {
    let d = unsafe { (lib.error_detail)(ctx) };
    if d.is_null() { err(lib, e) } else { format!("{} ({})", err(lib, e), unsafe { CStr::from_ptr(d).to_string_lossy() }) }
}

/// A WebM being encoded frame by frame.
pub struct Encoder {
    lib: Lib,
    colour: Vp9,
    alpha: Option<Vp9>,
    w: u32,
    h: u32,
    fps: u32,
    frames: Vec<Packet>,
    yuv: Vec<u8>,
    ayuv: Vec<u8>,
}

struct Packet {
    key: bool,
    data: Vec<u8>,
    alpha: Option<Vec<u8>>,
}

impl Encoder {
    /// `quality` 1..=100 (higher is better and bigger). `alpha` keeps the
    /// frames' transparency.
    pub fn new(w: u32, h: u32, fps: u32, quality: u8, alpha: bool) -> Result<Encoder, String> {
        if w == 0 || h == 0 || w % 2 == 1 || h % 2 == 1 {
            return Err(format!("The video size must be even, not {w}×{h}"));
        }
        let lib = load()?;
        // quality 1..100 -> constant quality level 60..4.
        let cq = 60 - (quality.clamp(1, 100) as u32 - 1) * 56 / 99;
        let colour = Vp9::new(&lib, w, h, fps, cq, fps * 4)?;
        // Alpha compresses easily; keep it a little sharper.
        let alpha = if alpha { Some(Vp9::new(&lib, w, h, fps, cq.saturating_sub(6).max(2), 9999)?) } else { None };
        let n = (w * h + 2 * (w / 2) * (h / 2)) as usize;
        Ok(Encoder { lib, colour, alpha, w, h, fps, frames: Vec::new(), yuv: vec![0; n], ayuv: vec![128; n] })
    }

    /// Add a frame: RGBA with straight (not premultiplied) alpha.
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        let (w, h) = (self.w as usize, self.h as usize);
        if rgba.len() != w * h * 4 {
            return Err("Frame size doesn't match the video".into());
        }
        rgba_to_i420(rgba, w, h, &mut self.yuv);
        let pts = self.frames.len() as i64;
        let (data, key) = self.colour.encode(&self.lib, &mut self.yuv, pts, false)?;
        let alpha = match &mut self.alpha {
            Some(a) => {
                for (i, px) in rgba.chunks_exact(4).enumerate() {
                    self.ayuv[i] = px[3];
                }
                Some(a.encode(&self.lib, &mut self.ayuv, pts, key)?.0)
            }
            None => None,
        };
        self.frames.push(Packet { key, data, alpha });
        Ok(())
    }

    /// The finished file.
    pub fn finish(mut self) -> Vec<u8> {
        self.colour.close(&self.lib);
        if let Some(a) = &mut self.alpha {
            a.close(&self.lib);
        }
        mux(self.w, self.h, self.fps, self.alpha.is_some(), &self.frames)
    }
}

/// BT.601 limited-range 4:2:0. Chroma is averaged weighted by alpha, so
/// transparent pixels don't darken the edges of what's visible.
fn rgba_to_i420(rgba: &[u8], w: usize, h: usize, out: &mut [u8]) {
    let (ys, rest) = out.split_at_mut(w * h);
    let (us, vs) = rest.split_at_mut((w / 2) * (h / 2));
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
        ys[i] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
    }
    for cy in 0..h / 2 {
        for cx in 0..w / 2 {
            let (mut r, mut g, mut b, mut wsum) = (0i32, 0i32, 0i32, 0i32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = &rgba[((cy * 2 + dy) * w + cx * 2 + dx) * 4..][..4];
                let a = p[3] as i32 + 1;
                r += p[0] as i32 * a;
                g += p[1] as i32 * a;
                b += p[2] as i32 * a;
                wsum += a;
            }
            let (r, g, b) = (r / wsum, g / wsum, b / wsum);
            us[cy * (w / 2) + cx] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            vs[cy * (w / 2) + cx] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
        }
    }
}

// --- Minimal EBML / Matroska writer ---

fn el(out: &mut Vec<u8>, id: u32, body: &[u8]) {
    let id_bytes = id.to_be_bytes();
    let skip = id_bytes.iter().position(|&b| b != 0).unwrap_or(3);
    out.extend_from_slice(&id_bytes[skip..]);
    let len = body.len() as u64;
    let n = (1..=8).find(|&n| len < (1u64 << (7 * n)) - 1).unwrap_or(8);
    let marked = len | (1u64 << (7 * n));
    out.extend_from_slice(&marked.to_be_bytes()[8 - n..]);
    out.extend_from_slice(body);
}

fn el_uint(out: &mut Vec<u8>, id: u32, v: u64) {
    let b = v.to_be_bytes();
    let skip = b.iter().position(|&x| x != 0).unwrap_or(7);
    el(out, id, &b[skip..]);
}

fn el_int(out: &mut Vec<u8>, id: u32, v: i64) {
    let b = v.to_be_bytes();
    // Shortest two's complement form.
    let mut skip = 0;
    while skip < 7 && ((b[skip] == 0 && b[skip + 1] & 0x80 == 0) || (b[skip] == 0xFF && b[skip + 1] & 0x80 != 0)) {
        skip += 1;
    }
    el(out, id, &b[skip..]);
}

fn el_float(out: &mut Vec<u8>, id: u32, v: f64) {
    el(out, id, &v.to_be_bytes());
}

fn el_str(out: &mut Vec<u8>, id: u32, s: &str) {
    el(out, id, s.as_bytes());
}

/// Longest stretch of a cluster (ms), well within the int16 block offset.
const CLUSTER_MS: u64 = 5000;

fn mux(w: u32, h: u32, fps: u32, alpha: bool, frames: &[Packet]) -> Vec<u8> {
    let ts = |i: usize| (i as f64 * 1000.0 / fps as f64).round() as u64;
    let mut out = Vec::new();
    let mut ebml = Vec::new();
    el_uint(&mut ebml, 0x4286, 1); // EBMLVersion
    el_uint(&mut ebml, 0x42F7, 1); // EBMLReadVersion
    el_uint(&mut ebml, 0x42F2, 4); // EBMLMaxIDLength
    el_uint(&mut ebml, 0x42F3, 8); // EBMLMaxSizeLength
    el_str(&mut ebml, 0x4282, "webm"); // DocType
    el_uint(&mut ebml, 0x4287, 4); // DocTypeVersion
    el_uint(&mut ebml, 0x4285, 2); // DocTypeReadVersion
    el(&mut out, 0x1A45DFA3, &ebml);

    let mut seg = Vec::new();
    let mut info = Vec::new();
    el_uint(&mut info, 0x2AD7B1, 1_000_000); // TimestampScale (ms)
    el_str(&mut info, 0x4D80, "mtzdVoxel"); // MuxingApp
    el_str(&mut info, 0x5741, "mtzdVoxel"); // WritingApp
    el_float(&mut info, 0x4489, frames.len() as f64 * 1000.0 / fps as f64); // Duration
    el(&mut seg, 0x1549A966, &info);

    let mut video = Vec::new();
    el_uint(&mut video, 0xB0, w as u64); // PixelWidth
    el_uint(&mut video, 0xBA, h as u64); // PixelHeight
    if alpha {
        el_uint(&mut video, 0x53C0, 1); // AlphaMode
    }
    let mut track = Vec::new();
    el_uint(&mut track, 0xD7, 1); // TrackNumber
    el_uint(&mut track, 0x73C5, 1); // TrackUID
    el_uint(&mut track, 0x83, 1); // TrackType: video
    el_uint(&mut track, 0x9C, 0); // FlagLacing
    el_str(&mut track, 0x86, "V_VP9"); // CodecID
    el_uint(&mut track, 0x23E383, (1e9 / fps as f64).round() as u64); // DefaultDuration (ns)
    el(&mut track, 0xE0, &video);
    let mut tracks = Vec::new();
    el(&mut tracks, 0xAE, &track);
    el(&mut seg, 0x1654AE6B, &tracks);

    let mut cluster: Vec<u8> = Vec::new();
    let mut cluster_ts = 0u64;
    for (i, p) in frames.iter().enumerate() {
        let t = ts(i);
        if i == 0 || p.key || t.saturating_sub(cluster_ts) >= CLUSTER_MS {
            if i > 0 {
                el(&mut seg, 0x1F43B675, &cluster);
            }
            cluster.clear();
            cluster_ts = t;
            el_uint(&mut cluster, 0xE7, t); // Cluster Timestamp
        }
        let rel = (t as i64 - cluster_ts as i64) as i16;
        let mut block = vec![0x81];
        block.extend_from_slice(&rel.to_be_bytes());
        match &p.alpha {
            None => {
                block.push(if p.key { 0x80 } else { 0x00 });
                block.extend_from_slice(&p.data);
                el(&mut cluster, 0xA3, &block); // SimpleBlock
            }
            Some(a) => {
                // BlockGroup: Block + BlockAdditions (alpha) + ReferenceBlock
                // for inter frames.
                block.push(0x00);
                block.extend_from_slice(&p.data);
                let mut group = Vec::new();
                el(&mut group, 0xA1, &block);
                let mut more = Vec::new();
                el_uint(&mut more, 0xEE, 1); // BlockAddID
                el(&mut more, 0xA5, a); // BlockAdditional
                let mut adds = Vec::new();
                el(&mut adds, 0xA6, &more); // BlockMore
                el(&mut group, 0x75A1, &adds); // BlockAdditions
                if !p.key {
                    el_int(&mut group, 0xFB, -((t - ts(i - 1)) as i64)); // ReferenceBlock
                }
                el(&mut cluster, 0xA0, &group);
            }
        }
    }
    if !frames.is_empty() {
        el(&mut seg, 0x1F43B675, &cluster);
    }
    el(&mut out, 0x18538067, &seg);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_ints_are_shortest() {
        let mut v = Vec::new();
        el_int(&mut v, 0xFB, -33);
        assert_eq!(v, vec![0xFB, 0x81, 0xDF]);
        v.clear();
        el_int(&mut v, 0xFB, -200);
        assert_eq!(v, vec![0xFB, 0x82, 0xFF, 0x38]);
    }

    #[test]
    fn encodes_with_alpha() {
        if available().is_err() {
            return;
        }
        let (w, h) = (64, 48);
        let mut e = Encoder::new(w, h, 30, 60, true).unwrap();
        for f in 0..10 {
            let mut px = vec![0u8; (w * h * 4) as usize];
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                let x = i as u32 % w;
                p.copy_from_slice(&[200, (f * 20) as u8, 40, if x < w / 2 { 255 } else { 0 }]);
            }
            e.push(&px).unwrap();
        }
        let out = e.finish();
        assert!(out.len() > 200);
        assert_eq!(&out[..4], &[0x1A, 0x45, 0xDF, 0xA3]);
        assert!(out.windows(2).any(|w| w == [0x53, 0xC0]), "AlphaMode");
        if let Ok(p) = std::env::var("MTZD_WEBM_OUT") {
            std::fs::write(p, &out).unwrap();
        }
    }
}
