//! Pixel mode data: layer stacks over flat patches of the model.
//!
//! A `Stack` belongs to one patch (see `patch`) and holds layers of RGBA
//! pixels. The model always stores the flattened result, so rendering and
//! export never look at layers. A stack stays valid only while the model
//! still shows exactly its composite there: once the model is changed some
//! other way (voxels added or removed, painted in 3D, edited in Aseprite)
//! the layers are flattened into one, taken from the model.

use std::sync::Arc;

use glam::{IVec3, Vec3};

use crate::app::App;
use crate::patch::Patch;
use crate::voxel::Volume;

pub type Px = [u8; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    /// 0–1, multiplies the pixels' alpha.
    pub opacity: f32,
    /// Row-major, `patch.size[0] * patch.size[1]` long.
    pub px: Arc<Vec<Px>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub id: u64,
    pub patch: Patch,
    pub layers: Vec<Layer>,
    /// The layer being edited.
    pub active: usize,
}

impl Stack {
    pub fn w(&self) -> u32 {
        self.patch.size[0]
    }

    pub fn h(&self) -> u32 {
        self.patch.size[1]
    }

    /// A stack with one layer showing what the model has now.
    pub fn from_model(id: u64, patch: Patch, vol: &Volume) -> Stack {
        let img = patch.render(vol);
        let px: Vec<Px> = img.pixels().map(|p| p.0).collect();
        Stack { id, patch, layers: vec![Layer { id: 1, name: "Background".into(), visible: true, opacity: 1.0, px: Arc::new(px) }], active: 0 }
    }

    fn next_layer_id(&self) -> u64 {
        self.layers.iter().map(|l| l.id).max().unwrap_or(0) + 1
    }

    /// "Layer N" not used yet.
    pub fn fresh_name(&self) -> String {
        (1..).map(|i| format!("Layer {i}")).find(|n| !self.layers.iter().any(|l| &l.name == n)).unwrap()
    }

    /// The visible layers flattened (straight alpha, "over").
    pub fn composite(&self) -> Vec<Px> {
        let mut out = vec![[0u8; 4]; (self.w() * self.h()) as usize];
        for l in self.layers.iter().filter(|l| l.visible && l.opacity > 0.0) {
            for (d, s) in out.iter_mut().zip(l.px.iter()) {
                *d = over(*d, *s, l.opacity);
            }
        }
        out
    }

    pub fn image(&self) -> image::RgbaImage {
        to_image(self.w(), self.h(), &self.composite())
    }

    /// Write the composite into the model. Returns how many cells changed.
    pub fn apply(&self, vol: &mut Volume) -> usize {
        self.patch.apply(vol, &self.image())
    }

    /// Whether the model still shows exactly this stack's composite.
    pub fn valid(&self, vol: &Volume) -> bool {
        let mut v = vol.clone();
        self.apply(&mut v) == 0
    }

    // -- Layer operations (the caller makes the undo step) ---------------

    /// A new empty layer above the active one; it becomes active.
    pub fn add_layer(&mut self) {
        let l = Layer { id: self.next_layer_id(), name: self.fresh_name(), visible: true, opacity: 1.0, px: Arc::new(vec![[0; 4]; (self.w() * self.h()) as usize]) };
        let i = (self.active + 1).min(self.layers.len());
        self.layers.insert(i, l);
        self.active = i;
    }

    pub fn duplicate_layer(&mut self) {
        let Some(src) = self.layers.get(self.active).cloned() else { return };
        let l = Layer { id: self.next_layer_id(), name: format!("{} copy", src.name), ..src };
        self.layers.insert(self.active + 1, l);
        self.active += 1;
    }

    /// Delete the active layer (the last one can't go).
    pub fn delete_layer(&mut self) -> bool {
        if self.layers.len() <= 1 {
            return false;
        }
        self.layers.remove(self.active);
        self.active = self.active.min(self.layers.len() - 1);
        true
    }

    /// Move the active layer up (+1, toward the top) or down (-1).
    pub fn move_layer(&mut self, d: i32) -> bool {
        let j = self.active as i32 + d;
        if j < 0 || j as usize >= self.layers.len() {
            return false;
        }
        self.layers.swap(self.active, j as usize);
        self.active = j as usize;
        true
    }

    /// Merge the active layer into the one below.
    pub fn merge_down(&mut self) -> bool {
        if self.active == 0 || self.active >= self.layers.len() {
            return false;
        }
        let top = self.layers.remove(self.active);
        self.active -= 1;
        let below = &mut self.layers[self.active];
        if top.visible {
            let px = Arc::make_mut(&mut below.px);
            // The lower layer's own opacity is baked in so the result looks the same.
            for (d, s) in px.iter_mut().zip(top.px.iter()) {
                let base = [d[0], d[1], d[2], (d[3] as f32 * below.opacity).round() as u8];
                *d = over(base, *s, top.opacity);
            }
            below.opacity = 1.0;
        }
        true
    }

    /// Everything into one layer.
    pub fn flatten(&mut self) {
        let px = self.composite();
        let id = self.next_layer_id();
        self.layers = vec![Layer { id, name: "Background".into(), visible: true, opacity: 1.0, px: Arc::new(px) }];
        self.active = 0;
    }
}

/// `s` (times `opacity`) over `d`, straight alpha.
pub fn over(d: Px, s: Px, opacity: f32) -> Px {
    let sa = s[3] as f32 / 255.0 * opacity;
    if sa <= 0.0 {
        return d;
    }
    let da = d[3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return [0; 4];
    }
    let mut o = [0u8; 4];
    for i in 0..3 {
        o[i] = ((s[i] as f32 * sa + d[i] as f32 * da * (1.0 - sa)) / oa).round() as u8;
    }
    o[3] = (oa * 255.0).round() as u8;
    o
}

pub fn to_image(w: u32, h: u32, px: &[Px]) -> image::RgbaImage {
    image::RgbaImage::from_raw(w, h, px.iter().flatten().copied().collect()).unwrap_or_else(|| image::RgbaImage::new(w, h))
}

// ---------------------------------------------------------------------------
// Drawing on a layer
// ---------------------------------------------------------------------------

/// A rectangle of pixels: min (inclusive) and max (exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl IRect {
    pub fn from_corners(a: [i32; 2], b: [i32; 2]) -> IRect {
        IRect { x0: a[0].min(b[0]), y0: a[1].min(b[1]), x1: a[0].max(b[0]) + 1, y1: a[1].max(b[1]) + 1 }
    }

    pub fn width(&self) -> i32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> i32 {
        self.y1 - self.y0
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub fn clip(&self, w: u32, h: u32) -> IRect {
        IRect { x0: self.x0.max(0), y0: self.y0.max(0), x1: self.x1.min(w as i32), y1: self.y1.min(h as i32) }
    }

    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// A selection: its bounds and, unless it fills them, which canvas pixels
/// are in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sel {
    pub r: IRect,
    /// Canvas-sized, row-major, `w` wide; none: all of `r`.
    pub mask: Option<Arc<Vec<bool>>>,
    pub w: u32,
}

impl Sel {
    pub fn rect(r: IRect, w: u32) -> Sel {
        Sel { r, mask: None, w }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.r.contains(x, y) && self.mask.as_ref().is_none_or(|m| x >= 0 && (x as u32) < self.w && m.get((y as u32 * self.w + x as u32) as usize).copied().unwrap_or(false))
    }

    /// Which pixels of a `w` × `h` canvas are in it.
    pub fn to_mask(&self, h: u32) -> Vec<bool> {
        let w = self.w;
        let mut m = vec![false; (w * h) as usize];
        let r = self.r.clip(w, h);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                m[(y as u32 * w + x as u32) as usize] = self.contains(x, y);
            }
        }
        m
    }

    /// The selection of the `true` pixels (none if there are none).
    pub fn from_mask(m: Vec<bool>, w: u32, h: u32) -> Option<Sel> {
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut n = 0;
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                if m[(y as u32 * w + x as u32) as usize] {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                    n += 1;
                }
            }
        }
        if n == 0 {
            return None;
        }
        let r = IRect { x0, y0, x1, y1 };
        let full = n == r.width() * r.height();
        Some(Sel { r, mask: (!full).then(|| Arc::new(m)), w })
    }

    /// `old` changed by `new` (a canvas mask) the `mode` way.
    pub fn combine(old: Option<&Sel>, new: Vec<bool>, mode: SelMode, w: u32, h: u32) -> Option<Sel> {
        let old = old.map(|s| s.to_mask(h)).unwrap_or_else(|| vec![false; (w * h) as usize]);
        let m = match mode {
            SelMode::Replace => new,
            SelMode::Add => old.iter().zip(&new).map(|(a, b)| *a || *b).collect(),
            SelMode::Subtract => old.iter().zip(&new).map(|(a, b)| *a && !*b).collect(),
            SelMode::Intersect => old.iter().zip(&new).map(|(a, b)| *a && *b).collect(),
        };
        Sel::from_mask(m, w, h)
    }

    /// Everything but it (everything if there's none).
    pub fn invert(sel: Option<&Sel>, w: u32, h: u32) -> Option<Sel> {
        let m = match sel {
            Some(s) => s.to_mask(h).into_iter().map(|b| !b).collect(),
            None => vec![true; (w * h) as usize],
        };
        Sel::from_mask(m, w, h)
    }
}

