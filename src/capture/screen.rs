use crate::config::SubtitleRoi;
use image::{imageops, RgbaImage};
use std::ffi::c_void;
use std::mem;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetCurrentObject,
    GetDC, GetDIBits, GetObjectW, GetWindowDC, ReleaseDC, SelectObject, StretchBlt, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HGDIOBJ, OBJ_BITMAP, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetSystemMetrics, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    GWL_EXSTYLE, SM_CXSCREEN, SM_CYSCREEN, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};
use xcap::{Monitor, Window};

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[allow(dead_code)]
    pub scale_factor: f32,
    #[allow(dead_code)]
    pub is_primary: bool,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    #[allow(dead_code)]
    pub id: u32,
    pub title: String,
    #[allow(dead_code)]
    pub app_name: String,
    #[allow(dead_code)]
    pub width: u32,
    #[allow(dead_code)]
    pub height: u32,
}

pub struct ScreenCapture;

impl ScreenCapture {
    /// Sistemde bagli olan monitorleri listeler
    pub fn list_monitors() -> Vec<MonitorInfo> {
        let mut list = Vec::new();
        if let Ok(monitors) = Monitor::all() {
            for (i, m) in monitors.into_iter().enumerate() {
                list.push(MonitorInfo {
                    index: i,
                    name: m.name().unwrap_or_else(|_| format!("Ekran {}", i + 1)),
                    width: m.width().unwrap_or(1920),
                    height: m.height().unwrap_or(1080),
                    scale_factor: m.scale_factor().unwrap_or(1.0),
                    is_primary: m.is_primary().unwrap_or(false),
                });
            }
        }
        list
    }

    /// Aktif, gorunur pencereleri listeler (OBS, PS Remote Play, vb.)
    pub fn list_windows() -> Vec<WindowInfo> {
        let mut list = Vec::new();
        if let Ok(windows) = Window::all() {
            for w in windows {
                if let Ok(title) = w.title() {
                    let trimmed = title.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(is_minimized) = w.is_minimized() {
                        if is_minimized {
                            continue;
                        }
                    }
                    list.push(WindowInfo {
                        id: w.id().unwrap_or(0),
                        title: trimmed.to_string(),
                        app_name: w.app_name().unwrap_or_default(),
                        width: w.width().unwrap_or(0),
                        height: w.height().unwrap_or(0),
                    });
                }
            }
        }
        list
    }

    /// Windows GDI (BitBlt) ile masaustunden dogrudan piksel yakalar.
    /// DXGI Desktop Duplication hata verdiginde veya kilitlendiginde %100 calisma garantisi sunar.
    pub fn capture_gdi_roi(roi: &SubtitleRoi) -> Result<RgbaImage, String> {
        if roi.width == 0 || roi.height == 0 {
            return Err("Gecersiz ROI genislik/yukseklik".to_string());
        }

        unsafe {
            let hwnd: HWND = HWND(std::ptr::null_mut());
            let hdc_screen = GetDC(hwnd);
            if hdc_screen.is_invalid() {
                return Err("Masaustu DC alinamadi".to_string());
            }

            let hdc_mem = CreateCompatibleDC(hdc_screen);
            if hdc_mem.is_invalid() {
                ReleaseDC(hwnd, hdc_screen);
                return Err("Hafiza DC olusturulamadi".to_string());
            }

            let hbm = CreateCompatibleBitmap(hdc_screen, roi.width as i32, roi.height as i32);
            if hbm.is_invalid() {
                let _ = DeleteDC(hdc_mem);
                ReleaseDC(hwnd, hdc_screen);
                return Err("Uyumlu bitmap olusturulamadi".to_string());
            }

            let old_obj = SelectObject(hdc_mem, HGDIOBJ(hbm.0));

            let blt_res = BitBlt(
                hdc_mem,
                0,
                0,
                roi.width as i32,
                roi.height as i32,
                hdc_screen,
                roi.x as i32,
                roi.y as i32,
                SRCCOPY,
            );

            if blt_res.is_err() {
                let err_code = windows::Win32::Foundation::GetLastError();
                SelectObject(hdc_mem, old_obj);
                let _ = DeleteObject(HGDIOBJ(hbm.0));
                let _ = DeleteDC(hdc_mem);
                ReleaseDC(hwnd, hdc_screen);
                return Err(format!(
                    "BitBlt basarisiz oldu: HRESULT/Err={:?}, Win32 Error={:?}",
                    blt_res, err_code
                ));
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: roi.width as i32,
                    biHeight: -(roi.height as i32), // Top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra_pixels = vec![0u8; (roi.width * roi.height * 4) as usize];
            let scan_lines = GetDIBits(
                hdc_screen,
                hbm,
                0,
                roi.height,
                Some(bgra_pixels.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );

            // Temizlik
            SelectObject(hdc_mem, old_obj);
            let _ = DeleteObject(HGDIOBJ(hbm.0));
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(hwnd, hdc_screen);

            if scan_lines == 0 {
                return Err("GetDIBits piksel okuyamadi".to_string());
            }

            // BGRA -> RGBA kanal donusumu
            let mut rgba_pixels = vec![0u8; bgra_pixels.len()];
            #[allow(
                clippy::manual_slice_size_calculation,
                clippy::chunks_exact_to_as_chunks
            )]
            for (src, dst) in bgra_pixels
                .chunks_exact(4)
                .zip(rgba_pixels.chunks_exact_mut(4))
            {
                dst[0] = src[2]; // R
                dst[1] = src[1]; // G
                dst[2] = src[0]; // B
                dst[3] = 255; // A (Opaque)
            }

            RgbaImage::from_raw(roi.width, roi.height, rgba_pixels)
                .ok_or_else(|| "RgbaImage olusturulamadi".to_string())
        }
    }

