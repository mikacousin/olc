//! Export views to 2D vector drawings: SVG (pivot format) and PDF 1.4.
//!
//! Generates millimeter-exact SVG and PDF light plots with Vectorworks-style
//! layers, fixture symbols, Label Legend, graphical scale bar, Instrument
//! Summary, and Title Block — zero external dependencies.

pub mod focus_notes;
mod footprint;
mod gel_cut_list;
mod pdf;
mod sheet;
mod symbols;

use gel_cut_list::draw_gel_cut_list_pages;
use sheet::draw_plan_sheet;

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

use pdf::{FontKind, PdfPageCanvas, TextAlign, build_pdf_document};
use viz_core::{Fixture, FixtureModel3D, Paper, Patch, SceneryMesh, TiltConvention, View};

pub use focus_notes::{
    CardPlanScale, FocusNoteRow, FocusNotesGroupBy, FocusNotesOptions, collect_focus_notes,
    project_beam_footprint_xy, render_focus_notes_cards_pdf, render_focus_notes_csv,
    render_focus_notes_table_pdf,
};
pub use footprint::{ModelFootprint2D, compute_model_footprint, convex_hull_2d};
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

pub(crate) fn paper_name(paper: Paper) -> &'static str {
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
pub(crate) trait VectorCanvas {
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
        let rot = if angle_deg.abs() < 1e-4 {
            0.0
        } else {
            -angle_deg
        };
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

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::FixtureShape;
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
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 1,
                    }),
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
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 50,
                    }),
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
        assert_eq!(
            ExportScale::Fixed(100).resolve(12.0, 10.0, 392.0, 269.0),
            100
        );
    }

    #[test]
    fn projection_roundtrips_all_planes() {
        let p = [1.5, -2.5, 5.5];
        for proj in [
            PlanProjection::Top,
            PlanProjection::Front,
            PlanProjection::Side,
        ] {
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
            &[
                PlanProjection::Top,
                PlanProjection::Front,
                PlanProjection::Side,
            ],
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
            (
                "Blinder 4-Lite",
                FixtureType::Dimmer,
                FixtureShape::Blinder4,
            ),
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
        // dx=0, dy=3, dz=-6 -> horizontal tilt ≈ 63°, vertical inclination ≈ 27°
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
            "L101", "L102", "L103", "L104", "L105", "L106", "L107", "L108", "L109", "L110", "L111",
            "L113", "L115", "L116", "L117", "L118", "L119", "L120", "L121", "L122", "L124", "L126",
            "L128", "L130", "L131", "L132", "L134", "L135", "L136", "L137",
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
            assert!(
                pdf_str.contains(code),
                "missing gel {code} in PDF dedicated page"
            );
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
        assert_eq!(
            extract_scenery_group(&svg_visible)
                .matches("<line ")
                .count(),
            4
        );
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
