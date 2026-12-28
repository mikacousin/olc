//! Pure-Rust PDF 1.4 vector canvas & multi-page document builder (zero external dependencies).
//!
//! Coordinates are provided in top-left sheet millimeters (matching SVG) and converted
//! to exact PDF points (`1 mm = 72 / 25.4 pt`) with bottom-left origin.

use std::fmt::Write as _;

pub const MM_TO_PT: f32 = 72.0 / 25.4;
const BEZIER_K: f32 = 0.552_284_8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontKind {
    Sans,
    SansBold,
    Mono,
}

/// Parse a `#RRGGBB` hex string into normalized `(r, g, b)` floats in `0.0..=1.0`.
pub fn parse_hex_rgb(hex: &str) -> (f32, f32, f32) {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        }
    }
    (0.11, 0.12, 0.14)
}

/// Encode UTF-8 text into a PDF literal string `(...)` using WinAnsiEncoding (CP1252).
pub fn encode_pdf_winansi(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 4);
    out.push(b'(');
    for ch in text.chars() {
        let byte: u8 = match ch {
            '\u{0020}'..='\u{007E}' => ch as u8,
            '\u{00A0}'..='\u{00FF}' => ch as u8, // Latin-1 Supplement (é è ê à ç ° × · etc.)
            '\u{20AC}' => 0x80,                  // €
            '\u{2013}' => 0x96,                  // –
            '\u{2014}' => 0x97,                  // —
            '\u{2018}' => 0x91,                  // ‘
            '\u{2019}' => 0x92,                  // ’
            '\u{201C}' => 0x93,                  // “
            '\u{201D}' => 0x94,                  // ”
            '\u{2022}' => 0x95,                  // •
            '\u{2026}' => 0x85,                  // …
            _ => b'?',
        };
        match byte {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(byte);
            }
            0x20..=0x7E => out.push(byte),
            _ => {
                // Octal escape keeps the PDF stream strictly 7-bit clean and readable
                let esc = format!("\\{:03o}", byte);
                out.extend_from_slice(esc.as_bytes());
            }
        }
    }
    out.push(b')');
    out
}

/// Approximate text width in mm for PDF Base-14 alignment (Helvetica / Courier).
fn approx_text_width_mm(text: &str, font: FontKind, size_mm: f32) -> f32 {
    let factor = match font {
        FontKind::Mono => 0.60,
        FontKind::Sans => 0.52,
        FontKind::SansBold => 0.56,
    };
    text.chars().count() as f32 * size_mm * factor
}

/// Single-page PDF content stream builder accepting sheet coordinates in mm (top-left origin).
pub struct PdfPageCanvas {
    pub width_mm: f32,
    pub height_mm: f32,
    stream: Vec<u8>,
}

impl PdfPageCanvas {
    pub fn new(width_mm: f32, height_mm: f32) -> Self {
        Self {
            width_mm,
            height_mm,
            stream: Vec::with_capacity(16 * 1024),
        }
    }

    pub fn into_stream(self) -> Vec<u8> {
        self.stream
    }

    #[inline]
    fn px(&self, x_mm: f32) -> f32 {
        x_mm * MM_TO_PT
    }

    #[inline]
    fn py(&self, y_mm: f32) -> f32 {
        (self.height_mm - y_mm) * MM_TO_PT
    }

    fn write_str(&mut self, s: &str) {
        self.stream.extend_from_slice(s.as_bytes());
    }

    fn set_stroke_color(&mut self, hex: &str) {
        let (r, g, b) = parse_hex_rgb(hex);
        let _ = writeln!(self.stream_fmt(), "{r:.3} {g:.3} {b:.3} RG");
    }

    fn set_fill_color(&mut self, hex: &str) {
        let (r, g, b) = parse_hex_rgb(hex);
        let _ = writeln!(self.stream_fmt(), "{r:.3} {g:.3} {b:.3} rg");
    }

