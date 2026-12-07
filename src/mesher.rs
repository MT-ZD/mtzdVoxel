//! Chunk meshing for the viewport: every exposed voxel face and every plane
//! becomes one packed face record (8 bytes) that the GPU expands into a quad
//! (vertex pulling). Ambient occlusion is baked per corner.
//!
//! Face record, word 0:
//! bits 0-4 x, 5-9 y, 10-14 z (chunk-local cell), 15-17 direction
//! (+X −X +Y −Y +Z −Z), 18-25 corner AO (2 bits each, 3 = open),
//! 26 plane, 27 flip the quad diagonal. Word 1: RGBA colour (the face's
//! painted colour when it has one).

use std::collections::HashMap;
use std::sync::Arc;

use glam::IVec3;
use rayon::prelude::*;

use crate::voxel::{CS, Chunk, Volume, idx};

pub type Face = [u32; 2];

pub const DIRS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

/// Tangent axes (u, v) of a face whose normal lies on `axis`.
pub fn tangents(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

const P: i32 = CS + 2;

/// Occupancy of a chunk plus a one-cell border from its neighbours.
struct Padded {
    solid: Vec<bool>,
}

impl Padded {
    #[inline]
    fn at(&self, p: IVec3) -> bool {
        self.solid[((p.x + 1) + ((p.y + 1) + (p.z + 1) * P) * P) as usize]
    }
}

/// The 27 chunks around (and including) a chunk, index (dx+1)+(dy+1)*3+(dz+1)*9.
pub type Neighbourhood = [Option<Arc<Chunk>>; 27];

pub fn neighbourhood(vol: &Volume, key: IVec3) -> Neighbourhood {
    std::array::from_fn(|i| {
        let d = IVec3::new(i as i32 % 3 - 1, (i as i32 / 3) % 3 - 1, i as i32 / 9 - 1);
        vol.chunks.get(&(key + d)).cloned()
    })
}

fn padded(n: &Neighbourhood) -> Padded {
    let mut solid = vec![false; (P * P * P) as usize];
    for z in -1..=CS {
        for y in -1..=CS {
            for x in -1..=CS {
                let cx = x.div_euclid(CS);
                let cy = y.div_euclid(CS);
                let cz = z.div_euclid(CS);
                let Some(c) = &n[((cx + 1) + (cy + 1) * 3 + (cz + 1) * 9) as usize] else { continue };
                if c.count == 0 {
                    continue;
                }
                let v = c.data[idx(x.rem_euclid(CS), y.rem_euclid(CS), z.rem_euclid(CS))];
                solid[((x + 1) + ((y + 1) + (z + 1) * P) * P) as usize] = v >> 24 != 0;
            }
        }
    }
    Padded { solid }
}

fn ao_value(s1: bool, s2: bool, c: bool) -> u32 {
    if s1 && s2 { 0 } else { 3 - (s1 as u32 + s2 as u32 + c as u32) }
}

/// Whether a plane lies at chunk-local grid position `p` (may sit in a
/// neighbouring chunk).
fn plane_at(n: &Neighbourhood, p: IVec3, axis: usize) -> bool {
    let k = IVec3::new(p.x.div_euclid(CS), p.y.div_euclid(CS), p.z.div_euclid(CS));
    let Some(c) = &n[((k.x + 1) + (k.y + 1) * 3 + (k.z + 1) * 9) as usize] else { return false };
    if c.planes.is_empty() {
        return false;
    }
    let l = IVec3::new(p.x.rem_euclid(CS), p.y.rem_euclid(CS), p.z.rem_euclid(CS));
    c.planes.contains_key(&(idx(l.x, l.y, l.z) as u32 | (axis as u32) << 15))
}

/// Mesh the centre chunk of a neighbourhood. A plane lying exactly on an
/// exposed voxel face replaces that face.
pub fn mesh_chunk(n: &Neighbourhood) -> Vec<Face> {
    let Some(c) = &n[13] else { return Vec::new() };
    let mut out = Vec::new();
    if c.count > 0 {
        let any_planes = n.iter().any(|c| c.as_ref().is_some_and(|c| !c.planes.is_empty()));
        let pad = padded(n);
        for z in 0..CS {
            for y in 0..CS {
                for x in 0..CS {
                    let col = c.data[idx(x, y, z)];
                    if col >> 24 == 0 {
                        continue;
                    }
                    let p = IVec3::new(x, y, z);
                    for (d, dir) in DIRS.iter().enumerate() {
                        let l = p + *dir;
                        if pad.at(l) {
                            continue;
                        }
                        let axis = d / 2;
                        if any_planes && plane_at(n, if d % 2 == 0 { p + *dir } else { p }, axis) {
                            continue;
                        }
                        let (ua, va) = tangents(axis);
                        let mut ao = [0u32; 4];
                        for (i, (cu, cv)) in [(0, 0), (1, 0), (1, 1), (0, 1)].into_iter().enumerate() {
                            let mut du = IVec3::ZERO;
                            du[ua] = if cu == 1 { 1 } else { -1 };
                            let mut dv = IVec3::ZERO;
                            dv[va] = if cv == 1 { 1 } else { -1 };
                            ao[i] = ao_value(pad.at(l + du), pad.at(l + dv), pad.at(l + du + dv));
                        }
                        let flip = ao[0] + ao[2] < ao[1] + ao[3];
                        let col = if c.faces.is_empty() { col } else { c.faces.get(&(idx(x, y, z) as u32 * 8 + d as u32)).copied().unwrap_or(col) };
                        let w0 = x as u32 | (y as u32) << 5 | (z as u32) << 10 | (d as u32) << 15 | ao[0] << 18 | ao[1] << 20 | ao[2] << 22 | ao[3] << 24 | (flip as u32) << 27;
                        out.push([w0, col]);
                    }
                }
            }
        }
    }
    for (k, col) in &c.planes {
        let i = (k & 0x7FFF) as i32;
        let axis = (k >> 15) as u32;
        let (x, y, z) = (i % CS, (i / CS) % CS, i / (CS * CS));
        let w0 = x as u32 | (y as u32) << 5 | (z as u32) << 10 | (axis * 2) << 15 | 0xFF << 18 | 1 << 26;
        out.push([w0, *col]);
    }
    out
}

fn signature(n: &Neighbourhood) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for c in n {
        h ^= c.as_ref().map(|c| c.rev).unwrap_or(0);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub struct MeshEntry {
    sig: u64,
    /// Changes whenever the faces change (GPU buffers compare it).
    pub generation: u64,
    pub faces: Arc<Vec<Face>>,
}

/// CPU-side meshes of every chunk of every object, rebuilt incrementally.
#[derive(Default)]
pub struct MeshCache {
    pub objects: HashMap<u64, ObjectMeshes>,
}

#[derive(Default)]
pub struct ObjectMeshes {
    vol_rev: u64,
    pub chunks: HashMap<IVec3, MeshEntry>,
}

impl MeshCache {
    /// Bring the meshes of `obj` up to date with its volume. Returns the
    /// number of chunks rebuilt.
    pub fn sync(&mut self, obj: u64, vol: &Volume) -> usize {
        let m = self.objects.entry(obj).or_default();
        if m.vol_rev == vol.rev && vol.rev != 0 {
            return 0;
        }
        m.chunks.retain(|k, _| vol.chunks.contains_key(k));
        let todo: Vec<(IVec3, Neighbourhood, u64)> = vol
            .chunks
            .keys()
            .filter_map(|k| {
                let n = neighbourhood(vol, *k);
                let sig = signature(&n);
                match m.chunks.get(k) {
                    Some(e) if e.sig == sig => None,
                    _ => Some((*k, n, sig)),
                }
            })
            .collect();
        let built: Vec<(IVec3, Vec<Face>, u64)> = todo.into_par_iter().map(|(k, n, sig)| (k, mesh_chunk(&n), sig)).collect();
        let count = built.len();
        for (k, faces, sig) in built {
            m.chunks.insert(k, MeshEntry { sig, generation: crate::voxel::next_rev(), faces: Arc::new(faces) });
        }
        m.vol_rev = vol.rev;
        count
    }

    pub fn retain_objects(&mut self, live: &[u64]) {
        self.objects.retain(|id, _| live.contains(id));
    }

    #[cfg(test)]
    pub fn face_count(&self) -> usize {
        self.objects.values().flat_map(|o| o.chunks.values()).map(|e| e.faces.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::{PlaneKey, rgb};

    #[test]
    fn single_voxel_has_six_open_faces() {
        let mut v = Volume::default();
        v.set(IVec3::new(0, 0, 0), rgb(200, 10, 10));
        let mut c = MeshCache::default();
        assert_eq!(c.sync(1, &v), 1);
        let faces = &c.objects[&1].chunks[&IVec3::ZERO].faces;
        assert_eq!(faces.len(), 6);
        assert!(faces.iter().all(|f| (f[0] >> 18) & 0xFF == 0xFF));
        assert_eq!(c.sync(1, &v), 0);
    }

    #[test]
    fn neighbours_across_chunks_hide_faces() {
        let mut v = Volume::default();
        v.set(IVec3::new(31, 0, 0), rgb(1, 1, 1));
        v.set(IVec3::new(32, 0, 0), rgb(1, 1, 1));
        let mut c = MeshCache::default();
        c.sync(1, &v);
        assert_eq!(c.face_count(), 10);
        // Removing one rebuilds its neighbour too.
        v.set(IVec3::new(32, 0, 0), 0);
        c.sync(1, &v);
        assert_eq!(c.face_count(), 6);
    }

    #[test]
    fn flush_plane_replaces_the_face() {
        let mut v = Volume::default();
        v.set(IVec3::new(31, 0, 0), rgb(1, 1, 1));
        // On the +X face, which lies in the next chunk.
        v.set_plane(PlaneKey { axis: 0, pos: IVec3::new(32, 0, 0) }, rgb(2, 2, 2));
        let mut c = MeshCache::default();
        c.sync(1, &v);
        assert_eq!(c.face_count(), 6);
    }

    #[test]
    fn planes_are_meshed() {
        let mut v = Volume::default();
        v.set_plane(PlaneKey { axis: 1, pos: IVec3::new(3, 4, 5) }, rgb(1, 2, 3));
        let mut c = MeshCache::default();
        c.sync(7, &v);
        assert_eq!(c.face_count(), 1);
    }
}
