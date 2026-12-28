//! Focus Notes (*Notes de réglage*) computation and multi-format export:
//! - Multi-page A4 landscape **Table PDF** (`render_focus_notes_table_pdf`)
//! - Multi-page A4 portrait **Visual Focus Cards PDF** (`render_focus_notes_cards_pdf`)
//! - UTF-8 (with BOM) **CSV** (`render_focus_notes_csv`)

use std::collections::HashMap;
use std::fmt::Write as _;

use viz_core::{Fixture, FixtureShape, LightingPipe, Patch, Shutters};

use crate::pdf::{build_pdf_document, FontKind, PdfPageCanvas, TextAlign};

/// Grouping / sorting criterion for Focus Notes exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusNotesGroupBy {
    /// Sort numerically by console channel (plot-only fixtures at the end).
    #[default]
    Channel,
    /// Group by nearest lighting pipe / position, then by X coordinate.
    Pipe,
    /// Group by named Focus Point, then by console channel.
    FocusPoint,
}

impl FocusNotesGroupBy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Channel => "Channel",
            Self::Pipe => "Pipe / Position",
            Self::FocusPoint => "Focus Point",
        }
    }
}

/// Mini-plan framing mode for Visual Focus Cards (`Cards PDF`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardPlanScale {
    /// Zoom onto the projected beam footprint and focus point (min 6×6 m),
    /// keeping stage edges, CL/PL, metric grid, and scale bar visible.
    #[default]
    AutoFitBeam,
    /// Fixed scale locked to the full stage dimensions (+ 1 m margin) across all cards,
    /// without zooming out for distant FOH fixtures or grazing rays.
    FullStage,
}

impl CardPlanScale {
    pub fn label(self) -> &'static str {
        match self {
            Self::AutoFitBeam => "Auto-fit beam",
            Self::FullStage => "Full stage",
        }
    }
}

/// Options controlling Focus Notes filtering, grouping, and title block metadata.
#[derive(Debug, Clone)]
pub struct FocusNotesOptions {
    pub group_by: FocusNotesGroupBy,
    pub card_plan_scale: CardPlanScale,
    pub include_plot_only: bool,
    pub visible_layers_only: bool,
    pub title: String,
    pub venue: String,
    pub designer: String,
    pub date: String,
}

impl Default for FocusNotesOptions {
    fn default() -> Self {
        Self {
            group_by: FocusNotesGroupBy::Channel,
            card_plan_scale: CardPlanScale::AutoFitBeam,
            include_plot_only: true,
            visible_layers_only: true,
            title: "Focus Notes".to_string(),
            venue: String::new(),
            designer: String::new(),
            date: String::new(),
        }
    }
}

/// Computed focus-note row for a single fixture.
#[derive(Debug, Clone)]
pub struct FocusNoteRow {
    pub fixture_id: String,
    pub channel: Option<u32>,
    pub name: String,
    pub model: String,
    pub shape: FixtureShape,
    pub pipe_name: String,
    pub position: [f32; 3],
    pub focus_name: String,
    pub focus_point: [f32; 3],
    pub throw_m: f32,
    pub beam_angle_deg: f32,
    pub beam_diam_m: f32,
    pub beam_ratio: f32,
    pub beam_rotation: f32,
    pub gel: String,
    pub gel_color: String,
    pub static_gobo: String,
    pub static_iris: f32,
    pub beam_softness: f32,
    pub accessories: Vec<String>,
    pub shutters: Shutters,
    pub notes: String,
}

impl FocusNoteRow {
    pub fn channel_label(&self) -> String {
        match self.channel {
            Some(ch) => format!("#{ch}"),
            None => "Plot".to_string(),
        }
    }

    pub fn group_key(&self, group_by: FocusNotesGroupBy) -> String {
        match group_by {
            FocusNotesGroupBy::Channel => String::new(),
            FocusNotesGroupBy::Pipe => {
                if self.pipe_name.is_empty() {
                    "Unassigned Position".to_string()
                } else {
                    self.pipe_name.clone()
                }
            }
            FocusNotesGroupBy::FocusPoint => {
                if self.focus_name.is_empty() {
                    "Direct Focus (XYZ)".to_string()
                } else {
                    self.focus_name.clone()
                }
            }
        }
    }
}

