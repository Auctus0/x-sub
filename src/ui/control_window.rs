use crate::capture::{MonitorInfo, WindowInfo};
use crate::config::{AppConfig, PreferredEngine, SubtitleRoi};
use crate::ocr::WinMediaOcr;
use crate::theme::{
    win32_groupbox, COLOR_ACCENT_BLUE, COLOR_BG_STATUS, COLOR_BORDER_CARD, COLOR_STATUS_OK,
    COLOR_STATUS_WARN, COLOR_TEXT_BRIGHT, COLOR_TEXT_MUTED, COLOR_TEXT_NORMAL,
};
use crate::ui::key_manager_view::KeyManagerView;
use egui::{Color32, RichText, Stroke, Ui};
use std::process::Command;

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum ActiveTab {
    Dashboard,
    DeepLPool,
    OverlaySettings,
}

pub struct ControlWindow {
    pub active_tab: ActiveTab,
    pub key_manager_view: KeyManagerView,
}

impl Default for ControlWindow {
    fn default() -> Self {
        Self {
            active_tab: ActiveTab::Dashboard,
            key_manager_view: KeyManagerView::default(),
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
    pub windows: &'a [WindowInfo],
}

impl ControlWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        ui: &mut Ui,
        config: &mut AppConfig,
        state: &DashboardState,
        toggle_running: &mut bool,
        open_roi_selector: &mut bool,
        test_trigger: &mut Option<(usize, String)>,
        clear_subtitle_trigger: &mut bool,
    ) {
        ui.vertical(|ui| {
            // Varyant 4: Sol-Sag Cift Panelli Win32 GroupBox Duzeni
            ui.columns(2, |cols| {
                // SOL SUTUN: Kaynak + Bolge ve Katman
                self.render_left_column(&mut cols[0], config, state, open_roi_selector);

                // SAG SUTUN: Aktif Gorunum (Ceviri / DeepL / Ayarlar) + Alt Komut Butonlari
                self.render_right_column(
                    &mut cols[1],
                    config,
                    state,
                    toggle_running,
                    test_trigger,
                    clear_subtitle_trigger,
                );
            });

            ui.add_space(4.0);

            // Alt Durum Cubugu (Win32 StatusBar)
            self.render_status_bar(ui, config, state);
        });
    }

