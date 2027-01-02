//! Real-time 512-address-per-universe DMX Output Monitor view.

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_devices::ChannelType;
use olc_dmx::UniverseMap;
use olc_i18n::tr;

use crate::theme::DARK;
use crate::views::viz::build_viz_patch_and_frames;

/// Filter mode for the DMX Monitor address grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmxMonitorFilter {
    #[default]
    All,
    Patched,
    Active,
    Parked,
}

/// Numeric readout format on each DMX address tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmxMonitorFormat {
    #[default]
    Dmx255,
    Percent,
}

/// Persistent UI state for the DMX Monitor view.
pub struct DmxMonitorState {
    pub selected_universe: Option<u16>,
    pub filter: DmxMonitorFilter,
    pub format: DmxMonitorFormat,
    pub search: String,
    pub tile_size: f32,
}

impl Default for DmxMonitorState {
    fn default() -> Self {
        Self {
            selected_universe: Some(1),
            filter: DmxMonitorFilter::All,
            format: DmxMonitorFormat::Dmx255,
            search: String::new(),
            tile_size: 68.0,
        }
    }
}

/// Per-address metadata derived from the current show patch, curves, and park state.
#[derive(Debug, Clone)]
pub struct AddressCellMeta {
    pub device_id: u32,
    pub device_name: String,
    pub param_short: String,
    pub param_name: String,
    pub param_color: Color32,
    pub is_simple_dimmer: bool,
    pub curve_id: u16,
    pub curve_all_zero: bool,
    pub parked: bool,
}

fn channel_type_color(ct: ChannelType) -> Color32 {
    if ct == ChannelType::Intensity {
        DARK.accent
    } else if ct.is_color() {
        Color32::from_rgb(130, 210, 255)
    } else if ct.is_position() {
        Color32::from_rgb(140, 230, 150)
    } else {
        Color32::from_rgb(205, 170, 255)
    }
}

fn short_param_label(label: &str, ct: ChannelType) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return format!("{ct:?}").chars().take(5).collect();
    }
    trimmed.chars().take(6).collect()
}

/// Build an index of `(universe, 1-based address) -> AddressCellMeta` from `core.show`.
pub fn build_address_index(core: &CoreApp) -> HashMap<(u16, u16), AddressCellMeta> {
    let mut index = HashMap::new();
    for (&dev_id, dev) in core.show.patch.iter() {
        let is_simple_dimmer = dev.channels.len() <= 1
            && dev
                .channels
                .first()
                .is_none_or(|c| c.channel_type == ChannelType::Intensity);
        let parked = core.show.park.is_parked(dev_id);

        for part in &dev.parts {
            let curve_id = part.curve_id;
            let curve_all_zero = curve_id != 0
                && core.show.curves.get(curve_id).is_some_and(|c| {
                    [0.0_f32, 0.25, 0.5, 0.75, 1.0]
                        .into_iter()
                        .all(|x| c.evaluate_normalized(x) <= 0.0001)
                });
            let base_addr = part.address.address;
            let uni = part.address.universe;

            if dev.channels.is_empty() {
                if (1..=512).contains(&base_addr) {
                    index.insert(
                        (uni, base_addr),
                        AddressCellMeta {
                            device_id: dev_id,
                            device_name: dev.name.clone(),
                            param_short: "Dim".to_string(),
                            param_name: "Intensity".to_string(),
                            param_color: DARK.accent,
                            is_simple_dimmer: true,
                            curve_id,
                            curve_all_zero,
                            parked,
                        },
                    );
                }
                continue;
            }

            for ch in &dev.channels {
                let Some(addr) = base_addr.checked_add(ch.offset) else {
                    continue;
                };
                if (1..=512).contains(&addr) {
                    let pname = if ch.label.trim().is_empty() {
                        format!("{:?}", ch.channel_type)
                    } else {
                        ch.label.clone()
                    };
                    index.insert(
                        (uni, addr),
                        AddressCellMeta {
                            device_id: dev_id,
                            device_name: dev.name.clone(),
                            param_short: short_param_label(&ch.label, ch.channel_type),
                            param_name: pname,
                            param_color: channel_type_color(ch.channel_type),
                            is_simple_dimmer,
                            curve_id,
                            curve_all_zero,
                            parked,
                        },
                    );
                }
                if let Some(fine_off) = ch.fine_offset
                    && let Some(fine_addr) = base_addr.checked_add(fine_off)
                    && (1..=512).contains(&fine_addr)
                {
                    let base_short = short_param_label(&ch.label, ch.channel_type);
                    let fine_short = format!("{}+", base_short.chars().take(4).collect::<String>());
                    index.insert(
                        (uni, fine_addr),
                        AddressCellMeta {
                            device_id: dev_id,
                            device_name: dev.name.clone(),
                            param_short: fine_short,
                            param_name: format!("{} Fine", ch.label),
                            param_color: channel_type_color(ch.channel_type),
                            is_simple_dimmer: false,
                            curve_id,
                            curve_all_zero,
                            parked,
                        },
                    );
                }
            }
        }
    }
    index
}

