use crate::config::{AppConfig, KeyStatus, MAX_DEEPL_KEYS};
use crate::theme::{
    win32_groupbox, COLOR_STATUS_ERR, COLOR_STATUS_OK, COLOR_STATUS_WARN, COLOR_TEXT_MUTED,
    COLOR_TEXT_NORMAL,
};
use egui::{RichText, Sense, Ui};

pub struct KeyManagerView {
    pub show_raw_keys: [bool; MAX_DEEPL_KEYS],
    pub test_result_message: Option<(usize, Result<String, String>)>,
    pub last_save_error: Option<String>,
}

impl Default for KeyManagerView {
    fn default() -> Self {
        Self {
            show_raw_keys: [false; MAX_DEEPL_KEYS],
            test_result_message: None,
            last_save_error: None,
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
            let extra_h = if self.test_result_message.is_some() || self.last_save_error.is_some() {
                24.0
            } else {
                4.0
            };
            let scroll_h = (ui.available_height() - extra_h).max(120.0);
            egui::ScrollArea::vertical()
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut should_save = false;
                    let mut new_active_index: Option<usize> = None;
                    let mut cleared_active = false;
                    for i in 0..config.deepl_keys.len() {
                        let is_active = i == config.active_key_index;
                        let key_entry = &mut config.deepl_keys[i];

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.spacing_mut().button_padding = egui::vec2(4.0, 3.0);

                            let slot_color = if is_active {
                                COLOR_STATUS_OK
                            } else {
                                COLOR_TEXT_MUTED
                            };
                            if ui
                                .add_sized(
                                    [22.0, 21.0],
                                    egui::SelectableLabel::new(
                                        is_active,
                                        RichText::new(format!("#{}", i + 1)).color(slot_color),
                                    ),
                                )
                                .on_hover_text("Aktif başlangıç anahtarı olarak seç")
                                .clicked()
                            {
                                new_active_index = Some(i);
                                should_save = true;
                            }

                            let label_resp = ui.add_sized(
                                [44.0, 21.0],
                                egui::TextEdit::singleline(&mut key_entry.label)
                                    .hint_text(format!("Slot {}", i + 1)),
                            );
                            if label_resp.lost_focus() {
                                should_save = true;
                            }

                            // Sabit sutunlar: 22 + 44 + 44 + 44 + 32 + 24 + (6 * 4 = 24) = 234px
                            let key_w = (ui.available_width() - 238.0).max(36.0);
                            let show_raw = self.show_raw_keys.get(i).copied().unwrap_or(false);
                            let key_resp = ui.add_sized(
                                [key_w, 21.0],
                                egui::TextEdit::singleline(&mut key_entry.key)
                                    .password(!show_raw)
                                    .hint_text("API Anahtarı"),
                            );
                            if key_resp.changed() {
                                key_entry.status = KeyStatus::Untested;
                                key_entry.characters_used = 0;
                                if self
                                    .test_result_message
                                    .as_ref()
                                    .is_some_and(|(idx, _)| *idx == i)
                                {
                                    self.test_result_message = None;
                                }
                            }
                            if key_resp.lost_focus() {
                                let trimmed = key_entry.key.trim().to_string();
                                if trimmed != key_entry.key {
                                    key_entry.key = trimmed;
                                }
                                should_save = true;
                            }

                            let toggle_lbl = if show_raw { "Gizle" } else { "Göster" };
                            if ui.add_sized([44.0, 21.0], egui::Button::new(toggle_lbl)).clicked() {
                                if let Some(flag) = self.show_raw_keys.get_mut(i) {
                                    *flag = !*flag;
                                }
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
                                [44.0, 21.0],
                                egui::Label::new(RichText::new(status_text).color(status_color))
                                    .sense(Sense::hover()),
                            )
                            .on_hover_text(format!(
                                "Durum: {}\nKullanılan: {} karakter",
                                key_entry.status.as_str(),
                                key_entry.characters_used
                            ));

                            let is_empty = key_entry.key.trim().is_empty();
                            if ui
                                .add_enabled_ui(!is_empty, |ui| {
                                    ui.add_sized([32.0, 21.0], egui::Button::new("Test"))
                                })
                                .inner
                                .clicked()
                            {
                                *test_trigger = Some((i, key_entry.key.trim().to_string()));
                            }
                            if ui
                                .add_enabled_ui(!is_empty, |ui| {
                                    ui.add_sized([24.0, 21.0], egui::Button::new("Sil"))
                                })
                                .inner
                                .clicked()
                            {
                                key_entry.key.clear();
                                key_entry.status = KeyStatus::Untested;
                                key_entry.characters_used = 0;
                                if is_active {
                                    cleared_active = true;
                                }
                                if let Some(flag) = self.show_raw_keys.get_mut(i) {
                                    *flag = false;
                                }
                                if self
                                    .test_result_message
                                    .as_ref()
                                    .is_some_and(|(idx, _)| *idx == i)
                                {
                                    self.test_result_message = None;
                                }
                                should_save = true;
                            }
                        });
                    }
                    if let Some(new_idx) = new_active_index {
                        config.active_key_index = new_idx;
                        for (j, k) in config.deepl_keys.iter_mut().enumerate() {
                            if j != new_idx && k.status == KeyStatus::Active {
                                k.status = KeyStatus::Ready;
                            } else if j == new_idx && k.status == KeyStatus::Ready {
                                k.status = KeyStatus::Active;
                            }
                        }
                    } else if cleared_active {
                        let next_filled = config
                            .deepl_keys
                            .iter()
                            .position(|k| !k.key.trim().is_empty())
                            .unwrap_or(0);
                        config.active_key_index = next_filled;
                    }
                    if should_save {
                        self.last_save_error = config.save().err();
                    }
                });

            if let Some((slot_idx, res)) = &self.test_result_message {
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
            if let Some(save_err) = &self.last_save_error {
                ui.label(
                    RichText::new(format!("Ayar kaydedilemedi: {}", save_err))
                        .color(COLOR_STATUS_ERR),
                );
            }
        });
    }
}
