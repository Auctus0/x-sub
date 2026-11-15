use crate::capture::{MonitorInfo, ScreenCapture, WindowInfo};
use crate::config::{AppConfig, KeyStatus, OverlayConfig};
use crate::ocr::{
    calculate_image_diff, calculate_text_similarity, clean_ocr_text_for_lang, compute_dhash,
    enhance_and_upscale_for_ocr, hamming_distance, has_bright_background_glare,
    isolate_subtitle_for_ocr, AntiGarbageFilter, WinMediaOcr,
};
use crate::theme::apply_minimal_dark_theme;
use crate::translation::TranslationPool;
use crate::ui::{ControlWindow, DashboardState, RoiSelectorView, SubtitleOverlay};
use crossbeam_channel::{unbounded, Receiver, RecvError, Sender, TryRecvError};
use eframe::egui;
use image::RgbaImage;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub enum WorkerCommand {
    UpdateConfig(AppConfig),
    SetRunning(bool),
    ClearSubtitle,
    TestKey(usize, String),
    Shutdown,
}

pub enum WorkerEvent {
    SubtitleUpdate {
        original: String,
        translated: String,
        engine: String,
        ocr_ms: u64,
        trans_ms: u64,
    },
    SubtitleCleared,
    KeyStatusesUpdated {
        keys: Vec<(usize, KeyStatus, usize)>, // (index, status, characters_used)
        active_index: usize,
    },
    TestResult {
        slot: usize,
        key: String,
        characters_used: Option<usize>,
        result: Result<String, String>,
    },
    ErrorStatus(Option<String>),
}

pub struct XSubApp {
    config: AppConfig,
    control_window: ControlWindow,
    roi_selector: RoiSelectorView,
    is_roi_selector_open: bool,

    is_running: bool,
    original_text: String,
    translated_text: String,
    last_engine_used: String,
    ocr_latency_ms: u64,
    trans_latency_ms: u64,
    last_error: Option<String>,

    monitors: Vec<MonitorInfo>,
    windows: Vec<WindowInfo>,

    cmd_sender: Sender<WorkerCommand>,
    event_receiver: Receiver<WorkerEvent>,
    worker_handle: Option<JoinHandle<()>>,
}

impl Drop for XSubApp {
    fn drop(&mut self) {
        let _ = self.cmd_sender.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.worker_handle.take() {
            let _ = handle.join();
        }
    }
}

impl XSubApp {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        apply_minimal_dark_theme(&cc.egui_ctx);
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::Focus);

        let config = AppConfig::load();
        let monitors = ScreenCapture::list_monitors();
        let windows = ScreenCapture::list_windows();

        let (cmd_tx, cmd_rx) = unbounded::<WorkerCommand>();
        let (evt_tx, evt_rx) = unbounded::<WorkerEvent>();

        // Arka plan isci is parcacigini (Worker Thread) baslat
        let worker_config = config.clone();
        let worker_handle = thread::spawn(move || {
            run_worker_thread(worker_config, cmd_rx, evt_tx);
        });

        Self {
            config,
            control_window: ControlWindow::default(),
            roi_selector: RoiSelectorView::default(),
            is_roi_selector_open: false,

            is_running: false,
            original_text: String::new(),
            translated_text: String::new(),
            last_engine_used: String::new(),
            ocr_latency_ms: 0,
            trans_latency_ms: 0,
            last_error: None,

            monitors,
            windows,

            cmd_sender: cmd_tx,
            event_receiver: evt_rx,
            worker_handle: Some(worker_handle),
        }
    }

    fn send_cmd(&mut self, cmd: WorkerCommand) {
        if self.cmd_sender.send(cmd).is_err() {
            self.is_running = false;
            self.last_error = Some("Arka plan is parcacigi beklenmedik sekilde sonlandi.".to_string());
        }
    }
}

