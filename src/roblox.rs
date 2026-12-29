//! Roblox: install, launcher and in-game settings, read from Roblox's own local files.
//! Read-only: Kerno never edits Roblox settings.

use crate::cleanup;
use std::{fs, path::Path};

pub const PLAYER_EXE: &str = "RobloxPlayerBeta.exe";

#[derive(Default)]
pub struct Roblox {
    pub installed: bool,
    pub studio: bool,
    /// Third-party launcher, e.g. Bloxstrap.
    pub bootstrapper: Option<&'static str>,
    /// In-game "Maximum Frame Rate". `None` = not set yet.
    pub fps_cap: Option<i32>,
    /// Graphics slider 1–10; `Some(0)` = Automatic.
    pub graphics: Option<u32>,
    pub fullscreen: Option<bool>,
    pub in_startup: bool,
}

pub fn detect(startup_apps: &[String]) -> Roblox {
    let Some(dir) = cleanup::roblox_dir() else { return Roblox::default() };
    let versions = dir.join("Versions");
    let has = |exe: &str| fs::read_dir(&versions).into_iter().flatten().flatten().any(|v| v.path().join(exe).exists());
    let local = dir.parent().unwrap_or(Path::new(""));
    let bootstrapper = [("Bloxstrap", "Bloxstrap"), ("Fishstrap", "Fishstrap"), ("Voidstrap", "Voidstrap")]
        .into_iter()
        .find(|(folder, _)| local.join(folder).is_dir())
        .map(|(_, name)| name);
    let xml = fs::read_to_string(dir.join("GlobalBasicSettings_13.xml")).unwrap_or_default();
    Roblox {
        // A bootstrapper keeps its own copy of the player outside Roblox\Versions.
        installed: has(PLAYER_EXE) || bootstrapper.is_some(),
        studio: has("RobloxStudioBeta.exe"),
        bootstrapper,
        fps_cap: xml_value(&xml, "FramerateCap").and_then(|v| v.parse().ok()),
        graphics: xml_value(&xml, "SavedQualityLevel").and_then(|v| v.parse().ok()),
        fullscreen: xml_value(&xml, "Fullscreen").map(|v| v == "true"),
        in_startup: startup_apps.iter().any(|a| a.to_lowercase().contains("roblox")),
    }
}

/// `<int name="FramerateCap">240</int>` -> "240".
fn xml_value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("name=\"{name}\">");
    let start = xml.find(&key)? + key.len();
    Some(xml[start..].split('<').next()?.trim())
}

/// Frame-rate cap in words; `low` = a cap that holds back most monitors.
pub fn fps_cap_label(cap: Option<i32>) -> (String, bool) {
    match cap {
        None => ("Not set (Roblox default)".into(), false),
        Some(c) if c <= 0 || c >= 9999 => ("Unlimited".into(), false),
        Some(c) => (format!("{c} FPS"), c <= 60),
    }
}

pub fn graphics_label(level: Option<u32>) -> String {
    match level {
        None => "Not set".into(),
        Some(0) => "Automatic".into(),
        Some(l) => format!("Manual · {l} of 10"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_roblox_settings_xml() {
        let xml = r#"<Item><Properties><int name="FramerateCap">240</int><bool name="Fullscreen">false</bool>
            <token name="SavedQualityLevel">2</token></Properties></Item>"#;
        assert_eq!(xml_value(xml, "FramerateCap"), Some("240"));
        assert_eq!(xml_value(xml, "SavedQualityLevel"), Some("2"));
        assert_eq!(xml_value(xml, "Fullscreen"), Some("false"));
        assert_eq!(xml_value(xml, "Missing"), None);
        assert_eq!(xml_value("", "FramerateCap"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(fps_cap_label(Some(60)), ("60 FPS".into(), true));
        assert_eq!(fps_cap_label(Some(240)), ("240 FPS".into(), false));
        assert_eq!(fps_cap_label(Some(-1)).0, "Unlimited");
        assert_eq!(graphics_label(Some(0)), "Automatic");
        assert_eq!(graphics_label(Some(7)), "Manual · 7 of 10");
    }
}
