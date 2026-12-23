//! 3D rendering (wgpu): analytically lit floor, procedural fixtures, and orbital camera.

pub mod camera;
pub mod dmx_eval;
pub mod gobo;
pub mod math;
pub mod mesh;
pub mod plan_lines;

pub use plan_lines::{
    plan_lines_paint_callback, PlanLineVertex, PlanLinesScene, SLOT_DXF_UNDERLAY,
    SLOT_DXF_UNDERLAY_BASE, SLOT_FIXTURE_STROKES, SLOT_MVR_SCENERY, SLOT_STAGE_GRID,
};

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use viz_core::{FixtureModel3D, FixtureModelQuality, Stage};

use crate::camera::OrbitCamera;
use crate::dmx_eval::{GoboWheelState, ResolvedFixture};
use crate::gobo::{
    decode_png_to_gobo_layer, generate_builtin_layer, generate_mipmaps, resolve_builtin_index,
    BUILTIN_COUNT, GOBO_MIP_LEVELS, GOBO_SIZE, MAX_GOBO_LAYERS,
};
use crate::math::{cross3, dot3, mat4_invert, normalize3, parse_hex_color, spot_light_view_proj};
use crate::mesh::{
    append_pipes_mesh, build_beams_mesh, build_fixture_instances, build_fixtures_mesh_subset,
    resolve_beam_origin_and_radius, BeamVertex, FixtureInstance, FixtureVertex, StaticMeshVertex,
};

