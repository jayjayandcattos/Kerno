//! Page renderers for the desktop app.

use eframe::egui::{self, Color32, RichText};
use kerno::config::{Config, Density, Preset, SpeedUnit, TempUnit, ThemeMode, ACCENTS, PAGES};
use kerno::*;
use std::time::{Duration, Instant};

use super::theme::{self, Pal};
use super::widgets;
use crate::{History, Page};

const TWO_COL: f32 = 780.0;

fn compact(cfg: &Config) -> bool {
    cfg.appearance.density == Density::Compact
}

fn cols2(ui: &mut egui::Ui, min_width: f32, left: impl FnOnce(&mut egui::Ui), right: impl FnOnce(&mut egui::Ui)) {
    if ui.available_width() >= min_width {
        ui.columns(2, |c| {
            left(&mut c[0]);
            right(&mut c[1]);
        });
    } else {
        left(ui);
        ui.add_space(8.0);
        right(ui);
    }
}

fn level_color(pal: &Pal, level: Level) -> Color32 {
    match level {
        Level::Critical => pal.bad,
        Level::Warning => pal.warn,
        Level::Info => pal.accent,
    }
}

pub fn fmt_speed(bps: f64, unit: SpeedUnit) -> String {
    match unit {
        SpeedUnit::Bytes => format!("{}/s", fmt_bytes(bps)),
        SpeedUnit::Bits => {
            let bits = bps * 8.0;
            if bits >= 1_000_000.0 {
                format!("{:.1} Mb/s", bits / 1_000_000.0)
            } else {
                format!("{:.0} Kb/s", bits / 1_000.0)
            }
        }
    }
}

pub fn fmt_temp(c: f64, unit: TempUnit) -> String {
    match unit {
        TempUnit::Celsius => format!("{c:.0} °C"),
        TempUnit::Fahrenheit => format!("{:.0} °F", c * 9.0 / 5.0 + 32.0),
    }
}

fn fmt_watts(w: f64) -> String {
    if w.abs() < 0.05 {
        "0 W".into()
    } else if w.abs() < 10.0 {
        format!("{w:+.1} W")
    } else {
        format!("{w:+.0} W")
    }
}

fn fmt_mins(m: u32) -> String {
    if m >= 60 {
        format!("{} h {} m", m / 60, m % 60)
    } else {
        format!("{m} m")
    }
}

fn fmt_ago(t: std::time::SystemTime) -> String {
    let secs = t.elapsed().map_or(0, |d| d.as_secs());
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

fn friendly(name: &str) -> &str {
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name)
}

fn stacked_bar(ui: &mut egui::Ui, pal: &Pal, parts: &[(f64, Color32)]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.5, pal.track);
    let total: f64 = parts.iter().map(|(f, _)| *f).sum::<f64>().max(1e-6);
    let mut x = rect.left();
    for (frac, color) in parts {
        let w = rect.width() * (*frac / total) as f32;
        if w > 0.5 {
            let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, rect.height()));
            painter.rect_filled(seg, 4.5, *color);
            x += w;
        }
    }
}

fn legend(ui: &mut egui::Ui, pal: &Pal, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, color);
        ui.label(RichText::new(text).small().color(pal.muted));
    });
}

fn check_row(ui: &mut egui::Ui, pal: &Pal, ok: bool, name: &str, detail: &str) {
    ui.horizontal_wrapped(|ui| {
        if ok {
            widgets::pill_label(ui, "OK", pal.ok);
        } else {
            widgets::pill_label(ui, "Fix", pal.bad);
        }
        ui.label(RichText::new(name).strong());
        ui.label(RichText::new(capitalize(detail)).color(pal.muted));
    });
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn loading(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new(text).color(pal.muted));
    });
}

fn card_gap(ui: &mut egui::Ui, compact: bool) {
    ui.add_space(if compact { 8.0 } else { 12.0 });
}

fn page_header(ui: &mut egui::Ui, pal: &Pal, title: &str, subtitle: &str) {
    theme::page_title(ui, pal, title, subtitle);
}

// ---------------------------------------------------------------- Overview

