use crate::emulator::{get_standard_game_scenes, GameScene, GameScreenRenderer};
use image::RgbaImage;
use std::mem;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER,
    DIB_RGB_COLORS, HBRUSH, PAINTSTRUCT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    GetSystemMetrics, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_PAINT, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

static CURRENT_SCENE_INDEX: AtomicUsize = AtomicUsize::new(0);
static CACHED_RENDERER: OnceLock<GameScreenRenderer> = OnceLock::new();

fn shared_renderer() -> &'static GameScreenRenderer {
    CACHED_RENDERER.get_or_init(GameScreenRenderer::new)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);

            let mut rect = RECT::default();
            if GetClientRect(hwnd, &mut rect).is_err() {
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            let raw_w = rect.right - rect.left;
            let raw_h = rect.bottom - rect.top;
            if raw_w <= 0 || raw_h <= 0 {
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            let width = raw_w as u32;
            let height = raw_h as u32;

            let scenes = get_standard_game_scenes();
            let idx = CURRENT_SCENE_INDEX.load(Ordering::Relaxed) % scenes.len();
            let scene = &scenes[idx];

            let renderer = shared_renderer();
            let frame = render_game_frame(renderer, scene, width, height);

            let mut bgra_pixels = vec![0u8; (width * height * 4) as usize];
            #[allow(clippy::chunks_exact_to_as_chunks)]
            for (src, dst) in frame.chunks_exact(4).zip(bgra_pixels.chunks_exact_mut(4)) {
                dst[0] = src[2]; // B
                dst[1] = src[1]; // G
                dst[2] = src[0]; // R
                dst[3] = src[3]; // A
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // Top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };

            SetDIBitsToDevice(
                hdc,
                0,
                0,
                width,
                height,
                0,
                0,
                0,
                height,
                bgra_pixels.as_ptr().cast(),
                &bmi,
                DIB_RGB_COLORS,
            );

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            // Space veya Sag Ok ile sahneyi degistir
            let key = wparam.0 as u32;
            if key == 0x20 || key == 0x27 {
                // VK_SPACE or VK_RIGHT
                let scenes = get_standard_game_scenes();
                let next = (CURRENT_SCENE_INDEX.load(Ordering::Relaxed) + 1) % scenes.len();
                CURRENT_SCENE_INDEX.store(next, Ordering::Relaxed);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let scenes = get_standard_game_scenes();
            let next = (CURRENT_SCENE_INDEX.load(Ordering::Relaxed) + 1) % scenes.len();
            CURRENT_SCENE_INDEX.store(next, Ordering::Relaxed);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 1280x720 oyun penceresi karesi uretir (Baslik, sinematik arkaplan, PS5 altyazi kutusu)
fn render_game_frame(
    renderer: &GameScreenRenderer,
    scene: &GameScene,
    width: u32,
    height: u32,
) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);

    // Koyu sinematik arkaplan
    for x in 0..width {
        for y in 0..height {
            let grad = ((y as f32 / height as f32) * 20.0) as u8;
            img.put_pixel(x, y, image::Rgba([10 + grad, 10 + grad, 14 + grad, 255]));
        }
    }

    // Ust Bilgi Seridi
    if let Some(font) = renderer.font() {
        let header_text = format!(
            "PS5 OYUN SIMULATORU: {} (Sahne degistirmek icin Tiklayin veya Space'e basin)",
            scene.game_name
        );
        renderer.draw_text(
            &mut img,
            font,
            &header_text,
            15.0,
            30,
            25,
            image::Rgba([160, 160, 168, 255]),
        );
    }

    // Altyazi kutusu (pencerenin alt kisminda)
    let sub_h = 110u32.min(height.saturating_sub(20));
    let sub_y = height.saturating_sub(sub_h + 30);
    let sub_pad_x = 40u32.min(width / 4);
    let sub_w = width.saturating_sub(sub_pad_x * 2);

    if sub_w > 2 && sub_h > 2 && sub_pad_x + sub_w <= width && sub_y + sub_h <= height {
        for x in sub_pad_x..(sub_pad_x + sub_w) {
            for y in sub_y..(sub_y + sub_h) {
                img.put_pixel(x, y, image::Rgba([14, 14, 18, 255]));
            }
        }

        // Altyazi kutusu cercevesi
        for x in sub_pad_x..(sub_pad_x + sub_w) {
            img.put_pixel(x, sub_y, image::Rgba([50, 50, 56, 255]));
            img.put_pixel(x, sub_y + sub_h - 1, image::Rgba([50, 50, 56, 255]));
        }
        for y in sub_y..(sub_y + sub_h) {
            img.put_pixel(sub_pad_x, y, image::Rgba([50, 50, 56, 255]));
            img.put_pixel(sub_pad_x + sub_w - 1, y, image::Rgba([50, 50, 56, 255]));
        }

        // Altyazi metnini dogrudan kutu icine, golgesiyle ve tasmadan ciz
        if let Some(font) = renderer.font() {
            let inner_pad = 24i32;
            let text_x = sub_pad_x as i32 + inner_pad;
            let max_w = (sub_w as f32 - (inner_pad * 2) as f32).max(40.0);
            let font_size = renderer.fit_font_size(font, scene.english_dialog, 30.0, 14.0, max_w);
            let text_y = (sub_y + sub_h / 2) as i32 + (font_size * 0.32) as i32;

            renderer.draw_text(
                &mut img,
                font,
                scene.english_dialog,
                font_size,
                text_x + 2,
                text_y + 2,
                image::Rgba([0, 0, 0, 255]),
            );
            renderer.draw_text(
                &mut img,
                font,
                scene.english_dialog,
                font_size,
                text_x,
                text_y,
                scene.text_color,
            );
        }
    }

    img
}

pub fn run_game_simulator_standalone() -> eframe::Result {
    unsafe {
        let class_name = w!("PS5SimulatorWindowClass");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: windows::Win32::System::LibraryLoader::GetModuleHandleW(PCWSTR::null())
                .unwrap_or_default()
                .into(),
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszClassName: class_name,
            ..Default::default()
        };

        if RegisterClassW(&wc) == 0 {
            eprintln!("[HATA] Win32 pencere sinifi kaydedilemedi (RegisterClassW == 0)");
            return Ok(());
        }

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let win_w = 1280;
        let win_h = 720;
        // Varsayilan 1080p ROI (360, 860, 1200x180) ile ortusecek alt-orta konum (1920x1080'de 320, 260)
        let win_x = if screen_w > win_w {
            (screen_w - win_w) / 2
        } else {
            0
        };
        let win_y = if screen_h > win_h {
            (screen_h - win_h - 100).max(0)
        } else {
            0
        };

        let window_title = w!("PS5 Oyun Ekrani Simulatoru");
        let hwnd = match CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            class_name,
            window_title,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            win_x,
            win_y,
            win_w,
            win_h,
            HWND::default(),
            windows::Win32::UI::WindowsAndMessaging::HMENU::default(),
            wc.hInstance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("[HATA] Native Win32 penceresi olusturulamadi: {}", e);
                return Ok(());
            }
        };

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        loop {
            let ret = GetMessageW(&mut msg, HWND::default(), 0, 0);
            if ret.0 == -1 {
                eprintln!("[HATA] GetMessageW dongusunde hata olustu");
                break;
            }
            if ret.0 == 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    Ok(())
}
