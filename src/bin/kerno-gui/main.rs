//! `kerno-gui`: the desktop window version. Same data as the terminal `kerno`.
//!
//! Layout: sidebar navigation, a top bar with the notification bell and settings
//! gear, and cards per page. Custom-painted rings and sparklines, a notification
//! centre, and a settings page that saves to `%APPDATA%\Kerno\config.json`.

#![windows_subsystem = "windows"] // no console window behind the app

mod pages;
mod theme;
mod widgets;

use eframe::egui::{self, emath::TSTransform, Color32, RichText};
use kerno::cleanup::{self, Cleaned, Usage};
use kerno::config::{Config, Density, ThemeMode};
use kerno::*;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Samples kept for sparklines (1 per reading, so ~90s at the default 1s refresh).
const HIST: usize = 90;
/// The Kerno mark, 128x128 straight RGBA (made by assets/make_icon.ps1).
const LOGO_RGBA: &[u8] = include_bytes!("../../../assets/kerno-128.rgba");
/// Whole-window open animation, Apple-style: a quick fade and settle from 97% scale.
const OPEN_SECS: f32 = 0.38;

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
    /// Memory each app used when Kerno first saw it, for spotting steady growth (leaks).
    first_mem: HashMap<String, u64>,
}

/// An app counts as growing once it has added this much since Kerno first saw it…
const LEAK_GROWTH: u64 = 1 << 30;
/// …and at least doubled.
const LEAK_FACTOR: u64 = 2;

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
            first_mem: HashMap::new(),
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
        for a in &l.apps {
            self.first_mem.entry(a.name.clone()).or_insert(a.mem);
        }
    }

    /// Apps whose memory keeps climbing: (name, bytes gained since first seen), biggest first.
    pub fn growing_apps(&self, l: &Live) -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> = l
            .apps
            .iter()
            .filter_map(|a| {
                let first = *self.first_mem.get(&a.name)?;
                (a.mem >= first + LEAK_GROWTH && a.mem >= first * LEAK_FACTOR).then(|| (a.name.clone(), a.mem - first))
            })
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v
    }
}

fn push_cap(q: &mut VecDeque<f64>, v: f64) {
    q.push_back(v);
    while q.len() > HIST {
        q.pop_front();
    }
}

// ---------------------------------------------------------------- Cleanup jobs

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CleanJob {
    Temp,
    RecycleBin,
    RobloxLogs,
}

impl CleanJob {
    pub fn title(self) -> &'static str {
        match self {
            CleanJob::Temp => "Clean temporary files?",
            CleanJob::RecycleBin => "Empty the Recycle Bin?",
            CleanJob::RobloxLogs => "Clear Roblox logs?",
        }
    }
}

/// Sizes found by the last scan, plus the state of any running job.
#[derive(Default)]
pub struct CleanState {
    pub temp: Option<Usage>,
    pub bin: Option<Usage>,
    pub roblox_logs: Option<Usage>,
    pub busy: Option<CleanJob>,
    pub last: Option<(CleanJob, String)>,
}

/// Runs scans and cleanups off the UI thread. `confirm` holds the job awaiting the user's OK.
pub struct Clean {
    pub state: Arc<Mutex<CleanState>>,
    pub confirm: Option<CleanJob>,
    ctx: egui::Context,
    scanned: bool,
}

impl Clean {
    /// Measures temp, Recycle Bin and Roblox logs once per session (call when a page needs it).
    pub fn ensure_scanned(&mut self) {
        if !self.scanned {
            self.scanned = true;
            self.spawn_scan();
        }
    }

    fn spawn_scan(&self) {
        let (s, ctx) = (self.state.clone(), self.ctx.clone());
        thread::spawn(move || {
            // Each result shows as soon as it's ready; the temp folder is the slow one.
            let bin = cleanup::recycle_bin();
            s.lock().unwrap().bin = bin;
            let logs = cleanup::roblox_logs_dir().map(|d| cleanup::usage(&d));
            s.lock().unwrap().roblox_logs = logs;
            ctx.request_repaint();
            let temp = cleanup::usage(&cleanup::temp_dir());
            s.lock().unwrap().temp = Some(temp);
            ctx.request_repaint();
        });
    }

