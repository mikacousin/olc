//! Unified design tokens and `egui` dark theme for `olc-viz`, inspired by
//! CADCraft's `Tokens` + `WidgetPalette` pattern.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};

/// Semantic color tokens used across `olc-viz` chrome and custom widgets.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub bg_window: Color32,
    pub bg_panel: Color32,
    pub bg_control: Color32,
    pub bg_control_hover: Color32,
    pub bg_control_active: Color32,
    pub bg_input: Color32,
    pub bg_faint: Color32,
    pub bg_card: Color32,

    pub border_subtle: Color32,
    pub border_control: Color32,
    pub border_hover: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    pub accent: Color32,
    pub accent_fill: Color32,
    pub accent_soft: Color32,

    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,

    pub osnap_endpoint: Color32,
    pub osnap_midpoint: Color32,
    pub osnap_nearest: Color32,
}

/// Technical slate-dark theme calibrated for lighting booth / CAD legibility.
pub const DARK: ThemeTokens = ThemeTokens {
    bg_window: Color32::from_rgb(22, 24, 29),
    bg_panel: Color32::from_rgb(28, 31, 37),
    bg_control: Color32::from_rgb(38, 42, 50),
    bg_control_hover: Color32::from_rgb(50, 56, 67),
    bg_control_active: Color32::from_rgb(60, 68, 82),
    bg_input: Color32::from_rgb(18, 20, 25),
    bg_faint: Color32::from_rgb(32, 35, 43),
    bg_card: Color32::from_rgb(36, 39, 47),

    border_subtle: Color32::from_rgb(46, 50, 60),
    border_control: Color32::from_rgb(58, 64, 76),
    border_hover: Color32::from_rgb(88, 98, 118),

    text_primary: Color32::from_rgb(232, 236, 242),
    text_secondary: Color32::from_rgb(176, 183, 196),
    text_muted: Color32::from_rgb(122, 130, 145),

    accent: Color32::from_rgb(56, 168, 192),
    accent_fill: Color32::from_rgb(32, 92, 108),
    accent_soft: Color32::from_rgba_premultiplied(20, 56, 66, 95),

    success: Color32::from_rgb(82, 204, 126),
    warning: Color32::from_rgb(242, 188, 76),
    danger: Color32::from_rgb(228, 92, 92),

    osnap_endpoint: Color32::from_rgb(52, 211, 126),
    osnap_midpoint: Color32::from_rgb(245, 186, 66),
    osnap_nearest: Color32::from_rgb(72, 196, 224),
};

/// Build an `egui::Visuals` instance from a `ThemeTokens` palette.
pub fn build_visuals(t: &ThemeTokens) -> egui::Visuals {
    let mut v = egui::Visuals::dark();

    v.override_text_color = Some(t.text_primary);
    v.weak_text_color = Some(t.text_muted);
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warning;
    v.error_fg_color = t.danger;

    v.panel_fill = t.bg_panel;
    v.window_fill = t.bg_window;
    v.faint_bg_color = t.bg_faint;
    v.extreme_bg_color = t.bg_input;
    v.code_bg_color = t.bg_input;

    v.window_corner_radius = CornerRadius::same(5);
    v.window_stroke = Stroke::new(1.0, t.border_control);
    v.menu_corner_radius = CornerRadius::same(4);

    v.selection.bg_fill = t.accent_fill;
    v.selection.stroke = Stroke::new(1.0, t.accent);

    let r_ctrl = CornerRadius::same(3);

    // Noninteractive (labels, separators, frames)
    v.widgets.noninteractive.bg_fill = t.bg_panel;
    v.widgets.noninteractive.weak_bg_fill = t.bg_panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_secondary);
    v.widgets.noninteractive.corner_radius = r_ctrl;

    // Inactive controls (buttons, combos, drag values)
    v.widgets.inactive.bg_fill = t.bg_control;
    v.widgets.inactive.weak_bg_fill = t.bg_control;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border_control);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text_primary);
    v.widgets.inactive.corner_radius = r_ctrl;

    // Hovered controls
    v.widgets.hovered.bg_fill = t.bg_control_hover;
    v.widgets.hovered.weak_bg_fill = t.bg_control_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border_hover);
    v.widgets.hovered.fg_stroke = Stroke::new(1.2, Color32::WHITE);
    v.widgets.hovered.corner_radius = r_ctrl;
    v.widgets.hovered.expansion = 0.0;

    // Active / pressed controls
    v.widgets.active.bg_fill = t.bg_control_active;
    v.widgets.active.weak_bg_fill = t.bg_control_active;
    v.widgets.active.bg_stroke = Stroke::new(1.2, t.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.4, Color32::WHITE);
    v.widgets.active.corner_radius = r_ctrl;
    v.widgets.active.expansion = 0.0;

    // Open menus / combo boxes
    v.widgets.open.bg_fill = t.bg_control_hover;
    v.widgets.open.weak_bg_fill = t.bg_control_hover;
    v.widgets.open.bg_stroke = Stroke::new(1.0, t.accent);
    v.widgets.open.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.corner_radius = r_ctrl;

    v.striped = true;
    v.slider_trailing_fill = true;

    v
}

const SANS_FONT_CANDIDATES: &[&str] = &[
    "/usr/share/fonts/TTF/Inter-Regular.ttf",
    "/usr/share/fonts/inter/Inter-Regular.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/OTF/FiraSans-Regular.otf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
];

const MONO_FONT_CANDIDATES: &[&str] = &[
    "/usr/share/fonts/TTF/JetBrainsMonoNL-Regular.ttf",
    "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
];

fn load_first_available_font(candidates: &[&str]) -> Option<Vec<u8>> {
    candidates.iter().find_map(|path| std::fs::read(path).ok())
}

/// Install crisp sans-serif UI and tabular monospace fonts if available on the host.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut changed = false;

    if let Some(bytes) = load_first_available_font(SANS_FONT_CANDIDATES) {
        fonts.font_data.insert(
            "olc_sans".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.insert(0, "olc_sans".to_owned());
        }
        changed = true;
    }

    if let Some(bytes) = load_first_available_font(MONO_FONT_CANDIDATES) {
        fonts.font_data.insert(
            "olc_mono".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            family.insert(0, "olc_mono".to_owned());
        }
        changed = true;
    }

    if changed {
        ctx.set_fonts(fonts);
    }
}

/// Apply the unified `olc-viz` dark theme and CAD-oriented spacing to `ctx`.
pub fn apply_theme(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut style = (*ctx.global_style()).clone();
    style.visuals = build_visuals(&DARK);

    style.spacing.item_spacing = Vec2::new(6.0, 5.0);
    style.spacing.button_padding = Vec2::new(7.0, 3.0);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.indent = 14.0;
    style.spacing.interact_size = Vec2::new(36.0, 20.0);

    ctx.set_global_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_visuals_applies_tokens_consistently() {
        let v = build_visuals(&DARK);
        assert_eq!(v.panel_fill, DARK.bg_panel);
        assert_eq!(v.window_fill, DARK.bg_window);
        assert_eq!(v.selection.bg_fill, DARK.accent_fill);
        assert_eq!(v.widgets.inactive.bg_fill, DARK.bg_control);
        assert_eq!(v.widgets.hovered.bg_fill, DARK.bg_control_hover);
        assert_eq!(v.widgets.active.bg_stroke.color, DARK.accent);
        assert_eq!(DARK.bg_card, Color32::from_rgb(36, 39, 47));
    }

    #[test]
    fn missing_font_candidates_return_none_safely() {
        assert!(load_first_available_font(&["/nonexistent/font-does-not-exist.ttf"]).is_none());
    }
}