    /// Belirli bir pencereyi (HWND) PrintWindow (PW_RENDERFULLCONTENT) ile yakalayip sadece ROI
    /// kesisimini alir. Bu yontem ustteki "x-sub Altyazi Katmani" penceresini ASLA yakalamaz;
    /// boylece altyazi katmani WDA_NONE (SS ve Discord ekran paylasiminda gorunur) olsa bile
    /// OCR kendi cevirdigi Turkce altyaziyi tekrar okumaz!
    fn capture_hwnd_roi(
        hwnd: HWND,
        roi: &SubtitleRoi,
        is_window_relative: bool,
    ) -> Result<RgbaImage, String> {
        unsafe {
            let mut win_rect = RECT::default();
            if GetWindowRect(hwnd, &mut win_rect).is_err() {
                return Err("GetWindowRect basarisiz".to_string());
            }

            let mut bounds = win_rect;
            let _ = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut bounds as *mut RECT).cast::<c_void>(),
                mem::size_of::<RECT>() as u32,
            );

            let win_w = win_rect.right - win_rect.left;
            let win_h = win_rect.bottom - win_rect.top;
            let bounds_w = bounds.right - bounds.left;
            let bounds_h = bounds.bottom - bounds.top;

            if win_w <= 0 || win_h <= 0 || bounds_w <= 0 || bounds_h <= 0 {
                return Err("Gecersiz pencere boyutu".to_string());
            }

            let (crop_x_in_win, crop_y_in_win, crop_w, crop_h) = if is_window_relative {
                let rel_x = (roi.x as i32).min(bounds_w.saturating_sub(1)).max(0);
                let rel_y = (roi.y as i32).min(bounds_h.saturating_sub(1)).max(0);
                let cw = (roi.width as i32).min(bounds_w - rel_x);
                let ch = (roi.height as i32).min(bounds_h - rel_y);
                (
                    (bounds.left - win_rect.left) + rel_x,
                    (bounds.top - win_rect.top) + rel_y,
                    cw,
                    ch,
                )
            } else {
                let roi_x1 = roi.x as i32;
                let roi_y1 = roi.y as i32;
                let roi_x2 = roi_x1.saturating_add(roi.width as i32);
                let roi_y2 = roi_y1.saturating_add(roi.height as i32);

                let inter_x1 = roi_x1.max(bounds.left);
                let inter_y1 = roi_y1.max(bounds.top);
                let inter_x2 = roi_x2.min(bounds.right);
                let inter_y2 = roi_y2.min(bounds.bottom);

                let cw = inter_x2 - inter_x1;
                let ch = inter_y2 - inter_y1;
                (inter_x1 - win_rect.left, inter_y1 - win_rect.top, cw, ch)
            };

