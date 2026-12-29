//! Stat collection shared by the terminal app (`kerno`) and the desktop app (`kerno-gui`).
//! Read-only. Network use: pings to 1.1.1.1. Disk use: one temp battery report, deleted right away.

pub mod alerts;
pub mod cleanup;
pub mod config;
pub mod power;
pub mod roblox;
pub mod security;

pub use alerts::{AlertEngine, Category, Level, Notification};
pub use power::{Battery, BatteryState};
pub use security::{CheckStatus, SecurityCheck, SecurityReport, Severity};

use power::BatteryMonitor;
use std::{
    collections::{HashMap, VecDeque},
    process::Command,
    thread,
    time::Instant,
};
use sysinfo::{Disks, Networks, Pid, System};

pub const GB: f64 = 1024.0 * 1024.0 * 1024.0;
pub const MB: f64 = 1024.0 * 1024.0;
pub const PING_HOST: &str = "1.1.1.1";
pub const TOP_APPS: usize = 10;
const TOP_NET_APPS: usize = 5;
const PING_HISTORY: usize = 20;
pub(crate) const MAX_STARTUP_APPS: usize = 8;
const LAUNCHERS: &[(&str, &str)] = &[
    ("steam.exe", "Steam"),
    ("EpicGamesLauncher.exe", "Epic"),
    ("Battle.net.exe", "Battle.net"),
    ("EADesktop.exe", "EA App"),
    ("UbisoftConnect.exe", "Ubisoft Connect"),
    ("GalaxyClient.exe", "GOG Galaxy"),
];

pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

/// Collected once: these shell out to slower Windows tools.
pub struct Startup {
    pub specs: Vec<(&'static str, String)>,
    pub valorant: Vec<Check>,
    pub fps: Vec<Check>,
    pub startup_apps: Vec<String>,
    /// Full-charge capacity as % of design capacity. None = no battery.
    pub battery_health: Option<f64>,
    pub crashes: usize,
    pub bad_devices: Vec<String>,
    pub reboot_pending: bool,
    /// Security posture checks and 0–100 score.
    pub security: SecurityReport,
    pub ram: RamHealth,
    pub roblox: roblox::Roblox,
}

/// One installed memory module.
#[derive(Clone, Debug, PartialEq)]
pub struct RamStick {
    pub gb: f64,
    /// Running speed in MT/s (0 = unknown).
    pub speed: u32,
    pub maker: String,
}

#[derive(Default)]
pub struct RamHealth {
    pub sticks: Vec<RamStick>,
    /// Last Windows Memory Diagnostic: `Some(true)` = no errors, `Some(false)` = errors, `None` = never run.
    pub diag_ok: Option<bool>,
    pub diag_date: Option<String>,
    /// Mem Reduct's exe, if installed.
    pub memreduct: Option<std::path::PathBuf>,
}

impl RamHealth {
    /// Hardware advice in plain words, or `None` when nothing stands out.
    pub fn advice(&self) -> Option<String> {
        match self.sticks.as_slice() {
            [] => None,
            [_] => Some("One memory stick means single-channel RAM: a matching second stick can noticeably raise FPS".into()),
            s if s.iter().any(|x| x.speed != s[0].speed) => {
                Some(format!("Sticks run at different speeds, so all run at the slowest ({} MT/s)", s.iter().map(|x| x.speed).min().unwrap_or(0)))
            }
            _ => None,
        }
    }
}

pub struct Gpu {
    pub name: String,
    pub util: f64,
    pub mem_used: f64,
    pub mem_total: f64,
    pub temp: f64,
}

pub struct DiskInfo {
    pub mount: String,
    pub free: f64,
    pub total: f64,
}

pub struct Ping {
    pub last: Option<u32>,
    pub avg: Option<f64>,
    pub jitter: Option<f64>,
    pub loss: f64,
}

#[derive(Clone)]
pub struct App {
    pub name: String,
    pub mem: u64,
    /// % of the whole CPU (already divided by thread count).
    pub cpu: f32,
}

pub struct Live {
    pub cpu: f64,
    pub ram_used: f64,
    pub ram_total: f64,
    pub gpu: Option<Gpu>,
    pub disks: Vec<DiskInfo>,
    pub down: f64,
    pub up: f64,
    pub ping: Ping,
    pub net_apps: Vec<(String, usize)>,
    /// Every app, grouped by name, sorted by RAM. Use `top_apps` for the top N.
    pub apps: Vec<App>,
    pub launchers: Vec<&'static str>,
    pub uptime: u64,
    pub battery: Option<Battery>,
    /// Page file in use / total, bytes.
    pub pagefile_used: f64,
    pub pagefile_total: f64,
    /// System-wide commit charge: used / limit / peak since boot, bytes.
    pub commit_used: f64,
    pub commit_limit: f64,
    pub commit_peak: f64,
    /// Standby/system cache, bytes.
    pub cache: f64,
    /// Running Roblox player windows.
    pub roblox_procs: usize,
}

impl Live {
    pub fn top_apps(&self, by_cpu: bool) -> Vec<App> {
        let mut v = self.apps.clone();
        if by_cpu {
            v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        }
        v.truncate(TOP_APPS);
        v
    }
}

/// Keeps the state live stats need between samples (CPU deltas, network counters, ping history).
pub struct Monitor {
    sys: System,
    nets: Networks,
    last: Instant,
    pings: VecDeque<Option<u32>>,
    bat: BatteryMonitor,
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

impl Monitor {
    pub fn new() -> Self {
        Self {
            sys: System::new_all(),
            nets: Networks::new_with_refreshed_list(),
            last: Instant::now(),
            pings: VecDeque::new(),
            bat: BatteryMonitor::new(),
        }
    }