#[allow(clippy::too_many_arguments)]
pub fn overview(
    ui: &mut egui::Ui,
    pal: &Pal,
    cfg: &Config,
    engine: &mut AlertEngine,
    st: Option<&Startup>,
    live: &Live,
    hist: &History,
    page: &mut Page,
) {
    let c = compact(cfg);
    page_header(ui, pal, "Overview", &format!("Live view · refreshes every {}s", cfg.behavior.refresh_secs));

    // Banners for active notifications.
    let now = Instant::now();
    let banners: Vec<(String, Level, String, String, String)> = engine
        .banners(now)
        .into_iter()
        .take(3)
        .map(|n| (n.id.clone(), n.level, n.title.clone(), n.body.clone(), n.fix.clone()))
        .collect();
    let mut dismiss: Option<String> = None;
    for (id, level, title, body, fix) in banners {
        let color = level_color(pal, level);
        theme::accent_card(ui, pal, c, color, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.5, color);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).strong().color(color));
                    ui.label(RichText::new(body).small().color(pal.muted));
                    if !fix.is_empty() {
                        ui.label(RichText::new(format!("How to fix: {fix}")).small().color(pal.muted));
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if widgets::pill(ui, pal, "Dismiss", false).clicked() {
                        dismiss = Some(id.clone());
                    }
                });
            });
        });
        card_gap(ui, c);
    }
    if let Some(id) = dismiss {
        engine.dismiss(&id);
    }

    // Hero: battery (or memory on desktops) + 2x2 tiles.
    cols2(
        ui,
        TWO_COL,
        |ui| {
            if let Some(b) = &live.battery {
                let color = if !b.plugged_in && b.percent <= cfg.rules.battery_low {
                    pal.bad
                } else if b.is_charging() {
                    pal.ok
                } else {
                    pal.accent
                };
                theme::accent_card(ui, pal, c, color, |ui| {
                    ui.horizontal(|ui| {
                        widgets::ring(ui, pal, 112.0, b.percent as f64, color, &format!("{}%", b.percent), "battery", pal.muted);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Battery").small().color(pal.muted));
                            let status = match (b.watts, b.state) {
                                (Some(w), BatteryState::Charging) => format!("Charging · {}", fmt_watts(w)),
                                (Some(w), BatteryState::Discharging) => format!("On battery · {}", fmt_watts(w)),
                                _ => b.state.label().to_string(),
                            };
                            ui.label(RichText::new(status).size(17.0).strong().color(color));
                            let health = b.health.or(st.and_then(|s| s.battery_health));
                            let mut line1 = String::new();
                            if let Some(h) = health {
                                line1.push_str(&format!("Health {h:.0}%"));
                            }
                            if let Some(cy) = b.cycle_count {
                                if !line1.is_empty() {
                                    line1.push_str(" · ");
                                }
                                line1.push_str(&format!("{cy} cycles"));
                            }
                            if !line1.is_empty() {
                                ui.label(RichText::new(line1).small().color(pal.muted));
                            }
                            if let (Some(f), Some(d)) = (b.full_wh, b.design_wh) {
                                ui.label(RichText::new(format!("{f:.1} of {d:.1} Wh capacity")).small().color(pal.muted));
                            }
                            ui.add_space(4.0);
                            if widgets::pill(ui, pal, "Battery details", false).clicked() {
                                *page = Page::Battery;
                            }
                        });
                    });
                });
            } else {
                let ram = pct(live.ram_used, live.ram_total);
                let (color, _) = pal.level(ram);
                theme::accent_card(ui, pal, c, color, |ui| {
                    ui.horizontal(|ui| {
                        widgets::ring(ui, pal, 112.0, ram, color, &format!("{ram:.0}%"), "memory", pal.muted);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Memory").small().color(pal.muted));
                            ui.label(RichText::new(format!("{:.1} of {:.1} GB", live.ram_used / GB, live.ram_total / GB)).size(17.0).strong());
                            ui.label(RichText::new("No battery detected on this PC").small().color(pal.muted));
                            ui.add_space(4.0);
                            if widgets::pill(ui, pal, "Performance", false).clicked() {
                                *page = Page::Performance;
                            }
                        });
                    });
                });
            }
        },
        |ui| {
            ui.columns(2, |t| {
                let (cpu_color, _) = pal.level(live.cpu);
                widgets::stat_tile(&mut t[0], pal, "CPU", &format!("{:.0}%", live.cpu), "", Some(cpu_color), Some(live.cpu / 100.0));
                let ram = pct(live.ram_used, live.ram_total);
                let (ram_color, _) = pal.level(ram);
                widgets::stat_tile(&mut t[1], pal, "Memory", &format!("{ram:.0}%"), &format!("{:.1} / {:.1} GB", live.ram_used / GB, live.ram_total / GB), Some(ram_color), Some(ram / 100.0));
                if let Some(g) = &live.gpu {
                    let (gc, _) = pal.level(g.util);
                    widgets::stat_tile(&mut t[0], pal, "GPU", &format!("{:.0}%", g.util), &format!("{} · {:.1} / {:.0} GB", fmt_temp(g.temp, cfg.units.temperature), g.mem_used / 1024.0, g.mem_total / 1024.0), Some(gc), Some(g.util / 100.0));
                } else {
                    widgets::stat_tile(&mut t[0], pal, "GPU", "—", "No NVIDIA GPU data", None, None);
                }
                if let Some(st) = st {
                    let score = st.security.score;
                    let color = score_color(pal, score);
                    widgets::stat_tile(&mut t[1], pal, "Security", &format!("{score}"), &format!("{} · {} issue(s)", st.security.rating(), st.security.failed().len()), Some(color), Some(score as f64 / 100.0));
                } else {
                    widgets::stat_tile(&mut t[1], pal, "Security", "…", "Checking", None, None);
                }
            });
        },
    );
    card_gap(ui, c);

    cols2(
        ui,
        TWO_COL,
        |ui| {
            virtual_memory_card(ui, pal, c, live);
        },
        |ui| {
            theme::card(ui, pal, c, |ui| {
                let n = engine.unread_count();
                ui.horizontal(|ui| {
                    theme::section_title(ui, pal, &format!("Notifications · {n}"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::pill(ui, pal, "View all", false).clicked() {
                            *page = Page::Notifications;
                        }
                    });
                });
                ui.add_space(4.0);
                if engine.active().is_empty() {
                    ui.label(RichText::new("You're all caught up.").strong().color(pal.ok));
                    ui.label(RichText::new("New alerts appear here when something needs attention.").small().color(pal.muted));
                } else {
                    for n in engine.active().iter().take(4) {
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.5, level_color(pal, n.level));
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&n.title).strong());
                                ui.label(RichText::new(format!("{} · {}", n.category.label(), fmt_ago(n.raised))).small().color(pal.muted));
                            });
                        });
                        ui.add_space(4.0);
                    }
                }
            });
        },
    );
    let _ = hist;
}

fn score_color(pal: &Pal, score: u32) -> Color32 {
    if score >= 85 {
        pal.ok
    } else if score >= 60 {
        pal.warn
    } else {
        pal.bad
    }
}

