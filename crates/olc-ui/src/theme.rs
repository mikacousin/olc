//! Calibrated dark-room console design system and semantic lighting color tokens.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};

const EMBEDDED_SANS_FONT: &[u8] = include_bytes!("../../viz-app/assets/fonts/NotoSans-Regular.ttf");
const EMBEDDED_MONO_FONT: &[u8] =
    include_bytes!("../../viz-app/assets/fonts/JetBrainsMonoNL-Regular.ttf");

/// Semantic color tokens for dark-room console UI and lighting state indicators.
#[derive(Debug, Clone, Copy)]
pub struct ConsoleTheme {
    pub bg_window: Color32,
    pub bg_panel: Color32,
    pub bg_surface: Color32,
    pub bg_card: Color32,
    pub bg_control: Color32,
    pub bg_control_hover: Color32,
    pub bg_control_active: Color32,
    pub bg_input: Color32,

    pub border_subtle: Color32,
    pub border_control: Color32,
    pub border_hover: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    pub accent: Color32,
    pub accent_fill: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,

    // Pro lighting console semantic colors
    pub tracking_up: Color32,
    pub tracking_down: Color32,
    pub tracking_tracked: Color32,
    pub tracking_blocked: Color32,
    pub manual: Color32,
    pub parked: Color32,
    pub selected: Color32,
}

/// Calibrated dark-room slate theme for dimly lit lighting booths.
pub const DARK: ConsoleTheme = ConsoleTheme {
    bg_window: Color32::from_rgb(18, 20, 25),
    bg_panel: Color32::from_rgb(24, 27, 33),
    bg_surface: Color32::from_rgb(28, 31, 38),
    bg_card: Color32::from_rgb(33, 37, 45),
    bg_control: Color32::from_rgb(40, 45, 55),
    bg_control_hover: Color32::from_rgb(52, 59, 72),
    bg_control_active: Color32::from_rgb(64, 73, 88),
    bg_input: Color32::from_rgb(15, 17, 22),

    border_subtle: Color32::from_rgb(44, 49, 59),
    border_control: Color32::from_rgb(58, 65, 78),
    border_hover: Color32::from_rgb(92, 104, 124),

    text_primary: Color32::from_rgb(234, 238, 244),
    text_secondary: Color32::from_rgb(176, 184, 198),
    text_muted: Color32::from_rgb(118, 127, 142),

    accent: Color32::from_rgb(56, 174, 204),
    accent_fill: Color32::from_rgb(30, 88, 106),
    success: Color32::from_rgb(74, 208, 132),
    warning: Color32::from_rgb(242, 188, 76),
    danger: Color32::from_rgb(232, 86, 86),

    tracking_up: Color32::from_rgb(56, 182, 255),
    tracking_down: Color32::from_rgb(61, 214, 140),
    tracking_tracked: Color32::from_rgb(180, 142, 173),
    tracking_blocked: Color32::from_rgb(242, 201, 76),
    manual: Color32::from_rgb(242, 95, 92),
    parked: Color32::from_rgb(245, 158, 11),
    selected: Color32::from_rgb(255, 209, 102),
};

/// Install embedded `Noto Sans` and tabular `JetBrains Mono NL` fonts into `ctx`.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    fonts.font_data.insert(
        "olc_sans".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(EMBEDDED_SANS_FONT)),
    );
    if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        family.insert(0, "olc_sans".to_owned());
    }

    fonts.font_data.insert(
        "olc_mono".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(EMBEDDED_MONO_FONT)),
    );
    if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        family.insert(0, "olc_mono".to_owned());
    }

    ctx.set_fonts(fonts);
}

/// Build an `egui::Visuals` instance from a [`ConsoleTheme`].
pub fn build_visuals(t: &ConsoleTheme) -> egui::Visuals {
    let mut v = egui::Visuals::dark();

    v.override_text_color = Some(t.text_primary);
    v.weak_text_color = Some(t.text_muted);
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warning;
    v.error_fg_color = t.danger;

    v.panel_fill = t.bg_panel;
    v.window_fill = t.bg_window;
    v.faint_bg_color = t.bg_surface;
    v.extreme_bg_color = t.bg_input;
    v.code_bg_color = t.bg_input;

    v.window_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0, t.border_control);
    v.menu_corner_radius = CornerRadius::same(4);

    v.selection.bg_fill = t.accent_fill;
    v.selection.stroke = Stroke::new(1.0, t.accent);

    v.widgets.noninteractive.bg_fill = t.bg_panel;
    v.widgets.noninteractive.weak_bg_fill = t.bg_panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_secondary);

    v.widgets.inactive.bg_fill = t.bg_control;
    v.widgets.inactive.weak_bg_fill = t.bg_control;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border_control);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text_primary);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);

    v.widgets.hovered.bg_fill = t.bg_control_hover;
    v.widgets.hovered.weak_bg_fill = t.bg_control_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border_hover);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text_primary);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);

    v.widgets.active.bg_fill = t.bg_control_active;
    v.widgets.active.weak_bg_fill = t.bg_control_active;
    v.widgets.active.bg_stroke = Stroke::new(1.5, t.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, t.text_primary);
    v.widgets.active.corner_radius = CornerRadius::same(4);

    v
}

/// Apply embedded fonts, dark-room visuals, and crisp spacing to `ctx`.
pub fn apply_theme(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut style = (*ctx.global_style()).clone();
    style.visuals = build_visuals(&DARK);
    style.spacing.item_spacing = Vec2::new(6.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.interact_size = Vec2::new(36.0, 22.0);
    ctx.set_global_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_tokens_and_fonts_are_valid() {
        let v = build_visuals(&DARK);
        assert_eq!(v.panel_fill, DARK.bg_panel);
        assert_eq!(v.window_fill, DARK.bg_window);
        assert_eq!(v.selection.bg_fill, DARK.accent_fill);

        for bytes in [EMBEDDED_SANS_FONT, EMBEDDED_MONO_FONT] {
            assert!(bytes.len() > 10_000);
            let sig = &bytes[..4];
            assert!(sig == [0x00, 0x01, 0x00, 0x00] || sig == b"OTTO");
        }
    }
}
