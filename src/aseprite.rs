//! Edit in Aseprite: a flat patch (see `patch`; the connected planes on one grid plane,
//! or the connected exposed voxel faces of one side) goes out as a PNG, one
//! pixel per cell, as seen from the side it was picked on and turned to
//! match the camera (to the nearest 90°). Aseprite opens it
//! and every save there is read back into the model (an undo step each).
//! Transparent pixels remove planes / reset painted faces; opaque pixels
//! outside the planes add planes, which shapes cut-outs.


use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::app::App;
use crate::patch::Patch;
#[cfg(test)]
use crate::patch::Kind;
#[cfg(test)]
use crate::patch::{frame, round_up};
#[cfg(test)]
use crate::voxel::{PlaneKey, Volume};
#[cfg(test)]
use glam::{IVec3, Vec3};

/// A patch open in Aseprite.
pub struct Link {
    pub patch: Patch,
    pub path: PathBuf,
    /// Modification time last read (or written).
    seen: Option<SystemTime>,
    /// Pixels last read (or written), to skip saves that change nothing.
    last: Vec<u8>,
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Where linked images go: visible to the host from inside the Flatpak too.
fn dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("mtzd-voxel").join("aseprite")
}

fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// The Aseprite executable: the preference, then PATH and the usual install
/// places (Steam included).
pub fn find(pref: &str) -> Option<PathBuf> {
    if !pref.trim().is_empty() {
        return Some(PathBuf::from(pref.trim()));
    }
    let exe = if cfg!(windows) { "Aseprite.exe" } else { "aseprite" };
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let home = dirs::home_dir().unwrap_or_default();
    let mut c: Vec<PathBuf> = vec![
        home.join(".local/bin/aseprite"),
        PathBuf::from("/usr/bin/aseprite"),
        PathBuf::from("/usr/local/bin/aseprite"),
        home.join(".steam/steam/steamapps/common/Aseprite/aseprite"),
        home.join(".local/share/Steam/steamapps/common/Aseprite/aseprite"),
        PathBuf::from("/Applications/Aseprite.app/Contents/MacOS/aseprite"),
        home.join("Library/Application Support/Steam/steamapps/common/Aseprite/Aseprite.app/Contents/MacOS/aseprite"),
    ];
    for pf in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(d) = std::env::var_os(pf) {
            let d = PathBuf::from(d);
            c.push(d.join("Aseprite/Aseprite.exe"));
            c.push(d.join("Steam/steamapps/common/Aseprite/Aseprite.exe"));
        }
    }
    c.into_iter().find(|p| p.is_file())
}

fn launch(exe: &Path, file: &Path) -> std::io::Result<()> {
    // Inside the Flatpak the host's Aseprite runs through flatpak-spawn.
    let mut cmd = if in_flatpak() {
        let mut c = std::process::Command::new("flatpak-spawn");
        c.arg("--host").arg(exe);
        c
    } else {
        std::process::Command::new(exe)
    };
    cmd.arg(file).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut child = cmd.spawn()?;
    // Reap it when it exits so it doesn't linger as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl App {
    /// Open the patch under a pick in Aseprite (or bring back its link).
    pub fn edit_in_aseprite(&mut self, pick: &crate::viewport::Pick) {
        let Some(id) = pick.obj else { return };
        let Some(o) = self.doc.get(id) else { return };
        let Some(patch) = Patch::at_pick(o, pick, self.camera.up()) else {
            self.notify("Nothing flat to edit here");
            return;
        };
        let img = patch.render(&o.vol);
        let name = format!("{}-{}", sanitize(&o.name), patch.describe().replace(' ', "-"));
        let Some(exe) = find(&self.settings.aseprite_path) else {
            self.notify("Aseprite not found: set its path in Preferences");
            return;
        };
        // One link per patch: reopening replaces the older link to the same place.
        self.stop_aseprite(|l| l.patch.obj == patch.obj && l.patch.kind == patch.kind && l.patch.axis == patch.axis && l.patch.layer == patch.layer);
        let dir = dir();
        let path = dir.join(format!("{name}-{}-{}{}{}.png", patch.obj, patch.axis, patch.layer, if patch.side > 0 { "p" } else { "n" }));
        let written = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| img.save(&path).map_err(|e| e.to_string()));
        if let Err(e) = written {
            self.notify(format!("Couldn't write the image: {e}"));
            return;
        }
        if let Err(e) = launch(&exe, &path) {
            self.notify(format!("Couldn't start Aseprite ({}): {e}", exe.display()));
            let _ = std::fs::remove_file(&path);
            return;
        }
        self.aseprite.push(Link { patch, seen: mtime(&path), last: img.into_raw(), path });
        self.notify(format!("Editing {}×{} in Aseprite: saves there update the model", patch.size[0], patch.size[1]));
    }

    /// Drop links matching `f` and delete their images.
    pub fn stop_aseprite(&mut self, f: impl Fn(&Link) -> bool) {
        self.aseprite.retain(|l| {
            let drop = f(l);
            if drop {
                let _ = std::fs::remove_file(&l.path);
            }
            !drop
        });
    }

    /// Read back images saved in Aseprite since the last look. Call often;
    /// it only touches the file system every few frames.
    pub fn poll_aseprite(&mut self, ctx: &egui::Context) {
        if self.aseprite.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(300));
        if self.now - self.aseprite_polled < 0.25 {
            return;
        }
        self.aseprite_polled = self.now;
        let doc_ids: HashSet<u64> = self.doc.objects.iter().map(|o| o.id).collect();
        self.stop_aseprite(|l| !doc_ids.contains(&l.patch.obj));
        for i in 0..self.aseprite.len() {
            let m = mtime(&self.aseprite[i].path);
            if m.is_none() || m == self.aseprite[i].seen {
                continue;
            }
            // Mid-write files fail to decode: try again next poll.
            let Ok(img) = image::open(&self.aseprite[i].path) else { continue };
            let img = img.into_rgba8();
            self.aseprite[i].seen = m;
            if img.as_raw() == &self.aseprite[i].last {
                continue;
            }
            let patch = self.aseprite[i].patch;
            if [img.width(), img.height()] != patch.size {
                self.notify(format!(
                    "The Aseprite image is {}×{}, the patch {}×{}: only the overlap is used",
                    img.width(),
                    img.height(),
                    patch.size[0],
                    patch.size[1]
                ));
            }
            let Some(o) = self.doc.get(patch.obj) else { continue };
            let mut vol = o.vol.clone();
            let n = patch.apply(&mut vol, &img);
            self.aseprite[i].last = img.into_raw();
            if n > 0 {
                self.checkpoint("Aseprite Texture");
                if let Some(o) = self.doc.get_mut(patch.obj) {
                    o.vol = vol;
                }
                self.notify(format!("Aseprite: {n} cells updated"));
            }
        }
    }
}