fn virtual_memory_card(ui: &mut egui::Ui, pal: &Pal, c: bool, live: &Live) {
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Virtual memory");
        ui.add_space(2.0);
        let in_use = live.ram_used;
        let cached = live.cache.min((live.ram_total - live.ram_used).max(0.0));
        let free = (live.ram_total - in_use - cached).max(0.0);
        let total = live.ram_total.max(1.0);
        ui.label(
            RichText::new(format!(
                "Commit {:.1} of {:.1} GB · page file {:.1} of {:.1} GB",
                live.commit_used / GB,
                live.commit_limit / GB,
                live.pagefile_used / GB,
                live.pagefile_total / GB
            ))
            .small()
            .color(pal.muted),
        );
        ui.add_space(8.0);
        stacked_bar(ui, pal, &[(in_use, pal.accent), (cached, pal.ok), (free, pal.track)]);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            legend(ui, pal, pal.accent, &format!("In use {:.1} GB", in_use / GB));
            legend(ui, pal, pal.ok, &format!("Cached {:.1} GB", cached / GB));
            legend(ui, pal, pal.track, &format!("Free {:.1} GB", free / GB));
        });
        let commit_pct = pct(live.commit_used, live.commit_limit);
        let ram_pct = pct(live.ram_used, live.ram_total);
        let (pressure, color) = if commit_pct >= 90.0 || ram_pct >= 92.0 {
            ("High", pal.bad)
        } else if commit_pct >= 78.0 || ram_pct >= 80.0 {
            ("Elevated", pal.warn)
        } else {
            ("Normal", pal.ok)
        };
        ui.add_space(4.0);
        ui.label(RichText::new(format!("Memory pressure: {pressure}")).small().strong().color(color));
        let _ = total;
    });
}

// ---------------------------------------------------------------- Battery

pub fn battery(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, st: Option<&Startup>, live: &Live, hist: &History) {
    let c = compact(cfg);
    page_header(ui, pal, "Battery", "Live charge, power draw and long-term health");
    let Some(b) = &live.battery else {
        theme::card(ui, pal, c, |ui| {
            theme::section_title(ui, pal, "No battery detected");
            ui.label(RichText::new("This PC reports no battery, so it's likely a desktop. Battery stats appear automatically on laptops.").color(pal.muted));
        });
        return;
    };
    let health = b.health.or(st.and_then(|s| s.battery_health));
    let h_color = match health {
        Some(h) if h >= 80.0 => pal.ok,
        Some(h) if h >= 60.0 => pal.warn,
        Some(_) => pal.bad,
        None => pal.muted,
    };
    let state_color = if !b.plugged_in && b.percent <= cfg.rules.battery_low {
        pal.bad
    } else if b.is_charging() {
        pal.ok
    } else {
        pal.accent
    };

    theme::card(ui, pal, c, |ui| {
        ui.horizontal(|ui| {
            widgets::ring(ui, pal, 150.0, b.percent as f64, state_color, &format!("{}%", b.percent), b.state.label(), state_color);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                let power = match (b.watts, b.state) {
                    (Some(w), BatteryState::Charging) => format!("Charging at {}", fmt_watts(w)),
                    (Some(w), BatteryState::Discharging) => format!("Drawing {}", fmt_watts(w)),
                    _ => b.state.label().to_string(),
                };
                ui.label(RichText::new(power).size(20.0).strong().color(state_color));
                if b.saver {
                    ui.label(RichText::new("Battery saver is on").small().color(pal.warn));
                }
                egui::Grid::new("battery_hero").num_columns(2).spacing([18.0, 5.0]).show(ui, |ui| {
                    kv(ui, pal, "Health", &health.map_or("—".into(), |h| format!("{h:.0}%")));
                    kv(ui, pal, "Cycles", &b.cycle_count.map_or("Not reported".into(), |n| n.to_string()));
                    kv(ui, pal, "Charge", &b.energy_wh.map_or("—".into(), |e| format!("{e:.1} Wh")));
                    kv(ui, pal, "Full charge", &b.full_wh.map_or("—".into(), |e| format!("{e:.1} Wh")));
                    kv(ui, pal, "Design capacity", &b.design_wh.map_or("—".into(), |e| format!("{e:.1} Wh")));
                    kv(ui, pal, "Voltage", &b.voltage.map_or("—".into(), |v| format!("{v:.2} V")));
                    kv(ui, pal, "Temperature", &b.temp_c.map_or("Not reported".into(), |t| fmt_temp(t, cfg.units.temperature)));
                    if let Some(m) = b.time_to_full_min.filter(|_| b.is_charging()) {
                        kv(ui, pal, "Time to full", &fmt_mins(m));
                    } else if let Some(m) = b.time_to_empty_min.filter(|_| !b.plugged_in) {
                        kv(ui, pal, "Time left", &fmt_mins(m));
                    }
                    if let Some(t) = &b.technology {
                        kv(ui, pal, "Chemistry", t);
                    }
                    if let Some(m) = &b.model {
                        let label = match &b.vendor {
                            Some(v) => format!("{v} {m}"),
                            None => m.clone(),
                        };
                        kv(ui, pal, "Model", &label);
                    }
                });
            });
        });
    });
    card_gap(ui, c);

    cols2(
        ui,
        TWO_COL,
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "Charge history");
                ui.label(RichText::new("Last 90 seconds").small().color(pal.muted));
                ui.add_space(6.0);
                widgets::sparkline(ui, pal, &hist.battery, state_color, 90.0, Some(100.0));
            });
        },
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "Power draw");
                ui.label(RichText::new("Positive while charging, negative on battery").small().color(pal.muted));
                ui.add_space(6.0);
                widgets::sparkline(ui, pal, &hist.watts, pal.accent, 90.0, Some(80.0));
            });
        },
    );
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Battery health");
        ui.add_space(4.0);
        if let Some(h) = health {
            widgets::meter(ui, pal, "Capacity vs new", (h / 100.0).clamp(0.0, 1.0), h_color, &format!("{h:.0}%"), &format!("Holds {h:.0}% of the charge it did when new"));
            let verdict = if h >= 80.0 {
                "The battery is in good shape."
            } else if h >= 60.0 {
                "The battery has some wear; expect shorter battery life than new."
            } else {
                "The battery is worn; consider replacing it for full battery life."
            };
            ui.label(RichText::new(verdict).small().color(pal.muted));
        } else {
            ui.label(RichText::new("Windows didn't report a full-charge capacity for this battery.").small().color(pal.muted));
        }
    });
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Charge limit");
        ui.add_space(2.0);
        ui.label(
            RichText::new(format!(
                "Unplug reminder: {}%. Lithium batteries last longer when kept between 20% and 80%.",
                cfg.rules.battery_limit
            ))
            .small()
            .color(pal.muted),
        );
        ui.label(
            RichText::new("Hardware charge caps are set by the laptop maker's app (Lenovo Vantage, MyASUS, Dell Power Manager, ...). Windows doesn't expose them to apps.")
                .small()
                .color(pal.muted),
        );
        ui.add_space(4.0);
        if b.plugged_in && b.state == BatteryState::Charging && cfg.rules.battery_limit < 100 {
            widgets::meter(ui, pal, &format!("Toward the {}% reminder", cfg.rules.battery_limit), (b.percent as f64 / cfg.rules.battery_limit as f64).clamp(0.0, 1.0), pal.accent, &format!("{}%", b.percent), "");
        }
    });
}

