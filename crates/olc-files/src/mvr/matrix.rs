//! MVR 4x3 affine matrix math, Euler orientation, and CIE xyY color conversion.

/// 4x3 affine matrix stored as 4 columns: `[u, v, w, translation_mm]` in Z-up coordinates.
pub type Mat4x3 = [[f32; 3]; 4];

/// Identity 4x3 affine matrix.
pub const IDENTITY: Mat4x3 = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, 0.0],
];

/// Parse an MVR `{u1,u2,u3}{v1,v2,v3}{w1,w2,w3}{tx,ty,tz}` matrix string.
pub fn parse_mvr_matrix(raw: &str) -> Mat4x3 {
    let groups: Vec<&str> = raw
        .split('{')
        .filter_map(|part| part.split('}').next())
        .filter(|s| !s.trim().is_empty())
        .collect();
    if groups.len() != 4 {
        return IDENTITY;
    }
    let mut cols = [[0.0_f32; 3]; 4];
    for (ci, grp) in groups.iter().enumerate() {
        let vals: Vec<f32> = grp
            .split(',')
            .filter_map(|s| s.trim().parse::<f32>().ok())
            .collect();
        if vals.len() != 3 {
            return IDENTITY;
        }
        cols[ci] = [vals[0], vals[1], vals[2]];
    }
    cols
}

/// Extract `[x, y, z]` meters from an MVR `{u1,u2,u3}{v1,v2,v3}{w1,w2,w3}{tx,ty,tz}` matrix.
pub fn parse_mvr_matrix_translation(raw: &str) -> [f32; 3] {
    let mat = parse_mvr_matrix(raw);
    [mat[3][0] / 1000.0, mat[3][1] / 1000.0, mat[3][2] / 1000.0]
}

/// Compose two MVR 4x3 affine matrices (`parent @ child`).
pub fn mul_mvr_matrix(parent: Mat4x3, child: Mat4x3) -> Mat4x3 {
    let [pu, pv, pw, pt] = parent;
    let [cu, cv, cw, ct] = child;

    let rot = |vec: [f32; 3]| -> [f32; 3] {
        [
            pu[0] * vec[0] + pv[0] * vec[1] + pw[0] * vec[2],
            pu[1] * vec[0] + pv[1] * vec[1] + pw[1] * vec[2],
            pu[2] * vec[0] + pv[2] * vec[1] + pw[2] * vec[2],
        ]
    };

    let rt_rot = rot(ct);
    [
        rot(cu),
        rot(cv),
        rot(cw),
        [rt_rot[0] + pt[0], rt_rot[1] + pt[1], rt_rot[2] + pt[2]],
    ]
}

/// Convert an MVR 4x3 matrix (mm, Z-up) to `(position_m, [yaw_deg, pitch_deg, roll_deg])`.
pub fn matrix_to_pos_ori(mat: Mat4x3) -> ([f32; 3], [f32; 3]) {
    let [u, v, w, t] = mat;
    let pos = [t[0] / 1000.0, t[1] / 1000.0, t[2] / 1000.0];
    let yaw = u[1].atan2(u[0]).to_degrees();
    let pitch = (-u[2]).clamp(-1.0, 1.0).asin().to_degrees();
    let roll = v[2].atan2(w[2]).to_degrees();
    (pos, [yaw, pitch, roll])
}

/// Transform a 3D point in meters by an MVR 4x3 matrix (whose translation is in mm).
pub fn apply_mat_to_point(mat: Mat4x3, p_m: [f32; 3]) -> [f32; 3] {
    let [u, v, w, t] = mat;
    [
        u[0] * p_m[0] + v[0] * p_m[1] + w[0] * p_m[2] + t[0] / 1000.0,
        u[1] * p_m[0] + v[1] * p_m[1] + w[1] * p_m[2] + t[1] / 1000.0,
        u[2] * p_m[0] + v[2] * p_m[1] + w[2] * p_m[2] + t[2] / 1000.0,
    ]
}

/// Transform a 3D normal vector by the rotational part of an MVR 4x3 matrix and normalize.
pub fn apply_mat_to_normal(mat: Mat4x3, n: [f32; 3]) -> [f32; 3] {
    let [u, v, w, _] = mat;
    let nx = u[0] * n[0] + v[0] * n[1] + w[0] * n[2];
    let ny = u[1] * n[0] + v[1] * n[1] + w[1] * n[2];
    let nz = u[2] * n[0] + v[2] * n[1] + w[2] * n[2];
    let mag = (nx * nx + ny * ny + nz * nz).sqrt();
    if mag > 1e-8 {
        [nx / mag, ny / mag, nz / mag]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Convert an MVR CIE xyY color string (`"x,y,Y"`) to `#rrggbb`, returning `None` for neutral D65 white.
pub fn cie_xyy_to_hex(raw: &str) -> Option<String> {
    let mut parts = raw.split(',').map(|s| s.trim().parse::<f32>().ok());
    let x = parts.next()??;
    let y = parts.next()??;
    if y <= 1e-5 || !(0.0 < x && x < 1.0 && 0.0 < y && y < 1.0) {
        return None;
    }
    // Skip neutral D65 white (open beam / no gel)
    if (x - 0.3127).abs() < 0.015 && (y - 0.3290).abs() < 0.015 {
        return None;
    }

    let cap_x = x / y;
    let cap_y = 1.0_f32;
    let cap_z = ((1.0 - x - y) / y).max(0.0);
    let mut r_lin = (3.2406 * cap_x - 1.5372 * cap_y - 0.4986 * cap_z).max(0.0);
    let mut g_lin = (-0.9689 * cap_x + 1.8758 * cap_y + 0.0415 * cap_z).max(0.0);
    let mut b_lin = (0.0557 * cap_x - 0.2040 * cap_y + 1.0570 * cap_z).max(0.0);

    let peak = r_lin.max(g_lin).max(b_lin).max(1e-6);
    r_lin /= peak;
    g_lin /= peak;
    b_lin /= peak;

    let gamma = |c: f32| -> u8 {
        let srgb = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round().clamp(0.0, 255.0) as u8
    };

    Some(format!(
        "#{:02x}{:02x}{:02x}",
        gamma(r_lin),
        gamma(g_lin),
        gamma(b_lin)
    ))
}