    fn render_left_column(
        &self,
        ui: &mut Ui,
        config: &mut AppConfig,
        state: &DashboardState,
        open_roi_selector: &mut bool,
    ) {
        ui.vertical(|ui| {
            // 1. GroupBox: Kaynak
            win32_groupbox(ui, "Kaynak", |ui| {
                egui::Grid::new("win32_source_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Ekran").color(COLOR_TEXT_MUTED));
                        let current_monitor_name = state
                            .monitors
                            .get(config.target_monitor_index)
                            .map(|m| format!("#{} ({}x{})", m.index, m.width, m.height))
                            .unwrap_or_else(|| "#0".to_string());

                        egui::ComboBox::from_id_salt("monitor_select")
                            .width(ui.available_width())
                            .selected_text(current_monitor_name)
                            .show_ui(ui, |ui| {
                                for m in state.monitors {
                                    let label =
                                        format!("#{} {} ({}x{})", m.index, m.name, m.width, m.height);
                                    if ui
                                        .selectable_value(
                                            &mut config.target_monitor_index,
                                            m.index,
                                            label,
                                        )
                                        .clicked()
                                    {
                                        config.target_window_title = None;
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label(RichText::new("Pencere").color(COLOR_TEXT_MUTED));
                        let raw_win_name = config
                            .target_window_title
                            .as_deref()
                            .unwrap_or("Tam Ekran");
                        let short_win_name = if raw_win_name.chars().count() > 18 {
                            format!("{}...", raw_win_name.chars().take(16).collect::<String>())
                        } else {
                            raw_win_name.to_string()
                        };

                        egui::ComboBox::from_id_salt("window_select")
                            .width(ui.available_width())
                            .selected_text(short_win_name)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        config.target_window_title.is_none(),
                                        "Tam Ekran",
                                    )
                                    .clicked()
                                {
                                    config.target_window_title = None;
                                }
                                for w in state.windows {
                                    let is_sel =
                                        config.target_window_title.as_ref() == Some(&w.title);
                                    if ui.selectable_label(is_sel, &w.title).clicked() {
                                        config.target_window_title = Some(w.title.clone());
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label(RichText::new("Motor").color(COLOR_TEXT_MUTED));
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
                                    let _ = config.save();
                                }
                                if ui
                                    .selectable_value(
                                        &mut config.preferred_engine,
                                        PreferredEngine::GoogleOnly,
                                        "Google Translate",
                                    )
                                    .clicked()
                                {
                                    let _ = config.save();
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
                                    let _ = config.save();
                                }
                            });
                        ui.end_row();
                    });
            });

            ui.add_space(4.0);

            // 2. GroupBox: Bolge ve Katman
            win32_groupbox(ui, "Bölge ve Katman", |ui| {
                if ui
                    .add_sized(
                        [ui.available_width(), 24.0],
                        egui::Button::new(RichText::new("Altyazı Alanı Seç").color(COLOR_TEXT_BRIGHT)),
                    )
                    .clicked()
                {
                    *open_roi_selector = true;
                }

                let ppp = ui.ctx().pixels_per_point().max(1.0);
                ui.horizontal(|ui| {
                    let btn_w = (ui.available_width() - 12.0) / 3.0;
                    if ui
                        .add_sized([btn_w, 22.0], egui::Button::new("1080p"))
                        .clicked()
                    {
                        config.roi = SubtitleRoi {
                            x: 360,
                            y: 860,
                            width: 1200,
                            height: 180,
                        };
                        config.overlay.window_x = 360.0 / ppp;
                        config.overlay.window_y = 860.0 / ppp;
                        config.overlay.window_w = 1200.0 / ppp;
                        config.overlay.window_h = (180.0 / ppp).max(90.0);
                        let _ = config.save();
                    }
                    if ui
                        .add_sized([btn_w, 22.0], egui::Button::new("1440p"))
                        .clicked()
                    {
                        config.roi = SubtitleRoi {
                            x: 480,
                            y: 1150,
                            width: 1600,
                            height: 240,
                        };
                        config.overlay.window_x = 480.0 / ppp;
                        config.overlay.window_y = 1150.0 / ppp;
                        config.overlay.window_w = 1600.0 / ppp;
                        config.overlay.window_h = (240.0 / ppp).max(90.0);
                        let _ = config.save();
                    }
                    if ui
                        .add_sized([btn_w, 22.0], egui::Button::new("Şeffaf"))
                        .clicked()
                    {
                        config.overlay.bg_opacity = 0.0;
                        let _ = config.save();
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Konum").color(COLOR_TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_bottom = (config.overlay.text_align_y - 1.0).abs() < 0.15;
                        let is_mid = (config.overlay.text_align_y - 0.5).abs() < 0.15;
                        let is_top = config.overlay.text_align_y < 0.15;

                        if ui.selectable_label(is_bottom, "Alt").clicked() {
                            config.overlay.text_align_x = 0.5;
                            config.overlay.text_align_y = 1.0;
                            let _ = config.save();
                        }
                        if ui.selectable_label(is_mid, "Orta").clicked() {
                            config.overlay.text_align_x = 0.5;
                            config.overlay.text_align_y = 0.5;
                            let _ = config.save();
                        }
                        if ui.selectable_label(is_top, "Üst").clicked() {
                            config.overlay.text_align_x = 0.5;
                            config.overlay.text_align_y = 0.0;
                            let _ = config.save();
                        }
                    });
                });

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Boyut").color(COLOR_TEXT_MUTED));
                    ui.style_mut().spacing.slider_width = ui.available_width() - 55.0;
                    if ui
                        .add(egui::Slider::new(&mut config.overlay.font_size, 14.0..=48.0).text("pt"))
                        .changed()
                    {
                        let _ = config.save();
                    }
                });
            });
        });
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
        ui.vertical(|ui| {
            match self.active_tab {
                ActiveTab::Dashboard => {
                    win32_groupbox(ui, "Çeviri", |ui| {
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
                            [ui.available_width(), 56.0],
                            egui::TextEdit::multiline(&mut orig)
                                .text_color(COLOR_TEXT_NORMAL)
                                .interactive(false),
                        );

                        ui.label(RichText::new("Türkçe").color(COLOR_TEXT_MUTED));

                        let mut trans = state.translated_text.to_string();
                        ui.add_sized(
                            [ui.available_width(), 68.0],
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
                    self.render_settings_box(ui, config);
                }
            }

            ui.add_space(4.0);

            // Sag Alt Komut Satiri: [Ceviri] [DeepL (10)] [Ayarlar] [Baslat / Durdur]
            ui.horizontal(|ui| {
                let tabs = [
                    (ActiveTab::Dashboard, "Çeviri"),
                    (ActiveTab::DeepLPool, "DeepL (10)"),
                    (ActiveTab::OverlaySettings, "Ayarlar"),
                ];

                for (tab, label) in tabs {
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

                    if ui.add_sized([74.0, 25.0], btn).clicked() {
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
    }

    fn render_settings_box(&self, ui: &mut Ui, config: &mut AppConfig) {
        let mut changed = false;
        win32_groupbox(ui, "Ayarlar", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Arka Plan Opaklığı").color(COLOR_TEXT_MUTED));
                let mut pct = (config.overlay.bg_opacity * 100.0) as u32;
                if ui.add(egui::Slider::new(&mut pct, 0..=100).text("%")).changed() {
                    config.overlay.bg_opacity = pct as f32 / 100.0;
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut config.auto_clear_subtitles, "Otomatik Silme")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut config.clear_delay_ms, 50..=1500).text("ms"))
                    .changed()
                {
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label(RichText::new("Tarama Hızı").color(COLOR_TEXT_MUTED));
                if ui
                    .add(egui::Slider::new(&mut config.capture_interval_ms, 50..=500).text("ms"))
                    .changed()
                {
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label(RichText::new("Maks. Kalma").color(COLOR_TEXT_MUTED));
                if ui
                    .add(egui::Slider::new(&mut config.max_hold_timeout_secs, 2..=15).text("sn"))
                    .changed()
                {
                    changed = true;
                }
            });

            ui.separator();

            ui.horizontal(|ui| {
                let available_langs = WinMediaOcr::get_available_languages();
                let has_english = available_langs
                    .iter()
                    .any(|l| l.to_lowercase().starts_with("en"));

                if has_english {
                    ui.label(RichText::new("OCR: en-US Hazır").color(COLOR_STATUS_OK));
                } else {
                    ui.label(RichText::new("OCR: en-US Eksik").color(COLOR_STATUS_WARN));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Test Penceresi").clicked() {
                        if let Ok(exe_path) = std::env::current_exe() {
                            let _ = Command::new(exe_path).arg("--game-window").spawn();
                        }
                    }
                });
            });
        });

        if changed {
            let _ = config.save();
        }
    }

    fn render_status_bar(&self, ui: &mut Ui, config: &AppConfig, state: &DashboardState) {
        egui::Frame::NONE
            .fill(COLOR_BG_STATUS)
            .stroke(Stroke::new(1.0_f32, COLOR_BORDER_CARD))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let status_label = if state.is_running {
                        RichText::new("Çalışıyor").color(COLOR_STATUS_OK)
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
            });
    }
}
