//! Animated WebP encoding (lossy or lossless, with alpha) through libwebp's
//! WebPAnimEncoder, loaded at run time like libvpx in `webm`.

use std::ffi::{CStr, c_char, c_float, c_int, c_void};

// ABI versions (encode.h / mux.h, libwebp 1.x).
const ENCODER_ABI: c_int = 0x210;
const MUX_ABI: c_int = 0x109;
// Struct sizes and field offsets (libwebp 1.x).
const CONFIG_SIZE: usize = 116;
const PICTURE_SIZE: usize = 256;
const ANIM_OPTS_SIZE: usize = 44;
const CFG_LOSSLESS: usize = 0;
const CFG_METHOD: usize = 8;
const CFG_ALPHA_QUALITY: usize = 56;
const CFG_THREAD_LEVEL: usize = 84;
const PIC_USE_ARGB: usize = 0;
const PIC_WIDTH: usize = 8;
const PIC_HEIGHT: usize = 12;
const OPT_BGCOLOR: usize = 0;
const OPT_LOOP: usize = 4;
const OPT_ALLOW_MIXED: usize = 20;

struct Lib {
    _handles: [*mut c_void; 2],
    config_init: unsafe extern "C" fn(*mut u8, c_int, c_float, c_int) -> c_int,
    validate: unsafe extern "C" fn(*const u8) -> c_int,
    picture_init: unsafe extern "C" fn(*mut u8, c_int) -> c_int,
    import_rgba: unsafe extern "C" fn(*mut u8, *const u8, c_int) -> c_int,
    picture_free: unsafe extern "C" fn(*mut u8),
    free: unsafe extern "C" fn(*mut c_void),
    opts_init: unsafe extern "C" fn(*mut u8, c_int) -> c_int,
    anim_new: unsafe extern "C" fn(c_int, c_int, *const u8, c_int) -> *mut c_void,
    anim_add: unsafe extern "C" fn(*mut c_void, *mut u8, c_int, *const u8) -> c_int,
    anim_assemble: unsafe extern "C" fn(*mut c_void, *mut u8) -> c_int,
    anim_error: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    anim_delete: unsafe extern "C" fn(*mut c_void),
}

#[cfg(unix)]
fn open(names: &[&str]) -> Option<*mut c_void> {
    names.iter().find_map(|n| {
        let c = std::ffi::CString::new(*n).ok()?;
        let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        (!h.is_null()).then_some(h)
    })
}

#[cfg(unix)]
fn load() -> Result<Lib, String> {
    let mac = cfg!(target_os = "macos");
    let missing = "Animated WebP needs libwebp, which wasn't found (install libwebp)";
    let webp = open(if mac { &["libwebp.dylib", "/opt/homebrew/lib/libwebp.dylib", "/usr/local/lib/libwebp.dylib"] } else { &["libwebp.so.7", "libwebp.so"] }).ok_or(missing)?;
    let mux = open(if mac { &["libwebpmux.dylib", "/opt/homebrew/lib/libwebpmux.dylib", "/usr/local/lib/libwebpmux.dylib"] } else { &["libwebpmux.so.3", "libwebpmux.so"] }).ok_or(missing)?;
    let sym = |h: *mut c_void, name: &str| -> Result<*mut c_void, String> {
        let c = std::ffi::CString::new(name).unwrap();
        let p = unsafe { libc::dlsym(h, c.as_ptr()) };
        if p.is_null() { Err(format!("libwebp is missing {name}")) } else { Ok(p) }
    };
    macro_rules! f {
        ($h:expr, $name:literal, $t:ty) => {
            unsafe { std::mem::transmute::<*mut c_void, $t>(sym($h, $name)?) }
        };
    }
    Ok(Lib {
        config_init: f!(webp, "WebPConfigInitInternal", unsafe extern "C" fn(*mut u8, c_int, c_float, c_int) -> c_int),
        validate: f!(webp, "WebPValidateConfig", unsafe extern "C" fn(*const u8) -> c_int),
        picture_init: f!(webp, "WebPPictureInitInternal", unsafe extern "C" fn(*mut u8, c_int) -> c_int),
        import_rgba: f!(webp, "WebPPictureImportRGBA", unsafe extern "C" fn(*mut u8, *const u8, c_int) -> c_int),
        picture_free: f!(webp, "WebPPictureFree", unsafe extern "C" fn(*mut u8)),
        free: f!(webp, "WebPFree", unsafe extern "C" fn(*mut c_void)),
        opts_init: f!(mux, "WebPAnimEncoderOptionsInitInternal", unsafe extern "C" fn(*mut u8, c_int) -> c_int),
        anim_new: f!(mux, "WebPAnimEncoderNewInternal", unsafe extern "C" fn(c_int, c_int, *const u8, c_int) -> *mut c_void),
        anim_add: f!(mux, "WebPAnimEncoderAdd", unsafe extern "C" fn(*mut c_void, *mut u8, c_int, *const u8) -> c_int),
        anim_assemble: f!(mux, "WebPAnimEncoderAssemble", unsafe extern "C" fn(*mut c_void, *mut u8) -> c_int),
        anim_error: f!(mux, "WebPAnimEncoderGetError", unsafe extern "C" fn(*mut c_void) -> *const c_char),
        anim_delete: f!(mux, "WebPAnimEncoderDelete", unsafe extern "C" fn(*mut c_void)),
        _handles: [webp, mux],
    })
}

