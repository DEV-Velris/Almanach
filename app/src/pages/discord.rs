//! Carte « Discord » de l'écran Paramètres.
use crate::data::Snapshot;
use crate::discord::{buttons, example, label_ok, lines, save_example, save_lines, url_ok};
use crate::i18n::{tr, trf};
use crate::settings::{Discord, Lang};
use crate::theme::*;
use eframe::egui::{self, CornerRadius, Margin, RichText};

/// Texte et adresse en cours de saisie : retenus en quittant le champ, pour ne pas publier une adresse à moitié tapée.
pub struct Edit {
    pub label: String,
    pub url: String,
}

impl Edit {
    pub fn of(cfg: &Discord) -> Self {
        Self { label: cfg.label.clone(), url: cfg.url.clone() }
    }
}

/// Renvoie true si un réglage a changé.
pub fn show(ui: &mut egui::Ui, lang: Lang, cfg: &mut Discord, edit: &mut Edit, snap: &Snapshot) -> bool {
    let mut changed = false;
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(tr(lang, "discord.title")).strong());
        ui.label(muted(tr(lang, "discord.about")));
        ui.add_space(6.0);
        changed |= checkbox(ui, &mut cfg.enabled, tr(lang, "discord.enable")).changed();
        ui.label(muted(tr(lang, "discord.when")));
        ui.label(muted(tr(lang, "discord.when_save")));
        ui.add_space(10.0);
        preview(ui, lang, cfg, snap);
        ui.add_space(10.0);
        changed |= checkbox(ui, &mut cfg.hide_second, tr(lang, "discord.hide_second")).changed();
        if cfg.hide_second {
            return;
        }
        ui.add_space(6.0);
        ui.label(muted(tr(lang, "discord.own_button")));
        ui.add_space(4.0);
        ui.label(RichText::new(tr(lang, "discord.label")).strong());
        let mut left = text_input(ui, &mut edit.label, tr(lang, "discord.button_help"), f32::INFINITY).lost_focus();
        let (label, url) = (edit.label.trim(), edit.url.trim());
        if !label.is_empty() && !label_ok(label) {
            problem(ui, tr(lang, "discord.bad_label"));
        } else if label.is_empty() && !url.is_empty() {
            problem(ui, tr(lang, "discord.both"));
        }
        ui.add_space(4.0);
        ui.label(RichText::new(tr(lang, "discord.url")).strong());
        left |= text_input(ui, &mut edit.url, "https://", f32::INFINITY).lost_focus();
        let (label, url) = (edit.label.trim(), edit.url.trim());
        if !url.is_empty() && !url_ok(url) {
            problem(ui, tr(lang, "discord.bad_url"));
        } else if url.is_empty() && !label.is_empty() {
            problem(ui, tr(lang, "discord.both"));
        }
        if left && (cfg.label != label || cfg.url != url) {
            (cfg.label, cfg.url) = (label.to_string(), url.to_string());
            changed = true;
        }
    });
    changed
}

fn problem(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(pal().red)).wrap());
}

/// Ce que verront les autres : la partie lue, ou un exemple.
fn preview(ui: &mut egui::Ui, lang: Lang, cfg: &Discord, snap: &Snapshot) {
    let save = snap.save.is_some();
    let live = snap.sections.contains_key("farm");
    let shown = match (save, live) {
        (false, true) => lines(snap, lang),
        (false, false) => example(lang),
        (true, true) => save_lines(snap, lang),
        (true, false) => save_example(lang),
    };
    ui.label(RichText::new(tr(lang, if live { "discord.preview" } else { "discord.preview_example" })).strong());
    egui::Frame::new().fill(pal().bg).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(460.0));
        let text = |ui: &mut egui::Ui, t: RichText| ui.add(egui::Label::new(t).wrap());
        text(ui, RichText::new("Almanach").strong());
        if let Some(t) = shown.activity {
            text(ui, RichText::new(t).size(12.5));
        }
        match (shown.place, shown.weather) {
            (Some(a), Some(b)) => {
                text(ui, RichText::new(a).size(12.5));
                text(ui, muted(trf(lang, "discord.alternates", &[("text", &b)])));
            }
            (a, b) => {
                if let Some(t) = a.or(b) {
                    text(ui, RichText::new(t).size(12.5));
                }
            }
        }
        text(ui, muted(tr(lang, if save { "discord.elapsed_save" } else { "discord.elapsed" })));
        ui.add_space(4.0);
        crate::layout::flow(ui, |ui| {
            for (label, _) in buttons(lang, cfg) {
                tag(ui, &label, pal().accent);
            }
        });
    });
    ui.label(muted(tr(lang, "discord.buttons_note")));
}
