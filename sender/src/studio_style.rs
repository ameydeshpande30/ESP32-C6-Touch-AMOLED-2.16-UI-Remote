use eframe::egui::{self, Color32, FontId, Frame, RichText, Stroke, TextStyle, Ui, vec2};

pub(super) const INK: Color32 = Color32::from_rgb(24, 42, 44);
pub(super) const ACCENT: Color32 = Color32::from_rgb(0, 104, 94);
const IVORY: Color32 = Color32::from_rgb(247, 247, 242);
const MINT: Color32 = Color32::from_rgb(215, 242, 233);
const RULE: Color32 = Color32::from_rgb(213, 223, 219);

pub(super) fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = vec2(8., 7.);
        style.spacing.button_padding = vec2(10., 6.);
        style.spacing.interact_size.y = 32.;
        for (kind, size) in [
            (TextStyle::Heading, 21.),
            (TextStyle::Body, 14.),
            (TextStyle::Button, 14.),
            (TextStyle::Small, 12.),
        ] {
            style.text_styles.insert(kind, FontId::proportional(size));
        }
        let v = &mut style.visuals;
        v.panel_fill = IVORY;
        v.window_fill = Color32::WHITE;
        v.extreme_bg_color = Color32::WHITE;
        v.weak_text_color = Some(Color32::from_rgb(79, 100, 99));
        v.error_fg_color = Color32::from_rgb(168, 49, 38);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = MINT;
        v.selection.stroke = Stroke::new(2., ACCENT);
        let w = &mut v.widgets;
        w.noninteractive.fg_stroke.color = INK;
        w.noninteractive.bg_stroke = Stroke::new(1., RULE);
        for widget in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            widget.corner_radius = 7.into();
            widget.fg_stroke.color = INK;
            widget.weak_bg_fill = MINT;
            widget.bg_fill = MINT;
            widget.bg_stroke = Stroke::new(2., ACCENT);
        }
        w.inactive.weak_bg_fill = Color32::WHITE;
        w.inactive.bg_fill = IVORY;
        w.inactive.bg_stroke = Stroke::new(1., Color32::from_rgb(137, 157, 154));
    });
}

pub(super) fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    let response = ui.add(
        egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .min_size(vec2(158., 38.)),
    );
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(
            response.rect.expand(3.),
            10,
            (2., INK),
            egui::StrokeKind::Inside,
        );
    }
    response
}

pub(super) fn brand(ui: &mut Ui) {
    let (tile, _) = ui.allocate_exact_size(vec2(32., 32.), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(tile, 9, INK);
    for (offset, size, fill) in [
        (vec2(-4., -4.), 10., MINT),
        (vec2(5., -5.), 7., Color32::WHITE),
        (vec2(-5., 5.), 7., Color32::WHITE),
        (vec2(5., 5.), 7., Color32::from_rgb(70, 209, 174)),
    ] {
        let rect = egui::Rect::from_center_size(tile.center() + offset, vec2(size, size));
        p.rect_filled(rect, 2, fill);
    }
    ui.heading(RichText::new("C6 Studio").strong());
}

pub(super) fn card() -> Frame {
    Frame::new()
        .fill(Color32::WHITE)
        .stroke((1., RULE))
        .corner_radius(16)
        .inner_margin(16)
}

pub(super) fn chip(ui: &mut Ui, label: &str) {
    Frame::new()
        .fill(MINT)
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(13.).color(ACCENT));
        });
}

pub(super) fn device<R>(
    ui: &mut Ui,
    width: f32,
    focused: bool,
    screen: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let edge = if focused { ACCENT } else { RULE };
    Frame::new()
        .fill(INK)
        .stroke((2., edge))
        .corner_radius(14)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(width);
            screen(ui)
        })
}