pub const MAX_LIGHTS: usize = 128;
pub const MAX_SHADOW_LIGHTS: usize = 64;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const BLOOM_MIP_COUNT: usize = 4;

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
struct SceneryVertex {
    pos: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct SceneryMaterialGpu {
    color: [f32; 4],    // rgb, unused
    emissive: [f32; 4], // rgb, unused
    pbr: [f32; 4],      // metallic, roughness, opacity, unused
}

struct SceneryDrawBatch {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    index_count: u32,
    material_index: u32,
    opaque: bool,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct SceneUniform {
    view_proj: [[f32; 4]; 4],
    stage_size_grid: [f32; 4], // width, depth, grid_spacing, fog_density
    stage_color_count: [f32; 4], // r, g, b, light_count
    cam_eye: [f32; 4],         // x, y, z, 0
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct SpotLightGpu {
    pos_intensity: [f32; 4],    // x, y, z, intensity
    dir_cos_outer: [f32; 4],    // dx, dy, dz, cos(outer_half)
    color_cos_inner: [f32; 4],  // r, g, b, cos(inner_half)
    right_gobo: [f32; 4],       // rx, ry, rz, gobo1_layer
    rot_blur: [f32; 4],         // cos(rot1), sin(rot1), blur_lod, beam_ratio
    gobo2_rot_layer: [f32; 4],  // cos(rot2), sin(rot2), gobo2_layer, cyc_flag
    shadow_meta: [f32; 4],      // shadow_layer (<0 if unshadowed), 0, 0, 0
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct VolUniform {
    inv_view_proj: [[f32; 4]; 4],
    cam_eye_fog: [f32; 4], // xyz = cam_eye, w = fog_density
    params: [f32; 4],      // x = steps, y = shadows_active, z = full_w, w = full_h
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
struct PostUniform {
    exposure: f32,
    bloom_intensity: f32,
    bloom_threshold: f32,
    encode_srgb: f32,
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

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct ShutterGpu {
    planes: [[f32; 4]; 4],
}

const SHADOW_SHADER: &str = r#"
@group(0) @binding(0) var<storage, read> u_shadow_vps: array<mat4x4<f32>>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) light_idx: u32) -> @builtin(position) vec4<f32> {
    return u_shadow_vps[light_idx] * vec4<f32>(in.pos, 1.0);
}
"#;

const FLOOR_SHADER: &str = r#"
struct SceneUniform {
    view_proj: mat4x4<f32>,
    stage_size_grid: vec4<f32>,
    stage_color_count: vec4<f32>,
    cam_eye: vec4<f32>,
};

struct SpotLight {
    pos_intensity: vec4<f32>,
    dir_cos_outer: vec4<f32>,
    color_cos_inner: vec4<f32>,
    right_gobo: vec4<f32>,
    rot_blur: vec4<f32>,
    gobo2_rot_layer: vec4<f32>,
    shadow_meta: vec4<f32>,
};

struct ShutterPlanes {
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniform;
@group(0) @binding(1) var<storage, read> u_lights: array<SpotLight>;
@group(0) @binding(2) var t_gobos: texture_2d_array<f32>;
@group(0) @binding(3) var s_gobos: sampler;
@group(0) @binding(4) var<storage, read> u_shutters: array<ShutterPlanes>;
@group(0) @binding(5) var<storage, read> u_shadow_vps: array<mat4x4<f32>>;
@group(0) @binding(6) var t_shadows: texture_depth_2d_array;
@group(0) @binding(7) var s_shadows: sampler_comparison;

fn sample_shadow(shadow_idx: i32, world_pos: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (u_scene.cam_eye.w < 0.5 || shadow_idx < 0) {
        return 1.0;
    }
    let biased_pos = world_pos + normal * 0.025;
    let clip = u_shadow_vps[u32(shadow_idx)] * vec4<f32>(biased_pos, 1.0);
    if (clip.w <= 0.001) {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let layer = shadow_idx;
    let dim = vec2<f32>(textureDimensions(t_shadows));
    let texel = 1.0 / max(dim, vec2<f32>(1.0));
    let depth = ndc.z - 0.0018;
    var vis = textureSampleCompareLevel(t_shadows, s_shadows, uv, layer, depth) * 0.4;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv + vec2<f32>(texel.x, 0.0), layer, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv - vec2<f32>(texel.x, 0.0), layer, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv + vec2<f32>(0.0, texel.y), layer, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv - vec2<f32>(0.0, texel.y), layer, depth) * 0.15;
    return vis;
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
    );
    let c = corners[vid];
    let wp = vec3<f32>(c.x * u_scene.stage_size_grid.x, c.y * u_scene.stage_size_grid.y, 0.0);
    var out: VsOut;
    out.clip = u_scene.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var base = pow(max(u_scene.stage_color_count.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
    let spacing = u_scene.stage_size_grid.z;
    if (spacing > 0.01) {
        let coord = in.world_pos.xy / spacing;
        let grid = abs(fract(coord - 0.5) - 0.5) / max(fwidth(coord), vec2<f32>(0.0005));
        let line = 1.0 - min(min(grid.x, grid.y), 1.0);
        base = mix(base, base + vec3<f32>(0.015, 0.015, 0.020), line * 0.6);

        let ax_x = 1.0 - min(abs(in.world_pos.y) / max(fwidth(in.world_pos.y), 0.001), 1.0);
        let ax_y = 1.0 - min(abs(in.world_pos.x) / max(fwidth(in.world_pos.x), 0.001), 1.0);
        base = mix(base, vec3<f32>(0.12, 0.015, 0.015), ax_x * 0.45);
        base = mix(base, vec3<f32>(0.015, 0.11, 0.02), ax_y * 0.45);
    }

    var accum = base * 0.12;
    let count = u32(u_scene.stage_color_count.w);
    let n = vec3<f32>(0.0, 0.0, 1.0);
    for (var i = 0u; i < count; i = i + 1u) {
        let l = u_lights[i];
        let to_frag = in.world_pos - l.pos_intensity.xyz;
        let dist = length(to_frag);
        if (dist > 0.01) {
            let ldir = to_frag / dist;
            let cos_theta = dot(ldir, l.dir_cos_outer.xyz);
            let z_proj = cos_theta;
            let beam_ratio = max(l.rot_blur.w, 1.0);
            let is_cyc = l.gobo2_rot_layer.w > 0.5;
            var cone = 0.0;
            if (is_cyc) {
                if (z_proj > 0.05) {
                    let right0 = l.right_gobo.xyz;
                    let up0 = cross(l.dir_cos_outer.xyz, right0);
                    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                    let tan_y = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                    let tan_x = tan_y * beam_ratio;
                    let nx = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
                    let ny = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
                    let mx = 1.0 - smoothstep(0.62, 1.0, abs(nx));
                    let my_sharp = 1.0 - smoothstep(0.78, 0.94, ny);
                    let my_soft = smoothstep(-1.05, 0.25, ny);
                    cone = mx * my_sharp * my_soft;
                }
            } else if (beam_ratio > 1.01) {
                if (z_proj > 0.05) {
                    let right0 = l.right_gobo.xyz;
                    let up0 = cross(l.dir_cos_outer.xyz, right0);
                    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                    let tan_x = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                    let tan_y = tan_x * beam_ratio;
                    let eu = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
                    let ev = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
                    let ed = sqrt(eu * eu + ev * ev);
                    cone = 1.0 - smoothstep(0.64, 1.0, ed);
                }
            } else {
                cone = smoothstep(l.dir_cos_outer.w, l.color_cos_inner.w, cos_theta);
                if (cone > 0.001 && z_proj > 0.05 && l.shadow_meta.y > 0.01 && l.shadow_meta.z > 0.01) {
                    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                    let tan_o = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                    let sin_t = sqrt(max(1.0 - z_proj * z_proj, 0.0));
                    let radial_norm = (sin_t / z_proj) / max(tan_o, 0.01);
                    let hr = l.shadow_meta.y;
                    let hd = l.shadow_meta.z;
                    let hole_mask = mix(1.0 - hd, 1.0, smoothstep(hr * 0.45, hr * 1.15, radial_norm));
                    cone = cone * hole_mask;
                }
            }
            let sh = u_shutters[i];
            if (cone > 0.001 && z_proj > 0.05 && (sh.p0.w + sh.p1.w + sh.p2.w + sh.p3.w) > 0.5) {
                let right0 = l.right_gobo.xyz;
                let up0 = cross(right0, l.dir_cos_outer.xyz);
                let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                let tan_o = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                let tan_x = select(tan_o, l.shadow_meta.w, l.shadow_meta.w > 0.001);
                let tan_y = tan_x * beam_ratio;
                let su = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
                let sv = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
                if (sh.p0.w > 0.5) {
                    let f0 = mix(0.015, 0.22, clamp(sh.p0.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f0, f0, sh.p0.z - (su * sh.p0.x + sv * sh.p0.y));
                }
                if (sh.p1.w > 0.5) {
                    let f1 = mix(0.015, 0.22, clamp(sh.p1.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f1, f1, sh.p1.z - (su * sh.p1.x + sv * sh.p1.y));
                }
                if (sh.p2.w > 0.5) {
                    let f2 = mix(0.015, 0.22, clamp(sh.p2.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f2, f2, sh.p2.z - (su * sh.p2.x + sv * sh.p2.y));
                }
                if (sh.p3.w > 0.5) {
                    let f3 = mix(0.015, 0.22, clamp(sh.p3.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f3, f3, sh.p3.z - (su * sh.p3.x + sv * sh.p3.y));
                }
            }
            let ndotl = max(dot(-ldir, n), 0.0);
            let atten = 1.0 / (1.0 + 0.035 * dist * dist);

            var gobo_mask = 1.0;
            let g_layer1 = i32(l.right_gobo.w + 0.5);
            let g_layer2 = i32(l.gobo2_rot_layer.z + 0.5);
            if ((g_layer1 > 0 || g_layer2 > 0) && z_proj > 0.05) {
                let right0 = l.right_gobo.xyz;
                let up0 = cross(l.dir_cos_outer.xyz, right0);
                let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                let tan_half = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                let tan_gobo = select(tan_half, l.shadow_meta.w, l.shadow_meta.w > 0.001);
                let denom = z_proj * max(tan_gobo, 0.02);
                let dx = dot(ldir, right0) / denom * 0.5;
                let dy = dot(ldir, up0) / denom * 0.5;
                if (g_layer1 > 0) {
                    let cr1 = l.rot_blur.x;
                    let sr1 = l.rot_blur.y;
                    let u1 = dx * cr1 + dy * sr1 + 0.5;
                    let v1 = dy * cr1 - dx * sr1 + 0.5;
                    if (u1 >= 0.0 && u1 <= 1.0 && v1 >= 0.0 && v1 <= 1.0) {
                        gobo_mask = gobo_mask * textureSampleLevel(t_gobos, s_gobos, vec2<f32>(u1, v1), g_layer1, l.rot_blur.z).r;
                    } else {
                        gobo_mask = 0.0;
                    }
                }
                if (g_layer2 > 0) {
                    let cr2 = l.gobo2_rot_layer.x;
                    let sr2 = l.gobo2_rot_layer.y;
                    let u2 = dx * cr2 + dy * sr2 + 0.5;
                    let v2 = dy * cr2 - dx * sr2 + 0.5;
                    if (u2 >= 0.0 && u2 <= 1.0 && v2 >= 0.0 && v2 <= 1.0) {
                        gobo_mask = gobo_mask * textureSampleLevel(t_gobos, s_gobos, vec2<f32>(u2, v2), g_layer2, l.rot_blur.z).r;
                    } else {
                        gobo_mask = 0.0;
                    }
                }
            }

            var shadow = 1.0;
            let shadow_idx = select(-1, i32(l.shadow_meta.x + 0.5), l.shadow_meta.x >= -0.5);
            if (cone > 0.001 && shadow_idx >= 0) {
                shadow = sample_shadow(shadow_idx, in.world_pos, n);
            }
            let lcol = pow(max(l.color_cos_inner.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
            let contrib = lcol * l.pos_intensity.w * cone * shadow * ndotl * atten * gobo_mask * 1.35;
            accum = accum + contrib * (base * 1.3 + vec3<f32>(0.02));
        }
    }
    return vec4<f32>(accum, 1.0);
}
"#;

const SCENERY_SHADER: &str = r#"
struct SceneUniform {
    view_proj: mat4x4<f32>,
    stage_size_grid: vec4<f32>,
    stage_color_count: vec4<f32>,
    cam_eye: vec4<f32>,
};

struct SpotLight {
    pos_intensity: vec4<f32>,
    dir_cos_outer: vec4<f32>,
    color_cos_inner: vec4<f32>,
    right_gobo: vec4<f32>,
    rot_blur: vec4<f32>,
    gobo2_rot_layer: vec4<f32>,
    shadow_meta: vec4<f32>,
};

struct ShutterPlanes {
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniform;
@group(0) @binding(1) var<storage, read> u_lights: array<SpotLight>;
@group(0) @binding(2) var t_gobos: texture_2d_array<f32>;
@group(0) @binding(3) var s_gobos: sampler;
@group(0) @binding(4) var<storage, read> u_shutters: array<ShutterPlanes>;
@group(0) @binding(5) var<storage, read> u_shadow_vps: array<mat4x4<f32>>;
@group(0) @binding(6) var t_shadows: texture_depth_2d_array;
@group(0) @binding(7) var s_shadows: sampler_comparison;

fn stage_floor_occluded(light_pos: vec3<f32>, world_pos: vec3<f32>) -> bool {
    let half_w = u_scene.stage_size_grid.x * 0.5;
    let half_d = u_scene.stage_size_grid.y * 0.5;
    if (half_w <= 0.0 || half_d <= 0.0) {
        return false;
    }
    let az = light_pos.z;
    let bz = world_pos.z;
    if (!((az > 0.0 && bz < -0.002) || (az < 0.0 && bz > 0.002))) {
        return false;
    }
    let t = az / (az - bz);
    let hx = light_pos.x + (world_pos.x - light_pos.x) * t;
    let hy = light_pos.y + (world_pos.y - light_pos.y) * t;
    return abs(hx) <= half_w && abs(hy) <= half_d;
}

fn sample_shadow(shadow_idx: i32, world_pos: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (u_scene.cam_eye.w < 0.5 || shadow_idx < 0) {
        return 1.0;
    }
    let biased_pos = world_pos + normal * 0.03;
    let clip = u_shadow_vps[u32(shadow_idx)] * vec4<f32>(biased_pos, 1.0);
    if (clip.w <= 0.001) {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let layer = shadow_idx;
    let dim = vec2<f32>(textureDimensions(t_shadows));
    let texel = 1.0 / max(dim, vec2<f32>(1.0));
    let depth = ndc.z - 0.0022;
    var vis = textureSampleCompareLevel(t_shadows, s_shadows, uv, layer, depth) * 0.4;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv + vec2<f32>(texel.x, 0.0), layer, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv - vec2<f32>(texel.x, 0.0), layer, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv + vec2<f32>(0.0, texel.y), layer, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv - vec2<f32>(0.0, texel.y), layer, depth) * 0.15;
    return vis;
}

struct SceneryMaterial {
    color: vec4<f32>,
    emissive: vec4<f32>,
    pbr: vec4<f32>,
};

@group(1) @binding(0) var<storage, read> u_materials: array<SceneryMaterial>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) mat_idx: u32,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) inst: u32) -> VsOut {
    var out: VsOut;
    out.clip = u_scene.view_proj * vec4<f32>(in.pos, 1.0);
    out.world_pos = in.pos;
    out.normal = in.normal;
    out.mat_idx = inst;
    return out;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let mat = u_materials[in.mat_idx];
    let base = pow(max(mat.color.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
    let metallic = clamp(mat.pbr.x, 0.0, 1.0);
    let roughness = clamp(mat.pbr.y, 0.04, 1.0);
    let opacity = clamp(mat.pbr.z, 0.0, 1.0);
    let raw_n = normalize(in.normal);
    let n = select(-raw_n, raw_n, front_facing);
    let view_dir = normalize(u_scene.cam_eye.xyz - in.world_pos);
    let diffuse_albedo = base * (1.0 - metallic);
    let f0 = mix(vec3<f32>(0.04), base, metallic);
    let spec_pow = mix(96.0, 4.0, roughness * roughness);
    let spec_norm = (spec_pow + 8.0) / 25.13274;
    let emissive_lin = pow(max(mat.emissive.rgb, vec3<f32>(0.0)), vec3<f32>(2.2)) * 1.4;
    var accum = diffuse_albedo * 0.12 + emissive_lin;
    let count = u32(u_scene.stage_color_count.w);
    for (var i = 0u; i < count; i = i + 1u) {
        let l = u_lights[i];
        let to_frag = in.world_pos - l.pos_intensity.xyz;
        let dist = length(to_frag);
        if (dist > 0.01) {
            let ldir = to_frag / dist;
            let cos_theta = dot(ldir, l.dir_cos_outer.xyz);
            let z_proj = cos_theta;
            let beam_ratio = max(l.rot_blur.w, 1.0);
            let is_cyc = l.gobo2_rot_layer.w > 0.5;
            var cone = 0.0;
            if (is_cyc) {
                if (z_proj > 0.05) {
                    let right0 = l.right_gobo.xyz;
                    let up0 = cross(l.dir_cos_outer.xyz, right0);
                    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                    let tan_y = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                    let tan_x = tan_y * beam_ratio;
                    let nx = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
                    let ny = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
                    let mx = 1.0 - smoothstep(0.62, 1.0, abs(nx));
                    let my_sharp = 1.0 - smoothstep(0.78, 0.94, ny);
                    let my_soft = smoothstep(-1.05, 0.25, ny);
                    cone = mx * my_sharp * my_soft;
                }
            } else if (beam_ratio > 1.01) {
                if (z_proj > 0.05) {
                    let right0 = l.right_gobo.xyz;
                    let up0 = cross(l.dir_cos_outer.xyz, right0);
                    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                    let tan_x = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                    let tan_y = tan_x * beam_ratio;
                    let eu = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
                    let ev = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
                    let ed = sqrt(eu * eu + ev * ev);
                    cone = 1.0 - smoothstep(0.64, 1.0, ed);
                }
            } else {
                cone = smoothstep(l.dir_cos_outer.w, l.color_cos_inner.w, cos_theta);
                if (cone > 0.001 && z_proj > 0.05 && l.shadow_meta.y > 0.01 && l.shadow_meta.z > 0.01) {
                    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                    let tan_o = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                    let sin_t = sqrt(max(1.0 - z_proj * z_proj, 0.0));
                    let radial_norm = (sin_t / z_proj) / max(tan_o, 0.01);
                    let hr = l.shadow_meta.y;
                    let hd = l.shadow_meta.z;
                    let hole_mask = mix(1.0 - hd, 1.0, smoothstep(hr * 0.45, hr * 1.15, radial_norm));
                    cone = cone * hole_mask;
                }
            }
            let sh = u_shutters[i];
            if (cone > 0.001 && z_proj > 0.05 && (sh.p0.w + sh.p1.w + sh.p2.w + sh.p3.w) > 0.5) {
                let right0 = l.right_gobo.xyz;
                let up0 = cross(right0, l.dir_cos_outer.xyz);
                let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                let tan_o = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                let tan_x = select(tan_o, l.shadow_meta.w, l.shadow_meta.w > 0.001);
                let tan_y = tan_x * beam_ratio;
                let su = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
                let sv = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
                if (sh.p0.w > 0.5) {
                    let f0 = mix(0.015, 0.22, clamp(sh.p0.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f0, f0, sh.p0.z - (su * sh.p0.x + sv * sh.p0.y));
                }
                if (sh.p1.w > 0.5) {
                    let f1 = mix(0.015, 0.22, clamp(sh.p1.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f1, f1, sh.p1.z - (su * sh.p1.x + sv * sh.p1.y));
                }
                if (sh.p2.w > 0.5) {
                    let f2 = mix(0.015, 0.22, clamp(sh.p2.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f2, f2, sh.p2.z - (su * sh.p2.x + sv * sh.p2.y));
                }
                if (sh.p3.w > 0.5) {
                    let f3 = mix(0.015, 0.22, clamp(sh.p3.w - 1.0, 0.0, 1.0));
                    cone = cone * smoothstep(-f3, f3, sh.p3.z - (su * sh.p3.x + sv * sh.p3.y));
                }
            }
            let ndotl = max(abs(dot(-ldir, n)), 0.0);
            let atten = 1.0 / (1.0 + 0.035 * dist * dist);

            var gobo_mask = 1.0;
            let g_layer1 = i32(l.right_gobo.w + 0.5);
            let g_layer2 = i32(l.gobo2_rot_layer.z + 0.5);
            if ((g_layer1 > 0 || g_layer2 > 0) && z_proj > 0.05) {
                let right0 = l.right_gobo.xyz;
                let up0 = cross(l.dir_cos_outer.xyz, right0);
                let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
                let tan_half = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
                let tan_gobo = select(tan_half, l.shadow_meta.w, l.shadow_meta.w > 0.001);
                let denom = z_proj * max(tan_gobo, 0.02);
                let dx = dot(ldir, right0) / denom * 0.5;
                let dy = dot(ldir, up0) / denom * 0.5;
                if (g_layer1 > 0) {
                    let cr1 = l.rot_blur.x;
                    let sr1 = l.rot_blur.y;
                    let u1 = dx * cr1 + dy * sr1 + 0.5;
                    let v1 = dy * cr1 - dx * sr1 + 0.5;
                    if (u1 >= 0.0 && u1 <= 1.0 && v1 >= 0.0 && v1 <= 1.0) {
                        gobo_mask = gobo_mask * textureSampleLevel(t_gobos, s_gobos, vec2<f32>(u1, v1), g_layer1, l.rot_blur.z).r;
                    } else {
                        gobo_mask = 0.0;
                    }
                }
                if (g_layer2 > 0) {
                    let cr2 = l.gobo2_rot_layer.x;
                    let sr2 = l.gobo2_rot_layer.y;
                    let u2 = dx * cr2 + dy * sr2 + 0.5;
                    let v2 = dy * cr2 - dx * sr2 + 0.5;
                    if (u2 >= 0.0 && u2 <= 1.0 && v2 >= 0.0 && v2 <= 1.0) {
                        gobo_mask = gobo_mask * textureSampleLevel(t_gobos, s_gobos, vec2<f32>(u2, v2), g_layer2, l.rot_blur.z).r;
                    } else {
                        gobo_mask = 0.0;
                    }
                }
            }

            let half_vec = normalize(view_dir - ldir);
            let ndoth = max(abs(dot(n, half_vec)), 0.0);
            let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - max(dot(half_vec, view_dir), 0.0), 5.0);
            let spec = fresnel * pow(ndoth, spec_pow) * spec_norm * 0.35;
            let shadow_n = select(-n, n, dot(n, -ldir) >= 0.0);
            var shadow = 1.0;
            if (cone > 0.001 && stage_floor_occluded(l.pos_intensity.xyz, in.world_pos)) {
                shadow = 0.0;
            } else {
                let shadow_idx = select(-1, i32(l.shadow_meta.x + 0.5), l.shadow_meta.x >= -0.5);
                if (cone > 0.001 && shadow_idx >= 0) {
                    shadow = sample_shadow(shadow_idx, in.world_pos, shadow_n);
                }
            }
            let lcol = pow(max(l.color_cos_inner.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
            let light_rad = lcol * l.pos_intensity.w * cone * shadow * ndotl * atten * gobo_mask * 1.2;
            accum = accum + light_rad * (diffuse_albedo * 1.3 + spec + vec3<f32>(0.015 * (1.0 - metallic)));
        }
    }
    return vec4<f32>(accum, opacity);
}
"#;

const FIXTURE_SHADER: &str = r#"
struct SceneUniform {
    view_proj: mat4x4<f32>,
    stage_size_grid: vec4<f32>,
    stage_color_count: vec4<f32>,
    cam_eye: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniform;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) emissive: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) emissive: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = u_scene.view_proj * vec4<f32>(in.pos, 1.0);
    out.normal = in.normal;
    out.color = in.color;
    out.emissive = in.emissive;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let key = normalize(vec3<f32>(0.4, -0.5, 0.8));
    let ndotl = max(dot(normalize(in.normal), key), 0.0);
    let col = pow(max(in.color, vec3<f32>(0.0)), vec3<f32>(2.2));
    let lit = col * (0.08 + 0.30 * ndotl) + col * in.emissive * 1.6;
    return vec4<f32>(lit, 1.0);
}
"#;

const INSTANCED_FIXTURE_SHADER: &str = r#"
struct SceneUniform {
    view_proj: mat4x4<f32>,
    stage_size_grid: vec4<f32>,
    stage_color_count: vec4<f32>,
    cam_eye: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniform;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec3<f32>,
    @location(7) emissive: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) emissive: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    let world_pos = model * vec4<f32>(in.pos, 1.0);
    let norm_mat = mat3x3<f32>(in.m0.xyz, in.m1.xyz, in.m2.xyz);
    var out: VsOut;
    out.clip = u_scene.view_proj * world_pos;
    out.normal = normalize(norm_mat * in.normal);
    out.color = in.color;
    out.emissive = in.emissive;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let key = normalize(vec3<f32>(0.4, -0.5, 0.8));
    let ndotl = max(dot(normalize(in.normal), key), 0.0);
    let col = pow(max(in.color, vec3<f32>(0.0)), vec3<f32>(2.2));
    let lit = col * (0.08 + 0.30 * ndotl) + col * in.emissive * 1.6;
    return vec4<f32>(lit, 1.0);
}
"#;

const BEAM_SHADER: &str = r#"
struct SceneUniform {
    view_proj: mat4x4<f32>,
    stage_size_grid: vec4<f32>,
    stage_color_count: vec4<f32>,
    cam_eye: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniform;
@group(0) @binding(1) var t_gobos: texture_2d_array<f32>;
@group(0) @binding(2) var s_gobos: sampler;
@group(0) @binding(3) var<storage, read> u_shadow_vps: array<mat4x4<f32>>;
@group(0) @binding(4) var t_shadows: texture_depth_2d_array;
@group(0) @binding(5) var s_shadows: sampler_comparison;

fn sample_beam_shadow(light_idx: i32, world_pos: vec3<f32>) -> f32 {
    if (u_scene.cam_eye.w < 0.5 || light_idx < 0) {
        return 1.0;
    }
    let clip = u_shadow_vps[u32(light_idx)] * vec4<f32>(world_pos, 1.0);
    if (clip.w <= 0.001) {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let dim = vec2<f32>(textureDimensions(t_shadows));
    let texel = 1.0 / max(dim, vec2<f32>(1.0));
    let depth = ndc.z - 0.0015;
    var vis = textureSampleCompareLevel(t_shadows, s_shadows, uv, light_idx, depth) * 0.4;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv + vec2<f32>(texel.x, 0.0), light_idx, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv - vec2<f32>(texel.x, 0.0), light_idx, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv + vec2<f32>(0.0, texel.y), light_idx, depth) * 0.15;
    vis = vis + textureSampleCompareLevel(t_shadows, s_shadows, uv - vec2<f32>(0.0, texel.y), light_idx, depth) * 0.15;
    return vis;
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) alpha: f32,
    @location(4) gobo_uv: vec3<f32>,
    @location(5) gobo2_uv: vec3<f32>,
    @location(6) light_idx: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) alpha: f32,
    @location(4) gobo_uv: vec3<f32>,
    @location(5) gobo2_uv: vec3<f32>,
    @location(6) @interpolate(flat) light_idx: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = u_scene.view_proj * vec4<f32>(in.pos, 1.0);
    out.world_pos = in.pos;
    out.normal = in.normal;
    out.color = in.color;
    out.alpha = in.alpha;
    out.gobo_uv = in.gobo_uv;
    out.gobo2_uv = in.gobo2_uv;
    out.light_idx = in.light_idx;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let view_dir = normalize(u_scene.cam_eye.xyz - in.world_pos);
    let ndotv = abs(dot(normalize(in.normal), view_dir));
    let edge = pow(ndotv, 1.6);
    var streak = 1.0;
    let g_layer1 = i32(in.gobo_uv.z + 0.5);
    let g_layer2 = i32(in.gobo2_uv.z + 0.5);
    if (g_layer1 > 0 || g_layer2 > 0) {
        var sample_m = 1.0;
        if (g_layer1 > 0) {
            let uv1 = vec2<f32>(0.5 + 0.36 * in.gobo_uv.x, 0.5 + 0.36 * in.gobo_uv.y);
            sample_m = sample_m * textureSampleLevel(t_gobos, s_gobos, uv1, g_layer1, 1.0).r;
        }
        if (g_layer2 > 0) {
            let uv2 = vec2<f32>(0.5 + 0.36 * in.gobo2_uv.x, 0.5 + 0.36 * in.gobo2_uv.y);
            sample_m = sample_m * textureSampleLevel(t_gobos, s_gobos, uv2, g_layer2, 1.0).r;
        }
        streak = 0.25 + 0.75 * sample_m;
    }
    let lidx = select(-1, i32(in.light_idx + 0.5), in.light_idx >= -0.5);
    let beam_vis = sample_beam_shadow(lidx, in.world_pos);
    let lin_col = pow(max(in.color, vec3<f32>(0.0)), vec3<f32>(2.2));
    let rgb = lin_col * in.alpha * edge * streak * beam_vis * 0.25;
    return vec4<f32>(rgb, 1.0);
}
"#;

const VOL_SHADER: &str = r#"
struct SceneUniform {
    view_proj: mat4x4<f32>,
    stage_size_grid: vec4<f32>,
    stage_color_count: vec4<f32>,
    cam_eye: vec4<f32>,
};

struct SpotLight {
    pos_intensity: vec4<f32>,
    dir_cos_outer: vec4<f32>,
    color_cos_inner: vec4<f32>,
    right_gobo: vec4<f32>,
    rot_blur: vec4<f32>,
    gobo2_rot_layer: vec4<f32>,
    shadow_meta: vec4<f32>,
};

struct ShutterPlanes {
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
};

struct VolUniform {
    inv_view_proj: mat4x4<f32>,
    cam_eye_fog: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniform;
@group(0) @binding(1) var<storage, read> u_lights: array<SpotLight>;
@group(0) @binding(2) var t_gobos: texture_2d_array<f32>;
@group(0) @binding(3) var s_gobos: sampler;
@group(0) @binding(4) var<storage, read> u_shutters: array<ShutterPlanes>;
@group(0) @binding(5) var<storage, read> u_shadow_vps: array<mat4x4<f32>>;
@group(0) @binding(6) var t_shadows: texture_depth_2d_array;
@group(0) @binding(7) var s_shadows: sampler_comparison;

@group(1) @binding(0) var<uniform> u_vol: VolUniform;
@group(1) @binding(1) var t_depth: texture_depth_2d;

const MAX_BEAM_RANGE: f32 = 32.0;

struct VsIn {
    @location(0) local_pos: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) @interpolate(flat) light_idx: u32,
    @location(2) @interpolate(flat) cos_bound: f32,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) inst: u32) -> VsOut {
    let l = u_lights[inst];
    let dir = normalize(l.dir_cos_outer.xyz);
    let right0 = normalize(l.right_gobo.xyz);
    // Right-handed basis (right0, up0, -dir) so unit-cone CCW winding is preserved
    let up0 = normalize(cross(right0, dir));
    let cos_o = clamp(l.dir_cos_outer.w, 0.08, 0.999);
    let tan_o = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
    let ratio = max(l.rot_blur.w, 1.0);
    // Conservative bounding cone radius covering elliptical/cyc beams and 16-gon chord error
    let tan_bound = min(tan_o * ratio * 1.12, 3.2);
    let cos_bound = 1.0 / sqrt(1.0 + tan_bound * tan_bound);
    let radius = MAX_BEAM_RANGE * tan_bound;

    // Unit cone has apex at (0,0,0) and base at z = -1; map -z -> +dir
    let z_dist = -in.local_pos.z * MAX_BEAM_RANGE;
    let wp = l.pos_intensity.xyz
        - dir * 0.05
        + dir * z_dist
        + right0 * (in.local_pos.x * radius)
        + up0 * (in.local_pos.y * radius);

    var out: VsOut;
    out.clip = u_scene.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    out.light_idx = inst;
    out.cos_bound = cos_bound;
    return out;
}

fn phase_hg(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4);
    return (1.0 - g2) / (12.5663706 * denom * sqrt(denom));
}

fn stage_floor_occluded(light_pos: vec3<f32>, world_pos: vec3<f32>) -> bool {
    let half_w = u_scene.stage_size_grid.x * 0.5;
    let half_d = u_scene.stage_size_grid.y * 0.5;
    if (half_w <= 0.0 || half_d <= 0.0) {
        return false;
    }
    let az = light_pos.z;
    let bz = world_pos.z;
    if (!((az > 0.0 && bz < -0.001) || (az < 0.0 && bz > 0.001))) {
        return false;
    }
    let t = az / (az - bz);
    let hx = light_pos.x + (world_pos.x - light_pos.x) * t;
    let hy = light_pos.y + (world_pos.y - light_pos.y) * t;
    return abs(hx) <= half_w && abs(hy) <= half_d;
}

fn sample_vol_shadow(shadow_idx: i32, world_pos: vec3<f32>) -> f32 {
    if (u_vol.params.y < 0.5 || shadow_idx < 0) {
        return 1.0;
    }
    let clip = u_shadow_vps[u32(shadow_idx)] * vec4<f32>(world_pos, 1.0);
    if (clip.w <= 0.001) {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    return textureSampleCompareLevel(t_shadows, s_shadows, uv, shadow_idx, ndc.z - 0.0015);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let fog = u_vol.cam_eye_fog.w;
    if (fog <= 0.002) {
        discard;
    }
    let l = u_lights[in.light_idx];
    let cam_eye = u_vol.cam_eye_fog.xyz;
    let to_back = in.world_pos - cam_eye;
    let t_back = length(to_back);
    if (t_back <= 0.05) {
        discard;
    }
    let rd = to_back / t_back;

    // Sample full-res scene depth at the matching pixel to stop beams cleanly on scenery/floor
    let depth_dim = vec2<f32>(textureDimensions(t_depth));
    let vol_dim = max(u_vol.params.zw, vec2<f32>(1.0));
    let uv = clamp(in.clip.xy / vol_dim, vec2<f32>(0.0), vec2<f32>(1.0));
    let px = clamp(vec2<i32>(uv * depth_dim), vec2<i32>(0), vec2<i32>(depth_dim) - vec2<i32>(1));
    let depth_z = textureLoad(t_depth, px, 0);
    var t_scene = 1000.0;
    if (depth_z < 0.99999) {
        let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth_z, 1.0);
        let wp_h = u_vol.inv_view_proj * ndc;
        if (abs(wp_h.w) > 1e-5) {
            t_scene = length(wp_h.xyz / wp_h.w - cam_eye);
        }
    }

    // Analytic ray-cone entry distance t_enter (handles camera both outside and inside the cone)
    let apex = l.pos_intensity.xyz - l.dir_cos_outer.xyz * 0.05;
    let dir = normalize(l.dir_cos_outer.xyz);
    let co = cam_eye - apex;
    let cov = dot(co, dir);
    let dv = dot(rd, dir);
    let cos2 = in.cos_bound * in.cos_bound;
    let cam_len = length(co);
    let cam_inside = (cov > 0.0) && (cov < MAX_BEAM_RANGE)
        && (cam_len < 0.05 || dot(co / max(cam_len, 1e-4), dir) >= in.cos_bound);

    var t_enter = 0.05;
    if (!cam_inside) {
        let a = dv * dv - cos2;
        let b = 2.0 * (dv * cov - dot(rd, co) * cos2);
        let c = cov * cov - dot(co, co) * cos2;
        let disc = b * b - 4.0 * a * c;
        var best = t_back;
        if (disc >= 0.0 && abs(a) > 1e-5) {
            let sd = sqrt(disc);
            let r1 = (-b - sd) / (2.0 * a);
            let r2 = (-b + sd) / (2.0 * a);
            if (r1 >= 0.05 && r1 < best) {
                let h1 = cov + dv * r1;
                if (h1 >= 0.0 && h1 <= MAX_BEAM_RANGE) {
                    best = r1;
                }
            }
            if (r2 >= 0.05 && r2 < best) {
                let h2 = cov + dv * r2;
                if (h2 >= 0.0 && h2 <= MAX_BEAM_RANGE) {
                    best = r2;
                }
            }
        }
        // Check entry through the far base cap
        if (abs(dv) > 1e-4) {
            let t_cap = (MAX_BEAM_RANGE - cov) / dv;
            if (t_cap >= 0.05 && t_cap < best) {
                let pc = co + rd * t_cap;
                let radial = pc - dir * MAX_BEAM_RANGE;
                let max_r = MAX_BEAM_RANGE * sqrt(max(1.0 - cos2, 0.0)) / max(in.cos_bound, 0.05);
                if (dot(radial, radial) <= max_r * max_r * 1.02) {
                    best = t_cap;
                }
            }
        }
        t_enter = select(0.05, best, best < t_back);
    }

    let t_far = min(t_back, t_scene);
    if (t_far <= t_enter + 0.01) {
        discard;
    }

    let steps = u32(max(u_vol.params.x, 4.0));
    let march_len = t_far - t_enter;
    let step_len = march_len / f32(steps);
    // Interleaved Gradient Noise jitter eliminates visible stepping bands
    let jitter = fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))));

    let right0 = l.right_gobo.xyz;
    let up0 = cross(dir, right0);
    let cos_o = clamp(l.dir_cos_outer.w, 0.05, 0.999);
    let tan_o = sqrt(max(1.0 - cos_o * cos_o, 0.0)) / cos_o;
    let beam_ratio = max(l.rot_blur.w, 1.0);
    let is_cyc = l.gobo2_rot_layer.w > 0.5;
    let sh = u_shutters[in.light_idx];
    let has_shutters = (sh.p0.w + sh.p1.w + sh.p2.w + sh.p3.w) > 0.5;
    let g_layer1 = i32(l.right_gobo.w + 0.5);
    let g_layer2 = i32(l.gobo2_rot_layer.z + 0.5);
    let shadow_idx = select(-1, i32(l.shadow_meta.x + 0.5), l.shadow_meta.x >= -0.5);
    let lin_col = pow(max(l.color_cos_inner.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
    // Soften intensity scaling so bright fixtures don't overpower delicate shafts
    let power = pow(max(l.pos_intensity.w, 0.0), 0.72);

    var accum = vec3<f32>(0.0);
    for (var s = 0u; s < steps; s = s + 1u) {
        let t = t_enter + (f32(s) + jitter) * step_len;
        let p = cam_eye + rd * t;
        let to_p = p - l.pos_intensity.xyz;
        let dist = length(to_p);
        if (dist < 0.08 || dist > MAX_BEAM_RANGE) {
            continue;
        }
        let ldir = to_p / dist;
        let z_proj = dot(ldir, dir);
        if (z_proj <= 0.05) {
            continue;
        }

        var cone = 0.0;
        if (is_cyc) {
            let tan_y = tan_o;
            let tan_x = tan_y * beam_ratio;
            let nx = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
            let ny = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
            let mx = 1.0 - smoothstep(0.62, 1.0, abs(nx));
            let my_sharp = 1.0 - smoothstep(0.78, 0.94, ny);
            let my_soft = smoothstep(-1.05, 0.25, ny);
            cone = mx * my_sharp * my_soft;
        } else if (beam_ratio > 1.01) {
            let tan_x = tan_o;
            let tan_y = tan_x * beam_ratio;
            let eu = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
            let ev = dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
            cone = 1.0 - smoothstep(0.64, 1.0, sqrt(eu * eu + ev * ev));
        } else {
            cone = smoothstep(l.dir_cos_outer.w, l.color_cos_inner.w, z_proj);
            if (cone > 0.002 && l.shadow_meta.y > 0.01 && l.shadow_meta.z > 0.01) {
                let sin_t = sqrt(max(1.0 - z_proj * z_proj, 0.0));
                let radial_norm = (sin_t / z_proj) / max(tan_o, 0.01);
                let hr = l.shadow_meta.y;
                let hd = l.shadow_meta.z;
                let hole_mask = mix(1.0 - hd, 1.0, smoothstep(hr * 0.45, hr * 1.15, radial_norm));
                cone = cone * hole_mask;
            }
        }
        if (cone <= 0.002) {
            continue;
        }

        if (has_shutters) {
            let tan_x = select(tan_o, l.shadow_meta.w, l.shadow_meta.w > 0.001);
            let tan_y = tan_x * beam_ratio;
            let su = dot(ldir, right0) / (z_proj * max(tan_x, 0.02));
            let sv = -dot(ldir, up0) / (z_proj * max(tan_y, 0.02));
            if (sh.p0.w > 0.5) {
                let f0 = mix(0.015, 0.22, clamp(sh.p0.w - 1.0, 0.0, 1.0));
                cone = cone * smoothstep(-f0, f0, sh.p0.z - (su * sh.p0.x + sv * sh.p0.y));
            }
            if (sh.p1.w > 0.5) {
                let f1 = mix(0.015, 0.22, clamp(sh.p1.w - 1.0, 0.0, 1.0));
                cone = cone * smoothstep(-f1, f1, sh.p1.z - (su * sh.p1.x + sv * sh.p1.y));
            }
            if (sh.p2.w > 0.5) {
                let f2 = mix(0.015, 0.22, clamp(sh.p2.w - 1.0, 0.0, 1.0));
                cone = cone * smoothstep(-f2, f2, sh.p2.z - (su * sh.p2.x + sv * sh.p2.y));
            }
            if (sh.p3.w > 0.5) {
                let f3 = mix(0.015, 0.22, clamp(sh.p3.w - 1.0, 0.0, 1.0));
                cone = cone * smoothstep(-f3, f3, sh.p3.z - (su * sh.p3.x + sv * sh.p3.y));
            }
            if (cone <= 0.002) {
                continue;
            }
        }

        if (stage_floor_occluded(l.pos_intensity.xyz, p)) {
            continue;
        }
        let vis = sample_vol_shadow(shadow_idx, p);
        if (vis <= 0.002) {
            continue;
        }

        var gobo = 1.0;
        if (g_layer1 > 0 || g_layer2 > 0) {
            let tan_gobo = select(tan_o, l.shadow_meta.w, l.shadow_meta.w > 0.001);
            let denom = z_proj * max(tan_gobo, 0.02);
            let dx = dot(ldir, right0) / denom * 0.5;
            let dy = dot(ldir, up0) / denom * 0.5;
            if (g_layer1 > 0) {
                let u1 = dx * l.rot_blur.x + dy * l.rot_blur.y + 0.5;
                let v1 = dy * l.rot_blur.x - dx * l.rot_blur.y + 0.5;
                if (u1 >= 0.0 && u1 <= 1.0 && v1 >= 0.0 && v1 <= 1.0) {
                    gobo = gobo * (0.18 + 0.82 * textureSampleLevel(t_gobos, s_gobos, vec2<f32>(u1, v1), g_layer1, 1.0).r);
                } else {
                    gobo = 0.0;
                }
            }
            if (g_layer2 > 0) {
                let u2 = dx * l.gobo2_rot_layer.x + dy * l.gobo2_rot_layer.y + 0.5;
                let v2 = dy * l.gobo2_rot_layer.x - dx * l.gobo2_rot_layer.y + 0.5;
                if (u2 >= 0.0 && u2 <= 1.0 && v2 >= 0.0 && v2 <= 1.0) {
                    gobo = gobo * (0.18 + 0.82 * textureSampleLevel(t_gobos, s_gobos, vec2<f32>(u2, v2), g_layer2, 1.0).r);
                } else {
                    gobo = 0.0;
                }
            }
        }

        let atten = 1.0 / (1.0 + 0.055 * dist * dist);
        // Blend isotropic haze + forward Henyey-Greenstein scatter (g = 0.55)
        let phase = 0.35 + 2.4 * phase_hg(dot(rd, ldir), 0.55);
        accum = accum + lin_col * power * cone * vis * gobo * atten * phase * fog * step_len * 0.22;
    }

    return vec4<f32>(accum, 1.0);
}
"#;

const VOL_UPSAMPLE_SHADER: &str = r#"
struct VolUniform {
    inv_view_proj: mat4x4<f32>,
    cam_eye_fog: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var t_vol: texture_2d<f32>;
@group(0) @binding(1) var s_vol: sampler;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var<uniform> u_vol: VolUniform;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pos = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.clip = vec4<f32>(pos[vid], 0.0, 1.0);
    out.uv = uvs[vid];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let depth_dim = vec2<f32>(textureDimensions(t_depth));
    let vol_dim = max(vec2<f32>(textureDimensions(t_vol)), vec2<f32>(1.0));
    let texel = 1.0 / vol_dim;
    let center_px = clamp(vec2<i32>(in.uv * depth_dim), vec2<i32>(0), vec2<i32>(depth_dim) - vec2<i32>(1));
    let center_d = textureLoad(t_depth, center_px, 0);

    // 4-tap depth-aware bilateral upsample keeps crisp silhouettes around drapes & scenery
    let offsets = array<vec2<f32>, 4>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>( 0.5,  0.5),
    );
    var sum = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        let suv = clamp(in.uv + offsets[i] * texel, vec2<f32>(0.0), vec2<f32>(1.0));
        let spx = clamp(vec2<i32>(suv * depth_dim), vec2<i32>(0), vec2<i32>(depth_dim) - vec2<i32>(1));
        let sd = textureLoad(t_depth, spx, 0);
        let w = 1.0 / (0.0005 + abs(center_d - sd) * 40.0);
        sum = sum + textureSample(t_vol, s_vol, suv).rgb * w;
        w_sum = w_sum + w;
    }
    return vec4<f32>(sum / max(w_sum, 1e-4), 1.0);
}
"#;

const BLOOM_SHADER: &str = r#"
struct PostUniform {
    exposure: f32,
    bloom_intensity: f32,
    bloom_threshold: f32,
    encode_srgb: f32,
};

@group(0) @binding(0) var t_src: texture_2d<f32>;
@group(0) @binding(1) var s_src: sampler;
@group(0) @binding(2) var<uniform> u_post: PostUniform;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pos = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.clip = vec4<f32>(pos[vid], 0.0, 1.0);
    out.uv = uvs[vid];
    return out;
}

fn soft_threshold(c: vec3<f32>, threshold: f32) -> vec3<f32> {
    let clamped = min(c, vec3<f32>(12.0));
    let br = max(max(clamped.r, clamped.g), clamped.b);
    let knee = threshold * 0.5;
    let soft = clamp(br - threshold + knee, 0.0, 2.0 * knee);
    let soft_contrib = (soft * soft) / max(4.0 * knee, 1e-4);
    let contrib = max(soft_contrib, br - threshold) / max(br, 1e-4);
    return clamped * max(contrib, 0.0);
}

@fragment
fn fs_prefilter(in: VsOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / max(vec2<f32>(textureDimensions(t_src)), vec2<f32>(1.0));
    let c0 = textureSample(t_src, s_src, in.uv).rgb;
    let c1 = textureSample(t_src, s_src, in.uv + vec2<f32>(-texel.x, -texel.y)).rgb;
    let c2 = textureSample(t_src, s_src, in.uv + vec2<f32>( texel.x, -texel.y)).rgb;
    let c3 = textureSample(t_src, s_src, in.uv + vec2<f32>(-texel.x,  texel.y)).rgb;
    let c4 = textureSample(t_src, s_src, in.uv + vec2<f32>( texel.x,  texel.y)).rgb;
    let avg = c0 * 0.5 + (c1 + c2 + c3 + c4) * 0.125;
    return vec4<f32>(soft_threshold(avg, u_post.bloom_threshold), 1.0);
}

@fragment
fn fs_down(in: VsOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / max(vec2<f32>(textureDimensions(t_src)), vec2<f32>(1.0));
    let c0 = textureSample(t_src, s_src, in.uv).rgb;
    let c1 = textureSample(t_src, s_src, in.uv + vec2<f32>(-texel.x, -texel.y)).rgb;
    let c2 = textureSample(t_src, s_src, in.uv + vec2<f32>( texel.x, -texel.y)).rgb;
    let c3 = textureSample(t_src, s_src, in.uv + vec2<f32>(-texel.x,  texel.y)).rgb;
    let c4 = textureSample(t_src, s_src, in.uv + vec2<f32>( texel.x,  texel.y)).rgb;
    return vec4<f32>(c0 * 0.5 + (c1 + c2 + c3 + c4) * 0.125, 1.0);
}

@fragment
fn fs_up(in: VsOut) -> @location(0) vec4<f32> {
    let d = 1.0 / max(vec2<f32>(textureDimensions(t_src)), vec2<f32>(1.0));
    var s = textureSample(t_src, s_src, in.uv).rgb * 4.0;
    s = s + (textureSample(t_src, s_src, in.uv + vec2<f32>( d.x,  0.0)).rgb
           + textureSample(t_src, s_src, in.uv + vec2<f32>(-d.x,  0.0)).rgb
           + textureSample(t_src, s_src, in.uv + vec2<f32>( 0.0,  d.y)).rgb
           + textureSample(t_src, s_src, in.uv + vec2<f32>( 0.0, -d.y)).rgb) * 2.0;
    s = s + (textureSample(t_src, s_src, in.uv + vec2<f32>( d.x,  d.y)).rgb
           + textureSample(t_src, s_src, in.uv + vec2<f32>(-d.x,  d.y)).rgb
           + textureSample(t_src, s_src, in.uv + vec2<f32>( d.x, -d.y)).rgb
           + textureSample(t_src, s_src, in.uv + vec2<f32>(-d.x, -d.y)).rgb);
    return vec4<f32>(s * (1.0 / 16.0), 1.0);
}
"#;

const BLIT_SHADER: &str = r#"
struct PostUniform {
    exposure: f32,
    bloom_intensity: f32,
    bloom_threshold: f32,
    encode_srgb: f32,
};

@group(0) @binding(0) var t_color: texture_2d<f32>;
@group(0) @binding(1) var s_color: sampler;
@group(0) @binding(2) var t_bloom: texture_2d<f32>;
@group(0) @binding(3) var<uniform> u_post: PostUniform;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pos = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.clip = vec4<f32>(pos[vid], 0.0, 1.0);
    out.uv = uvs[vid];
    return out;
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var hdr = textureSample(t_color, s_color, in.uv).rgb;
    if (u_post.bloom_intensity > 0.001) {
        hdr = hdr + textureSample(t_bloom, s_color, in.uv).rgb * u_post.bloom_intensity;
    }
    var out_rgb = aces_filmic(max(hdr * u_post.exposure, vec3<f32>(0.0)));
    if (u_post.encode_srgb > 0.5) {
        out_rgb = linear_to_srgb(out_rgb);
    }
    return vec4<f32>(out_rgb, 1.0);
}
"#;

struct GpuPartBuffer {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    index_count: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct PlanarUniform3D {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    eye_alpha: [f32; 4],
    normal_fade: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct PlanarQuadVertex3D {
    pos: [f32; 2],
    uv: [f32; 2],
}

struct PlanarLineSlotGpu {
    cache_key: u64,
    vbufs: Vec<(wgpu::Buffer, u32)>,
    ubuf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}

struct PlanarQuadSlotGpu {
    tex_key: u64,
    vbuf: wgpu::Buffer,
    ubuf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}

const PLANAR_LINES_3D_SHADER: &str = r#"
struct PlanarUniform {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    eye_alpha: vec4<f32>,
    normal_fade: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_pl: PlanarUniform;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let wp = u_pl.model * vec4<f32>(in.pos, 0.0, 1.0);
    var out: VsOut;
    out.clip_pos = u_pl.view_proj * wp;
    out.world_pos = wp.xyz;
    // Convert sRGB vertex color to linear and cap below 1.0 to avoid HDR bloom bleed
    let lin = pow(clamp(in.color.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2)) * 0.82;
    out.color = vec4<f32>(lin, in.color.a * u_pl.eye_alpha.w);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var a = in.color.a;
    if (u_pl.normal_fade.w > 0.5) {
        let vdir = normalize(u_pl.eye_alpha.xyz - in.world_pos);
        let ndotv = abs(dot(normalize(u_pl.normal_fade.xyz), vdir));
        a = a * smoothstep(0.05, 0.22, ndotv);
    }
    if (a < 0.01) {
        discard;
    }
    return vec4<f32>(in.color.rgb, a);
}
"#;

const PLANAR_QUAD_3D_SHADER: &str = r#"
struct PlanarUniform {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    eye_alpha: vec4<f32>,
    normal_fade: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_pq: PlanarUniform;
@group(0) @binding(1)
var tex_plan: texture_2d<f32>;
@group(0) @binding(2)
var samp_plan: sampler;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let wp = u_pq.model * vec4<f32>(in.pos, 0.0, 1.0);
    var out: VsOut;
    out.clip_pos = u_pq.view_proj * wp;
    out.uv = in.uv;
    out.world_pos = wp.xyz;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(tex_plan, samp_plan, in.uv);
    var a = texel.a * u_pq.eye_alpha.w;
    if (u_pq.normal_fade.w > 0.5) {
        let vdir = normalize(u_pq.eye_alpha.xyz - in.world_pos);
        let ndotv = abs(dot(normalize(u_pq.normal_fade.xyz), vdir));
        a = a * smoothstep(0.05, 0.22, ndotv);
    }
    if (a < 0.01) {
        discard;
    }
    let lin = texel.rgb * 0.82;
    return vec4<f32>(lin, a);
}
"#;

struct GpuResources {
    floor_pipeline: wgpu::RenderPipeline,
    scenery_pipeline: wgpu::RenderPipeline,
    planar_lines_pipeline: wgpu::RenderPipeline,
    planar_lines_bgl: wgpu::BindGroupLayout,
    planar_line_slots: HashMap<u64, PlanarLineSlotGpu>,
    planar_quad_pipeline: wgpu::RenderPipeline,
    planar_quad_bgl: wgpu::BindGroupLayout,
    planar_quad_slots: HashMap<u64, PlanarQuadSlotGpu>,
    planar_quad_sampler: wgpu::Sampler,
    shadow_pipeline: wgpu::RenderPipeline,
    fixture_pipeline: wgpu::RenderPipeline,
    instanced_fixture_pipeline: wgpu::RenderPipeline,
    beam_pipeline: wgpu::RenderPipeline,
    vol_pipeline: wgpu::RenderPipeline,
    vol_bgl: wgpu::BindGroupLayout,
    vol_upsample_pipeline: wgpu::RenderPipeline,
    vol_upsample_bgl: wgpu::BindGroupLayout,
    vol_buf: wgpu::Buffer,
    unit_cone_vbuf: wgpu::Buffer,
    unit_cone_ibuf: wgpu::Buffer,
    unit_cone_icount: u32,
    vol_view: Option<wgpu::TextureView>,
    vol_bind_group: Option<wgpu::BindGroup>,
    vol_upsample_bg: Option<wgpu::BindGroup>,
    vol_size: [u32; 2],
    bloom_prefilter_pipeline: wgpu::RenderPipeline,
    bloom_down_pipeline: wgpu::RenderPipeline,
    bloom_up_pipeline: wgpu::RenderPipeline,
    bloom_bgl: wgpu::BindGroupLayout,
    blit_pipeline: wgpu::RenderPipeline,
    blit_bgl: wgpu::BindGroupLayout,
    blit_sampler: wgpu::Sampler,
    blit_bind_group: Option<wgpu::BindGroup>,
    post_buf: wgpu::Buffer,
    bloom_views: Vec<wgpu::TextureView>,
    bloom_prefilter_bg: Option<wgpu::BindGroup>,
    bloom_mip_bgs: Vec<wgpu::BindGroup>,
    uniform_buf: wgpu::Buffer,
    lights_buf: wgpu::Buffer,
    shutters_buf: wgpu::Buffer,
    shadow_vps_buf: wgpu::Buffer,
    shadow_bg: wgpu::BindGroup,
    shadow_tex: wgpu::Texture,
    shadow_layer_views: Vec<wgpu::TextureView>,
    shadow_sampler: wgpu::Sampler,
    shadow_res: u32,
    shadow_hashes: [u64; MAX_SHADOW_LIGHTS],
    shadow_scenery_key: (usize, usize),
    shadow_stage_key: (bool, u32, u32),
    stage_shadow_vbuf: wgpu::Buffer,
    stage_shadow_ibuf: wgpu::Buffer,
    floor_bgl: wgpu::BindGroupLayout,
    floor_bind_group: wgpu::BindGroup,
    gobo_view: wgpu::TextureView,
    gobo_sampler: wgpu::Sampler,
    fixture_bind_group: wgpu::BindGroup,
    beam_bgl: wgpu::BindGroupLayout,
    beam_bind_group: wgpu::BindGroup,
    gobo_tex: wgpu::Texture,
    gobo_layers: HashMap<String, u32>,
    next_gobo_layer: u32,
    scenery_mat_bgl: wgpu::BindGroupLayout,
    scenery_mat_bg: Option<wgpu::BindGroup>,
    scenery_batches: Vec<SceneryDrawBatch>,
    last_scenery_key: (usize, usize),
    fixture_vbuf: Option<wgpu::Buffer>,
    fixture_vcount: u32,
    gpu_models: HashMap<(String, FixtureModelQuality), (usize, Vec<GpuPartBuffer>)>,
    instance_buf: Option<wgpu::Buffer>,
    instanced_draws: Vec<((String, FixtureModelQuality), usize, std::ops::Range<u32>)>,
    beam_vbuf: Option<wgpu::Buffer>,
    beam_vcount: u32,
    color_view: Option<wgpu::TextureView>,
    depth_view: Option<wgpu::TextureView>,
    rt_size: [u32; 2],
    target_format: wgpu::TextureFormat,
}

impl GpuResources {
    fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_scene_uniform"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_post_uniform"),
            size: std::mem::size_of::<PostUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vol_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_vol_uniform"),
            size: std::mem::size_of::<VolUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (cone_verts, cone_indices) = build_unit_cone_mesh();
        let unit_cone_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_unit_cone_vbuf"),
            size: std::mem::size_of_val(cone_verts.as_slice()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        unit_cone_vbuf
            .slice(..)
            .get_mapped_range_mut()
            .expect("unit cone vbuf mapped")
            .copy_from_slice(bytemuck::cast_slice(&cone_verts));
        unit_cone_vbuf.unmap();
        let unit_cone_ibuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_unit_cone_ibuf"),
            size: std::mem::size_of_val(cone_indices.as_slice()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        unit_cone_ibuf
            .slice(..)
            .get_mapped_range_mut()
            .expect("unit cone ibuf mapped")
            .copy_from_slice(bytemuck::cast_slice(&cone_indices));
        unit_cone_ibuf.unmap();
        let unit_cone_icount = cone_indices.len() as u32;
        let lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_spot_lights"),
            size: (std::mem::size_of::<SpotLightGpu>() * MAX_LIGHTS) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shutters_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_shutters"),
            size: (std::mem::size_of::<ShutterGpu>() * MAX_LIGHTS) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_vps_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_shadow_vps"),
            size: (std::mem::size_of::<[[f32; 4]; 4]>() * MAX_SHADOW_LIGHTS) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viz_shadow_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let shadow_res = ShadowQuality::Low.resolution();
        let (shadow_tex, shadow_array_view, shadow_layer_views) =
            Self::create_shadow_texture(device, shadow_res);
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_shadow_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_shadow_bg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_vps_buf.as_entire_binding(),
            }],
        });
        let stage_shadow_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_stage_shadow_vbuf"),
            size: (std::mem::size_of::<SceneryVertex>() * 4) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stage_shadow_ibuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viz_stage_shadow_ibuf"),
            size: (std::mem::size_of::<u32>() * 6) as u64,
            usage: wgpu::BufferUsages::INDEX,
            mapped_at_creation: true,
        });
        let stage_shadow_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        stage_shadow_ibuf
            .slice(..)
            .get_mapped_range_mut()
            .expect("mapped stage shadow ibuf")
            .copy_from_slice(bytemuck::cast_slice(&stage_shadow_indices));
        stage_shadow_ibuf.unmap();

