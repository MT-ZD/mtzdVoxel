// Viewport scene: voxel faces (vertex pulling), the ground grid, overlay
// lines and the final composite into the egui pass.

struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    // xyz sun direction (toward the light), w = 1 for orthographic.
    sun: vec4<f32>,
    // x viewport width px, y height px, z voxel edge lines (0..1), w voxels per meter.
    params: vec4<f32>,
    // x grid on, y grid height (voxel units), z camera distance, w unused.
    grid: vec4<f32>,
    // Image-based lighting: 9 SH coefficients of the irradiance (rgb).
    env: array<vec4<f32>, 9>,
    // x IBL on, y exposure, z tone map.
    light: vec4<f32>,
};

struct Draw {
    origin: vec4<f32>,
    // Multiplied with the face colour; alpha < 1 for ghosts.
    tint: vec4<f32>,
    // x: highlight amount (selection), y: flat (ignore AO), z, w unused.
    extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var<uniform> d: Draw;

struct FaceOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
    @location(4) @interpolate(flat) plane: u32,
    @location(5) world: vec3<f32>,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

fn axis_vec(a: u32) -> vec3<f32> {
    if a == 0u { return vec3(1.0, 0.0, 0.0); }
    if a == 1u { return vec3(0.0, 1.0, 0.0); }
    return vec3(0.0, 0.0, 1.0);
}

@vertex
fn vs_face(@builtin(vertex_index) vi: u32, @location(0) face: vec2<u32>) -> FaceOut {
    let w = face.x;
    let cell = vec3<f32>(f32(w & 31u), f32((w >> 5u) & 31u), f32((w >> 10u) & 31u));
    let dir = (w >> 15u) & 7u;
    let is_plane = (w >> 26u) & 1u;
    let flip = (w >> 27u) & 1u;
    let axis = dir / 2u;
    let positive = (dir & 1u) == 0u;
    var corners_a = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    var corners_b = array<u32, 6>(1u, 2u, 3u, 1u, 3u, 0u);
    var corner = corners_a[vi];
    if flip == 1u { corner = corners_b[vi]; }
    let cu = select(0.0, 1.0, corner == 1u || corner == 2u);
    let cv = select(0.0, 1.0, corner >= 2u);
    let n = axis_vec(axis) * select(-1.0, 1.0, positive);
    let u = axis_vec((axis + 1u) % 3u);
    let v = axis_vec((axis + 2u) % 3u);
    var offset = 0.0;
    if is_plane == 0u && positive { offset = 1.0; }
    let p = d.origin.xyz + cell + axis_vec(axis) * offset + u * cu + v * cv;
    let ao = f32((w >> (18u + corner * 2u)) & 3u) / 3.0;
    var o: FaceOut;
    o.pos = g.view_proj * vec4(p, 1.0);
    let c = unpack4x8unorm(face.y);
    o.color = vec4(srgb_to_linear(c.rgb), 1.0) * d.tint;
    o.normal = n;
    o.uv = vec2(cu, cv);
    o.ao = select(ao, 1.0, d.extra.y > 0.5);
    o.plane = is_plane;
    o.world = p;
    return o;
}

// Diffuse light from the environment for normal `n` (SH9, pre-scaled).
fn env_light(n: vec3<f32>) -> vec3<f32> {
    let e = g.env;
    var c = e[0].rgb * 0.282095;
    c += e[1].rgb * 0.488603 * n.y + e[2].rgb * 0.488603 * n.z + e[3].rgb * 0.488603 * n.x;
    c += e[4].rgb * 1.092548 * n.x * n.y + e[5].rgb * 1.092548 * n.y * n.z;
    c += e[6].rgb * 0.315392 * (3.0 * n.z * n.z - 1.0);
    c += e[7].rgb * 1.092548 * n.x * n.z + e[8].rgb * 0.546274 * (n.x * n.x - n.y * n.y);
    return max(c, vec3(0.0));
}

// ACES filmic curve (Narkowicz fit).
fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3(0.0), vec3(1.0));
}