    fn stream_fmt(&mut self) -> ByteFmt<'_> {
        ByteFmt(&mut self.stream)
    }

    pub fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let x0 = self.px(x);
        let y0 = self.py(y + h);
        let wp = w * MM_TO_PT;
        let hp = h * MM_TO_PT;
        let _ = writeln!(
            self.stream_fmt(),
            "q {x0:.2} {y0:.2} {wp:.2} {hp:.2} re W n"
        );
    }

    pub fn pop_state(&mut self) {
        self.write_str("Q\n");
    }

    /// Push a local coordinate frame centered at `(cx, cy)` rotated by `angle_deg`
    /// counter-clockwise in world-aligned space (`+X` right, `+Y` up/front,
    /// matching SVG `translate(cx, cy) rotate(-angle_deg) scale(1, -1)` and 3D `mat4_rot_z`).
    pub fn push_local_transform(&mut self, cx: f32, cy: f32, angle_deg: f32) {
        let tx = self.px(cx);
        let ty = self.py(cy);
        let rad = angle_deg.to_radians();
        let cos = rad.cos();
        let sin = rad.sin();
        // Map local (lx, ly) in mm (with +ly up) to PDF pts (with +y up):
        // x_pt = tx + (lx*cos - ly*sin) * MM_TO_PT
        // y_pt = ty + (lx*sin + ly*cos) * MM_TO_PT
        let a = cos * MM_TO_PT;
        let b = sin * MM_TO_PT;
        let c = -sin * MM_TO_PT;
        let d = cos * MM_TO_PT;
        let _ = writeln!(
            self.stream_fmt(),
            "q {a:.4} {b:.4} {c:.4} {d:.4} {tx:.2} {ty:.2} cm"
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        stroke: &str,
        width_mm: f32,
        dashed: bool,
    ) {
        let (x1p, y1p) = (self.px(x1), self.py(y1));
        let (x2p, y2p) = (self.px(x2), self.py(y2));
        let w = width_mm * MM_TO_PT;
        self.set_stroke_color(stroke);
        if dashed {
            let d1 = 1.5 * MM_TO_PT;
            let d2 = 1.0 * MM_TO_PT;
            let _ = writeln!(
                self.stream_fmt(),
                "{w:.2} w [{d1:.2} {d2:.2}] 0 d {x1p:.2} {y1p:.2} m {x2p:.2} {y2p:.2} l S [] 0 d"
            );
        } else {
            let _ = writeln!(
                self.stream_fmt(),
                "{w:.2} w {x1p:.2} {y1p:.2} m {x2p:.2} {y2p:.2} l S"
            );
        }
    }

    pub fn local_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width_mm: f32) {
        self.set_stroke_color(stroke);
        let _ = writeln!(
            self.stream_fmt(),
            "{width_mm:.2} w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S"
        );
    }

    pub fn rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    ) {
        let x0 = self.px(x);
        let y0 = self.py(y + h);
        let wp = w * MM_TO_PT;
        let hp = h * MM_TO_PT;
        if let Some(f) = fill {
            self.set_fill_color(f);
        }
        if let Some((s, sw)) = stroke {
            self.set_stroke_color(s);
            let swp = sw * MM_TO_PT;
            let _ = writeln!(self.stream_fmt(), "{swp:.2} w");
        }
        let op = match (fill.is_some(), stroke.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => return,
        };
        let _ = writeln!(self.stream_fmt(), "{x0:.2} {y0:.2} {wp:.2} {hp:.2} re {op}");
    }

    pub fn local_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
    ) {
        if let Some(f) = fill {
            self.set_fill_color(f);
        }
        if let Some((s, sw)) = stroke {
            self.set_stroke_color(s);
            let _ = writeln!(self.stream_fmt(), "{sw:.2} w");
        }
        let op = match (fill.is_some(), stroke.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => return,
        };
        let _ = writeln!(self.stream_fmt(), "{x:.2} {y:.2} {w:.2} {h:.2} re {op}");
    }

    pub fn polygon(
        &mut self,
        pts: &[(f32, f32)],
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        local: bool,
    ) {
        if pts.len() < 3 {
            return;
        }
        if let Some(f) = fill {
            self.set_fill_color(f);
        }
        if let Some((s, sw)) = stroke {
            self.set_stroke_color(s);
            let swp = if local { sw } else { sw * MM_TO_PT };
            let _ = writeln!(self.stream_fmt(), "{swp:.2} w");
        }
        let (x0, y0) = if local {
            pts[0]
        } else {
            (self.px(pts[0].0), self.py(pts[0].1))
        };
        let _ = write!(self.stream_fmt(), "{x0:.2} {y0:.2} m ");
        for &(x, y) in &pts[1..] {
            let (xp, yp) = if local {
                (x, y)
            } else {
                (self.px(x), self.py(y))
            };
            let _ = write!(self.stream_fmt(), "{xp:.2} {yp:.2} l ");
        }
        let op = match (fill.is_some(), stroke.is_some()) {
            (true, true) => "b",
            (true, false) => "f",
            (false, true) => "s",
            (false, false) => return,
        };
        let _ = writeln!(self.stream_fmt(), "{op}");
    }

    pub fn circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: Option<&str>,
        stroke: Option<(&str, f32)>,
        local: bool,
    ) {
        let (cxp, cyp, rp) = if local {
            (cx, cy, r)
        } else {
            (self.px(cx), self.py(cy), r * MM_TO_PT)
        };
        let k = rp * BEZIER_K;
        if let Some(f) = fill {
            self.set_fill_color(f);
        }
        if let Some((s, sw)) = stroke {
            self.set_stroke_color(s);
            let swp = if local { sw } else { sw * MM_TO_PT };
            let _ = writeln!(self.stream_fmt(), "{swp:.2} w");
        }
        let op = match (fill.is_some(), stroke.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => return,
        };
        let _ = writeln!(
            self.stream_fmt(),
            "{:.2} {:.2} m {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {op}",
            cxp + rp,
            cyp,
            cxp + rp,
            cyp + k,
            cxp + k,
            cyp + rp,
            cxp,
            cyp + rp,
            cxp - k,
            cyp + rp,
            cxp - rp,
            cyp + k,
            cxp - rp,
            cyp,
            cxp - rp,
            cyp - k,
            cxp - k,
            cyp - rp,
            cxp,
            cyp - rp,
            cxp + k,
            cyp - rp,
            cxp + rp,
            cyp - k,
            cxp + rp,
            cyp,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(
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
        let w_mm = approx_text_width_mm(text, font, size_mm);
        let adj_x = match align {
            TextAlign::Start => x,
            TextAlign::Center => x - w_mm * 0.5,
            TextAlign::End => x - w_mm,
        };
        let xp = self.px(adj_x);
        let yp = self.py(y);
        let size_pt = size_mm * MM_TO_PT;
        let font_id = match font {
            FontKind::Sans => "/F1",
            FontKind::SansBold => "/F2",
            FontKind::Mono => "/F3",
        };
        self.set_fill_color(color);
        let _ = write!(
            self.stream_fmt(),
            "BT {font_id} {size_pt:.2} Tf 1 0 0 1 {xp:.2} {yp:.2} Tm "
        );
        let encoded = encode_pdf_winansi(text);
        self.stream.extend_from_slice(&encoded);
        self.write_str(" Tj ET\n");
    }
}

struct ByteFmt<'a>(&'a mut Vec<u8>);

