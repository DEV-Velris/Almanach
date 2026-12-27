//! Carte « Mises à jour » de l'écran Paramètres.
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
    let fr = lang == Lang::Fr;
    let (mut changed, mut action) = (false, None);
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(if fr { "Mises à jour" } else { "Updates" }).strong());
        ui.label(muted(format!("{} {current}", if fr { "Version installée :" } else { "Installed version:" })));
        ui.add_space(6.0);
        let status: Option<(String, egui::Color32)> = match state {
            State::Idle => None,
            State::Checking => Some(((if fr { "Recherche…" } else { "Checking…" }).into(), pal().muted)),
            State::UpToDate => Some(((if fr { "Tu as la dernière version." } else { "You have the latest version." }).into(), pal().green)),
            State::Available(v) => Some((format!("{} {}", if fr { "Nouvelle version disponible :" } else { "New version available:" }, show_version(v)), pal().accent)),
            State::Downloading(v) => Some((format!("{} {}…", if fr { "Téléchargement de la version" } else { "Downloading version" }, show_version(v)), pal().muted)),
            State::Launched => Some(((if fr { "Installation…" } else { "Installing…" }).into(), pal().muted)),
            State::Failed(p) => Some((problem(fr, p).into(), pal().red)),
        };
        if let Some((text, color)) = status {
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            if let State::Available(v) = state {
                if primary_button(ui, if fr { "Installer la mise à jour" } else { "Install update" }).clicked() {
                    action = Some(Action::Install(v));
                }
            }
            let busy = matches!(state, State::Checking | State::Downloading(_) | State::Launched);
            ui.add_enabled_ui(!busy, |ui| {
                if button(ui, if fr { "Vérifier maintenant" } else { "Check now" }).clicked() {
                    action = Some(Action::Check);
                }
            });
        });
        ui.add_space(6.0);
        changed = checkbox(ui, auto, if fr { "chercher les mises à jour au démarrage" } else { "check for updates at startup" }).changed();
        ui.label(muted(if fr { "Almanach interroge github.com ; rien de ta partie n'est envoyé." } else { "Almanach queries github.com; nothing from your game is sent." }));
    });
    (changed, action)
}

fn problem(fr: bool, p: Problem) -> &'static str {
    match (p, fr) {
        (Problem::Network, true) => "Impossible de joindre github.com. Réessaie plus tard.",
        (Problem::Network, false) => "Could not reach github.com. Try again later.",
        (Problem::Signature, true) => "Signature invalide : la mise à jour n'a pas été lancée.",
        (Problem::Signature, false) => "Invalid signature: the update was not started.",
        (Problem::Launch, true) => "L'installeur n'a pas pu être lancé (antivirus ?).",
        (Problem::Launch, false) => "The installer could not be started (antivirus?).",
    }
}
