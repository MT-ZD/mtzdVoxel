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

    /// Pan by a screen delta in points for a viewport `h` points tall.
    pub fn pan(&mut self, dx: f32, dy: f32, h: f32) {
        let k = 2.0 * self.half_height() / h.max(1.0);
        self.target += (-self.right() * dx + self.up() * dy) * k;
    }

    /// Zoom by `factor` (< 1 moves closer) keeping `anchor` under the cursor.
    pub fn zoom(&mut self, factor: f32, anchor: Option<Vec3>) {
        let old = self.distance;
        self.distance = (self.distance * factor).clamp(0.5, 20000.0);
        if let Some(a) = anchor {
            let k = 1.0 - self.distance / old;
            self.target += (a - self.target) * k;
        }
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
