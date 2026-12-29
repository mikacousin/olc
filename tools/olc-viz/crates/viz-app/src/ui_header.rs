//! Top header bar and quick controls.

use super::*;

impl VizApp {
    fn display_menu_contents(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        if self.view_mode.is_3d() {
            ui.checkbox(&mut self.render3d.show_labels, crate::tr("Labels #id"));
            ui.checkbox(&mut self.render3d.show_scenery, crate::tr("Scenery"));
            ui.checkbox(&mut self.plan_settings.show_drapery, crate::tr("Drapery"));
            if !patch.underlays.is_empty() {
                ui.checkbox(&mut self.underlay.show_3d, crate::tr("DWG / Plans 3D"));
            }
            if ui
                .checkbox(&mut self.render3d.local_stage_enabled, crate::tr("Stage"))
                .changed()
            {
                self.send_throttled(
                    VizCommand::SetStage {
                        enabled: Some(self.render3d.local_stage_enabled),
                        width: None,
                        depth: None,
                        color: None,
                        grid_spacing: None,
                        fog_density: None,
                        user_origin: None,
                        commit: true,
                    },
                    true,
                );
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(crate::tr("Nav:"));
                ui.selectable_value(&mut self.nav_mode, NavMode::Mouse, crate::tr("Mouse"))
                    .on_hover_text(crate::tr(
                        "Wheel: zoom · Drag: orbit · Right/Shift+Drag: pan",
                    ));
                ui.selectable_value(&mut self.nav_mode, NavMode::Touchpad, crate::tr("Pad"))
                    .on_hover_text(
                        "2-finger: orbit · Shift+2-finger: pan · Pinch/Ctrl+2-finger: zoom",
                    );
            });
        }
        if self.view_mode.is_2d() {
            if self.view_mode.is_3d() {
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.label(crate::tr("Symbols:"));
                ui.selectable_value(
                    &mut self.plan_settings.use_gdtf_symbols,
                    false,
                    crate::tr("Schem"),
                )
                .on_hover_text(crate::tr("Normalized schematic symbols"));
                ui.selectable_value(&mut self.plan_settings.use_gdtf_symbols, true, "GDTF")
                    .on_hover_text(crate::tr(
                        "Real-scale 2D footprints projected from GDTF 3D models",
                    ));
            });
            ui.separator();
            ui.strong(crate::tr("Labels"));
            ui.checkbox(
                &mut self.plan_settings.show_channel,
                crate::tr("Channel (#id)"),
            );
            ui.checkbox(
                &mut self.plan_settings.show_address,
                crate::tr("DMX Address"),
            );
            ui.checkbox(&mut self.plan_settings.show_gel, crate::tr("Gel / Color"));
            ui.checkbox(
                &mut self.plan_settings.show_z_height,
                crate::tr("Trim Height (Z)"),
            );
            ui.checkbox(
                &mut self.plan_settings.show_angles,
                crate::tr("Rigging Tilt Angle"),
            );
            ui.separator();
            ui.strong(crate::tr("Overlays"));
            ui.checkbox(
                &mut self.plan_settings.show_focus_lines,
                crate::tr("Focus Vectors"),
            );
            ui.checkbox(
                &mut self.plan_settings.show_beam_footprints,
                "Beam Footprints",
            )
            .on_hover_text(
                "Project real 3D beam footprints onto stage (always active for selection in Focus mode)",
            );
            ui.checkbox(
                &mut self.plan_settings.show_pipes,
                crate::tr("Lighting Pipes"),
            );
            ui.checkbox(&mut self.plan_settings.show_drapery, crate::tr("Drapery"));
            ui.checkbox(
                &mut self.plan_settings.show_live_fill,
                crate::tr("Live DMX Fill"),
            );
            ui.checkbox(
                &mut self.plan_settings.show_scenery,
                crate::tr("Scenery Wireframe"),
            );
            ui.checkbox(
                &mut self.plan_settings.show_summary,
                crate::tr("Instrument Summary"),
            );
            ui.checkbox(
                &mut self.plan_settings.show_page_frame,
                crate::tr("Page Boundary"),
            );
        }
    }

    fn render_menu_contents(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(crate::tr("Models:"));
            let prev_q = self.render3d.model_quality;
            ui.selectable_value(
                &mut self.render3d.model_quality,
                FixtureModelQuality::Procedural,
                crate::tr("Proc"),
            );
            ui.selectable_value(
                &mut self.render3d.model_quality,
                FixtureModelQuality::Standard,
                "GDTF",
            );
            ui.selectable_value(
                &mut self.render3d.model_quality,
                FixtureModelQuality::High,
                crate::tr("High"),
            );
            if self.render3d.model_quality != prev_q {
                self.source.set_model_quality(self.render3d.model_quality);
            }
        });
        ui.horizontal(|ui| {
            ui.label(crate::tr("Shadows:"));
            for sq in [
                viz_render::ShadowQuality::Off,
                viz_render::ShadowQuality::Low,
                viz_render::ShadowQuality::High,
            ] {
                let tip = match sq {
                    viz_render::ShadowQuality::Off => "Disable real-time shadows",
                    viz_render::ShadowQuality::Low => "256×256 shadow maps (fast)",
                    viz_render::ShadowQuality::High => "512×512 shadow maps (sharper)",
                };
                ui.selectable_value(&mut self.render3d.shadow_quality, sq, sq.label())
                    .on_hover_text(tip);
            }
        });
        ui.horizontal(|ui| {
            ui.label(crate::tr("Beams:"));
            for vq in [
                viz_render::VolumetricQuality::Off,
                viz_render::VolumetricQuality::Simple,
                viz_render::VolumetricQuality::Medium,
                viz_render::VolumetricQuality::High,
            ] {
                let tip = match vq {
                    viz_render::VolumetricQuality::Off => "Hide volumetric beams",
                    viz_render::VolumetricQuality::Simple => {
                        "Fast additive surface cones (lowest GPU cost)"
                    }
                    viz_render::VolumetricQuality::Medium => {
                        "Ray-marched volumetric fog & god rays (1/4 res, 12 steps)"
                    }
                    viz_render::VolumetricQuality::High => {
                        "High-quality ray-marched volumetric fog & god rays (1/2 res, 24 steps)"
                    }
                };
                ui.selectable_value(&mut self.render3d.volumetric_quality, vq, vq.label())
                    .on_hover_text(tip);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.render3d.bloom_enabled, crate::tr("Bloom"))
                .on_hover_text(crate::tr(
                    "Toggle HDR Kawase bloom halo on bright lenses and beams",
                ));
            let exp_resp = ui
                .add(
                    egui::DragValue::new(&mut self.render3d.hdr_exposure)
                        .speed(0.02)
                        .range(0.4..=2.5)
                        .fixed_decimals(2)
                        .prefix("Exp "),
                )
                .on_hover_text(crate::tr(
                    "HDR ACES Filmic exposure (double-click to reset to 1.00)",
                ));
            if exp_resp.double_clicked() {
                self.render3d.hdr_exposure = 1.0;
            }
        });
    }

    pub(crate) fn header(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();

        // Line 1: Clean desktop menu bar
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(crate::tr("File"), |ui| {
                if ui.button(crate::tr("Import Underlay / DWG…")).clicked() {
                    self.show_nav_panel = true;
                    self.nav.tab = NavTab::Layers;
                    self.nav.selected_layer_id = viz_core::LAYER_UNDERLAY.to_string();
                    self.nav.layer_synced_id = None;
                    ui.close();
                }
                if ui.button(crate::tr("Saved DWG Mappings…")).clicked() {
                    self.underlay.dwg_mappings_dialog = Some(crate::DwgMappingsDialogState {
                        mappings: crate::dwg_rules::UserCatalogMappings::load_default(),
                        filter: String::new(),
                        new_key_buf: String::new(),
                        new_catalog_idx: 0,
                        confirm_clear: false,
                        status_msg: String::new(),
                    });
                    ui.close();
                }
                ui.separator();
                if ui.button(crate::tr("Export PDF / SVG…")).clicked() {
                    self.export.open = true;
                    self.export.status = None;
                    ui.close();
                }
                if ui.button(crate::tr("Gel Cut List…")).clicked() {
                    self.plan_state.gel_cut_list_open = true;
                    ui.close();
                }
            });

            ui.menu_button(crate::tr("Edit"), |ui| {
                if ui.button(crate::tr("Undo\tCtrl+Z")).clicked() {
                    self.source.send_command(VizCommand::Undo);
                    ui.close();
                }
                if ui.button(crate::tr("Redo\tCtrl+Shift+Z")).clicked() {
                    self.source.send_command(VizCommand::Redo);
                    ui.close();
                }
                ui.separator();
                if ui.button(crate::tr("Select All\tCtrl+A")).clicked() {
                    self.selection.fixtures = patch
                        .fixtures
                        .iter()
                        .filter(|f| {
                            patch
                                .resolve_layer(
                                    f.effective_layer(),
                                    &self.plan_settings.active_layer,
                                    self.plan_settings.layer_options,
                                )
                                .interactive
                        })
                        .map(|f| f.id.clone())
                        .collect();
                    self.selection.pipe_uid = None;
                    self.oip.synced_id = None;
                    ui.close();
                }
                if ui.button(crate::tr("Clear Selection\tEsc")).clicked() {
                    self.selection.fixtures.clear();
                    self.selection.pipe_uid = None;
                    self.selection.drapery_uid = None;
                    self.selection.focus_point_uid = None;
                    self.selection.annotation_uid = None;
                    self.selection.scene_object_uid = None;
                    self.oip.synced_id = None;
                    ui.close();
                }
            });

            ui.menu_button(crate::tr("View"), |ui| {
                ui.selectable_value(
                    &mut self.view_mode,
                    ViewMode::Stage3D,
                    crate::tr("Stage 3D"),
                );
                ui.selectable_value(&mut self.view_mode, ViewMode::Plan2D, crate::tr("Plan 2D"));
                ui.selectable_value(
                    &mut self.view_mode,
                    ViewMode::Split,
                    crate::tr("Split 2D | 3D"),
                );
                ui.selectable_value(
                    &mut self.view_mode,
                    ViewMode::Quad,
                    crate::tr("Quad (4 Views)"),
                );
                ui.selectable_value(
                    &mut self.view_mode,
                    ViewMode::DmxGrid,
                    crate::tr("DMX Grid"),
                );
                ui.separator();
                if self.view_mode.is_2d() {
                    if ui.button(crate::tr("Fit View")).clicked() {
                        if self.view_mode == ViewMode::Quad {
                            self.request_plan_fit_all();
                        } else {
                            self.request_plan_fit_active();
                        }
                        ui.close();
                    }
                    ui.checkbox(
                        &mut self.plan_settings.paper_theme,
                        crate::tr("Paper Theme"),
                    );
                    ui.separator();
                }
                ui.checkbox(&mut self.show_nav_panel, tr("Navigation Panel"));
                ui.checkbox(&mut self.show_oip_panel, tr("Object Info Panel"));
                ui.separator();
                ui.menu_button(tr("Language"), |ui| {
                    let cur = olc_i18n::current_lang();
                    for lang in [Lang::En, Lang::Fr] {
                        if ui.selectable_label(cur == lang, lang.label()).clicked() {
                            olc_i18n::set_lang(lang);
                            ui.close();
                        }
                    }
                });
                if self.view_mode.is_2d() || self.view_mode.is_3d() {
                    ui.separator();
                    ui.menu_button(crate::tr("Layer Options"), |ui| {
                        self.layer_options_menu_contents(ui);
                    });
                    ui.menu_button(crate::tr("Display"), |ui| {
                        self.display_menu_contents(ui, &patch)
                    });
                }
                if self.view_mode.is_3d() {
                    ui.menu_button(crate::tr("Render"), |ui| self.render_menu_contents(ui));
                }
            });

            ui.menu_button(crate::tr("Insert"), |ui| {
                if ui.button(crate::tr("Fixture\tI")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.select_plan_tool(PlanTool::Insert);
                    ui.close();
                }
                if ui.button(crate::tr("Pipe / Truss\tP")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.activate_insert_pipe_tool();
                    ui.close();
                }
                if ui.button(crate::tr("Drapery\tD")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.activate_insert_drapery_tool();
                    ui.close();
                }
                if ui.button(crate::tr("Stage Deck\tK")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.activate_insert_stage_deck_tool();
                    ui.close();
                }
                if ui.button(crate::tr("Scenery\tB")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.activate_insert_scenery_tool();
                    ui.close();
                }
                if ui.button(crate::tr("AV Screen / Speaker\tA")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.activate_insert_av_tool();
                    ui.close();
                }
                ui.separator();
                if ui
                    .button(crate::tr("Black Box Masking Generator…"))
                    .clicked()
                {
                    self.black_box.open = true;
                    ui.close();
                }
            });

            ui.menu_button(crate::tr("Tools"), |ui| {
                if ui.button(crate::tr("Command Palette…\tCtrl+K")).clicked() {
                    self.command_palette.open = true;
                    self.command_palette.query.clear();
                    self.command_palette.selected_idx = 0;
                    self.command_palette.focus_input = true;
                    ui.close();
                }
                ui.separator();
                if self.view_mode.is_3d() {
                    ui.checkbox(&mut self.render3d.focus_mode, crate::tr("Focus 3D"));
                }
                if ui.button(crate::tr("Measure / Ruler\tM")).clicked() {
                    if !self.view_mode.is_2d() {
                        self.view_mode = ViewMode::Plan2D;
                    }
                    self.select_plan_tool(PlanTool::Ruler);
                    ui.close();
                }
                if ui.button(crate::tr("Gel Swatchbook…")).clicked() {
                    self.gel_picker.open = true;
                    ui.close();
                }
            });
        });

        ui.separator();

        // Line 2: Fixed single-row contextual toolbar (never wraps)
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui_widgets::segmented_value(ui, &mut self.view_mode, ViewMode::Stage3D, "3D");
            ui_widgets::segmented_value(ui, &mut self.view_mode, ViewMode::Plan2D, "Plan");
            ui_widgets::segmented_value(ui, &mut self.view_mode, ViewMode::Split, "Split");
            ui_widgets::segmented_value(ui, &mut self.view_mode, ViewMode::Quad, "Quad");
            ui_widgets::segmented_value(ui, &mut self.view_mode, ViewMode::DmxGrid, "DMX");

            if self.view_mode.is_2d() || self.view_mode.is_3d() {
                ui.separator();
            }

            if self.view_mode.is_2d() {
                if self.view_mode == ViewMode::Quad {
                    if ui
                        .button("Fit All")
                        .on_hover_text(crate::tr("Frame stage and all fixtures in view"))
                        .clicked()
                    {
                        self.request_plan_fit_all();
                    }
                    ui.separator();
                    ui_widgets::segmented_value(
                        ui,
                        &mut self.plan_settings.paper_theme,
                        true,
                        "Paper",
                    )
                    .on_hover_text(crate::tr("Drafting sheet theme"));
                    ui_widgets::segmented_value(
                        ui,
                        &mut self.plan_settings.paper_theme,
                        false,
                        "Dark",
                    )
                    .on_hover_text(crate::tr("Dark technical theme"));
                    ui.separator();
                }
                self.active_layer_bar(ui, &patch);
                ui.separator();
                ui.menu_button(crate::tr("Display ▾"), |ui| {
                    self.display_menu_contents(ui, &patch)
                });
                if matches!(self.view_mode, ViewMode::Split | ViewMode::Quad) {
                    ui.menu_button(crate::tr("Render ▾"), |ui| self.render_menu_contents(ui));
                }
            } else if self.view_mode == ViewMode::Stage3D {
                self.active_layer_bar(ui, &patch);
                ui.separator();
                ui.menu_button(crate::tr("Display ▾"), |ui| {
                    self.display_menu_contents(ui, &patch)
                });
                ui.menu_button(crate::tr("Render ▾"), |ui| self.render_menu_contents(ui));
                ui.separator();
                ui.label(crate::tr("Fog:"));
                let fog_resp =
                    ui_widgets::thin_slider(ui, &mut self.render3d.local_fog, 0.0..=1.0, 68.0);
                if fog_resp.changed() {
                    self.send_throttled(
                        VizCommand::SetStage {
                            enabled: None,
                            width: None,
                            depth: None,
                            color: None,
                            grid_spacing: None,
                            fog_density: Some(self.render3d.local_fog),
                            user_origin: None,
                            commit: false,
                        },
                        false,
                    );
                }
                if fog_resp.drag_stopped() || (fog_resp.lost_focus() && fog_resp.changed()) {
                    self.send_throttled(
                        VizCommand::SetStage {
                            enabled: None,
                            width: None,
                            depth: None,
                            color: None,
                            grid_spacing: None,
                            fog_density: Some(self.render3d.local_fog),
                            user_origin: None,
                            commit: true,
                        },
                        true,
                    );
                }
                ui.separator();
                self.add_scene_menu(ui);
            } else if self.view_mode == ViewMode::DmxGrid {
                ui.separator();
                ui.label(crate::tr("Universes:"));
                let universes = self.source.universes();
                if universes.is_empty() {
                    ui.label(crate::tr("none"));
                }
                for u in universes {
                    ui.selectable_value(&mut self.selected_universe, u, u.to_string());
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.view_mode.is_2d() || self.view_mode.is_3d() {
                    ui.toggle_value(&mut self.show_oip_panel, "OIP")
                        .on_hover_text(crate::tr("Toggle Object Info Palette (right panel)"));
                    ui.toggle_value(&mut self.show_nav_panel, "Nav")
                        .on_hover_text(crate::tr("Toggle Navigation panel (left panel)"));
                }
            });
        });

        self.plan_tool_subbar(ui, &patch);
    }

    fn plan_tool_subbar(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        if self.view_mode.is_2d() {
            // Dedicated contextual sub-bar for Insert / InsertPipe / InsertDrapery / Number / Focus (never clipped)
            if matches!(
                self.plan_settings.tool,
                PlanTool::Insert
                    | PlanTool::InsertPipe
                    | PlanTool::InsertDrapery
                    | PlanTool::InsertStageDeck
                    | PlanTool::InsertScenery
                    | PlanTool::InsertAV
                    | PlanTool::Number
                    | PlanTool::Focus
                    | PlanTool::Annotate
            ) {
                ui.horizontal(|ui| match self.plan_settings.tool {
                    PlanTool::Insert => {
                        ui.label(crate::tr("Symbol:"));
                        if !patch.catalog.is_empty() && self.insert_catalog_idx >= patch.catalog.len()
                        {
                            self.insert_catalog_idx = 0;
                        }
                        let active_entry = patch.catalog.get(self.insert_catalog_idx);
                        let fixture_models = self.source.fixture_models();
                        if show_active_symbol_button(
                            ui,
                            active_entry,
                            self.symbol_picker.open,
                            &mut self.plan_state.footprint_cache,
                            &fixture_models,
                            self.render3d.model_quality,
                            self.plan_settings.use_gdtf_symbols,
                        )
                        .clicked()
                        {
                            self.symbol_picker.open = !self.symbol_picker.open;
                            ui.ctx().request_repaint();
                        }
                        ui.separator();
                        ui.label(crate::tr("Mode:"));
                        for mode in [InsertMode::Single, InsertMode::Orient, InsertMode::Line] {
                            let tip = match mode {
                                InsertMode::Single => "1 click places a single fixture",
                                InsertMode::Orient => {
                                    "2 clicks: 1st fixes position, 2nd aims orientation / focus"
                                }
                                InsertMode::Line => {
                                    "2 clicks: distributes N fixtures evenly along a line / pipe"
                                }
                            };
                            if ui
                                .selectable_label(self.plan_state.insert_mode == mode, mode.label())
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.plan_state.insert_mode = mode;
                                self.plan_state.insert_anchor = None;
                            }
                        }
                        if self.plan_state.insert_mode == InsertMode::Line {
                            ui.label(crate::tr("Qty:"));
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.insert_line_count)
                                    .speed(0.2)
                                    .range(2..=32),
                            );
                        }
                        ui.separator();
                        ui.label("Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.insert_height_z)
                                .speed(0.1)
                                .range(0.0..=15.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                    }
                    PlanTool::InsertPipe => {
                        ui.label(crate::tr("Type:"));
                        for k in viz_core::PipeKind::ALL {
                            if ui
                                .selectable_label(
                                    self.plan_state.pipe_insert_kind == k,
                                    k.short_badge(),
                                )
                                .on_hover_text(k.label())
                                .clicked()
                            {
                                self.plan_state.pipe_insert_kind = k;
                                self.plan_state.pipe_insert_anchor = None;
                            }
                        }
                        ui.separator();
                        match self.plan_state.pipe_insert_kind {
                            viz_core::PipeKind::CurvedPipe | viz_core::PipeKind::CurvedTruss => {
                                for (lbl, sw) in [("360°", 360.0f32), ("180°", 180.0), ("90°", 90.0)] {
                                    if ui
                                        .selectable_label(
                                            (self.plan_state.pipe_arc_sweep_deg - sw).abs() < 0.5,
                                            lbl,
                                        )
                                        .clicked()
                                    {
                                        self.plan_state.pipe_arc_sweep_deg = sw;
                                    }
                                }
                                ui.label("R:");
                                ui.add(
                                    egui::DragValue::new(&mut self.plan_state.pipe_arc_radius)
                                        .speed(0.1)
                                        .range(0.3..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                ui.label(crate::tr("Start:"));
                                ui.add(
                                    egui::DragValue::new(&mut self.plan_state.pipe_arc_start_deg)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                            }
                            viz_core::PipeKind::Ladder | viz_core::PipeKind::Boom => {
                                ui.label("H:");
                                ui.add(
                                    egui::DragValue::new(&mut self.plan_state.pipe_ladder_height)
                                        .speed(0.1)
                                        .range(0.5..=10.0)
                                        .fixed_decimals(1)
                                        .suffix(" m"),
                                );
                                ui.label(crate::tr("Rungs:"));
                                ui.add(
                                    egui::DragValue::new(&mut self.plan_state.pipe_rung_count)
                                        .speed(0.1)
                                        .range(1..=16),
                                );
                            }
                            _ => {
                                for mode in [PipeInsertMode::Fixed, PipeInsertMode::Span] {
                                    if ui
                                        .selectable_label(
                                            self.plan_state.pipe_insert_mode == mode,
                                            mode.label(),
                                        )
                                        .clicked()
                                    {
                                        self.plan_state.pipe_insert_mode = mode;
                                        self.plan_state.pipe_insert_anchor = None;
                                    }
                                }
                                if self.plan_state.pipe_insert_mode == PipeInsertMode::Fixed {
                                    ui.label("L:");
                                    ui.add(
                                        egui::DragValue::new(&mut self.plan_state.pipe_insert_length)
                                            .speed(0.25)
                                            .range(1.0..=40.0)
                                            .fixed_decimals(1)
                                            .suffix(" m"),
                                    );
                                    ui.label(crate::tr("Ang:"));
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.plan_state.pipe_insert_angle_deg,
                                        )
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                    );
                                    if ui
                                        .selectable_label(
                                            self.plan_state.pipe_insert_angle_deg.abs() < 0.5,
                                            "0°",
                                        )
                                        .clicked()
                                    {
                                        self.plan_state.pipe_insert_angle_deg = 0.0;
                                    }
                                    if ui
                                        .selectable_label(
                                            (self.plan_state.pipe_insert_angle_deg.abs() - 90.0)
                                                .abs()
                                                < 0.5,
                                            "90°",
                                        )
                                        .clicked()
                                    {
                                        self.plan_state.pipe_insert_angle_deg = 90.0;
                                    }
                                }
                            }
                        }
                        if matches!(
                            self.plan_state.pipe_insert_kind,
                            viz_core::PipeKind::TrussBox
                                | viz_core::PipeKind::TrussTri
                                | viz_core::PipeKind::TrussFlat
                                | viz_core::PipeKind::CurvedTruss
                        ) {
                            ui.separator();
                            for (lbl, w) in [("290", 0.29f32), ("300", 0.30), ("400", 0.40)] {
                                if ui
                                    .selectable_label(
                                        (self.plan_state.pipe_truss_width - w).abs() < 0.01,
                                        lbl,
                                    )
                                    .clicked()
                                {
                                    self.plan_state.pipe_truss_width = w;
                                }
                            }
                        }
                        ui.separator();
                        let is_blk = self.plan_state.pipe_color == "#1c1d22";
                        if ui.selectable_label(!is_blk, crate::tr("Alu")).clicked() {
                            self.plan_state.pipe_color.clear();
                        }
                        if ui.selectable_label(is_blk, crate::tr("Black")).clicked() {
                            self.plan_state.pipe_color = "#1c1d22".to_string();
                        }
                        ui.separator();
                        ui.label("Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.insert_height_z)
                                .speed(0.1)
                                .range(0.0..=25.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                    }
                    PlanTool::InsertDrapery => {
                        ui.label(crate::tr("Type:"));
                        for kind in [
                            viz_core::DraperyKind::Leg,
                            viz_core::DraperyKind::Border,
                            viz_core::DraperyKind::Curtain,
                            viz_core::DraperyKind::Cyc,
                            viz_core::DraperyKind::Scrim,
                        ] {
                            if ui
                                .selectable_label(
                                    self.plan_state.drapery_insert_kind == kind,
                                    kind.label(),
                                )
                                .clicked()
                            {
                                self.plan_state.apply_drapery_preset(kind);
                            }
                        }
                        ui.separator();
                        for mode in [PipeInsertMode::Fixed, PipeInsertMode::Span] {
                            if ui
                                .selectable_label(
                                    self.plan_state.drapery_insert_mode == mode,
                                    mode.label(),
                                )
                                .clicked()
                            {
                                self.plan_state.drapery_insert_mode = mode;
                                self.plan_state.drapery_insert_anchor = None;
                            }
                        }
                        if self.plan_state.drapery_insert_mode == PipeInsertMode::Fixed {
                            ui.label("L:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.drapery_insert_length)
                                    .speed(0.25)
                                    .range(0.5..=40.0)
                                    .fixed_decimals(1)
                                    .suffix(" m"),
                            );
                            ui.label(crate::tr("Ang:"));
                            ui.add(
                                egui::DragValue::new(
                                    &mut self.plan_state.drapery_insert_angle_deg,
                                )
                                .speed(1.0)
                                .range(-180.0..=180.0)
                                .fixed_decimals(0)
                                .suffix("°"),
                            );
                        }
                        ui.separator();
                        ui.label(crate::tr("Trim Z:"));
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.drapery_insert_z_top)
                                .speed(0.1)
                                .range(0.5..=25.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.label(crate::tr("Drop:"));
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.drapery_insert_height)
                                .speed(0.1)
                                .range(0.2..=25.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.checkbox(&mut self.plan_state.drapery_insert_pleated, crate::tr("Pleated"));
                        if self.plan_state.drapery_insert_kind == viz_core::DraperyKind::Leg {
                            ui.checkbox(
                                &mut self.plan_state.drapery_insert_mirror_pair,
                                "Mirror Pair",
                            )
                            .on_hover_text(crate::tr("Place symmetric SL & SR leg pair around X = 0"));
                        }
                        ui.separator();
                        if ui
                            .button("Black Box…")
                            .on_hover_text(crate::tr("Generate a complete legs + borders + backdrop/cyc masking kit"))
                            .clicked()
                        {
                            self.black_box.open = true;
                        }
                    }
                    PlanTool::Number => {
                        ui.label(crate::tr("Next Ch:"));
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.number_next)
                                .speed(1)
                                .range(1..=9999),
                        );
                        ui.label(crate::tr("Step:"));
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.number_step)
                                .speed(1)
                                .range(1..=100),
                        );
                        ui.checkbox(&mut self.plan_state.number_skip_occupied, crate::tr("Skip used"));
                    }
                    PlanTool::Focus => {
                        ui.label(crate::tr("Mode:"));
                        for mode in [FocusMode::Point, FocusMode::Parallel, FocusMode::Spread] {
                            let tip = match mode {
                                FocusMode::Point => {
                                    "Click/drag: all selected fixtures converge on one point"
                                }
                                FocusMode::Parallel => {
                                    "Click/drag: selected fixtures stay parallel (ideal for a pipe)"
                                }
                                FocusMode::Spread => {
                                    "2 clicks (start -> end): spread focus points evenly along a line"
                                }
                            };
                            if ui
                                .selectable_label(self.plan_state.focus_mode == mode, mode.label())
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.plan_state.focus_mode = mode;
                                self.plan_state.focus_spread_anchor = None;
                            }
                        }
                        ui.separator();
                        ui.label(crate::tr("Focus Z:"));
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.focus_height_z)
                                .speed(0.05)
                                .range(0.0..=6.0)
                                .suffix(" m"),
                        );
                        if ui.button(crate::tr("Floor")).clicked() {
                            self.plan_state.focus_height_z = 0.0;
                        }
                        if ui.button(crate::tr("Face")).clicked() {
                            self.plan_state.focus_height_z = 1.6;
                        }
                        ui.separator();
                        if ui
                            .selectable_label(
                                self.plan_state.focus_create_mode,
                                "+ New Focus Point",
                            )
                            .on_hover_text(
                                "Click on the 2D plan to place a named Focus Point at Focus Z",
                            )
                            .clicked()
                        {
                            self.plan_state.focus_create_mode = !self.plan_state.focus_create_mode;
                            self.plan_state.focus_spread_anchor = None;
                        }
                        if !self.selection.fixtures.is_empty() {
                            ui.separator();
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} sel",
                                    self.selection.fixtures.len()
                                ))
                                .small()
                                .weak(),
                            );
                        }
                    }
                    PlanTool::InsertStageDeck => {
                        ui.label(crate::tr("Type:"));
                        for k in [
                            StageDeckInsertKind::Deck,
                            StageDeckInsertKind::Stairs,
                            StageDeckInsertKind::Ramp,
                        ] {
                            if ui
                                .selectable_label(self.plan_state.deck_kind == k, k.label())
                                .clicked()
                            {
                                self.plan_state.deck_kind = k;
                                self.plan_state.deck_size = match k {
                                    StageDeckInsertKind::Deck => [2.0, 1.0, 0.40],
                                    StageDeckInsertKind::Stairs => [1.2, 2.0, 1.0],
                                    StageDeckInsertKind::Ramp => [1.5, 3.0, 1.0],
                                };
                            }
                        }
                        if self.plan_state.deck_kind == StageDeckInsertKind::Deck {
                            ui.separator();
                            for (lbl, sz) in [
                                ("2×1", [2.0f32, 1.0]),
                                ("2×2", [2.0, 2.0]),
                                ("1×1", [1.0, 1.0]),
                            ] {
                                let act = (self.plan_state.deck_size[0] - sz[0]).abs() < 0.05
                                    && (self.plan_state.deck_size[1] - sz[1]).abs() < 0.05;
                                if ui.selectable_label(act, lbl).clicked() {
                                    self.plan_state.deck_size[0] = sz[0];
                                    self.plan_state.deck_size[1] = sz[1];
                                }
                            }
                        }
                        ui.separator();
                        ui.label("W:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.deck_size[0])
                                .speed(0.1)
                                .range(0.3..=12.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        ui.label("D:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.deck_size[1])
                                .speed(0.1)
                                .range(0.3..=12.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        ui.label("H:");
                        for h_val in [0.20_f32, 0.40, 0.60, 0.80, 1.00] {
                            let act = (self.plan_state.deck_size[2] - h_val).abs() < 0.02;
                            if ui.selectable_label(act, format!("{h_val:.1}")).clicked() {
                                self.plan_state.deck_size[2] = h_val;
                            }
                        }
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.deck_size[2])
                                .speed(0.05)
                                .range(0.05..=4.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        ui.separator();
                        if ui
                            .selectable_label(self.plan_state.deck_angle_deg.abs() < 0.5, "0°")
                            .clicked()
                        {
                            self.plan_state.deck_angle_deg = 0.0;
                        }
                        if ui
                            .selectable_label(
                                (self.plan_state.deck_angle_deg - 90.0).abs() < 0.5,
                                "90°",
                            )
                            .clicked()
                        {
                            self.plan_state.deck_angle_deg = 90.0;
                        }
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.deck_angle_deg)
                                .speed(1.0)
                                .range(-180.0..=180.0)
                                .fixed_decimals(0)
                                .suffix("°"),
                        );
                        if self.plan_state.deck_kind == StageDeckInsertKind::Deck {
                            ui.checkbox(&mut self.plan_state.deck_skirt, crate::tr("Skirt"));
                            ui.separator();
                            ui.label(crate::tr("Grid:"));
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.deck_grid_nx)
                                    .speed(0.1)
                                    .range(1..=8),
                            );
                            ui.label("×");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.deck_grid_ny)
                                    .speed(0.1)
                                    .range(1..=8),
                            );
                        }
                    }
                    PlanTool::InsertScenery => {
                        ui.label(crate::tr("Type:"));
                        for (idx, k) in SceneryInsertKind::ALL.into_iter().enumerate() {
                            if idx == 6 {
                                ui.separator();
                            }
                            if ui
                                .selectable_label(self.plan_state.scenery_kind == k, k.label())
                                .clicked()
                            {
                                self.plan_state.scenery_kind = k;
                                self.plan_state.scenery_size = k.default_size();
                                self.plan_state.scenery_color = k.default_color();
                                self.plan_state.scenery_anchor = None;
                            }
                        }
                        if self.plan_state.scenery_kind.supports_two_point() {
                            ui.separator();
                            for m in [SceneryInsertMode::Click, SceneryInsertMode::TwoPoint] {
                                if ui
                                    .selectable_label(self.plan_state.scenery_mode == m, m.label())
                                    .clicked()
                                {
                                    self.plan_state.scenery_mode = m;
                                    self.plan_state.scenery_anchor = None;
                                }
                            }
                        }
                        ui.separator();
                        ui.label(if self.plan_state.scenery_kind.is_round() {
                            "Ø:"
                        } else {
                            "W:"
                        });
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.scenery_size[0])
                                .speed(0.05)
                                .range(0.05..=30.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        if self.plan_state.scenery_kind.is_round() {
                            self.plan_state.scenery_size[1] = self.plan_state.scenery_size[0];
                        } else {
                            ui.label("D:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.scenery_size[1])
                                    .speed(0.05)
                                    .range(0.05..=30.0)
                                    .fixed_decimals(2)
                                    .suffix("m"),
                            );
                        }
                        ui.label("H:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.scenery_size[2])
                                .speed(0.05)
                                .range(0.02..=20.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        ui.label("Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.scenery_z)
                                .speed(0.05)
                                .range(0.0..=15.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        if ui.button(crate::tr("Rot +90°")).clicked() {
                            self.plan_state.scenery_yaw_deg =
                                (self.plan_state.scenery_yaw_deg + 90.0).rem_euclid(360.0);
                            if self.plan_state.scenery_yaw_deg > 180.0 {
                                self.plan_state.scenery_yaw_deg -= 360.0;
                            }
                        }
                        ui.separator();
                        for (lbl, col) in [
                            ("Grey", [0.68_f32, 0.68, 0.70]),
                            ("Black", [0.15, 0.16, 0.18]),
                            ("Wood", [0.52, 0.40, 0.28]),
                            ("White", [0.88, 0.88, 0.86]),
                        ] {
                            let act = (self.plan_state.scenery_color[0] - col[0]).abs() < 0.05
                                && (self.plan_state.scenery_color[1] - col[1]).abs() < 0.05;
                            if ui.selectable_label(act, lbl).clicked() {
                                self.plan_state.scenery_color = col;
                            }
                        }
                    }
                    PlanTool::InsertAV => {
                        ui.label(crate::tr("A/V:"));
                        for k in AvInsertKind::ALL {
                            if ui
                                .selectable_label(self.plan_state.av_kind == k, k.label())
                                .clicked()
                            {
                                self.plan_state.av_kind = k;
                                self.plan_state.av_size = k.default_size();
                                self.plan_state.av_z = k.default_z();
                                self.plan_state.av_anchor = None;
                            }
                        }
                        if self.plan_state.av_kind.supports_two_point() {
                            ui.separator();
                            for m in [SceneryInsertMode::Click, SceneryInsertMode::TwoPoint] {
                                if ui
                                    .selectable_label(self.plan_state.av_mode == m, m.label())
                                    .clicked()
                                {
                                    self.plan_state.av_mode = m;
                                    self.plan_state.av_anchor = None;
                                }
                            }
                            ui.separator();
                            for (lbl, w_v, h_v) in [
                                ("4×2.5", 4.0f32, 2.5f32),
                                ("6×3.5", 6.0, 3.5),
                                ("8×4.5", 8.0, 4.5),
                            ] {
                                let act = (self.plan_state.av_size[0] - w_v).abs() < 0.05
                                    && (self.plan_state.av_size[2] - h_v).abs() < 0.05;
                                if ui.selectable_label(act, lbl).clicked() {
                                    self.plan_state.av_size[0] = w_v;
                                    self.plan_state.av_size[2] = h_v;
                                }
                            }
                        }
                        ui.separator();
                        if self.plan_state.av_kind == AvInsertKind::LineArray {
                            ui.label(crate::tr("Boxes:"));
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.av_boxes)
                                    .speed(0.1)
                                    .range(2..=24),
                            );
                        } else {
                            ui.label("W:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.av_size[0])
                                    .speed(0.05)
                                    .range(0.2..=24.0)
                                    .fixed_decimals(2)
                                    .suffix("m"),
                            );
                            ui.label("H:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.av_size[2])
                                    .speed(0.05)
                                    .range(0.1..=12.0)
                                    .fixed_decimals(2)
                                    .suffix("m"),
                            );
                        }
                        ui.label("Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.av_z)
                                .speed(0.05)
                                .range(0.0..=15.0)
                                .fixed_decimals(2)
                                .suffix("m"),
                        );
                        if ui.button(crate::tr("Rot +90°")).clicked() {
                            self.plan_state.av_yaw_deg =
                                (self.plan_state.av_yaw_deg + 90.0).rem_euclid(360.0);
                            if self.plan_state.av_yaw_deg > 180.0 {
                                self.plan_state.av_yaw_deg -= 360.0;
                            }
                        }
                        if self.plan_state.av_kind.supports_mirror() {
                            ui.checkbox(&mut self.plan_state.av_mirror_pair, crate::tr("Mirror Pair"));
                        }
                    }
                    PlanTool::Annotate => {
                        use viz_core::AnnotationKind;
                        for (idx, kind) in AnnotationKind::ALL.into_iter().enumerate() {
                            if idx == 7 || idx == 10 {
                                ui.separator();
                            }
                            if ui
                                .selectable_label(
                                    self.plan_state.annotate_kind == kind,
                                    kind.short_label(),
                                )
                                .on_hover_text(format!("{} (U: cycle)", kind.full_label()))
                                .clicked()
                            {
                                self.plan_state.annotate_kind = kind;
                                self.plan_state.annotate_points.clear();
                            }
                        }
                        ui.separator();
                        let k = self.plan_state.annotate_kind;
                        if k.uses_offset() {
                            ui.label(crate::tr("Offset:"));
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.annotate_offset)
                                    .speed(0.05)
                                    .range(-10.0..=10.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if ui
                                .small_button("Flip")
                                .on_hover_text(crate::tr("Flip dimension offset side (O)"))
                                .clicked()
                            {
                                self.plan_state.annotate_offset = -self.plan_state.annotate_offset;
                            }
                        } else if k == AnnotationKind::DimRadial {
                            ui.checkbox(&mut self.plan_state.annotate_diameter, crate::tr("Ø Diameter"))
                                .on_hover_text(crate::tr("Toggle Radius (R) vs Diameter (Ø) (O)"));
                        } else if k == AnnotationKind::DimElevation
                            && self.plan_settings.projection == PlanProjection::Top
                        {
                            ui.label("Z:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.annotate_elevation_z)
                                    .speed(0.1)
                                    .range(-10.0..=30.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                        }
                        if matches!(
                            k,
                            AnnotationKind::CenterLine
                                | AnnotationKind::PlasterLine
                                | AnnotationKind::RefMarker
                                | AnnotationKind::Callout
                                | AnnotationKind::Note
                        ) {
                            ui.label(crate::tr("Text:"));
                            let hint = match k {
                                AnnotationKind::CenterLine => "CL",
                                AnnotationKind::PlasterLine => "PL",
                                AnnotationKind::RefMarker => "A-A",
                                _ => "Note…",
                            };
                            ui.add(
                                egui::TextEdit::singleline(&mut self.plan_state.annotate_text)
                                    .hint_text(hint)
                                    .desired_width(110.0),
                            );
                        }
                    }
                    _ => {}
                });
            }
        }
    }

    fn layer_options_menu_contents(&mut self, ui: &mut egui::Ui) {
        for opt in [
            viz_core::LayerOptions::ShowSnapModifyOthers,
            viz_core::LayerOptions::ShowSnapOthers,
            viz_core::LayerOptions::GraySnapOthers,
            viz_core::LayerOptions::ActiveOnly,
        ] {
            ui.selectable_value(
                &mut self.plan_settings.layer_options,
                opt,
                crate::tr(opt.label()),
            );
        }
    }

    fn active_layer_bar(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        let layers = patch.effective_layers();
        let active = layers
            .iter()
            .find(|l| l.id == self.plan_settings.active_layer)
            .or_else(|| layers.first());
        let active_label = if let Some(l) = active {
            let mut prefix = String::new();
            if l.visibility == viz_core::LayerVisibility::Hidden {
                prefix.push_str("· ");
            } else if l.visibility == viz_core::LayerVisibility::Gray {
                prefix.push_str("◐ ");
            }
            if l.locked {
                prefix.push_str("🔒 ");
            }
            format!("{prefix}{}", l.name)
        } else {
            self.plan_settings.active_layer.clone()
        };

        let restrictive_badge = match self.plan_settings.layer_options {
            viz_core::LayerOptions::ActiveOnly => Some("Active Only"),
            viz_core::LayerOptions::GraySnapOthers => Some("Gray/Snap"),
            viz_core::LayerOptions::ShowSnapOthers => Some("Show/Snap"),
            viz_core::LayerOptions::ShowSnapModifyOthers => None,
        };
        let btn_text = if let Some(badge) = restrictive_badge {
            egui::RichText::new(format!("{active_label} · {} ▾", crate::tr(badge)))
                .color(egui::Color32::from_rgb(245, 180, 65))
        } else {
            egui::RichText::new(format!("{} {active_label} ▾", crate::tr("Layer:")))
        };

        egui::containers::menu::MenuButton::new(btn_text)
            .config(
                egui::containers::menu::MenuConfig::new()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
            )
            .ui(ui, |ui| {
                ui.set_min_width(220.0);
                let mut layer_to_upsert: Option<viz_core::PlanLayer> = None;
                for l in layers.iter().rev() {
                    let is_act = self.plan_settings.active_layer == l.id;
                    let prefix = if is_act { "✓ " } else { "  " };
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(is_act, format!("{prefix}{}", l.name))
                            .clicked()
                        {
                            self.plan_settings.active_layer.clone_from(&l.id);
                            if let Some(dz) = l.default_z {
                                self.plan_state.insert_height_z = dz;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let lock_col = if l.locked {
                                egui::Color32::from_rgb(235, 130, 80)
                            } else {
                                egui::Color32::from_gray(115)
                            };
                            if ui
                                .small_button(egui::RichText::new("L").monospace().color(lock_col))
                                .on_hover_text(crate::tr("Lock / Unlock layer"))
                                .clicked()
                            {
                                let mut updated = l.clone();
                                updated.locked = !updated.locked;
                                layer_to_upsert = Some(updated);
                            }

                            let vis_col = match l.visibility {
                                viz_core::LayerVisibility::Visible => {
                                    egui::Color32::from_rgb(100, 210, 130)
                                }
                                viz_core::LayerVisibility::Gray => {
                                    egui::Color32::from_rgb(235, 185, 80)
                                }
                                viz_core::LayerVisibility::Hidden => {
                                    egui::Color32::from_rgb(150, 85, 85)
                                }
                            };
                            if ui
                                .small_button(
                                    egui::RichText::new(l.visibility.short_label())
                                        .monospace()
                                        .color(vis_col),
                                )
                                .on_hover_text(crate::tr(
                                    "Cycle visibility: Visible (V) → Gray (G) → Hidden (H)",
                                ))
                                .clicked()
                            {
                                let mut updated = l.clone();
                                updated.visibility = updated.visibility.cycle();
                                layer_to_upsert = Some(updated);
                            }
                        });
                    });
                }
                if let Some(updated) = layer_to_upsert {
                    self.upsert_layer(updated);
                }

                ui.separator();
                ui.label(
                    egui::RichText::new(crate::tr("Other Layers"))
                        .small()
                        .weak(),
                );
                self.layer_options_menu_contents(ui);

                ui.separator();
                if ui.button(crate::tr("Manage Layers…")).clicked() {
                    self.show_nav_panel = true;
                    self.nav.tab = NavTab::Layers;
                    ui.close();
                }
            });
    }

    fn add_scene_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(crate::tr("+ Add Scene ▾"), |ui| {
            ui.label(egui::RichText::new(crate::tr("Stage")).small().weak());
            if ui.button(crate::tr("Stage Deck (2×1×0.4 m)")).clicked() {
                self.send_scene_object_create(
                    "Stage Deck",
                    "riser",
                    "stage_deck",
                    [2.0, 1.0, 0.40],
                    [0.45, 0.45, 0.48],
                );
                ui.close();
            }
            ui.separator();
            ui.label(egui::RichText::new(crate::tr("Primitives")).small().weak());
            if ui.button(crate::tr("Box (2×2×1 m)")).clicked() {
                self.send_scene_object_create(
                    "Box",
                    "primitive",
                    "box",
                    [2.0, 2.0, 1.0],
                    [0.68, 0.68, 0.70],
                );
                ui.close();
            }
            if ui.button(crate::tr("Wall (4×0.15×3.5 m)")).clicked() {
                self.send_scene_object_create(
                    "Wall",
                    "architecture",
                    "wall",
                    [4.0, 0.15, 3.5],
                    [0.78, 0.77, 0.74],
                );
                ui.close();
            }
            if ui.button(crate::tr("Cylinder (Ø1×2 m)")).clicked() {
                self.send_scene_object_create(
                    "Cylinder",
                    "primitive",
                    "cylinder",
                    [1.0, 1.0, 2.0],
                    [0.68, 0.68, 0.70],
                );
                ui.close();
            }
            if ui.button(crate::tr("Cone (Ø1.2×2 m)")).clicked() {
                self.send_scene_object_create(
                    "Cone",
                    "primitive",
                    "cone",
                    [1.2, 1.2, 2.0],
                    [0.68, 0.68, 0.70],
                );
                ui.close();
            }
            if ui.button(crate::tr("Sphere (Ø1 m)")).clicked() {
                self.send_scene_object_create(
                    "Sphere",
                    "primitive",
                    "sphere",
                    [1.0, 1.0, 1.0],
                    [0.68, 0.68, 0.70],
                );
                ui.close();
            }
            if ui.button(crate::tr("Plane (4×4 m)")).clicked() {
                self.send_scene_object_create(
                    "Plane",
                    "primitive",
                    "plane",
                    [4.0, 4.0, 0.05],
                    [0.55, 0.55, 0.58],
                );
                ui.close();
            }
            if ui.button(crate::tr("Stairs (1.5×2×1 m)")).clicked() {
                self.send_scene_object_create(
                    "Stairs",
                    "architecture",
                    "stairs",
                    [1.5, 2.0, 1.0],
                    [0.62, 0.60, 0.58],
                );
                ui.close();
            }
            if ui.button(crate::tr("Ramp (2×3×1 m)")).clicked() {
                self.send_scene_object_create(
                    "Ramp",
                    "architecture",
                    "ramp",
                    [2.0, 3.0, 1.0],
                    [0.62, 0.60, 0.58],
                );
                ui.close();
            }
            ui.separator();
            ui.label(
                egui::RichText::new(crate::tr("Audio / Video"))
                    .small()
                    .weak(),
            );
            if ui.button(crate::tr("LED Wall (6×3.5 m)")).clicked() {
                self.send_scene_object_create(
                    "LED Wall",
                    "video",
                    "led_wall",
                    [6.0, 0.15, 3.5],
                    [0.12, 0.13, 0.16],
                );
                ui.close();
            }
            if ui.button(crate::tr("Video Screen (4×2.25 m)")).clicked() {
                self.send_scene_object_create(
                    "Video Screen",
                    "video",
                    "video_screen",
                    [4.0, 0.12, 2.25],
                    [0.82, 0.84, 0.86],
                );
                ui.close();
            }
            if ui.button(crate::tr("Line Array (1.1×2.8 m)")).clicked() {
                self.send_scene_object_create(
                    "Line Array",
                    "audio",
                    "line_array",
                    [1.1, 0.65, 2.8],
                    [0.14, 0.15, 0.17],
                );
                ui.close();
            }
            if ui.button(crate::tr("Speaker (0.6×0.55×0.9 m)")).clicked() {
                self.send_scene_object_create(
                    "Speaker",
                    "audio",
                    "speaker",
                    [0.6, 0.55, 0.9],
                    [0.14, 0.15, 0.17],
                );
                ui.close();
            }
            if ui
                .button(crate::tr("Stage Wedge (0.55×0.45×0.35 m)"))
                .clicked()
            {
                self.send_scene_object_create(
                    "Stage Wedge",
                    "audio",
                    "monitor",
                    [0.55, 0.45, 0.35],
                    [0.14, 0.15, 0.17],
                );
                ui.close();
            }
            ui.separator();
            ui.label(
                egui::RichText::new(crate::tr("People & Furniture"))
                    .small()
                    .weak(),
            );
            if ui.button(crate::tr("Standing Person")).clicked() {
                self.send_scene_object_create(
                    "Person",
                    "person",
                    "person_standing",
                    [0.5, 0.35, 1.75],
                    [0.76, 0.70, 0.65],
                );
                ui.close();
            }
            if ui.button(crate::tr("Seated Person")).clicked() {
                self.send_scene_object_create(
                    "Seated Person",
                    "person",
                    "person_seated",
                    [0.5, 0.6, 1.25],
                    [0.76, 0.70, 0.65],
                );
                ui.close();
            }
            if ui.button(crate::tr("Chair")).clicked() {
                self.send_scene_object_create(
                    "Chair",
                    "prop",
                    "chair",
                    [0.5, 0.5, 0.9],
                    [0.48, 0.38, 0.30],
                );
                ui.close();
            }
            if ui.button(crate::tr("Table")).clicked() {
                self.send_scene_object_create(
                    "Table",
                    "prop",
                    "table",
                    [1.6, 0.8, 0.75],
                    [0.52, 0.42, 0.32],
                );
                ui.close();
            }
            ui.separator();
            if ui
                .button(crate::tr("Import 3D Model (.glb/.obj/.3ds)…"))
                .clicked()
            {
                self.open_scene_model_picker();
                ui.close();
            }
        });
    }
}
