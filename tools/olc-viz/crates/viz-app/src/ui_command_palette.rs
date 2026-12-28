//! Global Ctrl+K Command Palette for quick access to views, tools, and dialogs.

use super::*;

#[derive(Debug, Clone, Default)]
pub(crate) struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub focus_input: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaletteCmd {
    View3D,
    ViewPlan2D,
    ViewSplit,
    ViewQuad,
    ViewDmxGrid,
    FitPlan,
    TogglePaperTheme,
    ToggleNavPanel,
    ToggleOipPanel,
    CamIso,
    CamFront,
    CamTop,
    CamSide,
    ToggleFocus3D,
    ToolSelect,
    ToolInsert,
    ToolFocus,
    ToolNumber,
    ToolRuler,
    ToolAnnotate,
    ToolPipe,
    ToolDrapery,
    ToolDeck,
    ToolScenery,
    ToolAv,
    ImportUnderlay,
    SavedDwgMappings,
    ExportPlot,
    GelSwatchbook,
    GelCutList,
    BlackBoxGenerator,
    Undo,
    Redo,
    ClearSelection,
}

pub(crate) struct PaletteEntry {
    pub cmd: PaletteCmd,
    pub category: &'static str,
    pub title: &'static str,
    pub shortcut: &'static str,
    pub keywords: &'static str,
}

const PALETTE_ENTRIES: &[PaletteEntry] = &[
    PaletteEntry {
        cmd: PaletteCmd::View3D,
        category: "View",
        title: "Switch to Stage 3D",
        shortcut: "",
        keywords: "3d stage visualizer",
    },
    PaletteEntry {
        cmd: PaletteCmd::ViewPlan2D,
        category: "View",
        title: "Switch to Plan 2D",
        shortcut: "",
        keywords: "2d plot cad drafting",
    },
    PaletteEntry {
        cmd: PaletteCmd::ViewSplit,
        category: "View",
        title: "Switch to Split View (2D | 3D)",
        shortcut: "",
        keywords: "split dual side",
    },
    PaletteEntry {
        cmd: PaletteCmd::ViewQuad,
        category: "View",
        title: "Switch to Quad View (Top / Front / Side / 3D)",
        shortcut: "",
        keywords: "quad 4 view top front side 3d",
    },
    PaletteEntry {
        cmd: PaletteCmd::ViewDmxGrid,
        category: "View",
        title: "Switch to DMX Grid",
        shortcut: "",
        keywords: "dmx levels monitor",
    },
    PaletteEntry {
        cmd: PaletteCmd::FitPlan,
        category: "View",
        title: "Fit 2D View to Stage & Fixtures",
        shortcut: "",
        keywords: "zoom frame fit",
    },
    PaletteEntry {
        cmd: PaletteCmd::TogglePaperTheme,
        category: "View",
        title: "Toggle Paper / Dark 2D Theme",
        shortcut: "",
        keywords: "paper dark sheet theme",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToggleNavPanel,
        category: "View",
        title: "Toggle Navigation Panel",
        shortcut: "",
        keywords: "nav sidebar left",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToggleOipPanel,
        category: "View",
        title: "Toggle Object Info Palette (OIP)",
        shortcut: "",
        keywords: "oip inspector right sidebar",
    },
    PaletteEntry {
        cmd: PaletteCmd::CamIso,
        category: "Camera",
        title: "3D Camera: Isometric",
        shortcut: "",
        keywords: "camera iso orbit",
    },
    PaletteEntry {
        cmd: PaletteCmd::CamFront,
        category: "Camera",
        title: "3D Camera: Front",
        shortcut: "",
        keywords: "camera front",
    },
    PaletteEntry {
        cmd: PaletteCmd::CamTop,
        category: "Camera",
        title: "3D Camera: Top",
        shortcut: "",
        keywords: "camera top",
    },
    PaletteEntry {
        cmd: PaletteCmd::CamSide,
        category: "Camera",
        title: "3D Camera: Side",
        shortcut: "",
        keywords: "camera side",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToggleFocus3D,
        category: "Tools",
        title: "Toggle Focus 3D Mode",
        shortcut: "",
        keywords: "focus 3d aim",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolSelect,
        category: "Tool",
        title: "Select / Move",
        shortcut: "V",
        keywords: "select move pointer",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolInsert,
        category: "Tool",
        title: "Insert Fixture",
        shortcut: "I",
        keywords: "insert fixture add lamp",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolFocus,
        category: "Tool",
        title: "Focus Tool",
        shortcut: "F",
        keywords: "focus aim target",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolNumber,
        category: "Tool",
        title: "Auto-Number Fixtures",
        shortcut: "N",
        keywords: "number channel sequence",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolRuler,
        category: "Tool",
        title: "Measure / Ruler",
        shortcut: "M",
        keywords: "measure ruler distance",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolAnnotate,
        category: "Tool",
        title: "Annotate / Dimension",
        shortcut: "T",
        keywords: "annotate dimension note text",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolPipe,
        category: "Insert",
        title: "Insert Pipe / Truss",
        shortcut: "P",
        keywords: "pipe truss rigging bar",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolDrapery,
        category: "Insert",
        title: "Insert Drapery",
        shortcut: "D",
        keywords: "drapery curtain leg border cyc",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolDeck,
        category: "Insert",
        title: "Insert Stage Deck / Stairs",
        shortcut: "K",
        keywords: "deck stage platform stairs ramp",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolScenery,
        category: "Insert",
        title: "Insert Scenery",
        shortcut: "B",
        keywords: "scenery wall box prop",
    },
    PaletteEntry {
        cmd: PaletteCmd::ToolAv,
        category: "Insert",
        title: "Insert AV Screen / Speaker",
        shortcut: "A",
        keywords: "av screen speaker audio video",
    },
    PaletteEntry {
        cmd: PaletteCmd::ImportUnderlay,
        category: "File",
        title: "Import Underlay / DWG / PDF…",
        shortcut: "",
        keywords: "import dwg dxf pdf underlay floorplan",
    },
    PaletteEntry {
        cmd: PaletteCmd::SavedDwgMappings,
        category: "File",
        title: "Saved DWG Mappings…",
        shortcut: "",
        keywords: "dwg mappings rules",
    },
    PaletteEntry {
        cmd: PaletteCmd::ExportPlot,
        category: "File",
        title: "Export PDF / SVG Plot…",
        shortcut: "",
        keywords: "export pdf svg print plot",
    },
    PaletteEntry {
        cmd: PaletteCmd::GelSwatchbook,
        category: "Tools",
        title: "Open Gel Swatchbook…",
        shortcut: "",
        keywords: "gel color lee rosco swatchbook",
    },
    PaletteEntry {
        cmd: PaletteCmd::GelCutList,
        category: "File",
        title: "Open Gel Cut List…",
        shortcut: "",
        keywords: "gel cut list summary",
    },
    PaletteEntry {
        cmd: PaletteCmd::BlackBoxGenerator,
        category: "Insert",
        title: "Black Box Masking Generator…",
        shortcut: "",
        keywords: "black box masking drapery legs",
    },
    PaletteEntry {
        cmd: PaletteCmd::Undo,
        category: "Edit",
        title: "Undo",
        shortcut: "Ctrl+Z",
        keywords: "undo revert",
    },
    PaletteEntry {
        cmd: PaletteCmd::Redo,
        category: "Edit",
        title: "Redo",
        shortcut: "Ctrl+Shift+Z",
        keywords: "redo",
    },
    PaletteEntry {
        cmd: PaletteCmd::ClearSelection,
        category: "Edit",
        title: "Clear Selection",
        shortcut: "Esc",
        keywords: "clear deselect",
    },
];

