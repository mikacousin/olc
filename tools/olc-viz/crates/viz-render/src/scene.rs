//! Public 3D render scene description and quality presets.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use viz_core::{FixtureModel3D, FixtureModelQuality, Stage};

use crate::camera::OrbitCamera;
use crate::dmx_eval::ResolvedFixture;
use crate::plan_lines::PlanLineVertex;
use crate::BLOOM_MIP_COUNT;

/// Shadow map quality for real-time 3D light occlusion against opaque scenery & drapery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum ShadowQuality {
    Off,
    #[default]
    Low,
    High,
}

impl ShadowQuality {
    pub fn resolution(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 256,
            Self::High => 512,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::High => "High",
        }
    }
}

/// Volumetric beam rendering mode in 3D view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum VolumetricQuality {
    /// Disable volumetric beams (surface lighting only).
    Off,
    /// Legacy additive surface cones (lowest GPU cost for older iGPUs).
    Simple,
    /// Quarter-resolution ray-marched volumetric beams (12 steps + bilateral upsample).
    #[default]
    Medium,
    /// Half-resolution ray-marched volumetric beams (24 steps + bilateral upsample).
    High,
}

impl VolumetricQuality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Simple => "Simple",
            Self::Medium => "Med",
            Self::High => "High",
        }
    }

    pub fn is_raymarched(self) -> bool {
        matches!(self, Self::Medium | Self::High)
    }

    pub fn steps(self) -> u32 {
        match self {
            Self::Medium => 12,
            Self::High => 24,
            _ => 0,
        }
    }

    pub fn divisor(self) -> u32 {
        match self {
            Self::Medium => 4,
            Self::High => 2,
            _ => 4,
        }
    }
}

/// 3D planar vector lines (DXF/DWG underlay) rendered inside the 3D offscreen HDR pass.
#[derive(Clone)]
pub struct PlanarLines3D {
    pub slot_id: u64,
    pub cache_key: u64,
    pub vertices: Arc<Vec<PlanLineVertex>>,
    pub model: [[f32; 4]; 4],
    pub normal: [f32; 3],
    pub alpha: f32,
    pub fade_grazing: bool,
}

/// 3D planar textured quad (PDF/PNG/JPEG underlay) rendered inside the 3D offscreen HDR pass.
#[derive(Clone)]
pub struct PlanarQuad3D {
    pub slot_id: u64,
    pub tex_key: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub quad_local: [[f32; 2]; 4],
    pub quad_uv: [[f32; 2]; 4],
    pub model: [[f32; 4]; 4],
    pub normal: [f32; 3],
    pub alpha: f32,
    pub fade_grazing: bool,
}

