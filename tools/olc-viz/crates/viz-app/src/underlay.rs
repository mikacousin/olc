//! Background underlay loader (PDF via Poppler `pdftoppm`/`pdfinfo`, PNG/JPEG via `image`)
//! and 2D calibration mathematics (2-point scale, 2-point horizontal align, 1-click origin).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc};

use eframe::egui;
use viz_core::PlanUnderlay;
use viz_render::PlanLineVertex;

use crate::dxf_loader::{load_dxf_or_dwg, LoadedDxfPlan};

/// Maximum texture dimension on either side to stay within GPU limits across drivers.
const MAX_TEXTURE_DIM: u32 = 4096;

/// Which axis to scale when calibrating with two points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CalibrateAxis {
    #[default]
    Uniform,
    XOnly,
    YOnly,
}

impl CalibrateAxis {
    pub fn label(self) -> &'static str {
        match self {
            Self::Uniform => "Uniform (X=Y)",
            Self::XOnly => "X only",
            Self::YOnly => "Y only",
        }
    }
}

/// Decoded RGBA image returned by the background loader thread.
pub struct LoadedUnderlayImage {
    pub path: String,
    pub page: u32,
    pub dpi: u32,
    pub page_count: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decoded underlay payload returned by the background loader thread.
pub enum LoadedUnderlayPayload {
    Raster(LoadedUnderlayImage),
    Vector(LoadedDxfPlan),
}

/// Summary returned once when a freshly loaded underlay completes.
#[derive(Debug, Clone)]
pub enum UnderlayLoadInfo {
    Raster {
        width: u32,
    },
    Vector {
        meters_per_unit: f32,
        default_hidden_layers: Vec<String>,
    },
}

/// Runtime GPU texture / vector cache and async loading state for the active `PlanUnderlay`.
#[derive(Default)]
pub struct UnderlayRuntime {
    pub loaded_key: Option<(String, u32, u32)>,
    pub loaded_raw: Option<LoadedUnderlayImage>,
    pub loaded_dxf: Option<LoadedDxfPlan>,
    pub dxf_mesh_key: Option<u64>,
    pub dxf_mesh_verts: Option<Arc<Vec<PlanLineVertex>>>,
    pub filtered_flags: Option<(bool, bool)>,
    pub texture: Option<egui::TextureHandle>,
    pub loading_key: Option<(String, u32, u32)>,
    pub rx: Option<mpsc::Receiver<Result<LoadedUnderlayPayload, String>>>,
    pub last_error: Option<String>,
    pub page_count: u32,
}

impl UnderlayRuntime {
    pub fn clear(&mut self) {
        self.loaded_key = None;
        self.loaded_raw = None;
        self.loaded_dxf = None;
        self.dxf_mesh_key = None;
        self.dxf_mesh_verts = None;
        self.filtered_flags = None;
        self.texture = None;
        self.loading_key = None;
        self.rx = None;
        self.last_error = None;
        self.page_count = 0;
    }