/// How a new selection combines with the one there (Aseprite's keys:
/// Shift adds, Alt subtracts, Shift+Alt intersects).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelMode {
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl SelMode {
    pub fn from_mods(m: egui::Modifiers) -> SelMode {
        match (m.shift, m.alt) {
            (true, true) => SelMode::Intersect,
            (true, false) => SelMode::Add,
            (false, true) => SelMode::Subtract,
            _ => SelMode::Replace,
        }
    }
}

/// The pixels of polygon `pts` (canvas units): those whose centre is inside.
pub fn polygon_mask(pts: &[[f32; 2]], w: u32, h: u32) -> Vec<bool> {
    let mut m = vec![false; (w * h) as usize];
    if pts.len() < 3 {
        return m;
    }
    for y in 0..h {
        let cy = y as f32 + 0.5;
        // Crossings of this row's centre line, even-odd.
        let mut xs: Vec<f32> = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a[1] <= cy) != (b[1] <= cy) {
                xs.push(a[0] + (cy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks(2) {
            if let [x0, x1] = pair {
                let from = (x0 - 0.5).ceil().max(0.0) as u32;
                // Centres in [x0, x1).
                let to = (x1 - 0.5).ceil().clamp(0.0, w as f32) as u32;
                for x in from..to {
                    m[(y * w + x) as usize] = true;
                }
            }
        }
    }
    m
}

/// The pixels the magic wand takes from (x, y): the same colour, connected
/// (4-neighbours) or anywhere.
pub fn same_colour(px: &[Px], w: u32, h: u32, x: i32, y: i32, contiguous: bool) -> Vec<bool> {
    let mut m = vec![false; (w * h) as usize];
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return m;
    }
    let key = |p: Px| if p[3] == 0 { [0; 4] } else { p };
    let target = key(px[(y as u32 * w + x as u32) as usize]);
    if !contiguous {
        for (o, p) in m.iter_mut().zip(px) {
            *o = key(*p) == target;
        }
        return m;
    }
    let mut stack = vec![(x, y)];
    while let Some((x, y)) = stack.pop() {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            continue;
        }
        let i = (y as u32 * w + x as u32) as usize;
        if m[i] || key(px[i]) != target {
            continue;
        }
        m[i] = true;
        stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    }
    m
}

/// How a mark combines with the pixels under it (Aseprite's inks).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Ink {
    /// Opaque colours replace, translucent ones blend over.
    #[default]
    Simple,
    /// Only recolours pixels that aren't transparent, keeping their alpha.
    LockAlpha,
    /// Steps each pixel's colour along the palette ramp (left button
    /// forward, right button back); colours not on the ramp stay.
    Shading,
}

impl Ink {
    pub fn label(self) -> &'static str {
        match self {
            Ink::Simple => "Simple",
            Ink::LockAlpha => "Lock Alpha",
            Ink::Shading => "Shading",
        }
    }
}

/// A layer's pixels with the brush settings that apply to every mark.
pub struct Canvas<'a> {
    pub px: &'a mut [Px],
    pub w: u32,
    pub h: u32,
    /// Marks only land inside the selection, when there is one.
    pub clip: Option<Sel>,
    /// Mirror across the vertical / horizontal centre line.
    pub mirror: [bool; 2],
    pub ink: Ink,
    /// Round brush tip (else square).
    pub round: bool,
    /// Shading: the colours to step along, and which way.
    pub ramp: &'a [Px],
    pub forward: bool,
    /// Shading: pixels already stepped in this stroke (each only once).
    pub touched: Option<&'a mut Vec<bool>>,
    /// Pixels that can hold colour (false: no face there); none: all.
    pub mask: Option<&'a [bool]>,
}

impl<'a> Canvas<'a> {
    pub fn new(px: &'a mut [Px], w: u32, h: u32) -> Canvas<'a> {
        Canvas { px, w, h, clip: None, mirror: [false; 2], ink: Ink::Simple, round: false, ramp: &[], forward: true, touched: None, mask: None }
    }

    fn put_one(&mut self, x: i32, y: i32, c: Px) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || self.clip.as_ref().is_some_and(|r| !r.contains(x, y)) {
            return;
        }
        let i = (y as u32 * self.w + x as u32) as usize;
        if self.mask.is_some_and(|m| !m[i]) {
            return;
        }
        let old = self.px[i];
        self.px[i] = match self.ink {
            Ink::Simple if c[3] == 0 || c[3] == 255 => c,
            Ink::Simple => over(old, c, 1.0),
            Ink::LockAlpha if old[3] == 0 => return,
            Ink::LockAlpha => [c[0], c[1], c[2], old[3]],
            Ink::Shading => {
                if let Some(t) = self.touched.as_deref_mut() {
                    if t[i] {
                        return;
                    }
                    t[i] = true;
                }
                let Some(j) = self.ramp.iter().position(|r| r[..3] == old[..3]).filter(|_| old[3] > 0) else { return };
                let k = if self.forward { (j + 1).min(self.ramp.len() - 1) } else { j.saturating_sub(1) };
                let r = self.ramp[k];
                [r[0], r[1], r[2], old[3]]
            }
        };
    }

    /// Put back what `base` had at (x, y) and its mirror images.
    pub fn restore(&mut self, x: i32, y: i32, base: &[Px]) {
        let (mx, my) = (self.w as i32 - 1 - x, self.h as i32 - 1 - y);
        let mut pts = vec![(x, y)];
        if self.mirror[0] {
            pts.push((mx, y));
        }
        if self.mirror[1] {
            pts.push((x, my));
        }
        if self.mirror[0] && self.mirror[1] {
            pts.push((mx, my));
        }
        for (x, y) in pts {
            if x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32 {
                let i = (y as u32 * self.w + x as u32) as usize;
                self.px[i] = base[i];
                if let Some(t) = self.touched.as_deref_mut() {
                    t[i] = false;
                }
            }
        }
    }

    /// One pixel and its mirror images.
    pub fn put(&mut self, x: i32, y: i32, c: Px) {
        let (mx, my) = (self.w as i32 - 1 - x, self.h as i32 - 1 - y);
        self.put_one(x, y, c);
        if self.mirror[0] {
            self.put_one(mx, y, c);
        }
        if self.mirror[1] {
            self.put_one(x, my, c);
        }
        if self.mirror[0] && self.mirror[1] {
            self.put_one(mx, my, c);
        }
    }

    /// A dab `size` across centred on (x, y).
    pub fn dab(&mut self, x: i32, y: i32, size: u32, c: Px) {
        for (dx, dy) in footprint(size, self.round) {
            self.put(x + dx, y + dy, c);
        }
    }

    pub fn line(&mut self, a: [i32; 2], b: [i32; 2], size: u32, c: Px) {
        for p in line_points(a, b) {
            self.dab(p[0], p[1], size, c);
        }
    }

