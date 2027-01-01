//! Moving-light Device Inspector with Lead/Align/Rel, permanent Intensity bar,
//! vector 2D Pan/Tilt pad (Center/Flip/Fan), contextual Beam & Gobo Wheel slots,
//! and IFCB rotary encoders with canonical attribute keys.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::{ArbitratedOutput, CoreApp};
use olc_devices::ChannelType;

use crate::theme::DARK;

/// Filter tab for the IFCB rotary encoder bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    All,
    Focus,
    Color,
    Beam,
    Control,
}

/// Attribute category for targeted `Home` operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeCategory {
    Position,
    Color,
    Beam,
}

/// Persistent UI state for [`show_device_inspector`].
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInspectorState {
    pub lead_index: usize,
    pub relative_mode: bool,
    pub active_tab: InspectorTab,
    pub fan_pan: f32,
    pub fan_tilt: f32,
    pub fan_symmetric: bool,
}

impl Default for DeviceInspectorState {
    fn default() -> Self {
        Self {
            lead_index: 0,
            relative_mode: false,
            active_tab: InspectorTab::All,
            fan_pan: 0.25,
            fan_tilt: 0.0,
            fan_symmetric: true,
        }
    }
}

/// Map a [`ChannelType`] to its canonical engine attribute key (`"pan"`, `"gobo"`, etc.).
pub fn canonical_attr_key(ctype: ChannelType, label: &str) -> String {
    match ctype {
        ChannelType::Intensity => "intensity".into(),
        ChannelType::Pan => "pan".into(),
        ChannelType::Tilt => "tilt".into(),
        ChannelType::Red => "red".into(),
        ChannelType::Green => "green".into(),
        ChannelType::Blue => "blue".into(),
        ChannelType::White => "white".into(),
        ChannelType::Amber => "amber".into(),
        ChannelType::Lime => "lime".into(),
        ChannelType::Cyan => "cyan".into(),
        ChannelType::Indigo => "indigo".into(),
        ChannelType::Magenta => "magenta".into(),
        ChannelType::Yellow => "yellow".into(),
        ChannelType::ColorWheel => "color_wheel".into(),
        ChannelType::GoboWheel => "gobo".into(),
        ChannelType::Strobe => "strobe".into(),
        ChannelType::StrobeDuration => "strobe_duration".into(),
        ChannelType::Zoom => "zoom".into(),
        ChannelType::Focus => "focus".into(),
        ChannelType::Iris => "iris".into(),
        ChannelType::Prism => "prism".into(),
        ChannelType::Frost => "frost".into(),
        ChannelType::ColorTemp => "color_temp".into(),
        ChannelType::Macro => "macro".into(),
        ChannelType::Reset => "reset".into(),
        ChannelType::Generic => label.trim().to_ascii_lowercase(),
    }
}

fn category_accent(ctype: ChannelType) -> Color32 {
    if ctype == ChannelType::Intensity {
        Color32::from_rgb(245, 185, 52)
    } else if ctype.is_position() {
        Color32::from_rgb(56, 195, 224)
    } else if ctype.is_color() || matches!(ctype, ChannelType::ColorWheel | ChannelType::ColorTemp)
    {
        Color32::from_rgb(225, 110, 210)
    } else if ctype.is_beam() {
        Color32::from_rgb(95, 155, 240)
    } else {
        DARK.text_secondary
    }
}