/// Find the closest lighting pipe to `pos` within a 0.75 m horizontal & vertical tolerance.
fn match_fixture_pipe(pos: [f32; 3], pipes: &[LightingPipe]) -> String {
    let mut best: Option<(f32, &str)> = None;
    for pipe in pipes {
        let p0 = [pipe.x_min, pipe.y, pipe.z];
        let p1 = [pipe.x_max, pipe.effective_y2(), pipe.effective_z2()];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let dz = p1[2] - p0[2];
        let len_sq = dx * dx + dy * dy + dz * dz;
        let t = if len_sq > 1e-6 {
            (((pos[0] - p0[0]) * dx + (pos[1] - p0[1]) * dy + (pos[2] - p0[2]) * dz) / len_sq)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let qx = p0[0] + dx * t;
        let qy = p0[1] + dy * t;
        let qz = p0[2] + dz * t;
        let dxy = (pos[0] - qx).hypot(pos[1] - qy);
        let dz_abs = (pos[2] - qz).abs();
        if dxy <= 0.75 && dz_abs <= 0.75 {
            let dist = (dxy * dxy + dz_abs * dz_abs).sqrt();
            if best.is_none_or(|(bd, _)| dist < bd) {
                best = Some((dist, pipe.name.as_str()));
            }
        }
    }
    best.map(|(_, name)| name.to_string()).unwrap_or_default()
}

fn fixture_is_visible(patch: &Patch, f: &Fixture) -> bool {
    let layer_id = if f.layer.is_empty() {
        viz_core::LAYER_LIGHTING
    } else {
        f.layer.as_str()
    };
    patch
        .layers
        .iter()
        .find(|l| l.id == layer_id)
        .is_none_or(|l| l.visibility != viz_core::LayerVisibility::Hidden)
}

/// Compute and sort `FocusNoteRow` entries for all eligible fixtures in `patch`.
pub fn collect_focus_notes(patch: &Patch, opts: &FocusNotesOptions) -> Vec<FocusNoteRow> {
    let fp_names: HashMap<&str, &str> = patch
        .focus_points
        .iter()
        .map(|fp| (fp.uid.as_str(), fp.name.as_str()))
        .collect();

    let mut rows: Vec<FocusNoteRow> = Vec::new();
    for f in &patch.fixtures {
        if !f.placed {
            continue;
        }
        if !opts.include_plot_only && f.channel.is_none() {
            continue;
        }
        if opts.visible_layers_only && !fixture_is_visible(patch, f) {
            continue;
        }
        let pos = [f.position.x, f.position.y, f.position.z];
        let fp = [f.focus_point.x, f.focus_point.y, f.focus_point.z];
        let throw_m = ((fp[0] - pos[0]).powi(2)
            + (fp[1] - pos[1]).powi(2)
            + (fp[2] - pos[2]).powi(2))
        .sqrt();
        let angle = f.beam_angle.clamp(1.0, 170.0);
        let beam_diam_m = 2.0 * throw_m * (angle.to_radians() * 0.5).tan();
        let focus_name = if !f.focus_point_uid.is_empty() {
            fp_names
                .get(f.focus_point_uid.as_str())
                .copied()
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        };
        let pipe_name = match_fixture_pipe(pos, &patch.pipes);
        let model = if !f.model.is_empty() {
            f.model.clone()
        } else {
            f.name.clone()
        };
        rows.push(FocusNoteRow {
            fixture_id: f.id.clone(),
            channel: f.channel,
            name: f.name.clone(),
            model,
            shape: f.shape(),
            pipe_name,
            position: pos,
            focus_name,
            focus_point: fp,
            throw_m,
            beam_angle_deg: angle,
            beam_diam_m,
            beam_ratio: f.beam_ratio.clamp(1.0, 4.0),
            beam_rotation: f.beam_rotation,
            gel: f.gel.clone(),
            gel_color: f.gel_color.clone(),
            static_gobo: f.static_gobo.clone(),
            static_iris: f.static_iris,
            beam_softness: f.beam_softness,
            accessories: f.accessories.clone(),
            shutters: f.shutters,
            notes: f.notes.clone(),
        });
    }

    match opts.group_by {
        FocusNotesGroupBy::Channel => {
            rows.sort_by(|a, b| {
                let ca = a.channel.unwrap_or(u32::MAX);
                let cb = b.channel.unwrap_or(u32::MAX);
                ca.cmp(&cb).then_with(|| a.name.cmp(&b.name))
            });
        }
        FocusNotesGroupBy::Pipe => {
            rows.sort_by(|a, b| {
                let pa = if a.pipe_name.is_empty() {
                    "~"
                } else {
                    a.pipe_name.as_str()
                };
                let pb = if b.pipe_name.is_empty() {
                    "~"
                } else {
                    b.pipe_name.as_str()
                };
                pa.cmp(pb)
                    .then_with(|| {
                        a.position[0]
                            .partial_cmp(&b.position[0])
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| {
                        a.channel
                            .unwrap_or(u32::MAX)
                            .cmp(&b.channel.unwrap_or(u32::MAX))
                    })
            });
        }
        FocusNotesGroupBy::FocusPoint => {
            rows.sort_by(|a, b| {
                let fa = if a.focus_name.is_empty() {
                    "~"
                } else {
                    a.focus_name.as_str()
                };
                let fb = if b.focus_name.is_empty() {
                    "~"
                } else {
                    b.focus_name.as_str()
                };
                fa.cmp(fb).then_with(|| {
                    a.channel
                        .unwrap_or(u32::MAX)
                        .cmp(&b.channel.unwrap_or(u32::MAX))
                })
            });
        }
    }

    rows
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn format_shutters_short(s: &Shutters) -> String {
    if !s.is_active() {
        return String::new();
    }
    let labels = ["T", "R", "B", "L"];
    let mut parts: Vec<String> = Vec::new();
    for (i, [ins, ang]) in s.blades.iter().enumerate() {
        if *ins > 0.01 {
            let pct = (ins * 100.0).round() as i32;
            if ang.abs() > 0.5 {
                parts.push(format!("{}:{}%({:+.0}°)", labels[i], pct, ang));
            } else {
                parts.push(format!("{}:{}%", labels[i], pct));
            }
        }
    }
    if s.rotation.abs() > 0.5 {
        parts.push(format!("Rot:{:+.0}°", s.rotation));
    }
    parts.join(" ")
}

/// Export Focus Notes as a UTF-8 CSV (with BOM for Excel / LibreOffice Calc).
pub fn render_focus_notes_csv(patch: &Patch, opts: &FocusNotesOptions) -> String {
    let rows = collect_focus_notes(patch, opts);
    let mut out = String::from("\u{FEFF}");
    out.push_str(
        "Done,Channel,Name,Model,Pipe,PosX,PosY,PosZ,Gel,Gobo,IrisPct,Edge,Accessories,FocusPoint,FocusX,FocusY,FocusZ,ThrowM,BeamAngleDeg,BeamDiamM,Shutters,Notes\r\n",
    );
    let [ox, oy] = patch.stage.user_origin;
    for r in &rows {
        let ch = r.channel.map(|c| c.to_string()).unwrap_or_default();
        let shutters = format_shutters_short(&r.shutters);
        let iris_str = if r.static_iris < 99.9 {
            format!("{:.0}%", r.static_iris)
        } else {
            String::new()
        };
        let edge_str = if r.shape == FixtureShape::Profile {
            if r.beam_softness <= 0.05 {
                "Sharp".to_string()
            } else {
                format!("Soft {:.0}%", r.beam_softness * 100.0)
            }
        } else {
            String::new()
        };
        let acc_str = r.accessories.join(" ");
        let _ = writeln!(
            out,
            "[ ],{},{},{},{},{:.2},{:.2},{:.2},{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.1},{:.2},{},{}\r",
            csv_escape(&ch),
            csv_escape(&r.name),
            csv_escape(&r.model),
            csv_escape(&r.pipe_name),
            r.position[0] - ox,
            r.position[1] - oy,
            r.position[2],
            csv_escape(&r.gel),
            csv_escape(&r.static_gobo),
            csv_escape(&iris_str),
            csv_escape(&edge_str),
            csv_escape(&acc_str),
            csv_escape(&r.focus_name),
            r.focus_point[0] - ox,
            r.focus_point[1] - oy,
            r.focus_point[2],
            r.throw_m,
            r.beam_angle_deg,
            r.beam_diam_m,
            csv_escape(&shutters),
            csv_escape(&r.notes),
        );
    }
    out
}

/// Truncate a string cleanly to at most `max_chars` characters, appending `…` if cut.
fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let trimmed: String = head.chars().take(max_chars - 1).collect();
        format!("{trimmed}…")
    } else {
        head
    }
}

/// Word-wrap `text` into at most `max_lines` lines of roughly `max_chars` characters.
fn wrap_text(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    if text.trim().is_empty() || max_lines == 0 || max_chars == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for raw_line in text.lines() {
        let mut cur = String::new();
        for word in raw_line.split_whitespace() {
            if cur.is_empty() {
                cur.push_str(word);
            } else if cur.chars().count() + 1 + word.chars().count() <= max_chars {
                cur.push(' ');
                cur.push_str(word);
            } else {
                lines.push(truncate_chars(&cur, max_chars));
                if lines.len() >= max_lines {
                    return lines;
                }
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(truncate_chars(&cur, max_chars));
            if lines.len() >= max_lines {
                return lines;
            }
        }
    }
    lines
}

/// Clip a 2D polygon against the half-plane `nx * x + ny * y <= d` (Sutherland-Hodgman).
fn clip_poly_halfplane(poly: &[(f32, f32)], nx: f32, ny: f32, d: f32) -> Vec<(f32, f32)> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(poly.len() + 2);
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let da = nx * a.0 + ny * a.1 - d;
        let db = nx * b.0 + ny * b.1 - d;
        let a_in = da <= 0.0;
        let b_in = db <= 0.0;
        if a_in {
            out.push(a);
        }
        if a_in != b_in {
            let denom = da - db;
            if denom.abs() > 1e-6 {
                let t = (da / denom).clamp(0.0, 1.0);
                out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
    }
    out
}

/// Draw a vector 4-blade shutter gate diagram centered at `(cx, cy)` with radius `r` (mm).
fn draw_shutter_diagram(
    page: &mut PdfPageCanvas,
    cx: f32,
    cy: f32,
    r: f32,
    shutters: &Shutters,
    gel_color: &str,
) {
    let gate_fill = if !gel_color.is_empty() {
        gel_color
    } else {
        "#fff7df"
    };
    // Build 28-gon circle in sheet mm
    const SEG: usize = 28;
    let mut circle_pts: Vec<(f32, f32)> = Vec::with_capacity(SEG);
    for i in 0..SEG {
        let a = (i as f32 / SEG as f32) * std::f32::consts::TAU;
        circle_pts.push((cx + r * a.cos(), cy + r * a.sin()));
    }

    if !shutters.is_active() {
        page.circle(cx, cy, r, Some(gate_fill), Some(("#555b66", 0.22)), false);
        // Subtle open-gate crosshair
        page.line(
            cx - r * 0.55,
            cy,
            cx + r * 0.55,
            cy,
            "#b8bec8",
            0.12,
            false,
        );
        page.line(
            cx,
            cy - r * 0.55,
            cx,
            cy + r * 0.55,
            "#b8bec8",
            0.12,
            false,
        );
        return;
    }

    // Dark background (cut area) inside the gate circle
    page.circle(cx, cy, r, Some("#2b2f38"), Some(("#22252c", 0.25)), false);

    // Clip the lit aperture polygon by each active blade
    // Base inward normals for [Top, Right, Bottom, Left] in sheet coords (Y down):
    // Top blade enters from y = -r downward (lit region has y >= -r + 2*r*ins -> -y <= r - 2*r*ins)
    let base_angles_deg: [f32; 4] = [-90.0, 0.0, 90.0, 180.0];
    let mut lit = circle_pts;
    for (i, &[ins, tilt_deg]) in shutters.blades.iter().enumerate() {
        if ins <= 0.005 {
            continue;
        }
        let theta = (base_angles_deg[i] + tilt_deg + shutters.rotation).to_radians();
        // Outward normal pointing toward the blade edge (into the cut region)
        let nx = theta.cos();
        let ny = theta.sin();
        // Blade edge sits at signed distance `r * (1.0 - 2.0 * ins)` along (nx, ny) from center
        let offset = r * (1.0 - 2.0 * ins.clamp(0.0, 1.0));
        let d = nx * cx + ny * cy + offset;
        lit = clip_poly_halfplane(&lit, nx, ny, d);
        if lit.len() < 3 {
            break;
        }
    }
    if lit.len() >= 3 {
        page.polygon(&lit, Some(gate_fill), Some(("#1e2026", 0.22)), false);
    }
    // Crisp outer rim
    page.circle(cx, cy, r, None, Some(("#22252c", 0.28)), false);
}

fn draw_page_header(
    page: &mut PdfPageCanvas,
    opts: &FocusNotesOptions,
    subtitle: &str,
    page_num: usize,
    total_pages: usize,
    margin: f32,
) {
    let w = page.width_mm;
    let title = if opts.title.trim().is_empty() {
        "Focus Notes"
    } else {
        opts.title.trim()
    };
    page.text(
        margin,
        margin + 4.5,
        title,
        FontKind::SansBold,
        4.6,
        TextAlign::Start,
        "#151820",
    );
    let mut meta_parts: Vec<&str> = Vec::new();
    if !subtitle.is_empty() {
        meta_parts.push(subtitle);
    }
    if !opts.venue.trim().is_empty() {
        meta_parts.push(opts.venue.trim());
    }
    if !opts.designer.trim().is_empty() {
        meta_parts.push(opts.designer.trim());
    }
    if !opts.date.trim().is_empty() {
        meta_parts.push(opts.date.trim());
    }
    let meta = meta_parts.join("  |  ");
    page.text(
        margin,
        margin + 9.0,
        &meta,
        FontKind::Sans,
        2.6,
        TextAlign::Start,
        "#555b66",
    );
    page.text(
        w - margin,
        margin + 4.5,
        &format!("Page {page_num} / {total_pages}"),
        FontKind::Sans,
        2.8,
        TextAlign::End,
        "#444a54",
    );
    page.text(
        w - margin,
        margin + 9.0,
        &format!("Grouped by: {}", opts.group_by.label()),
        FontKind::Sans,
        2.4,
        TextAlign::End,
        "#666d78",
    );
    page.line(
        margin,
        margin + 11.2,
        w - margin,
        margin + 11.2,
        "#2b303a",
        0.35,
        false,
    );
}

/// Render Focus Notes as a multi-page A4 landscape vector PDF table (`297 × 210 mm`).
pub fn render_focus_notes_table_pdf(patch: &Patch, opts: &FocusNotesOptions) -> Vec<u8> {
    let rows = collect_focus_notes(patch, opts);
    let page_w = 297.0_f32;
    let page_h = 210.0_f32;
    let margin = 10.0_f32;
    let table_top = margin + 14.0;
    let header_h = 6.5_f32;
    let row_h = 10.2_f32;
    let group_h = 6.0_f32;
    let bottom_limit = page_h - margin - 3.0;

    // Pre-paginate items (group headers + rows) so we know total page count upfront
    #[derive(Clone)]
    enum TableItem {
        Group(String),
        Row(usize),
    }

    let mut pages_items: Vec<Vec<TableItem>> = vec![Vec::new()];
    let mut y = table_top + header_h;
    let mut current_group = String::new();

    for (idx, r) in rows.iter().enumerate() {
        let grp = r.group_key(opts.group_by);
        let need_group = !grp.is_empty() && grp != current_group;
        let needed_h = if need_group { group_h + row_h } else { row_h };
        if y + needed_h > bottom_limit && !pages_items.last().unwrap().is_empty() {
            pages_items.push(Vec::new());
            y = table_top + header_h;
        }
        if need_group {
            current_group = grp.clone();
            pages_items.last_mut().unwrap().push(TableItem::Group(grp));
            y += group_h;
        }
        pages_items.last_mut().unwrap().push(TableItem::Row(idx));
        y += row_h;
    }

    let total_pages = pages_items.len().max(1);
    let usable_w = page_w - 2.0 * margin; // 277 mm
    // Column X offsets and widths (sum = 277 mm)
    let cols: [(&str, f32); 9] = [
        ("OK", 8.0),
        ("Ch", 13.0),
        ("Type / Beam", 44.0),
        ("Pipe / Pos (Z)", 38.0),
        ("Gel", 24.0),
        ("Gobo", 24.0),
        ("Focus (Throw / Diam)", 44.0),
        ("Shutters", 18.0),
        ("Focus Notes", usable_w - 213.0), // 64 mm
    ];
    let mut col_x = [0.0_f32; 9];
    let mut acc = margin;
    for (i, &(_, cw)) in cols.iter().enumerate() {
        col_x[i] = acc;
        acc += cw;
    }

    let mut pages: Vec<PdfPageCanvas> = Vec::with_capacity(total_pages);
    for (p_idx, items) in pages_items.iter().enumerate() {
        let mut page = PdfPageCanvas::new(page_w, page_h);
        draw_page_header(
            &mut page,
            opts,
            &format!("Focus Table ({} fixtures)", rows.len()),
            p_idx + 1,
            total_pages,
            margin,
        );

        // Table column header bar
        page.rect(
            margin,
            table_top,
            usable_w,
            header_h,
            Some("#232730"),
            Some(("#232730", 0.2)),
        );
        for (i, &(label, cw)) in cols.iter().enumerate() {
            let align = if i == 0 || i == 1 || i == 7 {
                TextAlign::Center
            } else {
                TextAlign::Start
            };
            let tx = match align {
                TextAlign::Center => col_x[i] + cw * 0.5,
                _ => col_x[i] + 1.5,
            };
            page.text(
                tx,
                table_top + 4.3,
                label,
                FontKind::SansBold,
                2.5,
                align,
                "#ffffff",
            );
        }

        if rows.is_empty() {
            page.text(
                page_w * 0.5,
                table_top + 22.0,
                "No fixtures match the selected export filter.",
                FontKind::Sans,
                3.2,
                TextAlign::Center,
                "#666d78",
            );
            pages.push(page);
            continue;
        }

        let mut cy = table_top + header_h;
        let mut zebra = false;
        for item in items {
            match item {
                TableItem::Group(grp) => {
                    page.rect(
                        margin,
                        cy,
                        usable_w,
                        group_h,
                        Some("#e4e8f0"),
                        Some(("#c6cdd8", 0.18)),
                    );
                    page.text(
                        margin + 2.0,
                        cy + 4.2,
                        grp,
                        FontKind::SansBold,
                        2.8,
                        TextAlign::Start,
                        "#1b202b",
                    );
                    cy += group_h;
                    zebra = false;
                }
                TableItem::Row(idx) => {
                    let r = &rows[*idx];
                    let bg = if zebra { Some("#f7f8fb") } else { None };
                    zebra = !zebra;
                    page.rect(
                        margin,
                        cy,
                        usable_w,
                        row_h,
                        bg,
                        Some(("#dce0e8", 0.14)),
                    );

                    // 0. Checkbox
                    let cb_s = 3.4;
                    page.rect(
                        col_x[0] + (cols[0].1 - cb_s) * 0.5,
                        cy + (row_h - cb_s) * 0.5,
                        cb_s,
                        cb_s,
                        Some("#ffffff"),
                        Some(("#4b5260", 0.25)),
                    );

                    // 1. Channel
                    page.text(
                        col_x[1] + cols[1].1 * 0.5,
                        cy + 5.9,
                        &r.channel_label(),
                        FontKind::SansBold,
                        2.9,
                        TextAlign::Center,
                        "#141820",
                    );

                    // 2. Type / Beam
                    page.text(
                        col_x[2] + 1.5,
                        cy + 4.2,
                        &truncate_chars(&r.model, 24),
                        FontKind::SansBold,
                        2.5,
                        TextAlign::Start,
                        "#1a1e26",
                    );
                    let optics = if r.beam_ratio > 1.05 {
                        format!(
                            "{:.0}° (ratio {:.1}x)  {}",
                            r.beam_angle_deg,
                            r.beam_ratio,
                            truncate_chars(&r.name, 14)
                        )
                    } else {
                        format!(
                            "{:.0}°  {}",
                            r.beam_angle_deg,
                            truncate_chars(&r.name, 20)
                        )
                    };
                    page.text(
                        col_x[2] + 1.5,
                        cy + 8.0,
                        &truncate_chars(&optics, 29),
                        FontKind::Sans,
                        2.1,
                        TextAlign::Start,
                        "#555c68",
                    );

                    // 3. Pipe / Pos (Z) (relative to Stage User Origin)
                    let [ox, oy] = patch.stage.user_origin;
                    let ux = r.position[0] - ox;
                    let uy = r.position[1] - oy;
                    let pos_top = if !r.pipe_name.is_empty() {
                        truncate_chars(&r.pipe_name, 20)
                    } else {
                        format!("X:{ux:.1} Y:{uy:.1}")
                    };
                    let pos_sub = format!("({ux:.1}, {uy:.1}, Z:{:.1}m)", r.position[2]);
                    page.text(
                        col_x[3] + 1.5,
                        cy + 4.2,
                        &pos_top,
                        FontKind::Sans,
                        2.4,
                        TextAlign::Start,
                        "#1a1e26",
                    );
                    page.text(
                        col_x[3] + 1.5,
                        cy + 8.0,
                        &pos_sub,
                        FontKind::Mono,
                        2.0,
                        TextAlign::Start,
                        "#555c68",
                    );

                    // 4. Gel swatch + code
                    if !r.gel.is_empty() {
                        let sw_fill = if !r.gel_color.is_empty() {
                            r.gel_color.as_str()
                        } else {
                            "#d0d4dc"
                        };
                        page.rect(
                            col_x[4] + 1.5,
                            cy + 3.0,
                            3.6,
                            3.6,
                            Some(sw_fill),
                            Some(("#333842", 0.18)),
                        );
                        page.text(
                            col_x[4] + 6.2,
                            cy + 5.8,
                            &truncate_chars(&r.gel, 11),
                            FontKind::SansBold,
                            2.4,
                            TextAlign::Start,
                            "#1a1e26",
                        );
                    } else {
                        page.text(
                            col_x[4] + 2.0,
                            cy + 5.8,
                            "O/W",
                            FontKind::Sans,
                            2.2,
                            TextAlign::Start,
                            "#8c929e",
                        );
                    }

                    // 5. Gobo
                    if !r.static_gobo.is_empty() {
                        page.text(
                            col_x[5] + 1.5,
                            cy + 5.8,
                            &truncate_chars(&r.static_gobo, 14),
                            FontKind::Sans,
                            2.3,
                            TextAlign::Start,
                            "#1a1e26",
                        );
                    } else {
                        page.text(
                            col_x[5] + 2.0,
                            cy + 5.8,
                            "-",
                            FontKind::Sans,
                            2.3,
                            TextAlign::Start,
                            "#9aa0ac",
                        );
                    }

                    // 6. Focus Point + Throw / Beam diameter
                    let fp_top = if !r.focus_name.is_empty() {
                        truncate_chars(&r.focus_name, 22)
                    } else {
                        format!(
                            "({:.1}, {:.1}, {:.1})",
                            r.focus_point[0] - ox,
                            r.focus_point[1] - oy,
                            r.focus_point[2]
                        )
                    };
                    let fp_sub = format!("Throw {:.1}m  |  Diam {:.1}m", r.throw_m, r.beam_diam_m);
                    page.text(
                        col_x[6] + 1.5,
                        cy + 4.2,
                        &fp_top,
                        FontKind::SansBold,
                        2.4,
                        TextAlign::Start,
                        "#1a1e26",
                    );
                    page.text(
                        col_x[6] + 1.5,
                        cy + 8.0,
                        &fp_sub,
                        FontKind::Sans,
                        2.0,
                        TextAlign::Start,
                        "#555c68",
                    );

                    // 7. 4-blade shutter vector diagram
                    draw_shutter_diagram(
                        &mut page,
                        col_x[7] + cols[7].1 * 0.5,
                        cy + row_h * 0.5,
                        3.7,
                        &r.shutters,
                        &r.gel_color,
                    );

                    // 8. Notes (up to 2 wrapped lines)
                    let wrapped = wrap_text(&r.notes, 38, 2);
                    for (li, line) in wrapped.iter().enumerate() {
                        page.text(
                            col_x[8] + 1.5,
                            cy + 4.2 + li as f32 * 3.6,
                            line,
                            FontKind::Sans,
                            2.2,
                            TextAlign::Start,
                            "#22262e",
                        );
                    }

                    cy += row_h;
                }
            }
        }
        pages.push(page);
    }

    build_pdf_document(pages)
}

/// Project the fixture's real 3D beam (including oblique incidence, `beam_ratio`,
/// `beam_rotation`, `shutters`, and `FixtureShape`) onto the horizontal plane `z = plane_z`.
pub fn project_beam_footprint_xy(
    row: &FocusNoteRow,
    plane_z: f32,
    max_range_m: f32,
) -> Vec<[f32; 2]> {
    viz_core::project_beam_footprint_xy(
        row.position,
        row.focus_point,
        row.beam_angle_deg,
        row.beam_ratio,
        row.beam_rotation,
        row.shape,
        &row.shutters,
        plane_z,
        max_range_m,
    )
}

/// Compute `(cx_w, cy_w, scale_mm_per_m)` for a card mini-plan box `(w × h mm)`.
fn compute_card_mini_plan_view(
    w: f32,
    h: f32,
    patch: &Patch,
    row: &FocusNoteRow,
    footprint_xy: &[[f32; 2]],
    mode: CardPlanScale,
) -> (f32, f32, f32) {
    let hw = (patch.stage.width * 0.5).max(3.0);
    let hd = (patch.stage.depth * 0.5).max(3.0);
    let pad = 2.5;

    let (min_x, max_x, min_y, max_y) = match mode {
        CardPlanScale::FullStage => {
            let m = 1.0;
            (-hw - m, hw + m, -hd - m, hd + m)
        }
        CardPlanScale::AutoFitBeam => {
            let fx = row.focus_point[0];
            let fy = row.focus_point[1];
            let mut x0 = fx;
            let mut x1 = fx;
            let mut y0 = fy;
            let mut y1 = fy;

            // Include footprint vertices within a sensible radius around focus point
            // so a grazing horizon ray doesn't blow up the zoom.
            let max_rad = hw.max(hd) * 1.25 + 4.0;
            for &[bx, by] in footprint_xy {
                if (bx - fx).hypot(by - fy) <= max_rad {
                    x0 = x0.min(bx);
                    x1 = x1.max(bx);
                    y0 = y0.min(by);
                    y1 = y1.max(by);
                }
            }
            // Include fixture position when reasonably close (e.g. overhead/bridge);
            // distant FOH fixtures enter from the frame edge along the dashed sightline.
            if (row.position[0] - fx).hypot(row.position[1] - fy) <= 6.5 {
                x0 = x0.min(row.position[0]);
                x1 = x1.max(row.position[0]);
                y0 = y0.min(row.position[1]);
                y1 = y1.max(row.position[1]);
            }

            let raw_w = (x1 - x0).max(1.0);
            let raw_h = (y1 - y0).max(1.0);
            let margin_x = (raw_w * 0.25).max(1.2);
            let margin_y = (raw_h * 0.25).max(1.2);
            x0 -= margin_x;
            x1 += margin_x;
            y0 -= margin_y;
            y1 += margin_y;

            // Enforce minimum 6×6 m context window so stage lines/grid remain meaningful
            let min_span = 6.0_f32;
            if x1 - x0 < min_span {
                let c = 0.5 * (x0 + x1);
                x0 = c - min_span * 0.5;
                x1 = c + min_span * 0.5;
            }
            if y1 - y0 < min_span {
                let c = 0.5 * (y0 + y1);
                y0 = c - min_span * 0.5;
                y1 = c + min_span * 0.5;
            }
            (x0, x1, y0, y1)
        }
    };

    let span_x = (max_x - min_x).max(1.0);
    let span_y = (max_y - min_y).max(1.0);
    let scale = ((w - 2.0 * pad) / span_x).min((h - 2.0 * pad) / span_y);
    ((min_x + max_x) * 0.5, (min_y + max_y) * 0.5, scale)
}

/// Draw a compact stage mini-plan inside a visual focus card showing the stage outline,
/// metric grid, fixture position, sightline, focus target, real projected beam footprint,
/// and a graphical scale bar.
#[allow(clippy::too_many_arguments)]
fn draw_card_mini_plan(
    page: &mut PdfPageCanvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    patch: &Patch,
    row: &FocusNoteRow,
    mode: CardPlanScale,
) {
    page.rect(x, y, w, h, Some("#fafbfd"), Some(("#c4cbd6", 0.2)));

    let hw = (patch.stage.width * 0.5).max(3.0);
    let hd = (patch.stage.depth * 0.5).max(3.0);
    let plane_z = if row.position[2] > 0.25 {
        0.0
    } else {
        row.focus_point[2]
    };
    let max_range = (hw.hypot(hd) * 2.4).max(row.throw_m * 2.5).max(16.0);
    let footprint_xy = project_beam_footprint_xy(row, plane_z, max_range);

    let (cx_w, cy_w, scale) = compute_card_mini_plan_view(w, h, patch, row, &footprint_xy, mode);
    let cx_p = x + w * 0.5;
    let cy_p = y + h * 0.5;

    // World (+X right, +Y upstage -> up on paper) to PDF sheet (Y down)
    let to_pt = |wx: f32, wy: f32| -> (f32, f32) {
        (cx_p + (wx - cx_w) * scale, cy_p - (wy - cy_w) * scale)
    };

    page.push_clip_rect(x + 0.3, y + 0.3, w - 0.6, h - 0.6);

    // Stage box
    let (sx0, sy0) = to_pt(-hw, hd);
    let (sx1, sy1) = to_pt(hw, -hd);
    page.rect(
        sx0,
        sy0,
        (sx1 - sx0).abs(),
        (sy1 - sy0).abs(),
        Some("#f0f3f7"),
        Some(("#8c95a6", 0.24)),
    );

    // Faint metric grid aligned to world origin
    let grid_step_m: f32 = if scale >= 3.8 {
        1.0
    } else if scale >= 1.7 {
        2.0
    } else {
        5.0
    };
    let vis_half_x = (w * 0.5) / scale + grid_step_m;
    let vis_half_y = (h * 0.5) / scale + grid_step_m;
    let gx_start = ((cx_w - vis_half_x) / grid_step_m).floor() as i32;
    let gx_end = ((cx_w + vis_half_x) / grid_step_m).ceil() as i32;
    let gy_start = ((cy_w - vis_half_y) / grid_step_m).floor() as i32;
    let gy_end = ((cy_w + vis_half_y) / grid_step_m).ceil() as i32;
    for ix in gx_start..=gx_end {
        if ix == 0 {
            continue;
        }
        let wx = ix as f32 * grid_step_m;
        let (p0, p1) = (to_pt(wx, cy_w - vis_half_y), to_pt(wx, cy_w + vis_half_y));
        page.line(p0.0, p0.1, p1.0, p1.1, "#e2e6ee", 0.1, false);
    }
    for iy in gy_start..=gy_end {
        if iy == 0 {
            continue;
        }
        let wy = iy as f32 * grid_step_m;
        let (p0, p1) = (to_pt(cx_w - vis_half_x, wy), to_pt(cx_w + vis_half_x, wy));
        page.line(p0.0, p0.1, p1.0, p1.1, "#e2e6ee", 0.1, false);
    }

    // Centerline & plaster line
    let (cl_t0, cl_t1) = (to_pt(0.0, hd), to_pt(0.0, -hd));
    page.line(cl_t0.0, cl_t0.1, cl_t1.0, cl_t1.1, "#b4bccb", 0.16, true);
    let (pl_l, pl_r) = (to_pt(-hw, 0.0), to_pt(hw, 0.0));
    page.line(pl_l.0, pl_l.1, pl_r.0, pl_r.1, "#b4bccb", 0.16, true);

    // Real projected beam footprint on stage floor
    let (fx, fy) = to_pt(row.position[0], row.position[1]);
    let (tx, ty) = to_pt(row.focus_point[0], row.focus_point[1]);
    if footprint_xy.len() >= 3 {
        let beam_poly: Vec<(f32, f32)> = footprint_xy
            .iter()
            .map(|&[wx, wy]| to_pt(wx, wy))
            .collect();
        let beam_fill = if !row.gel_color.is_empty() {
            row.gel_color.as_str()
        } else {
            "#ffe8a3"
        };
        page.polygon(&beam_poly, Some(beam_fill), Some(("#c07a1c", 0.22)), false);
    }

    // Sightline from fixture to focus point
    page.line(fx, fy, tx, ty, "#404a5a", 0.22, true);

    // Focus point crosshair
    page.line(tx - 1.4, ty, tx + 1.4, ty, "#b83227", 0.26, false);
    page.line(tx, ty - 1.4, tx, ty + 1.4, "#b83227", 0.26, false);

    // Fixture marker
    page.circle(fx, fy, 1.35, Some("#1e2430"), Some(("#ffffff", 0.2)), false);

    // Compact scale bar in bottom-left corner
    let bar_m: f32 = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|&m| m * scale >= 6.0)
        .unwrap_or(10.0);
    let bar_mm = (bar_m * scale).min(w * 0.45);
    let bx0 = x + 1.8;
    let by0 = y + h - 2.2;
    page.rect(
        bx0 - 0.8,
        by0 - 3.0,
        bar_mm + 1.6,
        3.8,
        Some("#ffffff"),
        None,
    );
    page.line(bx0, by0, bx0 + bar_mm, by0, "#333945", 0.28, false);
    page.line(bx0, by0 - 0.8, bx0, by0 + 0.3, "#333945", 0.22, false);
    page.line(
        bx0 + bar_mm,
        by0 - 0.8,
        bx0 + bar_mm,
        by0 + 0.3,
        "#333945",
        0.22,
        false,
    );
    page.text(
        bx0 + bar_mm * 0.5,
        by0 - 0.9,
        &format!("{bar_m:.0}m"),
        FontKind::Sans,
        1.7,
        TextAlign::Center,
        "#333945",
    );

    page.pop_state();
}

/// Render Focus Notes as multi-page A4 portrait **Visual Focus Cards** (`210 × 297 mm`, 2×3 = 6 cards/page).
pub fn render_focus_notes_cards_pdf(patch: &Patch, opts: &FocusNotesOptions) -> Vec<u8> {
    let rows = collect_focus_notes(patch, opts);
    let page_w = 210.0_f32;
    let page_h = 297.0_f32;
    let margin = 10.0_f32;
    let top_y = margin + 14.5;
    let cols_per_page = 2usize;
    let rows_per_page = 3usize;
    let per_page = cols_per_page * rows_per_page;
    let gap_x = 5.0_f32;
    let gap_y = 5.0_f32;
    let card_w = (page_w - 2.0 * margin - gap_x) / cols_per_page as f32; // 92.5 mm
    let card_h = (page_h - top_y - margin - gap_y * (rows_per_page as f32 - 1.0))
        / rows_per_page as f32; // ~84 mm

    let total_pages = rows.len().div_ceil(per_page).max(1);
    let mut pages: Vec<PdfPageCanvas> = Vec::with_capacity(total_pages);

    for p_idx in 0..total_pages {
        let mut page = PdfPageCanvas::new(page_w, page_h);
        draw_page_header(
            &mut page,
            opts,
            &format!("Visual Focus Cards ({} fixtures)", rows.len()),
            p_idx + 1,
            total_pages,
            margin,
        );

        if rows.is_empty() {
            page.text(
                page_w * 0.5,
                top_y + 30.0,
                "No fixtures match the selected export filter.",
                FontKind::Sans,
                3.2,
                TextAlign::Center,
                "#666d78",
            );
            pages.push(page);
            break;
        }

        let start = p_idx * per_page;
        let end = (start + per_page).min(rows.len());
        for (slot, row) in rows[start..end].iter().enumerate() {
            let col = slot % cols_per_page;
            let r_i = slot / cols_per_page;
            let cx = margin + col as f32 * (card_w + gap_x);
            let cy = top_y + r_i as f32 * (card_h + gap_y);

            // Outer card frame
            page.rect(
                cx,
                cy,
                card_w,
                card_h,
                Some("#ffffff"),
                Some(("#2e3440", 0.32)),
            );

            // Card header bar
            let hdr_h = 9.0;
            page.rect(
                cx,
                cy,
                card_w,
                hdr_h,
                Some("#232730"),
                Some(("#232730", 0.2)),
            );
            // Checkbox on right of header
            page.rect(
                cx + card_w - 6.2,
                cy + 2.3,
                4.2,
                4.2,
                Some("#ffffff"),
                Some(("#cbd2de", 0.25)),
            );
            page.text(
                cx + 2.5,
                cy + 5.7,
                &row.channel_label(),
                FontKind::SansBold,
                3.6,
                TextAlign::Start,
                "#ffffff",
            );
            page.text(
                cx + 15.5,
                cy + 4.3,
                &truncate_chars(&row.model, 24),
                FontKind::SansBold,
                2.5,
                TextAlign::Start,
                "#f0f3f8",
            );
            let pipe_txt = if !row.pipe_name.is_empty() {
                format!("{}  (Z:{:.1}m)", row.pipe_name, row.position[2])
            } else {
                format!(
                    "Pos ({:.1}, {:.1}, {:.1}m)",
                    row.position[0], row.position[1], row.position[2]
                )
            };
            page.text(
                cx + 15.5,
                cy + 7.7,
                &truncate_chars(&pipe_txt, 30),
                FontKind::Sans,
                2.0,
                TextAlign::Start,
                "#b8c0ce",
            );

            // Left: mini stage plan (43 × 39 mm)
            let plan_x = cx + 2.5;
            let plan_y = cy + hdr_h + 2.5;
            let plan_w = 43.0;
            let plan_h = 39.0;
            draw_card_mini_plan(
                &mut page,
                plan_x,
                plan_y,
                plan_w,
                plan_h,
                patch,
                row,
                opts.card_plan_scale,
            );

            // Right: shutter diagram + key specs
            let info_x = plan_x + plan_w + 3.0;
            let info_w = cx + card_w - info_x - 2.5;
            let sh_r = 9.0;
            draw_shutter_diagram(
                &mut page,
                info_x + info_w * 0.5,
                plan_y + sh_r + 1.0,
                sh_r,
                &row.shutters,
                &row.gel_color,
            );

            let mut sy = plan_y + sh_r * 2.0 + 5.5;
            // Focus point name
            let fp_lbl = if !row.focus_name.is_empty() {
                format!("FP: {}", truncate_chars(&row.focus_name, 16))
            } else {
                format!(
                    "FP: {:.1},{:.1},{:.1}",
                    row.focus_point[0], row.focus_point[1], row.focus_point[2]
                )
            };
            page.text(
                info_x,
                sy,
                &fp_lbl,
                FontKind::SansBold,
                2.3,
                TextAlign::Start,
                "#1a1e26",
            );
            sy += 3.8;
            page.text(
                info_x,
                sy,
                &format!("Throw {:.1}m | {:.0}°", row.throw_m, row.beam_angle_deg),
                FontKind::Sans,
                2.1,
                TextAlign::Start,
                "#4a515e",
            );
            sy += 3.6;
            page.text(
                info_x,
                sy,
                &format!("Beam diam: {:.1} m", row.beam_diam_m),
                FontKind::Sans,
                2.1,
                TextAlign::Start,
                "#4a515e",
            );
            sy += 4.2;

            // Gel swatch + Gobo
            if !row.gel.is_empty() {
                let sw = if !row.gel_color.is_empty() {
                    row.gel_color.as_str()
                } else {
                    "#d0d4dc"
                };
                page.rect(info_x, sy - 2.7, 3.2, 3.2, Some(sw), Some(("#333842", 0.18)));
                page.text(
                    info_x + 4.3,
                    sy,
                    &truncate_chars(&row.gel, 14),
                    FontKind::SansBold,
                    2.2,
                    TextAlign::Start,
                    "#1a1e26",
                );
            } else {
                page.text(
                    info_x,
                    sy,
                    "Gel: O/W",
                    FontKind::Sans,
                    2.1,
                    TextAlign::Start,
                    "#7a818f",
                );
            }
            if !row.static_gobo.is_empty() {
                sy += 3.6;
                page.text(
                    info_x,
                    sy,
                    &format!("Gobo: {}", truncate_chars(&row.static_gobo, 13)),
                    FontKind::Sans,
                    2.1,
                    TextAlign::Start,
                    "#1a1e26",
                );
            }
            if row.shape == FixtureShape::Profile {
                sy += 3.6;
                let edge_lbl = if row.beam_softness <= 0.05 {
                    "Edge: Sharp".to_string()
                } else {
                    format!("Edge: Soft {:.0}%", row.beam_softness * 100.0)
                };
                page.text(
                    info_x,
                    sy,
                    &edge_lbl,
                    FontKind::Sans,
                    2.1,
                    TextAlign::Start,
                    "#1a1e26",
                );
            }
            if row.static_iris < 99.9 {
                sy += 3.6;
                page.text(
                    info_x,
                    sy,
                    &format!("Iris: {:.0}%", row.static_iris),
                    FontKind::Sans,
                    2.1,
                    TextAlign::Start,
                    "#1a1e26",
                );
            }
            if !row.accessories.is_empty() {
                sy += 3.6;
                page.text(
                    info_x,
                    sy,
                    &format!("Acc: {}", truncate_chars(&row.accessories.join(", "), 18)),
                    FontKind::Sans,
                    2.0,
                    TextAlign::Start,
                    "#4a5160",
                );
            }

            // Bottom notes box
            let notes_y = plan_y + plan_h + 2.5;
            let notes_h = (cy + card_h - 2.5 - notes_y).max(12.0);
            page.rect(
                cx + 2.5,
                notes_y,
                card_w - 5.0,
                notes_h,
                Some("#f8f9fc"),
                Some(("#d0d5df", 0.18)),
            );
            page.text(
                cx + 4.0,
                notes_y + 3.4,
                "NOTES:",
                FontKind::SansBold,
                2.0,
                TextAlign::Start,
                "#6a7180",
            );
            let lines = wrap_text(&row.notes, 48, 4);
            for (li, line) in lines.iter().enumerate() {
                page.text(
                    cx + 4.0,
                    notes_y + 7.2 + li as f32 * 3.6,
                    line,
                    FontKind::Sans,
                    2.2,
                    TextAlign::Start,
                    "#1d222b",
                );
            }
        }
        pages.push(page);
    }

    build_pdf_document(pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{FixtureType, FocusPoint, Orientation, PlanLayer, Stage, Vec3};

    fn sample_patch_for_focus_notes() -> Patch {
        let shutters = Shutters {
            blades: [[0.25, 5.0], [0.0, 0.0], [0.15, -3.0], [0.0, 0.0]],
            rotation: 10.0,
        };

        Patch {
            version: 1,
            stage: Stage {
                enabled: true,
                width: 12.0,
                depth: 10.0,
                ..Stage::default()
            },
            fixtures: vec![
                Fixture {
                    id: "dev:10".into(),
                    channel: Some(10),
                    unit: Some(1),
                    name: "Face Jardin".into(),
                    model: "ETC Source Four 26".into(),
                    fixture_type: FixtureType::Dimmer,
                    gdtf: None,
                    mode: None,
                    address: None,
                    footprint: None,
                    position: Vec3::new(-2.0, -3.0, 6.0),
                    focus_point: Vec3::new(0.0, 0.0, 1.5),
                    focus_point_uid: "fp-center".into(),
                    orientation: Orientation::default(),
                    beam_angle: 26.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters,
                    static_gobo: "breakup.png".into(),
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
                    notes: "Soft edge, cut proscenium, \"warm\" key".into(),
                },
                Fixture {
                    id: "plot:pf1".into(),
                    channel: None,
                    unit: None,
                    name: "Extra PAR".into(),
                    model: "PAR 64 CP62".into(),
                    fixture_type: FixtureType::Dimmer,
                    gdtf: None,
                    mode: None,
                    address: None,
                    footprint: None,
                    position: Vec3::new(2.0, -3.0, 6.0),
                    focus_point: Vec3::new(2.0, 1.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 14.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 2.18,
                    beam_rotation: 30.0,
                    shutters: Shutters::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: "R02".into(),
                    gel_color: "#ffd9a0".into(),
                    channels: Vec::new(),
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
            ],
            pipes: vec![LightingPipe {
                uid: "p1".into(),
                name: "LX 1".into(),
                x_min: -5.0,
                x_max: 5.0,
                y: -3.0,
                z: 6.0,
                y2: None,
                z2: None,
                diameter: 0.05,
                layer: String::new(),
                ..Default::default()
            }],
            focus_points: vec![FocusPoint {
                uid: "fp-center".into(),
                name: "Center".into(),
                x: 0.0,
                y: 0.0,
                z: 1.5,
                radius: 0.45,
                color: "#f0a030".into(),
                layer: String::new(),
            }],
            layers: vec![PlanLayer {
                id: viz_core::LAYER_LIGHTING.into(),
                name: "Lighting".into(),
                visibility: viz_core::LayerVisibility::Visible,
                locked: false,
                printable: true,
                opacity: 1.0,
                default_z: None,
                order: 50,
                builtin: true,
            }],
            ..Patch::default()
        }
    }

    #[test]
    fn collect_computes_pipe_focus_throw_and_beam_diameter() {
        let patch = sample_patch_for_focus_notes();
        let rows = collect_focus_notes(&patch, &FocusNotesOptions::default());
        assert_eq!(rows.len(), 2);
        let r0 = &rows[0];
        assert_eq!(r0.channel, Some(10));
        assert_eq!(r0.pipe_name, "LX 1");
        assert_eq!(r0.focus_name, "Center");
        // sqrt(2^2 + 3^2 + 4.5^2) = sqrt(33.25) ~= 5.766
        assert!((r0.throw_m - 5.766).abs() < 0.02);
        // 2 * 5.766 * tan(13 deg) ~= 2.66 m
        assert!((r0.beam_diam_m - 2.66).abs() < 0.05);

        // Filtering out plot-only fixtures
        let opts_no_plot = FocusNotesOptions {
            include_plot_only: false,
            ..Default::default()
        };
        let rows2 = collect_focus_notes(&patch, &opts_no_plot);
        assert_eq!(rows2.len(), 1);
    }

    #[test]
    fn render_csv_has_bom_and_rfc4180_escaping() {
        let patch = sample_patch_for_focus_notes();
        let csv = render_focus_notes_csv(&patch, &FocusNotesOptions::default());
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("LX 1"));
        assert!(csv.contains("Center"));
        assert!(csv.contains("\"Soft edge, cut proscenium, \"\"warm\"\" key\""));
    }

    #[test]
    fn render_table_and_cards_pdfs_produce_valid_multipage_pdfs() {
        let mut patch = sample_patch_for_focus_notes();
        // Duplicate fixtures to force multi-page output on both table and cards
        for i in 11..35 {
            let mut f = patch.fixtures[0].clone();
            f.id = format!("dev:{i}");
            f.channel = Some(i);
            patch.fixtures.push(f);
        }

        let opts = FocusNotesOptions {
            title: "Hamlet Act I".into(),
            group_by: FocusNotesGroupBy::Pipe,
            ..Default::default()
        };

        let table_pdf = render_focus_notes_table_pdf(&patch, &opts);
        assert!(table_pdf.starts_with(b"%PDF-1.4\n"));
        assert!(table_pdf.ends_with(b"%%EOF\n"));
        let table_text = String::from_utf8_lossy(&table_pdf);
        assert!(table_text.contains("/Count 2"));

        let cards_pdf = render_focus_notes_cards_pdf(&patch, &opts);
        assert!(cards_pdf.starts_with(b"%PDF-1.4\n"));
        assert!(cards_pdf.ends_with(b"%%EOF\n"));
        let cards_text = String::from_utf8_lossy(&cards_pdf);
        // 26 fixtures / 6 per page = 5 pages
        assert!(cards_text.contains("/Count 5"));
    }

    #[test]
    fn project_beam_footprint_reflects_oblique_angle_shutters_and_cyc() {
        let base_row = |pos: [f32; 3], fp: [f32; 3], shape: FixtureShape, shutters: Shutters| {
            FocusNoteRow {
                fixture_id: "dev:1".into(),
                channel: Some(1),
                name: "Test".into(),
                model: "Profile".into(),
                shape,
                pipe_name: String::new(),
                position: pos,
                focus_name: String::new(),
                focus_point: fp,
                throw_m: 6.0,
                beam_angle_deg: 30.0,
                beam_diam_m: 3.2,
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                gel: String::new(),
                gel_color: String::new(),
                static_gobo: String::new(),
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                shutters,
                notes: String::new(),
            }
        };

        // 1. Oblique 45° front throw from (0, -5, 5) to (0, 0, 0) -> elongated along Y & shifted +Y
        let oblique = base_row(
            [0.0, -5.0, 5.0],
            [0.0, 0.0, 0.0],
            FixtureShape::Profile,
            Shutters::default(),
        );
        let poly = project_beam_footprint_xy(&oblique, 0.0, 30.0);
        assert_eq!(poly.len(), 32);
        let min_x = poly.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let max_x = poly.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let min_y = poly.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_y = poly.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        let width_x = max_x - min_x;
        let depth_y = max_y - min_y;
        // Oblique projection stretches depth significantly more than width, and far edge > near edge
        assert!(depth_y > width_x * 1.35, "depth={depth_y}, width={width_x}");
        assert!(max_y > -min_y * 1.2, "far={max_y}, near={}", -min_y);

        // 2. 50% top shutter cuts off the far (+Y) half of the projected floor footprint
        let mut sh = Shutters::default();
        sh.blades[0] = [0.5, 0.0];
        let cut_row = base_row([0.0, -5.0, 5.0], [0.0, 0.0, 0.0], FixtureShape::Profile, sh);
        let cut_poly = project_beam_footprint_xy(&cut_row, 0.0, 30.0);
        assert!(cut_poly.len() >= 3);
        let cut_max_y = cut_poly.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        assert!(
            cut_max_y < 0.05,
            "50% top shutter should clip +Y half at floor, got max_y={cut_max_y}"
        );

        // 3. Cyc fixture projects a 4-vertex quadrilateral
        let cyc = base_row(
            [0.0, -4.0, 5.0],
            [0.0, 0.0, 0.0],
            FixtureShape::Cyc,
            Shutters::default(),
        );
        let cyc_poly = project_beam_footprint_xy(&cyc, 0.0, 30.0);
        assert_eq!(cyc_poly.len(), 4);
    }

    #[test]
    fn card_mini_plan_scale_modes_prevent_squashing_on_large_stage() {
        let mut patch = sample_patch_for_focus_notes();
        patch.stage.width = 24.0;
        patch.stage.depth = 16.0;
        // Distant FOH fixture at Y = -14 m aiming at a tight spot on center stage
        patch.fixtures[0].position = Vec3::new(0.0, -14.0, 8.0);
        patch.fixtures[0].focus_point = Vec3::new(0.0, 0.0, 0.0);
        patch.fixtures[0].beam_angle = 12.0;
        patch.fixtures[0].shutters = Shutters::default();

        let rows = collect_focus_notes(&patch, &FocusNotesOptions::default());
        let row = &rows[0];
        let fp = project_beam_footprint_xy(row, 0.0, 40.0);

        let (_, _, auto_scale) =
            compute_card_mini_plan_view(43.0, 39.0, &patch, row, &fp, CardPlanScale::AutoFitBeam);
        let (_, _, stage_scale) =
            compute_card_mini_plan_view(43.0, 39.0, &patch, row, &fp, CardPlanScale::FullStage);

        // FullStage is locked strictly to 24+2=26 m width -> (43-5)/26 ~= 1.46 mm/m (unaffected by Y=-14m FOH)
        assert!((stage_scale - (38.0 / 26.0)).abs() < 0.02);
        // AutoFitBeam zooms tightly onto the beam footprint -> > 2x larger than FullStage
        assert!(
            auto_scale > stage_scale * 2.0,
            "auto_scale={auto_scale}, stage_scale={stage_scale}"
        );
    }
}
