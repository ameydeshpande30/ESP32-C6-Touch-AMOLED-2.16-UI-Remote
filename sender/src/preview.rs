use super::{Align, Motion, Repeat, Widget, parse_document};
use anyhow::Result;
use eframe::egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use std::time::Duration;

fn rgb(hex: &str) -> Color32 {
    let value = u32::from_str_radix(&hex[1..], 16).expect("validated RGB");
    let [_, r, g, b] = value.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

fn pulse(m: &Motion, seconds: f64) -> Option<f32> {
    let cycles = seconds * 1000.0 / f64::from(m.duration_ms);
    if matches!(m.repeat, Repeat::Finite(n) if cycles >= f64::from(n)) {
        return None;
    }
    Some(1.0 - (2.0 * cycles.fract() as f32 - 1.0).abs())
}

pub fn draw(ui: &mut Ui, json: &[u8], seconds: f64) -> Result<()> {
    let screen = parse_document(json)?;
    let side = ui.available_width().min(480.0);
    let (area, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter_at(area);
    let scale = side / 480.0;
    let bounds = |x, y, w, h| {
        Rect::from_min_size(
            area.min + vec2(f32::from(x), f32::from(y)) * scale,
            vec2(f32::from(w), f32::from(h)) * scale,
        )
    };
    let top = rgb(&screen.background);
    if let Some(end) = screen.background_end {
        let bottom = rgb(&end);
        let mut mesh = eframe::egui::Mesh::default();
        for (point, color) in [
            (area.left_top(), top),
            (area.right_top(), top),
            (area.right_bottom(), bottom),
            (area.left_bottom(), bottom),
        ] {
            mesh.colored_vertex(point, color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
    } else {
        painter.rect_filled(area, 0, top);
    }
    for widget in screen.widgets {
        match widget {
            Widget::Text {
                x,
                y,
                width,
                height,
                align,
                text,
                font_size,
                color,
            } => {
                let rect = bounds(x, y, width, height);
                let (anchor, x) = match align {
                    Align::Left => (Align2::LEFT_TOP, rect.left()),
                    Align::Right => (Align2::RIGHT_TOP, rect.right()),
                    Align::Center => (Align2::CENTER_TOP, rect.center().x),
                };
                painter.with_clip_rect(rect).text(
                    pos2(x, rect.top()),
                    anchor,
                    text,
                    FontId::proportional(f32::from(font_size) * scale),
                    rgb(&color),
                );
            }
            Widget::Progress {
                x,
                y,
                width,
                height,
                color,
                track,
                value,
            } => {
                let mut rect = bounds(x, y, width, height);
                painter.rect_filled(rect, 0, rgb(&track));
                rect.set_width(rect.width() * f32::from(value) / 100.0);
                painter.rect_filled(rect, 0, rgb(&color));
            }
            Widget::Rect {
                x,
                y,
                width,
                height,
                radius,
                color,
                motion,
            } => {
                let mut fill = rgb(&color);
                if let Some(m) = motion
                    && let Some(t) = pulse(&m, seconds)
                {
                    fill = match m.color_end {
                        Some(end) => fill.lerp_to_gamma(rgb(&end), t),
                        None => fill.gamma_multiply(1.0 - 0.3 * t),
                    };
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                }
                painter.rect_filled(bounds(x, y, width, height), f32::from(radius) * scale, fill);
            }
        }
    }
    Ok(())
}

#[test]
fn color_pulse_returns_and_finite_pulse_stops() {
    let mut m: Motion = serde_json::from_str(r##"{"preset":"pulse","duration_ms":1800,"repeat":"until_replaced","color_end":"#2349C4"}"##).unwrap();
    assert_eq!(pulse(&m, 0.9), Some(1.0));
    assert_eq!(pulse(&m, 1.8), Some(0.0));
    m.repeat = Repeat::Finite(1);
    assert_eq!(pulse(&m, 1.8), None);
}
