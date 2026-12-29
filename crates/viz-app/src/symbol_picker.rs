//! Visual 2D symbol selector (Resource Selector / Resource Manager style).

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use viz_core::{
    CatalogEntry, Fixture, FixtureModel3D, FixtureModelQuality, FixtureShape, FixtureType,
};
use viz_export::ModelFootprint2D;

use crate::plan_view::draw_fixture_thumbnail;

/// Filter category in the Symbol Selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SymbolCategory {
    InPlan,
    #[default]
    All,
    Conventional,
    LedWash,
    MovingHead,
    Effects,
    Gdtf,
}

impl SymbolCategory {
    pub const ALL: [Self; 7] = [
        Self::InPlan,
        Self::All,
        Self::Conventional,
        Self::LedWash,
        Self::MovingHead,
        Self::Effects,
        Self::Gdtf,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::InPlan => "★ In Plan",
            Self::All => "All",
            Self::Conventional => "Conventional",
            Self::LedWash => "LED / Wash",
            Self::MovingHead => "Moving Head",
            Self::Effects => "Effects / Atmo",
            Self::Gdtf => "GDTF",
        }
    }
}

/// Persistent UI state for the 2D Symbol Selector (with patch-versioned cache).
#[derive(Debug, Clone, Default)]
pub struct SymbolPickerState {
    pub open: bool,
    pub pinned: bool,
    pub category: SymbolCategory,
    pub filter: String,
    pub compact_list: bool,
    cache_patch_version: Option<u64>,
    cache_catalog_len: usize,
    cached_in_plan: HashMap<String, usize>,
    cached_cat_counts: [usize; 7],
    cached_filter_key: (SymbolCategory, String),
    cached_filtered: Vec<usize>,
}

impl SymbolPickerState {
    /// Ensure in-plan counts, per-category counts, and filtered indices are up to date.
    fn sync_cache(&mut self, patch_version: u64, catalog: &[CatalogEntry], fixtures: &[Fixture]) {
        let base_dirty = self.cache_patch_version != Some(patch_version)
            || self.cache_catalog_len != catalog.len();
        if base_dirty {
            self.cached_in_plan = count_models_in_plan(fixtures);
            let mut counts = [0usize; 7];
            counts[1] = catalog.len(); // All
            for entry in catalog {
                if self
                    .cached_in_plan
                    .get(&entry.model.trim().to_ascii_lowercase())
                    .is_some_and(|&c| c > 0)
                {
                    counts[0] += 1; // InPlan
                }
                if !entry.gdtf.is_empty() {
                    counts[6] += 1; // Gdtf
                }
                match classify_catalog_entry(entry) {
                    SymbolCategory::Conventional => counts[2] += 1,
                    SymbolCategory::LedWash => counts[3] += 1,
                    SymbolCategory::MovingHead => counts[4] += 1,
                    SymbolCategory::Effects => counts[5] += 1,
                    _ => {}
                }
            }
            self.cached_cat_counts = counts;
            self.cache_patch_version = Some(patch_version);
            self.cache_catalog_len = catalog.len();
        }
        if base_dirty
            || self.cached_filter_key.0 != self.category
            || self.cached_filter_key.1 != self.filter
        {
            self.cached_filtered =
                filter_catalog_entries(catalog, self.category, &self.filter, &self.cached_in_plan);
            self.cached_filter_key = (self.category, self.filter.clone());
        }
    }
}

