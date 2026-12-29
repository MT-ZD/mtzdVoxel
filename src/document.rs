//! Document model: a scale (voxels per meter), a list of voxel objects
//! (each a sparse volume with planes, placed at an integer offset), CAD
//! sketches and the colour palette. Volumes share chunks through `Arc`, so
//! cloning the document for undo is cheap.

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::sketch::Sketch;
use crate::voxel::{Color, Volume};

// ---------------------------------------------------------------------------
// Colour (shared with mtzdVector / mtzdRaster)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[allow(dead_code)]
impl Rgba {
    pub const BLACK: Rgba = Rgba::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Rgba = Rgba::rgb(1.0, 1.0, 1.0);
    pub const TRANSPARENT: Rgba = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Rgba { r, g, b, a: 1.0 }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let h = hex.trim().trim_start_matches('#');
        let p = |s: &str| u8::from_str_radix(s, 16).ok().map(|v| v as f32 / 255.0);
        match h.len() {
            3 => {
                let c: Vec<char> = h.chars().collect();
                Some(Rgba::rgb(p(&format!("{0}{0}", c[0]))?, p(&format!("{0}{0}", c[1]))?, p(&format!("{0}{0}", c[2]))?))
            }
            6 => Some(Rgba::rgb(p(&h[0..2])?, p(&h[2..4])?, p(&h[4..6])?)),
            8 => Some(Rgba { r: p(&h[0..2])?, g: p(&h[2..4])?, b: p(&h[4..6])?, a: p(&h[6..8])? }),
            _ => None,
        }
    }

    pub fn to_hex(&self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}", c(self.r), c(self.g), c(self.b))
    }

    pub fn to_color32(&self, opacity: f32) -> egui::Color32 {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        egui::Color32::from_rgba_unmultiplied(c(self.r), c(self.g), c(self.b), c(self.a * opacity))
    }

    pub fn to_u8(&self) -> [u8; 4] {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }

    pub fn from_u8(p: [u8; 4]) -> Self {
        Rgba { r: p[0] as f32 / 255.0, g: p[1] as f32 / 255.0, b: p[2] as f32 / 255.0, a: p[3] as f32 / 255.0 }
    }

    /// Premultiplied [r, g, b, a].
    pub fn premul(&self) -> [f32; 4] {
        [self.r * self.a, self.g * self.a, self.b * self.a, self.a]
    }

    pub fn lerp(self, o: Rgba, t: f32) -> Rgba {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Rgba { r: m(self.r, o.r), g: m(self.g, o.g), b: m(self.b, o.b), a: m(self.a, o.a) }
    }

    pub fn with_alpha(mut self, a: f32) -> Self {
        self.a = a;
        self
    }

    pub fn luma(&self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}


impl Rgba {
    /// As a packed opaque voxel colour.
    pub fn voxel(&self) -> Color {
        let [r, g, b, _] = self.to_u8();
        crate::voxel::rgb(r, g, b)
    }

    pub fn from_voxel(c: Color) -> Rgba {
        let [r, g, b, _] = crate::voxel::unpack(c);
        Rgba::from_u8([r, g, b, 255])
    }
}

// ---------------------------------------------------------------------------
// Objects
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct Object {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// World position of the object's cell (0, 0, 0).
    pub offset: IVec3,
    pub vol: Volume,
    /// Custom origin (pivot) in local voxel units, e.g. (2.5, 0, 2.5) for
    /// the bottom centre of cell (2, 0, 2). Exports put the node there and
    /// rotations turn about it; None uses the export's pivot setting.
    pub pivot: Option<Vec3>,
}

impl Object {
    pub fn new(id: u64, name: impl Into<String>) -> Object {
        Object { id, name: name.into(), visible: true, locked: false, offset: IVec3::ZERO, vol: Volume::default(), pivot: None }
    }

    /// The custom origin in world voxel units.
    pub fn world_pivot(&self) -> Option<Vec3> {
        self.pivot.map(|p| p + self.offset.as_vec3())
    }