    /// Takes a fresh reading. Call about once a second. `pings` > 1 gives jitter/loss on a one-shot run.
    pub fn sample(&mut self, pings: u32) -> Live {
        for p in ping_burst(pings) {
            self.pings.push_back(p);
        }
        while self.pings.len() > PING_HISTORY {
            self.pings.pop_front();
        }
        // CPU usage needs two samples spaced apart.
        thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.saturating_sub(self.last.elapsed()));
        self.sys.refresh_all();
        self.nets.refresh(true);
        let secs = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();

        let sys = &self.sys;
        let (down, up) = self.nets.values().fold((0u64, 0u64), |(d, u), n| (d + n.received(), u + n.transmitted()));
        let vm = virtual_memory(sys);
        Live {
            cpu: sys.global_cpu_usage() as f64,
            ram_used: sys.used_memory() as f64,
            ram_total: sys.total_memory() as f64,
            gpu: nvidia_gpu(),
            disks: Disks::new_with_refreshed_list()
                .list()
                .iter()
                .map(|d| DiskInfo {
                    mount: d.mount_point().display().to_string(),
                    free: d.available_space() as f64,
                    total: d.total_space() as f64,
                })
                .collect(),
            down: down as f64 / secs,
            up: up as f64 / secs,
            ping: ping_stats(&self.pings),
            net_apps: net_apps(sys),
            apps: group_apps(sys),
            launchers: running_launchers(sys),
            uptime: System::uptime(),
            battery: self.bat.sample(),
            pagefile_used: vm.pagefile_used,
            pagefile_total: vm.pagefile_total,
            commit_used: vm.commit_used,
            commit_limit: vm.commit_limit,
            commit_peak: vm.commit_peak,
            cache: vm.cache,
            roblox_procs: sys.processes().values().filter(|p| p.name().eq_ignore_ascii_case(roblox::PLAYER_EXE)).count(),
        }
    }
}

/// Slow one-time checks. Run it on its own thread so the first live reading isn't held up.
pub fn startup() -> Startup {
    let sys = System::new_all();
    let cpu = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
    let cores = sys.physical_core_count().unwrap_or(0);
    let gpus = reg_entries(&sys_tool(
        "reg",
        &["query", r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}", "/s", "/v", "DriverDesc"],
    ));
    let mut st = Startup {
        specs: vec![
            ("OS", System::long_os_version().unwrap_or_default()),
            ("CPU", format!("{cpu} ({cores} cores / {} threads)", sys.cpus().len())),
            ("RAM", format!("{:.0} GB", sys.total_memory() as f64 / GB)),
            ("GPU", gpus.into_iter().map(|e| e.2).collect::<Vec<_>>().join(" + ")),
        ],
        valorant: valorant_checks(),
        fps: fps_checks(),
        startup_apps: startup_apps(),
        battery_health: battery_health(),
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
        security: SecurityReport::default(),
        ram: ram_health(),
        roblox: roblox::Roblox::default(),
    };
    st.roblox = roblox::detect(&st.startup_apps);
    st.security = security::collect(&st);
    st
}

fn ram_health() -> RamHealth {
    let sticks = parse_ram_sticks(&sys_tool(
        r"WindowsPowerShell\v1.0\powershell",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_PhysicalMemory | ForEach-Object { \"$($_.Capacity)|$($_.ConfiguredClockSpeed)|$($_.Manufacturer)\" }",
        ],
    ));
    let diag = sys_tool(
        "wevtutil",
        &["qe", "System", "/q:*[System[Provider[@Name='Microsoft-Windows-MemoryDiagnostics-Results']]]", "/c:1", "/rd:true", "/f:text"],
    );
    let (diag_ok, diag_date) = parse_memory_diag(&diag);
    RamHealth { sticks, diag_ok, diag_date, memreduct: memreduct_path() }
}

/// `8589934592|3200|SK Hynix` lines from the Win32_PhysicalMemory query.
fn parse_ram_sticks(out: &str) -> Vec<RamStick> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.trim().splitn(3, '|');
            let bytes: f64 = f.next()?.parse().ok()?;
            let speed = f.next()?.parse().unwrap_or(0);
            Some(RamStick { gb: bytes / GB, speed, maker: f.next().unwrap_or("").trim().to_string() })
        })
        .collect()
}