impl eframe::App for XSubApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Color32::TRANSPARENT.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 1. Arka plandan gelen olaylari tuket
        let mut subtitle_updated = false;
        let mut force_worker_sync = false;
        while let Ok(evt) = self.event_receiver.try_recv() {
            match evt {
                WorkerEvent::SubtitleUpdate {
                    original,
                    translated,
                    engine,
                    ocr_ms,
                    trans_ms,
                } => {
                    self.original_text = original;
                    self.translated_text = translated;
                    self.last_engine_used = engine;
                    self.ocr_latency_ms = ocr_ms;
                    self.trans_latency_ms = trans_ms;
                    subtitle_updated = true;
                }
                WorkerEvent::SubtitleCleared => {
                    self.original_text.clear();
                    self.translated_text.clear();
                    subtitle_updated = true;
                }
                WorkerEvent::KeyStatusesUpdated { keys, active_index } => {
                    let mut changed = self.config.active_key_index != active_index;
                    self.config.active_key_index = active_index;
                    for (slot, status, chars) in keys {
                        if slot < self.config.deepl_keys.len() {
                            let entry = &mut self.config.deepl_keys[slot];
                            if entry.status != status || entry.characters_used != chars {
                                entry.status = status;
                                entry.characters_used = chars;
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        let _ = self.config.save();
                    }
                }
                WorkerEvent::TestResult {
                    slot,
                    key,
                    characters_used,
                    result,
                } => {
                    if slot < self.config.deepl_keys.len()
                        && self.config.deepl_keys[slot].key.trim() == key.trim()
                    {
                        let prev_status = self.config.deepl_keys[slot].status.clone();
                        let new_status = match &result {
                            Ok(_) => {
                                if self.config.active_key_index == slot {
                                    KeyStatus::Active
                                } else {
                                    KeyStatus::Ready
                                }
                            }
                            Err(msg) => {
                                if msg.contains("403") || msg.contains("Gecersiz") {
                                    KeyStatus::InvalidAuth
                                } else if msg.contains("456") || msg.contains("Kota") {
                                    KeyStatus::QuotaExceeded
                                } else if msg.contains("429") || msg.contains("Hiz Siniri") {
                                    if matches!(
                                        prev_status,
                                        KeyStatus::Active | KeyStatus::Ready | KeyStatus::Untested
                                    ) {
                                        prev_status
                                    } else {
                                        KeyStatus::Ready
                                    }
                                } else {
                                    KeyStatus::NetworkError
                                }
                            }
                        };
                        let chars_changed = characters_used
                            .is_some_and(|c| self.config.deepl_keys[slot].characters_used != c);
                        if let Some(c) = characters_used {
                            self.config.deepl_keys[slot].characters_used = c;
                        }
                        if self.config.deepl_keys[slot].status != new_status || chars_changed {
                            self.config.deepl_keys[slot].status = new_status;
                            let _ = self.config.save();
                            force_worker_sync = true;
                        }
                    }
                    self.control_window.key_manager_view.test_result_message = Some((slot, result));
                }
                WorkerEvent::ErrorStatus(err) => {
                    self.last_error = err;
                }
            }
        }

        let mut toggle_running = false;
        let mut open_roi_selector = false;
        let mut clear_subtitle = false;
        let mut test_trigger: Option<(usize, String)> = None;
        let prev_engine = self.config.preferred_engine;
        let prev_fallback = self.config.fallback_to_google;
        let prev_source_lang = self.config.source_lang.clone();
        let prev_target_lang = self.config.target_lang.clone();
        let prev_monitor = self.config.target_monitor_index;
        let prev_window = self.config.target_window_title.clone();
        let prev_auto_clear = self.config.auto_clear_subtitles;
        let prev_clear_delay = self.config.clear_delay_ms;
        let prev_max_hold = self.config.max_hold_timeout_secs;
        let prev_interval = self.config.capture_interval_ms;
        let prev_diff_threshold = self.config.pixel_diff_threshold;
        let prev_active_key = self.config.active_key_index;
        let prev_keys: Vec<(String, String, KeyStatus, usize)> = self
            .config
            .deepl_keys
            .iter()
            .map(|k| (k.key.clone(), k.label.clone(), k.status.clone(), k.characters_used))
            .collect();
        let prev_roi = (
            self.config.roi.x,
            self.config.roi.y,
            self.config.roi.width,
            self.config.roi.height,
        );
        let prev_overlay = self.config.overlay.clone();

        // 2. Ana Kontrol Penceresi Arayuzu
        let mut state = DashboardState {
            is_running: self.is_running,
            original_text: &self.original_text,
            translated_text: &self.translated_text,
            last_engine_used: &self.last_engine_used,
            ocr_latency_ms: self.ocr_latency_ms,
            trans_latency_ms: self.trans_latency_ms,
            last_error: self.last_error.as_deref(),
            monitors: &self.monitors,
            windows: &mut self.windows,
        };

        self.control_window.render(
            ctx,
            &mut self.config,
            &mut state,
            &mut toggle_running,
            &mut open_roi_selector,
            &mut test_trigger,
            &mut clear_subtitle,
        );

        // Buton etkilesimleri
        if clear_subtitle {
            self.original_text.clear();
            self.translated_text.clear();
            self.send_cmd(WorkerCommand::ClearSubtitle);
        }

        if toggle_running {
            self.is_running = !self.is_running;
            if !self.is_running {
                self.last_error = None;
            }
            self.send_cmd(WorkerCommand::SetRunning(self.is_running));
            self.send_cmd(WorkerCommand::UpdateConfig(self.config.clone()));
        }

        if open_roi_selector {
            self.monitors = ScreenCapture::list_monitors();
            let target_mon = self
                .monitors
                .get(self.config.target_monitor_index)
                .or_else(|| self.monitors.first())
                .cloned();
            self.roi_selector.set_target_monitor(target_mon.as_ref());
            let mon_scale = target_mon
                .as_ref()
                .map(|m| m.scale_factor.max(1.0))
                .unwrap_or_else(|| ctx.pixels_per_point().max(1.0));
            self.roi_selector.open_with_config(&self.config, mon_scale);
            self.is_roi_selector_open = true;
        }

        if let Some((slot, key)) = test_trigger {
            self.send_cmd(WorkerCommand::TestKey(slot, key));
        }

        // 3. Altyazi Overlay Penceresi (Secondary Viewport)
        // Calisirken veya duzenleme modundayken overlay penceresi aciktir
        let show_overlay = self.is_running || !self.config.overlay.is_locked;
        if show_overlay {
            let overlay_id = egui::ViewportId::from_hash_of("xsub_subtitle_overlay");
            let mut overlay_builder = egui::ViewportBuilder::default()
                .with_title("x-sub Altyazi Katmani")
                .with_inner_size([self.config.overlay.window_w, self.config.overlay.window_h])
                .with_position([self.config.overlay.window_x, self.config.overlay.window_y])
                .with_transparent(true)
                .with_decorations(false)
                .with_always_on_top();

            // Kilitliyken tiklamalari oyuna gecir;
            // kilitsizken calisiyor olsa bile konumlandirilabilsin ve boyutlandirilabilsin.
            if self.config.overlay.is_locked {
                overlay_builder = overlay_builder.with_mouse_passthrough(true);
            }

            let current_sub = self.translated_text.clone();
            ctx.show_viewport_immediate(overlay_id, overlay_builder, |ctx, _class| {
                // Windows'ta bu pencerenin DWM cam seffafligini aktiflestir (siyah arka plani onler)
                // ve kendi ekran yakalamamizda gorunmemesi icin WDA_EXCLUDEFROMCAPTURE (true) uygula
                prepare_transparent_overlay_window("x-sub Altyazi Katmani", true);

                if subtitle_updated {
                    ctx.request_repaint();
                }

                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
                    .show(ctx, |ui| {
                        SubtitleOverlay::render(ui, ctx, &mut self.config, &current_sub);
                    });
            });
        }

        // 4. ROI Secici Penceresi (Secili monitorun konumu ve DPI olcegiyle acilir)
        if self.is_roi_selector_open {
            let roi_id = egui::ViewportId::from_hash_of("xsub_roi_selector");
            let target_mon = self
                .monitors
                .get(self.config.target_monitor_index)
                .or_else(|| self.monitors.first())
                .cloned();
            self.roi_selector.set_target_monitor(target_mon.as_ref());

            let mon_scale = target_mon
                .as_ref()
                .map(|m| m.scale_factor.max(1.0))
                .unwrap_or_else(|| ctx.pixels_per_point().max(1.0));
            let (mon_x, mon_y, mon_w, mon_h) = target_mon
                .as_ref()
                .map(|m| {
                    (
                        m.x as f32 / mon_scale,
                        m.y as f32 / mon_scale,
                        (m.width as f32 / mon_scale).max(600.0),
                        (m.height as f32 / mon_scale).max(400.0),
                    )
                })
                .unwrap_or((0.0, 0.0, 1920.0 / mon_scale, 1080.0 / mon_scale));

            let roi_builder = egui::ViewportBuilder::default()
                .with_title("x-sub Bolge Secici")
                .with_position([mon_x, mon_y])
                .with_inner_size([mon_w, mon_h])
                .with_transparent(true)
                .with_decorations(false)
                .with_always_on_top()
                .with_taskbar(false);

            ctx.show_viewport_immediate(roi_id, roi_builder, |ctx, _class| {
                prepare_transparent_overlay_window("x-sub Bolge Secici", true);

                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
                    .show(ctx, |ui| {
                        self.roi_selector.render(
                            ui,
                            ctx,
                            &mut self.config,
                            &mut self.is_roi_selector_open,
                        );
                    });
            });
        }

        // 5. Motor secimi, dil, anahtarlar, ekran/pencere veya ROI bolgesi degistiyse
        //    aninda diske kaydet ve arka plandaki isciye gonder.
        let curr_roi = (
            self.config.roi.x,
            self.config.roi.y,
            self.config.roi.width,
            self.config.roi.height,
        );
        let curr_keys: Vec<(String, String, KeyStatus, usize)> = self
            .config
            .deepl_keys
            .iter()
            .map(|k| (k.key.clone(), k.label.clone(), k.status.clone(), k.characters_used))
            .collect();
        let config_changed = self.config.preferred_engine != prev_engine
            || self.config.fallback_to_google != prev_fallback
            || self.config.source_lang != prev_source_lang
            || self.config.target_lang != prev_target_lang
            || self.config.target_monitor_index != prev_monitor
            || self.config.target_window_title != prev_window
            || self.config.auto_clear_subtitles != prev_auto_clear
            || self.config.clear_delay_ms != prev_clear_delay
            || self.config.max_hold_timeout_secs != prev_max_hold
            || self.config.capture_interval_ms != prev_interval
            || (self.config.pixel_diff_threshold - prev_diff_threshold).abs() > f32::EPSILON
            || self.config.active_key_index != prev_active_key
            || curr_keys != prev_keys
            || curr_roi != prev_roi
            || !overlay_configs_equal(&prev_overlay, &self.config.overlay);

        if config_changed {
            let _ = self.config.save();
            self.send_cmd(WorkerCommand::UpdateConfig(self.config.clone()));
        } else if force_worker_sync {
            self.send_cmd(WorkerCommand::UpdateConfig(self.config.clone()));
        }

        // Surekli akici guncelleme icin istek (bostayken dusuk uyanma sikligi)
        let repaint_ms = if self.is_running {
            self.config.capture_interval_ms.clamp(30, 80)
        } else if self.is_roi_selector_open || !self.config.overlay.is_locked {
            100
        } else {
            500
        };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));
    }
}

