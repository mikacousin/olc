//! Gel cut list table and dedicated PDF page layout.

use viz_core::{Fixture, Patch};

use crate::pdf::PdfPageCanvas;
use crate::{ExportOptions, FontKind, TextAlign, VectorCanvas};

pub(crate) fn draw_gel_cut_row_compact<C: VectorCanvas>(
    canvas: &mut C,
    col_x: f32,
    col_w: f32,
    ry: f32,
    row: &viz_core::gels::GelCutListRow,
) {
    let hex_fill = row.rgb.map_or_else(
        || "#e8ebf0".to_string(),
        |[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"),
    );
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
pub(crate) fn draw_gel_cut_list_pages(patch: &Patch, opts: &ExportOptions) -> Vec<PdfPageCanvas> {
    let (pw, ph) = opts.paper.size_mm();
    let margin = 12.0f32;
    let inner_w = (pw - 2.0 * margin).max(80.0);

    let eff_layers = patch.effective_layers();
    let layer_is_printable = |id: &str| -> bool {
        eff_layers
            .iter()
            .find(|l| l.id == id)
            .or_else(|| eff_layers.iter().find(|l| l.id == viz_core::LAYER_LIGHTING))
            .is_none_or(|l| l.printable && l.visibility != viz_core::LayerVisibility::Hidden)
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
            let hex_fill = row.rgb.map_or_else(
                || "#e8ebf0".to_string(),
                |[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"),
            );
            c.rect(
                col_sw,
                ry - 2.6,
                5.0,
                3.2,
                Some(&hex_fill),
                Some(("#5a5f69", 0.25)),
            );
            c.text(
                col_code,
                ry,
                &row.code,
                FontKind::Mono,
                2.5,
                TextAlign::Start,
                "#16181e",
            );
            let name_clip: String = row.name.chars().take(28).collect();
            c.text(
                col_name,
                ry,
                &name_clip,
                FontKind::Sans,
                2.4,
                TextAlign::Start,
                "#16181e",
            );
            c.text(
                col_brand,
                ry,
                if row.manufacturer.is_empty() {
                    "Custom"
                } else {
                    &row.manufacturer
                },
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
                .map_or_else(|| "—".to_string(), |y| format!("{y:.0}%"));
            c.text(
                col_y,
                ry,
                &y_str,
                FontKind::Mono,
                2.3,
                TextAlign::End,
                "#404652",
            );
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
            c.text(
                col_fix,
                ry,
                &fix_clip,
                FontKind::Sans,
                2.2,
                TextAlign::Start,
                "#303540",
            );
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
