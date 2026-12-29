//! Custom-painted widgets: rings, sparklines, meters, pills, switches, nav items.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, RichText, Sense, Shape, Stroke, Vec2};
use std::collections::VecDeque;

use super::theme::Pal;

/// Circular gauge with a rounded arc and centred value.
#[allow(clippy::too_many_arguments)]
pub fn ring(ui: &mut egui::Ui, pal: &Pal, size: f32, fraction: f64, color: Color32, value: &str, sub: &str, sub_color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let center = rect.center();
    let stroke_w = (size * 0.085).clamp(6.0, 12.0);
    let radius = size * 0.5 - stroke_w * 0.5 - 1.0;
    let painter = ui.painter();
    painter.circle_stroke(center, radius, Stroke::new(stroke_w, pal.track));
    let frac = fraction.clamp(0.0, 1.0);
    if frac > 0.001 {
        let steps = ((frac * 96.0).ceil() as usize).max(2);
        let start = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let a = start + frac as f32 * std::f32::consts::TAU * i as f32 / steps as f32;
                center + Vec2::angled(a) * radius
            })
            .collect();
        painter.add(Shape::line(pts.clone(), Stroke::new(stroke_w, color)));
        painter.circle_filled(pts[0], stroke_w * 0.5, color);
        if let Some(last) = pts.last() {
            painter.circle_filled(*last, stroke_w * 0.5, color);
        }
    }
    painter.text(
        center + Vec2::new(0.0, -size * 0.02),
        Align2::CENTER_CENTER,
        value,
        FontId::proportional((size * 0.23).max(13.0)),
        pal.text,
    );
    if !sub.is_empty() {
        painter.text(
            center + Vec2::new(0.0, size * 0.17),
            Align2::CENTER_CENTER,
            sub,
            FontId::proportional((size * 0.11).max(11.0)),
            sub_color,
        );
    }
}

/// Smooth area sparkline for a rolling history. `max` fixes the y-axis top.
pub fn sparkline(ui: &mut egui::Ui, pal: &Pal, data: &VecDeque<f64>, color: Color32, height: f32, max: Option<f64>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, pal.card_alt);
    if data.len() < 2 {
        painter.text(rect.center(), Align2::CENTER_CENTER, "Collecting…", FontId::proportional(11.0), pal.muted);
        return;
    }
    let top = max.unwrap_or_else(|| data.iter().cloned().fold(0.0f64, f64::max)).max(1e-6);
    let n = data.len();
    let inner = rect.shrink2(egui::vec2(4.0, 6.0));
    let pts: Vec<Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = inner.left() + inner.width() * (i as f32 / (n - 1) as f32);
            let y = inner.bottom() - inner.height() * ((*v / top).clamp(0.0, 1.0) as f32);
            Pos2::new(x, y)
        })
        .collect();
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 40);
    let clear = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
    let mut mesh = egui::Mesh::default();
    for p in &pts {
        mesh.colored_vertex(*p, fill);
        mesh.colored_vertex(Pos2::new(p.x, inner.bottom()), clear);
    }
    for i in 0..(n - 1) as u32 {
        let a = i * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::line(pts, Stroke::new(2.0, color)));
}

/// Thin rounded bar; returns nothing, paints inside the allocated row.
pub fn bar(ui: &mut egui::Ui, pal: &Pal, frac: f64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.5, pal.track);
    let f = frac.clamp(0.0, 1.0) as f32;
    if f > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * f).max(3.0));
        painter.rect_filled(fill, 2.5, color);
    }
}

/// Label + value row with a bar underneath and optional detail line.
pub fn meter(ui: &mut egui::Ui, pal: &Pal, label: &str, frac: f64, color: Color32, value: &str, detail: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).monospace().strong());
        });
    });
    bar(ui, pal, frac, color);
    if !detail.is_empty() {
        ui.label(RichText::new(detail).small().color(pal.muted));
    }
    ui.add_space(4.0);
}

/// Tile for at-a-glance numbers. Fixed minimum height so a row of tiles lines up.
pub fn stat_tile(ui: &mut egui::Ui, pal: &Pal, label: &str, value: &str, sub: &str, color: Option<Color32>, frac: Option<f64>) {
    super::theme::entrance(ui, |ui| stat_tile_inner(ui, pal, label, value, sub, color, frac));
}

fn stat_tile_inner(ui: &mut egui::Ui, pal: &Pal, label: &str, value: &str, sub: &str, color: Option<Color32>, frac: Option<f64>) {
    egui::Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(14).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(84.0);
        ui.label(RichText::new(label).small().color(pal.muted));
        let mut rt = RichText::new(value).size(21.0).strong();
        if let Some(c) = color {
            rt = rt.color(c);
        }
        ui.label(rt);
        if let Some(f) = frac {
            bar(ui, pal, f, color.unwrap_or(pal.accent));
        }
        if !sub.is_empty() {
            ui.label(RichText::new(sub).small().color(pal.muted));
        }
    });
}

