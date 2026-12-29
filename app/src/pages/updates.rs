//! Carte « Mises à jour » de l'écran Paramètres.
use crate::i18n::{tr, trf};
use crate::settings::Lang;
use crate::theme::*;
use crate::update::{show_version, Problem, State, Version};
use eframe::egui::{self, RichText};

pub enum Action {
    Check,
    Install(Version),
}

/// Renvoie (réglage modifié, demande de l'utilisateur).
pub fn show(ui: &mut egui::Ui, lang: Lang, current: &str, state: State, auto: &mut bool) -> (bool, Option<Action>) {
    let (mut changed, mut action) = (false, None);
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(tr(lang, "updates.title")).strong());
        ui.label(muted(trf(lang, "updates.installed", &[("version", &current)])));
        ui.add_space(6.0);
        let status: Option<(String, egui::Color32)> = match state {
            State::Idle => None,
            State::Checking => Some((tr(lang, "updates.checking").into(), pal().muted)),
            State::UpToDate => Some((tr(lang, "updates.up_to_date").into(), pal().green)),
            State::Available(v) => Some((trf(lang, "updates.available", &[("version", &show_version(v))]), pal().accent)),
            State::Downloading(v) => Some((trf(lang, "updates.downloading", &[("version", &show_version(v))]), pal().muted)),
            State::Launched => Some((tr(lang, "updates.installing").into(), pal().muted)),
            State::Failed(p) => Some((problem(lang, p).into(), pal().red)),
        };
        if let Some((text, color)) = status {
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
            ui.add_space(6.0);
        }
        crate::layout::flow(ui, |ui| {
            if let State::Available(v) = state {
                if primary_button(ui, tr(lang, "updates.install")).clicked() {
                    action = Some(Action::Install(v));
                }
            }
            let busy = matches!(state, State::Checking | State::Downloading(_) | State::Launched);
            ui.add_enabled_ui(!busy, |ui| {
                if button(ui, tr(lang, "updates.check_now")).clicked() {
                    action = Some(Action::Check);
                }
            });
        });
        ui.add_space(6.0);
        changed = checkbox(ui, auto, tr(lang, "updates.auto")).changed();
        ui.label(muted(tr(lang, "updates.privacy")));
    });
    (changed, action)
}

fn problem(lang: Lang, p: Problem) -> &'static str {
    match p {
        Problem::Network => tr(lang, "updates.problem.network"),
        Problem::Signature => tr(lang, "updates.problem.signature"),
        Problem::Launch => tr(lang, "updates.problem.launch"),
    }
}
