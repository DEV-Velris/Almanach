//! Icônes Lucide (licence ISC, assets/LUCIDE-LICENSE.txt) : police intégrée, glyphes par code.
use eframe::egui::{self, Color32, FontFamily, FontId};
use std::sync::Arc;

pub const DASHBOARD: &str = "\u{e1c1}";
pub const TRUCK: &str = "\u{e194}";
pub const SPROUT: &str = "\u{e1eb}";
pub const PACKAGE: &str = "\u{e129}";
pub const FACTORY: &str = "\u{e29f}";
pub const PAW: &str = "\u{e4f5}";
pub const TREND: &str = "\u{e191}";
pub const WALLET: &str = "\u{e204}";
pub const FILE: &str = "\u{e0cc}";
pub const BELL: &str = "\u{e059}";
pub const SETTINGS: &str = "\u{e154}";
pub const SUN: &str = "\u{e178}";
pub const CLOUD_SUN: &str = "\u{e216}";
pub const CLOUD: &str = "\u{e088}";
pub const RAIN: &str = "\u{e08e}";
pub const SNOW: &str = "\u{e165}";
pub const FOG: &str = "\u{e214}";
pub const CHEV_UP: &str = "\u{e070}";
pub const CHEV_DOWN: &str = "\u{e06d}";
pub const CHEV_LEFT: &str = "\u{e06e}";
pub const CHEV_RIGHT: &str = "\u{e06f}";
pub const SORT: &str = "\u{e37d}";
pub const MAP: &str = "\u{e110}";
pub const ZOOM_IN: &str = "\u{e1b6}";
pub const ZOOM_OUT: &str = "\u{e1b7}";
pub const MAXIMIZE: &str = "\u{e112}";
pub const WIND: &str = "\u{e1b0}";
pub const LIST_CHECKS: &str = "\u{e1d0}";

pub fn family() -> FontFamily {
    FontFamily::Name("icons".into())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("lucide".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/lucide.ttf"))));
    fonts.families.insert(family(), vec!["lucide".into()]);
    ctx.set_fonts(fonts);
}

pub fn paint(ui: &egui::Ui, center: egui::Pos2, glyph: &str, size: f32, color: Color32) {
    ui.painter().text(center, egui::Align2::CENTER_CENTER, glyph, FontId::new(size, family()), color);
}
