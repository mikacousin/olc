//! Multi-slot GPU `wgpu` 2D line display-list renderer for `Plan2D`.
//!
//! Used for static / semi-static 1px wireframe layers (DXF/DWG floorplan underlays,
//! MVR scenery projections, and stage metric grid) so pan/zoom/60Hz redraws require
//! zero CPU per-segment tessellation and zero per-frame vertex uploads.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

/// GPU display-list slot for DXF/DWG vector underlays.
pub const SLOT_DXF_UNDERLAY: u32 = 0;
/// GPU display-list slot for MVR 2D projected scenery wireframes.
pub const SLOT_MVR_SCENERY: u32 = 1;
/// GPU display-list slot for the stage metric grid and world axes.
pub const SLOT_STAGE_GRID: u32 = 2;
/// GPU display-list slot for static GDTF 2D SVG fixture symbol strokes.
pub const SLOT_FIXTURE_STROKES: u32 = 3;
/// Base GPU display-list slot for multi-underlay 2D rendering (`SLOT_DXF_UNDERLAY_BASE + idx`).
pub const SLOT_DXF_UNDERLAY_BASE: u32 = 100;

/// One vertex of a 2D line segment in native/local coordinates.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq)]
pub struct PlanLineVertex {
    pub pos: [f32; 2],
    /// Unpremultiplied RGBA in `[0.0, 1.0]` (sRGB-compatible with egui colors).
    pub color: [f32; 4],
}

impl PlanLineVertex {
    #[inline]
    pub fn from_rgba_u8(pos: [f32; 2], rgba: [u8; 4]) -> Self {
        Self {
            pos,
            color: [
                rgba[0] as f32 / 255.0,
                rgba[1] as f32 / 255.0,
                rgba[2] as f32 / 255.0,
                rgba[3] as f32 / 255.0,
            ],
        }
    }

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRS: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

/// Per-frame GPU uniform for transforming local 2D coordinates to clip space.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PlanLinesUniform {
    /// `[origin_x, origin_y, scale_x, scale_y]`
    pub underlay_a: [f32; 4],
    /// `[cos_rot, sin_rot, alpha, flip_x_sign]`
    pub underlay_b: [f32; 4],
    /// `[cam_center_x, cam_center_y, pixels_per_meter, _pad]`
    pub camera: [f32; 4],
    /// `[rect_w, rect_h, _pad0, _pad1]`
    pub viewport: [f32; 4],
}

impl PlanLinesUniform {
    pub fn from_scene(s: &PlanLinesScene) -> Self {
        let (sin_r, cos_r) = s.rotation_deg.to_radians().sin_cos();
        let flip = if s.flip_x { -1.0 } else { 1.0 };
        Self {
            underlay_a: [s.origin[0], s.origin[1], s.scale[0], s.scale[1]],
            underlay_b: [cos_r, sin_r, s.alpha.clamp(0.0, 1.0), flip],
            camera: [s.cam_center[0], s.cam_center[1], s.pixels_per_meter, 0.0],
            viewport: [s.rect_size[0].max(1.0), s.rect_size[1].max(1.0), 0.0, 0.0],
        }
    }

    /// CPU reference implementation matching `PLAN_LINES_WGSL` (used in unit tests).
    pub fn project_ndc(&self, local: [f32; 2]) -> [f32; 2] {
        let lx = local[0] * self.underlay_a[2];
        let ly = local[1] * self.underlay_a[3];
        let cos_r = self.underlay_b[0];
        let sin_r = self.underlay_b[1];
        let flip = self.underlay_b[3];
        let wx = self.underlay_a[0] + (lx * cos_r - ly * sin_r) * flip;
        let wy = self.underlay_a[1] + lx * sin_r + ly * cos_r;
        let dx_px = (wx - self.camera[0]) * self.camera[2];
        let dy_px = (wy - self.camera[1]) * self.camera[2];
        [
            dx_px / (0.5 * self.viewport[0]),
            dy_px / (0.5 * self.viewport[1]),
        ]
    }
}

/// Draw call descriptor for one 2D line display-list slot.
#[derive(Clone)]
pub struct PlanLinesScene {
    pub slot: u32,
    pub cache_key: u64,
    pub vertices: Arc<Vec<PlanLineVertex>>,
    pub origin: [f32; 2],
    pub scale: [f32; 2],
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub cam_center: [f32; 2],
    pub pixels_per_meter: f32,
    pub rect_size: [f32; 2],
    pub alpha: f32,
}

const PLAN_LINES_WGSL: &str = r#"
struct Uniforms {
    underlay_a: vec4<f32>, // origin_x, origin_y, scale_x, scale_y
    underlay_b: vec4<f32>, // cos_r, sin_r, alpha, flip_x_sign
    camera:     vec4<f32>, // cam_cx, cam_cy, ppm, _pad
    viewport:   vec4<f32>, // rect_w, rect_h, _pad0, _pad1
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let lx = in.pos.x * u.underlay_a.z;
    let ly = in.pos.y * u.underlay_a.w;
    let wx = u.underlay_a.x + (lx * u.underlay_b.x - ly * u.underlay_b.y) * u.underlay_b.w;
    let wy = u.underlay_a.y + lx * u.underlay_b.y + ly * u.underlay_b.x;

