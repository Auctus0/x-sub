use crate::capture::{MonitorInfo, ScreenCapture, WindowInfo};
use crate::config::{AppConfig, PreferredEngine, SubtitleRoi};
use crate::ocr::WinMediaOcr;
use crate::theme::{
    win32_groupbox, COLOR_ACCENT_BLUE, COLOR_BG_PANEL, COLOR_BG_STATUS, COLOR_BORDER_CARD,
    COLOR_STATUS_ERR, COLOR_STATUS_OK, COLOR_STATUS_WARN, COLOR_TEXT_BRIGHT, COLOR_TEXT_MUTED,
    COLOR_TEXT_NORMAL,
};
use crate::ui::key_manager_view::KeyManagerView;
use egui::{Color32, RichText, Stroke, Ui};
use std::process::{Child, Command};

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum ActiveTab {
    Dashboard,
    DeepLPool,
    OverlaySettings,
}

pub struct ControlWindow {
    pub active_tab: ActiveTab,
    pub key_manager_view: KeyManagerView,
    test_window_child: Option<Child>,
    cached_ocr_lang: Option<Result<String, String>>,
    last_save_error: Option<String>,
    window_combo_rect: Option<egui::Rect>,
    window_popup_was_open: bool,
}

impl Default for ControlWindow {
    fn default() -> Self {
        Self {
            active_tab: ActiveTab::Dashboard,
            key_manager_view: KeyManagerView::default(),
            test_window_child: None,
            cached_ocr_lang: None,
            last_save_error: None,
            window_combo_rect: None,
            window_popup_was_open: false,
        }
    }
}

impl Drop for ControlWindow {
    fn drop(&mut self) {
        if let Some(ref mut child) = self.test_window_child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub struct DashboardState<'a> {
    pub is_running: bool,
    pub original_text: &'a str,
    pub translated_text: &'a str,
    pub last_engine_used: &'a str,
    pub ocr_latency_ms: u64,
    pub trans_latency_ms: u64,
    pub monitors: &'a [MonitorInfo],
    pub windows: &'a mut Vec<WindowInfo>,
    pub last_error: Option<&'a str>,
}

fn target_monitor_geom(
    monitors: &[MonitorInfo],
    target_idx: usize,
    fallback_ppp: f32,
) -> (i32, i32, u32, u32, f32) {
    let mon = monitors
        .iter()
        .find(|m| m.index == target_idx)
        .or_else(|| monitors.get(target_idx))
        .or_else(|| monitors.first());
    if let Some(m) = mon {
        let scale = if m.scale_factor.is_finite() && m.scale_factor > 0.0 {
            m.scale_factor
        } else {
            fallback_ppp.max(1.0)
        };
        (m.x, m.y, m.width.max(1), m.height.max(1), scale)
    } else {
        (0, 0, 1920, 1080, fallback_ppp.max(1.0))
    }
}

fn preset_roi_for_monitor(
    base: SubtitleRoi,
    ref_size: (u32, u32),
    mon_size: (u32, u32),
) -> SubtitleRoi {
    let (ref_w, ref_h) = ref_size;
    let (mon_w, mon_h) = mon_size;
    if mon_w >= base.x + base.width && mon_h >= base.y + base.height {
        base
    } else {
        let x = ((base.x as f32 * mon_w as f32) / ref_w as f32)
            .round()
            .clamp(0.0, mon_w.saturating_sub(1) as f32) as u32;
        let y = ((base.y as f32 * mon_h as f32) / ref_h as f32)
            .round()
            .clamp(0.0, mon_h.saturating_sub(1) as f32) as u32;
        let w = ((base.width as f32 * mon_w as f32) / ref_w as f32)
            .round()
            .clamp(30.0, mon_w.saturating_sub(x).max(1) as f32) as u32;
        let h = ((base.height as f32 * mon_h as f32) / ref_h as f32)
            .round()
            .clamp(20.0, mon_h.saturating_sub(y).max(1) as f32) as u32;
        SubtitleRoi {
            x,
            y,
            width: w,
            height: h,
        }
    }
}

impl ControlWindow {
    fn save_config(&mut self, config: &AppConfig) {
        self.last_save_error = config.save().err();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        ctx: &egui::Context,
        config: &mut AppConfig,
        state: &mut DashboardState,
        toggle_running: &mut bool,
        open_roi_selector: &mut bool,
        test_trigger: &mut Option<(usize, String)>,
        clear_subtitle_trigger: &mut bool,
    ) {
        // 1. Alt Durum Cubugu (Pencerenin en altina sabitlenmis Win32 StatusBar)
        egui::TopBottomPanel::bottom("win32_status_bar")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(COLOR_BG_STATUS)
                    .stroke(Stroke::new(1.0_f32, COLOR_BORDER_CARD))
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                self.render_status_bar(ui, config, state);
            });