fn kv(ui: &mut egui::Ui, pal: &Pal, k: &str, v: &str) {
    ui.label(RichText::new(k).small().color(pal.muted));
    ui.label(RichText::new(v));
    ui.end_row();
}

// ---------------------------------------------------------------- Performance

pub fn performance(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, live: &Live, hist: &History, by_cpu: &mut bool) {
    let c = compact(cfg);
    page_header(ui, pal, "Performance", "Live CPU, memory, virtual memory and GPU");

    theme::card(ui, pal, c, |ui| {
        ui.columns(3, |cols| {
            let (cc, _) = pal.level(live.cpu);
            cols[0].vertical_centered(|ui| {
                widgets::ring(ui, pal, 110.0, live.cpu / 100.0, cc, &format!("{:.0}%", live.cpu), "CPU", pal.muted);
            });
            let ram = pct(live.ram_used, live.ram_total);
            let (rc, _) = pal.level(ram);
            cols[1].vertical_centered(|ui| {
                widgets::ring(ui, pal, 110.0, ram / 100.0, rc, &format!("{ram:.0}%"), "Memory", pal.muted);
            });
            cols[2].vertical_centered(|ui| {
                if let Some(g) = &live.gpu {
                    let (gc, _) = pal.level(g.util);
                    widgets::ring(ui, pal, 110.0, g.util / 100.0, gc, &format!("{:.0}%", g.util), "GPU", pal.muted);
                } else {
                    widgets::ring(ui, pal, 110.0, 0.0, pal.muted, "—", "GPU", pal.muted);
                }
            });
        });
    });
    card_gap(ui, c);

    cols2(
        ui,
        TWO_COL,
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "CPU usage");
                ui.label(RichText::new(format!("Last 90 seconds · now {:.0}%", live.cpu)).small().color(pal.muted));
                ui.add_space(6.0);
                widgets::sparkline(ui, pal, &hist.cpu, pal.accent, 86.0, Some(100.0));
            });
        },
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "GPU");
                if let Some(g) = &live.gpu {
                    let (gc, _) = pal.level(g.util);
                    widgets::meter(ui, pal, "Load", g.util / 100.0, gc, &format!("{:.0}%", g.util), &g.name);
                    widgets::meter(ui, pal, "Video memory", pct(g.mem_used, g.mem_total) / 100.0, pal.accent, &format!("{:.1} / {:.0} GB", g.mem_used / 1024.0, g.mem_total / 1024.0), "");
                    let temp = fmt_temp(g.temp, cfg.units.temperature);
                    let t_color = if g.temp >= cfg.rules.gpu_temp { pal.bad } else if g.temp >= 75.0 { pal.warn } else { pal.ok };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Temperature").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(temp).monospace().strong().color(t_color));
                        });
                    });
                    ui.add_space(4.0);
                    widgets::sparkline(ui, pal, &hist.gpu, pal.accent, 56.0, Some(100.0));
                } else {
                    ui.label(RichText::new("No NVIDIA GPU data. GPU load, VRAM and temperature are NVIDIA-only for now.").small().color(pal.muted));
                }
            });
        },
    );
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Memory");
        ui.add_space(4.0);
        let ram = pct(live.ram_used, live.ram_total);
        let (rc, rw) = pal.level(ram);
        widgets::meter(
            ui,
            pal,
            &format!("Physical memory {}", if rw.is_empty() { String::new() } else { format!("· {rw}") }),
            ram / 100.0,
            rc,
            &format!("{:.1} / {:.1} GB", live.ram_used / GB, live.ram_total / GB),
            "",
        );
        let in_use = live.ram_used;
        let cached = live.cache.min((live.ram_total - live.ram_used).max(0.0));
        let free = (live.ram_total - in_use - cached).max(0.0);
        stacked_bar(ui, pal, &[(in_use, pal.accent), (cached, pal.ok), (free, pal.track)]);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            legend(ui, pal, pal.accent, &format!("In use {:.1} GB", in_use / GB));
            legend(ui, pal, pal.ok, &format!("Cached {:.1} GB", cached / GB));
            legend(ui, pal, pal.track, &format!("Free {:.1} GB", free / GB));
        });
        ui.add_space(6.0);
        widgets::divider(ui, pal);
        egui::Grid::new("vm_grid").num_columns(2).spacing([20.0, 5.0]).show(ui, |ui| {
            kv(ui, pal, "Commit charge", &format!("{:.1} of {:.1} GB ({:.0}%)", live.commit_used / GB, live.commit_limit / GB, pct(live.commit_used, live.commit_limit)));
            kv(ui, pal, "Commit peak", &format!("{:.1} GB", live.commit_peak / GB));
            kv(ui, pal, "Page file", &format!("{:.1} of {:.1} GB", live.pagefile_used / GB, live.pagefile_total / GB));
            kv(ui, pal, "System cache", &format!("{:.1} GB", live.cache / GB));
        });
    });
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, pal, "Top apps");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::pill(ui, pal, "CPU", *by_cpu).clicked() {
                    *by_cpu = true;
                }
                if widgets::pill(ui, pal, "Memory", !*by_cpu).clicked() {
                    *by_cpu = false;
                }
                ui.label(RichText::new("Sort by").small().color(pal.muted));
            });
        });
        ui.add_space(4.0);
        let name_w = (ui.available_width() - 190.0).max(90.0);
        egui::Grid::new("top_apps").num_columns(3).striped(true).spacing([16.0, 5.0]).show(ui, |ui| {
            ui.label(RichText::new("App").small().color(pal.muted));
            ui.label(RichText::new(format!("{:>8}", "Memory")).small().monospace().color(pal.muted));
            ui.label(RichText::new(format!("{:>6}", "CPU")).small().monospace().color(pal.muted));
            ui.end_row();
            for a in live.top_apps(*by_cpu).into_iter().take(cfg.layout.top_apps) {
                let size = egui::vec2(name_w, ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(name_w);
                    ui.add(egui::Label::new(friendly(&a.name)).truncate()).on_hover_text(&a.name);
                });
                ui.label(RichText::new(format!("{:>5.0} MB", a.mem as f64 / MB)).monospace());
                ui.label(RichText::new(format!("{:>5.1}%", a.cpu)).monospace());
                ui.end_row();
            }
        });
        if cfg.layout.show_launchers && !live.launchers.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} open in the background. Close before gaming to free memory.", live.launchers.join(", "))).small().color(pal.warn));
        }
    });
}

