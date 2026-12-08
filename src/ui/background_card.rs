//! Settings card for choosing the canvas background (Static gradient / Animated blur).

use crate::app::ManagerApp;
use crate::config::BackgroundStyle;
use crate::ui::{animated_bg, colorpick, fonts, theme};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind,
};

/// Eight tint swatches for the animated flares.
pub const FLARE_SWATCHES: &[(&str, [u8; 3])] = &[
    ("Cobalt Ocean", [14, 132, 245]),
    ("Glacial Cyan", [56, 189, 248]),
    ("Arctic Indigo", [79, 70, 229]),
    ("Electric Violet", [139, 92, 246]),
    ("Magenta Neon", [217, 70, 239]),
    ("Crimson Rose", [244, 63, 94]),
    ("Emerald Aurora", [16, 185, 129]),
    ("Solar Amber", [245, 158, 11]),
];

/// Renders the card; returns `true` when the draft theme settings changed.
pub fn render(ui: &mut egui::Ui, mgr: &mut ManagerApp) -> bool {
    let mut changed = false;
    ui.label(theme::section_heading("Canvas Background"));
    ui.add_space(theme::SPACE_SM);

    theme::settings_card(ui, |ui| {
        let avail = ui.available_width();
        let stack = avail < 380.0;
        let card_w = if stack {
            avail
        } else {
            ((avail - theme::SPACE_MD) / 2.0).max(140.0)
        };
        let current = mgr.settings_form.theme.background_style;
        let mut picked = None;
        let mut draw = |ui: &mut egui::Ui| {
            for (style, title) in [
                (BackgroundStyle::Static, "Static Gradient"),
                (BackgroundStyle::Animated, "Animated Blur"),
            ] {
                if style_card(ui, style, title, current == style, card_w, mgr) {
                    picked = Some(style);
                }
                if stack {
                    ui.add_space(theme::SPACE_SM);
                }
            }
        };
        if stack {
            ui.vertical(draw);
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_MD;
                draw(ui);
            });
        }
        if let Some(style) = picked {
            if style != current {
                mgr.settings_form.theme.background_style = style;
                changed = true;
            }
        }

        if mgr.settings_form.theme.background_style == BackgroundStyle::Animated {
            ui.add_space(theme::SPACE_SM);
            theme::divider(ui);
            theme::setting_row(
                ui,
                "Flare color",
                Some("Tint of the moving light flares blended into the theme background."),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if colorpick::swatch_button(
                            ui,
                            "animated_bg_picker",
                            &mut mgr.settings_form.theme.animated_bg_color,
                        ) {
                            changed = true;
                        }
                        ui.label(
                            RichText::new(colorpick::to_hex(colorpick::rgb_to_color(
                                mgr.settings_form.theme.animated_bg_color,
                            )))
                            .font(fonts::mono(12.0))
                            .color(theme::text_secondary()),
                        );
                    });
                },
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for &(name, rgb) in FLARE_SWATCHES {
                    let selected = mgr.settings_form.theme.animated_bg_color == rgb;
                    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    let resp = resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(name);
                    ui.painter()
                        .circle_filled(rect.center(), 10.0, colorpick::rgb_to_color(rgb));
                    if selected {
                        ui.painter().circle_stroke(
                            rect.center(),
                            12.5,
                            Stroke::new(2.0_f32, theme::text_primary()),
                        );
                    }
                    if resp.clicked() {
                        mgr.settings_form.theme.animated_bg_color = rgb;
                        changed = true;
                    }
                }
                if theme::pill_action(ui, None, "Match Accent", theme::ButtonTone::Secondary, 26.0)
                    .clicked()
                {
                    mgr.settings_form.theme.animated_bg_color = mgr.settings_form.theme.accent_rgb;
                    changed = true;
                }
            });
        }
    });
    changed
}

fn style_card(
    ui: &mut egui::Ui,
    style: BackgroundStyle,
    title: &str,
    selected: bool,
    width: f32,
    mgr: &ManagerApp,
) -> bool {
    let p = theme::current();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 96.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = CornerRadius::same(p.radius_md);
    ui.painter().rect_filled(
        rect,
        r,
        if selected {
            p.accent_soft
        } else {
            p.surface_raised
        },
    );

    let thumb = Rect::from_min_max(
        rect.min + vec2(8.0, 8.0),
        pos2(rect.right() - 8.0, rect.bottom() - 28.0),
    );
    let tp = ui.painter_at(thumb);
    let tr = CornerRadius::same(p.radius_sm);
    tp.rect_filled(thumb, tr, p.bg);
    match style {
        BackgroundStyle::Static => {
            let mut mesh = egui::Mesh::default();
            let y1 = thumb.top() + thumb.height() * 0.7;
            let top = theme::with_alpha(p.accent, 60);
            mesh.colored_vertex(thumb.left_top(), top);
            mesh.colored_vertex(thumb.right_top(), top);
            mesh.colored_vertex(pos2(thumb.right(), y1), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(thumb.left(), y1), Color32::TRANSPARENT);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            tp.add(egui::Shape::mesh(mesh));
        }
        BackgroundStyle::Animated => {
            let tint = colorpick::rgb_to_color(mgr.settings_form.theme.animated_bg_color);
            animated_bg::paint_animated_preview(ui.ctx(), &tp, thumb, p.bg, tint, !p.light);
        }
    }

    ui.painter().text(
        pos2(rect.left() + 10.0, rect.bottom() - 14.0),
        Align2::LEFT_CENTER,
        title,
        fonts::medium(12.5),
        p.text_primary,
    );
    ui.painter().rect_stroke(
        rect,
        r,
        if selected {
            Stroke::new(1.5_f32, p.accent)
        } else {
            Stroke::new(1.0_f32, p.border)
        },
        StrokeKind::Inside,
    );
    resp.clicked()
}
