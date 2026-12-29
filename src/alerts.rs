//! Notification engine: turns live readings and startup checks into
//! deduplicated, debounced notifications.
//!
//! Rules:
//! - a live condition must hold for `debounce_secs` before it notifies;
//! - after it clears, the same notification can't fire again for `cooldown_secs`;
//! - dismissing a notification hides it until the condition clears;
//! - startup findings (security, gaming, crashes, ...) fire once per session;
//! - muted categories and disabled notifications are never raised;
//! - quiet hours keep notifications in the centre but hide banners.

use crate::config::{AlertRules, NotificationPrefs};
use crate::{BatteryState, Live, Severity, Startup, GB, MAX_STARTUP_APPS};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Critical,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Info => "Info",
            Level::Warning => "Warning",
            Level::Critical => "Critical",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Level::Critical => 2,
            Level::Warning => 1,
            Level::Info => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Performance,
    Memory,
    Storage,
    Network,
    Gaming,
    Battery,
    Startup,
    System,
    Security,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::Performance,
        Category::Memory,
        Category::Storage,
        Category::Network,
        Category::Gaming,
        Category::Battery,
        Category::Startup,
        Category::System,
        Category::Security,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Performance => "Performance",
            Category::Memory => "Memory",
            Category::Storage => "Storage",
            Category::Network => "Network",
            Category::Gaming => "Gaming",
            Category::Battery => "Battery",
            Category::Startup => "Startup",
            Category::System => "System",
            Category::Security => "Security",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub id: String,
    pub level: Level,
    pub category: Category,
    pub title: String,
    pub body: String,
    /// What to do about it; may be empty.
    pub fix: String,
    pub raised: SystemTime,
}

struct Condition {
    id: String,
    level: Level,
    category: Category,
    title: String,
    body: String,
    fix: String,
    holds: bool,
}

pub struct AlertEngine {
    rules: AlertRules,
    prefs: NotificationPrefs,
    active: Vec<Notification>,
    dismissed: HashSet<String>,
    /// When each live condition was first seen holding.
    since: HashMap<String, Instant>,
    /// Last time each id notified (for cooldown).
    last_fired: HashMap<String, Instant>,
    /// Startup findings already handled this session.
    seen_startup: HashSet<String>,
    /// Snoozed until; separate so Notification stays plain data.
    snoozed: HashMap<String, Instant>,
    /// Battery health from the powercfg report, used when the live reading lacks it.
    startup_health: Option<f64>,
}

impl AlertEngine {
    pub fn new(rules: AlertRules, prefs: NotificationPrefs) -> Self {
        Self {
            rules,
            prefs,
            active: Vec::new(),
            dismissed: HashSet::new(),
            since: HashMap::new(),
            last_fired: HashMap::new(),
            seen_startup: HashSet::new(),
            snoozed: HashMap::new(),
            startup_health: None,
        }
    }

    pub fn update_config(&mut self, rules: AlertRules, prefs: NotificationPrefs) {
        self.rules = rules;
        self.prefs = prefs;
    }

    pub fn active(&self) -> &[Notification] {
        &self.active
    }

    /// Active notifications that should show as banners right now.
    pub fn banners(&self, now: Instant) -> Vec<&Notification> {
        if !self.prefs.enabled || !self.prefs.banners || self.prefs.in_quiet_hours(local_hour()) {
            return Vec::new();
        }
        self.active.iter().filter(|n| !self.is_snoozed(&n.id, now)).collect()
    }

    pub fn is_snoozed(&self, id: &str, now: Instant) -> bool {
        self.snoozed.get(id).is_some_and(|until| *until > now)
    }

    pub fn snooze(&mut self, id: &str, now: Instant) {
        let mins = self.prefs.snooze_minutes.max(1);
        self.snoozed.insert(id.to_string(), now + Duration::from_secs(mins as u64 * 60));
    }

    /// Hides the notification; a live condition won't come back until it clears and re-triggers.
    pub fn dismiss(&mut self, id: &str) {
        self.dismissed.insert(id.to_string());
        self.snoozed.remove(id);
        self.active.retain(|n| n.id != id);
    }