// ---------------------------------------------------------------- Security

pub fn security(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, st: Option<&Startup>) {
    let c = compact(cfg);
    page_header(ui, pal, "Security", "Read-only checks. Nothing here changes your settings.");
    let Some(st) = st else {
        theme::card(ui, pal, c, |ui| loading(ui, pal, "Running security checks…"));
        return;
    };
    let rep = &st.security;
    let color = score_color(pal, rep.score);
    let failed = rep.failed().len();
    let unknown = rep.checks.iter().filter(|x| x.status == CheckStatus::Unknown).count();
    let passed = rep.checks.len() - failed - unknown;

    theme::card(ui, pal, c, |ui| {
        ui.horizontal(|ui| {
            widgets::ring(ui, pal, 124.0, rep.score as f64 / 100.0, color, &rep.score.to_string(), "/ 100", pal.muted);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("Security score").small().color(pal.muted));
                ui.label(RichText::new(rep.rating()).size(22.0).strong().color(color));
                ui.label(
                    RichText::new(format!("{failed} issue(s) · {passed} passed · {unknown} couldn't be checked"))
                        .small()
                        .color(pal.muted),
                );
                if let Some(w) = rep.worst() {
                    ui.label(RichText::new(format!("Most serious: {}", w.label())).small().color(pal.bad));
                } else {
                    ui.label(RichText::new("No failed checks.").small().color(pal.ok));
                }
            });
        });
    });
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Checks");
        ui.add_space(4.0);
        let mut ordered: Vec<&SecurityCheck> = rep.checks.iter().collect();
        ordered.sort_by_key(|x| match x.status {
            CheckStatus::Fail => 0,
            CheckStatus::Unknown => 1,
            CheckStatus::Pass => 2,
        });
        for (i, ch) in ordered.iter().enumerate() {
            if i > 0 {
                widgets::divider(ui, pal);
            }
            ui.horizontal_wrapped(|ui| {
                match ch.status {
                    CheckStatus::Pass => widgets::pill_label(ui, "OK", pal.ok),
                    CheckStatus::Fail => widgets::pill_label(ui, "Fix", pal.bad),
                    CheckStatus::Unknown => widgets::pill_label(ui, "Couldn't check", pal.muted),
                }
                ui.label(RichText::new(ch.name).strong());
                if ch.status == CheckStatus::Fail {
                    let sc = match ch.severity {
                        Severity::Critical | Severity::High => pal.bad,
                        Severity::Medium => pal.warn,
                        Severity::Low => pal.muted,
                    };
                    widgets::pill_label(ui, ch.severity.label(), sc);
                }
                ui.label(RichText::new(format!("· {}", ch.category)).small().color(pal.muted));
            });
            ui.label(RichText::new(&ch.detail).small().color(pal.muted));
            if !ch.fix.is_empty() {
                ui.label(RichText::new(format!("How to fix: {}", ch.fix)).small().color(pal.accent));
            }
        }
    });
    card_gap(ui, c);
    ui.label(RichText::new("Checks that couldn't be read (for example when another antivirus handles Defender) are never counted against the score.").small().color(pal.muted));
}

// ---------------------------------------------------------------- Network

pub fn network(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, live: &Live, hist: &History) {
    let c = compact(cfg);
    let host = if cfg.layout.ping_host.is_empty() { PING_HOST } else { &cfg.layout.ping_host };
    page_header(ui, pal, "Network", &format!("Live speed and latency to {host}"));

    ui.columns(3, |cols| {
        widgets::stat_tile(&mut cols[0], pal, "Download", &fmt_speed(live.down, cfg.units.speed), "", None, None);
        widgets::stat_tile(&mut cols[1], pal, "Upload", &fmt_speed(live.up, cfg.units.speed), "", None, None);
        let (ping, color) = match live.ping.last {
            None => ("Timeout".to_string(), pal.bad),
            Some(p) => (format!("{p} ms"), if (p as f64) < 60.0 { pal.ok } else if (p as f64) < cfg.rules.ping_high_ms { pal.warn } else { pal.bad }),
        };
        widgets::stat_tile(&mut cols[2], pal, "Ping", &ping, "", Some(color), None);
    });
    card_gap(ui, c);

    cols2(
        ui,
        TWO_COL,
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "Speed");
                ui.label(RichText::new("Last 90 seconds").small().color(pal.muted));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Download · {}", fmt_speed(live.down, cfg.units.speed))).small().color(pal.muted));
                widgets::sparkline(ui, pal, &hist.down, pal.accent, 64.0, None);
                ui.add_space(8.0);
                ui.label(RichText::new(format!("Upload · {}", fmt_speed(live.up, cfg.units.speed))).small().color(pal.muted));
                widgets::sparkline(ui, pal, &hist.up, pal.ok, 64.0, None);
            });
        },
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "Latency");
                ui.add_space(4.0);
                let ms = |v: Option<f64>| v.map_or("—".into(), |v| format!("{v:.0} ms"));
                egui::Grid::new("ping_grid").num_columns(2).spacing([20.0, 5.0]).show(ui, |ui| {
                    kv(ui, pal, "Average", &ms(live.ping.avg));
                    kv(ui, pal, "Jitter", &ms(live.ping.jitter));
                    kv(ui, pal, "Packet loss", &format!("{:.0}%", live.ping.loss));
                    kv(ui, pal, "Target", host);
                });
                ui.add_space(8.0);
                widgets::sparkline(ui, pal, &hist.ping, pal.accent, 70.0, None);
                ui.label(RichText::new("Jitter: how much ping jumps between checks. Loss: checks that got no reply.").small().color(pal.muted));
            });
        },
    );
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Most connections");
        ui.add_space(4.0);
        if live.net_apps.is_empty() {
            ui.label(RichText::new("No established connections found.").small().color(pal.muted));
        } else {
            let name_w = (ui.available_width() - 120.0).max(90.0);
            egui::Grid::new("net_apps").num_columns(2).spacing([16.0, 5.0]).show(ui, |ui| {
                for (name, n) in &live.net_apps {
                    let size = egui::vec2(name_w, ui.spacing().interact_size.y);
                    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(name_w);
                        ui.add(egui::Label::new(friendly(name)).truncate()).on_hover_text(name);
                    });
                    ui.label(RichText::new(format!("{n:>3} connections")).monospace());
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Per-app download/upload speed needs admin-level tracing, so Kerno shows open connections instead.").small().color(pal.muted));
        }
    });
}