    /// Replace the volume with `t(vol)` (a rotate / flip that keeps the
    /// bounds' minimum corner, like `tools::rotate90`), turning about the
    /// custom origin when there is one: `map` gives where a local point
    /// lands, given the old bounds. The origin stays put in the world.
    pub fn transform(&mut self, t: &crate::tools::Turn) {
        let bounds = self.vol.bounds();
        self.vol = t.apply(&self.vol);
        let (Some(p), Some((lo, hi))) = (self.pivot, bounds) else { return };
        let q = t.map_point(lo, hi, p);
        let world = p + self.offset.as_vec3();
        let d = p - q;
        self.offset += IVec3::new(d.x.round() as i32, d.y.round() as i32, d.z.round() as i32);
        self.pivot = Some(world - self.offset.as_vec3());
    }

    /// World bounds (min cell, max cell + 1).
    pub fn world_bounds(&self) -> Option<(IVec3, IVec3)> {
        self.vol.bounds().map(|(a, b)| (a + self.offset, b + self.offset))
    }
}

/// The default palette: a compact game-art ramp set.
pub const DEFAULT_PALETTE: [&str; 40] = [
    "1a1c2c", "333c57", "566c86", "94b0c2", "f4f4f4", "ffffff", "3b2b22", "5d4037", //
    "8d6e63", "c69c6d", "e8c39e", "f2e1c7", "29366f", "3b5dc9", "41a6f6", "73eff7", //
    "257179", "38b764", "a7f070", "d8f5a2", "5d275d", "b13e53", "ef7d57", "ffcd75", //
    "7a3045", "c0504d", "e57373", "ffb3a7", "4a3a6a", "7e57c2", "b39ddb", "e1bee7", //
    "6d4c1f", "a1887f", "bcaaa4", "d7ccc8", "424242", "757575", "9e9e9e", "e0e0e0",
];

/// Size reference shown in the viewport (not editable, not exported).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RefKind {
    /// Two 1 m cubes stacked.
    Cubes,
    /// A 1.8 m mannequin.
    #[default]
    Humanoid,
}