#[cfg(not(unix))]
fn load() -> Result<Lib, String> {
    Err("Animated WebP isn't available on this system yet".into())
}

pub fn available() -> Result<(), String> {
    load().map(|_| ())
}

fn put<T: bytemuck::Pod>(buf: &mut [u8], off: usize, v: T) {
    buf[off..off + std::mem::size_of::<T>()].copy_from_slice(bytemuck::bytes_of(&v));
}

/// An animated WebP being encoded frame by frame.
pub struct Encoder {
    lib: Lib,
    enc: *mut c_void,
    config: Vec<u64>,
    w: u32,
    h: u32,
    fps: u32,
    frames: usize,
}

impl Encoder {
    /// `quality` 1..=100; 100 is lossless. The animation loops forever.
    pub fn new(w: u32, h: u32, fps: u32, quality: u8) -> Result<Encoder, String> {
        let lib = load()?;
        let mut opts = vec![0u64; ANIM_OPTS_SIZE / 8 + 2];
        let mut config = vec![0u64; CONFIG_SIZE / 8 + 2];
        unsafe {
            let ob: &mut [u8] = bytemuck::cast_slice_mut(&mut opts[..]);
            if (lib.opts_init)(ob.as_mut_ptr(), MUX_ABI) == 0 {
                return Err("libwebp's animation encoder is too old or too new".into());
            }
            // Transparent canvas (players may show it around cropped frames).
            put(ob, OPT_BGCOLOR, 0u32);
            put(ob, OPT_LOOP, 0i32);
            put(ob, OPT_ALLOW_MIXED, 0i32);
            let enc = (lib.anim_new)(w as c_int, h as c_int, ob.as_ptr(), MUX_ABI);
            if enc.is_null() {
                return Err("Couldn't start the WebP encoder".into());
            }
            let cb: &mut [u8] = bytemuck::cast_slice_mut(&mut config[..]);
            let lossless = quality >= 100;
            let q = if lossless { 75.0 } else { quality.clamp(1, 99) as f32 };
            if (lib.config_init)(cb.as_mut_ptr(), 0, q, ENCODER_ABI) == 0 {
                (lib.anim_delete)(enc);
                return Err("libwebp's encoder is too old or too new".into());
            }
            put(cb, CFG_LOSSLESS, lossless as i32);
            put(cb, CFG_METHOD, 4i32);
            put(cb, CFG_ALPHA_QUALITY, 100i32);
            put(cb, CFG_THREAD_LEVEL, 1i32);
            if (lib.validate)(cb.as_ptr()) == 0 {
                (lib.anim_delete)(enc);
                return Err("Bad WebP settings".into());
            }
            Ok(Encoder { lib, enc, config, w, h, fps, frames: 0 })
        }
    }