    pub fn clear_all(&mut self) {
        for n in &self.active {
            self.dismissed.insert(n.id.clone());
        }
        self.active.clear();
        self.snoozed.clear();
    }

    pub fn unread_count(&self) -> usize {
        self.active.len()
    }

    /// Evaluates live thresholds. Call about once a second with a monotonic `now`.
    pub fn evaluate_live(&mut self, l: &Live, now: Instant) {
        let r = self.rules.clone();
        let mut conds = Vec::new();
        macro_rules! add {
            ($id:expr, $level:expr, $category:expr, $title:expr, $body:expr, $fix:expr, $holds:expr $(,)?) => {
                conds.push(Condition {
                    id: $id.to_string(),
                    level: $level,
                    category: $category,
                    title: $title,
                    body: $body,
                    fix: $fix.to_string(),
                    holds: $holds,
                });
            };
        }

        add!(
            "cpu-high",
            Level::Warning,
            Category::Performance,
            "CPU is maxed out".into(),
            format!("CPU usage is at {:.0}%.", l.cpu),
            "Check Performance > Top apps to see what's using it",
            l.cpu >= r.cpu_high,
        );
        let ram_pct = crate::pct(l.ram_used, l.ram_total);
        add!(
            "ram-high",
            Level::Warning,
            Category::Memory,
            "Memory is almost full".into(),
            format!("{:.1} of {:.1} GB in use ({ram_pct:.0}%).", l.ram_used / GB, l.ram_total / GB),
            "Close some apps or add more RAM",
            ram_pct >= r.ram_high,
        );
        if let Some(g) = &l.gpu {
            add!(
                "gpu-hot",
                Level::Warning,
                Category::Performance,
                "GPU is running hot".into(),
                format!("GPU temperature is {:.0} °C.", g.temp),
                "Clean the fans and check airflow",
                g.temp >= r.gpu_temp,
            );
        }
        for d in &l.disks {
            if d.total > 0.0 && (d.free / d.total < 0.10 || d.free < r.disk_low_gb * GB) {
                conds.push(Condition {
                    id: format!("disk-low-{}", d.mount),
                    level: Level::Warning,
                    category: Category::Storage,
                    title: format!("Disk {} is almost full", d.mount),
                    body: format!("Only {:.0} GB free of {:.0} GB.", d.free / GB, d.total / GB),
                    fix: "Clear space or run Disk Cleanup".into(),
                    holds: true,
                });
            } else {
                conds.push(Condition {
                    id: format!("disk-low-{}", d.mount),
                    level: Level::Warning,
                    category: Category::Storage,
                    title: String::new(),
                    body: String::new(),
                    fix: String::new(),
                    holds: false,
                });
            }
        }
        add!(
            "no-internet",
            Level::Critical,
            Category::Network,
            "No internet".into(),
            format!("Ping to {} timed out.", crate::PING_HOST),
            "Check your Wi-Fi or cable connection",
            l.ping.last.is_none(),
        );
        let ping_high = l.ping.last.is_some() && l.ping.avg.is_some_and(|a| a >= r.ping_high_ms);
        add!(
            "ping-high",
            Level::Warning,
            Category::Network,
            "High ping".into(),
            format!("Average ping is {:.0} ms.", l.ping.avg.unwrap_or(0.0)),
            "Something may be hogging the connection",
            ping_high,
        );
        add!(
            "packet-loss",
            Level::Warning,
            Category::Network,
            "Packet loss".into(),
            format!("{:.0}% of pings got no reply; expect rubber-banding in games.", l.ping.loss),
            "Try a cable instead of Wi-Fi",
            l.ping.loss >= 5.0,
        );
        add!(
            "ping-jitter",
            Level::Info,
            Category::Network,
            "Unstable ping".into(),
            format!("Jitter is {:.0} ms.", l.ping.jitter.unwrap_or(0.0)),
            "Try a cable instead of Wi-Fi",
            l.ping.jitter.is_some_and(|j| j >= 30.0),
        );

        if let Some(b) = &l.battery {
            add!(
                "battery-on-battery",
                Level::Info,
                Category::Battery,
                "Running on battery".into(),
                format!("{}% left. Plug in for full CPU/GPU power.", b.percent),
                "Plug in the charger",
                !b.plugged_in,
            );
            add!(
                "battery-saver",
                Level::Warning,
                Category::Battery,
                "Battery saver is on".into(),
                "Battery saver limits performance.".into(),
                "Turn it off in Settings > System > Power & battery",
                b.saver,
            );
            add!(
                "battery-low",
                Level::Critical,
                Category::Battery,
                "Battery is low".into(),
                format!("{}% left and not charging.", b.percent),
                "Plug in the charger",
                !b.plugged_in && b.percent <= r.battery_low,
            );
            let limit_hit = b.plugged_in && b.state == BatteryState::Charging && r.battery_limit < 100 && b.percent >= r.battery_limit;
            add!(
                "battery-limit",
                Level::Info,
                Category::Battery,
                format!("Battery at {}% — unplug to extend lifespan", b.percent),
                format!("Your unplug reminder is set to {}%.", r.battery_limit),
                "Unplug the charger; lithium batteries last longer between 20% and 80%",
                limit_hit,
            );
            let health = b.health.or(self.startup_health);
            add!(
                "battery-health",
                Level::Warning,
                Category::Battery,
                "Battery health has dropped".into(),
                health.map_or_else(String::new, |h| format!("It holds {h:.0}% of the charge it did when new.")),
                "Consider replacing the battery",
                health.is_some_and(|h| h < r.battery_health_low),
            );
        } else {
            for id in ["battery-on-battery", "battery-saver", "battery-low", "battery-limit", "battery-health"] {
                conds.push(Condition { id: id.into(), level: Level::Info, category: Category::Battery, title: String::new(), body: String::new(), fix: String::new(), holds: false });
            }
        }

        add!(
            "uptime-long",
            Level::Info,
            Category::System,
            "PC has been on for a while".into(),
            format!("Uptime is {} days. A restart clears leaks and finishes updates.", l.uptime / 86_400),
            "Restart when you can",
            l.uptime >= r.uptime_days * 86_400,
        );

        for c in conds {
            self.apply_live(c, now);
        }
        self.sort_active();
    }

