//! `kerno-gui`: the desktop window version. Same data as the terminal `kerno`.
//!
//! Layout: sidebar navigation + cards per page. Custom-painted rings and
//! sparklines, a notification centre, and a settings page that saves to
//! `%APPDATA%\Kerno\config.json`.

mod pages;
mod theme;
mod widgets;

use eframe::egui::{self, Color32, RichText};
use kerno::config::{Config, Density, ThemeMode};
use kerno::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Samples kept for sparklines (1 per reading, so ~90s at the default 1s refresh).
const HIST: usize = 90;

#[derive(Default)]
struct Shared {
    startup: Option<Startup>,
    live: Option<Live>,
    seq: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Battery,
    Performance,
    Security,
    Network,
    Storage,
    Gaming,
    Startup,
    Notifications,
    Settings,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Battery => "Battery",
            Page::Performance => "Performance",
            Page::Security => "Security",
            Page::Network => "Network",
            Page::Storage => "Storage",
            Page::Gaming => "Gaming",
            Page::Startup => "Startup",
            Page::Notifications => "Notifications",
            Page::Settings => "Settings",
        }
    }

    /// Starting page; `KERNO_PAGE=battery` (etc.) opens straight to that page.
    fn from_env() -> Self {
        match std::env::var("KERNO_PAGE").unwrap_or_default().trim().to_lowercase().as_str() {
            "battery" => Page::Battery,
            "performance" => Page::Performance,
            "security" => Page::Security,
            "network" => Page::Network,
            "storage" => Page::Storage,
            "gaming" => Page::Gaming,
            "startup" => Page::Startup,
            "notifications" => Page::Notifications,
            "settings" => Page::Settings,
            _ => Page::Overview,
        }
    }
}

pub struct History {
    pub cpu: VecDeque<f64>,
    pub ram: VecDeque<f64>,
    pub gpu: VecDeque<f64>,
    pub down: VecDeque<f64>,
    pub up: VecDeque<f64>,
    pub ping: VecDeque<f64>,
    pub battery: VecDeque<f64>,
    pub watts: VecDeque<f64>,
}

impl History {
    fn new() -> Self {
        Self {
            cpu: VecDeque::new(),
            ram: VecDeque::new(),
            gpu: VecDeque::new(),
            down: VecDeque::new(),
            up: VecDeque::new(),
            ping: VecDeque::new(),
            battery: VecDeque::new(),
            watts: VecDeque::new(),
        }
    }

    fn push(&mut self, l: &Live) {
        push_cap(&mut self.cpu, l.cpu);
        push_cap(&mut self.ram, pct(l.ram_used, l.ram_total));
        if let Some(g) = &l.gpu {
            push_cap(&mut self.gpu, g.util);
        }
        push_cap(&mut self.down, l.down);
        push_cap(&mut self.up, l.up);
        if let Some(p) = l.ping.last {
            push_cap(&mut self.ping, p as f64);
        }
        if let Some(b) = &l.battery {
            push_cap(&mut self.battery, b.percent as f64);
            push_cap(&mut self.watts, b.watts.unwrap_or(0.0));
        }
    }
}

fn push_cap(q: &mut VecDeque<f64>, v: f64) {
    q.push_back(v);
    while q.len() > HIST {
        q.pop_front();
    }
}

struct Gui {
    shared: Arc<Mutex<Shared>>,
    refresh: Arc<AtomicU64>,
    cfg: Config,
    page: Page,
    by_cpu: bool,
    engine: AlertEngine,
    startup_done: bool,
    history: History,
    last_seq: u64,
}

fn main() -> eframe::Result {
    let cfg = Config::load();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let refresh = Arc::new(AtomicU64::new(cfg.behavior.refresh_secs));
    let engine = AlertEngine::new(cfg.rules.clone(), cfg.notifications.clone());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kerno")
            .with_inner_size([1080.0, 800.0])
            .with_min_inner_size([640.0, 520.0]),
        ..Default::default()
    };
    let shared_t = shared.clone();
    let refresh_t = refresh.clone();
    eframe::run_native(
        "Kerno",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);

            // Slow checks (security, battery report, startup apps) run once off the UI thread.
            let (ctx, s) = (cc.egui_ctx.clone(), shared_t.clone());
            thread::spawn(move || {
                let st = startup();
                s.lock().unwrap().startup = Some(st);
                ctx.request_repaint();
            });

            // Live readings every `refresh` seconds.
            let (ctx, s, rf) = (cc.egui_ctx.clone(), shared_t.clone(), refresh_t.clone());
            thread::spawn(move || {
                let mut mon = Monitor::new();
                loop {
                    let secs = rf.load(Ordering::Relaxed).clamp(1, 10);
                    thread::sleep(Duration::from_secs(secs));
                    let live = mon.sample(1);
                    {
                        let mut g = s.lock().unwrap();
                        g.live = Some(live);
                        g.seq += 1;
                    }
                    ctx.request_repaint();
                }
            });

            Ok(Box::new(Gui {
                shared: shared_t,
                refresh: refresh_t,
                cfg,
                page: Page::from_env(),
                by_cpu: false,
                engine,
                startup_done: false,
                history: History::new(),
                last_seq: 0,
            }))
        }),
    )
}

