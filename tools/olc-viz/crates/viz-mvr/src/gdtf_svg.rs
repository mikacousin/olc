//! Pure-Rust 2D SVG vector symbol parser for GDTF 1.2 `models/svg/` and vector `thumbnail.svg`.
//!
//! Converts SVG shapes (`<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`, `<polyline>`,
//! `<polygon>`) and `<g transform="...">` into simplified `SvgPolyline2D` polylines in meters
//! (`+u` right, `+v` up), with a segment budget to keep 2D plan rendering smooth at 30 Hz.

use std::collections::HashMap;

use quick_xml::events::Event;
use quick_xml::Reader;
use viz_core::SvgPolyline2D;

const MAX_SEGMENTS_PER_SYMBOL: usize = 2500;
const MIN_STEP_M: f32 = 0.0025; // 2.5 mm simplification tolerance

/// 2D affine matrix `[a, b, c, d, e, f]` matching SVG `matrix(a b c d e f)`:
/// `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Debug, Clone, Copy)]
struct Affine2D([f32; 6]);

impl Affine2D {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn mul(self, rhs: Self) -> Self {
        let [a1, b1, c1, d1, e1, f1] = self.0;
        let [a2, b2, c2, d2, e2, f2] = rhs.0;
        Self([
            a1 * a2 + c1 * b2,
            b1 * a2 + d1 * b2,
            a1 * c2 + c1 * d2,
            b1 * c2 + d1 * d2,
            a1 * e2 + c1 * f2 + e1,
            b1 * e2 + d1 * f2 + f1,
        ])
    }

    fn apply(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }
}

fn parse_length_mm(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(v) = s.strip_suffix("mm") {
        v.trim().parse::<f32>().ok()
    } else if let Some(v) = s.strip_suffix("cm") {
        v.trim().parse::<f32>().ok().map(|n| n * 10.0)
    } else if let Some(v) = s.strip_suffix("in") {
        v.trim().parse::<f32>().ok().map(|n| n * 25.4)
    } else if let Some(v) = s.strip_suffix("pt") {
        v.trim().parse::<f32>().ok().map(|n| n * (25.4 / 72.0))
    } else if let Some(v) = s.strip_suffix("px") {
        v.trim().parse::<f32>().ok().map(|n| n * (25.4 / 96.0))
    } else {
        // GDTF 1.2 SVG user units default to millimeters
        s.parse::<f32>().ok()
    }
}

