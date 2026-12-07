//! PcStat: PC stats at a glance. Read-only, writes nothing to disk.
//! Only network use: one ping to 1.1.1.1 per refresh.

use std::{
    collections::HashMap,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Disks, Networks, Pid, System};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;
const MB: f64 = 1024.0 * 1024.0;
const TOP_APPS: usize = 10;
const TOP_NET_APPS: usize = 5;
const PING_HOST: &str = "1.1.1.1";
const LAUNCHERS: &[(&str, &str)] = &[
    ("steam.exe", "Steam"),
    ("EpicGamesLauncher.exe", "Epic"),
    ("Battle.net.exe", "Battle.net"),
    ("EADesktop.exe", "EA App"),
    ("UbisoftConnect.exe", "Ubisoft Connect"),
    ("GalaxyClient.exe", "GOG Galaxy"),
];

/// Collected once at startup: these shell out to slower Windows tools.
struct Startup {
    specs: Vec<(&'static str, String)>,
    checks: Vec<(&'static str, bool, String)>,
    crashes: usize,
    bad_devices: Vec<String>,
    reboot_pending: bool,
}

struct Gpu {
    name: String,
    util: f64,
    mem_used: f64,
    mem_total: f64,
    temp: f64,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let watch = args.iter().any(|a| a == "--watch" || a == "-w");
    let by_cpu = args.iter().any(|a| a == "--cpu");

    let mut sys = System::new_all();
    let mut nets = Networks::new_with_refreshed_list();
    let mut last = Instant::now();
    let st = startup(&sys);

    loop {
        // CPU usage and network speed need two samples spaced apart.
        thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_secs(1)));
        sys.refresh_all();
        nets.refresh(true);
        let secs = last.elapsed().as_secs_f64();
        last = Instant::now();
        let (down, up) = nets
            .values()
            .fold((0u64, 0u64), |(d, u), n| (d + n.received(), u + n.transmitted()));

        if watch {
            // shortcut: ANSI clear needs a VT terminal (Windows Terminal is default on Win11); old conhost shows junk.
            print!("\x1b[2J\x1b[H");
        }
        render(&sys, &Disks::new_with_refreshed_list(), (down as f64 / secs, up as f64 / secs), by_cpu, &st);
        if !watch {
            break;
        }
        println!("\n(refreshing every ~2s, Ctrl+C to quit)");
    }
}

