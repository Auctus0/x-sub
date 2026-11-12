use egui::{Color32, CornerRadius, FontFamily, FontId, Rect, Shape, Stroke, StrokeKind, TextStyle, Ui, Visuals};

/// Sistemdeki Segoe UI Semibold (seguisb.ttf) fontunu birincil arayuz fontu olarak yukler.
/// Tum etiketler, butonlar, acilir menuler ve altyazi katmani 13px Tok (Semibold) gorunume kavusur.
pub fn configure_turkish_fonts(ctx: &egui::Context) {
    let fonts_dir = std::env::var_os("WINDIR")
        .map(|w| std::path::PathBuf::from(w).join("Fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"));

    let semibold_bytes = ["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf", "arial.ttf"]
        .iter()
        .find_map(|name| std::fs::read(fonts_dir.join(name)).ok());

    let mut fonts = egui::FontDefinitions::default();

    if let Some(bytes) = semibold_bytes {
        let font_data = std::sync::Arc::new(egui::FontData::from_owned(bytes));
        fonts
            .font_data
            .insert("segoe_ui_semibold".to_owned(), font_data.clone());
        fonts
            .font_data
            .insert("subtitle_bold_tr".to_owned(), font_data);

        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "segoe_ui_semibold".to_owned());
        }
        fonts.families.insert(
            FontFamily::Name("subtitle_bold".into()),
            vec!["subtitle_bold_tr".to_owned()],
        );
    } else {
        // Fallback: Windows fontlari okunamazsa subtitle_bold ailesini varsayilan Proportional ile kaydet
        let fallback = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(FontFamily::Name("subtitle_bold".into()), fallback);
    }

    ctx.set_fonts(fonts);
}

/// Win32 Koyu Tema (Varyant 4) ve Segoe UI Semibold 13px Tok tipografi.
pub fn apply_minimal_dark_theme(ctx: &egui::Context) {
    configure_turkish_fonts(ctx);
    let mut visuals = Visuals::dark();

    visuals.panel_fill = COLOR_BG_PANEL;
    visuals.window_fill = COLOR_BG_PANEL;
    visuals.faint_bg_color = Color32::from_rgb(0x28, 0x28, 0x28);
    visuals.extreme_bg_color = Color32::from_rgb(0x14, 0x14, 0x14);

    visuals.window_stroke = Stroke::new(1.0_f32, COLOR_BORDER_CARD);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(0x1c, 0x1c, 0x1c);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, COLOR_BORDER_CARD);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT_NORMAL);

    // Standart Win32 Buton ve Girdiler (#2d2d2d zemin, #484848 kenarlik)
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(0x2d, 0x2d, 0x2d);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x48, 0x48, 0x48));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT_NORMAL);

    // Hover
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x38, 0x38, 0x38);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x5a, 0x5a, 0x5a));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT_BRIGHT);

    // Aktif / Secili (#0067c0)
    visuals.widgets.active.bg_fill = COLOR_ACCENT_BLUE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x33, 0x99, 0xff));
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT_BRIGHT);

    visuals.widgets.open.bg_fill = Color32::from_rgb(0x32, 0x32, 0x32);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, COLOR_ACCENT_BLUE);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT_BRIGHT);

    visuals.selection.bg_fill = COLOR_ACCENT_BLUE;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x33, 0x99, 0xff));

    visuals.override_text_color = Some(COLOR_TEXT_NORMAL);

    // Keskin Win32 kose yapisi
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.widgets.noninteractive.corner_radius = CornerRadius::ZERO;
    visuals.widgets.inactive.corner_radius = CornerRadius::ZERO;
    visuals.widgets.hovered.corner_radius = CornerRadius::ZERO;
    visuals.widgets.active.corner_radius = CornerRadius::ZERO;
    visuals.widgets.open.corner_radius = CornerRadius::ZERO;

    ctx.set_visuals(visuals);

    // Tum metin stillerini 13px Segoe UI Semibold olarak sabitle
    let mut style = (*ctx.style()).clone();
    let font_13 = FontId::new(13.0, FontFamily::Proportional);
    style.text_styles.insert(TextStyle::Body, font_13.clone());
    style.text_styles.insert(TextStyle::Button, font_13.clone());
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace));
    style.text_styles.insert(TextStyle::Small, font_13.clone());
    style.text_styles.insert(TextStyle::Heading, font_13);

    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.window_margin = egui::Margin::same(8);
    ctx.set_style(style);
}

/// Klasik Win32 GroupBox (<fieldset><legend>Baslik</legend>...</fieldset>) cizici.
pub fn win32_groupbox<R>(
    ui: &mut Ui,
    title: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let border_idx = ui.painter().add(Shape::Noop);
    let legend_bg_idx = ui.painter().add(Shape::Noop);
    let legend_text_idx = ui.painter().add(Shape::Noop);

    let inner_margin = egui::Margin {
        left: 10,
        right: 10,
        top: 16,
        bottom: 9,
    };

    let frame_resp = egui::Frame::NONE.inner_margin(inner_margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add_contents(ui)
    });

    let rect = frame_resp.response.rect;
    let border_rect = Rect::from_min_max(egui::pos2(rect.min.x, rect.min.y + 7.0), rect.max);

    let galley = ui.painter().layout_no_wrap(
        title.to_string(),
        FontId::new(13.0, FontFamily::Proportional),
        COLOR_TEXT_NORMAL,
    );
    let text_pos = egui::pos2(rect.min.x + 8.0, rect.min.y - 1.0);
    let bg_rect = Rect::from_min_size(
        egui::pos2(text_pos.x - 4.0, rect.min.y),
        egui::vec2(galley.size().x + 8.0, galley.size().y),
    );

    ui.painter().set(
        border_idx,
        Shape::rect_stroke(
            border_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, COLOR_BORDER_CARD),
            StrokeKind::Inside,
        ),
    );
    ui.painter().set(
        legend_bg_idx,
        Shape::rect_filled(bg_rect, CornerRadius::ZERO, COLOR_BG_PANEL),
    );
    ui.painter().set(
        legend_text_idx,
        Shape::galley(text_pos, galley, COLOR_TEXT_NORMAL),
    );

    frame_resp.inner
}

pub const COLOR_BG_PANEL: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const COLOR_BG_CARD: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const COLOR_BG_STATUS: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
pub const COLOR_BORDER_CARD: Color32 = Color32::from_rgb(0x40, 0x40, 0x40);

pub const COLOR_TEXT_MUTED: Color32 = Color32::from_rgb(0x9e, 0x9e, 0x9e);
pub const COLOR_TEXT_NORMAL: Color32 = Color32::from_rgb(0xe0, 0xe0, 0xe0);
pub const COLOR_TEXT_BRIGHT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);

pub const COLOR_STATUS_OK: Color32 = Color32::from_rgb(0x4e, 0xc9, 0xb0);
pub const COLOR_STATUS_WARN: Color32 = Color32::from_rgb(0xce, 0x91, 0x78);
pub const COLOR_STATUS_ERR: Color32 = Color32::from_rgb(0xd8, 0x3b, 0x1e);
pub const COLOR_ACCENT_BLUE: Color32 = Color32::from_rgb(0x00, 0x67, 0xc0);
