//! WGSL shaders for shadow maps, floor, scenery, fixtures, volumetric beams, and bloom.

pub(crate) const SHADOW_SHADER: &str = r#"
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

pub(crate) const FLOOR_SHADER: &str = r#"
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

pub(crate) const SCENERY_SHADER: &str = r#"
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

pub(crate) const FIXTURE_SHADER: &str = r#"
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

pub(crate) const INSTANCED_FIXTURE_SHADER: &str = r#"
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

pub(crate) const BEAM_SHADER: &str = r#"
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

pub(crate) const VOL_SHADER: &str = r#"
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

pub(crate) const VOL_UPSAMPLE_SHADER: &str = r#"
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

pub(crate) const BLOOM_SHADER: &str = r#"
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

pub(crate) const BLIT_SHADER: &str = r#"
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

pub(crate) const PLANAR_LINES_3D_SHADER: &str = r#"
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

pub(crate) const PLANAR_QUAD_3D_SHADER: &str = r#"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_wgsl_shaders_parse_and_validate() {
        let shaders = [
            ("SHADOW_SHADER", SHADOW_SHADER),
            ("FLOOR_SHADER", FLOOR_SHADER),
            ("SCENERY_SHADER", SCENERY_SHADER),
            ("FIXTURE_SHADER", FIXTURE_SHADER),
            ("INSTANCED_FIXTURE_SHADER", INSTANCED_FIXTURE_SHADER),
            ("BEAM_SHADER", BEAM_SHADER),
            ("VOL_SHADER", VOL_SHADER),
            ("VOL_UPSAMPLE_SHADER", VOL_UPSAMPLE_SHADER),
            ("BLOOM_SHADER", BLOOM_SHADER),
            ("BLIT_SHADER", BLIT_SHADER),
            ("PLANAR_LINES_3D_SHADER", PLANAR_LINES_3D_SHADER),
            ("PLANAR_QUAD_3D_SHADER", PLANAR_QUAD_3D_SHADER),
        ];
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        for (name, src) in shaders {
            let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| {
                panic!("WGSL parse failed in {name}:\n{}", e.emit_to_string(src))
            });
            validator
                .validate(&module)
                .unwrap_or_else(|e| panic!("WGSL validation failed in {name}: {e:?}"));
        }
    }
}