fn startup(sys: &System) -> Startup {
    let cpu = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
    let cores = sys.physical_core_count().unwrap_or(0);
    let mut specs = vec![
        ("OS", System::long_os_version().unwrap_or_default()),
        ("CPU", format!("{cpu} ({cores} cores / {} threads)", sys.cpus().len())),
        ("RAM", format!("{:.0} GB", sys.total_memory() as f64 / GB)),
    ];
    if !cfg!(windows) {
        return Startup { specs, checks: Vec::new(), crashes: 0, bad_devices: Vec::new(), reboot_pending: false };
    }
    let gpu_reg = sys_tool(
        "reg",
        &["query", r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}", "/s", "/v", "DriverDesc"],
    );
    specs.push(("GPU", parse_reg_values(&gpu_reg, "DriverDesc").join(" + ")));

    Startup {
        specs,
        checks: valorant_checks(),
        // Level 1 = Critical, e.g. Kernel-Power 41 (PC shut off / crashed without a clean shutdown).
        crashes: sys_tool(
            "wevtutil",
            &["qe", "System", "/q:*[System[(Level=1) and TimeCreated[timediff(@SystemTime) <= 604800000]]]", "/f:text"],
        )
        .matches("Event[")
        .count(),
        bad_devices: parse_field(&sys_tool("pnputil", &["/enum-devices", "/problem"]), "Device Description:"),
        reboot_pending: sys_tool("reg", &["query", r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired"])
            .contains("RebootRequired"),
    }
}

fn render(sys: &System, disks: &Disks, (down, up): (f64, f64), by_cpu: bool, st: &Startup) {
    let mut problems: Vec<String> = Vec::new();

    println!("== PcStat ==");
    for (k, v) in &st.specs {
        println!("{k:<7} {v}");
    }
    let uptime = System::uptime();
    println!("Uptime  {}d {}h {}m", uptime / 86400, uptime / 3600 % 24, uptime / 60 % 60);
    if uptime >= 3 * 86400 {
        problems.push(format!("PC has been on for {} days: a restart clears leaks and finishes updates", uptime / 86400));
    }

    println!("\n-- Usage --");
    let cpu = sys.global_cpu_usage() as f64;
    let (used, total) = (sys.used_memory() as f64, sys.total_memory() as f64);
    let ram = pct(used, total);
    println!("CPU  {}", bar(cpu));
    println!("RAM  {}  {:.1} / {:.1} GB", bar(ram), used / GB, total / GB);
    if cpu >= 90.0 {
        problems.push("CPU is maxed out: check Top apps".into());
    }
    if ram >= 90.0 {
        problems.push("RAM is almost full: close some apps".into());
    }
    if let Some(g) = nvidia_gpu() {
        println!("GPU  {}  {:.0} / {:.0} MB VRAM  {:.0}C  ({})", bar(g.util), g.mem_used, g.mem_total, g.temp, g.name);
        if g.temp >= 85.0 {
            problems.push(format!("GPU is hot ({:.0}C): clean fans / check airflow", g.temp));
        }
    }

    println!("\n-- Disks --");
    for d in disks.list() {
        let (free, size) = (d.available_space() as f64, d.total_space() as f64);
        let mount = d.mount_point().display();
        println!("{mount:<6} {}  {:.0} GB free of {:.0} GB", bar(pct(size - free, size)), free / GB, size / GB);
        if size > 0.0 && (free / size < 0.10 || free < 10.0 * GB) {
            problems.push(format!("Disk {mount} is almost full ({:.0} GB free)", free / GB));
        }
    }

    println!("\n-- Network --");
    let ping = if cfg!(windows) { parse_ping(&sys_tool("PING", &["-n", "1", "-w", "1000", PING_HOST])) } else { None };
    let ping_txt = ping.map_or("timeout".to_string(), |p| format!("{p} ms"));
    println!("Down {}/s   Up {}/s   Ping {ping_txt} ({PING_HOST})", fmt_bytes(down), fmt_bytes(up));
    match ping {
        None => problems.push(format!("No internet: ping to {PING_HOST} timed out")),
        Some(p) if p >= 100 => problems.push(format!("High ping ({p} ms): something may be hogging your connection")),
        _ => {}
    }
    let net_apps = net_apps(sys);
    if !net_apps.is_empty() {
        // shortcut: per-app MB/s needs admin + ETW tracing; open connection count is the no-admin stand-in.
        println!("Apps with most open connections:");
        for (name, n) in net_apps {
            println!("  {:<28} {n} connections", truncate(&name, 28));
        }
    }

    println!("\n-- Top apps (by {}) --", if by_cpu { "CPU" } else { "RAM" });
    let cores = sys.cpus().len().max(1) as f32;
    println!("{:<28} {:>8} {:>6}", "APP", "RAM", "CPU");
    for (name, (mem, cpu)) in top_apps(sys, by_cpu) {
        println!("{:<28} {:>5.0} MB {:>5.1}%", truncate(&name, 28), mem as f64 / MB, cpu / cores);
    }
    let launchers = running_launchers(sys);
    if !launchers.is_empty() {
        println!("Launchers open: {} (close them before gaming for more RAM/FPS)", launchers.join(", "));
    }

    if !st.checks.is_empty() {
        println!("\n-- Valorant ready? --");
        for (name, ok, detail) in &st.checks {
            let mark = if *ok { "\x1b[32m[OK]\x1b[0m" } else { "\x1b[31m[!!]\x1b[0m" };
            println!("{mark} {name:<12} {detail}");
            if !ok {
                problems.push(format!("Valorant: {name} {detail}"));
            }
        }
    }

    if st.crashes > 0 {
        problems.push(format!(
            "{} crash / unexpected shutdown(s) in the last 7 days (Event Viewer > System > Critical)",
            st.crashes
        ));
    }
    for d in &st.bad_devices {
        problems.push(format!("Device has a driver problem: {d} (check Device Manager)"));
    }
    if st.reboot_pending {
        problems.push("Windows Update is waiting for a restart".into());
    }

    println!("\n-- Problems --");
    if problems.is_empty() {
        println!("\x1b[32mNo problems found\x1b[0m");
    }
    for p in &problems {
        println!("\x1b[31m!\x1b[0m {p}");
    }
}

/// Groups processes by name (Chrome = one row, not 30), sorted by RAM or CPU.
fn top_apps(sys: &System, by_cpu: bool) -> Vec<(String, (u64, f32))> {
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
    if by_cpu {
        v.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
    } else {
        v.sort_by_key(|a| std::cmp::Reverse(a.1 .0));
    }
    v.truncate(TOP_APPS);
    v
}

fn running_launchers(sys: &System) -> Vec<&'static str> {
    let names: Vec<String> = sys.processes().values().map(|p| p.name().to_string_lossy().to_lowercase()).collect();
    LAUNCHERS.iter().filter(|(exe, _)| names.contains(&exe.to_lowercase())).map(|(_, label)| *label).collect()
}

fn net_apps(sys: &System) -> Vec<(String, usize)> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (pid, n) in parse_established(&sys_tool("NETSTAT", &["-ano"])) {
        let name = sys
            .process(Pid::from_u32(pid))
            .map_or_else(|| format!("pid {pid}"), |p| p.name().to_string_lossy().into_owned());
        *by_name.entry(name).or_default() += n;
    }
    let mut v: Vec<_> = by_name.into_iter().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.1));
    v.truncate(TOP_NET_APPS);
    v
}