/// Pill-shaped button (segmented-control style). Returns the response.
pub fn pill(ui: &mut egui::Ui, pal: &Pal, text: &str, selected: bool) -> egui::Response {
    let text_color = if selected { Color32::WHITE } else { pal.text };
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.5), text_color);
    let size = egui::vec2(galley.size().x + 22.0, 27.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if selected {
        pal.accent
    } else if resp.hovered() {
        pal.border
    } else {
        pal.card_alt
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 13.5, fill);
    painter.galley(egui::pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// iOS-style switch. Click toggles `on` and returns the response (check `.changed()`).
pub fn switch(ui: &mut egui::Ui, pal: &Pal, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool(resp.id, *on);
    let track = if *on { pal.accent } else { pal.track };
    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, track);
    let r = 10.0;
    let x = egui::lerp((rect.left() + r + 2.0)..=(rect.right() - r - 2.0), t);
    painter.circle_filled(egui::pos2(x, rect.center().y), r, Color32::WHITE);
    resp
}

/// Small tinted label, e.g. "OK", "Fix", "High".
pub fn pill_label(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.5), color);
    let size = egui::vec2(galley.size().x + 16.0, 21.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34);
    let painter = ui.painter();
    painter.rect_filled(rect, 10.5, bg);
    painter.galley(egui::pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, color);
}

/// Sidebar row. Returns true when clicked.
pub fn nav_item(ui: &mut egui::Ui, pal: &Pal, label: &str, active: bool, badge: usize) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 10.0, pal.accent_soft);
    } else if resp.hovered() {
        painter.rect_filled(rect, 10.0, pal.card_alt);
    }
    let color = if active { pal.accent } else { pal.text };
    painter.text(egui::pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), color);
    if badge > 0 {
        let center = egui::pos2(rect.right() - 16.0, rect.center().y);
        painter.circle_filled(center, 9.0, pal.bad);
        painter.text(center, Align2::CENTER_CENTER, badge.min(99).to_string(), FontId::proportional(11.0), Color32::WHITE);
    }
    resp.clicked()
}

/// Square icon button with hover fill, tooltip and an accessible name. Returns the response.
pub fn icon_button(ui: &mut egui::Ui, pal: &Pal, name: &str, selected: bool, draw: impl FnOnce(&egui::Painter, egui::Rect, Color32)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 10.0, pal.accent_soft);
    } else if resp.hovered() {
        painter.rect_filled(rect, 10.0, pal.card_alt);
    }
    if resp.has_focus() {
        painter.rect_stroke(rect, 10.0, Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside);
    }
    draw(painter, rect.shrink(8.0), if selected { pal.accent } else { pal.text });
    resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Outline bell (notification centre icon).
pub fn paint_bell(p: &egui::Painter, r: egui::Rect, color: Color32) {
    let s = r.width();
    let stroke = Stroke::new((s * 0.085).max(1.4), color);
    let c = egui::pos2(r.center().x, r.top() + s * 0.42);
    let rad = s * 0.27;
    let rim = r.top() + s * 0.76;
    let mut pts: Vec<Pos2> = (0..=16).map(|i| c + Vec2::angled(std::f32::consts::PI * (1.0 + i as f32 / 16.0)) * rad).collect();
    pts.push(egui::pos2(c.x + rad, rim - s * 0.1));
    pts.push(egui::pos2(c.x + rad * 1.42, rim));
    pts.push(egui::pos2(c.x - rad * 1.42, rim));
    pts.push(egui::pos2(c.x - rad, rim - s * 0.1));
    p.add(Shape::closed_line(pts, stroke));
    // Clapper and the small knob on top.
    let clap: Vec<Pos2> = (0..=8).map(|i| egui::pos2(c.x, rim + s * 0.02) + Vec2::angled(std::f32::consts::PI * i as f32 / 8.0) * (s * 0.11)).collect();
    p.add(Shape::line(clap, stroke));
    p.line_segment([egui::pos2(c.x, c.y - rad), egui::pos2(c.x, c.y - rad - s * 0.07)], stroke);
}

/// Outline gear (settings icon): 8 teeth around a hub.
pub fn paint_gear(p: &egui::Painter, r: egui::Rect, color: Color32) {
    let s = r.width();
    let stroke = Stroke::new((s * 0.08).max(1.3), color);
    let c = r.center();
    let (outer, inner) = (s * 0.46, s * 0.34);
    let tooth = std::f32::consts::TAU / 8.0;
    let mut pts = Vec::with_capacity(32);
    for i in 0..8 {
        let a = i as f32 * tooth;
        for (da, rad) in [(-0.30, inner), (-0.17, outer), (0.17, outer), (0.30, inner)] {
            pts.push(c + Vec2::angled(a + da * tooth * 1.4) * rad);
        }
    }
    p.add(Shape::closed_line(pts, stroke));
    p.circle_stroke(c, s * 0.14, stroke);
}

/// Red count badge at the top-right corner of an icon button (like the Windows notification bell).
pub fn badge(p: &egui::Painter, pal: &Pal, button: egui::Rect, count: usize) {
    if count == 0 {
        return;
    }
    let text = if count > 99 { "99+".to_string() } else { count.to_string() };
    let galley = p.layout_no_wrap(text, FontId::proportional(10.5), Color32::WHITE);
    let w = (galley.size().x + 8.0).max(17.0);
    let rect = egui::Rect::from_center_size(egui::pos2(button.right() - 7.0, button.top() + 8.0), egui::vec2(w, 17.0));
    p.rect_filled(rect.expand(1.5), 10.0, pal.sidebar); // ring separating badge from the icon
    p.rect_filled(rect, 8.5, pal.bad);
    p.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
}

pub fn divider(ui: &mut egui::Ui, pal: &Pal) {
    ui.add_space(3.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, pal.border);
    ui.add_space(3.0);
}