        let gobo_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viz_gobo_atlas"),
            size: wgpu::Extent3d {
                width: GOBO_SIZE,
                height: GOBO_SIZE,
                depth_or_array_layers: MAX_GOBO_LAYERS,
            },
            mip_level_count: GOBO_MIP_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let gobo_view = gobo_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let gobo_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viz_gobo_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let floor_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_floor_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let floor_bind_group = Self::create_floor_bind_group(
            device,
            &floor_bgl,
            &uniform_buf,
            &lights_buf,
            &gobo_view,
            &gobo_sampler,
            &shutters_buf,
            &shadow_vps_buf,
            &shadow_array_view,
            &shadow_sampler,
        );

        let fixture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_fixture_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let fixture_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_fixture_bg"),
            layout: &fixture_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let depth_state = Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });

        let floor_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_floor_shader"),
            source: wgpu::ShaderSource::Wgsl(FLOOR_SHADER.into()),
        });
        let floor_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_floor_layout"),
            bind_group_layouts: &[Some(&floor_bgl)],
            immediate_size: 0,
        });
        let floor_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_floor_pipeline"),
            layout: Some(&floor_layout),
            vertex: wgpu::VertexState {
                module: &floor_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &floor_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth_state.clone(),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let planar_depth_state = Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });

        let planar_lines_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_planar_lines_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let planar_lines_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_planar_lines_3d_shader"),
            source: wgpu::ShaderSource::Wgsl(PLANAR_LINES_3D_SHADER.into()),
        });
        let planar_lines_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_planar_lines_layout"),
            bind_group_layouts: &[Some(&planar_lines_bgl)],
            immediate_size: 0,
        });
        let planar_lines_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_planar_lines_3d_pipeline"),
            layout: Some(&planar_lines_layout),
            vertex: wgpu::VertexState {
                module: &planar_lines_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<PlanLineVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &planar_lines_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: planar_depth_state.clone(),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let planar_quad_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viz_planar_quad_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let planar_quad_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_planar_quad_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let planar_quad_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_planar_quad_3d_shader"),
            source: wgpu::ShaderSource::Wgsl(PLANAR_QUAD_3D_SHADER.into()),
        });
        let planar_quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_planar_quad_layout"),
            bind_group_layouts: &[Some(&planar_quad_bgl)],
            immediate_size: 0,
        });
        let planar_quad_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_planar_quad_3d_pipeline"),
            layout: Some(&planar_quad_layout),
            vertex: wgpu::VertexState {
                module: &planar_quad_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<PlanarQuadVertex3D>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &planar_quad_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: planar_depth_state,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let scenery_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_scenery_shader"),
            source: wgpu::ShaderSource::Wgsl(SCENERY_SHADER.into()),
        });
        let scenery_mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_scenery_mat_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let scenery_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_scenery_layout"),
            bind_group_layouts: &[Some(&floor_bgl), Some(&scenery_mat_bgl)],
            immediate_size: 0,
        });
        let scenery_vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SceneryVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
            ],
        };
        let scenery_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_scenery_pipeline"),
            layout: Some(&scenery_layout),
            vertex: wgpu::VertexState {
                module: &scenery_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(scenery_vbuf_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &scenery_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_state.clone(),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_SHADER.into()),
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_shadow_layout"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_shadow_pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(scenery_vbuf_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let fixture_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_fixture_shader"),
            source: wgpu::ShaderSource::Wgsl(FIXTURE_SHADER.into()),
        });
        let fixture_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_fixture_layout"),
            bind_group_layouts: &[Some(&fixture_bgl)],
            immediate_size: 0,
        });
        let vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<FixtureVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        };
        let fixture_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_fixture_pipeline"),
            layout: Some(&fixture_layout),
            vertex: wgpu::VertexState {
                module: &fixture_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vbuf_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &fixture_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth_state.clone(),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let instanced_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_instanced_fixture_shader"),
            source: wgpu::ShaderSource::Wgsl(INSTANCED_FIXTURE_SHADER.into()),
        });
        let static_vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<StaticMeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
            ],
        };
        let instance_vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<FixtureInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 76,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        };
        let instanced_fixture_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("viz_instanced_fixture_pipeline"),
                layout: Some(&fixture_layout),
                vertex: wgpu::VertexState {
                    module: &instanced_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(static_vbuf_layout), Some(instance_vbuf_layout)],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &instanced_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: depth_state,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        let beam_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_beam_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let beam_bind_group = Self::create_beam_bind_group(
            device,
            &beam_bgl,
            &uniform_buf,
            &gobo_view,
            &gobo_sampler,
            &shadow_vps_buf,
            &shadow_array_view,
            &shadow_sampler,
        );
        let beam_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_beam_layout"),
            bind_group_layouts: &[Some(&beam_bgl)],
            immediate_size: 0,
        });

        let beam_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_beam_shader"),
            source: wgpu::ShaderSource::Wgsl(BEAM_SHADER.into()),
        });
        let beam_vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BeamVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 40,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 52,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        };
        let additive_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let beam_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_beam_pipeline"),
            layout: Some(&beam_layout),
            vertex: wgpu::VertexState {
                module: &beam_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(beam_vbuf_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &beam_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(additive_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_bloom_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let bloom_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_bloom_shader"),
            source: wgpu::ShaderSource::Wgsl(BLOOM_SHADER.into()),
        });
        let bloom_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_bloom_layout"),
            bind_group_layouts: &[Some(&bloom_bgl)],
            immediate_size: 0,
        });
        let mk_bloom_pipe = |label: &str, entry: &str, blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&bloom_layout),
                vertex: wgpu::VertexState {
                    module: &bloom_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &bloom_shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let bloom_prefilter_pipeline =
            mk_bloom_pipe("viz_bloom_prefilter", "fs_prefilter", wgpu::BlendState::REPLACE);
        let bloom_down_pipeline =
            mk_bloom_pipe("viz_bloom_down", "fs_down", wgpu::BlendState::REPLACE);
        let bloom_up_pipeline = mk_bloom_pipe("viz_bloom_up", "fs_up", additive_blend);

        let vol_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_vol_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let vol_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_vol_shader"),
            source: wgpu::ShaderSource::Wgsl(VOL_SHADER.into()),
        });
        let vol_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_vol_layout"),
            bind_group_layouts: &[Some(&floor_bgl), Some(&vol_bgl)],
            immediate_size: 0,
        });
        let vol_vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 3]>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            }],
        };
        let vol_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_vol_pipeline"),
            layout: Some(&vol_layout),
            vertex: wgpu::VertexState {
                module: &vol_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vol_vbuf_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &vol_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(additive_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Front), // Back-faces only so camera inside beam still renders
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let vol_upsample_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_vol_upsample_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let vol_upsample_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_vol_upsample_shader"),
            source: wgpu::ShaderSource::Wgsl(VOL_UPSAMPLE_SHADER.into()),
        });
        let vol_upsample_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_vol_upsample_layout"),
            bind_group_layouts: &[Some(&vol_upsample_bgl)],
            immediate_size: 0,
        });
        let vol_upsample_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("viz_vol_upsample_pipeline"),
                layout: Some(&vol_upsample_layout),
                vertex: wgpu::VertexState {
                    module: &vol_upsample_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &vol_upsample_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(additive_blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viz_blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viz_blit_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viz_blit_shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viz_blit_layout"),
            bind_group_layouts: &[Some(&blit_bgl)],
            immediate_size: 0,
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viz_blit_pipeline"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            floor_pipeline,
            scenery_pipeline,
            planar_lines_pipeline,
            planar_lines_bgl,
            planar_line_slots: HashMap::new(),
            planar_quad_pipeline,
            planar_quad_bgl,
            planar_quad_slots: HashMap::new(),
            planar_quad_sampler,
            shadow_pipeline,
            fixture_pipeline,
            instanced_fixture_pipeline,
            beam_pipeline,
            vol_pipeline,
            vol_bgl,
            vol_upsample_pipeline,
            vol_upsample_bgl,
            vol_buf,
            unit_cone_vbuf,
            unit_cone_ibuf,
            unit_cone_icount,
            vol_view: None,
            vol_bind_group: None,
            vol_upsample_bg: None,
            vol_size: [0, 0],
            bloom_prefilter_pipeline,
            bloom_down_pipeline,
            bloom_up_pipeline,
            bloom_bgl,
            blit_pipeline,
            blit_bgl,
            blit_sampler,
            blit_bind_group: None,
            post_buf,
            bloom_views: Vec::new(),
            bloom_prefilter_bg: None,
            bloom_mip_bgs: Vec::new(),
            uniform_buf,
            lights_buf,
            shutters_buf,
            shadow_vps_buf,
            shadow_bg,
            shadow_tex,
            shadow_layer_views,
            shadow_sampler,
            shadow_res,
            shadow_hashes: [0; MAX_SHADOW_LIGHTS],
            shadow_scenery_key: (0, 0),
            shadow_stage_key: (false, 0, 0),
            stage_shadow_vbuf,
            stage_shadow_ibuf,
            floor_bgl,
            floor_bind_group,
            gobo_view,
            gobo_sampler,
            fixture_bind_group,
            beam_bgl,
            beam_bind_group,
            gobo_tex,
            gobo_layers: HashMap::new(),
            next_gobo_layer: 0,
            scenery_mat_bgl,
            scenery_mat_bg: None,
            scenery_batches: Vec::new(),
            last_scenery_key: (0, 0),
            fixture_vbuf: None,
            fixture_vcount: 0,
            gpu_models: HashMap::new(),
            instance_buf: None,
            instanced_draws: Vec::new(),
            beam_vbuf: None,
            beam_vcount: 0,
            color_view: None,
            depth_view: None,
            rt_size: [0, 0],
            target_format,
        }
    }

    fn create_shadow_texture(
        device: &wgpu::Device,
        res: u32,
    ) -> (wgpu::Texture, wgpu::TextureView, Vec<wgpu::TextureView>) {
        let size = res.max(64);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viz_shadow_atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: MAX_SHADOW_LIGHTS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let array_view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layer_views = (0..MAX_SHADOW_LIGHTS as u32)
            .map(|layer| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        (tex, array_view, layer_views)
    }

    #[allow(clippy::too_many_arguments)]
    fn create_floor_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        lights_buf: &wgpu::Buffer,
        gobo_view: &wgpu::TextureView,
        gobo_sampler: &wgpu::Sampler,
        shutters_buf: &wgpu::Buffer,
        shadow_vps_buf: &wgpu::Buffer,
        shadow_array_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_floor_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(gobo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(gobo_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: shutters_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: shadow_vps_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(shadow_array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
            ],
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn create_beam_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        gobo_view: &wgpu::TextureView,
        gobo_sampler: &wgpu::Sampler,
        shadow_vps_buf: &wgpu::Buffer,
        shadow_array_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_beam_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(gobo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(gobo_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: shadow_vps_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(shadow_array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
            ],
        })
    }

    fn ensure_shadow_res(&mut self, device: &wgpu::Device, target_res: u32) {
        if target_res == 0 || self.shadow_res == target_res {
            return;
        }
        let (tex, array_view, layer_views) = Self::create_shadow_texture(device, target_res);
        self.shadow_tex = tex;
        self.shadow_layer_views = layer_views;
        self.shadow_res = target_res;
        self.shadow_hashes = [0; MAX_SHADOW_LIGHTS];
        self.floor_bind_group = Self::create_floor_bind_group(
            device,
            &self.floor_bgl,
            &self.uniform_buf,
            &self.lights_buf,
            &self.gobo_view,
            &self.gobo_sampler,
            &self.shutters_buf,
            &self.shadow_vps_buf,
            &array_view,
            &self.shadow_sampler,
        );
        self.beam_bind_group = Self::create_beam_bind_group(
            device,
            &self.beam_bgl,
            &self.uniform_buf,
            &self.gobo_view,
            &self.gobo_sampler,
            &self.shadow_vps_buf,
            &array_view,
            &self.shadow_sampler,
        );
    }

    fn ensure_builtin_gobos(&mut self, queue: &wgpu::Queue) {
        if self.next_gobo_layer >= BUILTIN_COUNT {
            return;
        }
        for idx in 0..BUILTIN_COUNT {
            let data = generate_builtin_layer(idx);
            self.upload_gobo_layer(queue, idx, &data);
        }
        self.next_gobo_layer = BUILTIN_COUNT;
    }

    fn upload_gobo_layer(&self, queue: &wgpu::Queue, layer: u32, data: &[u8]) {
        for (mip, (size, mip_data)) in generate_mipmaps(data).into_iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.gobo_tex,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &mip_data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size),
                    rows_per_image: Some(size),
                },
                wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    fn sync_custom_gobos(&mut self, queue: &wgpu::Queue, images: &HashMap<String, Vec<u8>>) {
        for (gid, bytes) in images {
            if self.gobo_layers.contains_key(gid) || self.next_gobo_layer >= MAX_GOBO_LAYERS {
                continue;
            }
            if let Some(mask) = decode_png_to_gobo_layer(bytes) {
                let layer = self.next_gobo_layer;
                self.next_gobo_layer += 1;
                self.upload_gobo_layer(queue, layer, &mask);
                self.gobo_layers.insert(gid.clone(), layer);
            }
        }
    }

    fn resolve_gobo_layer(&self, g: &GoboWheelState) -> u32 {
        if let Some(&layer) = self.gobo_layers.get(&g.gobo_id) {
            return layer;
        }
        if g.gobo_id.is_empty() {
            0
        } else {
            resolve_builtin_index(&g.gobo_id, g.slot_index)
        }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.rt_size == [w, h] && self.color_view.is_some() && self.depth_view.is_some() {
            return;
        }
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viz_color_hdr_rt"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let mip_sizes = bloom_mip_sizes(w, h);
        let mut bloom_views = Vec::with_capacity(BLOOM_MIP_COUNT);
        let mut bloom_mip_bgs = Vec::with_capacity(BLOOM_MIP_COUNT);
        for (lvl, [bw, bh]) in mip_sizes.iter().enumerate() {
            let btex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("viz_bloom_mip"),
                size: wgpu::Extent3d {
                    width: *bw,
                    height: *bh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let bview = btex.create_view(&wgpu::TextureViewDescriptor::default());
            let bbg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(if lvl == 0 { "viz_bloom_mip0_bg" } else { "viz_bloom_mip_bg" }),
                layout: &self.bloom_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&bview),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.post_buf.as_entire_binding(),
                    },
                ],
            });
            bloom_views.push(bview);
            bloom_mip_bgs.push(bbg);
        }
        let bloom_prefilter_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_bloom_prefilter_bg"),
            layout: &self.bloom_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.post_buf.as_entire_binding(),
                },
            ],
        });

        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viz_depth_rt"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let vol_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_vol_bg"),
            layout: &self.vol_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.vol_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
            ],
        });

        let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_blit_bg"),
            layout: &self.blit_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&bloom_views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.post_buf.as_entire_binding(),
                },
            ],
        });

        self.color_view = Some(color_view);
        self.depth_view = Some(depth_view);
        self.vol_bind_group = Some(vol_bind_group);
        self.vol_size = [0, 0]; // force vol_upsample_bg rebuild with new depth_view
        self.bloom_views = bloom_views;
        self.bloom_prefilter_bg = Some(bloom_prefilter_bg);
        self.bloom_mip_bgs = bloom_mip_bgs;
        self.blit_bind_group = Some(blit_bg);
        self.rt_size = [w, h];
    }

    fn ensure_vol_target(&mut self, device: &wgpu::Device, quality: VolumetricQuality) {
        let [vw, vh] = volumetric_target_size(self.rt_size[0], self.rt_size[1], quality);
        if self.vol_size == [vw, vh] && self.vol_view.is_some() && self.vol_upsample_bg.is_some() {
            return;
        }
        let Some(depth_view) = &self.depth_view else {
            return;
        };
        let vol_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viz_vol_rt"),
            size: wgpu::Extent3d {
                width: vw,
                height: vh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let vol_view = vol_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let vol_upsample_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viz_vol_upsample_bg"),
            layout: &self.vol_upsample_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&vol_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.vol_buf.as_entire_binding(),
                },
            ],
        });
        self.vol_view = Some(vol_view);
        self.vol_upsample_bg = Some(vol_upsample_bg);
        self.vol_size = [vw, vh];
    }
}