// ---------------------------------------------------------------- Storage

pub fn storage(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, live: &Live) {
    let c = compact(cfg);
    page_header(ui, pal, "Storage", "Space on every drive");
    if live.disks.is_empty() {
        theme::card(ui, pal, c, |ui| {
            ui.label(RichText::new("No drives reported.").color(pal.muted));
        });
        return;
    }
    for d in &live.disks {
        let used = pct(d.total - d.free, d.total);
        let low = d.total > 0.0 && (d.free / d.total < 0.10 || d.free < cfg.rules.disk_low_gb * GB);
        let color = if low { pal.bad } else if used >= 85.0 { pal.warn } else { pal.ok };
        theme::card(ui, pal, c, |ui| {
            ui.horizontal(|ui| {
                widgets::ring(ui, pal, 84.0, used / 100.0, color, &format!("{used:.0}%"), "used", pal.muted);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&d.mount).size(17.0).strong());
                    ui.label(RichText::new(format!("{:.0} GB free of {:.0} GB", d.free / GB, d.total / GB)).color(pal.muted));
                    ui.add_space(4.0);
                    if low {
                        ui.label(RichText::new("Almost full: clear space or run Disk Cleanup").small().color(pal.bad));
                    } else {
                        ui.label(RichText::new("Plenty of free space").small().color(pal.muted));
                    }
                });
            });
        });
        card_gap(ui, c);
    }
}

// ---------------------------------------------------------------- Gaming

pub fn gaming(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, st: Option<&Startup>, live: &Live) {
    let c = compact(cfg);
    page_header(ui, pal, "Gaming", "Valorant readiness, FPS settings and background launchers");
    let Some(st) = st else {
        theme::card(ui, pal, c, |ui| loading(ui, pal, "Running gaming checks…"));
        return;
    };
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Valorant ready?");
        ui.add_space(4.0);
        for ch in &st.valorant {
            check_row(ui, pal, ch.ok, ch.name, &ch.detail);
        }
    });
    card_gap(ui, c);
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "FPS");
        ui.add_space(4.0);
        for ch in &st.fps {
            check_row(ui, pal, ch.ok, ch.name, &ch.detail);
        }
    });
    card_gap(ui, c);
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Background launchers");
        ui.add_space(4.0);
        if live.launchers.is_empty() {
            ui.label(RichText::new("None running. Nothing is holding extra memory in the background.").small().color(pal.ok));
        } else {
            ui.label(RichText::new(format!("{} open: {}", live.launchers.len(), live.launchers.join(", "))).color(pal.warn));
            ui.label(RichText::new("Close them before gaming for more RAM and FPS.").small().color(pal.muted));
        }
    });
}

// ---------------------------------------------------------------- Startup

pub fn startup_page(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, st: Option<&Startup>, live: &Live) {
    let c = compact(cfg);
    page_header(ui, pal, "Startup", "What launches with Windows, and what's inside this PC");
    let Some(st) = st else {
        theme::card(ui, pal, c, |ui| loading(ui, pal, "Reading startup apps and specs…"));
        return;
    };
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, &format!("Starts with Windows · {}", st.startup_apps.len()));
        ui.add_space(4.0);
        if st.startup_apps.is_empty() {
            ui.label(RichText::new("No startup apps found in the registry Run keys.").small().color(pal.muted));
        } else {
            for name in &st.startup_apps {
                ui.label(friendly(name));
            }
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Turn apps off in Task Manager › Startup apps. Startup-folder shortcuts aren't counted.").small().color(pal.muted));
    });
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "System");
        ui.add_space(4.0);
        egui::Grid::new("specs").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
            for (k, v) in &st.specs {
                ui.label(RichText::new(*k).small().color(pal.muted));
                ui.add(egui::Label::new(RichText::new(v)).wrap());
                ui.end_row();
            }
            kv(ui, pal, "Uptime", &fmt_uptime(live.uptime));
        });
    });
    card_gap(ui, c);

    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Stability");
        ui.add_space(4.0);
        let crash_ok = st.crashes == 0;
        check_row(ui, pal, crash_ok, "Crashes (7 days)", &if crash_ok { "none logged".into() } else { format!("{} critical event(s)", st.crashes) });
        check_row(ui, pal, !st.reboot_pending, "Pending restart", if st.reboot_pending { "waiting to finish updates" } else { "none" });
        if st.bad_devices.is_empty() {
            check_row(ui, pal, true, "Devices", "no driver problems");
        } else {
            for d in &st.bad_devices {
                check_row(ui, pal, false, d, "driver problem: update or reinstall in Device Manager");
            }
        }
    });
}

