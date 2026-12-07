//! System clipboard for images (PNG) and file lists.
//!
//! On Wayland compositors with the data-control protocol (KDE, wlroots) this
//! uses `wl-clipboard-rs`; elsewhere the app keeps an in-process copy only.
#![allow(dead_code)] // shared toolkit with mtzdVector / mtzdRaster

#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::time::Duration;

pub const MIME_PNG: &str = "image/png";
pub const MIME_URI_LIST: &str = "text/uri-list";
const IMAGE_MIMES: [&str; 5] = ["image/png", "image/jpeg", "image/webp", "image/bmp", "image/gif"];

/// What a drop or paste carried.
pub enum ClipContent {
    Image(Vec<u8>),
    Files(Vec<std::path::PathBuf>),
}

/// The most useful offered type: images, then file lists.
pub fn choose_mime(offered: &[String]) -> Option<String> {
    for m in IMAGE_MIMES {
        if offered.iter().any(|o| o == m) {
            return Some(m.to_string());
        }
    }
    offered.iter().find(|o| o.as_str() == MIME_URI_LIST).cloned()
}

pub fn decode(mime: &str, bytes: Vec<u8>) -> Option<ClipContent> {
    if mime.starts_with("image/") {
        return Some(ClipContent::Image(bytes));
    }
    if mime == MIME_URI_LIST {
        let files = super::parse_uri_list(&String::from_utf8_lossy(&bytes));
        return (!files.is_empty()).then_some(ClipContent::Files(files));
    }
    None
}

pub struct SystemClipboard {
    available: bool,
}

impl SystemClipboard {
    pub fn unavailable() -> Self {
        SystemClipboard { available: false }
    }

    /// Check whether the compositor offers a data-control protocol.
    pub fn probe() -> Self {
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                use wl_clipboard_rs::paste::{ClipboardType, Error, Seat, get_mime_types};
                let ok = match get_mime_types(ClipboardType::Regular, Seat::Unspecified) {
                    Ok(_) | Err(Error::ClipboardEmpty) | Err(Error::NoMimeType) | Err(Error::NoSeats) => true,
                    Err(e) => {
                        eprintln!("mtzd-voxel: system clipboard unavailable ({e})");
                        false
                    }
                };
                return SystemClipboard { available: ok };
            }
        }
        SystemClipboard { available: false }
    }

    pub fn available(&self) -> bool {
        self.available
    }

    /// Put a PNG on the clipboard.
    pub fn set_png(&self, png: Vec<u8>) {
        #[cfg(target_os = "linux")]
        if self.available {
            use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};
            let src = vec![MimeSource { source: Source::Bytes(png.into_boxed_slice()), mime_type: MimeType::Specific(MIME_PNG.into()) }];
            if let Err(e) = Options::new().copy_multi(src) {
                eprintln!("mtzd-voxel: copy failed: {e}");
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = png;
    }

    /// Read the best representation currently on the clipboard.
    pub fn read(&self) -> Option<ClipContent> {
        #[cfg(target_os = "linux")]
        if self.available {
            use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents, get_mime_types};
            let offered: Vec<String> = get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?.into_iter().collect();
            let mime = choose_mime(&offered)?;
            let (tx, rx) = std::sync::mpsc::channel();
            let m = mime.clone();
            // Read on a helper thread so a stuck source app can't freeze the UI.
            std::thread::spawn(move || {
                let r = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Specific(&m)).ok().and_then(|(mut pipe, _)| {
                    let mut buf = Vec::new();
                    pipe.read_to_end(&mut buf).ok().map(|_| buf)
                });
                let _ = tx.send(r);
            });
            let bytes = rx.recv_timeout(Duration::from_millis(2000)).ok()??;
            return decode(&mime, bytes);
        }
        None
    }

    /// Image bytes on the clipboard (any format the image crate reads).
    pub fn get_png(&self) -> Option<Vec<u8>> {
        match self.read()? {
            ClipContent::Image(b) => Some(b),
            ClipContent::Files(f) => f.iter().find_map(|p| std::fs::read(p).ok().filter(|b| image::guess_format(b).is_ok())),
        }
    }
}
