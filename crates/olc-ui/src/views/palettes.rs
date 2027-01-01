//! IFCB Palettes (`IP`, `FP`, `CP`, `BP`) and Presets (`PR`) Direct Select view.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_core::CoreApp;
use olc_show::{Palette, PaletteCategory, PaletteMode};

use crate::theme::DARK;

/// Transient UI state for the Palettes & Presets view.
#[derive(Debug, Clone)]
pub struct PalettesViewState {
    pub active_category: PaletteCategory,
    pub new_mode: PaletteMode,
    pub new_label: String,
}

impl Default for PalettesViewState {
    fn default() -> Self {
        Self {
            active_category: PaletteCategory::Color,
            new_mode: PaletteMode::Selective,
            new_label: String::new(),
        }
    }
}

/// Short console prefix for [`PaletteCategory`].
pub fn category_short(cat: PaletteCategory) -> &'static str {
    match cat {
        PaletteCategory::Intensity => "IP",
        PaletteCategory::Focus => "FP",
        PaletteCategory::Color => "CP",
        PaletteCategory::Beam => "BP",
        PaletteCategory::Preset => "PR",
    }
}

/// Single-letter badge for [`PaletteMode`].
pub fn mode_badge(mode: PaletteMode) -> &'static str {
    match mode {
        PaletteMode::Selective => "S",
        PaletteMode::ByType => "T",
        PaletteMode::Universal => "U",
    }
}

fn attr_belongs_to_category(cat: PaletteCategory, attr: &str) -> bool {
    match cat {
        PaletteCategory::Intensity => false,
        PaletteCategory::Focus => matches!(attr, "pan" | "tilt"),
        PaletteCategory::Color => {
            matches!(
                attr,
                "red" | "green" | "blue" | "white" | "amber" | "cyan" | "magenta" | "yellow"
            )
        }
        PaletteCategory::Beam => matches!(attr, "zoom" | "focus" | "iris" | "strobe" | "gobo"),
        PaletteCategory::Preset => true,
    }
}

/// Record a new palette in `cat` from selected (or active) channels and return its number.
pub fn record_palette_from_selection(
    core: &mut CoreApp,
    cat: PaletteCategory,
    mode: PaletteMode,
    label: &str,
) -> Option<u32> {
    let mut targets = core.selection.as_slice().to_vec();
    if targets.is_empty() {
        targets = core.available_channels();
    }
    if targets.is_empty() {
        return None;
    }

    let next_num = core
        .show
        .palettes
        .list_category(cat)
        .into_iter()
        .map(|p| p.number.floor() as u32)
        .max()
        .map_or(1, |m| m + 1);

    let title = if label.trim().is_empty() {
        format!("{} {next_num}", category_short(cat))
    } else {
        label.trim().to_string()
    };

    let mut pal = Palette::new(cat, f64::from(next_num), title);
    pal.mode = mode;

    let out = core.arbitrate();
    for ch in targets {
        if matches!(cat, PaletteCategory::Intensity | PaletteCategory::Preset)
            && let Some(&lvl) = out.channels.get(&ch)
        {
            pal.channels.insert(ch, lvl);
            if mode == PaletteMode::Universal && pal.universal_intensity.is_none() {
                pal.universal_intensity = Some(lvl);
            }
        }
        if let Some(attrs) = out.attributes.get(&ch) {
            for (name, &val) in attrs {
                if attr_belongs_to_category(cat, name) {
                    pal.device_values
                        .entry(ch)
                        .or_default()
                        .insert(name.clone(), val);
                    if mode == PaletteMode::Universal {
                        pal.universal_values.entry(name.clone()).or_insert(val);
                    }
                }
            }
        }
    }

    core.show.palettes.insert(pal);
    Some(next_num)
}

/// Recall palette `(cat, number)` onto selected channels (or all channels in the palette).
pub fn recall_palette_to_selection(core: &mut CoreApp, cat: PaletteCategory, number: f64) -> usize {
    let Some(pal) = core.show.palettes.get(cat, number).cloned() else {
        return 0;
    };

    let mut targets = core.selection.as_slice().to_vec();
    if targets.is_empty() {
        targets.extend(pal.channels.keys().copied());
        for ch in pal.device_values.keys().copied() {
            if !targets.contains(&ch) {
                targets.push(ch);
            }
        }
    }

    for &ch in &targets {
        let ftype_key = core
            .show
            .patch
            .get(ch)
            .map(|d| format!("{:?}", d.fixture_type))
            .unwrap_or_default();

        if let Some(lvl) = pal.resolve_intensity(ch, &ftype_key) {
            core.live.set_intensity(ch, lvl);
        }
        for (attr, val) in pal.resolve_values(ch, &ftype_key) {
            core.live.set_attr(ch, attr, val);
        }
    }
    targets.len()
}

