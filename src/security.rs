//! Read-only security posture checks: Defender, firewall, UAC, RDP, SMBv1,
//! exposed services and Windows Update health.
//!
//! Nothing here changes a setting. Each check reports pass / fail / unknown;
//! unknown means the information couldn't be read (e.g. another antivirus
//! handles Defender), so it's never counted against the score.

use crate::{reg_dword, reg_entries, sys_tool, Startup};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Low => "Low",
            Severity::Medium => "Medium",
            Severity::High => "High",
            Severity::Critical => "Critical",
        }
    }

    /// Points taken off the 0–100 score when this check fails.
    pub fn weight(self) -> i32 {
        match self {
            Severity::Low => 5,
            Severity::Medium => 10,
            Severity::High => 20,
            Severity::Critical => 35,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Fail,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct SecurityCheck {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub status: CheckStatus,
    pub severity: Severity,
    /// What was found, in plain words.
    pub detail: String,
    /// How to fix it. Empty when the check passed.
    pub fix: String,
}

#[derive(Debug, Clone, Default)]
pub struct SecurityReport {
    pub checks: Vec<SecurityCheck>,
    /// 0–100; 100 minus the weight of every failed check.
    pub score: u32,
}

impl SecurityReport {
    pub fn new(checks: Vec<SecurityCheck>) -> Self {
        let lost: i32 = checks.iter().filter(|c| c.status == CheckStatus::Fail).map(|c| c.severity.weight()).sum();
        Self { score: (100 - lost).clamp(0, 100) as u32, checks }
    }

    pub fn failed(&self) -> Vec<&SecurityCheck> {
        let mut v: Vec<&SecurityCheck> = self.checks.iter().filter(|c| c.status == CheckStatus::Fail).collect();
        v.sort_by_key(|c| std::cmp::Reverse(c.severity));
        v
    }

    pub fn worst(&self) -> Option<Severity> {
        self.failed().first().map(|c| c.severity)
    }

    pub fn rating(&self) -> &'static str {
        match self.score {
            90..=100 => "Excellent",
            75..=89 => "Good",
            50..=74 => "Fair",
            _ => "At risk",
        }
    }
}

fn pass(id: &'static str, name: &'static str, category: &'static str, severity: Severity, detail: &str) -> SecurityCheck {
    SecurityCheck { id, name, category, status: CheckStatus::Pass, severity, detail: detail.into(), fix: String::new() }
}

fn fail(id: &'static str, name: &'static str, category: &'static str, severity: Severity, detail: &str, fix: &str) -> SecurityCheck {
    SecurityCheck { id, name, category, status: CheckStatus::Fail, severity, detail: detail.into(), fix: fix.into() }
}

fn unknown(id: &'static str, name: &'static str, category: &'static str, severity: Severity, detail: &str) -> SecurityCheck {
    SecurityCheck { id, name, category, status: CheckStatus::Unknown, severity, detail: detail.into(), fix: String::new() }
}

fn reg_str(key: &str, value: &str) -> String {
    sys_tool("reg", &["query", key, "/v", value])
}

fn powershell(script: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut cmd = Command::new(format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"));
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

struct DefenderStatus {
    antivirus: bool,
    real_time: bool,
    signature_age_days: Option<u64>,
}

/// Parses `Get-MpComputerStatus | Select ... | ConvertTo-Json -Compress`.
fn parse_defender(out: &str) -> Option<DefenderStatus> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
    let real_time = v.get("RealTimeProtectionEnabled")?.as_bool()?;
    let antivirus = v.get("AntivirusEnabled").and_then(|x| x.as_bool()).unwrap_or(real_time);
    let signature_age_days = v.get("AntivirusSignatureAge").and_then(|x| x.as_u64());
    Some(DefenderStatus { antivirus, real_time, signature_age_days })
}

fn defender_checks() -> Vec<SecurityCheck> {
    let out = powershell(
        "Get-MpComputerStatus | Select-Object RealTimeProtectionEnabled,AntivirusEnabled,AntivirusSignatureAge | ConvertTo-Json -Compress",
    );
    let Some(st) = parse_defender(&out) else {
        return vec![
            unknown(
                "defender-realtime",
                "Real-time protection",
                "Defender",
                Severity::High,
                "Couldn't read Microsoft Defender status (another antivirus may be handling it)",
            ),
            unknown("defender-signatures", "Virus definitions", "Defender", Severity::Medium, "Couldn't read Microsoft Defender status"),
        ];
    };
    let mut checks = Vec::new();
    if !st.antivirus {
        checks.push(fail(
            "defender-realtime",
            "Real-time protection",
            "Defender",
            Severity::High,
            "Microsoft Defender antivirus is turned off",
            "Open Windows Security > Virus & threat protection and turn real-time protection on",
        ));
    } else if !st.real_time {
        checks.push(fail(
            "defender-realtime",
            "Real-time protection",
            "Defender",
            Severity::High,
            "Real-time protection is off, so new files aren't scanned as they open",
            "Open Windows Security > Virus & threat protection and turn real-time protection on",
        ));
    } else {
        checks.push(pass("defender-realtime", "Real-time protection", "Defender", Severity::High, "On"));
    }
    match st.signature_age_days {
        Some(age) if age > 7 => checks.push(fail(
            "defender-signatures",
            "Virus definitions",
            "Defender",
            Severity::Medium,
            &format!("Definitions are {age} days old"),
            "Open Windows Security > Virus & threat protection and click Check for updates",
        )),
        Some(age) => checks.push(pass("defender-signatures", "Virus definitions", "Defender", Severity::Medium, &format!("Up to date ({age} day(s) old)"))),
        None => checks.push(unknown("defender-signatures", "Virus definitions", "Defender", Severity::Medium, "Definition age isn't reported")),
    }
    checks
}

fn firewall_check() -> SecurityCheck {
    const BASE: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
    let profiles = [("Domain", "DomainProfile"), ("Private", "StandardProfile"), ("Public", "PublicProfile")];
    let mut off = Vec::new();
    let mut seen = 0;
    for (label, key) in profiles {
        match reg_dword(&reg_str(&format!(r"{BASE}\{key}"), "EnableFirewall"), "EnableFirewall") {
            Some(0) => {
                seen += 1;
                off.push(label);
            }
            Some(_) => seen += 1,
            None => {}
        }
    }
    if seen == 0 {
        return unknown("firewall", "Windows Firewall", "Network", Severity::High, "Couldn't read firewall state");
    }
    if off.is_empty() {
        pass("firewall", "Windows Firewall", "Network", Severity::High, "On for domain, private and public networks")
    } else {
        fail(
            "firewall",
            "Windows Firewall",
            "Network",
            Severity::High,
            &format!("Off for the {} network profile(s)", off.join(", ")),
            "Open Windows Security > Firewall & network protection and turn the firewall on",
        )
    }
}

fn uac_check() -> SecurityCheck {
    let out = reg_str(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "EnableLUA");
    match reg_dword(&out, "EnableLUA") {
        Some(0) => fail(
            "uac",
            "User Account Control",
            "Accounts",
            Severity::Medium,
            "UAC is off, so apps can change system settings without asking",
            "Open Control Panel > User Accounts > Change User Account Control settings and raise the slider",
        ),
        Some(_) => pass("uac", "User Account Control", "Accounts", Severity::Medium, "On"),
        None => unknown("uac", "User Account Control", "Accounts", Severity::Medium, "Couldn't read UAC state"),
    }
}

fn rdp_check() -> SecurityCheck {
    let out = reg_str(r"HKLM\SYSTEM\CurrentControlSet\Control\Terminal Server", "fDenyTSConnections");
    match reg_dword(&out, "fDenyTSConnections") {
        Some(0) => fail(
            "rdp",
            "Remote Desktop",
            "Network",
            Severity::Medium,
            "Remote Desktop is enabled and accepting connections",
            "Turn it off in Settings > System > Remote Desktop unless you use it",
        ),
        // Missing value = Windows default, which is RDP off.
        _ => pass("rdp", "Remote Desktop", "Network", Severity::Medium, "Off"),
    }
}

fn smb1_check() -> SecurityCheck {
    let out = reg_str(r"HKLM\SYSTEM\CurrentControlSet\Services\LanmanServer\Parameters", "SMB1");
    match reg_dword(&out, "SMB1") {
        Some(1) => fail(
            "smb1",
            "SMBv1 file sharing",
            "Network",
            Severity::High,
            "The old SMBv1 protocol is enabled; it has known exploits and is no longer safe",
            "Turn off SMB 1.0/CIFS File Sharing Support in Windows Features, then restart",
        ),
        _ => pass("smb1", "SMBv1 file sharing", "Network", Severity::High, "Off"),
    }
}

fn blank_password_check() -> SecurityCheck {
    let out = reg_str(r"HKLM\SYSTEM\CurrentControlSet\Control\Lsa", "LimitBlankPasswordUse");
    match reg_dword(&out, "LimitBlankPasswordUse") {
        Some(0) => fail(
            "blank-passwords",
            "Blank-password sign-in",
            "Accounts",
            Severity::Medium,
            "Accounts without a password can sign in from other computers on the network",
            "Set a password on every local account, or set LimitBlankPasswordUse to 1 in Local Security Policy",
        ),
        // Missing = Windows default, which blocks blank-password network sign-in.
        _ => pass("blank-passwords", "Blank-password sign-in", "Accounts", Severity::Medium, "Blocked on the network"),
    }
}

fn risky_port(port: u16) -> Option<&'static str> {
    match port {
        21 => Some("FTP"),
        23 => Some("Telnet"),
        3389 => Some("Remote Desktop"),
        5900 => Some("VNC"),
        5985 | 5986 => Some("WinRM"),
        _ => None,
    }
}

/// Risky services listening on every interface (`0.0.0.0` / `[::]`).
fn exposed_ports(netstat: &str) -> Vec<(u16, &'static str)> {
    let mut found: Vec<(u16, &'static str)> = Vec::new();
    for line in netstat.lines() {
        let t: Vec<&str> = line.split_whitespace().collect();
        if t.len() < 4 || !t[0].eq_ignore_ascii_case("TCP") || !t.iter().any(|x| x.eq_ignore_ascii_case("LISTENING")) {
            continue;
        }
        let Some((host, port_s)) = t[1].rsplit_once(':') else { continue };
        if !(host == "0.0.0.0" || host == "[::]" || host == "*") {
            continue;
        }
        let Ok(port) = port_s.parse::<u16>() else { continue };
        if let Some(name) = risky_port(port) {
            if !found.iter().any(|(p, _)| *p == port) {
                found.push((port, name));
            }
        }
    }
    found.sort_by_key(|(p, _)| *p);
    found
}

fn exposed_ports_check() -> SecurityCheck {
    let found = exposed_ports(&sys_tool("netstat", &["-ano"]));
    if found.is_empty() {
        pass("exposed-ports", "Exposed services", "Network", Severity::High, "No remote-access services listening on all interfaces")
    } else {
        let list: Vec<String> = found.iter().map(|(p, n)| format!("{n} (port {p})")).collect();
        fail(
            "exposed-ports",
            "Exposed services",
            "Network",
            Severity::High,
            &format!("Listening on all interfaces: {}", list.join(", ")),
            "Turn off services you don't use, or block their ports in Windows Firewall",
        )
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_update_days_ago(last_success: &str, today_days: i64) -> Option<i64> {
    let date = last_success.split_whitespace().next()?;
    let mut it = date.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((today_days - days_from_civil(y, m, d)).max(0))
}

fn today_days() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

fn update_checks(reboot_pending: bool) -> Vec<SecurityCheck> {
    let mut checks = Vec::new();
    if reboot_pending {
        checks.push(fail(
            "update-reboot",
            "Pending restart",
            "Updates",
            Severity::Medium,
            "A Windows Update is waiting for a restart to finish installing",
            "Restart your PC when you can",
        ));
    } else {
        checks.push(pass("update-reboot", "Pending restart", "Updates", Severity::Medium, "No restart waiting"));
    }
    let out = reg_str(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\Results\Install", "LastSuccessTime");
    let last = reg_entries(&out).into_iter().find(|e| e.0 == "LastSuccessTime").map(|e| e.2);
    match last.as_deref().and_then(|s| parse_update_days_ago(s, today_days())) {
        Some(days) if days > 45 => checks.push(fail(
            "update-age",
            "Update history",
            "Updates",
            Severity::Medium,
            &format!("Windows last installed an update {days} days ago"),
            "Check for updates in Settings > Windows Update",
        )),
        Some(days) => checks.push(pass("update-age", "Update history", "Updates", Severity::Medium, &format!("Updated {days} day(s) ago"))),
        None => checks.push(unknown("update-age", "Update history", "Updates", Severity::Medium, "Couldn't read the last update date")),
    }
    checks
}

fn secure_boot_check() -> SecurityCheck {
    let out = reg_str(r"HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled");
    if out.trim().is_empty() {
        return unknown("secure-boot", "Secure Boot", "System", Severity::Medium, "Couldn't read Secure Boot state");
    }
    match reg_dword(&out, "UEFISecureBootEnabled") {
        Some(1) => pass("secure-boot", "Secure Boot", "System", Severity::Medium, "On"),
        Some(_) => fail(
            "secure-boot",
            "Secure Boot",
            "System",
            Severity::Medium,
            "Secure Boot is off, so boot-time malware isn't blocked",
            "Enable Secure Boot in your BIOS/UEFI settings (requires UEFI mode)",
        ),
        None => unknown("secure-boot", "Secure Boot", "System", Severity::Medium, "Couldn't read Secure Boot state"),
    }
}

/// Runs every security check. Some checks shell out, so call it from the startup thread.
pub fn collect(st: &Startup) -> SecurityReport {
    let mut checks = defender_checks();
    checks.push(firewall_check());
    checks.push(uac_check());
    checks.push(rdp_check());
    checks.push(smb1_check());
    checks.push(blank_password_check());
    checks.push(exposed_ports_check());
    checks.extend(update_checks(st.reboot_pending));
    checks.push(secure_boot_check());
    SecurityReport::new(checks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_ignores_unknown_and_weights_failures() {
        let checks = vec![
            pass("a", "A", "Cat", Severity::High, "ok"),
            unknown("b", "B", "Cat", Severity::High, "?"),
            fail("c", "C", "Cat", Severity::Medium, "bad", "fix it"),
            fail("d", "D", "Cat", Severity::Low, "meh", "fix it"),
        ];
        let r = SecurityReport::new(checks);
        assert_eq!(r.score, 85);
        assert_eq!(r.failed().len(), 2);
        assert_eq!(r.worst(), Some(Severity::Medium));
        assert_eq!(r.rating(), "Good");
        assert_eq!(SecurityReport::new(vec![]).score, 100);
        assert_eq!(SecurityReport::new(vec![fail("x", "X", "C", Severity::Critical, "x", "y")]).score, 65);
    }

    #[test]
    fn parses_defender_json() {
        let s = parse_defender(r#"{"RealTimeProtectionEnabled":true,"AntivirusSignatureAge":2,"AntivirusEnabled":true}"#).unwrap();
        assert!(s.real_time && s.antivirus);
        assert_eq!(s.signature_age_days, Some(2));
        let s = parse_defender(r#"{"RealTimeProtectionEnabled":false,"AntivirusEnabled":false}"#).unwrap();
        assert!(!s.real_time && !s.antivirus);
        assert!(parse_defender("").is_none());
        assert!(parse_defender("not json").is_none());
        assert!(parse_defender(r#"{"Other":1}"#).is_none());
    }

    #[test]
    fn finds_exposed_risky_ports_only() {
        let ns = "  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1000\r\n\
                  \x20 TCP    0.0.0.0:3389           0.0.0.0:0              LISTENING       2000\r\n\
                  \x20 TCP    127.0.0.1:5900         0.0.0.0:0              LISTENING       3000\r\n\
                  \x20 TCP    [::]:5985              [::]:0                 LISTENING       4000\r\n\
                  \x20 TCP    0.0.0.0:3389           0.0.0.0:0              LISTENING       2001\r\n\
                  \x20 TCP    192.168.1.5:23        0.0.0.0:0              LISTENING       5000\r\n\
                  \x20 UDP    0.0.0.0:23             *:*                                    6000\r\n\
                  \x20 TCP    0.0.0.0:443            0.0.0.0:0              ESTABLISHED     7000\r\n";
        assert_eq!(exposed_ports(ns), vec![(3389, "Remote Desktop"), (5985, "WinRM")]);
        assert!(exposed_ports("").is_empty());
        assert!(exposed_ports("  TCP    0.0.0.0:135    0.0.0.0:0    LISTENING    1\r\n").is_empty());
    }

    #[test]
    fn civil_day_numbers() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 1, 1), 10_957);
        assert_eq!(days_from_civil(2024, 3, 1) - days_from_civil(2024, 2, 28), 2); // leap year
        assert_eq!(days_from_civil(2024, 1, 2) - days_from_civil(2024, 1, 1), 1);
        let today = days_from_civil(2026, 12, 16);
        assert_eq!(parse_update_days_ago("2026-12-01 03:12:00", today), Some(15));
        assert_eq!(parse_update_days_ago("2027-01-01 00:00:00", today), Some(0));
        assert_eq!(parse_update_days_ago("garbage", today), None);
        assert_eq!(parse_update_days_ago("2026-13-01 00:00:00", today), None);
    }

    #[test]
    fn severity_ordering_and_weights() {
        assert!(Severity::Critical > Severity::High);
        assert!(Severity::High > Severity::Medium);
        assert!(Severity::Medium > Severity::Low);
        assert_eq!(Severity::Critical.weight(), 35);
        assert_eq!(Severity::Low.label(), "Low");
    }
}
