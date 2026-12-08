//! Orbit camera in voxel units (Y up). Perspective or orthographic.

use glam::{Mat4, Vec2, Vec3, Vec4Swizzles};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    /// Radians around Y (0 looks down −Z from +Z).
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    pub distance: f32,
    pub ortho: bool,
    /// Vertical field of view (radians).
    pub fov: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { target: Vec3::new(0.0, 8.0, 0.0), yaw: 0.7, pitch: 0.55, distance: 80.0, ortho: false, fov: 40f32.to_radians() }
    }
}

/// Standard views (numpad style).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewPreset {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
    Iso,
}

impl ViewPreset {
    pub fn angles(self) -> (f32, f32) {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            ViewPreset::Front => (0.0, 0.0),
            ViewPreset::Back => (PI, 0.0),
            ViewPreset::Right => (FRAC_PI_2, 0.0),
            ViewPreset::Left => (-FRAC_PI_2, 0.0),
            ViewPreset::Top => (0.0, FRAC_PI_2 - 1e-4),
            ViewPreset::Bottom => (0.0, -FRAC_PI_2 + 1e-4),
            ViewPreset::Iso => (0.7, 0.55),
        }
    }
}

/// A ray in voxel space.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }

    /// Where the ray meets the plane `p · n = d`.
    pub fn hit_plane(&self, n: Vec3, d: f32) -> Option<f32> {
        let den = self.dir.dot(n);
        if den.abs() < 1e-6 {
            return None;
        }
        let t = (d - self.origin.dot(n)) / den;
        (t > 0.0).then_some(t)
    }
}

/// Closest the eye gets to the orbit target (voxels).
pub const MIN_DISTANCE: f32 = 0.5;
/// Up close, a zoom notch moves at least this share of `NEAR_STEP` voxels
/// (times the notch's factor), so zooming doesn't crawl near surfaces.
const NEAR_STEP: f32 = 16.0;