    /// Synchronize GPU texture or vector cache with `underlay` config; spawns background decode when needed.
    /// Returns `Some(UnderlayLoadInfo)` once when a fresh file finishes loading.
    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        underlay: Option<&PlanUnderlay>,
    ) -> Option<UnderlayLoadInfo> {
        let mut just_loaded = None;

        // Poll background decode channel
        if let Some(rx) = &self.rx {
            if let Ok(res) = rx.try_recv() {
                self.rx = None;
                self.loading_key = None;
                match res {
                    Ok(LoadedUnderlayPayload::Raster(img)) => {
                        let key = (img.path.clone(), img.page, img.dpi);
                        self.page_count = img.page_count;
                        just_loaded = Some(UnderlayLoadInfo::Raster { width: img.width });
                        self.loaded_key = Some(key);
                        self.loaded_dxf = None;
                        self.dxf_mesh_key = None;
                        self.dxf_mesh_verts = None;
                        self.loaded_raw = Some(img);
                        self.filtered_flags = None;
                        self.last_error = None;
                    }
                    Ok(LoadedUnderlayPayload::Vector(dxf)) => {
                        let key = (dxf.path.clone(), 1, 200);
                        self.page_count = 1;
                        just_loaded = Some(UnderlayLoadInfo::Vector {
                            meters_per_unit: dxf.meters_per_unit,
                            default_hidden_layers: dxf.default_hidden_layers(),
                        });
                        self.loaded_key = Some(key);
                        self.loaded_raw = None;
                        self.texture = None;
                        self.filtered_flags = None;
                        self.loaded_dxf = Some(dxf);
                        self.dxf_mesh_key = None;
                        self.dxf_mesh_verts = None;
                        self.last_error = None;
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                    }
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }

        let Some(ul) = underlay.filter(|u| !u.path.trim().is_empty()) else {
            if self.loaded_raw.is_some() || self.loaded_dxf.is_some() || self.texture.is_some() {
                self.clear();
            }
            return None;
        };

        let is_vec = is_cad_vector_path(&ul.path);
        let want_key = if is_vec {
            (ul.path.clone(), 1, 200)
        } else {
            (ul.path.clone(), ul.page.max(1), ul.dpi.clamp(72, 600))
        };
        if self.loaded_key.as_ref() != Some(&want_key)
            && self.loading_key.as_ref() != Some(&want_key)
        {
            self.start_load(want_key);
        }

        // Rebuild GPU texture if raw raster image is ready and invert/grayscale flags changed
        let want_flags = (ul.invert, ul.grayscale);
        if self.filtered_flags != Some(want_flags) {
            if let Some(raw) = &self.loaded_raw {
                let color_img = build_filtered_color_image(raw, ul.invert, ul.grayscale);
                self.texture = Some(ctx.load_texture(
                    "plan_underlay_tex",
                    color_img,
                    egui::TextureOptions::LINEAR,
                ));
                self.filtered_flags = Some(want_flags);
            }
        }

        just_loaded
    }

    pub fn image_size(&self) -> Option<(u32, u32)> {
        self.loaded_raw.as_ref().map(|r| (r.width, r.height))
    }

    pub fn dxf_plan(&self) -> Option<&LoadedDxfPlan> {
        self.loaded_dxf.as_ref()
    }

    /// Return (or lazily rebuild) the cached GPU line display list for the active DXF/DWG underlay.
    pub fn sync_dxf_display_list(
        &mut self,
        ul: &PlanUnderlay,
        paper_theme: bool,
        base_ink: egui::Color32,
    ) -> Option<(u64, Arc<Vec<PlanLineVertex>>)> {
        let dxf = self.loaded_dxf.as_ref()?;
        let mut h = DefaultHasher::new();
        dxf.path.hash(&mut h);
        dxf.total_segments.hash(&mut h);
        ul.hidden_dxf_layers.hash(&mut h);
        ul.invert.hash(&mut h);
        ul.grayscale.hash(&mut h);
        paper_theme.hash(&mut h);
        base_ink.to_array().hash(&mut h);
        let key = h.finish();

        if self.dxf_mesh_key != Some(key) || self.dxf_mesh_verts.is_none() {
            let mut verts = Vec::with_capacity(dxf.total_segments * 2);
            for grp in &dxf.layers {
                if ul.hidden_dxf_layers.iter().any(|hl| hl == &grp.name) {
                    continue;
                }
                let col = if ul.grayscale {
                    base_ink
                } else if let Some([r, g, b]) = grp.color_rgb {
                    egui::Color32::from_rgb(r, g, b)
                } else {
                    base_ink
                };
                let rgba = col.to_array();
                for &(a, b) in &grp.segments {
                    verts.push(PlanLineVertex::from_rgba_u8(a, rgba));
                    verts.push(PlanLineVertex::from_rgba_u8(b, rgba));
                }
            }
            self.dxf_mesh_key = Some(key);
            self.dxf_mesh_verts = Some(Arc::new(verts));
        }

        self.dxf_mesh_verts.as_ref().map(|v| (key, Arc::clone(v)))
    }

    pub fn is_loading(&self) -> bool {
        self.loading_key.is_some()
    }

    fn start_load(&mut self, key: (String, u32, u32)) {
        let (path, page, dpi) = key.clone();
        self.loading_key = Some(key);
        self.last_error = None;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let res = if is_cad_vector_path(&path) {
                load_dxf_or_dwg(Path::new(&path)).map(LoadedUnderlayPayload::Vector)
            } else {
                load_underlay_blocking(&path, page, dpi).map(LoadedUnderlayPayload::Raster)
            };
            let _ = tx.send(res);
        });
    }
}

pub fn is_cad_vector_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".dxf") || lower.ends_with(".dwg")
}

