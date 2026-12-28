//! Modal dialogs and auxiliary windows.

mod dwg_discovery;
mod dwg_mappings;
mod export;
mod misc;
mod underlay;

#[cfg(test)]
pub(crate) use export::default_export_filename;

use crate::*;

pub(super) fn draw_symbol_preview(
    painter: &egui::Painter,
    rect: egui::Rect,
    segs: &[crate::dxf_loader::Seg2D],
    zoom: f32,
    pan: [f32; 2],
    yaw_deg: Option<f32>,
    show_grid: bool,
) {
    painter.rect_filled(rect, 3.0, egui::Color32::from_gray(28));
    let tc = rect.center() + egui::vec2(pan[0], pan[1]);
    let tr = (rect.width().min(rect.height()) * 0.42) * zoom;
    if show_grid {
        let gcol = egui::Color32::from_gray(48);
        painter.line_segment(
            [
                egui::pos2(rect.left(), tc.y),
                egui::pos2(rect.right(), tc.y),
            ],
            egui::Stroke::new(0.8, gcol),
        );
        painter.line_segment(
            [
                egui::pos2(tc.x, rect.top()),
                egui::pos2(tc.x, rect.bottom()),
            ],
            egui::Stroke::new(0.8, gcol),
        );
    }
    let stroke = egui::Stroke::new(1.15, egui::Color32::from_rgb(165, 205, 240));
    for &(a, b) in segs {
        painter.line_segment(
            [
                egui::pos2(tc.x + a[0] * tr, tc.y - a[1] * tr),
                egui::pos2(tc.x + b[0] * tr, tc.y - b[1] * tr),
            ],
            stroke,
        );
    }
    if let Some(yaw) = yaw_deg {
        let rad = yaw.to_radians();
        let dir = egui::vec2(-rad.sin(), -rad.cos());
        let tip = tc + dir * (tr * 0.85).min(45.0);
        let arrow_col = egui::Color32::from_rgb(245, 175, 60);
        painter.line_segment([tc, tip], egui::Stroke::new(1.6, arrow_col));
        painter.circle_filled(tip, 2.5, arrow_col);
    }
}
