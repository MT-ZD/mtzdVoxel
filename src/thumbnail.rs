//! `--thumbnail IN OUT [SIZE]`: a PNG preview of a document for file
//! managers, scaled from the preview saved inside it (no window, no GPU, no
//! user data written). `-` reads the document from stdin / writes the PNG
//! to stdout, so sandboxed builds need no access to the file's location.

use std::io::{Read, Write};

const TIMEOUT_SECS: u64 = 15;
const MAX_INPUT: u64 = 1 << 30;

pub fn render(data: &[u8], size: u32) -> Result<Vec<u8>, String> {
    let size = size.clamp(16, 2048);
    let png = crate::io::read_preview_bytes(data).ok_or("no preview in this document")?;
    let img = image::load_from_memory(&png).map_err(|e| e.to_string())?;
    let img = if img.width().max(img.height()) > size { img.thumbnail(size, size) } else { img };
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let (input, output) = match args {
        [i, o, ..] => (i.as_str(), o.as_str()),
        _ => return Err("usage: mtzd-voxel --thumbnail INPUT|- OUTPUT.png|- [SIZE]".into()),
    };
    let size = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(256);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(TIMEOUT_SECS));
        eprintln!("thumbnail: timed out");
        std::process::exit(3);
    });
    let data = if input == "-" {
        let mut v = Vec::new();
        std::io::stdin().take(MAX_INPUT).read_to_end(&mut v).map_err(|e| e.to_string())?;
        v
    } else {
        std::fs::read(input).map_err(|e| e.to_string())?
    };
    let png = render(&data, size)?;
    if output == "-" {
        std::io::stdout().write_all(&png).map_err(|e| e.to_string())
    } else {
        std::fs::write(output, png).map_err(|e| e.to_string())
    }
}