    /// Evaluates one-time findings from the startup thread. Safe to call more than once.
    pub fn evaluate_startup(&mut self, st: &Startup) {
        self.startup_health = st.battery_health;
        let mut one_shots: Vec<Condition> = Vec::new();
        let mut push = |id: String, level: Level, category: Category, title: String, body: String, fix: String| {
            one_shots.push(Condition { id, level, category, title, body, fix, holds: true });
        };

        for c in st.valorant.iter().filter(|c| !c.ok) {
            push(
                format!("valorant-{}", c.name.to_lowercase().replace(' ', "-")),
                Level::Warning,
                Category::Gaming,
                format!("Valorant needs {}", c.name),
                c.detail.clone(),
                "Enable it, then restart your PC".into(),
            );
        }
        for c in st.fps.iter().filter(|c| !c.ok) {
            push(
                format!("fps-{}", c.name.to_lowercase().replace(' ', "-")),
                Level::Info,
                Category::Gaming,
                format!("{} is costing FPS", c.name),
                c.detail.clone(),
                String::new(),
            );
        }
        for c in st.security.failed() {
            let level = match c.severity {
                Severity::Critical | Severity::High => Level::Critical,
                Severity::Medium => Level::Warning,
                Severity::Low => Level::Info,
            };
            push(format!("security-{}", c.id), level, Category::Security, c.name.to_string(), c.detail.clone(), c.fix.clone());
        }
        if st.startup_apps.len() > MAX_STARTUP_APPS {
            push(
                "startup-apps".into(),
                Level::Warning,
                Category::Startup,
                format!("{} apps start with Windows", st.startup_apps.len()),
                "Too many startup apps slow down sign-in.".into(),
                "Turn some off in Task Manager > Startup apps".into(),
            );
        }
        if st.crashes > 0 {
            push(
                "crashes".into(),
                Level::Warning,
                Category::System,
                format!("{} crash(es) or unexpected shutdown(s) in 7 days", st.crashes),
                "Windows logged critical system events.".into(),
                "See Event Viewer > Windows Logs > System".into(),
            );
        }
        for d in &st.bad_devices {
            push(
                format!("device-{}", d.to_lowercase().replace(' ', "-")),
                Level::Warning,
                Category::System,
                format!("{d} has a driver problem"),
                "A device is reporting a problem code.".into(),
                "Update or reinstall it in Device Manager".into(),
            );
        }
        if st.reboot_pending {
            push(
                "reboot-pending".into(),
                Level::Info,
                Category::System,
                "Restart to finish updates".into(),
                "Windows Update is waiting for a restart.".into(),
                "Restart when you can".into(),
            );
        }
        if let Some(h) = st.battery_health.filter(|h| *h < self.rules.battery_health_low) {
            // Only raise here if the live battery reading doesn't already cover it.
            if self.active.iter().all(|n| n.id != "battery-health") && !self.since.contains_key("battery-health") {
                push(
                    "battery-health".into(),
                    Level::Warning,
                    Category::Battery,
                    "Battery health has dropped".into(),
                    format!("It holds {h:.0}% of the charge it did when new."),
                    "Consider replacing the battery".into(),
                );
            }
        }

        for c in one_shots {
            if !c.holds || self.seen_startup.contains(&c.id) {
                continue;
            }
            self.seen_startup.insert(c.id.clone());
            if !self.prefs.enabled || self.prefs.category_muted(c.category.label()) {
                continue;
            }
            if self.active.iter().any(|n| n.id == c.id) {
                continue;
            }
            self.push(&c.id, c.level, c.category, c.title, c.body, c.fix);
        }
        self.sort_active();
    }

