//! Identité visuelle : logo intégré à l'exe (icône de fenêtre, barre latérale, notifications).
//! Les images sont générées par `tools/make_logo.py` dans `assets/icon/`.

use eframe::egui;

const ICON_256: &[u8] = include_bytes!("../assets/icon/icon_256.png");
const ICON_64: &[u8] = include_bytes!("../assets/icon/icon_64.png");

fn decode(bytes: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Some(([info.width as usize, info.height as usize], buf))
}

/// Icône de la fenêtre (barre des tâches, Alt+Tab).
pub fn window_icon() -> Option<egui::IconData> {
    let ([w, h], rgba) = decode(ICON_256)?;
    Some(egui::IconData { rgba, width: w as u32, height: h as u32 })
}

/// Logo pour l'interface (chargé une fois, gardé dans le contexte egui).
pub fn logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("almanach_logo");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let ([w, h], rgba) = decode(ICON_64)?;
    let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    let opts = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    let tex = ctx.load_texture("almanach_logo", img, opts);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// En-tête de la barre latérale : logo + nom. Repli sur un « A » jaune si l'image ne se décode pas. `name` faux = le logo seul, centré.
pub fn header(ui: &mut egui::Ui, name: bool) {
    use crate::theme::pal;
    ui.horizontal(|ui| {
        if !name {
            ui.add_space(((ui.available_width() - 32.0) / 2.0).max(0.0));
        }
        let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
        match logo(ui.ctx()) {
            Some(tex) => {
                ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(r, egui::CornerRadius::same(8), pal().accent);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(16.0), pal().bg);
            }
        }
        if name {
            ui.label(egui::RichText::new("Almanach").size(15.0).strong());
        }
    });
}

/// Écrit l'icône des notifications dans `%APPDATA%\Almanach\icon.png` (Windows lit l'icône d'une appli depuis un fichier).
/// Retourne le chemin si le fichier est en place.
pub fn notification_icon_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from)?;
    let dir = base.join("Almanach");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("icon.png");
    let up_to_date = std::fs::read(&path).map(|b| b == ICON_256).unwrap_or(false);
    if !up_to_date {
        std::fs::write(&path, ICON_256).ok()?;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icons_decode() {
        let i = window_icon().expect("icône 256 décodable");
        assert_eq!((i.width, i.height), (256, 256));
        assert_eq!(i.rgba.len(), 256 * 256 * 4);
        // coin transparent (carré arrondi), centre opaque
        assert_eq!(i.rgba[3], 0);
        assert_eq!(i.rgba[(128 * 256 + 128) * 4 + 3], 255);
        let ([w, h], _) = decode(ICON_64).expect("icône 64 décodable");
        assert_eq!((w, h), (64, 64));
    }
}
