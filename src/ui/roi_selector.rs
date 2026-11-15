use crate::capture::MonitorInfo;
use crate::config::{AppConfig, SubtitleRoi};
use crate::theme::{
    COLOR_ACCENT_BLUE, COLOR_BG_CARD, COLOR_BORDER_CARD, COLOR_STATUS_OK, COLOR_TEXT_BRIGHT,
    COLOR_TEXT_MUTED, COLOR_TEXT_NORMAL,
};
use egui::{
    Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, RichText, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragMode {
    None,
    DrawingNew,
    Move,
    MoveText,
    ResizeNW,
    ResizeN,
    ResizeNE,
    ResizeE,
    ResizeSE,
    ResizeS,
    ResizeSW,
    ResizeW,
}

pub struct RoiSelectorView {
    pub current_rect: Option<Rect>,
    pub drag_mode: DragMode,
    pub drag_start_pos: Option<Pos2>,
    pub initial_rect: Option<Rect>,
    pub initial_text_pos: Option<Pos2>,
    /// Dis ekran karartma opakligi (%0 = tamamen seffaf, %100 = simsiyah)
    pub backdrop_opacity: f32,
    /// Secim kutusunun ic arka plan opakligi (%0 = tamamen seffaf)
    pub box_fill_opacity: f32,
    /// Secili hedef monitor geometrisi ve DPI olcegi
    pub target_monitor_x: i32,
    pub target_monitor_y: i32,
    pub target_monitor_w: u32,
    pub target_monitor_h: u32,
    pub target_monitor_scale: f32,
    has_target_monitor: bool,
    /// Iptal (ESC) halinde geri alinabilmesi icin canli duzenleme taslaklari
    draft_text_align_x: f32,
    draft_text_align_y: f32,
    draft_overlay_bg_opacity: f32,
    initialized_for_session: bool,
}

impl Default for RoiSelectorView {
    fn default() -> Self {
        Self {
            current_rect: None,
            drag_mode: DragMode::None,
            drag_start_pos: None,
            initial_rect: None,
            initial_text_pos: None,
            backdrop_opacity: 0.0, // Varsayilan olarak %0 (hicbir siyahlik yok, tamamen seffaf overlay)
            box_fill_opacity: 0.08, // Sadece secilen mavi kutu cok hafif belli olsun (%8)
            target_monitor_x: 0,
            target_monitor_y: 0,
            target_monitor_w: 1920,
            target_monitor_h: 1080,
            target_monitor_scale: 1.0,
            has_target_monitor: false,
            draft_text_align_x: 0.5,
            draft_text_align_y: 0.5,
            draft_overlay_bg_opacity: 0.0,
            initialized_for_session: false,
        }
    }
}

const HANDLE_SIZE: f32 = 8.0;
const HIT_MARGIN: f32 = 10.0;
const MIN_ROI_W: f32 = 30.0;
const MIN_ROI_H: f32 = 20.0;
const MIN_OVERLAY_W: f32 = 300.0;
const MIN_OVERLAY_H: f32 = 90.0;

impl RoiSelectorView {
    pub fn set_target_monitor(&mut self, monitor: Option<&MonitorInfo>) {
        if let Some(m) = monitor {
            self.target_monitor_x = m.x;
            self.target_monitor_y = m.y;
            self.target_monitor_w = m.width.max(1);
            self.target_monitor_h = m.height.max(1);
            self.target_monitor_scale = if m.scale_factor.is_finite() && m.scale_factor > 0.0 {
                m.scale_factor
            } else {
                1.0
            };
            self.has_target_monitor = true;
        } else {
            self.target_monitor_x = 0;
            self.target_monitor_y = 0;
            self.target_monitor_w = 1920;
            self.target_monitor_h = 1080;
            self.target_monitor_scale = 1.0;
            self.has_target_monitor = false;
        }
    }

    fn effective_scale(&self, fallback_ppp: f32) -> f32 {
        if self.has_target_monitor && self.target_monitor_scale.is_finite() && self.target_monitor_scale > 0.0 {
            self.target_monitor_scale
        } else if fallback_ppp.is_finite() && fallback_ppp > 0.0 {
            fallback_ppp
        } else {
            1.0
        }
    }

    fn clamp_rect_to_bounds(rect: Rect, bounds: Rect) -> Rect {
        let max_w = bounds.width().max(1.0);
        let max_h = bounds.height().max(1.0);
        let min_w = MIN_ROI_W.min(max_w);
        let min_h = MIN_ROI_H.min(max_h);
        let w = rect.width().clamp(min_w, max_w);
        let h = rect.height().clamp(min_h, max_h);
        let x = rect.min.x.clamp(bounds.min.x, (bounds.max.x - w).max(bounds.min.x));
        let y = rect.min.y.clamp(bounds.min.y, (bounds.max.y - h).max(bounds.min.y));
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
    }

    pub fn open_with_config(&mut self, config: &AppConfig, ppp: f32) {
        let scale = self.effective_scale(ppp);
        let mon_bounds = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(
                self.target_monitor_w as f32 / scale,
                self.target_monitor_h as f32 / scale,
            ),
        );
        let raw_rect = Rect::from_min_size(
            Pos2::new(config.roi.x as f32 / scale, config.roi.y as f32 / scale),
            Vec2::new(
                config.roi.width as f32 / scale,
                config.roi.height as f32 / scale,
            ),
        );
        self.current_rect = Some(Self::clamp_rect_to_bounds(raw_rect, mon_bounds));
        self.drag_mode = DragMode::None;
        self.drag_start_pos = None;
        self.initial_rect = None;
        self.initial_text_pos = None;
        self.draft_text_align_x = config.overlay.text_align_x.clamp(0.0, 1.0);
        self.draft_text_align_y = config.overlay.text_align_y.clamp(0.0, 1.0);
        self.draft_overlay_bg_opacity = config.overlay.bg_opacity.clamp(0.0, 1.0);
        self.initialized_for_session = true;
    }

    fn compute_text_preview_rect(rect: Rect, text_size: Vec2, align_x: f32, align_y: f32) -> Rect {
        let area_rect = rect.shrink2(Vec2::new(10.0, 6.0));
        let free_w = (area_rect.width() - text_size.x).max(0.0);
        let free_h = (area_rect.height() - text_size.y).max(0.0);
        let pos = Pos2::new(
            (area_rect.min.x + free_w * align_x.clamp(0.0, 1.0)).round(),
            (area_rect.min.y + free_h * align_y.clamp(0.0, 1.0)).round(),
        );
        Rect::from_min_size(pos, text_size)
    }

    fn hit_test(rect: Rect, text_hit_rect: Option<Rect>, pos: Pos2) -> DragMode {
        let min = rect.min;
        let max = rect.max;
        let mx = HIT_MARGIN.min(rect.width() * 0.25);
        let my = HIT_MARGIN.min(rect.height() * 0.25);

        let near_left = (pos.x - min.x).abs() <= mx;
        let near_right = (pos.x - max.x).abs() <= mx;
        let near_top = (pos.y - min.y).abs() <= my;
        let near_bottom = (pos.y - max.y).abs() <= my;

        let within_x = pos.x >= min.x - mx && pos.x <= max.x + mx;
        let within_y = pos.y >= min.y - my && pos.y <= max.y + my;

        if near_left && near_top {
            DragMode::ResizeNW
        } else if near_right && near_top {
            DragMode::ResizeNE
        } else if near_right && near_bottom {
            DragMode::ResizeSE
        } else if near_left && near_bottom {
            DragMode::ResizeSW
        } else if near_top && within_x {
            DragMode::ResizeN
        } else if near_bottom && within_x {
            DragMode::ResizeS
        } else if near_left && within_y {
            DragMode::ResizeW
        } else if near_right && within_y {
            DragMode::ResizeE
        } else if text_hit_rect.map(|tr| tr.contains(pos)).unwrap_or(false) {
            DragMode::MoveText
        } else if rect.contains(pos) {
            DragMode::Move
        } else {
            // Kutu disina yanlislikla tiklandiginda secili alani bozmamak icin None dondur
            DragMode::None
        }
    }

    fn cursor_for_mode(mode: DragMode) -> CursorIcon {
        match mode {
            DragMode::ResizeNW | DragMode::ResizeSE => CursorIcon::ResizeNwSe,
            DragMode::ResizeNE | DragMode::ResizeSW => CursorIcon::ResizeNeSw,
            DragMode::ResizeN | DragMode::ResizeS => CursorIcon::ResizeVertical,
            DragMode::ResizeE | DragMode::ResizeW => CursorIcon::ResizeHorizontal,
            DragMode::Move | DragMode::MoveText => CursorIcon::Grab,
            DragMode::DrawingNew => CursorIcon::Crosshair,
            DragMode::None => CursorIcon::Default,
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        config: &mut AppConfig,
        is_open: &mut bool,
    ) {
        let ppp = self.effective_scale(ctx.pixels_per_point());
        if !self.initialized_for_session {
            self.open_with_config(config, ppp);
        }

        let screen_rect = ctx.input(|i| i.screen_rect());

        // Ust kontrol cubugu alani (Win32 tarzinda sade ve kompakt)
        let bar_w = (screen_rect.width() - 24.0).clamp(320.0, 820.0);
        let bar_h = if bar_w < 620.0 { 88.0 } else { 64.0 };
        let top_bar_rect = Rect::from_min_size(
            Pos2::new((screen_rect.center().x - bar_w * 0.5).max(12.0), 14.0),
            Vec2::new(bar_w, bar_h),
        );

        // Klavyeden Escape ile iptal (canli degisiklikleri config'e yazmadan kapat), Enter ile kaydet
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel_and_close(is_open);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(r) = self.current_rect {
                if r.width() >= MIN_ROI_W && r.height() >= MIN_ROI_H {
                    self.apply_and_close(r, ppp, config, is_open);
                    return;
                }
            }
        }

        let pointer = ctx.input(|i| i.pointer.clone());
        let interact_pos = pointer.interact_pos();
        let hover_pos = pointer.hover_pos();

        // Fare tekerlegi (Scroll) ile taslak kutuyu hizlica buyutup kucultme
        let scroll_delta = ctx.input(|i| i.smooth_scroll_delta.y);
        if scroll_delta.abs() > 0.1 {
            if let Some(r) = self.current_rect {
                let step = scroll_delta * 0.5;
                let new_w = (r.width() + step * 2.0).clamp(MIN_ROI_W, screen_rect.width());
                let new_h = (r.height() + step).clamp(MIN_ROI_H, screen_rect.height());
                let center = r.center();
                let resized =
                    Self::clamp_rect_to_bounds(Rect::from_center_size(center, Vec2::new(new_w, new_h)), screen_rect);
                self.current_rect = Some(resized);
            }
        }

        let preview_sample = "Örnek Altyazı Konumu (Sürükleyin)";
        let preview_font = FontId::new(
            config.overlay.font_size.round().clamp(14.0, 48.0),
            egui::FontFamily::Name("subtitle_bold".into()),
        );
        let preview_text_color = Color32::from_rgb(
            config.overlay.text_color_rgb[0],
            config.overlay.text_color_rgb[1],
            config.overlay.text_color_rgb[2],
        );
        let preview_max_w = self
            .current_rect
            .map(|r| (r.width() - 20.0).max(40.0))
            .unwrap_or(400.0);
        let preview_galley = ui.painter().layout(
            preview_sample.to_string(),
            preview_font,
            preview_text_color,
            preview_max_w,
        );
        let preview_text_size = preview_galley.size();
        let preview_text_rect = self.current_rect.map(|r| {
            Self::compute_text_preview_rect(
                r,
                preview_text_size,
                self.draft_text_align_x,
                self.draft_text_align_y,
            )
        });
        let preview_hit_rect = preview_text_rect.map(|tr| tr.expand2(Vec2::new(12.0, 6.0)));

        // Imlec gorunumunu guncelle
        if let Some(pos) = hover_pos {
            if !top_bar_rect.contains(pos) {
                let mode = if self.drag_mode != DragMode::None {
                    self.drag_mode
                } else if let Some(r) = self.current_rect {
                    Self::hit_test(r, preview_hit_rect, pos)
                } else {
                    DragMode::DrawingNew
                };
                ctx.set_cursor_icon(Self::cursor_for_mode(mode));
            }
        }

        // Kutu icine cift tiklandiginda da hizlica kaydet ve kapat
        if pointer.button_double_clicked(egui::PointerButton::Primary) {
            if let (Some(pos), Some(r)) = (interact_pos, self.current_rect) {
                if !top_bar_rect.contains(pos)
                    && r.contains(pos)
                    && r.width() >= MIN_ROI_W
                    && r.height() >= MIN_ROI_H
                {
                    self.apply_and_close(r, ppp, config, is_open);
                    return;
                }
            }
        }

        // Fare basma / surukleme / birakma islemleri (yalnizca taslak uzerinde)
        if pointer.primary_pressed() {
            if let Some(pos) = interact_pos {
                if !top_bar_rect.contains(pos) {
                    let clamped_pos = Pos2::new(
                        pos.x.clamp(screen_rect.min.x, screen_rect.max.x),
                        pos.y.clamp(screen_rect.min.y, screen_rect.max.y),
                    );
                    let mode = if let Some(r) = self.current_rect {
                        Self::hit_test(r, preview_hit_rect, clamped_pos)
                    } else {
                        DragMode::DrawingNew
                    };
                    if mode != DragMode::None {
                        self.drag_mode = mode;
                        self.drag_start_pos = Some(clamped_pos);
                        self.initial_rect = self.current_rect;
                        self.initial_text_pos = preview_text_rect.map(|tr| tr.min);
                        if mode == DragMode::DrawingNew {
                            self.current_rect = Some(Rect::from_two_pos(clamped_pos, clamped_pos));
                        }
                    }
                }
            }
        } else if pointer.primary_down() && self.drag_mode != DragMode::None {
            if let (Some(pos), Some(start)) = (interact_pos, self.drag_start_pos) {
                let clamped_pos = Pos2::new(
                    pos.x.clamp(screen_rect.min.x, screen_rect.max.x),
                    pos.y.clamp(screen_rect.min.y, screen_rect.max.y),
                );
                let delta = clamped_pos - start;
                match self.drag_mode {
                    DragMode::DrawingNew => {
                        self.current_rect = Some(Rect::from_two_pos(start, clamped_pos));
                    }
                    DragMode::MoveText => {
                        if let (Some(r), Some(init_tpos)) =
                            (self.current_rect, self.initial_text_pos)
                        {
                            let area_rect = r.shrink2(Vec2::new(10.0, 6.0));
                            let free_w = (area_rect.width() - preview_text_size.x).max(0.0);
                            let free_h = (area_rect.height() - preview_text_size.y).max(0.0);
                            if free_w > 1.0 {
                                let new_rel_x =
                                    (init_tpos.x - area_rect.min.x + delta.x).clamp(0.0, free_w);
                                self.draft_text_align_x = (new_rel_x / free_w).clamp(0.0, 1.0);
                            }
                            if free_h > 1.0 {
                                let new_rel_y =
                                    (init_tpos.y - area_rect.min.y + delta.y).clamp(0.0, free_h);
                                self.draft_text_align_y = (new_rel_y / free_h).clamp(0.0, 1.0);
                            }
                        }
                    }
                    DragMode::Move => {
                        if let Some(init) = self.initial_rect {
                            let moved = Self::clamp_rect_to_bounds(init.translate(delta), screen_rect);
                            self.current_rect = Some(moved);
                        }
                    }
                    _ => {
                        if let Some(init) = self.initial_rect {
                            let mut min = init.min;
                            let mut max = init.max;

                            match self.drag_mode {
                                DragMode::ResizeNW => {
                                    min.x = (init.min.x + delta.x)
                                        .clamp(screen_rect.min.x, max.x - MIN_ROI_W);
                                    min.y = (init.min.y + delta.y)
                                        .clamp(screen_rect.min.y, max.y - MIN_ROI_H);
                                }
                                DragMode::ResizeN => {
                                    min.y = (init.min.y + delta.y)
                                        .clamp(screen_rect.min.y, max.y - MIN_ROI_H);
                                }
                                DragMode::ResizeNE => {
                                    max.x = (init.max.x + delta.x)
                                        .clamp(min.x + MIN_ROI_W, screen_rect.max.x);
                                    min.y = (init.min.y + delta.y)
                                        .clamp(screen_rect.min.y, max.y - MIN_ROI_H);
                                }
                                DragMode::ResizeE => {
                                    max.x = (init.max.x + delta.x)
                                        .clamp(min.x + MIN_ROI_W, screen_rect.max.x);
                                }
                                DragMode::ResizeSE => {
                                    max.x = (init.max.x + delta.x)
                                        .clamp(min.x + MIN_ROI_W, screen_rect.max.x);
                                    max.y = (init.max.y + delta.y)
                                        .clamp(min.y + MIN_ROI_H, screen_rect.max.y);
                                }
                                DragMode::ResizeS => {
                                    max.y = (init.max.y + delta.y)
                                        .clamp(min.y + MIN_ROI_H, screen_rect.max.y);
                                }
                                DragMode::ResizeSW => {
                                    min.x = (init.min.x + delta.x)
                                        .clamp(screen_rect.min.x, max.x - MIN_ROI_W);
                                    max.y = (init.max.y + delta.y)
                                        .clamp(min.y + MIN_ROI_H, screen_rect.max.y);
                                }
                                DragMode::ResizeW => {
                                    min.x = (init.min.x + delta.x)
                                        .clamp(screen_rect.min.x, max.x - MIN_ROI_W);
                                }
                                _ => {}
                            }

                            let new_rect = Rect::from_min_max(min, max);
                            self.current_rect = Some(new_rect);
                        }
                    }
                }
            }
        } else if pointer.primary_released() && self.drag_mode != DragMode::None {
            if let Some(r) = self.current_rect {
                // Eger yeni cizim cok kucukse onceki kutuya dondur (veya yoksa temizle: 0x0 kutu olusmasin)
                if r.width() < MIN_ROI_W || r.height() < MIN_ROI_H {
                    self.current_rect = self.initial_rect;
                } else {
                    self.current_rect = Some(Self::clamp_rect_to_bounds(r, screen_rect));
                }
            }
            self.drag_mode = DragMode::None;
            self.drag_start_pos = None;
        }

        let painter = ui.painter();

        // 1. Secim kutusu disinda kalan alanlari ayarlanabilir seffaflikla ciz (Cutout/Delik teknigi)
        // boylece secilen alanin arkasi (oyun ekrani) 100% net gorulur!
        let backdrop_alpha = (self.backdrop_opacity.clamp(0.0, 0.95) * 255.0) as u8;
        let backdrop_color = Color32::from_black_alpha(backdrop_alpha);

        if let Some(rect) = self.current_rect {
            if backdrop_alpha > 0 {
                // Ust bant
                if rect.min.y > screen_rect.min.y {
                    painter.rect_filled(
                        Rect::from_min_max(
                            screen_rect.min,
                            Pos2::new(screen_rect.max.x, rect.min.y),
                        ),
                        CornerRadius::ZERO,
                        backdrop_color,
                    );
                }
                // Alt bant
                if rect.max.y < screen_rect.max.y {
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(screen_rect.min.x, rect.max.y),
                            screen_rect.max,
                        ),
                        CornerRadius::ZERO,
                        backdrop_color,
                    );
                }
                // Sol bant
                if rect.min.x > screen_rect.min.x {
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(screen_rect.min.x, rect.min.y),
                            Pos2::new(rect.min.x, rect.max.y),
                        ),
                        CornerRadius::ZERO,
                        backdrop_color,
                    );
                }
                // Sag bant
                if rect.max.x < screen_rect.max.x {
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(rect.max.x, rect.min.y),
                            Pos2::new(screen_rect.max.x, rect.max.y),
                        ),
                        CornerRadius::ZERO,
                        backdrop_color,
                    );
                }
            }

            // 2. Secim kutusunun kendi ic seffafligi
            let box_alpha = (self.box_fill_opacity.clamp(0.0, 0.90) * 255.0) as u8;
            if box_alpha > 0 {
                painter.rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0, 122, 204, box_alpha),
                );
            }

            // 3. Secim kutusu kenarligi ve tutamaclar (Handles)
            painter.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(2.0_f32, Color32::from_rgb(0x00, 0x98, 0xff)),
                StrokeKind::Outside,
            );

            // 8 adet boyutlandirma tutamaci (kose ve kenar ortalari)
            let handle_positions = [
                rect.left_top(),
                Pos2::new(rect.center().x, rect.min.y),
                rect.right_top(),
                Pos2::new(rect.max.x, rect.center().y),
                rect.right_bottom(),
                Pos2::new(rect.center().x, rect.max.y),
                rect.left_bottom(),
                Pos2::new(rect.min.x, rect.center().y),
            ];

            for hp in handle_positions {
                let h_rect = Rect::from_center_size(hp, Vec2::splat(HANDLE_SIZE * 2.0));
                painter.rect_filled(
                    h_rect,
                    CornerRadius::same(2),
                    Color32::from_rgb(0x00, 0x98, 0xff),
                );
                painter.rect_stroke(
                    h_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.0_f32, Color32::WHITE),
                    StrokeKind::Inside,
                );
            }

            // Alan icindeki suruklenebilir Altyazi Metni Konum Onizlemesi
            let t_rect = Self::compute_text_preview_rect(
                rect,
                preview_text_size,
                self.draft_text_align_x,
                self.draft_text_align_y,
            );
            let t_box = t_rect.expand2(Vec2::new(10.0, 5.0)).intersect(rect);
            let preview_bg_alpha = (self.draft_overlay_bg_opacity.clamp(0.0, 1.0) * 220.0)
                .max(120.0) as u8;
            painter.rect_filled(
                t_box,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(
                    config.overlay.bg_color_rgb[0],
                    config.overlay.bg_color_rgb[1],
                    config.overlay.bg_color_rgb[2],
                    preview_bg_alpha,
                ),
            );
            painter.rect_stroke(
                t_box,
                CornerRadius::same(5),
                Stroke::new(1.2_f32, Color32::from_rgb(0x4e, 0xc9, 0xb0)),
                StrokeKind::Inside,
            );
            let clipped = painter.with_clip_rect(rect);
            clipped.galley(
                t_rect.min + Vec2::new(1.0, 1.0),
                preview_galley.clone(),
                Color32::BLACK,
            );
            clipped.galley(t_rect.min, preview_galley, preview_text_color);

            // Koordinat ve boyut bilgisi etiketi (Monitor-goreli fiziksel piksel)
            let info_text = format!(
                "X: {}  Y: {}  |  {} × {} px",
                ((rect.min.x - screen_rect.min.x).max(0.0) * ppp).round() as i32,
                ((rect.min.y - screen_rect.min.y).max(0.0) * ppp).round() as i32,
                (rect.width() * ppp).round() as i32,
                (rect.height() * ppp).round() as i32
            );
            let label_y = if rect.min.y > top_bar_rect.max.y + 28.0 {
                rect.min.y - 26.0
            } else {
                (rect.max.y + 8.0).min((screen_rect.max.y - 26.0).max(top_bar_rect.max.y + 6.0))
            };
            let label_pos = Pos2::new(
                rect.min
                    .x
                    .clamp(10.0, (screen_rect.max.x - 260.0).max(10.0)),
                label_y,
            );
            let galley = painter.layout_no_wrap(
                info_text,
                FontId::proportional(13.0),
                Color32::WHITE,
            );
            let bg_label_rect = Rect::from_min_size(
                label_pos - Vec2::new(6.0, 3.0),
                galley.size() + Vec2::new(12.0, 6.0),
            );
            painter.rect_filled(
                bg_label_rect,
                CornerRadius::ZERO,
                Color32::from_black_alpha(200),
            );
            painter.galley(label_pos, galley, Color32::WHITE);
        } else if backdrop_alpha > 0 {
            painter.rect_filled(screen_rect, CornerRadius::ZERO, backdrop_color);
        }

        // 4. Ust Kontrol ve Seffaflik Ayar Cubugu (Win32 Stil)
        painter.rect_filled(top_bar_rect, CornerRadius::ZERO, COLOR_BG_CARD);
        painter.rect_stroke(
            top_bar_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, COLOR_BORDER_CARD),
            StrokeKind::Outside,
        );

        let can_save = self
            .current_rect
            .is_some_and(|r| r.width() >= MIN_ROI_W && r.height() >= MIN_ROI_H);

        ui.allocate_new_ui(UiBuilder::new().max_rect(top_bar_rect.shrink(8.0)), |ui| {
            ui.style_mut().spacing.slider_width = if bar_w < 620.0 { 52.0 } else { 70.0 };
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Altyazı Bölgesi Seçimi")
                            .color(COLOR_TEXT_BRIGHT),
                    );

                    if ui.button("Sıfırdan Çiz").clicked() {
                        self.current_rect = None;
                        self.initial_rect = None;
                        self.drag_mode = DragMode::None;
                    }

                    if !can_save {
                        ui.label(
                            RichText::new("Ekranda bir alan sürükleyin").color(COLOR_TEXT_MUTED),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("İptal (ESC)").clicked() {
                            self.cancel_and_close(is_open);
                        }

                        ui.add_space(4.0);

                        let save_btn = egui::Button::new(
                            RichText::new("Kaydet (ENTER)").color(Color32::WHITE),
                        )
                        .fill(COLOR_ACCENT_BLUE);

                        if ui.add_enabled(can_save, save_btn).clicked() {
                            if let Some(r) = self.current_rect {
                                self.apply_and_close(r, ppp, config, is_open);
                            }
                        }
                    });
                });

                ui.add_space(2.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Dış Karartma").color(COLOR_TEXT_NORMAL));
                    let mut bg_pct = (self.backdrop_opacity * 100.0).round() as u32;
                    if ui
                        .add(egui::Slider::new(&mut bg_pct, 0..=85).suffix(" %"))
                        .changed()
                    {
                        self.backdrop_opacity = bg_pct as f32 / 100.0;
                    }

                    ui.separator();

                    ui.label(RichText::new("Kutu İçi").color(COLOR_TEXT_NORMAL));
                    let mut box_pct = (self.box_fill_opacity * 100.0).round() as u32;
                    if ui
                        .add(egui::Slider::new(&mut box_pct, 0..=60).suffix(" %"))
                        .changed()
                    {
                        self.box_fill_opacity = box_pct as f32 / 100.0;
                    }

                    ui.separator();

                    ui.label(RichText::new("Altyazı Arka Planı").color(COLOR_STATUS_OK));
                    let mut ov_pct = (self.draft_overlay_bg_opacity * 100.0).round() as u32;
                    if ui
                        .add(egui::Slider::new(&mut ov_pct, 0..=100).suffix(" %"))
                        .changed()
                    {
                        self.draft_overlay_bg_opacity = ov_pct as f32 / 100.0;
                    }
                });
            });
        });
    }

    fn cancel_and_close(&mut self, is_open: &mut bool) {
        *is_open = false;
        self.drag_mode = DragMode::None;
        self.drag_start_pos = None;
        self.initial_rect = None;
        self.initial_text_pos = None;
        self.initialized_for_session = false;
    }

    fn apply_and_close(
        &mut self,
        rect: Rect,
        ppp: f32,
        config: &mut AppConfig,
        is_open: &mut bool,
    ) {
        let scale = self.effective_scale(ppp);
        let mon_bounds = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(
                self.target_monitor_w as f32 / scale,
                self.target_monitor_h as f32 / scale,
            ),
        );
        let clamped = Self::clamp_rect_to_bounds(rect, mon_bounds);
        if clamped.width() >= MIN_ROI_W && clamped.height() >= MIN_ROI_H {
            let phys_x = (clamped.min.x.max(0.0) * scale)
                .round()
                .min(self.target_monitor_w.saturating_sub(1) as f32)
                as u32;
            let phys_y = (clamped.min.y.max(0.0) * scale)
                .round()
                .min(self.target_monitor_h.saturating_sub(1) as f32)
                as u32;
            let phys_w = (clamped.width() * scale)
                .round()
                .clamp(1.0, self.target_monitor_w.saturating_sub(phys_x).max(1) as f32)
                as u32;
            let phys_h = (clamped.height() * scale)
                .round()
                .clamp(1.0, self.target_monitor_h.saturating_sub(phys_y).max(1) as f32)
                as u32;

            config.roi = SubtitleRoi {
                x: phys_x,
                y: phys_y,
                width: phys_w,
                height: phys_h,
            };

            // Overlay mantiksal masaustu koordinatlari (negatif monitor orijini korunur)
            let mon_origin_x = self.target_monitor_x as f32 / scale;
            let mon_origin_y = self.target_monitor_y as f32 / scale;
            config.overlay.window_x = mon_origin_x + clamped.min.x;
            config.overlay.window_y = mon_origin_y + clamped.min.y;
            config.overlay.window_w = clamped.width().max(MIN_OVERLAY_W);
            config.overlay.window_h = clamped.height().max(MIN_OVERLAY_H);
            config.overlay.text_align_x = self.draft_text_align_x.clamp(0.0, 1.0);
            config.overlay.text_align_y = self.draft_text_align_y.clamp(0.0, 1.0);
            config.overlay.bg_opacity = self.draft_overlay_bg_opacity.clamp(0.0, 1.0);

            let _ = config.save();
        }
        *is_open = false;
        self.drag_mode = DragMode::None;
        self.drag_start_pos = None;
        self.initial_rect = None;
        self.initial_text_pos = None;
        self.initialized_for_session = false;
    }
}
