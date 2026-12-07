//! `kerno-gui`: the desktop window version. Same data as the terminal `kerno`.
//!
//! Layout: a status card answers "is my PC OK?" first, then cards grouped by task
//! (performance, storage, network | gaming, apps, startup, system). Status is never
//! colour-only: every coloured value also carries a word ("High", "Fix", ...).

#![windows_subsystem = "windows"] // no console window behind the app

use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Sense, Stroke, TextStyle};
use kerno::*;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

/// Above this width the cards go into two columns.
const TWO_COLUMN_MIN: f32 = 760.0;

#[derive(Default)]
struct Shared {
    startup: Option<Startup>,
    live: Option<Live>,
}

struct Gui {
    shared: Arc<Mutex<Shared>>,
    by_cpu: bool,
}

/// Theme-aware colour tokens, chosen for ≥ 4.5:1 text contrast on the card colour.
struct Pal {
    ok: Color32,
    warn: Color32,
    bad: Color32,
    muted: Color32,
    card: Color32,
    border: Color32,
    track: Color32,
}

impl Pal {
    fn of(ui: &egui::Ui) -> Self {
        if ui.visuals().dark_mode {
            Pal {
                ok: Color32::from_rgb(88, 196, 130),
                warn: Color32::from_rgb(232, 184, 72),
                bad: Color32::from_rgb(242, 112, 102),
                muted: Color32::from_gray(150),
                card: Color32::from_gray(30),
                border: Color32::from_gray(46),
                track: Color32::from_gray(52),
            }
        } else {
            Pal {
                ok: Color32::from_rgb(21, 122, 58),
                warn: Color32::from_rgb(150, 92, 0),
                bad: Color32::from_rgb(190, 36, 36),
                muted: Color32::from_gray(96),
                card: Color32::WHITE,
                border: Color32::from_gray(222),
                track: Color32::from_gray(228),
            }
        }
    }

    /// Usage-style levels: < 60 fine, < 85 high, else critical.
    fn level(&self, p: f64) -> (Color32, &'static str) {
        if p < 60.0 {
            (self.ok, "")
        } else if p < 85.0 {
            (self.warn, "High")
        } else {
            (self.bad, "Very high")
        }
    }
}

fn main() -> eframe::Result {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kerno")
            .with_inner_size([920.0, 860.0])
            .with_min_inner_size([420.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Kerno",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.all_styles_mut(|s| {
                // One small type scale: 20 / 14 / 12, numbers in monospace so they don't jitter on refresh.
                s.text_styles = [
                    (TextStyle::Heading, FontId::proportional(20.0)),
                    (TextStyle::Body, FontId::proportional(14.0)),
                    (TextStyle::Button, FontId::proportional(14.0)),
                    (TextStyle::Small, FontId::proportional(12.0)),
                    (TextStyle::Monospace, FontId::monospace(13.5)),
                ]
                .into();
                s.spacing.item_spacing = egui::vec2(8.0, 6.0);
                s.visuals.panel_fill = if s.visuals.dark_mode { Color32::from_gray(20) } else { Color32::from_gray(243) };
            });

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
        let arc = self.shared.clone(); // own handle, so `self` stays free for the sort toggle
        let shared = arc.lock().unwrap();
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let pal = Pal::of(ui);
                let Some(l) = &shared.live else {
                    loading(ui, "Reading your PC...");
                    return;
                };
                let st = shared.startup.as_ref();

                status_card(ui, &pal, st, l);

                if ui.available_width() >= TWO_COLUMN_MIN {
                    ui.columns(2, |c| {
                        left_cards(&mut c[0], &pal, st, l);
                        self.right_cards(&mut c[1], &pal, st, l);
                    });
                } else {
                    left_cards(ui, &pal, st, l);
                    self.right_cards(ui, &pal, st, l);
                }
            });
        });
    }
}