            if crop_w <= 4 || crop_h <= 4 {
                return Err("Pencere ile ROI kesisimi cok kucuk".to_string());
            }

            let hdc_window = GetWindowDC(hwnd);
            if hdc_window.is_invalid() {
                return Err("GetWindowDC basarisiz".to_string());
            }

            let mut bmp_w = win_w;
            let mut bmp_h = win_h;
            let hgdi_obj = GetCurrentObject(hdc_window, OBJ_BITMAP);
            let mut bitmap = BITMAP::default();
            if GetObjectW(
                hgdi_obj,
                mem::size_of::<BITMAP>() as i32,
                Some((&mut bitmap as *mut BITMAP).cast::<c_void>()),
            ) != 0
                && bitmap.bmWidth > 0
                && bitmap.bmHeight > 0
            {
                bmp_w = bitmap.bmWidth;
                bmp_h = bitmap.bmHeight;
            }

            let hdc_win_mem = CreateCompatibleDC(hdc_window);
            if hdc_win_mem.is_invalid() {
                ReleaseDC(hwnd, hdc_window);
                return Err("hdc_win_mem olusturulamadi".to_string());
            }

            let hbm_win = CreateCompatibleBitmap(hdc_window, bmp_w, bmp_h);
            if hbm_win.is_invalid() {
                let _ = DeleteDC(hdc_win_mem);
                ReleaseDC(hwnd, hdc_window);
                return Err("hbm_win olusturulamadi".to_string());
            }

            let old_win_obj = SelectObject(hdc_win_mem, HGDIOBJ(hbm_win.0));

            // PW_RENDERFULLCONTENT (2) ile DirectX / DWM / GDI pencere yuzeyini dogrudan yakala
            let mut printed = PrintWindow(hwnd, hdc_win_mem, PRINT_WINDOW_FLAGS(2)).as_bool();
            if !printed {
                printed = PrintWindow(hwnd, hdc_win_mem, PRINT_WINDOW_FLAGS(0)).as_bool();
            }

            if !printed {
                SelectObject(hdc_win_mem, old_win_obj);
                let _ = DeleteObject(HGDIOBJ(hbm_win.0));
                let _ = DeleteDC(hdc_win_mem);
                ReleaseDC(hwnd, hdc_window);
                return Err("PrintWindow basarisiz".to_string());
            }

            let hdc_roi_mem = CreateCompatibleDC(hdc_window);
            if hdc_roi_mem.is_invalid() {
                SelectObject(hdc_win_mem, old_win_obj);
                let _ = DeleteObject(HGDIOBJ(hbm_win.0));
                let _ = DeleteDC(hdc_win_mem);
                ReleaseDC(hwnd, hdc_window);
                return Err("hdc_roi_mem olusturulamadi".to_string());
            }

            let hbm_roi = CreateCompatibleBitmap(hdc_window, crop_w, crop_h);
            if hbm_roi.is_invalid() {
                let _ = DeleteDC(hdc_roi_mem);
                SelectObject(hdc_win_mem, old_win_obj);
                let _ = DeleteObject(HGDIOBJ(hbm_win.0));
                let _ = DeleteDC(hdc_win_mem);
                ReleaseDC(hwnd, hdc_window);
                return Err("hbm_roi olusturulamadi".to_string());
            }

            let old_roi_obj = SelectObject(hdc_roi_mem, HGDIOBJ(hbm_roi.0));