    pub fn rect(&mut self, r: IRect, filled: bool, size: u32, c: Px) {
        if r.is_empty() {
            return;
        }
        if filled {
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    self.put(x, y, c);
                }
            }
            return;
        }
        let (x1, y1) = (r.x1 - 1, r.y1 - 1);
        self.line([r.x0, r.y0], [x1, r.y0], size, c);
        self.line([x1, r.y0], [x1, y1], size, c);
        self.line([x1, y1], [r.x0, y1], size, c);
        self.line([r.x0, y1], [r.x0, r.y0], size, c);
    }

    /// The ellipse inscribed in `r`.
    pub fn ellipse(&mut self, r: IRect, filled: bool, size: u32, c: Px) {
        for (x, y) in ellipse_points(r, filled) {
            if filled {
                self.put(x, y, c);
            } else {
                self.dab(x, y, size, c);
            }
        }
    }

    /// Recolour the pixels of the colour at (x, y): the 4-connected ones,
    /// or all of them (`contiguous` off). The region comes from `sample`
    /// (e.g. all visible layers) when given, else from this layer.
    pub fn fill(&mut self, x: i32, y: i32, c: Px, contiguous: bool, sample: Option<&[Px]>) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let w = self.w as i32;
        let own: Vec<Px>;
        let src: &[Px] = match sample {
            Some(s) => s,
            None => {
                own = self.px.to_vec();
                &own
            }
        };
        let target = src[(y * w + x) as usize];
        if sample.is_none() && target == c && self.ink == Ink::Simple {
            return;
        }
        if !contiguous {
            for yy in 0..self.h as i32 {
                for xx in 0..w {
                    if src[(yy * w + xx) as usize] == target {
                        self.put_one(xx, yy, c);
                    }
                }
            }
            return;
        }
        let mut seen = vec![false; self.px.len()];
        let mut stack = vec![(x, y)];
        let mut region = Vec::new();
        while let Some((x, y)) = stack.pop() {
            if x < 0 || y < 0 || x >= w || y >= self.h as i32 {
                continue;
            }
            let i = (y * w + x) as usize;
            if seen[i] || src[i] != target || self.clip.as_ref().is_some_and(|r| !r.contains(x, y)) {
                continue;
            }
            seen[i] = true;
            region.push((x, y));
            stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
        for (x, y) in region {
            self.put(x, y, c);
        }
    }
}

/// Offsets of a brush `size` across, square or round.
pub fn footprint(size: u32, round: bool) -> impl Iterator<Item = (i32, i32)> {
    let n = size.max(1) as i32;
    let o = (n - 1) / 2;
    let c = (n - 1) as f32 / 2.0;
    // Corners trimmed so small sizes read as circles (3 is a plus sign).
    let limit = (n as f32 / 2.0).powi(2) - n as f32 * 0.25 + 0.01;
    (0..n * n).filter(move |i| !round || n <= 2 || ((i % n) as f32 - c).powi(2) + ((i / n) as f32 - c).powi(2) <= limit).map(move |i| (i % n - o, i / n - o))
}

/// Bresenham line, both ends included.
pub fn line_points(a: [i32; 2], b: [i32; 2]) -> Vec<[i32; 2]> {
    let (mut x, mut y) = (a[0], a[1]);
    let (dx, dy) = ((b[0] - x).abs(), -(b[1] - y).abs());
    let (sx, sy) = (if x < b[0] { 1 } else { -1 }, if y < b[1] { 1 } else { -1 });
    let mut err = dx + dy;
    let mut out = Vec::new();
    loop {
        out.push([x, y]);
        if x == b[0] && y == b[1] {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    out
}

/// Pixels of the ellipse inscribed in `r`: its outline (no gaps) or inside.
pub fn ellipse_points(r: IRect, filled: bool) -> Vec<(i32, i32)> {
    if r.is_empty() {
        return Vec::new();
    }
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
    let (rx, ry) = ((r.x1 - r.x0) as f32 / 2.0, (r.y1 - r.y0) as f32 / 2.0);
    let inside = |x: i32, y: i32| {
        let (u, v) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
        u * u + v * v <= 1.0 + 1e-4
    };
    let mut out = Vec::new();
    for y in r.y0..r.y1 {
        for x in r.x0..r.x1 {
            if !inside(x, y) {
                continue;
            }
            let edge = !inside(x - 1, y) || !inside(x + 1, y) || !inside(x, y - 1) || !inside(x, y + 1);
            if filled || edge {
                out.push((x, y));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Mode
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Model,
    Pixel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pencil,
    Eraser,
    Line,
    Rect,
    Ellipse,
    Fill,
    Picker,
    Select,
    Lasso,
    Wand,
    Ruler,
}

impl Tool {
    pub const ALL: [Tool; 11] = [Tool::Pencil, Tool::Eraser, Tool::Line, Tool::Rect, Tool::Ellipse, Tool::Fill, Tool::Picker, Tool::Select, Tool::Lasso, Tool::Wand, Tool::Ruler];

    /// The selection tools: they share the transform box.
    pub fn selects(self) -> bool {
        matches!(self, Tool::Select | Tool::Lasso | Tool::Wand)
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Pencil => "Pencil",
            Tool::Eraser => "Eraser",
            Tool::Line => "Line",
            Tool::Rect => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Fill => "Fill",
            Tool::Picker => "Eyedropper",
            Tool::Select => "Select",
            Tool::Lasso => "Lasso",
            Tool::Wand => "Magic Wand",
            Tool::Ruler => "Ruler",
        }
    }

    pub fn icon(self) -> &'static str {
        use egui_phosphor::regular as i;
        match self {
            Tool::Pencil => i::PENCIL_SIMPLE,
            Tool::Eraser => i::ERASER,
            Tool::Line => i::LINE_SEGMENT,
            Tool::Rect => i::RECTANGLE,
            Tool::Ellipse => i::CIRCLE,
            Tool::Fill => i::PAINT_BUCKET,
            Tool::Picker => i::EYEDROPPER,
            Tool::Select => i::SELECTION,
            Tool::Lasso => i::LASSO,
            Tool::Wand => i::MAGIC_WAND,
            Tool::Ruler => i::RULER,
        }
    }

    pub fn key(self) -> egui::Key {
        use egui::Key;
        match self {
            Tool::Pencil => Key::B,
            Tool::Eraser => Key::E,
            Tool::Line => Key::L,
            Tool::Rect => Key::U,
            Tool::Ellipse => Key::O,
            Tool::Fill => Key::G,
            Tool::Picker => Key::I,
            Tool::Select => Key::M,
            Tool::Lasso => Key::Q,
            Tool::Wand => Key::W,
            Tool::Ruler => Key::R,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Pencil => "Click or drag to draw (right button: secondary colour). Shift+click draws a straight line from the last point. [ and ] change the size",
            Tool::Eraser => "Click or drag to make pixels transparent. Shift+click erases a straight line from the last point",
            Tool::Line => "Drag a straight line (right button: secondary colour). Shift snaps to 45°",
            Tool::Rect => "Drag a rectangle (right button: secondary colour). Shift makes a square",
            Tool::Ellipse => "Drag an ellipse (right button: secondary colour). Shift makes a circle",
            Tool::Fill => "Click to fill the connected pixels of one colour on the active layer",
            Tool::Picker => "Click to pick the colour you see (right button: secondary colour)",
            Tool::Select => "Drag to select (Shift adds, Alt subtracts, both intersect) · drag inside to move (Ctrl copies) · handles scale (Shift keeps the shape, Alt from the centre) · just outside a corner turns (Shift: 15°) · Enter applies, Esc cancels · right-click for more",
            Tool::Lasso => "Draw around the pixels to select (Shift adds, Alt subtracts, both intersect) · drag inside to move · right-click for more",
            Tool::Ruler => "Drag to measure between pixel corners (Shift: 45° steps) · drag an end or the line to adjust · Esc or right-click clears",
            Tool::Wand => "Click a colour to select its pixels (Shift adds, Alt subtracts, both intersect) · drag inside to move · right-click for more",
        }
    }

    pub fn has_size(self) -> bool {
        matches!(self, Tool::Pencil | Tool::Eraser | Tool::Line | Tool::Rect | Tool::Ellipse)
    }

    pub fn has_fill(self) -> bool {
        matches!(self, Tool::Rect | Tool::Ellipse)
    }
}

/// What the pointer is doing on the canvas.
#[derive(Clone, Debug, Default)]
pub enum Drag {
    #[default]
    None,
    /// Pencil / eraser: `base` is the layer before the stroke; `trail` the
    /// pixels painted (for pixel-perfect corners); `touched` what shading
    /// has stepped already.
    Paint { base: Arc<Vec<Px>>, last: [i32; 2], color: Px, trail: Vec<[i32; 2]>, forward: bool, touched: Vec<bool> },
    /// Line / rectangle / ellipse from `start`, redrawn on `base` each move.
    Shape { base: Arc<Vec<Px>>, start: [i32; 2], color: Px },
    /// Rubber-band selection, combined with the one there the `mode` way.
    Select { start: [i32; 2], mode: SelMode },
    /// Lasso: the points so far (canvas units).
    Lasso { pts: Vec<[f32; 2]>, mode: SelMode },
    /// The ruler: moving one end (`end`), or all of it from `grab`
    /// (where the line was picked up) and `orig` (its ends then).
    Ruler { end: Option<usize>, grab: [f32; 2], orig: [[f32; 2]; 2] },
    /// Panning the canvas.
    Pan,
    /// Orbiting the 3D preview.
    Orbit,
    /// Panning the 3D preview.
    PreviewPan,
    /// Moving, scaling or turning the floating pixels: where the pointer
    /// started (canvas units) and the box then.
    /// `fresh`: the press lifted the selection (released without moving,
    /// it was only a click).
    /// `mode`: the selection mode of the modifiers pressed.
    Xf { kind: XfKind, start: [f32; 2], rect0: [f32; 4], angle0: f32, fresh: bool, mode: SelMode },
}

/// What a drag does to the floating pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum XfKind {
    Move,
    /// A handle: -1, 0 or 1 for the left / middle / right column and the
    /// top / middle / bottom row.
    Scale(i8, i8),
    Rotate,
}

/// An open Pixel mode tab: a stack and how it's viewed. The active tab's
/// view lives in the [`Session`] fields; this copy is updated on switching.
#[derive(Clone)]
pub struct View {
    pub stack: u64,
    pub patch: Patch,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub fit: bool,
    pub sel: Option<Sel>,
    pub last: Option<[i32; 2]>,
    pub preview_cam: crate::camera::Camera,
    /// The editor pane it's in (panes sit side by side, 0 on the left).
    pub pane: usize,
}

/// A Pixel mode editor pane: the tab it shows and its share of the width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub shown: u64,
    pub frac: f32,
}

/// Where a dragged tab goes: into a pane's tabs, or a new pane beside one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabDrop {
    Into(usize),
    Split { pane: usize, right: bool },
}

