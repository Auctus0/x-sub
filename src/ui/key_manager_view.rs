use crate::config::{AppConfig, KeyStatus, MAX_DEEPL_KEYS};
use crate::theme::{
    win32_groupbox, COLOR_STATUS_ERR, COLOR_STATUS_OK, COLOR_STATUS_WARN, COLOR_TEXT_MUTED,
    COLOR_TEXT_NORMAL,
};
use egui::{RichText, Ui};

pub struct KeyManagerView {
    pub show_raw_keys: [bool; MAX_DEEPL_KEYS],
    pub test_result_message: Option<(usize, Result<String, String>)>,
}

impl Default for KeyManagerView {
    fn default() -> Self {
        Self {
            show_raw_keys: [false; MAX_DEEPL_KEYS],
            test_result_message: None,
        }
    }
}

impl KeyManagerView {
    pub fn render(
        &mut self,
        ui: &mut Ui,
        config: &mut AppConfig,
        test_trigger: &mut Option<(usize, String)>,
    ) {
        win32_groupbox(ui, "DeepL Anahtarları (10)", |ui| {
            egui::ScrollArea::vertical()
                .max_height(185.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut should_save = false;
                    for i in 0..config.deepl_keys.len() {
                        let is_active = i == config.active_key_index;
                        let key_entry = &mut config.deepl_keys[i];

                        ui.horizontal(|ui| {
                            let slot_color = if is_active {
                                COLOR_STATUS_OK
                            } else {
                                COLOR_TEXT_MUTED
                            };
                            ui.add_sized(
                                [24.0, 21.0],
                                egui::Label::new(
                                    RichText::new(format!("#{}", i + 1)).color(slot_color),
                                ),
                            );

                            if ui
                                .add_sized(
                                    [62.0, 21.0],
                                    egui::TextEdit::singleline(&mut key_entry.label)
                                        .hint_text(format!("Slot {}", i + 1)),
                                )
                                .changed()
                            {
                                should_save = true;
                            }

                            let show_raw = self.show_raw_keys[i];
                            if ui
                                .add_sized(
                                    [130.0, 21.0],
                                    egui::TextEdit::singleline(&mut key_entry.key)
                                        .password(!show_raw)
                                        .hint_text("API Anahtarı"),
                                )
                                .changed()
                            {
                                should_save = true;
                            }

                            let toggle_lbl = if show_raw { "Gizle" } else { "Göster" };
                            if ui.button(toggle_lbl).clicked() {
                                self.show_raw_keys[i] = !self.show_raw_keys[i];
                            }

                            let (status_text, status_color) = match key_entry.status {
                                KeyStatus::Active => ("Aktif", COLOR_STATUS_OK),
                                KeyStatus::Ready => ("Hazır", COLOR_TEXT_NORMAL),
                                KeyStatus::QuotaExceeded => ("Kota", COLOR_STATUS_WARN),
                                KeyStatus::InvalidAuth => ("Hatalı", COLOR_STATUS_ERR),
                                KeyStatus::NetworkError => ("Ağ", COLOR_STATUS_ERR),
                                KeyStatus::Untested => {
                                    if key_entry.key.trim().is_empty() {
                                        ("Boş", COLOR_TEXT_MUTED)
                                    } else {
                                        ("Bekliyor", COLOR_TEXT_MUTED)
                                    }
                                }
                            };
                            ui.add_sized(
                                [48.0, 21.0],
                                egui::Label::new(RichText::new(status_text).color(status_color)),
                            );

                            let is_empty = key_entry.key.trim().is_empty();
                            if ui.add_enabled(!is_empty, egui::Button::new("Test")).clicked() {
                                *test_trigger = Some((i, key_entry.key.clone()));
                            }
                            if ui.add_enabled(!is_empty, egui::Button::new("Sil")).clicked() {
                                key_entry.key.clear();
                                key_entry.status = KeyStatus::Untested;
                                key_entry.characters_used = 0;
                                should_save = true;
                            }
                        });
                    }
                    if should_save {
                        let _ = config.save();
                    }
                });

            if let Some((slot_idx, res)) = &self.test_result_message {
                ui.add_space(2.0);
                match res {
                    Ok(msg) => {
                        ui.label(
                            RichText::new(format!("#{}: {}", slot_idx + 1, msg))
                                .color(COLOR_STATUS_OK),
                        );
                    }
                    Err(err) => {
                        ui.label(
                            RichText::new(format!("#{}: {}", slot_idx + 1, err))
                                .color(COLOR_STATUS_ERR),
                        );
                    }
                }
            }
        });
    }
}
