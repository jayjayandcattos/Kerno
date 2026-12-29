//! Colours, typography and card styling for the Apple-inspired look.
//!
//! Theme-aware: every colour comes from a [`Pal`] built for the current
//! light/dark mode and the accent chosen in settings.

use eframe::egui::{self, emath::TSTransform, Color32, FontId, RichText, Stroke, TextStyle};
use kerno::config::{Config, Density, ACCENTS, DEFAULT_ACCENT};
use std::cell::Cell;

// ---------------------------------------------------------------- Motion

thread_local! {
    /// (seconds since the page appeared, cards drawn so far this frame, motion allowed)
    static ANIM: Cell<(f32, u32, bool)> = const { Cell::new((10.0, 0, false)) };
}

/// How long one card takes to settle, and the delay between consecutive cards.
const CARD_SECS: f32 = 0.42;
const STAGGER_SECS: f32 = 0.055;

/// Call once per frame before drawing the page.
pub fn anim_frame(page_age: f32, motion: bool) {
    ANIM.set((page_age, 0, motion));
}

/// True while any entrance is still playing, so the caller keeps repainting.
pub fn animating() -> bool {
    let (age, n, on) = ANIM.get();
    on && age < CARD_SECS + STAGGER_SECS * n.min(10) as f32
}

/// Ease-out cubic: fast start, gentle landing (like macOS sheet and window motion).
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Fade-up entrance for the next block on the page, staggered by draw order.
pub fn entrance<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let (age, n, on) = ANIM.get();
    ANIM.set((age, n + 1, on));
    let t = if on { ease_out((age - n.min(10) as f32 * STAGGER_SECS) / CARD_SECS) } else { 1.0 };
    if t >= 1.0 {
        return add(ui);
    }
    ui.with_visual_transform(TSTransform::from_translation(egui::vec2(0.0, (1.0 - t) * 16.0)), |ui| {
        ui.multiply_opacity(t);
        add(ui)
    })
    .inner
}

/// Respects Windows' "Animation effects" setting (off = no entrance motion).
pub fn motion_allowed() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut std::ffi::c_void, win_ini: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on: i32 = 1;
    // SAFETY: documented query that writes one BOOL into `on`.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    ok == 0 || on != 0
}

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
    card_min(ui, pal, compact, 0.0, add);
}

/// Card whose content area is at least `min_h` tall, so cards in one row line up.
pub fn card_min(ui: &mut egui::Ui, pal: &Pal, compact: bool, min_h: f32, add: impl FnOnce(&mut egui::Ui)) {
    entrance(ui, |ui| {
        egui::Frame::new()
            .fill(pal.card)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(card_radius(compact))
            .inner_margin(card_margin(compact))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(min_h);
                add(ui);
            });
    });
}

/// Card tinted with a status colour: soft fill and a thin matching border (alerts, hero cards).
pub fn accent_card(ui: &mut egui::Ui, pal: &Pal, compact: bool, color: Color32, add: impl FnOnce(&mut egui::Ui)) {
    let tint = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 16);
    let edge = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110);
    entrance(ui, |ui| {
        egui::Frame::new()
            .fill(pal.card)
            .stroke(Stroke::new(1.0, edge))
            .corner_radius(card_radius(compact))
            .show(ui, |ui| {
                egui::Frame::new().fill(tint).corner_radius(card_radius(compact)).inner_margin(card_margin(compact)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add(ui);
                });
            });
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