impl std::fmt::Write for ByteFmt<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// Assemble one or more rendered `PdfPageCanvas` pages into a valid PDF 1.4 byte buffer.
pub fn build_pdf_document(pages: Vec<PdfPageCanvas>) -> Vec<u8> {
    let mut pdf: Vec<u8> = Vec::with_capacity(pages.len() * 16 * 1024 + 2048);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = Vec::new();
    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        let header = format!("{id} 0 obj\n");
        pdf.extend_from_slice(header.as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    // Object IDs:
    // 1: Catalog
    // 2: Pages
    // 3: Font F1 (Helvetica / WinAnsiEncoding)
    // 4: Font F2 (Helvetica-Bold / WinAnsiEncoding)
    // 5: Font F3 (Courier / WinAnsiEncoding)
    // For each page i in 0..N:
    //   6 + 2*i     : Page object
    //   6 + 2*i + 1 : Content stream object
    push_obj(
        &mut pdf,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );

    let mut kids = String::new();
    for i in 0..pages.len() {
        let page_id = 6 + 2 * i;
        let _ = write!(kids, "{page_id} 0 R ");
    }
    let pages_dict = format!("<< /Type /Pages /Kids [ {kids}] /Count {} >>", pages.len());
    push_obj(&mut pdf, &mut offsets, 2, pages_dict.as_bytes());

    push_obj(
        &mut pdf,
        &mut offsets,
        3,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        4,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
    );

    for (i, page) in pages.into_iter().enumerate() {
        let page_id = 6 + 2 * i;
        let content_id = page_id + 1;
        let w_pt = page.width_mm * MM_TO_PT;
        let h_pt = page.height_mm * MM_TO_PT;
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.2} {h_pt:.2}] \
             /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> \
             /Contents {content_id} 0 R >>"
        );
        push_obj(&mut pdf, &mut offsets, page_id, page_dict.as_bytes());

        let stream = page.into_stream();
        let mut content_body = Vec::with_capacity(stream.len() + 64);
        let len_hdr = format!("<< /Length {} >>\nstream\n", stream.len());
        content_body.extend_from_slice(len_hdr.as_bytes());
        content_body.extend_from_slice(&stream);
        content_body.extend_from_slice(b"endstream");
        push_obj(&mut pdf, &mut offsets, content_id, &content_body);
    }

    let xref_offset = pdf.len();
    let total_objs = offsets.len() + 1;
    let xref_hdr = format!("xref\n0 {total_objs}\n0000000000 65535 f \n");
    pdf.extend_from_slice(xref_hdr.as_bytes());
    for off in &offsets {
        let entry = format!("{off:010} 00000 n \n");
        pdf.extend_from_slice(entry.as_bytes());
    }
    let trailer =
        format!("trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n");
    pdf.extend_from_slice(trailer.as_bytes());
    pdf
}