fn shade(base: vec3<f32>, n: vec3<f32>, ao: f32) -> vec3<f32> {
    if g.light.x > 0.5 {
        let lit = base * env_light(n) * mix(0.3, 1.0, ao) * g.light.y;
        return select(lit, aces(lit), g.light.z > 0.5);
    }
    let sun = normalize(g.sun.xyz);
    let diffuse = max(dot(n, sun), 0.0);
    // Hemisphere sky light: bright from above, dim from below.
    let sky = mix(0.18, 0.62, n.y * 0.5 + 0.5);
    // Fixed per-axis contrast so every face direction reads differently.
    var side = 1.0;
    if abs(n.x) > 0.5 { side = 0.86; }
    if abs(n.z) > 0.5 { side = 0.74; }
    let occl = mix(0.32, 1.0, ao);
    return base * (sky * occl + diffuse * 0.62 * mix(0.55, 1.0, ao)) * side;
}

@fragment
fn fs_face(i: FaceOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = i.normal;
    if i.plane == 1u && !front { n = -n; }
    // Ghosts: only faces turned toward the camera, so the translucent
    // preview doesn't stack up its back side.
    let to_eye = normalize(g.cam_pos.xyz - i.world);
    if d.extra.z > 0.5 && i.plane == 0u && dot(n, to_eye) < 0.0 { discard; }
    // Smooth the AO curve a little.
    let ao = smoothstep(0.0, 1.0, i.ao);
    var col = shade(i.color.rgb, n, ao);
    // Voxel edge lines, anti-aliased in screen space.
    if g.params.z > 0.0 && d.extra.z < 0.5 {
        let e = min(min(i.uv.x, 1.0 - i.uv.x), min(i.uv.y, 1.0 - i.uv.y));
        let fw = max(fwidth(i.uv.x) + fwidth(i.uv.y), 1e-4);
        // Fade the lines out when voxels get tiny on screen.
        let fade = clamp((0.25 - fw) * 6.0, 0.0, 1.0);
        let line = 1.0 - smoothstep(0.0, fw * 1.2, e);
        col = col * (1.0 - line * 0.22 * g.params.z * fade);
    }
    // Selection highlight: a cool rim toward the camera.
    if d.extra.x > 0.0 {
        let view = normalize(g.cam_pos.xyz - i.world);
        let rim = pow(1.0 - max(dot(n, view), 0.0), 2.0);
        col = mix(col, vec3(0.25, 0.55, 1.0), rim * 0.35 * d.extra.x);
    }
    // X-ray: a fixed opacity.
    return vec4(col, select(i.color.a, d.extra.w, d.extra.w > 0.0));
}

// ---------------------------------------------------------------------------
// Grid: a large quad on the plane given by `grid` (w the normal axis: 1
// the ground, 0 / 2 a side wall; y its position), lines every voxel and
// every meter, fading with distance.

struct GridOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
};

// The two in-plane coordinates of `p`: (x, z) on the ground, (z, y) on an
// X wall, (x, y) on a Z wall.
fn grid_uv(p: vec3<f32>) -> vec2<f32> {
    let axis = u32(g.grid.w + 0.5);
    if axis == 0u { return p.zy; }
    if axis == 2u { return p.xy; }
    return p.xz;
}

fn grid_point(uv: vec2<f32>, h: f32) -> vec3<f32> {
    let axis = u32(g.grid.w + 0.5);
    if axis == 0u { return vec3(h, uv.y, uv.x); }
    if axis == 2u { return vec3(uv.x, uv.y, h); }
    return vec3(uv.x, h, uv.y);
}

@vertex
fn vs_grid(@builtin(vertex_index) vi: u32) -> GridOut {
    var c = array<vec2<f32>, 6>(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0));
    let ext = max(g.grid.z * 30.0, 400.0);
    let uv = grid_uv(g.cam_pos.xyz) + c[vi] * ext;
    let p = grid_point(uv, g.grid.y);
    var o: GridOut;
    o.pos = g.view_proj * vec4(p, 1.0);
    o.world = p;
    return o;
}

fn grid_line(coord: vec2<f32>, spacing: f32, width: f32) -> f32 {
    let c = coord / spacing;
    let fw = fwidth(c);
    let gl = abs(fract(c - 0.5) - 0.5) / max(fw, vec2(1e-5));
    let l = min(gl.x, gl.y);
    return 1.0 - min(l / width, 1.0);
}

