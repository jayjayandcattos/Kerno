//! User settings, saved to `%APPDATA%\Kerno\config.json`.
//!
//! Missing or malformed files fall back to defaults; every value is clamped on
//! load so a hand-edited file can't break the app.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Comfortable,
    Compact,
}

impl Default for Density {
    fn default() -> Self {
        Self::Comfortable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TempUnit {
    Celsius,
    Fahrenheit,
}

impl Default for TempUnit {
    fn default() -> Self {
        Self::Celsius
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeedUnit {
    /// MB/s, KB/s
    Bytes,
    /// Mb/s, Kb/s
    Bits,
}

impl Default for SpeedUnit {
    fn default() -> Self {
        Self::Bytes
    }
}

/// One-click looks + behaviour bundles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Default,
    Minimal,
    Gamer,
    Battery,
    Security,
}

impl Preset {
    pub const ALL: [Preset; 5] = [Preset::Default, Preset::Minimal, Preset::Gamer, Preset::Battery, Preset::Security];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Default => "Default",
            Preset::Minimal => "Minimal",
            Preset::Gamer => "Gamer",
            Preset::Battery => "Battery",
            Preset::Security => "Security",
        }
    }
}

/// Accent colours the UI offers. Stored by key so the hex lives in one place.
pub const ACCENTS: &[(&str, &str)] = &[
    ("blue", "#0A84FF"),
    ("purple", "#BF5AF2"),
    ("pink", "#FF375F"),
    ("orange", "#FF9F0A"),
    ("green", "#30D158"),
    ("teal", "#40C8E0"),
    ("graphite", "#8E8E93"),
];

pub const DEFAULT_ACCENT: &str = "blue";

/// Pages that can be hidden from the sidebar, in sidebar order.
pub const PAGES: &[&str] = &["Overview", "Battery", "Performance", "Security", "Network", "Storage", "Gaming", "Startup"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeMode,
    pub accent: String,
    pub density: Density,
    /// Solid background instead of the soft ambient gradient.
    pub solid_background: bool,
    /// 0.85 – 1.35
    pub font_scale: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { theme: ThemeMode::Auto, accent: DEFAULT_ACCENT.into(), density: Density::Comfortable, solid_background: false, font_scale: 1.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Units {
    pub temperature: TempUnit,
    pub speed: SpeedUnit,
}

impl Default for Units {
    fn default() -> Self {
        Self { temperature: TempUnit::Celsius, speed: SpeedUnit::Bytes }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Behavior {
    /// Seconds between live readings, 1 – 10.
    pub refresh_secs: u64,
}

impl Default for Behavior {
    fn default() -> Self {
        Self { refresh_secs: 1 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// Page names from [`PAGES`] to hide. Overview can't be hidden.
    pub hidden_pages: Vec<String>,
    /// Rows in the Top apps list, 3 – 20.
    pub top_apps: usize,
    /// Host pinged for latency. Empty = 1.1.1.1.
    pub ping_host: String,
    /// Show launchers running in the background.
    pub show_launchers: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self { hidden_pages: Vec::new(), top_apps: 10, ping_host: String::new(), show_launchers: true }
    }
}

impl Layout {
    pub fn page_visible(&self, page: &str) -> bool {
        page == "Overview" || !self.hidden_pages.iter().any(|p| p == page)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationPrefs {
    pub enabled: bool,
    /// Show active notifications as banners on the Overview page.
    pub banners: bool,
    /// Categories the user muted, e.g. "Gaming", "Network".
    pub muted_categories: Vec<String>,
    /// Minutes a snoozed notification stays quiet, 5 – 480.
    pub snooze_minutes: u32,
    /// Silence new notifications inside quiet hours.
    pub quiet_hours: bool,
    /// 0 – 23
    pub quiet_start: u8,
    /// 0 – 23
    pub quiet_end: u8,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            banners: true,
            muted_categories: Vec::new(),
            snooze_minutes: 60,
            quiet_hours: false,
            quiet_start: 23,
            quiet_end: 7,
        }
    }
}

impl NotificationPrefs {
    pub fn category_muted(&self, category: &str) -> bool {
        self.muted_categories.iter().any(|c| c == category)
    }

    /// True when `hour` (0–23) falls inside the quiet window, including windows that wrap midnight.
    pub fn in_quiet_hours(&self, hour: u8) -> bool {
        if !self.quiet_hours || self.quiet_start == self.quiet_end {
            return false;
        }
        if self.quiet_start < self.quiet_end {
            hour >= self.quiet_start && hour < self.quiet_end
        } else {
            hour >= self.quiet_start || hour < self.quiet_end
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertRules {
    /// CPU % that counts as maxed out.
    pub cpu_high: f64,
    /// RAM % that counts as almost full.
    pub ram_high: f64,
    /// GPU temperature in °C that counts as hot.
    pub gpu_temp: f64,
    /// Free disk space in GB below which a drive is "almost full".
    pub disk_low_gb: f64,
    /// Ping in ms that counts as high.
    pub ping_high_ms: f64,
    /// Battery % that counts as low.
    pub battery_low: u8,
    /// Charge % at which to suggest unplugging to protect the battery.
    pub battery_limit: u8,
    /// Battery health % below which the battery is considered worn.
    pub battery_health_low: f64,
    /// Seconds a condition must hold before it notifies.
    pub debounce_secs: u64,
    /// Seconds before the same notification can fire again.
    pub cooldown_secs: u64,
    /// Uptime in days that counts as "restart when you can".
    pub uptime_days: u64,
}

impl Default for AlertRules {
    fn default() -> Self {
        Self {
            cpu_high: 90.0,
            ram_high: 90.0,
            gpu_temp: 85.0,
            disk_low_gb: 10.0,
            ping_high_ms: 100.0,
            battery_low: 20,
            battery_limit: 80,
            battery_health_low: 60.0,
            debounce_secs: 5,
            cooldown_secs: 600,
            uptime_days: 3,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub appearance: Appearance,
    pub units: Units,
    pub behavior: Behavior,
    pub layout: Layout,
    pub notifications: NotificationPrefs,
    pub rules: AlertRules,
}

impl Config {
    /// Fixes out-of-range values from hand-edited files.
    pub fn clamped(mut self) -> Self {
        let a = &mut self.appearance;
        if !ACCENTS.iter().any(|(k, _)| *k == a.accent) {
            a.accent = DEFAULT_ACCENT.into();
        }
        a.font_scale = if a.font_scale.is_finite() { a.font_scale.clamp(0.85, 1.35) } else { 1.0 };
        self.behavior.refresh_secs = self.behavior.refresh_secs.clamp(1, 10);
        self.layout.top_apps = self.layout.top_apps.clamp(3, 20);
        self.layout.ping_host = self.layout.ping_host.trim().to_string();
        if self.layout.ping_host.len() > 64 || self.layout.ping_host.chars().any(|c| c.is_whitespace()) {
            self.layout.ping_host.clear();
        }
        let allowed = PAGES;
        self.layout.hidden_pages.retain(|p| *p != "Overview" && allowed.contains(&p.as_str()));
        self.layout.hidden_pages.sort();
        self.layout.hidden_pages.dedup();
        let n = &mut self.notifications;
        n.snooze_minutes = n.snooze_minutes.clamp(5, 480);
        n.quiet_start = n.quiet_start.min(23);
        n.quiet_end = n.quiet_end.min(23);
        let r = &mut self.rules;
        let clamp = |v: f64, lo: f64, hi: f64, d: f64| if v.is_finite() { v.clamp(lo, hi) } else { d };
        r.cpu_high = clamp(r.cpu_high, 50.0, 100.0, 90.0);
        r.ram_high = clamp(r.ram_high, 50.0, 100.0, 90.0);
        r.gpu_temp = clamp(r.gpu_temp, 50.0, 110.0, 85.0);
        r.disk_low_gb = clamp(r.disk_low_gb, 1.0, 500.0, 10.0);
        r.ping_high_ms = clamp(r.ping_high_ms, 20.0, 2000.0, 100.0);
        r.battery_low = r.battery_low.clamp(5, 50);
        r.battery_limit = r.battery_limit.clamp(50, 100);
        r.battery_health_low = clamp(r.battery_health_low, 20.0, 95.0, 60.0);
        r.debounce_secs = r.debounce_secs.clamp(0, 120);
        r.cooldown_secs = r.cooldown_secs.clamp(0, 86_400);
        r.uptime_days = r.uptime_days.clamp(1, 60);
        self
    }

    /// Replaces the tunable sections with a preset's values.
    pub fn apply_preset(&mut self, preset: Preset) {
        let d = Config::default();
        self.appearance = d.appearance.clone();
        self.layout = d.layout.clone();
        self.notifications = d.notifications.clone();
        self.rules = d.rules.clone();
        match preset {
            Preset::Default => {}
            Preset::Minimal => {
                self.layout.hidden_pages = vec!["Security", "Network", "Storage", "Gaming", "Startup"].into_iter().map(String::from).collect();
                self.layout.show_launchers = false;
                self.notifications.banners = true;
            }
            Preset::Gamer => {
                self.appearance.accent = "purple".into();
                self.rules.ping_high_ms = 60.0;
                self.rules.gpu_temp = 80.0;
                self.layout.top_apps = 10;
            }
            Preset::Battery => {
                self.appearance.accent = "green".into();
                self.rules.battery_limit = 80;
                self.rules.battery_low = 25;
                self.layout.hidden_pages = vec!["Gaming"].into_iter().map(String::from).collect();
            }
            Preset::Security => {
                self.appearance.accent = "blue".into();
                self.layout.hidden_pages = vec!["Gaming"].into_iter().map(String::from).collect();
            }
        }
    }

    /// `%APPDATA%\Kerno\config.json`, or the working directory if APPDATA is unset.
    pub fn default_path() -> PathBuf {
        match std::env::var_os("APPDATA") {
            Some(dir) => PathBuf::from(dir).join("Kerno").join("config.json"),
            None => PathBuf::from("kerno-config.json"),
        }
    }

    /// Never fails: a missing or broken file yields defaults.
    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .unwrap_or_default()
            .clamped()
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::default_path())
    }

    /// Writes atomically (temp file + rename) so a crash can't leave half a file.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kerno-test-{}-{name}.json", std::process::id()))
    }

    #[test]
    fn defaults_are_sane() {
        let c = Config::default();
        assert_eq!(c, c.clone().clamped());
        assert!(c.layout.page_visible("Overview"));
        assert!(c.layout.page_visible("Battery"));
        assert_eq!(c.notifications.snooze_minutes, 60);
    }

    #[test]
    fn roundtrip_save_load() {
        let p = tmp("roundtrip");
        let _ = std::fs::remove_file(&p);
        let mut c = Config::default();
        c.appearance.theme = ThemeMode::Dark;
        c.appearance.accent = "purple".into();
        c.rules.cpu_high = 75.0;
        c.layout.hidden_pages = vec!["Gaming".into()];
        c.save_to(&p).unwrap();
        let back = Config::load_from(&p);
        assert_eq!(back, c);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn broken_file_falls_back_to_defaults() {
        let p = tmp("broken");
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(Config::load_from(&p), Config::default());
        let _ = std::fs::remove_file(&p);
        assert_eq!(Config::load_from(Path::new("Z:/does/not/exist.json")), Config::default());
    }

    #[test]
    fn clamping_fixes_bad_values() {
        let c = Config {
            appearance: Appearance { accent: "neon".into(), font_scale: 99.0, ..Default::default() },
            behavior: Behavior { refresh_secs: 0 },
            layout: Layout { hidden_pages: vec!["Overview".into(), "Nope".into(), "Battery".into()], top_apps: 999, ping_host: "bad host".into(), ..Default::default() },
            notifications: NotificationPrefs { snooze_minutes: 1, quiet_start: 99, ..Default::default() },
            rules: AlertRules { cpu_high: -5.0, battery_low: 200, debounce_secs: 0, ..Default::default() },
            ..Default::default()
        }
        .clamped();
        assert_eq!(c.appearance.accent, DEFAULT_ACCENT);
        assert_eq!(c.appearance.font_scale, 1.35);
        assert_eq!(c.behavior.refresh_secs, 1);
        assert_eq!(c.layout.top_apps, 20);
        assert_eq!(c.layout.ping_host, "");
        assert_eq!(c.layout.hidden_pages, ["Battery"]);
        assert_eq!(c.notifications.snooze_minutes, 5);
        assert_eq!(c.notifications.quiet_start, 23);
        assert_eq!(c.rules.cpu_high, 50.0);
        assert_eq!(c.rules.battery_low, 50);
    }

    #[test]
    fn quiet_hours_wrap_midnight() {
        let mut n = NotificationPrefs { quiet_hours: true, quiet_start: 23, quiet_end: 7, ..Default::default() };
        assert!(n.in_quiet_hours(23));
        assert!(n.in_quiet_hours(2));
        assert!(n.in_quiet_hours(6));
        assert!(!n.in_quiet_hours(7));
        assert!(!n.in_quiet_hours(12));
        assert!(!n.in_quiet_hours(22));
        n.quiet_start = 9;
        n.quiet_end = 17;
        assert!(n.in_quiet_hours(9));
        assert!(n.in_quiet_hours(16));
        assert!(!n.in_quiet_hours(17));
        n.quiet_hours = false;
        assert!(!n.in_quiet_hours(12));
        n.quiet_hours = true;
        n.quiet_start = 5;
        n.quiet_end = 5;
        assert!(!n.in_quiet_hours(5));
    }

    #[test]
    fn presets_change_settings() {
        let mut c = Config::default();
        c.apply_preset(Preset::Minimal);
        assert!(!c.layout.page_visible("Gaming"));
        assert!(c.layout.page_visible("Battery"));
        assert!(c.layout.page_visible("Overview"));
        c.apply_preset(Preset::Battery);
        assert_eq!(c.rules.battery_limit, 80);
        assert_eq!(c.appearance.accent, "green");
        assert!(!c.layout.page_visible("Gaming"));
        assert!(c.layout.page_visible("Battery"));
        c.apply_preset(Preset::Default);
        assert_eq!(c, Config::default());
    }
}
