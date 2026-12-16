//! Battery details: live power draw, voltage, capacity, health and cycle count.
//!
//! Windows doesn't expose battery power through `GetSystemPowerStatus`; the
//! `battery` crate reads it through the battery IOCTL (`BATTERY_STATUS.Rate`).
//! That call reports an unsigned magnitude, so the sign comes from the state.

use battery::units::{
    electric_potential::volt, energy::watt_hour, power::watt, ratio::percent as percent_unit,
    thermodynamic_temperature::degree_celsius, time::minute,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryState {
    Charging,
    Discharging,
    Full,
    Unknown,
}

impl BatteryState {
    pub fn label(self) -> &'static str {
        match self {
            BatteryState::Charging => "Charging",
            BatteryState::Discharging => "On battery",
            BatteryState::Full => "Full",
            BatteryState::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Battery {
    pub percent: u8,
    pub plugged_in: bool,
    pub saver: bool,
    pub state: BatteryState,
    /// Signed watts: positive while charging, negative while discharging.
    pub watts: Option<f64>,
    /// Volts.
    pub voltage: Option<f64>,
    /// Battery temperature in °C, when the firmware reports it.
    pub temp_c: Option<f64>,
    /// Energy currently stored, Wh.
    pub energy_wh: Option<f64>,
    /// Full-charge capacity now, Wh.
    pub full_wh: Option<f64>,
    /// Design capacity when new, Wh.
    pub design_wh: Option<f64>,
    pub cycle_count: Option<u32>,
    /// Full-charge capacity as % of design capacity.
    pub health: Option<f64>,
    pub time_to_full_min: Option<u32>,
    pub time_to_empty_min: Option<u32>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub technology: Option<String>,
}

impl Battery {
    /// True while the battery is taking charge.
    pub fn is_charging(&self) -> bool {
        self.state == BatteryState::Charging
    }
}

/// Positive while charging, negative while discharging, zero otherwise.
pub fn signed_watts(state: BatteryState, magnitude: f64) -> f64 {
    match state {
        BatteryState::Charging => magnitude,
        BatteryState::Discharging => -magnitude,
        _ => 0.0,
    }
}

fn map_state(state: battery::State, plugged_in: bool, percent: u8) -> BatteryState {
    match state {
        battery::State::Charging => BatteryState::Charging,
        battery::State::Discharging => BatteryState::Discharging,
        battery::State::Full => BatteryState::Full,
        battery::State::Empty => BatteryState::Discharging,
        _ => {
            if plugged_in && percent >= 99 {
                BatteryState::Full
            } else if plugged_in {
                BatteryState::Charging
            } else {
                BatteryState::Unknown
            }
        }
    }
}

/// Keeps the battery handles between samples so readings don't re-enumerate devices.
pub struct BatteryMonitor {
    manager: Option<battery::Manager>,
    batteries: Vec<battery::Battery>,
}

impl Default for BatteryMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl BatteryMonitor {
    pub fn new() -> Self {
        let manager = battery::Manager::new().ok();
        let batteries = manager
            .as_ref()
            .and_then(|m| m.batteries().ok())
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default();
        Self { manager, batteries }
    }

    /// One reading. `None` on desktops (no battery).
    pub fn sample(&mut self) -> Option<Battery> {
        let s = system_power_status()?;
        let mut bat = Battery {
            percent: s.percent,
            plugged_in: s.plugged_in,
            saver: s.saver,
            state: if s.plugged_in {
                if s.percent >= 99 {
                    BatteryState::Full
                } else {
                    BatteryState::Charging
                }
            } else {
                BatteryState::Discharging
            },
            watts: None,
            voltage: None,
            temp_c: None,
            energy_wh: None,
            full_wh: None,
            design_wh: None,
            cycle_count: None,
            health: None,
            time_to_full_min: None,
            time_to_empty_min: None,
            vendor: None,
            model: None,
            technology: None,
        };
        if let Some(mgr) = &self.manager {
            for b in &mut self.batteries {
                let _ = mgr.refresh(b);
            }
            if let Some(b) = self.batteries.first() {
                bat.state = map_state(b.state(), bat.plugged_in, bat.percent);
                let rate = b.energy_rate().get::<watt>() as f64;
                bat.watts = rate.is_finite().then(|| signed_watts(bat.state, rate.max(0.0)));
                bat.voltage = finite_positive(b.voltage().get::<volt>() as f64, 0.1, 30.0);
                bat.temp_c = b.temperature().and_then(|t| finite_positive(t.get::<degree_celsius>() as f64, 0.0, 110.0));
                bat.energy_wh = finite_positive(b.energy().get::<watt_hour>() as f64, 0.0, 10_000.0);
                bat.full_wh = finite_positive(b.energy_full().get::<watt_hour>() as f64, 0.0, 10_000.0);
                bat.design_wh = finite_positive(b.energy_full_design().get::<watt_hour>() as f64, 0.0, 10_000.0);
                bat.cycle_count = b.cycle_count();
                let soh = b.state_of_health().get::<percent_unit>() as f64;
                bat.health = finite_positive(soh, 0.1, 150.0).or_else(|| match (bat.full_wh, bat.design_wh) {
                    (Some(f), Some(d)) if d > 0.0 => Some(f / d * 100.0),
                    _ => None,
                });
                bat.time_to_full_min = minutes(b.time_to_full().map(|t| t.get::<minute>()));
                bat.time_to_empty_min = minutes(b.time_to_empty().map(|t| t.get::<minute>()));
                bat.vendor = clean(b.vendor());
                bat.model = clean(b.model());
                bat.technology = match b.technology() {
                    battery::Technology::Unknown => None,
                    t => Some(t.to_string()),
                };
            }
        }
        Some(bat)
    }
}

fn finite_positive(v: f64, lo: f64, hi: f64) -> Option<f64> {
    (v.is_finite() && v > lo && v <= hi).then_some(v)
}

fn minutes(v: Option<f32>) -> Option<u32> {
    let m = v?;
    (m.is_finite() && m > 0.0).then(|| (m.round() as u32).min(60 * 24 * 30))
}

fn clean(v: Option<&str>) -> Option<String> {
    let s = v?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

#[repr(C)]
#[derive(Default)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
}

struct PowerStatus {
    percent: u8,
    plugged_in: bool,
    saver: bool,
}

fn system_power_status() -> Option<PowerStatus> {
    let mut s = SystemPowerStatus::default();
    // SAFETY: plain Win32 call that fills a caller-owned struct with the documented layout.
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 || s.battery_flag & 128 != 0 || s.battery_life_percent > 100 {
        return None; // 128 = no battery (desktop PC), >100 = unknown
    }
    Some(PowerStatus { percent: s.battery_life_percent, plugged_in: s.ac_line_status == 1, saver: s.system_status_flag & 1 != 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watts_are_signed_by_state() {
        assert_eq!(signed_watts(BatteryState::Charging, 65.0), 65.0);
        assert_eq!(signed_watts(BatteryState::Discharging, 12.5), -12.5);
        assert_eq!(signed_watts(BatteryState::Full, 30.0), 0.0);
        assert_eq!(signed_watts(BatteryState::Unknown, 30.0), 0.0);
    }

    #[test]
    fn state_mapping_covers_unknown() {
        assert_eq!(map_state(battery::State::Charging, true, 50), BatteryState::Charging);
        assert_eq!(map_state(battery::State::Discharging, false, 50), BatteryState::Discharging);
        assert_eq!(map_state(battery::State::Full, true, 100), BatteryState::Full);
        assert_eq!(map_state(battery::State::Empty, false, 0), BatteryState::Discharging);
        assert_eq!(map_state(battery::State::Unknown, true, 100), BatteryState::Full);
        assert_eq!(map_state(battery::State::Unknown, true, 40), BatteryState::Charging);
        assert_eq!(map_state(battery::State::Unknown, false, 40), BatteryState::Unknown);
    }

    #[test]
    fn sanitises_values() {
        assert_eq!(finite_positive(f64::NAN, 0.0, 10.0), None);
        assert_eq!(finite_positive(0.0, 0.0, 10.0), None);
        assert_eq!(finite_positive(5.0, 0.0, 10.0), Some(5.0));
        assert_eq!(minutes(Some(f32::INFINITY)), None);
        assert_eq!(minutes(Some(0.0)), None);
        assert_eq!(minutes(Some(90.4)), Some(90));
        assert_eq!(clean(Some("  ")), None);
        assert_eq!(clean(Some(" Li-ion ")), Some("Li-ion".into()));
    }

    #[test]
    fn labels_are_readable() {
        assert_eq!(BatteryState::Charging.label(), "Charging");
        assert_eq!(BatteryState::Discharging.label(), "On battery");
    }
}