fn overlay_configs_equal(a: &OverlayConfig, b: &OverlayConfig) -> bool {
    (a.font_size - b.font_size).abs() <= f32::EPSILON
        && (a.bg_opacity - b.bg_opacity).abs() <= f32::EPSILON
        && a.text_color_rgb == b.text_color_rgb
        && a.bg_color_rgb == b.bg_color_rgb
        && (a.window_x - b.window_x).abs() <= f32::EPSILON
        && (a.window_y - b.window_y).abs() <= f32::EPSILON
        && (a.window_w - b.window_w).abs() <= f32::EPSILON
        && (a.window_h - b.window_h).abs() <= f32::EPSILON
        && a.is_locked == b.is_locked
        && (a.text_align_x - b.text_align_x).abs() <= f32::EPSILON
        && (a.text_align_y - b.text_align_y).abs() <= f32::EPSILON
}

/// Windows API ile yardimci overlay pencerelerinin:
/// 1. DWM cam seffafligini (DwmExtendFrameIntoClientArea + DwmEnableBlurBehindWindow) zorunlu aktiflestirir,
///    boylece OpenGL alpha=0 oldugunda Windows'un siyah arka plan gostermesini %100 engeller.
/// 2. exclude_from_capture = false ise WDA_NONE uygulayarak ekran paylasimi (Discord/OBS) ve
///    ekran goruntusu (SS) araclarinda altyazinin gorunmesini saglar.
fn prepare_transparent_overlay_window(title: &str, exclude_from_capture: bool) {
    use std::collections::HashSet;
    use std::mem::size_of;
    use std::sync::Mutex;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmEnableBlurBehindWindow, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        DWMWINDOWATTRIBUTE, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, HGDIOBJ};
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowDisplayAffinity, GetWindowThreadProcessId, IsWindow,
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    static INITIALIZED_HWNDS: Mutex<Option<HashSet<isize>>> = Mutex::new(None);

    unsafe {
        let htitle = HSTRING::from(title);
        let current_pid = std::process::id();
        let mut after = HWND::default();
        let mut own_hwnd: Option<HWND> = None;

        while let Ok(candidate) = FindWindowExW(HWND::default(), after, PCWSTR::null(), &htitle) {
            let mut pid = 0u32;
            GetWindowThreadProcessId(candidate, Some(&mut pid));
            if pid == current_pid {
                own_hwnd = Some(candidate);
                break;
            }
            after = candidate;
        }

        if let Some(hwnd) = own_hwnd {
            if !hwnd.0.is_null() {
                let key = hwnd.0 as isize;
                let mut guard = INITIALIZED_HWNDS
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let set = guard.get_or_insert_with(HashSet::new);
                set.retain(|&h| IsWindow(HWND(h as *mut _)).as_bool());

                if !set.contains(&key) {
                    // 0. Windows 11 DWM 1px pencere cercevesini (border) ve golgesini tamamen kapat
                    let ncrp_disabled: u32 = 1; // DWMNCRP_DISABLED
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWINDOWATTRIBUTE(2), // DWMWA_NCRENDERING_POLICY
                        (&ncrp_disabled as *const u32).cast(),
                        size_of::<u32>() as u32,
                    );
                    let corner_none: u32 = 1; // DWMWCP_DONOTROUND
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWINDOWATTRIBUTE(33), // DWMWA_WINDOW_CORNER_PREFERENCE
                        (&corner_none as *const u32).cast(),
                        size_of::<u32>() as u32,
                    );
                    let border_none: u32 = 0xFFFFFFFE; // DWMWA_COLOR_NONE
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWINDOWATTRIBUTE(34), // DWMWA_BORDER_COLOR
                        (&border_none as *const u32).cast(),
                        size_of::<u32>() as u32,
                    );

                    // 1. DWM Frame'i tum istemci alanina genislet (Alpha kanali masaustuyle harmanlansin)
                    let margins = MARGINS {
                        cxLeftWidth: -1,
                        cxRightWidth: -1,
                        cyTopHeight: -1,
                        cyBottomHeight: -1,
                    };
                    let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

                    // 2. Bos (1px) bolge ile DwmEnableBlurBehindWindow: OpenGL per-pixel alpha'yi
                    //    her ekran kartinda (NVIDIA/AMD/Intel) bulaniklik olmadan cam gibi seffaf yapar!
                    let hrgn = CreateRectRgn(0, 0, -1, -1);
                    let bb = DWM_BLURBEHIND {
                        dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                        fEnable: BOOL(1),
                        hRgnBlur: hrgn,
                        fTransitionOnMaximized: BOOL(0),
                    };
                    let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
                    if !hrgn.is_invalid() {
                        let _ = DeleteObject(HGDIOBJ(hrgn.0));
                    }

                    set.insert(key);
                }

                // 3. Ekran yakalama gorunurlugu (WDA_NONE: SS ve ekran paylasiminda gorunur)
                let target_affinity = if exclude_from_capture {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                };
                let mut current = 0u32;
                if GetWindowDisplayAffinity(hwnd, &mut current).is_ok()
                    && current != target_affinity.0
                {
                    let _ = SetWindowDisplayAffinity(hwnd, target_affinity);
                }
            }
        }
    }
}