// ---------------------------------------------------------------- Notifications

pub fn notifications(ui: &mut egui::Ui, pal: &Pal, cfg: &Config, engine: &mut AlertEngine, now: Instant) {
    let c = compact(cfg);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Notifications").strong().size(26.0).color(pal.text));
            ui.label(RichText::new("Alerts for things worth fixing.").size(13.0).color(pal.muted));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !engine.active().is_empty() && widgets::pill(ui, pal, "Clear all", false).clicked() {
                engine.clear_all();
            }
        });
    });
    ui.add_space(10.0);

    if engine.active().is_empty() {
        theme::card(ui, pal, c, |ui| {
            ui.label(RichText::new("You're all caught up").strong().color(pal.ok));
            ui.label(RichText::new("No active notifications. New ones appear here when something needs attention.").small().color(pal.muted));
        });
        return;
    }

    let items: Vec<(String, Level, Category, String, String, String, std::time::SystemTime, bool)> = engine
        .active()
        .iter()
        .map(|n| (n.id.clone(), n.level, n.category, n.title.clone(), n.body.clone(), n.fix.clone(), n.raised, engine.is_snoozed(&n.id, now)))
        .collect();
    let mut action: Option<(String, bool)> = None; // (id, snooze)
    for (id, level, cat, title, body, fix, raised, snoozed) in items {
        let color = level_color(pal, level);
        theme::accent_card(ui, pal, c, color, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.5, color);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&title).strong());
                    ui.label(RichText::new(&body).small().color(pal.muted));
                    if !fix.is_empty() {
                        ui.label(RichText::new(format!("How to fix: {fix}")).small().color(pal.accent));
                    }
                    ui.horizontal_wrapped(|ui| {
                        widgets::pill_label(ui, level.label(), color);
                        ui.label(RichText::new(format!("{} · {}", cat.label(), fmt_ago(raised))).small().color(pal.muted));
                        if snoozed {
                            ui.label(RichText::new(format!("Snoozed for {} min", cfg.notifications.snooze_minutes)).small().color(pal.warn));
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if widgets::pill(ui, pal, "Dismiss", false).clicked() {
                        action = Some((id.clone(), false));
                    }
                    if widgets::pill(ui, pal, "Snooze", false).clicked() {
                        action = Some((id.clone(), true));
                    }
                });
            });
        });
        card_gap(ui, c);
    }
    if let Some((id, snooze)) = action {
        if snooze {
            engine.snooze(&id, now);
        } else {
            engine.dismiss(&id);
        }
    }
    let _ = Duration::from_secs(0);
}

// ---------------------------------------------------------------- Settings