/// Count how many fixtures of each model (lowercased) exist in the active plan.
pub fn count_models_in_plan(fixtures: &[Fixture]) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for f in fixtures {
        let key = if f.model.trim().is_empty() {
            f.name.trim().to_ascii_lowercase()
        } else {
            f.model.trim().to_ascii_lowercase()
        };
        if !key.is_empty() {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
}

/// Classify a catalog entry into its primary fixture family.
pub fn classify_catalog_entry(entry: &CatalogEntry) -> SymbolCategory {
    let preview = entry.preview_fixture();
    let shape = preview.shape();
    match shape {
        FixtureShape::Fogger
        | FixtureShape::Hazer
        | FixtureShape::Blinder4
        | FixtureShape::Strobe => SymbolCategory::Effects,
        FixtureShape::MovingHead | FixtureShape::Laser => SymbolCategory::MovingHead,
        FixtureShape::LedPar | FixtureShape::LedBar => SymbolCategory::LedWash,
        _ => match entry.fixture_type {
            FixtureType::Strobe => SymbolCategory::Effects,
            FixtureType::MovingHead | FixtureType::Laser => SymbolCategory::MovingHead,
            FixtureType::LedPar => SymbolCategory::LedWash,
            FixtureType::Dimmer | FixtureType::Generic => SymbolCategory::Conventional,
        },
    }
}

/// Return catalog indices matching `cat` and search `query`.
pub fn filter_catalog_entries(
    catalog: &[CatalogEntry],
    cat: SymbolCategory,
    query: &str,
    in_plan: &HashMap<String, usize>,
) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    catalog
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| {
            let cat_ok = match cat {
                SymbolCategory::All => true,
                SymbolCategory::InPlan => in_plan
                    .get(&entry.model.trim().to_ascii_lowercase())
                    .is_some_and(|&c| c > 0),
                SymbolCategory::Gdtf => !entry.gdtf.is_empty(),
                other => classify_catalog_entry(entry) == other,
            };
            if !cat_ok {
                return None;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {}",
                    entry.manufacturer, entry.model, entry.mode, entry.gdtf
                )
                .to_ascii_lowercase();
                if !hay.contains(&q) {
                    return None;
                }
            }
            Some(idx)
        })
        .collect()
}

/// Format compact optical / photometric metadata for a symbol card subtitle.
pub fn format_entry_specs(entry: &CatalogEntry) -> String {
    let mut parts: Vec<String> = Vec::new();
    match (entry.beam_angle_min, entry.beam_angle_max) {
        (Some(lo), Some(hi)) if (hi - lo).abs() > 0.5 => {
            parts.push(format!("{lo:.0}–{hi:.0}°"));
        }
        _ => {
            parts.push(format!("{:.0}°", entry.beam_angle));
        }
    }
    if let Some(lm) = entry.luminous_flux {
        if lm >= 1000.0 {
            parts.push(format!("{:.0} klm", lm / 1000.0));
        } else if lm > 0.0 {
            parts.push(format!("{lm:.0} lm"));
        }
    } else if entry.beam_ratio > 1.05 {
        parts.push(format!("{:.1}:1", entry.beam_ratio));
    }
    parts.join(" · ")
}

/// Compact "Active Symbol" button for the `+ Add` contextual toolbar, with a live 2D thumbnail.
#[allow(clippy::too_many_arguments)]
pub fn show_active_symbol_button(
    ui: &mut egui::Ui,
    entry: Option<&CatalogEntry>,
    picker_open: bool,
    footprint_cache: &mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    use_gdtf_symbols: bool,
) -> egui::Response {
    let desired = egui::vec2(236.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());

    let visuals = ui.style().interact(&response);
    let accent = egui::Color32::from_rgb(50, 145, 165);
    let bg = if picker_open {
        visuals.bg_fill.gamma_multiply(1.15)
    } else {
        visuals.bg_fill
    };
    let border = if picker_open || response.hovered() {
        egui::Stroke::new(1.3, accent)
    } else {
        visuals.bg_stroke
    };

    let painter = ui.painter();
    painter.rect(rect, 4.0, bg, border, egui::StrokeKind::Inside);

    // Live 2D vector thumbnail box on the left
    let thumb_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(3.0, 2.0),
        egui::vec2(22.0, rect.height() - 4.0),
    );
    painter.rect_filled(
        thumb_rect,
        2.5,
        ui.visuals().extreme_bg_color.gamma_multiply(0.9),
    );
    if let Some(e) = entry {
        draw_fixture_thumbnail(
            painter,
            thumb_rect,
            e,
            footprint_cache,
            fixture_models,
            model_quality,
            use_gdtf_symbols,
            egui::Color32::from_rgba_unmultiplied(50, 145, 165, 70),
            egui::Stroke::new(1.1, ui.visuals().text_color()),
        );
    }

    let label = entry.map_or_else(
        || "PAR 64 CP62 (MFL)".to_string(),
        CatalogEntry::display_name,
    );
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(thumb_rect.right() + 6.0, rect.top()),
        egui::pos2(rect.right() - 18.0, rect.bottom()),
    );
    painter.with_clip_rect(text_rect).text(
        egui::pos2(text_rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.5),
        visuals.text_color(),
    );
    painter.text(
        egui::pos2(rect.right() - 9.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        if picker_open { "▴" } else { "▾" },
        egui::FontId::proportional(11.0),
        visuals.text_color(),
    );

    response.on_hover_text(crate::tr("Open visual 2D Symbol Selector"))
}

