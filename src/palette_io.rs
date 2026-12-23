//! Palettes: built-in presets, reading and writing palette files (GIMP
//! `.gpl`, Lospec `.hex`, JASC `.pal`, or the colours of an image), sorting.

use crate::document::Rgba;

/// Built-in palettes: (name, hex colours).
pub const PRESETS: [(&str, &[&str]); 5] = [
    ("mtzdVoxel", &crate::document::DEFAULT_PALETTE),
    ("PICO-8", &["000000", "1d2b53", "7e2553", "008751", "ab5236", "5f574f", "c2c3c7", "fff1e8", "ff004d", "ffa300", "ffec27", "00e436", "29adff", "83769c", "ff77a8", "ffccaa"]),
    ("DawnBringer 16", &["140c1c", "442434", "30346d", "4e4a4e", "854c30", "346524", "d04648", "757161", "597dce", "d27d2c", "8595a1", "6daa2c", "d2aa99", "6dc2ca", "dad45e", "deeed6"]),
    ("Sweetie 16", &["1a1c2c", "5d275d", "b13e53", "ef7d57", "ffcd75", "a7f070", "38b764", "257179", "29366f", "3b5dc9", "41a6f6", "73eff7", "f4f4f4", "94b0c2", "566c86", "333c57"]),
    (
        "Endesga 32",
        &[
            "be4a2f", "d77643", "ead4aa", "e4a672", "b86f50", "733e39", "3e2731", "a22633", "e43b44", "f77622", "feae34", "fee761", "63c74d", "3e8948", "265c42", "193c3e", //
            "124e89", "0099db", "2ce8f5", "ffffff", "c0cbdc", "8b9bb4", "5a6988", "3a4466", "262b44", "181425", "ff0044", "68386c", "b55088", "f6757a", "e8b796", "c28569",
        ],
    ),
];

pub fn preset(name: &str) -> Vec<Rgba> {
    PRESETS.iter().find(|(n, _)| *n == name).map(|(_, c)| c.iter().filter_map(|h| Rgba::from_hex(h)).collect()).unwrap_or_default()
}

/// Most colours a palette can hold.
pub const MAX: usize = 256;

/// Read a palette file; the format comes from the extension (images give
/// their distinct colours in reading order).
pub fn load(path: &std::path::Path) -> Result<Vec<Rgba>, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let cols = match ext.as_str() {
        "gpl" | "hex" | "pal" | "txt" => parse_text(&std::fs::read_to_string(path).map_err(|e| e.to_string())?),
        _ => {
            let img = image::open(path).map_err(|e| e.to_string())?.into_rgba8();
            let mut out: Vec<Rgba> = Vec::new();
            for p in img.pixels() {
                if p.0[3] < 128 {
                    continue;
                }
                let c = Rgba::from_u8([p.0[0], p.0[1], p.0[2], 255]);
                if !out.contains(&c) {
                    out.push(c);
                    if out.len() > MAX {
                        return Err(format!("the image has more than {MAX} colours"));
                    }
                }
            }
            out
        }
    };
    if cols.is_empty() {
        return Err("no colours found".into());
    }
    Ok(cols.into_iter().take(MAX).collect())
}

/// Colours from GIMP (.gpl), JASC (.pal) or hex-per-line text.
pub fn parse_text(text: &str) -> Vec<Rgba> {
    let mut out = Vec::new();
    let jasc = text.starts_with("JASC-PAL");
    for (i, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') && l.len() != 7 && l.len() != 9 || l.starts_with("GIMP") || l.starts_with("Name:") || l.starts_with("Columns:") {
            continue;
        }
        // JASC: a header, a version and a count before the colours.
        if jasc && i < 3 {
            continue;
        }
        let nums: Vec<u8> = l.split_whitespace().take(3).filter_map(|w| w.parse().ok()).collect();
        if nums.len() == 3 {
            out.push(Rgba::from_u8([nums[0], nums[1], nums[2], 255]));
        } else if let Some(c) = Rgba::from_hex(l.split_whitespace().next().unwrap_or("")) {
            out.push(c.with_alpha(1.0));
        }
    }
    out
}