type KeyStateSnapshot = (usize, Vec<(usize, KeyStatus, usize)>);

struct WorkerState {
    config: AppConfig,
    ocr: Option<WinMediaOcr>,
    is_running: bool,
    should_shutdown: bool,
    epoch: u64,
    prev_frame: Option<(RgbaImage, u64)>,
    last_text: String,
    last_spoken_text: String, // Ekrandan silinse bile son cevrilen repligi hatirlar
    last_valid_seen: Option<Instant>,
    empty_since: Option<Instant>,
    last_error: Option<String>,
    last_sent_key_state: Option<KeyStateSnapshot>,
}

impl WorkerState {
    fn emit_error(&mut self, evt_tx: &Sender<WorkerEvent>, err: Option<String>) {
        if self.last_error != err {
            self.last_error = err.clone();
            let _ = evt_tx.send(WorkerEvent::ErrorStatus(err));
        }
    }

    fn clear_subtitle_state(&mut self, evt_tx: &Sender<WorkerEvent>, clear_spoken: bool) {
        let had_text = !self.last_text.is_empty();
        self.last_text.clear();
        if clear_spoken {
            self.last_spoken_text.clear();
        }
        self.last_valid_seen = None;
        self.empty_since = None;
        if had_text {
            let _ = evt_tx.send(WorkerEvent::SubtitleCleared);
        }
    }

