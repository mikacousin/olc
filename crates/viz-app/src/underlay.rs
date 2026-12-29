//! Background underlay loader (PDF via Poppler `pdftoppm`/`pdfinfo`, PNG/JPEG via `image`)
//! and 2D calibration mathematics (2-point scale, 2-point horizontal align, 1-click origin).

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, mpsc};

use eframe::egui;
use viz_core::PlanUnderlay;
use viz_render::PlanLineVertex;

use crate::dxf_loader::{LoadedDxfPlan, load_dxf_or_dwg};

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
        path: String,
        width: u32,
    },
    Vector {
        path: String,
        meters_per_unit: f32,
        default_hidden_layers: Vec<String>,
    },
}

type TextureCacheEntry = ((String, u32, u32), u64, egui::TextureHandle);
type PendingUnderlayRx = (
    (String, u32, u32),
    mpsc::Receiver<Result<LoadedUnderlayPayload, String>>,
);

/// Multi-underlay GPU texture / vector cache and async loading state.
///
/// Decoded `LoadedDxfPlan` and raster images are shared by file key so extracted
/// sections referencing the same DWG/DXF parse the CAD file only once.
#[derive(Default)]
pub struct UnderlayRuntime {
    pub dxf_files: HashMap<String, Arc<LoadedDxfPlan>>,
    pub raster_files: HashMap<(String, u32, u32), Arc<LoadedUnderlayImage>>,
    pub textures: HashMap<String, TextureCacheEntry>,
    pub dxf_meshes: HashMap<String, (u64, Arc<Vec<PlanLineVertex>>)>,
    pub loading_keys: HashSet<(String, u32, u32)>,
    pub pending_rxs: Vec<PendingUnderlayRx>,
    pub page_counts: HashMap<String, u32>,
    pub errors: HashMap<String, String>,
}

