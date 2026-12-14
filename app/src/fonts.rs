//! Polices intégrées : Inter (texte, licence OFL, assets/INTER-LICENSE.txt) en deux graisses, et Lucide (icônes, voir `icons`).
//! Les polices par défaut d'egui restent derrière Inter pour les caractères qu'il ne contient pas.
use eframe::egui::{self, FontFamily};
use std::sync::Arc;

/// Graisse « medium » d'Inter : boutons, filtres, étiquettes, valeurs. Le texte courant reste en Regular.
pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-Regular.ttf"))));
    fonts.font_data.insert("inter-medium".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-Medium.ttf"))));
    fonts.font_data.insert("lucide".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/lucide.ttf"))));

    // Inter devant la police par défaut d'egui, qui sert de repli (symboles rares)
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut regular = vec!["inter".to_string()];
    regular.extend(fallback.iter().cloned());
    let mut med = vec!["inter-medium".to_string()];
    med.extend(fallback);
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(medium(), med);
    fonts.families.insert(crate::icons::family(), vec!["lucide".into()]);
    ctx.set_fonts(fonts);
}