/// Write a palette: `.hex` as hex per line, anything else as GIMP `.gpl`.
pub fn save(path: &std::path::Path, cols: &[Rgba]) -> Result<(), String> {
    let hex = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("hex"));
    let mut s = String::new();
    if hex {
        for c in cols {
            s += &format!("{}\n", c.to_hex().trim_start_matches('#').to_lowercase());
        }
    } else {
        let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Palette");
        s += &format!("GIMP Palette\nName: {name}\nColumns: 8\n#\n");
        for c in cols {
            let [r, g, b, _] = c.to_u8();
            s += &format!("{r:3} {g:3} {b:3}\t{}\n", c.to_hex());
        }
    }
    std::fs::write(path, s).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Hue,
    Lightness,
    Saturation,
    Reverse,
}

pub fn sort(cols: &mut [Rgba], by: Sort) {
    let hsl = |c: &Rgba| {
        let (r, g, b) = (c.r, c.g, c.b);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let l = (mx + mn) / 2.0;
        let d = mx - mn;
        let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6) };
        let h = if d == 0.0 {
            -1.0 // greys first
        } else if mx == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h, s, l)
    };
    match by {
        Sort::Hue => cols.sort_by(|a, b| {
            let (x, y) = (hsl(a), hsl(b));
            x.0.total_cmp(&y.0).then(x.2.total_cmp(&y.2))
        }),
        Sort::Lightness => cols.sort_by(|a, b| a.luma().total_cmp(&b.luma())),
        Sort::Saturation => cols.sort_by(|a, b| hsl(a).1.total_cmp(&hsl(b).1)),
        Sort::Reverse => cols.reverse(),
    }
}

/// Distinct colours used by the model (voxels, painted faces, planes).
/// Colours used in the model (voxels, painted faces, planes), most used
/// first.
pub fn used(doc: &crate::document::Document) -> Vec<Rgba> {
    let mut count: std::collections::HashMap<crate::voxel::Color, u32> = std::collections::HashMap::new();
    let mut add = |c: crate::voxel::Color| {
        if c >> 24 != 0 {
            *count.entry(c).or_default() += 1;
        }
    };
    for o in &doc.objects {
        o.vol.for_each(|_, c| add(c));
        o.vol.for_each_face(|_, _, c| add(c));
        o.vol.for_each_plane(|_, c| add(c));
    }
    let mut v: Vec<_> = count.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().take(MAX).map(|(c, _)| Rgba::from_voxel(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let gpl = "GIMP Palette\nName: Test\nColumns: 4\n#\n255   0   0\tRed\n  0 128 255 Blue\n";
        assert_eq!(parse_text(gpl).iter().map(|c| c.to_hex()).collect::<Vec<_>>(), ["#FF0000", "#0080FF"]);
        assert_eq!(parse_text("ff0000\n00ff00\n").len(), 2);
        assert_eq!(parse_text("JASC-PAL\n0100\n2\n1 2 3\n4 5 6\n").len(), 2);
        let path = std::env::temp_dir().join(format!("pal-{}.gpl", std::process::id()));
        let cols = preset("PICO-8");
        assert_eq!(cols.len(), 16);
        save(&path, &cols).unwrap();
        assert_eq!(load(&path).unwrap(), cols);
        let hex = path.with_extension("hex");
        save(&hex, &cols).unwrap();
        assert_eq!(load(&hex).unwrap(), cols);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&hex);
        for (n, c) in PRESETS {
            assert_eq!(preset(n).len(), c.len(), "{n}");
        }
    }

    #[test]
    fn sorting() {
        let mut c = vec![Rgba::WHITE, Rgba::BLACK, Rgba::rgb(0.5, 0.5, 0.5)];
        sort(&mut c, Sort::Lightness);
        assert_eq!(c[0], Rgba::BLACK);
        sort(&mut c, Sort::Reverse);
        assert_eq!(c[0], Rgba::WHITE);
    }
}
