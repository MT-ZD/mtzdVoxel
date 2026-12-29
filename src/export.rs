//! glTF 2.0 export (.glb, single-file .gltf, or .gltf + .bin + .png).
//! Objects are greedy-meshed (exposed voxel faces merged into rectangles per
//! direction and slice) and coloured either by a baked texture atlas or by
//! vertex colours. In the atlas, a single-coloured quad uses one shared
//! texel per colour, identical patterns share their texels, and only
//! multi-coloured quads get one texel per voxel face. Planes go into a separate,
//! double-sided primitive. Units are meters (voxel / voxels-per-meter), Y up.

use std::collections::HashMap;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::document::{Document, Object};
use crate::mesher::{DIRS, tangents};
use crate::voxel::{Color, unpack};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Format {
    #[default]
    Glb,
    Gltf,
    /// .gltf with separate .bin and .png files next to it.
    GltfSeparate,
}

#[allow(dead_code)]
impl Format {
    pub const ALL: [Format; 3] = [Format::Glb, Format::Gltf, Format::GltfSeparate];

    pub fn label(self) -> &'static str {
        match self {
            Format::Glb => "GLB (binary)",
            Format::Gltf => "glTF (embedded)",
            Format::GltfSeparate => "glTF + .bin + .png",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Format::Glb => "glb",
            Format::Gltf | Format::GltfSeparate => "gltf",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextureMode {
    #[default]
    Atlas,
    VertexColors,
}

#[allow(dead_code)]
impl TextureMode {
    pub const ALL: [TextureMode; 2] = [TextureMode::Atlas, TextureMode::VertexColors];

    pub fn label(self) -> &'static str {
        match self {
            TextureMode::Atlas => "Texture atlas",
            TextureMode::VertexColors => "Vertex colours",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Pivot {
    Origin,
    #[default]
    BottomCenter,
    Center,
}

#[allow(dead_code)]
impl Pivot {
    pub const ALL: [Pivot; 3] = [Pivot::Origin, Pivot::BottomCenter, Pivot::Center];

    pub fn label(self) -> &'static str {
        match self {
            Pivot::Origin => "World origin",
            Pivot::BottomCenter => "Bottom centre",
            Pivot::Center => "Centre",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub format: Format,
    pub texture: TextureMode,
    /// Merge coplanar faces into larger quads.
    pub greedy: bool,
    pub pivot: Pivot,
    pub include_hidden: bool,
    /// All objects as one mesh / node.
    pub merge: bool,
    /// A 1-texel border around every atlas island (for mipmapped or
    /// linearly filtered textures).
    pub padding: bool,
    /// Round the atlas up to power-of-two sizes.
    pub power_of_two: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { format: Format::Glb, texture: TextureMode::Atlas, greedy: true, pivot: Pivot::BottomCenter, include_hidden: false, merge: false, padding: false, power_of_two: false }
    }
}

/// Options accepted after `--export IN OUT` (used by the Godot importer).
pub const CLI_HELP: &str = "options:
  --vertex-colors       colour by vertex colours instead of a texture atlas
  --no-greedy           one quad per voxel face
  --pivot origin|bottom|center
  --merge               all objects as one mesh
  --include-hidden      export hidden objects too
  --padding             1-texel border around atlas islands
  --power-of-two        power-of-two atlas sizes
  --separate            .gltf with separate .bin and .png files";

impl ExportOptions {
    pub fn apply_cli(&mut self, args: &[String]) -> Result<(), String> {
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--vertex-colors" => self.texture = TextureMode::VertexColors,
                "--atlas" => self.texture = TextureMode::Atlas,
                "--no-greedy" => self.greedy = false,
                "--greedy" => self.greedy = true,
                "--merge" => self.merge = true,
                "--include-hidden" => self.include_hidden = true,
                "--padding" => self.padding = true,
                "--power-of-two" => self.power_of_two = true,
                "--separate" => self.format = Format::GltfSeparate,
                "--pivot" => {
                    self.pivot = match it.next().map(|s| s.as_str()) {
                        Some("origin") => Pivot::Origin,
                        Some("bottom") => Pivot::BottomCenter,
                        Some("center" | "centre") => Pivot::Center,
                        other => return Err(format!("unknown pivot {other:?}")),
                    }
                }
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportStats {
    pub objects: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub atlas: Option<[u32; 2]>,
}

// ---------------------------------------------------------------------------
// Quads
// ---------------------------------------------------------------------------

/// A rectangle of faces on grid line `line` of `axis`, covering cells
/// u0..u0+w × v0..v0+h (u, v = tangents(axis)), in world voxel units.
#[derive(Clone, Debug)]
struct Quad {
    axis: usize,
    positive: bool,
    line: i32,
    u0: i32,
    v0: i32,
    w: i32,
    h: i32,
    /// Row-major w × h colours (index j * w + i).
    colors: Vec<Color>,
    /// Atlas rect origin (inner, after the gutter).
    atlas: [u32; 2],
    /// Every face has the same colour: it maps to the centre of one texel.
    solid: bool,
}

/// Faces grouped by (direction or plane-axis key, grid line).
type Groups = HashMap<(u8, i32), HashMap<(i32, i32), Color>>;

fn greedy(groups: Groups, greedy: bool, by_color: bool, plane: bool, out: &mut Vec<Quad>) {
    let mut keys: Vec<_> = groups.keys().copied().collect();
    keys.sort();
    for key in keys {
        let cells = &groups[&key];
        let (axis, positive) = if plane { (key.0 as usize, true) } else { (key.0 as usize / 2, key.0 % 2 == 0) };
        let line = key.1;
        if !greedy {
            let mut list: Vec<_> = cells.iter().collect();
            list.sort();
            for (&(u, v), &c) in list {
                out.push(Quad { axis, positive, line, u0: u, v0: v, w: 1, h: 1, colors: vec![c], atlas: [0, 0], solid: true });
            }
            continue;
        }
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for &(u, v) in cells.keys() {
            lo = (lo.0.min(u), lo.1.min(v));
            hi = (hi.0.max(u), hi.1.max(v));
        }
        let (w, h) = ((hi.0 - lo.0 + 1) as usize, (hi.1 - lo.1 + 1) as usize);
        let mut mask: Vec<Option<Color>> = vec![None; w * h];
        for (&(u, v), &c) in cells {
            mask[(v - lo.1) as usize * w + (u - lo.0) as usize] = Some(c);
        }
        let fits = |m: &Vec<Option<Color>>, i: usize, j: usize, c: Color| match m[j * w + i] {
            Some(x) => !by_color || x == c,
            None => false,
        };
        for j in 0..h {
            let mut i = 0;
            while i < w {
                let Some(c0) = mask[j * w + i] else {
                    i += 1;
                    continue;
                };
                let mut qw = 1;
                while i + qw < w && fits(&mask, i + qw, j, c0) {
                    qw += 1;
                }
                let mut qh = 1;
                'grow: while j + qh < h {
                    for k in 0..qw {
                        if !fits(&mask, i + k, j + qh, c0) {
                            break 'grow;
                        }
                    }
                    qh += 1;
                }
                let mut colors = Vec::with_capacity(qw * qh);
                for b in 0..qh {
                    for a in 0..qw {
                        colors.push(mask[(j + b) * w + i + a].take().unwrap());
                    }
                }
                let solid = colors.iter().all(|c| *c == colors[0]);
                out.push(Quad { axis, positive, line, u0: lo.0 + i as i32, v0: lo.1 + j as i32, w: qw as i32, h: qh as i32, colors, atlas: [0, 0], solid });
                i += qw;
            }
        }
    }
}

/// Exposed voxel faces and planes of an object, in world voxel units.
fn object_quads(o: &Object, opts: &ExportOptions, solids: &mut Vec<Quad>, planes: &mut Vec<Quad>) {
    let by_color = opts.texture == TextureMode::VertexColors;
    let mut groups: Groups = HashMap::new();
    let off = o.offset;
    o.vol.for_each(|p, _| {
        for (d, dir) in DIRS.iter().enumerate() {
            if o.vol.solid(p + *dir) {
                continue;
            }
            let axis = d / 2;
            // A plane lying on the face replaces it.
            let mut on = p;
            if d % 2 == 0 {
                on[axis] += 1;
            }
            if o.vol.plane(crate::voxel::PlaneKey { axis: axis as u8, pos: on }) >> 24 != 0 {
                continue;
            }
            let c = o.vol.face_color(p, d);
            let (ua, va) = tangents(axis);
            let w = p + off;
            let line = w[axis] + if d % 2 == 0 { 1 } else { 0 };
            groups.entry((d as u8, line)).or_default().insert((w[ua], w[va]), c);
        }
    });
    greedy(groups, opts.greedy, by_color, false, solids);
    let mut pgroups: Groups = HashMap::new();
    o.vol.for_each_plane(|k, c| {
        // Buried between two voxels: invisible.
        let (a, b) = k.sides();
        if o.vol.solid(a) && o.vol.solid(b) {
            return;
        }
        let axis = k.axis as usize;
        let (ua, va) = tangents(axis);
        let w = k.pos + off;
        pgroups.entry((k.axis, w[axis])).or_default().insert((w[ua], w[va]), c);
    });
    greedy(pgroups, opts.greedy, by_color, true, planes);
}

// ---------------------------------------------------------------------------
// Atlas
// ---------------------------------------------------------------------------

/// One distinct texture in the atlas.
struct Island {
    w: u32,
    h: u32,
    colors: Vec<Color>,
    at: [u32; 2],
}

/// Bottom-left skyline packing of `sizes` into a `width`-wide strip.
/// Returns the positions and the height used.
fn skyline(sizes: &[(u32, u32)], order: &[usize], width: u32, max_h: u32) -> Option<(Vec<[u32; 2]>, u32)> {
    // Segments (x, y, w) covering 0..width.
    let mut sky: Vec<(u32, u32, u32)> = vec![(0, 0, width)];
    let mut pos = vec![[0u32; 2]; sizes.len()];
    let mut top = 0;
    for &i in order {
        let (rw, rh) = sizes[i];
        if rw > width {
            return None;
        }
        let mut best: Option<(u32, u32, usize)> = None;
        for s in 0..sky.len() {
            let x = sky[s].0;
            if x + rw > width {
                break;
            }
            let mut y = 0;
            let mut j = s;
            while j < sky.len() && sky[j].0 < x + rw {
                y = y.max(sky[j].1);
                j += 1;
            }
            if best.is_none_or(|(by, bx, _)| y + rh < by + rh || (y == by && x < bx)) {
                best = Some((y, x, s));
            }
        }
        let (y, x, _) = best?;
        if y + rh > max_h {
            return None;
        }
        pos[i] = [x, y];
        top = top.max(y + rh);
        // Replace the covered part of the skyline with the new top.
        let mut next = Vec::with_capacity(sky.len() + 2);
        for &(sx, sy, sw) in &sky {
            let (s0, s1) = (sx, sx + sw);
            if s1 <= x || s0 >= x + rw {
                next.push((sx, sy, sw));
                continue;
            }
            if s0 < x {
                next.push((s0, sy, x - s0));
            }
            if s1 > x + rw {
                next.push((x + rw, sy, s1 - x - rw));
            }
        }
        next.push((x, y + rh, rw));
        next.sort_by_key(|s| s.0);
        // Merge neighbours of equal height.
        sky.clear();
        for seg in next {
            match sky.last_mut() {
                Some(l) if l.1 == seg.1 && l.0 + l.2 == seg.0 => l.2 += seg.2,
                _ => sky.push(seg),
            }
        }
    }
    Some((pos, top))
}

/// Lay out the distinct textures of `quads`; sets each quad's atlas
/// position. Returns the atlas size and its islands.
fn pack(quads: &mut [&mut Quad], padding: bool, pot: bool) -> Result<([u32; 2], Vec<Island>), String> {
    let g = if padding { 2 } else { 0 };
    let mut islands: Vec<Island> = Vec::new();
    let mut index: HashMap<(u32, u32, Vec<Color>), usize> = HashMap::new();
    let mut of_quad = Vec::with_capacity(quads.len());
    for q in quads.iter() {
        let key = if q.solid { (1, 1, vec![q.colors[0]]) } else { (q.w as u32, q.h as u32, q.colors.clone()) };
        let i = *index.entry(key.clone()).or_insert_with(|| {
            islands.push(Island { w: key.0, h: key.1, colors: key.2, at: [0, 0] });
            islands.len() - 1
        });
        of_quad.push(i);
    }
    let sizes: Vec<(u32, u32)> = islands.iter().map(|i| (i.w + g, i.h + g)).collect();
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(sizes[i].1), std::cmp::Reverse(sizes[i].0)));
    let area: u64 = sizes.iter().map(|(w, h)| *w as u64 * *h as u64).sum();
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1);
    let side = (area as f64).sqrt().ceil() as u32;
    let mut best: Option<([u32; 2], Vec<[u32; 2]>)> = None;
    if pot {
        let mut s = side.max(widest).next_power_of_two().max(1);
        while s <= 8192 && best.is_none() {
            for (w, h) in [(s, s / 2), (s, s)] {
                if w >= widest && h > 0 {
                    if let Some((p, _)) = skyline(&sizes, &order, w, h) {
                        best = Some(([w, h], p));
                        break;
                    }
                }
            }
            s *= 2;
        }
    } else {
        // Try a range of widths and keep the smallest area.
        let lo = widest.max((side as f64 * 0.6) as u32).max(1);
        let hi = widest.max(side * 2).max(lo);
        let steps = 24u32;
        let step = ((hi - lo) / steps).max(1);
        let mut w = lo;
        while w <= hi {
            if let Some((p, h)) = skyline(&sizes, &order, w, 8192) {
                let a = w as u64 * h.max(1) as u64;
                if best.as_ref().is_none_or(|(s, _)| a < s[0] as u64 * s[1] as u64) {
                    best = Some(([w, h.max(1)], p));
                }
            }
            w += step;
        }
    }
    let Some((size, pos)) = best else {
        return Err("The texture atlas would be larger than 8192 × 8192 — try vertex colours".into());
    };
    if size[0] > 8192 || size[1] > 8192 {
        return Err("The texture atlas would be larger than 8192 × 8192 — try vertex colours".into());
    }
    let off = g / 2;
    for (i, isl) in islands.iter_mut().enumerate() {
        isl.at = [pos[i][0] + off, pos[i][1] + off];
    }
    for (q, i) in quads.iter_mut().zip(of_quad) {
        q.atlas = islands[i].at;
    }
    Ok((size, islands))
}

fn paint_atlas(size: [u32; 2], islands: &[Island], padding: bool) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(size[0], size[1]);
    let g = if padding { 1 } else { 0 };
    for isl in islands {
        let (w, h) = (isl.w as i32, isl.h as i32);
        // The gutter repeats the edge texels.
        for j in -g..h + g {
            for i in -g..w + g {
                let c = isl.colors[(j.clamp(0, h - 1) * w + i.clamp(0, w - 1)) as usize];
                let [r, gg, b, _] = unpack(c);
                img.put_pixel((isl.at[0] as i32 + i) as u32, (isl.at[1] as i32 + j) as u32, image::Rgba([r, gg, b, 255]));
            }
        }
    }
    img
}

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Prim {
    pos: Vec<[f32; 3]>,
    nrm: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    col: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

fn srgb_to_linear(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn emit(q: &Quad, pivot: Vec3, vpm: f32, atlas: Option<[u32; 2]>, p: &mut Prim) {
    let (ua, va) = tangents(q.axis);
    let base = p.pos.len() as u32;
    let mut n = [0.0f32; 3];
    n[q.axis] = if q.positive { 1.0 } else { -1.0 };
    let [r, g, b, _] = unpack(q.colors[0]);
    let lin = [srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), 1.0];
    for (cu, cv) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
        let mut w = Vec3::ZERO;
        w[q.axis] = q.line as f32;
        w[ua] = (q.u0 + cu * q.w) as f32;
        w[va] = (q.v0 + cv * q.h) as f32;
        p.pos.push(((w - pivot) / vpm).into());
        p.nrm.push(n);
        match atlas {
            // A single-coloured quad samples the middle of its one texel.
            Some([aw, ah]) if q.solid => p.uv.push([(q.atlas[0] as f32 + 0.5) / aw as f32, (q.atlas[1] as f32 + 0.5) / ah as f32]),
            Some([aw, ah]) => p.uv.push([(q.atlas[0] as i32 + cu * q.w) as f32 / aw as f32, (q.atlas[1] as i32 + cv * q.h) as f32 / ah as f32]),
            None => p.col.push(lin),
        }
    }
    // e_u × e_v = e_axis, so 0-1-2-3 is counter-clockwise seen from +axis.
    if q.positive {
        p.idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    } else {
        p.idx.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    }
}

/// Binary buffer + glTF JSON arrays under construction.
struct Builder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn align(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }

    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align();
        let mut v = json!({ "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len() });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.bin.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }

    fn accessor(&mut self, view: usize, comp: u32, count: usize, ty: &str, extra: Value) -> usize {
        let mut a = json!({ "bufferView": view, "componentType": comp, "count": count, "type": ty });
        if let (Some(a), Some(e)) = (a.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                a.insert(k.clone(), v.clone());
            }
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    fn floats<const N: usize>(&mut self, data: &[[f32; N]], ty: &str, minmax: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(34962));
        let extra = if minmax {
            let mut lo = [f32::MAX; N];
            let mut hi = [f32::MIN; N];
            for v in data {
                for k in 0..N {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            json!({ "min": lo.to_vec(), "max": hi.to_vec() })
        } else {
            json!({})
        };
        self.accessor(view, 5126, data.len(), ty, extra)
    }

    fn primitive(&mut self, p: &Prim, material: usize) -> Value {
        let pos = self.floats(&p.pos, "VEC3", true);
        let nrm = self.floats(&p.nrm, "VEC3", false);
        let mut attrs = json!({ "POSITION": pos, "NORMAL": nrm });
        if !p.uv.is_empty() {
            attrs["TEXCOORD_0"] = json!(self.floats(&p.uv, "VEC2", false));
        }
        if !p.col.is_empty() {
            attrs["COLOR_0"] = json!(self.floats(&p.col, "VEC4", false));
        }
        let (bytes, comp): (Vec<u8>, u32) = if p.pos.len() < 65536 {
            (p.idx.iter().flat_map(|i| (*i as u16).to_le_bytes()).collect(), 5123)
        } else {
            (p.idx.iter().flat_map(|i| i.to_le_bytes()).collect(), 5125)
        };
        let view = self.view(&bytes, Some(34963));
        let indices = self.accessor(view, comp, p.idx.len(), "SCALAR", json!({}));
        json!({ "attributes": attrs, "indices": indices, "material": material, "mode": 4 })
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// One exported node: its quads and pivot (world voxel units).
struct Group {
    name: String,
    pivot: Vec3,
    solids: Vec<Quad>,
    planes: Vec<Quad>,
}

fn pivot_of(p: Pivot, lo: IVec3, hi: IVec3) -> Vec3 {
    let (lo, hi) = (lo.as_vec3(), hi.as_vec3());
    match p {
        Pivot::Origin => Vec3::ZERO,
        Pivot::BottomCenter => Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5),
        Pivot::Center => (lo + hi) * 0.5,
    }
}

/// Build the file contents (GLB bytes or glTF JSON).
pub fn build(doc: &Document, opts: &ExportOptions) -> Result<(Vec<u8>, ExportStats), String> {
    build_files(doc, opts, "model").map(|(main, _, s)| (main, s))
}

/// Build the main file plus, for `GltfSeparate`, the side files
/// (`STEM.bin`, `STEM.png`) as (file name, bytes).
pub fn build_files(doc: &Document, opts: &ExportOptions, stem: &str) -> Result<(Vec<u8>, Vec<(String, Vec<u8>)>, ExportStats), String> {
    let mut side = Vec::new();
    let objs: Vec<&Object> = doc.objects.iter().filter(|o| (o.visible || opts.include_hidden) && !o.vol.is_empty()).collect();
    if objs.is_empty() {
        return Err("Nothing to export".into());
    }
    let mut groups: Vec<Group> = Vec::new();
    if opts.merge {
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        let mut g = Group { name: "Merged".into(), pivot: Vec3::ZERO, solids: Vec::new(), planes: Vec::new() };
        for o in &objs {
            if let Some((a, b)) = o.world_bounds() {
                lo = lo.min(a);
                hi = hi.max(b);
            }
            object_quads(o, opts, &mut g.solids, &mut g.planes);
        }
        g.pivot = pivot_of(opts.pivot, lo, hi);
        groups.push(g);
    } else {
        for o in &objs {
            let (lo, hi) = o.world_bounds().unwrap_or((IVec3::ZERO, IVec3::ZERO));
            // A custom origin set in the app wins over the export setting.
            let pivot = o.world_pivot().unwrap_or_else(|| pivot_of(opts.pivot, lo, hi));
            let mut g = Group { name: o.name.clone(), pivot, solids: Vec::new(), planes: Vec::new() };
            object_quads(o, opts, &mut g.solids, &mut g.planes);
            groups.push(g);
        }
    }
    let atlas_mode = opts.texture == TextureMode::Atlas;
    let mut atlas = None;
    let mut png = Vec::new();
    if atlas_mode {
        let mut all: Vec<&mut Quad> = groups.iter_mut().flat_map(|g| g.solids.iter_mut().chain(g.planes.iter_mut())).collect();
        if !all.is_empty() {
            let (size, islands) = pack(&mut all, opts.padding, opts.power_of_two)?;
            let img = paint_atlas(size, &islands, opts.padding);
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
            atlas = Some(size);
        }
    }

    let vpm = doc.vpm.max(1) as f32;
    let mut b = Builder { bin: Vec::new(), views: Vec::new(), accessors: Vec::new() };
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut stats = ExportStats { objects: 0, atlas, ..Default::default() };
    for g in &groups {
        let mut prims = Vec::new();
        for (quads, material) in [(&g.solids, 0usize), (&g.planes, 1usize)] {
            if quads.is_empty() {
                continue;
            }
            let mut p = Prim::default();
            for q in quads {
                emit(q, g.pivot, vpm, atlas, &mut p);
            }
            stats.vertices += p.pos.len();
            stats.triangles += p.idx.len() / 3;
            prims.push(b.primitive(&p, material));
        }
        if prims.is_empty() {
            continue;
        }
        meshes.push(json!({ "name": g.name, "primitives": prims }));
        let t = g.pivot / vpm;
        let mut node = json!({ "name": g.name, "mesh": meshes.len() - 1 });
        if t != Vec3::ZERO {
            node["translation"] = json!([t.x, t.y, t.z]);
        }
        nodes.push(node);
        stats.objects += 1;
    }
    if nodes.is_empty() {
        return Err("Nothing to export".into());
    }

    let material = |name: &str, double: bool| {
        let mut pbr = json!({ "metallicFactor": 0.0, "roughnessFactor": 1.0 });
        if atlas.is_some() {
            pbr["baseColorTexture"] = json!({ "index": 0 });
        } else {
            pbr["baseColorFactor"] = json!([1.0, 1.0, 1.0, 1.0]);
        }
        let mut m = json!({ "name": name, "pbrMetallicRoughness": pbr });
        if double {
            m["doubleSided"] = json!(true);
        }
        m
    };
    let mut root = json!({
        "asset": { "version": "2.0", "generator": "mtzdVoxel" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": [material("Voxels", false), material("Planes", true)],
    });
    if atlas.is_some() {
        root["samplers"] = json!([{ "magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071 }]);
        root["textures"] = json!([{ "sampler": 0, "source": 0 }]);
        match opts.format {
            Format::Glb => {
                let view = b.view(&png, None);
                root["images"] = json!([{ "bufferView": view, "mimeType": "image/png" }]);
            }
            Format::Gltf => root["images"] = json!([{ "uri": format!("data:image/png;base64,{}", base64(&png)), "mimeType": "image/png" }]),
            Format::GltfSeparate => {
                let name = format!("{stem}.png");
                root["images"] = json!([{ "uri": uri_escape(&name), "mimeType": "image/png" }]);
                side.push((name, png.clone()));
            }
        }
    }
    b.align();
    root["bufferViews"] = json!(b.views);
    root["accessors"] = json!(b.accessors);
    let bytes = match opts.format {
        Format::Glb => {
            root["buffers"] = json!([{ "byteLength": b.bin.len() }]);
            let mut js = serde_json::to_vec(&root).map_err(|e| e.to_string())?;
            while js.len() % 4 != 0 {
                js.push(b' ');
            }
            let total = 12 + 8 + js.len() + 8 + b.bin.len();
            let mut out = Vec::with_capacity(total);
            out.extend_from_slice(b"glTF");
            out.extend_from_slice(&2u32.to_le_bytes());
            out.extend_from_slice(&(total as u32).to_le_bytes());
            out.extend_from_slice(&(js.len() as u32).to_le_bytes());
            out.extend_from_slice(b"JSON");
            out.extend_from_slice(&js);
            out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
            out.extend_from_slice(b"BIN\0");
            out.extend_from_slice(&b.bin);
            out
        }
        Format::Gltf => {
            root["buffers"] = json!([{ "byteLength": b.bin.len(), "uri": format!("data:application/octet-stream;base64,{}", base64(&b.bin)) }]);
            serde_json::to_vec_pretty(&root).map_err(|e| e.to_string())?
        }
        Format::GltfSeparate => {
            let name = format!("{stem}.bin");
            root["buffers"] = json!([{ "byteLength": b.bin.len(), "uri": uri_escape(&name) }]);
            side.push((name, b.bin.clone()));
            serde_json::to_vec_pretty(&root).map_err(|e| e.to_string())?
        }
    };
    Ok((bytes, side, stats))
}

/// A relative file URI (spaces and other unsafe characters escaped).
fn uri_escape(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Build and write the file atomically.
pub fn export(doc: &Document, opts: &ExportOptions, path: &std::path::Path) -> Result<ExportStats, String> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "model".into());
    let (bytes, side, stats) = build_files(doc, opts, &stem)?;
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    for (name, data) in side {
        std::fs::write(dir.join(name), data).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("{}.tmp", opts.format.ext()));
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::{PlaneKey, rgb};

    /// (JSON, BIN) of a GLB.
    fn parse(glb: &[u8]) -> (Value, Vec<u8>) {
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
        let jl = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(&glb[16..20], b"JSON");
        assert_eq!(jl % 4, 0);
        let js: Value = serde_json::from_slice(&glb[20..20 + jl]).unwrap();
        let o = 20 + jl;
        let bl = u32::from_le_bytes(glb[o..o + 4].try_into().unwrap()) as usize;
        assert_eq!(&glb[o + 4..o + 8], b"BIN\0");
        assert_eq!(bl % 4, 0);
        assert_eq!(o + 8 + bl, glb.len());
        (js.clone(), glb[o + 8..o + 8 + bl].to_vec())
    }

    fn view_bytes<'a>(js: &Value, bin: &'a [u8], view: usize) -> &'a [u8] {
        let v = &js["bufferViews"][view];
        let off = v["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(off % 4, 0);
        &bin[off..off + v["byteLength"].as_u64().unwrap() as usize]
    }

    fn floats(js: &Value, bin: &[u8], acc: usize, n: usize) -> Vec<Vec<f32>> {
        let a = &js["accessors"][acc];
        let b = view_bytes(js, bin, a["bufferView"].as_u64().unwrap() as usize);
        b.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>().chunks(n).map(|c| c.to_vec()).collect()
    }

    fn indices(js: &Value, bin: &[u8], acc: usize) -> Vec<u32> {
        let a = &js["accessors"][acc];
        let b = view_bytes(js, bin, a["bufferView"].as_u64().unwrap() as usize);
        match a["componentType"].as_u64().unwrap() {
            5123 => b.chunks(2).map(|c| u16::from_le_bytes(c.try_into().unwrap()) as u32).collect(),
            _ => b.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect(),
        }
    }

    fn doc_with(cells: &[(IVec3, Color)]) -> Document {
        let mut d = Document::new(16);
        for (p, c) in cells {
            d.objects[0].vol.set(*p, *c);
        }
        d
    }

    fn origin() -> ExportOptions {
        ExportOptions { pivot: Pivot::Origin, ..Default::default() }
    }

    #[test]
    fn single_voxel() {
        let d = doc_with(&[(IVec3::ZERO, rgb(255, 0, 0))]);
        let (glb, stats) = build(&d, &origin()).unwrap();
        assert_eq!(stats.triangles, 12);
        assert_eq!(stats.vertices, 24);
        let (js, _) = parse(&glb);
        let prim = &js["meshes"][0]["primitives"][0];
        let pos = &js["accessors"][prim["attributes"]["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(pos["min"], json!([0.0, 0.0, 0.0]));
        assert_eq!(pos["max"], json!([1.0 / 16.0, 1.0 / 16.0, 1.0 / 16.0]));
        assert_eq!(js["asset"]["version"], "2.0");
        assert!(js["nodes"][0].get("translation").is_none());
    }

    #[test]
    fn bar_is_six_quads_and_winding_matches_normals() {
        let cells: Vec<_> = (0..4).map(|x| (IVec3::new(x, 0, 0), rgb(10, 20, 30))).collect();
        let d = doc_with(&cells);
        for greedy in [true, false] {
            let (glb, stats) = build(&d, &ExportOptions { greedy, ..origin() }).unwrap();
            assert_eq!(stats.triangles, if greedy { 12 } else { 36 });
            let (js, bin) = parse(&glb);
            let prim = &js["meshes"][0]["primitives"][0];
            let pos = floats(&js, &bin, prim["attributes"]["POSITION"].as_u64().unwrap() as usize, 3);
            let nrm = floats(&js, &bin, prim["attributes"]["NORMAL"].as_u64().unwrap() as usize, 3);
            let idx = indices(&js, &bin, prim["indices"].as_u64().unwrap() as usize);
            for t in idx.chunks(3) {
                let p: Vec<Vec3> = t.iter().map(|i| Vec3::from_slice(&pos[*i as usize])).collect();
                let c = (p[1] - p[0]).cross(p[2] - p[0]);
                let n = Vec3::from_slice(&nrm[t[0] as usize]);
                assert!(c.dot(n) > 0.0, "triangle {t:?} winds against {n}");
                // Faces point outward from the bar's centre.
                let centre = Vec3::new(2.0, 0.5, 0.5) / 16.0;
                let mid = (p[0] + p[1] + p[2]) / 3.0;
                assert!((mid - centre).dot(n) > 0.0);
            }
        }
    }

    #[test]
    fn planes_are_double_sided() {
        let mut d = doc_with(&[(IVec3::ZERO, rgb(255, 0, 0))]);
        d.objects[0].vol.set_plane(PlaneKey { axis: 1, pos: IVec3::new(5, 3, 5) }, rgb(0, 255, 0));
        // Lies on the voxel's top face: replaces it (5 voxel faces + 2 planes).
        d.objects[0].vol.set_plane(PlaneKey { axis: 1, pos: IVec3::new(0, 1, 0) }, rgb(0, 0, 255));
        let (glb, stats) = build(&d, &origin()).unwrap();
        assert_eq!(stats.triangles, 14);
        let (js, _) = parse(&glb);
        let prims = js["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(prims.len(), 2);
        let m = prims[1]["material"].as_u64().unwrap() as usize;
        assert_eq!(js["materials"][m]["doubleSided"], json!(true));
    }

    #[test]
    fn vertex_colours() {
        let d = doc_with(&[(IVec3::ZERO, rgb(255, 0, 0)), (IVec3::X, rgb(0, 0, 255))]);
        let (glb, stats) = build(&d, &ExportOptions { texture: TextureMode::VertexColors, ..origin() }).unwrap();
        assert!(stats.atlas.is_none());
        // Different colours don't merge: 10 quads instead of 6.
        assert_eq!(stats.triangles, 20);
        let (js, bin) = parse(&glb);
        let prim = &js["meshes"][0]["primitives"][0];
        let col = floats(&js, &bin, prim["attributes"]["COLOR_0"].as_u64().unwrap() as usize, 4);
        assert!(col.iter().any(|c| c == &vec![1.0, 0.0, 0.0, 1.0]));
        assert!(js.get("images").is_none());
    }

    #[test]
    fn atlas_texels_match_voxels() {
        let mut cells: Vec<_> = (0..3).map(|x| (IVec3::new(x, 0, 0), rgb(255, 0, 0))).collect();
        cells.push((IVec3::new(3, 0, 0), rgb(0, 0, 255)));
        let d = doc_with(&cells);
        let (glb, stats) = build(&d, &origin()).unwrap();
        assert_eq!(stats.triangles, 12);
        let (js, bin) = parse(&glb);
        let img_view = js["images"][0]["bufferView"].as_u64().unwrap() as usize;
        let img = image::load_from_memory(view_bytes(&js, &bin, img_view)).unwrap().to_rgba8();
        assert_eq!([img.width(), img.height()], stats.atlas.unwrap());
        let prim = &js["meshes"][0]["primitives"][0];
        let pos = floats(&js, &bin, prim["attributes"]["POSITION"].as_u64().unwrap() as usize, 3);
        let nrm = floats(&js, &bin, prim["attributes"]["NORMAL"].as_u64().unwrap() as usize, 3);
        let uv = floats(&js, &bin, prim["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize, 2);
        // The top quad: find its corners by position (in voxels).
        let top: Vec<usize> = (0..pos.len()).filter(|i| nrm[*i] == vec![0.0, 1.0, 0.0]).collect();
        assert_eq!(top.len(), 4);
        let at = |x: f32, z: f32| top.iter().copied().find(|i| (pos[*i][0] * 16.0 - x).abs() < 1e-4 && (pos[*i][2] * 16.0 - z).abs() < 1e-4).unwrap();
        let (c00, c40, c01) = (at(0.0, 0.0), at(4.0, 0.0), at(0.0, 1.0));
        let sample = |x: f32, z: f32| {
            let u = uv[c00][0] + x / 4.0 * (uv[c40][0] - uv[c00][0]) + z * (uv[c01][0] - uv[c00][0]);
            let v = uv[c00][1] + x / 4.0 * (uv[c40][1] - uv[c00][1]) + z * (uv[c01][1] - uv[c00][1]);
            img.get_pixel((u * img.width() as f32) as u32, (v * img.height() as f32) as u32).0
        };
        assert_eq!(sample(0.5, 0.5), [255, 0, 0, 255]);
        assert_eq!(sample(2.5, 0.5), [255, 0, 0, 255]);
        assert_eq!(sample(3.5, 0.5), [0, 0, 255, 255]);
        let s = &js["samplers"][0];
        assert_eq!(s["magFilter"], 9728);
    }

    #[test]
    fn pivot_and_gltf_format() {
        let mut d = doc_with(&[(IVec3::new(0, 2, 0), rgb(1, 2, 3))]);
        d.objects[0].offset = IVec3::new(16, 0, 0);
        let (js, _) = build(&d, &ExportOptions { format: Format::Gltf, ..Default::default() }).unwrap();
        let js: Value = serde_json::from_slice(&js).unwrap();
        // Bottom centre of the voxel at world (16, 2, 0): (16.5, 2, 0.5) / 16.
        assert_eq!(js["nodes"][0]["translation"], json!([16.5 / 16.0, 2.0 / 16.0, 0.5 / 16.0]));
        assert!(js["buffers"][0]["uri"].as_str().unwrap().starts_with("data:application/octet-stream;base64,"));
        assert!(js["images"][0]["uri"].as_str().unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn solid_quads_share_texels() {
        // Two separate single-coloured bars of the same colour plus a
        // two-colour bar: one texel for the solids, 2 for the mixed quads.
        let mut cells = vec![];
        for x in 0..4 {
            cells.push((IVec3::new(x, 0, 0), rgb(10, 20, 30)));
            cells.push((IVec3::new(x, 0, 5), rgb(10, 20, 30)));
        }
        cells.push((IVec3::new(0, 0, 9), rgb(1, 1, 1)));
        cells.push((IVec3::new(1, 0, 9), rgb(2, 2, 2)));
        let d = doc_with(&cells);
        let (_, s) = build(&d, &origin()).unwrap();
        let [w, h] = s.atlas.unwrap();
        assert!(w * h <= 16, "{w}×{h}");
        let padded = ExportOptions { padding: true, power_of_two: true, ..origin() };
        let (_, s2) = build(&d, &padded).unwrap();
        let [w2, h2] = s2.atlas.unwrap();
        assert!(w2.is_power_of_two() && h2.is_power_of_two());
        assert!(w2 * h2 > w * h);
    }

    #[test]
    fn separate_files() {
        let d = doc_with(&[(IVec3::ZERO, rgb(255, 0, 0))]);
        let opts = ExportOptions { format: Format::GltfSeparate, ..origin() };
        let dir = std::env::temp_dir().join(format!("mvox-sep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("my model.gltf");
        export(&d, &opts, &path).unwrap();
        let js: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(js["buffers"][0]["uri"], "my%20model.bin");
        assert_eq!(js["images"][0]["uri"], "my%20model.png");
        assert!(dir.join("my model.bin").exists() && dir.join("my model.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_to_export() {
        let d = Document::new(16);
        assert_eq!(build(&d, &ExportOptions::default()).unwrap_err(), "Nothing to export");
        let mut d = doc_with(&[(IVec3::ZERO, rgb(1, 1, 1))]);
        d.objects[0].visible = false;
        assert!(build(&d, &ExportOptions::default()).is_err());
        assert!(build(&d, &ExportOptions { include_hidden: true, ..Default::default() }).is_ok());
    }
}
