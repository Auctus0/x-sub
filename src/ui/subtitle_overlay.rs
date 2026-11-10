use crate::config::AppConfig;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, ViewportCommand};

pub struct SubtitleOverlay;

impl SubtitleOverlay {
    pub fn render(
        ui: &mut Ui,
        ctx: &egui::Context,
        config: &mut AppConfig,
        current_subtitle: &str,
    ) {
        let mut should_save = false;

        // Secili ROI alani degistiginde overlay penceresini de ayni alan uzerinde tut
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            if (r.min.x - config.overlay.window_x).abs() > 2.0
                || (r.min.y - config.overlay.window_y).abs() > 2.0
            {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                    config.overlay.window_x,
                    config.overlay.window_y,
                )));
            }
            if (r.width() - config.overlay.window_w).abs() > 2.0
                || (r.height() - config.overlay.window_h).abs() > 2.0
            {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(
                    config.overlay.window_w,
                    config.overlay.window_h,
                )));
            }
        }

        // Fare tekerlegi ile yazi boyutunu hizlica buyutup kucultme
        let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            config.overlay.font_size =
                (config.overlay.font_size + scroll_y * 0.1).clamp(12.0, 64.0);
            should_save = true;
        }

        // Eger altyazi bos ise ekranda hicbir sey cizme (%100 saydam/gorunmez)
        if current_subtitle.trim().is_empty() {
            if should_save {
                let _ = config.save();
            }
            return;
        }

        let bg_alpha = (config.overlay.bg_opacity.clamp(0.0, 1.0) * 255.0) as u8;
        let bg_color = Color32::from_rgba_unmultiplied(
            config.overlay.bg_color_rgb[0],
            config.overlay.bg_color_rgb[1],
            config.overlay.bg_color_rgb[2],
            bg_alpha,
        );

        let text_color = Color32::from_rgb(
            config.overlay.text_color_rgb[0],
            config.overlay.text_color_rgb[1],
            config.overlay.text_color_rgb[2],
        );

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
            .show_inside(ui, |ui| {
                let full_rect = ui.max_rect();
                let area_rect = full_rect.shrink2(egui::vec2(10.0, 6.0));

                let font_id = egui::FontId::new(
                    config.overlay.font_size.round(),
                    egui::FontFamily::Name("subtitle_bold".into()),
                );
                let max_width = area_rect.width().max(120.0);

                let galley = ui.painter().layout(
                    current_subtitle.to_string(),
                    font_id,
                    Color32::WHITE,
                    max_width,
                );
                let text_size = galley.size();

                let free_w = (area_rect.width() - text_size.x).max(0.0);
                let free_h = (area_rect.height() - text_size.y).max(0.0);

                let align_x = config.overlay.text_align_x.clamp(0.0, 1.0);
                let align_y = config.overlay.text_align_y.clamp(0.0, 1.0);

                let pos = egui::pos2(
                    (area_rect.min.x + free_w * align_x).round(),
                    (area_rect.min.y + free_h * align_y).round(),
                );
                let text_rect = Rect::from_min_size(pos, text_size);
                let hit_rect = text_rect.expand2(egui::vec2(14.0, 8.0));

                // Metni secili alan icinde fareyle istedigimiz yere surukleyip konumlandirma
                let drag_resp = ui.interact(
                    hit_rect,
                    egui::Id::new("subtitle_text_pos_drag"),
                    Sense::click_and_drag(),
                );

                if drag_resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }

                if drag_resp.dragged() {
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    let delta = drag_resp.drag_delta();
                    if delta.x.abs() > 0.0 || delta.y.abs() > 0.0 {
                        let new_rel_x = (pos.x - area_rect.min.x + delta.x).clamp(0.0, free_w);
                        let new_rel_y = (pos.y - area_rect.min.y + delta.y).clamp(0.0, free_h);
                        config.overlay.text_align_x = if free_w > 1.0 {
                            (new_rel_x / free_w).clamp(0.0, 1.0)
                        } else {
                            0.5
                        };
                        config.overlay.text_align_y = if free_h > 1.0 {
                            (new_rel_y / free_h).clamp(0.0, 1.0)
                        } else {
                            0.5
                        };
                        should_save = true;
                    }
                }

                if drag_resp.drag_stopped() {
                    should_save = true;
                }

                let painter = ui.painter();

                // Sadece metni fareyle suruklerken secili alanin sinirlarini ince bir kilavuz cizgiyle goster
                if drag_resp.dragged() {
                    painter.rect_stroke(
                        full_rect.shrink(1.0),
                        CornerRadius::same(4),
                        Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(0, 152, 255, 160)),
                        StrokeKind::Inside,
                    );
                }

                // Arka plan opakligi > 0 ise metnin konumlandirildigi yerde arka plan kutusu ciz
                if bg_alpha > 0 {
                    if bg_alpha < 50 {
                        for row in &galley.rows {
                            if row.rect.width() > 1.0 {
                                let row_screen_rect = row
                                    .rect
                                    .translate(pos.to_vec2())
                                    .expand2(egui::vec2(10.0, 3.0));
                                painter.rect_filled(
                                    row_screen_rect,
                                    CornerRadius::same(5),
                                    Color32::from_black_alpha(bg_alpha * 3),
                                );
                            }
                        }
                    } else {
                        painter.rect_filled(
                            text_rect.expand2(egui::vec2(12.0, 6.0)),
                            CornerRadius::same(6),
                            bg_color,
                        );
                    }
                }

                // 1. Tek katmanli net alt golge (ust uste binip fontu kalinlastirmaz / bozmaz)
                painter.galley(
                    pos + egui::vec2(1.0, 1.0),
                    galley.clone(),
                    Color32::from_rgba_premultiplied(0, 0, 0, 255),
                );

                // 2. Ustte ana parlak metin (tek gecis, puruzsuz anti-aliasing)
                painter.galley(pos, galley, text_color);
            });

        if should_save {
            let _ = config.save();
        }
    }
}