impl UnderlayRuntime {
    /// Synchronize GPU texture / vector caches with `underlays`; spawns background decodes as needed.
    /// Returns newly completed loads so callers can apply auto-fit / default hidden layers.
    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        underlays: &[PlanUnderlay],
    ) -> Vec<UnderlayLoadInfo> {
        let mut just_loaded = Vec::new();

        // Poll all pending background decode channels
        let mut still_pending = Vec::new();
        for (key, rx) in self.pending_rxs.drain(..) {
            match rx.try_recv() {
                Ok(res) => {
                    self.loading_keys.remove(&key);
                    match res {
                        Ok(LoadedUnderlayPayload::Raster(img)) => {
                            let rkey = (img.path.clone(), img.page, img.dpi);
                            self.page_counts.insert(img.path.clone(), img.page_count);
                            self.errors.remove(&img.path);
                            just_loaded.push(UnderlayLoadInfo::Raster {
                                path: img.path.clone(),
                                width: img.width,
                            });
                            self.raster_files.insert(rkey, Arc::new(img));
                        }
                        Ok(LoadedUnderlayPayload::Vector(dxf)) => {
                            self.page_counts.insert(dxf.path.clone(), 1);
                            self.errors.remove(&dxf.path);
                            just_loaded.push(UnderlayLoadInfo::Vector {
                                path: dxf.path.clone(),
                                meters_per_unit: dxf.meters_per_unit,
                                default_hidden_layers: dxf.default_hidden_layers(),
                            });
                            self.dxf_files.insert(dxf.path.clone(), Arc::new(dxf));
                        }
                        Err(err) => {
                            self.errors.insert(key.0.clone(), err);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    still_pending.push((key, rx));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading_keys.remove(&key);
                }
            }
        }
        self.pending_rxs = still_pending;
        if !self.pending_rxs.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
        }

        // Prune caches for removed underlays
        let active_uids: HashSet<&str> = underlays.iter().map(|u| u.uid.as_str()).collect();
        self.textures
            .retain(|uid, _| active_uids.contains(uid.as_str()));
        self.dxf_meshes
            .retain(|uid, _| active_uids.contains(uid.as_str()));

        // Trigger loads & rebuild per-underlay filtered raster textures
        for ul in underlays {
            if ul.path.trim().is_empty() {
                continue;
            }
            if is_cad_vector_path(&ul.path) {
                let want_key = (ul.path.clone(), 1, 200);
                if !self.dxf_files.contains_key(&ul.path)
                    && !self.loading_keys.contains(&want_key)
                    && !self.errors.contains_key(&ul.path)
                {
                    self.start_load(want_key);
                }
            } else {
                let want_key = (ul.path.clone(), ul.page.max(1), ul.dpi.clamp(72, 600));
                if !self.raster_files.contains_key(&want_key)
                    && !self.loading_keys.contains(&want_key)
                    && !self.errors.contains_key(&ul.path)
                {
                    self.start_load(want_key.clone());
                }
                if let Some(raw) = self.raster_files.get(&want_key) {
                    let mut fh = DefaultHasher::new();
                    ul.invert.hash(&mut fh);
                    ul.grayscale.hash(&mut fh);
                    for c in &ul.exclude_crops {
                        for v in c {
                            v.to_bits().hash(&mut fh);
                        }
                    }
                    let want_flags = fh.finish();
                    let needs_tex = self
                        .textures
                        .get(&ul.uid)
                        .is_none_or(|(k, f, _)| k != &want_key || *f != want_flags);
                    if needs_tex {
                        let color_img = build_filtered_color_image(
                            raw,
                            ul.invert,
                            ul.grayscale,
                            &ul.exclude_crops,
                        );
                        let tex = ctx.load_texture(
                            format!("plan_underlay_tex_{}", ul.uid),
                            color_img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.textures
                            .insert(ul.uid.clone(), (want_key, want_flags, tex));
                    }
                }
            }
        }

        just_loaded
    }

    pub fn image_size_for(&self, ul: &PlanUnderlay) -> Option<(u32, u32)> {
        let key = (ul.path.clone(), ul.page.max(1), ul.dpi.clamp(72, 600));
        self.raster_files.get(&key).map(|r| (r.width, r.height))
    }

    pub fn raster_for(&self, ul: &PlanUnderlay) -> Option<&Arc<LoadedUnderlayImage>> {
        let key = (ul.path.clone(), ul.page.max(1), ul.dpi.clamp(72, 600));
        self.raster_files.get(&key)
    }

    pub fn texture_for(&self, uid: &str) -> Option<(egui::TextureId, [u32; 2])> {
        self.textures.get(uid).and_then(|(key, _, tex)| {
            self.raster_files
                .get(key)
                .map(|raw| (tex.id(), [raw.width, raw.height]))
        })
    }

    pub fn dxf_plan_for(&self, path: &str) -> Option<&LoadedDxfPlan> {
        self.dxf_files.get(path).map(Arc::as_ref)
    }

    pub fn page_count_for(&self, path: &str) -> u32 {
        self.page_counts.get(path).copied().unwrap_or(1)
    }

    pub fn error_for(&self, path: &str) -> Option<&str> {
        self.errors.get(path).map(String::as_str)
    }

    pub fn is_loading(&self) -> bool {
        !self.loading_keys.is_empty()
    }

    /// Return (or lazily rebuild) the cached GPU line display list for `ul`,
    /// applying `hidden_dxf_layers` and optional Liang-Barsky `crop` clipping.
    pub fn sync_dxf_display_list(
        &mut self,
        ul: &PlanUnderlay,
        paper_theme: bool,
        base_ink: egui::Color32,
    ) -> Option<(u64, Arc<Vec<PlanLineVertex>>)> {
        let dxf = self.dxf_files.get(&ul.path)?;
        let mut h = DefaultHasher::new();
        ul.uid.hash(&mut h);
        dxf.path.hash(&mut h);
        dxf.total_segments.hash(&mut h);
        ul.hidden_dxf_layers.hash(&mut h);
        ul.invert.hash(&mut h);
        ul.grayscale.hash(&mut h);
        if let Some(c) = ul.crop {
            for v in c {
                v.to_bits().hash(&mut h);
            }
        }
        for c in &ul.exclude_crops {
            for v in c {
                v.to_bits().hash(&mut h);
            }
        }
        paper_theme.hash(&mut h);
        base_ink.to_array().hash(&mut h);
        let key = h.finish();

        let needs_rebuild = self.dxf_meshes.get(&ul.uid).is_none_or(|(k, _)| *k != key);
        if needs_rebuild {
            let mut verts = Vec::with_capacity(dxf.total_segments.min(131_072) * 2);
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
                if ul.crop.is_some() || !ul.exclude_crops.is_empty() {
                    for &(a, b) in &grp.segments {
                        for (ca, cb) in filter_segment_crops(a, b, ul.crop, &ul.exclude_crops) {
                            verts.push(PlanLineVertex::from_rgba_u8(ca, rgba));
                            verts.push(PlanLineVertex::from_rgba_u8(cb, rgba));
                        }
                    }
                } else {
                    for &(a, b) in &grp.segments {
                        verts.push(PlanLineVertex::from_rgba_u8(a, rgba));
                        verts.push(PlanLineVertex::from_rgba_u8(b, rgba));
                    }
                }
            }
            self.dxf_meshes
                .insert(ul.uid.clone(), (key, Arc::new(verts)));
        }

        self.dxf_meshes
            .get(&ul.uid)
            .map(|(k, v)| (*k, Arc::clone(v)))
    }

    fn start_load(&mut self, key: (String, u32, u32)) {
        let (path, page, dpi) = key.clone();
        self.errors.remove(&path);
        self.loading_keys.insert(key.clone());
        let (tx, rx) = mpsc::channel();
        self.pending_rxs.push((key, rx));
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

/// Clip a 2D line segment `(a, b)` against an axis-aligned rectangle `[min_x, min_y, max_x, max_y]`
/// using the Liang-Barsky algorithm.
pub fn clip_segment_aabb(a: [f32; 2], b: [f32; 2], rect: [f32; 4]) -> Option<([f32; 2], [f32; 2])> {
    let (t0, t1) = liang_barsky_range(a, b, rect)?;
    Some((
        [a[0] + t0 * (b[0] - a[0]), a[1] + t0 * (b[1] - a[1])],
        [a[0] + t1 * (b[0] - a[0]), a[1] + t1 * (b[1] - a[1])],
    ))
}

/// Subtract an axis-aligned rectangle `[min_x, min_y, max_x, max_y]` from segment `(a, b)`,
/// returning 0, 1, or 2 remaining sub-segments outside `rect`.
pub fn subtract_segment_aabb(
    a: [f32; 2],
    b: [f32; 2],
    rect: [f32; 4],
) -> Vec<([f32; 2], [f32; 2])> {
    let Some((t0, t1)) = liang_barsky_range(a, b, rect) else {
        return vec![(a, b)];
    };
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let mut out = Vec::new();
    if t0 > 1e-5 {
        out.push((a, [a[0] + t0 * dx, a[1] + t0 * dy]));
    }
    if t1 < 1.0 - 1e-5 {
        out.push(([a[0] + t1 * dx, a[1] + t1 * dy], b));
    }
    out
}

/// Apply optional inclusion `crop` and zero or more `exclude_crops` to segment `(a, b)`.
pub fn filter_segment_crops(
    a: [f32; 2],
    b: [f32; 2],
    crop: Option<[f32; 4]>,
    exclude_crops: &[[f32; 4]],
) -> Vec<([f32; 2], [f32; 2])> {
    let mut segs = if let Some(c) = crop {
        match clip_segment_aabb(a, b, c) {
            Some(clipped) => vec![clipped],
            None => return Vec::new(),
        }
    } else {
        vec![(a, b)]
    };
    for ex in exclude_crops {
        let mut next = Vec::with_capacity(segs.len());
        for (sa, sb) in segs {
            next.extend(subtract_segment_aabb(sa, sb, *ex));
        }
        segs = next;
        if segs.is_empty() {
            break;
        }
    }
    segs
}

fn liang_barsky_range(a: [f32; 2], b: [f32; 2], rect: [f32; 4]) -> Option<(f32, f32)> {
    let min_x = rect[0].min(rect[2]);
    let max_x = rect[0].max(rect[2]);
    let min_y = rect[1].min(rect[3]);
    let max_y = rect[1].max(rect[3]);
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;

    let p = [-dx, dx, -dy, dy];
    let q = [a[0] - min_x, max_x - a[0], a[1] - min_y, max_y - a[1]];
    for i in 0..4 {
        if p[i].abs() <= 1e-9 {
            if q[i] < 0.0 {
                return None;
            }
        } else {
            let r = q[i] / p[i];
            if p[i] < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    Some((t0, t1))
}

pub fn is_cad_vector_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".dxf") || lower.ends_with(".dwg")
}

pub fn build_filtered_rgba_vec(
    raw: &LoadedUnderlayImage,
    invert: bool,
    grayscale: bool,
    exclude_crops: &[[f32; 4]],
) -> Vec<u8> {
    let mut out = raw.rgba.clone();
    if grayscale || invert {
        for px in out.chunks_exact_mut(4) {
            let (mut r, mut g, mut b) = (px[0], px[1], px[2]);
            if grayscale {
                let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32).clamp(0.0, 255.0)
                    as u8;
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
    if !exclude_crops.is_empty() && raw.width > 0 && raw.height > 0 {
        let w = raw.width as f32;
        let h = raw.height as f32;
        for ex in exclude_crops {
            let u0 = ex[0].min(ex[2]).clamp(0.0, 1.0);
            let v0 = ex[1].min(ex[3]).clamp(0.0, 1.0);
            let u1 = ex[0].max(ex[2]).clamp(0.0, 1.0);
            let v1 = ex[1].max(ex[3]).clamp(0.0, 1.0);
            let x0 = (u0 * w).floor() as u32;
            let x1 = ((u1 * w).ceil() as u32).min(raw.width);
            let y0 = (v0 * h).floor() as u32;
            let y1 = ((v1 * h).ceil() as u32).min(raw.height);
            for py in y0..y1 {
                let row_off = (py * raw.width) as usize;
                for px_x in x0..x1 {
                    out[(row_off + px_x as usize) * 4 + 3] = 0;
                }
            }
        }
    }
    out
}

fn build_filtered_color_image(
    raw: &LoadedUnderlayImage,
    invert: bool,
    grayscale: bool,
    exclude_crops: &[[f32; 4]],
) -> egui::ColorImage {
    let out = build_filtered_rgba_vec(raw, invert, grayscale, exclude_crops);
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

fn rasterize_pdf_page(path: &Path, page: u32, dpi: u32) -> Result<image::DynamicImage, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp_prefix: PathBuf =
        std::env::temp_dir().join(format!("olc_viz_underlay_{}_{}", std::process::id(), stamp));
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
    let bytes =
        std::fs::read(&out_png).map_err(|e| format!("Failed to read rasterized PDF PNG: {e}"))?;
    let _ = std::fs::remove_file(&out_png);
    image::load_from_memory(&bytes).map_err(|e| format!("Failed to decode rasterized PDF: {e}"))
}

/// Compute a sensible initial `meters_per_pixel` so a freshly imported underlay spans ~1.6× stage width.
pub fn initial_scale_for_stage(px_w: u32, stage_w_m: f32) -> f32 {
    let target_w = (stage_w_m * 1.6).max(12.0);
    (target_w / px_w.max(1) as f32).clamp(1e-5, 1.0)
}

/// Return the unscaled local-pixel quad coordinates and UV coordinates for a raster underlay,
/// applying optional normalized UV `crop` (`[u0, v0, u1, v1]` in `[0, 1]`).
/// Order: `[Top-Left, Top-Right, Bottom-Right, Bottom-Left]`.
pub fn underlay_quad_local_and_uv(
    u: &PlanUnderlay,
    px_w: u32,
    px_h: u32,
) -> ([[f32; 2]; 4], [[f32; 2]; 4]) {
    let w = px_w as f32;
    let h = px_h as f32;
    let (u0, v0, u1, v1) = if let Some(c) = u.crop {
        (
            c[0].min(c[2]).clamp(0.0, 1.0),
            c[1].min(c[3]).clamp(0.0, 1.0),
            c[0].max(c[2]).clamp(0.0, 1.0),
            c[1].max(c[3]).clamp(0.0, 1.0),
        )
    } else {
        (0.0, 0.0, 1.0, 1.0)
    };
    let x0 = (u0 - 0.5) * w;
    let x1 = (u1 - 0.5) * w;
    // Image V=0 is top (+Y), V=1 is bottom (-Y)
    let y_top = (0.5 - v0) * h;
    let y_bot = (0.5 - v1) * h;
    (
        [[x0, y_top], [x1, y_top], [x1, y_bot], [x0, y_bot]],
        [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
    )
}

/// Return the 4 world-space `(X, Y)` corners of the underlay quad in order:
/// `[Top-Left, Top-Right, Bottom-Right, Bottom-Left]`, respecting `flip_x` and `crop`.
pub fn underlay_corners_world(u: &PlanUnderlay, px_w: u32, px_h: u32) -> [[f32; 2]; 4] {
    let (local, _) = underlay_quad_local_and_uv(u, px_w, px_h);
    let sx = u.scale_x.max(1e-6);
    let sy = u.scale_y.max(1e-6);
    let flip = if u.flip_x { -1.0 } else { 1.0 };
    let (s, c) = u.rotation_deg.to_radians().sin_cos();
    let mut out = [[0.0f32; 2]; 4];
    for (i, [px, py]) in local.into_iter().enumerate() {
        let lx = px * sx;
        let ly = py * sy;
        out[i] = [
            u.origin[0] + (lx * c - ly * s) * flip,
            u.origin[1] + (lx * s + ly * c),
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
    [
        u.origin[0] - clicked_world[0],
        u.origin[1] - clicked_world[1],
    ]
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
        let (sx, sy) = calibrate_scale_from_two_points(
            &u,
            [0.0, 0.0],
            [6.0, 0.0],
            12.0,
            CalibrateAxis::Uniform,
        );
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
        let rot =
            align_horizontal_from_two_points(&u, [0.0, 0.0], [10.0 * rad.cos(), 10.0 * rad.sin()]);
        assert!((rot - (-2.5)).abs() < 1e-3);

        // Shift origin so clicked (1.5, -2.0) lands at (0, 0)
        let next_orig = shift_origin_to_world_zero(&u, [1.5, -2.0]);
        assert!((next_orig[0] - 1.5).abs() < 1e-4 && (next_orig[1] - 6.0).abs() < 1e-4);
    }

    #[test]
    fn clip_segment_aabb_handles_inside_outside_and_partial() {
        let rect = [-2.0, -1.0, 2.0, 1.0];
        // Fully inside
        assert_eq!(
            clip_segment_aabb([-1.0, 0.0], [1.0, 0.5], rect),
            Some(([-1.0, 0.0], [1.0, 0.5]))
        );
        // Fully outside
        assert_eq!(clip_segment_aabb([-5.0, 2.0], [5.0, 2.0], rect), None);
        // Diagonal crossing left and top edges
        let (a, b) = clip_segment_aabb([-4.0, -1.0], [0.0, 3.0], rect).expect("clipped");
        assert!((a[0] - (-2.0)).abs() < 1e-4 && (a[1] - 1.0).abs() < 1e-4);
        assert!((b[0] - (-2.0)).abs() < 1e-4 && (b[1] - 1.0).abs() < 1e-4);
        // Horizontal crossing both X edges
        let (ha, hb) = clip_segment_aabb([-4.0, 0.5], [4.0, 0.5], rect).expect("clipped h");
        assert!((ha[0] - (-2.0)).abs() < 1e-4 && (hb[0] - 2.0).abs() < 1e-4);
    }

    #[test]
    fn subtract_and_filter_crops_split_segments_cleanly() {
        let ex = [-1.0, -1.0, 1.0, 1.0];
        // Segment crossing the exclusion box yields 2 sub-segments
        let parts = subtract_segment_aabb([-3.0, 0.0], [3.0, 0.0], ex);
        assert_eq!(parts.len(), 2);
        assert!((parts[0].0[0] - (-3.0)).abs() < 1e-4 && (parts[0].1[0] - (-1.0)).abs() < 1e-4);
        assert!((parts[1].0[0] - 1.0).abs() < 1e-4 && (parts[1].1[0] - 3.0).abs() < 1e-4);

        // Segment completely inside exclusion box is removed
        assert!(subtract_segment_aabb([-0.5, 0.0], [0.5, 0.0], ex).is_empty());

        // Inclusion crop [-2, -2, 2, 2] minus [0, -2, 2, 2] leaves [-2, 0] -> [0, 0]
        let filtered = filter_segment_crops(
            [-4.0, 0.0],
            [4.0, 0.0],
            Some([-2.0, -2.0, 2.0, 2.0]),
            &[[0.0, -2.0, 2.0, 2.0]],
        );
        assert_eq!(filtered.len(), 1);
        assert!((filtered[0].0[0] - (-2.0)).abs() < 1e-4 && filtered[0].1[0].abs() < 1e-4);
    }
}
