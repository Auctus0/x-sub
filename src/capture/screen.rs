use crate::config::SubtitleRoi;
use image::{imageops, RgbaImage};
use std::mem;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
};
use xcap::{Monitor, Window};

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    pub width: u32,
    pub height: u32,
}

fn is_own_window_title(title: &str) -> bool {
    let lower = title.trim().to_lowercase();
    lower == "x-sub" || lower.starts_with("x-sub ")
}

fn should_include_window(title: &str, is_minimized: bool, width: u32, height: u32) -> bool {
    let trimmed = title.trim();
    if trimmed.is_empty() || is_minimized || is_own_window_title(trimmed) {
        return false;
    }
    width >= 50 && height >= 50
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
                    x: m.x().unwrap_or(0),
                    y: m.y().unwrap_or(0),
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
                    let is_minimized = w.is_minimized().unwrap_or(false);
                    let width = w.width().unwrap_or(0);
                    let height = w.height().unwrap_or(0);
                    if !should_include_window(trimmed, is_minimized, width, height) {
                        continue;
                    }
                    list.push(WindowInfo {
                        id: w.id().unwrap_or(0),
                        title: trimmed.to_string(),
                        app_name: w.app_name().unwrap_or_default(),
                        width,
                        height,
                    });
                }
            }
        }
        list
    }

    /// Windows GDI (BitBlt) ile masaustunden dogrudan piksel yakalar (isaretli sanal masaustu koordinatlari).
    fn capture_gdi_rect(x: i32, y: i32, width: u32, height: u32) -> Result<RgbaImage, String> {
        if width == 0 || height == 0 {
            return Err("Gecersiz ROI genislik/yukseklik".to_string());
        }

        let w_i32 =
            i32::try_from(width).map_err(|_| "ROI genisligi i32 sinirini asiyor".to_string())?;
        let h_i32 =
            i32::try_from(height).map_err(|_| "ROI yuksekligi i32 sinirini asiyor".to_string())?;
        let neg_h_i32 = h_i32
            .checked_neg()
            .ok_or_else(|| "ROI yuksekligi gecersiz".to_string())?;
        let buf_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "ROI piksel tampon boyutu tasti".to_string())?;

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

            let hbm = CreateCompatibleBitmap(hdc_screen, w_i32, h_i32);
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
                w_i32,
                h_i32,
                hdc_screen,
                x,
                y,
                SRCCOPY,
            );

            // GetDIBits sozlesmesi geregi bitmap herhangi bir DC'de secili olmamalidir
            SelectObject(hdc_mem, old_obj);

            if blt_res.is_err() {
                let err_code = windows::Win32::Foundation::GetLastError();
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
                    biWidth: w_i32,
                    biHeight: neg_h_i32, // Top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra_pixels = vec![0u8; buf_len];
            let scan_lines = GetDIBits(
                hdc_screen,
                hbm,
                0,
                height,
                Some(bgra_pixels.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );

            // Temizlik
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

            RgbaImage::from_raw(width, height, rgba_pixels)
                .ok_or_else(|| "RgbaImage olusturulamadi".to_string())
        }
    }

    /// Windows GDI (BitBlt) ile masaustunden dogrudan piksel yakalar.
    /// DXGI Desktop Duplication hata verdiginde veya kilitlendiginde %100 calisma garantisi sunar.
    pub fn capture_gdi_roi(roi: &SubtitleRoi) -> Result<RgbaImage, String> {
        let x = i32::try_from(roi.x).map_err(|_| "ROI x siniri asiyor".to_string())?;
        let y = i32::try_from(roi.y).map_err(|_| "ROI y siniri asiyor".to_string())?;
        Self::capture_gdi_rect(x, y, roi.width, roi.height)
    }

    /// Belirtilen monitor veya pencerenin SADECE secilen altyazi bolgesini (ROI) kirparak yakalar.
    /// `roi`, secili `monitor_index` monitorune gore fiziksel piksel koordinatlaridir.
    pub fn capture_roi(
        monitor_index: usize,
        window_title: Option<&str>,
        roi: &SubtitleRoi,
    ) -> Result<RgbaImage, String> {
        if roi.width == 0 || roi.height == 0 {
            return Err("Gecersiz ROI boyutu".to_string());
        }

        let monitors = Monitor::all().unwrap_or_default();
        let target_monitor = monitors.get(monitor_index).or_else(|| monitors.first());
        let (mon_x, mon_y, mon_w, mon_h) = target_monitor
            .map(|m| {
                (
                    m.x().unwrap_or(0),
                    m.y().unwrap_or(0),
                    m.width().unwrap_or(0),
                    m.height().unwrap_or(0),
                )
            })
            .unwrap_or((0, 0, 0, 0));

        if let Some(raw_title) = window_title {
            let title = raw_title.trim();
            if title.is_empty() {
                return Err("Gecersiz hedef pencere basligi".to_string());
            }

            // Pencere modunda yakalama: hata durumunda masaustune sessizce dusme!
            let windows =
                Window::all().map_err(|e| format!("Pencereler listelenemedi: {}", e))?;

            let mut partial_match: Option<Window> = None;
            let mut exact_match: Option<Window> = None;
            for w in windows {
                if let Ok(t) = w.title() {
                    if t == title {
                        exact_match = Some(w);
                        break;
                    } else if partial_match.is_none() && t.contains(title) {
                        partial_match = Some(w);
                    }
                }
            }

            let target_window = exact_match
                .or(partial_match)
                .ok_or_else(|| format!("Hedef pencere bulunamadi: {}", title))?;

            if target_window.is_minimized().unwrap_or(false) {
                return Err(format!("Hedef pencere kucultulmus: {}", title));
            }

            let raw_img = target_window
                .capture_image()
                .map_err(|e| format!("Pencere goruntusu alinamadi: {}", e))?;

            let img_w = raw_img.width();
            let img_h = raw_img.height();
            if img_w == 0 || img_h == 0 {
                return Err("Pencere goruntusu bos".to_string());
            }

            let win_x1 = target_window.x().unwrap_or(0) as i64;
            let win_y1 = target_window.y().unwrap_or(0) as i64;
            let win_x2 = win_x1 + img_w as i64;
            let win_y2 = win_y1 + img_h as i64;

            // Monitor-goreli ROI'yi global masaustu koordinatina cevir
            let roi_x1 = mon_x as i64 + roi.x as i64;
            let roi_y1 = mon_y as i64 + roi.y as i64;
            let roi_x2 = roi_x1 + roi.width as i64;
            let roi_y2 = roi_y1 + roi.height as i64;

            let inter_x1 = roi_x1.max(win_x1);
            let inter_y1 = roi_y1.max(win_y1);
            let inter_x2 = roi_x2.min(win_x2);
            let inter_y2 = roi_y2.min(win_y2);

            if inter_x2 > inter_x1 && inter_y2 > inter_y1 {
                let crop_x = (inter_x1 - win_x1) as u32;
                let crop_y = (inter_y1 - win_y1) as u32;
                let crop_w = (inter_x2 - inter_x1) as u32;
                let crop_h = (inter_y2 - inter_y1) as u32;
                return Ok(imageops::crop_imm(&raw_img, crop_x, crop_y, crop_w, crop_h).to_image());
            } else {
                return Err("Hedef pencere secili altyazi bolgesinin disinda".to_string());
            }
        }

        // Monitor modu: ROI secili monitorun fiziksel koordinatlaridir; global GDI koordinatina cevir
        if let Some(m) = target_monitor {
            if mon_w > 0 && mon_h > 0 {
                if roi.x >= mon_w || roi.y >= mon_h {
                    return Err("Secili ROI alani monitor sinirlari disinda".to_string());
                }
                let cap_w = roi.width.min(mon_w - roi.x);
                let cap_h = roi.height.min(mon_h - roi.y);
                if cap_w == 0 || cap_h == 0 {
                    return Err("Gecersiz kirpma boyutu".to_string());
                }

                let abs_x = i32::try_from(mon_x as i64 + roi.x as i64)
                    .map_err(|_| "Global ROI X siniri asiyor".to_string())?;
                let abs_y = i32::try_from(mon_y as i64 + roi.y as i64)
                    .map_err(|_| "Global ROI Y siniri asiyor".to_string())?;

                if let Ok(img) = Self::capture_gdi_rect(abs_x, abs_y, cap_w, cap_h) {
                    return Ok(img);
                }
            }

            // Yedek olarak xcap Monitor yakalama (Monitor ici fiziksel ROI ile kirp)
            if let Ok(raw_img) = m.capture_image() {
                let img_w = raw_img.width();
                let img_h = raw_img.height();
                if roi.x < img_w && roi.y < img_h {
                    let crop_w = roi.width.min(img_w - roi.x);
                    let crop_h = roi.height.min(img_h - roi.y);
                    if crop_w > 0 && crop_h > 0 {
                        return Ok(
                            imageops::crop_imm(&raw_img, roi.x, roi.y, crop_w, crop_h).to_image()
                        );
                    }
                }
            }
        } else if let Ok(img) = Self::capture_gdi_roi(roi) {
            return Ok(img);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_window_filtering_excludes_own_tiny_and_minimized() {
        assert!(!should_include_window("", false, 1280, 720));
        assert!(!should_include_window("   ", false, 1280, 720));
        assert!(!should_include_window("X-Sub", false, 640, 315));
        assert!(!should_include_window(
            "x-sub Altyazi Katmani",
            false,
            1200,
            160
        ));
        assert!(!should_include_window(
            "x-sub Bolge Secici",
            false,
            1920,
            1080
        ));
        assert!(!should_include_window("Tiny Helper", false, 32, 32));
        assert!(!should_include_window("Minimized Game", true, 1280, 720));
        assert!(should_include_window(
            "PS5 Oyun Ekrani Simulatoru",
            false,
            1280,
            720
        ));
        assert!(should_include_window("PS Remote Play", false, 1920, 1080));
    }
}