fn build_filtered_color_image(
    raw: &LoadedUnderlayImage,
    invert: bool,
    grayscale: bool,
) -> egui::ColorImage {
    let mut out = raw.rgba.clone();
    if grayscale || invert {
        for px in out.chunks_exact_mut(4) {
            let (mut r, mut g, mut b) = (px[0], px[1], px[2]);
            if grayscale {
                let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32)
                    .clamp(0.0, 255.0) as u8;
                r = lum;
                g = lum;
                b = lum;
            }
            if invert {
                r = 255 - r;
                g = 255 - g;
                b = 255 - b;
            }
            px[0] = r;
            px[1] = g;
            px[2] = b;
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([raw.width as usize, raw.height as usize], &out)
}

fn load_underlay_blocking(
    path_str: &str,
    page: u32,
    dpi: u32,
) -> Result<LoadedUnderlayImage, String> {
    let path = Path::new(path_str);
    if !path.exists() {
        return Err(format!("File not found: {path_str}"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let (img, page_count) = if ext == "pdf" {
        let pages = query_pdf_page_count(path).unwrap_or(1).max(1);
        let clamped_page = page.clamp(1, pages);
        let dyn_img = rasterize_pdf_page(path, clamped_page, dpi)?;
        (dyn_img, pages)
    } else {
        let dyn_img = image::open(path).map_err(|e| format!("Failed to decode image: {e}"))?;
        (dyn_img, 1)
    };

    let (w, h) = (img.width(), img.height());
    let resized = if w > MAX_TEXTURE_DIM || h > MAX_TEXTURE_DIM {
        img.resize(
            MAX_TEXTURE_DIM,
            MAX_TEXTURE_DIM,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    Ok(LoadedUnderlayImage {
        path: path_str.to_string(),
        page: page.clamp(1, page_count),
        dpi,
        page_count,
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn query_pdf_page_count(path: &Path) -> Option<u32> {
    let out = Command::new("pdfinfo").arg(path).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Pages:") {
            if let Ok(n) = rest.trim().parse::<u32>() {
                return Some(n.max(1));
            }
        }
    }
    None
}

fn rasterize_pdf_page(
    path: &Path,
    page: u32,
    dpi: u32,
) -> Result<image::DynamicImage, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_prefix: PathBuf = std::env::temp_dir().join(format!(
        "olc_viz_underlay_{}_{}",
        std::process::id(),
        stamp
    ));
    let status = Command::new("pdftoppm")
        .arg("-png")
        .arg("-r")
        .arg(dpi.to_string())
        .arg("-f")
        .arg(page.to_string())
        .arg("-l")
        .arg(page.to_string())
        .arg("-singlefile")
        .arg(path)
        .arg(&tmp_prefix)
        .output()
        .map_err(|e| {
            format!(
                "Cannot run `pdftoppm` to rasterize PDF ({e}). Install poppler-utils or convert the plan to PNG."
            )
        })?;

    let out_png = tmp_prefix.with_extension("png");
    if !status.status.success() {
        let _ = std::fs::remove_file(&out_png);
        let stderr = String::from_utf8_lossy(&status.stderr);
        return Err(format!("pdftoppm failed: {}", stderr.trim()));
    }
    let bytes = std::fs::read(&out_png)
        .map_err(|e| format!("Failed to read rasterized PDF PNG: {e}"))?;
    let _ = std::fs::remove_file(&out_png);
    image::load_from_memory(&bytes).map_err(|e| format!("Failed to decode rasterized PDF: {e}"))
}

/// Compute a sensible initial `meters_per_pixel` so a freshly imported underlay spans ~1.6× stage width.
pub fn initial_scale_for_stage(px_w: u32, stage_w_m: f32) -> f32 {
    let target_w = (stage_w_m * 1.6).max(12.0);
    (target_w / px_w.max(1) as f32).clamp(1e-5, 1.0)
}

/// Return the 4 world-space `(X, Y)` corners of the underlay quad in order:
/// `[Top-Left (uv 0,0), Top-Right (uv 1,0), Bottom-Right (uv 1,1), Bottom-Left (uv 0,1)]`.
pub fn underlay_corners_world(u: &PlanUnderlay, px_w: u32, px_h: u32) -> [[f32; 2]; 4] {
    let hw = 0.5 * px_w as f32 * u.scale_x.max(1e-6);
    let hh = 0.5 * px_h as f32 * u.scale_y.max(1e-6);
    let (s, c) = u.rotation_deg.to_radians().sin_cos();
    let local = [[-hw, hh], [hw, hh], [hw, -hh], [-hw, -hh]];
    let mut out = [[0.0f32; 2]; 4];
    for (i, [lx, ly]) in local.into_iter().enumerate() {
        out[i] = [
            u.origin[0] + lx * c - ly * s,
            u.origin[1] + lx * s + ly * c,
        ];
    }
    out
}

/// Compute calibrated `(scale_x, scale_y)` from two clicked world points whose true distance is `real_dist_m`.
pub fn calibrate_scale_from_two_points(
    u: &PlanUnderlay,
    p1: [f32; 2],
    p2: [f32; 2],
    real_dist_m: f32,
    axis: CalibrateAxis,
) -> (f32, f32) {
    let real = real_dist_m.max(1e-3);
    let dx = p2[0] - p1[0];
    let dy = p2[1] - p1[1];
    let measured = dx.hypot(dy);
    if measured < 1e-5 {
        return (u.scale_x, u.scale_y);
    }
    match axis {
        CalibrateAxis::Uniform => {
            let factor = real / measured;
            (
                (u.scale_x * factor).clamp(1e-6, 10.0),
                (u.scale_y * factor).clamp(1e-6, 10.0),
            )
        }
        CalibrateAxis::XOnly => {
            let (s, c) = (-u.rotation_deg).to_radians().sin_cos();
            let local_dx = (dx * c - dy * s).abs();
            let denom = if local_dx > 1e-4 { local_dx } else { measured };
            let factor = real / denom;
            ((u.scale_x * factor).clamp(1e-6, 10.0), u.scale_y)
        }
        CalibrateAxis::YOnly => {
            let (s, c) = (-u.rotation_deg).to_radians().sin_cos();
            let local_dy = (dx * s + dy * c).abs();
            let denom = if local_dy > 1e-4 { local_dy } else { measured };
            let factor = real / denom;
            (u.scale_x, (u.scale_y * factor).clamp(1e-6, 10.0))
        }
    }
}

/// Normalize an angle in degrees to `(-180.0, 180.0]`.
pub fn wrap_deg_180(mut deg: f32) -> f32 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg <= -180.0 {
        deg += 360.0;
    }
    deg
}

/// Compute the new `rotation_deg` that rotates the underlay so segment `p1 -> p2` becomes horizontal (`+X`).
pub fn align_horizontal_from_two_points(u: &PlanUnderlay, p1: [f32; 2], p2: [f32; 2]) -> f32 {
    let dx = p2[0] - p1[0];
    let dy = p2[1] - p1[1];
    if dx.hypot(dy) < 1e-5 {
        return u.rotation_deg;
    }
    let seg_angle = dy.atan2(dx).to_degrees();
    wrap_deg_180(u.rotation_deg - seg_angle)
}

/// Translate `u.origin` so `clicked_world` becomes `(0.0, 0.0)`.
pub fn shift_origin_to_world_zero(u: &PlanUnderlay, clicked_world: [f32; 2]) -> [f32; 2] {
    [u.origin[0] - clicked_world[0], u.origin[1] - clicked_world[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underlay_corners_respect_scale_rotation_and_origin() {
        let u = PlanUnderlay {
            path: "plan.png".into(),
            origin: [2.0, -1.0],
            scale_x: 0.01,
            scale_y: 0.02,
            rotation_deg: 0.0,
            ..Default::default()
        };
        let c = underlay_corners_world(&u, 1000, 500);
        // hw = 5.0, hh = 5.0 around (2, -1)
        assert!((c[0][0] - (-3.0)).abs() < 1e-4 && (c[0][1] - 4.0).abs() < 1e-4);
        assert!((c[2][0] - 7.0).abs() < 1e-4 && (c[2][1] - (-6.0)).abs() < 1e-4);

        // 90° CCW rotation maps local (hw, 0) -> (0, hw)
        let u90 = PlanUnderlay {
            rotation_deg: 90.0,
            ..u
        };
        let c90 = underlay_corners_world(&u90, 1000, 500);
        // Top-left (-5, +5) rotated +90° -> (-5, -5) + (2, -1) = (-3, -6)
        assert!((c90[0][0] - (-3.0)).abs() < 1e-3 && (c90[0][1] - (-6.0)).abs() < 1e-3);
    }

    #[test]
    fn calibrate_scale_uniform_and_anisotropic() {
        let u = PlanUnderlay {
            scale_x: 0.01,
            scale_y: 0.01,
            ..Default::default()
        };
        // Measured 6.0 m on screen, real dimension is 12.0 m -> scale doubles to 0.02
        let (sx, sy) =
            calibrate_scale_from_two_points(&u, [0.0, 0.0], [6.0, 0.0], 12.0, CalibrateAxis::Uniform);
        assert!((sx - 0.02).abs() < 1e-5 && (sy - 0.02).abs() < 1e-5);

        // Y-only calibration leaves scale_x untouched
        let (sx2, sy2) =
            calibrate_scale_from_two_points(&u, [0.0, 0.0], [0.0, 4.0], 10.0, CalibrateAxis::YOnly);
        assert!((sx2 - 0.01).abs() < 1e-5 && (sy2 - 0.025).abs() < 1e-5);
    }

    #[test]
    fn align_horizontal_and_shift_origin_are_exact() {
        let u = PlanUnderlay {
            origin: [3.0, 4.0],
            rotation_deg: 0.0,
            ..Default::default()
        };
        // Segment tilted +2.5° above horizontal -> rotation should become -2.5°
        let rad = 2.5f32.to_radians();
        let rot = align_horizontal_from_two_points(&u, [0.0, 0.0], [10.0 * rad.cos(), 10.0 * rad.sin()]);
        assert!((rot - (-2.5)).abs() < 1e-3);

        // Shift origin so clicked (1.5, -2.0) lands at (0, 0)
        let next_orig = shift_origin_to_world_zero(&u, [1.5, -2.0]);
        assert!((next_orig[0] - 1.5).abs() < 1e-4 && (next_orig[1] - 6.0).abs() < 1e-4);
    }
}