fn paint_background(ui: &mut egui::Ui, pal: &theme::Pal) {
    let rect = ui.max_rect();
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), pal.bg_top);
    mesh.colored_vertex(rect.right_top(), pal.bg_top);
    mesh.colored_vertex(rect.left_bottom(), pal.bg_bottom);
    mesh.colored_vertex(rect.right_bottom(), pal.bg_bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    ui.painter().add(egui::Shape::mesh(mesh));
}

impl eframe::App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.set_theme(match self.cfg.appearance.theme {
            ThemeMode::Auto => egui::ThemePreference::System,
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::Dark => egui::ThemePreference::Dark,
        });
        theme::apply_style(&ctx, &self.cfg);
        let pal = theme::Pal::of(&ctx, &self.cfg);
        let compact = self.cfg.appearance.density == Density::Compact;

        let arc = self.shared.clone();
        let shared = arc.lock().unwrap();

        if let (Some(st), false) = (shared.startup.as_ref(), self.startup_done) {
            self.engine.evaluate_startup(st);
            self.startup_done = true;
        }
        if let Some(l) = shared.live.as_ref() {
            if shared.seq != self.last_seq {
                self.last_seq = shared.seq;
                self.history.push(l);
            }
            self.engine.evaluate_live(l, Instant::now());
        }

        let nav_w = if compact { 186.0 } else { 212.0 };
        egui::Panel::left("nav")
            .exact_size(nav_w)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(pal.sidebar).inner_margin(egui::Margin::symmetric(12, 16)))
            .show(ui, |ui| self.sidebar(ui, &pal));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ui, |ui| {
            if !self.cfg.appearance.solid_background {
                paint_background(ui, &pal);
            }
            let m: i8 = if compact { 14 } else { 26 };
            egui::Frame::new()
                .inner_margin(egui::Margin { left: m, right: m, top: 0, bottom: 0 })
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        ui.add_space(if compact { 12.0 } else { 20.0 });
                        self.content(ui, &pal, &shared);
                        ui.add_space(24.0);
                    });
                });
        });
    }
}

impl Gui {
    fn sidebar(&mut self, ui: &mut egui::Ui, pal: &theme::Pal) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 8.0, pal.accent);
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "K", egui::FontId::proportional(16.0), Color32::WHITE);
            ui.label(RichText::new("Kerno").size(19.0).strong());
        });
        ui.add_space(2.0);
        ui.label(RichText::new("PC health").small().color(pal.muted));
        ui.add_space(16.0);

        let nav: [(Page, &str); 8] = [
            (Page::Overview, "Overview"),
            (Page::Battery, "Battery"),
            (Page::Performance, "Performance"),
            (Page::Security, "Security"),
            (Page::Network, "Network"),
            (Page::Storage, "Storage"),
            (Page::Gaming, "Gaming"),
            (Page::Startup, "Startup"),
        ];
        for (page, name) in nav {
            if !self.cfg.layout.page_visible(name) {
                continue;
            }
            if widgets::nav_item(ui, pal, name, self.page == page, 0) {
                self.page = page;
            }
        }
        ui.add_space(8.0);
        let unread = self.engine.unread_count();
        if widgets::nav_item(ui, pal, "Notifications", self.page == Page::Notifications, unread) {
            self.page = Page::Notifications;
        }
        if widgets::nav_item(ui, pal, "Settings", self.page == Page::Settings, 0) {
            self.page = Page::Settings;
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).small().color(pal.muted));
        });
    }

    fn content(&mut self, ui: &mut egui::Ui, pal: &theme::Pal, shared: &Shared) {
        let Some(live) = shared.live.as_ref() else {
            ui.vertical_centered(|ui| {
                ui.add_space(90.0);
                ui.spinner();
                ui.label(RichText::new("Reading your PC…").color(pal.muted));
            });
            return;
        };
        // If the current page was hidden in settings, fall back to Overview.
        let page_name = self.page.label();
        if !matches!(self.page, Page::Overview | Page::Notifications | Page::Settings) && !self.cfg.layout.page_visible(page_name) {
            self.page = Page::Overview;
        }
        let st = shared.startup.as_ref();
        match self.page {
            Page::Overview => pages::overview(ui, pal, &self.cfg, &mut self.engine, st, live, &self.history, &mut self.page),
            Page::Battery => pages::battery(ui, pal, &self.cfg, st, live, &self.history),
            Page::Performance => pages::performance(ui, pal, &self.cfg, live, &self.history, &mut self.by_cpu),
            Page::Security => pages::security(ui, pal, &self.cfg, st),
            Page::Network => pages::network(ui, pal, &self.cfg, live, &self.history),
            Page::Storage => pages::storage(ui, pal, &self.cfg, live),
            Page::Gaming => pages::gaming(ui, pal, &self.cfg, st, live),
            Page::Startup => pages::startup_page(ui, pal, &self.cfg, st, live),
            Page::Notifications => pages::notifications(ui, pal, &self.cfg, &mut self.engine, Instant::now()),
            Page::Settings => {
                let mut cfg = self.cfg.clone();
                if pages::settings(ui, pal, &mut cfg) {
                    cfg = cfg.clamped();
                    let _ = cfg.save();
                    self.refresh.store(cfg.behavior.refresh_secs, Ordering::Relaxed);
                    self.engine.update_config(cfg.rules.clone(), cfg.notifications.clone());
                    self.cfg = cfg;
                }
            }
        }
    }
}
