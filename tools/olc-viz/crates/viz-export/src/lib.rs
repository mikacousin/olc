//! Export views to 2D vector drawings: SVG (pivot format), PDF, DXF.
//!
//! Generates millimeter-exact SVG light plots with Vectorworks-style layers,
//! fixture symbols, Label Legend, graphical scale bar, Instrument Summary,
//! and Title Block.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use viz_core::{Fixture, FixtureType, Paper, Patch, SceneryMesh, View};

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

/// Architectural scale for SVG light plot export.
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

/// Configuration for `render_plan_svg`.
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
    pub show_focus_lines: bool,
    pub show_pipes: bool,
    pub show_scenery: bool,
    pub show_summary: bool,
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
            show_focus_lines: false,
            show_pipes: true,
            show_scenery: true,
            show_summary: true,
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
    let p = proj.project([f.position.x, f.position.y, f.position.z]);
    let t = proj.project([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
    let du = t[0] - p[0];
    let dv = t[1] - p[1];
    if du * du + dv * dv > 0.01 {
        // SVG +Y is down, world +v is up -> screen vector is (du, -dv).
        // Symbol default points down (+SVG Y), i.e. angle 0.
        (-dv).atan2(du).to_degrees() - 90.0
    } else if proj == PlanProjection::Top {
        -f.orientation.yaw
    } else {
        0.0
    }
}

fn write_svg_symbol(
    out: &mut String,
    ftype: FixtureType,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    r: f32,
    fill: &str,
) {
    let _ = writeln!(
        out,
        "    <g transform=\"translate({cx:.2},{cy:.2}) rotate({angle_deg:.1})\">"
    );
    match ftype {
        FixtureType::MovingHead => {
            let s = r * 0.85;
            let _ = writeln!(
                out,
                "      <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" rx=\"0.5\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
                -s, -s, s * 2.0, s * 2.0
            );
            let _ = writeln!(
                out,
                "      <circle cx=\"0\" cy=\"0\" r=\"{:.2}\" fill=\"none\" stroke=\"#1c1e24\" stroke-width=\"0.3\"/>",
                r * 0.55
            );
            let _ = writeln!(
                out,
                "      <line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"{:.2}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
                r * 1.15
            );
        }
        FixtureType::LedPar => {
            let _ = writeln!(
                out,
                "      <circle cx=\"0\" cy=\"0\" r=\"{:.2}\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
                r * 0.85
            );
            let _ = writeln!(
                out,
                "      <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#1c1e24\" stroke-width=\"0.3\"/>",
                -r * 0.55, r * 0.45, r * 0.55, r * 0.45
            );
        }
        FixtureType::Strobe => {
            let _ = writeln!(
                out,
                "      <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
                -r * 1.1, -r * 0.45, r * 2.2, r * 0.9
            );
            let _ = writeln!(
                out,
                "      <line x1=\"{:.2}\" y1=\"0\" x2=\"{:.2}\" y2=\"0\" stroke=\"#1c1e24\" stroke-width=\"0.3\"/>",
                -r * 0.8, r * 0.8
            );
        }
        FixtureType::Laser => {
            let _ = writeln!(
                out,
                "      <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
                -r * 0.7, -r * 0.7, r * 1.4, r * 1.4
            );
            let _ = writeln!(
                out,
                "      <polygon points=\"{:.2},{:.2} 0,{:.2} {:.2},{:.2}\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.3\"/>",
                -r * 0.3, r * 0.45, r * 1.25, r * 0.3, r * 0.45
            );
        }
        FixtureType::Dimmer | FixtureType::Generic => {
            let _ = writeln!(
                out,
                "      <polygon points=\"{:.2},{:.2} {:.2},{:.2} {:.2},{:.2} {:.2},{:.2}\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
                -r * 0.45, -r * 0.95,
                r * 0.45, -r * 0.95,
                r * 0.78, r * 0.85,
                -r * 0.78, r * 0.85
            );
        }
    }
    let _ = writeln!(out, "    </g>");
}

/// Render a Vectorworks-style 2D lighting plan as a millimeter-exact SVG document.
pub fn render_plan_svg(patch: &Patch, scenery: &[SceneryMesh], opts: &ExportOptions) -> String {
    let (pw, ph) = opts.paper.size_mm();
    let margin = 10.0f32;
    let tb_w = 88.0f32.min((pw - 2.0 * margin) * 0.32);
    let tb_h = 34.0f32;
    let draw_x = margin + 4.0;
    let draw_y = margin + 4.0;
    let draw_w = (pw - 2.0 * margin - 8.0).max(40.0);
    let draw_h = (ph - 2.0 * margin - 8.0).max(40.0);

    // Compute scene bounds in projected 2D world coordinates
    let half_w = patch.stage.width * 0.5;
    let half_d = patch.stage.depth * 0.5;
    let (mut min_u, mut max_u, mut min_v, mut max_v) = match opts.projection {
        PlanProjection::Top => (-half_w, half_w, -half_d, half_d),
        PlanProjection::Front => (-half_w, half_w, 0.0, 8.0),
        PlanProjection::Side => (-half_d, half_d, 0.0, 8.0),
    };
    for f in &patch.fixtures {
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

    let to_svg = |uv: [f32; 2]| -> (f32, f32) {
        (
            vp_cx + (uv[0] - center_u) * mm_per_m,
            vp_cy - (uv[1] - center_v) * mm_per_m,
        )
    };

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

    // 1. Sheet background and technical border
    let _ = writeln!(out, "  <g id=\"layer-sheet\">");
    let _ = writeln!(
        out,
        "    <rect x=\"0\" y=\"0\" width=\"{pw:.1}\" height=\"{ph:.1}\" fill=\"#ffffff\"/>"
    );
    let _ = writeln!(
        out,
        "    <rect x=\"{margin:.1}\" y=\"{margin:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"none\" stroke=\"#1c1e24\" stroke-width=\"0.6\"/>",
        pw - 2.0 * margin,
        ph - 2.0 * margin
    );
    let _ = writeln!(out, "  </g>");

    // Clipped drawing layers
    let _ = writeln!(out, "  <g clip-path=\"url(#plan-clip)\">");

    // 2. Metric grid & stage outline
    let _ = writeln!(out, "  <g id=\"layer-grid\">");
    let spacing = patch.stage.grid_spacing.max(0.5);
    let u0 = (min_u / spacing).floor() as i32;
    let u1 = (max_u / spacing).ceil() as i32;
    for iu in u0..=u1 {
        let u = iu as f32 * spacing;
        let (x, y_top) = to_svg([u, max_v]);
        let (_, y_bot) = to_svg([u, min_v]);
        let (stroke, sw) = if iu == 0 { ("#37914b", 0.35) } else { ("#dcdee2", 0.2) };
        let _ = writeln!(
            out,
            "    <line x1=\"{x:.2}\" y1=\"{y_top:.2}\" x2=\"{x:.2}\" y2=\"{y_bot:.2}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"/>"
        );
    }
    let v0 = (min_v / spacing).floor() as i32;
    let v1 = (max_v / spacing).ceil() as i32;
    for iv in v0..=v1 {
        let v = iv as f32 * spacing;
        let (x_l, y) = to_svg([min_u, v]);
        let (x_r, _) = to_svg([max_u, v]);
        let (stroke, sw) = if iv == 0 { ("#be4141", 0.35) } else { ("#dcdee2", 0.2) };
        let _ = writeln!(
            out,
            "    <line x1=\"{x_l:.2}\" y1=\"{y:.2}\" x2=\"{x_r:.2}\" y2=\"{y:.2}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"/>"
        );
    }
    let _ = writeln!(out, "  </g>");

    let _ = writeln!(out, "  <g id=\"layer-stage\">");
    if patch.stage.enabled {
        match opts.projection {
            PlanProjection::Top => {
                let (x0, y0) = to_svg([-half_w, half_d]);
                let (x1, y1) = to_svg([half_w, -half_d]);
                let _ = writeln!(
                    out,
                    "    <rect x=\"{x0:.2}\" y=\"{y0:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" stroke=\"#3c3e44\" stroke-width=\"0.55\"/>",
                    (x1 - x0).abs(),
                    (y1 - y0).abs()
                );
            }
            PlanProjection::Front => {
                let (x0, y0) = to_svg([-half_w, 0.0]);
                let (x1, _) = to_svg([half_w, 0.0]);
                let _ = writeln!(
                    out,
                    "    <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y0:.2}\" stroke=\"#3c3e44\" stroke-width=\"0.6\"/>"
                );
            }
            PlanProjection::Side => {
                let (x0, y0) = to_svg([-half_d, 0.0]);
                let (x1, _) = to_svg([half_d, 0.0]);
                let _ = writeln!(
                    out,
                    "    <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y0:.2}\" stroke=\"#3c3e44\" stroke-width=\"0.6\"/>"
                );
            }
        }
    }
    let _ = writeln!(out, "  </g>");

    // 3. Scenery wireframe
    let _ = writeln!(out, "  <g id=\"layer-scenery\">");
    if opts.show_scenery {
        for mesh in scenery {
            for tri in mesh.indices.chunks_exact(3) {
                let (Some(&a), Some(&b), Some(&c)) = (
                    mesh.vertices.get(tri[0] as usize),
                    mesh.vertices.get(tri[1] as usize),
                    mesh.vertices.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let (ax, ay) = to_svg(opts.projection.project(a));
                let (bx, by) = to_svg(opts.projection.project(b));
                let (cx, cy) = to_svg(opts.projection.project(c));
                let _ = writeln!(
                    out,
                    "    <polygon points=\"{ax:.2},{ay:.2} {bx:.2},{by:.2} {cx:.2},{cy:.2}\" fill=\"none\" stroke=\"#91949c\" stroke-width=\"0.2\"/>"
                );
            }
        }
    }
    let _ = writeln!(out, "  </g>");

    // 4. Auto-detected horizontal pipes
    let _ = writeln!(out, "  <g id=\"layer-pipes\">");
    if opts.show_pipes && matches!(opts.projection, PlanProjection::Top | PlanProjection::Front) {
        for pipe in detect_pipes(&patch.fixtures) {
            let v = if opts.projection == PlanProjection::Top {
                pipe.y
            } else {
                pipe.z
            };
            let (x0, y) = to_svg([pipe.x_min, v]);
            let (x1, _) = to_svg([pipe.x_max, v]);
            let _ = writeln!(
                out,
                "    <line x1=\"{x0:.2}\" y1=\"{:.2}\" x2=\"{x1:.2}\" y2=\"{:.2}\" stroke=\"#505662\" stroke-width=\"0.4\"/>",
                y - 0.5,
                y - 0.5
            );
            let _ = writeln!(
                out,
                "    <line x1=\"{x0:.2}\" y1=\"{:.2}\" x2=\"{x1:.2}\" y2=\"{:.2}\" stroke=\"#505662\" stroke-width=\"0.4\"/>",
                y + 0.5,
                y + 0.5
            );
            let _ = writeln!(
                out,
                "    <text x=\"{:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"2.4\" fill=\"#5a5f69\">Z={:.1}m</text>",
                x1 + 1.5,
                y + 0.8,
                pipe.z
            );
        }
    }
    let _ = writeln!(out, "  </g>");

    // 5. Focus vectors
    let _ = writeln!(out, "  <g id=\"layer-focus\">");
    if opts.show_focus_lines {
        for f in &patch.fixtures {
            let (x0, y0) = to_svg(opts.projection.project([f.position.x, f.position.y, f.position.z]));
            let (x1, y1) = to_svg(opts.projection.project([
                f.focus_point.x,
                f.focus_point.y,
                f.focus_point.z,
            ]));
            if (x1 - x0).hypot(y1 - y0) > 1.5 {
                let _ = writeln!(
                    out,
                    "    <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"#c87814\" stroke-width=\"0.25\" stroke-dasharray=\"1.5,1.0\"/>"
                );
            }
        }
    }
    let _ = writeln!(out, "  </g>");

    // 6. Fixtures & Label Legend
    let sym_r = (0.24 * mm_per_m).clamp(2.2, 6.0);
    let _ = writeln!(out, "  <g id=\"layer-fixtures\">");
    for f in &patch.fixtures {
        let (cx, cy) = to_svg(opts.projection.project([f.position.x, f.position.y, f.position.z]));
        let fill = if !f.gel_color.is_empty() && f.gel_color.starts_with('#') {
            f.gel_color.as_str()
        } else {
            "#e8ebf0"
        };
        let angle = fixture_angle_deg(f, opts.projection);
        write_svg_symbol(&mut out, f.fixture_type, cx, cy, angle, sym_r, fill);
    }
    let _ = writeln!(out, "  </g>");

    let _ = writeln!(out, "  <g id=\"layer-labels\">");
    for f in &patch.fixtures {
        let (cx, cy) = to_svg(opts.projection.project([f.position.x, f.position.y, f.position.z]));
        if opts.show_channel {
            if let Some(ch) = f.channel {
                let by = cy - sym_r - 2.3;
                let _ = writeln!(
                    out,
                    "    <circle cx=\"{cx:.2}\" cy=\"{by:.2}\" r=\"2.1\" fill=\"#ffffff\" stroke=\"#1c1e24\" stroke-width=\"0.25\"/>"
                );
                let _ = writeln!(
                    out,
                    "    <text x=\"{cx:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"2.2\" text-anchor=\"middle\" fill=\"#16181e\">{ch}</text>",
                    by + 0.75
                );
            }
        }
        let mut ly = cy + sym_r + 2.4;
        if opts.show_address {
            if let Some(addr) = f.address {
                if !f.virtual_patch {
                    let _ = writeln!(
                        out,
                        "    <text x=\"{cx:.2}\" y=\"{ly:.2}\" class=\"mono\" font-size=\"2.0\" text-anchor=\"middle\" fill=\"#5a5f69\">{}.{:03}</text>",
                        addr.universe, addr.channel
                    );
                    ly += 2.4;
                }
            }
        }
        if opts.show_gel && !f.gel.is_empty() {
            let gel = xml_escape(&f.gel);
            let _ = writeln!(
                out,
                "    <text x=\"{cx:.2}\" y=\"{ly:.2}\" class=\"mono\" font-size=\"2.0\" text-anchor=\"middle\" fill=\"#16181e\">{gel}</text>"
            );
        }
        if opts.show_z_height {
            let _ = writeln!(
                out,
                "    <text x=\"{:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"1.9\" fill=\"#5a5f69\">Z{:.1}m</text>",
                cx + sym_r + 1.2,
                cy + 0.6,
                f.position.z
            );
        }
    }
    let _ = writeln!(out, "  </g>");
    let _ = writeln!(out, "  </g>"); // end clip-path

    // 7. Graphical scale bar (bottom-left)
    let _ = writeln!(out, "  <g id=\"layer-scalebar\">");
    let bar_meters = if scale <= 50 { 2 } else { 5 };
    let bar_w = world_to_paper_mm(bar_meters as f32, scale);
    let bx = margin + 6.0;
    let by = ph - margin - 8.0;
    let seg_w = bar_w / bar_meters as f32;
    for i in 0..bar_meters {
        let fill = if i % 2 == 0 { "#1c1e24" } else { "#ffffff" };
        let _ = writeln!(
            out,
            "    <rect x=\"{:.2}\" y=\"{by:.2}\" width=\"{seg_w:.2}\" height=\"2.0\" fill=\"{fill}\" stroke=\"#1c1e24\" stroke-width=\"0.25\"/>",
            bx + i as f32 * seg_w
        );
    }
    let _ = writeln!(
        out,
        "    <text x=\"{bx:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"2.4\" fill=\"#1c1e24\">0</text>",
        by - 1.2
    );
    let _ = writeln!(
        out,
        "    <text x=\"{:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"2.4\" text-anchor=\"end\" fill=\"#1c1e24\">{bar_meters} m (1:{scale})</text>",
        bx + bar_w,
        by - 1.2
    );
    let _ = writeln!(out, "  </g>");

    // 8. Instrument Summary (above Title Block)
    let tb_x = pw - margin - tb_w;
    let tb_y = ph - margin - tb_h;
    if opts.show_summary && !patch.fixtures.is_empty() {
        let mut grouped: BTreeMap<(String, u16), (FixtureType, Option<u16>, usize)> =
            BTreeMap::new();
        for f in &patch.fixtures {
            let label = if !f.name.trim().is_empty() {
                f.name.trim().to_string()
            } else {
                format!("{:?}", f.fixture_type)
            };
            let entry = grouped
                .entry((label, f.footprint.unwrap_or(0)))
                .or_insert((f.fixture_type, f.footprint, 0));
            entry.2 += 1;
        }
        let rows: Vec<_> = grouped.into_iter().take(14).collect();
        let row_h = 4.2f32;
        let sum_h = 7.0 + rows.len() as f32 * row_h + 2.0;
        let sum_y = (tb_y - sum_h - 2.0).max(margin + 2.0);
        let _ = writeln!(out, "  <g id=\"layer-summary\">");
        let _ = writeln!(
            out,
            "    <rect x=\"{tb_x:.2}\" y=\"{sum_y:.2}\" width=\"{tb_w:.2}\" height=\"{sum_h:.2}\" fill=\"#ffffff\" fill-opacity=\"0.95\" stroke=\"#1c1e24\" stroke-width=\"0.4\"/>"
        );
        let _ = writeln!(
            out,
            "    <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"2.8\" font-weight=\"bold\" fill=\"#16181e\">Instrument Summary ({})</text>",
            tb_x + 2.5,
            sum_y + 4.5,
            patch.fixtures.len()
        );
        for (i, ((name, _), (ftype, fp, count))) in rows.iter().enumerate() {
            let ry = sum_y + 8.5 + i as f32 * row_h;
            write_svg_symbol(&mut out, *ftype, tb_x + 4.5, ry - 0.8, 0.0, 1.4, "#e8ebf0");
            let fp_str = fp.map(|n| format!(" ({n}ch)")).unwrap_or_default();
            let label = xml_escape(&format!("{name}{fp_str}"));
            let _ = writeln!(
                out,
                "    <text x=\"{:.2}\" y=\"{ry:.2}\" font-size=\"2.4\" fill=\"#16181e\">{label}</text>",
                tb_x + 8.0
            );
            let _ = writeln!(
                out,
                "    <text x=\"{:.2}\" y=\"{ry:.2}\" class=\"mono\" font-size=\"2.4\" text-anchor=\"end\" fill=\"#5a5f69\">×{count}</text>",
                tb_x + tb_w - 2.5
            );
        }
        let _ = writeln!(out, "  </g>");
    }

    // 9. Title Block (bottom-right)
    let _ = writeln!(out, "  <g id=\"layer-titleblock\">");
    let _ = writeln!(
        out,
        "    <rect x=\"{tb_x:.2}\" y=\"{tb_y:.2}\" width=\"{tb_w:.2}\" height=\"{tb_h:.2}\" fill=\"#ffffff\" stroke=\"#1c1e24\" stroke-width=\"0.55\"/>"
    );
    let _ = writeln!(
        out,
        "    <line x1=\"{tb_x:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#1c1e24\" stroke-width=\"0.35\"/>",
        tb_y + 10.0,
        tb_x + tb_w,
        tb_y + 10.0
    );
    let _ = writeln!(
        out,
        "    <line x1=\"{tb_x:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#1c1e24\" stroke-width=\"0.3\"/>",
        tb_y + 23.0,
        tb_x + tb_w,
        tb_y + 23.0
    );
    let title = xml_escape(if opts.title_block.title.trim().is_empty() {
        "Lighting Plot"
    } else {
        opts.title_block.title.trim()
    });
    let venue = xml_escape(&opts.title_block.venue);
    let designer = xml_escape(&opts.title_block.designer);
    let date = xml_escape(&opts.title_block.date);
    let _ = writeln!(
        out,
        "    <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"4.2\" font-weight=\"bold\" fill=\"#16181e\">{title}</text>",
        tb_x + 3.0,
        tb_y + 6.8
    );
    let _ = writeln!(
        out,
        "    <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"2.6\" fill=\"#16181e\">Venue: {venue}</text>",
        tb_x + 3.0,
        tb_y + 15.0
    );
    let _ = writeln!(
        out,
        "    <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"2.6\" fill=\"#16181e\">LD: {designer}</text>",
        tb_x + 3.0,
        tb_y + 20.0
    );
    let _ = writeln!(
        out,
        "    <text x=\"{:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"2.4\" fill=\"#5a5f69\">Scale 1:{scale} · {} · {} · {} fixt.</text>",
        tb_x + 3.0,
        tb_y + 27.8,
        paper_name(opts.paper),
        opts.projection.label(),
        patch.fixtures.len()
    );
    let _ = writeln!(
        out,
        "    <text x=\"{:.2}\" y=\"{:.2}\" class=\"mono\" font-size=\"2.3\" fill=\"#5a5f69\">Date: {date} · OpenLightingConsole</text>",
        tb_x + 3.0,
        tb_y + 31.8
    );
    let _ = writeln!(out, "  </g>");

    let _ = writeln!(out, "</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{DmxAddress, Orientation, Stage, Vec3};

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
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            fixtures: vec![
                Fixture {
                    id: "1".into(),
                    channel: Some(1),
                    unit: Some(1),
                    name: "Robin <T1> & Co".into(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 1 }),
                    footprint: Some(49),
                    position: Vec3::new(-2.0, 2.0, 6.0),
                    focus_point: Vec3::new(0.0, 0.0, 0.0),
                    orientation: Orientation::default(),
                    beam_angle: 25.0,
                    static_gobo: String::new(),
                    gel: "L201".into(),
                    gel_color: "#88bbff".into(),
                    channels: Vec::new(),
                    virtual_patch: false,
                },
                Fixture {
                    id: "2".into(),
                    channel: Some(2),
                    unit: Some(2),
                    name: "Robin <T1> & Co".into(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 50 }),
                    footprint: Some(49),
                    position: Vec3::new(2.0, 2.0, 6.0),
                    focus_point: Vec3::new(0.0, 0.0, 0.0),
                    orientation: Orientation::default(),
                    beam_angle: 25.0,
                    static_gobo: String::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: Vec::new(),
                    virtual_patch: false,
                },
            ],
        };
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
}