    let dx_px = (wx - u.camera.x) * u.camera.z;
    let dy_px = (wy - u.camera.y) * u.camera.z;
    let ndc_x = dx_px / (0.5 * u.viewport.x);
    let ndc_y = dy_px / (0.5 * u.viewport.y);

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.color = vec4<f32>(in.color.rgb, in.color.a * u.underlay_b.z);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

struct SlotGpu {
    cache_key: Option<u64>,
    vbufs: Vec<(wgpu::Buffer, u32)>,
    ubuf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct PlanLinesGpu {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    slots: HashMap<u32, SlotGpu>,
}

impl PlanLinesGpu {
    fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("plan_lines_shader"),
            source: wgpu::ShaderSource::Wgsl(PLAN_LINES_WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("plan_lines_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("plan_lines_layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("plan_lines_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(PlanLineVertex::layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            bgl,
            slots: HashMap::new(),
        }
    }

    fn slot_mut(&mut self, device: &wgpu::Device, slot_id: u32) -> &mut SlotGpu {
        let bgl = &self.bgl;
        self.slots.entry(slot_id).or_insert_with(|| {
            let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("plan_lines_ubuf"),
                size: std::mem::size_of::<PlanLinesUniform>() as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("plan_lines_bg"),
                layout: bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                }],
            });
            SlotGpu {
                cache_key: None,
                vbufs: Vec::new(),
                ubuf,
                bind_group,
            }
        })
    }
}

struct PlanLinesCallback {
    scene: PlanLinesScene,
}

impl egui_wgpu::CallbackTrait for PlanLinesCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if !callback_resources.contains::<PlanLinesGpu>() {
            let format = callback_resources
                .get::<wgpu::TextureFormat>()
                .copied()
                .unwrap_or(wgpu::TextureFormat::Bgra8UnormSrgb);
            callback_resources.insert(PlanLinesGpu::new(device, format));
        }
        let res = callback_resources
            .get_mut::<PlanLinesGpu>()
            .expect("PlanLinesGpu initialized");
        let slot = res.slot_mut(device, self.scene.slot);

        // Upload vertex buffers only when display list cache_key changes
        if slot.cache_key != Some(self.scene.cache_key) {
            let verts = &self.scene.vertices;
            slot.cache_key = Some(self.scene.cache_key);
            slot.vbufs.clear();
            if !verts.is_empty() {
                let chunk_verts = crate::max_vertices_per_buffer_chunk(
                    device.limits().max_buffer_size,
                    std::mem::size_of::<PlanLineVertex>(),
                    2,
                );
                for chunk in verts.chunks(chunk_verts) {
                    let bytes = bytemuck::cast_slice(chunk);
                    let buf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("plan_lines_vbuf"),
                        size: bytes.len() as wgpu::BufferAddress,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    queue.write_buffer(&buf, 0, bytes);
                    slot.vbufs.push((buf, chunk.len() as u32));
                }
            }
        }

        // Update per-frame camera/underlay transform uniform (64 bytes)
        let u = PlanLinesUniform::from_scene(&self.scene);
        queue.write_buffer(&slot.ubuf, 0, bytemuck::bytes_of(&u));

        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<PlanLinesGpu>() else {
            return;
        };
        let Some(slot) = res.slots.get(&self.scene.slot) else {
            return;
        };
        if slot.vbufs.is_empty() {
            return;
        }
        render_pass.set_pipeline(&res.pipeline);
        render_pass.set_bind_group(0, &slot.bind_group, &[]);
        for (vbuf, vcount) in &slot.vbufs {
            render_pass.set_vertex_buffer(0, vbuf.slice(..));
            render_pass.draw(0..*vcount, 0..1);
        }
    }
}

/// Build an `egui::PaintCallback` that renders a cached GPU 2D line display list inside `rect`.
pub fn plan_lines_paint_callback(rect: egui::Rect, scene: PlanLinesScene) -> egui::PaintCallback {
    egui_wgpu::Callback::new_paint_callback(rect, PlanLinesCallback { scene })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_struct_sizes_match_wgsl_alignment() {
        assert_eq!(std::mem::size_of::<PlanLineVertex>(), 24);
        assert_eq!(std::mem::size_of::<PlanLinesUniform>(), 64);
    }

    #[test]
    fn uniform_projection_matches_affine_and_camera_math() {
        let scene = PlanLinesScene {
            slot: SLOT_DXF_UNDERLAY,
            cache_key: 1,
            vertices: Arc::new(Vec::new()),
            origin: [2.0, -1.0],
            scale: [0.5, 0.5],
            rotation_deg: 90.0,
            flip_x: false,
            cam_center: [2.0, 4.0],
            pixels_per_meter: 40.0,
            rect_size: [800.0, 600.0],
            alpha: 1.0,
        };
        let u = PlanLinesUniform::from_scene(&scene);
        // Local (10, 0) * 0.5 -> (5, 0), rot +90° -> (0, 5), + origin (2, -1) -> world (2, 4) = cam_center -> NDC (0, 0)
        let ndc = u.project_ndc([10.0, 0.0]);
        assert!(ndc[0].abs() < 1e-4 && ndc[1].abs() < 1e-4);

        // Local (10, -20) * 0.5 -> (5, -10), rot +90° -> (10, 5), + origin (2, -1) -> world (12, 4)
        // dx = +10m * 40ppm = +400px -> NDC x = 400 / 400 = +1.0
        let ndc2 = u.project_ndc([10.0, -20.0]);
        assert!((ndc2[0] - 1.0).abs() < 1e-4 && ndc2[1].abs() < 1e-4);
    }
}