        // 2. Sol Sabit Sutun (Kaynak + Bolge ve Katman)
        egui::SidePanel::left("win32_left_column")
            .resizable(false)
            .exact_width(246.0)
            .frame(
                egui::Frame::NONE
                    .fill(COLOR_BG_PANEL)
                    .inner_margin(egui::Margin {
                        left: 8,
                        right: 4,
                        top: 6,
                        bottom: 6,
                    }),
            )
            .show(ctx, |ui| {
                self.render_left_column(ui, config, state, open_roi_selector);
            });

        // 3. Sag Ana Sutun (Aktif GroupBox + En Altta Sabit Komut Satiri)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(COLOR_BG_PANEL)
                    .inner_margin(egui::Margin {
                        left: 4,
                        right: 8,
                        top: 6,
                        bottom: 6,
                    }),
            )
            .show(ctx, |ui| {
                self.render_right_column(
                    ui,
                    config,
                    state,
                    toggle_running,
                    test_trigger,
                    clear_subtitle_trigger,
                );
            });
    }

    fn render_left_column(
        &mut self,
        ui: &mut Ui,
        config: &mut AppConfig,
        state: &mut DashboardState,
        open_roi_selector: &mut bool,
    ) {
        let label_w = 54.0;
        let mut should_save = false;

        // 1. GroupBox: Kaynak
        win32_groupbox(ui, "Kaynak", |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;

            // Ekran Secimi
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, 22.0],
                    egui::Label::new(RichText::new("Ekran").color(COLOR_TEXT_MUTED)),
                );
                let current_monitor_name = state
                    .monitors
                    .iter()
                    .find(|m| m.index == config.target_monitor_index)
                    .or_else(|| state.monitors.get(config.target_monitor_index))
                    .map(|m| {
                        let primary = if m.is_primary { " (Ana)" } else { "" };
                        format!("#{} ({}x{}){}", m.index, m.width, m.height, primary)
                    })
                    .unwrap_or_else(|| "#0".to_string());

                egui::ComboBox::from_id_salt("monitor_select")
                    .width(ui.available_width())
                    .selected_text(current_monitor_name)
                    .show_ui(ui, |ui| {
                        for m in state.monitors {
                            let primary = if m.is_primary { " (Ana)" } else { "" };
                            let label =
                                format!("#{} {}{} ({}x{})", m.index, m.name, primary, m.width, m.height);
                            if ui
                                .selectable_value(&mut config.target_monitor_index, m.index, label)
                                .clicked()
                            {
                                config.target_window_title = None;
                                should_save = true;
                            }
                        }
                    });
            });

            // Pencere Secimi (Acilir kutuya tiklanir tiklanmaz ayni karede listeyi yeniler)
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, 22.0],
                    egui::Label::new(RichText::new("Pencere").color(COLOR_TEXT_MUTED)),
                );
                let raw_win_name = config
                    .target_window_title
                    .as_deref()
                    .unwrap_or("Tam Ekran");
                let short_win_name = if raw_win_name.chars().count() > 18 {
                    format!("{}...", raw_win_name.chars().take(16).collect::<String>())
                } else {
                    raw_win_name.to_string()
                };

                let mut refreshed_windows = false;
                if !self.window_popup_was_open {
                    if let Some(prev_rect) = self.window_combo_rect {
                        if ui.rect_contains_pointer(prev_rect)
                            && ui.input(|i| i.pointer.primary_released())
                        {
                            *state.windows = ScreenCapture::list_windows();
                            refreshed_windows = true;
                        }
                    }
                }

                let combo_resp = egui::ComboBox::from_id_salt("window_select")
                    .width(ui.available_width())
                    .selected_text(short_win_name)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(config.target_window_title.is_none(), "Tam Ekran")
                            .clicked()
                        {
                            config.target_window_title = None;
                            should_save = true;
                        }
                        for w in state.windows.iter() {
                            let is_sel = config.target_window_title.as_ref() == Some(&w.title);
                            let app_label = if w.app_name.trim().is_empty() {
                                "Bilinmiyor"
                            } else {
                                w.app_name.trim()
                            };
                            if ui
                                .selectable_label(is_sel, &w.title)
                                .on_hover_text(format!(
                                    "Uygulama: {}\nBoyut: {}x{} px\nPencere ID: {}",
                                    app_label, w.width, w.height, w.id
                                ))
                                .clicked()
                            {
                                config.target_window_title = Some(w.title.clone());
                                should_save = true;
                            }
                        }
                    });

                self.window_combo_rect = Some(combo_resp.response.rect);
                self.window_popup_was_open = combo_resp.inner.is_some();
                if !refreshed_windows && combo_resp.response.clicked() {
                    *state.windows = ScreenCapture::list_windows();
                    ui.ctx().request_repaint();
                }
            });

            // Motor Secimi
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, 22.0],
                    egui::Label::new(RichText::new("Motor").color(COLOR_TEXT_MUTED)),
                );
                let engine_label = match config.preferred_engine {
                    PreferredEngine::DeepLFirst => "DeepL + Google",
                    PreferredEngine::GoogleOnly => "Google Translate",
                    PreferredEngine::DeepLOnly => "Sadece DeepL",
                };
                egui::ComboBox::from_id_salt("engine_select")
                    .width(ui.available_width())
                    .selected_text(engine_label)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(
                                &mut config.preferred_engine,
                                PreferredEngine::DeepLFirst,
                                "DeepL + Google",
                            )
                            .clicked()
                        {
                            config.fallback_to_google = true;
                            should_save = true;
                        }
                        if ui
                            .selectable_value(
                                &mut config.preferred_engine,
                                PreferredEngine::GoogleOnly,
                                "Google Translate",
                            )
                            .clicked()
                        {
                            config.fallback_to_google = true;
                            should_save = true;
                        }
                        if ui
                            .selectable_value(
                                &mut config.preferred_engine,
                                PreferredEngine::DeepLOnly,
                                "Sadece DeepL",
                            )
                            .clicked()
                        {
                            config.fallback_to_google = false;
                            should_save = true;
                        }
                    });
            });
        });

        ui.add_space(4.0);

        // 2. GroupBox: Bolge ve Katman
        win32_groupbox(ui, "Bölge ve Katman", |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                let lock_w = 58.0;
                let select_w = (ui.available_width() - lock_w - ui.spacing().item_spacing.x)
                    .max(90.0);
                if ui
                    .add_sized(
                        [select_w, 24.0],
                        egui::Button::new(
                            RichText::new("Altyazı Alanı Seç").color(COLOR_TEXT_BRIGHT),
                        ),
                    )
                    .clicked()
                {
                    *open_roi_selector = true;
                }

                let is_locked = config.overlay.is_locked;
                let lock_lbl = if is_locked { "Kilitli" } else { "Kilitsiz" };
                let lock_btn = egui::Button::new(RichText::new(lock_lbl).color(if is_locked {
                    COLOR_TEXT_NORMAL
                } else {
                    COLOR_TEXT_BRIGHT
                }))
                .fill(if is_locked {
                    Color32::from_rgb(0x2d, 0x2d, 0x2d)
                } else {
                    COLOR_ACCENT_BLUE
                });
                if ui
                    .add_sized([lock_w, 24.0], lock_btn)
                    .on_hover_text(
                        "Altyazı Alanını Kilitle: Kilitliyken tıklamalar oyuna geçer; kilitsizken altyazıyı sürükleyebilirsiniz.",
                    )
                    .clicked()
                {
                    config.overlay.is_locked = !config.overlay.is_locked;
                    should_save = true;
                }
            });

            let (mon_x, mon_y, mon_w, mon_h, mon_scale) = target_monitor_geom(
                state.monitors,
                config.target_monitor_index,
                ui.ctx().pixels_per_point().max(1.0),
            );
            ui.horizontal(|ui| {
                let spacing = ui.spacing().item_spacing.x;
                let btn_w = ((ui.available_width() - spacing * 2.0) / 3.0).max(40.0);
                if ui
                    .add_sized([btn_w, 22.0], egui::Button::new("1080p"))
                    .clicked()
                {
                    let roi = preset_roi_for_monitor(
                        SubtitleRoi {
                            x: 360,
                            y: 860,
                            width: 1200,
                            height: 180,
                        },
                        (1920, 1080),
                        (mon_w, mon_h),
                    );
                    config.overlay.window_x = (mon_x as f32 + roi.x as f32) / mon_scale;
                    config.overlay.window_y = (mon_y as f32 + roi.y as f32) / mon_scale;
                    config.overlay.window_w = (roi.width as f32 / mon_scale).max(300.0);
                    config.overlay.window_h = (roi.height as f32 / mon_scale).max(90.0);
                    config.roi = roi;
                    should_save = true;
                }
                if ui
                    .add_sized([btn_w, 22.0], egui::Button::new("1440p"))
                    .clicked()
                {
                    let roi = preset_roi_for_monitor(
                        SubtitleRoi {
                            x: 480,
                            y: 1150,
                            width: 1600,
                            height: 240,
                        },
                        (2560, 1440),
                        (mon_w, mon_h),
                    );
                    config.overlay.window_x = (mon_x as f32 + roi.x as f32) / mon_scale;
                    config.overlay.window_y = (mon_y as f32 + roi.y as f32) / mon_scale;
                    config.overlay.window_w = (roi.width as f32 / mon_scale).max(300.0);
                    config.overlay.window_h = (roi.height as f32 / mon_scale).max(90.0);
                    config.roi = roi;
                    should_save = true;
                }
                let is_transparent = config.overlay.bg_opacity <= 0.01;
                let seffaf_btn = egui::Button::new("Şeffaf").fill(if is_transparent {
                    COLOR_ACCENT_BLUE
                } else {
                    Color32::from_rgb(0x2d, 0x2d, 0x2d)
                });
                if ui.add_sized([btn_w, 22.0], seffaf_btn).clicked() {
                    config.overlay.bg_opacity = if is_transparent { 0.55 } else { 0.0 };
                    should_save = true;
                }
            });

            // Konum Secici (Tam genislikte esit 3 buton)
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, 22.0],
                    egui::Label::new(RichText::new("Konum").color(COLOR_TEXT_MUTED)),
                );
                let spacing = ui.spacing().item_spacing.x;
                let seg_w = ((ui.available_width() - spacing * 2.0) / 3.0).max(32.0);

                let is_top = config.overlay.text_align_y < 0.25;
                let is_mid =
                    config.overlay.text_align_y >= 0.25 && config.overlay.text_align_y <= 0.75;
                let is_bot = config.overlay.text_align_y > 0.75;

                for (active, label, y_val) in
                    [(is_top, "Üst", 0.0), (is_mid, "Orta", 0.5), (is_bot, "Alt", 1.0)]
                {
                    let btn = egui::Button::new(RichText::new(label).color(if active {
                        COLOR_TEXT_BRIGHT
                    } else {
                        COLOR_TEXT_NORMAL
                    }))
                    .fill(if active {
                        COLOR_ACCENT_BLUE
                    } else {
                        Color32::from_rgb(0x2d, 0x2d, 0x2d)
                    });
                    if ui.add_sized([seg_w, 22.0], btn).clicked() {
                        config.overlay.text_align_x = 0.5;
                        config.overlay.text_align_y = y_val;
                        should_save = true;
                    }
                }
            });

            // Yazi Boyutu
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, 22.0],
                    egui::Label::new(RichText::new("Boyut").color(COLOR_TEXT_MUTED)),
                );
                ui.style_mut().spacing.slider_width = (ui.available_width() - 52.0).max(50.0);
                if ui
                    .add(
                        egui::Slider::new(&mut config.overlay.font_size, 14.0..=48.0)
                            .step_by(1.0)
                            .suffix(" pt"),
                    )
                    .changed()
                {
                    should_save = true;
                }
            });
        });

        if should_save {
            self.save_config(config);
        }
    }

    fn render_right_column(
        &mut self,
        ui: &mut Ui,
        config: &mut AppConfig,
        state: &DashboardState,
        toggle_running: &mut bool,
        test_trigger: &mut Option<(usize, String)>,
        clear_subtitle_trigger: &mut bool,
    ) {
        // Sag Alt Komut Cubugunu en alta sabitle (boylece sekmeler degistiginde asla ziplayip kaymaz)
        egui::TopBottomPanel::bottom("right_bottom_cmd_bar")
            .exact_height(30.0)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 0,
                right: 0,
                top: 4,
                bottom: 0,
            }))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    let tabs = [
                        (ActiveTab::Dashboard, "Çeviri", 68.0),
                        (ActiveTab::DeepLPool, "DeepL (10)", 84.0),
                        (ActiveTab::OverlaySettings, "Ayarlar", 68.0),
                    ];

                    for (tab, label, w) in tabs {
                        let selected = self.active_tab == tab;
                        let btn = egui::Button::new(RichText::new(label).color(if selected {
                            COLOR_TEXT_BRIGHT
                        } else {
                            COLOR_TEXT_NORMAL
                        }))
                        .fill(if selected {
                            COLOR_ACCENT_BLUE
                        } else {
                            Color32::from_rgb(0x2d, 0x2d, 0x2d)
                        });

                        if ui.add_sized([w, 25.0], btn).clicked() {
                            if tab == ActiveTab::OverlaySettings && self.active_tab != tab {
                                self.cached_ocr_lang = None;
                            }
                            self.active_tab = tab;
                        }
                    }

                    let (run_label, run_fill, run_stroke) = if state.is_running {
                        (
                            "Durdur",
                            Color32::from_rgb(0xa1, 0x26, 0x0d),
                            Color32::from_rgb(0xd8, 0x3b, 0x1e),
                        )
                    } else {
                        (
                            "Başlat",
                            COLOR_ACCENT_BLUE,
                            Color32::from_rgb(0x33, 0x99, 0xff),
                        )
                    };

                    let run_btn = egui::Button::new(RichText::new(run_label).color(Color32::WHITE))
                        .fill(run_fill)
                        .stroke(Stroke::new(1.0_f32, run_stroke));

                    if ui
                        .add_sized([ui.available_width(), 25.0], run_btn)
                        .clicked()
                    {
                        *toggle_running = true;
                    }
                });
            });

        // Ust Kisim: Secili Sekmenin GroupBox'i (Kalan tum alani doldurur)
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| match self.active_tab {
                ActiveTab::Dashboard => {
                    win32_groupbox(ui, "Çeviri", |ui| {
                        let active_err = state
                            .last_error
                            .filter(|s| !s.trim().is_empty())
                            .or(self.last_save_error.as_deref());
                        let err_reserve = if active_err.is_some() { 22.0 } else { 0.0 };
                        let avail_h = ui.available_height();
                        let box_h = ((avail_h - 48.0 - err_reserve) * 0.5).max(38.0);

                        if let Some(err_msg) = active_err {
                            ui.label(
                                RichText::new(format!("Hata: {}", err_msg)).color(COLOR_STATUS_ERR),
                            );
                        }

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("İngilizce").color(COLOR_TEXT_MUTED));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Temizle").clicked() {
                                        *clear_subtitle_trigger = true;
                                    }
                                },
                            );
                        });

                        let mut orig = state.original_text.to_string();
                        ui.add_sized(
                            [ui.available_width(), box_h],
                            egui::TextEdit::multiline(&mut orig)
                                .text_color(COLOR_TEXT_NORMAL)
                                .interactive(false),
                        );

                        ui.label(RichText::new("Türkçe").color(COLOR_TEXT_MUTED));

                        let mut trans = state.translated_text.to_string();
                        ui.add_sized(
                            [ui.available_width(), box_h],
                            egui::TextEdit::multiline(&mut trans)
                                .text_color(COLOR_TEXT_BRIGHT)
                                .interactive(false),
                        );
                    });
                }
                ActiveTab::DeepLPool => {
                    self.key_manager_view.render(ui, config, test_trigger);
                }
                ActiveTab::OverlaySettings => {
                    self.render_settings_box(ui, config, state.monitors);
                }
            });
    }

    fn render_settings_box(
        &mut self,
        ui: &mut Ui,
        config: &mut AppConfig,
        monitors: &[MonitorInfo],
    ) {
        let ocr_status = self
            .cached_ocr_lang
            .get_or_insert_with(|| {
                WinMediaOcr::new(&config.source_lang)
                    .map(|engine| engine.current_language().to_string())
            })
            .clone();

        let mut test_running = false;
        if let Some(ref mut child) = self.test_window_child {
            match child.try_wait() {
                Ok(None) => test_running = true,
                _ => self.test_window_child = None,
            }
        }

        let mut changed = false;
        win32_groupbox(ui, "Ayarlar", |ui| {
            let label_w = 120.0;
            ui.spacing_mut().item_spacing.y = 7.0;

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 22.0],
                            egui::Label::new(
                                RichText::new("Arka Plan Opaklığı").color(COLOR_TEXT_MUTED),
                            ),
                        );
                        let mut pct = (config.overlay.bg_opacity * 100.0).round() as u32;
                        ui.style_mut().spacing.slider_width =
                            (ui.available_width() - 55.0).max(60.0);
                        if ui
                            .add(egui::Slider::new(&mut pct, 0..=100).suffix(" %"))
                            .changed()
                        {
                            config.overlay.bg_opacity = pct as f32 / 100.0;
                            changed = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 22.0],
                            egui::Label::new(RichText::new("Renkler").color(COLOR_TEXT_MUTED)),
                        );
                        ui.label(RichText::new("Yazı").color(COLOR_TEXT_NORMAL));
                        if ui
                            .color_edit_button_srgb(&mut config.overlay.text_color_rgb)
                            .changed()
                        {
                            changed = true;
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new("Zemin").color(COLOR_TEXT_NORMAL));
                        if ui
                            .color_edit_button_srgb(&mut config.overlay.bg_color_rgb)
                            .changed()
                        {
                            changed = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Sıfırla").clicked() {
                                config.overlay.text_color_rgb = [255, 255, 255];
                                config.overlay.bg_color_rgb = [18, 18, 18];
                                changed = true;
                            }
                        });
                    });

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 22.0],
                            egui::Label::new(
                                RichText::new("Değişim Hassasiyeti").color(COLOR_TEXT_MUTED),
                            ),
                        );
                        let mut diff_pct = (config.pixel_diff_threshold * 100.0).clamp(0.5, 10.0);
                        ui.style_mut().spacing.slider_width =
                            (ui.available_width() - 58.0).max(60.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut diff_pct, 0.5..=10.0)
                                    .step_by(0.5)
                                    .suffix(" %"),
                            )
                            .on_hover_text(
                                "Yakalanan bölgede yeni OCR taramasını tetikleyen minimum piksel değişim oranı.",
                            )
                            .changed()
                        {
                            config.pixel_diff_threshold = (diff_pct / 100.0).clamp(0.005, 0.10);
                            changed = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 22.0],
                            egui::Label::new(
                                RichText::new("Silme Gecikmesi").color(COLOR_TEXT_MUTED),
                            ),
                        );
                        ui.style_mut().spacing.slider_width =
                            (ui.available_width() - 62.0).max(60.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut config.clear_delay_ms, 50..=1500)
                                    .step_by(50.0)
                                    .suffix(" ms"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 22.0],
                            egui::Label::new(
                                RichText::new("Tarama Hızı").color(COLOR_TEXT_MUTED),
                            ),
                        );
                        ui.style_mut().spacing.slider_width =
                            (ui.available_width() - 62.0).max(60.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut config.capture_interval_ms, 50..=500)
                                    .step_by(10.0)
                                    .suffix(" ms"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 22.0],
                            egui::Label::new(
                                RichText::new("Maks. Kalma").color(COLOR_TEXT_MUTED),
                            ),
                        );
                        ui.style_mut().spacing.slider_width =
                            (ui.available_width() - 55.0).max(60.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut config.max_hold_timeout_secs, 2..=15)
                                    .suffix(" sn"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(
                                &mut config.auto_clear_subtitles,
                                "Altyazı bitince ekrandan otomatik sil",
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });

                    ui.separator();

                    ui.horizontal(|ui| {
                        match &ocr_status {
                            Ok(lang_tag) => {
                                let req_prefix = config.source_lang.trim().to_ascii_lowercase();
                                let matches_req = req_prefix.is_empty()
                                    || lang_tag.to_ascii_lowercase().starts_with(&req_prefix);
                                if matches_req {
                                    ui.label(
                                        RichText::new(format!("Windows OCR: {} Hazır", lang_tag))
                                            .color(COLOR_STATUS_OK),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Windows OCR: {} (Yedek)",
                                            lang_tag
                                        ))
                                        .color(COLOR_STATUS_WARN),
                                    );
                                }
                            }
                            Err(_) => {
                                ui.label(
                                    RichText::new("Windows OCR: Dil Paketi Eksik")
                                        .color(COLOR_STATUS_WARN),
                                );
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn_lbl = if test_running {
                                "Testi Kapat"
                            } else {
                                "Test Penceresi"
                            };
                            if ui.button(btn_lbl).clicked() {
                                if test_running {
                                    if let Some(ref mut child) = self.test_window_child {
                                        let _ = child.kill();
                                        let _ = child.wait();
                                    }
                                    self.test_window_child = None;
                                } else if let Ok(exe_path) = std::env::current_exe() {
                                    match Command::new(exe_path).arg("--game-window").spawn() {
                                        Ok(child) => {
                                            self.test_window_child = Some(child);
                                            self.last_save_error = None;
                                        }
                                        Err(err) => {
                                            self.last_save_error =
                                                Some(format!("Test penceresi açılamadı: {}", err));
                                        }
                                    }
                                }
                            }
                        });
                    });

                    if test_running {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Test penceresi açık (1080p ROI ile uyumlu).")
                                    .color(COLOR_TEXT_MUTED),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Testi Hedefle").clicked() {
                                    let (mon_x, mon_y, mon_w, mon_h, mon_scale) =
                                        target_monitor_geom(
                                            monitors,
                                            config.target_monitor_index,
                                            ui.ctx().pixels_per_point().max(1.0),
                                        );
                                    let roi = preset_roi_for_monitor(
                                        SubtitleRoi {
                                            x: 360,
                                            y: 860,
                                            width: 1200,
                                            height: 180,
                                        },
                                        (1920, 1080),
                                        (mon_w, mon_h),
                                    );
                                    config.target_window_title =
                                        Some("PS5 Oyun Ekrani Simulatoru".to_string());
                                    config.overlay.window_x =
                                        (mon_x as f32 + roi.x as f32) / mon_scale;
                                    config.overlay.window_y =
                                        (mon_y as f32 + roi.y as f32) / mon_scale;
                                    config.overlay.window_w =
                                        (roi.width as f32 / mon_scale).max(300.0);
                                    config.overlay.window_h =
                                        (roi.height as f32 / mon_scale).max(90.0);
                                    config.roi = roi;
                                    changed = true;
                                }
                            });
                        });
                    }
                });
        });

        if changed {
            self.save_config(config);
        }
    }

    fn render_status_bar(&self, ui: &mut Ui, config: &AppConfig, state: &DashboardState) {
        ui.horizontal(|ui| {
            let has_err = state.last_error.is_some_and(|s| !s.trim().is_empty());
            let status_label = if state.is_running && has_err {
                RichText::new("Çalışıyor (Uyarı)").color(COLOR_STATUS_WARN)
            } else if state.is_running {
                RichText::new("Çalışıyor").color(COLOR_STATUS_OK)
            } else if has_err {
                RichText::new("Hata").color(COLOR_STATUS_ERR)
            } else {
                RichText::new("Hazır").color(COLOR_TEXT_MUTED)
            };
            ui.label(status_label);
            ui.label(
                RichText::new(format!(
                    "| ROI: {}, {} ({}x{})",
                    config.roi.x, config.roi.y, config.roi.width, config.roi.height
                ))
                .color(COLOR_TEXT_MUTED),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let total_ms = state.ocr_latency_ms + state.trans_latency_ms;
                let engine_str = if state.last_engine_used.is_empty() {
                    match config.preferred_engine {
                        PreferredEngine::DeepLFirst => "DeepL + Google",
                        PreferredEngine::GoogleOnly => "Google",
                        PreferredEngine::DeepLOnly => "DeepL",
                    }
                } else {
                    state.last_engine_used
                };
                ui.label(
                    RichText::new(format!("{} | {} ms", engine_str, total_ms))
                        .color(COLOR_TEXT_MUTED),
                );
            });
        });
    }
}