            let blt_ok = if bmp_w == win_w && bmp_h == win_h {
                BitBlt(
                    hdc_roi_mem,
                    0,
                    0,
                    crop_w,
                    crop_h,
                    hdc_win_mem,
                    crop_x_in_win,
                    crop_y_in_win,
                    SRCCOPY,
                )
                .is_ok()
            } else {
                let sx = (crop_x_in_win as f32 * bmp_w as f32 / win_w as f32).round() as i32;
                let sy = (crop_y_in_win as f32 * bmp_h as f32 / win_h as f32).round() as i32;
                let sw = (crop_w as f32 * bmp_w as f32 / win_w as f32).round().max(1.0) as i32;
                let sh = (crop_h as f32 * bmp_h as f32 / win_h as f32).round().max(1.0) as i32;
                StretchBlt(
                    hdc_roi_mem,
                    0,
                    0,
                    crop_w,
                    crop_h,
                    hdc_win_mem,
                    sx,
                    sy,
                    sw,
                    sh,
                    SRCCOPY,
                )
                .as_bool()
            };

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: crop_w,
                    biHeight: -crop_h, // Top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra_pixels = vec![0u8; (crop_w * crop_h * 4) as usize];
            let scan_lines = if blt_ok {
                GetDIBits(
                    hdc_roi_mem,
                    hbm_roi,
                    0,
                    crop_h as u32,
                    Some(bgra_pixels.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            } else {
                0
            };

            // GDI nesnelerini temizle
            SelectObject(hdc_roi_mem, old_roi_obj);
            let _ = DeleteObject(HGDIOBJ(hbm_roi.0));
            let _ = DeleteDC(hdc_roi_mem);
            SelectObject(hdc_win_mem, old_win_obj);
            let _ = DeleteObject(HGDIOBJ(hbm_win.0));
            let _ = DeleteDC(hdc_win_mem);
            ReleaseDC(hwnd, hdc_window);

            if scan_lines == 0 {
                return Err("PrintWindow GetDIBits basarisiz".to_string());
            }

            let mut rgba_pixels = vec![0u8; bgra_pixels.len()];
            let mut has_non_black = false;
            #[allow(
                clippy::manual_slice_size_calculation,
                clippy::chunks_exact_to_as_chunks
            )]
            for (src, dst) in bgra_pixels
                .chunks_exact(4)
                .zip(rgba_pixels.chunks_exact_mut(4))
            {
                let r = src[2];
                let g = src[1];
                let b = src[0];
                if r != 0 || g != 0 || b != 0 {
                    has_non_black = true;
                }
                dst[0] = r;
                dst[1] = g;
                dst[2] = b;
                dst[3] = 255;
            }

            if !has_non_black {
                return Err("PrintWindow bos/siyah kare dondurdu".to_string());
            }