fn nvidia_gpu() -> Option<Gpu> {
    if !cfg!(windows) {
        return None;
    }
    // shortcut: NVIDIA only (nvidia-smi ships in System32 with the driver); AMD/Intel GPUs just skip this line.
    let out = sys_tool(
        "nvidia-smi",
        &["--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu", "--format=csv,noheader,nounits"],
    );
    parse_gpu(out.lines().next()?)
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

/// `Reply from 1.1.1.1: bytes=32 time=25ms TTL=57` -> 25. `time<1ms` -> 1.
fn parse_ping(out: &str) -> Option<u32> {
    let i = out.find("time=").or_else(|| out.find("time<"))?;
    out[i + 5..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

/// Counts ESTABLISHED TCP connections per PID from `netstat -ano`.
fn parse_established(out: &str) -> HashMap<u32, usize> {
    let mut m = HashMap::new();
    for l in out.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        if let [_, _, _, "ESTABLISHED", pid] = t[..] {
            if let Ok(pid) = pid.parse() {
                *m.entry(pid).or_default() += 1;
            }
        }
    }
    m
}

/// `NVIDIA GeForce RTX 3050 Laptop GPU, 29, 1579, 4096, 80`
fn parse_gpu(line: &str) -> Option<Gpu> {
    let f: Vec<&str> = line.split(',').map(str::trim).collect();
    let n = |i: usize| f.get(i)?.parse::<f64>().ok();
    Some(Gpu { name: f.first()?.to_string(), util: n(1)?, mem_used: n(2)?, mem_total: n(3)?, temp: n(4)? })
}

/// Values of `reg query ... /v <name>` lines: `    DriverDesc    REG_SZ    Intel Iris Xe`.
fn parse_reg_values(out: &str, name: &str) -> Vec<String> {
    out.lines()
        .filter(|l| l.trim_start().starts_with(name))
        .filter_map(|l| l.split("REG_SZ").nth(1))
        .map(|v| v.trim().to_string())
        .collect()
}

/// Values of `Key:   value` lines, e.g. pnputil's `Device Description:`.
fn parse_field(out: &str, key: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.trim().strip_prefix(key)).map(|v| v.trim().to_string()).collect()
}

fn fmt_bytes(b: f64) -> String {
    if b >= MB { format!("{:.1} MB", b / MB) } else { format!("{:.0} KB", b / 1024.0) }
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
    fn parses_network_and_gpu() {
        assert_eq!(parse_ping("Reply from 1.1.1.1: bytes=32 time=25ms TTL=57"), Some(25));
        assert_eq!(parse_ping("Reply from 1.1.1.1: bytes=32 time<1ms TTL=57"), Some(1));
        assert_eq!(parse_ping("Request timed out."), None);

        let ns = "  TCP    10.0.0.2:5000   1.2.3.4:443   ESTABLISHED   42\r\n\
                  \x20 TCP    10.0.0.2:5001   1.2.3.4:443   ESTABLISHED   42\r\n\
                  \x20 TCP    0.0.0.0:135     0.0.0.0:0     LISTENING     7\r\n\
                  \x20 UDP    0.0.0.0:500     *:*                         9\r\n";
        let m = parse_established(ns);
        assert_eq!(m.get(&42), Some(&2));
        assert_eq!(m.len(), 1);

        let g = parse_gpu("NVIDIA GeForce RTX 3050 Laptop GPU, 29, 1579, 4096, 80").unwrap();
        assert_eq!((g.name.as_str(), g.util, g.temp), ("NVIDIA GeForce RTX 3050 Laptop GPU", 29.0, 80.0));
        assert!(parse_gpu("garbage").is_none());
        assert!(parse_gpu("Name, [N/A], 1, 2, 3").is_none());
    }

    #[test]
    fn parses_specs_and_devices() {
        let reg = "HKEY...\\0000\r\n    DriverDesc    REG_SZ    Intel(R) Iris(R) Xe Graphics\r\n\r\n    DriverDesc    REG_SZ    NVIDIA RTX\r\n";
        assert_eq!(parse_reg_values(reg, "DriverDesc"), ["Intel(R) Iris(R) Xe Graphics", "NVIDIA RTX"]);
        let pnp = "Instance ID:   X\r\nDevice Description:         Broken Thing\r\nStatus: Problem\r\n";
        assert_eq!(parse_field(pnp, "Device Description:"), ["Broken Thing"]);
        assert!(parse_field("No devices were found on the system.", "Device Description:").is_empty());
    }

    #[test]
    fn bar_and_pct_edges() {
        assert_eq!(pct(1.0, 0.0), 0.0);
        assert!(bar(150.0).contains("100.0%"));
        assert!(bar(-5.0).contains("  0.0%"));
        assert_eq!(truncate("abcdef", 4), "abc~");
        assert_eq!(fmt_bytes(2.0 * MB), "2.0 MB");
    }
}