fn sanitize(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.is_empty() { "object".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::rgb;

    #[test]
    fn planes_round_trip_and_cut_outs() {
        let mut vol = Volume::default();
        let red = rgb(200, 10, 10);
        // A 3 wide, 2 tall plane on the z = 4 grid line.
        for x in 0..3 {
            for y in 0..2 {
                vol.set_plane(PlaneKey { axis: 2, pos: IVec3::new(x, y, 4) }, red);
            }
        }
        // A separate plane far away isn't part of the patch.
        vol.set_plane(PlaneKey { axis: 2, pos: IVec3::new(50, 0, 4) }, red);
        let p = Patch::of_planes(1, &vol, PlaneKey { axis: 2, pos: IVec3::new(1, 1, 4) }, 1, Vec3::Y).unwrap();
        assert_eq!(p.size, [3, 2]);
        let mut img = p.render(&vol);
        assert_eq!(img.get_pixel(0, 0).0, [200, 10, 10, 255]);
        // Top-left pixel is the top-left cell seen from +z: x = 0, y = 1.
        img.put_pixel(0, 0, image::Rgba([0, 255, 0, 255]));
        img.put_pixel(2, 1, image::Rgba([0, 0, 0, 0]));
        assert_eq!(p.apply(&mut vol, &img), 2);
        assert_eq!(vol.plane(PlaneKey { axis: 2, pos: IVec3::new(0, 1, 4) }), rgb(0, 255, 0));
        assert_eq!(vol.plane(PlaneKey { axis: 2, pos: IVec3::new(2, 0, 4) }), 0);
        assert_eq!(vol.plane(PlaneKey { axis: 2, pos: IVec3::new(50, 0, 4) }), red);
        // Unchanged image changes nothing.
        let again = p.render(&vol);
        assert_eq!(p.apply(&mut vol, &again), 0);
    }

    #[test]
    fn faces_paint_and_reset() {
        let mut vol = Volume::default();
        let grey = rgb(100, 100, 100);
        for x in 0..4 {
            for z in 0..2 {
                vol.set(IVec3::new(x, 0, z), grey);
            }
        }
        // Top faces (+Y is DIRS[2]).
        let p = Patch::of_faces(1, &vol, IVec3::new(0, 0, 0), 2, Vec3::NEG_Z).unwrap();
        assert_eq!(p.size, [4, 2]);
        let mut img = p.render(&vol);
        img.put_pixel(3, 1, image::Rgba([255, 255, 0, 255]));
        assert_eq!(p.apply(&mut vol, &img), 1);
        // Seen from above, u = +x and v = +z.
        assert_eq!(vol.face_color(IVec3::new(3, 0, 1), 2), rgb(255, 255, 0));
        assert_eq!(vol.face_color(IVec3::new(3, 0, 1), 3), grey);
        img.put_pixel(3, 1, image::Rgba([0, 0, 0, 0]));
        assert_eq!(p.apply(&mut vol, &img), 1);
        assert_eq!(vol.face_color(IVec3::new(3, 0, 1), 2), grey);
    }

    #[test]
    fn frames_are_unmirrored() {
        // Seen from +x, image right is -z; from -x it's +z.
        let p = Patch { obj: 0, kind: Kind::Planes, axis: 0, layer: 0, side: 1, up: IVec3::Y, origin: [0, 0], size: [2, 1], depth: 0 };
        assert_eq!(p.cell(1, 0).z, -1);
        let q = Patch { side: -1, ..p };
        assert_eq!(q.cell(1, 0).z, 1);
    }

    #[test]
    fn follows_camera_roll() {
        // Top view: camera up -Z gives the unrotated frame (u = +x, v = +z).
        assert_eq!(round_up(1, Vec3::new(0.1, 0.0, -0.9)), IVec3::NEG_Z);
        let p = Patch { obj: 0, kind: Kind::Planes, axis: 1, layer: 0, side: 1, up: IVec3::NEG_Z, origin: [0, 0], size: [2, 2], depth: 0 };
        assert_eq!(frame(1, 1, p.up), (0, 1, 2, 1));
        // Orbited a quarter turn: +X is up, so image right is +Z, down is -X.
        let up = round_up(1, Vec3::new(0.8, 0.3, 0.2));
        assert_eq!(up, IVec3::X);
        assert_eq!(frame(1, 1, up), (2, 1, 0, -1));
        // Upside-down on a wall: -Y up, still unmirrored (right = -x from +z).
        assert_eq!(frame(2, 1, IVec3::NEG_Y), (0, -1, 1, 1));
        // Edge-on falls back.
        assert_eq!(round_up(2, Vec3::Z), IVec3::Y);
    }
}
