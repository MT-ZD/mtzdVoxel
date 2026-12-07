//! Native `.mvox` documents: a zip with `document.json` (scale, objects,
//! sketches, palette), one run-length encoded `objects/<id>.bin` per object
//! and an optional `preview.png`.

use std::io::{Read, Write};
use std::path::Path;

use glam::IVec3;
use serde::{Deserialize, Serialize};

use crate::document::{Document, Object, Rgba};
use crate::sketch::Sketch;
use crate::voxel::{CS3, Chunk, Volume};
#[cfg(test)]
use crate::voxel::PlaneKey;

pub const EXT: &str = "mvox";
const MAGIC: &[u8; 4] = b"MVX2";
const MAGIC_V1: &[u8; 4] = b"MVX1";

#[derive(Serialize, Deserialize)]
struct DocJson {
    version: u32,
    vpm: u32,
    next_id: u64,
    objects: Vec<ObjJson>,
    sketches: Vec<Sketch>,
    palette: Vec<Rgba>,
    #[serde(default)]
    reference: crate::document::Reference,
}

#[derive(Serialize, Deserialize)]
struct ObjJson {
    id: u64,
    name: String,
    visible: bool,
    locked: bool,
    offset: [i32; 3],
}

pub fn is_native(p: &Path) -> bool {
    p.extension().map(|e| e.eq_ignore_ascii_case(EXT)).unwrap_or(false)
}