    /// Starts a confirmed job, then rescans so the sizes update.
    fn run(&self, job: CleanJob) {
        let (s, ctx) = (self.state.clone(), self.ctx.clone());
        s.lock().unwrap().busy = Some(job);
        let rescan = Clean { state: s.clone(), confirm: None, ctx: ctx.clone(), scanned: true };
        thread::spawn(move || {
            let msg = match job {
                CleanJob::Temp => cleaned_msg(cleanup::clean_dir(&cleanup::temp_dir(), cleanup::MIN_AGE)),
                CleanJob::RobloxLogs => match cleanup::roblox_logs_dir() {
                    Some(d) => cleaned_msg(cleanup::clean_dir(&d, cleanup::MIN_AGE)),
                    None => "Roblox logs folder not found".into(),
                },
                CleanJob::RecycleBin => {
                    let before = cleanup::recycle_bin().unwrap_or_default();
                    if cleanup::empty_recycle_bin() {
                        format!("Emptied · freed {}", fmt_size(before.bytes))
                    } else {
                        "Couldn't empty the Recycle Bin".into()
                    }
                }
            };
            {
                let mut g = s.lock().unwrap();
                g.busy = None;
                g.last = Some((job, msg));
            }
            rescan.spawn_scan();
            ctx.request_repaint();
        });
    }
}

fn cleaned_msg(c: Cleaned) -> String {
    let mut m = format!("Freed {} · {} file(s) removed", fmt_size(c.freed), c.removed);
    if c.skipped > 0 {
        m.push_str(&format!(" · {} in use, skipped", c.skipped));
    }
    if c.kept > 0 {
        m.push_str(&format!(" · {} recent, kept", c.kept));
    }
    m
}

pub fn fmt_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

// ---------------------------------------------------------------- App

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
    clean: Clean,
    logo: egui::TextureHandle,
    motion: bool,
    opened: Instant,
    page_shown: (Page, Instant),
}