    fn check_max_hold_timeout(&mut self, evt_tx: &Sender<WorkerEvent>) {
        if !self.last_text.is_empty()
            && self.config.auto_clear_subtitles
            && self.config.max_hold_timeout_secs > 0
        {
            if let Some(seen_time) = self.last_valid_seen {
                if seen_time.elapsed() >= Duration::from_secs(self.config.max_hold_timeout_secs) {
                    // last_spoken_text korunur ki ayni replik ekranda duruyorsa yeniden basilmasin
                    self.clear_subtitle_state(evt_tx, false);
                }
            }
        }
    }

    fn emit_key_statuses_if_changed(&mut self, evt_tx: &Sender<WorkerEvent>) {
        let statuses: Vec<_> = self
            .config
            .deepl_keys
            .iter()
            .enumerate()
            .map(|(i, k)| (i, k.status.clone(), k.characters_used))
            .collect();
        let snapshot = (self.config.active_key_index, statuses);
        if self.last_sent_key_state.as_ref() != Some(&snapshot) {
            self.last_sent_key_state = Some(snapshot.clone());
            let _ = evt_tx.send(WorkerEvent::KeyStatusesUpdated {
                keys: snapshot.1,
                active_index: snapshot.0,
            });
        }
    }

    fn refresh_ocr_engine(&mut self, evt_tx: &Sender<WorkerEvent>) {
        match WinMediaOcr::new(&self.config.source_lang) {
            Ok(engine) => {
                self.ocr = Some(engine);
                self.emit_error(evt_tx, None);
            }
            Err(err) => {
                self.ocr = None;
                let msg = format!("Windows Media OCR baslatilamadi: {}", err);
                eprintln!("{}", msg);
                self.emit_error(evt_tx, Some(msg));
            }
        }
    }
}

