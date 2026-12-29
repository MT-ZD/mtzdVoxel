//! GPU viewport renderer. The app builds a `SceneFrame` each frame (camera,
//! chunk meshes, ghosts, overlay lines); an egui paint callback uploads what
//! changed, renders the scene offscreen (4× MSAA, depth) during `prepare`
//! and composites it into the egui pass in `paint`.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::{self, wgpu};
use glam::{Mat4, Vec3};

use crate::mesher::Face;

pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const DRAW_STRIDE: u64 = 256;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    pub sun: [f32; 4],
    pub params: [f32; 4],
    pub grid: [f32; 4],
    /// Image-based lighting: irradiance as 9 spherical harmonics (RGB),
    /// pre-scaled so the shader's sum is the diffuse light.
    pub env: [[f32; 4]; 9],
    /// x: image-based lighting on, y: exposure, z: tone map (ACES).
    pub light: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DrawUniform {
    origin: [f32; 4],
    tint: [f32; 4],
    extra: [f32; 4],
    _pad: [f32; 52],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Line {
    pub a: [f32; 3],
    pub b: [f32; 3],
    /// Linear RGBA (straight alpha).
    pub color: [f32; 4],
    /// Width in physical pixels.
    pub width: f32,
}

impl Line {
    pub fn new(a: Vec3, b: Vec3, color: egui::Color32, width: f32) -> Line {
        Line { a: a.into(), b: b.into(), color: linear(color), width }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct TriVertex {
    pub pos: [f32; 3],
    /// Linear RGBA (straight alpha).
    pub color: [f32; 4],
}

/// An sRGB egui colour as linear RGBA (straight alpha).
pub fn linear(c: egui::Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let l = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    [l(r), l(g), l(b), a as f32 / 255.0]
}

/// One chunk mesh (or a ghost preview mesh) to draw.
#[derive(Clone)]
pub struct DrawItem {
    /// Stable identity of the GPU buffer.
    pub key: u64,
    /// Changes when `faces` changes.
    pub generation: u64,
    pub faces: Arc<Vec<Face>>,
    pub origin: Vec3,
    pub tint: [f32; 4],
    /// x: selection highlight, y: flat (no AO).
    pub extra: [f32; 4],
}

pub struct SceneFrame {
    pub size_px: [u32; 2],
    pub globals: Globals,
    pub opaque: Vec<DrawItem>,
    pub ghosts: Vec<DrawItem>,
    pub lines: Vec<Line>,
    pub lines_top: Vec<Line>,
    /// Translucent triangles, depth-tested, drawn after the grid.
    pub tris: Vec<TriVertex>,
    pub grid: bool,
    /// Draw the models see-through (blended, no depth writes).
    pub xray: bool,
    pub clear: [f64; 4],
}

impl SceneFrame {
    pub fn globals(view_proj: Mat4, eye: Vec3, size_px: [u32; 2], ortho: bool, edges: f32, vpm: u32, grid: (u32, f32), distance: f32) -> Globals {
        let sun = Vec3::new(0.45, 0.85, 0.3).normalize();
        Globals {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            cam_pos: eye.extend(1.0).into(),
            sun: [sun.x, sun.y, sun.z, if ortho { 1.0 } else { 0.0 }],
            params: [size_px[0] as f32, size_px[1] as f32, edges, vpm as f32],
            grid: [1.0, grid.1, distance, grid.0 as f32],
            env: [[0.0; 4]; 9],
            light: [0.0; 4],
        }
    }
}

struct Targets {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolve: wgpu::TextureView,
    resolve_tex: wgpu::Texture,
    blit_bind: wgpu::BindGroup,
}

struct MeshBuf {
    generation: u64,
    buf: Option<wgpu::Buffer>,
    count: u32,
    used: bool,
}

/// GPU state kept in egui's callback resources.
pub struct Gpu {
    globals: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
    draw_layout: wgpu::BindGroupLayout,
    draw_buf: wgpu::Buffer,
    draw_bind: wgpu::BindGroup,
    draw_cap: u64,
    face: wgpu::RenderPipeline,
    ghost: wgpu::RenderPipeline,
    xray: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    line_depth: wgpu::RenderPipeline,
    line_top: wgpu::RenderPipeline,
    tri: wgpu::RenderPipeline,
    tris: wgpu::Buffer,
    tris_cap: u64,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    lines: wgpu::Buffer,
    lines_cap: u64,
    targets: Option<Targets>,
    meshes: HashMap<u64, MeshBuf>,
    /// Draw order of the last prepared frame: (key, uniform slot).
    order: Vec<(u64, u32)>,
}

fn depth_state(write: bool, cmp: wgpu::CompareFunction) -> Option<wgpu::DepthStencilState> {
    Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(write), depth_compare: Some(cmp), stencil: Default::default(), bias: Default::default() })
}

impl Gpu {
    /// `target` is the egui pass format, `egui_samples` its MSAA count.
    pub fn new(device: &wgpu::Device, target: wgpu::TextureFormat, egui_samples: u32) -> Gpu {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/scene.wgsl").into()) });
        let uniform_entry = |dynamic: bool| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: dynamic, min_binding_size: None },
            count: None,
        };
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("globals"), entries: &[uniform_entry(false)] });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("draw"), entries: &[uniform_entry(true)] });
        let globals = device.create_buffer(&wgpu::BufferDescriptor { label: Some("globals"), size: std::mem::size_of::<Globals>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let globals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("globals"), layout: &globals_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }] });
        let draw_cap = 256;
        let (draw_buf, draw_bind) = Self::draw_buffer(device, &draw_layout, draw_cap);

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("scene"), bind_group_layouts: &[Some(&globals_layout), Some(&draw_layout)], immediate_size: 0 });
        let line_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("lines"), bind_group_layouts: &[Some(&globals_layout)], immediate_size: 0 });
        let face_attrs = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32x2, offset: 0, shader_location: 0 }];
        let face_buffers = [Some(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Instance, attributes: &face_attrs })];
        let ms = wgpu::MultisampleState { count: SAMPLES, ..Default::default() };
        let premul = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let face_pipeline = |label: &str, blend: Option<wgpu::BlendState>, depth: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_face"), buffers: &face_buffers, compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_face"),
                    targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: depth,
                multisample: ms,
                multiview_mask: None,
                cache: None,
            })
        };
        let face = face_pipeline("faces", None, depth_state(true, wgpu::CompareFunction::Less));
        // Ghosts may lie exactly on existing faces (bucket preview): pull
        // them slightly toward the camera so they win the depth test.
        let ghost_depth = Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState { constant: -2, slope_scale: -1.0, clamp: 0.0 },
        });
        let ghost = face_pipeline("ghosts", Some(wgpu::BlendState::ALPHA_BLENDING), ghost_depth);
        let xray = face_pipeline("x-ray", Some(wgpu::BlendState::ALPHA_BLENDING), depth_state(false, wgpu::CompareFunction::Always));
        let grid = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grid"),
            layout: Some(&line_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_grid"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_grid"),
                targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: Some(premul), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: depth_state(false, wgpu::CompareFunction::LessEqual),
            multisample: ms,
            multiview_mask: None,
            cache: None,
        });
        let line_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32];
        let line_buffers = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Line>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &line_attrs })];
        let line_pipeline = |label: &str, cmp: wgpu::CompareFunction| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&line_layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_line"), buffers: &line_buffers, compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_line"),
                    targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: Some(premul), write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(cmp),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: -2, slope_scale: -1.0, clamp: 0.0 },
                }),
                multisample: ms,
                multiview_mask: None,
                cache: None,
            })
        };
        let tri_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
        let tri_buffers = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<TriVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &tri_attrs })];
        let tri = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tris"),
            layout: Some(&line_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_tri"), buffers: &tri_buffers, compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: Some(premul), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: depth_state(false, wgpu::CompareFunction::LessEqual),
            multisample: ms,
            multiview_mask: None,
            cache: None,
        });
        let tris_cap = 1024;
        let tris = Self::vertex_buffer(device, "tris", tris_cap * std::mem::size_of::<TriVertex>() as u64);
        let line_depth = line_pipeline("lines", wgpu::CompareFunction::LessEqual);
        let line_top = line_pipeline("lines on top", wgpu::CompareFunction::Always);

        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let blit_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blit"), bind_group_layouts: &[Some(&blit_layout)], immediate_size: 0 });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit"),
            layout: Some(&blit_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_blit"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if target.is_srgb() { "fs_blit_srgb" } else { "fs_blit" }),
                targets: &[Some(wgpu::ColorTargetState { format: target, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: egui_samples.max(1), ..Default::default() },
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("scene"), ..Default::default() });
        let lines_cap = 1024;
        let lines = Self::line_buffer(device, lines_cap);
        Gpu {
            globals,
            globals_bind,
            draw_layout,
            draw_buf,
            draw_bind,
            draw_cap,
            face,
            ghost,
            xray,
            grid,
            line_depth,
            line_top,
            tri,
            tris,
            tris_cap,
            blit,
            blit_layout,
            sampler,
            lines,
            lines_cap,
            targets: None,
            meshes: HashMap::new(),
            order: Vec::new(),
        }
    }

    fn draw_buffer(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, cap: u64) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("draws"), size: cap * DRAW_STRIDE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("draws"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buf, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<DrawUniform>() as u64) }),
            }],
        });
        (buf, bind)
    }

    fn vertex_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }

    fn line_buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("lines"), size: cap * std::mem::size_of::<Line>() as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if self.targets.as_ref().map(|t| t.size == size).unwrap_or(false) {
            return;
        }
        let extent = wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 };
        let tex = |label: &str, format: wgpu::TextureFormat, samples: u32, usage: wgpu::TextureUsages| {
            device
                .create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] })
                .create_view(&Default::default())
        };
        let msaa = tex("scene msaa", SCENE_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let depth = tex("scene depth", DEPTH_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolve_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let resolve = resolve_tex.create_view(&Default::default());
        let blit_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blit"),
            layout: &self.blit_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&resolve) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
        });
        self.targets = Some(Targets { size, msaa, depth, resolve, resolve_tex, blit_bind });
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, item: &DrawItem) {
        let e = self.meshes.entry(item.key).or_insert(MeshBuf { generation: u64::MAX, buf: None, count: 0, used: true });
        e.used = true;
        if e.generation == item.generation {
            return;
        }
        e.generation = item.generation;
        e.count = item.faces.len() as u32;
        if item.faces.is_empty() {
            e.buf = None;
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&item.faces[..]);
        let fits = e.buf.as_ref().map(|b| b.size() >= bytes.len() as u64 && b.size() <= bytes.len() as u64 * 4).unwrap_or(false);
        if !fits {
            e.buf = Some(device.create_buffer(&wgpu::BufferDescriptor { label: Some("chunk"), size: (bytes.len() as u64).next_multiple_of(256), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        }
        queue.write_buffer(e.buf.as_ref().unwrap(), 0, bytes);
    }

    /// Upload and render a frame into the offscreen targets.
    pub fn prepare_frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, f: &SceneFrame) {
        self.ensure_targets(device, f.size_px);
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&f.globals));
        for m in self.meshes.values_mut() {
            m.used = false;
        }
        for item in f.opaque.iter().chain(f.ghosts.iter()) {
            self.upload(device, queue, item);
        }
        self.meshes.retain(|_, m| m.used);
        // Per-draw uniforms.
        let n = (f.opaque.len() + f.ghosts.len()) as u64;
        if n > self.draw_cap {
            self.draw_cap = n.next_power_of_two();
            let (b, g) = Self::draw_buffer(device, &self.draw_layout, self.draw_cap);
            self.draw_buf = b;
            self.draw_bind = g;
        }
        if n > 0 {
            let mut data = vec![DrawUniform::zeroed(); n as usize];
            for (i, it) in f.opaque.iter().chain(f.ghosts.iter()).enumerate() {
                data[i] = DrawUniform { origin: it.origin.extend(0.0).into(), tint: it.tint, extra: it.extra, _pad: [0.0; 52] };
            }
            queue.write_buffer(&self.draw_buf, 0, bytemuck::cast_slice(&data));
        }
        self.order = f.opaque.iter().chain(f.ghosts.iter()).enumerate().map(|(i, it)| (it.key, i as u32)).collect();
        let nl = (f.lines.len() + f.lines_top.len()) as u64;
        if nl > self.lines_cap {
            self.lines_cap = nl.next_power_of_two();
            self.lines = Self::line_buffer(device, self.lines_cap);
        }
        if nl > 0 {
            let all: Vec<Line> = f.lines.iter().chain(f.lines_top.iter()).copied().collect();
            queue.write_buffer(&self.lines, 0, bytemuck::cast_slice(&all));
        }

        let nt = f.tris.len() as u64;
        if nt > self.tris_cap {
            self.tris_cap = nt.next_power_of_two();
            self.tris = Self::vertex_buffer(device, "tris", self.tris_cap * std::mem::size_of::<TriVertex>() as u64);
        }
        if nt > 0 {
            queue.write_buffer(&self.tris, 0, bytemuck::cast_slice(&f.tris));
        }

        let t = self.targets.as_ref().unwrap();
        let [r, g, b, a] = f.clear;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.msaa,
                depth_slice: None,
                resolve_target: Some(&t.resolve),
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &t.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.globals_bind, &[]);
        let draw = |pass: &mut wgpu::RenderPass, meshes: &HashMap<u64, MeshBuf>, items: &[DrawItem], first: usize, bind: &wgpu::BindGroup| {
            for (i, it) in items.iter().enumerate() {
                let Some(m) = meshes.get(&it.key) else { continue };
                let Some(buf) = &m.buf else { continue };
                pass.set_bind_group(1, bind, &[((first + i) as u64 * DRAW_STRIDE) as u32]);
                pass.set_vertex_buffer(0, buf.slice(..m.count as u64 * 8));
                pass.draw(0..6, 0..m.count);
            }
        };
        if !f.xray {
            pass.set_pipeline(&self.face);
            draw(&mut pass, &self.meshes, &f.opaque, 0, &self.draw_bind);
        }
        if f.grid {
            pass.set_pipeline(&self.grid);
            pass.draw(0..6, 0..1);
        }
        if nt > 0 {
            pass.set_pipeline(&self.tri);
            pass.set_vertex_buffer(0, self.tris.slice(..));
            pass.draw(0..nt as u32, 0..1);
        }
        if f.xray {
            // See-through: every front face blended over the grid.
            pass.set_pipeline(&self.xray);
            draw(&mut pass, &self.meshes, &f.opaque, 0, &self.draw_bind);
        }
        if !f.ghosts.is_empty() {
            pass.set_pipeline(&self.ghost);
            draw(&mut pass, &self.meshes, &f.ghosts, f.opaque.len(), &self.draw_bind);
        }
        if nl > 0 {
            pass.set_vertex_buffer(0, self.lines.slice(..));
            if !f.lines.is_empty() {
                pass.set_pipeline(&self.line_depth);
                pass.draw(0..6, 0..f.lines.len() as u32);
            }
            if !f.lines_top.is_empty() {
                pass.set_pipeline(&self.line_top);
                let s = f.lines.len() as u32;
                pass.draw(0..6, s..s + f.lines_top.len() as u32);
            }
        }
    }

    /// The last rendered frame (sRGB, premultiplied alpha), for reading back.
    pub fn resolved(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.resolve_tex)
    }

    pub fn paint(&self, pass: &mut wgpu::RenderPass<'static>) {
        let Some(t) = &self.targets else { return };
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &t.blit_bind, &[]);
        pass.draw(0..3, 0..1);
    }

}

/// The egui paint callback carrying one frame.
pub struct ViewportCallback {
    pub frame: Arc<SceneFrame>,
}

impl egui_wgpu::CallbackTrait for ViewportCallback {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, _screen: &egui_wgpu::ScreenDescriptor, encoder: &mut wgpu::CommandEncoder, res: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = res.get_mut::<Gpu>() {
            gpu.prepare_frame(device, queue, encoder, &self.frame);
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, res: &egui_wgpu::CallbackResources) {
        if let Some(gpu) = res.get::<Gpu>() {
            gpu.paint(pass);
        }
    }
}
