//! Per-frame GPU resource updates, shadow/volumetric/bloom passes, and final blit.

use std::sync::Arc;

use crate::math::{cross3, dot3, mat4_invert, normalize3, parse_hex_color, spot_light_view_proj};
use crate::mesh::{
    FixtureInstance, StaticMeshVertex, append_pipes_mesh, build_beams_mesh,
    build_fixture_instances, build_fixtures_mesh_subset, resolve_beam_origin_and_radius,
};
use crate::plan_lines::PlanLineVertex;
use crate::{
    BLOOM_MIP_COUNT, GpuPartBuffer, GpuResources, MAX_LIGHTS, MAX_SHADOW_LIGHTS, PlanarLineSlotGpu,
    PlanarQuadSlotGpu, PlanarQuadVertex3D, PlanarUniform3D, PostUniform, SceneUniform,
    SceneryDrawBatch, SceneryMaterialGpu, SceneryVertex, ShutterGpu, SpotLightGpu, StageCallback,
    VolUniform, VolumetricQuality, max_vertices_per_buffer_chunk, prism_facet_dirs,
    select_active_light_fixtures, select_shadow_allocations,
};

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
            if pq.width == 0
                || pq.height == 0
                || pq.rgba.len() != (pq.width as usize * pq.height as usize * 4)
            {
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
                    PlanarQuadVertex3D {
                        pos: p[0],
                        uv: uv[0],
                    },
                    PlanarQuadVertex3D {
                        pos: p[1],
                        uv: uv[1],
                    },
                    PlanarQuadVertex3D {
                        pos: p[2],
                        uv: uv[2],
                    },
                    PlanarQuadVertex3D {
                        pos: p[0],
                        uv: uv[0],
                    },
                    PlanarQuadVertex3D {
                        pos: p[2],
                        uv: uv[2],
                    },
                    PlanarQuadVertex3D {
                        pos: p[3],
                        uv: uv[3],
                    },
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
        for (&(fi, alloc_slots), &shadow_alloc) in selected_lights.iter().zip(shadow_allocs.iter())
        {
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
                let cyc_flag = if f.shape == viz_core::FixtureShape::Cyc {
                    1.0
                } else {
                    0.0
                };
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
                            f.intensity * f.strobe_boost.max(1.0) * f.photometric_gain
                                / n_sub as f32,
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
            let mut ordered: Vec<&viz_core::SceneryMesh> = self.scene.scenery.iter().collect();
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
                        let sub_verts: Vec<SceneryVertex> =
                            idx_chunk.iter().map(|&idx| verts[idx as usize]).collect();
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
        let stage_shadow_key = (stage_casts_shadow, stage_w.to_bits(), stage_d.to_bits());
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
                    SceneryVertex {
                        pos: [-hw, -hd, z],
                        normal: n,
                    },
                    SceneryVertex {
                        pos: [hw, -hd, z],
                        normal: n,
                    },
                    SceneryVertex {
                        pos: [hw, hd, z],
                        normal: n,
                    },
                    SceneryVertex {
                        pos: [-hw, hd, z],
                        normal: n,
                    },
                ];
                queue.write_buffer(&res.stage_shadow_vbuf, 0, bytemuck::cast_slice(&quad));
            }
        }

        let has_opaque_scenery =
            self.scene.show_scenery && res.scenery_batches.iter().any(|b| b.opaque);
        let target_shadow_res = self.scene.shadow_quality.resolution();
        let shadows_active = target_shadow_res > 0
            && (has_opaque_scenery || stage_casts_shadow)
            && !shadow_vps.is_empty();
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
                    spass.set_index_buffer(
                        res.stage_shadow_ibuf.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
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
            encode_srgb: if res.target_format.is_srgb() {
                0.0
            } else {
                1.0
            },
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
