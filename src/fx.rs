//! Colour adjustments and effects for the Pixel mode, as in Aseprite's
//! Edit menu: Replace Colour, Invert, Brightness / Contrast, Hue /
//! Saturation, Outline, Despeckle and Snap to Palette. Each takes the
//! layer's pixels and changes only those `inside` (the selection).

use crate::pixel::Px;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fx {
    ReplaceColour,
    Invert,
    BrightnessContrast,
    HueSaturation,
    Posterize,
    Outline,
    Despeckle,
    SnapToPalette,
}

impl Fx {
    pub const ALL: [Fx; 8] = [Fx::ReplaceColour, Fx::Invert, Fx::BrightnessContrast, Fx::HueSaturation, Fx::Posterize, Fx::Outline, Fx::Despeckle, Fx::SnapToPalette];

    /// Colour adjustments (the rest are effects).
    pub fn is_adjustment(self) -> bool {
        matches!(self, Fx::BrightnessContrast | Fx::HueSaturation | Fx::Posterize)
    }

    pub fn name(self) -> &'static str {
        match self {
            Fx::ReplaceColour => "Replace Colour",
            Fx::Invert => "Invert Colours",
            Fx::BrightnessContrast => "Brightness / Contrast",
            Fx::HueSaturation => "Hue / Saturation",
            Fx::Posterize => "Posterize",
            Fx::Outline => "Outline",
            Fx::Despeckle => "Despeckle",
            Fx::SnapToPalette => "Snap to Palette",
        }
    }
}

/// Every effect's settings (each uses its own).
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Replace Colour: what, with what, and how close counts (0–255).
    pub from: Px,
    pub to: Px,
    pub tolerance: u8,
    /// Invert: which channels (R, G, B, A).
    pub channels: [bool; 4],
    /// −100 … 100.
    pub brightness: f32,
    pub contrast: f32,
    /// Degrees, −180 … 180.
    pub hue: f32,
    /// −100 … 100.
    pub saturation: f32,
    pub lightness: f32,
    /// Hue / Saturation: set every pixel to `hue` instead of shifting.
    pub colorize: bool,
    /// Posterize: levels per channel.
    pub levels: u32,
    /// Outline: its colour, outside the shape (else on its edge), and
    /// whether diagonal neighbours count.
    pub outline: Px,
    pub outside: bool,
    pub diagonal: bool,
    /// Despeckle: window size (odd).
    pub size: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            from: [0, 0, 0, 255],
            to: [255, 255, 255, 255],
            tolerance: 0,
            channels: [true, true, true, false],
            brightness: 0.0,
            contrast: 0.0,
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
            colorize: false,
            levels: 4,
            outline: [0, 0, 0, 255],
            outside: true,
            diagonal: false,
            size: 3,
        }
    }
}