/// Pixel mode state (not part of the document).
pub struct Session {
    /// Open tabs, in order (the active one is `stack`).
    pub tabs: Vec<View>,
    pub stack: Option<u64>,
    /// Its patch, to rebuild it if an undo removes it.
    pub patch: Option<Patch>,
    pub tool: Tool,
    /// The Ruler's ends (canvas units, on pixel corners).
    pub ruler: Option<[[f32; 2]; 2]>,
    pub size: u32,
    pub mirror: [bool; 2],
    pub filled: bool,
    pub ink: Ink,
    /// Round brush tip.
    pub round: bool,
    /// Pencil strokes drop the inner corner pixel of L-shaped steps.
    pub pixel_perfect: bool,
    /// Fill only the connected pixels (else every pixel of that colour).
    pub contiguous: bool,
    /// Fill decides the region from all visible layers (else the active one).
    pub fill_all: bool,
    /// The eyedropper reads the active layer (else what you see).
    pub pick_layer: bool,
    /// The shape being dragged shades forward (left button).
    pub shape_forward: bool,
    /// Screen points per pixel.
    pub zoom: f32,
    /// Canvas centre offset from the view centre (points).
    pub pan: egui::Vec2,
    pub fit: bool,
    pub sel: Option<Sel>,
    pub drag: Drag,
    /// Where a selection drag is now.
    pub select_end: Option<[i32; 2]>,
    /// Last pixel painted, for Shift+click lines.
    pub last: Option<[i32; 2]>,
    pub textures: Option<Textures>,
    pub preview_cam: crate::camera::Camera,
    pub show_preview: bool,
    /// Layer being renamed (index, text).
    pub renaming: Option<(usize, String)>,
    /// An opacity drag is under way (its undo step is made).
    pub opacity_edit: bool,
    /// Copied pixels, shared by every tab.
    pub clip: Option<Clip>,
    /// Pasted or lifted pixels not yet dropped.
    pub floating: Option<Floating>,
    /// The selection before the last Deselect (Reselect brings it back).
    pub last_sel: Option<Sel>,
    /// The part of the canvas in view (pastes land in it).
    pub visible: Option<IRect>,
    /// The floating pixels' texture and the render it shows.
    pub float_tex: Option<(u64, egui::TextureHandle)>,
    /// Text for the system clipboard (so Ctrl+V reaches the app).
    pub clip_note: Option<String>,
    /// Which pixels of the active stack can hold colour, and its key.
    pub mask: Option<(u64, Arc<Vec<bool>>)>,
    /// A colour adjustment or effect being set up (live preview).
    pub fx: Option<crate::ui::pixel_fx::FxSession>,
    /// The effects' last settings.
    pub fx_params: crate::fx::Params,
    /// Editor panes, left to right (the focused one shows `stack`).
    pub panes: Vec<Pane>,
    /// A tab being dragged (to another pane, or to split the view).
    pub tab_drag: Option<u64>,
    /// Textures of the tabs shown in the other panes.
    pub tex_cache: std::collections::HashMap<u64, Textures>,
}

/// Copied pixels and where they came from.
#[derive(Clone)]
pub struct Clip {
    pub w: u32,
    pub h: u32,
    pub px: Vec<Px>,
    pub origin: [i32; 2],
}

/// Which pixels of stack `s` can hold colour; `None` when all can.
pub fn paint_mask(s: &Stack, vol: &Volume) -> Option<Vec<bool>> {
    if matches!(s.patch.kind, crate::patch::Kind::Planes) {
        return None;
    }
    let (w, h) = (s.w(), s.h());
    let mut m = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            m.push(s.patch.paintable(vol, x, y));
        }
    }
    Some(m)
}

/// RotSprite's first step: the source enlarged 8× with Scale2x three times
/// (edges stay crisp and diagonals smooth), with its mask enlarged plainly.
pub fn rotsprite_source(src: &[Px], mask: Option<&[bool]>, w: u32, h: u32) -> (u32, Vec<Px>, Vec<bool>) {
    let mut px = src.to_vec();
    let (mut cw, mut ch) = (w, h);
    for _ in 0..3 {
        px = scale2x(&px, cw, ch);
        cw *= 2;
        ch *= 2;
    }
    let m = (0..ch).flat_map(|y| (0..cw).map(move |x| (x, y))).map(|(x, y)| mask.is_none_or(|m| m[((y / 8) * w + x / 8) as usize])).collect();
    (8, px, m)
}

/// Scale2x (EPX): each pixel becomes 2 × 2, taking a neighbour's colour
/// where two neighbours agree, so stair steps become smooth diagonals.
pub fn scale2x(src: &[Px], w: u32, h: u32) -> Vec<Px> {
    let (w, h) = (w as i32, h as i32);
    let at = |x: i32, y: i32| src[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let ow = (w * 2) as usize;
    let mut out = vec![[0u8; 4]; ow * (h * 2) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = at(x, y);
            let (a, b, c, d) = (at(x, y - 1), at(x + 1, y), at(x - 1, y), at(x, y + 1));
            let e0 = if c == a && c != d && a != b { a } else { p };
            let e1 = if a == b && a != c && b != d { b } else { p };
            let e2 = if d == c && d != b && c != a { c } else { p };
            let e3 = if b == d && b != a && d != c { d } else { p };
            let (ox, oy) = ((x * 2) as usize, (y * 2) as usize);
            out[oy * ow + ox] = e0;
            out[oy * ow + ox + 1] = e1;
            out[(oy + 1) * ow + ox] = e2;
            out[(oy + 1) * ow + ox + 1] = e3;
        }
    }
    out
}

/// A box on the canvas (pixel units, x0 y0 x1 y1) turned by `angle`
/// (radians, clockwise on screen) about its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XfBox {
    pub rect: [f32; 4],
    pub angle: f32,
}

impl XfBox {
    pub fn of(r: IRect) -> XfBox {
        XfBox { rect: [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32], angle: 0.0 }
    }

    pub fn centre(&self) -> [f32; 2] {
        [(self.rect[0] + self.rect[2]) / 2.0, (self.rect[1] + self.rect[3]) / 2.0]
    }

    pub fn size(&self) -> [f32; 2] {
        [self.rect[2] - self.rect[0], self.rect[3] - self.rect[1]]
    }