impl Gui {
    fn right_cards(&mut self, ui: &mut egui::Ui, pal: &Pal, st: Option<&Startup>, l: &Live) {
        match st {
            Some(st) => card(ui, pal, "Gaming", |ui| {
                subheading(ui, pal, "Valorant");
                checks(ui, pal, &st.valorant);
                ui.add_space(6.0);
                subheading(ui, pal, "FPS");
                checks(ui, pal, &st.fps);
            }),
            None => card(ui, pal, "Gaming", |ui| loading(ui, "Running checks...")),
        }

        card(ui, pal, "Top apps", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Sort by").color(pal.muted));
                ui.selectable_value(&mut self.by_cpu, false, "Memory");
                ui.selectable_value(&mut self.by_cpu, true, "CPU");
            });
            ui.add_space(4.0);
            let name_w = (ui.available_width() - 190.0).max(90.0);
            egui::Grid::new("apps").num_columns(3).striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
                ui.label(RichText::new("App").small().color(pal.muted));
                ui.label(RichText::new(format!("{:>8}", "Memory")).small().monospace().color(pal.muted));
                ui.label(RichText::new(format!("{:>6}", "CPU")).small().monospace().color(pal.muted));
                ui.end_row();
                for a in l.top_apps(self.by_cpu) {
                    name_cell(ui, &a.name, name_w);
                    ui.label(RichText::new(format!("{:>5.0} MB", a.mem as f64 / MB)).monospace());
                    ui.label(RichText::new(format!("{:>5.1}%", a.cpu)).monospace());
                    ui.end_row();
                }
            });
            if !l.launchers.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{} open in the background. Close before gaming to free memory.", l.launchers.join(", "))).color(pal.warn));
            }
        });

        if let Some(st) = st {
            card(ui, pal, &format!("Starts with Windows · {}", st.startup_apps.len()), |ui| {
                for name in &st.startup_apps {
                    ui.add(egui::Label::new(friendly(name)).truncate()).on_hover_text(name);
                }
                ui.label(RichText::new("Turn apps off in Task Manager › Startup apps.").small().color(pal.muted));
            });

            card(ui, pal, "System", |ui| {
                egui::Grid::new("specs").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                    for (k, v) in &st.specs {
                        ui.label(RichText::new(*k).color(pal.muted));
                        ui.label(v);
                        ui.end_row();
                    }
                    ui.label(RichText::new("Uptime").color(pal.muted));
                    ui.label(fmt_uptime(l.uptime));
                    ui.end_row();
                });
            });
        }
    }
}

/// The at-a-glance answer, with each problem split into what's wrong and how to fix it.
fn status_card(ui: &mut egui::Ui, pal: &Pal, st: Option<&Startup>, l: &Live) {
    let problems = st.map(|st| problems(st, l));
    let accent = match &problems {
        None => pal.border,
        Some(p) if p.is_empty() => pal.ok,
        Some(_) => pal.bad,
    };
    frame(pal, accent).show(ui, |ui| {
        ui.set_width(ui.available_width());
        match &problems {
            None => loading(ui, "Checking your PC for problems..."),
            Some(p) if p.is_empty() => {
                ui.heading(RichText::new("Your PC looks good").strong().color(pal.ok));
                ui.label(RichText::new("No problems found. Stats refresh every second.").color(pal.muted));
            }
            Some(p) => {
                let n = p.len();
                ui.heading(RichText::new(format!("{n} thing{} need{} attention", if n == 1 { "" } else { "s" }, if n == 1 { "s" } else { "" })).strong().color(pal.bad));
                ui.add_space(4.0);
                for item in p {
                    let (what, fix) = item.split_once(": ").unwrap_or((item, ""));
                    ui.label(RichText::new(what).strong());
                    if !fix.is_empty() {
                        ui.label(RichText::new(capitalize(fix)).color(pal.muted));
                    }
                    ui.add_space(4.0);
                }
            }
        }
    });
    ui.add_space(12.0);
}

