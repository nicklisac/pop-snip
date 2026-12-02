use std::path::PathBuf;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals,
};

/// Authentic COSMIC Desktop theme tokens loaded live from `~/.config/cosmic/...`.
#[derive(Debug, Clone)]
pub struct CosmicTheme {
    pub is_dark: bool,
    pub frosted_windows: bool,
    pub bg: Color32,
    pub canvas_bg: Color32,
    pub primary_bg: Color32,
    pub header_bg: Color32,
    pub secondary_bg: Color32,
    pub component_bg: Color32,
    pub component_hover: Color32,
    pub component_pressed: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub divider: Color32,
    pub radius_s: u8,
    pub radius_m: u8,
}

impl Default for CosmicTheme {
    fn default() -> Self {
        Self::cosmic_dark_default()
    }
}

impl CosmicTheme {
    fn cosmic_dark_default() -> Self {
        Self {
            is_dark: true,
            frosted_windows: false,
            bg: Color32::from_rgb(0x1B, 0x1B, 0x1B),
            canvas_bg: Color32::from_rgb(0x1B, 0x1B, 0x1B),
            primary_bg: Color32::from_rgb(0x27, 0x27, 0x27),
            header_bg: Color32::from_rgb(0x27, 0x27, 0x27),
            secondary_bg: Color32::from_rgb(0x34, 0x34, 0x34),
            component_bg: Color32::from_rgb(0x3B, 0x3B, 0x3B),
            component_hover: Color32::from_rgb(0x4F, 0x4F, 0x4F),
            component_pressed: Color32::from_rgb(0x5E, 0x5E, 0x5E),
            accent: Color32::from_rgb(0x63, 0xD0, 0xDF),
            accent_hover: Color32::from_rgb(0x63, 0xBA, 0xC6),
            on_accent: Color32::from_rgb(0x00, 0x00, 0x00),
            text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            text_muted: Color32::from_rgb(0xBE, 0xBE, 0xBE),
            divider: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
            radius_s: 8,
            radius_m: 10,
        }
    }

    fn cosmic_light_default() -> Self {
        Self {
            is_dark: false,
            frosted_windows: false,
            bg: Color32::from_rgb(0xF6, 0xF6, 0xF6),
            canvas_bg: Color32::from_rgb(0xF6, 0xF6, 0xF6),
            primary_bg: Color32::from_rgb(0xE8, 0xE8, 0xE8),
            header_bg: Color32::from_rgb(0xE8, 0xE8, 0xE8),
            secondary_bg: Color32::from_rgb(0xDC, 0xDC, 0xDC),
            component_bg: Color32::from_rgb(0xD2, 0xD2, 0xD2),
            component_hover: Color32::from_rgb(0xC2, 0xC2, 0xC2),
            component_pressed: Color32::from_rgb(0xB0, 0xB0, 0xB0),
            accent: Color32::from_rgb(0x00, 0x7A, 0x8C),
            accent_hover: Color32::from_rgb(0x00, 0x66, 0x75),
            on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            text: Color32::from_rgb(0x1B, 0x1B, 0x1B),
            text_muted: Color32::from_rgb(0x58, 0x58, 0x58),
            divider: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
            radius_s: 8,
            radius_m: 10,
        }
    }