/// Latest Windows Memory Diagnostic result from its event text.
fn parse_memory_diag(out: &str) -> (Option<bool>, Option<String>) {
    if !out.contains("Event[") {
        return (None, None);
    }
    let date = parse_field(out, "Date:").into_iter().next().map(|d| d.chars().take(10).collect());
    // Event 1201 = no errors, 1202 = hardware errors found.
    let ok = !(out.contains("Event ID: 1202") || out.contains("detected hardware errors"));
    (Some(ok), date)
}

/// Opens a file, program or URL the way Explorer would. Programs that need admin show the UAC prompt.
pub fn shell_open(target: &str) -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(hwnd: isize, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    }
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (op, file) = (wide("open"), wide(target));
    const SW_SHOWNORMAL: i32 = 1;
    // SAFETY: null-terminated UTF-16 strings that outlive the call; return > 32 means success.
    unsafe { ShellExecuteW(0, op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) > 32 }
}

pub const MEMREDUCT_URL: &str = "https://github.com/henrypp/memreduct/releases";

/// Mem Reduct's exe, if installed (default folders, then its uninstall entry).
pub fn memreduct_path() -> Option<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|p| std::path::PathBuf::from(p).join("Mem Reduct"))
        .collect();
    let reg = sys_tool("reg", &["query", r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\memreduct", "/v", "InstallLocation"]);
    if let Some((_, _, loc)) = reg_entries(&reg).into_iter().find(|e| e.0 == "InstallLocation") {
        dirs.push(loc.trim_matches('"').into());
    }
    dirs.into_iter().map(|d| d.join("memreduct.exe")).find(|p| p.is_file())
}

/// Windows Memory Diagnostic (asks to restart and tests RAM before Windows loads).
pub fn memory_test_path() -> String {
    format!(r"{}\System32\mdsched.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
}

/// Everything worth fixing, in plain words. Empty = all good.
pub fn problems(st: &Startup, l: &Live) -> Vec<String> {
    let mut p = Vec::new();
    if l.uptime >= 3 * 86400 {
        p.push(format!("PC has been on for {} days: a restart clears leaks and finishes updates", l.uptime / 86400));
    }
    if l.cpu >= 90.0 {
        p.push("CPU is maxed out: check Top apps".into());
    }
    if pct(l.ram_used, l.ram_total) >= 90.0 {
        p.push("RAM is almost full: close some apps".into());
    }
    if let Some(g) = l.gpu.as_ref().filter(|g| g.temp >= 85.0) {
        p.push(format!("GPU is hot ({:.0}C): clean fans / check airflow", g.temp));
    }
    for d in l.disks.iter().filter(|d| d.total > 0.0 && (d.free / d.total < 0.10 || d.free < 10.0 * GB)) {
        p.push(format!("Disk {} is almost full: only {:.0} GB free, clear space or run Disk Cleanup", d.mount, d.free / GB));
    }
    match (l.ping.last, l.ping.avg) {
        (None, _) => p.push(format!("No internet: ping to {PING_HOST} timed out")),
        (_, Some(a)) if a >= 100.0 => p.push(format!("High ping ({a:.0} ms): something may be hogging your connection")),
        _ => {}
    }
    if l.ping.loss >= 5.0 {
        p.push(format!("Packet loss {:.0}%: expect rubber-banding in games (try a cable instead of Wi-Fi)", l.ping.loss));
    }
    if let Some(j) = l.ping.jitter.filter(|j| *j >= 30.0) {
        p.push(format!("Unstable ping (jitter {j:.0} ms): try a cable instead of Wi-Fi"));
    }
    for c in st.valorant.iter().filter(|c| !c.ok) {
        p.push(format!("Valorant needs {}: {}", c.name, c.detail));
    }
    for c in st.fps.iter().filter(|c| !c.ok) {
        p.push(format!("{} is costing FPS: {}", c.name, c.detail));
    }
    if let Some(b) = &l.battery {
        if !b.plugged_in {
            p.push("Running on battery: plug in for full CPU/GPU power".into());
        }
        if b.saver {
            p.push("Battery saver is on: it limits performance".into());
        }
    }
    if let Some(h) = st.battery_health.filter(|h| *h < 60.0) {
        p.push(format!("Battery health is {h:.0}%: it holds much less charge than new, consider replacing it"));
    }
    if st.startup_apps.len() > MAX_STARTUP_APPS {
        p.push(format!(
            "{} apps start with Windows: turn some off in Task Manager > Startup apps",
            st.startup_apps.len()
        ));
    }
    if st.crashes > 0 {
        p.push(format!(
            "{} crash(es) or unexpected shutdown(s) in 7 days: see Event Viewer > Windows Logs > System, Critical",
            st.crashes
        ));
    }
    for d in &st.bad_devices {
        p.push(format!("{d} has a driver problem: update or reinstall it in Device Manager"));
    }
    if st.reboot_pending {
        p.push("Windows Update is waiting for a restart: restart when you can".into());
    }
    for c in st.security.failed() {
        p.push(format!("Security: {}: {}", c.name, c.fix));
    }
    p
}

/// Groups processes by name (Chrome = one row, not 30), sorted by RAM.
fn group_apps(sys: &System) -> Vec<App> {
    let threads = sys.cpus().len().max(1) as f32;
    let mut by_name: HashMap<String, (u64, f32)> = HashMap::new();
    for p in sys.processes().values() {
        let name = p.name().to_string_lossy().into_owned();
        if name == "System Idle Process" {
            continue;
        }
        let e = by_name.entry(name).or_default();
        e.0 += p.memory();
        e.1 += p.cpu_usage();
    }
    let mut v: Vec<App> = by_name.into_iter().map(|(name, (mem, cpu))| App { name, mem, cpu: cpu / threads }).collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.mem));
    v
}

