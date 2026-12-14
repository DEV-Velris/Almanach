//! Carte « Apparence » de l'écran Paramètres : thème de départ et couleurs que le joueur règle lui-même.
use crate::settings::{Lang, ThemeSettings};
use crate::theme::*;
use eframe::egui::{self, color_picker::Alpha, Color32, CornerRadius, PopupCloseBehavior, RichText, Stroke};

/// Nom d'un préréglage.
fn preset_name(fr: bool, id: &str) -> &'static str {
    match (id, fr) {
        ("forest", true) => "Forêt",
        ("forest", false) => "Forest",
        ("night", true) => "Nuit",
        ("night", false) => "Night",
        ("charcoal", true) => "Charbon",
        ("charcoal", false) => "Charcoal",
        ("light", true) => "Clair",
        (_, _) => "Light",
    }
}

/// Libellé d'une couleur réglable.
fn key_label(fr: bool, key: &str) -> &'static str {
    match (key, fr) {
        ("bg", true) => "Fond",
        ("bg", false) => "Background",
        ("panel", true) => "Cartes",
        ("panel", false) => "Cards",
        ("text", true) => "Texte",
        ("text", false) => "Text",
        ("muted", true) => "Texte atténué",
        ("muted", false) => "Muted text",
        ("accent", true) => "Accent",
        ("accent", false) => "Accent",
        ("green", true) => "Vert (ok)",
        ("green", false) => "Green (ok)",
        ("red", true) => "Rouge (critique)",
        ("red", false) => "Red (critical)",
        ("orange", true) => "Orange (attention)",
        ("orange", false) => "Orange (warning)",
        ("blue", true) => "Bleu (info)",
        ("blue", false) => "Blue (info)",
        ("panel2", true) => "Boutons et champs",
        ("panel2", false) => "Buttons and fields",
        ("hover", true) => "Survol",
        ("hover", false) => "Hover",
        ("border", true) => "Filets",
        ("border", false) => "Lines",
        ("faint", true) => "Texte discret",
        (_, _) => "Faint text",
    }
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
fn color_row(ui: &mut egui::Ui, fr: bool, key: &str, current: Color32) -> Option<Color32> {
    let mut c = current;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(CTRL_H);
        changed = swatch(ui, &mut c);
        ui.label(RichText::new(key_label(fr, key)).size(12.5));
    });
    changed.then_some(c)
}

/// Avertissements de lisibilité pour la palette choisie (rapports de contraste WCAG).
fn warnings(fr: bool, p: &Palette) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |ratio: f32, min: f32, fr_text: &str, en_text: &str| {
        if ratio < min {
            out.push(format!("{} ({:.1} : 1)", if fr { fr_text } else { en_text }, ratio));
        }
    };
    check(contrast(p.text, p.panel), 4.5, "Le texte se lit mal sur les cartes", "Text is hard to read on cards");
    check(contrast(p.text, p.bg), 4.5, "Le texte se lit mal sur le fond", "Text is hard to read on the background");
    check(contrast(p.muted, p.panel), 3.0, "Le texte atténué est presque invisible sur les cartes", "Muted text is almost invisible on cards");
    check(contrast(p.accent, p.panel), 3.0, "L'accent est peu visible sur les cartes", "The accent is hard to see on cards");
    out
}

/// Dessine la carte ; renvoie vrai si le thème a changé (à enregistrer et à appliquer).
pub fn show(ui: &mut egui::Ui, lang: Lang, th: &mut ThemeSettings) -> bool {
    let fr = lang == Lang::Fr;
    let mut changed = false;
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(if fr { "Apparence" } else { "Appearance" }).strong());
        ui.label(muted(if fr { "Choisis un thème de départ, puis change les couleurs que tu veux : elles sont enregistrées avec les réglages." } else { "Pick a starting theme, then change any colour you like: they are saved with the settings." }));
        ui.add_space(8.0);

        // thème de départ : un clic repart du préréglage et efface les couleurs choisies
        ui.horizontal(|ui| {
            ui.set_min_height(CTRL_H + 2.0);
            segmented(ui, |ui| {
                for id in PRESETS {
                    if segment(ui, th.preset == id, preset_name(fr, id)).clicked() && (th.preset != id || !th.custom.is_empty()) {
                        th.preset = id.to_string();
                        th.custom.clear();
                        changed = true;
                    }
                }
            });
            if !th.custom.is_empty() {
                tag(ui, if fr { "Personnalisé" } else { "Customised" }, pal().accent);
                if button_ghost_small(ui, if fr { "Réinitialiser les couleurs" } else { "Reset colours" }).clicked() {
                    th.custom.clear();
                    changed = true;
                }
            }
        });
        ui.add_space(10.0);

        // les neuf couleurs réglables, en trois colonnes
        let current = th.palette();
        let mut edit: Option<(&'static str, Color32)> = None;
        split(ui, &[1.0, 1.0, 1.0], 16.0, |col, ui| {
            for key in BASE_KEYS.iter().skip(col * 3).take(3) {
                if let Some(c) = color_row(ui, fr, key, current.get(key).unwrap_or(Color32::BLACK)) {
                    edit = Some((key, c));
                }
            }
        });

        // couleurs déduites : repliées, pour qui veut tout régler
        ui.add_space(4.0);
        collapsing(ui, "theme_advanced", RichText::new(if fr { "Avancé : surfaces et filets" } else { "Advanced: surfaces and lines" }).size(12.0).color(pal().muted), |ui| {
            ui.label(muted(if fr { "Déduites du fond, des cartes et du texte ; une valeur réglée ici l'emporte." } else { "Derived from the background, cards and text; a value set here wins." }));
            ui.add_space(4.0);
            split(ui, &[1.0, 1.0, 1.0], 16.0, |col, ui| {
                for key in DERIVED_KEYS.iter().skip(col * 2).take(2) {
                    if let Some(c) = color_row(ui, fr, key, current.get(key).unwrap_or(Color32::BLACK)) {
                        edit = Some((key, c));
                    }
                }
            });
        });
        if let Some((key, c)) = edit {
            th.custom.insert(key.to_string(), to_hex(c));
            changed = true;
        }

        let warn = warnings(fr, &th.palette());
        if !warn.is_empty() {
            ui.add_space(8.0);
            for w in warn {
                ui.label(RichText::new(w).size(12.0).color(pal().orange));
            }
        }
    });
    changed
}