/// Data passed to the `wgpu` callback to render a frame.
#[derive(Clone)]
pub struct RenderScene {
    pub camera: OrbitCamera,
    pub stage: Stage,
    pub fixtures: Arc<Vec<ResolvedFixture>>,
    pub selected_channel: Option<u32>,
    pub aspect: f32,
    pub gobo_images: Arc<HashMap<String, Vec<u8>>>,
    pub scenery: Arc<Vec<viz_core::SceneryMesh>>,
    pub show_scenery: bool,
    pub fixture_models: Arc<HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>>,
    pub model_quality: FixtureModelQuality,
    pub pipes: Arc<Vec<viz_core::LightingPipe>>,
    pub shadow_quality: ShadowQuality,
    /// Volumetric beam rendering quality (`Off`, `Simple`, `Medium`, `High`).
    pub volumetric_quality: VolumetricQuality,
    /// HDR exposure multiplier (1.0 = neutral).
    pub exposure: f32,
    /// Additive dual-filter Kawase bloom intensity (0.0 disables bloom passes).
    pub bloom_intensity: f32,
    /// Optional 3D planar vector underlays (DWG/DXF) rendered with depth testing.
    pub planar_lines: Vec<PlanarLines3D>,
    /// Optional 3D planar raster underlays (PDF/PNG/JPEG) rendered with depth testing.
    pub planar_quads: Vec<PlanarQuad3D>,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct SceneryVertex {
    pub(crate) pos: [f32; 3],
    pub(crate) normal: [f32; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct SceneryMaterialGpu {
    pub(crate) color: [f32; 4],    // rgb, unused
    pub(crate) emissive: [f32; 4], // rgb, unused
    pub(crate) pbr: [f32; 4],      // metallic, roughness, opacity, unused
}

pub(crate) struct SceneryDrawBatch {
    pub(crate) vbuf: wgpu::Buffer,
    pub(crate) ibuf: wgpu::Buffer,
    pub(crate) index_count: u32,
    pub(crate) material_index: u32,
    pub(crate) opaque: bool,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct SceneUniform {
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) stage_size_grid: [f32; 4], // width, depth, grid_spacing, fog_density
    pub(crate) stage_color_count: [f32; 4], // r, g, b, light_count
    pub(crate) cam_eye: [f32; 4],         // x, y, z, 0
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct SpotLightGpu {
    pub(crate) pos_intensity: [f32; 4],    // x, y, z, intensity
    pub(crate) dir_cos_outer: [f32; 4],    // dx, dy, dz, cos(outer_half)
    pub(crate) color_cos_inner: [f32; 4],  // r, g, b, cos(inner_half)
    pub(crate) right_gobo: [f32; 4],       // rx, ry, rz, gobo1_layer
    pub(crate) rot_blur: [f32; 4],         // cos(rot1), sin(rot1), blur_lod, beam_ratio
    pub(crate) gobo2_rot_layer: [f32; 4],  // cos(rot2), sin(rot2), gobo2_layer, cyc_flag
    pub(crate) shadow_meta: [f32; 4],      // shadow_layer (<0 if unshadowed), 0, 0, 0
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct VolUniform {
    pub(crate) inv_view_proj: [[f32; 4]; 4],
    pub(crate) cam_eye_fog: [f32; 4], // xyz = cam_eye, w = fog_density
    pub(crate) params: [f32; 4],      // x = steps, y = shadows_active, z = full_w, w = full_h
}

/// Compute low-res volumetric buffer dimensions for `quality` (clamped to `>= 1×1`).
pub(crate) fn volumetric_target_size(
    width: u32,
    height: u32,
    quality: VolumetricQuality,
) -> [u32; 2] {
    let div = quality.divisor().max(1);
    [(width.max(1) / div).max(1), (height.max(1) / div).max(1)]
}

/// Build a closed 16-sided unit bounding cone (apex at `(0,0,0)`, base at `z = -1`, radius `1`).
pub(crate) fn build_unit_cone_mesh() -> (Vec<[f32; 3]>, Vec<u16>) {
    const SIDES: usize = 16;
    let mut verts = Vec::with_capacity(SIDES + 2);
    verts.push([0.0, 0.0, 0.0]); // 0: apex
    verts.push([0.0, 0.0, -1.0]); // 1: base center
    for i in 0..SIDES {
        let a = (i as f32) * std::f32::consts::TAU / (SIDES as f32);
        verts.push([a.cos(), a.sin(), -1.0]);
    }
    let mut indices = Vec::with_capacity(SIDES * 6);
    for i in 0..SIDES {
        let a = (2 + i) as u16;
        let b = (2 + (i + 1) % SIDES) as u16;
        // Side triangle (outward normal with CCW winding when viewed from outside)
        indices.extend_from_slice(&[0, a, b]);
        // Base cap triangle (outward normal along -Z)
        indices.extend_from_slice(&[1, b, a]);
    }
    (verts, indices)
}

/// Henyey-Greenstein atmospheric phase function (CPU mirror of WGSL `phase_hg`).
#[cfg(test)]
pub(crate) fn henyey_greenstein_cpu(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * cos_theta).max(1e-4);
    (1.0 - g2) / (4.0 * std::f32::consts::PI * denom * denom.sqrt())
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct PostUniform {
    pub(crate) exposure: f32,
    pub(crate) bloom_intensity: f32,
    pub(crate) bloom_threshold: f32,
    pub(crate) encode_srgb: f32,
}

/// Compute the 4 half-res Kawase bloom pyramid dimensions (`w/2` .. `w/16`, clamped to `>= 1`).
pub(crate) fn bloom_mip_sizes(width: u32, height: u32) -> [[u32; 2]; BLOOM_MIP_COUNT] {
    let mut out = [[1u32; 2]; BLOOM_MIP_COUNT];
    let mut w = width.max(1);
    let mut h = height.max(1);
    for slot in &mut out {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        *slot = [w, h];
    }
    out
}

/// Narkowicz ACES Filmic tone mapping curve (CPU mirror of WGSL `aces_filmic`).
#[cfg(test)]
pub(crate) fn aces_filmic_cpu(x: [f32; 3]) -> [f32; 3] {
    let map = |v: f32| {
        let v = v.max(0.0);
        ((v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14)).clamp(0.0, 1.0)
    };
    [map(x[0]), map(x[1]), map(x[2])]
}