fn running_launchers(sys: &System) -> Vec<&'static str> {
    let names: Vec<String> = sys.processes().values().map(|p| p.name().to_string_lossy().to_lowercase()).collect();
    LAUNCHERS.iter().filter(|(exe, _)| names.contains(&exe.to_lowercase())).map(|(_, label)| *label).collect()
}

fn net_apps(sys: &System) -> Vec<(String, usize)> {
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

fn ping_burst(n: u32) -> Vec<Option<u32>> {
    if n == 0 {
        return Vec::new();
    }
    let out = sys_tool("PING", &["-n", &n.to_string(), "-w", "1000", PING_HOST]);
    let mut v: Vec<Option<u32>> = parse_ping_times(&out).into_iter().map(Some).collect();
    v.resize(n as usize, None);
    v
}

fn ping_stats(h: &VecDeque<Option<u32>>) -> Ping {
    let ok: Vec<f64> = h.iter().flatten().map(|&p| p as f64).collect();
    Ping {
        last: h.back().copied().flatten(),
        avg: (!ok.is_empty()).then(|| ok.iter().sum::<f64>() / ok.len() as f64),
        jitter: (ok.len() > 1).then(|| ok.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (ok.len() - 1) as f64),
        loss: if h.is_empty() { 0.0 } else { (h.len() - ok.len()) as f64 / h.len() as f64 * 100.0 },
    }
}

fn nvidia_gpu() -> Option<Gpu> {
    // shortcut: NVIDIA only (nvidia-smi ships in System32 with the driver); AMD/Intel GPUs just skip this line.
    let out = sys_tool(
        "nvidia-smi",
        &["--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu", "--format=csv,noheader,nounits"],
    );
    parse_gpu(out.lines().next()?)
}

#[repr(C)]
#[derive(Default)]
struct PerformanceInfo {
    cb: u32,
    commit_total: usize,
    commit_limit: usize,
    commit_peak: usize,
    physical_total: usize,
    physical_available: usize,
    system_cache: usize,
    kernel_total: usize,
    kernel_paged: usize,
    kernel_nonpaged: usize,
    page_size: usize,
    handle_count: u32,
    process_count: u32,
    thread_count: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn K32GetPerformanceInfo(info: *mut PerformanceInfo, size: u32) -> i32;
}

struct VirtualMemory {
    pagefile_used: f64,
    pagefile_total: f64,
    commit_used: f64,
    commit_limit: f64,
    commit_peak: f64,
    cache: f64,
}

fn virtual_memory(sys: &System) -> VirtualMemory {
    let mut vm = VirtualMemory {
        pagefile_used: sys.used_swap() as f64,
        pagefile_total: sys.total_swap() as f64,
        commit_used: 0.0,
        commit_limit: 0.0,
        commit_peak: 0.0,
        cache: 0.0,
    };
    let mut p = PerformanceInfo { cb: std::mem::size_of::<PerformanceInfo>() as u32, ..Default::default() };
    // SAFETY: fills a caller-owned PERFORMANCE_INFORMATION struct; cb is set to its size as required.
    if unsafe { K32GetPerformanceInfo(&mut p, p.cb) } != 0 {
        let page = p.page_size.max(1) as f64;
        vm.commit_used = p.commit_total as f64 * page;
        vm.commit_limit = p.commit_limit as f64 * page;
        vm.commit_peak = p.commit_peak as f64 * page;
        vm.cache = p.system_cache as f64 * page;
    }
    vm
}

fn battery_health() -> Option<f64> {
    let path = std::env::temp_dir().join(format!("kerno-battery-{}.xml", std::process::id()));
    sys_tool("powercfg", &["/batteryreport", "/xml", "/output", path.to_str()?]);
    let bytes = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    parse_battery_report(&decode_text(&bytes.ok()?))
}

fn valorant_checks() -> Vec<Check> {
    let tpm_ok = tpm_is_2_0(&sys_tool("tpmtool", &["getdeviceinformation"]));
    let sb = sys_tool(
        "reg",
        &["query", r"HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State", "/v", "UEFISecureBootEnabled"],
    );
    let sb_ok = reg_dword(&sb, "UEFISecureBootEnabled") == Some(1);
    let (vgk_ok, vgk_msg) = vanguard_state(&sys_tool("sc", &["query", "vgk"]));
    vec![
        Check { name: "TPM 2.0", ok: tpm_ok, detail: if tpm_ok { "present" } else { "missing or off: enable fTPM/PTT in BIOS" }.into() },
        Check { name: "Secure Boot", ok: sb_ok, detail: if sb_ok { "on" } else { "off: enable in BIOS (UEFI mode)" }.into() },
        Check { name: "Vanguard", ok: vgk_ok, detail: vgk_msg.into() },
    ]
}

fn fps_checks() -> Vec<Check> {
    let plan = power_plan_name(&sys_tool("powercfg", &["/getactivescheme"])).unwrap_or_else(|| "unknown".into());
    let plan_ok = !plan.to_lowercase().contains("power saver");
    // Missing value = Windows default, which is Game Mode on.
    let game_mode = reg_dword(&sys_tool("reg", &["query", r"HKCU\Software\Microsoft\GameBar"]), "AutoGameModeEnabled") != Some(0);
    let dvr = sys_tool("reg", &["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR"]);
    let dvr_master = sys_tool("reg", &["query", r"HKCU\System\GameConfigStore", "/v", "GameDVR_Enabled"]);
    let bg_rec = reg_dword(&dvr, "HistoricalCaptureEnabled") == Some(1) && reg_dword(&dvr_master, "GameDVR_Enabled") != Some(0);
    vec![
        Check {
            name: "Power plan",
            ok: plan_ok,
            detail: if plan_ok { plan } else { format!("{plan}: switch to Balanced or High performance") },
        },
        Check {
            name: "Game Mode",
            ok: game_mode,
            detail: if game_mode { "on" } else { "off: turn on in Settings > Gaming > Game Mode" }.into(),
        },
        Check {
            name: "Background rec",
            ok: !bg_rec,
            detail: if bg_rec { "on, costs FPS: turn off in Settings > Gaming > Captures" } else { "off" }.into(),
        },
    ]
}

/// App names only: the registry values hold full paths, which include the Windows user name.
fn startup_apps() -> Vec<String> {
    // shortcut: reads the Run keys only (what most apps use); Startup-folder shortcuts aren't counted.
    ["HKCU", "HKLM"]
        .iter()
        .flat_map(|hive| {
            let run = sys_tool("reg", &["query", &format!(r"{hive}\Software\Microsoft\Windows\CurrentVersion\Run")]);
            let approved = sys_tool(
                "reg",
                &["query", &format!(r"{hive}\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")],
            );
            enabled_startup(&run, &approved)
        })
        .collect()
}

/// Runs a tool from System32 by full path so a planted exe in PATH/cwd can't hijack it.
pub fn sys_tool(name: &str, args: &[&str]) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut cmd = Command::new(format!(r"{root}\System32\{name}.exe"));
    {
        // Stops a console window flashing up for each tool when run from the desktop app.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

pub fn pct(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        part / whole * 100.0
    } else {
        0.0
    }
}

pub fn fmt_bytes(b: f64) -> String {
    if b >= MB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

pub fn fmt_uptime(secs: u64) -> String {
    format!("{}d {}h {}m", secs / 86400, secs / 3600 % 24, secs / 60 % 60)
}

// ---- Parsers for Windows tool output ----
// shortcut: they match English output; on non-English Windows some checks report "not ok". Upgrade to WMI if that bites.

fn tpm_is_2_0(out: &str) -> bool {
    out.contains("TPM Present: True") && out.contains("TPM Version: 2.0")
}

fn vanguard_state(out: &str) -> (bool, &'static str) {
    if out.contains("RUNNING") {
        (true, "driver running")
    } else if out.contains("SERVICE_NAME") {
        (false, "installed but not running: reboot your PC")
    } else {
        (false, "not installed: install via Riot Client")
    }
}

/// `    Name    REG_SZ    data` lines from `reg query` -> (name, type, data).
pub(crate) fn reg_entries(out: &str) -> Vec<(String, String, String)> {
    out.lines()
        .filter(|l| l.starts_with("    "))
        .filter_map(|l| {
            let (name, rest) = l.trim_start().split_once("    REG_")?;
            let (ty, data) = rest.split_once("    ").unwrap_or((rest, ""));
            Some((name.trim().to_string(), format!("REG_{}", ty.trim()), data.trim().to_string()))
        })
        .collect()
}

pub(crate) fn reg_dword(out: &str, name: &str) -> Option<u32> {
    let (_, _, data) = reg_entries(out).into_iter().find(|e| e.0 == name)?;
    u32::from_str_radix(data.trim_start_matches("0x"), 16).ok()
}

/// Run-key names minus the ones turned off in Task Manager (StartupApproved first byte 02/06 = on).
fn enabled_startup(run: &str, approved: &str) -> Vec<String> {
    let off: Vec<String> = reg_entries(approved)
        .into_iter()
        .filter(|e| !(e.2.starts_with("02") || e.2.starts_with("06")))
        .map(|e| e.0)
        .collect();
    reg_entries(run).into_iter().map(|e| e.0).filter(|n| !off.contains(n)).collect()
}

/// `Power Scheme GUID: 381b...  (Balanced)` -> Balanced.
fn power_plan_name(out: &str) -> Option<String> {
    let s = out.rfind('(')? + 1;
    let e = out.rfind(')')?;
    (s < e).then(|| out[s..e].to_string())
}

/// Every `time=25ms` / `time<1ms` from `ping` output.
fn parse_ping_times(out: &str) -> Vec<u32> {
    out.lines()
        .filter_map(|l| {
            let i = l.find("time=").or_else(|| l.find("time<"))?;
            l[i + 5..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
        })
        .collect()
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

/// Values of `Key:   value` lines, e.g. pnputil's `Device Description:`.
fn parse_field(out: &str, key: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.trim().strip_prefix(key)).map(|v| v.trim().to_string()).collect()
}

fn parse_battery_report(xml: &str) -> Option<f64> {
    let num = |tag: &str| -> Option<f64> {
        let open = format!("<{tag}>");
        let s = xml.find(&open)? + open.len();
        xml[s..].split('<').next()?.trim().parse().ok()
    };
    let (design, full) = (num("DesignCapacity")?, num("FullChargeCapacity")?);
    (design > 0.0).then(|| full / design * 100.0)
}

/// powercfg may write UTF-16 (with BOM) or UTF-8.
fn decode_text(b: &[u8]) -> String {
    match b {
        [0xFF, 0xFE, rest @ ..] => {
            let u: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16_lossy(&u)
        }
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ram_health_parsing_and_advice() {
        let out = "8589934592|3200|SK Hynix\r\n8589934592|3200|Apacer Technology\r\n\r\ngarbage\r\n";
        let s = parse_ram_sticks(out);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].gb, s[0].speed, s[1].maker.as_str()), (8.0, 3200, "Apacer Technology"));
        assert_eq!(RamHealth { sticks: s.clone(), ..Default::default() }.advice(), None);
        assert!(RamHealth { sticks: vec![s[0].clone()], ..Default::default() }.advice().unwrap().contains("single-channel"));
        let mixed = vec![s[0].clone(), RamStick { speed: 2666, ..s[1].clone() }];
        assert!(RamHealth { sticks: mixed, ..Default::default() }.advice().unwrap().contains("2666"));

        assert_eq!(parse_memory_diag(""), (None, None));
        let ok = "Event[0]\r\n  Date: 2026-11-02T10:00:00.000\r\n  Event ID: 1201\r\n  Description: The Windows Memory Diagnostic tested the computer's memory and detected no errors";
        assert_eq!(parse_memory_diag(ok), (Some(true), Some("2026-11-02".into())));
        let bad = "Event[0]\r\n  Date: 2026-11-02T10:00:00.000\r\n  Event ID: 1202\r\n";
        assert_eq!(parse_memory_diag(bad).0, Some(false));
    }

    #[test]
    fn parses_checks() {
        assert!(tpm_is_2_0("-TPM Present: True\n-TPM Version: 2.0\n"));
        assert!(!tpm_is_2_0("-TPM Present: True\n-TPM Version: 1.2\n"));
        assert!(!tpm_is_2_0(""));

        let sb = "HKEY_LOCAL_MACHINE\\...\\State\r\n    UEFISecureBootEnabled    REG_DWORD    0x1\r\n";
        assert_eq!(reg_dword(sb, "UEFISecureBootEnabled"), Some(1));
        assert_eq!(reg_dword("    UEFISecureBootEnabled    REG_DWORD    0x0", "UEFISecureBootEnabled"), Some(0));
        assert_eq!(reg_dword("ERROR: not found", "UEFISecureBootEnabled"), None);

        assert!(vanguard_state("SERVICE_NAME: vgk\n STATE : 4  RUNNING").0);
        assert_eq!(vanguard_state("SERVICE_NAME: vgk\n STATE : 1  STOPPED").1, "installed but not running: reboot your PC");
        assert!(!vanguard_state("[SC] OpenService FAILED 1060").0);

        assert_eq!(power_plan_name("Power Scheme GUID: 381b4222-f694  (Balanced)\r\n").as_deref(), Some("Balanced"));
        assert_eq!(power_plan_name(""), None);
    }

    #[test]
    fn parses_startup_apps() {
        let run = "HKEY_CURRENT_USER\\...\\Run\r\n    Docker Desktop    REG_SZ    C:\\x\\Docker Desktop.exe\r\n    \
                   Lunar Client    REG_SZ    \"C:\\x\\Lunar.exe\" --hidden\r\n    New App    REG_EXPAND_SZ    %x%\\a.exe\r\n";
        let approved = "    Docker Desktop    REG_BINARY    030000000000\r\n    Lunar Client    REG_BINARY    020000000000\r\n";
        assert_eq!(enabled_startup(run, approved), ["Lunar Client", "New App"]);
    }

    #[test]
    fn parses_network_gpu_battery() {
        let ping = "Reply from 1.1.1.1: bytes=32 time=25ms TTL=57\r\nRequest timed out.\r\n\
                    Reply from 1.1.1.1: bytes=32 time<1ms TTL=57\r\n    Minimum = 1ms, Maximum = 25ms, Average = 13ms";
        assert_eq!(parse_ping_times(ping), [25, 1]);

        let s = ping_stats(&VecDeque::from([Some(20), None, Some(40), Some(30)]));
        assert_eq!((s.last, s.avg, s.jitter, s.loss), (Some(30), Some(30.0), Some(15.0), 25.0));
        let empty = ping_stats(&VecDeque::new());
        assert_eq!((empty.last, empty.avg, empty.jitter, empty.loss), (None, None, None, 0.0));

        let ns = "  TCP    10.0.0.2:5000   1.2.3.4:443   ESTABLISHED   42\r\n\
                  \x20 TCP    10.0.0.2:5001   1.2.3.4:443   ESTABLISHED   42\r\n\
                  \x20 TCP    0.0.0.0:135     0.0.0.0:0     LISTENING     7\r\n\
                  \x20 UDP    0.0.0.0:500     *:*                         9\r\n";
        let m = parse_established(ns);
        assert_eq!((m.get(&42), m.len()), (Some(&2), 1));

        let g = parse_gpu("NVIDIA GeForce RTX 3050 Laptop GPU, 29, 1579, 4096, 80").unwrap();
        assert_eq!((g.name.as_str(), g.util, g.temp), ("NVIDIA GeForce RTX 3050 Laptop GPU", 29.0, 80.0));
        assert!(parse_gpu("Name, [N/A], 1, 2, 3").is_none());

        let xml = "<Battery><DesignCapacity>57488</DesignCapacity><FullChargeCapacity>30492</FullChargeCapacity>";
        assert_eq!(parse_battery_report(xml).map(|h| h.round()), Some(53.0));
        assert_eq!(parse_battery_report("<Batteries />"), None);
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("<A>".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode_text(&utf16), "<A>");
    }

    #[test]
    fn parses_specs_and_devices() {
        let reg = "HKEY...\\0000\r\n    DriverDesc    REG_SZ    Intel(R) Iris(R) Xe Graphics\r\n";
        assert_eq!(reg_entries(reg)[0].2, "Intel(R) Iris(R) Xe Graphics");
        let pnp = "Instance ID:   X\r\nDevice Description:         Broken Thing\r\nStatus: Problem\r\n";
        assert_eq!(parse_field(pnp, "Device Description:"), ["Broken Thing"]);
        assert!(parse_field("No devices were found on the system.", "Device Description:").is_empty());
    }

    #[test]
    fn formatting_edges() {
        assert_eq!(pct(1.0, 0.0), 0.0);
        assert_eq!(fmt_bytes(2.0 * MB), "2.0 MB");
        assert_eq!(fmt_uptime(90061), "1d 1h 1m");
    }
}
