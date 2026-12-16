//! `kerno`: the terminal version. For the window version run `kerno-gui`.

use kerno::*;
use std::{thread, time::Duration};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let watch = args.iter().any(|a| a == "--watch" || a == "-w");
    let by_cpu = args.iter().any(|a| a == "--cpu");

    let slow = thread::spawn(startup);
    let mut mon = Monitor::new();
    thread::sleep(Duration::from_secs(1));
    // One-shot: 4 pings for jitter/loss. Watch: 1 per refresh, history builds up.
    let mut live = mon.sample(if watch { 1 } else { 4 });
    let st = slow.join().expect("startup checks crashed");

    loop {
        if watch {
            // shortcut: ANSI clear needs a VT terminal (Windows Terminal is default on Win11); old conhost shows junk.
            print!("\x1b[2J\x1b[H");
        }
        render(&st, &live, by_cpu);
        if !watch {
            break;
        }
        println!("\n(refreshing every ~2s, Ctrl+C to quit)");
        thread::sleep(Duration::from_secs(1));
        live = mon.sample(1);
    }
}

fn render(st: &Startup, l: &Live, by_cpu: bool) {
    println!("== Kerno ==");
    for (k, v) in &st.specs {
        println!("{k:<7} {v}");
    }
    println!("Uptime  {}", fmt_uptime(l.uptime));

    println!("\n-- Usage --");
    println!("CPU  {}", bar(l.cpu));
    println!("RAM  {}  {:.1} / {:.1} GB", bar(pct(l.ram_used, l.ram_total)), l.ram_used / GB, l.ram_total / GB);
    if l.commit_limit > 0.0 || l.pagefile_total > 0.0 {
        println!(
            "VM   {}  commit {:.1} / {:.1} GB, page file {:.1} / {:.1} GB",
            bar(pct(l.commit_used, l.commit_limit)),
            l.commit_used / GB,
            l.commit_limit / GB,
            l.pagefile_used / GB,
            l.pagefile_total / GB
        );
    }
    if let Some(g) = &l.gpu {
        println!("GPU  {}  {:.0} / {:.0} MB VRAM  {:.0}C  ({})", bar(g.util), g.mem_used, g.mem_total, g.temp, g.name);
    }
    if let Some(b) = &l.battery {
        let health = b.health.or(st.battery_health).map_or(String::new(), |h| format!(", health {h:.0}%"));
        let plug = if b.plugged_in { "plugged in" } else { "on battery" };
        let watts = b.watts.map_or(String::new(), |w| format!(", {w:+.0} W"));
        let cap = match (b.full_wh, b.design_wh) {
            (Some(f), Some(d)) => format!(", {f:.1} / {d:.1} Wh"),
            _ => String::new(),
        };
        println!("BAT  {}  {plug}{watts}{health}{cap}", bar_plain(b.percent as f64));
    }

    println!("\n-- Disks --");
    for d in &l.disks {
        println!("{:<6} {}  {:.0} GB free of {:.0} GB", d.mount, bar(pct(d.total - d.free, d.total)), d.free / GB, d.total / GB);
    }

    println!("\n-- Network --");
    let ms = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.0} ms"));
    println!(
        "Down {}/s   Up {}/s   Ping {} (avg {}, jitter {}, loss {:.0}%) to {PING_HOST}",
        fmt_bytes(l.down),
        fmt_bytes(l.up),
        l.ping.last.map_or("timeout".to_string(), |p| format!("{p} ms")),
        ms(l.ping.avg),
        ms(l.ping.jitter),
        l.ping.loss
    );
    if !l.net_apps.is_empty() {
        // shortcut: per-app MB/s needs admin + ETW tracing; open connection count is the no-admin stand-in.
        println!("Apps with most open connections:");
        for (name, n) in &l.net_apps {
            println!("  {:<28} {n} connections", truncate(name, 28));
        }
    }

    println!("\n-- Top apps (by {}) --", if by_cpu { "CPU" } else { "RAM" });
    println!("{:<28} {:>8} {:>6}", "APP", "RAM", "CPU");
    for a in l.top_apps(by_cpu) {
        println!("{:<28} {:>5.0} MB {:>5.1}%", truncate(&a.name, 28), a.mem as f64 / MB, a.cpu);
    }
    if !l.launchers.is_empty() {
        println!("Launchers open: {} (close them before gaming for more RAM/FPS)", l.launchers.join(", "));
    }

    println!("\n-- Valorant ready? --");
    checks(&st.valorant);
    println!("\n-- FPS --");
    checks(&st.fps);

    println!("\n-- Security ({}/100, {}) --", st.security.score, st.security.rating());
    for c in &st.security.checks {
        let (mark, color) = match c.status {
            CheckStatus::Pass => ("[OK]", 32),
            CheckStatus::Fail => ("[!!]", 31),
            CheckStatus::Unknown => ("[--]", 33),
        };
        println!("\x1b[{color}m{mark}\x1b[0m {:<24} {}", c.name, c.detail);
    }

    println!("\n-- Startup apps ({}) --", st.startup_apps.len());
    println!("{}", st.startup_apps.join(", "));

    println!("\n-- Problems --");
    let problems = problems(st, l);
    if problems.is_empty() {
        println!("\x1b[32mNo problems found\x1b[0m");
    }
    for p in &problems {
        println!("\x1b[31m!\x1b[0m {p}");
    }
}

fn checks(list: &[Check]) {
    for c in list {
        let mark = if c.ok { "\x1b[32m[OK]\x1b[0m" } else { "\x1b[31m[!!]\x1b[0m" };
        println!("{mark} {:<14} {}", c.name, c.detail);
    }
}

/// `[#########-----------]  45.0%`, green < 60, yellow < 85, red above.
fn bar(p: f64) -> String {
    let p = p.clamp(0.0, 100.0);
    let color = if p < 60.0 { 32 } else if p < 85.0 { 33 } else { 31 };
    format!("\x1b[{color}m{}\x1b[0m", bar_plain(p))
}

fn bar_plain(p: f64) -> String {
    let p = p.clamp(0.0, 100.0);
    let n = (p / 5.0).round() as usize;
    format!("[{}{}] {p:5.1}%", "#".repeat(n), "-".repeat(20 - n))
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "~"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_edges() {
        assert!(bar(150.0).contains("100.0%"));
        assert!(bar(-5.0).contains("  0.0%"));
        assert_eq!(truncate("abcdef", 4), "abc~");
    }
}
