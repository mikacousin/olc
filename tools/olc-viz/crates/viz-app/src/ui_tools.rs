//! Vectorworks-style Plan 2D tool palette, status bar, and keyboard shortcuts.

use super::*;

impl VizApp {
    pub(crate) fn select_plan_tool(&mut self, tool: PlanTool) {
        self.plan_settings.tool = tool;
        if let Some(ts) = ToolSet::for_tool(tool) {
            self.active_tool_set = ts;
        }
    }

    pub(crate) fn activate_insert_pipe_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertPipe);
        self.plan_settings.show_pipes = true;
        self.plan_state.pipe_insert_anchor = None;
    }

    pub(crate) fn activate_insert_drapery_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertDrapery);
        self.plan_settings.show_drapery = true;
        self.plan_state.drapery_insert_anchor = None;
    }

    pub(crate) fn activate_insert_stage_deck_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertStageDeck);
        self.render3d.show_scenery = true;
    }

    pub(crate) fn activate_insert_scenery_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertScenery);
        self.render3d.show_scenery = true;
        self.plan_state.scenery_anchor = None;
    }

    pub(crate) fn activate_insert_av_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertAV);
        self.render3d.show_scenery = true;
        self.plan_state.av_anchor = None;
    }

    pub(crate) fn handle_undo_redo_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let action = ctx.input(|i| {
            if !i.modifiers.command || i.modifiers.alt {
                return None;
            }
            if i.key_pressed(egui::Key::Z) {
                if i.modifiers.shift {
                    Some(VizCommand::Redo)
                } else {
                    Some(VizCommand::Undo)
                }
            } else if i.key_pressed(egui::Key::Y) && !i.modifiers.shift {
                Some(VizCommand::Redo)
            } else {
                None
            }
        });
        if let Some(cmd) = action {
            self.source.send_command(cmd);
        }
    }

    pub(crate) fn handle_plan_tool_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.view_mode.is_2d() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let key = ctx.input(|i| {
            if i.modifiers.command || i.modifiers.alt || i.modifiers.ctrl {
                return None;
            }
            if i.key_pressed(egui::Key::V) {
                Some('v')
            } else if i.key_pressed(egui::Key::I) {
                Some('i')
            } else if i.key_pressed(egui::Key::F) {
                Some('f')
            } else if i.key_pressed(egui::Key::N) {
                Some('n')
            } else if i.key_pressed(egui::Key::M) {
                Some('m')
            } else if i.key_pressed(egui::Key::T) {
                Some('t')
            } else if i.key_pressed(egui::Key::P) {
                Some('p')
            } else if i.key_pressed(egui::Key::D) {
                Some('d')
            } else if i.key_pressed(egui::Key::K) {
                Some('k')
            } else if i.key_pressed(egui::Key::B) {
                Some('b')
            } else if i.key_pressed(egui::Key::A) {
                Some('a')
            } else if i.key_pressed(egui::Key::R) {
                Some('r')
            } else if i.key_pressed(egui::Key::U) {
                Some('u')
            } else if i.key_pressed(egui::Key::O) {
                Some('o')
            } else {
                None
            }
        });
        match key {
            Some('v') => self.select_plan_tool(PlanTool::SelectMove),
            Some('i') => self.select_plan_tool(PlanTool::Insert),
            Some('f') => self.select_plan_tool(PlanTool::Focus),
            Some('n') => self.select_plan_tool(PlanTool::Number),
            Some('m') => self.select_plan_tool(PlanTool::Ruler),
            Some('t') => {
                self.select_plan_tool(PlanTool::Annotate);
                self.plan_state.annotate_points.clear();
            }
            Some('p') => self.activate_insert_pipe_tool(),
            Some('d') => self.activate_insert_drapery_tool(),
            Some('k') => self.activate_insert_stage_deck_tool(),
            Some('b') => self.activate_insert_scenery_tool(),
            Some('a') => self.activate_insert_av_tool(),
            Some('r') if self.plan_settings.tool == PlanTool::InsertAV => {
                self.plan_state.av_yaw_deg =
                    (self.plan_state.av_yaw_deg + 90.0).rem_euclid(360.0);
                if self.plan_state.av_yaw_deg > 180.0 {
                    self.plan_state.av_yaw_deg -= 360.0;
                }
                ctx.request_repaint();
            }
            Some('r') if self.plan_settings.tool == PlanTool::InsertStageDeck => {
                self.plan_state.deck_angle_deg =
                    (self.plan_state.deck_angle_deg + 90.0).rem_euclid(360.0);
                if self.plan_state.deck_angle_deg > 180.0 {
                    self.plan_state.deck_angle_deg -= 360.0;
                }
                ctx.request_repaint();
            }
            Some('r') if self.plan_settings.tool == PlanTool::InsertScenery => {
                self.plan_state.scenery_yaw_deg =
                    (self.plan_state.scenery_yaw_deg + 90.0).rem_euclid(360.0);
                if self.plan_state.scenery_yaw_deg > 180.0 {
                    self.plan_state.scenery_yaw_deg -= 360.0;
                }
                ctx.request_repaint();
            }
            Some('u') if cycle_primary_tool_mode(self.plan_settings.tool, &mut self.plan_state) => {
                ctx.request_repaint();
            }
            Some('o')
                if cycle_secondary_tool_mode(
                    self.plan_settings.tool,
                    &mut self.plan_state,
                    &mut self.symbol_picker.open,
                ) =>
            {
                ctx.request_repaint();
            }
            _ => {}
        }
    }

    pub(crate) fn plan_tool_palette(&mut self, ui: &mut egui::Ui) {
        let accent = theme::DARK.accent;
        ui.vertical_centered(|ui| {
            ui.add_space(4.0);
            let draw_btn = |ui: &mut egui::Ui,
                            active: bool,
                            shortcut: &str,
                            tip: &str,
                            draw_icon: &dyn Fn(&egui::Painter, egui::Rect, egui::Color32)|
             -> bool {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
                let visuals = ui.style().interact(&resp);
                let bg = if active {
                    theme::DARK.accent_soft
                } else if resp.hovered() {
                    visuals.bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                let border = if active {
                    egui::Stroke::new(1.5, accent)
                } else if resp.hovered() {
                    egui::Stroke::new(1.0, accent.gamma_multiply(0.75))
                } else {
                    egui::Stroke::NONE
                };
                let painter = ui.painter();
                painter.rect(rect, 5.0, bg, border, egui::StrokeKind::Inside);
                let fg = if active {
                    accent
                } else {
                    ui.visuals().text_color()
                };
                draw_icon(painter, rect.shrink(6.0), fg);
                painter.text(
                    rect.right_bottom() + egui::vec2(-2.5, -1.5),
                    egui::Align2::RIGHT_BOTTOM,
                    shortcut,
                    egui::FontId::monospace(8.0),
                    ui.visuals().weak_text_color(),
                );
                resp.on_hover_text(tip).clicked()
            };

            // ── BASIC PALETTE (always visible) ───────────────────────────────
            ui.label(
                egui::RichText::new(crate::tr("BASIC"))
                    .size(8.0)
                    .strong()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space(2.0);

            // Select / Move (V)
            if draw_btn(
                ui,
                self.plan_settings.tool == PlanTool::SelectMove,
                "V",
                "Select / Move (V)\nClick/drag fixtures, pipes or drapery · Shift/Ctrl multi-select · Double-click pipe",
                &|p, r, c| {
                    let s = egui::Stroke::new(1.5, c);
                    let tip = r.left_top() + egui::vec2(3.0, 1.0);
                    let pts = vec![
                        tip,
                        tip + egui::vec2(0.0, 14.0),
                        tip + egui::vec2(4.0, 10.5),
                        tip + egui::vec2(7.0, 16.0),
                        tip + egui::vec2(9.0, 15.0),
                        tip + egui::vec2(6.0, 9.5),
                        tip + egui::vec2(11.0, 9.5),
                    ];
                    p.add(egui::Shape::closed_line(pts, s));
                },
            ) {
                self.select_plan_tool(PlanTool::SelectMove);
            }
            ui.add_space(3.0);

            // Ruler / Measure (M)
            if draw_btn(
                ui,
                self.plan_settings.tool == PlanTool::Ruler,
                "M",
                "Measure / Ruler (M)\nDrag between two points to measure distance & angle",
                &|p, r, c| {
                    let s = egui::Stroke::new(1.5, c);
                    let a = r.left_bottom() + egui::vec2(2.0, -2.0);
                    let b = r.right_top() + egui::vec2(-2.0, 2.0);
                    p.line_segment([a, b], s);
                    p.circle_filled(a, 2.2, c);
                    p.circle_filled(b, 2.2, c);
                },
            ) {
                self.select_plan_tool(PlanTool::Ruler);
            }
            ui.add_space(3.0);

            // Dimensions, Stage Axes & Annotations (T)
            if draw_btn(
                ui,
                self.plan_settings.tool == PlanTool::Annotate,
                "T",
                "Dimensions, Stage Axes & Notes (T)\nH/V, Aligned, Chain, Baseline, Angle, Radius/Ø, Elev Z, CL, PL, Ref, Callout, Note (U: cycle · O: flip/Ø)",
                &|p, r, c| {
                    let s = egui::Stroke::new(1.5, c);
                    let y = r.center().y + 3.0;
                    p.line_segment([egui::pos2(r.left() + 2.0, y), egui::pos2(r.right() - 2.0, y)], s);
                    p.line_segment([egui::pos2(r.left() + 2.0, y - 4.0), egui::pos2(r.left() + 2.0, y + 4.0)], s);
                    p.line_segment([egui::pos2(r.right() - 2.0, y - 4.0), egui::pos2(r.right() - 2.0, y + 4.0)], s);
                    p.text(
                        egui::pos2(r.center().x, r.top() + 5.0),
                        egui::Align2::CENTER_CENTER,
                        "↔",
                        egui::FontId::proportional(10.0),
                        c,
                    );
                },
            ) {
                self.select_plan_tool(PlanTool::Annotate);
                self.plan_state.annotate_points.clear();
            }

            ui.add_space(4.0);
            ui.separator();
            ui.add_space(2.0);

            // ── TOOL SETS (Vectorworks Spotlight style: Lighting / Rigging / Stage) ──
            let active_tool_owner = ToolSet::for_tool(self.plan_settings.tool);
            for ts in ToolSet::ALL {
                let is_open = self.active_tool_set == ts;
                let has_active_tool = active_tool_owner == Some(ts);
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(38.0, 17.0), egui::Sense::click());
                let bg = if is_open {
                    theme::DARK.accent_soft
                } else if resp.hovered() {
                    ui.style().interact(&resp).bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                let border = if is_open {
                    egui::Stroke::new(1.0, accent)
                } else {
                    egui::Stroke::NONE
                };
                let p = ui.painter();
                p.rect(rect, 3.0, bg, border, egui::StrokeKind::Inside);
                let txt_col = if is_open {
                    accent
                } else {
                    ui.visuals().weak_text_color()
                };
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    ts.short_label(),
                    egui::FontId::proportional(9.5),
                    txt_col,
                );
                if has_active_tool && !is_open {
                    p.circle_filled(rect.right_top() + egui::vec2(-3.0, 3.0), 2.0, accent);
                }
                if resp.on_hover_text(ts.tooltip()).clicked() {
                    self.active_tool_set = ts;
                }
                ui.add_space(2.0);
            }
            ui.separator();
            ui.add_space(3.0);

            match self.active_tool_set {
                ToolSet::Lighting => {
                    // Insert Fixture (I)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::Insert,
                        "I",
                        "Insert Lighting Device (I)\n1× / Orient / Line N× (U: cycle mode · O: Symbol Selector)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            let ctr = r.center() + egui::vec2(-2.0, 1.0);
                            p.circle_stroke(ctr, 6.5, s);
                            let plus = r.right_top() + egui::vec2(-3.0, 3.0);
                            p.line_segment(
                                [plus + egui::vec2(-3.5, 0.0), plus + egui::vec2(3.5, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [plus + egui::vec2(0.0, -3.5), plus + egui::vec2(0.0, 3.5)],
                                s,
                            );
                        },
                    ) {
                        self.select_plan_tool(PlanTool::Insert);
                    }
                    ui.add_space(3.0);

                    // Focus (F)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::Focus,
                        "F",
                        "Focus Instruments (F)\nPoint / Parallel / Spread (U: cycle mode · O: Floor/Face Z)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            let ctr = r.center();
                            p.circle_stroke(ctr, 6.5, s);
                            p.line_segment(
                                [ctr + egui::vec2(-9.5, 0.0), ctr + egui::vec2(-3.5, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [ctr + egui::vec2(3.5, 0.0), ctr + egui::vec2(9.5, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [ctr + egui::vec2(0.0, -9.5), ctr + egui::vec2(0.0, -3.5)],
                                s,
                            );
                            p.line_segment(
                                [ctr + egui::vec2(0.0, 3.5), ctr + egui::vec2(0.0, 9.5)],
                                s,
                            );
                        },
                    ) {
                        self.select_plan_tool(PlanTool::Focus);
                    }
                    ui.add_space(3.0);

                    // Auto-Number (N)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::Number,
                        "N",
                        "Auto-Numbering (N)\nClick plot-only fixtures to assign sequential OLC channels",
                        &|p, r, c| {
                            p.text(
                                r.center() + egui::vec2(-1.0, -1.0),
                                egui::Align2::CENTER_CENTER,
                                "#",
                                egui::FontId::monospace(17.0),
                                c,
                            );
                        },
                    ) {
                        self.select_plan_tool(PlanTool::Number);
                    }
                }
                ToolSet::Rigging => {
                    // Add Pipe (P)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertPipe,
                        "P",
                        "Insert Lighting Pipe (P)\nFixed or 2-Click Span (U: cycle mode)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.6, c);
                            let y = r.center().y + 2.0;
                            p.line_segment(
                                [
                                    egui::pos2(r.left() + 1.0, y - 1.5),
                                    egui::pos2(r.right() - 1.0, y - 1.5),
                                ],
                                s,
                            );
                            p.line_segment(
                                [
                                    egui::pos2(r.left() + 1.0, y + 1.5),
                                    egui::pos2(r.right() - 1.0, y + 1.5),
                                ],
                                s,
                            );
                            p.line_segment(
                                [
                                    egui::pos2(r.left() + 1.0, y - 4.0),
                                    egui::pos2(r.left() + 1.0, y + 4.0),
                                ],
                                s,
                            );
                            p.line_segment(
                                [
                                    egui::pos2(r.right() - 1.0, y - 4.0),
                                    egui::pos2(r.right() - 1.0, y + 4.0),
                                ],
                                s,
                            );
                            let plus = r.right_top() + egui::vec2(-3.0, 2.5);
                            p.line_segment(
                                [plus + egui::vec2(-3.0, 0.0), plus + egui::vec2(3.0, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [plus + egui::vec2(0.0, -3.0), plus + egui::vec2(0.0, 3.0)],
                                s,
                            );
                        },
                    ) {
                        self.activate_insert_pipe_tool();
                    }
                }
                ToolSet::Stage => {
                    // Add Drapery (D)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertDrapery,
                        "D",
                        "Insert Drapery / Soft Goods (D)\nLegs, borders, curtains, cycs & scrims (U: type · O: Fixed/Span)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            let y = r.center().y + 1.0;
                            let mut pts = Vec::with_capacity(9);
                            for i in 0..=8 {
                                let t = i as f32 / 8.0;
                                let x = r.left() + 1.5 + t * (r.width() - 3.0);
                                let dy = (t * std::f32::consts::TAU * 1.5).sin() * 3.0;
                                pts.push(egui::pos2(x, y + dy));
                            }
                            p.add(egui::Shape::line(pts, s));
                            let plus = r.right_top() + egui::vec2(-3.0, 2.5);
                            p.line_segment(
                                [plus + egui::vec2(-3.0, 0.0), plus + egui::vec2(3.0, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [plus + egui::vec2(0.0, -3.0), plus + egui::vec2(0.0, 3.0)],
                                s,
                            );
                        },
                    ) {
                        self.activate_insert_drapery_tool();
                    }
                    ui.add_space(3.0);

                    // Add Stage Deck / Steps / Ramp (K)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertStageDeck,
                        "K",
                        "Insert Stage Deck / Stairs / Ramp (K)\nModular risers, stairs & ramps with edge snap (U: type · R: +90°)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.4, c);
                            let box_r = egui::Rect::from_center_size(
                                r.center() + egui::vec2(0.0, 1.0),
                                egui::vec2(16.0, 10.0),
                            );
                            p.rect_stroke(box_r, 0.5, s, egui::StrokeKind::Inside);
                            p.line_segment([box_r.left_top(), box_r.right_bottom()], s);
                            p.line_segment([box_r.right_top(), box_r.left_bottom()], s);
                        },
                    ) {
                        self.activate_insert_stage_deck_tool();
                    }
                    ui.add_space(3.0);

                    // Add Scenery / 3D Volumes & Props (B)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertScenery,
                        "B",
                        "Insert 3D Volumes, Walls & Props (B)\nBox, Wall, Cylinder, Cone, Sphere, Plane, Person, Chair, Table (U: type · O: Click/2-Point · R: +90°)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.4, c);
                            let c0 = r.center() + egui::vec2(0.0, 2.0);
                            let top = c0 + egui::vec2(0.0, -7.0);
                            let tl = c0 + egui::vec2(-6.5, -3.5);
                            let tr = c0 + egui::vec2(6.5, -3.5);
                            let bm = c0 + egui::vec2(0.0, 0.5);
                            let bl = c0 + egui::vec2(-6.5, 4.0);
                            let br = c0 + egui::vec2(6.5, 4.0);
                            let bb = c0 + egui::vec2(0.0, 7.5);
                            p.line_segment([top, tr], s);
                            p.line_segment([tr, bm], s);
                            p.line_segment([bm, tl], s);
                            p.line_segment([tl, top], s);
                            p.line_segment([tl, bl], s);
                            p.line_segment([bl, bb], s);
                            p.line_segment([bb, br], s);
                            p.line_segment([br, tr], s);
                            p.line_segment([bm, bb], s);
                        },
                    ) {
                        self.activate_insert_scenery_tool();
                    }
                    ui.add_space(3.0);

                    // Add Audio & Video (LED Wall, Screen, Line Array, Speaker, Wedge) (A)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertAV,
                        "A",
                        "Insert Audio / Video (A)\nLED Wall, Video Screen, Line Array, Speaker, Stage Wedge (U: type · O: 2-Point/Mirror · R: +90°)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.4, c);
                            let scr = egui::Rect::from_center_size(
                                r.center() + egui::vec2(0.0, -1.0),
                                egui::vec2(16.0, 10.0),
                            );
                            p.rect_stroke(scr, 0.8, s, egui::StrokeKind::Inside);
                            p.circle_stroke(scr.center() + egui::vec2(-3.5, 0.0), 2.2, s);
                            p.circle_stroke(scr.center() + egui::vec2(3.5, 0.0), 2.2, s);
                        },
                    ) {
                        self.activate_insert_av_tool();
                    }
                    ui.add_space(3.0);

                    // Quick action: Black Box masking kit generator
                    if draw_btn(
                        ui,
                        self.black_box.open,
                        "BB",
                        "Generate Black Box Masking Kit…\nCreates symmetric legs, borders & backdrop/cyc",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            // U-shaped stage masking frame (backdrop + SL/SR legs)
                            let tl = r.left_top() + egui::vec2(2.0, 3.0);
                            let tr = r.right_top() + egui::vec2(-2.0, 3.0);
                            let bl = r.left_bottom() + egui::vec2(2.0, -3.0);
                            let br = r.right_bottom() + egui::vec2(-2.0, -3.0);
                            p.line_segment([tl, tr], s);
                            p.line_segment([tl, bl], s);
                            p.line_segment([tr, br], s);
                            p.line_segment(
                                [tl + egui::vec2(0.0, 5.0), tl + egui::vec2(4.0, 5.0)],
                                s,
                            );
                            p.line_segment(
                                [tr + egui::vec2(0.0, 5.0), tr + egui::vec2(-4.0, 5.0)],
                                s,
                            );
                        },
                    ) {
                        self.black_box.open = true;
                    }
                    ui.add_space(3.0);

                    // Import 3D Model (.glb / .obj / .3ds)
                    if draw_btn(
                        ui,
                        false,
                        "3D",
                        "Import 3D Model (.glb / .obj / .3ds)…",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.4, c);
                            let box_r = egui::Rect::from_center_size(
                                r.center() + egui::vec2(0.0, 1.0),
                                egui::vec2(14.0, 10.0),
                            );
                            p.rect_stroke(box_r, 1.0, s, egui::StrokeKind::Inside);
                            p.text(
                                box_r.center(),
                                egui::Align2::CENTER_CENTER,
                                "3D",
                                egui::FontId::proportional(8.5),
                                c,
                            );
                        },
                    ) {
                        self.open_scene_model_picker();
                    }
                }
            }
        });
    }

    pub(crate) fn unified_status_bar(&mut self, ui: &mut egui::Ui) {
        let status = self.source.status();
        let patch = self.source.patch();
        ui.horizontal_centered(|ui| {
            if self.view_mode.is_2d() {
                self.plan_status_bar_inner(ui, &patch);
            } else {
                let mode_lbl = match self.view_mode {
                    ViewMode::Stage3D => "Stage 3D",
                    ViewMode::DmxGrid => "DMX Grid",
                    ViewMode::Quad => "Quad 4-View",
                    ViewMode::Plan2D | ViewMode::Split => "Plan 2D",
                };
                ui.label(
                    egui::RichText::new(mode_lbl)
                        .small()
                        .color(theme::DARK.text_secondary),
                );
                ui.separator();
                let sel_txt = if !self.selection.fixtures.is_empty() {
                    format!("{} fixture(s) selected", self.selection.fixtures.len())
                } else {
                    "Click fixture to select · Orbit: drag · Pan: Shift/Right-drag · Zoom: wheel"
                        .to_string()
                };
                ui.label(egui::RichText::new(sel_txt).small().weak());
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dot_color = if status.connected {
                    theme::DARK.success
                } else {
                    theme::DARK.danger
                };
                let conn_word = if status.connected {
                    "OLC"
                } else {
                    "Offline"
                };
                let hz_txt = if status.hz > 0.0 {
                    format!(" · {:.0} Hz", status.hz)
                } else {
                    String::new()
                };
                let summary = format!(
                    "● {}{} · {} fix",
                    conn_word,
                    hz_txt,
                    patch.fixtures.len()
                );
                ui.label(
                    egui::RichText::new(summary)
                        .monospace()
                        .size(11.0)
                        .color(if status.connected {
                            theme::DARK.text_secondary
                        } else {
                            dot_color
                        }),
                )
                .on_hover_text(format!(
                    "Endpoint: {}\nStatus: {}\nFrames: {}\nPatch: v{} ({} fixtures)",
                    self.endpoint,
                    if status.connected { "connected" } else { "disconnected" },
                    status.frames,
                    patch.version,
                    patch.fixtures.len()
                ));
            });
        });
    }

    fn plan_status_bar_inner(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        {
            // Live cursor coordinates (relative to User Origin)
            let (ax_u, ax_v) = match self.plan_settings.projection {
                PlanProjection::Top => ("X", "Y"),
                PlanProjection::Front => ("X", "Z"),
                PlanProjection::Side => ("Y", "Z"),
            };
            let [u_orig, v_orig] = crate::plan_view::proj_user_origin(
                self.plan_settings.projection,
                patch.stage.user_origin,
            );
            let coord_str = match self.plan_state.hover_world {
                Some([u, v]) => format!(
                    "{ax_u}: {:+6.2} m   {ax_v}: {:+6.2} m",
                    u - u_orig,
                    v - v_orig
                ),
                None => format!("{ax_u}:   --- m   {ax_v}:   --- m"),
            };
            ui.label(egui::RichText::new(coord_str).monospace().small());
            ui.separator();

            // User Origin (0,0) quick tool & presets
            let orig_custom = patch.stage.has_custom_origin();
            let orig_btn_lbl = if self.plan_state.setting_user_origin {
                "⊕ Click (0,0)…"
            } else if orig_custom {
                "⊕ Origin*"
            } else {
                "⊕ Origin"
            };
            ui.menu_button(
                egui::RichText::new(orig_btn_lbl).small().color(
                    if self.plan_state.setting_user_origin || orig_custom {
                        egui::Color32::from_rgb(56, 189, 248)
                    } else {
                        ui.visuals().text_color()
                    },
                ),
                |ui| {
                    let active = self.plan_state.setting_user_origin;
                    if ui
                        .selectable_label(active, "Set Origin (0,0) by click")
                        .on_hover_text(crate::tr("Click any point on the Plan (OSnap active) to set (0, 0)"))
                        .clicked()
                    {
                        self.plan_settings.projection = PlanProjection::Top;
                        self.plan_state.underlay_calib = None;
                        self.plan_state.setting_user_origin = !active;
                        ui.close();
                    }
                    ui.separator();
                    let hd = patch.stage.depth * 0.5;
                    if ui.button(crate::tr("Center (0, 0)")).clicked() {
                        self.plan_state.setting_user_origin = false;
                        self.set_user_origin([0.0, 0.0], true);
                        ui.close();
                    }
                    if ui
                        .button(format!("Downstage Center (0, {:-.2})", -hd))
                        .on_hover_text(crate::tr("Stage front edge center (nez de scène)"))
                        .clicked()
                    {
                        self.plan_state.setting_user_origin = false;
                        self.set_user_origin([0.0, -hd], true);
                        ui.close();
                    }
                    if ui
                        .button(format!("Upstage Center (0, {:+.2})", hd))
                        .on_hover_text(crate::tr("Stage back edge center (lointain)"))
                        .clicked()
                    {
                        self.plan_state.setting_user_origin = false;
                        self.set_user_origin([0.0, hd], true);
                        ui.close();
                    }
                    ui.separator();
                    let mut ox = patch.stage.user_origin[0];
                    let mut oy = patch.stage.user_origin[1];
                    let mut changed = false;
                    let mut commit = false;
                    ui.horizontal(|ui| {
                        ui.label("X:");
                        let rx = ui.add(
                            egui::DragValue::new(&mut ox)
                                .speed(0.05)
                                .fixed_decimals(2)
                                .suffix(" m"),
                        );
                        ui.label("Y:");
                        let ry = ui.add(
                            egui::DragValue::new(&mut oy)
                                .speed(0.05)
                                .fixed_decimals(2)
                                .suffix(" m"),
                        );
                        if rx.changed() || ry.changed() {
                            changed = true;
                        }
                        if rx.drag_stopped()
                            || ry.drag_stopped()
                            || rx.lost_focus()
                            || ry.lost_focus()
                        {
                            commit = true;
                        }
                    });
                    if changed || commit {
                        self.set_user_origin([ox, oy], commit);
                    }
                },
            )
            .response
            .on_hover_text(format!(
                "Plan User Origin: ({:+.2}, {:+.2}) m",
                patch.stage.user_origin[0], patch.stage.user_origin[1]
            ));
            ui.separator();

            // Approximate drafting scale (click = Fit)
            let scale_den = approx_scale_denominator(self.active_plan_camera().pixels_per_meter);
            if ui
                .small_button(format!("~1:{scale_den}"))
                .on_hover_text(crate::tr("Approximate scale · Click to Fit scene"))
                .clicked()
            {
                self.request_plan_fit_active();
            }
            ui.separator();

            // Compact Snap selector
            ui.label(egui::RichText::new(crate::tr("Snap:")).small().weak());
            for step in [SnapStep::Off, SnapStep::Q25, SnapStep::Half, SnapStep::One] {
                ui.selectable_value(&mut self.plan_settings.snap, step, step.label());
            }
            ui.separator();

            // DXF/DWG vector OSnap toggle + options menu
            let osnap_on = self.plan_settings.osnap.any_active();
            let osnap_lbl = match self.plan_state.last_osnap {
                Some(hit) => format!("OSnap:{}", hit.kind.short_label()),
                None => "OSnap".to_string(),
            };
            if ui
                .selectable_label(osnap_on, egui::RichText::new(osnap_lbl).small())
                .on_hover_text(crate::tr("Object snaps on DXF/DWG underlay (END/MID/NEAR) · Hold Alt to bypass"))
                .clicked()
            {
                self.plan_settings.osnap.enabled = !self.plan_settings.osnap.enabled;
            }
            ui.menu_button(egui::RichText::new("▾").small(), |ui| {
                ui.checkbox(&mut self.plan_settings.osnap.endpoint, crate::tr("Endpoint (END)"));
                ui.checkbox(&mut self.plan_settings.osnap.midpoint, crate::tr("Midpoint (MID)"));
                ui.checkbox(&mut self.plan_settings.osnap.nearest, crate::tr("Nearest (NEAR)"));
            });

            // Full-canvas crosshair toggle
            if ui
                .selectable_label(
                    self.plan_settings.show_crosshair,
                    egui::RichText::new("+").small().strong(),
                )
                .on_hover_text(crate::tr("Toggle full-canvas CAD crosshair"))
                .clicked()
            {
                self.plan_settings.show_crosshair = !self.plan_settings.show_crosshair;
            }
            ui.separator();

            // Selection status
            let sel_txt = if !self.selection.fixtures.is_empty() {
                format!("{} fixture(s) selected", self.selection.fixtures.len())
            } else if let Some(puid) = &self.selection.pipe_uid {
                patch
                    .pipes
                    .iter()
                    .find(|p| &p.uid == puid)
                    .map(|p| format!("Pipe: {} (Z={:.2}m)", p.name, p.z))
                    .unwrap_or_else(|| "Ready".to_string())
            } else if let Some(duid) = &self.selection.drapery_uid {
                patch
                    .draperies
                    .iter()
                    .find(|d| &d.uid == duid)
                    .map(|d| {
                        format!(
                            "Drapery: {} ({}, {:.1}×{:.1}m)",
                            d.name,
                            d.kind.label(),
                            d.length(),
                            d.height
                        )
                    })
                    .unwrap_or_else(|| "Ready".to_string())
            } else if let Some(suid) = &self.selection.scene_object_uid {
                patch
                    .scene_objects
                    .iter()
                    .find(|o| &o.uid == suid)
                    .map(|o| format!("Scene: {} ({})", o.name, o.kind))
                    .unwrap_or_else(|| "Ready".to_string())
            } else {
                "Ready".to_string()
            };
            ui.label(egui::RichText::new(sel_txt).small());
            ui.separator();

            // Contextual hint
            let hint = match self.plan_settings.tool {
                PlanTool::SelectMove => {
                    "Alt: free · Shift/Ctrl: multi · Dbl-click pipe: select row"
                }
                PlanTool::Insert => {
                    "U: mode · O: Symbol Selector · Alt: free · Esc/R-click: cancel"
                }
                PlanTool::InsertPipe => {
                    "U: Fixed/Span · Alt: free · Esc/R-click: cancel"
                }
                PlanTool::InsertDrapery => {
                    "U: type · O: Fixed/Span · Alt: free · Esc/R-click: cancel"
                }
                PlanTool::InsertStageDeck => {
                    "U: Deck/Stairs/Ramp · R: +90° · Alt: free edge snap · Esc: cancel"
                }
                PlanTool::InsertScenery => {
                    "U: type · O: Click/2-Point · R: +90° · Shift: 15° snap (Wall) · Esc: cancel"
                }
                PlanTool::InsertAV => {
                    "U: type · O: 2-Point/Mirror · R: +90° · Shift: 15° snap · Esc: cancel"
                }
                PlanTool::Focus => {
                    "Click/drag: aim · Shift/Ctrl+click: select fixtures · U: mode · O: Floor/Face Z · Esc: clear"
                }
                PlanTool::Number => "Click plot-only fixtures to assign sequential channels",
                PlanTool::Ruler => "Drag between two points · Alt: free",
                PlanTool::Annotate => {
                    "U: cycle type · O: flip offset / Ø · R-click or Enter: finish chain · Esc: cancel"
                }
            };
            ui.label(egui::RichText::new(hint).small().weak());
        }
    }
}