/// Render the Palettes & Presets Direct Select view.
pub fn show_palettes(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut PalettesViewState) {
    ui.horizontal_wrapped(|ui| {
        for cat in [
            PaletteCategory::Intensity,
            PaletteCategory::Focus,
            PaletteCategory::Color,
            PaletteCategory::Beam,
            PaletteCategory::Preset,
        ] {
            let active = state.active_category == cat;
            let btn = egui::Button::new(RichText::new(category_short(cat)).strong().color(
                if active {
                    DARK.text_primary
                } else {
                    DARK.text_secondary
                },
            ))
            .fill(if active {
                DARK.accent_fill
            } else {
                DARK.bg_control
            });
            if ui.add(btn).clicked() {
                state.active_category = cat;
            }
        }

        ui.separator();

        egui::ComboBox::from_id_salt("palette_record_mode")
            .selected_text(format!("{:?}", state.new_mode))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.new_mode, PaletteMode::Selective, "Selective");
                ui.selectable_value(&mut state.new_mode, PaletteMode::ByType, "ByType");
                ui.selectable_value(&mut state.new_mode, PaletteMode::Universal, "Universal");
            });

        ui.add(
            egui::TextEdit::singleline(&mut state.new_label)
                .hint_text("Palette label")
                .desired_width(120.0),
        );

        if ui
            .button(format!("Record {}", category_short(state.active_category)))
            .clicked()
            && record_palette_from_selection(
                core,
                state.active_category,
                state.new_mode,
                &state.new_label,
            )
            .is_some()
        {
            state.new_label.clear();
        }
    });

    ui.separator();

    let list: Vec<Palette> = core
        .show
        .palettes
        .list_category(state.active_category)
        .into_iter()
        .cloned()
        .collect();

    if list.is_empty() {
        ui.label(
            RichText::new("No palettes in this category. Select channels and click Record.")
                .color(DARK.text_muted),
        );
        return;
    }

    ui.horizontal_wrapped(|ui| {
        for pal in list {
            let border = if pal.locked {
                DARK.warning
            } else {
                DARK.border_control
            };
            egui::Frame::new()
                .fill(DARK.bg_card)
                .stroke(Stroke::new(1.0, border))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    category_short(pal.category),
                                    pal.number
                                ))
                                .monospace()
                                .strong()
                                .color(DARK.accent),
                            );
                            ui.label(
                                RichText::new(format!("[{}]", mode_badge(pal.mode)))
                                    .monospace()
                                    .small()
                                    .color(DARK.text_muted),
                            );
                            if pal.locked {
                                ui.label(
                                    RichText::new("LOCK")
                                        .monospace()
                                        .small()
                                        .color(DARK.warning),
                                );
                            }
                        });
                        if let Some(p_mut) = core.show.palettes.get_mut(pal.category, pal.number) {
                            ui.text_edit_singleline(&mut p_mut.text);
                        } else {
                            ui.label(RichText::new(&pal.text).color(DARK.text_primary));
                        }
                        ui.horizontal(|ui| {
                            if ui.small_button("Recall").clicked() {
                                recall_palette_to_selection(core, pal.category, pal.number);
                            }
                            let lock_txt = if pal.locked { "Unlock" } else { "Lock" };
                            if ui.small_button(lock_txt).clicked()
                                && let Some(p) =
                                    core.show.palettes.get_mut(pal.category, pal.number)
                            {
                                p.locked = !p.locked;
                            }
                            if !pal.locked && ui.small_button("Del").clicked() {
                                core.show.palettes.remove(pal.category, pal.number);
                            }
                        });
                        if let Some(p_mut) = core.show.palettes.get_mut(pal.category, pal.number)
                            && (!p_mut.channels.is_empty() || !p_mut.device_values.is_empty())
                        {
                            egui::CollapsingHeader::new("Values")
                                .id_salt(("pal_vals", pal.category as u8, pal.number.to_bits()))
                                .default_open(false)
                                .show(ui, |ui| {
                                    for (&ch, lvl) in &mut p_mut.channels {
                                        let mut pct = *lvl * 100.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("Ch {ch}"))
                                                    .small()
                                                    .monospace(),
                                            );
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut pct)
                                                        .range(0.0..=100.0)
                                                        .suffix("%"),
                                                )
                                                .changed()
                                            {
                                                *lvl = (pct / 100.0).clamp(0.0, 1.0);
                                            }
                                        });
                                    }
                                    for (&ch, attrs) in &mut p_mut.device_values {
                                        for (attr, val) in attrs {
                                            let mut pct = *val * 100.0;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("Ch {ch} {attr}"))
                                                        .small()
                                                        .monospace(),
                                                );
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut pct)
                                                            .range(0.0..=100.0)
                                                            .suffix("%"),
                                                    )
                                                    .changed()
                                                {
                                                    *val = (pct / 100.0).clamp(0.0, 1.0);
                                                }
                                            });
                                        }
                                    }
                                });
                        }
                    });
                });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_recalls_universal_color_palette() {
        let mut core = CoreApp::default();
        core.selection.select([1]);
        core.live.set_attr(1, "red", 1.0);
        core.live.set_attr(1, "blue", 0.25);

        let num = record_palette_from_selection(
            &mut core,
            PaletteCategory::Color,
            PaletteMode::Universal,
            "Warm Red",
        )
        .expect("record palette");
        assert_eq!(num, 1);

        core.selection.select([5]);
        let applied = recall_palette_to_selection(&mut core, PaletteCategory::Color, 1.0);
        assert_eq!(applied, 1);
        assert_eq!(core.live.attr(5, "red"), Some(1.0));
        assert_eq!(core.live.attr(5, "blue"), Some(0.25));
    }
}