/// Filter palette entries by multi-word case-insensitive substring matching (EN + active locale).
pub(crate) fn filter_palette_entries(query: &str) -> Vec<&'static PaletteEntry> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    if terms.is_empty() {
        return PALETTE_ENTRIES.iter().collect();
    }
    PALETTE_ENTRIES
        .iter()
        .filter(|entry| {
            let hay = format!(
                "{} {} {} {} {}",
                entry.category.to_ascii_lowercase(),
                entry.title.to_ascii_lowercase(),
                entry.keywords.to_ascii_lowercase(),
                tr(entry.category).to_lowercase(),
                tr(entry.title).to_lowercase(),
            );
            terms.iter().all(|t| hay.contains(t.as_str()))
        })
        .collect()
}

impl VizApp {
    pub(crate) fn handle_command_palette_shortcut(&mut self, ctx: &egui::Context) {
        let triggered = ctx.input(|i| {
            i.modifiers.command && !i.modifiers.alt && i.key_pressed(egui::Key::K)
        });
        if triggered {
            self.command_palette.open = !self.command_palette.open;
            if self.command_palette.open {
                self.command_palette.query.clear();
                self.command_palette.selected_idx = 0;
                self.command_palette.focus_input = true;
            }
        }
    }

    pub(crate) fn command_palette_dialog(&mut self, ctx: &egui::Context) {
        if !self.command_palette.open {
            return;
        }

        let entries = filter_palette_entries(&self.command_palette.query);
        if !entries.is_empty() && self.command_palette.selected_idx >= entries.len() {
            self.command_palette.selected_idx = entries.len() - 1;
        }

        let (esc, up, down, enter) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
            )
        });

        if esc {
            self.command_palette.open = false;
            return;
        }
        if up && !entries.is_empty() {
            self.command_palette.selected_idx = if self.command_palette.selected_idx == 0 {
                entries.len() - 1
            } else {
                self.command_palette.selected_idx - 1
            };
        }
        if down && !entries.is_empty() {
            self.command_palette.selected_idx =
                (self.command_palette.selected_idx + 1) % entries.len();
        }
        if enter {
            if let Some(entry) = entries.get(self.command_palette.selected_idx) {
                let cmd = entry.cmd;
                self.command_palette.open = false;
                self.execute_palette_cmd(cmd);
                return;
            }
        }

        let mut scroll_to_selected = (up || down) && !entries.is_empty();
        let mut chosen: Option<PaletteCmd> = None;
        egui::Window::new("Command Palette")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .default_width(440.0)
            .min_width(440.0)
            .max_width(440.0)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 68.0))
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(theme::DARK.bg_window)
                    .stroke(egui::Stroke::new(1.0, theme::DARK.accent)),
            )
            .show(ctx, |ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.command_palette.query)
                        .hint_text(tr(
                            "Type a command… (↑↓ navigate, Enter run, Esc close)",
                        ))
                        .desired_width(f32::INFINITY),
                );
                if self.command_palette.focus_input {
                    resp.request_focus();
                    self.command_palette.focus_input = false;
                    scroll_to_selected = true;
                }
                if resp.changed() {
                    self.command_palette.selected_idx = 0;
                    scroll_to_selected = true;
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if entries.is_empty() {
                            ui.label(
                                egui::RichText::new(tr("No matching commands"))
                                    .italics()
                                    .weak(),
                            );
                            return;
                        }
                        for (idx, entry) in entries.iter().enumerate() {
                            let selected = idx == self.command_palette.selected_idx;
                            let row_fill = if selected {
                                theme::DARK.accent_fill
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let frame = egui::Frame::NONE
                                .fill(row_fill)
                                .corner_radius(egui::CornerRadius::same(3))
                                .inner_margin(egui::Margin::symmetric(6, 4));
                            let inner_resp = frame
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(tr(entry.category))
                                                .monospace()
                                                .size(10.0)
                                                .color(theme::DARK.accent),
                                        );
                                        ui.label(
                                            egui::RichText::new(tr(entry.title)).color(
                                                if selected {
                                                    egui::Color32::WHITE
                                                } else {
                                                    theme::DARK.text_primary
                                                },
                                            ),
                                        );
                                        if !entry.shortcut.is_empty() {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        egui::RichText::new(entry.shortcut)
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(theme::DARK.text_muted),
                                                    );
                                                },
                                            );
                                        }
                                    });
                                })
                                .response;
                            if selected && scroll_to_selected {
                                inner_resp.scroll_to_me(None);
                            }
                            if inner_resp.interact(egui::Sense::click()).clicked() {
                                chosen = Some(entry.cmd);
                            }
                        }
                    });
            });

        if let Some(cmd) = chosen {
            self.command_palette.open = false;
            self.execute_palette_cmd(cmd);
        }
    }

    pub(crate) fn execute_palette_cmd(&mut self, cmd: PaletteCmd) {
        match cmd {
            PaletteCmd::View3D => self.view_mode = ViewMode::Stage3D,
            PaletteCmd::ViewPlan2D => self.view_mode = ViewMode::Plan2D,
            PaletteCmd::ViewSplit => self.view_mode = ViewMode::Split,
            PaletteCmd::ViewQuad => self.view_mode = ViewMode::Quad,
            PaletteCmd::ViewDmxGrid => self.view_mode = ViewMode::DmxGrid,
            PaletteCmd::FitPlan => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                if self.view_mode == ViewMode::Quad {
                    self.request_plan_fit_all();
                } else {
                    self.request_plan_fit_active();
                }
            }
            PaletteCmd::TogglePaperTheme => {
                self.plan_settings.paper_theme = !self.plan_settings.paper_theme;
            }
            PaletteCmd::ToggleNavPanel => self.show_nav_panel = !self.show_nav_panel,
            PaletteCmd::ToggleOipPanel => self.show_oip_panel = !self.show_oip_panel,
            PaletteCmd::CamIso => {
                if !self.view_mode.is_3d() {
                    self.view_mode = ViewMode::Stage3D;
                }
                self.camera_transition = None;
                self.camera = OrbitCamera::iso();
            }
            PaletteCmd::CamFront => {
                if !self.view_mode.is_3d() {
                    self.view_mode = ViewMode::Stage3D;
                }
                self.camera_transition = None;
                self.camera = OrbitCamera::front();
            }
            PaletteCmd::CamTop => {
                if !self.view_mode.is_3d() {
                    self.view_mode = ViewMode::Stage3D;
                }
                self.camera_transition = None;
                self.camera = OrbitCamera::top();
            }
            PaletteCmd::CamSide => {
                if !self.view_mode.is_3d() {
                    self.view_mode = ViewMode::Stage3D;
                }
                self.camera_transition = None;
                self.camera = OrbitCamera::side();
            }
            PaletteCmd::ToggleFocus3D => {
                if !self.view_mode.is_3d() {
                    self.view_mode = ViewMode::Stage3D;
                }
                self.render3d.focus_mode = !self.render3d.focus_mode;
            }
            PaletteCmd::ToolSelect => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.select_plan_tool(PlanTool::SelectMove);
            }
            PaletteCmd::ToolInsert => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.select_plan_tool(PlanTool::Insert);
            }
            PaletteCmd::ToolFocus => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.select_plan_tool(PlanTool::Focus);
            }
            PaletteCmd::ToolNumber => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.select_plan_tool(PlanTool::Number);
            }
            PaletteCmd::ToolRuler => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.select_plan_tool(PlanTool::Ruler);
            }
            PaletteCmd::ToolAnnotate => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.select_plan_tool(PlanTool::Annotate);
                self.plan_state.annotate_points.clear();
            }
            PaletteCmd::ToolPipe => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.activate_insert_pipe_tool();
            }
            PaletteCmd::ToolDrapery => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.activate_insert_drapery_tool();
            }
            PaletteCmd::ToolDeck => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.activate_insert_stage_deck_tool();
            }
            PaletteCmd::ToolScenery => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.activate_insert_scenery_tool();
            }
            PaletteCmd::ToolAv => {
                if !self.view_mode.is_2d() {
                    self.view_mode = ViewMode::Plan2D;
                }
                self.activate_insert_av_tool();
            }
            PaletteCmd::ImportUnderlay => {
                self.show_nav_panel = true;
                self.nav.tab = NavTab::Layers;
                self.nav.selected_layer_id = viz_core::LAYER_UNDERLAY.to_string();
                self.nav.layer_synced_id = None;
            }
            PaletteCmd::SavedDwgMappings => {
                self.underlay.dwg_mappings_dialog = Some(crate::DwgMappingsDialogState {
                    mappings: crate::dwg_rules::UserCatalogMappings::load_default(),
                    filter: String::new(),
                    new_key_buf: String::new(),
                    new_catalog_idx: 0,
                    confirm_clear: false,
                    status_msg: String::new(),
                });
            }
            PaletteCmd::ExportPlot => {
                self.export.open = true;
                self.export.status = None;
            }
            PaletteCmd::GelSwatchbook => self.gel_picker.open = true,
            PaletteCmd::GelCutList => self.plan_state.gel_cut_list_open = true,
            PaletteCmd::BlackBoxGenerator => self.black_box.open = true,
            PaletteCmd::Undo => {
                let _ = self.source.send_command(VizCommand::Undo);
            }
            PaletteCmd::Redo => {
                let _ = self.source.send_command(VizCommand::Redo);
            }
            PaletteCmd::ClearSelection => {
                self.selection.fixtures.clear();
                self.selection.pipe_uid = None;
                self.selection.drapery_uid = None;
                self.selection.focus_point_uid = None;
                self.selection.annotation_uid = None;
                self.selection.scene_object_uid = None;
                self.oip.synced_id = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_palette_entries_matches_multi_word_and_case_insensitively() {
        assert_eq!(filter_palette_entries("").len(), PALETTE_ENTRIES.len());
        let split_hits = filter_palette_entries("SPLIT 2d");
        assert!(split_hits.iter().any(|e| e.cmd == PaletteCmd::ViewSplit));
        let quad_hits = filter_palette_entries("quad");
        assert!(quad_hits.iter().any(|e| e.cmd == PaletteCmd::ViewQuad));
        let dwg_hits = filter_palette_entries("dwg underlay");
        assert!(dwg_hits.iter().any(|e| e.cmd == PaletteCmd::ImportUnderlay));
        assert!(filter_palette_entries("zzznomatch999").is_empty());
    }
}
