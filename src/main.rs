//! PcStat: PC stats at a glance. Read-only, no network, writes nothing to disk.

use std::{collections::HashMap, process::Command, thread, time::Duration};
use sysinfo::{Disks, System};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;
const TOP_APPS: usize = 10;

fn main() {
    let watch = std::env::args().any(|a| a == "--watch" || a == "-w");
    let mut sys = System::new_all();
    // Shells out to Windows tools, so run once rather than every refresh.
    let checks = if cfg!(windows) { valorant_checks() } else { Vec::new() };

    loop {
        // CPU usage needs two samples spaced apart.
        thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_secs(1)));
        sys.refresh_all();
        if watch {
            // shortcut: ANSI clear needs a VT terminal (Windows Terminal is default on Win11); old conhost shows junk.
            print!("\x1b[2J\x1b[H");
        }
        render(&sys, &Disks::new_with_refreshed_list(), &checks);
        if !watch {
            break;
        }
        println!("\n(refreshing every 2s, Ctrl+C to quit)");
        thread::sleep(Duration::from_secs(1));
    }
}

fn render(sys: &System, disks: &Disks, checks: &[(&str, bool, String)]) {
    let cpu = sys.global_cpu_usage() as f64;
    let (used, total) = (sys.used_memory() as f64, sys.total_memory() as f64);

    println!("== PcStat ==");
    println!("CPU  {}", bar(cpu));
    println!("RAM  {}  {:.1} / {:.1} GB", bar(pct(used, total)), used / GB, total / GB);

    println!("\n-- Disks --");
    for d in disks.list() {
        let (free, size) = (d.available_space() as f64, d.total_space() as f64);
        println!(
            "{:<6} {}  {:.0} GB free of {:.0} GB",
            d.mount_point().display(),
            bar(pct(size - free, size)),
            free / GB,
            size / GB
        );
    }

    println!("\n-- Top apps (by RAM) --");
    let cores = sys.cpus().len().max(1) as f32;
    println!("{:<28} {:>8} {:>6}", "APP", "RAM", "CPU");
    for (name, (mem, cpu)) in top_apps(sys) {
        println!("{:<28} {:>5.0} MB {:>5.1}%", truncate(&name, 28), mem as f64 / 1048576.0, cpu / cores);
    }

    if !checks.is_empty() {
        println!("\n-- Valorant ready? --");
        for (name, ok, detail) in checks {
            let mark = if *ok { "\x1b[32m[OK]\x1b[0m" } else { "\x1b[31m[!!]\x1b[0m" };
            println!("{mark} {name:<12} {detail}");
        }
        let ready = checks.iter().all(|c| c.1);
        println!("=> {}", if ready { "\x1b[32mReady to play\x1b[0m" } else { "\x1b[31mNot ready, fix the [!!] items\x1b[0m" });
    }
}

/// Groups processes by name (Chrome = one row, not 30) and sorts by RAM.
fn top_apps(sys: &System) -> Vec<(String, (u64, f32))> {
    let mut apps: HashMap<String, (u64, f32)> = HashMap::new();
    for p in sys.processes().values() {
        let name = p.name().to_string_lossy().into_owned();
        if name == "System Idle Process" {
            continue;
        }
        let e = apps.entry(name).or_default();
        e.0 += p.memory();
        e.1 += p.cpu_usage();
    }
    let mut v: Vec<_> = apps.into_iter().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.1 .0));
    v.truncate(TOP_APPS);
    v
}

fn valorant_checks() -> Vec<(&'static str, bool, String)> {
    let tpm = sys_tool("tpmtool", &["getdeviceinformation"]);
    let sb = sys_tool(
        "reg",
        &["query", r"HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State", "/v", "UEFISecureBootEnabled"],
    );
    let vgk = sys_tool("sc", &["query", "vgk"]);

    let tpm_ok = tpm_is_2_0(&tpm);
    let sb_ok = secure_boot_on(&sb);
    let (vgk_ok, vgk_msg) = vanguard_state(&vgk);
    vec![
        ("TPM 2.0", tpm_ok, if tpm_ok { "present".into() } else { "missing or off: enable fTPM/PTT in BIOS".into() }),
        ("Secure Boot", sb_ok, if sb_ok { "on".into() } else { "off: enable in BIOS (UEFI mode)".into() }),
        ("Vanguard", vgk_ok, vgk_msg.into()),
    ]
}

/// Runs a tool from System32 by full path so a planted exe in PATH/cwd can't hijack it.
fn sys_tool(name: &str, args: &[&str]) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Command::new(format!(r"{root}\System32\{name}.exe"))
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

// shortcut: parsers match English tool output; on non-English Windows they report "not ok". Upgrade to WMI/registry if that bites.
fn tpm_is_2_0(out: &str) -> bool {
    out.contains("TPM Present: True") && out.contains("TPM Version: 2.0")
}

fn secure_boot_on(out: &str) -> bool {
    out.lines().any(|l| l.contains("UEFISecureBootEnabled") && l.trim_end().ends_with("0x1"))
}

fn vanguard_state(out: &str) -> (bool, &'static str) {
    if out.contains("RUNNING") {
        (true, "vgk driver running")
    } else if out.contains("SERVICE_NAME") {
        (false, "installed but not running: reboot your PC")
    } else {
        (false, "not installed: install via Riot Client")
    }
}

fn pct(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { part / whole * 100.0 } else { 0.0 }
}

/// `[#########-----------]  45.0%`, green < 60, yellow < 85, red above.
fn bar(p: f64) -> String {
    let p = p.clamp(0.0, 100.0);
    let n = (p / 5.0).round() as usize;
    let color = if p < 60.0 { 32 } else if p < 85.0 { 33 } else { 31 };
    format!("\x1b[{color}m[{}{}]\x1b[0m {p:5.1}%", "#".repeat(n), "-".repeat(20 - n))
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max - 1).collect::<String>() + "~" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_tool_output() {
        assert!(tpm_is_2_0("-TPM Present: True\n-TPM Version: 2.0\n"));
        assert!(!tpm_is_2_0("-TPM Present: True\n-TPM Version: 1.2\n"));
        assert!(!tpm_is_2_0(""));

        assert!(secure_boot_on("    UEFISecureBootEnabled    REG_DWORD    0x1\r\n"));
        assert!(!secure_boot_on("    UEFISecureBootEnabled    REG_DWORD    0x0\r\n"));
        assert!(!secure_boot_on(""));

        assert!(vanguard_state("SERVICE_NAME: vgk\n STATE : 4  RUNNING").0);
        assert_eq!(vanguard_state("SERVICE_NAME: vgk\n STATE : 1  STOPPED").1, "installed but not running: reboot your PC");
        assert!(!vanguard_state("[SC] OpenService FAILED 1060").0);
    }

    #[test]
    fn bar_and_pct_edges() {
        assert_eq!(pct(1.0, 0.0), 0.0);
        assert!(bar(150.0).contains("100.0%"));
        assert!(bar(-5.0).contains("  0.0%"));
        assert_eq!(truncate("abcdef", 4), "abc~");
    }
}