fn format_level(level: u8, format: DmxMonitorFormat) -> String {
    match format {
        DmxMonitorFormat::Dmx255 => level.to_string(),
        DmxMonitorFormat::Percent => {
            format!("{}%", ((f32::from(level) / 255.0) * 100.0).round() as u8)
        }
    }
}

fn matches_filters(
    uid: u16,
    addr: u16,
    level: u8,
    meta: Option<&AddressCellMeta>,
    filter: DmxMonitorFilter,
    search_lower: &str,
) -> bool {
    match filter {
        DmxMonitorFilter::All => {}
        DmxMonitorFilter::Patched => {
            if meta.is_none() {
                return false;
            }
        }
        DmxMonitorFilter::Active => {
            if level == 0 {
                return false;
            }
        }
        DmxMonitorFilter::Parked => {
            if !meta.is_some_and(|m| m.parked) {
                return false;
            }
        }
    }

    if search_lower.is_empty() {
        return true;
    }

    let addr_txt = format!("{uid}/{addr}");
    if addr_txt.contains(search_lower) || addr.to_string().contains(search_lower) {
        return true;
    }
    if let Some(m) = meta {
        if m.device_id.to_string().contains(search_lower) {
            return true;
        }
        if m.device_name.to_ascii_lowercase().contains(search_lower) {
            return true;
        }
        if m.param_name.to_ascii_lowercase().contains(search_lower) {
            return true;
        }
    }
    false
}