/// Object voxels as bytes: per chunk its key, RLE voxel runs and planes.
pub fn encode_volume(vol: &Volume) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    let mut keys: Vec<&IVec3> = vol.chunks.keys().collect();
    keys.sort_by_key(|k| (k.z, k.y, k.x));
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for k in keys {
        let c = &vol.chunks[k];
        for v in k.to_array() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for v in c.data.iter() {
            match runs.last_mut() {
                Some((n, val)) if val == v => *n += 1,
                _ => runs.push((1, *v)),
            }
        }
        out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
        for (n, v) in runs {
            out.extend_from_slice(&n.to_le_bytes());
            out.extend_from_slice(&v.to_le_bytes());
        }
        for map in [&c.planes, &c.faces] {
            out.extend_from_slice(&(map.len() as u32).to_le_bytes());
            for (k, v) in map {
                out.extend_from_slice(&k.to_le_bytes());
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    out
}

pub fn decode_volume(b: &[u8]) -> Result<Volume, String> {
    let mut r = Reader { b, i: 0 };
    let magic = r.take(4)?;
    let v2 = magic == MAGIC;
    if !v2 && magic != MAGIC_V1 {
        return Err("not a voxel object".into());
    }
    let mut vol = Volume::default();
    let n = r.u32()?;
    for _ in 0..n {
        let key = IVec3::new(r.i32()?, r.i32()?, r.i32()?);
        let runs = r.u32()?;
        let mut data = Vec::with_capacity(CS3);
        for _ in 0..runs {
            let (count, v) = (r.u32()? as usize, r.u32()?);
            if data.len() + count > CS3 {
                return Err("corrupt chunk".into());
            }
            data.resize(data.len() + count, v);
        }
        let mut planes = std::collections::BTreeMap::new();
        for _ in 0..r.u32()? {
            let (k, v) = (r.u32()?, r.u32()?);
            planes.insert(k, v);
        }
        let mut faces = std::collections::BTreeMap::new();
        if v2 {
            for _ in 0..r.u32()? {
                let (k, v) = (r.u32()?, r.u32()?);
                faces.insert(k, v);
            }
        }
        vol.insert_chunk(key, Chunk::from_parts(data, planes, faces));
    }
    Ok(vol)
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.b.get(self.i..self.i + n).ok_or("unexpected end of data")?;
        self.i += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
}

pub fn save(doc: &Document, path: &Path, preview: Option<&[u8]>) -> Result<(), String> {
    let tmp = path.with_extension("mvox.tmp");
    let write = || -> Result<(), String> {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        // File managers sniff this (see packaging/pro.mtzd.MtzdVoxel.xml).
        z.start_file("mimetype", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).map_err(|e| e.to_string())?;
        z.write_all(b"application/x-mtzdvoxel").map_err(|e| e.to_string())?;
        let meta = DocJson {
            version: 1,
            vpm: doc.vpm,
            next_id: doc.next_id,
            objects: doc.objects.iter().map(|o| ObjJson { id: o.id, name: o.name.clone(), visible: o.visible, locked: o.locked, offset: o.offset.to_array() }).collect(),
            sketches: doc.sketches.clone(),
            palette: doc.palette.clone(),
            reference: doc.reference,
        };
        z.start_file("document.json", opts).map_err(|e| e.to_string())?;
        z.write_all(&serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        for o in &doc.objects {
            z.start_file(format!("objects/{}.bin", o.id), opts).map_err(|e| e.to_string())?;
            z.write_all(&encode_volume(&o.vol)).map_err(|e| e.to_string())?;
        }
        if let Some(p) = preview {
            z.start_file("preview.png", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).map_err(|e| e.to_string())?;
            z.write_all(p).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
        Ok(())
    };
    let r = write();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return r;
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn load(path: &Path) -> Result<Document, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut read = |name: &str| -> Result<Vec<u8>, String> {
        let mut e = z.by_name(name).map_err(|e| format!("{name}: {e}"))?;
        let mut v = Vec::new();
        e.read_to_end(&mut v).map_err(|e| e.to_string())?;
        Ok(v)
    };
    let meta: DocJson = serde_json::from_slice(&read("document.json")?).map_err(|e| e.to_string())?;
    let mut doc = Document { vpm: meta.vpm.clamp(1, 1024), objects: Vec::new(), sketches: meta.sketches, palette: meta.palette, next_id: meta.next_id, reference: meta.reference };
    for o in meta.objects {
        let vol = decode_volume(&read(&format!("objects/{}.bin", o.id))?)?;
        doc.objects.push(Object { id: o.id, name: o.name, visible: o.visible, locked: o.locked, offset: IVec3::from_array(o.offset), vol });
    }
    let max_id = doc.objects.iter().map(|o| o.id).chain(doc.sketches.iter().map(|s| s.id)).max().unwrap_or(0);
    doc.next_id = doc.next_id.max(max_id + 1);
    Ok(doc)
}

/// The embedded preview image of a native file.
pub fn read_preview(path: &Path) -> Option<Vec<u8>> {
    read_preview_bytes(&std::fs::read(path).ok()?)
}

pub fn read_preview_bytes(data: &[u8]) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).ok()?;
    let mut e = z.by_name("preview.png").ok()?;
    let mut v = Vec::new();
    e.read_to_end(&mut v).ok()?;
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::rgb;

    #[test]
    fn roundtrip() {
        let mut doc = Document::new(24);
        let o = &mut doc.objects[0];
        o.offset = IVec3::new(3, 0, -2);
        for i in -40..40 {
            o.vol.set(IVec3::new(i, i / 3, -i), rgb(i as u8, 10, 200));
        }
        o.vol.set_plane(PlaneKey { axis: 2, pos: IVec3::new(-5, 7, 33) }, rgb(5, 6, 7));
        o.vol.set_face(IVec3::new(3, 1, -3), 5, rgb(1, 2, 3));
        doc.sketches.push(Sketch { id: 9, name: "Sketch 1".into(), plane: crate::sketch::SketchPlane::GROUND, shapes: vec![crate::sketch::Shape::Circle { c: glam::DVec2::ZERO, r: 3.0 }], visible: true, constraints: Vec::new() });
        let path = std::env::temp_dir().join(format!("mvox-test-{}.mvox", std::process::id()));
        save(&doc, &path, None).unwrap();
        let back = load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(back.vpm, 24);
        assert_eq!(back.sketches, doc.sketches);
        let (a, b) = (&doc.objects[0], &back.objects[0]);
        assert_eq!(a.offset, b.offset);
        assert_eq!(a.vol.voxel_count(), b.vol.voxel_count());
        assert_eq!(b.vol.plane_count(), 1);
        assert_eq!(b.vol.face_color(IVec3::new(3, 1, -3), 5), rgb(1, 2, 3));
        a.vol.for_each(|p, c| assert_eq!(b.vol.get(p), c));
    }
}