    /// The corners: top-left, top-right, bottom-right, bottom-left, turned.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [hx, hy] = [self.size()[0] / 2.0, self.size()[1] / 2.0];
        [[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]].map(|p| self.to_canvas(p))
    }

    /// A point in the box's own frame (from its centre, unturned) on the canvas.
    pub fn to_canvas(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.angle.sin_cos();
        let o = self.centre();
        [o[0] + p[0] * c - p[1] * s, o[1] + p[0] * s + p[1] * c]
    }

    /// A canvas point in the box's own frame.
    pub fn to_local(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.angle.sin_cos();
        let o = self.centre();
        let d = [p[0] - o[0], p[1] - o[1]];
        [d[0] * c + d[1] * s, -d[0] * s + d[1] * c]
    }

    /// The whole pixels it covers.
    pub fn bounds(&self) -> IRect {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in self.corners() {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        IRect { x0: (x0 + 1e-3).floor() as i32, y0: (y0 + 1e-3).floor() as i32, x1: (x1 - 1e-3).ceil() as i32, y1: (y1 - 1e-3).ceil() as i32 }
    }
}

/// Pasted or lifted pixels that can still be moved, scaled, turned and
/// flipped: `src` drawn into the box `bx`. The layer shows them over
/// `base` (clipped to the canvas and its faces); the canvas draws them
/// whole on top until they're dropped.
#[derive(Clone)]
pub struct Floating {
    pub stack: u64,
    pub layer: u64,
    /// The layer before the paste or lift (Esc puts it back).
    pub orig: Arc<Vec<Px>>,
    /// The selection then.
    pub sel0: Option<Sel>,
    /// The layer under the floating pixels (a lift leaves a hole).
    pub base: Arc<Vec<Px>>,
    pub src: Vec<Px>,
    /// Which source pixels were selected (none: all; a lasso or wand
    /// selection isn't a full rectangle).
    pub src_mask: Option<Vec<bool>>,
    pub sw: u32,
    pub sh: u32,
    pub bx: XfBox,
    /// Turn with RotSprite (smooth pixel-art rotation) rather than plain
    /// nearest neighbour.
    pub smooth: bool,
    /// RotSprite's 8× enlarged source (and mask), made when first needed.
    pub big: Option<(u32, Vec<Px>, Vec<bool>)>,
    /// Changes with every edit (the overlay texture follows it).
    pub rev: u64,
    /// The pixels as drawn now: their bounds and colours.
    pub out: (IRect, Vec<Px>),
    /// Which of them are selected.
    pub out_mask: Vec<bool>,
    /// The layer pixels last drawn (anything else changed it: dropped).
    pub shown: Option<Arc<Vec<Px>>>,
}

impl Floating {
    #[allow(clippy::too_many_arguments)]
    pub fn new(stack: u64, layer: u64, orig: Arc<Vec<Px>>, base: Arc<Vec<Px>>, src: Vec<Px>, sw: u32, sh: u32, at: [i32; 2]) -> Floating {
        let bx = XfBox::of(IRect { x0: at[0], y0: at[1], x1: at[0] + sw as i32, y1: at[1] + sh as i32 });
        let mut f = Floating {
            stack,
            layer,
            orig,
            sel0: None,
            base,
            src,
            src_mask: None,
            sw,
            sh,
            bx,
            smooth: false,
            big: None,
            rev: 0,
            out: (IRect { x0: 0, y0: 0, x1: 0, y1: 0 }, Vec::new()),
            out_mask: Vec::new(),
            shown: None,
        };
        f.render();
        f
    }

    /// The source changed: drop what was made from it.
    pub fn src_changed(&mut self) {
        self.big = None;
    }

    /// Whether the box is turned by other than a multiple of 90°.
    fn oblique(&self) -> bool {
        let q = self.bx.angle / std::f32::consts::FRAC_PI_2;
        (q - q.round()).abs() > 1e-4
    }

    /// The selection the floating pixels make on a `w` × `h` canvas.
    pub fn selection(&self, w: u32, h: u32) -> Option<Sel> {
        let b = self.out.0;
        if self.src_mask.is_none() && self.bx.angle == 0.0 {
            let r = b.clip(w, h);
            return (!r.is_empty()).then(|| Sel::rect(r, w));
        }
        let mut m = vec![false; (w * h) as usize];
        let bw = b.width().max(0);
        for y in b.y0.max(0)..b.y1.min(h as i32) {
            for x in b.x0.max(0)..b.x1.min(w as i32) {
                m[(y as u32 * w + x as u32) as usize] = self.out_mask[((y - b.y0) * bw + (x - b.x0)) as usize];
            }
        }
        Sel::from_mask(m, w, h)
    }

    /// Redraw `out` (nearest neighbour: each pixel takes the source pixel
    /// under its centre; RotSprite when smooth and turned).
    pub fn render(&mut self) {
        let b = self.bx.bounds();
        let (bw, bh) = (b.width().max(0) as usize, b.height().max(0) as usize);
        let mut px = vec![[0u8; 4]; bw * bh];
        let mut mask = vec![false; bw * bh];
        let [w, h] = self.bx.size();
        if self.smooth && self.oblique() && self.big.is_none() && self.sw * self.sh <= 256 * 256 {
            self.big = Some(rotsprite_source(&self.src, self.src_mask.as_deref(), self.sw, self.sh));
        }
        let big = self.big.as_ref().filter(|_| self.smooth && self.oblique());
        if w > 0.0 && h > 0.0 && self.sw > 0 && self.sh > 0 {
            let (k, src, smask, sw, sh) = match big {
                Some((k, p, m)) => (*k, p.as_slice(), Some(m.as_slice()), self.sw * k, self.sh * k),
                None => (1, self.src.as_slice(), self.src_mask.as_deref(), self.sw, self.sh),
            };
            let _ = k;
            let (kx, ky) = (sw as f32 / w, sh as f32 / h);
            for y in 0..bh {
                for x in 0..bw {
                    let p = [b.x0 as f32 + x as f32 + 0.5, b.y0 as f32 + y as f32 + 0.5];
                    let l = self.bx.to_local(p);
                    let (u, v) = (l[0] + w / 2.0, l[1] + h / 2.0);
                    if u < 0.0 || v < 0.0 || u >= w || v >= h {
                        continue;
                    }
                    let sx = ((u * kx) as u32).min(sw - 1);
                    let sy = ((v * ky) as u32).min(sh - 1);
                    let i = (sy * sw + sx) as usize;
                    if smask.is_none_or(|m| m[i]) {
                        px[y * bw + x] = src[i];
                        mask[y * bw + x] = true;
                    }
                }
            }
        }
        self.out = (b, px);
        self.out_mask = mask;
        self.rev += 1;
    }

    /// `base` with the pixels drawn over it (whole: no mask).
    pub fn composite(&self, w: u32, h: u32) -> Vec<Px> {
        let mut px = (*self.base).clone();
        let (b, out) = &self.out;
        let bw = b.width().max(0);
        for y in b.y0.max(0)..b.y1.min(h as i32) {
            for x in b.x0.max(0)..b.x1.min(w as i32) {
                let s = out[((y - b.y0) * bw + (x - b.x0)) as usize];
                if s[3] != 0 {
                    let d = (y * w as i32 + x) as usize;
                    px[d] = over(px[d], s, 1.0);
                }
            }
        }
        px
    }
}

impl Default for Session {
    fn default() -> Self {
        Session {
            tabs: Vec::new(),
            stack: None,
            patch: None,
            tool: Tool::Pencil,
            ruler: None,
            size: 1,
            mirror: [false; 2],
            filled: false,
            ink: Ink::Simple,
            round: false,
            pixel_perfect: true,
            contiguous: true,
            fill_all: false,
            pick_layer: false,
            shape_forward: true,
            zoom: 8.0,
            pan: egui::Vec2::ZERO,
            fit: true,
            sel: None,
            drag: Drag::None,
            select_end: None,
            last: None,
            textures: None,
            preview_cam: Default::default(),
            show_preview: true,
            renaming: None,
            opacity_edit: false,
            clip: None,
            floating: None,
            last_sel: None,
            visible: None,
            float_tex: None,
            clip_note: None,
            mask: None,
            fx: None,
            fx_params: Default::default(),
            panes: Vec::new(),
            tab_drag: None,
            tex_cache: Default::default(),
        }
    }
}

/// Canvas textures and what they were made from.
#[derive(Clone)]
pub struct Textures {
    pub key: u64,
    pub layers: egui::TextureHandle,
    pub under: egui::TextureHandle,
    pub around: egui::TextureHandle,
    /// Cells with nothing to paint (no face there), hatched.
    pub blocked: egui::TextureHandle,
    /// Projections: deeper faces shaded.
    pub depth: egui::TextureHandle,
    /// Extra cells of context drawn around the patch.
    pub margin: u32,
}

/// Cells of model shown faded around the canvas.
pub const MARGIN: u32 = 12;