fn main() -> eframe::Result {
    let cfg = Config::load();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let refresh = Arc::new(AtomicU64::new(cfg.behavior.refresh_secs));
    let engine = AlertEngine::new(cfg.rules.clone(), cfg.notifications.clone());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kerno")
            .with_icon(egui::IconData { rgba: LOGO_RGBA.to_vec(), width: 128, height: 128 })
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

            let logo = cc.egui_ctx.load_texture(
                "kerno-logo",
                egui::ColorImage::from_rgba_unmultiplied([128, 128], LOGO_RGBA),
                egui::TextureOptions::LINEAR,
            );
            let page = Page::from_env();
            let now = Instant::now();
            Ok(Box::new(Gui {
                shared: shared_t,
                refresh: refresh_t,
                cfg,
                page,
                by_cpu: false,
                engine,
                startup_done: false,
                history: History::new(),
                last_seq: 0,
                clean: Clean { state: Arc::default(), confirm: None, ctx: cc.egui_ctx.clone(), scanned: false },
                logo,
                motion: theme::motion_allowed(),
                opened: now,
                page_shown: (page, now),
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

        // Replay the card entrance whenever the page changes.
        if self.page_shown.0 != self.page {
            self.page_shown = (self.page, Instant::now());
        }
        theme::anim_frame(self.page_shown.1.elapsed().as_secs_f32(), self.motion);

        let open = if self.motion { theme::ease_out(self.opened.elapsed().as_secs_f32() / OPEN_SECS) } else { 1.0 };
        if open < 1.0 {
            let center = ctx.content_rect().center().to_vec2();
            let scale = 0.97 + 0.03 * open;
            ui.with_visual_transform(TSTransform::new(center * (1.0 - scale), scale), |ui| {
                ui.multiply_opacity(open);
                self.frame_contents(ui, &pal);
            });
        } else {
            self.frame_contents(ui, &pal);
        }

        self.confirm_dialog(&ctx, &pal);
        if open < 1.0 || theme::animating() {
            ctx.request_repaint();
        }
    }
}

impl Gui {
    fn frame_contents(&mut self, ui: &mut egui::Ui, pal: &theme::Pal) {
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
            .show(ui, |ui| self.sidebar(ui, pal));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ui, |ui| {
            if !self.cfg.appearance.solid_background {
                paint_background(ui, pal);
            }
            let m: i8 = if compact { 14 } else { 26 };
            egui::Frame::new()
                .inner_margin(egui::Margin { left: m, right: m, top: 0, bottom: 0 })
                .show(ui, |ui| {
                    self.top_bar(ui, pal);
                    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        self.content(ui, pal, &shared);
                        ui.add_space(24.0);
                    });
                });
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, pal: &theme::Pal) {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(30.0, 30.0)));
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
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).small().color(pal.muted));
        });
    }

    /// Fixed bar above the scrolling page: notification bell (with badge + dropdown) and settings gear.
    fn top_bar(&mut self, ui: &mut egui::Ui, pal: &theme::Pal) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, pal, "Settings", self.page == Page::Settings, widgets::paint_gear).clicked() {
                    self.page = Page::Settings;
                }
                ui.add_space(2.0);
                let unread = self.engine.unread_count();
                let name = if unread == 0 { "Notifications".to_string() } else { format!("Notifications, {unread} unread") };
                let bell = widgets::icon_button(ui, pal, &name, self.page == Page::Notifications, widgets::paint_bell);
                widgets::badge(ui.painter(), pal, bell.rect, unread);
                self.bell_popup(&bell, pal);
            });
        });
        ui.add_space(2.0);
    }

    fn bell_popup(&mut self, bell: &egui::Response, pal: &theme::Pal) {
        let frame = egui::Frame::new()
            .fill(pal.card)
            .stroke(egui::Stroke::new(1.0, pal.border))
            .corner_radius(14)
            .inner_margin(egui::Margin::same(14))
            .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(70) });
        let mut go_all = false;
        let mut clear = false;
        egui::Popup::from_toggle_button_response(bell)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_END)
            .frame(frame)
            .width(340.0)
            .show(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Notifications").strong().size(15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.engine.active().is_empty() && widgets::pill(ui, pal, "Clear all", false).clicked() {
                            clear = true;
                        }
                    });
                });
                ui.add_space(4.0);
                if self.engine.active().is_empty() {
                    ui.label(RichText::new("You're all caught up").strong().color(pal.ok));
                    ui.label(RichText::new("New alerts show up here.").small().color(pal.muted));
                }
                for n in self.engine.active().iter().take(6) {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(egui::vec2(9.0, 18.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, pages::level_color(pal, n.level));
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(RichText::new(&n.title).strong()).wrap());
                            ui.label(RichText::new(n.category.label()).small().color(pal.muted));
                        });
                    });
                    ui.add_space(2.0);
                }
                ui.add_space(4.0);
                if widgets::pill(ui, pal, "See all notifications", false).clicked() {
                    go_all = true;
                }
            });
        if clear {
            self.engine.clear_all();
        }
        if go_all {
            self.page = Page::Notifications;
            egui::Popup::close_all(&bell.ctx);
        }
    }

    /// Asks before any cleanup. Recycle Bin wording says plainly that it can't be undone.
    fn confirm_dialog(&mut self, ctx: &egui::Context, pal: &theme::Pal) {
        let Some(job) = self.clean.confirm else { return };
        let (temp, bin, logs) = {
            let g = self.clean.state.lock().unwrap();
            (g.temp.unwrap_or_default(), g.bin.unwrap_or_default(), g.roblox_logs.unwrap_or_default())
        };
        let body = match job {
            CleanJob::Temp => format!(
                "Deletes up to {} in {} file(s) from your temporary folder. Files changed in the last 24 hours and anything in use are skipped. Deleted files don't go to the Recycle Bin.",
                fmt_size(temp.bytes),
                temp.files
            ),
            CleanJob::RecycleBin => format!("Permanently deletes {} item(s), {}. This can't be undone.", bin.files, fmt_size(bin.bytes)),
            CleanJob::RobloxLogs => format!(
                "Deletes Roblox log files older than 24 hours ({} total now). Logs only help when reporting a crash to Roblox.",
                fmt_size(logs.bytes)
            ),
        };
        let mut decision: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::unique("kerno-clean-confirm"))
            .frame(egui::Frame::new().fill(pal.card).corner_radius(16).inner_margin(egui::Margin::same(20)))
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(RichText::new(job.title()).strong().size(17.0));
                ui.add_space(6.0);
                ui.label(RichText::new(body).color(pal.muted));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let verb = if job == CleanJob::RecycleBin { "Empty" } else { "Delete" };
                        if widgets::pill(ui, pal, verb, true).clicked() {
                            decision = Some(true);
                        }
                        if widgets::pill(ui, pal, "Cancel", false).clicked() {
                            decision = Some(false);
                        }
                    });
                });
            });
        if modal.should_close() && decision.is_none() {
            decision = Some(false); // Esc or click outside = cancel
        }
        if let Some(yes) = decision {
            self.clean.confirm = None;
            if yes {
                self.clean.run(job);
            }
        }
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
            Page::Overview => pages::overview(ui, pal, &self.cfg, &mut self.engine, st, live, &mut self.page),
            Page::Battery => pages::battery(ui, pal, &self.cfg, st, live, &self.history),
            Page::Performance => pages::performance(ui, pal, &self.cfg, st, live, &self.history, &mut self.by_cpu),
            Page::Security => pages::security(ui, pal, &self.cfg, st),
            Page::Network => pages::network(ui, pal, &self.cfg, live, &self.history),
            Page::Storage => pages::storage(ui, pal, &self.cfg, live, &mut self.clean),
            Page::Gaming => pages::gaming(ui, pal, &self.cfg, st, live, &mut self.clean),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(fmt_size(512), "0 KB");
        assert_eq!(fmt_size(300 * 1024 * 1024), "300 MB");
        assert_eq!(fmt_size(6_800_000_000), "6.3 GB");
    }

    #[test]
    fn cleaned_message_mentions_only_what_happened() {
        let m = cleaned_msg(Cleaned { freed: 2 << 30, removed: 10, skipped: 0, kept: 3 });
        assert_eq!(m, "Freed 2.0 GB · 10 file(s) removed · 3 recent, kept");
    }
}