fn handle_worker_command(
    cmd: WorkerCommand,
    state: &mut WorkerState,
    pool: &Arc<TranslationPool>,
    rt: &tokio::runtime::Runtime,
    evt_tx: &Sender<WorkerEvent>,
    testing_slots: &Arc<Mutex<HashSet<usize>>>,
) {
    match cmd {
        WorkerCommand::UpdateConfig(new_cfg) => {
            let roi_changed = new_cfg.roi.x != state.config.roi.x
                || new_cfg.roi.y != state.config.roi.y
                || new_cfg.roi.width != state.config.roi.width
                || new_cfg.roi.height != state.config.roi.height
                || new_cfg.target_window_title != state.config.target_window_title
                || new_cfg.target_monitor_index != state.config.target_monitor_index;
            let lang_changed = new_cfg.source_lang != state.config.source_lang;
            state.config = new_cfg;

            if lang_changed || (state.is_running && state.ocr.is_none()) {
                state.refresh_ocr_engine(evt_tx);
            }

            if roi_changed || lang_changed {
                state.epoch = state.epoch.wrapping_add(1);
                state.prev_frame = None;
                state.clear_subtitle_state(evt_tx, true);
                let _ = evt_tx.send(WorkerEvent::SubtitleCleared);
            }
        }
        WorkerCommand::ClearSubtitle => {
            state.epoch = state.epoch.wrapping_add(1);
            state.clear_subtitle_state(evt_tx, true);
            let _ = evt_tx.send(WorkerEvent::SubtitleCleared);
        }
        WorkerCommand::SetRunning(running) => {
            state.epoch = state.epoch.wrapping_add(1);
            state.is_running = running;
            if running {
                if state.ocr.is_none() {
                    state.refresh_ocr_engine(evt_tx);
                }
            } else {
                state.prev_frame = None;
                state.clear_subtitle_state(evt_tx, true);
                let _ = evt_tx.send(WorkerEvent::SubtitleCleared);
                state.emit_error(evt_tx, None);
            }
        }
        WorkerCommand::TestKey(slot, key) => {
            {
                let mut guard = testing_slots
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if !guard.insert(slot) {
                    return;
                }
            }
            let pool_clone = pool.clone();
            let evt_tx_clone = evt_tx.clone();
            let slots_clone = testing_slots.clone();
            rt.spawn(async move {
                let res = pool_clone.test_key_detailed(&key).await;
                {
                    let mut guard = slots_clone
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.remove(&slot);
                }
                let (characters_used, result) = match res {
                    Ok(rep) => (Some(rep.characters_used), Ok(rep.message)),
                    Err(err) => (None, Err(err)),
                };
                let _ = evt_tx_clone.send(WorkerEvent::TestResult {
                    slot,
                    key,
                    characters_used,
                    result,
                });
            });
        }
        WorkerCommand::Shutdown => {
            state.epoch = state.epoch.wrapping_add(1);
            state.is_running = false;
            state.should_shutdown = true;
        }
    }
}

fn drain_worker_commands(
    cmd_rx: &Receiver<WorkerCommand>,
    state: &mut WorkerState,
    pool: &Arc<TranslationPool>,
    rt: &tokio::runtime::Runtime,
    evt_tx: &Sender<WorkerEvent>,
    testing_slots: &Arc<Mutex<HashSet<usize>>>,
) {
    loop {
        match cmd_rx.try_recv() {
            Ok(cmd) => handle_worker_command(cmd, state, pool, rt, evt_tx, testing_slots),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                state.should_shutdown = true;
                state.is_running = false;
                break;
            }
        }
    }
}

fn eval_ocr_candidate(
    ocr_engine: &WinMediaOcr,
    img: &RgbaImage,
    source_lang: &str,
) -> Option<(String, usize)> {
    let raw = ocr_engine
        .recognize_rgba(img.as_raw(), img.width(), img.height())
        .ok()?;
    let cleaned = clean_ocr_text_for_lang(&raw, source_lang);
    let (valid, _) = AntiGarbageFilter::is_valid_subtitle_for_lang(&cleaned, source_lang);
    if valid {
        let words = cleaned.split_whitespace().count();
        Some((cleaned, words))
    } else {
        None
    }
}

/// Parlak arka plan parlamasi veya kucuk cok satirli oyun altyazilari icin cok asamali
/// OCR secimi yapar; ham goruntu, yerel kontrast+2x keskinlestirme ve renk izolasyon
/// ciktilarindan en fazla gecerli kelime iceren temiz metni secer.
fn recognize_best_subtitle(
    ocr_engine: &WinMediaOcr,
    current_image: &RgbaImage,
    source_lang: &str,
) -> Result<(bool, String), String> {
    let raw_text = ocr_engine.recognize_rgba(
        current_image.as_raw(),
        current_image.width(),
        current_image.height(),
    )?;

    let mut best_cleaned = clean_ocr_text_for_lang(&raw_text, source_lang);
    let (mut best_valid, _) =
        AntiGarbageFilter::is_valid_subtitle_for_lang(&best_cleaned, source_lang);
    let mut best_words = if best_valid {
        best_cleaned.split_whitespace().count()
    } else {
        0
    };

    let has_glare = has_bright_background_glare(current_image);
    let small_partial = current_image.height() <= 260 && best_words < 6;

    if !best_valid || has_glare || small_partial {
        let enhanced = enhance_and_upscale_for_ocr(current_image);
        if let Some((cleaned, words)) = eval_ocr_candidate(ocr_engine, &enhanced, source_lang) {
            if !best_valid || words > best_words {
                best_cleaned = cleaned;
                best_valid = true;
                best_words = words;
            }
        }

        if !best_valid || (has_glare && best_words < 5) {
            let isolated = isolate_subtitle_for_ocr(current_image);
            if let Some((cleaned, words)) = eval_ocr_candidate(ocr_engine, &isolated, source_lang) {
                if !best_valid || words > best_words {
                    best_cleaned = cleaned;
                    best_valid = true;
                }
            }
        }
    }

    Ok((best_valid, best_cleaned))
}