/// Reset non-intensity attributes on all currently selected channels using patched
/// `default_value`s (or standard moving-light defaults if unpatched).
pub fn apply_home(core: &mut CoreApp) {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        let patched_defaults: Vec<(String, f32)> = core
            .show
            .patch
            .get(ch)
            .map(|dev| {
                dev.channels
                    .iter()
                    .filter(|c| c.channel_type != ChannelType::Intensity)
                    .map(|c| {
                        (
                            canonical_attr_key(c.channel_type, &c.label),
                            c.default_value,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        if patched_defaults.is_empty() {
            for (k, v) in [
                ("pan", 0.5),
                ("tilt", 0.5),
                ("zoom", 0.5),
                ("focus", 0.5),
                ("iris", 1.0),
                ("strobe", 0.0),
                ("frost", 0.0),
                ("prism", 0.0),
                ("gobo", 0.0),
            ] {
                core.live.set_attr(ch, k, v);
            }
        } else {
            for (key, val) in patched_defaults {
                core.live.set_attr(ch, key, val);
            }
        }
    }
}

/// Reset only `category` (`Position`, `Color`, or `Beam`) attributes on the current selection.
pub fn apply_home_category(core: &mut CoreApp, category: HomeCategory) {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        let patched: Vec<(String, f32)> = core
            .show
            .patch
            .get(ch)
            .map(|dev| {
                dev.channels
                    .iter()
                    .filter(|c| match category {
                        HomeCategory::Position => c.channel_type.is_position(),
                        HomeCategory::Color => {
                            c.channel_type.is_color()
                                || matches!(
                                    c.channel_type,
                                    ChannelType::ColorWheel | ChannelType::ColorTemp
                                )
                        }
                        HomeCategory::Beam => c.channel_type.is_beam(),
                    })
                    .map(|c| {
                        (
                            canonical_attr_key(c.channel_type, &c.label),
                            c.default_value,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        if !patched.is_empty() {
            for (key, val) in patched {
                core.live.set_attr(ch, key, val);
            }
        } else if core.show.patch.get(ch).is_none() {
            let fallback: &[(&str, f32)] = match category {
                HomeCategory::Position => &[("pan", 0.5), ("tilt", 0.5)],
                HomeCategory::Color => &[("red", 1.0), ("green", 1.0), ("blue", 1.0)],
                HomeCategory::Beam => &[
                    ("zoom", 0.5),
                    ("focus", 0.5),
                    ("iris", 1.0),
                    ("strobe", 0.0),
                    ("gobo", 0.0),
                ],
            };
            for &(k, v) in fallback {
                core.live.set_attr(ch, k, v);
            }
        }
    }
}

/// Home all attributes and bring selected channels to full open white (`intensity=1.0`, RGB=`1.0`).
pub fn apply_locate(core: &mut CoreApp) {
    apply_home(core);
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        core.live.set_intensity(ch, 1.0);
        core.live.set_attr(ch, "red", 1.0);
        core.live.set_attr(ch, "green", 1.0);
        core.live.set_attr(ch, "blue", 1.0);
    }
}

/// Copy `lead_ch`'s live intensity and attributes onto all other selected channels.
pub fn align_selection_to_lead(core: &mut CoreApp, lead_ch: u32) -> usize {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    if targets.len() < 2 {
        return 0;
    }
    let out = core.arbitrate();
    let lead_int = out.channels.get(&lead_ch).copied();
    let lead_attrs = out.attributes.get(&lead_ch).cloned().unwrap_or_default();
    let mut aligned = 0usize;
    for ch in targets {
        if ch == lead_ch {
            continue;
        }
        if let Some(lvl) = lead_int {
            core.live.set_intensity(ch, lvl);
        }
        for (k, &v) in &lead_attrs {
            core.live.set_attr(ch, k, v);
        }
        aligned += 1;
    }
    aligned
}

/// Flip Pan (+180° / +0.5 wrap) and invert Tilt (`1.0 - tilt`) across selected channels.
pub fn apply_pan_tilt_flip(core: &mut CoreApp) {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    let out = core.arbitrate();
    for ch in targets {
        let attrs = out.attributes.get(&ch);
        let pan = attrs.and_then(|m| m.get("pan").copied()).unwrap_or(0.5);
        let tilt = attrs.and_then(|m| m.get("tilt").copied()).unwrap_or(0.5);
        core.live.set_attr(ch, "pan", (pan + 0.5).rem_euclid(1.0));
        core.live.set_attr(ch, "tilt", (1.0 - tilt).clamp(0.0, 1.0));
    }
}

/// Fan Pan and Tilt across selected channels (`linear` or `symmetric` wings around lead values).
pub fn apply_pan_tilt_fan(
    core: &mut CoreApp,
    lead_pan: f32,
    lead_tilt: f32,
    pan_spread: f32,
    tilt_spread: f32,
    symmetric: bool,
) -> usize {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    let count = targets.len();
    if count < 2 {
        return 0;
    }
    for (i, &ch) in targets.iter().enumerate() {
        let u = i as f32 / (count - 1) as f32;
        let f_pan = 2.0 * u - 1.0;
        let f_tilt = if symmetric {
            1.0 - (2.0 * u - 1.0).abs()
        } else {
            2.0 * u - 1.0
        };
        core.live
            .set_attr(ch, "pan", (lead_pan + pan_spread * f_pan).clamp(0.0, 1.0));
        core.live.set_attr(
            ch,
            "tilt",
            (lead_tilt + tilt_spread * f_tilt).clamp(0.0, 1.0),
        );
    }
    count
}

fn apply_attr_edit(
    core: &mut CoreApp,
    targets: &[u32],
    out: &ArbitratedOutput,
    key: &str,
    new_val: f32,
    old_val: f32,
    relative_mode: bool,
) {
    if relative_mode {
        let delta = new_val - old_val;
        for &ch in targets {
            let cur = out
                .attributes
                .get(&ch)
                .and_then(|m| m.get(key).copied())
                .unwrap_or(old_val);
            core.live.set_attr(ch, key, (cur + delta).clamp(0.0, 1.0));
        }
    } else {
        for &ch in targets {
            core.live.set_attr(ch, key, new_val.clamp(0.0, 1.0));
        }
    }
}

fn apply_intensity_edit(
    core: &mut CoreApp,
    targets: &[u32],
    out: &ArbitratedOutput,
    new_val: f32,
    old_val: f32,
    relative_mode: bool,
) {
    if relative_mode {
        let delta = new_val - old_val;
        for &ch in targets {
            let cur = out.channels.get(&ch).copied().unwrap_or(old_val);
            core.live.set_intensity(ch, (cur + delta).clamp(0.0, 1.0));
        }
    } else {
        for &ch in targets {
            core.live.set_intensity(ch, new_val.clamp(0.0, 1.0));
        }
    }
}

fn draw_rotary_encoder(
    ui: &mut egui::Ui,
    label: &str,
    value: f32,
    default_value: f32,
    accent: Color32,
) -> (f32, bool) {
    let mut out = value.clamp(0.0, 1.0);
    let mut changed = false;
    ui.vertical_centered(|ui| {
        ui.set_width(72.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::click_and_drag());
        if resp.double_clicked() {
            out = default_value.clamp(0.0, 1.0);
            changed = true;
        } else if resp.dragged() {
            let step = if ui.input(|i| i.modifiers.shift) {
                0.001
            } else {
                0.005
            };
            out = (out - resp.drag_delta().y * step).clamp(0.0, 1.0);
            changed = true;
        }
        let painter = ui.painter_at(rect);
        let c = rect.center();
        let r = 18.0;
        painter.circle_filled(c, r, DARK.bg_card);
        painter.circle_stroke(c, r, Stroke::new(1.2, DARK.border_control));
        let start_ang = -std::f32::consts::FRAC_PI_4 * 5.0;
        let sweep = std::f32::consts::FRAC_PI_2 * 3.0;
        let steps = 20;
        let active_steps = ((steps as f32) * out).round() as usize;
        if active_steps > 0 {
            let pts: Vec<Pos2> = (0..=active_steps)
                .map(|i| {
                    let a = start_ang + sweep * (i as f32 / steps as f32);
                    Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(pts, Stroke::new(2.5, accent)));
        }
        let ang = start_ang + sweep * out;
        painter.line_segment(
            [
                c,
                Pos2::new(c.x + (r - 4.0) * ang.cos(), c.y + (r - 4.0) * ang.sin()),
            ],
            Stroke::new(2.0, DARK.text_primary),
        );
        ui.label(
            RichText::new(format!("{:.0}%", out * 100.0))
                .monospace()
                .small()
                .color(accent),
        );
        ui.label(RichText::new(label).small().color(DARK.text_secondary))
            .on_hover_text("Drag to adjust · Shift+Drag for fine · Double-click for Home");
    });
    (out, changed)
}

/// Draw a custom 2D Pan/Tilt vector pad (`180x180`), returning `true` if modified.
pub fn draw_pan_tilt_pad(ui: &mut egui::Ui, pan: &mut f32, tilt: &mut f32) -> bool {
    draw_pan_tilt_pad_multi(ui, pan, tilt, &[])
}

fn draw_pan_tilt_pad_multi(
    ui: &mut egui::Ui,
    pan: &mut f32,
    tilt: &mut f32,
    multi_points: &[(f32, f32)],
) -> bool {
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(180.0), Sense::click_and_drag());

    let fine = ui.input(|i| i.modifiers.shift);
    if resp.double_clicked() {
        *pan = 0.5;
        *tilt = 0.5;
        changed = true;
    } else if fine && resp.dragged() {
        let d = resp.drag_delta();
        *pan = (*pan + (d.x / rect.width()) * 0.2).clamp(0.0, 1.0);
        *tilt = (*tilt - (d.y / rect.height()) * 0.2).clamp(0.0, 1.0);
        changed = true;
    } else if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        *pan = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        *tilt = ((rect.bottom() - pos.y) / rect.height()).clamp(0.0, 1.0);
        changed = true;
    }

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(5),
        DARK.bg_input,
        Stroke::new(1.0, DARK.border_control),
        egui::StrokeKind::Inside,
    );

    for i in 1..4 {
        let frac = i as f32 * 0.25;
        let stroke = Stroke::new(
            1.0,
            if i == 2 {
                DARK.border_hover
            } else {
                DARK.border_subtle
            },
        );
        let x = rect.left() + frac * rect.width();
        let y = rect.top() + frac * rect.height();
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            stroke,
        );
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            stroke,
        );
    }

    // Multi-fixture secondary dots
    for &(fp, ft) in multi_points {
        let pt = Pos2::new(
            rect.left() + fp.clamp(0.0, 1.0) * rect.width(),
            rect.bottom() - ft.clamp(0.0, 1.0) * rect.height(),
        );
        painter.circle(
            pt,
            3.0,
            Color32::from_rgb(64, 230, 250),
            Stroke::new(1.0, Color32::WHITE),
        );
    }

    let target = Pos2::new(
        rect.left() + pan.clamp(0.0, 1.0) * rect.width(),
        rect.bottom() - tilt.clamp(0.0, 1.0) * rect.height(),
    );
    painter.line_segment(
        [
            Pos2::new(target.x, rect.top()),
            Pos2::new(target.x, rect.bottom()),
        ],
        Stroke::new(1.0, DARK.accent_fill),
    );
    painter.line_segment(
        [
            Pos2::new(rect.left(), target.y),
            Pos2::new(rect.right(), target.y),
        ],
        Stroke::new(1.0, DARK.accent_fill),
    );
    painter.circle_filled(target, 6.5, DARK.bg_window);
    painter.circle_stroke(target, 6.5, Stroke::new(2.0, DARK.selected));
    painter.circle_filled(target, 2.5, DARK.tracking_up);

    let _ = Rect::NOTHING;
    painter.text(
        egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        format!("Pan {:.0}%  Tilt {:.0}%", *pan * 100.0, *tilt * 100.0),
        egui::FontId::monospace(10.0),
        DARK.text_secondary,
    );

    changed
}

struct SelectionCapabilities {
    any_patched: bool,
    has_pan_tilt: bool,
    has_zoom: bool,
    has_focus: bool,
    has_iris: bool,
    has_strobe: bool,
    has_frost: bool,
    has_prism: bool,
    has_gobo: bool,
}

fn inspect_selection_capabilities(core: &CoreApp, targets: &[u32]) -> SelectionCapabilities {
    let mut caps = SelectionCapabilities {
        any_patched: false,
        has_pan_tilt: false,
        has_zoom: false,
        has_focus: false,
        has_iris: false,
        has_strobe: false,
        has_frost: false,
        has_prism: false,
        has_gobo: false,
    };
    for &ch in targets {
        if let Some(dev) = core.show.patch.get(ch) {
            caps.any_patched = true;
            for c in &dev.channels {
                match c.channel_type {
                    ChannelType::Pan | ChannelType::Tilt => caps.has_pan_tilt = true,
                    ChannelType::Zoom => caps.has_zoom = true,
                    ChannelType::Focus => caps.has_focus = true,
                    ChannelType::Iris => caps.has_iris = true,
                    ChannelType::Strobe | ChannelType::StrobeDuration => caps.has_strobe = true,
                    ChannelType::Frost => caps.has_frost = true,
                    ChannelType::Prism => caps.has_prism = true,
                    ChannelType::GoboWheel => caps.has_gobo = true,
                    _ => {}
                }
            }
        }
    }
    caps
}

fn draw_percent_slider(ui: &mut egui::Ui, label: &str, val: &mut f32, fine: bool) -> (f32, bool) {
    let old = *val;
    let mut pct = *val * 100.0;
    let resp = ui.add(
        egui::Slider::new(&mut pct, 0.0..=100.0)
            .text(label)
            .suffix("%")
            .fixed_decimals(0),
    );
    if resp.changed() {
        let next = (pct / 100.0).clamp(0.0, 1.0);
        *val = if fine {
            (old + (next - old) * 0.2).clamp(0.0, 1.0)
        } else {
            next
        };
        return (old, true);
    }
    (old, false)
}

/// Render the IFCB Device Inspector view for the current channel selection.
pub fn show_device_inspector(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut DeviceInspectorState,
) {
    let targets = core.selection.as_slice().to_vec();

    if targets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("No channels selected")
                    .strong()
                    .color(DARK.text_muted),
            );
            ui.separator();
            ui.add_enabled(false, egui::Button::new("Home"));
            ui.add_enabled(false, egui::Button::new("Locate"));
        });
        ui.separator();
        ui.label(
            RichText::new(
                "Select one or more fixtures to edit Intensity, Pan/Tilt, Beam, and Gobos.",
            )
            .color(DARK.text_muted),
        );
        return;
    }

    if state.lead_index >= targets.len() {
        state.lead_index = 0;
    }
    let lead_ch = targets[state.lead_index];
    let lead_name = if let Some(dev) = core.show.patch.get(lead_ch) {
        let mfr_mod = format!("{} {}", dev.manufacturer, dev.model)
            .trim()
            .to_string();
        if mfr_mod.is_empty() {
            format!("Ch {lead_ch} — {}", dev.name)
        } else {
            format!("Ch {lead_ch} — {mfr_mod}")
        }
    } else {
        format!("Ch {lead_ch}")
    };

    // 1. Pro Header: Selection, Lead < > + Align, Rel/Abs, Home, Locate
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{} ch", targets.len()))
                .strong()
                .color(DARK.accent),
        );
        ui.separator();
        ui.label(RichText::new("Lead:").small().color(DARK.text_secondary));
        if ui
            .add_enabled(targets.len() > 1, egui::Button::new("<").small())
            .clicked()
        {
            state.lead_index = if state.lead_index == 0 {
                targets.len() - 1
            } else {
                state.lead_index - 1
            };
        }
        ui.label(RichText::new(&lead_name).strong());
        if ui
            .add_enabled(targets.len() > 1, egui::Button::new(">").small())
            .clicked()
        {
            state.lead_index = (state.lead_index + 1) % targets.len();
        }
        if ui
            .add_enabled(targets.len() > 1, egui::Button::new("Align").small())
            .on_hover_text("Copy Lead Fixture attributes to all selected channels")
            .clicked()
        {
            align_selection_to_lead(core, lead_ch);
        }

        ui.separator();
        let mode_lbl = if state.relative_mode { "Rel" } else { "Abs" };
        if ui
            .selectable_label(state.relative_mode, mode_lbl)
            .on_hover_text("Toggle Relative (delta) vs Absolute parameter edits")
            .clicked()
        {
            state.relative_mode = !state.relative_mode;
        }
        if ui.button("Home").clicked() {
            apply_home(core);
        }
        if ui.button("Locate").clicked() {
            apply_locate(core);
        }
    });

    let out = core.arbitrate();
    let mut intensity = out.channels.get(&lead_ch).copied().unwrap_or(0.0);
    let attrs = out.attributes.get(&lead_ch);
    let mut pan = attrs.and_then(|m| m.get("pan").copied()).unwrap_or(0.5);
    let mut tilt = attrs.and_then(|m| m.get("tilt").copied()).unwrap_or(0.5);
    let mut zoom = attrs.and_then(|m| m.get("zoom").copied()).unwrap_or(0.5);
    let mut focus = attrs.and_then(|m| m.get("focus").copied()).unwrap_or(0.5);
    let mut iris = attrs.and_then(|m| m.get("iris").copied()).unwrap_or(1.0);
    let mut strobe = attrs.and_then(|m| m.get("strobe").copied()).unwrap_or(0.0);
    let mut frost = attrs.and_then(|m| m.get("frost").copied()).unwrap_or(0.0);
    let mut prism = attrs.and_then(|m| m.get("prism").copied()).unwrap_or(0.0);
    let mut gobo = attrs.and_then(|m| m.get("gobo").copied()).unwrap_or(0.0);

    let fine = ui.input(|i| i.modifiers.shift);

    // 2. Permanent Intensity Bar
    ui.horizontal_wrapped(|ui| {
        ui.strong("Intensity:");
        let (old_i, chg_i) = draw_percent_slider(ui, "", &mut intensity, fine);
        if chg_i {
            apply_intensity_edit(core, &targets, &out, intensity, old_i, state.relative_mode);
        }
        for (lbl, v) in [("0%", 0.0), ("50%", 0.5), ("Full", 1.0)] {
            if ui.small_button(lbl).clicked() {
                for &ch in &targets {
                    core.live.set_intensity(ch, v);
                }
            }
        }
    });

    ui.separator();

    let caps = inspect_selection_capabilities(core, &targets);
    let show_pos = caps.has_pan_tilt || !caps.any_patched;
    let show_beam = !caps.any_patched
        || caps.has_zoom
        || caps.has_focus
        || caps.has_iris
        || caps.has_strobe
        || caps.has_frost
        || caps.has_prism
        || caps.has_gobo;

    // 3. Contextual Position | Beam & Gobos section
    if show_pos || show_beam {
        ui.horizontal_top(|ui| {
            if show_pos {
                let multi_pt: Vec<(f32, f32)> = targets
                    .iter()
                    .filter(|&&ch| ch != lead_ch)
                    .map(|&ch| {
                        let a = out.attributes.get(&ch);
                        (
                            a.and_then(|m| m.get("pan").copied()).unwrap_or(0.5),
                            a.and_then(|m| m.get("tilt").copied()).unwrap_or(0.5),
                        )
                    })
                    .collect();
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Position (Pan / Tilt)");
                        if ui.small_button("Center").clicked() {
                            for &ch in &targets {
                                core.live.set_attr(ch, "pan", 0.5);
                                core.live.set_attr(ch, "tilt", 0.5);
                            }
                        }
                        if ui.small_button("Flip").clicked() {
                            apply_pan_tilt_flip(core);
                        }
                        if ui.small_button("Home Pos").clicked() {
                            apply_home_category(core, HomeCategory::Position);
                        }
                    });
                    let (old_p, old_t) = (pan, tilt);
                    if draw_pan_tilt_pad_multi(ui, &mut pan, &mut tilt, &multi_pt) {
                        apply_attr_edit(
                            core,
                            &targets,
                            &out,
                            "pan",
                            pan,
                            old_p,
                            state.relative_mode,
                        );
                        apply_attr_edit(
                            core,
                            &targets,
                            &out,
                            "tilt",
                            tilt,
                            old_t,
                            state.relative_mode,
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Fan:").small().color(DARK.text_secondary));
                        ui.add(
                            egui::DragValue::new(&mut state.fan_pan)
                                .range(-0.5..=0.5)
                                .speed(0.01)
                                .prefix("P:"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut state.fan_tilt)
                                .range(-0.5..=0.5)
                                .speed(0.01)
                                .prefix("T:"),
                        );
                        ui.checkbox(&mut state.fan_symmetric, "Sym");
                        if ui
                            .add_enabled(targets.len() >= 2, egui::Button::new("Apply").small())
                            .clicked()
                        {
                            apply_pan_tilt_fan(
                                core,
                                pan,
                                tilt,
                                state.fan_pan,
                                state.fan_tilt,
                                state.fan_symmetric,
                            );
                        }
                    });
                });

                if show_beam {
                    ui.add_space(12.0);
                }
            }

            if show_beam {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Beam & Optics");
                        if ui.small_button("Home Beam").clicked() {
                            apply_home_category(core, HomeCategory::Beam);
                        }
                        if ui.small_button("Home Color").clicked() {
                            apply_home_category(core, HomeCategory::Color);
                        }
                    });

                    for (show, name, key, val) in [
                        (
                            caps.has_zoom || !caps.any_patched,
                            "Zoom",
                            "zoom",
                            &mut zoom,
                        ),
                        (
                            caps.has_focus || !caps.any_patched,
                            "Focus",
                            "focus",
                            &mut focus,
                        ),
                        (
                            caps.has_iris || !caps.any_patched,
                            "Iris",
                            "iris",
                            &mut iris,
                        ),
                        (
                            caps.has_strobe || !caps.any_patched,
                            "Strobe",
                            "strobe",
                            &mut strobe,
                        ),
                        (caps.has_frost, "Frost", "frost", &mut frost),
                        (caps.has_prism, "Prism", "prism", &mut prism),
                    ] {
                        if show {
                            let (old_v, chg) = draw_percent_slider(ui, name, val, fine);
                            if chg {
                                apply_attr_edit(
                                    core,
                                    &targets,
                                    &out,
                                    key,
                                    *val,
                                    old_v,
                                    state.relative_mode,
                                );
                            }
                        }
                    }

                    if caps.has_gobo || !caps.any_patched {
                        ui.add_space(4.0);
                        ui.strong("Gobo Wheel");
                        let real_slots: Vec<(String, f32)> = core
                            .show
                            .patch
                            .get(lead_ch)
                            .and_then(|dev| {
                                dev.channels
                                    .iter()
                                    .find(|c| c.channel_type == ChannelType::GoboWheel)
                            })
                            .map(|c| {
                                c.ranges
                                    .iter()
                                    .map(|r| {
                                        let mid = ((f32::from(r.dmx_from) + f32::from(r.dmx_to))
                                            * 0.5)
                                            / 255.0;
                                        (r.name.clone(), mid.clamp(0.0, 1.0))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();

                        ui.horizontal_wrapped(|ui| {
                            if real_slots.is_empty() {
                                const FALLBACK_GOBOS: [(&str, f32); 6] = [
                                    ("Open", 0.0),
                                    ("Breakup", 0.2),
                                    ("Dots", 0.4),
                                    ("Lines", 0.6),
                                    ("Star", 0.8),
                                    ("Radial", 1.0),
                                ];
                                for (label, slot_val) in FALLBACK_GOBOS {
                                    let active = (gobo - slot_val).abs() < 0.08;
                                    let btn = egui::Button::new(RichText::new(label).small()).fill(
                                        if active {
                                            DARK.accent_fill
                                        } else {
                                            DARK.bg_control
                                        },
                                    );
                                    if ui.add(btn).clicked() {
                                        gobo = slot_val;
                                        for &ch in &targets {
                                            core.live.set_attr(ch, "gobo", gobo);
                                        }
                                    }
                                }
                            } else {
                                for (label, slot_val) in real_slots {
                                    let active = (gobo - slot_val).abs() < 0.04;
                                    let btn = egui::Button::new(RichText::new(&label).small())
                                        .fill(if active {
                                            DARK.accent_fill
                                        } else {
                                            DARK.bg_control
                                        });
                                    if ui.add(btn).clicked() {
                                        gobo = slot_val;
                                        for &ch in &targets {
                                            core.live.set_attr(ch, "gobo", gobo);
                                        }
                                    }
                                }
                            }
                        });
                    }
                });
            }
        });
    }

    // 4. Dynamic IFCB rotary encoder bank for arbitrary patched/GDTF channels
    if let Some(dev) = core.show.patch.get(lead_ch)
        && !dev.channels.is_empty()
    {
        let dev_channels: Vec<(String, ChannelType, f32)> = dev
            .channels
            .iter()
            .map(|c| (c.label.clone(), c.channel_type, c.default_value))
            .collect();
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("IFCB Encoders:");
            for (t, lbl) in [
                (InspectorTab::All, "All"),
                (InspectorTab::Focus, "Focus"),
                (InspectorTab::Color, "Color"),
                (InspectorTab::Beam, "Beam"),
                (InspectorTab::Control, "Control"),
            ] {
                ui.selectable_value(&mut state.active_tab, t, lbl);
            }
        });

        egui::ScrollArea::vertical()
            .id_salt("dev_insp_encoders_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (lbl, ctype, def_val) in dev_channels {
                        let belongs = match state.active_tab {
                            InspectorTab::All => true,
                            InspectorTab::Focus => matches!(
                                ctype,
                                ChannelType::Pan | ChannelType::Tilt | ChannelType::Intensity
                            ),
                            InspectorTab::Color => {
                                ctype.is_color()
                                    || matches!(
                                        ctype,
                                        ChannelType::ColorWheel | ChannelType::ColorTemp
                                    )
                            }
                            InspectorTab::Beam => ctype.is_beam(),
                            InspectorTab::Control => matches!(
                                ctype,
                                ChannelType::Macro | ChannelType::Reset | ChannelType::Generic
                            ),
                        };
                        if !belongs {
                            continue;
                        }
                        let key = canonical_attr_key(ctype, &lbl);
                        let cur = if ctype == ChannelType::Intensity {
                            intensity
                        } else {
                            attrs.and_then(|m| m.get(&key).copied()).unwrap_or(def_val)
                        };
                        let (next, changed) =
                            draw_rotary_encoder(ui, &lbl, cur, def_val, category_accent(ctype));
                        if changed {
                            if ctype == ChannelType::Intensity {
                                apply_intensity_edit(
                                    core,
                                    &targets,
                                    &out,
                                    next,
                                    cur,
                                    state.relative_mode,
                                );
                            } else {
                                apply_attr_edit(
                                    core,
                                    &targets,
                                    &out,
                                    &key,
                                    next,
                                    cur,
                                    state.relative_mode,
                                );
                            }
                        }
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_and_locate_set_expected_attributes_on_selection() {
        let mut core = CoreApp::default();
        core.selection.select([1, 2]);
        apply_locate(&mut core);
        assert_eq!(core.live.intensity(1), Some(1.0));
        assert_eq!(core.live.attr(1, "pan"), Some(0.5));
        assert_eq!(core.live.attr(2, "red"), Some(1.0));

        core.live.set_attr(1, "pan", 0.9);
        apply_home(&mut core);
        assert_eq!(core.live.attr(1, "pan"), Some(0.5));
    }

    #[test]
    fn canonical_attr_key_maps_standard_and_generic_channels() {
        assert_eq!(canonical_attr_key(ChannelType::Pan, "Pan Coarse"), "pan");
        assert_eq!(canonical_attr_key(ChannelType::GoboWheel, "Gobo1"), "gobo");
        assert_eq!(
            canonical_attr_key(ChannelType::ColorTemp, "CTO"),
            "color_temp"
        );
        assert_eq!(
            canonical_attr_key(ChannelType::Generic, "PrismRot"),
            "prismrot"
        );
    }

    #[test]
    fn align_flip_and_pan_tilt_fan_work_on_selection() {
        let mut core = CoreApp::default();
        core.selection.select([1, 2, 3]);
        core.live.set_intensity(1, 0.8);
        core.live.set_attr(1, "pan", 0.25);
        core.live.set_attr(1, "tilt", 0.30);

        let aligned = align_selection_to_lead(&mut core, 1);
        assert_eq!(aligned, 2);
        assert_eq!(core.live.intensity(3), Some(0.8));
        assert_eq!(core.live.attr(2, "pan"), Some(0.25));

        apply_pan_tilt_flip(&mut core);
        assert!((core.live.attr(1, "pan").unwrap_or(0.0) - 0.75).abs() < 1e-4);
        assert!((core.live.attr(1, "tilt").unwrap_or(0.0) - 0.70).abs() < 1e-4);

        let fanned = apply_pan_tilt_fan(&mut core, 0.5, 0.5, 0.2, 0.2, true);
        assert_eq!(fanned, 3);
        assert!((core.live.attr(1, "pan").unwrap_or(0.0) - 0.3).abs() < 1e-4);
        assert!((core.live.attr(3, "pan").unwrap_or(0.0) - 0.7).abs() < 1e-4);
        assert!((core.live.attr(2, "tilt").unwrap_or(0.0) - 0.7).abs() < 1e-4);
    }

    #[test]
    fn home_uses_patched_default_values_and_category_home_works() {
        use olc_devices::{
            ChannelDefinition, DmxAddress, DmxModeDefinition, FixtureDefinition, FixtureType,
            LightingDevice,
        };

        let mut core = CoreApp::default();
        let def = FixtureDefinition {
            manufacturer: "OLC".into(),
            model: "CustomSpot".into(),
            fixture_type: FixtureType::MovingHead,
            dmx_modes: vec![DmxModeDefinition {
                name: "Std".into(),
                description: String::new(),
                channels: vec![
                    ChannelDefinition::fine16(ChannelType::Pan, 0, "Pan", 0.25, 0.5),
                    ChannelDefinition::simple(ChannelType::Zoom, 2, "Zoom", 204, 255),
                ],
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 20.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        };
        let dev = LightingDevice::from_definition(
            5,
            "Spot 5",
            &def,
            None,
            Some(DmxAddress::new(1, 1).expect("valid addr")),
        )
        .expect("device");
        core.show.patch.add_device(dev).expect("patch");
        core.selection.select([5]);

        core.live.set_attr(5, "pan", 0.9);
        core.live.set_attr(5, "zoom", 0.1);
        apply_home_category(&mut core, HomeCategory::Position);
        assert!((core.live.attr(5, "pan").unwrap_or(0.0) - 0.25).abs() < 1e-4);
        assert!((core.live.attr(5, "zoom").unwrap_or(0.0) - 0.1).abs() < 1e-4);

        apply_home(&mut core);
        assert!((core.live.attr(5, "zoom").unwrap_or(0.0) - 0.8).abs() < 0.01);
    }
}