@fragment
fn fs_grid(i: GridOut) -> @location(0) vec4<f32> {
    let xz = grid_uv(i.world);
    let axis = u32(g.grid.w + 0.5);
    // On a wall the camera faces it squarely: fade by in-plane distance.
    var dist = length(g.cam_pos.xyz - i.world);
    if axis != 1u { dist = length(xz - grid_uv(g.cam_pos.xyz)) + g.grid.z; }
    let fade = 1.0 - smoothstep(g.grid.z * 2.0, g.grid.z * 12.0, dist);
    let vpm = max(g.params.w, 1.0);
    // Fade the per-voxel grid out when cells get small on screen.
    let cell_px = 1.0 / max(length(fwidth(xz)), 1e-5);
    let fine_alpha = clamp((cell_px - 4.0) / 10.0, 0.0, 1.0);
    let fine = grid_line(xz, 1.0, 1.0) * fine_alpha * 0.16;
    // Meter lines fade out where they crowd together (grazing angles, far away).
    let meter_px = vpm * cell_px;
    let meter_alpha = clamp((meter_px - 6.0) / 18.0, 0.0, 1.0);
    let meter = grid_line(xz, vpm, 1.3) * 0.38 * meter_alpha;
    var a = max(fine, meter);
    var col = vec3(0.55);
    // Axis lines. Ground: X red, (display) Y green. X wall: the ground line
    // is display Y (green); Z wall: X (red); the upright line is Z (blue).
    let fw = fwidth(xz);
    let ax = 1.0 - min(abs(xz.y) / max(fw.y * 1.5, 1e-5), 1.0);
    let az = 1.0 - min(abs(xz.x) / max(fw.x * 1.5, 1e-5), 1.0);
    var col_ax = vec3(0.86, 0.25, 0.25);
    var col_az = vec3(0.30, 0.75, 0.30);
    if axis == 0u { col_ax = vec3(0.30, 0.75, 0.30); col_az = vec3(0.30, 0.50, 0.95); }
    if axis == 2u { col_az = vec3(0.30, 0.50, 0.95); }
    if ax > 0.01 { col = mix(col, col_ax, ax); a = max(a, ax * 0.8); }
    if az > 0.01 { col = mix(col, col_az, az); a = max(a, az * 0.8); }
    return vec4(col * a * fade, a * fade);
}

// ---------------------------------------------------------------------------
// Overlay lines: one instance per segment, expanded to a screen-space quad.

struct LineIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) width: f32,
};

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(@builtin(vertex_index) vi: u32, l: LineIn) -> LineOut {
    var ends = array<f32, 6>(0.0, 0.0, 1.0, 0.0, 1.0, 1.0);
    var sides = array<f32, 6>(-1.0, 1.0, 1.0, -1.0, 1.0, -1.0);
    let ca = g.view_proj * vec4(l.a, 1.0);
    let cb = g.view_proj * vec4(l.b, 1.0);
    let vp = g.params.xy;
    let sa = ca.xy / ca.w * vp;
    let sb = cb.xy / cb.w * vp;
    var dir = sb - sa;
    if length(dir) < 1e-4 { dir = vec2(1.0, 0.0); }
    let nrm = normalize(vec2(-dir.y, dir.x));
    let c = select(ca, cb, ends[vi] > 0.5);
    let off = nrm * sides[vi] * l.width / vp * c.w;
    var o: LineOut;
    o.pos = vec4(c.xy + off, c.z, c.w);
    o.color = l.color;
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    return vec4(i.color.rgb * i.color.a, i.color.a);
}

// ---------------------------------------------------------------------------
// Translucent triangles (the size reference).

struct TriIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_tri(t: TriIn) -> LineOut {
    var o: LineOut;
    o.pos = g.view_proj * vec4(t.pos, 1.0);
    o.color = t.color;
    return o;
}

// ---------------------------------------------------------------------------
// Composite: the resolved scene into the egui render pass.

@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var scene_smp: sampler;

struct BlitOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) vi: u32) -> BlitOut {
    let p = vec2(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: BlitOut;
    o.pos = vec4(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2(p.x, 1.0 - p.y);
    return o;
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}

@fragment
fn fs_blit(i: BlitOut) -> @location(0) vec4<f32> {
    let c = textureSample(scene_tex, scene_smp, i.uv);
    return vec4(linear_to_srgb(c.rgb), 1.0);
}

@fragment
fn fs_blit_srgb(i: BlitOut) -> @location(0) vec4<f32> {
    let c = textureSample(scene_tex, scene_smp, i.uv);
    return vec4(c.rgb, 1.0);
}