/// Arka planda calisan asenkron / senkron isci fonksiyonu
fn run_worker_thread(
    config: AppConfig,
    cmd_rx: Receiver<WorkerCommand>,
    evt_tx: Sender<WorkerEvent>,
) {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            let _ = evt_tx.send(WorkerEvent::ErrorStatus(Some(format!(
                "Tokio runtime olusturulamadi: {}",
                err
            ))));
            return;
        }
    };

    let pool = Arc::new(TranslationPool::new());
    let testing_slots = Arc::new(Mutex::new(HashSet::new()));

    let mut state = WorkerState {
        config,
        ocr: None,
        is_running: false,
        should_shutdown: false,
        epoch: 0,
        prev_frame: None,
        last_text: String::new(),
        last_spoken_text: String::new(),
        last_valid_seen: None,
        empty_since: None,
        last_error: None,
        last_sent_key_state: None,
    };
    state.refresh_ocr_engine(&evt_tx);

    while !state.should_shutdown {
        // 1. Durmussa komut gelene kadar sifir CPU ile bekle; calisiyorsa bekleyen komutlari tuket
        if !state.is_running {
            match cmd_rx.recv() {
                Ok(cmd) => {
                    handle_worker_command(cmd, &mut state, &pool, &rt, &evt_tx, &testing_slots);
                }
                Err(RecvError) => {
                    state.should_shutdown = true;
                    break;
                }
            }
        }
        drain_worker_commands(&cmd_rx, &mut state, &pool, &rt, &evt_tx, &testing_slots);
        if state.should_shutdown {
            break;
        }

        // 2. Calisma dongusu
        if state.is_running {
            if state.ocr.is_none() {
                thread::sleep(Duration::from_millis(100));
                continue;
            }

            let capture_start = Instant::now();

            // Ekran altyazi bolgesini yakala
            match ScreenCapture::capture_roi(
                state.config.target_monitor_index,
                state.config.target_window_title.as_deref(),
                &state.config.roi,
            ) {
                Ok(current_image) => {
                    let current_dhash = compute_dhash(&current_image);

                    let should_process = if let Some((prev_img, prev_hash)) = &state.prev_frame {
                        let ham_dist = hamming_distance(*prev_hash, current_dhash);
                        if ham_dist <= 1 {
                            let (changed, _ratio) = calculate_image_diff(
                                prev_img,
                                &current_image,
                                state.config.pixel_diff_threshold.clamp(0.001, 1.0),
                            );
                            changed
                        } else {
                            true
                        }
                    } else {
                        true
                    };

                    if should_process {
                        let ocr_res = if let Some(ocr_engine) = &state.ocr {
                            let ocr_start = Instant::now();
                            let source_lang = state.config.source_lang.clone();
                            recognize_best_subtitle(ocr_engine, &current_image, &source_lang)
                                .map(|(is_valid, cleaned)| {
                                    let ocr_ms = ocr_start.elapsed().as_millis() as u64;
                                    (is_valid, cleaned, ocr_ms)
                                })
                        } else {
                            Err("OCR motoru hazir degil".to_string())
                        };

                        match ocr_res {
                            Ok((is_valid, cleaned, ocr_ms)) => {
                                state.emit_error(&evt_tx, None);

                                if is_valid {
                                    // Gecerli bir oyun altyazisi bulundu: bosluk sayacini sifirla
                                    state.empty_since = None;

                                    // Fuzzy Similarity kontrolu: Eger su an ekranda olan metinle %84+ ayniysa
                                    // ufak bir OCR titremesidir, hicbir islem yapma!
                                    let is_active_duplicate = !state.last_text.is_empty()
                                        && calculate_text_similarity(&cleaned, &state.last_text)
                                            >= 0.84;

                                    // Eger altyazi max_hold_timeout yuzunden ekrandan gizlendiyse ama oyun
                                    // sahnesinde ayni replik hala duruyorsa (last_spoken_text ile %84+ ayniysa),
                                    // tekrar tekrar cevirip ekrana getirme!
                                    let is_already_spoken_and_timed_out = state.last_text.is_empty()
                                        && !state.last_spoken_text.is_empty()
                                        && calculate_text_similarity(
                                            &cleaned,
                                            &state.last_spoken_text,
                                        ) >= 0.84;

                                    if is_active_duplicate {
                                        state.check_max_hold_timeout(&evt_tx);
                                    } else if !is_already_spoken_and_timed_out {
                                        let pre_epoch = state.epoch;
                                        let trans_start = Instant::now();
                                        let pool_clone = pool.clone();
                                        let cleaned_clone = cleaned.clone();
                                        let mut tx_config = state.config.clone();

                                        let trans_outcome = rt.block_on(async {
                                            let mut fut = std::pin::pin!(
                                                pool_clone.translate(&cleaned_clone, &mut tx_config)
                                            );
                                            let mut tick =
                                                tokio::time::interval(Duration::from_millis(25));
                                            tick.set_missed_tick_behavior(
                                                tokio::time::MissedTickBehavior::Skip,
                                            );
                                            loop {
                                                tokio::select! {
                                                    res = &mut fut => break Some(res),
                                                    _ = tick.tick() => {
                                                        drain_worker_commands(&cmd_rx, &mut state, &pool, &rt, &evt_tx, &testing_slots);
                                                        if state.should_shutdown || !state.is_running || state.epoch != pre_epoch {
                                                            break None;
                                                        }
                                                    }
                                                }
                                            }
                                        });

                                        drain_worker_commands(
                                            &cmd_rx,
                                            &mut state,
                                            &pool,
                                            &rt,
                                            &evt_tx,
                                            &testing_slots,
                                        );

                                        if let Some(res) = trans_outcome {
                                            // Anahtar durum guncellemelerini (hata dahil) eslesen anahtarlara uygula
                                            for (i, dst) in
                                                state.config.deepl_keys.iter_mut().enumerate()
                                            {
                                                if let Some(src) = tx_config.deepl_keys.get(i) {
                                                    if dst.key == src.key {
                                                        dst.status = src.status.clone();
                                                        dst.characters_used = src.characters_used;
                                                    }
                                                }
                                            }
                                            state.config.active_key_index =
                                                tx_config.active_key_index;
                                            state.emit_key_statuses_if_changed(&evt_tx);

                                            if !state.should_shutdown
                                                && state.is_running
                                                && state.epoch == pre_epoch
                                            {
                                                match res {
                                                    Ok(ok_res) => {
                                                        state.last_text = cleaned.clone();
                                                        state.last_spoken_text = cleaned.clone();
                                                        state.last_valid_seen =
                                                            Some(Instant::now());
                                                        state.emit_error(&evt_tx, None);

                                                        let trans_ms =
                                                            trans_start.elapsed().as_millis()
                                                                as u64;
                                                        let _ = evt_tx.send(
                                                            WorkerEvent::SubtitleUpdate {
                                                                original: cleaned_clone,
                                                                translated: ok_res.translated_text,
                                                                engine: ok_res.used_engine,
                                                                ocr_ms,
                                                                trans_ms,
                                                            },
                                                        );
                                                    }
                                                    Err(err) => {
                                                        state.emit_error(
                                                            &evt_tx,
                                                            Some(format!("Ceviri hatasi: {}", err)),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    // Ekranda altyazi yok veya silindi!
                                    // Hem last_text hem de max_hold ile gizlenmis last_spoken_text'i clear_delay_ms sonunda temizle.
                                    if (!state.last_text.is_empty()
                                        || !state.last_spoken_text.is_empty())
                                        && state.config.auto_clear_subtitles
                                    {
                                        let elapsed_empty = state
                                            .empty_since
                                            .get_or_insert_with(Instant::now)
                                            .elapsed();
                                        let delay =
                                            Duration::from_millis(state.config.clear_delay_ms);

                                        if elapsed_empty >= delay {
                                            state.clear_subtitle_state(&evt_tx, true);
                                        }
                                    }
                                }
                            }
                            Err(ocr_err) => {
                                state.emit_error(&evt_tx, Some(format!("OCR hatasi: {}", ocr_err)));
                                state.check_max_hold_timeout(&evt_tx);
                            }
                        }
                    } else {
                        // Goruntu degismedi (statik kare).
                        state.emit_error(&evt_tx, None);
                        state.check_max_hold_timeout(&evt_tx);
                    }

                    state.prev_frame = Some((current_image, current_dhash));
                }
                Err(cap_err) => {
                    // Ekran/pencere yakalama hatasi (minimized, kapatilmis veya ROI disi)
                    state.emit_error(&evt_tx, Some(format!("Yakalama hatasi: {}", cap_err)));
                    state.check_max_hold_timeout(&evt_tx);
                }
            }

            let elapsed = capture_start.elapsed();
            let target_interval =
                Duration::from_millis(state.config.capture_interval_ms.max(10));
            if elapsed < target_interval {
                thread::sleep(target_interval - elapsed);
            }
        }
    }
}
