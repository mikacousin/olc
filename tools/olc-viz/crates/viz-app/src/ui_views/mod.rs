//! Main viewport layouts (Stage 3D, Plan 2D, Split, Quad, DMX Grid) and 3D picking helpers.

mod plan_2d;
mod stage_3d;

use crate::*;

impl VizApp {
    pub(crate) fn split_2d_3d(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        if avail.width() < 60.0 || avail.height() < 60.0 {
            return;
        }
        let divider_w = 5.0;
        let min_pane = 200.0_f32.min(avail.width() * 0.35);
        let max_left = (avail.width() - divider_w - min_pane).max(min_pane);
        let left_w = (avail.width() * ui_widgets::clamp_split_ratio(self.split_ratio))
            .clamp(min_pane, max_left);

        let left_rect =
            egui::Rect::from_min_max(avail.min, egui::pos2(avail.left() + left_w, avail.bottom()));
        let div_rect = egui::Rect::from_min_max(
            egui::pos2(left_rect.right(), avail.top()),
            egui::pos2(left_rect.right() + divider_w, avail.bottom()),
        );
        let right_rect =
            egui::Rect::from_min_max(egui::pos2(div_rect.right(), avail.top()), avail.max);

        ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            self.plan_2d(ui);
        });

        let div_resp = ui.interact(
            div_rect,
            ui.scope_id().with("split_2d_3d_divider"),
            egui::Sense::click_and_drag(),
        );
        if div_resp.hovered() || div_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if div_resp.dragged() {
            let delta = div_resp.drag_delta().x;
            let usable = (avail.width() - divider_w).max(1.0);
            self.split_ratio = ui_widgets::clamp_split_ratio(self.split_ratio + delta / usable);
        }
        if div_resp.double_clicked() {
            self.split_ratio = 0.5;
        }

        let sep_color = if div_resp.hovered() || div_resp.dragged() {
            theme::DARK.accent
        } else {
            theme::DARK.border_subtle
        };
        let sep_x = div_rect.center().x;
        ui.painter().line_segment(
            [
                egui::pos2(sep_x, div_rect.top()),
                egui::pos2(sep_x, div_rect.bottom()),
            ],
            egui::Stroke::new(
                if div_resp.hovered() || div_resp.dragged() {
                    2.0
                } else {
                    1.0
                },
                sep_color,
            ),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            self.stage_3d(ui);
        });
    }

    pub(crate) fn quad_2d_3d(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        if avail.width() < 80.0 || avail.height() < 80.0 {
            return;
        }
        let div = 5.0;
        let min_x = 180.0_f32.min(avail.width() * 0.35);
        let max_x = (avail.width() - div - min_x).max(min_x);
        let left_w =
            (avail.width() * ui_widgets::clamp_split_ratio(self.split_ratio)).clamp(min_x, max_x);

        let min_y = 140.0_f32.min(avail.height() * 0.35);
        let max_y = (avail.height() - div - min_y).max(min_y);
        let top_h =
            (avail.height() * ui_widgets::clamp_split_ratio(self.quad_split_y)).clamp(min_y, max_y);

        let x_div = avail.left() + left_w;
        let y_div = avail.top() + top_h;

        let top_left = egui::Rect::from_min_max(avail.min, egui::pos2(x_div, y_div));
        let top_right = egui::Rect::from_min_max(
            egui::pos2(x_div + div, avail.top()),
            egui::pos2(avail.right(), y_div),
        );
        let bot_left = egui::Rect::from_min_max(
            egui::pos2(avail.left(), y_div + div),
            egui::pos2(x_div, avail.bottom()),
        );
        let bot_right = egui::Rect::from_min_max(egui::pos2(x_div + div, y_div + div), avail.max);

        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_top")
                .max_rect(top_left),
            |ui| {
                ui.set_clip_rect(top_left);
                self.plan_2d_with_projection(ui, PlanProjection::Top, true);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_3d")
                .max_rect(top_right),
            |ui| {
                ui.set_clip_rect(top_right);
                self.stage_3d(ui);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_front")
                .max_rect(bot_left),
            |ui| {
                ui.set_clip_rect(bot_left);
                self.plan_2d_with_projection(ui, PlanProjection::Front, true);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_side")
                .max_rect(bot_right),
            |ui| {
                ui.set_clip_rect(bot_right);
                self.plan_2d_with_projection(ui, PlanProjection::Side, true);
            },
        );

        let v_div_rect = egui::Rect::from_min_max(
            egui::pos2(x_div, avail.top()),
            egui::pos2(x_div + div, avail.bottom()),
        );
        let v_resp = ui.interact(
            v_div_rect,
            ui.scope_id().with("quad_v_divider"),
            egui::Sense::click_and_drag(),
        );
        if v_resp.hovered() || v_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if v_resp.dragged() {
            let usable = (avail.width() - div).max(1.0);
            self.split_ratio =
                ui_widgets::clamp_split_ratio(self.split_ratio + v_resp.drag_delta().x / usable);
        }
        if v_resp.double_clicked() {
            self.split_ratio = 0.5;
        }
        ui.painter().line_segment(
            [
                egui::pos2(v_div_rect.center().x, avail.top()),
                egui::pos2(v_div_rect.center().x, avail.bottom()),
            ],
            egui::Stroke::new(
                if v_resp.hovered() || v_resp.dragged() {
                    2.0
                } else {
                    1.0
                },
                if v_resp.hovered() || v_resp.dragged() {
                    theme::DARK.accent
                } else {
                    theme::DARK.border_subtle
                },
            ),
        );

        let h_div_rect = egui::Rect::from_min_max(
            egui::pos2(avail.left(), y_div),
            egui::pos2(avail.right(), y_div + div),
        );
        let h_resp = ui.interact(
            h_div_rect,
            ui.scope_id().with("quad_h_divider"),
            egui::Sense::click_and_drag(),
        );
        if h_resp.hovered() || h_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if h_resp.dragged() {
            let usable = (avail.height() - div).max(1.0);
            self.quad_split_y =
                ui_widgets::clamp_split_ratio(self.quad_split_y + h_resp.drag_delta().y / usable);
        }
        if h_resp.double_clicked() {
            self.quad_split_y = 0.5;
        }
        ui.painter().line_segment(
            [
                egui::pos2(avail.left(), h_div_rect.center().y),
                egui::pos2(avail.right(), h_div_rect.center().y),
            ],
            egui::Stroke::new(
                if h_resp.hovered() || h_resp.dragged() {
                    2.0
                } else {
                    1.0
                },
                if h_resp.hovered() || h_resp.dragged() {
                    theme::DARK.accent
                } else {
                    theme::DARK.border_subtle
                },
            ),
        );
    }

    pub(crate) fn show_unplaced_banner(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        patch: &viz_core::Patch,
    ) {
        if patch.fixtures.is_empty() || patch.fixtures.iter().any(|f| f.placed) {
            return;
        }
        let count = patch
            .fixtures
            .iter()
            .filter(|f| f.channel.is_some())
            .count();
        if count == 0 {
            return;
        }
        let pos = egui::pos2(rect.center().x - 170.0, rect.top() + 10.0);
        egui::Area::new(ui.make_persistent_id("unplaced_fixtures_banner"))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(egui::Color32::from_rgba_unmultiplied(32, 36, 44, 230))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("{count} fixtures not placed in 3D"));
                            if ui.small_button(crate::tr("Auto-layout Grid")).clicked() {
                                self.auto_layout_unplaced_fixtures(patch, &[]);
                            }
                        });
                    });
            });
    }

    pub(crate) fn set_user_origin(&mut self, origin: [f32; 2], commit: bool) {
        self.source.apply_user_origin_local(origin);
        self.send_throttled(
            VizCommand::SetStage {
                enabled: None,
                width: None,
                depth: None,
                color: None,
                grid_spacing: None,
                fog_density: None,
                user_origin: Some(origin),
                commit,
            },
            commit,
        );
    }

    pub(crate) fn levels(&self, ui: &mut egui::Ui) {
        let Some(frame) = self.source.universe(self.selected_universe) else {
            ui.label(crate::tr("Waiting for data…"));
            return;
        };
        let avail = ui.available_width();
        let cell = (avail / COLUMNS as f32).clamp(10.0, 40.0);
        let rows = DMX_CHANNELS / COLUMNS;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(cell * COLUMNS as f32, cell * rows as f32),
            egui::Sense::hover(),
        );
        let painter = ui.painter_at(rect);
        for (i, &v) in frame.iter().enumerate() {
            let (col, row) = (i % COLUMNS, i / COLUMNS);
            let r = egui::Rect::from_min_size(
                rect.min + egui::vec2(col as f32 * cell, row as f32 * cell),
                egui::vec2(cell - 1.0, cell - 1.0),
            );
            painter.rect_filled(r, 1.0, egui::Color32::from_gray(v));
            if cell >= 24.0 {
                let text_color = if v > 127 {
                    egui::Color32::BLACK
                } else {
                    egui::Color32::WHITE
                };
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    v.to_string(),
                    egui::FontId::monospace(10.0),
                    text_color,
                );
            }
        }
    }
}