fn parse_numbers(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len()
            && (bytes[i].is_ascii_whitespace() || bytes[i] == b',')
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        if bytes[i] == b'+' || bytes[i] == b'-' {
            i += 1;
        }
        let mut saw_dot = false;
        while i < bytes.len() {
            let b = bytes[i];
            if b.is_ascii_digit() {
                i += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                i += 1;
            } else if (b == b'e' || b == b'E') && i > start {
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
            } else {
                break;
            }
        }
        if i > start {
            if let Ok(v) = s[start..i].parse::<f32>() {
                if v.is_finite() {
                    out.push(v);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_transform(attr: &str) -> Affine2D {
    let mut mat = Affine2D::IDENTITY;
    let mut rest = attr.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',');
        let Some(close) = rest[open + 1..].find(')') else {
            break;
        };
        let args = parse_numbers(&rest[open + 1..open + 1 + close]);
        let step = match name {
            "translate" if !args.is_empty() => {
                let tx = args[0];
                let ty = args.get(1).copied().unwrap_or(0.0);
                Affine2D([1.0, 0.0, 0.0, 1.0, tx, ty])
            }
            "scale" if !args.is_empty() => {
                let sx = args[0];
                let sy = args.get(1).copied().unwrap_or(sx);
                Affine2D([sx, 0.0, 0.0, sy, 0.0, 0.0])
            }
            "rotate" if !args.is_empty() => {
                let rad = args[0].to_radians();
                let (s, c) = rad.sin_cos();
                let r = Affine2D([c, s, -s, c, 0.0, 0.0]);
                if args.len() >= 3 {
                    let (cx, cy) = (args[1], args[2]);
                    Affine2D([1.0, 0.0, 0.0, 1.0, cx, cy])
                        .mul(r)
                        .mul(Affine2D([1.0, 0.0, 0.0, 1.0, -cx, -cy]))
                } else {
                    r
                }
            }
            "matrix" if args.len() >= 6 => {
                Affine2D([args[0], args[1], args[2], args[3], args[4], args[5]])
            }
            _ => Affine2D::IDENTITY,
        };
        mat = mat.mul(step);
        rest = &rest[open + 1 + close + 1..];
    }
    mat
}

fn parse_path_d(d: &str, tf: Affine2D, out: &mut Vec<(Vec<[f32; 2]>, bool)>) {
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = b' ';
    let mut cur = [0.0f32, 0.0];
    let mut start = [0.0f32, 0.0];
    let mut last_ctrl: Option<[f32; 2]> = None;
    let mut poly: Vec<[f32; 2]> = Vec::new();

    let flush = |poly: &mut Vec<[f32; 2]>, closed: bool, out: &mut Vec<(Vec<[f32; 2]>, bool)>| {
        if poly.len() >= 2 {
            out.push((std::mem::take(poly), closed));
        } else {
            poly.clear();
        }
    };

    let skip_ws = |i: &mut usize| {
        while *i < bytes.len() && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b',') {
            *i += 1;
        }
    };

    let read_num = |i: &mut usize| -> Option<f32> {
        skip_ws(i);
        if *i >= bytes.len() {
            return None;
        }
        let s_idx = *i;
        if bytes[*i] == b'+' || bytes[*i] == b'-' {
            *i += 1;
        }
        let mut saw_dot = false;
        let mut saw_digit = false;
        while *i < bytes.len() {
            let b = bytes[*i];
            if b.is_ascii_digit() {
                saw_digit = true;
                *i += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                *i += 1;
            } else if (b == b'e' || b == b'E') && saw_digit {
                *i += 1;
                if *i < bytes.len() && (bytes[*i] == b'+' || bytes[*i] == b'-') {
                    *i += 1;
                }
            } else {
                break;
            }
        }
        if !saw_digit {
            *i = s_idx;
            return None;
        }
        d[s_idx..*i].parse::<f32>().ok().filter(|v| v.is_finite())
    };

    while i < bytes.len() {
        skip_ws(&mut i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = bytes[i];
            i += 1;
        } else if cmd == b' ' {
            i += 1;
            continue;
        }

        match cmd {
            b'M' | b'm' => {
                let Some(x) = read_num(&mut i) else { break };
                let Some(y) = read_num(&mut i) else { break };
                flush(&mut poly, false, out);
                cur = if cmd == b'm' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                start = cur;
                poly.push(tf.apply(cur[0], cur[1]));
                last_ctrl = None;
                // Subsequent pairs after M/m are implicit L/l
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let Some(x) = read_num(&mut i) else { break };
                let Some(y) = read_num(&mut i) else { break };
                cur = if cmd == b'l' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                poly.push(tf.apply(cur[0], cur[1]));
                last_ctrl = None;
            }
            b'H' | b'h' => {
                let Some(x) = read_num(&mut i) else { break };
                cur[0] = if cmd == b'h' { cur[0] + x } else { x };
                poly.push(tf.apply(cur[0], cur[1]));
                last_ctrl = None;
            }
            b'V' | b'v' => {
                let Some(y) = read_num(&mut i) else { break };
                cur[1] = if cmd == b'v' { cur[1] + y } else { y };
                poly.push(tf.apply(cur[0], cur[1]));
                last_ctrl = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                ) else {
                    break;
                };
                let (p0, p1, p2, p3) = if cmd == b'c' {
                    (
                        cur,
                        [cur[0] + x1, cur[1] + y1],
                        [cur[0] + x2, cur[1] + y2],
                        [cur[0] + x, cur[1] + y],
                    )
                } else {
                    (cur, [x1, y1], [x2, y2], [x, y])
                };
                for step in 1..=4 {
                    let t = step as f32 / 4.0;
                    let mt = 1.0 - t;
                    let bx = mt * mt * mt * p0[0]
                        + 3.0 * mt * mt * t * p1[0]
                        + 3.0 * mt * t * t * p2[0]
                        + t * t * t * p3[0];
                    let by = mt * mt * mt * p0[1]
                        + 3.0 * mt * mt * t * p1[1]
                        + 3.0 * mt * t * t * p2[1]
                        + t * t * t * p3[1];
                    poly.push(tf.apply(bx, by));
                }
                cur = p3;
                last_ctrl = Some(p2);
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                ) else {
                    break;
                };
                let p1 = match last_ctrl {
                    Some(lc) => [2.0 * cur[0] - lc[0], 2.0 * cur[1] - lc[1]],
                    None => cur,
                };
                let (p0, p2, p3) = if cmd == b's' {
                    (cur, [cur[0] + x2, cur[1] + y2], [cur[0] + x, cur[1] + y])
                } else {
                    (cur, [x2, y2], [x, y])
                };
                for step in 1..=4 {
                    let t = step as f32 / 4.0;
                    let mt = 1.0 - t;
                    let bx = mt * mt * mt * p0[0]
                        + 3.0 * mt * mt * t * p1[0]
                        + 3.0 * mt * t * t * p2[0]
                        + t * t * t * p3[0];
                    let by = mt * mt * mt * p0[1]
                        + 3.0 * mt * mt * t * p1[1]
                        + 3.0 * mt * t * t * p2[1]
                        + t * t * t * p3[1];
                    poly.push(tf.apply(bx, by));
                }
                cur = p3;
                last_ctrl = Some(p2);
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                ) else {
                    break;
                };
                let (p0, p1, p2) = if cmd == b'q' {
                    (cur, [cur[0] + x1, cur[1] + y1], [cur[0] + x, cur[1] + y])
                } else {
                    (cur, [x1, y1], [x, y])
                };
                for step in 1..=3 {
                    let t = step as f32 / 3.0;
                    let mt = 1.0 - t;
                    let bx = mt * mt * p0[0] + 2.0 * mt * t * p1[0] + t * t * p2[0];
                    let by = mt * mt * p0[1] + 2.0 * mt * t * p1[1] + t * t * p2[1];
                    poly.push(tf.apply(bx, by));
                }
                cur = p2;
                last_ctrl = Some(p1);
            }
            b'A' | b'a' => {
                // Skip rx, ry, rot, large_arc, sweep and connect to endpoint
                let (Some(_), Some(_), Some(_), Some(_), Some(_), Some(x), Some(y)) = (
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                    read_num(&mut i),
                ) else {
                    break;
                };
                cur = if cmd == b'a' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                poly.push(tf.apply(cur[0], cur[1]));
                last_ctrl = None;
            }
            b'Z' | b'z' => {
                cur = start;
                flush(&mut poly, true, out);
                last_ctrl = None;
                cmd = b' ';
            }
            _ => {
                cmd = b' ';
            }
        }
    }
    flush(&mut poly, false, out);
}

