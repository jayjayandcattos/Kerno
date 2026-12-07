//! `kerno-gui`: the desktop window version. Same data as the terminal `kerno`.

#![windows_subsystem = "windows"] // no console window behind the app

use eframe::egui::{self, Color32, RichText};
use kerno::*;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

const GREEN: Color32 = Color32::from_rgb(70, 180, 100);
const YELLOW: Color32 = Color32::from_rgb(220, 170, 40);
const RED: Color32 = Color32::from_rgb(225, 80, 70);

#[derive(Default)]
struct Shared {
    startup: Option<Startup>,
    live: Option<Live>,
}

struct Gui {
    shared: Arc<Mutex<Shared>>,
    by_cpu: bool,
}

fn main() -> eframe::Result {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Kerno").with_inner_size([620.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Kerno",
        options,
        Box::new(move |cc| {
            // Readings shell out to Windows tools and take ~1s, so they run off the UI thread.
            let (ctx, s) = (cc.egui_ctx.clone(), shared.clone());
            thread::spawn(move || {
                let st = startup();
                s.lock().unwrap().startup = Some(st);
                ctx.request_repaint();
            });
            let (ctx, s) = (cc.egui_ctx.clone(), shared.clone());
            thread::spawn(move || {
                let mut mon = Monitor::new();
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let live = mon.sample(1);
                    s.lock().unwrap().live = Some(live);
                    ctx.request_repaint();
                }
            });
            Ok(Box::new(Gui { shared, by_cpu: false }))
        }),
    )
}