/// Shortest 2D screen-space distance from point `p` to segment `[a, b]`.
pub(super) fn point_to_segment_2d(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Ray intersection against a vertical rectangular drapery panel `[p0, p1] × [z_bot, z_top]`.
/// Returns `Some(t)` with ray distance `t > 0.05` if hit, `None` otherwise.
pub(super) fn ray_vertical_panel_hit(
    orig: [f32; 3],
    dir: [f32; 3],
    p0: [f32; 2],
    p1: [f32; 2],
    z_bot: f32,
    z_top: f32,
) -> Option<f32> {
    let ex = p1[0] - p0[0];
    let ey = p1[1] - p0[1];
    let len_sq = ex * ex + ey * ey;
    if len_sq < 1e-6 {
        return None;
    }
    let nx = -ey;
    let ny = ex;
    let denom = dir[0] * nx + dir[1] * ny;
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = ((p0[0] - orig[0]) * nx + (p0[1] - orig[1]) * ny) / denom;
    if t <= 0.05 {
        return None;
    }
    let hx = orig[0] + t * dir[0];
    let hy = orig[1] + t * dir[1];
    let hz = orig[2] + t * dir[2];
    if hz < z_bot - 0.05 || hz > z_top + 0.05 {
        return None;
    }
    let u = ((hx - p0[0]) * ex + (hy - p0[1]) * ey) / len_sq;
    if (-0.02..=1.02).contains(&u) {
        Some(t)
    } else {
        None
    }
}

pub(crate) fn scene_object_world_bbox_corners(
    obj: &viz_core::SceneObject,
    asset: Option<&viz_core::SceneAsset>,
) -> [[f32; 3]; 8] {
    let (min_l, max_l) = if !obj.primitive.is_empty() {
        let sx = obj.size[0].max(0.05) * 0.5;
        let sy = obj.size[1].max(0.05) * 0.5;
        let sz = obj.size[2].max(0.05);
        ([-sx, -sy, 0.0], [sx, sy, sz])
    } else if let Some(a) = asset.filter(|a| !a.vertices.is_empty()) {
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for v in &a.vertices {
            for k in 0..3 {
                mn[k] = mn[k].min(v[k]);
                mx[k] = mx[k].max(v[k]);
            }
        }
        (mn, mx)
    } else {
        ([-0.5, -0.5, 0.0], [0.5, 0.5, 1.0])
    };
    let mat = obj.world_matrix();
    let local = [
        [min_l[0], min_l[1], min_l[2]],
        [max_l[0], min_l[1], min_l[2]],
        [max_l[0], max_l[1], min_l[2]],
        [min_l[0], max_l[1], min_l[2]],
        [min_l[0], min_l[1], max_l[2]],
        [max_l[0], min_l[1], max_l[2]],
        [max_l[0], max_l[1], max_l[2]],
        [min_l[0], max_l[1], max_l[2]],
    ];
    let mut out = [[0.0; 3]; 8];
    for (i, p) in local.iter().enumerate() {
        out[i] = viz_core::SceneObject::transform_point_mat(&mat, *p);
    }
    out
}

pub(super) fn ray_aabb_hit(
    orig: [f32; 3],
    dir: [f32; 3],
    bmin: [f32; 3],
    bmax: [f32; 3],
) -> Option<f32> {
    let mut tmin = 0.05f32;
    let mut tmax = f32::INFINITY;
    for k in 0..3 {
        if dir[k].abs() < 1e-6 {
            if orig[k] < bmin[k] || orig[k] > bmax[k] {
                return None;
            }
        } else {
            let inv = 1.0 / dir[k];
            let mut t1 = (bmin[k] - orig[k]) * inv;
            let mut t2 = (bmax[k] - orig[k]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

pub(super) fn ray_triangle_hit(
    orig: [f32; 3],
    dir: [f32; 3],
    v0: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
) -> Option<f32> {
    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
    let h = [
        dir[1] * e2[2] - dir[2] * e2[1],
        dir[2] * e2[0] - dir[0] * e2[2],
        dir[0] * e2[1] - dir[1] * e2[0],
    ];
    let a = e1[0] * h[0] + e1[1] * h[1] + e1[2] * h[2];
    if a.abs() < 1e-6 {
        return None;
    }
    let f = 1.0 / a;
    let s = [orig[0] - v0[0], orig[1] - v0[1], orig[2] - v0[2]];
    let u = f * (s[0] * h[0] + s[1] * h[1] + s[2] * h[2]);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = [
        s[1] * e1[2] - s[2] * e1[1],
        s[2] * e1[0] - s[0] * e1[2],
        s[0] * e1[1] - s[1] * e1[0],
    ];
    let v = f * (dir[0] * q[0] + dir[1] * q[1] + dir[2] * q[2]);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]);
    (t > 0.05).then_some(t)
}

#[cfg(test)]
mod picking_3d_tests {
    use super::*;

    #[test]
    fn point_to_segment_2d_clamps_to_endpoints_and_midpoint() {
        let a = egui::pos2(0.0, 0.0);
        let b = egui::pos2(10.0, 0.0);
        assert!((point_to_segment_2d(egui::pos2(5.0, 3.0), a, b) - 3.0).abs() < 1e-4);
        assert!((point_to_segment_2d(egui::pos2(-4.0, 3.0), a, b) - 5.0).abs() < 1e-4);
        assert!((point_to_segment_2d(egui::pos2(14.0, 3.0), a, b) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn ray_vertical_panel_hit_detects_drapery_and_rejects_misses() {
        // Curtain spanning X=-2..2 at Y=4, Z=0..6
        let hit = ray_vertical_panel_hit(
            [0.0, -6.0, 3.0],
            [0.0, 1.0, 0.0],
            [-2.0, 4.0],
            [2.0, 4.0],
            0.0,
            6.0,
        );
        assert!((hit.expect("should hit center") - 10.0).abs() < 1e-4);

        // Above curtain top -> miss
        assert!(
            ray_vertical_panel_hit(
                [0.0, -6.0, 7.0],
                [0.0, 1.0, 0.0],
                [-2.0, 4.0],
                [2.0, 4.0],
                0.0,
                6.0,
            )
            .is_none()
        );

        // Outside horizontal span -> miss
        assert!(
            ray_vertical_panel_hit(
                [5.0, -6.0, 3.0],
                [0.0, 1.0, 0.0],
                [-2.0, 4.0],
                [2.0, 4.0],
                0.0,
                6.0,
            )
            .is_none()
        );
    }
}