impl RefKind {
    pub fn label(self) -> &'static str {
        match self {
            RefKind::Cubes => "Two 1 m cubes",
            RefKind::Humanoid => "Humanoid 1.8 m",
        }
    }

    /// Boxes in meters, (min, max), around the base centre.
    pub fn boxes(self) -> Vec<([f32; 3], [f32; 3])> {
        match self {
            RefKind::Cubes => vec![([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]), ([-0.5, 1.0, -0.5], [0.5, 2.0, 0.5])],
            RefKind::Humanoid => vec![
                ([-0.19, 0.0, -0.08], [-0.03, 0.86, 0.08]),
                ([0.03, 0.0, -0.08], [0.19, 0.86, 0.08]),
                ([-0.2, 0.86, -0.1], [0.2, 1.0, 0.1]),
                ([-0.22, 1.0, -0.11], [0.22, 1.46, 0.11]),
                ([-0.32, 0.78, -0.06], [-0.23, 1.44, 0.06]),
                ([0.23, 0.78, -0.06], [0.32, 1.44, 0.06]),
                ([-0.05, 1.46, -0.05], [0.05, 1.55, 0.05]),
                ([-0.1, 1.55, -0.11], [0.1, 1.8, 0.11]),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reference {
    pub kind: RefKind,
    pub visible: bool,
    /// Base centre in voxel units.
    pub pos: [i32; 3],
}

impl Default for Reference {
    fn default() -> Self {
        Reference { kind: RefKind::Humanoid, visible: true, pos: [-24, 0, 0] }
    }
}

impl Reference {
    /// Boxes in voxel units.
    pub fn world_boxes(&self, vpm: u32) -> Vec<(glam::Vec3, glam::Vec3)> {
        let k = vpm as f32;
        let o = glam::IVec3::from_array(self.pos).as_vec3();
        self.kind.boxes().into_iter().map(|(a, b)| (o + glam::Vec3::from_array(a) * k, o + glam::Vec3::from_array(b) * k)).collect()
    }
}

#[derive(Clone)]
pub struct Document {
    /// Voxels per meter (the export scale).
    pub vpm: u32,
    pub objects: Vec<Object>,
    pub sketches: Vec<Sketch>,
    pub palette: Vec<Rgba>,
    pub next_id: u64,
    pub reference: Reference,
    /// Pixel mode layer stacks (the model holds their flattened result).
    pub pixel: Vec<crate::pixel::Stack>,
    /// The Pixel mode tabs open when saved (filled in just before saving).
    pub pixel_tabs: PixelTabs,
}

/// Which stacks were open as Pixel mode tabs, the one shown, and whether
/// the Pixel mode was on.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct PixelTabs {
    pub tabs: Vec<u64>,
    pub active: Option<u64>,
    pub open: bool,
    /// Each tab's editor pane (side by side), their widths and the tab
    /// each shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panes: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<u64>,
}

impl Document {
    pub fn new(vpm: u32) -> Document {
        let vpm = vpm.clamp(1, 1024);
        // The reference stands 1.5 m to the left of the origin.
        let reference = Reference { pos: [-(vpm as i32 * 3 / 2), 0, 0], ..Default::default() };
        let mut d = Document { vpm, objects: Vec::new(), sketches: Vec::new(), palette: DEFAULT_PALETTE.iter().filter_map(|h| Rgba::from_hex(h)).collect(), next_id: 1, reference, pixel: Vec::new(), pixel_tabs: PixelTabs::default() };
        let id = d.alloc_id();
        d.objects.push(Object::new(id, "Object 1"));
        d
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn get(&self, id: u64) -> Option<&Object> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Object> {
        self.objects.iter_mut().find(|o| o.id == id)
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.objects.iter().position(|o| o.id == id)
    }

    pub fn sketch(&self, id: u64) -> Option<&Sketch> {
        self.sketches.iter().find(|s| s.id == id)
    }

    pub fn sketch_mut(&mut self, id: u64) -> Option<&mut Sketch> {
        self.sketches.iter_mut().find(|s| s.id == id)
    }

    /// A name like "Object 3" not used yet.
    pub fn fresh_name(&self, base: &str) -> String {
        (1..).map(|i| format!("{base} {i}")).find(|n| !self.objects.iter().any(|o| &o.name == n) && !self.sketches.iter().any(|s| &s.name == n)).unwrap()
    }

    /// World bounds of every visible object.
    pub fn bounds(&self) -> Option<(IVec3, IVec3)> {
        self.objects.iter().filter(|o| o.visible).filter_map(|o| o.world_bounds()).reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    pub fn voxel_count(&self) -> usize {
        self.objects.iter().map(|o| o.vol.voxel_count()).sum()
    }

    /// A length in voxels as text in the most readable metric unit.
    pub fn fmt_len(&self, voxels: f64) -> String {
        fmt_meters(voxels / self.vpm as f64)
    }
}

pub fn fmt_meters(m: f64) -> String {
    let a = m.abs();
    if a >= 1.0 {
        format!("{} m", trim(m, 3))
    } else if a >= 0.01 {
        format!("{} cm", trim(m * 100.0, 2))
    } else {
        format!("{} mm", trim(m * 1000.0, 1))
    }
}

fn trim(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

// ---------------------------------------------------------------------------
// Undo
// ---------------------------------------------------------------------------

pub struct Snapshot {
    pub label: String,
    pub doc: Document,
    pub selected: Vec<u64>,
    /// The voxel selection (object, local cell) at that point.
    pub vox_sel: Vec<(u64, glam::IVec3)>,
}

pub struct History {
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
    /// Undo steps kept.
    pub limit: usize,
}

impl Default for History {
    fn default() -> Self {
        History { undo: Vec::new(), redo: Vec::new(), limit: 200 }
    }
}

impl History {
    pub fn push(&mut self, label: &str, doc: &Document, selected: &[u64], vox_sel: &[(u64, glam::IVec3)]) {
        self.undo.push(Snapshot { label: label.into(), doc: doc.clone(), selected: selected.to_vec(), vox_sel: vox_sel.to_vec() });
        if self.undo.len() > self.limit.max(1) {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        assert_eq!(fmt_meters(1.5), "1.5 m");
        assert_eq!(fmt_meters(0.0625), "6.25 cm");
        let d = Document::new(16);
        assert_eq!(d.fmt_len(4.0), "25 cm");
    }
}