impl App {
    pub fn pixel_stack(&self) -> Option<&Stack> {
        let id = self.pixel.stack?;
        self.doc.pixel.iter().find(|s| s.id == id)
    }

    pub fn pixel_stack_mut(&mut self) -> Option<&mut Stack> {
        let id = self.pixel.stack?;
        self.doc.pixel.iter_mut().find(|s| s.id == id)
    }

    /// Enter the Pixel mode on the patch under `pick`: its stack if it
    /// still matches the model, otherwise a new one (flattening the old).
    pub fn enter_pixel(&mut self, pick: &crate::viewport::Pick) -> bool {
        let Some(id) = pick.obj else {
            self.notify("Point at a flat surface or plane of an object");
            return false;
        };
        let Some(o) = self.doc.get(id) else { return false };
        let cam_up = self.camera.up();
        let Some(fresh) = crate::patch::Patch::at_pick(o, pick, cam_up) else {
            self.notify("Nothing flat to edit here");
            return false;
        };
        // An earlier stack covering this spot keeps its own orientation; it's
        // reused if the surface is the same shape and the model still shows
        // its layers, otherwise it's flattened (dropped: the model has the
        // result).
        let cell = cell_of(pick, o.offset);
        let mut flattened = false;
        let mut reuse = None;
        let old: Vec<Stack> = self.doc.pixel.iter().filter(|s| s.patch.same_surface(&fresh) && s.patch.pixel_of(cell).is_some()).cloned().collect();
        let mut drop = Vec::new();
        for stack in old {
            let op = stack.patch;
            let again = crate::patch::Patch::at_pick(o, pick, op.up.as_vec3());
            if reuse.is_none() && again == Some(op) && stack.valid(&o.vol) {
                reuse = Some(stack.id);
                continue;
            }
            flattened |= stack.layers.len() > 1;
            drop.push(stack.id);
        }
        self.doc.pixel.retain(|s| !drop.contains(&s.id));
        // Their tabs go too (the new stack covers the same surface).
        if self.pixel.stack.is_some_and(|s| drop.contains(&s)) {
            self.pixel.stack = None;
        }
        self.pixel.tabs.retain(|t| !drop.contains(&t.stack));
        let sid = match reuse {
            Some(s) => s,
            None => {
                let sid = self.doc.alloc_id();
                let o = self.doc.get(id).unwrap();
                let stack = Stack::from_model(sid, fresh, &o.vol);
                self.doc.pixel.push(stack);
                sid
            }
        };
        if flattened {
            self.notify("The model changed under the layers, so they were flattened");
        }
        self.open_pixel_stack(sid);
        true
    }

    /// Paint a whole side of object `obj` at once: each pixel is the first
    /// face seen from side `dir` (a projection), in its own tab.
    pub fn enter_projection(&mut self, obj: u64, dir: usize) -> bool {
        let Some(o) = self.doc.get(obj) else { return false };
        let up = self.camera.up();
        let Some(fresh) = crate::patch::Patch::projection(obj, &o.vol, dir, up) else {
            self.notify("The object is empty: nothing to project onto");
            return false;
        };
        // An earlier projection of this side is reused if the model still
        // shows its layers and the object kept its bounds.
        let same = |p: &crate::patch::Patch| p.obj == obj && p.kind == fresh.kind;
        let mut reuse = None;
        let mut drop = Vec::new();
        let mut flattened = false;
        for s in self.doc.pixel.iter().filter(|s| same(&s.patch)) {
            // (Its orientation may differ: the size may be swapped.)
            let fits = s.patch.size == fresh.size || s.patch.size == [fresh.size[1], fresh.size[0]];
            let bounds_same = s.patch.layer == fresh.layer && s.patch.depth == fresh.depth && fits;
            if reuse.is_none() && bounds_same && s.valid(&o.vol) {
                reuse = Some(s.id);
            } else {
                flattened |= s.layers.len() > 1;
                drop.push(s.id);
            }
        }
        self.doc.pixel.retain(|s| !drop.contains(&s.id));
        if self.pixel.stack.is_some_and(|s| drop.contains(&s)) {
            self.pixel.stack = None;
        }
        self.pixel.tabs.retain(|t| !drop.contains(&t.stack));
        let sid = match reuse {
            Some(s) => s,
            None => {
                let sid = self.doc.alloc_id();
                let o = self.doc.get(obj).unwrap();
                let stack = Stack::from_model(sid, fresh, &o.vol);
                self.doc.pixel.push(stack);
                sid
            }
        };
        if flattened {
            self.notify("The model changed under the layers, so they were flattened");
        }
        self.ui.surface_pick = false;
        self.open_pixel_stack(sid);
        true
    }

    /// The side of an object that faces the camera most.
    pub fn facing_side(&self) -> usize {
        let b = self.camera.back();
        let a = (0..3).max_by(|i, j| b[*i].abs().total_cmp(&b[*j].abs())).unwrap_or(2);
        a * 2 + if b[a] > 0.0 { 0 } else { 1 }
    }

    /// Show stack `sid` in the Pixel mode, in its tab (a new one if it
    /// isn't open).
    pub fn open_pixel_stack(&mut self, sid: u64) {
        if self.pixel.stack != Some(sid) {
            // What's floating or being previewed is kept as it is.
            if self.pixel.stack.is_some() {
                crate::ui::pixel_canvas::drop_floating(self);
                crate::ui::pixel_fx::ok(self);
            }
            self.park_pixel_view();
            let prev = self.pixel.stack;
            let patch = self.doc.pixel.iter().find(|s| s.id == sid).map(|s| s.patch);
            let view = match self.pixel.tabs.iter().find(|t| t.stack == sid) {
                Some(v) => v.clone(),
                None => {
                    let Some(patch) = patch else { return };
                    self.pixel.stack = Some(sid);
                    // After the active tab, in its pane.
                    let prev_i = prev.and_then(|p| self.pixel.tabs.iter().position(|t| t.stack == p));
                    let pane = prev_i.map(|i| self.pixel.tabs[i].pane).unwrap_or(0);
                    let v = View { stack: sid, patch, zoom: 8.0, pan: egui::Vec2::ZERO, fit: true, sel: None, last: None, preview_cam: Default::default(), pane };
                    let at = prev_i.map(|i| i + 1).unwrap_or(self.pixel.tabs.len());
                    self.pixel.tabs.insert(at, v.clone());
                    View { preview_cam: self.preview_camera(), ..v }
                }
            };
            let s = &mut self.pixel;
            s.stack = Some(sid);
            s.patch = patch.or(Some(view.patch));
            s.zoom = view.zoom;
            s.pan = view.pan;
            s.fit = view.fit;
            s.sel = view.sel;
            s.last = view.last;
            s.preview_cam = view.preview_cam;
            s.drag = Drag::None;
            s.select_end = None;
            // The textures go with their tab (another pane may show it).
            if let (Some(p), Some(t)) = (prev, s.textures.take()) {
                s.tex_cache.insert(p, t);
            }
            s.textures = s.tex_cache.remove(&sid);
            s.renaming = None;
            s.opacity_edit = false;
            s.floating = None;
            if let Some(p) = s.panes.get_mut(view.pane) {
                p.shown = sid;
            }
        }
        self.normalize_panes();
        self.mode = Mode::Pixel;
        self.drag = crate::app::Drag::None;
        self.hover = None;
        self.ghosts.clear_all();
    }

