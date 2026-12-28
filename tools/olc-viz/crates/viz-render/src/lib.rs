//! 3D rendering (wgpu): analytically lit floor, procedural fixtures, and orbital camera.

pub mod camera;
pub mod dmx_eval;
pub mod gobo;
pub mod math;
pub mod mesh;
pub mod plan_lines;

pub use plan_lines::{
    PlanLineVertex, PlanLinesScene, SLOT_DXF_UNDERLAY, SLOT_DXF_UNDERLAY_BASE,
    SLOT_FIXTURE_STROKES, SLOT_MVR_SCENERY, SLOT_STAGE_GRID, plan_lines_paint_callback,
};

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use viz_core::FixtureModelQuality;

use crate::dmx_eval::ResolvedFixture;
use crate::math::normalize3;

pub const MAX_LIGHTS: usize = 128;
pub const MAX_SHADOW_LIGHTS: usize = 64;
pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const BLOOM_MIP_COUNT: usize = 4;

mod pipelines;
mod prepare;
mod scene;
mod shaders;

pub use scene::*;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct ShutterGpu {
    pub(crate) planes: [[f32; 4]; 4],
}

pub(crate) struct GpuPartBuffer {
    pub(crate) vbuf: wgpu::Buffer,
    pub(crate) ibuf: wgpu::Buffer,
    pub(crate) index_count: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct PlanarUniform3D {
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) model: [[f32; 4]; 4],
    pub(crate) eye_alpha: [f32; 4],
    pub(crate) normal_fade: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct PlanarQuadVertex3D {
    pub(crate) pos: [f32; 2],
    pub(crate) uv: [f32; 2],
}

pub(crate) struct PlanarLineSlotGpu {
    pub(crate) cache_key: u64,
    pub(crate) vbufs: Vec<(wgpu::Buffer, u32)>,
    pub(crate) ubuf: wgpu::Buffer,
    pub(crate) bg: wgpu::BindGroup,
}

pub(crate) struct PlanarQuadSlotGpu {
    pub(crate) tex_key: u64,
    pub(crate) vbuf: wgpu::Buffer,
    pub(crate) ubuf: wgpu::Buffer,
    pub(crate) bg: wgpu::BindGroup,
}

pub(crate) struct GpuResources {
    pub(crate) floor_pipeline: wgpu::RenderPipeline,
    pub(crate) scenery_pipeline: wgpu::RenderPipeline,
    pub(crate) planar_lines_pipeline: wgpu::RenderPipeline,
    pub(crate) planar_lines_bgl: wgpu::BindGroupLayout,
    pub(crate) planar_line_slots: HashMap<u64, PlanarLineSlotGpu>,
    pub(crate) planar_quad_pipeline: wgpu::RenderPipeline,
    pub(crate) planar_quad_bgl: wgpu::BindGroupLayout,
    pub(crate) planar_quad_slots: HashMap<u64, PlanarQuadSlotGpu>,
    pub(crate) planar_quad_sampler: wgpu::Sampler,
    pub(crate) shadow_pipeline: wgpu::RenderPipeline,
    pub(crate) fixture_pipeline: wgpu::RenderPipeline,
    pub(crate) instanced_fixture_pipeline: wgpu::RenderPipeline,
    pub(crate) beam_pipeline: wgpu::RenderPipeline,
    pub(crate) vol_pipeline: wgpu::RenderPipeline,
    pub(crate) vol_bgl: wgpu::BindGroupLayout,
    pub(crate) vol_upsample_pipeline: wgpu::RenderPipeline,
    pub(crate) vol_upsample_bgl: wgpu::BindGroupLayout,
    pub(crate) vol_buf: wgpu::Buffer,
    pub(crate) unit_cone_vbuf: wgpu::Buffer,
    pub(crate) unit_cone_ibuf: wgpu::Buffer,
    pub(crate) unit_cone_icount: u32,
    pub(crate) vol_view: Option<wgpu::TextureView>,
    pub(crate) vol_bind_group: Option<wgpu::BindGroup>,
    pub(crate) vol_upsample_bg: Option<wgpu::BindGroup>,
    pub(crate) vol_size: [u32; 2],
    pub(crate) bloom_prefilter_pipeline: wgpu::RenderPipeline,
    pub(crate) bloom_down_pipeline: wgpu::RenderPipeline,
    pub(crate) bloom_up_pipeline: wgpu::RenderPipeline,
    pub(crate) bloom_bgl: wgpu::BindGroupLayout,
    pub(crate) blit_pipeline: wgpu::RenderPipeline,
    pub(crate) blit_bgl: wgpu::BindGroupLayout,
    pub(crate) blit_sampler: wgpu::Sampler,
    pub(crate) blit_bind_group: Option<wgpu::BindGroup>,
    pub(crate) post_buf: wgpu::Buffer,
    pub(crate) bloom_views: Vec<wgpu::TextureView>,
    pub(crate) bloom_prefilter_bg: Option<wgpu::BindGroup>,
    pub(crate) bloom_mip_bgs: Vec<wgpu::BindGroup>,
    pub(crate) uniform_buf: wgpu::Buffer,
    pub(crate) lights_buf: wgpu::Buffer,
    pub(crate) shutters_buf: wgpu::Buffer,
    pub(crate) shadow_vps_buf: wgpu::Buffer,
    pub(crate) shadow_bg: wgpu::BindGroup,
    pub(crate) shadow_tex: wgpu::Texture,
    pub(crate) shadow_layer_views: Vec<wgpu::TextureView>,
    pub(crate) shadow_sampler: wgpu::Sampler,
    pub(crate) shadow_res: u32,
    pub(crate) shadow_hashes: [u64; MAX_SHADOW_LIGHTS],
    pub(crate) shadow_scenery_key: (usize, usize),
    pub(crate) shadow_stage_key: (bool, u32, u32),
    pub(crate) stage_shadow_vbuf: wgpu::Buffer,
    pub(crate) stage_shadow_ibuf: wgpu::Buffer,
    pub(crate) floor_bgl: wgpu::BindGroupLayout,
    pub(crate) floor_bind_group: wgpu::BindGroup,
    pub(crate) gobo_view: wgpu::TextureView,
    pub(crate) gobo_sampler: wgpu::Sampler,
    pub(crate) fixture_bind_group: wgpu::BindGroup,
    pub(crate) beam_bgl: wgpu::BindGroupLayout,
    pub(crate) beam_bind_group: wgpu::BindGroup,
    pub(crate) gobo_tex: wgpu::Texture,
    pub(crate) gobo_layers: HashMap<String, u32>,
    pub(crate) next_gobo_layer: u32,
    pub(crate) scenery_mat_bgl: wgpu::BindGroupLayout,
    pub(crate) scenery_mat_bg: Option<wgpu::BindGroup>,
    pub(crate) scenery_batches: Vec<SceneryDrawBatch>,
    pub(crate) last_scenery_key: (usize, usize),
    pub(crate) fixture_vbuf: Option<wgpu::Buffer>,
    pub(crate) fixture_vcount: u32,
    pub(crate) gpu_models: HashMap<(String, FixtureModelQuality), (usize, Vec<GpuPartBuffer>)>,
    pub(crate) instance_buf: Option<wgpu::Buffer>,
    pub(crate) instanced_draws: Vec<((String, FixtureModelQuality), usize, std::ops::Range<u32>)>,
    pub(crate) beam_vbuf: Option<wgpu::Buffer>,
    pub(crate) beam_vcount: u32,
    pub(crate) color_view: Option<wgpu::TextureView>,
    pub(crate) depth_view: Option<wgpu::TextureView>,
    pub(crate) rt_size: [u32; 2],
    pub(crate) target_format: wgpu::TextureFormat,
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

pub(crate) struct StageCallback {
    pub(crate) scene: RenderScene,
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
        use crate::math::dot3;
        let dir = [0.0, 0.0, -1.0];
        let (right, up) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let pr = PrismState {
            facets: 4,
            radius_deg: 10.0,
            rot_rad: 0.0,
        };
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
                let inten = if i < 12 {
                    0.1
                } else {
                    0.5 + (i as f32) * 0.003
                };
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
                let inten = if i < 36 {
                    0.2
                } else {
                    0.8 + (i as f32) * 0.001
                };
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