/// `src` (`w` × `h`) with effect `fx` applied to the pixels `inside`.
pub fn apply(fx: Fx, p: &Params, src: &[Px], w: u32, h: u32, inside: &dyn Fn(i32, i32) -> bool, palette: &[Px]) -> Vec<Px> {
    let mut out = src.to_vec();
    let (wi, hi) = (w as i32, h as i32);
    let at = |x: i32, y: i32| -> Option<Px> { (x >= 0 && y >= 0 && x < wi && y < hi).then(|| src[(y * wi + x) as usize]) };
    for y in 0..hi {
        for x in 0..wi {
            if !inside(x, y) {
                continue;
            }
            let i = (y * wi + x) as usize;
            let c = src[i];
            out[i] = match fx {
                Fx::ReplaceColour => {
                    if matches(c, p.from, p.tolerance) {
                        p.to
                    } else {
                        c
                    }
                }
                Fx::Invert => {
                    let mut o = c;
                    for k in 0..4 {
                        if p.channels[k] && (k == 3 || c[3] > 0) {
                            o[k] = 255 - c[k];
                        }
                    }
                    o
                }
                _ if c[3] == 0 && !matches!(fx, Fx::Outline | Fx::Despeckle) => c,
                Fx::BrightnessContrast => {
                    // Contrast about the middle grey, then brightness.
                    let k = if p.contrast >= 0.0 { 1.0 / (1.0 - p.contrast / 100.0 * 0.99) } else { 1.0 + p.contrast / 100.0 };
                    let b = p.brightness / 100.0 * 255.0;
                    let f = |v: u8| ((v as f32 - 127.5) * k + 127.5 + b).round().clamp(0.0, 255.0) as u8;
                    [f(c[0]), f(c[1]), f(c[2]), c[3]]
                }
                Fx::HueSaturation => {
                    let (mut hh, mut s, mut l) = rgb_to_hsl(c);
                    if p.colorize {
                        hh = p.hue.rem_euclid(360.0);
                        s = (0.5 + p.saturation / 200.0).clamp(0.0, 1.0);
                    } else {
                        hh = (hh + p.hue).rem_euclid(360.0);
                        let k = p.saturation / 100.0;
                        s = if k >= 0.0 { s + (1.0 - s) * k } else { s * (1.0 + k) };
                    }
                    let k = p.lightness / 100.0;
                    l = if k >= 0.0 { l + (1.0 - l) * k } else { l * (1.0 + k) };
                    let o = hsl_to_rgb(hh, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
                    [o[0], o[1], o[2], c[3]]
                }
                Fx::Posterize => {
                    let n = p.levels.clamp(2, 64) as f32 - 1.0;
                    let f = |v: u8| ((v as f32 / 255.0 * n).round() / n * 255.0).round() as u8;
                    [f(c[0]), f(c[1]), f(c[2]), c[3]]
                }
                Fx::Outline => {
                    let n4 = [(1, 0), (-1, 0), (0, 1), (0, -1)];
                    let n8 = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
                    let near = |want_opaque: bool| {
                        n4.iter().chain(if p.diagonal { n8.iter() } else { [].iter() }).any(|(dx, dy)| match at(x + dx, y + dy) {
                            Some(n) => (n[3] > 0) == want_opaque,
                            // The canvas edge counts as empty.
                            None => !want_opaque,
                        })
                    };
                    if p.outside && c[3] == 0 && near(true) || !p.outside && c[3] > 0 && near(false) {
                        p.outline
                    } else {
                        c
                    }
                }
                Fx::Despeckle => {
                    let r = (p.size.max(3) / 2) as i32;
                    let mut ch: [Vec<u8>; 4] = Default::default();
                    for dy in -r..=r {
                        for dx in -r..=r {
                            if let Some(n) = at(x + dx, y + dy) {
                                for k in 0..4 {
                                    ch[k].push(n[k]);
                                }
                            }
                        }
                    }
                    let mut o = [0u8; 4];
                    for k in 0..4 {
                        ch[k].sort_unstable();
                        o[k] = ch[k][ch[k].len() / 2];
                    }
                    if o[3] == 0 { [0; 4] } else { o }
                }
                Fx::SnapToPalette => {
                    let best = palette.iter().min_by_key(|q| {
                        let d = |k: usize| (c[k] as i32 - q[k] as i32).pow(2);
                        d(0) * 3 + d(1) * 4 + d(2) * 2
                    });
                    match best {
                        Some(q) => [q[0], q[1], q[2], c[3]],
                        None => c,
                    }
                }
            };
        }
    }
    out
}

/// Whether `c` is within `tol` of `want` on every channel (transparent
/// matches transparent whatever its colour).
pub fn matches(c: Px, want: Px, tol: u8) -> bool {
    if want[3] == 0 || c[3] == 0 {
        return want[3] == 0 && c[3] <= tol;
    }
    (0..4).all(|k| (c[k] as i32 - want[k] as i32).unsigned_abs() <= tol as u32)
}

/// Hue in degrees, saturation and lightness 0–1.
pub fn rgb_to_hsl(c: Px) -> (f32, f32, f32) {
    let [r, g, b] = [c[0], c[1], c[2]].map(|v| v as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Px = [255, 0, 0, 255];
    const G: Px = [0, 255, 0, 255];
    const E: Px = [0; 4];

    fn all(_: i32, _: i32) -> bool {
        true
    }

    #[test]
    fn replace_respects_tolerance_and_selection() {
        let src = vec![R, [250, 5, 0, 255], G, R];
        let p = Params { from: R, to: G, tolerance: 0, ..Default::default() };
        let out = apply(Fx::ReplaceColour, &p, &src, 4, 1, &all, &[]);
        assert_eq!(out, vec![G, [250, 5, 0, 255], G, G]);
        let p = Params { tolerance: 10, ..p };
        let out = apply(Fx::ReplaceColour, &p, &src, 4, 1, &|x, _| x < 2, &[]);
        assert_eq!(out, vec![G, G, G, R]);
    }

    #[test]
    fn invert_and_hsl_roundtrip() {
        let out = apply(Fx::Invert, &Params::default(), &[R, E], 2, 1, &all, &[]);
        assert_eq!(out, vec![[0, 255, 255, 255], E]);
        for c in [[12u8, 200, 99, 255], [255, 255, 255, 255], [3, 3, 3, 255], [200, 10, 180, 255]] {
            let (h, s, l) = rgb_to_hsl(c);
            let o = hsl_to_rgb(h, s, l);
            for k in 0..3 {
                assert!((o[k] as i32 - c[k] as i32).abs() <= 1, "{c:?} → {o:?}");
            }
        }
        // A third of the way round: red becomes green.
        let p = Params { hue: 120.0, ..Default::default() };
        assert_eq!(apply(Fx::HueSaturation, &p, &[R], 1, 1, &all, &[]), vec![G]);
        // No saturation: grey.
        let p = Params { saturation: -100.0, ..Default::default() };
        let o = apply(Fx::HueSaturation, &p, &[R], 1, 1, &all, &[])[0];
        assert!(o[0] == o[1] && o[1] == o[2]);
    }

    #[test]
    fn brightness_and_posterize() {
        let p = Params { brightness: 100.0, ..Default::default() };
        assert_eq!(apply(Fx::BrightnessContrast, &p, &[[10, 10, 10, 255], E], 2, 1, &all, &[]), vec![[255, 255, 255, 255], E]);
        let p = Params { levels: 2, ..Default::default() };
        assert_eq!(apply(Fx::Posterize, &p, &[[100, 200, 0, 255]], 1, 1, &all, &[]), vec![[0, 255, 0, 255]]);
    }

    #[test]
    fn outline_outside_and_inside() {
        // A single pixel in the middle of 3 × 3.
        let mut src = vec![E; 9];
        src[4] = R;
        let k = [0, 0, 255, 255];
        let p = Params { outline: k, ..Default::default() };
        let out = apply(Fx::Outline, &p, &src, 3, 3, &all, &[]);
        assert_eq!(out.iter().filter(|c| **c == k).count(), 4);
        let p = Params { diagonal: true, ..p };
        assert_eq!(apply(Fx::Outline, &p, &src, 3, 3, &all, &[]).iter().filter(|c| **c == k).count(), 8);
        let p = Params { outside: false, ..p };
        assert_eq!(apply(Fx::Outline, &p, &src, 3, 3, &all, &[])[4], k);
    }

    #[test]
    fn despeckle_and_snap() {
        let mut src = vec![G; 9];
        src[4] = R;
        let out = apply(Fx::Despeckle, &Params::default(), &src, 3, 3, &all, &[]);
        assert_eq!(out[4], G);
        let out = apply(Fx::SnapToPalette, &Params::default(), &[[240, 20, 10, 255]], 1, 1, &all, &[G, R]);
        assert_eq!(out, vec![R]);
    }
}