    fn timestamp(&self, i: usize) -> c_int {
        (i as f64 * 1000.0 / self.fps as f64).round() as c_int
    }

    fn error(&self) -> String {
        unsafe {
            let e = (self.lib.anim_error)(self.enc);
            if e.is_null() { "WebP encoding failed".into() } else { format!("WebP encoding failed: {}", CStr::from_ptr(e).to_string_lossy()) }
        }
    }

    /// Add a frame: RGBA with straight alpha.
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() != (self.w * self.h * 4) as usize {
            return Err("Frame size doesn't match the animation".into());
        }
        let mut pic = vec![0u64; PICTURE_SIZE / 8 + 2];
        let pb: &mut [u8] = bytemuck::cast_slice_mut(&mut pic[..]);
        unsafe {
            if (self.lib.picture_init)(pb.as_mut_ptr(), ENCODER_ABI) == 0 {
                return Err("libwebp's encoder is too old or too new".into());
            }
            put(pb, PIC_USE_ARGB, 1i32);
            put(pb, PIC_WIDTH, self.w as i32);
            put(pb, PIC_HEIGHT, self.h as i32);
            if (self.lib.import_rgba)(pb.as_mut_ptr(), rgba.as_ptr(), (self.w * 4) as c_int) == 0 {
                (self.lib.picture_free)(pb.as_mut_ptr());
                return Err("WebP: out of memory".into());
            }
            let cb: &[u8] = bytemuck::cast_slice(&self.config[..]);
            let ok = (self.lib.anim_add)(self.enc, pb.as_mut_ptr(), self.timestamp(self.frames), cb.as_ptr());
            (self.lib.picture_free)(pb.as_mut_ptr());
            if ok == 0 {
                return Err(self.error());
            }
        }
        self.frames += 1;
        Ok(())
    }

    /// The finished file.
    pub fn finish(self) -> Result<Vec<u8>, String> {
        unsafe {
            // The last frame's duration comes from the closing timestamp.
            if (self.lib.anim_add)(self.enc, std::ptr::null_mut(), self.timestamp(self.frames), std::ptr::null()) == 0 {
                return Err(self.error());
            }
            let mut data = [0u64; 2];
            let db: &mut [u8] = bytemuck::cast_slice_mut(&mut data[..]);
            if (self.lib.anim_assemble)(self.enc, db.as_mut_ptr()) == 0 {
                return Err(self.error());
            }
            let (ptr, len) = (data[0] as *mut u8, data[1] as usize);
            let out = std::slice::from_raw_parts(ptr, len).to_vec();
            (self.lib.free)(ptr as *mut c_void);
            Ok(out)
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { (self.lib.anim_delete)(self.enc) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_an_animation_with_alpha() {
        if available().is_err() {
            return;
        }
        let (w, h) = (40, 30);
        let mut e = Encoder::new(w, h, 20, 80).unwrap();
        for f in 0..6u8 {
            let mut px = vec![0u8; (w * h * 4) as usize];
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                // A checker of opaque and clear pixels (not croppable away).
                let (x, y) = (i as u32 % w, i as u32 / w);
                p.copy_from_slice(&[f * 40, 100, 200, if (x / 4 + y / 4) % 2 == 0 { 255 } else { 0 }]);
            }
            e.push(&px).unwrap();
        }
        let out = e.finish().unwrap();
        assert_eq!(&out[..4], b"RIFF");
        assert_eq!(&out[8..12], b"WEBP");
        assert!(out.windows(4).any(|w| w == b"ANIM") && out.windows(4).any(|w| w == b"ANMF"));
        assert!(out.windows(4).any(|w| w == b"ALPH"), "alpha kept");
        assert!(out[20] & 0x10 != 0, "alpha flag");
        if let Ok(p) = std::env::var("MTZD_WEBP_OUT") {
            std::fs::write(p, &out).unwrap();
        }
    }
}