    /// Load the user's active COSMIC theme from `~/.config/cosmic`.
    pub fn load_from_cosmic() -> Self {
        let Some(cfg_dir) = dirs::config_dir() else {
            return Self::cosmic_dark_default();
        };
        let cosmic_dir = cfg_dir.join("cosmic");

        let is_dark =
            std::fs::read_to_string(cosmic_dir.join("com.system76.CosmicTheme.Mode/v1/is_dark"))
                .map(|s| s.trim() != "false")
                .unwrap_or(true);

        let mut theme = if is_dark {
            Self::cosmic_dark_default()
        } else {
            Self::cosmic_light_default()
        };

        let variant = if is_dark {
            "com.system76.CosmicTheme.Dark/v2"
        } else {
            "com.system76.CosmicTheme.Light/v2"
        };
        let dir = cosmic_dir.join(variant);

        if let Ok(text) = std::fs::read_to_string(dir.join("accent")) {
            if let Some(c) = extract_hex_field(&text, "base") {
                theme.accent = c;
            }
            if let Some(c) = extract_hex_field(&text, "hover") {
                theme.accent_hover = c;
            }
            if let Some(c) = extract_hex_field(&text, "on") {
                theme.on_accent = c;
            }
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("background")) {
            if let Some(c) = extract_hex_field(&text, "base") {
                theme.bg = c;
            }
            if let Some(c) = extract_hex_field(&text, "on") {
                theme.text = c;
            }
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("primary")) {
            if let Some(c) = extract_hex_field(&text, "base") {
                theme.primary_bg = c;
            }
            if let Some(c) = extract_hex_field(&text, "hover") {
                theme.component_hover = c;
            }
            if let Some(c) = extract_hex_field(&text, "pressed") {
                theme.component_pressed = c;
            }
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("secondary")) {
            if let Some(c) = extract_hex_field(&text, "base") {
                theme.secondary_bg = c;
            }
            if let Some(c) = extract_hex_field(&text, "component_base").or_else(|| {
                text.split("component:")
                    .nth(1)
                    .and_then(|sub| extract_hex_field(sub, "base"))
            }) {
                theme.component_bg = c;
            }
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("corner_radii")) {
            if let Some(r) = extract_first_radius(&text, "radius_s") {
                theme.radius_s = r.clamp(2, 16);
            }
            if let Some(r) = extract_first_radius(&text, "radius_m") {
                theme.radius_m = r.clamp(4, 18);
            }
        }

        // Load COSMIC frosted glass window settings
        theme.frosted_windows = std::fs::read_to_string(dir.join("frosted_windows"))
            .map(|s| s.trim() == "true")
            .unwrap_or(false);

        if theme.frosted_windows {
            let frosted_bg = std::fs::read_to_string(dir.join("transparent_background"))
                .ok()
                .and_then(|t| extract_hex_field(&t, "base"))
                .unwrap_or_else(|| {
                    Color32::from_rgba_unmultiplied(theme.bg.r(), theme.bg.g(), theme.bg.b(), 194)
                });
            theme.canvas_bg = frosted_bg;
            // Slightly denser frosted tint for the header/status bar so toolbar controls stay crisp
            let hdr_alpha = frosted_bg.a().saturating_add(24).min(230);
            theme.header_bg = Color32::from_rgba_unmultiplied(
                theme.primary_bg.r(),
                theme.primary_bg.g(),
                theme.primary_bg.b(),
                hdr_alpha,
            );
        } else {
            theme.canvas_bg = theme.bg;
            theme.header_bg = theme.primary_bg;
        }

        theme
    }

    /// Return the COSMIC accent color in little-endian Wayland ARGB8888 `[B, G, R, A]` format
    /// for the fullscreen layer-shell selection overlay.
    pub fn accent_bgra(&self) -> [u8; 4] {
        [self.accent.b(), self.accent.g(), self.accent.r(), 0xFF]
    }

    /// Apply COSMIC visuals, spacing, and Fira Sans system font to an `egui::Context`.
    pub fn apply_to_egui(&self, ctx: &egui::Context) {
        install_cosmic_fonts(ctx);

        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        let r_s = CornerRadius::same(self.radius_s);
        let r_m = CornerRadius::same(self.radius_m);

        visuals.panel_fill = self.bg;
        visuals.window_fill = self.primary_bg;
        visuals.faint_bg_color = self.primary_bg;
        visuals.extreme_bg_color = self.bg;
        visuals.override_text_color = Some(self.text);
        visuals.window_corner_radius = r_m;
        visuals.menu_corner_radius = r_s;
        visuals.window_stroke = Stroke::new(1.0_f32, self.divider);
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(110),
        };