    /// Which pixels of the active stack can hold colour (faces only exist
    /// on some cells); `None` when all can (planes are added anywhere).
    pub fn pixel_mask(&mut self) -> Option<Arc<Vec<bool>>> {
        let s = self.pixel_stack()?;
        if matches!(s.patch.kind, crate::patch::Kind::Planes) {
            return None;
        }
        let o = self.doc.get(s.patch.obj)?;
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (s.id, o.vol.rev, s.patch.origin, s.patch.size).hash(&mut h);
            h.finish()
        };
        if let Some((k, m)) = &self.pixel.mask {
            if *k == key {
                return Some(m.clone());
            }
        }
        let m = Arc::new(paint_mask(s, &o.vol)?);
        self.pixel.mask = Some((key, m.clone()));
        Some(m)
    }

    /// Note the open tabs in the document, for saving.
    pub fn store_pixel_tabs(&mut self) {
        self.doc.pixel_tabs = crate::document::PixelTabs {
            tabs: self.pixel.tabs.iter().map(|t| t.stack).collect(),
            active: self.pixel.stack,
            open: self.mode == Mode::Pixel,
            panes: self.pixel.tabs.iter().map(|t| t.pane).collect(),
            widths: self.pixel.panes.iter().map(|p| p.frac).collect(),
            shown: self.pixel.panes.iter().map(|p| p.shown).collect(),
        };
    }

    /// Reopen the tabs a loaded document was saved with.
    pub fn restore_pixel_tabs(&mut self) {
        let t = self.doc.pixel_tabs.clone();
        for id in &t.tabs {
            if self.doc.pixel.iter().any(|s| s.id == *id) {
                self.open_pixel_stack(*id);
            }
        }
        // The panes they were in.
        if t.panes.len() == t.tabs.len() {
            for (id, pane) in t.tabs.iter().zip(&t.panes) {
                if let Some(v) = self.pixel.tabs.iter_mut().find(|v| v.stack == *id) {
                    v.pane = *pane;
                }
            }
            let n = t.panes.iter().max().map(|m| m + 1).unwrap_or(1);
            self.pixel.panes = (0..n).map(|i| Pane { shown: t.shown.get(i).copied().unwrap_or(0), frac: t.widths.get(i).copied().unwrap_or(0.0) }).collect();
            self.normalize_panes();
        }
        if let Some(a) = t.active.filter(|id| self.pixel.tabs.iter().any(|v| v.stack == *id)) {
            self.open_pixel_stack(a);
        }
        if !t.open || self.pixel.tabs.is_empty() {
            self.exit_pixel();
        }
    }

    /// Store the active tab's view in its tab.
    fn park_pixel_view(&mut self) {
        let s = &mut self.pixel;
        let (Some(sid), Some(patch)) = (s.stack, s.patch) else { return };
        let pane = s.tabs.iter().find(|t| t.stack == sid).map(|t| t.pane).unwrap_or(0);
        let v = View { stack: sid, patch, zoom: s.zoom, pan: s.pan, fit: s.fit, sel: s.sel.clone(), last: s.last, preview_cam: s.preview_cam, pane };
        match s.tabs.iter_mut().find(|t| t.stack == sid) {
            Some(t) => *t = v,
            None => s.tabs.push(v),
        }
    }

    /// The pane with the active tab.
    pub fn focused_pane(&self) -> usize {
        self.pixel.stack.and_then(|sid| self.pixel.tabs.iter().find(|t| t.stack == sid)).map(|t| t.pane).unwrap_or(0)
    }

    /// Panes tidied after tabs moved or closed: empty ones go, numbers
    /// close up, each shows one of its tabs and the widths add up to 1.
    pub fn normalize_panes(&mut self) {
        let s = &mut self.pixel;
        let n = s.tabs.iter().map(|t| t.pane + 1).max().unwrap_or(0);
        s.panes.resize(n.max(s.panes.len()), Pane { shown: 0, frac: 0.0 });
        let used: Vec<usize> = (0..s.panes.len()).filter(|p| s.tabs.iter().any(|t| t.pane == *p)).collect();
        let mut panes: Vec<Pane> = used.iter().map(|p| s.panes[*p]).collect();
        for t in s.tabs.iter_mut() {
            t.pane = used.iter().position(|p| *p == t.pane).unwrap_or(0);
        }
        for (i, p) in panes.iter_mut().enumerate() {
            let mine: Vec<u64> = s.tabs.iter().filter(|t| t.pane == i).map(|t| t.stack).collect();
            if !mine.contains(&p.shown) {
                p.shown = mine[0];
            }
            if !(p.frac > 0.0) {
                p.frac = 1.0 / used.len() as f32;
            }
        }
        // The active tab is what its pane shows.
        if let Some(sid) = s.stack {
            if let Some(t) = s.tabs.iter().find(|t| t.stack == sid) {
                panes[t.pane].shown = sid;
            }
        }
        let total: f32 = panes.iter().map(|p| p.frac).sum();
        for p in panes.iter_mut() {
            p.frac /= total;
        }
        s.panes = panes;
        let shown: Vec<u64> = s.panes.iter().map(|p| p.shown).collect();
        s.tex_cache.retain(|k, _| shown.contains(k));
    }

    /// Move tab `sid` into another pane or a new one beside a pane, and
    /// make it the active tab.
    pub fn move_pixel_tab(&mut self, sid: u64, to: TabDrop) {
        self.park_pixel_view();
        let Some(i) = self.pixel.tabs.iter().position(|t| t.stack == sid) else { return };
        let from = self.pixel.tabs[i].pane;
        let alone = self.pixel.tabs.iter().filter(|t| t.pane == from).count() == 1;
        let pane = match to {
            TabDrop::Into(p) if p == from || p >= self.pixel.panes.len() => return,
            TabDrop::Into(p) => p,
            // Splitting a pane with only this tab beside itself changes nothing.
            TabDrop::Split { pane, .. } if pane == from && alone => return,
            TabDrop::Split { pane, right } => {
                let at = if right { pane + 1 } else { pane };
                let half = self.pixel.panes.get(pane).map(|p| p.frac / 2.0).unwrap_or(0.5);
                if let Some(p) = self.pixel.panes.get_mut(pane) {
                    p.frac = half;
                }
                for t in self.pixel.tabs.iter_mut().filter(|t| t.pane >= at) {
                    t.pane += 1;
                }
                self.pixel.panes.insert(at, Pane { shown: sid, frac: half });
                // Both halves fit their pictures to the new width.
                for t in self.pixel.tabs.iter_mut() {
                    t.fit = true;
                }
                self.pixel.fit = true;
                at
            }
        };
        let mut v = self.pixel.tabs.remove(i);
        v.pane = pane;
        self.pixel.tabs.push(v);
        if let Some(p) = self.pixel.panes.get_mut(pane) {
            p.shown = sid;
        }
        if self.pixel.stack == Some(sid) {
            self.pixel.fit |= matches!(to, TabDrop::Split { .. });
            self.normalize_panes();
        } else {
            self.open_pixel_stack(sid);
        }
    }

    /// Close a tab; closing the active one shows its neighbour, or goes
    /// back to the Model mode when it was the last.
    pub fn close_pixel_tab(&mut self, sid: u64) {
        let Some(i) = self.pixel.tabs.iter().position(|t| t.stack == sid) else { return };
        let pane = self.pixel.tabs.remove(i).pane;
        self.pixel.tex_cache.remove(&sid);
        if self.pixel.stack != Some(sid) {
            self.normalize_panes();
            return;
        }
        self.pixel.stack = None;
        self.pixel.patch = None;
        self.pixel.textures = None;
        self.pixel.drag = Drag::None;
        // Its neighbour in the same pane, else what another pane shows.
        let same = self.pixel.tabs.iter().enumerate().filter(|(_, t)| t.pane == pane).min_by_key(|(j, _)| (*j as i64 - i as i64).abs()).map(|(_, t)| t.stack);
        let other = self.pixel.panes.iter().map(|p| p.shown).find(|s| self.pixel.tabs.iter().any(|t| t.stack == *s));
        match same.or(other) {
            Some(next) => self.open_pixel_stack(next),
            None => self.exit_pixel(),
        }
    }

    /// Another document comes in: back to Model, forgetting the patch
    /// (its ids mean nothing in the other document).
    pub fn leave_pixel_document(&mut self) {
        self.exit_pixel();
        self.pixel.tabs.clear();
        self.pixel.panes.clear();
        self.pixel.tex_cache.clear();
        self.pixel.stack = None;
        self.pixel.patch = None;
        self.pixel.textures = None;
        self.pixel.sel = None;
        self.pixel.last = None;
    }

    /// Back to modelling.
    pub fn exit_pixel(&mut self) {
        self.pixel.drag = Drag::None;
        self.mode = Mode::Model;
    }

    /// The Pixel mode's stack still exists and matches the model; if
    /// not (undo, or the object went), rebuild it or leave the mode.
    pub fn check_pixel_stack(&mut self) {
        if self.mode != Mode::Pixel {
            return;
        }
        let Some(stack) = self.pixel_stack().cloned() else {
            // Undone past its creation: a fresh one from the model, same place.
            let (Some(sid), Some(patch)) = (self.pixel.stack, self.pixel.patch) else {
                self.exit_pixel();
                return;
            };
            match self.doc.get(patch.obj) {
                Some(o) => {
                    let s = Stack::from_model(sid, patch, &o.vol);
                    self.doc.pixel.push(s);
                }
                None => self.close_pixel_tab(sid),
            }
            return;
        };
        let Some(o) = self.doc.get(stack.patch.obj) else {
            self.doc.pixel.retain(|s| s.id != stack.id);
            self.close_pixel_tab(stack.id);
            return;
        };
        if matches!(self.pixel.drag, Drag::None) && !stack.valid(&o.vol) {
            let fresh = Stack::from_model(stack.id, stack.patch, &o.vol);
            if let Some(s) = self.pixel_stack_mut() {
                *s = fresh;
            }
            self.notify("The model changed under the layers, so they were flattened");
        }
    }

    /// Push the stack's composite into the model.
    pub fn sync_pixel(&mut self) -> usize {
        let Some(stack) = self.pixel_stack().cloned() else { return 0 };
        match self.doc.get_mut(stack.patch.obj) {
            Some(o) => stack.apply(&mut o.vol),
            None => 0,
        }
    }

    /// Change the stack (one undo step), then update the model.
    pub fn edit_pixel_stack(&mut self, label: &str, f: impl FnOnce(&mut Stack) -> bool) {
        let Some(mut s) = self.pixel_stack().cloned() else { return };
        if !f(&mut s) {
            return;
        }
        self.checkpoint(label);
        if let Some(t) = self.pixel_stack_mut() {
            *t = s;
        }
        self.sync_pixel();
    }

    /// A camera looking at the patch from the side it's edited from.
    pub fn preview_camera(&self) -> crate::camera::Camera {
        let mut cam = self.camera;
        let Some(s) = self.pixel_stack() else { return cam };
        let Some(o) = self.doc.get(s.patch.obj) else { return cam };
        let mut n = Vec3::ZERO;
        n[s.patch.axis] = s.patch.side as f32;
        // Mostly face on, turned a little so the depth shows.
        let side = Vec3::new(n.z, 0.0, -n.x);
        let dir = (n + side * 0.45 + Vec3::Y * if n.y == 0.0 { 0.35 } else { 0.0 }).normalize();
        cam.pitch = dir.y.clamp(-1.0, 1.0).asin().clamp(-1.45, 1.45);
        cam.yaw = if n.y.abs() > 0.5 { 0.6 } else { dir.x.atan2(dir.z) };
        if let Some((lo, hi)) = o.world_bounds() {
            cam.frame(lo.as_vec3(), hi.as_vec3());
            cam.distance *= 1.1;
        }
        cam
    }
}