            RgbaImage::from_raw(crop_w as u32, crop_h as u32, rgba_pixels)
                .ok_or_else(|| "RgbaImage olusturulamadi".to_string())
        }
    }

    /// Z-sirasiyla (onden arkaya) kendi uygulamamiz ("x-sub Altyazi Katmani" vb.) disindaki
    /// gorunur pencereleri tarar ve ROI alaninin altindaki hedef oyun/video pencerelerini bulur.
    fn find_candidate_windows(roi: &SubtitleRoi, target_title: Option<&str>) -> Vec<HWND> {
        struct EnumCtx {
            roi: SubtitleRoi,
            target_title: Option<String>,
            self_pid: u32,
            results: Vec<HWND>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx);

            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return TRUE;
            }

            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == ctx.self_pid {
                // Kendi surecimize ait pencereleri (x-sub kontrol paneli, Altyazi Katmani, Bolge Secici)
                // her zaman atla!
                return TRUE;
            }

            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                return TRUE;
            }

            if let Some(ref wanted) = ctx.target_title {
                let len = GetWindowTextLengthW(hwnd);
                if len <= 0 {
                    return TRUE;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                let read_len = GetWindowTextW(hwnd, &mut buf);
                let title = String::from_utf16_lossy(&buf[..read_len as usize]);
                if title == *wanted || title.contains(wanted.as_str()) {
                    ctx.results.push(hwnd);
                }
                return TRUE;
            }

            // Tam Ekran modunda: tiklama geciren (click-through) seffaf overlay pencerelerini atla
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & WS_EX_TRANSPARENT.0) != 0 && (ex_style & WS_EX_LAYERED.0) != 0 {
                return TRUE;
            }

            // Sistem kabuk pencerelerini (masaustu arka plani / gorev cubugu) atla
            let mut class_buf = [0u16; 128];
            let class_len = GetClassNameW(hwnd, &mut class_buf) as usize;
            if class_len > 0 {
                let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
                if matches!(
                    class_name.as_str(),
                    "Progman"
                        | "WorkerW"
                        | "Shell_TrayWnd"
                        | "Shell_SecondaryTrayWnd"
                        | "NotifyIconOverflowWindow"
                        | "DummyDWMListenerWindow"
                ) {
                    return TRUE;
                }
            }

            let mut bounds = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut bounds as *mut RECT).cast::<c_void>(),
                mem::size_of::<RECT>() as u32,
            )
            .is_err()
                && GetWindowRect(hwnd, &mut bounds).is_err()
            {
                return TRUE;
            }

            let roi_x1 = ctx.roi.x as i32;
            let roi_y1 = ctx.roi.y as i32;
            let roi_x2 = roi_x1.saturating_add(ctx.roi.width as i32);
            let roi_y2 = roi_y1.saturating_add(ctx.roi.height as i32);

            let inter_w = roi_x2.min(bounds.right) - roi_x1.max(bounds.left);
            let inter_h = roi_y2.min(bounds.bottom) - roi_y1.max(bounds.top);

            if inter_w >= (ctx.roi.width as i32 / 2).max(20)
                && inter_h >= (ctx.roi.height as i32 / 2).max(10)
            {
                ctx.results.push(hwnd);
            }

            TRUE
        }

        let mut ctx = EnumCtx {
            roi: roi.clone(),
            target_title: target_title.map(|s| s.to_string()),
            self_pid: std::process::id(),
            results: Vec::new(),
        };

        unsafe {
            let _ = EnumWindows(
                Some(enum_proc),
                LPARAM(&mut ctx as *mut EnumCtx as isize),
            );
        }

        ctx.results
    }

    /// Belirtilen monitor veya pencerenin SADECE secilen altyazi bolgesini (ROI) kirparak yakalar
    pub fn capture_roi(
        monitor_index: usize,
        window_title: Option<&str>,
        roi: &SubtitleRoi,
    ) -> Result<RgbaImage, String> {
        if roi.width == 0 || roi.height == 0 {
            return Err("Gecersiz ROI boyutu".to_string());
        }

        if let Some(title) = window_title {
            let is_internal_sim =
                title.contains("PS5 Oyun Ekrani Simulatoru") && roi.x == 40;

            // 1. Dogrudan hedef pencere HWND uzerinden hizli PrintWindow ROI yakalama
            for hwnd in Self::find_candidate_windows(roi, Some(title)) {
                if let Ok(img) = Self::capture_hwnd_roi(hwnd, roi, is_internal_sim) {
                    return Ok(img);
                }
            }

            // 2. Yedek: xcap Window yakalama
            if let Ok(windows) = Window::all() {
                if let Some(target_window) = windows.into_iter().find(|w| {
                    w.title()
                        .map(|t| t == title || t.contains(title))
                        .unwrap_or(false)
                }) {
                    if let Ok(raw_img) = target_window.capture_image() {
                        let img_w = raw_img.width();
                        let img_h = raw_img.height();
                        if img_w > 0 && img_h > 0 {
                            let win_x = target_window.x().unwrap_or(0).max(0) as u32;
                            let win_y = target_window.y().unwrap_or(0).max(0) as u32;

                            if is_internal_sim {
                                let crop_x = roi.x.min(img_w.saturating_sub(1));
                                let crop_y = roi.y.min(img_h.saturating_sub(1));
                                let crop_w = roi.width.min(img_w - crop_x);
                                let crop_h = roi.height.min(img_h - crop_y);
                                if crop_w > 0 && crop_h > 0 {
                                    return Ok(imageops::crop_imm(
                                        &raw_img, crop_x, crop_y, crop_w, crop_h,
                                    )
                                    .to_image());
                                }
                            } else {
                                let roi_x2 = roi.x.saturating_add(roi.width);
                                let roi_y2 = roi.y.saturating_add(roi.height);
                                let win_x2 = win_x.saturating_add(img_w);
                                let win_y2 = win_y.saturating_add(img_h);

                                let inter_x1 = roi.x.max(win_x);
                                let inter_y1 = roi.y.max(win_y);
                                let inter_x2 = roi_x2.min(win_x2);
                                let inter_y2 = roi_y2.min(win_y2);

                                if inter_x2 > inter_x1 && inter_y2 > inter_y1 {
                                    let crop_x = inter_x1 - win_x;
                                    let crop_y = inter_y1 - win_y;
                                    let crop_w = inter_x2 - inter_x1;
                                    let crop_h = inter_y2 - inter_y1;
                                    return Ok(imageops::crop_imm(
                                        &raw_img, crop_x, crop_y, crop_w, crop_h,
                                    )
                                    .to_image());
                                } else {
                                    return Err(
                                        "Hedef pencere secili altyazi bolgesinin disinda".to_string()
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Ekran koordinatlarini hesapla
        let mut gdi_roi = roi.clone();
        unsafe {
            let virt_w = GetSystemMetrics(SM_CXSCREEN) as u32;
            let virt_h = GetSystemMetrics(SM_CYSCREEN) as u32;
            if let Ok(monitors) = Monitor::all() {
                if let Some(m) = monitors.into_iter().nth(monitor_index) {
                    let mon_offset_x = m.x().unwrap_or(0).max(0) as u32;
                    let mon_offset_y = m.y().unwrap_or(0).max(0) as u32;
                    let phys_w = m.width().unwrap_or(virt_w);
                    let phys_h = m.height().unwrap_or(virt_h);
                    if virt_w > 0 && virt_h > 0 && phys_w > 0 && phys_h > 0 && virt_w != phys_w {
                        gdi_roi.x = mon_offset_x
                            + (roi.x as f32 * virt_w as f32 / phys_w as f32).round() as u32;
                        gdi_roi.y = mon_offset_y
                            + (roi.y as f32 * virt_h as f32 / phys_h as f32).round() as u32;
                        gdi_roi.width =
                            (roi.width as f32 * virt_w as f32 / phys_w as f32).round().max(10.0)
                                as u32;
                        gdi_roi.height =
                            (roi.height as f32 * virt_h as f32 / phys_h as f32).round().max(10.0)
                                as u32;
                    } else {
                        gdi_roi.x = mon_offset_x + roi.x;
                        gdi_roi.y = mon_offset_y + roi.y;
                    }
                }
            }
        }

        // Tam Ekran modunda da oncelikle altyazi katmaninin ("x-sub Altyazi Katmani") hemen altindaki
        // oyun/video penceresini yakala. Boylece altyazi katmani ekran paylasimi ve SS'lerde gorunurken
        // kendi OCR motorumuz sadece alttaki temiz oyun goruntusunu okur!
        for hwnd in Self::find_candidate_windows(&gdi_roi, None).into_iter().take(2) {
            if let Ok(img) = Self::capture_hwnd_roi(hwnd, &gdi_roi, false) {
                return Ok(img);
            }
        }

        if let Ok(img) = Self::capture_gdi_roi(&gdi_roi) {
            return Ok(img);
        }

        // Yedek olarak xcap Monitor yakalama (Sadece ROI icinde kalacak sekilde kes)
        if let Ok(monitors) = Monitor::all() {
            if let Some(target_monitor) = monitors.into_iter().nth(monitor_index) {
                if let Ok(raw_img) = target_monitor.capture_image() {
                    let img_w = raw_img.width();
                    let img_h = raw_img.height();
                    if roi.x < img_w && roi.y < img_h {
                        let crop_w = roi.width.min(img_w - roi.x);
                        let crop_h = roi.height.min(img_h - roi.y);
                        if crop_w > 0 && crop_h > 0 {
                            return Ok(imageops::crop_imm(
                                &raw_img, roi.x, roi.y, crop_w, crop_h,
                            )
                            .to_image());
                        }
                    }
                }
            }
        }

        Err("Secili ROI alani yakalanamadi".to_string())
    }

    /// Butun bir monitorun tam ekran goruntusunu alir (ROI seciminde arka plan icin)
    #[allow(dead_code)]
    pub fn capture_fullscreen(monitor_index: usize) -> Result<RgbaImage, String> {
        let monitors = Monitor::all().map_err(|e| format!("Monitorler alinamadi: {}", e))?;
        let target_monitor = monitors
            .into_iter()
            .nth(monitor_index)
            .ok_or_else(|| format!("Monitor bulunamadi: {}", monitor_index))?;

        target_monitor
            .capture_image()
            .map_err(|e| format!("Ekran goruntusu alinamadi: {}", e))
    }
}