pub fn settings(ui: &mut egui::Ui, pal: &Pal, cfg: &mut Config) -> bool {
    let c = compact(cfg);
    let mut changed = false;
    page_header(ui, pal, "Settings", "Make Kerno yours. Changes save automatically.");

    // Presets
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Presets");
        ui.add_space(2.0);
        ui.label(RichText::new("One click sets accent, visible pages, notifications and alert thresholds.").small().color(pal.muted));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for p in Preset::ALL {
                if widgets::pill(ui, pal, p.label(), false).clicked() {
                    cfg.apply_preset(p);
                    changed = true;
                }
            }
        });
    });
    card_gap(ui, c);

    // Appearance
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Appearance");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Theme").strong());
            ui.add_space(8.0);
            for (mode, label) in [(ThemeMode::Auto, "Auto"), (ThemeMode::Light, "Light"), (ThemeMode::Dark, "Dark")] {
                if widgets::pill(ui, pal, label, cfg.appearance.theme == mode).clicked() && cfg.appearance.theme != mode {
                    cfg.appearance.theme = mode;
                    changed = true;
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Accent").strong());
            ui.add_space(8.0);
            for (key, _) in ACCENTS {
                let color = theme::accent_color(key);
                let selected = cfg.appearance.accent == *key;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let painter = ui.painter();
                if selected {
                    painter.circle_stroke(rect.center(), 12.0, egui::Stroke::new(2.0, color));
                }
                painter.circle_filled(rect.center(), 8.5, color);
                if resp.clicked() && !selected {
                    cfg.appearance.accent = (*key).to_string();
                    changed = true;
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Density").strong());
            ui.add_space(8.0);
            for (d, label) in [(Density::Comfortable, "Comfortable"), (Density::Compact, "Compact")] {
                if widgets::pill(ui, pal, label, cfg.appearance.density == d).clicked() && cfg.appearance.density != d {
                    cfg.appearance.density = d;
                    changed = true;
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Text size").strong());
            changed |= ui.add(egui::Slider::new(&mut cfg.appearance.font_scale, 0.85..=1.35).step_by(0.05)).changed();
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Solid background").strong());
            ui.label(RichText::new("(no ambient gradient)").small().color(pal.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= widgets::switch(ui, pal, &mut cfg.appearance.solid_background).changed();
            });
        });
    });
    card_gap(ui, c);

    // Units + behaviour
    let mut ch_units = false;
    let mut ch_refresh = false;
    cols2(
        ui,
        TWO_COL,
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "Units");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Temperature").strong());
                    ui.add_space(6.0);
                    for (u, label) in [(TempUnit::Celsius, "°C"), (TempUnit::Fahrenheit, "°F")] {
                        if widgets::pill(ui, pal, label, cfg.units.temperature == u).clicked() && cfg.units.temperature != u {
                            cfg.units.temperature = u;
                            ch_units = true;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Speed").strong());
                    ui.add_space(6.0);
                    for (u, label) in [(SpeedUnit::Bytes, "MB/s"), (SpeedUnit::Bits, "Mb/s")] {
                        if widgets::pill(ui, pal, label, cfg.units.speed == u).clicked() && cfg.units.speed != u {
                            cfg.units.speed = u;
                            ch_units = true;
                        }
                    }
                });
            });
        },
        |ui| {
            theme::card(ui, pal, c, |ui| {
                theme::section_title(ui, pal, "Refresh");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Update every").strong());
                    ch_refresh |= ui.add(egui::Slider::new(&mut cfg.behavior.refresh_secs, 1..=10).suffix(" s")).changed();
                });
                ui.label(RichText::new("Longer intervals use less CPU and battery.").small().color(pal.muted));
            });
        },
    );
    changed |= ch_units || ch_refresh;
    card_gap(ui, c);

    // Pages + layout
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Pages and layout");
        ui.add_space(4.0);
        ui.label(RichText::new("Pages shown in the sidebar").small().color(pal.muted));
        ui.horizontal_wrapped(|ui| {
            for page in PAGES.iter().filter(|p| **p != "Overview") {
                let mut visible = !cfg.layout.hidden_pages.iter().any(|h| h == page);
                if widgets::switch(ui, pal, &mut visible).changed() {
                    if visible {
                        cfg.layout.hidden_pages.retain(|h| h != page);
                    } else {
                        cfg.layout.hidden_pages.push((*page).to_string());
                    }
                    changed = true;
                }
                ui.label(RichText::new(*page));
                ui.add_space(4.0);
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Top apps rows").strong());
            changed |= ui.add(egui::Slider::new(&mut cfg.layout.top_apps, 3..=20)).changed();
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Show background launchers").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= widgets::switch(ui, pal, &mut cfg.layout.show_launchers).changed();
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Ping host").strong());
            ui.add(egui::TextEdit::singleline(&mut cfg.layout.ping_host).hint_text(PING_HOST).desired_width(180.0));
        });
    });
    card_gap(ui, c);

    // Notifications
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Notifications");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Enabled").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= widgets::switch(ui, pal, &mut cfg.notifications.enabled).changed();
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Show banners on Overview").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= widgets::switch(ui, pal, &mut cfg.notifications.banners).changed();
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Snooze length").strong());
            changed |= ui.add(egui::Slider::new(&mut cfg.notifications.snooze_minutes, 5..=480).suffix(" min")).changed();
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Quiet hours").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed |= widgets::switch(ui, pal, &mut cfg.notifications.quiet_hours).changed();
            });
        });
        if cfg.notifications.quiet_hours {
            ui.horizontal(|ui| {
                ui.label(RichText::new("From").small().color(pal.muted));
                changed |= ui.add(egui::Slider::new(&mut cfg.notifications.quiet_start, 0..=23).suffix(":00")).changed();
                ui.label(RichText::new("to").small().color(pal.muted));
                changed |= ui.add(egui::Slider::new(&mut cfg.notifications.quiet_end, 0..=23).suffix(":00")).changed();
            });
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Categories (off = muted)").small().color(pal.muted));
        ui.horizontal_wrapped(|ui| {
            for cat in Category::ALL {
                let mut on = !cfg.notifications.category_muted(cat.label());
                if widgets::switch(ui, pal, &mut on).changed() {
                    if on {
                        cfg.notifications.muted_categories.retain(|m| m != cat.label());
                    } else {
                        cfg.notifications.muted_categories.push(cat.label().to_string());
                    }
                    changed = true;
                }
                ui.label(RichText::new(cat.label()));
                ui.add_space(4.0);
            }
        });
    });
    card_gap(ui, c);

    // Alert rules
    theme::card(ui, pal, c, |ui| {
        theme::section_title(ui, pal, "Alert thresholds");
        ui.add_space(4.0);
        let r = &mut cfg.rules;
        egui::Grid::new("rules").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
            ui.label("CPU counts as maxed at");
            changed |= ui.add(egui::Slider::new(&mut r.cpu_high, 50.0..=100.0).suffix("%")).changed();
            ui.end_row();
            ui.label("Memory counts as full at");
            changed |= ui.add(egui::Slider::new(&mut r.ram_high, 50.0..=100.0).suffix("%")).changed();
            ui.end_row();
            ui.label("GPU counts as hot at");
            changed |= ui.add(egui::Slider::new(&mut r.gpu_temp, 50.0..=110.0).suffix(" °C")).changed();
            ui.end_row();
            ui.label("Disk counts as full under");
            changed |= ui.add(egui::Slider::new(&mut r.disk_low_gb, 1.0..=100.0).suffix(" GB")).changed();
            ui.end_row();
            ui.label("Ping counts as high at");
            changed |= ui.add(egui::Slider::new(&mut r.ping_high_ms, 20.0..=500.0).suffix(" ms")).changed();
            ui.end_row();
            ui.label("Battery counts as low at");
            changed |= ui.add(egui::Slider::new(&mut r.battery_low, 5..=50).suffix("%")).changed();
            ui.end_row();
            ui.label("Unplug reminder at");
            changed |= ui.add(egui::Slider::new(&mut r.battery_limit, 50..=100).suffix("%")).changed();
            ui.end_row();
            ui.label("Battery health warning under");
            changed |= ui.add(egui::Slider::new(&mut r.battery_health_low, 20.0..=95.0).suffix("%")).changed();
            ui.end_row();
            ui.label("Condition must hold for");
            changed |= ui.add(egui::Slider::new(&mut r.debounce_secs, 0..=30).suffix(" s")).changed();
            ui.end_row();
            ui.label("Same alert can repeat after");
            changed |= ui.add(egui::Slider::new(&mut r.cooldown_secs, 0..=3600).suffix(" s")).changed();
            ui.end_row();
            ui.label("Uptime reminder after");
            changed |= ui.add(egui::Slider::new(&mut r.uptime_days, 1..=30).suffix(" days")).changed();
            ui.end_row();
        });
    });
    card_gap(ui, c);

    ui.horizontal(|ui| {
        if widgets::pill(ui, pal, "Reset to defaults", false).clicked() {
            *cfg = Config::default();
            changed = true;
        }
        ui.label(RichText::new("Saved to %APPDATA%\\Kerno\\config.json").small().color(pal.muted));
    });

    if changed {
        *cfg = cfg.clone().clamped();
    }
    changed
}