fn cell_of(pick: &crate::viewport::Pick, off: IVec3) -> IVec3 {
    match pick.hit.plane {
        Some(k) => k.pos - off,
        None => pick.hit.cell - off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::rgb;

    fn slab() -> Volume {
        let mut v = Volume::default();
        for x in 0..4 {
            for z in 0..3 {
                v.set(IVec3::new(x, 0, z), rgb(100, 100, 100));
            }
        }
        v
    }

    fn top(vol: &Volume) -> Patch {
        Patch::of_faces(1, vol, IVec3::ZERO, 2, Vec3::NEG_Z).unwrap()
    }

    #[test]
    fn layers_composite_into_the_model() {
        let mut vol = slab();
        let mut s = Stack::from_model(7, top(&vol), &vol);
        assert!(s.valid(&vol));
        s.add_layer();
        assert_eq!(s.active, 1);
        let (w, h) = (s.w(), s.h());
        {
            let px = Arc::make_mut(&mut s.layers[1].px);
            let mut c = Canvas::new(px, w, h);
            c.mirror = [true, false];
            c.put(0, 0, [255, 0, 0, 255]);
        }
        assert!(!s.valid(&vol));
        assert_eq!(s.apply(&mut vol), 2);
        assert!(s.valid(&vol));
        // Mirrored to x = 3; seen from above u = +x, v = +z.
        assert_eq!(vol.face_color(IVec3::new(3, 0, 0), 2), rgb(255, 0, 0));
        // Hiding the layer brings the voxel colour back.
        s.layers[1].visible = false;
        assert_eq!(s.apply(&mut vol), 2);
        assert_eq!(vol.face_color(IVec3::new(3, 0, 0), 2), rgb(100, 100, 100));
    }

    #[test]
    fn a_model_edit_invalidates_the_stack() {
        let mut vol = slab();
        let mut s = Stack::from_model(7, top(&vol), &vol);
        s.add_layer();
        Arc::make_mut(&mut s.layers[1].px)[5] = [0, 0, 255, 255];
        s.apply(&mut vol);
        assert!(s.valid(&vol));
        vol.set_face(IVec3::new(2, 0, 2), 2, rgb(1, 1, 1));
        assert!(!s.valid(&vol));
    }

    #[test]
    fn merge_and_flatten_keep_the_look() {
        let vol = slab();
        let mut s = Stack::from_model(1, top(&vol), &vol);
        s.add_layer();
        Arc::make_mut(&mut s.layers[1].px)[0] = [0, 0, 255, 128];
        s.layers[1].opacity = 0.5;
        let before = s.composite();
        let mut m = s.clone();
        assert!(m.merge_down());
        assert_eq!(m.layers.len(), 1);
        assert_eq!(m.composite(), before);
        s.flatten();
        assert_eq!(s.composite(), before);
    }

    #[test]
    fn inks_and_brushes() {
        assert_eq!(footprint(3, true).count(), 5);
        assert_eq!(footprint(3, false).count(), 9);
        assert_eq!(footprint(4, true).count(), 12);
        let ramp = [[10, 0, 0, 255], [20, 0, 0, 255], [30, 0, 0, 255]];
        let mut px = vec![[10, 0, 0, 255], [30, 0, 0, 255], [0, 0, 0, 0], [99, 0, 0, 255]];
        let mut touched = vec![false; 4];
        let mut c = Canvas::new(&mut px, 4, 1);
        c.ink = Ink::Shading;
        c.ramp = &ramp;
        c.touched = Some(&mut touched);
        c.line([0, 0], [3, 0], 1, [0; 4]);
        // Twice over the same pixels in one stroke steps them once.
        c.line([0, 0], [3, 0], 1, [0; 4]);
        assert_eq!(px, vec![[20, 0, 0, 255], [30, 0, 0, 255], [0, 0, 0, 0], [99, 0, 0, 255]]);
        let mut px = vec![[0, 0, 0, 0], [1, 1, 1, 200]];
        let mut c = Canvas::new(&mut px, 2, 1);
        c.ink = Ink::LockAlpha;
        c.line([0, 0], [1, 0], 1, [255, 0, 0, 255]);
        assert_eq!(px, vec![[0, 0, 0, 0], [255, 0, 0, 200]]);
        let mut px = vec![[0, 0, 255, 255]];
        Canvas::new(&mut px, 1, 1).put(0, 0, [255, 0, 0, 128]);
        assert!(px[0][0] > 100 && px[0][2] > 100 && px[0][3] == 255);
    }

    #[test]
    fn shapes() {
        assert_eq!(line_points([0, 0], [3, 1]).len(), 4);
        let mut px = vec![[0u8; 4]; 64];
        let mut c = Canvas::new(&mut px, 8, 8);
        c.clip = Some(Sel::rect(IRect { x0: 0, y0: 0, x1: 4, y1: 8 }, 4));
        c.rect(IRect { x0: 0, y0: 0, x1: 8, y1: 8 }, true, 1, [9, 9, 9, 255]);
        assert_eq!(px.iter().filter(|p| p[3] == 255).count(), 32);
        let ring = ellipse_points(IRect { x0: 0, y0: 0, x1: 7, y1: 7 }, false);
        let disc = ellipse_points(IRect { x0: 0, y0: 0, x1: 7, y1: 7 }, true);
        assert!(ring.len() < disc.len() && ring.contains(&(3, 0)));
        let mut px = vec![[0u8; 4]; 16];
        px[5] = [1, 1, 1, 255];
        let mut c = Canvas::new(&mut px, 4, 4);
        c.fill(0, 0, [2, 2, 2, 255], true, None);
        assert_eq!(px.iter().filter(|p| p[0] == 2).count(), 15);
        // Not contiguous: every pixel of that colour, even cut off.
        let mut px = vec![[0u8; 4]; 9];
        px[1] = [5, 5, 5, 255];
        px[3] = [5, 5, 5, 255];
        px[4] = [5, 5, 5, 255];
        px[8] = [5, 5, 5, 255];
        Canvas::new(&mut px, 3, 3).fill(1, 0, [7, 7, 7, 255], false, None);
        assert_eq!(px.iter().filter(|p| p[0] == 7).count(), 4);
    }
}
