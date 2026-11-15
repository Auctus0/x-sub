use crate::config::AppConfig;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, ViewportCommand};

pub struct SubtitleOverlay;

impl SubtitleOverlay {
    fn layout_fitted_galley(
        ui: &Ui,
        text: &str,
        base_font_size: f32,
        max_width: f32,
        max_height: f32,
        align_x: f32,
    ) -> std::sync::Arc<egui::Galley> {
        let halign = if align_x < 0.35 {
            egui::Align::Min
        } else if align_x > 0.65 {
            egui::Align::Max
        } else {
            egui::Align::Center
        };

        let mut size = base_font_size;
        let can_shrink = max_height >= 24.0;
        loop {
            let mut job = egui::text::LayoutJob::single_section(
                text.to_string(),
                egui::TextFormat {
                    font_id: egui::FontId::new(
                        size,
                        egui::FontFamily::Name("subtitle_bold".into()),
                    ),
                    color: Color32::WHITE,
                    ..Default::default()
                },
            );
            job.halign = halign;
            job.wrap.max_width = max_width;

            let galley = ui.painter().layout_job(job);
            if !can_shrink || galley.size().y <= max_height || size <= 11.0 {
                return galley;
            }
            size = (size - 1.0).max(11.0);
        }
    }

    pub fn render(
        ui: &mut Ui,
        ctx: &egui::Context,
        config: &mut AppConfig,
        current_subtitle: &str,
    ) {
        let mut should_save = false;

        // Secili ROI alani degistiginde overlay penceresini de ayni alan uzerinde tut
        let outer_rect = ctx.input(|i| i.viewport().outer_rect);
        let inner_rect = ctx.input(|i| i.viewport().inner_rect);
        if let Some(r) = outer_rect {
            if (r.min.x - config.overlay.window_x).abs() > 2.0
                || (r.min.y - config.overlay.window_y).abs() > 2.0
            {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                    config.overlay.window_x,
                    config.overlay.window_y,
                )));
            }
        }
        if let Some(ir) = inner_rect {
            if (ir.width() - config.overlay.window_w).abs() > 2.0
                || (ir.height() - config.overlay.window_h).abs() > 2.0
            {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(
                    config.overlay.window_w,
                    config.overlay.window_h,
                )));
            }
        }

        // Fare tekerlegi ile yazi boyutunu hizlica buyutup kucultme (yalnizca kilit acikken)
        if !config.overlay.is_locked {
            let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.1 {
                let base = if config.overlay.font_size.is_finite() {
                    config.overlay.font_size
                } else {
                    24.0
                };
                config.overlay.font_size = (base + scroll_y * 0.1).clamp(14.0, 48.0);
                should_save = true;
            }
        }

        // Eger altyazi bos ve katman kilitliyse ekranda hicbir sey cizme (%100 saydam/gorunmez).
        // Kilit aciksa kullanicinin alani gorebilmesi ve surukleyebilmesi icin ornek metin goster.
        let is_preview = current_subtitle.trim().is_empty();
        if is_preview && config.overlay.is_locked {
            if should_save {
                let _ = config.save();
            }
            return;
        }
        let display_text = if is_preview {
            "Örnek Altyazı Konumu (Sürükleyin / Tekerlekle Boyutlandırın)"
        } else {
            current_subtitle
        };

        let bg_alpha = (config.overlay.bg_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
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

                let font_size = if config.overlay.font_size.is_finite() {
                    config.overlay.font_size.clamp(14.0, 48.0).round()
                } else {
                    24.0
                };
                let align_x = config.overlay.text_align_x.clamp(0.0, 1.0);
                let align_y = config.overlay.text_align_y.clamp(0.0, 1.0);
                let max_width = area_rect.width().max(40.0);

                let galley = Self::layout_fitted_galley(
                    ui,
                    display_text,
                    font_size,
                    max_width,
                    area_rect.height(),
                    align_x,
                );
                let text_size = galley.size();

                let free_w = (area_rect.width() - text_size.x).max(0.0);
                let free_h = (area_rect.height() - text_size.y).max(0.0);

                let pos = egui::pos2(
                    (area_rect.min.x + free_w * align_x).round(),
                    (area_rect.min.y + free_h * align_y).round(),
                );
                let draw_pos = pos - galley.rect.min.to_vec2();
                let text_rect = Rect::from_min_size(pos, text_size);
                let hit_rect = text_rect.expand2(egui::vec2(14.0, 8.0));

                // Yalnızca kilit açıkken metni sürükleyerek konumlandırmaya izin ver
                let mut is_dragging = false;
                if !config.overlay.is_locked {
                    let drag_resp = ui.interact(
                        hit_rect,
                        egui::Id::new("subtitle_text_pos_drag"),
                        Sense::click_and_drag(),
                    );

                    if drag_resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    }

                    if drag_resp.dragged() {
                        is_dragging = true;
                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                        let delta = drag_resp.drag_delta();
                        if delta.x.abs() > 0.0 || delta.y.abs() > 0.0 {
                            if free_w > 1.0 {
                                let new_rel_x =
                                    (pos.x - area_rect.min.x + delta.x).clamp(0.0, free_w);
                                config.overlay.text_align_x = (new_rel_x / free_w).clamp(0.0, 1.0);
                            }
                            if free_h > 1.0 {
                                let new_rel_y =
                                    (pos.y - area_rect.min.y + delta.y).clamp(0.0, free_h);
                                config.overlay.text_align_y = (new_rel_y / free_h).clamp(0.0, 1.0);
                            }
                        }
                    }

                    if drag_resp.drag_stopped() {
                        should_save = true;
                    }
                }

                let painter = ui.painter().with_clip_rect(full_rect);

                // Kilitsiz onizleme modunda veya metni suruklerken secili alanin sinirlarini kilavuz cizgiyle goster
                if is_dragging || (is_preview && !config.overlay.is_locked) {
                    painter.rect_stroke(
                        full_rect.shrink(1.0),
                        CornerRadius::same(4),
                        Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(0, 152, 255, 160)),
                        StrokeKind::Inside,
                    );
                }

                // Arka plan opakligi > 0 ise secili arka plan rengini kesintisiz sekilde ciz
                if bg_alpha > 0 {
                    painter.rect_filled(
                        text_rect.expand2(egui::vec2(12.0, 6.0)).intersect(full_rect),
                        CornerRadius::same(6),
                        bg_color,
                    );
                }

                // 1. Tek katmanli net alt golge (ust uste binip fontu kalinlastirmaz / bozmaz)
                painter.galley(
                    draw_pos + egui::vec2(1.0, 1.0),
                    galley.clone(),
                    Color32::from_rgba_premultiplied(0, 0, 0, 255),
                );

                // 2. Ustte ana parlak metin (tek gecis, puruzsuz anti-aliasing)
                painter.galley(draw_pos, galley, text_color);
            });

        if should_save {
            let _ = config.save();
        }
    }
}
