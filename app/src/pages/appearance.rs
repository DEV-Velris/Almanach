//! Carte « Apparence » de l'écran Paramètres : thème de départ et couleurs que le joueur règle lui-même.
use crate::i18n::{fmt_dec, tr, trf};
use crate::layout;
use crate::settings::{Lang, ThemeSettings};
use crate::theme::*;
use eframe::egui::{self, color_picker::Alpha, Color32, CornerRadius, PopupCloseBehavior, RichText, Stroke};

/// Largeur sous laquelle les trois colonnes de couleurs s'empilent : leurs libellés ne tiennent plus.
const COLORS_MIN: f32 = 680.0;

/// Nom d'un préréglage.
fn preset_name(lang: Lang, id: &str) -> &'static str {
    let key = match id {
        "forest" => "appearance.preset_forest",
        "night" => "appearance.preset_night",
        "charcoal" => "appearance.preset_charcoal",
        _ => "appearance.preset_light",
    };
    tr(lang, key)
}

/// Libellé d'une couleur réglable.
fn key_label(lang: Lang, key: &str) -> &'static str {
    let id = match key {
        "bg" => "appearance.color_bg",
        "panel" => "appearance.color_panel",
        "text" => "appearance.color_text",
        "muted" => "appearance.color_muted",
        "accent" => "appearance.color_accent",
        "green" => "appearance.color_green",
        "red" => "appearance.color_red",
        "orange" => "appearance.color_orange",
        "blue" => "appearance.color_blue",
        "panel2" => "appearance.color_panel2",
        "hover" => "appearance.color_hover",
        "border" => "appearance.color_border",
        _ => "appearance.color_faint",
    };
    tr(lang, id)
}

/// Pastille de couleur : un clic ouvre le sélecteur (carré teinte / saturation, curseur, saisie hexadécimale). Renvoie vrai si la couleur change.
fn swatch(ui: &mut egui::Ui, c: &mut Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 24.0), egui::Sense::click());
    let rect = snap(ui, rect);
    let r = CornerRadius::same(7);
    ui.painter().rect_filled(rect, r, *c);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, alpha(pal().text, if resp.hovered() { 90 } else { 40 })), egui::StrokeKind::Inside);
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, 7);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut changed = false;
    let hex_id = resp.id.with("hex");
    egui::Popup::from_toggle_button_response(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(230.0);
        changed |= egui::color_picker::color_picker_color32(ui, c, Alpha::Opaque);
        ui.add_space(6.0);
        // saisie hexadécimale : le texte en cours de frappe est gardé tel quel tant que le champ a le focus
        let mut text: String = ui.data_mut(|d| d.get_temp(hex_id)).unwrap_or_else(|| to_hex(*c));
        let r = text_input(ui, &mut text, "#rrggbb", 120.0);
        if r.changed() {
            if let Some(nc) = from_hex(&text) {
                *c = nc;
                changed = true;
            }
        }
        if !r.has_focus() {
            text = to_hex(*c);
        }
        ui.data_mut(|d| d.insert_temp(hex_id, text));
    });
    changed
}

/// Une ligne : pastille et libellé. Renvoie la nouvelle couleur si elle a changé.
fn color_row(ui: &mut egui::Ui, lang: Lang, key: &str, current: Color32) -> Option<Color32> {
    let mut c = current;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(CTRL_H);
        changed = swatch(ui, &mut c);
        ui.label(RichText::new(key_label(lang, key)).size(12.5));
    });
    changed.then_some(c)
}

/// Avertissements de lisibilité pour la palette choisie (rapports de contraste WCAG).
fn warnings(lang: Lang, p: &Palette) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |ratio: f32, min: f32, key: &str| {
        if ratio < min {
            out.push(trf(lang, key, &[("ratio", &fmt_dec(lang, ratio as f64, 1))]));
        }
    };
    check(contrast(p.text, p.panel), 4.5, "appearance.warn_text_cards");
    check(contrast(p.text, p.bg), 4.5, "appearance.warn_text_background");
    check(contrast(p.muted, p.panel), 3.0, "appearance.warn_muted");
    check(contrast(p.accent, p.panel), 3.0, "appearance.warn_accent");
    out
}

/// Dessine la carte ; renvoie vrai si le thème a changé (à enregistrer et à appliquer).
pub fn show(ui: &mut egui::Ui, lang: Lang, th: &mut ThemeSettings) -> bool {
    let mut changed = false;
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(tr(lang, "appearance.title")).strong());
        ui.label(muted(tr(lang, "appearance.intro")));
        ui.add_space(8.0);

        // thème de départ : un clic repart du préréglage et efface les couleurs choisies
        layout::flow(ui, |ui| {
            ui.set_min_height(CTRL_H + 2.0);
            segmented(ui, |ui| {
                for id in PRESETS {
                    if segment(ui, th.preset == id, preset_name(lang, id)).clicked() && (th.preset != id || !th.custom.is_empty()) {
                        th.preset = id.to_string();
                        th.custom.clear();
                        changed = true;
                    }
                }
            });
            if !th.custom.is_empty() {
                tag(ui, tr(lang, "appearance.customised"), pal().accent);
                if button_ghost_small(ui, tr(lang, "appearance.reset")).clicked() {
                    th.custom.clear();
                    changed = true;
                }
            }
        });
        ui.add_space(10.0);

        // les neuf couleurs réglables, en trois colonnes
        let current = th.palette();
        let mut edit: Option<(&'static str, Color32)> = None;
        layout::panes(ui, &[1.0, 1.0, 1.0], COLORS_MIN, |col, ui, _| {
            for key in BASE_KEYS.iter().skip(col * 3).take(3) {
                if let Some(c) = color_row(ui, lang, key, current.get(key).unwrap_or(Color32::BLACK)) {
                    edit = Some((key, c));
                }
            }
        });

        // couleurs déduites : repliées, pour qui veut tout régler
        ui.add_space(4.0);
        collapsing(ui, "theme_advanced", RichText::new(tr(lang, "appearance.advanced")).size(12.0).color(pal().muted), |ui| {
            ui.label(muted(tr(lang, "appearance.advanced_hint")));
            ui.add_space(4.0);
            layout::panes(ui, &[1.0, 1.0, 1.0], COLORS_MIN, |col, ui, _| {
                for key in DERIVED_KEYS.iter().skip(col * 2).take(2) {
                    if let Some(c) = color_row(ui, lang, key, current.get(key).unwrap_or(Color32::BLACK)) {
                        edit = Some((key, c));
                    }
                }
            });
        });
        if let Some((key, c)) = edit {
            th.custom.insert(key.to_string(), to_hex(c));
            changed = true;
        }

        let warn = warnings(lang, &th.palette());
        if !warn.is_empty() {
            ui.add_space(8.0);
            for w in warn {
                ui.label(RichText::new(w).size(12.0).color(pal().orange));
            }
        }
    });
    changed
}