/// Render the contents of the Symbol Selector (works both in floating window and pinned dock).
/// Returns `Some(catalog_idx)` when the user clicks a symbol.
#[allow(clippy::too_many_arguments)]
pub fn show_symbol_picker_contents(
    ui: &mut egui::Ui,
    state: &mut SymbolPickerState,
    patch_version: u64,
    catalog: &[CatalogEntry],
    fixtures: &[Fixture],
    selected_idx: usize,
    footprint_cache: &mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    use_gdtf_symbols: bool,
    narrow_dock: bool,
) -> Option<usize> {
    let mut chosen: Option<usize> = None;

    // Top bar: search + view toggle + pin toggle (right-to-left prevents horizontal growth loops)
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let pin_lbl = if state.pinned { "📌" } else { "📍" };
            if ui
                .selectable_label(state.pinned, pin_lbl)
                .on_hover_text(if state.pinned {
                    "Unpin (switch back to floating selector)"
                } else {
                    "Pin as side panel (Resource Manager mode)"
                })
                .clicked()
            {
                state.pinned = !state.pinned;
            }
            if ui
                .selectable_label(state.compact_list, "☰")
                .on_hover_text(crate::tr("Compact list"))
                .clicked()
            {
                state.compact_list = true;
            }
            if ui
                .selectable_label(!state.compact_list, "▦")
                .on_hover_text(crate::tr("Thumbnail grid"))
                .clicked()
            {
                state.compact_list = false;
            }
            if !state.filter.is_empty() && ui.small_button("×").clicked() {
                state.filter.clear();
            }
            let search_w = ui.available_width().max(48.0);
            ui.add_sized(
                [search_w, 20.0],
                egui::TextEdit::singleline(&mut state.filter)
                    .hint_text(crate::tr("Search (PAR, PC, 614SX, GDTF…)")),
            );
        });
    });
    ui.separator();

    state.sync_cache(patch_version, catalog, fixtures);
    let cat_counts = state.cached_cat_counts;

    if narrow_dock {
        // Compact wrapped category pills on top for pinned side panel
        ui.horizontal_wrapped(|ui| {
            for (ci, cat) in SymbolCategory::ALL.into_iter().enumerate() {
                let count = cat_counts[ci];
                let lbl = format!("{} ({count})", cat.label());
                if ui.selectable_label(state.category == cat, lbl).clicked() {
                    state.category = cat;
                }
            }
        });
        state.sync_cache(patch_version, catalog, fixtures);
        ui.separator();
        chosen = show_entries_body(
            ui,
            &state.cached_filtered,
            catalog,
            &state.cached_in_plan,
            selected_idx,
            state.compact_list,
            footprint_cache,
            fixture_models,
            model_quality,
            use_gdtf_symbols,
        );
    } else {
        // Two-column layout: category sidebar on left + visual grid on right.
        // Strictly bound both columns to the window's available rect so egui::Window
        // opens immediately at default_size without frame-by-frame layout expansion.
        let total_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(200.0);
        let sidebar_w = 132.0;
        let sep_w = ui.spacing().item_spacing.x * 2.0 + 6.0;
        let right_w = (total_w - sidebar_w - sep_w).max(160.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(sidebar_w, avail_h),
                egui::Layout::top_down_justified(egui::Align::LEFT),
                |ui| {
                    for (ci, cat) in SymbolCategory::ALL.into_iter().enumerate() {
                        let count = cat_counts[ci];
                        let lbl = format!("{} ({count})", cat.label());
                        if ui.selectable_label(state.category == cat, lbl).clicked() {
                            state.category = cat;
                        }
                        if cat == SymbolCategory::InPlan {
                            ui.separator();
                        }
                    }
                },
            );
            state.sync_cache(patch_version, catalog, fixtures);
            ui.separator();
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, avail_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.label(
                        egui::RichText::new(format!("{} symbols", state.cached_filtered.len()))
                            .small()
                            .weak(),
                    );
                    chosen = show_entries_body(
                        ui,
                        &state.cached_filtered,
                        catalog,
                        &state.cached_in_plan,
                        selected_idx,
                        state.compact_list,
                        footprint_cache,
                        fixture_models,
                        model_quality,
                        use_gdtf_symbols,
                    );
                },
            );
        });
    }

    chosen
}