impl eframe::App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let shared = self.shared.lock().unwrap();
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let Some(l) = &shared.live else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Reading stats...");
                    });
                    return;
                };
                let st = shared.startup.as_ref();

                // The at-a-glance answer goes first.
                match st {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Running system checks...");
                        });
                    }
                    Some(st) => {
                        let problems = problems(st, l);
                        if problems.is_empty() {
                            ui.heading(RichText::new("All good: no problems found").color(GREEN).strong());
                        } else {
                            ui.heading(RichText::new(format!("{} problem(s) found", problems.len())).color(RED).strong());
                            for p in &problems {
                                ui.label(RichText::new(format!("• {p}")).color(RED));
                            }
                        }
                    }
                }
                ui.separator();

                section(ui, "Usage", |ui| {
                    egui::Grid::new("usage").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        meter(ui, "CPU", l.cpu, String::new());
                        meter(ui, "RAM", pct(l.ram_used, l.ram_total), format!("{:.1} / {:.1} GB", l.ram_used / GB, l.ram_total / GB));
                        if let Some(g) = &l.gpu {
                            meter(ui, "GPU", g.util, format!("{:.0} / {:.0} MB VRAM · {:.0}°C", g.mem_used, g.mem_total, g.temp));
                        }
                        if let Some(b) = &l.battery {
                            let health = st.and_then(|s| s.battery_health).map_or(String::new(), |h| format!(" · health {h:.0}%"));
                            let plug = if b.plugged_in { "plugged in" } else { "on battery" };
                            // Low charge is the bad end, so invert the colour scale.
                            ui.label(RichText::new("Battery").strong());
                            ui.add(
                                egui::ProgressBar::new(b.percent as f32 / 100.0)
                                    .text(format!("{}%  {plug}{health}", b.percent))
                                    .fill(level_color(100.0 - b.percent as f64)),
                            );
                            ui.end_row();
                        }
                    });
                    ui.label(format!("Uptime {}", fmt_uptime(l.uptime)));
                });

                section(ui, "Disks", |ui| {
                    egui::Grid::new("disks").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        for d in &l.disks {
                            let text = format!("{:.0} GB free of {:.0} GB", d.free / GB, d.total / GB);
                            meter(ui, &d.mount, pct(d.total - d.free, d.total), text);
                        }
                    });
                });

                section(ui, "Network", |ui| {
                    let ms = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.0} ms"));
                    ui.label(format!("Download {}/s    Upload {}/s", fmt_bytes(l.down), fmt_bytes(l.up)));
                    let ping = l.ping.last.map_or("timeout".to_string(), |p| format!("{p} ms"));
                    let color = match l.ping.last {
                        None => RED,
                        Some(p) => level_color(p as f64), // <60 ms green, <85 yellow, else red
                    };
                    ui.horizontal(|ui| {
                        ui.label("Ping");
                        ui.label(RichText::new(ping).color(color).strong());
                        ui.label(format!(
                            "avg {} · jitter {} · loss {:.0}% · to {PING_HOST}",
                            ms(l.ping.avg),
                            ms(l.ping.jitter),
                            l.ping.loss
                        ));
                    });
                    if !l.net_apps.is_empty() {
                        ui.label(RichText::new("Apps with most open connections").weak());
                        egui::Grid::new("net").num_columns(2).striped(true).show(ui, |ui| {
                            for (name, n) in &l.net_apps {
                                ui.label(name);
                                ui.label(format!("{n}"));
                                ui.end_row();
                            }
                        });
                    }
                });

                section(ui, "Top apps", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Sort by");
                        ui.radio_value(&mut self.by_cpu, false, "RAM");
                        ui.radio_value(&mut self.by_cpu, true, "CPU");
                    });
                    egui::Grid::new("apps").num_columns(3).striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
                        ui.label(RichText::new("App").strong());
                        ui.label(RichText::new("RAM").strong());
                        ui.label(RichText::new("CPU").strong());
                        ui.end_row();
                        for a in l.top_apps(self.by_cpu) {
                            ui.label(&a.name);
                            ui.label(format!("{:.0} MB", a.mem as f64 / MB));
                            ui.label(format!("{:.1}%", a.cpu));
                            ui.end_row();
                        }
                    });
                    if !l.launchers.is_empty() {
                        ui.label(
                            RichText::new(format!("Launchers open: {} (close them before gaming)", l.launchers.join(", "))).color(YELLOW),
                        );
                    }
                });

                if let Some(st) = st {
                    section(ui, "Valorant ready?", |ui| checks(ui, &st.valorant));
                    section(ui, "FPS", |ui| checks(ui, &st.fps));
                    section(ui, &format!("Startup apps ({})", st.startup_apps.len()), |ui| {
                        ui.label(st.startup_apps.join(", "));
                    });
                    egui::CollapsingHeader::new(RichText::new("Specs").strong()).default_open(false).show(ui, |ui| {
                        egui::Grid::new("specs").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                            for (k, v) in &st.specs {
                                ui.label(RichText::new(*k).strong());
                                ui.label(v);
                                ui.end_row();
                            }
                        });
                    });
                }
            });
        });
    }
}

fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).strong()).default_open(true).show(ui, body);
}

fn meter(ui: &mut egui::Ui, label: &str, p: f64, extra: String) {
    ui.label(RichText::new(label).strong());
    ui.add(egui::ProgressBar::new((p / 100.0).clamp(0.0, 1.0) as f32).text(format!("{p:.0}%  {extra}")).fill(level_color(p)));
    ui.end_row();
}

fn checks(ui: &mut egui::Ui, list: &[Check]) {
    egui::Grid::new(list.first().map_or("checks", |c| c.name)).num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        for c in list {
            // Plain text: egui's built-in font has no check-mark glyphs.
            let (mark, color) = if c.ok { ("OK ", GREEN) } else { ("FIX", RED) };
            ui.label(RichText::new(format!("{mark} {}", c.name)).color(color).strong());
            ui.label(&c.detail);
            ui.end_row();
        }
    });
}

/// Green < 60, yellow < 85, red above (same scale as the terminal bars).
fn level_color(p: f64) -> Color32 {
    if p < 60.0 {
        GREEN
    } else if p < 85.0 {
        YELLOW
    } else {
        RED
    }
}