impl Camera {
    /// Unit vector from the target toward the eye.
    pub fn back(&self) -> Vec3 {
        Vec3::new(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), self.yaw.cos() * self.pitch.cos())
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.distance
    }

    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin())
    }

    pub fn up(&self) -> Vec3 {
        self.back().cross(self.right()).normalize()
    }

    pub fn view(&self) -> Mat4 {
        let up = if self.pitch.abs() > 1.5 { Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos()) * self.pitch.signum() } else { Vec3::Y };
        Mat4::look_at_rh(self.eye(), self.target, up)
    }

    fn near_far(&self) -> (f32, f32) {
        (self.distance * 0.005, self.distance * 40.0 + 4000.0)
    }

    /// Half the visible height at the target (orthographic size).
    pub fn half_height(&self) -> f32 {
        self.distance * (self.fov * 0.5).tan()
    }

    pub fn proj(&self, aspect: f32) -> Mat4 {
        let (n, f) = self.near_far();
        if self.ortho {
            let h = self.half_height();
            let w = h * aspect;
            Mat4::orthographic_rh(-w, w, -h, h, -f, f)
        } else {
            Mat4::perspective_rh(self.fov, aspect, n, f)
        }
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj(aspect) * self.view()
    }

    /// Ray through a point of the viewport (`uv` in 0..1, y down).
    pub fn ray(&self, uv: Vec2, aspect: f32) -> Ray {
        let inv = self.view_proj(aspect).inverse();
        let ndc = Vec2::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let a = inv * ndc.extend(0.0).extend(1.0);
        let b = inv * ndc.extend(1.0).extend(1.0);
        let a = a.xyz() / a.w;
        let b = b.xyz() / b.w;
        Ray { origin: a, dir: (b - a).normalize() }
    }

    /// Project a point to viewport coordinates (0..1, y down) and depth.
    pub fn project(&self, p: Vec3, aspect: f32) -> Option<(Vec2, f32)> {
        let c = self.view_proj(aspect) * p.extend(1.0);
        if c.w <= 1e-6 {
            return None;
        }
        let n = c.xyz() / c.w;
        Some((Vec2::new(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5), n.z))
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-1.5707, 1.5707);
    }

    /// Pan by a screen delta in points for a viewport `h` points tall, so a
    /// point `depth` in front of the eye (along the view) follows
    /// the pointer; `None` uses the orbit target's depth. Grabbing the
    /// surface under the pointer keeps panning 1:1 at any zoom, even when
    /// the target sits right in front of the camera.
    pub fn pan_at(&mut self, dx: f32, dy: f32, h: f32, depth: Option<f32>) {
        let half = if self.ortho {
            self.half_height()
        } else {
            depth.unwrap_or(self.distance).max(0.01) * (self.fov * 0.5).tan()
        };
        let k = 2.0 * half / h.max(1.0);
        self.target += (-self.right() * dx + self.up() * dy) * k;
    }

    /// Depth along the view of world point `p` (for `pan_at`).
    pub fn depth_of(&self, p: Vec3) -> f32 {
        (p - self.eye()).dot(-self.back())
    }

    /// Zoom by `factor` (< 1 moves closer) keeping `anchor` under the cursor.
    ///
    /// Perspective zoom moves the eye toward the anchor: by a share of the
    /// distance far away, but at least `NEAR_STEP` voxels' worth per notch up
    /// close, so it doesn't crawl as it gets near; it stops just short of the
    /// surface. Over empty space it flies forward. The orbit centre goes to the
    /// anchor's depth, so orbiting afterwards turns around what you zoomed to.
    pub fn zoom(&mut self, factor: f32, anchor: Option<Vec3>) {
        if self.ortho {
            let old = self.distance;
            self.distance = (old * factor).clamp(MIN_DISTANCE, 20000.0);
            if let Some(a) = anchor {
                let k = 1.0 - self.distance / old;
                self.target += (a - self.target) * k;
            }
            return;
        }
        let eye = self.eye();
        let fwd = -self.back();
        let k = 1.0 - factor;
        // An anchor behind (or right at) the eye can't be zoomed toward.
        let anchor = anchor.filter(|a| self.depth_of(*a) > 1e-3);
        let new_eye = match anchor {
            Some(a) if factor < 1.0 => {
                let to = a - eye;
                let dist = to.length();
                // Stop just in front of the surface (pointing at something
                // farther away zooms on toward that).
                let room = (dist - MIN_DISTANCE).max(0.0);
                eye + to / dist * (dist * k).max(NEAR_STEP * k).min(room)
            }
            // Zoom out: scale the eye's offset from the anchor.
            Some(a) => a + (eye - a) * factor,
            None if factor < 1.0 => eye + fwd * (self.distance * k).max(NEAR_STEP * k),
            None => eye + fwd * self.distance * k,
        };
        let depth = anchor.map(|a| (a - new_eye).dot(fwd)).filter(|d| *d > MIN_DISTANCE);
        self.distance = depth.unwrap_or(self.distance * factor).clamp(MIN_DISTANCE, 20000.0);
        self.target = new_eye + fwd * self.distance;
    }

    /// Fit a box (voxel units) into view.
    pub fn frame(&mut self, lo: Vec3, hi: Vec3) {
        self.target = (lo + hi) * 0.5;
        let r = ((hi - lo).length() * 0.5).max(2.0);
        self.distance = r / (self.fov * 0.5).sin() * 1.05;
    }

    pub fn set_preset(&mut self, p: ViewPreset) {
        let (y, x) = p.angles();
        self.yaw = y;
        self.pitch = x;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_through_centre_points_at_target() {
        let c = Camera::default();
        let r = c.ray(Vec2::splat(0.5), 1.5);
        let to = (c.target - r.origin).normalize();
        assert!(r.dir.dot(to) > 0.9999);
        let (uv, _) = c.project(c.target, 1.5).unwrap();
        assert!((uv - Vec2::splat(0.5)).length() < 1e-4);
    }

    #[test]
    fn ortho_ray_is_parallel() {
        let c = Camera { ortho: true, ..Default::default() };
        let a = c.ray(Vec2::new(0.1, 0.2), 1.0);
        let b = c.ray(Vec2::new(0.9, 0.7), 1.0);
        assert!(a.dir.dot(b.dir) > 0.9999);
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    #[test]
    fn zooming_in_close_never_passes_the_surface_and_panning_follows_it() {
        let mut c = Camera::default();
        let anchor = Vec3::new(4.0, 0.0, 4.0);
        for _ in 0..60 {
            c.zoom(0.85, Some(anchor));
            // In front of what's under the cursor, never through it.
            assert!((c.eye() - anchor).length() >= MIN_DISTANCE - 1e-3);
        }
        // Over empty space it keeps flying forward.
        let fwd = |c: &Camera| c.eye().dot(-c.back());
        let before = fwd(&c);
        c.zoom(0.85, None);
        assert!(fwd(&c) > before);
        // Panning at the grabbed surface's depth moves it with the pointer.
        let c0 = {
            let mut c = Camera::default();
            for _ in 0..8 {
                c.zoom(0.85, Some(anchor));
            }
            c
        };
        let mut c = c0;
        let depth = c.depth_of(anchor);
        assert!(depth > 0.0);
        c.pan_at(100.0, 0.0, 700.0, Some(depth));
        let moved = (c.target - c0.target).length();
        let expected = 100.0 / 700.0 * 2.0 * depth.max(0.01) * (c.fov * 0.5).tan();
        assert!((moved - expected).abs() < 1e-3 * expected.max(1e-3));
    }
}

#[cfg(test)]
mod zoom_speed_tests {
    use super::*;

    /// Notches to get from `start` voxels away to within 1 voxel of a
    /// surface under the cursor.
    fn notches(start: f32) -> usize {
        let mut c = Camera::default();
        let a = c.target;
        c.distance = start;
        let f = (-50.0f32 * 0.0024).exp();
        let mut n = 0;
        while (c.eye() - a).length() > 1.0 && n < 500 {
            c.zoom(f, Some(a));
            n += 1;
        }
        n
    }

    #[test]
    fn zooming_toward_a_surface_does_not_crawl() {
        assert!(notches(60.0) <= 25, "{}", notches(60.0));
        assert!(notches(10.0) <= 10, "{}", notches(10.0));
    }

    #[test]
    fn zoom_reaches_the_surface_quickly_and_stops_there() {
        let mut c = Camera::default();
        let a = c.target;
        c.distance = 3.0;
        for _ in 0..5 {
            c.zoom(0.8, Some(a));
        }
        // Got there in a few notches, and stopped just short of it.
        assert!(((c.eye() - a).length() - MIN_DISTANCE).abs() < 1e-3);
    }

    #[test]
    fn zoom_out_then_in_comes_back() {
        let mut c = Camera::default();
        let a = c.target + Vec3::new(3.0, -2.0, 1.0);
        let eye = c.eye();
        c.zoom(1.25, Some(a));
        c.zoom(0.8, Some(a));
        assert!((c.eye() - eye).length() < 1e-3);
    }
}