        // Selection highlight uses COSMIC accent
        visuals.selection.bg_fill =
            Color32::from_rgba_unmultiplied(self.accent.r(), self.accent.g(), self.accent.b(), 48);
        visuals.selection.stroke = Stroke::new(1.5_f32, self.accent);

        // Non-interactive widgets
        visuals.widgets.noninteractive.bg_fill = self.primary_bg;
        visuals.widgets.noninteractive.weak_bg_fill = self.primary_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.divider);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_muted);
        visuals.widgets.noninteractive.corner_radius = r_s;

        // Inactive buttons/combos
        visuals.widgets.inactive.bg_fill = self.component_bg;
        visuals.widgets.inactive.weak_bg_fill = self.component_bg;
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text);
        visuals.widgets.inactive.corner_radius = r_s;

        // Hovered widgets
        visuals.widgets.hovered.bg_fill = self.component_hover;
        visuals.widgets.hovered.weak_bg_fill = self.component_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.divider);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text);
        visuals.widgets.hovered.corner_radius = r_s;
        visuals.widgets.hovered.expansion = 0.0;

        // Pressed / active widgets
        visuals.widgets.active.bg_fill = self.component_pressed;
        visuals.widgets.active.weak_bg_fill = self.component_pressed;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text);
        visuals.widgets.active.corner_radius = r_s;
        visuals.widgets.active.expansion = 0.0;

        // Open ComboBox
        visuals.widgets.open.bg_fill = self.component_hover;
        visuals.widgets.open.weak_bg_fill = self.component_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text);
        visuals.widgets.open.corner_radius = r_s;

        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.combo_height = 180.0;
        style.spacing.interact_size.y = 28.0;
        ctx.set_style(style);
    }
}

fn install_cosmic_fonts(ctx: &egui::Context) {
    let candidates = [
        "/usr/share/fonts/opentype/fira/FiraSans-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for path in candidates {
        let p = PathBuf::from(path);
        if let Ok(bytes) = std::fs::read(&p) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("cosmic_sans".to_owned(), FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                fam.insert(0, "cosmic_sans".to_owned());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}

fn extract_hex_field(ron: &str, key: &str) -> Option<Color32> {
    let needle = format!("{key}:");
    let pos = ron.find(&needle)?;
    let rest = &ron[pos + needle.len()..];
    let q1 = rest.find('"')?;
    let after = &rest[q1 + 1..];
    let q2 = after.find('"')?;
    parse_hex_color(&after[..q2])
}

fn parse_hex_color(hex: &str) -> Option<Color32> {
    let h = hex.trim().strip_prefix('#')?;
    if h.len() == 6 {
        let r = u8::from_str_radix(&h[0..2], 16).ok()?;
        let g = u8::from_str_radix(&h[2..4], 16).ok()?;
        let b = u8::from_str_radix(&h[4..6], 16).ok()?;
        Some(Color32::from_rgb(r, g, b))
    } else if h.len() == 8 {
        let r = u8::from_str_radix(&h[0..2], 16).ok()?;
        let g = u8::from_str_radix(&h[2..4], 16).ok()?;
        let b = u8::from_str_radix(&h[4..6], 16).ok()?;
        let a = u8::from_str_radix(&h[6..8], 16).ok()?;
        Some(Color32::from_rgba_unmultiplied(r, g, b, a))
    } else {
        None
    }
}

fn extract_first_radius(ron: &str, key: &str) -> Option<u8> {
    let needle = format!("{key}:");
    let pos = ron.find(&needle)?;
    let rest = &ron[pos + needle.len()..];
    let p1 = rest.find('(')?;
    let after = &rest[p1 + 1..];
    let comma = after.find(',')?;
    let val: f32 = after[..comma].trim().parse().ok()?;
    Some(val.round() as u8)
}