    fn apply_live(&mut self, c: Condition, now: Instant) {
        if c.holds {
            let since = *self.since.entry(c.id.clone()).or_insert(now);
            if self.active.iter().any(|n| n.id == c.id) || self.dismissed.contains(&c.id) {
                return;
            }
            if now.saturating_duration_since(since) < Duration::from_secs(self.rules.debounce_secs) {
                return;
            }
            if let Some(last) = self.last_fired.get(&c.id) {
                if now.saturating_duration_since(*last) < Duration::from_secs(self.rules.cooldown_secs) {
                    return;
                }
            }
            self.last_fired.insert(c.id.clone(), now);
            if self.prefs.enabled && !self.prefs.category_muted(c.category.label()) {
                self.push(&c.id, c.level, c.category, c.title, c.body, c.fix);
            }
        } else {
            self.since.remove(&c.id);
            self.dismissed.remove(&c.id);
            self.snoozed.remove(&c.id);
            self.active.retain(|n| n.id != c.id);
        }
    }

    fn push(&mut self, id: &str, level: Level, category: Category, title: String, body: String, fix: String) {
        self.active.push(Notification { id: id.to_string(), level, category, title, body, fix, raised: SystemTime::now() });
    }

    fn sort_active(&mut self) {
        self.active.sort_by_key(|n| std::cmp::Reverse(n.level.rank()));
    }
}

#[repr(C)]
struct SystemTimeLocal {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(st: *mut SystemTimeLocal);
}