fn emit_shape(
    tag: &str,
    attrs: &HashMap<String, String>,
    tf: Affine2D,
    out: &mut Vec<(Vec<[f32; 2]>, bool)>,
) {
    let attr_f = |k: &str| attrs.get(k).and_then(|v| v.trim().parse::<f32>().ok());
    match tag {
        "rect" => {
            let x = attr_f("x").unwrap_or(0.0);
            let y = attr_f("y").unwrap_or(0.0);
            let w = attr_f("width").unwrap_or(0.0);
            let h = attr_f("height").unwrap_or(0.0);
            if w > 0.0 && h > 0.0 {
                out.push((
                    vec![
                        tf.apply(x, y),
                        tf.apply(x + w, y),
                        tf.apply(x + w, y + h),
                        tf.apply(x, y + h),
                    ],
                    true,
                ));
            }
        }
        "circle" => {
            let cx = attr_f("cx").unwrap_or(0.0);
            let cy = attr_f("cy").unwrap_or(0.0);
            let r = attr_f("r").unwrap_or(0.0);
            if r > 0.0 {
                let segs = 16;
                let pts = (0..segs)
                    .map(|k| {
                        let a = (k as f32 / segs as f32) * std::f32::consts::TAU;
                        tf.apply(cx + r * a.cos(), cy + r * a.sin())
                    })
                    .collect();
                out.push((pts, true));
            }
        }
        "ellipse" => {
            let cx = attr_f("cx").unwrap_or(0.0);
            let cy = attr_f("cy").unwrap_or(0.0);
            let rx = attr_f("rx").unwrap_or(0.0);
            let ry = attr_f("ry").unwrap_or(0.0);
            if rx > 0.0 && ry > 0.0 {
                let segs = 16;
                let pts = (0..segs)
                    .map(|k| {
                        let a = (k as f32 / segs as f32) * std::f32::consts::TAU;
                        tf.apply(cx + rx * a.cos(), cy + ry * a.sin())
                    })
                    .collect();
                out.push((pts, true));
            }
        }
        "line" => {
            let x1 = attr_f("x1").unwrap_or(0.0);
            let y1 = attr_f("y1").unwrap_or(0.0);
            let x2 = attr_f("x2").unwrap_or(0.0);
            let y2 = attr_f("y2").unwrap_or(0.0);
            out.push((vec![tf.apply(x1, y1), tf.apply(x2, y2)], false));
        }
        "polyline" | "polygon" => {
            if let Some(pts_attr) = attrs.get("points") {
                let nums = parse_numbers(pts_attr);
                let pts: Vec<[f32; 2]> = nums
                    .chunks_exact(2)
                    .map(|c| tf.apply(c[0], c[1]))
                    .collect();
                if pts.len() >= 2 {
                    out.push((pts, tag == "polygon"));
                }
            }
        }
        "path" => {
            if let Some(d) = attrs.get("d") {
                parse_path_d(d, tf, out);
            }
        }
        _ => {}
    }
}

