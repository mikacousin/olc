//! Export views to 2D vector drawings: SVG (pivot format) and PDF 1.4.
//!
//! Generates millimeter-exact SVG and PDF light plots with Vectorworks-style
//! layers, fixture symbols, Label Legend, graphical scale bar, Instrument
//! Summary, and Title Block — zero external dependencies.

pub mod focus_notes;
mod footprint;
mod pdf;

use std::collections::{BTreeMap, HashMap};

/// Count passive accessories across printable fixtures for paperwork / SVG export.
pub fn build_accessories_summary(fixtures: &[&Fixture]) -> Vec<(String, usize)> {
    let display_name = |key: &str| -> String {
        match key.to_ascii_lowercase().as_str() {
            "barndoor" => "Barndoor".to_string(),
            "iris" => "Iris".to_string(),
            "gobo_holder" => "Gobo Holder".to_string(),
            "top_hat" => "Top Hat".to_string(),
            "half_hat" => "Half Hat".to_string(),
            "eggcrate" => "Eggcrate".to_string(),
            "color_frame" => "Color Frame".to_string(),
            "safety_bond" => "Safety Bond".to_string(),
            other => other.to_string(),
        }
    };
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for f in fixtures {
        let mut has_frame = false;
        for acc in &f.accessories {
            if acc.eq_ignore_ascii_case("color_frame") {
                has_frame = true;
            }
            let lbl = display_name(acc);
            *counts.entry(lbl).or_insert(0) += 1;
        }
        if !has_frame && !f.gel.trim().is_empty() {
            *counts.entry("Color Frame".to_string()).or_insert(0) += 1;
        }
    }
    counts.into_iter().collect()
}
use std::fmt::Write as _;
use std::sync::Arc;

use pdf::{build_pdf_document, FontKind, PdfPageCanvas, TextAlign};
use viz_core::{
    Fixture, FixtureModel3D, FixtureShape, Paper, Patch, SceneryMesh, TiltConvention, View,
};

pub use focus_notes::{
    collect_focus_notes, project_beam_footprint_xy, render_focus_notes_cards_pdf,
    render_focus_notes_csv, render_focus_notes_table_pdf, CardPlanScale, FocusNoteRow,
    FocusNotesGroupBy, FocusNotesOptions,
};
pub use footprint::{compute_model_footprint, convex_hull_2d, ModelFootprint2D};
pub use pdf::MM_TO_PT;

/// Drawing area size in paper millimeters for a view.
pub fn drawing_size_mm(view: &View) -> (f32, f32) {
    view.paper.size_mm()
}

/// Convert a real-world length (meters) to millimeters on paper.
pub fn world_to_paper_mm(meters: f32, scale: u32) -> f32 {
    meters * 1000.0 / scale as f32
}

/// Orthographic projection plane for 2D plan / elevation / section views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlanProjection {
    /// Top-down ground plan: horizontal = X (SL/SR), vertical = Y (DS/US).
    #[default]
    Top,
    /// Front elevation: horizontal = X (SL/SR), vertical = Z (height).
    Front,
    /// Side section: horizontal = Y (DS/US), vertical = Z (height).
    Side,
}

impl PlanProjection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Front => "Front",
            Self::Side => "Side",
        }
    }

    pub fn axis_labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Top => ("CL (X=0)", "PL (Y=0)"),
            Self::Front => ("CL (X=0)", "Floor (Z=0)"),
            Self::Side => ("PL (Y=0)", "Floor (Z=0)"),
        }
    }

    /// Project a 3D world point `[x, y, z]` onto 2D plane coordinates `[u, v]`.
    pub fn project(self, p: [f32; 3]) -> [f32; 2] {
        match self {
            Self::Top => [p[0], p[1]],
            Self::Front => [p[0], p[2]],
            Self::Side => [p[1], p[2]],
        }
    }

    /// Map edited 2D plane coordinates `[u, v]` back into 3D, preserving the depth axis.
    pub fn unproject(self, uv: [f32; 2], orig: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Top => [uv[0], uv[1], orig[2]],
            Self::Front => [uv[0], orig[1], uv[1].max(0.0)],
            Self::Side => [orig[0], uv[0], uv[1].max(0.0)],
        }
    }
}

/// Architectural scale for light plot export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportScale {
    #[default]
    Auto,
    Fixed(u32),
}

impl ExportScale {
    pub fn label(self) -> String {
        match self {
            Self::Auto => "Auto".to_string(),
            Self::Fixed(s) => format!("1:{s}"),
        }
    }

    /// Resolve a concrete denominator (e.g. `50` for 1:50) fitting `scene_w_m × scene_h_m`
    /// inside `draw_w_mm × draw_h_mm`.
    pub fn resolve(self, scene_w_m: f32, scene_h_m: f32, draw_w_mm: f32, draw_h_mm: f32) -> u32 {
        if let Self::Fixed(s) = self {
            return s.max(1);
        }
        const STANDARD: &[u32] = &[25, 50, 75, 100, 150, 200, 250, 500];
        let min_scale_w = (scene_w_m.max(1.0) * 1000.0) / draw_w_mm.max(10.0);
        let min_scale_h = (scene_h_m.max(1.0) * 1000.0) / draw_h_mm.max(10.0);
        let needed = min_scale_w.max(min_scale_h);
        for &s in STANDARD {
            if s as f32 >= needed {
                return s;
            }
        }
        500
    }
}

/// Title block metadata printed in the bottom-right corner of the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleBlock {
    pub title: String,
    pub venue: String,
    pub designer: String,
    pub date: String,
}

impl Default for TitleBlock {
    fn default() -> Self {
        Self {
            title: "Lighting Plot".to_string(),
            venue: String::new(),
            designer: String::new(),
            date: String::new(),
        }
    }
}

/// Placement mode for the Gel Cut List in exported lighting plots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GelCutListMode {
    /// Draw on the plot sheet if all filters fit; otherwise add dedicated PDF page(s)
    /// (or multi-column layout in single-page SVG).
    #[default]
    Auto,
    /// Always place the Gel Cut List on dedicated PDF page(s) (multi-column in SVG).
    DedicatedPage,
    /// Do not render the Gel Cut List.
    Off,
}

/// Configuration for `render_plan_svg` and `render_plan_pdf`.
#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub paper: Paper,
    pub scale: ExportScale,
    pub projection: PlanProjection,
    pub title_block: TitleBlock,
    pub show_channel: bool,
    pub show_address: bool,
    pub show_gel: bool,
    pub show_z_height: bool,
    pub show_angles: bool,
    pub tilt_convention: TiltConvention,
    pub show_focus_lines: bool,
    pub show_pipes: bool,
    pub show_scenery: bool,
    pub show_drapery: bool,
    pub show_summary: bool,
    pub gel_cut_list: GelCutListMode,
    /// Optional GDTF 3D models keyed by `fixture.gdtf` for real-scale 2D footprints.
    pub gdtf_models: HashMap<String, Arc<FixtureModel3D>>,
    /// Optional vector underlay segments `(projection, world_a, world_b, hex_color)` in meters.
    pub underlay_lines: Vec<(PlanProjection, [f32; 2], [f32; 2], String)>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            paper: Paper::A3,
            scale: ExportScale::Auto,
            projection: PlanProjection::Top,
            title_block: TitleBlock::default(),
            show_channel: true,
            show_address: true,
            show_gel: true,
            show_z_height: false,
            show_angles: false,
            tilt_convention: TiltConvention::default(),
            show_focus_lines: false,
            show_pipes: true,
            show_scenery: true,
            show_drapery: true,
            show_summary: true,
            gel_cut_list: GelCutListMode::Auto,
            gdtf_models: HashMap::new(),
            underlay_lines: Vec::new(),
        }
    }
}

/// Escape text for safe inclusion in XML/SVG attributes and text nodes.
pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn paper_name(paper: Paper) -> &'static str {
    match paper {
        Paper::A4 => "A4",
        Paper::A3 => "A3",
        Paper::A2 => "A2",
        Paper::A1 => "A1",
        Paper::A0 => "A0",
    }
}

/// Shared 2D vector drawing abstraction (sheet millimeters, top-left origin)
/// implemented by both `SvgCanvas` and `PdfPageCanvas`.
trait VectorCanvas {
    fn begin_layer(&mut self, id: &str);
    fn end_layer(&mut self);
    fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32);
    fn pop_clip(&mut self);
    fn push_local(&mut self, cx: f32, cy: f32, angle_deg: f32);
    fn pop_local(&mut self);
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32, dashed: bool);
    fn local_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32);
    fn rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    );
    fn local_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    );
    fn polygon(
        &mut self,
        pts: &[(f32, f32)],
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        local: bool,
    );
    fn circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        local: bool,
    );
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        font: FontKind,
        size_mm: f32,
        align: TextAlign,
        color: &str,
    );
}

struct SvgCanvas {
    out: String,
}

impl SvgCanvas {
    fn new(pw: f32, ph: f32, draw_x: f32, draw_y: f32, draw_w: f32, draw_h: f32) -> Self {
        let mut out = String::with_capacity(16 * 1024);
        let _ = writeln!(out, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        let _ = writeln!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{pw:.1}mm\" height=\"{ph:.1}mm\" viewBox=\"0 0 {pw:.1} {ph:.1}\">"
        );
        let _ = writeln!(out, "  <defs>");
        let _ = writeln!(
            out,
            "    <clipPath id=\"plan-clip\"><rect x=\"{draw_x:.2}\" y=\"{draw_y:.2}\" width=\"{draw_w:.2}\" height=\"{draw_h:.2}\"/></clipPath>"
        );
        let _ = writeln!(out, "  </defs>");
        let _ = writeln!(
            out,
            "  <style>text {{ font-family: 'Liberation Sans', Arial, sans-serif; }} .mono {{ font-family: 'Liberation Mono', monospace; }}</style>"
        );
        Self { out }
    }

    fn finish(mut self) -> String {
        let _ = writeln!(self.out, "</svg>");
        self.out
    }
}

impl VectorCanvas for SvgCanvas {
    fn begin_layer(&mut self, id: &str) {
        let _ = writeln!(self.out, "  <g id=\"{id}\">");
    }

    fn end_layer(&mut self) {
        let _ = writeln!(self.out, "  </g>");
    }

    fn push_clip(&mut self, _x: f32, _y: f32, _w: f32, _h: f32) {
        let _ = writeln!(self.out, "  <g clip-path=\"url(#plan-clip)\">");
    }

    fn pop_clip(&mut self) {
        let _ = writeln!(self.out, "  </g>");
    }

    fn push_local(&mut self, cx: f32, cy: f32, angle_deg: f32) {
        // World-aligned local frame (+X right, +Y up/front, +angle CCW matching 3D mat4_rot_z)
        let rot = if angle_deg.abs() < 1e-4 { 0.0 } else { -angle_deg };
        let _ = writeln!(
            self.out,
            "    <g transform=\"translate({cx:.2},{cy:.2}) rotate({rot:.1}) scale(1,-1)\">"
        );
    }

    fn pop_local(&mut self) {
        let _ = writeln!(self.out, "    </g>");
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32, dashed: bool) {
        let dash = if dashed {
            " stroke-dasharray=\"1.5,1.0\""
        } else {
            ""
        };
        let _ = writeln!(
            self.out,
            "    <line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"{stroke}\" stroke-width=\"{width:.2}\"{dash}/>"
        );
    }

    fn local_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32) {
        self.line(x1, y1, x2, y2, stroke, width, false);
    }

    fn rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    ) {
        let f = fill.unwrap_or("none");
        let s_attr = match stroke {
            Some((s, sw)) => format!(" stroke=\"{s}\" stroke-width=\"{sw:.2}\""),
            None => String::new(),
        };
        let _ = writeln!(
            self.out,
            "    <rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" fill=\"{f}\"{s_attr}/>"
        );
    }

    fn local_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    ) {
        self.rect(x, y, w, h, fill, stroke);
    }

    fn polygon(
        &mut self,
        pts: &[(f32, f32)],
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        _local: bool,
    ) {
        if pts.len() < 3 {
            return;
        }
        let mut pstr = String::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i > 0 {
                pstr.push(' ');
            }
            let _ = write!(pstr, "{x:.2},{y:.2}");
        }
        let f = fill.unwrap_or("none");
        let s_attr = match stroke {
            Some((s, sw)) => format!(" stroke=\"{s}\" stroke-width=\"{sw:.2}\""),
            None => String::new(),
        };
        let _ = writeln!(
            self.out,
            "    <polygon points=\"{pstr}\" fill=\"{f}\"{s_attr}/>"
        );
    }

    fn circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        _local: bool,
    ) {
        let f = fill.unwrap_or("none");
        let s_attr = match stroke {
            Some((s, sw)) => format!(" stroke=\"{s}\" stroke-width=\"{sw:.2}\""),
            None => String::new(),
        };
        let _ = writeln!(
            self.out,
            "    <circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"{r:.2}\" fill=\"{f}\"{s_attr}/>"
        );
    }

    fn text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        font: FontKind,
        size_mm: f32,
        align: TextAlign,
        color: &str,
    ) {
        if text.is_empty() {
            return;
        }
        let class = match font {
            FontKind::Mono => " class=\"mono\"",
            FontKind::Sans | FontKind::SansBold => "",
        };
        let weight = if font == FontKind::SansBold {
            " font-weight=\"bold\""
        } else {
            ""
        };
        let anchor = match align {
            TextAlign::Start => "",
            TextAlign::Center => " text-anchor=\"middle\"",
            TextAlign::End => " text-anchor=\"end\"",
        };
        let escaped = xml_escape(text);
        let _ = writeln!(
            self.out,
            "    <text x=\"{x:.2}\" y=\"{y:.2}\"{class} font-size=\"{size_mm:.2}\"{weight}{anchor} fill=\"{color}\">{escaped}</text>"
        );
    }
}

impl VectorCanvas for PdfPageCanvas {
    fn begin_layer(&mut self, _id: &str) {}
    fn end_layer(&mut self) {}

    fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.push_clip_rect(x, y, w, h);
    }

    fn pop_clip(&mut self) {
        self.pop_state();
    }

    fn push_local(&mut self, cx: f32, cy: f32, angle_deg: f32) {
        self.push_local_transform(cx, cy, angle_deg);
    }

    fn pop_local(&mut self) {
        self.pop_state();
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32, dashed: bool) {
        PdfPageCanvas::line(self, x1, y1, x2, y2, stroke, width, dashed);
    }

    fn local_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32) {
        PdfPageCanvas::local_line(self, x1, y1, x2, y2, stroke, width);
    }

    fn rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    ) {
        PdfPageCanvas::rect(self, x, y, w, h, fill, stroke);
    }

    fn local_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    ) {
        PdfPageCanvas::local_rect(self, x, y, w, h, fill, stroke);
    }

    fn polygon(
        &mut self,
        pts: &[(f32, f32)],
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        local: bool,
    ) {
        PdfPageCanvas::polygon(self, pts, fill, stroke, local);
    }

    fn circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        local: bool,
    ) {
        PdfPageCanvas::circle(self, cx, cy, r, fill, stroke, local);
    }

    fn text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        font: FontKind,
        size_mm: f32,
        align: TextAlign,
        color: &str,
    ) {
        PdfPageCanvas::text(self, x, y, text, font, size_mm, align, color);
    }
}

struct ExportPipe {
    y: f32,
    z: f32,
    x_min: f32,
    x_max: f32,
}

fn detect_pipes(fixtures: &[Fixture]) -> Vec<ExportPipe> {
    struct Cluster {
        sum_y: f32,
        sum_z: f32,
        x_min: f32,
        x_max: f32,
        count: usize,
    }
    let mut clusters: Vec<Cluster> = Vec::new();
    for f in fixtures {
        if f.position.z <= 1.0 {
            continue;
        }
        let mut matched = false;
        for c in &mut clusters {
            let ay = c.sum_y / c.count as f32;
            let az = c.sum_z / c.count as f32;
            if (f.position.y - ay).abs() <= 0.15 && (f.position.z - az).abs() <= 0.25 {
                c.sum_y += f.position.y;
                c.sum_z += f.position.z;
                c.x_min = c.x_min.min(f.position.x);
                c.x_max = c.x_max.max(f.position.x);
                c.count += 1;
                matched = true;
                break;
            }
        }
        if !matched {
            clusters.push(Cluster {
                sum_y: f.position.y,
                sum_z: f.position.z,
                x_min: f.position.x,
                x_max: f.position.x,
                count: 1,
            });
        }
    }
    clusters
        .into_iter()
        .filter(|c| c.count >= 2 && (c.x_max - c.x_min) >= 0.2)
        .map(|c| ExportPipe {
            y: c.sum_y / c.count as f32,
            z: c.sum_z / c.count as f32,
            x_min: c.x_min - 0.45,
            x_max: c.x_max + 0.45,
        })
        .collect()
}

