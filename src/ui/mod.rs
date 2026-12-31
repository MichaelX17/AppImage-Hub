pub mod animated_bg;
pub mod app_list;
pub mod background_card;
pub mod breakpoints;
pub mod colorpick;
pub mod confirm_dialog;
pub mod fonts;
pub mod format;
pub mod icons;
pub mod palette;
pub mod settings_panel;
pub mod side_panel;
pub mod theme;
pub mod update_state;

use eframe::egui;
use std::cell::RefCell;

const BRAND_LOGO_DIM: u32 = 96;

thread_local! {
    static BRAND_LOGO_TEX: RefCell<Option<egui::TextureHandle>> = const { RefCell::new(None) };
}

/// Returns a lightweight 96×96 GPU texture for the in-app brand logo (~36 KiB
/// instead of decoding the 512×512 packaging PNG into ~2 MiB of RAM + VRAM).
pub fn brand_logo_image(ctx: &egui::Context) -> egui::Image<'static> {
    let tex_id = BRAND_LOGO_TEX.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(handle) = slot.as_ref() {
            return Some(handle.id());
        }
        let img = image::load_from_memory_with_format(
            include_bytes!("../../assets/logo.png"),
            image::ImageFormat::Png,
        )
        .ok()?;
        let resized = img
            .resize(
                BRAND_LOGO_DIM,
                BRAND_LOGO_DIM,
                image::imageops::FilterType::Triangle,
            )
            .to_rgba8();
        let (w, h) = (resized.width() as usize, resized.height() as usize);
        let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], resized.as_raw());
        let handle = ctx.load_texture("brand_logo_96", color_img, egui::TextureOptions::LINEAR);
        let id = handle.id();
        *slot = Some(handle);
        Some(id)
    });
    match tex_id {
        Some(id) => egui::Image::from_texture((
            id,
            egui::vec2(BRAND_LOGO_DIM as f32, BRAND_LOGO_DIM as f32),
        )),
        None => egui::Image::new(egui::include_image!("../../assets/logo.png")),
    }
}