/// Current local hour, 0–23.
pub fn local_hour() -> u8 {
    let mut t = SystemTimeLocal { year: 0, month: 0, day_of_week: 0, day: 0, hour: 0, minute: 0, second: 0, milliseconds: 0 };
    // SAFETY: GetLocalTime fills the caller-owned SYSTEMTIME struct.
    unsafe { GetLocalTime(&mut t) };
    (t.hour.min(23)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Battery, DiskInfo, Ping};
    use std::time::Duration;

    fn live() -> Live {
        Live {
            cpu: 10.0,
            ram_used: 4.0 * GB,
            ram_total: 16.0 * GB,
            gpu: None,
            disks: vec![DiskInfo { mount: "C:\\".into(), free: 100.0 * GB, total: 500.0 * GB }],
            down: 0.0,
            up: 0.0,
            ping: Ping { last: Some(20), avg: Some(20.0), jitter: Some(2.0), loss: 0.0 },
            net_apps: vec![],
            apps: vec![],
            launchers: vec![],
            uptime: 3600,
            battery: None,
            pagefile_used: 0.0,
            pagefile_total: 0.0,
            commit_used: 0.0,
            commit_limit: 0.0,
            commit_peak: 0.0,
            cache: 0.0,
            roblox_procs: 0,
        }
    }

    fn battery(percent: u8, plugged: bool, state: BatteryState) -> Battery {
        Battery {
            percent,
            plugged_in: plugged,
            saver: false,
            state,
            watts: Some(if state == BatteryState::Charging { 65.0 } else { -12.0 }),
            voltage: Some(16.0),
            temp_c: None,
            energy_wh: Some(30.0),
            full_wh: Some(50.0),
            design_wh: Some(57.0),
            cycle_count: Some(100),
            health: Some(87.0),
            time_to_full_min: None,
            time_to_empty_min: None,
            vendor: None,
            model: None,
            technology: None,
        }
    }

    fn engine() -> AlertEngine {
        let r = AlertRules { debounce_secs: 5, cooldown_secs: 60, ..Default::default() };
        AlertEngine::new(r, NotificationPrefs::default())
    }

    #[test]
    fn debounce_then_fire_then_dismiss() {
        let mut e = engine();
        let mut l = live();
        l.cpu = 99.0;
        let t0 = Instant::now();
        e.evaluate_live(&l, t0);
        assert!(e.active().is_empty());
        e.evaluate_live(&l, t0 + Duration::from_secs(3));
        assert!(e.active().is_empty());
        e.evaluate_live(&l, t0 + Duration::from_secs(6));
        assert_eq!(e.active().len(), 1);
        assert_eq!(e.active()[0].id, "cpu-high");
        assert_eq!(e.active()[0].level, Level::Warning);

        e.dismiss("cpu-high");
        assert!(e.active().is_empty());
        // Still high: stays dismissed while the condition holds.
        e.evaluate_live(&l, t0 + Duration::from_secs(7));
        assert!(e.active().is_empty());
        // Clears, then returns after cooldown.
        l.cpu = 10.0;
        e.evaluate_live(&l, t0 + Duration::from_secs(8));
        l.cpu = 99.0;
        e.evaluate_live(&l, t0 + Duration::from_secs(9));
        e.evaluate_live(&l, t0 + Duration::from_secs(20));
        assert!(e.active().is_empty(), "cooldown should suppress the re-fire");
        e.evaluate_live(&l, t0 + Duration::from_secs(70));
        e.evaluate_live(&l, t0 + Duration::from_secs(76));
        assert_eq!(e.active().len(), 1);
    }

    #[test]
    fn clears_when_condition_resolves() {
        let mut e = engine();
        let mut l = live();
        l.ram_used = 15.9 * GB;
        let t0 = Instant::now();
        e.evaluate_live(&l, t0);
        e.evaluate_live(&l, t0 + Duration::from_secs(6));
        assert_eq!(e.active().len(), 1);
        l.ram_used = 4.0 * GB;
        e.evaluate_live(&l, t0 + Duration::from_secs(7));
        assert!(e.active().is_empty());
    }

    #[test]
    fn battery_limit_notification() {
        let mut e = engine();
        let mut l = live();
        l.battery = Some(battery(82, true, BatteryState::Charging));
        let t0 = Instant::now();
        e.evaluate_live(&l, t0);
        e.evaluate_live(&l, t0 + Duration::from_secs(6));
        let ids: Vec<&str> = e.active().iter().map(|n| n.id.as_str()).collect();
        assert!(ids.contains(&"battery-limit"));
        assert!(!ids.contains(&"battery-low"));
        assert!(!ids.contains(&"battery-on-battery"));

        // Unplugged at 15%: low battery fires, limit does not.
        let mut e2 = engine();
        let mut l2 = live();
        l2.battery = Some(battery(15, false, BatteryState::Discharging));
        e2.evaluate_live(&l2, t0);
        e2.evaluate_live(&l2, t0 + Duration::from_secs(6));
        let ids: Vec<&str> = e2.active().iter().map(|n| n.id.as_str()).collect();
        assert!(ids.contains(&"battery-low"));
        assert!(ids.contains(&"battery-on-battery"));
        assert!(!ids.contains(&"battery-limit"));
    }

    #[test]
    fn muted_category_and_disabled_are_silent() {
        let r = AlertRules { debounce_secs: 0, ..Default::default() };
        let prefs = NotificationPrefs { muted_categories: vec!["Network".into()], ..Default::default() };
        let mut e = AlertEngine::new(r, prefs);
        let mut l = live();
        l.ping.last = None;
        l.ping.loss = 50.0;
        e.evaluate_live(&l, Instant::now());
        assert!(e.active().is_empty(), "Network is muted");

        let prefs = NotificationPrefs { enabled: false, ..Default::default() };
        let mut e = AlertEngine::new(AlertRules { debounce_secs: 0, ..Default::default() }, prefs);
        e.evaluate_live(&l, Instant::now());
        assert!(e.active().is_empty());
    }

    #[test]
    fn snooze_hides_banner_not_active() {
        let r = AlertRules { debounce_secs: 0, ..Default::default() };
        let mut e = AlertEngine::new(r, NotificationPrefs::default());
        let mut l = live();
        l.cpu = 99.0;
        let t0 = Instant::now();
        e.evaluate_live(&l, t0);
        assert_eq!(e.banners(t0).len(), 1);
        e.snooze("cpu-high", t0);
        assert_eq!(e.banners(t0 + Duration::from_secs(1)).len(), 0);
        assert_eq!(e.active().len(), 1);
        assert_eq!(e.banners(t0 + Duration::from_secs(61 * 60)).len(), 1);
    }

    #[test]
    fn startup_findings_fire_once() {
        let mut e = engine();
        let st = Startup {
            specs: vec![],
            valorant: vec![crate::Check { name: "TPM 2.0", ok: false, detail: "missing".into() }],
            fps: vec![],
            startup_apps: vec!["A".into(), "B".into(), "C".into(), "D".into(), "E".into(), "F".into(), "G".into(), "H".into(), "I".into()],
            battery_health: Some(40.0),
            crashes: 2,
            bad_devices: vec![],
            reboot_pending: false,
            security: crate::SecurityReport::default(),
            ram: Default::default(),
            roblox: Default::default(),
        };
        e.evaluate_startup(&st);
        let n = e.active().len();
        assert!(n >= 3, "expected valorant, startup-apps, crashes, battery-health; got {n}");
        assert!(e.active().iter().any(|x| x.id == "valorant-tpm-2.0"));
        assert!(e.active().iter().any(|x| x.id == "startup-apps"));
        assert!(e.active().iter().any(|x| x.id == "crashes"));
        e.clear_all();
        assert!(e.active().is_empty());
        e.evaluate_startup(&st);
        assert!(e.active().is_empty(), "startup findings fire once per session");
    }

    #[test]
    fn quiet_hours_hide_banners() {
        let r = AlertRules { debounce_secs: 0, ..Default::default() };
        let prefs = NotificationPrefs { quiet_hours: true, quiet_start: 0, quiet_end: 24, ..Default::default() };
        let mut e = AlertEngine::new(r, prefs);
        let mut l = live();
        l.cpu = 99.0;
        let t0 = Instant::now();
        e.evaluate_live(&l, t0);
        assert_eq!(e.active().len(), 1);
        assert!(e.banners(t0).is_empty());
    }
}