/// Parse a pure-vector GDTF SVG (`models/svg/*.svg` or `thumbnail.svg`) into simplified
/// `SvgPolyline2D` polylines in meters (`+u` right, `+v` up).
///
/// - Rejects SVGs containing raster `<image>` elements.
/// - When `offset_mm` is `Some([ox, oy])` (GDTF 1.2 `models/svg/`), shifts coordinates by
///   `(-ox, -oy)` mm before converting to meters.
/// - When `offset_mm` is `None` (`thumbnail.svg`), centers the drawing around `(0, 0)`.
pub fn parse_svg_symbol(svg_xml: &str, offset_mm: Option<[f32; 2]>) -> Vec<SvgPolyline2D> {
    if svg_xml.contains("<image") {
        return Vec::new();
    }

    let mut reader = Reader::from_str(svg_xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut found_svg = false;
    let mut vb: Option<Vec<f32>> = None;
    let mut w_mm: Option<f32> = None;
    let mut h_mm: Option<f32> = None;

    let mut tf_stack: Vec<Affine2D> = vec![Affine2D::IDENTITY];
    let mut skip_depth: usize = 0;
    let mut raw: Vec<(Vec<[f32; 2]>, bool)> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let raw_name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let tag = raw_name.rsplit(':').next().unwrap_or(&raw_name);
                if skip_depth > 0 {
                    skip_depth += 1;
                    buf.clear();
                    continue;
                }
                let mut attrs = HashMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
                    let v = String::from_utf8_lossy(a.value.as_ref()).into_owned();
                    attrs.insert(k, v);
                }
                let hidden = matches!(
                    tag,
                    "defs" | "clipPath" | "mask" | "style" | "metadata" | "title" | "desc"
                ) || attrs.get("display").map(String::as_str) == Some("none")
                    || attrs.get("visibility").map(String::as_str) == Some("hidden");
                if hidden {
                    skip_depth = 1;
                    buf.clear();
                    continue;
                }
                if tag == "svg" && !found_svg {
                    found_svg = true;
                    vb = attrs
                        .get("viewBox")
                        .map(|s| parse_numbers(s))
                        .filter(|v| v.len() == 4);
                    w_mm = attrs.get("width").and_then(|s| parse_length_mm(s));
                    h_mm = attrs.get("height").and_then(|s| parse_length_mm(s));
                }
                let parent_tf = tf_stack.last().copied().unwrap_or(Affine2D::IDENTITY);
                let tf = match attrs.get("transform") {
                    Some(t) => parent_tf.mul(parse_transform(t)),
                    None => parent_tf,
                };
                emit_shape(tag, &attrs, tf, &mut raw);
                tf_stack.push(tf);
            }
            Ok(Event::Empty(e)) => {
                if skip_depth > 0 {
                    buf.clear();
                    continue;
                }
                let raw_name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let tag = raw_name.rsplit(':').next().unwrap_or(&raw_name);
                let mut attrs = HashMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
                    let v = String::from_utf8_lossy(a.value.as_ref()).into_owned();
                    attrs.insert(k, v);
                }
                if attrs.get("display").map(String::as_str) == Some("none")
                    || attrs.get("visibility").map(String::as_str) == Some("hidden")
                {
                    buf.clear();
                    continue;
                }
                let parent_tf = tf_stack.last().copied().unwrap_or(Affine2D::IDENTITY);
                let tf = match attrs.get("transform") {
                    Some(t) => parent_tf.mul(parse_transform(t)),
                    None => parent_tf,
                };
                emit_shape(tag, &attrs, tf, &mut raw);
            }
            Ok(Event::End(_)) => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                } else if tf_stack.len() > 1 {
                    tf_stack.pop();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if !found_svg || raw.is_empty() {
        return Vec::new();
    }

    let (scale_x_mm, scale_y_mm) = match (&vb, w_mm, h_mm) {
        (Some(v), Some(wm), Some(hm)) if v[2] > 1e-4 && v[3] > 1e-4 => (wm / v[2], hm / v[3]),
        (Some(v), Some(wm), None) if v[2] > 1e-4 => {
            let s = wm / v[2];
            (s, s)
        }
        (Some(v), None, Some(hm)) if v[3] > 1e-4 => {
            let s = hm / v[3];
            (s, s)
        }
        _ => (1.0, 1.0),
    };

    // Convert user units -> millimeters and compute bounds
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (pts, _) in &mut raw {
        for p in pts.iter_mut() {
            p[0] *= scale_x_mm;
            p[1] *= scale_y_mm;
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    let span_x_mm = max_x - min_x;
    let span_y_mm = max_y - min_y;
    if span_x_mm < 10.0 && span_y_mm < 10.0 {
        return Vec::new();
    }

    let (origin_x_mm, origin_y_mm) = match offset_mm {
        Some([ox, oy]) => (ox, oy),
        None => ((min_x + max_x) * 0.5, (min_y + max_y) * 0.5),
    };

    // Convert mm -> meters (Y inverted: +v is up) and simplify with segment budget
    let mut simplified: Vec<SvgPolyline2D> = Vec::with_capacity(raw.len());
    let mut total_segs = 0usize;
    for (pts, closed) in raw {
        let mut out_pts: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
        for p in pts {
            let u = (p[0] - origin_x_mm) * 0.001;
            let v = -(p[1] - origin_y_mm) * 0.001;
            if let Some(&last) = out_pts.last() {
                if (u - last[0]).hypot(v - last[1]) < MIN_STEP_M {
                    continue;
                }
            }
            out_pts.push([u, v]);
        }
        if out_pts.len() >= 2 {
            let segs = out_pts.len() - 1 + usize::from(closed);
            if total_segs + segs > MAX_SEGMENTS_PER_SYMBOL {
                break;
            }
            total_segs += segs;
            simplified.push(SvgPolyline2D {
                points: out_pts,
                closed,
            });
        }
    }
    simplified
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_svg_symbol_handles_mm_dimensions_and_centering() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 200" width="400mm" height="200mm">
            <rect x="0" y="0" width="400" height="200"/>
            <circle cx="200" cy="100" r="60"/>
        </svg>"#;
        let polys = parse_svg_symbol(svg, None);
        assert_eq!(polys.len(), 2);
        assert!(polys[0].closed);
        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for p in &polys[0].points {
            min_u = min_u.min(p[0]);
            max_u = max_u.max(p[0]);
            min_v = min_v.min(p[1]);
            max_v = max_v.max(p[1]);
        }
        assert!((min_u - (-0.2)).abs() < 1e-4);
        assert!((max_u - 0.2).abs() < 1e-4);
        assert!((min_v - (-0.1)).abs() < 1e-4);
        assert!((max_v - 0.1).abs() < 1e-4);
    }

    #[test]
    fn parse_svg_symbol_parses_path_and_transform_and_rejects_raster() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" width="200mm" height="200mm">
            <g transform="translate(10, 20)">
                <path d="M 0 0 L 100 0 C 120 0 120 100 100 100 L 0 100 Z"/>
            </g>
        </svg>"#;
        let polys = parse_svg_symbol(svg, Some([60.0, 70.0]));
        assert_eq!(polys.len(), 1);
        assert!(polys[0].closed);
        assert!(polys[0].points.len() >= 5);

        let raster = r#"<svg width="100mm" height="100mm"><image href="data:image/png;base64,AAA"/></svg>"#;
        assert!(parse_svg_symbol(raster, None).is_empty());
    }
}