struct StageCallback {
    scene: RenderScene,
}

impl egui_wgpu::CallbackTrait for StageCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen_descriptor: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let target_format = callback_resources
            .get::<wgpu::TextureFormat>()
            .copied()
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);
        let res = callback_resources
            .entry::<GpuResources>()
            .or_insert_with(|| GpuResources::new(device, target_format));

        res.ensure_targets(
            device,
            screen_descriptor.size_in_pixels[0],
            screen_descriptor.size_in_pixels[1],
        );
        res.ensure_builtin_gobos(queue);
        res.sync_custom_gobos(queue, &self.scene.gobo_images);

        let vp = self.scene.camera.view_proj(self.scene.aspect);
        let eye_pos = self.scene.camera.eye();

        // Sync 3D planar vector underlays
        res.planar_line_slots
            .retain(|k, _| self.scene.planar_lines.iter().any(|p| p.slot_id == *k));
        for pl in &self.scene.planar_lines {
            let slot = res.planar_line_slots.entry(pl.slot_id).or_insert_with(|| {
                let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_planar_lines_ubuf"),
                    size: std::mem::size_of::<PlanarUniform3D>() as wgpu::BufferAddress,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("viz_planar_lines_bg"),
                    layout: &res.planar_lines_bgl,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: ubuf.as_entire_binding(),
                    }],
                });
                PlanarLineSlotGpu {
                    cache_key: 0,
                    vbufs: Vec::new(),
                    ubuf,
                    bg,
                }
            });
            if slot.cache_key != pl.cache_key {
                slot.cache_key = pl.cache_key;
                slot.vbufs.clear();
                if !pl.vertices.is_empty() {
                    let chunk_verts = max_vertices_per_buffer_chunk(
                        device.limits().max_buffer_size,
                        std::mem::size_of::<PlanLineVertex>(),
                        2,
                    );
                    for chunk in pl.vertices.chunks(chunk_verts) {
                        let bytes = bytemuck::cast_slice(chunk);
                        let buf = device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("viz_planar_lines_vbuf"),
                            size: bytes.len() as wgpu::BufferAddress,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        queue.write_buffer(&buf, 0, bytes);
                        slot.vbufs.push((buf, chunk.len() as u32));
                    }
                }
            }
            let u = PlanarUniform3D {
                view_proj: vp,
                model: pl.model,
                eye_alpha: [eye_pos[0], eye_pos[1], eye_pos[2], pl.alpha.clamp(0.0, 1.0)],
                normal_fade: [
                    pl.normal[0],
                    pl.normal[1],
                    pl.normal[2],
                    if pl.fade_grazing { 1.0 } else { 0.0 },
                ],
            };
            queue.write_buffer(&slot.ubuf, 0, bytemuck::bytes_of(&u));
        }

        // Sync 3D planar raster quads (PDF/PNG/JPEG underlays)
        res.planar_quad_slots
            .retain(|k, _| self.scene.planar_quads.iter().any(|p| p.slot_id == *k));
        for pq in &self.scene.planar_quads {
            if pq.width == 0 || pq.height == 0 || pq.rgba.len() != (pq.width as usize * pq.height as usize * 4) {
                continue;
            }
            let needs_rebuild = res
                .planar_quad_slots
                .get(&pq.slot_id)
                .is_none_or(|s| s.tex_key != pq.tex_key);
            if needs_rebuild {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("viz_planar_quad_tex"),
                    size: wgpu::Extent3d {
                        width: pq.width,
                        height: pq.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &pq.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(pq.width * 4),
                        rows_per_image: Some(pq.height),
                    },
                    wgpu::Extent3d {
                        width: pq.width,
                        height: pq.height,
                        depth_or_array_layers: 1,
                    },
                );
                let tview = tex.create_view(&wgpu::TextureViewDescriptor::default());
                let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_planar_quad_ubuf"),
                    size: std::mem::size_of::<PlanarUniform3D>() as wgpu::BufferAddress,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_planar_quad_vbuf"),
                    size: (6 * std::mem::size_of::<PlanarQuadVertex3D>()) as wgpu::BufferAddress,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("viz_planar_quad_bg"),
                    layout: &res.planar_quad_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: ubuf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&tview),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&res.planar_quad_sampler),
                        },
                    ],
                });
                res.planar_quad_slots.insert(
                    pq.slot_id,
                    PlanarQuadSlotGpu {
                        tex_key: pq.tex_key,
                        vbuf,
                        ubuf,
                        bg,
                    },
                );
            }
            if let Some(slot) = res.planar_quad_slots.get(&pq.slot_id) {
                let p = &pq.quad_local;
                let uv = &pq.quad_uv;
                let qverts = [
                    PlanarQuadVertex3D { pos: p[0], uv: uv[0] },
                    PlanarQuadVertex3D { pos: p[1], uv: uv[1] },
                    PlanarQuadVertex3D { pos: p[2], uv: uv[2] },
                    PlanarQuadVertex3D { pos: p[0], uv: uv[0] },
                    PlanarQuadVertex3D { pos: p[2], uv: uv[2] },
                    PlanarQuadVertex3D { pos: p[3], uv: uv[3] },
                ];
                queue.write_buffer(&slot.vbuf, 0, bytemuck::cast_slice(&qverts));
                let u = PlanarUniform3D {
                    view_proj: vp,
                    model: pq.model,
                    eye_alpha: [eye_pos[0], eye_pos[1], eye_pos[2], pq.alpha.clamp(0.0, 1.0)],
                    normal_fade: [
                        pq.normal[0],
                        pq.normal[1],
                        pq.normal[2],
                        if pq.fade_grazing { 1.0 } else { 0.0 },
                    ],
                };
                queue.write_buffer(&slot.ubuf, 0, bytemuck::bytes_of(&u));
            }
        }

        let mut lights = Vec::with_capacity(MAX_LIGHTS);
        let mut shutters = Vec::with_capacity(MAX_LIGHTS);
        let mut shadow_vps: Vec<[[f32; 4]; 4]> = Vec::with_capacity(MAX_SHADOW_LIGHTS);
        let mut fixture_shadow_slots: Vec<(i32, usize)> = vec![(-1, 0); self.scene.fixtures.len()];
        let selected_lights = select_active_light_fixtures(&self.scene.fixtures, MAX_LIGHTS);
        let shadow_allocs =
            select_shadow_allocations(&self.scene.fixtures, &selected_lights, MAX_SHADOW_LIGHTS);
        for (&(fi, alloc_slots), &shadow_alloc) in selected_lights.iter().zip(shadow_allocs.iter()) {
            let f = &self.scene.fixtures[fi];
            let dir = normalize3(f.direction);
            let back = [-dir[0], -dir[1], -dir[2]];
            let orient_rot = crate::math::orientation_matrix(f.orientation);
            let orient_y = [orient_rot[1][0], orient_rot[1][1], orient_rot[1][2]];
            let mut r_vec = cross3(orient_y, back);
            if (r_vec[0] * r_vec[0] + r_vec[1] * r_vec[1] + r_vec[2] * r_vec[2]).sqrt() < 1e-4 {
                let up_ref = if dir[2].abs() > 0.98 {
                    [0.0, 1.0, 0.0]
                } else {
                    [0.0, 0.0, 1.0]
                };
                r_vec = cross3(up_ref, back);
            }
            let right0 = normalize3(r_vec);
            let up0 = cross3(dir, right0);
            let (br_s, br_c) = f.beam_rotation_deg.to_radians().sin_cos();
            let right = normalize3([
                right0[0] * br_c + up0[0] * br_s,
                right0[1] * br_c + up0[1] * br_s,
                right0[2] * br_c + up0[2] * br_s,
            ]);
            let gobo_layer1 = res.resolve_gobo_layer(&f.gobos[0]) as f32;
            let outer = (f.beam_angle_deg * 0.5).to_radians().cos();
            let inner = (f.beam_angle_deg * f.beam_inner_ratio).to_radians().cos();
            let tan_gate = (f.gate_angle_deg * 0.5).clamp(1.0, 80.0).to_radians().tan();
            let (rs1, rc1) = f.gobos[0].rot_rad.sin_cos();
            let gobo_layer2 = res.resolve_gobo_layer(&f.gobos[1]) as f32;
            let (rs2, rc2) = f.gobos[1].rot_rad.sin_cos();
            let (beam_origin, _, _) = resolve_beam_origin_and_radius(
                f,
                &self.scene.fixture_models,
                self.scene.model_quality,
            );
            if f.shape == viz_core::FixtureShape::LedBar {
                // Emit symmetric linear sub-spots along the 1 m bar (4, 2, or 1 depending on remaining budget)
                let (offsets, gain_mul): (&[f32], f32) = match alloc_slots {
                    4.. => (&[-0.36, -0.12, 0.12, 0.36], 0.36),
                    2..=3 => (&[-0.25, 0.25], 0.65),
                    _ => (&[0.0], 1.0),
                };
                let shadow_offsets: &[f32] = match shadow_alloc {
                    0 => &[],
                    1 => &[0.0],
                    2..=3 => &[-0.25, 0.25],
                    _ => &[-0.36, -0.12, 0.12, 0.36],
                };
                let base_shadow = shadow_vps.len() as i32;
                let mut emitted_shadows = 0usize;
                let fov = (f.beam_angle_deg * 1.15).clamp(12.0, 145.0).to_radians();
                for &soff in shadow_offsets {
                    if shadow_vps.len() >= MAX_SHADOW_LIGHTS {
                        break;
                    }
                    emitted_shadows += 1;
                    let sx = beam_origin[0] + right0[0] * soff;
                    let sy = beam_origin[1] + right0[1] * soff;
                    let sz = beam_origin[2] + right0[2] * soff;
                    shadow_vps.push(spot_light_view_proj(
                        [sx, sy, sz],
                        dir,
                        up0,
                        fov,
                        0.25,
                        45.0,
                    ));
                }
                if emitted_shadows > 0 {
                    fixture_shadow_slots[fi] = (base_shadow, emitted_shadows);
                }
                let max_emit = offsets.len().min(MAX_LIGHTS.saturating_sub(lights.len()));
                for (sub_idx, &off) in offsets.iter().take(max_emit).enumerate() {
                    let shadow_layer = if emitted_shadows > 0 {
                        let mapped = (sub_idx * emitted_shadows) / max_emit.max(1);
                        (base_shadow + mapped.min(emitted_shadows - 1) as i32) as f32
                    } else {
                        -1.0
                    };
                    let px = beam_origin[0] + right0[0] * off;
                    let py = beam_origin[1] + right0[1] * off;
                    let pz = beam_origin[2] + right0[2] * off;
                    lights.push(SpotLightGpu {
                        pos_intensity: [
                            px,
                            py,
                            pz,
                            f.intensity * f.strobe_boost.max(1.0) * f.photometric_gain * gain_mul,
                        ],
                        dir_cos_outer: [dir[0], dir[1], dir[2], outer],
                        color_cos_inner: [f.color[0], f.color[1], f.color[2], inner],
                        right_gobo: [right[0], right[1], right[2], 0.0],
                        rot_blur: [1.0, 0.0, 0.0, 1.0],
                        gobo2_rot_layer: [1.0, 0.0, 0.0, 0.0],
                        shadow_meta: [shadow_layer, 0.0, 0.0, 0.0],
                    });
                    shutters.push(ShutterGpu {
                        planes: [[0.0; 4]; 4],
                    });
                }
            } else if lights.len() < MAX_LIGHTS {
                // Prism: replicate the beam on a ring around the optical axis. Sub-beams share one
                // shadow map, widened by the ring radius; when the light budget is short, fewer
                // facets are emitted and the power is split between those actually emitted.
                let sub_dirs: Vec<[f32; 3]> = match f.prism {
                    Some(pr) => {
                        let n = (pr.facets as usize)
                            .min(alloc_slots.max(1))
                            .min(MAX_LIGHTS - lights.len())
                            .max(1);
                        if n < 2 {
                            vec![dir]
                        } else {
                            prism_facet_dirs(dir, right0, up0, pr, n)
                        }
                    }
                    None => vec![dir],
                };
                let n_sub = sub_dirs.len();
                let prism_radius = f.prism.filter(|_| n_sub > 1).map_or(0.0, |p| p.radius_deg);
                let shadow_layer = if shadow_alloc > 0 && shadow_vps.len() < MAX_SHADOW_LIGHTS {
                    let sl = shadow_vps.len() as i32;
                    let max_fov_deg = (f.beam_angle_deg * f.beam_ratio.clamp(1.0, 4.0) * 1.12
                        + 2.0 * prism_radius)
                        .clamp(12.0, 145.0);
                    shadow_vps.push(spot_light_view_proj(
                        beam_origin,
                        dir,
                        up0,
                        max_fov_deg.to_radians(),
                        0.25,
                        45.0,
                    ));
                    fixture_shadow_slots[fi] = (sl, 1);
                    sl as f32
                } else {
                    -1.0
                };
                let cyc_flag = if f.shape == viz_core::FixtureShape::Cyc { 1.0 } else { 0.0 };
                for sub_dir in sub_dirs {
                    // Re-orthogonalise the gobo "right" axis against the facet direction.
                    let proj = dot3(right, sub_dir);
                    let sub_right = normalize3([
                        right[0] - sub_dir[0] * proj,
                        right[1] - sub_dir[1] * proj,
                        right[2] - sub_dir[2] * proj,
                    ]);
                    lights.push(SpotLightGpu {
                        pos_intensity: [
                            beam_origin[0],
                            beam_origin[1],
                            beam_origin[2],
                            f.intensity * f.strobe_boost.max(1.0) * f.photometric_gain / n_sub as f32,
                        ],
                        dir_cos_outer: [sub_dir[0], sub_dir[1], sub_dir[2], outer],
                        color_cos_inner: [f.color[0], f.color[1], f.color[2], inner],
                        right_gobo: [sub_right[0], sub_right[1], sub_right[2], gobo_layer1],
                        rot_blur: [rc1, rs1, f.gobo_blur_lod, f.beam_ratio.clamp(1.0, 4.0)],
                        gobo2_rot_layer: [rc2, rs2, gobo_layer2, cyc_flag],
                        shadow_meta: [shadow_layer, f.center_hole[0], f.center_hole[1], tan_gate],
                    });
                    let mut planes = f.shutters.half_planes();
                    let s_soft = f.shutter_softness.clamp(0.0, 1.0);
                    if s_soft > 0.0 {
                        for p in &mut planes {
                            if p[3] > 0.5 {
                                p[3] = 1.0 + s_soft;
                            }
                        }
                    }
                    shutters.push(ShutterGpu { planes });
                }
            }
        }
        let light_count = lights.len() as f32;
        if !lights.is_empty() {
            queue.write_buffer(&res.lights_buf, 0, bytemuck::cast_slice(&lights));
            queue.write_buffer(&res.shutters_buf, 0, bytemuck::cast_slice(&shutters));
        }
        if !shadow_vps.is_empty() {
            queue.write_buffer(&res.shadow_vps_buf, 0, bytemuck::cast_slice(&shadow_vps));
        }

        let sc = parse_hex_color(&self.scene.stage.color);
        let eye = self.scene.camera.eye();
        let stage_w = if self.scene.stage.enabled {
            self.scene.stage.width.max(0.0)
        } else {
            0.0
        };
        let stage_d = if self.scene.stage.enabled {
            self.scene.stage.depth.max(0.0)
        } else {
            0.0
        };
        let uni = SceneUniform {
            view_proj: vp,
            stage_size_grid: [
                stage_w,
                stage_d,
                self.scene.stage.grid_spacing,
                self.scene.stage.fog_density,
            ],
            stage_color_count: [sc[0], sc[1], sc[2], light_count],
            cam_eye: [eye[0], eye[1], eye[2], 0.0],
        };
        queue.write_buffer(&res.uniform_buf, 0, bytemuck::bytes_of(&uni));

        let scenery_key = (
            Arc::as_ptr(&self.scene.scenery) as usize,
            self.scene.scenery.len(),
        );
        if scenery_key != res.last_scenery_key {
            res.last_scenery_key = scenery_key;
            res.scenery_batches.clear();
            res.scenery_mat_bg = None;
            let max_buf = device.limits().max_buffer_size;
            let mut materials: Vec<SceneryMaterialGpu> = Vec::new();
            let mut ordered: Vec<&viz_core::SceneryMesh> =
                self.scene.scenery.iter().collect();
            ordered.sort_by_key(|m| {
                m.material
                    .as_ref()
                    .is_some_and(|mat| mat.transparent || mat.opacity < 0.999)
            });
            for mesh in ordered {
                if mesh.vertices.is_empty() || mesh.indices.len() < 3 {
                    continue;
                }
                let is_opaque = !mesh
                    .material
                    .as_ref()
                    .is_some_and(|mat| mat.transparent || mat.opacity < 0.99);
                let (color, emissive, pbr) = match &mesh.material {
                    Some(mat) => (
                        [mat.base_color[0], mat.base_color[1], mat.base_color[2], 1.0],
                        [mat.emissive[0], mat.emissive[1], mat.emissive[2], 0.0],
                        [mat.metallic, mat.roughness, mat.opacity, 0.0],
                    ),
                    None => (
                        [mesh.color[0], mesh.color[1], mesh.color[2], 1.0],
                        [0.0, 0.0, 0.0, 0.0],
                        [0.0, 0.5, 1.0, 0.0],
                    ),
                };
                let vert_limit = mesh.vertices.len();
                let mut valid_indices: Vec<u32> = Vec::with_capacity(mesh.indices.len());
                for tri in mesh.indices.chunks_exact(3) {
                    if (tri[0] as usize) < vert_limit
                        && (tri[1] as usize) < vert_limit
                        && (tri[2] as usize) < vert_limit
                    {
                        valid_indices.extend_from_slice(tri);
                    }
                }
                if valid_indices.is_empty() {
                    continue;
                }
                let mat_idx = materials.len() as u32;
                materials.push(SceneryMaterialGpu {
                    color,
                    emissive,
                    pbr,
                });

                let verts: Vec<SceneryVertex> = mesh
                    .vertices
                    .iter()
                    .enumerate()
                    .map(|(i, &pos)| SceneryVertex {
                        pos,
                        normal: mesh.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]),
                    })
                    .collect();

                let vbytes = bytemuck::cast_slice(&verts);
                let ibytes = bytemuck::cast_slice(&valid_indices);
                if (vbytes.len() as u64) <= max_buf && (ibytes.len() as u64) <= max_buf {
                    let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("viz_scenery_vbuf"),
                        size: vbytes.len() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    queue.write_buffer(&vbuf, 0, vbytes);
                    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("viz_scenery_ibuf"),
                        size: ibytes.len() as u64,
                        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    queue.write_buffer(&ibuf, 0, ibytes);
                    res.scenery_batches.push(SceneryDrawBatch {
                        vbuf,
                        ibuf,
                        index_count: valid_indices.len() as u32,
                        material_index: mat_idx,
                        opaque: is_opaque,
                    });
                } else {
                    // Fallback for a single giant mesh exceeding max_buffer_size: split into
                    // safe indexed chunks so create_buffer never panics.
                    let chunk_verts = max_vertices_per_buffer_chunk(
                        max_buf,
                        std::mem::size_of::<SceneryVertex>(),
                        3,
                    );
                    for idx_chunk in valid_indices.chunks(chunk_verts) {
                        let sub_verts: Vec<SceneryVertex> = idx_chunk
                            .iter()
                            .map(|&idx| verts[idx as usize])
                            .collect();
                        let sub_indices: Vec<u32> = (0..sub_verts.len() as u32).collect();
                        let svb = bytemuck::cast_slice(&sub_verts);
                        let sib = bytemuck::cast_slice(&sub_indices);
                        let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("viz_scenery_vbuf"),
                            size: svb.len() as u64,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        queue.write_buffer(&vbuf, 0, svb);
                        let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("viz_scenery_ibuf"),
                            size: sib.len() as u64,
                            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        queue.write_buffer(&ibuf, 0, sib);
                        res.scenery_batches.push(SceneryDrawBatch {
                            vbuf,
                            ibuf,
                            index_count: sub_indices.len() as u32,
                            material_index: mat_idx,
                            opaque: is_opaque,
                        });
                    }
                }
            }
            if !materials.is_empty() {
                let mbytes = bytemuck::cast_slice(&materials);
                let mbuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_scenery_mat_buf"),
                    size: mbytes.len() as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&mbuf, 0, mbytes);
                res.scenery_mat_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("viz_scenery_mat_bg"),
                    layout: &res.scenery_mat_bgl,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: mbuf.as_entire_binding(),
                    }],
                }));
            }
        }

        let stage_casts_shadow = self.scene.stage.enabled && stage_w > 0.0 && stage_d > 0.0;
        let stage_shadow_key = (
            stage_casts_shadow,
            stage_w.to_bits(),
            stage_d.to_bits(),
        );
        if res.shadow_stage_key != stage_shadow_key {
            res.shadow_stage_key = stage_shadow_key;
            res.shadow_hashes = [0; MAX_SHADOW_LIGHTS];
            if stage_casts_shadow {
                let hw = stage_w * 0.5;
                let hd = stage_d * 0.5;
                // Offset by -0.01 m below z = 0 so the visible floor never self-shadows at grazing angles
                let z = -0.01;
                let n = [0.0, 0.0, 1.0];
                let quad = [
                    SceneryVertex { pos: [-hw, -hd, z], normal: n },
                    SceneryVertex { pos: [hw, -hd, z], normal: n },
                    SceneryVertex { pos: [hw, hd, z], normal: n },
                    SceneryVertex { pos: [-hw, hd, z], normal: n },
                ];
                queue.write_buffer(&res.stage_shadow_vbuf, 0, bytemuck::cast_slice(&quad));
            }
        }

        let has_opaque_scenery =
            self.scene.show_scenery && res.scenery_batches.iter().any(|b| b.opaque);
        let target_shadow_res = self.scene.shadow_quality.resolution();
        let shadows_active =
            target_shadow_res > 0 && (has_opaque_scenery || stage_casts_shadow) && !shadow_vps.is_empty();
        if shadows_active {
            res.ensure_shadow_res(device, target_shadow_res);
            if res.shadow_scenery_key != scenery_key {
                res.shadow_scenery_key = scenery_key;
                res.shadow_hashes = [0; MAX_SHADOW_LIGHTS];
            }
            for (i, mat) in shadow_vps.iter().enumerate() {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for col in mat {
                    for &v in col {
                        std::hash::Hash::hash(&v.to_bits(), &mut h);
                    }
                }
                let mat_hash = std::hash::Hasher::finish(&h).max(1);
                if res.shadow_hashes[i] == mat_hash {
                    continue;
                }
                res.shadow_hashes[i] = mat_hash;
                let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viz_shadow_pass"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &res.shadow_layer_views[i],
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                spass.set_pipeline(&res.shadow_pipeline);
                spass.set_bind_group(0, &res.shadow_bg, &[]);
                let inst = i as u32;
                if stage_casts_shadow {
                    spass.set_vertex_buffer(0, res.stage_shadow_vbuf.slice(..));
                    spass.set_index_buffer(res.stage_shadow_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    spass.draw_indexed(0..6, 0, inst..inst + 1);
                }
                if self.scene.show_scenery {
                    for batch in &res.scenery_batches {
                        if !batch.opaque {
                            continue;
                        }
                        spass.set_vertex_buffer(0, batch.vbuf.slice(..));
                        spass.set_index_buffer(batch.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        spass.draw_indexed(0..batch.index_count, 0, inst..inst + 1);
                    }
                }
            }
        }
        let uni_with_shadows = SceneUniform {
            view_proj: vp,
            stage_size_grid: [
                stage_w,
                stage_d,
                self.scene.stage.grid_spacing,
                self.scene.stage.fog_density,
            ],
            stage_color_count: [sc[0], sc[1], sc[2], light_count],
            cam_eye: [
                eye[0],
                eye[1],
                eye[2],
                if shadows_active { 1.0 } else { 0.0 },
            ],
        };
        queue.write_buffer(&res.uniform_buf, 0, bytemuck::bytes_of(&uni_with_shadows));

        let (proc_indices, inst_batches) = build_fixture_instances(
            &self.scene.fixtures,
            &self.scene.fixture_models,
            self.scene.model_quality,
            self.scene.selected_channel,
        );

        // Upload static GPU buffers for any newly loaded GDTF models (once per model)
        for (model_key, model_arc) in self.scene.fixture_models.iter() {
            let ptr = Arc::as_ptr(model_arc) as usize;
            let up_to_date = res
                .gpu_models
                .get(model_key)
                .is_some_and(|(cached_ptr, _)| *cached_ptr == ptr);
            if up_to_date {
                continue;
            }
            let mut gpu_parts = Vec::with_capacity(model_arc.parts.len());
            for part in &model_arc.parts {
                let s_verts: Vec<StaticMeshVertex> = part
                    .vertices
                    .iter()
                    .enumerate()
                    .map(|(i, &pos)| StaticMeshVertex {
                        pos,
                        normal: part.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]),
                    })
                    .collect();
                let v_bytes = bytemuck::cast_slice(&s_verts);
                let i_bytes = bytemuck::cast_slice(&part.indices);
                let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_gdtf_part_vbuf"),
                    size: (v_bytes.len().max(24)) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_gdtf_part_ibuf"),
                    size: (i_bytes.len().max(12)) as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                if !v_bytes.is_empty() {
                    queue.write_buffer(&vbuf, 0, v_bytes);
                }
                if !i_bytes.is_empty() {
                    queue.write_buffer(&ibuf, 0, i_bytes);
                }
                gpu_parts.push(GpuPartBuffer {
                    vbuf,
                    ibuf,
                    index_count: part.indices.len() as u32,
                });
            }
            res.gpu_models.insert(model_key.clone(), (ptr, gpu_parts));
        }

        // Pack all per-frame GDTF instances into one contiguous GPU instance buffer
        res.instanced_draws.clear();
        let mut all_instances: Vec<FixtureInstance> = Vec::new();
        for ((model_key, part_idx), list) in inst_batches {
            if list.is_empty() {
                continue;
            }
            let start = all_instances.len() as u32;
            all_instances.extend_from_slice(&list);
            let end = all_instances.len() as u32;
            res.instanced_draws.push((model_key, part_idx, start..end));
        }
        if !all_instances.is_empty() {
            let bytes = bytemuck::cast_slice(&all_instances);
            let need_realloc = res
                .instance_buf
                .as_ref()
                .is_none_or(|b| b.size() < bytes.len() as u64);
            if need_realloc {
                res.instance_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_fixture_instance_buf"),
                    size: (bytes.len().max(1024) * 2) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let Some(buf) = &res.instance_buf {
                queue.write_buffer(buf, 0, bytes);
            }
        }

        let mut verts = build_fixtures_mesh_subset(
            &self.scene.fixtures,
            &proc_indices,
            self.scene.selected_channel,
        );
        append_pipes_mesh(&mut verts, &self.scene.pipes);
        res.fixture_vcount = verts.len() as u32;
        if !verts.is_empty() {
            let bytes = bytemuck::cast_slice(&verts);
            let need_realloc = res
                .fixture_vbuf
                .as_ref()
                .is_none_or(|b| b.size() < bytes.len() as u64);
            if need_realloc {
                res.fixture_vbuf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_fixture_vbuf"),
                    size: (bytes.len().max(1024) * 2) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let Some(buf) = &res.fixture_vbuf {
                queue.write_buffer(buf, 0, bytes);
            }
        }

        let stage_bounds = if stage_casts_shadow {
            Some([stage_w, stage_d])
        } else {
            None
        };
        let beam_verts = if self.scene.volumetric_quality == VolumetricQuality::Simple {
            build_beams_mesh(
                &self.scene.fixtures,
                self.scene.stage.fog_density,
                stage_bounds,
                &self.scene.fixture_models,
                self.scene.model_quality,
                |g| res.resolve_gobo_layer(g),
                |fi, sub| {
                    let (base, cnt) = fixture_shadow_slots.get(fi).copied().unwrap_or((-1, 0));
                    if base < 0 || cnt == 0 {
                        -1
                    } else {
                        let mapped = (sub * cnt) / 4;
                        base + mapped.min(cnt - 1) as i32
                    }
                },
            )
        } else {
            Vec::new()
        };
        res.beam_vcount = beam_verts.len() as u32;
        if !beam_verts.is_empty() {
            let bytes = bytemuck::cast_slice(&beam_verts);
            let need_realloc = res
                .beam_vbuf
                .as_ref()
                .is_none_or(|b| b.size() < bytes.len() as u64);
            if need_realloc {
                res.beam_vbuf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viz_beam_vbuf"),
                    size: (bytes.len().max(1024) * 2) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let Some(buf) = &res.beam_vbuf {
                queue.write_buffer(buf, 0, bytes);
            }
        }

        if let (Some(color_view), Some(depth_view)) = (&res.color_view, &res.depth_view) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viz_3d_offscreen_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0018,
                            g: 0.0020,
                            b: 0.0030,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if self.scene.stage.enabled {
                pass.set_pipeline(&res.floor_pipeline);
                pass.set_bind_group(0, &res.floor_bind_group, &[]);
                pass.draw(0..6, 0..1);
            }

            if self.scene.show_scenery && !res.scenery_batches.is_empty() {
                if let Some(mat_bg) = &res.scenery_mat_bg {
                    pass.set_pipeline(&res.scenery_pipeline);
                    pass.set_bind_group(0, &res.floor_bind_group, &[]);
                    pass.set_bind_group(1, mat_bg, &[]);
                    for batch in &res.scenery_batches {
                        pass.set_vertex_buffer(0, batch.vbuf.slice(..));
                        pass.set_index_buffer(batch.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(
                            0..batch.index_count,
                            0,
                            batch.material_index..batch.material_index + 1,
                        );
                    }
                }
            }

            if res.fixture_vcount > 0 {
                if let Some(vbuf) = &res.fixture_vbuf {
                    pass.set_pipeline(&res.fixture_pipeline);
                    pass.set_bind_group(0, &res.fixture_bind_group, &[]);
                    pass.set_vertex_buffer(0, vbuf.slice(..));
                    pass.draw(0..res.fixture_vcount, 0..1);
                }
            }

            if !res.instanced_draws.is_empty() {
                if let Some(ibuf_inst) = &res.instance_buf {
                    pass.set_pipeline(&res.instanced_fixture_pipeline);
                    pass.set_bind_group(0, &res.fixture_bind_group, &[]);
                    pass.set_vertex_buffer(1, ibuf_inst.slice(..));
                    for (model_key, part_idx, inst_range) in &res.instanced_draws {
                        if let Some((_, parts)) = res.gpu_models.get(model_key) {
                            if let Some(gpu_part) = parts.get(*part_idx) {
                                if gpu_part.index_count > 0 {
                                    pass.set_vertex_buffer(0, gpu_part.vbuf.slice(..));
                                    pass.set_index_buffer(
                                        gpu_part.ibuf.slice(..),
                                        wgpu::IndexFormat::Uint32,
                                    );
                                    pass.draw_indexed(
                                        0..gpu_part.index_count,
                                        0,
                                        inst_range.clone(),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            if !self.scene.planar_quads.is_empty() {
                pass.set_pipeline(&res.planar_quad_pipeline);
                for pq in &self.scene.planar_quads {
                    if let Some(slot) = res.planar_quad_slots.get(&pq.slot_id) {
                        pass.set_bind_group(0, &slot.bg, &[]);
                        pass.set_vertex_buffer(0, slot.vbuf.slice(..));
                        pass.draw(0..6, 0..1);
                    }
                }
            }

            if !self.scene.planar_lines.is_empty() {
                pass.set_pipeline(&res.planar_lines_pipeline);
                for pl in &self.scene.planar_lines {
                    if let Some(slot) = res.planar_line_slots.get(&pl.slot_id) {
                        if slot.vbufs.is_empty() {
                            continue;
                        }
                        pass.set_bind_group(0, &slot.bg, &[]);
                        for (vbuf, vcount) in &slot.vbufs {
                            pass.set_vertex_buffer(0, vbuf.slice(..));
                            pass.draw(0..*vcount, 0..1);
                        }
                    }
                }
            }

            if self.scene.volumetric_quality == VolumetricQuality::Simple && res.beam_vcount > 0 {
                if let Some(vbuf) = &res.beam_vbuf {
                    pass.set_pipeline(&res.beam_pipeline);
                    pass.set_bind_group(0, &res.beam_bind_group, &[]);
                    pass.set_vertex_buffer(0, vbuf.slice(..));
                    pass.draw(0..res.beam_vcount, 0..1);
                }
            }
        }

        // Ray-marched volumetric fog & god rays pass (Medium / High), composited into color_hdr
        if self.scene.volumetric_quality.is_raymarched()
            && !lights.is_empty()
            && self.scene.stage.fog_density > 0.002
        {
            res.ensure_vol_target(device, self.scene.volumetric_quality);
            if let (Some(vol_view), Some(vol_bg), Some(upsample_bg), Some(color_view)) = (
                &res.vol_view,
                &res.vol_bind_group,
                &res.vol_upsample_bg,
                &res.color_view,
            ) {
                let inv_vp = mat4_invert(vp).unwrap_or([
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ]);
                let vol_uni = VolUniform {
                    inv_view_proj: inv_vp,
                    cam_eye_fog: [eye[0], eye[1], eye[2], self.scene.stage.fog_density],
                    params: [
                        self.scene.volumetric_quality.steps() as f32,
                        if shadows_active { 1.0 } else { 0.0 },
                        res.vol_size[0] as f32,
                        res.vol_size[1] as f32,
                    ],
                };
                queue.write_buffer(&res.vol_buf, 0, bytemuck::bytes_of(&vol_uni));

                // 3a. Ray-march bounding cones (back-faces) into low-res vol_view
                {
                    let mut vpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("viz_vol_raymarch_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: vol_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    vpass.set_pipeline(&res.vol_pipeline);
                    vpass.set_bind_group(0, &res.floor_bind_group, &[]);
                    vpass.set_bind_group(1, vol_bg, &[]);
                    vpass.set_vertex_buffer(0, res.unit_cone_vbuf.slice(..));
                    vpass.set_index_buffer(res.unit_cone_ibuf.slice(..), wgpu::IndexFormat::Uint16);
                    vpass.draw_indexed(0..res.unit_cone_icount, 0, 0..lights.len() as u32);
                }

                // 3b. Depth-aware bilateral upsample onto color_hdr (additive, before Bloom)
                {
                    let mut upass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("viz_vol_upsample_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: color_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    upass.set_pipeline(&res.vol_upsample_pipeline);
                    upass.set_bind_group(0, upsample_bg, &[]);
                    upass.draw(0..6, 0..1);
                }
            }
        }

        let bloom_intensity = self.scene.bloom_intensity.clamp(0.0, 1.5);
        let post_uni = PostUniform {
            exposure: self.scene.exposure.clamp(0.1, 4.0),
            bloom_intensity,
            bloom_threshold: 1.25,
            encode_srgb: if res.target_format.is_srgb() { 0.0 } else { 1.0 },
        };
        queue.write_buffer(&res.post_buf, 0, bytemuck::bytes_of(&post_uni));

        if bloom_intensity > 0.001
            && res.bloom_views.len() == BLOOM_MIP_COUNT
            && res.bloom_mip_bgs.len() == BLOOM_MIP_COUNT
        {
            if let Some(prefilter_bg) = &res.bloom_prefilter_bg {
                // 1. Prefilter color_hdr -> bloom mip 0 (1/2 res)
                let mut bp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viz_bloom_prefilter_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &res.bloom_views[0],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                bp.set_pipeline(&res.bloom_prefilter_pipeline);
                bp.set_bind_group(0, prefilter_bg, &[]);
                bp.draw(0..6, 0..1);
            }
            // 2. Downsample pyramid: mip 0 -> 1 -> 2 -> 3
            for i in 1..BLOOM_MIP_COUNT {
                let mut bp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viz_bloom_down_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &res.bloom_views[i],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                bp.set_pipeline(&res.bloom_down_pipeline);
                bp.set_bind_group(0, &res.bloom_mip_bgs[i - 1], &[]);
                bp.draw(0..6, 0..1);
            }
            // 3. Additive tent upsample: mip 3 -> 2 -> 1 -> 0
            for i in (1..BLOOM_MIP_COUNT).rev() {
                let mut bp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viz_bloom_up_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &res.bloom_views[i - 1],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                bp.set_pipeline(&res.bloom_up_pipeline);
                bp.set_bind_group(0, &res.bloom_mip_bgs[i], &[]);
                bp.draw(0..6, 0..1);
            }
        }

        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<GpuResources>() else {
            return;
        };
        let Some(bg) = &res.blit_bind_group else {
            return;
        };
        render_pass.set_pipeline(&res.blit_pipeline);
        render_pass.set_bind_group(0, bg, &[]);
        render_pass.draw(0..6, 0..1);
    }
}

/// Enregistre le format de swapchain d'eframe dans les ressources wgpu du callback.
pub fn init_wgpu(render_state: &egui_wgpu::RenderState) {
    render_state
        .renderer
        .write()
        .callback_resources
        .insert(render_state.target_format);
}

/// Maximum number of vertices per GPU vertex buffer chunk, aligned to `verts_per_primitive`
/// and capped at both `max_buffer_size` and 64 MiB to keep individual VRAM allocations nimble.
pub(crate) fn max_vertices_per_buffer_chunk(
    max_buffer_size: u64,
    vertex_stride: usize,
    verts_per_primitive: usize,
) -> usize {
    const TARGET_CHUNK_BYTES: u64 = 64 * 1024 * 1024;
    let prim_bytes = (vertex_stride.max(1) * verts_per_primitive.max(1)) as u64;
    let budget = max_buffer_size.min(TARGET_CHUNK_BYTES).max(prim_bytes);
    let max_prims = (budget / prim_bytes).max(1) as usize;
    max_prims * verts_per_primitive.max(1)
}

/// Select lit fixtures (intensity > 0.005) fitting within `max_slots` GPU light slots.
///
/// Filters lit fixtures across the ENTIRE patch first (so fixture #65 lights up when #0..#63 are off).
/// Only ranks by photometric contribution when lit slots exceed `max_slots`, then re-sorts the
/// chosen fixtures by original patch index so `shadow_hashes[slot]` remains stable during DMX fades.
/// LED bars gracefully degrade symmetrically (4 -> 2 -> 1 slots) instead of clipping one side.
/// Directions of `n` prism facets on a ring of `pr.radius_deg` around `dir`.
pub(crate) fn prism_facet_dirs(
    dir: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    pr: crate::dmx_eval::PrismState,
    n: usize,
) -> Vec<[f32; 3]> {
    let (sr, cr) = pr.radius_deg.clamp(0.0, 60.0).to_radians().sin_cos();
    (0..n)
        .map(|k| {
            let phi = pr.rot_rad + std::f32::consts::TAU * k as f32 / n as f32;
            let (sp, cp) = phi.sin_cos();
            normalize3([
                dir[0] * cr + (right[0] * cp + up[0] * sp) * sr,
                dir[1] * cr + (right[1] * cp + up[1] * sp) * sr,
                dir[2] * cr + (right[2] * cp + up[2] * sp) * sr,
            ])
        })
        .collect()
}

pub(crate) fn select_active_light_fixtures(
    fixtures: &[ResolvedFixture],
    max_slots: usize,
) -> Vec<(usize, usize)> {
    if max_slots == 0 {
        return Vec::new();
    }
    let mut candidates: Vec<(usize, usize, f32)> = Vec::new();
    let mut total_desired = 0usize;
    for (fi, f) in fixtures.iter().enumerate() {
        if f.intensity <= 0.005 {
            continue;
        }
        let desired = if f.shape == viz_core::FixtureShape::LedBar {
            4
        } else if let Some(pr) = f.prism {
            pr.facets as usize
        } else {
            1
        };
        let luma = (0.299 * f.color[0] + 0.587 * f.color[1] + 0.114 * f.color[2]).max(0.15);
        let score = f.intensity * f.photometric_gain.max(0.01) * luma;
        total_desired += desired;
        candidates.push((fi, desired, score));
    }
    if total_desired <= max_slots {
        return candidates
            .into_iter()
            .map(|(fi, desired, _)| (fi, desired))
            .collect();
    }

    candidates.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let mut chosen: Vec<(usize, usize)> = Vec::new();
    let mut used = 0usize;
    for (fi, desired, _) in candidates {
        let rem = max_slots.saturating_sub(used);
        if rem == 0 {
            break;
        }
        let alloc = if desired == 4 {
            if rem >= 4 {
                4
            } else if rem >= 2 {
                2
            } else {
                1
            }
        } else {
            1
        };
        chosen.push((fi, alloc));
        used += alloc;
    }
    chosen.sort_by_key(|&(fi, _)| fi);
    chosen
}

/// Allocate up to `max_shadow_slots` shadow map layers among `selected_lights`.
///
/// Returns a parallel `Vec<usize>` (same order as `selected_lights`, which is already sorted by
/// fixture index `fi`) so assigned shadow layer indices stay stable during DMX fades.
/// When total active light slots exceed `max_shadow_slots`, LED bars cap at 2 symmetric shadow
/// maps (saving layers for spots) and fixtures are prioritized by photometric contribution.
pub(crate) fn select_shadow_allocations(
    fixtures: &[ResolvedFixture],
    selected_lights: &[(usize, usize)],
    max_shadow_slots: usize,
) -> Vec<usize> {
    let mut allocs = vec![0usize; selected_lights.len()];
    if max_shadow_slots == 0 || selected_lights.is_empty() {
        return allocs;
    }

    let total_light_slots: usize = selected_lights.iter().map(|&(_, s)| s).sum();
    if total_light_slots <= max_shadow_slots {
        for (dst, &(_, s)) in allocs.iter_mut().zip(selected_lights.iter()) {
            *dst = s;
        }
        return allocs;
    }

    // Overflow: cap LED bars at 2 symmetric shadow maps first to free layers for spotlights.
    let mut desired: Vec<(usize, usize, f32)> = Vec::with_capacity(selected_lights.len());
    let mut total_capped = 0usize;
    for (idx, &(fi, light_slots)) in selected_lights.iter().enumerate() {
        let f = &fixtures[fi];
        let want = if f.shape == viz_core::FixtureShape::LedBar {
            light_slots.min(2)
        } else {
            light_slots.min(1)
        };
        let luma = (0.299 * f.color[0] + 0.587 * f.color[1] + 0.114 * f.color[2]).max(0.15);
        let score = f.intensity * f.photometric_gain.max(0.01) * luma;
        total_capped += want;
        desired.push((idx, want, score));
    }
    if total_capped <= max_shadow_slots {
        for (idx, want, _) in desired {
            allocs[idx] = want;
        }
        return allocs;
    }

    desired.sort_by(|a, b| {
        b.2.total_cmp(&a.2)
            .then_with(|| selected_lights[a.0].0.cmp(&selected_lights[b.0].0))
    });
    let mut used = 0usize;
    for (idx, want, _) in desired {
        let rem = max_shadow_slots.saturating_sub(used);
        if rem == 0 {
            break;
        }
        let give = want.min(rem);
        allocs[idx] = give;
        used += give;
    }
    allocs
}

/// Build the `egui::PaintCallback` to display the 3D scene in `rect`.
pub fn paint_callback(rect: egui::Rect, scene: RenderScene) -> egui::PaintCallback {
    egui_wgpu::Callback::new_paint_callback(rect, StageCallback { scene })
}

#[cfg(test)]
mod tests {
    #[test]
    fn prism_facets_are_equidistant_and_symmetric_around_axis() {
        use crate::dmx_eval::PrismState;
        let dir = [0.0, 0.0, -1.0];
        let (right, up) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let pr = PrismState { facets: 4, radius_deg: 10.0, rot_rad: 0.0 };
        let d = prism_facet_dirs(dir, right, up, pr, 4);
        assert_eq!(d.len(), 4);
        let mut sum = [0.0f32; 3];
        for v in &d {
            let ang = dot3(*v, dir).clamp(-1.0, 1.0).acos().to_degrees();
            assert!((ang - 10.0).abs() < 1e-3);
            for i in 0..3 {
                sum[i] += v[i];
            }
        }
        // Ring is symmetric: lateral components cancel.
        assert!(sum[0].abs() < 1e-4 && sum[1].abs() < 1e-4);
    }

    use super::*;

    #[test]
    fn buffer_chunk_size_stays_under_limit_and_aligned() {
        let stride = std::mem::size_of::<SceneryVertex>();
        assert_eq!(stride, 24);
        assert_eq!(std::mem::size_of::<SceneryMaterialGpu>(), 48);
        // Default wgpu 256 MiB limit -> 64 MiB chunks aligned on triangles (3 verts = 72 B)
        let verts = max_vertices_per_buffer_chunk(268_435_456, stride, 3);
        assert_eq!(verts % 3, 0);
        assert!((verts * stride) as u64 <= 64 * 1024 * 1024);
        assert!((verts * stride) as u64 <= 268_435_456);
        // 912_387 triangles (~62.6 MiB even unindexed) now fits in a single 64 MiB chunk;
        // 2_000_000 triangles (~137 MiB) splits into 3 chunks under 64 MiB.
        assert_eq!((912_387usize * 3).div_ceil(verts), 1);
        assert_eq!((2_000_000usize * 3).div_ceil(verts), 3);

        // Smaller device limit (e.g., 16 MiB) is respected for LineList (2 verts)
        let line_stride = std::mem::size_of::<plan_lines::PlanLineVertex>();
        let line_verts = max_vertices_per_buffer_chunk(16 * 1024 * 1024, line_stride, 2);
        assert_eq!(line_verts % 2, 0);
        assert!((line_verts * line_stride) as u64 <= 16 * 1024 * 1024);
    }

    #[test]
    fn select_active_lights_filters_before_limit_ranks_by_contribution_and_keeps_stable_order() {
        let mk = |idx: usize, intensity: f32, shape: viz_core::FixtureShape| ResolvedFixture {
            id: format!("f{idx}"),
            channel_id: Some(idx as u32 + 1),
            name: format!("Fix {idx}"),
            shape,
            physical_scale: (1.0, 1.0),
            fog_output: 0.0,
            luminous_flux: 10000.0,
            photometric_gain: 1.0,
            fixture_type: viz_core::FixtureType::Generic,
            gdtf: None,
            position: [0.0, 0.0, 5.0],
            focus_point: [0.0, 0.0, 0.0],
            orientation: viz_core::Orientation::default(),
            direction: [0.0, 0.0, -1.0],
            pan_deg: 0.0,
            tilt_deg: 0.0,
            intensity,
            strobe_boost: 1.0,
            color: [1.0, 1.0, 1.0],
            beam_angle_deg: 25.0,
            gate_angle_deg: 25.0,
            beam_inner_ratio: 0.4,
            center_hole: [0.0, 0.0],
            beam_ratio: 1.0,
            beam_rotation_deg: 0.0,
            shutters: viz_core::Shutters::default(),
            soft_shutters: false,
            shutter_softness: 0.0,
            gobos: Default::default(),
            gobo_blur_lod: 0.0,
            prism: None,
        };

        assert_eq!(std::mem::size_of::<SpotLightGpu>(), 112);

        // Case 1: first 128 fixtures are off, 129th (index 128) is lit -> MUST be selected
        let mut fixtures: Vec<ResolvedFixture> = (0..MAX_LIGHTS)
            .map(|i| mk(i, 0.0, viz_core::FixtureShape::Profile))
            .collect();
        fixtures.push(mk(MAX_LIGHTS, 0.85, viz_core::FixtureShape::Profile));
        let sel = select_active_light_fixtures(&fixtures, MAX_LIGHTS);
        assert_eq!(sel, vec![(MAX_LIGHTS, 1)]);

        // Case 2: 140 lit fixtures -> top 128 by contribution chosen, returned in stable index order
        let mut crowded: Vec<ResolvedFixture> = (0..140)
            .map(|i| {
                // Make indices 0..12 dim (0.1), indices 12..140 bright (0.5..1.0)
                let inten = if i < 12 { 0.1 } else { 0.5 + (i as f32) * 0.003 };
                mk(i, inten, viz_core::FixtureShape::Profile)
            })
            .collect();
        let sel2 = select_active_light_fixtures(&crowded, MAX_LIGHTS);
        assert_eq!(sel2.len(), MAX_LIGHTS);
        assert_eq!(sel2[0].0, 12);
        assert_eq!(sel2.last().unwrap().0, 139);
        assert!(sel2.windows(2).all(|w| w[0].0 < w[1].0));

        // Case 3: LedBar degrades symmetrically (2 slots) when only 2 light slots remain
        crowded.clear();
        for i in 0..(MAX_LIGHTS - 2) {
            crowded.push(mk(i, 1.0, viz_core::FixtureShape::Profile));
        }
        crowded.push(mk(MAX_LIGHTS - 2, 0.5, viz_core::FixtureShape::LedBar));
        let sel3 = select_active_light_fixtures(&crowded, MAX_LIGHTS);
        let total_slots: usize = sel3.iter().map(|&(_, s)| s).sum();
        assert_eq!(total_slots, MAX_LIGHTS);
        assert_eq!(sel3.last(), Some(&(MAX_LIGHTS - 2, 2)));

        // Case 4: 100 lit fixtures -> all 100 illuminate, top 64 get shadow maps (LedBar capped at 2)
        let mut mixed: Vec<ResolvedFixture> = (0..96)
            .map(|i| {
                let inten = if i < 36 { 0.2 } else { 0.8 + (i as f32) * 0.001 };
                mk(i, inten, viz_core::FixtureShape::Profile)
            })
            .collect();
        // Add 2 bright LED bars (4 light slots each -> 104 total light slots <= 128, > 64 shadows)
        mixed.push(mk(96, 1.0, viz_core::FixtureShape::LedBar));
        mixed.push(mk(97, 1.0, viz_core::FixtureShape::LedBar));
        let sel4 = select_active_light_fixtures(&mixed, MAX_LIGHTS);
        assert_eq!(sel4.len(), 98);
        let shadows = select_shadow_allocations(&mixed, &sel4, MAX_SHADOW_LIGHTS);
        let total_shadows: usize = shadows.iter().sum();
        assert_eq!(total_shadows, MAX_SHADOW_LIGHTS);
        // Both bright LED bars get capped at 2 shadow layers each (instead of 4), freeing 4 for spots
        assert_eq!(shadows[96], 2);
        assert_eq!(shadows[97], 2);
        // The 60 brightest profiles (indices 36..96) get 1 shadow layer; dim 0..36 get 0
        assert_eq!(shadows[0..36].iter().sum::<usize>(), 0);
        assert_eq!(shadows[36..96].iter().sum::<usize>(), 60);
    }

    #[test]
    fn hdr_post_uniform_bloom_pyramid_and_aces_filmic_invariants() {
        assert_eq!(std::mem::size_of::<PostUniform>(), 16);

        // 1080p bloom pyramid halves cleanly across 4 mips
        assert_eq!(
            bloom_mip_sizes(1920, 1080),
            [[960, 540], [480, 270], [240, 135], [120, 67]]
        );
        // Tiny viewports never produce 0-sized textures
        assert_eq!(bloom_mip_sizes(1, 1), [[1, 1], [1, 1], [1, 1], [1, 1]]);
        assert_eq!(bloom_mip_sizes(3, 5), [[1, 2], [1, 1], [1, 1], [1, 1]]);

        // ACES Filmic: 0 -> 0, strictly monotonic, bounded in [0, 1], preserves HDR highlight saturation
        let zero = aces_filmic_cpu([0.0, 0.0, 0.0]);
        assert!(zero.iter().all(|&v| v == 0.0));
        let mid = aces_filmic_cpu([0.5, 1.0, 4.0]);
        assert!(mid[0] > 0.0 && mid[0] < mid[1] && mid[1] < mid[2] && mid[2] < 1.0);
        // Saturated HDR blue (e.g. L181 Congo at 3x) stays clearly blue rather than clipping flat white
        let congo = aces_filmic_cpu([0.06, 0.03, 3.0]);
        assert!(congo[2] > 0.85 && congo[0] < 0.25 && congo[1] < 0.20);
    }

    #[test]
    fn volumetric_uniform_unit_cone_target_sizes_and_phase_invariants() {
        assert_eq!(std::mem::size_of::<VolUniform>(), 96);

        let (verts, indices) = build_unit_cone_mesh();
        assert_eq!(verts.len(), 18);
        assert_eq!(indices.len(), 96);
        assert_eq!(verts[0], [0.0, 0.0, 0.0]);
        assert_eq!(verts[1], [0.0, 0.0, -1.0]);
        assert!(indices.iter().all(|&i| (i as usize) < verts.len()));

        assert_eq!(
            volumetric_target_size(1920, 1080, VolumetricQuality::Medium),
            [480, 270]
        );
        assert_eq!(
            volumetric_target_size(1920, 1080, VolumetricQuality::High),
            [960, 540]
        );
        assert_eq!(
            volumetric_target_size(1, 1, VolumetricQuality::Medium),
            [1, 1]
        );

        // Henyey-Greenstein forward scatter (g=0.55) peaks strongly toward backlight
        let fwd = henyey_greenstein_cpu(0.95, 0.55);
        let side = henyey_greenstein_cpu(0.0, 0.55);
        let back = henyey_greenstein_cpu(-0.95, 0.55);
        assert!(fwd > side && side > back && back > 0.0);
    }
}