fn left_cards(ui: &mut egui::Ui, pal: &Pal, st: Option<&Startup>, l: &Live) {
    card(ui, pal, "Performance", |ui| {
        metric(ui, pal, "CPU", l.cpu, None);
        metric(ui, pal, "Memory", pct(l.ram_used, l.ram_total), Some(format!("{:.1} of {:.1} GB used", l.ram_used / GB, l.ram_total / GB)));
        if let Some(g) = &l.gpu {
            metric(ui, pal, "GPU", g.util, Some(format!("{:.1} of {:.1} GB video memory · {:.0}°C", g.mem_used / 1024.0, g.mem_total / 1024.0, g.temp)));
        }
        if let Some(b) = &l.battery {
            let health = st.and_then(|s| s.battery_health).map_or(String::new(), |h| format!(" · health {h:.0}%"));
            let detail = format!("{}{health}", if b.plugged_in { "Plugged in" } else { "On battery" });
            // Low charge is the bad end, so the colour scale is inverted.
            let (color, word) = pal.level(100.0 - b.percent as f64);
            let word = if word.is_empty() { "" } else { "Low" };
            meter_row(ui, pal, "Battery", b.percent as f64, color, word, Some(detail));
        }
    });

    card(ui, pal, "Storage", |ui| {
        for d in &l.disks {
            metric(ui, pal, &d.mount, pct(d.total - d.free, d.total), Some(format!("{:.0} GB free of {:.0} GB", d.free / GB, d.total / GB)));
        }
    });

    card(ui, pal, "Network", |ui| {
        ui.columns(3, |c| {
            stat(&mut c[0], pal, "Download", &format!("{}/s", fmt_bytes(l.down)), None);
            stat(&mut c[1], pal, "Upload", &format!("{}/s", fmt_bytes(l.up)), None);
            let (ping, color) = match l.ping.last {
                None => ("Timeout".to_string(), pal.bad),
                Some(p) => (format!("{p} ms"), if p < 60 { pal.ok } else if p < 100 { pal.warn } else { pal.bad }),
            };
            stat(&mut c[2], pal, "Ping", &ping, Some(color));
        });
        let ms = |v: Option<f64>| v.map_or("–".to_string(), |v| format!("{v:.0} ms"));
        ui.label(RichText::new(format!("Avg {} · jitter {} · loss {:.0}% · to {PING_HOST}", ms(l.ping.avg), ms(l.ping.jitter), l.ping.loss)).small().color(pal.muted))
            .on_hover_text("Jitter: how much ping jumps between checks. Loss: checks that got no reply. Both matter more than raw ping for games.");
        if !l.net_apps.is_empty() {
            ui.add_space(6.0);
            subheading(ui, pal, "Most connections");
            let name_w = (ui.available_width() - 60.0).max(90.0);
            egui::Grid::new("net").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                for (name, n) in &l.net_apps {
                    name_cell(ui, name, name_w);
                    ui.label(RichText::new(format!("{n:>3}")).monospace());
                    ui.end_row();
                }
            });
        }
    });
}

fn frame(pal: &Pal, border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(16))
}

fn card(ui: &mut egui::Ui, pal: &Pal, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    frame(pal, pal.border).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong().size(15.0));
        ui.add_space(6.0);
        body(ui);
    });
    ui.add_space(12.0);
}

fn subheading(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.label(RichText::new(text).small().strong().color(pal.muted));
}

fn loading(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(text);
    });
}

/// Label + value on one line, a thin bar below, optional detail. Text never sits on the bar fill.
fn metric(ui: &mut egui::Ui, pal: &Pal, label: &str, p: f64, detail: Option<String>) {
    let (color, word) = pal.level(p);
    meter_row(ui, pal, label, p, color, word, detail);
}

fn meter_row(ui: &mut egui::Ui, pal: &Pal, label: &str, p: f64, color: Color32, word: &str, detail: Option<String>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{p:>3.0}%")).monospace().strong());
            if !word.is_empty() {
                ui.label(RichText::new(word).small().strong().color(color));
            }
        });
    });
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3, pal.track);
    let mut fill = rect;
    fill.set_width(rect.width() * (p / 100.0).clamp(0.0, 1.0) as f32);
    ui.painter().rect_filled(fill, 3, color);
    if let Some(d) = detail {
        ui.label(RichText::new(d).small().color(pal.muted));
    }
    ui.add_space(8.0);
}

fn stat(ui: &mut egui::Ui, pal: &Pal, label: &str, value: &str, color: Option<Color32>) {
    ui.label(RichText::new(label).small().color(pal.muted));
    let v = RichText::new(value).monospace().size(17.0).strong();
    ui.label(match color {
        Some(c) => v.color(c),
        None => v,
    });
}

fn checks(ui: &mut egui::Ui, pal: &Pal, list: &[Check]) {
    egui::Grid::new(list.first().map_or("checks", |c| c.name)).num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
        for c in list {
            let (word, color) = if c.ok { ("OK", pal.ok) } else { ("Fix", pal.bad) };
            ui.label(RichText::new(format!("{word:<3}")).monospace().strong().color(color));
            ui.label(c.name);
            ui.label(RichText::new(capitalize(&c.detail)).color(pal.muted));
            ui.end_row();
        }
    });
}

/// Fixed-width, left-aligned, truncated name (a grid would otherwise squeeze a truncating label to nothing).
fn name_cell(ui: &mut egui::Ui, name: &str, width: f32) {
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(friendly(name)).truncate()).on_hover_text(name);
    });
}

/// `msedge.exe` -> `msedge`: the extension is noise at a glance (full name is in the tooltip).
fn friendly(name: &str) -> &str {
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers() {
        assert_eq!(friendly("msedge.exe"), "msedge");
        assert_eq!(friendly("Memory Compression"), "Memory Compression");
        assert_eq!(capitalize("turn off"), "Turn off");
        assert_eq!(capitalize(""), "");
    }
}
