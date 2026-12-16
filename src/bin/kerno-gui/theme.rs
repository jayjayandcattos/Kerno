//! Colours, typography and card styling for the Apple-inspired look.
//!
//! Theme-aware: every colour comes from a [`Pal`] built for the current
//! light/dark mode and the accent chosen in settings.

use eframe::egui::{self, Color32, FontId, RichText, Stroke, TextStyle};
use kerno::config::{Config, Density, ACCENTS, DEFAULT_ACCENT};

pub struct Pal {
    pub bg: Color32,
    pub bg_top: Color32,
    pub bg_bottom: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub card_alt: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub bad: Color32,
    pub track: Color32,
}

fn hex(h: &str) -> (u8, u8, u8) {
    let h = h.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    (p(0), p(2), p(4))
}

pub fn accent_color(key: &str) -> Color32 {
    let (r, g, b) = hex(ACCENTS.iter().find(|(k, _)| *k == key).map_or(
        ACCENTS.iter().find(|(k, _)| *k == DEFAULT_ACCENT).map_or("#0A84FF", |(_, v)| *v),
        |(_, v)| *v,
    ));
    Color32::from_rgb(r, g, b)
}

impl Pal {
    pub fn of(ctx: &egui::Context, cfg: &Config) -> Self {
        let dark = ctx.theme() == egui::Theme::Dark;
        let a = accent_color(&cfg.appearance.accent);
        let (r, g, b) = (a.r(), a.g(), a.b());
        if dark {
            Self {
                bg: Color32::from_rgb(17, 17, 21),
                bg_top: Color32::from_rgb(28, 28, 38),
                bg_bottom: Color32::from_rgb(13, 13, 17),
                sidebar: Color32::from_rgb(21, 21, 27),
                card: Color32::from_rgb(29, 29, 35),
                card_alt: Color32::from_rgb(39, 39, 47),
                border: Color32::from_rgb(58, 58, 68),
                text: Color32::from_rgb(245, 245, 247),
                muted: Color32::from_rgb(156, 156, 168),
                accent: a,
                accent_soft: Color32::from_rgba_unmultiplied(r, g, b, 48),
                ok: Color32::from_rgb(48, 209, 88),
                warn: Color32::from_rgb(255, 159, 10),
                bad: Color32::from_rgb(255, 69, 58),
                track: Color32::from_rgb(54, 54, 64),
            }
        } else {
            Self {
                bg: Color32::from_rgb(242, 242, 247),
                bg_top: Color32::from_rgb(255, 255, 255),
                bg_bottom: Color32::from_rgb(232, 232, 240),
                sidebar: Color32::from_rgb(249, 249, 252),
                card: Color32::from_rgb(255, 255, 255),
                card_alt: Color32::from_rgb(243, 243, 248),
                border: Color32::from_rgb(224, 224, 232),
                text: Color32::from_rgb(28, 28, 32),
                muted: Color32::from_rgb(108, 108, 120),
                accent: Color32::from_rgb(r, g, b),
                accent_soft: Color32::from_rgba_unmultiplied(r, g, b, 30),
                ok: Color32::from_rgb(28, 138, 61),
                warn: Color32::from_rgb(178, 106, 0),
                bad: Color32::from_rgb(211, 54, 44),
                track: Color32::from_rgb(228, 228, 236),
            }
        }
    }

    /// Usage-style colour: fine, high, very high.
    pub fn level(&self, p: f64) -> (Color32, &'static str) {
        if p < 60.0 {
            (self.ok, "")
        } else if p < 85.0 {
            (self.warn, "High")
        } else {
            (self.bad, "Very high")
        }
    }
}

/// Loads Segoe UI from Windows as the proportional font (not bundled, so no font licence to ship).
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for path in [r"C:\Windows\Fonts\SegUIVar.ttf", r"C:\Windows\Fonts\segoeui.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("system".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "system".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

/// Type scale, spacing and control sizes derived from the config.
pub fn apply_style(ctx: &egui::Context, cfg: &Config) {
    let s = cfg.appearance.font_scale;
    let compact = cfg.appearance.density == Density::Compact;
    ctx.all_styles_mut(|st| {
        st.text_styles = [
            (TextStyle::Heading, FontId::proportional(25.0 * s)),
            (TextStyle::Body, FontId::proportional(14.0 * s)),
            (TextStyle::Button, FontId::proportional(14.0 * s)),
            (TextStyle::Small, FontId::proportional(12.0 * s)),
            (TextStyle::Monospace, FontId::monospace(13.5 * s)),
        ]
        .into();
        st.spacing.item_spacing = if compact { egui::vec2(8.0, 5.0) } else { egui::vec2(10.0, 8.0) };
        st.spacing.button_padding = egui::vec2(10.0, 6.0);
        st.spacing.interact_size.y = if compact { 24.0 } else { 28.0 };
    });
}

pub fn card_radius(compact: bool) -> u8 {
    if compact {
        12
    } else {
        16
    }
}

pub fn card_margin(compact: bool) -> i8 {
    if compact {
        12
    } else {
        16
    }
}

/// Rounded surface card, full available width.
pub fn card(ui: &mut egui::Ui, pal: &Pal, compact: bool, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(card_radius(compact))
        .inner_margin(card_margin(compact))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// Card with a tinted accent border, used for hero/status cards.
pub fn accent_card(ui: &mut egui::Ui, pal: &Pal, compact: bool, border: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.5, border))
        .corner_radius(card_radius(compact))
        .inner_margin(card_margin(compact))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

pub fn section_title(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.label(RichText::new(text).strong().size(15.0).color(pal.text));
}

pub fn page_title(ui: &mut egui::Ui, pal: &Pal, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).strong().size(26.0).color(pal.text));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).size(13.0).color(pal.muted));
    }
    ui.add_space(10.0);
}