fn fixture_angle_deg(f: &Fixture, proj: PlanProjection) -> f32 {
    if f.fixture_type == viz_core::FixtureType::MovingHead || f.is_atmospheric() {
        return match proj {
            PlanProjection::Top => f.orientation.yaw,
            PlanProjection::Front | PlanProjection::Side => {
                if f.orientation.roll.abs() > 90.0 {
                    180.0
                } else {
                    0.0
                }
            }
        };
    }
    let p = proj.project([f.position.x, f.position.y, f.position.z]);
    let t = proj.project([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
    let du = t[0] - p[0];
    let dv = t[1] - p[1];
    if du * du + dv * dv > 0.01 {
        dv.atan2(du).to_degrees() - 90.0
    } else if proj == PlanProjection::Top {
        f.orientation.yaw
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_symbol<C: VectorCanvas>(
    canvas: &mut C,
    shape: FixtureShape,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    r: f32,
    scale_xy: (f32, f32),
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: &str,
) {
    if shape == FixtureShape::Par64 {
        draw_par64_symbol(canvas, cx, cy, angle_deg, r, beam_ratio, beam_rot_deg, fill);
        return;
    }
    let (body_s, barrel_s) = scale_xy;
    canvas.push_local(cx, cy, angle_deg);
    match shape {
        FixtureShape::Par64 => unreachable!(),
        FixtureShape::Pinspot => {
            let s = r * 0.64;
            let hw = s * 0.50;
            let rear_cy = -s * 0.22;
            let front_y = s * 0.72;
            let mut body = Vec::with_capacity(11);
            body.push((-hw, front_y));
            for i in 0..=8 {
                let theta = std::f32::consts::PI + (i as f32 / 8.0) * std::f32::consts::PI;
                body.push((theta.cos() * hw, rear_cy + theta.sin() * hw));
            }
            body.push((hw, front_y));
            canvas.polygon(&body, Some(fill), Some(("#1c1e24", 0.35)), true);
            canvas.local_rect(
                -s * 0.42,
                -s * 0.96,
                s * 0.84,
                s * 0.38,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.local_line(-s * 0.58, front_y, s * 0.58, front_y, "#1c1e24", 0.45);
        }
        FixtureShape::Beamlight => {
            // Vectorworks-style BT 250W / parabolic beamlight
            let s = r * 1.04;
            let front_y = s * 0.56;
            let bowl_rx = s * 0.78;
            let bowl_ry = s * 0.88;
            let mut dish = Vec::with_capacity(13);
            for i in 0..=12 {
                let theta = std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
                dish.push((theta.cos() * bowl_rx, front_y + theta.sin() * bowl_ry));
            }
            canvas.polygon(&dish, Some(fill), Some(("#1c1e24", 0.35)), true);
            // Rear 24V transformer box
            canvas.local_rect(
                -s * 0.46,
                -s * 0.78,
                s * 0.92,
                s * 0.52,
                Some(fill),
                Some(("#1c1e24", 0.24)),
            );
            // Central lamp-shield cap + stem
            let cap_r = s * 0.22;
            let cap_cy = s * 0.24;
            let mut prev = (-cap_r, cap_cy);
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let theta = std::f32::consts::PI * (1.0 - t);
                let cur = (theta.cos() * cap_r, cap_cy + theta.sin() * cap_r * 0.75);
                canvas.local_line(prev.0, prev.1, cur.0, cur.1, "#1c1e24", 0.24);
                prev = cur;
            }
            canvas.local_line(0.0, -s * 0.26, 0.0, cap_cy, "#1c1e24", 0.22);
            // Front gel-frame bar
            canvas.local_line(
                -s * 0.88,
                front_y + s * 0.14,
                s * 0.88,
                front_y + s * 0.14,
                "#1c1e24",
                0.45,
            );
        }
        FixtureShape::Pc => {
            let s = r * body_s;
            canvas.polygon(
                &[
                    (-s * 0.58, -s * 0.78),
                    (s * 0.58, -s * 0.78),
                    (s * 0.66, s * 0.56),
                    (-s * 0.66, s * 0.56),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            let steps = 8usize;
            let mut prev = (-s * 0.54, s * 0.56);
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                let cur = (
                    -s * 0.54 + s * 1.08 * t,
                    s * 0.56 + (t * std::f32::consts::PI).sin() * s * 0.24,
                );
                canvas.local_line(prev.0, prev.1, cur.0, cur.1, "#1c1e24", 0.32);
                prev = cur;
            }
            canvas.local_line(-s * 0.76, s * 0.82, s * 0.76, s * 0.82, "#1c1e24", 0.45);
        }
        FixtureShape::Fresnel => {
            let s = r * body_s;
            canvas.local_rect(
                -s * 0.66,
                -s * 0.72,
                s * 1.32,
                s * 1.34,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            let rings: &[(f32, f32)] = if body_s > 1.25 {
                &[(0.02, 0.54), (0.20, 0.46), (0.38, 0.36), (0.54, 0.22)]
            } else {
                &[(0.14, 0.50), (0.34, 0.40), (0.52, 0.26)]
            };
            for &(y_off, half_w) in rings {
                canvas.local_line(
                    -s * half_w,
                    s * y_off,
                    s * half_w,
                    s * y_off,
                    "#1c1e24",
                    0.22,
                );
            }
            canvas.local_line(-s * 0.80, s * 0.78, s * 0.80, s * 0.78, "#1c1e24", 0.45);
        }
        FixtureShape::Profile => {
            let bs = r * body_s;
            let barrel_tip = 0.14 + 0.88 * barrel_s;
            canvas.polygon(
                &[
                    (-bs * 0.42, -bs * 1.05),
                    (bs * 0.42, -bs * 1.05),
                    (bs * 0.56, -bs * 0.18),
                    (-bs * 0.56, -bs * 0.18),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            canvas.local_rect(
                -bs * 0.58,
                -bs * 0.18,
                bs * 1.16,
                bs * 0.32,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_line(-bs * 0.84, -bs * 0.02, -bs * 0.58, -bs * 0.02, "#1c1e24", 0.30);
            canvas.local_line(bs * 0.58, -bs * 0.02, bs * 0.84, -bs * 0.02, "#1c1e24", 0.30);
            canvas.polygon(
                &[
                    (-bs * 0.38, bs * 0.14),
                    (bs * 0.38, bs * 0.14),
                    (bs * 0.34, bs * barrel_tip),
                    (-bs * 0.34, bs * barrel_tip),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            canvas.local_line(
                -bs * 0.54,
                bs * (barrel_tip + 0.06),
                bs * 0.54,
                bs * (barrel_tip + 0.06),
                "#1c1e24",
                0.45,
            );
        }
        FixtureShape::Cyc => {
            let steps = 8usize;
            let mut body = Vec::with_capacity(steps + 3);
            body.push((-r * 1.05, r * 0.48));
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let lx = -1.05 + 2.10 * t;
                let ly = -0.34 - (t * std::f32::consts::PI).sin() * 0.28;
                body.push((r * lx, r * ly));
            }
            body.push((r * 1.05, r * 0.48));
            canvas.polygon(&body, Some(fill), Some(("#1c1e24", 0.35)), true);
            for y_off in [-0.14f32, 0.08, 0.28] {
                canvas.local_line(-r * 0.88, r * y_off, r * 0.88, r * y_off, "#1c1e24", 0.22);
            }
            canvas.local_line(-r * 1.12, r * 0.54, r * 1.12, r * 0.54, "#1c1e24", 0.45);
        }
        FixtureShape::Fogger => {
            canvas.local_rect(
                -r * 0.62,
                -r * 0.92,
                r * 1.24,
                r * 1.50,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_rect(
                -r * 0.46,
                -r * 0.82,
                r * 0.92,
                r * 0.54,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.polygon(
                &[
                    (-r * 0.24, r * 0.58),
                    (r * 0.24, r * 0.58),
                    (r * 0.14, r * 0.86),
                    (-r * 0.14, r * 0.86),
                ],
                Some(fill),
                Some(("#1c1e24", 0.32)),
                true,
            );
            for dx in [-0.30f32, 0.0, 0.30] {
                canvas.local_line(
                    r * dx * 0.5,
                    r * 0.94,
                    r * (dx + 0.08),
                    r * 1.12,
                    "#1c1e24",
                    0.22,
                );
                canvas.local_line(
                    r * (dx + 0.08),
                    r * 1.12,
                    r * (dx - 0.06),
                    r * 1.30,
                    "#1c1e24",
                    0.22,
                );
            }
        }
        FixtureShape::Hazer => {
            canvas.local_rect(
                -r * 0.76,
                -r * 0.76,
                r * 1.52,
                r * 1.40,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_rect(
                -r * 0.52,
                -r * 0.10,
                r * 1.04,
                r * 0.58,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.local_line(-r * 0.64, r * 0.64, r * 0.64, r * 0.64, "#1c1e24", 0.45);
            for y_off in [0.84f32, 1.02, 1.20] {
                let w = 0.38 + (y_off - 0.84) * 0.55;
                canvas.local_line(-r * w, r * y_off, r * w, r * y_off, "#1c1e24", 0.22);
            }
        }
        FixtureShape::Blinder4 => {
            canvas.local_rect(
                -r * 1.05,
                -r * 0.46,
                r * 2.10,
                r * 0.92,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            for x in [-0.525f32, 0.0, 0.525] {
                canvas.local_line(r * x, -r * 0.46, r * x, r * 0.46, "#1c1e24", 0.22);
            }
            canvas.local_line(-r * 1.05, 0.0, r * 1.05, 0.0, "#1c1e24", 0.22);
            canvas.local_line(-r * 1.05, r * 0.46, r * 1.05, r * 0.46, "#1c1e24", 0.45);
        }
        FixtureShape::LedBar => {
            canvas.local_rect(
                -r * 1.55,
                -r * 0.26,
                r * 3.10,
                r * 0.52,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            for i in 0..6 {
                let lx = -1.25 + (i as f32) * 0.50;
                canvas.circle(r * lx, r * 0.02, r * 0.14, None, Some(("#1c1e24", 0.22)), true);
            }
            canvas.local_line(-r * 1.55, r * 0.26, r * 1.55, r * 0.26, "#1c1e24", 0.45);
        }
        FixtureShape::Strobe => {
            canvas.local_rect(
                -r * 1.05,
                -r * 0.48,
                r * 2.10,
                r * 0.96,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_line(-r * 1.05, r * 0.48, r * 1.05, r * 0.48, "#1c1e24", 0.45);
            canvas.local_line(-r * 0.18, -r * 0.32, r * 0.16, -r * 0.02, "#1c1e24", 0.28);
            canvas.local_line(r * 0.16, -r * 0.02, -r * 0.12, r * 0.04, "#1c1e24", 0.28);
            canvas.local_line(-r * 0.12, r * 0.04, r * 0.22, r * 0.34, "#1c1e24", 0.28);
        }
        FixtureShape::MovingHead => {
            let s = r * 0.85;
            canvas.local_rect(-s, -s, s * 2.0, s * 2.0, Some(fill), Some(("#1c1e24", 0.35)));
            // Rear LCD / connector bar (-local Y)
            canvas.local_rect(
                -r * 0.40,
                -s,
                r * 0.80,
                r * 0.22,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.circle(0.0, 0.0, r * 0.52, None, Some(("#1c1e24", 0.30)), true);
            // Prominent FRONT triangle (+local Y = +Tilt direction)
            canvas.polygon(
                &[(-r * 0.30, r * 0.62), (0.0, r * 1.15), (r * 0.30, r * 0.62)],
                Some("#1c1e24"),
                Some(("#1c1e24", 0.25)),
                true,
            );
        }
        FixtureShape::LedPar => {
            canvas.circle(0.0, 0.0, r * 0.85, Some(fill), Some(("#1c1e24", 0.35)), true);
            canvas.local_line(-r * 0.55, r * 0.45, r * 0.55, r * 0.45, "#1c1e24", 0.30);
        }
        FixtureShape::Laser => {
            canvas.local_rect(
                -r * 0.7,
                -r * 0.7,
                r * 1.4,
                r * 1.4,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.polygon(
                &[(-r * 0.3, r * 0.45), (0.0, r * 1.25), (r * 0.3, r * 0.45)],
                Some(fill),
                Some(("#1c1e24", 0.30)),
                true,
            );
        }
        FixtureShape::Generic => {
            canvas.polygon(
                &[
                    (-r * 0.45, -r * 0.95),
                    (r * 0.45, -r * 0.95),
                    (r * 0.78, r * 0.85),
                    (-r * 0.78, r * 0.85),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
        }
    }
    canvas.pop_local();
}

#[allow(clippy::too_many_arguments)]
fn draw_par64_symbol<C: VectorCanvas>(
    canvas: &mut C,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    r: f32,
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: &str,
) {
    canvas.push_local(cx, cy, angle_deg);
    let half_w = r * 0.56;
    let rear_cy = -r * 0.36;
    let front_y = r * 0.78;

    // 1. Barrel + semicircular rear cap
    let arc_steps = 10usize;
    let mut body = Vec::with_capacity(arc_steps + 3);
    body.push((-half_w, front_y));
    for i in 0..=arc_steps {
        let theta = std::f32::consts::PI + (i as f32 / arc_steps as f32) * std::f32::consts::PI;
        body.push((theta.cos() * half_w, rear_cy + theta.sin() * half_w));
    }
    body.push((half_w, front_y));
    canvas.polygon(&body, Some(fill), Some(("#1c1e24", 0.35)), true);

    // 2. Rear cap seam line
    canvas.local_line(-half_w, rear_cy, half_w, rear_cy, "#1c1e24", 0.22);

    // 3. Protruding square gel-frame holder (wider than barrel)
    let frame_w = r * 0.74;
    canvas.local_rect(
        -frame_w,
        front_y,
        frame_w * 2.0,
        r * 0.18,
        Some(fill),
        Some(("#1c1e24", 0.35)),
    );

    // 4. Ovality major-axis indicator inside barrel when elliptical
    if beam_ratio > 1.05 && r >= 1.8 {
        let (sr, cr) = beam_rot_deg.to_radians().sin_cos();
        let axis_r = r * 0.34;
        let cy_bar = r * 0.18;
        canvas.local_line(
            -sr * axis_r,
            cy_bar + cr * axis_r,
            sr * axis_r,
            cy_bar - cr * axis_r,
            "#1c1e24",
            0.22,
        );
    }
    canvas.pop_local();
}

fn draw_footprint_symbol<C: VectorCanvas>(
    canvas: &mut C,
    fp: &ModelFootprint2D,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    mm_per_m: f32,
    fill: &str,
) {
    canvas.push_local(cx, cy, angle_deg);
    let outer: Vec<(f32, f32)> = fp
        .outline
        .iter()
        .map(|&[u, v]| (u * mm_per_m, v * mm_per_m))
        .collect();
    if !fp.svg_strokes.is_empty() {
        // Niveau 1: soft fill on outer hull + individual SVG segments (no miter spikes)
        canvas.polygon(&outer, Some(fill), None, true);
        for poly in &fp.svg_strokes {
            let pts: Vec<(f32, f32)> = poly
                .points
                .iter()
                .map(|&[u, v]| (u * mm_per_m, v * mm_per_m))
                .collect();
            for seg in pts.windows(2) {
                canvas.local_line(seg[0].0, seg[0].1, seg[1].0, seg[1].1, "#1c1e24", 0.25);
            }
            if poly.closed && pts.len() >= 3 {
                let last = pts[pts.len() - 1];
                canvas.local_line(last.0, last.1, pts[0].0, pts[0].1, "#1c1e24", 0.25);
            }
        }
    } else {
        // Niveau 2: 3D-projected outer & head convex hulls + front-edge tick
        canvas.polygon(&outer, Some(fill), Some(("#1c1e24", 0.35)), true);
        if fp.head_outline.len() >= 3 {
            let inner: Vec<(f32, f32)> = fp
                .head_outline
                .iter()
                .map(|&[u, v]| (u * mm_per_m, v * mm_per_m))
                .collect();
            canvas.polygon(&inner, None, Some(("#1c1e24", 0.25)), true);
        }
        let front_r = fp.max_v.max(0.10) * mm_per_m;
        canvas.local_line(0.0, front_r * 0.75, 0.0, front_r * 1.15, "#1c1e24", 0.30);
    }
    canvas.pop_local();
}

fn draw_plan_sheet<C: VectorCanvas>(
    canvas: &mut C,
    patch: &Patch,
    scenery: &[SceneryMesh],
    opts: &ExportOptions,
    for_pdf: bool,
) -> bool {
    let mut needs_dedicated_gel_page = false;
    let (pw, ph) = opts.paper.size_mm();
    let margin = 10.0f32;
    let tb_w = 88.0f32.min((pw - 2.0 * margin) * 0.32);
    let tb_h = 34.0f32;
    let draw_x = margin + 4.0;
    let draw_y = margin + 4.0;
    let draw_w = (pw - 2.0 * margin - 8.0).max(40.0);
    let draw_h = (ph - 2.0 * margin - 8.0).max(40.0);

    let half_w = patch.stage.width * 0.5;
    let half_d = patch.stage.depth * 0.5;
    let (mut min_u, mut max_u, mut min_v, mut max_v) = match opts.projection {
        PlanProjection::Top => (-half_w, half_w, -half_d, half_d),
        PlanProjection::Front => (-half_w, half_w, 0.0, 8.0),
        PlanProjection::Side => (-half_d, half_d, 0.0, 8.0),
    };
    for f in &patch.fixtures {
        if !f.placed {
            continue;
        }
        let uv = opts.projection.project([f.position.x, f.position.y, f.position.z]);
        min_u = min_u.min(uv[0] - 0.8);
        max_u = max_u.max(uv[0] + 0.8);
        min_v = min_v.min(uv[1] - 0.8);
        max_v = max_v.max(uv[1] + 0.8);
    }

    let scene_w = (max_u - min_u).max(2.0);
    let scene_h = (max_v - min_v).max(2.0);
    let scale = opts.scale.resolve(scene_w + 1.5, scene_h + 1.5, draw_w, draw_h);
    let mm_per_m = 1000.0 / scale as f32;
    let center_u = (min_u + max_u) * 0.5;
    let center_v = (min_v + max_v) * 0.5;
    let vp_cx = draw_x + draw_w * 0.5;
    let vp_cy = draw_y + draw_h * 0.5;

    let to_mm = |uv: [f32; 2]| -> (f32, f32) {
        (
            vp_cx + (uv[0] - center_u) * mm_per_m,
            vp_cy - (uv[1] - center_v) * mm_per_m,
        )
    };

    let eff_layers = patch.effective_layers();
    let layer_is_printable = |id: &str| -> bool {
        eff_layers
            .iter()
            .find(|l| l.id == id)
            .or_else(|| eff_layers.iter().find(|l| l.id == viz_core::LAYER_LIGHTING))
            .map(|l| l.printable && l.visibility != viz_core::LayerVisibility::Hidden)
            .unwrap_or(true)
    };
    let layer_order_of = |id: &str| -> i32 {
        eff_layers
            .iter()
            .find(|l| l.id == id)
            .map(|l| l.order)
            .unwrap_or(40)
    };
    let mut printable_fixtures: Vec<&Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| f.placed && layer_is_printable(f.effective_layer()))
        .collect();
    printable_fixtures.sort_by_key(|f| layer_order_of(f.effective_layer()));

    // 1. Sheet background and technical border
    canvas.begin_layer("layer-sheet");
    canvas.rect(0.0, 0.0, pw, ph, Some("#ffffff"), None);
    canvas.rect(
        margin,
        margin,
        pw - 2.0 * margin,
        ph - 2.0 * margin,
        None,
        Some(("#1c1e24", 0.6)),
    );
    canvas.end_layer();

    // Clipped drawing layers
    canvas.push_clip(draw_x, draw_y, draw_w, draw_h);

    // 2. Metric grid (aligned to Stage User Origin)
    canvas.begin_layer("layer-grid");
    if layer_is_printable(viz_core::LAYER_STAGE) {
        let spacing = patch.stage.grid_spacing.max(0.5);
        let [u_orig, v_orig] = match opts.projection {
            PlanProjection::Top => patch.stage.user_origin,
            PlanProjection::Front => [patch.stage.user_origin[0], 0.0],
            PlanProjection::Side => [patch.stage.user_origin[1], 0.0],
        };
        let u0 = ((min_u - u_orig) / spacing).floor() as i32;
        let u1 = ((max_u - u_orig) / spacing).ceil() as i32;
        for iu in u0..=u1 {
            let u = u_orig + iu as f32 * spacing;
            let (x, y_top) = to_mm([u, max_v]);
            let (_, y_bot) = to_mm([u, min_v]);
            let (stroke, sw) = if iu == 0 { ("#37914b", 0.35) } else { ("#dcdee2", 0.2) };
            canvas.line(x, y_top, x, y_bot, stroke, sw, false);
        }
        let v0 = ((min_v - v_orig) / spacing).floor() as i32;
        let v1 = ((max_v - v_orig) / spacing).ceil() as i32;
        for iv in v0..=v1 {
            let v = v_orig + iv as f32 * spacing;
            let (x_l, y) = to_mm([min_u, v]);
            let (x_r, _) = to_mm([max_u, v]);
            let (stroke, sw) = if iv == 0 { ("#be4141", 0.35) } else { ("#dcdee2", 0.2) };
            canvas.line(x_l, y, x_r, y, stroke, sw, false);
        }
    }
    canvas.end_layer();

    // 2b. Vector underlay segments (DWG/DXF) matching current projection
    if !opts.underlay_lines.is_empty() && layer_is_printable(viz_core::LAYER_UNDERLAY) {
        canvas.begin_layer("layer-underlay");
        for (proj, a, b, hex) in &opts.underlay_lines {
            if *proj != opts.projection {
                continue;
            }
            let (x0, y0) = to_mm(*a);
            let (x1, y1) = to_mm(*b);
            canvas.line(x0, y0, x1, y1, hex.as_str(), 0.12, false);
        }
        canvas.end_layer();
    }

    // 3. Stage outline
    canvas.begin_layer("layer-stage");
    if patch.stage.enabled && layer_is_printable(viz_core::LAYER_STAGE) {
        match opts.projection {
            PlanProjection::Top => {
                let (x0, y0) = to_mm([-half_w, half_d]);
                let (x1, y1) = to_mm([half_w, -half_d]);
                canvas.rect(
                    x0,
                    y0,
                    (x1 - x0).abs(),
                    (y1 - y0).abs(),
                    None,
                    Some(("#3c3e44", 0.55)),
                );
            }
            PlanProjection::Front => {
                let (x0, y0) = to_mm([-half_w, 0.0]);
                let (x1, _) = to_mm([half_w, 0.0]);
                canvas.line(x0, y0, x1, y0, "#3c3e44", 0.6, false);
            }
            PlanProjection::Side => {
                let (x0, y0) = to_mm([-half_d, 0.0]);
                let (x1, _) = to_mm([half_d, 0.0]);
                canvas.line(x0, y0, x1, y0, "#3c3e44", 0.6, false);
            }
        }
    }
    canvas.end_layer();

    // 4. Scenery architectural wireframe (contours & sharp creases only)
    canvas.begin_layer("layer-scenery");
    if opts.show_scenery && layer_is_printable(viz_core::LAYER_SCENERY) {
        for mesh in scenery {
            if !layer_is_printable(mesh.effective_layer()) {
                continue;
            }
            for (a, b) in mesh.feature_edges(0.94) {
                let (x0, y0) = to_mm(opts.projection.project(a));
                let (x1, y1) = to_mm(opts.projection.project(b));
                canvas.line(x0, y0, x1, y1, "#91949c", 0.2, false);
            }
        }
    }
    canvas.end_layer();

    // 4a. Parametric Stage Decks, Stairs & Ramps
    canvas.begin_layer("layer-decks");
    if opts.show_scenery {
        let deck_xy = |pos: [f32; 3], yaw_deg: f32, lx: f32, ly: f32| -> [f32; 2] {
            let (s, c) = yaw_deg.to_radians().sin_cos();
            [pos[0] + lx * c - ly * s, pos[1] + lx * s + ly * c]
        };
        for obj in &patch.scene_objects {
            if !obj.visible
                || !matches!(
                    obj.primitive.as_str(),
                    "stage_deck"
                        | "stairs"
                        | "ramp"
                        | "box"
                        | "wall"
                        | "cylinder"
                        | "cone"
                        | "sphere"
                        | "plane"
                        | "led_wall"
                        | "video_screen"
                        | "line_array"
                        | "speaker"
                        | "monitor"
                )
                || !layer_is_printable(obj.effective_layer())
            {
                continue;
            }
            let w = (obj.size[0] * obj.scale[0].abs()).max(0.05);
            let d = (obj.size[1] * obj.scale[1].abs()).max(0.05);
            let h = (obj.size[2] * obj.scale[2].abs()).max(0.02);
            let hx = w * 0.5;
            let hy = d * 0.5;
            let yaw = obj.rotation[2];

            if opts.projection == PlanProjection::Top {
                if matches!(obj.primitive.as_str(), "cylinder" | "cone" | "sphere") {
                    let segs = 28usize;
                    let poly: Vec<(f32, f32)> = (0..segs)
                        .map(|i| {
                            let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                            to_mm(deck_xy(obj.position, yaw, hx * a.cos(), hy * a.sin()))
                        })
                        .collect();
                    canvas.polygon(&poly, Some("#f1f5f9"), Some(("#334155", 0.35)), false);
                    let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                    canvas.line(cx - 1.0, cy, cx + 1.0, cy, "#334155", 0.25, false);
                    canvas.line(cx, cy - 1.0, cx, cy + 1.0, "#334155", 0.25, false);
                    continue;
                }
                let pts_mm: Vec<(f32, f32)> = [
                    deck_xy(obj.position, yaw, -hx, -hy),
                    deck_xy(obj.position, yaw, hx, -hy),
                    deck_xy(obj.position, yaw, hx, hy),
                    deck_xy(obj.position, yaw, -hx, hy),
                ]
                .iter()
                .map(|&p| to_mm(p))
                .collect();
                let fill_hex = if obj.primitive == "wall" { "#cbd5e1" } else { "#f1f5f9" };
                canvas.polygon(&pts_mm, Some(fill_hex), Some(("#334155", 0.35)), false);
                match obj.primitive.as_str() {
                    "stage_deck" => {
                        if obj.skirt {
                            let inset = 0.06_f32.min(hx * 0.4).min(hy * 0.4);
                            let in_mm: Vec<(f32, f32)> = [
                                deck_xy(obj.position, yaw, -hx + inset, -hy + inset),
                                deck_xy(obj.position, yaw, hx - inset, -hy + inset),
                                deck_xy(obj.position, yaw, hx - inset, hy - inset),
                                deck_xy(obj.position, yaw, -hx + inset, hy - inset),
                            ]
                            .iter()
                            .map(|&p| to_mm(p))
                            .collect();
                            canvas.polygon(&in_mm, None, Some(("#64748b", 0.2)), false);
                        }
                        canvas.line(pts_mm[0].0, pts_mm[0].1, pts_mm[2].0, pts_mm[2].1, "#94a3b8", 0.18, false);
                        canvas.line(pts_mm[1].0, pts_mm[1].1, pts_mm[3].0, pts_mm[3].1, "#94a3b8", 0.18, false);
                        let flags = obj.railings.to_ascii_uppercase();
                        for (ch, ia, ib) in [('S', 0, 1), ('E', 1, 2), ('N', 2, 3), ('W', 3, 0)] {
                            if flags.contains(ch) {
                                canvas.line(pts_mm[ia].0, pts_mm[ia].1, pts_mm[ib].0, pts_mm[ib].1, "#0f172a", 0.65, false);
                            }
                        }
                        let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                        canvas.text(
                            cx,
                            cy - 0.8,
                            &format!("{w:.1}x{d:.1}m"),
                            FontKind::Sans,
                            2.1,
                            TextAlign::Center,
                            "#1e293b",
                        );
                        canvas.text(
                            cx,
                            cy + 1.6,
                            &format!("H=+{:.2}m", obj.position[2] + h),
                            FontKind::Sans,
                            1.9,
                            TextAlign::Center,
                            "#475569",
                        );
                    }
                    "stairs" => {
                        let n_steps = if obj.step_count > 0 {
                            (obj.step_count as usize).clamp(2, 32)
                        } else {
                            ((h / 0.20).round() as usize).clamp(2, 16)
                        };
                        for s in 1..n_steps {
                            let ly = -hy + d * (s as f32 / n_steps as f32);
                            let (ax, ay) = to_mm(deck_xy(obj.position, yaw, -hx, ly));
                            let (bx, by) = to_mm(deck_xy(obj.position, yaw, hx, ly));
                            canvas.line(ax, ay, bx, by, "#475569", 0.22, false);
                        }
                        let (lx, ly) = to_mm(deck_xy(obj.position, yaw, 0.0, -hy * 0.6));
                        let (hx_mm, hy_mm) = to_mm(deck_xy(obj.position, yaw, 0.0, hy * 0.6));
                        canvas.line(lx, ly, hx_mm, hy_mm, "#1e293b", 0.3, false);
                        let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                        canvas.text(
                            cx,
                            cy + 1.2,
                            &format!("UP H={h:.2}m"),
                            FontKind::Sans,
                            1.9,
                            TextAlign::Center,
                            "#1e293b",
                        );
                    }
                    _ => {
                        if matches!(obj.primitive.as_str(), "led_wall" | "video_screen") {
                            let tag = if obj.primitive == "led_wall" { "LED" } else { "SCR" };
                            let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                            canvas.text(
                                cx,
                                cy - 1.2,
                                &format!("{tag} {w:.1}×{h:.1}m"),
                                FontKind::Sans,
                                1.9,
                                TextAlign::Center,
                                "#1e293b",
                            );
                        } else if obj.primitive == "line_array" {
                            let boxes = if obj.step_count > 0 {
                                obj.step_count
                            } else {
                                ((h / 0.35).round() as u32).clamp(3, 12)
                            };
                            let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                            canvas.text(
                                cx,
                                cy + 1.8,
                                &format!("LA ×{boxes} · Z={:.1}m", obj.position[2]),
                                FontKind::Sans,
                                1.8,
                                TextAlign::Center,
                                "#1e293b",
                            );
                        } else if obj.primitive == "ramp" {
                            let (lx, ly) = to_mm(deck_xy(obj.position, yaw, 0.0, -hy * 0.6));
                            let (hx_mm, hy_mm) = to_mm(deck_xy(obj.position, yaw, 0.0, hy * 0.6));
                            canvas.line(lx, ly, hx_mm, hy_mm, "#1e293b", 0.3, false);
                            let slope_pct = (h / d.max(0.05)) * 100.0;
                            let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                            canvas.text(
                                cx,
                                cy + 0.5,
                                &format!("H={h:.2}m ({slope_pct:.0}%)"),
                                FontKind::Sans,
                                1.9,
                                TextAlign::Center,
                                "#1e293b",
                            );
                        }
                    }
                }
            } else {
                let p0 = to_mm(opts.projection.project([obj.position[0] - hx, obj.position[1] - hy, obj.position[2]]));
                let p1 = to_mm(opts.projection.project([obj.position[0] + hx, obj.position[1] + hy, obj.position[2] + h]));
                let x_min = p0.0.min(p1.0);
                let x_max = p0.0.max(p1.0);
                let y_min = p0.1.min(p1.1);
                let y_max = p0.1.max(p1.1);
                canvas.polygon(
                    &[(x_min, y_min), (x_max, y_min), (x_max, y_max), (x_min, y_max)],
                    Some("#f1f5f9"),
                    Some(("#334155", 0.35)),
                    false,
                );
            }
        }
    }
    canvas.end_layer();

    // 4b. Parametric drapery (legs, borders, curtains, cycs, scrims)
    canvas.begin_layer("layer-drapery");
    if opts.show_drapery {
        for d in &patch.draperies {
            if !layer_is_printable(d.effective_layer()) {
                continue;
            }
            let dashed = matches!(
                d.kind,
                viz_core::DraperyKind::Border | viz_core::DraperyKind::Scrim
            );
            let stroke_col = match d.kind {
                viz_core::DraperyKind::Cyc => "#4b5568",
                viz_core::DraperyKind::Scrim => "#64748b",
                viz_core::DraperyKind::Border => "#475569",
                _ => "#222630",
            };
            match opts.projection {
                PlanProjection::Top => {
                    for poly in d.top_polylines_2d() {
                        for pair in poly.windows(2) {
                            let (x0, y0) = to_mm(pair[0]);
                            let (x1, y1) = to_mm(pair[1]);
                            canvas.line(x0, y0, x1, y1, stroke_col, 0.35, dashed);
                        }
                    }
                }
                PlanProjection::Front | PlanProjection::Side => {
                    let z_bot = d.z_bottom();
                    let z_top = d.z_top;
                    for (a, b) in d.panel_segments_2d() {
                        let p00 = to_mm(opts.projection.project([a[0], a[1], z_bot]));
                        let p10 = to_mm(opts.projection.project([b[0], b[1], z_bot]));
                        let p11 = to_mm(opts.projection.project([b[0], b[1], z_top]));
                        let p01 = to_mm(opts.projection.project([a[0], a[1], z_top]));
                        canvas.line(p00.0, p00.1, p10.0, p10.1, stroke_col, 0.3, dashed);
                        canvas.line(p10.0, p10.1, p11.0, p11.1, stroke_col, 0.3, dashed);
                        canvas.line(p11.0, p11.1, p01.0, p01.1, stroke_col, 0.3, dashed);
                        canvas.line(p01.0, p01.1, p00.0, p00.1, stroke_col, 0.3, dashed);
                    }
                }
            }
        }
    }
    canvas.end_layer();

    // 4c. Named Focus Points (crosshair target + label)
    canvas.begin_layer("layer-focus-points");
    for fp in &patch.focus_points {
        if !layer_is_printable(fp.effective_layer()) {
            continue;
        }
        let (cx, cy) = to_mm(opts.projection.project(fp.pos()));
        let r_mm = (fp.radius * 1000.0 / scale as f32).clamp(2.2, 7.5);
        let fp_col = if fp.color.trim().is_empty() {
            "#b45309"
        } else {
            fp.color.as_str()
        };
        canvas.circle(cx, cy, r_mm, None, Some((fp_col, 0.35)), false);
        canvas.line(cx - r_mm * 1.3, cy, cx + r_mm * 1.3, cy, fp_col, 0.30, false);
        canvas.line(cx, cy - r_mm * 1.3, cx, cy + r_mm * 1.3, fp_col, 0.30, false);
        if !fp.name.is_empty() {
            let lbl = if opts.projection == PlanProjection::Top {
                fp.name.clone()
            } else {
                format!("{} (Z={:.1}m)", fp.name, fp.z)
            };
            canvas.text(
                cx,
                cy - r_mm - 1.2,
                &lbl,
                FontKind::Sans,
                2.5,
                TextAlign::Center,
                fp_col,
            );
        }
    }
    canvas.end_layer();

    // 4d. Persistent 2D Dimensions, Stage Axes, Reference Markers, Callouts & Notes
    canvas.begin_layer("layer-annotations");
    let proj_tag = match opts.projection {
        PlanProjection::Top => "top",
        PlanProjection::Front => "front",
        PlanProjection::Side => "side",
    };
    for ann in &patch.annotations {
        if !ann.matches_projection(proj_tag) || !layer_is_printable(ann.effective_layer()) {
            continue;
        }
        draw_annotation_export(canvas, ann, &to_mm, opts.projection);
    }
    canvas.end_layer();

    // 5. Explicit (any orientation) + auto-detected horizontal pipes
    canvas.begin_layer("layer-pipes");
    if opts.show_pipes {
        for ep in &patch.pipes {
            if !layer_is_printable(ep.effective_layer()) {
                continue;
            }
            let stroke_col = if ep.color == "#1c1d22" {
                "#1c1d22"
            } else {
                "#3c424e"
            };
            match ep.kind {
                viz_core::PipeKind::CurvedPipe | viz_core::PipeKind::CurvedTruss => {
                    let is_truss = ep.kind == viz_core::PipeKind::CurvedTruss;
                    let sweep_rad = ep.arc_sweep_deg.abs().to_radians();
                    let arc_len = ep.arc_radius.max(0.3) * sweep_rad;
                    let segs = ((arc_len / ep.bay_length.max(0.2)).round() as usize).clamp(12, 64);
                    let pts = ep.sample_arc_points(segs, 0.0);
                    let [cx, cy, _] = ep.arc_center();
                    let half_w_m = if opts.projection == PlanProjection::Top {
                        (ep.truss_width * 0.5).max(0.08)
                    } else {
                        (ep.truss_height * 0.5).max(0.08)
                    };
                    if is_truss && opts.projection == PlanProjection::Top {
                        let inner: Vec<(f32, f32)> = pts
                            .iter()
                            .map(|p| {
                                let dx = p[0] - cx;
                                let dy = p[1] - cy;
                                let r = dx.hypot(dy).max(1e-4);
                                let ri = (r - half_w_m).max(0.05);
                                to_mm([cx + dx / r * ri, cy + dy / r * ri])
                            })
                            .collect();
                        let outer: Vec<(f32, f32)> = pts
                            .iter()
                            .map(|p| {
                                let dx = p[0] - cx;
                                let dy = p[1] - cy;
                                let r = dx.hypot(dy).max(1e-4);
                                let ro = r + half_w_m;
                                to_mm([cx + dx / r * ro, cy + dy / r * ro])
                            })
                            .collect();
                        for i in 0..pts.len().saturating_sub(1) {
                            canvas.line(inner[i].0, inner[i].1, inner[i + 1].0, inner[i + 1].1, stroke_col, 0.42, false);
                            canvas.line(outer[i].0, outer[i].1, outer[i + 1].0, outer[i + 1].1, stroke_col, 0.42, false);
                            canvas.line(inner[i].0, inner[i].1, outer[i].0, outer[i].1, stroke_col, 0.22, false);
                            if i % 2 == 0 {
                                canvas.line(inner[i].0, inner[i].1, outer[i + 1].0, outer[i + 1].1, stroke_col, 0.22, false);
                            } else {
                                canvas.line(outer[i].0, outer[i].1, inner[i + 1].0, inner[i + 1].1, stroke_col, 0.22, false);
                            }
                        }
                        if let (Some(il), Some(ol)) = (inner.last(), outer.last()) {
                            canvas.line(il.0, il.1, ol.0, ol.1, stroke_col, 0.22, false);
                        }
                    } else {
                        let mm_pts: Vec<(f32, f32)> = pts
                            .iter()
                            .map(|p| to_mm(opts.projection.project(*p)))
                            .collect();
                        let off = if is_truss {
                            (half_w_m * mm_per_m).max(0.7)
                        } else {
                            0.4
                        };
                        for pair in mm_pts.windows(2) {
                            let dx = pair[1].0 - pair[0].0;
                            let dy = pair[1].1 - pair[0].1;
                            let l = dx.hypot(dy);
                            if l > 0.05 {
                                let nx = -dy / l * off;
                                let ny = dx / l * off;
                                canvas.line(pair[0].0 + nx, pair[0].1 + ny, pair[1].0 + nx, pair[1].1 + ny, stroke_col, 0.4, false);
                                canvas.line(pair[0].0 - nx, pair[0].1 - ny, pair[1].0 - nx, pair[1].1 - ny, stroke_col, 0.4, false);
                            }
                        }
                    }
                    if opts.projection == PlanProjection::Top {
                        let (mcx, mcy) = to_mm([cx, cy]);
                        canvas.line(mcx - 1.2, mcy, mcx + 1.2, mcy, "#64748b", 0.25, false);
                        canvas.line(mcx, mcy - 1.2, mcx, mcy + 1.2, "#64748b", 0.25, false);
                    }
                    if let Some(last) = pts.last() {
                        let (lx, ly) = to_mm(opts.projection.project(*last));
                        let name_part = if ep.name.is_empty() {
                            String::new()
                        } else {
                            format!("{} · ", ep.name)
                        };
                        let lbl = format!(
                            "{name_part}Ø{:.1}m · {:.0}° · Z={:.1}m",
                            ep.arc_radius * 2.0,
                            ep.arc_sweep_deg.abs(),
                            ep.z
                        );
                        canvas.text(lx + 1.5, ly + 0.8, &lbl, FontKind::Mono, 2.3, TextAlign::Start, "#5a5f69");
                    }
                }
                viz_core::PipeKind::Ladder | viz_core::PipeKind::Boom => {
                    let is_boom = ep.kind == viz_core::PipeKind::Boom;
                    let rung_zs = ep.ladder_rung_z_levels();
                    let half_w_m = (ep.truss_width * 0.5).max(0.18);
                    let half_w_mm = (half_w_m * mm_per_m).max(1.4);
                    if opts.projection == PlanProjection::Top {
                        let (px, py) = to_mm([ep.x_min, ep.y]);
                        canvas.circle(px, py, 1.1, None, Some((stroke_col, 0.45)), false);
                        canvas.line(px - half_w_mm, py, px + half_w_mm, py, stroke_col, 0.4, false);
                        if is_boom {
                            canvas.polygon(
                                &[
                                    (px - 1.6, py - 1.6),
                                    (px + 1.6, py - 1.6),
                                    (px + 1.6, py + 1.6),
                                    (px - 1.6, py + 1.6),
                                ],
                                None,
                                Some((stroke_col, 0.3)),
                                false,
                            );
                        }
                        let lbl = if ep.name.is_empty() {
                            format!("{} H={:.1}m", ep.kind.short_badge(), ep.ladder_height)
                        } else {
                            format!("{} · H={:.1}m", ep.name, ep.ladder_height)
                        };
                        canvas.text(px + half_w_mm + 1.2, py + 0.8, &lbl, FontKind::Mono, 2.3, TextAlign::Start, "#5a5f69");
                    } else {
                        let h = ep.ladder_height.clamp(0.3, 12.0);
                        let (z_bot, z_top) = if is_boom {
                            (0.0_f32, h)
                        } else {
                            ((ep.z - h).max(0.0), ep.z)
                        };
                        let (bx, by) = to_mm(opts.projection.project([ep.x_min, ep.y, z_bot]));
                        let (tx, ty) = to_mm(opts.projection.project([ep.x_min, ep.y, z_top]));
                        if is_boom {
                            canvas.line(bx, by, tx, ty, stroke_col, 0.65, false);
                            canvas.line(bx - half_w_mm, by, bx + half_w_mm, by, stroke_col, 0.55, false);
                        } else {
                            canvas.line(bx - half_w_mm, by, tx - half_w_mm, ty, stroke_col, 0.45, false);
                            canvas.line(bx + half_w_mm, by, tx + half_w_mm, ty, stroke_col, 0.45, false);
                        }
                        for rz in &rung_zs {
                            let (rx, ry) = to_mm(opts.projection.project([ep.x_min, ep.y, *rz]));
                            canvas.line(rx - half_w_mm, ry, rx + half_w_mm, ry, stroke_col, 0.35, false);
                        }
                        let lbl = if ep.name.is_empty() {
                            format!("{} H={:.1}m", ep.kind.short_badge(), h)
                        } else {
                            format!("{} · H={:.1}m", ep.name, h)
                        };
                        canvas.text(tx + half_w_mm + 1.2, ty + 0.8, &lbl, FontKind::Mono, 2.3, TextAlign::Start, "#5a5f69");
                    }
                }
                viz_core::PipeKind::TrussBox
                | viz_core::PipeKind::TrussTri
                | viz_core::PipeKind::TrussFlat => {
                    let p0 = ep.p0();
                    let p1 = ep.p1();
                    let (x0, y0) = to_mm(opts.projection.project(p0));
                    let (x1, y1) = to_mm(opts.projection.project(p1));
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    let seg_len = dx.hypot(dy);
                    let half_w_m = if opts.projection == PlanProjection::Top {
                        (ep.truss_width * 0.5).max(0.08)
                    } else {
                        (ep.truss_height * 0.5).max(0.08)
                    };
                    let half_w_mm = (half_w_m * mm_per_m).max(0.9);
                    if seg_len < 0.8 {
                        canvas.polygon(
                            &[
                                (x0 - half_w_mm, y0 - half_w_mm),
                                (x0 + half_w_mm, y0 - half_w_mm),
                                (x0 + half_w_mm, y0 + half_w_mm),
                                (x0 - half_w_mm, y0 + half_w_mm),
                            ],
                            None,
                            Some((stroke_col, 0.45)),
                            false,
                        );
                    } else {
                        let nx = -dy / seg_len * half_w_mm;
                        let ny = dx / seg_len * half_w_mm;
                        canvas.line(x0 + nx, y0 + ny, x1 + nx, y1 + ny, stroke_col, 0.45, false);
                        canvas.line(x0 - nx, y0 - ny, x1 - nx, y1 - ny, stroke_col, 0.45, false);
                        if ep.kind == viz_core::PipeKind::TrussTri {
                            canvas.line(x0, y0, x1, y1, stroke_col, 0.25, true);
                        }
                        let world_len = ((p1[0] - p0[0]).powi(2)
                            + (p1[1] - p0[1]).powi(2)
                            + (p1[2] - p0[2]).powi(2))
                        .sqrt();
                        let bays = ((world_len / ep.bay_length.max(0.15)).round() as usize).clamp(2, 60);
                        for i in 0..bays {
                            let t0 = i as f32 / bays as f32;
                            let t1 = (i + 1) as f32 / bays as f32;
                            let ax = x0 + dx * t0;
                            let ay = y0 + dy * t0;
                            let bx = x0 + dx * t1;
                            let by = y0 + dy * t1;
                            canvas.line(ax + nx, ay + ny, ax - nx, ay - ny, stroke_col, 0.22, false);
                            if i % 2 == 0 {
                                canvas.line(ax + nx, ay + ny, bx - nx, by - ny, stroke_col, 0.22, false);
                            } else {
                                canvas.line(ax - nx, ay - ny, bx + nx, by + ny, stroke_col, 0.22, false);
                            }
                        }
                        canvas.line(x1 + nx, y1 + ny, x1 - nx, y1 - ny, stroke_col, 0.22, false);
                        let lbl = if ep.name.is_empty() {
                            format!("{} · Z={:.1}m", ep.kind.short_badge(), ep.z)
                        } else {
                            format!("{} · Z={:.1}m", ep.name, ep.z)
                        };
                        canvas.text(x1 + 1.5, y1 + 0.8, &lbl, FontKind::Mono, 2.4, TextAlign::Start, "#5a5f69");
                    }
                }
                viz_core::PipeKind::Pipe => {
                    let p0 = ep.p0();
                    let p1 = ep.p1();
                    let (x0, y0) = to_mm(opts.projection.project(p0));
                    let (x1, y1) = to_mm(opts.projection.project(p1));
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    let seg_len = dx.hypot(dy);
                    if seg_len < 0.8 {
                        // Pipe viewed end-on: draw small circle
                        canvas.circle(x0, y0, 1.0, None, Some((stroke_col, 0.45)), false);
                    } else {
                        let nx = -dy / seg_len * 0.5;
                        let ny = dx / seg_len * 0.5;
                        canvas.line(x0 + nx, y0 + ny, x1 + nx, y1 + ny, stroke_col, 0.45, false);
                        canvas.line(x0 - nx, y0 - ny, x1 - nx, y1 - ny, stroke_col, 0.45, false);
                        let lbl = if ep.name.is_empty() {
                            format!("Z={:.1}m", ep.z)
                        } else {
                            format!("{} · Z={:.1}m", ep.name, ep.z)
                        };
                        canvas.text(
                            x1 + 1.5,
                            y1 + 0.8,
                            &lbl,
                            FontKind::Mono,
                            2.4,
                            TextAlign::Start,
                            "#5a5f69",
                        );
                    }
                }
            }
        }
        if matches!(opts.projection, PlanProjection::Top | PlanProjection::Front)
            && layer_is_printable(viz_core::LAYER_RIGGING)
        {
            let free_fixtures: Vec<Fixture> = patch
                .fixtures
                .iter()
                .filter(|f| {
                    let pos = [f.position.x, f.position.y, f.position.z];
                    !patch
                        .pipes
                        .iter()
                        .any(|p| p.contains_fixture(pos, 0.35, 0.50))
                })
                .cloned()
                .collect();
            for pipe in detect_pipes(&free_fixtures) {
                let v = if opts.projection == PlanProjection::Top {
                    pipe.y
                } else {
                    pipe.z
                };
                let (x0, y) = to_mm([pipe.x_min, v]);
                let (x1, _) = to_mm([pipe.x_max, v]);
                canvas.line(x0, y - 0.5, x1, y - 0.5, "#505662", 0.4, false);
                canvas.line(x0, y + 0.5, x1, y + 0.5, "#505662", 0.4, false);
                canvas.text(
                    x1 + 1.5,
                    y + 0.8,
                    &format!("Z={:.1}m", pipe.z),
                    FontKind::Mono,
                    2.4,
                    TextAlign::Start,
                    "#5a5f69",
                );
            }
        }
    }
    canvas.end_layer();

    // 6. Focus vectors
    canvas.begin_layer("layer-focus");
    if opts.show_focus_lines && layer_is_printable(viz_core::LAYER_ANNOTATIONS) {
        for f in &printable_fixtures {
            let (x0, y0) =
                to_mm(opts.projection.project([f.position.x, f.position.y, f.position.z]));
            let (x1, y1) = to_mm(opts.projection.project([
                f.focus_point.x,
                f.focus_point.y,
                f.focus_point.z,
            ]));
            if (x1 - x0).hypot(y1 - y0) > 1.5 {
                canvas.line(x0, y0, x1, y1, "#c87814", 0.25, true);
            }
        }
    }
    canvas.end_layer();

    // 7. Fixtures & Label Legend (real-scale GDTF footprints when available, schematic fallback)
    let footprints: HashMap<&str, ModelFootprint2D> = opts
        .gdtf_models
        .iter()
        .filter_map(|(k, m)| {
            compute_model_footprint(m, opts.projection).map(|fp| (k.as_str(), fp))
        })
        .collect();

    let sym_r = (0.24 * mm_per_m).clamp(2.2, 6.0);
    canvas.begin_layer("layer-fixtures");
    for f in &printable_fixtures {
        let (cx, cy) = to_mm(opts.projection.project([f.position.x, f.position.y, f.position.z]));
        let fill = if !f.gel_color.is_empty() && f.gel_color.starts_with('#') {
            f.gel_color.as_str()
        } else {
            "#e8ebf0"
        };
        let angle = fixture_angle_deg(f, opts.projection);
        if let Some(fp) = f.gdtf.as_deref().and_then(|g| footprints.get(g)) {
            draw_footprint_symbol(canvas, fp, cx, cy, angle, mm_per_m, fill);
            if f.fixture_type == viz_core::FixtureType::MovingHead
                && opts.projection == PlanProjection::Top
            {
                let ext = (fp.max_extent_m() * mm_per_m).max(sym_r);
                canvas.push_local(cx, cy, angle);
                canvas.polygon(
                    &[
                        (-ext * 0.20, ext * 0.92),
                        (0.0, ext * 1.22),
                        (ext * 0.20, ext * 0.92),
                    ],
                    Some("#1c1e24"),
                    Some(("#1c1e24", 0.20)),
                    true,
                );
                canvas.pop_local();
            }
        } else {
            draw_symbol(
                canvas,
                f.shape(),
                cx,
                cy,
                angle,
                sym_r,
                f.physical_scale(),
                f.beam_ratio,
                f.beam_rotation,
                fill,
            );
        }
        if opts.projection == PlanProjection::Top {
            let ext = f
                .gdtf
                .as_deref()
                .and_then(|g| footprints.get(g))
                .map(|fp| (fp.max_extent_m() * mm_per_m).max(sym_r))
                .unwrap_or_else(|| sym_r * f.physical_scale().0.max(1.0));
            canvas.push_local(cx, cy, angle);
            if f.has_accessory("barndoor") {
                canvas.line(-ext * 0.42, ext * 0.86, -ext * 0.74, ext * 1.24, "#1c1e24", 0.35, false);
                canvas.line(ext * 0.42, ext * 0.86, ext * 0.74, ext * 1.24, "#1c1e24", 0.35, false);
            }
            if f.has_accessory("top_hat") || f.has_accessory("half_hat") {
                canvas.line(-ext * 0.42, ext * 0.88, -ext * 0.42, ext * 1.18, "#1c1e24", 0.35, false);
                canvas.line(-ext * 0.42, ext * 1.18, ext * 0.42, ext * 1.18, "#1c1e24", 0.35, false);
                canvas.line(ext * 0.42, ext * 1.18, ext * 0.42, ext * 0.88, "#1c1e24", 0.35, false);
            }
            canvas.pop_local();
        }
    }
    canvas.end_layer();

    canvas.begin_layer("layer-labels");
    for f in &printable_fixtures {
        let (cx, cy) = to_mm(opts.projection.project([f.position.x, f.position.y, f.position.z]));
        let clearance = f
            .gdtf
            .as_deref()
            .and_then(|g| footprints.get(g))
            .map(|fp| (fp.max_extent_m() * mm_per_m).max(sym_r))
            .unwrap_or(sym_r);
        let rad = fixture_angle_deg(f, opts.projection).to_radians();
        let (s, c) = rad.sin_cos();
        // Sheet space (Y-down): +Y local = FRONT (lens), -Y local = REAR (cap)
        let fwd = (-s, -c);
        let back = (s, c);
        let side = (c, -s);
        let place_mm = |dir: (f32, f32), base_r: f32, pad: f32, half_w: f32, half_h: f32| {
            let dist = base_r + pad + dir.0.abs() * half_w + dir.1.abs() * half_h;
            (cx + dir.0 * dist, cy + dir.1 * dist)
        };

        let mut rear_cursor = clearance;
        if opts.show_channel {
            if let Some(ch) = f.channel {
                let badge_r = 2.1f32;
                let (bx, by) = (
                    cx + back.0 * (rear_cursor + badge_r + 0.5),
                    cy + back.1 * (rear_cursor + badge_r + 0.5),
                );
                rear_cursor += badge_r * 2.0 + 1.0;
                canvas.circle(bx, by, badge_r, Some("#ffffff"), Some(("#1c1e24", 0.25)), false);
                canvas.text(
                    bx,
                    by + 0.75,
                    &ch.to_string(),
                    FontKind::Mono,
                    2.2,
                    TextAlign::Center,
                    "#16181e",
                );
            }
        }
        if opts.show_gel && !f.gel.is_empty() {
            let hw = (f.gel.chars().count() as f32 * 0.62).max(1.8);
            let (gx, gy) = place_mm(fwd, clearance, 0.9, hw, 1.1);
            canvas.text(
                gx,
                gy + 0.7,
                &f.gel,
                FontKind::Mono,
                2.0,
                TextAlign::Center,
                "#16181e",
            );
        }
        if opts.show_address {
            if let Some(addr) = f.address {
                if !f.virtual_patch {
                    let txt = format!("{}.{:03}", addr.universe, addr.channel);
                    let hw = (txt.len() as f32 * 0.62).max(2.0);
                    let (ax, ay) = place_mm(back, rear_cursor, 0.7, hw, 1.1);
                    canvas.text(
                        ax,
                        ay + 0.7,
                        &txt,
                        FontKind::Mono,
                        2.0,
                        TextAlign::Center,
                        "#5a5f69",
                    );
                }
            }
        }
        if f.fixture_type == viz_core::FixtureType::MovingHead
            && f.orientation.roll.abs() > 90.0
        {
            let (fx, fy) = place_mm((-side.0, -side.1), clearance, 0.8, 1.5, 1.0);
            canvas.text(
                fx,
                fy + 0.6,
                "FL",
                FontKind::Mono,
                1.9,
                TextAlign::Center,
                "#c87814",
            );
        }
        if opts.show_angles && f.fixture_type != viz_core::FixtureType::MovingHead {
            let angles = f.rigging_angles();
            // WinAnsi-safe compact label (no Unicode arrows that fail in PDF Base-14 encoding)
            let lbl = match opts.tilt_convention {
                TiltConvention::FromHorizontal => {
                    format!("{:.0}°", angles.tilt_from_horizontal_deg)
                }
                TiltConvention::FromVertical => format!("{:.0}°V", angles.tilt_from_vertical_deg),
            };
            let hw = (lbl.chars().count() as f32 * 0.6).max(1.5);
            let (ax, ay) = place_mm((-side.0, -side.1), clearance, 0.8, hw, 1.0);
            canvas.text(
                ax,
                ay + 0.6,
                &lbl,
                FontKind::Mono,
                1.9,
                TextAlign::Center,
                "#c87814",
            );
        }
        if opts.show_z_height {
            let lbl = format!("Z{:.1}m", f.position.z);
            let hw = (lbl.len() as f32 * 0.6).max(2.0);
            let (zx, zy) = place_mm(side, clearance, 0.8, hw, 1.0);
            canvas.text(
                zx,
                zy + 0.6,
                &lbl,
                FontKind::Mono,
                1.9,
                TextAlign::Center,
                "#5a5f69",
            );
        }
    }
    canvas.end_layer();

    canvas.pop_clip();

    // 8. Graphical scale bar (bottom-left)
    canvas.begin_layer("layer-scalebar");
    let bar_meters = if scale <= 50 { 2 } else { 5 };
    let bar_w = world_to_paper_mm(bar_meters as f32, scale);
    let bx = margin + 6.0;
    let by = ph - margin - 8.0;
    let seg_w = bar_w / bar_meters as f32;
    for i in 0..bar_meters {
        let fill = if i % 2 == 0 { "#1c1e24" } else { "#ffffff" };
        canvas.rect(
            bx + i as f32 * seg_w,
            by,
            seg_w,
            2.0,
            Some(fill),
            Some(("#1c1e24", 0.25)),
        );
    }
    canvas.text(bx, by - 1.2, "0", FontKind::Mono, 2.4, TextAlign::Start, "#1c1e24");
    canvas.text(
        bx + bar_w,
        by - 1.2,
        &format!("{bar_meters} m (1:{scale})"),
        FontKind::Mono,
        2.4,
        TextAlign::End,
        "#1c1e24",
    );
    canvas.end_layer();

    // 9. Instrument Summary (above Title Block)
    let tb_x = pw - margin - tb_w;
    let tb_y = ph - margin - tb_h;
    if opts.show_summary && !printable_fixtures.is_empty() {
        struct SummaryAcc {
            shape: FixtureShape,
            fp: Option<u16>,
            gdtf: Option<String>,
            count: usize,
        }
        let mut grouped: BTreeMap<(String, u16), SummaryAcc> = BTreeMap::new();
        for f in &printable_fixtures {
            let label = if !f.name.trim().is_empty() {
                f.name.trim().to_string()
            } else {
                format!("{:?}", f.fixture_type)
            };
            let entry = grouped.entry((label, f.footprint.unwrap_or(0))).or_insert(SummaryAcc {
                shape: f.shape(),
                fp: f.footprint,
                gdtf: f.gdtf.clone(),
                count: 0,
            });
            if entry.gdtf.is_none() && f.gdtf.is_some() {
                entry.gdtf = f.gdtf.clone();
            }
            entry.count += 1;
        }
        let rows: Vec<_> = grouped.into_iter().take(18).collect();
        let row_h = 4.2f32;
        let sum_h = 7.0 + rows.len() as f32 * row_h + 2.0;
        let sum_y = (tb_y - sum_h - 2.0).max(margin + 2.0);
        canvas.begin_layer("layer-summary");
        canvas.rect(
            tb_x,
            sum_y,
            tb_w,
            sum_h,
            Some("#ffffff"),
            Some(("#1c1e24", 0.4)),
        );
        canvas.text(
            tb_x + 2.5,
            sum_y + 4.5,
            &format!("Instrument Summary ({})", printable_fixtures.len()),
            FontKind::SansBold,
            2.8,
            TextAlign::Start,
            "#16181e",
        );
        for (i, ((name, _), acc)) in rows.iter().enumerate() {
            let ry = sum_y + 8.5 + i as f32 * row_h;
            if let Some(model_fp) = acc.gdtf.as_deref().and_then(|g| footprints.get(g)) {
                let mini_scale = 1.4 / model_fp.max_extent_m();
                draw_footprint_symbol(
                    canvas,
                    model_fp,
                    tb_x + 4.5,
                    ry - 0.8,
                    0.0,
                    mini_scale,
                    "#e8ebf0",
                );
            } else {
                draw_symbol(
                    canvas,
                    acc.shape,
                    tb_x + 4.5,
                    ry - 0.8,
                    0.0,
                    1.2,
                    (1.0, 1.0),
                    1.0,
                    0.0,
                    "#e8ebf0",
                );
            }
            let fp_str = acc.fp.map(|n| format!(" ({n}ch)")).unwrap_or_default();
            canvas.text(
                tb_x + 8.0,
                ry,
                &format!("{name}{fp_str}"),
                FontKind::Sans,
                2.4,
                TextAlign::Start,
                "#16181e",
            );
            canvas.text(
                tb_x + tb_w - 2.5,
                ry,
                &format!("×{}", acc.count),
                FontKind::Mono,
                2.4,
                TextAlign::End,
                "#5a5f69",
            );
        }
        canvas.end_layer();

        // 9b. Gel Cut List (above Instrument Summary — never truncated)
        let gel_rows = viz_core::gels::build_gel_cut_list_by_fixture(
            printable_fixtures
                .iter()
                .map(|f| (f.name.trim(), f.gel.as_str())),
        );
        if opts.gel_cut_list != GelCutListMode::Off && !gel_rows.is_empty() {
            let total_sheets: usize = gel_rows.iter().map(|r| r.count).sum();
            let g_row_h = 3.8f32;
            let avail_h = (sum_y - margin - 4.0).max(0.0);
            let max_fit_1col = (((avail_h - 9.0) / g_row_h).floor().max(0.0) as usize).min(14);
            let fits_on_sheet =
                opts.gel_cut_list == GelCutListMode::Auto && gel_rows.len() <= max_fit_1col;

            if fits_on_sheet {
                let g_h = 6.8 + gel_rows.len() as f32 * g_row_h + 1.8;
                let g_y = (sum_y - g_h - 2.0).max(margin + 2.0);
                canvas.begin_layer("layer-gel-summary");
                canvas.rect(
                    tb_x,
                    g_y,
                    tb_w,
                    g_h,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.4)),
                );
                canvas.text(
                    tb_x + 2.5,
                    g_y + 4.3,
                    &format!("Gel Cut List ({total_sheets})"),
                    FontKind::SansBold,
                    2.6,
                    TextAlign::Start,
                    "#16181e",
                );
                for (i, row) in gel_rows.iter().enumerate() {
                    let ry = g_y + 8.0 + i as f32 * g_row_h;
                    draw_gel_cut_row_compact(canvas, tb_x, tb_w, ry, row);
                }
                canvas.end_layer();
            } else if for_pdf {
                needs_dedicated_gel_page = true;
                if avail_h >= 10.0 {
                    let note_h = 8.0f32;
                    let note_y = (sum_y - note_h - 2.0).max(margin + 2.0);
                    canvas.begin_layer("layer-gel-summary");
                    canvas.rect(
                        tb_x,
                        note_y,
                        tb_w,
                        note_h,
                        Some("#ffffff"),
                        Some(("#1c1e24", 0.4)),
                    );
                    canvas.text(
                        tb_x + 2.5,
                        note_y + 5.0,
                        &format!(
                            "Gel Cut List: {total_sheets} sheets ({} filters) — see dedicated page",
                            gel_rows.len()
                        ),
                        FontKind::SansBold,
                        2.1,
                        TextAlign::Start,
                        "#16181e",
                    );
                    canvas.end_layer();
                }
            } else {
                // Single-page SVG: expand into multiple columns to show 100% of gels
                let rows_per_col = max_fit_1col.max(1);
                let num_cols = gel_rows.len().div_ceil(rows_per_col).max(1);
                let max_total_w = (tb_x + tb_w - (margin + 2.0)).max(tb_w);
                let col_w = (max_total_w / num_cols as f32).min(tb_w).max(38.0);
                let total_w = (col_w * num_cols as f32).min(max_total_w);
                let gx = (tb_x + tb_w - total_w).max(margin + 2.0);
                let actual_rows = gel_rows.len().min(rows_per_col);
                let g_h = 6.8 + actual_rows as f32 * g_row_h + 1.8;
                let g_y = (sum_y - g_h - 2.0).max(margin + 2.0);
                canvas.begin_layer("layer-gel-summary");
                canvas.rect(
                    gx,
                    g_y,
                    total_w,
                    g_h,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.4)),
                );
                canvas.text(
                    gx + 2.5,
                    g_y + 4.3,
                    &format!("Gel Cut List ({total_sheets})"),
                    FontKind::SansBold,
                    2.6,
                    TextAlign::Start,
                    "#16181e",
                );
                for (col_idx, chunk) in gel_rows.chunks(rows_per_col).enumerate() {
                    let cx = gx + col_idx as f32 * col_w;
                    if col_idx > 0 {
                        canvas.line(cx, g_y + 6.0, cx, g_y + g_h - 1.0, "#c8ccd4", 0.25, false);
                    }
                    for (i, row) in chunk.iter().enumerate() {
                        let ry = g_y + 8.0 + i as f32 * g_row_h;
                        draw_gel_cut_row_compact(canvas, cx, col_w, ry, row);
                    }
                }
                canvas.end_layer();
            }
        }

        // 9c. Accessories Summary (if any accessories or color frames exist)
        let acc_rows = build_accessories_summary(&printable_fixtures);
        if !acc_rows.is_empty() {
            let a_row_h = 3.8f32;
            let a_h = 6.8 + acc_rows.len() as f32 * a_row_h + 1.8;
            let gel_offset = if opts.gel_cut_list != GelCutListMode::Off && !gel_rows.is_empty() {
                if opts.gel_cut_list == GelCutListMode::Auto {
                    (6.8 + gel_rows.len() as f32 * 3.8 + 1.8) + 2.0
                } else {
                    10.0
                }
            } else {
                0.0
            };
            let a_y = sum_y - gel_offset - a_h - 2.0;
            if a_y >= margin + 2.0 {
                let total_acc: usize = acc_rows.iter().map(|(_, c)| *c).sum();
                canvas.begin_layer("layer-accessories-summary");
                canvas.rect(
                    tb_x,
                    a_y,
                    tb_w,
                    a_h,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.4)),
                );
                canvas.text(
                    tb_x + 2.5,
                    a_y + 4.3,
                    &format!("Accessories ({total_acc})"),
                    FontKind::SansBold,
                    2.6,
                    TextAlign::Start,
                    "#16181e",
                );
                for (i, (acc_name, acc_cnt)) in acc_rows.iter().enumerate() {
                    let ry = a_y + 8.0 + i as f32 * a_row_h;
                    canvas.text(
                        tb_x + 3.0,
                        ry,
                        acc_name,
                        FontKind::Sans,
                        2.3,
                        TextAlign::Start,
                        "#16181e",
                    );
                    canvas.text(
                        tb_x + tb_w - 2.5,
                        ry,
                        &format!("×{acc_cnt}"),
                        FontKind::Mono,
                        2.3,
                        TextAlign::End,
                        "#5a5f69",
                    );
                }
                canvas.end_layer();
            }
        }
    }

    // 10. Title Block (bottom-right)
    canvas.begin_layer("layer-titleblock");
    canvas.rect(
        tb_x,
        tb_y,
        tb_w,
        tb_h,
        Some("#ffffff"),
        Some(("#1c1e24", 0.55)),
    );
    canvas.line(tb_x, tb_y + 10.0, tb_x + tb_w, tb_y + 10.0, "#1c1e24", 0.35, false);
    canvas.line(tb_x, tb_y + 23.0, tb_x + tb_w, tb_y + 23.0, "#1c1e24", 0.30, false);

    let title = if opts.title_block.title.trim().is_empty() {
        "Lighting Plot"
    } else {
        opts.title_block.title.trim()
    };
    canvas.text(
        tb_x + 3.0,
        tb_y + 6.8,
        title,
        FontKind::SansBold,
        4.2,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 15.0,
        &format!("Venue: {}", opts.title_block.venue),
        FontKind::Sans,
        2.6,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 20.0,
        &format!("LD: {}", opts.title_block.designer),
        FontKind::Sans,
        2.6,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 27.8,
        &format!(
            "Scale 1:{scale} · {} · {} · {} fixt.",
            paper_name(opts.paper),
            opts.projection.label(),
            patch.fixtures.len()
        ),
        FontKind::Mono,
        2.4,
        TextAlign::Start,
        "#5a5f69",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 31.8,
        &format!("Date: {} · OpenLightingConsole", opts.title_block.date),
        FontKind::Mono,
        2.3,
        TextAlign::Start,
        "#5a5f69",
    );
    canvas.end_layer();
    needs_dedicated_gel_page
}

fn draw_gel_cut_row_compact<C: VectorCanvas>(
    canvas: &mut C,
    col_x: f32,
    col_w: f32,
    ry: f32,
    row: &viz_core::gels::GelCutListRow,
) {
    let hex_fill = row
        .rgb
        .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
        .unwrap_or_else(|| "#e8ebf0".to_string());
    canvas.rect(
        col_x + 2.6,
        ry - 2.2,
        2.8,
        2.6,
        Some(&hex_fill),
        Some(("#5a5f69", 0.2)),
    );
    let max_chars = ((col_w - 22.0) / 1.4).max(8.0) as usize;
    let short_name: String = if row.name.is_empty() {
        String::new()
    } else {
        let clipped: String = row.name.chars().take(max_chars).collect();
        format!(" {clipped}")
    };
    let tag = if row.is_diffusion { " [Diff]" } else { "" };
    canvas.text(
        col_x + 6.8,
        ry,
        &format!("{}{short_name}{tag}", row.code),
        FontKind::Sans,
        2.2,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        col_x + col_w - 2.5,
        ry,
        &format!("×{}", row.count),
        FontKind::Mono,
        2.2,
        TextAlign::End,
        "#5a5f69",
    );
}

/// Render one or more dedicated full-width PDF pages listing 100% of gels to cut,
/// including manufacturer, transmission Y%, and per-fixture breakdown.
fn draw_gel_cut_list_pages(patch: &Patch, opts: &ExportOptions) -> Vec<PdfPageCanvas> {
    let (pw, ph) = opts.paper.size_mm();
    let margin = 12.0f32;
    let inner_w = (pw - 2.0 * margin).max(80.0);

    let eff_layers = patch.effective_layers();
    let layer_is_printable = |id: &str| -> bool {
        eff_layers
            .iter()
            .find(|l| l.id == id)
            .or_else(|| eff_layers.iter().find(|l| l.id == viz_core::LAYER_LIGHTING))
            .map(|l| l.printable && l.visibility != viz_core::LayerVisibility::Hidden)
            .unwrap_or(true)
    };
    let printable_fixtures: Vec<&Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| f.placed && layer_is_printable(f.effective_layer()))
        .collect();
    let rows = viz_core::gels::build_gel_cut_list_by_fixture(
        printable_fixtures
            .iter()
            .map(|f| (f.name.trim(), f.gel.as_str())),
    );
    if rows.is_empty() {
        return Vec::new();
    }

    let total_sheets: usize = rows.iter().map(|r| r.count).sum();
    let header_h = 22.0f32;
    let row_h = 5.4f32;
    let footer_h = 8.0f32;
    let usable_h = (ph - 2.0 * margin - header_h - footer_h).max(row_h);
    let rows_per_page = (usable_h / row_h).floor().max(1.0) as usize;
    let total_pages = rows.len().div_ceil(rows_per_page).max(1);

    let mut pages = Vec::with_capacity(total_pages);
    for (p_idx, chunk) in rows.chunks(rows_per_page).enumerate() {
        let mut c = PdfPageCanvas::new(pw, ph);
        c.rect(0.0, 0.0, pw, ph, Some("#ffffff"), None);
        c.rect(
            margin,
            margin,
            inner_w,
            ph - 2.0 * margin,
            None,
            Some(("#1c1e24", 0.5)),
        );

        let title = if opts.title_block.title.trim().is_empty() {
            "Gel Cut List".to_string()
        } else {
            format!("Gel Cut List — {}", opts.title_block.title.trim())
        };
        c.text(
            margin + 4.0,
            margin + 7.5,
            &title,
            FontKind::SansBold,
            4.2,
            TextAlign::Start,
            "#14161c",
        );
        let page_tag = if total_pages > 1 {
            format!(" · Page {}/{}", p_idx + 1, total_pages)
        } else {
            String::new()
        };
        c.text(
            margin + inner_w - 4.0,
            margin + 7.5,
            &format!("{} filters · {total_sheets} sheets{page_tag}", rows.len()),
            FontKind::Mono,
            2.8,
            TextAlign::End,
            "#404652",
        );
        c.line(
            margin,
            margin + 11.5,
            margin + inner_w,
            margin + 11.5,
            "#1c1e24",
            0.35,
            false,
        );

        let col_sw = margin + 4.0;
        let col_code = margin + 12.0;
        let col_name = margin + 28.0;
        let col_brand = margin + inner_w * 0.36;
        let col_type = margin + inner_w * 0.46;
        let col_y = margin + inner_w * 0.54;
        let col_qty = margin + inner_w * 0.62;
        let col_fix = margin + inner_w * 0.66;
        let hdr_y = margin + 16.5;

        c.rect(
            margin + 0.3,
            margin + 11.8,
            inner_w - 0.6,
            6.5,
            Some("#eef1f5"),
            None,
        );
        for (x, lbl, align) in [
            (col_code, "Code", TextAlign::Start),
            (col_name, "Name", TextAlign::Start),
            (col_brand, "Brand", TextAlign::Start),
            (col_type, "Type", TextAlign::Start),
            (col_y, "Y%", TextAlign::End),
            (col_qty, "Qty", TextAlign::End),
            (col_fix, "Fixtures (by model)", TextAlign::Start),
        ] {
            c.text(x, hdr_y, lbl, FontKind::SansBold, 2.5, align, "#16181e");
        }
        c.line(
            margin,
            margin + 18.5,
            margin + inner_w,
            margin + 18.5,
            "#8c929e",
            0.25,
            false,
        );

        for (i, row) in chunk.iter().enumerate() {
            let ry_top = margin + header_h + i as f32 * row_h;
            let ry = ry_top + 3.6;
            if i % 2 == 1 {
                c.rect(
                    margin + 0.3,
                    ry_top,
                    inner_w - 0.6,
                    row_h,
                    Some("#f7f9fb"),
                    None,
                );
            }
            let hex_fill = row
                .rgb
                .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
                .unwrap_or_else(|| "#e8ebf0".to_string());
            c.rect(
                col_sw,
                ry - 2.6,
                5.0,
                3.2,
                Some(&hex_fill),
                Some(("#5a5f69", 0.25)),
            );
            c.text(col_code, ry, &row.code, FontKind::Mono, 2.5, TextAlign::Start, "#16181e");
            let name_clip: String = row.name.chars().take(28).collect();
            c.text(col_name, ry, &name_clip, FontKind::Sans, 2.4, TextAlign::Start, "#16181e");
            c.text(
                col_brand,
                ry,
                if row.manufacturer.is_empty() { "Custom" } else { &row.manufacturer },
                FontKind::Sans,
                2.3,
                TextAlign::Start,
                "#404652",
            );
            c.text(
                col_type,
                ry,
                if row.is_diffusion { "Diff" } else { "Color" },
                FontKind::Sans,
                2.3,
                TextAlign::Start,
                "#404652",
            );
            let y_str = row
                .transmission_y
                .map(|y| format!("{y:.0}%"))
                .unwrap_or_else(|| "—".to_string());
            c.text(col_y, ry, &y_str, FontKind::Mono, 2.3, TextAlign::End, "#404652");
            c.text(
                col_qty,
                ry,
                &format!("×{}", row.count),
                FontKind::Mono,
                2.5,
                TextAlign::End,
                "#14161c",
            );
            let fix_str = row
                .by_fixture
                .iter()
                .map(|(n, cnt)| format!("{cnt}× {n}"))
                .collect::<Vec<_>>()
                .join(", ");
            let fix_clip: String = fix_str.chars().take(52).collect();
            c.text(col_fix, ry, &fix_clip, FontKind::Sans, 2.2, TextAlign::Start, "#303540");
        }

        c.text(
            margin + 4.0,
            ph - margin - 2.5,
            &format!("Date: {} · OpenLightingConsole", opts.title_block.date),
            FontKind::Mono,
            2.2,
            TextAlign::Start,
            "#5a5f69",
        );
        pages.push(c);
    }
    pages
}

/// Render a Vectorworks-style 2D lighting plan as a millimeter-exact SVG document.
pub fn render_plan_svg(patch: &Patch, scenery: &[SceneryMesh], opts: &ExportOptions) -> String {
    let (pw, ph) = opts.paper.size_mm();
    let margin = 10.0f32;
    let mut canvas = SvgCanvas::new(
        pw,
        ph,
        margin + 4.0,
        margin + 4.0,
        (pw - 2.0 * margin - 8.0).max(40.0),
        (ph - 2.0 * margin - 8.0).max(40.0),
    );
    draw_plan_sheet(&mut canvas, patch, scenery, opts, false);
    canvas.finish()
}

/// Render a single-page scaled PDF 1.4 lighting plot (plus dedicated Gel Cut List page if needed).
pub fn render_plan_pdf(patch: &Patch, scenery: &[SceneryMesh], opts: &ExportOptions) -> Vec<u8> {
    render_plan_pdf_pages(patch, scenery, opts, &[opts.projection])
}

/// Render a multi-page scaled PDF 1.4 document with one page per projection
/// (e.g. `&[PlanProjection::Top, PlanProjection::Front, PlanProjection::Side]`),
/// automatically appending dedicated Gel Cut List page(s) when needed.
pub fn render_plan_pdf_pages(
    patch: &Patch,
    scenery: &[SceneryMesh],
    opts: &ExportOptions,
    projections: &[PlanProjection],
) -> Vec<u8> {
    let (pw, ph) = opts.paper.size_mm();
    let list = if projections.is_empty() {
        &[opts.projection][..]
    } else {
        projections
    };
    let mut needs_gel_pages = false;
    let mut pages: Vec<PdfPageCanvas> = list
        .iter()
        .map(|&proj| {
            let mut page_opts = opts.clone();
            page_opts.projection = proj;
            let mut canvas = PdfPageCanvas::new(pw, ph);
            if draw_plan_sheet(&mut canvas, patch, scenery, &page_opts, true) {
                needs_gel_pages = true;
            }
            canvas
        })
        .collect();
    if needs_gel_pages {
        pages.extend(draw_gel_cut_list_pages(patch, opts));
    }
    build_pdf_document(pages)
}

fn draw_dim_segment_export<C: VectorCanvas + ?Sized>(
    canvas: &mut C,
    a_mm: (f32, f32),
    b_mm: (f32, f32),
    da_mm: (f32, f32),
    db_mm: (f32, f32),
    label: &str,
    col: &str,
) {
    // Extension lines
    canvas.line(a_mm.0, a_mm.1, da_mm.0, da_mm.1, col, 0.18, false);
    canvas.line(b_mm.0, b_mm.1, db_mm.0, db_mm.1, col, 0.18, false);
    // Dimension line
    canvas.line(da_mm.0, da_mm.1, db_mm.0, db_mm.1, col, 0.28, false);
    // 45° architectural ticks
    let dx = db_mm.0 - da_mm.0;
    let dy = db_mm.1 - da_mm.1;
    let len = dx.hypot(dy).max(1e-4);
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let t = 1.1;
    for p in [da_mm, db_mm] {
        let tx = (ux + nx) * std::f32::consts::FRAC_1_SQRT_2 * t;
        let ty = (uy + ny) * std::f32::consts::FRAC_1_SQRT_2 * t;
        canvas.line(p.0 - tx, p.1 - ty, p.0 + tx, p.1 + ty, col, 0.35, false);
    }
    let mx = 0.5 * (da_mm.0 + db_mm.0) + nx * 1.4;
    let my = 0.5 * (da_mm.1 + db_mm.1) + ny * 1.4;
    canvas.text(mx, my, label, FontKind::Mono, 2.3, TextAlign::Center, col);
}

fn draw_annotation_export<C: VectorCanvas + ?Sized, F: Fn([f32; 2]) -> (f32, f32)>(
    canvas: &mut C,
    ann: &viz_core::PlanAnnotation,
    to_mm: &F,
    proj: PlanProjection,
) {
    use viz_core::AnnotationKind;
    let col = if ann.color.trim().is_empty() {
        match ann.kind {
            AnnotationKind::CenterLine | AnnotationKind::PlasterLine => "#0f766e",
            AnnotationKind::RefMarker => "#7c3aed",
            AnnotationKind::Callout | AnnotationKind::Note => "#1e293b",
            _ => "#1d4ed8",
        }
    } else {
        ann.color.as_str()
    };

    match ann.kind {
        AnnotationKind::DimLinear if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let horiz = (p1[0] - p0[0]).abs() >= (p1[1] - p0[1]).abs();
            let (d0, d1, dist) = if horiz {
                let y_ref = if ann.offset >= 0.0 {
                    p0[1].max(p1[1]) + ann.offset
                } else {
                    p0[1].min(p1[1]) + ann.offset
                };
                ([p0[0], y_ref], [p1[0], y_ref], (p1[0] - p0[0]).abs())
            } else {
                let x_ref = if ann.offset >= 0.0 {
                    p0[0].max(p1[0]) + ann.offset
                } else {
                    p0[0].min(p1[0]) + ann.offset
                };
                ([x_ref, p0[1]], [x_ref, p1[1]], (p1[1] - p0[1]).abs())
            };
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_segment_export(canvas, to_mm(p0), to_mm(p1), to_mm(d0), to_mm(d1), &lbl, col);
        }
        AnnotationKind::DimAligned if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let dist = dx.hypot(dy).max(1e-4);
            let nx = -dy / dist * ann.offset;
            let ny = dx / dist * ann.offset;
            let d0 = [p0[0] + nx, p0[1] + ny];
            let d1 = [p1[0] + nx, p1[1] + ny];
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_segment_export(canvas, to_mm(p0), to_mm(p1), to_mm(d0), to_mm(d1), &lbl, col);
        }
        AnnotationKind::DimChain if ann.points.len() >= 2 => {
            let first = ann.points[0];
            let last = *ann.points.last().unwrap();
            let horiz = (last[0] - first[0]).abs() >= (last[1] - first[1]).abs();
            let ref_coord = if horiz {
                if ann.offset >= 0.0 {
                    ann.points.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max) + ann.offset
                } else {
                    ann.points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) + ann.offset
                }
            } else if ann.offset >= 0.0 {
                ann.points.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max) + ann.offset
            } else {
                ann.points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) + ann.offset
            };
            for seg in ann.points.windows(2) {
                let (p0, p1) = (seg[0], seg[1]);
                let (d0, d1, dist) = if horiz {
                    ([p0[0], ref_coord], [p1[0], ref_coord], (p1[0] - p0[0]).abs())
                } else {
                    ([ref_coord, p0[1]], [ref_coord, p1[1]], (p1[1] - p0[1]).abs())
                };
                draw_dim_segment_export(
                    canvas,
                    to_mm(p0),
                    to_mm(p1),
                    to_mm(d0),
                    to_mm(d1),
                    &format!("{dist:.2} m"),
                    col,
                );
            }
        }
        AnnotationKind::DimBaseline if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let last = *ann.points.last().unwrap();
            let horiz = (last[0] - p0[0]).abs() >= (last[1] - p0[1]).abs();
            let sign = if ann.offset >= 0.0 { 1.0 } else { -1.0 };
            let step = ann.offset.abs().max(0.45);
            for (idx, &pi) in ann.points.iter().enumerate().skip(1) {
                let off = sign * (ann.offset.abs() + (idx as f32 - 1.0) * step * 0.75);
                let (d0, d1, dist) = if horiz {
                    let y = p0[1] + off;
                    ([p0[0], y], [pi[0], y], (pi[0] - p0[0]).abs())
                } else {
                    let x = p0[0] + off;
                    ([x, p0[1]], [x, pi[1]], (pi[1] - p0[1]).abs())
                };
                draw_dim_segment_export(
                    canvas,
                    to_mm(p0),
                    to_mm(pi),
                    to_mm(d0),
                    to_mm(d1),
                    &format!("{dist:.2} m"),
                    col,
                );
            }
        }
        AnnotationKind::DimAngular if ann.points.len() >= 3 => {
            let v = ann.points[0];
            let r1 = ann.points[1];
            let r2 = ann.points[2];
            let a1 = (r1[1] - v[1]).atan2(r1[0] - v[0]);
            let a2 = (r2[1] - v[1]).atan2(r2[0] - v[0]);
            let mut sweep = a2 - a1;
            while sweep <= -std::f32::consts::PI {
                sweep += std::f32::consts::TAU;
            }
            while sweep > std::f32::consts::PI {
                sweep -= std::f32::consts::TAU;
            }
            let r = ann.offset.abs().max(0.4);
            let d1 = (r1[0] - v[0]).hypot(r1[1] - v[1]).max(r * 1.15);
            let d2 = (r2[0] - v[0]).hypot(r2[1] - v[1]).max(r * 1.15);
            let vm = to_mm(v);
            let e1 = to_mm([v[0] + a1.cos() * d1, v[1] + a1.sin() * d1]);
            let e2 = to_mm([v[0] + a2.cos() * d2, v[1] + a2.sin() * d2]);
            canvas.line(vm.0, vm.1, e1.0, e1.1, col, 0.2, false);
            canvas.line(vm.0, vm.1, e2.0, e2.1, col, 0.2, false);
            let segs = 20usize;
            for i in 0..segs {
                let t0 = a1 + sweep * (i as f32 / segs as f32);
                let t1 = a1 + sweep * ((i + 1) as f32 / segs as f32);
                let p0m = to_mm([v[0] + t0.cos() * r, v[1] + t0.sin() * r]);
                let p1m = to_mm([v[0] + t1.cos() * r, v[1] + t1.sin() * r]);
                canvas.line(p0m.0, p0m.1, p1m.0, p1m.1, col, 0.28, false);
            }
            let mid_a = a1 + sweep * 0.5;
            let lm = to_mm([v[0] + mid_a.cos() * (r * 1.28), v[1] + mid_a.sin() * (r * 1.28)]);
            let lbl = if ann.text.is_empty() {
                format!("{:.1}°", sweep.abs().to_degrees())
            } else {
                ann.text.clone()
            };
            canvas.text(lm.0, lm.1, &lbl, FontKind::Mono, 2.3, TextAlign::Center, col);
        }
        AnnotationKind::DimRadial if ann.points.len() >= 2 => {
            let c = ann.points[0];
            let rim = ann.points[1];
            let radius = (rim[0] - c[0]).hypot(rim[1] - c[1]);
            let cm = to_mm(c);
            let rm = to_mm(rim);
            canvas.circle(cm.0, cm.1, 0.7, Some(col), None, false);
            if ann.diameter {
                let opp = to_mm([2.0 * c[0] - rim[0], 2.0 * c[1] - rim[1]]);
                canvas.line(opp.0, opp.1, rm.0, rm.1, col, 0.28, false);
            } else {
                canvas.line(cm.0, cm.1, rm.0, rm.1, col, 0.28, false);
            }
            let lbl = if ann.text.is_empty() {
                if ann.diameter {
                    format!("Ø {:.2} m", radius * 2.0)
                } else {
                    format!("R {:.2} m", radius)
                }
            } else {
                ann.text.clone()
            };
            canvas.text(rm.0 + 1.8, rm.1 - 1.2, &lbl, FontKind::Mono, 2.3, TextAlign::Start, col);
        }
        AnnotationKind::DimElevation if !ann.points.is_empty() => {
            let p = ann.points[0];
            let pm = to_mm(p);
            let r = 2.0;
            canvas.circle(pm.0, pm.1, r, None, Some((col, 0.3)), false);
            canvas.line(pm.0 - r * 1.4, pm.1, pm.0 + r * 3.0, pm.1, col, 0.25, false);
            canvas.line(pm.0, pm.1 - r * 1.4, pm.0, pm.1 + r * 1.4, col, 0.25, false);
            let z_val = if proj == PlanProjection::Top {
                ann.elevation_z.unwrap_or(0.0)
            } else {
                p[1]
            };
            let lbl = if ann.text.is_empty() {
                if z_val.abs() < 0.005 {
                    "±0.00 m".to_string()
                } else {
                    format!("{z_val:+.2} m")
                }
            } else {
                ann.text.clone()
            };
            canvas.text(pm.0 + r * 1.5, pm.1 - 1.0, &lbl, FontKind::Mono, 2.3, TextAlign::Start, col);
        }
        AnnotationKind::CenterLine | AnnotationKind::PlasterLine if ann.points.len() >= 2 => {
            let p0 = to_mm(ann.points[0]);
            let p1 = to_mm(ann.points[1]);
            canvas.line(p0.0, p0.1, p1.0, p1.1, col, 0.32, true);
            let tag = if !ann.text.is_empty() {
                ann.text.as_str()
            } else if ann.kind == AnnotationKind::CenterLine {
                "CL"
            } else {
                "PL"
            };
            for end in [p0, p1] {
                canvas.circle(end.0, end.1, 2.5, Some("#ffffff"), Some((col, 0.3)), false);
                canvas.text(end.0, end.1 + 0.8, tag, FontKind::Sans, 2.2, TextAlign::Center, col);
            }
        }
        AnnotationKind::RefMarker if ann.points.len() >= 2 => {
            let p0 = to_mm(ann.points[0]);
            let p1 = to_mm(ann.points[1]);
            canvas.line(p0.0, p0.1, p1.0, p1.1, col, 0.32, false);
            canvas.circle(p0.0, p0.1, 2.8, Some("#ffffff"), Some((col, 0.35)), false);
            let tag = if ann.text.is_empty() { "A-A" } else { ann.text.as_str() };
            canvas.text(p0.0, p0.1 + 0.9, tag, FontKind::Sans, 2.3, TextAlign::Center, col);
        }
        AnnotationKind::Callout if ann.points.len() >= 2 => {
            let p0 = to_mm(ann.points[0]);
            let p1 = to_mm(ann.points[1]);
            canvas.line(p0.0, p0.1, p1.0, p1.1, col, 0.25, false);
            canvas.circle(p0.0, p0.1, 0.8, Some(col), None, false);
            let lbl = if ann.text.is_empty() { "Note" } else { ann.text.as_str() };
            canvas.text(p1.0 + 1.2, p1.1 - 0.6, lbl, FontKind::Sans, 2.5, TextAlign::Start, col);
        }
        AnnotationKind::Note if !ann.points.is_empty() => {
            let p0 = to_mm(ann.points[0]);
            let lbl = if ann.text.is_empty() { "Note" } else { ann.text.as_str() };
            canvas.text(p0.0, p0.1, lbl, FontKind::Sans, 2.6, TextAlign::Start, col);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{DmxAddress, FixtureType, Orientation, Stage, Vec3};

    fn sample_patch() -> Patch {
        Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![
                Fixture {
                    id: "1".into(),
                    channel: Some(1),
                    unit: Some(1),
                    name: "Robin <T1> & Co".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 1 }),
                    footprint: Some(49),
                    position: Vec3::new(-2.0, 2.0, 6.0),
                    focus_point: Vec3::new(0.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 25.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: "L201".into(),
                    gel_color: "#88bbff".into(),
                    channels: Vec::new(),
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "2".into(),
                    channel: Some(2),
                    unit: Some(2),
                    name: "Robin <T1> & Co".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 50 }),
                    footprint: Some(49),
                    position: Vec3::new(2.0, 2.0, 6.0),
                    focus_point: Vec3::new(0.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 25.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: Vec::new(),
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
            ],
        }
    }

    #[test]
    fn one_meter_at_1_50_is_20mm() {
        assert!((world_to_paper_mm(1.0, 50) - 20.0).abs() < 1e-4);
    }

    #[test]
    fn a3_size() {
        let v = View::plan("test");
        assert_eq!(drawing_size_mm(&v), Paper::A3.size_mm());
    }

    #[test]
    fn auto_scale_picks_standard_denominator() {
        assert_eq!(ExportScale::Auto.resolve(12.0, 10.0, 392.0, 269.0), 50);
        assert_eq!(ExportScale::Auto.resolve(24.0, 18.0, 392.0, 269.0), 75);
        assert_eq!(ExportScale::Fixed(100).resolve(12.0, 10.0, 392.0, 269.0), 100);
    }

    #[test]
    fn projection_roundtrips_all_planes() {
        let p = [1.5, -2.5, 5.5];
        for proj in [PlanProjection::Top, PlanProjection::Front, PlanProjection::Side] {
            let uv = proj.project(p);
            let back = proj.unproject(uv, p);
            assert_eq!(back, p);
        }
    }

    #[test]
    fn render_plan_svg_contains_layers_titleblock_and_escaped_text() {
        let patch = sample_patch();
        let opts = ExportOptions {
            paper: Paper::A3,
            scale: ExportScale::Fixed(50),
            title_block: TitleBlock {
                title: "Hamlet & Cie".into(),
                venue: "Théâtre <Nord>".into(),
                designer: "Mika".into(),
                date: "2026-12-01".into(),
            },
            ..Default::default()
        };
        let svg = render_plan_svg(&patch, &[], &opts);
        assert!(svg.contains("width=\"420.0mm\" height=\"297.0mm\""));
        assert!(svg.contains("id=\"layer-grid\""));
        assert!(svg.contains("id=\"layer-pipes\""));
        assert!(svg.contains("id=\"layer-fixtures\""));
        assert!(svg.contains("id=\"layer-summary\""));
        assert!(svg.contains("id=\"layer-titleblock\""));
        assert!(svg.contains("Hamlet &amp; Cie"));
        assert!(svg.contains("Théâtre &lt;Nord&gt;"));
        assert!(svg.contains("Robin &lt;T1&gt; &amp; Co (49ch)"));
        assert!(svg.contains("1.001"));
        assert!(svg.contains("L201"));
        assert!(svg.contains("Z=6.0m"));
    }

    #[test]
    fn render_plan_pdf_single_page_structure_and_mediabox() {
        let patch = sample_patch();
        let opts = ExportOptions {
            paper: Paper::A3,
            scale: ExportScale::Fixed(50),
            title_block: TitleBlock {
                title: "Hamlet (Acte I)".into(),
                venue: "Théâtre".into(),
                designer: "Mika".into(),
                date: "2026-12-01".into(),
            },
            ..Default::default()
        };
        let bytes = render_plan_pdf(&patch, &[], &opts);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4\n"));
        // A3 landscape: 420 mm = 1190.55 pt, 297 mm = 841.89 pt
        assert!(text.contains("/MediaBox [0 0 1190.55 841.89]"));
        assert!(text.contains("/Count 1"));
        assert!(text.contains("/Encoding /WinAnsiEncoding"));
        // Escaped parens and WinAnsi octal for 'é' (0xE9 = \351) and 'â' (0xE2 = \342)
        assert!(text.contains("Hamlet \\(Acte I\\)"));
        assert!(text.contains("Th\\351\\342tre"));
        assert!(text.contains("xref\n"));
        assert!(text.ends_with("%%EOF\n"));
    }

    #[test]
    fn render_plan_pdf_multipage_all_views() {
        let patch = sample_patch();
        let opts = ExportOptions {
            paper: Paper::A4,
            scale: ExportScale::Auto,
            ..Default::default()
        };
        let bytes = render_plan_pdf_pages(
            &patch,
            &[],
            &opts,
            &[PlanProjection::Top, PlanProjection::Front, PlanProjection::Side],
        );
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 3"));
        assert!(text.contains("/Kids [ 6 0 R 8 0 R 10 0 R ]"));
        // A4 landscape: 297 mm = 841.89 pt, 210 mm = 595.28 pt
        assert!(text.contains("/MediaBox [0 0 841.89 595.28]"));
        assert!(text.contains("Top"));
        assert!(text.contains("Front"));
        assert!(text.contains("Side"));
    }

    #[test]
    fn render_plan_uses_real_scale_gdtf_footprint() {
        use viz_core::{FixturePartMesh, PartRole};
        let mut patch = sample_patch();
        patch.fixtures[0].gdtf = Some("Test@Bar1m".into());
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // 1.0 m × 0.20 m bar -> at 1:50 (20 mm/m), half-width = 10.00 mm, half-depth = 2.00 mm
        let model = Arc::new(FixtureModel3D {
            parts: vec![FixturePartMesh {
                role: PartRole::Base,
                local_matrix: id,
                vertices: vec![
                    [-0.5, -0.1, 0.0],
                    [0.5, -0.1, 0.0],
                    [0.5, 0.1, 0.0],
                    [-0.5, 0.1, 0.0],
                ],
                normals: Vec::new(),
                indices: Vec::new(),
            }],
            ..Default::default()
        });
        let mut gdtf_models = HashMap::new();
        gdtf_models.insert("Test@Bar1m".to_string(), model);
        let opts = ExportOptions {
            paper: Paper::A3,
            scale: ExportScale::Fixed(50),
            gdtf_models,
            ..Default::default()
        };
        let svg = render_plan_svg(&patch, &[], &opts);
        // At 1:50, 0.5m = 10.00mm and 0.1m = 2.00mm in the footprint polygon
        assert!(svg.contains("-10.00,2.00"));
        assert!(svg.contains("10.00,-2.00"));

        let pdf = render_plan_pdf(&patch, &[], &opts);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
    }

    #[test]
    fn render_plan_draws_par64_symbol_and_ovality_indicator() {
        let mut patch = sample_patch();
        patch.fixtures.truncate(1);
        patch.fixtures[0].name = "PAR 64 CP62".into();
        patch.fixtures[0].model = "PAR 64 CP62".into();
        patch.fixtures[0].fixture_type = FixtureType::Dimmer;
        patch.fixtures[0].beam_angle = 11.0;
        patch.fixtures[0].beam_ratio = 2.18;
        patch.fixtures[0].beam_rotation = 30.0;
        assert!(patch.fixtures[0].is_par64());

        let opts = ExportOptions {
            paper: Paper::A3,
            scale: ExportScale::Fixed(50),
            ..Default::default()
        };
        let svg = render_plan_svg(&patch, &[], &opts);
        assert!(svg.contains("PAR 64 CP62"));
        // PAR 64 symbol emits a multi-point rounded polygon + protruding gel-frame rect + seam/axis lines
        assert!(svg.contains("<polygon points="));
        assert!(svg.contains("<rect x="));

        let pdf = render_plan_pdf(&patch, &[], &opts);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
    }

    #[test]
    fn render_plan_draws_all_pro_theatrical_and_stage_symbols() {
        let mut patch = sample_patch();
        let base = patch.fixtures[0].clone();
        patch.fixtures.clear();
        let specs = [
            ("PC 500W", FixtureType::Dimmer, FixtureShape::Pc),
            ("PC 1kW", FixtureType::Dimmer, FixtureShape::Pc),
            ("PC 2kW", FixtureType::Dimmer, FixtureShape::Pc),
            ("Fresnel 1kW", FixtureType::Dimmer, FixtureShape::Fresnel),
            ("Fresnel 5kW", FixtureType::Dimmer, FixtureShape::Fresnel),
            ("Cycliode ACP 1001", FixtureType::Dimmer, FixtureShape::Cyc),
            ("Profile 613SX", FixtureType::Dimmer, FixtureShape::Profile),
            ("Profile 614SX", FixtureType::Dimmer, FixtureShape::Profile),
            ("Profile 713SX", FixtureType::Dimmer, FixtureShape::Profile),
            ("Profile 714SX", FixtureType::Dimmer, FixtureShape::Profile),
            ("F1 (PAR 36)", FixtureType::Dimmer, FixtureShape::Pinspot),
            ("BT 250W", FixtureType::Dimmer, FixtureShape::Beamlight),
            ("Blinder 4-Lite", FixtureType::Dimmer, FixtureShape::Blinder4),
            ("LED Bar RGBW", FixtureType::LedPar, FixtureShape::LedBar),
            ("Strobe", FixtureType::Strobe, FixtureShape::Strobe),
            ("Fog Machine", FixtureType::Generic, FixtureShape::Fogger),
            ("Hazer", FixtureType::Generic, FixtureShape::Hazer),
        ];
        for (i, (model, ftype, expected_shape)) in specs.iter().enumerate() {
            let mut f = base.clone();
            f.id = format!("olc:{}", i + 1);
            f.channel = Some((i + 1) as u32);
            f.name = (*model).into();
            f.model = (*model).into();
            f.fixture_type = *ftype;
            f.position = Vec3::new(-3.0 + i as f32 * 1.2, 1.0, 5.0);
            assert_eq!(f.shape(), *expected_shape);
            patch.fixtures.push(f);
        }

        let opts = ExportOptions {
            paper: Paper::A3,
            scale: ExportScale::Fixed(50),
            ..Default::default()
        };
        let svg = render_plan_svg(&patch, &[], &opts);
        for (model, _, _) in &specs {
            assert!(svg.contains(model), "SVG missing {model}");
        }
        let pdf = render_plan_pdf(&patch, &[], &opts);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
    }

    #[test]
    fn render_plan_exports_rigging_angles_in_both_conventions() {
        let mut patch = sample_patch();
        patch.fixtures.truncate(1);
        patch.fixtures[0].fixture_type = FixtureType::Dimmer;
        patch.fixtures[0].position = Vec3::new(0.0, -3.0, 6.0);
        // dx=0, dy=3, dz=-6 -> plongée ≈ 63°, verticale ≈ 27°
        patch.fixtures[0].focus_point = Vec3::new(0.0, 0.0, 0.0);

        let opts_h = ExportOptions {
            paper: Paper::A3,
            scale: ExportScale::Fixed(50),
            show_angles: true,
            tilt_convention: TiltConvention::FromHorizontal,
            ..Default::default()
        };
        let svg_h = render_plan_svg(&patch, &[], &opts_h);
        assert!(svg_h.contains("63°"));
        let pdf_h = render_plan_pdf(&patch, &[], &opts_h);
        assert!(pdf_h.starts_with(b"%PDF-1.4\n"));

        let opts_v = ExportOptions {
            tilt_convention: TiltConvention::FromVertical,
            ..opts_h
        };
        let svg_v = render_plan_svg(&patch, &[], &opts_v);
        assert!(svg_v.contains("27°V"));
    }

    #[test]
    fn render_plan_filters_non_printable_and_hidden_layers() {
        let mut patch = sample_patch();
        patch.layers = viz_core::default_plan_layers();
        patch.layers.push(viz_core::PlanLayer {
            id: "floor_no_print".into(),
            name: "Floor No Print".into(),
            visibility: viz_core::LayerVisibility::Visible,
            locked: false,
            printable: false,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 45,
            builtin: false,
        });
        patch.fixtures[0].name = "KeepFixture".into();
        patch.fixtures[0].layer = String::new();
        patch.fixtures[1].name = "ExcludedFixture".into();
        patch.fixtures[1].layer = "floor_no_print".into();

        let svg = render_plan_svg(&patch, &[], &ExportOptions::default());
        assert!(svg.contains("KeepFixture"));
        assert!(!svg.contains("ExcludedFixture"));
        assert!(svg.contains("Instrument Summary (1)"));
    }

    #[test]
    fn render_plan_svg_includes_gel_cut_list_for_stacked_gels() {
        let mut patch = sample_patch();
        patch.fixtures[0].gel = "L201 + R119".into();
        patch.fixtures[1].gel = "L201".into();

        let svg = render_plan_svg(&patch, &[], &ExportOptions::default());
        assert!(svg.contains("id=\"layer-gel-summary\""));
        assert!(svg.contains("Gel Cut List (3)"));
        assert!(svg.contains("L201"));
        assert!(svg.contains("R119"));
        assert!(svg.contains("×2"));
        assert!(svg.contains("×1"));
        assert!(!svg.contains("more…"));
    }

    #[test]
    fn large_gel_list_adds_dedicated_pdf_page_and_multicolumn_svg_without_truncation() {
        let mut patch = sample_patch();
        let base = patch.fixtures[0].clone();
        patch.fixtures.clear();
        // 30 distinct Lee gel codes (will overflow a single A4 plot sheet column)
        let codes = [
            "L101", "L102", "L103", "L104", "L105", "L106", "L107", "L108", "L109", "L110",
            "L111", "L113", "L115", "L116", "L117", "L118", "L119", "L120", "L121", "L122",
            "L124", "L126", "L128", "L130", "L131", "L132", "L134", "L135", "L136", "L137",
        ];
        for (i, code) in codes.iter().enumerate() {
            let mut f = base.clone();
            f.id = format!("f{i}");
            f.channel = Some((i + 1) as u32);
            f.name = if i % 2 == 0 {
                "PC 1kW".into()
            } else {
                "Fresnel 5kW".into()
            };
            f.gel = (*code).into();
            patch.fixtures.push(f);
        }

        let opts = ExportOptions {
            paper: Paper::A4,
            ..Default::default()
        };

        // PDF: overflows A4 sheet -> automatically appends dedicated Gel Cut List pages
        // (1 plot page + 2 paginated gel pages for 30 gels on A4 = 3 pages total)
        let pdf = render_plan_pdf(&patch, &[], &opts);
        let pdf_str = String::from_utf8_lossy(&pdf);
        assert!(
            pdf_str.contains("/Count 3"),
            "expected 3 PDF pages (plot + 2 paginated gel pages)"
        );
        assert!(pdf_str.contains("Page 1/2"));
        assert!(pdf_str.contains("Page 2/2"));
        assert!(pdf_str.contains("see dedicated page"));
        assert!(!pdf_str.contains("more..."));
        for code in &codes {
            assert!(pdf_str.contains(code), "missing gel {code} in PDF dedicated page");
        }

        // SVG: single-page multi-column displays all 30 codes with zero truncation
        let svg = render_plan_svg(&patch, &[], &opts);
        assert!(!svg.contains("more…"));
        for code in &codes {
            assert!(svg.contains(code), "missing gel {code} in multi-column SVG");
        }

        // DedicatedPage mode forces dedicated page even for 1 gel
        let mut small = sample_patch();
        small.fixtures[0].gel = "L201".into();
        small.fixtures[1].gel.clear();
        let ded_opts = ExportOptions {
            paper: Paper::A3,
            gel_cut_list: GelCutListMode::DedicatedPage,
            ..Default::default()
        };
        let ded_pdf = render_plan_pdf(&small, &[], &ded_opts);
        assert!(String::from_utf8_lossy(&ded_pdf).contains("/Count 2"));
    }

    #[test]
    fn scenery_export_filters_by_per_mesh_layer_visibility_and_printability() {
        let mut patch = sample_patch();
        patch.layers.push(viz_core::PlanLayer {
            id: "draperie".into(),
            name: "DRAPERIE".into(),
            visibility: viz_core::LayerVisibility::Hidden,
            locked: true,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 21,
            builtin: false,
        });
        patch.layers.push(viz_core::PlanLayer {
            id: "decor".into(),
            name: "Décor".into(),
            visibility: viz_core::LayerVisibility::Visible,
            locked: true,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 22,
            builtin: false,
        });
        let make_quad = |layer: &str| SceneryMesh {
            name: layer.into(),
            layer: layer.into(),
            vertices: vec![
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 3.0, 0.0],
                [0.0, 3.0, 0.0],
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        };
        let opts = ExportOptions {
            show_scenery: true,
            ..Default::default()
        };
        let extract_scenery_group = |svg: &str| -> String {
            let start = svg.find("id=\"layer-scenery\"").unwrap();
            let rest = &svg[start..];
            let end = rest.find("</g>").unwrap();
            rest[..end].to_string()
        };
        // Hidden draperie layer produces no lines in layer-scenery
        let svg_hidden = render_plan_svg(&patch, &[make_quad("draperie")], &opts);
        assert!(!extract_scenery_group(&svg_hidden).contains("<line "));

        // Visible decor layer produces 4 boundary lines in layer-scenery
        let svg_visible = render_plan_svg(&patch, &[make_quad("decor")], &opts);
        assert_eq!(extract_scenery_group(&svg_visible).matches("<line ").count(), 4);
    }

    #[test]
    fn drapery_export_renders_top_wave_and_front_rect_and_respects_layer() {
        let mut patch = sample_patch();
        patch.draperies.push(viz_core::Drapery {
            uid: "dr1".into(),
            name: "Pendrillon J1".into(),
            kind: viz_core::DraperyKind::Leg,
            x1: -6.0,
            y1: 1.0,
            x2: -4.0,
            y2: 1.0,
            z_top: 7.0,
            height: 7.0,
            pleated: true,
            pleat_depth: 0.12,
            opening: 0.0,
            color: "#141418".into(),
            opacity: 1.0,
            layer: String::new(),
        });
        let extract_group = |svg: &str| -> String {
            let start = svg.find("id=\"layer-drapery\"").unwrap();
            let rest = &svg[start..];
            let end = rest.find("</g>").unwrap();
            rest[..end].to_string()
        };
        let opts_top = ExportOptions {
            projection: PlanProjection::Top,
            ..Default::default()
        };
        let svg_top = render_plan_svg(&patch, &[], &opts_top);
        assert!(extract_group(&svg_top).matches("<line ").count() >= 8);

        let opts_front = ExportOptions {
            projection: PlanProjection::Front,
            ..Default::default()
        };
        let svg_front = render_plan_svg(&patch, &[], &opts_front);
        assert_eq!(extract_group(&svg_front).matches("<line ").count(), 4);

        // Hiding the built-in drapery layer excludes it from export
        let mut hidden_layer = viz_core::default_plan_layers()
            .into_iter()
            .find(|l| l.id == viz_core::LAYER_DRAPERY)
            .unwrap();
        hidden_layer.printable = false;
        patch.layers.push(hidden_layer);
        let svg_hidden = render_plan_svg(&patch, &[], &opts_top);
        assert!(!extract_group(&svg_hidden).contains("<line "));
    }

    #[test]
    fn stage_deck_stairs_ramp_svg_export_and_layer_filter() {
        let mut patch = sample_patch();
        patch.scene_objects.push(viz_core::SceneObject {
            uid: "dk1".into(),
            name: "Deck 1".into(),
            kind: "riser".into(),
            primitive: "stage_deck".into(),
            size: [2.0, 1.0, 0.40],
            skirt: true,
            railings: "N".into(),
            layer: viz_core::LAYER_DECKS.into(),
            ..Default::default()
        });
        patch.scene_objects.push(viz_core::SceneObject {
            uid: "st1".into(),
            name: "Stairs 1".into(),
            kind: "architecture".into(),
            primitive: "stairs".into(),
            position: [2.0, 0.0, 0.0],
            size: [1.2, 2.0, 1.0],
            step_count: 5,
            layer: viz_core::LAYER_DECKS.into(),
            ..Default::default()
        });

        let opts = ExportOptions {
            projection: PlanProjection::Top,
            ..Default::default()
        };
        let svg = render_plan_svg(&patch, &[], &opts);
        assert!(svg.contains("id=\"layer-decks\""));
        assert!(svg.contains("2.0x1.0m"));
        assert!(svg.contains("H=+0.40m"));
        assert!(svg.contains("UP H=1.00m"));

        // Non-printable decks layer excludes deck geometry
        let mut hidden = viz_core::default_plan_layers()
            .into_iter()
            .find(|l| l.id == viz_core::LAYER_DECKS)
            .unwrap();
        hidden.printable = false;
        patch.layers.push(hidden);
        let svg_hid = render_plan_svg(&patch, &[], &opts);
        assert!(!svg_hid.contains("H=+0.40m"));
    }

    #[test]
    fn scenery_wall_cone_sphere_svg_export() {
        let mut patch = sample_patch();
        for (uid, prim, sz) in [
            ("w1", "wall", [4.0_f32, 0.15, 3.5]),
            ("c1", "cone", [1.2, 1.2, 2.0]),
            ("s1", "sphere", [1.0, 1.0, 1.0]),
        ] {
            patch.scene_objects.push(viz_core::SceneObject {
                uid: uid.into(),
                name: prim.into(),
                kind: "primitive".into(),
                primitive: prim.into(),
                size: sz,
                layer: viz_core::LAYER_SCENERY.into(),
                ..Default::default()
            });
        }
        let svg_top = render_plan_svg(
            &patch,
            &[],
            &ExportOptions {
                projection: PlanProjection::Top,
                ..Default::default()
            },
        );
        assert!(svg_top.contains("<polygon "));
    }

    #[test]
    fn av_led_wall_line_array_svg_export() {
        let mut patch = sample_patch();
        patch.scene_objects.push(viz_core::SceneObject {
            uid: "av1".into(),
            name: "LED Main".into(),
            kind: "video".into(),
            primitive: "led_wall".into(),
            position: [0.0, 4.0, 1.0],
            size: [6.0, 0.15, 3.5],
            layer: viz_core::LAYER_AV.into(),
            ..Default::default()
        });
        patch.scene_objects.push(viz_core::SceneObject {
            uid: "av2".into(),
            name: "PA Left".into(),
            kind: "audio".into(),
            primitive: "line_array".into(),
            position: [-5.0, -1.0, 5.0],
            size: [1.1, 0.65, 2.8],
            step_count: 8,
            layer: viz_core::LAYER_AV.into(),
            ..Default::default()
        });
        let svg = render_plan_svg(
            &patch,
            &[],
            &ExportOptions {
                projection: PlanProjection::Top,
                ..Default::default()
            },
        );
        assert!(svg.contains("LED 6.0×3.5m"));
        assert!(svg.contains("LA ×8 · Z=5.0m"));

        // Non-printable AV layer hides AV objects from export
        let mut hidden = viz_core::default_plan_layers()
            .into_iter()
            .find(|l| l.id == viz_core::LAYER_AV)
            .unwrap();
        hidden.printable = false;
        patch.layers.push(hidden);
        let svg_hid = render_plan_svg(
            &patch,
            &[],
            &ExportOptions {
                projection: PlanProjection::Top,
                ..Default::default()
            },
        );
        assert!(!svg_hid.contains("LED 6.0×3.5m"));
    }

    #[test]
    fn rigging_truss_cerce_ladder_svg_export() {
        let mut patch = sample_patch();
        patch.pipes.push(viz_core::LightingPipe {
            uid: "tr1".into(),
            name: "Pont Face".into(),
            x_min: -4.0,
            x_max: 4.0,
            y: 2.0,
            z: 6.5,
            kind: viz_core::PipeKind::TrussBox,
            truss_width: 0.30,
            truss_height: 0.30,
            bay_length: 0.50,
            ..Default::default()
        });
        patch.pipes.push(viz_core::LightingPipe {
            uid: "cr1".into(),
            name: "Cerce".into(),
            x_min: 0.0,
            x_max: 0.0,
            y: 0.0,
            z: 7.0,
            kind: viz_core::PipeKind::CurvedPipe,
            arc_radius: 2.5,
            arc_start_deg: 0.0,
            arc_sweep_deg: 360.0,
            ..Default::default()
        });
        patch.pipes.push(viz_core::LightingPipe {
            uid: "ld1".into(),
            name: "Echelle Cour".into(),
            x_min: 5.0,
            x_max: 5.0,
            y: -1.0,
            z: 6.0,
            kind: viz_core::PipeKind::Ladder,
            ladder_height: 3.0,
            rung_count: 4,
            ..Default::default()
        });

        let svg_top = render_plan_svg(
            &patch,
            &[],
            &ExportOptions {
                projection: PlanProjection::Top,
                ..Default::default()
            },
        );
        assert!(svg_top.contains("Pont Face · Z=6.5m"));
        assert!(svg_top.contains("Cerce · Ø5.0m · 360° · Z=7.0m"));
        assert!(svg_top.contains("Echelle Cour · H=3.0m"));

        let svg_front = render_plan_svg(
            &patch,
            &[],
            &ExportOptions {
                projection: PlanProjection::Front,
                ..Default::default()
            },
        );
        assert!(svg_front.contains("Echelle Cour · H=3.0m"));

        // Two symmetric fixtures on the Cerce must NOT generate an auto-detected horizontal pipe
        let mut cerce_patch = sample_patch();
        let template_fix = cerce_patch.fixtures[0].clone();
        cerce_patch.fixtures.clear();
        cerce_patch.pipes.push(viz_core::LightingPipe {
            uid: "cr1".into(),
            name: "Cerce".into(),
            x_min: 0.0,
            x_max: 0.0,
            y: 0.0,
            z: 7.0,
            kind: viz_core::PipeKind::CurvedPipe,
            arc_radius: 2.5,
            arc_start_deg: 0.0,
            arc_sweep_deg: 360.0,
            ..Default::default()
        });
        for (idx, x) in [-2.5_f32, 2.5].into_iter().enumerate() {
            let mut fx = template_fix.clone();
            fx.id = format!("cf{idx}");
            fx.channel = Some(idx as u32 + 1);
            fx.position = viz_core::Vec3 { x, y: 0.0, z: 7.0 };
            cerce_patch.fixtures.push(fx);
        }
        let svg_cerce = render_plan_svg(
            &cerce_patch,
            &[],
            &ExportOptions {
                projection: PlanProjection::Top,
                ..Default::default()
            },
        );
        let pipes_start = svg_cerce.find("id=\"layer-pipes\"").unwrap();
        let pipes_end = svg_cerce[pipes_start..].find("</g>").unwrap();
        let pipes_group = &svg_cerce[pipes_start..pipes_start + pipes_end];
        // Only the cerce label contains Z=7.0m (no extra auto-pipe label)
        assert_eq!(pipes_group.matches("Z=7.0m").count(), 1);
    }

    #[test]
    fn unplaced_fixtures_are_excluded_from_2d_export() {
        let mut p = Patch::default();
        let mut unplaced = Fixture {
            id: "olc:1".into(),
            channel: Some(1),
            unit: None,
            name: "HiddenUnplaced".into(),
            model: "Dimmer".into(),
            fixture_type: viz_core::FixtureType::Dimmer,
            gdtf: None,
            mode: None,
            address: None,
            footprint: None,
            position: viz_core::Vec3::new(0.0, 0.0, 4.0),
            focus_point: viz_core::Vec3::new(0.0, 0.0, 0.0),
            focus_point_uid: String::new(),
            orientation: viz_core::Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: viz_core::Shutters::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: Vec::new(),
            virtual_patch: false,
            placed: false,
            layer: String::new(),
            notes: String::new(),
        };
        let mut placed = unplaced.clone();
        placed.id = "olc:2".into();
        placed.channel = Some(2);
        placed.name = "VisiblePlaced".into();
        placed.placed = true;
        placed.position = viz_core::Vec3::new(1.0, 0.0, 5.0);
        unplaced.placed = false;
        p.fixtures.push(unplaced);
        p.fixtures.push(placed);

        let svg = render_plan_svg(&p, &[], &ExportOptions::default());
        assert!(!svg.contains("HiddenUnplaced"));
        assert!(svg.contains("VisiblePlaced"));
    }

    #[test]
    fn accessories_summary_counts_explicit_and_implicit_color_frames() {
        let mut f1 = Fixture {
            id: "olc:1".into(),
            channel: Some(1),
            unit: None,
            name: "PC 1".into(),
            model: "PC".into(),
            fixture_type: viz_core::FixtureType::Dimmer,
            gdtf: None,
            mode: None,
            address: None,
            footprint: None,
            position: viz_core::Vec3::new(0.0, 0.0, 5.0),
            focus_point: viz_core::Vec3::new(0.0, 0.0, 0.0),
            focus_point_uid: String::new(),
            orientation: viz_core::Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: viz_core::Shutters::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: vec!["barndoor".into(), "top_hat".into()],
            gel: "L201".into(),
            gel_color: "#c0d8ff".into(),
            channels: Vec::new(),
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };
        let mut f2 = f1.clone();
        f2.id = "olc:2".into();
        f2.accessories = vec!["barndoor".into(), "color_frame".into()];
        f1.gel = "L201".into();

        let refs = [&f1, &f2];
        let summary = build_accessories_summary(&refs);
        assert!(summary.contains(&("Barndoor".to_string(), 2)));
        assert!(summary.contains(&("Top Hat".to_string(), 1)));
        assert!(summary.contains(&("Color Frame".to_string(), 2)));

        let mut p = Patch::default();
        p.fixtures.push(f1);
        p.fixtures.push(f2);
        let svg = render_plan_svg(&p, &[], &ExportOptions::default());
        assert!(svg.contains("layer-accessories-summary"));
        assert!(svg.contains("Barndoor"));
    }
}