/// Render the real-time 512-address DMX Output Monitor view.
pub fn show_dmx_monitor(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut DmxMonitorState,
    configured_universes: &UniverseMap,
) {
    let mut universe_ids: BTreeSet<u16> = configured_universes
        .iter()
        .map(|(&id, _)| id)
        .filter(|&id| id >= 1)
        .collect();
    for (_, dev) in core.show.patch.iter() {
        for part in &dev.parts {
            if part.address.universe >= 1 {
                universe_ids.insert(part.address.universe);
            }
        }
    }
    if universe_ids.is_empty() {
        for u in 1..=4 {
            universe_ids.insert(u);
        }
    }

    if let Some(sel) = state.selected_universe
        && !universe_ids.contains(&sel)
    {
        state.selected_universe = universe_ids.iter().next().copied();
    }

    let (_, frames) = build_viz_patch_and_frames(core);
    let addr_index = build_address_index(core);

    // Top toolbar: universe selector + filters + format + zoom
    ui.horizontal_wrapped(|ui| {
        for &uid in &universe_ids {
            let active_in_u = frames
                .get(&uid)
                .map_or(0, |f| f.iter().filter(|&&v| v > 0).count());
            let label = if active_in_u > 0 {
                format!("U{uid} ({active_in_u})")
            } else {
                format!("U{uid}")
            };
            ui.selectable_value(&mut state.selected_universe, Some(uid), label);
        }
        ui.selectable_value(&mut state.selected_universe, None, tr("All"));

        ui.separator();
        ui.selectable_value(&mut state.filter, DmxMonitorFilter::All, tr("All"));
        ui.selectable_value(&mut state.filter, DmxMonitorFilter::Patched, tr("Patched"));
        ui.selectable_value(&mut state.filter, DmxMonitorFilter::Active, "Active > 0");
        ui.selectable_value(&mut state.filter, DmxMonitorFilter::Parked, "Parked");

        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Filter addr / ch / fixture...")
                .desired_width(140.0),
        );

        ui.separator();
        ui.selectable_value(&mut state.format, DmxMonitorFormat::Dmx255, "0-255");
        ui.selectable_value(&mut state.format, DmxMonitorFormat::Percent, "%");

        ui.separator();
        ui.label("Zoom:");
        ui.add(egui::Slider::new(&mut state.tile_size, 48.0..=96.0).show_value(false));
    });

    ui.separator();

    let target_universes: Vec<u16> = match state.selected_universe {
        Some(uid) => vec![uid],
        None => universe_ids.into_iter().collect(),
    };
    let search_lower = state.search.trim().to_ascii_lowercase();

    let mut items: Vec<(u16, u16)> = Vec::with_capacity(target_universes.len() * 512);
    for uid in target_universes {
        let frame = frames.get(&uid);
        for addr in 1..=512u16 {
            let level = frame.map_or(0, |f| f[usize::from(addr - 1)]);
            let meta = addr_index.get(&(uid, addr));
            if matches_filters(uid, addr, level, meta, state.filter, &search_lower) {
                items.push((uid, addr));
            }
        }
    }

    if items.is_empty() {
        ui.label(
            RichText::new("No DMX addresses match the current filter.")
                .small()
                .color(DARK.text_muted),
        );
        return;
    }

    let tile_size = state.tile_size.clamp(48.0, 96.0);
    let gap = 4.0f32;
    let avail_w = ui.available_width().max(tile_size);
    let cols = ((avail_w + gap) / (tile_size + gap)).floor().max(1.0) as usize;
    let total_rows = items.len().div_ceil(cols);
    let row_height = tile_size + gap;
    let scale = tile_size / 68.0;

    egui::ScrollArea::vertical()
        .id_salt("dmx_monitor_grid_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, row_height, total_rows, |ui, row_range| {
            for row_idx in row_range {
                let start = row_idx * cols;
                let end = (start + cols).min(items.len());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &(uid, addr) in &items[start..end] {
                        let level = frames.get(&uid).map_or(0, |f| f[usize::from(addr - 1)]);
                        let meta = addr_index.get(&(uid, addr));
                        draw_dmx_tile(
                            ui,
                            core,
                            uid,
                            addr,
                            level,
                            meta,
                            state.format,
                            tile_size,
                            scale,
                        );
                    }
                });
                ui.add_space(gap);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn draw_dmx_tile(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    uid: u16,
    addr: u16,
    level: u8,
    meta: Option<&AddressCellMeta>,
    format: DmxMonitorFormat,
    tile_size: f32,
    scale: f32,
) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(tile_size), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter_at(rect);
    let parked = meta.is_some_and(|m| m.parked);
    let selected = meta.is_some_and(|m| core.selection.contains(m.device_id));

    let base_bg = if let Some(m) = meta {
        if m.curve_all_zero {
            Color32::from_rgb(115, 28, 28)
        } else {
            DARK.bg_card
        }
    } else {
        DARK.bg_window
    };
    let rounding = CornerRadius::same(6);
    painter.rect_filled(rect, rounding, base_bg);

    if level > 0 {
        let alpha = ((f32::from(level) / 255.0) * 140.0).round() as u8;
        let glow = Color32::from_rgba_unmultiplied(230, 145, 35, alpha);
        painter.rect_filled(rect, rounding, glow);
    }

    let stroke = if selected {
        Stroke::new(2.0, DARK.accent)
    } else if parked {
        Stroke::new(1.5, DARK.parked)
    } else if response.hovered() {
        Stroke::new(1.0, DARK.text_secondary)
    } else {
        Stroke::new(1.0, DARK.border_subtle)
    };
    painter.rect_stroke(rect, rounding, stroke, egui::StrokeKind::Inside);

    // Top-center: Universe / Address
    let top_pos = egui::pos2(rect.center().x, rect.top() + 12.0 * scale);
    painter.text(
        top_pos,
        Align2::CENTER_CENTER,
        format!("{uid}/{addr}"),
        FontId::monospace(10.5 * scale),
        DARK.text_primary,
    );

    // Top-right: Park badge
    if parked {
        painter.text(
            egui::pos2(rect.right() - 4.0 * scale, rect.top() + 4.0 * scale),
            Align2::RIGHT_TOP,
            "P",
            FontId::proportional(10.0 * scale),
            DARK.parked,
        );
    }

    // Top-left: Non-linear curve badge
    if let Some(m) = meta
        && m.curve_id != 0
    {
        painter.text(
            egui::pos2(rect.left() + 4.0 * scale, rect.top() + 4.0 * scale),
            Align2::LEFT_TOP,
            "C",
            FontId::proportional(9.0 * scale),
            DARK.text_muted,
        );
    }

    // Center: Live DMX level
    if level > 0 || parked {
        let lvl_color = if parked {
            DARK.parked
        } else {
            DARK.text_primary
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format_level(level, format),
            FontId::monospace(11.0 * scale),
            lvl_color,
        );
    }

    // Bottom: Circuit + Parameter label
    if let Some(m) = meta {
        let bottom_y = rect.bottom() - 12.0 * scale;
        if m.is_simple_dimmer {
            painter.text(
                egui::pos2(rect.center().x, bottom_y),
                Align2::CENTER_CENTER,
                m.device_id.to_string(),
                FontId::monospace(10.5 * scale),
                DARK.accent,
            );
        } else {
            painter.text(
                egui::pos2(rect.left() + 5.0 * scale, bottom_y),
                Align2::LEFT_CENTER,
                m.device_id.to_string(),
                FontId::monospace(10.0 * scale),
                DARK.accent,
            );
            painter.text(
                egui::pos2(rect.right() - 5.0 * scale, bottom_y),
                Align2::RIGHT_CENTER,
                &m.param_short,
                FontId::proportional(9.0 * scale),
                m.param_color,
            );
        }
    }

    if let Some(m) = meta {
        let pct = ((f32::from(level) / 255.0) * 100.0).round() as u8;
        let tip = format!(
            "Address: {uid}/{addr}\nLevel: {level} ({pct}%)\nCh {}: {} ({})\nCurve: {}{}",
            m.device_id,
            m.device_name,
            m.param_name,
            if m.curve_id == 0 {
                "Linear".to_string()
            } else {
                format!("#{}", m.curve_id)
            },
            if m.parked { "\n[PARKED]" } else { "" }
        );
        let resp = response.on_hover_text(tip);

        if resp.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            if shift {
                if core.selection.contains(m.device_id) {
                    core.selection.remove([m.device_id]);
                } else {
                    core.selection.add([m.device_id]);
                }
            } else {
                core.selection.select([m.device_id]);
            }
        }

        let dev_id = m.device_id;
        let is_parked = m.parked;
        resp.context_menu(|ui| {
            if ui.button(format!("Select Ch {dev_id}")).clicked() {
                core.selection.select([dev_id]);
                ui.close();
            }
            let park_lbl = if is_parked {
                format!("Unpark Ch {dev_id}")
            } else {
                format!("Park Ch {dev_id} at Current")
            };
            if ui.button(park_lbl).clicked() {
                if is_parked {
                    core.show.park.unpark_channel(dev_id);
                } else {
                    let norm = core
                        .show
                        .patch
                        .get(dev_id)
                        .and_then(|d| d.channels.first())
                        .map_or(f32::from(level) / 255.0, |c| c.value);
                    core.show.park.park_channel(dev_id, norm);
                }
                ui.close();
            }
        });
    } else {
        let pct = ((f32::from(level) / 255.0) * 100.0).round() as u8;
        response.on_hover_text(format!(
            "Address: {uid}/{addr}\nLevel: {level} ({pct}%)\nUnpatched"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use olc_devices::{
        ChannelDefinition, DmxAddress, DmxModeDefinition, FixtureDefinition, FixtureType,
        LightingDevice,
    };

    #[test]
    fn builds_address_index_and_applies_filters() {
        let mut core = CoreApp::default();
        let def = FixtureDefinition {
            manufacturer: "Test".into(),
            model: "LED Spot".into(),
            fixture_type: FixtureType::LedPar,
            dmx_modes: vec![DmxModeDefinition {
                name: "2ch".into(),
                description: String::new(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                    ChannelDefinition::simple(ChannelType::Red, 1, "Red", 0, 255),
                ],
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 25.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        };
        let dev = LightingDevice::from_definition(
            10,
            "LED Spot",
            &def,
            Some("2ch"),
            Some(DmxAddress::new(2, 5).expect("valid addr")),
        )
        .expect("create device");
        core.show.patch.add_device(dev).expect("add device");
        core.show.park.park_channel(10, 0.5);

        let index = build_address_index(&core);
        let m0 = index.get(&(2, 5)).expect("intensity slot");
        let m1 = index.get(&(2, 6)).expect("red slot");
        assert_eq!(m0.device_id, 10);
        assert!(!m0.is_simple_dimmer);
        assert!(m0.parked);
        assert_eq!(m1.param_name, "Red");

        assert!(matches_filters(
            2,
            5,
            0,
            Some(m0),
            DmxMonitorFilter::Patched,
            ""
        ));
        assert!(!matches_filters(
            2,
            7,
            0,
            None,
            DmxMonitorFilter::Patched,
            ""
        ));
        assert!(matches_filters(
            2,
            5,
            128,
            Some(m0),
            DmxMonitorFilter::Active,
            ""
        ));
        assert!(!matches_filters(
            2,
            5,
            0,
            Some(m0),
            DmxMonitorFilter::Active,
            ""
        ));
        assert!(matches_filters(
            2,
            5,
            0,
            Some(m0),
            DmxMonitorFilter::Parked,
            ""
        ));
        assert!(matches_filters(
            2,
            6,
            0,
            Some(m1),
            DmxMonitorFilter::All,
            "led"
        ));
        assert!(!matches_filters(
            2,
            6,
            0,
            Some(m1),
            DmxMonitorFilter::All,
            "strobe"
        ));
        assert_eq!(format_level(255, DmxMonitorFormat::Percent), "100%");
        assert_eq!(format_level(255, DmxMonitorFormat::Dmx255), "255");
    }
}