#[allow(clippy::too_many_arguments)]
fn show_entries_body(
    ui: &mut egui::Ui,
    indices: &[usize],
    catalog: &[CatalogEntry],
    in_plan: &HashMap<String, usize>,
    selected_idx: usize,
    compact_list: bool,
    footprint_cache: &mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    use_gdtf_symbols: bool,
) -> Option<usize> {
    if indices.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                egui::RichText::new(crate::tr("No matching symbols"))
                    .italics()
                    .weak(),
            );
        });
        return None;
    }

    let mut chosen: Option<usize> = None;
    let cyan = egui::Color32::from_rgb(50, 145, 165);
    let sym_fill = egui::Color32::from_rgba_unmultiplied(50, 145, 165, 58);
    let sym_stroke = egui::Stroke::new(1.25, ui.visuals().text_color());

    if compact_list {
        let row_h = 30.0;
        let scroll_max_h = ui.available_height().max(120.0);
        let row_w = (ui.available_width() - 16.0).max(120.0);
        egui::ScrollArea::vertical()
            .id_salt("symbol_picker_scroll")
            .max_height(scroll_max_h)
            .auto_shrink([false, false])
            .show_rows(ui, row_h, indices.len(), |ui, row_range| {
                for &idx in &indices[row_range] {
                    let entry = &catalog[idx];
                    let is_sel = idx == selected_idx;
                    let used = in_plan
                        .get(&entry.model.trim().to_ascii_lowercase())
                        .copied()
                        .unwrap_or(0);
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(row_w, row_h), egui::Sense::click());
                    let bg = if is_sel {
                        egui::Color32::from_rgba_unmultiplied(50, 145, 165, 45)
                    } else if resp.hovered() {
                        ui.visuals().widgets.hovered.bg_fill
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let border = if is_sel {
                        egui::Stroke::new(1.2, cyan)
                    } else {
                        egui::Stroke::NONE
                    };
                    ui.painter()
                        .rect(rect, 3.0, bg, border, egui::StrokeKind::Inside);

                    let thumb = egui::Rect::from_min_size(
                        rect.min + egui::vec2(4.0, 3.0),
                        egui::vec2(24.0, 24.0),
                    );
                    draw_fixture_thumbnail(
                        ui.painter(),
                        thumb,
                        entry,
                        footprint_cache,
                        fixture_models,
                        model_quality,
                        use_gdtf_symbols,
                        sym_fill,
                        sym_stroke,
                    );

                    let name_rect = egui::Rect::from_min_max(
                        egui::pos2(thumb.right() + 8.0, rect.top()),
                        egui::pos2(rect.right() - 78.0, rect.bottom()),
                    );
                    ui.painter().with_clip_rect(name_rect).text(
                        egui::pos2(name_rect.left(), rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        entry.display_name(),
                        egui::FontId::proportional(12.0),
                        ui.visuals().text_color(),
                    );
                    let meta = if used > 0 {
                        format!("×{used} · {}", format_entry_specs(entry))
                    } else {
                        format_entry_specs(entry)
                    };
                    ui.painter().text(
                        egui::pos2(rect.right() - 6.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        meta,
                        egui::FontId::monospace(9.5),
                        ui.visuals().weak_text_color(),
                    );

                    let resp = attach_entry_tooltip(resp, entry, used);
                    if resp.clicked() {
                        chosen = Some(idx);
                    }
                }
            });
    } else {
        let avail_w = (ui.available_width() - 18.0).max(120.0);
        let spacing = 6.0;
        let cols = ((avail_w + spacing) / (112.0 + spacing)).floor().max(2.0) as usize;
        let card_w = ((avail_w - spacing * (cols as f32 - 1.0)) / cols as f32)
            .floor()
            .max(72.0);
        let card_h = 104.0;
        let num_rows = indices.len().div_ceil(cols);

        let scroll_max_h = ui.available_height().max(120.0);
        ui.scope(|ui| {
            // Set item_spacing.y BEFORE show_rows so ScrollArea's row height calculation matches exactly
            ui.spacing_mut().item_spacing.y = spacing;
            egui::ScrollArea::vertical()
                .id_salt("symbol_picker_scroll")
                .max_height(scroll_max_h)
                .auto_shrink([false, false])
                .show_rows(ui, card_h, num_rows, |ui, row_range| {
                    for row in row_range {
                        let start = row * cols;
                        let end = (start + cols).min(indices.len());
                        let chunk = &indices[start..end];
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = spacing;
                            for &idx in chunk {
                                let entry = &catalog[idx];
                                let is_sel = idx == selected_idx;
                                let used = in_plan
                                    .get(&entry.model.trim().to_ascii_lowercase())
                                    .copied()
                                    .unwrap_or(0);
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(card_w, card_h),
                                    egui::Sense::click(),
                                );
                                let bg = if is_sel {
                                    egui::Color32::from_rgba_unmultiplied(50, 145, 165, 38)
                                } else if resp.hovered() {
                                    ui.visuals().widgets.hovered.bg_fill
                                } else {
                                    ui.visuals().extreme_bg_color.gamma_multiply(0.85)
                                };
                                let border = if is_sel {
                                    egui::Stroke::new(1.8, cyan)
                                } else if resp.hovered() {
                                    egui::Stroke::new(1.1, cyan.gamma_multiply(0.8))
                                } else {
                                    ui.visuals().widgets.noninteractive.bg_stroke
                                };
                                let painter = ui.painter();
                                painter.rect(rect, 5.0, bg, border, egui::StrokeKind::Inside);

                                // Top-left GDTF badge
                                if !entry.gdtf.is_empty() {
                                    painter.text(
                                        rect.left_top() + egui::vec2(5.0, 4.0),
                                        egui::Align2::LEFT_TOP,
                                        "GDTF",
                                        egui::FontId::monospace(8.5),
                                        cyan,
                                    );
                                }
                                // Top-right in-plan count badge
                                if used > 0 {
                                    painter.text(
                                        rect.right_top() + egui::vec2(-5.0, 4.0),
                                        egui::Align2::RIGHT_TOP,
                                        format!("×{used}"),
                                        egui::FontId::monospace(9.0),
                                        egui::Color32::from_rgb(235, 185, 75),
                                    );
                                }

                                // 2D vector symbol area
                                let sym_rect = egui::Rect::from_min_max(
                                    rect.min + egui::vec2(8.0, 14.0),
                                    egui::pos2(rect.max.x - 8.0, rect.max.y - 30.0),
                                );
                                draw_fixture_thumbnail(
                                    painter,
                                    sym_rect,
                                    entry,
                                    footprint_cache,
                                    fixture_models,
                                    model_quality,
                                    use_gdtf_symbols,
                                    sym_fill,
                                    sym_stroke,
                                );

                                // Footer: model name + compact specs
                                let name_rect = egui::Rect::from_min_max(
                                    egui::pos2(rect.left() + 4.0, rect.bottom() - 28.0),
                                    egui::pos2(rect.right() - 4.0, rect.bottom() - 14.0),
                                );
                                painter.with_clip_rect(name_rect).text(
                                    name_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    entry.display_name(),
                                    egui::FontId::proportional(11.0),
                                    ui.visuals().text_color(),
                                );
                                let specs_rect = egui::Rect::from_min_max(
                                    egui::pos2(rect.left() + 4.0, rect.bottom() - 15.0),
                                    egui::pos2(rect.right() - 4.0, rect.bottom() - 3.0),
                                );
                                painter.with_clip_rect(specs_rect).text(
                                    specs_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    format_entry_specs(entry),
                                    egui::FontId::monospace(9.0),
                                    ui.visuals().weak_text_color(),
                                );

                                let resp = attach_entry_tooltip(resp, entry, used);
                                if resp.clicked() {
                                    chosen = Some(idx);
                                }
                            }
                        });
                    }
                });
        });
    }

    chosen
}

