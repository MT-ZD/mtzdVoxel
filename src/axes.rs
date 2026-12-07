//! Display axes. The app shows Z up, Blender style (X right, Y into the
//! front view, Z up; red, green, blue). The data, the renderer and glTF
//! export stay Y-up, so this module translates at the UI:
//! display X = x, display Y = −z, display Z = y.

use egui::Color32;
use glam::IVec3;

/// Display name of internal axis `i`.
pub fn name(i: usize) -> &'static str {
    ["X", "Z", "Y"][i % 3]
}

/// Display colour of internal axis `i` (X red, Y green, Z blue).
pub fn color(i: usize) -> Color32 {
    [Color32::from_rgb(0xE5, 0x48, 0x4D), Color32::from_rgb(0x41, 0x8C, 0xF0), Color32::from_rgb(0x5C, 0xC8, 0x5C)][i % 3]
}

/// Sign from an internal coordinate to the display one.
pub fn sign(i: usize) -> i32 {
    if i % 3 == 2 { -1 } else { 1 }
}

/// Internal axes in display order (X, Y, Z).
pub const ORDER: [usize; 3] = [0, 2, 1];

/// Internal axis for an X / Y / Z key.
pub fn from_key(k: egui::Key) -> Option<usize> {
    match k {
        egui::Key::X => Some(0),
        egui::Key::Y => Some(2),
        egui::Key::Z => Some(1),
        _ => None,
    }
}

pub fn to_display(v: IVec3) -> IVec3 {
    IVec3::new(v.x, -v.z, v.y)
}

pub fn from_display(v: IVec3) -> IVec3 {
    IVec3::new(v.x, v.z, -v.y)
}

/// Size in display order (width X, depth Y, height Z).
pub fn size(v: IVec3) -> IVec3 {
    IVec3::new(v.x, v.z, v.y)
}

/// Name of the plane with internal normal `n`, e.g. "XY plane".
pub fn plane_name(n: usize) -> String {
    let others: Vec<&str> = ORDER.iter().filter(|a| **a != n % 3).map(|a| name(*a)).collect();
    format!("{}{} plane", others[0], others[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_names() {
        let v = IVec3::new(1, 2, 3);
        assert_eq!(from_display(to_display(v)), v);
        assert_eq!(to_display(IVec3::Y), IVec3::Z);
        assert_eq!(plane_name(1), "XY plane");
        assert_eq!(plane_name(0), "YZ plane");
        assert_eq!(plane_name(2), "XZ plane");
        assert_eq!(from_key(egui::Key::Z), Some(1));
    }
}