fn attach_entry_tooltip(
    resp: egui::Response,
    entry: &CatalogEntry,
    used_in_plan: usize,
) -> egui::Response {
    resp.on_hover_ui(|ui| {
        ui.strong(entry.display_name());
        if !entry.mode.is_empty() {
            ui.label(format!("Mode: {}", entry.mode));
        }
        ui.label(format!("Type: {:?}", entry.fixture_type));
        ui.label(format!("Optics: {}", format_entry_specs(entry)));
        if entry.beam_ratio > 1.05 {
            ui.label(format!("Ovality ratio: {:.2}:1", entry.beam_ratio));
        }
        if !entry.gdtf.is_empty() {
            ui.label(format!("GDTF: {}", entry.gdtf));
        }
        if used_in_plan > 0 {
            ui.colored_label(
                egui::Color32::from_rgb(235, 185, 75),
                format!("Already in plan: ×{used_in_plan}"),
            );
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn mk_entry(
        mfr: &str,
        model: &str,
        ftype: FixtureType,
        angle: f32,
        lo: Option<f32>,
        hi: Option<f32>,
        flux: Option<f32>,
        gdtf: &str,
    ) -> CatalogEntry {
        CatalogEntry {
            manufacturer: mfr.into(),
            model: model.into(),
            mode: "8-bit".into(),
            fixture_type: ftype,
            beam_angle: angle,
            beam_angle_min: lo,
            beam_angle_max: hi,
            luminous_flux: flux,
            beam_ratio: 1.0,
            gdtf: gdtf.into(),
        }
    }

    #[test]
    fn classify_and_filter_catalog_entries() {
        let catalog = vec![
            mk_entry(
                "Generic",
                "PC 1kW",
                FixtureType::Dimmer,
                25.0,
                Some(10.0),
                Some(55.0),
                Some(24_000.0),
                "",
            ),
            mk_entry(
                "Generic",
                "Fog Machine",
                FixtureType::Dimmer,
                40.0,
                None,
                None,
                None,
                "",
            ),
            mk_entry(
                "Generic",
                "LED Bar 8",
                FixtureType::LedPar,
                30.0,
                None,
                None,
                Some(6_000.0),
                "",
            ),
            mk_entry(
                "Robe",
                "ROBIN T1 Profile",
                FixtureType::MovingHead,
                22.0,
                Some(7.0),
                Some(49.0),
                Some(14_000.0),
                "robe_t1.gdtf",
            ),
        ];

        assert_eq!(
            classify_catalog_entry(&catalog[0]),
            SymbolCategory::Conventional
        );
        assert_eq!(classify_catalog_entry(&catalog[1]), SymbolCategory::Effects);
        assert_eq!(classify_catalog_entry(&catalog[2]), SymbolCategory::LedWash);
        assert_eq!(
            classify_catalog_entry(&catalog[3]),
            SymbolCategory::MovingHead
        );

        let mut in_plan = HashMap::new();
        in_plan.insert("pc 1kw".to_string(), 4);

        assert_eq!(
            filter_catalog_entries(&catalog, SymbolCategory::InPlan, "", &in_plan),
            vec![0]
        );
        assert_eq!(
            filter_catalog_entries(&catalog, SymbolCategory::Gdtf, "", &in_plan),
            vec![3]
        );
        assert_eq!(
            filter_catalog_entries(&catalog, SymbolCategory::All, "robe", &in_plan),
            vec![3]
        );
        assert_eq!(format_entry_specs(&catalog[0]), "10–55° · 24 klm");
        assert_eq!(format_entry_specs(&catalog[1]), "40°");
    }
}
