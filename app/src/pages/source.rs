//! Sources « sauvegarde » et « serveur » (détail dans `server.rs`) : carte de choix dans les Paramètres, carte d'état de la barre latérale, ce qui manque à un écran, diagnostic.
use crate::catalog::Missing;
use crate::data::{arr, b, list, s, Snapshot};
use crate::i18n::{tr, trf, trn};
use crate::layout;
use crate::pages::diagnostic::ago;
use crate::pages::server;
use crate::save::{cut_farms_text, farm_label, show_date, Cut, SaveView, Status};
use crate::remote::link::Step;
use crate::settings::{Lang, Settings, Source};
use crate::soil::{Detail, Report};
use crate::theme::*;
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;

/// Ce que le joueur demande depuis une carte affichée à la place d'un écran.
#[derive(Debug, PartialEq)]
pub enum Go {
    Settings,
    Farm(i64),
}

fn wrapped(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).wrap());
}

fn age(lang: Lang, save: &SaveView) -> Option<String> {
    save.modified.and_then(|m| m.elapsed().ok()).map(|d| ago(lang, d.as_secs()))
}

/// Une sauvegarde de serveur plus vieille que ça n'est plus présentée comme suivie en direct (le jeu enregistre toutes les 10 min).
const OLD: Duration = Duration::from_secs(3600);

/// De quand date le fichier lu ; sans heure sûre, la date écrite par le jeu.
fn when(lang: Lang, save: &SaveView) -> Option<String> {
    let date = || save.info.as_ref().map(|i| show_date(lang, &i.date)).filter(|d| !d.is_empty());
    age(lang, save).map(|age| trf(lang, "server.age", &[("age", &age)])).or_else(date)
}

/// D'où viennent les données d'un serveur quand ce n'est pas du dossier de la partie, ou depuis quand rien de plus récent n'y arrive.
pub fn origin_text(lang: Lang, save: &SaveView) -> Option<String> {
    save.server.as_ref()?;
    save.info.as_ref()?; // rien n'est encore lu
    let old = save.modified.and_then(|m| m.elapsed().ok()).is_some_and(|age| age >= OLD);
    let copy = save.copy.then(|| trf(lang, "source.copy", &[("when", &when(lang, save).unwrap_or_else(|| "?".into()))]));
    let stale = old.then(|| tr(lang, "source.nothing_newer").to_string());
    let lines: Vec<String> = copy.into_iter().chain(stale).collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}

/// « Sauvegarde du 31/01/2026 », ou « Sauvegarde lue » si elle ne porte pas de date.
fn save_title(lang: Lang, save: &SaveView) -> String {
    dated(lang, save, "source.save_of")
}

fn dated(lang: Lang, save: &SaveView, key: &str) -> String {
    match save.info.as_ref().map(|i| i.date.as_str()).filter(|d| !d.is_empty()) {
        Some(date) => trf(lang, key, &[("date", &show_date(lang, date))]),
        None => tr(lang, "status.save").into(),
    }
}

/// Couleur et texte court de l'état de la sauvegarde.
pub fn status_text(lang: Lang, save: &SaveView) -> (egui::Color32, String) {
    match save.status() {
        // texte court : la date doit tenir sur la ligne
        Status::Ready => (if kept_problem(lang, save).is_some() { pal().orange } else { pal().blue }, dated(lang, save, "status.save_of")),
        Status::NoPath if save.server.is_some() => (pal().orange, tr(lang, "status.server_none").into()),
        Status::Reading if save.server.is_some() => (pal().faint, tr(lang, "status.server_reading").into()),
        Status::Failed if save.server.is_some() => (pal().red, tr(lang, "status.server_failed").into()),
        Status::NoPath => (pal().orange, tr(lang, "status.save_none").into()),
        Status::Reading => (pal().faint, tr(lang, "status.save_reading").into()),
        Status::Failed => (pal().red, tr(lang, "status.save_failed").into()),
        Status::ChooseFarm => (pal().orange, tr(lang, "status.save_farm").into()),
    }
}

/// Contenu de la carte d'état (bas de la barre latérale) : on regarde une sauvegarde, et de quand elle date.
pub fn status(ui: &mut egui::Ui, lang: Lang, save: &SaveView) {
    let (color, text) = status_text(lang, save);
    ui.horizontal(|ui| {
        dot(ui, color);
        ui.add(egui::Label::new(RichText::new(text).size(12.0).strong()).wrap());
    });
    if let Some(info) = &save.info {
        let farm = save.farm_name(lang);
        let line = [info.map.as_str(), farm.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        ui.add(egui::Label::new(muted(line)).truncate());
    }
    let line = match save.copy {
        true => when(lang, save).map(|when| trf(lang, "status.copy", &[("when", &when)])),
        false => age(lang, save).map(|age| trf(lang, "status.file_changed", &[("age", &age)])),
    };
    if let Some(line) = line {
        ui.add(egui::Label::new(RichText::new(line).size(11.0).color(pal().faint)).truncate());
    }
}

fn farm_chips(ui: &mut egui::Ui, lang: Lang, save: &SaveView) -> Option<i64> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for (id, name) in save.info.iter().flat_map(|i| &i.farms) {
            if chip(ui, save.farm == Some(*id), &farm_label(lang, *id, name)).clicked() {
                picked = Some(*id);
            }
        }
    });
    if save.info.as_ref().is_some_and(|i| i.more_farms) {
        wrapped(ui, RichText::new(cut_farms_text(lang)).size(12.0).color(pal().orange));
    }
    picked
}

/// Les listes de cet écran que la sauvegarde remplit au-delà de ce qu'Almanach lit.
pub fn cut_notes(ui: &mut egui::Ui, lang: Lang, snap: &Snapshot, lists: &[Cut]) {
    for cut in snap.save.iter().flat_map(|save| &save.cut).filter(|c| lists.contains(c)) {
        wrapped(ui, RichText::new(cut.text(lang)).size(12.0).color(pal().orange));
    }
}

/// Les bâtiments dont la fiche manque, et pourquoi : (texte, le joueur peut y remédier). `keys` : jeu introuvable, mod absent, fiche
/// illisible, DLC.
pub fn missing_sheets(lang: Lang, all: &[&Value], keys: [&'static str; 4]) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for ((code, fixable), key) in [("no_game", true), ("no_mod", true), ("unreadable", false), ("dlc", false)].into_iter().zip(keys) {
        let these: Vec<&&Value> = all.iter().filter(|v| s(v, "sheet") == code).collect();
        // un bâtiment peut avoir plusieurs stockages
        let n = these.iter().map(|v| s(v, "id")).collect::<BTreeSet<_>>().len();
        if n > 0 {
            let names: BTreeSet<&str> = these.iter().map(|v| s(v, "source")).filter(|n| !n.is_empty()).collect();
            let more = if names.len() > 3 { format!(" +{}", names.len() - 3) } else { String::new() };
            let mods = names.into_iter().take(3).collect::<Vec<_>>().join(", ") + &more;
            out.push((trn(lang, key, n as i64, &[("n", &n), ("mods", &mods)]), fixable));
        }
    }
    out
}

/// Ces textes au-dessus d'un écran, en orange quand le joueur peut y remédier.
pub fn sheet_notes(ui: &mut egui::Ui, notes: Vec<(String, bool)>) {
    for (text, fixable) in notes {
        wrapped(ui, RichText::new(text).size(12.0).color(if fixable { pal().orange } else { pal().muted }));
    }
}

/// De quand datent À faire et Alertes.
pub fn as_of(ui: &mut egui::Ui, lang: Lang, save: &SaveView) {
    wrapped(ui, muted(format!("{}. {}", save_title(lang, save), tr(lang, "source.as_of"))));
}

/// Bâtiments et machines sans fiche : leur contenance est inconnue, donc leurs niveaux ne donnent pas d'alerte.
fn unwatched(snap: &Snapshot) -> usize {
    let machines = list(snap.data("vehicles")).iter().filter(|v| b(v, "motorized"));
    let places = list(snap.data("husbandries")).iter().chain(list(snap.data("productions"))).chain(arr(snap.data("storage"), "silos"));
    machines.chain(places).filter(|v| !s(v, "sheet").is_empty()).map(|v| s(v, "id")).collect::<BTreeSet<_>>().len()
}

/// Ce que les alertes d'une sauvegarde ne peuvent pas voir : fichiers illisibles, prêts inconnus, fiches absentes.
pub fn blind_spots(ui: &mut egui::Ui, lang: Lang, snap: &Snapshot, save: &SaveView) {
    let bank = snap.data("rules").get("bank").is_some_and(|m| b(m, "present"));
    for (unread, key) in [(save.no_animals, "source.watch_unread"), (save.no_vehicles, "source.no_vehicles"), (bank && snap.data("bank").is_null(), "source.watch_loans_unread")] {
        if unread {
            wrapped(ui, RichText::new(tr(lang, key)).size(12.0).color(pal().orange));
        }
    }
    ground_notes(ui, lang, snap, save, false);
    let n = unwatched(snap);
    if n > 0 {
        wrapped(ui, muted(trn(lang, "source.unwatched", n as i64, &[("n", &n)])));
    }
}

/// Pourquoi l'état des champs est moins sûr, ou absent : (texte, le joueur peut y remédier).
pub fn ground_text(lang: Lang, ground: &Report) -> Option<(&'static str, bool)> {
    let (key, fixable) = match (ground.no_map, ground.detail) {
        _ if ground.no_fields => ("source.no_fields", true),
        (Some(Missing::Dlc | Missing::Locked), _) => ("source.ground_dlc", false),
        (Some(Missing::NoGame), _) => ("source.ground_no_game", true),
        (Some(Missing::NoMod), _) => ("source.ground_no_mod", true),
        (Some(Missing::Unreadable), _) => ("source.ground_unreadable", false),
        (None, Detail::Mismatch) => ("source.ground_mismatch", true),
        (None, Detail::Pending) => ("source.ground_pending", false),
        (None, Detail::Single) => ("source.ground_single", true),
        (None, Detail::Full) => return None,
    };
    Some((tr(lang, key), fixable))
}

/// D'où vient l'état des champs, et ce qui en manque. `all` : aussi ce qui n'est qu'approché, pour l'écran Champs.
pub fn ground_notes(ui: &mut egui::Ui, lang: Lang, snap: &Snapshot, save: &SaveView, all: bool) {
    let ground = &save.ground;
    let mut note = |text: &str, orange: bool| wrapped(ui, RichText::new(text).size(12.0).color(if orange { pal().orange } else { pal().muted }));
    if let Some((text, fixable)) = ground_text(lang, ground) {
        note(text, fixable);
    }
    if ground.no_fields {
        return;
    }
    let unsure = snap.fields().iter().filter(|v| b(v, "unsure")).count();
    for (n, key) in [(ground.unread, "source.fields_unread"), (unsure, "source.fields_unsure"), (if all { ground.skipped } else { 0 }, "source.fields_skipped")] {
        if n > 0 {
            note(&trn(lang, key, n as i64, &[("n", &n)]), key != "source.fields_unsure");
        }
    }
    if ground.no_precision {
        note(tr(lang, "source.no_precision"), true);
    }
    if save.cut.contains(&Cut::Fields) && all {
        note(&Cut::Fields.text(lang), true);
    }
    if all && ground.detail == Detail::Full {
        note(tr(lang, "source.ground_approx"), false);
    }
}

/// Usines et stockages : ce que les fiches absentes empêchent de montrer.
pub const WORKS_NOTES: [&str; 4] = ["source.works_no_game", "source.works_no_mod", "source.works_unreadable", "source.works_dlc"];

/// Pas de ferme à montrer (rien de choisi, illisible, plusieurs fermes) : une carte prend la place de l'écran.
pub fn waiting(ui: &mut egui::Ui, lang: Lang, save: &SaveView) -> Option<Go> {
    let mut go = None;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let status = save.status();
        let (title, text) = match status {
            Status::NoPath | Status::Reading | Status::Failed if save.server.is_some() && save.problem.is_none() => {
                let title = match status {
                    Status::NoPath => "server.todo_title",
                    Status::Reading => "server.reading_title",
                    _ => "server.failed_title",
                };
                (tr(lang, title), save.server.as_ref().map(|v| server::headline(lang, v)).unwrap_or_default())
            }
            Status::NoPath => (tr(lang, "source.none_title"), tr(lang, "source.none_text").to_string()),
            Status::ChooseFarm => (tr(lang, "source.which_farm"), tr(lang, "source.several_farms").to_string()),
            Status::Failed => (tr(lang, "source.failed_title"), save.problem.as_ref().map(|p| p.text(lang)).unwrap_or_default()),
            Status::Reading | Status::Ready => (tr(lang, "source.reading"), String::new()),
        };
        ui.label(RichText::new(title).size(15.0).strong());
        ui.add_space(4.0);
        if !text.is_empty() {
            wrapped(ui, muted(text));
        }
        if status == Status::ChooseFarm {
            ui.add_space(8.0);
            go = farm_chips(ui, lang, save).map(Go::Farm);
            if let Some(p) = &save.problem {
                ui.add_space(6.0);
                wrapped(ui, RichText::new(p.text(lang)).size(12.5).color(pal().orange));
            }
        } else if status != Status::Reading {
            ui.add_space(10.0);
            if primary_button(ui, tr(lang, "source.open_settings")).clicked() {
                go = Some(Go::Settings);
            }
        }
    });
    go
}

/// Ce qui empêche de relire la sauvegarde affichée : elle-même, ou le serveur d'où elle vient.
fn kept_problem(lang: Lang, save: &SaveView) -> Option<String> {
    let server = || save.server.as_ref().filter(|v| v.trouble.is_some() || v.step == Step::NeedPassword).map(|v| server::headline(lang, v));
    save.problem.as_ref().map(|p| p.text(lang)).or_else(server)
}

/// La dernière relecture a échoué : on le dit, l'état d'avant reste affiché.
pub fn kept_text(lang: Lang, save: &SaveView) -> Option<String> {
    let problem = kept_problem(lang, save).filter(|_| save.status() == Status::Ready)?;
    Some(trf(lang, "source.kept", &[("problem", &problem)]))
}

/// Une sauvegarde à choisir.
pub struct Row<'a> {
    pub key: String,
    pub index: u32,
    pub name: &'a str,
    pub map: &'a str,
    pub date: String,
}

/// Renvoie la clé de la ligne cliquée ; `current` est celle de la sauvegarde choisie.
pub fn save_table(ui: &mut egui::Ui, lang: Lang, rows: &[Row], current: &str) -> Option<String> {
    let mut picked = None;
    if layout::tight(ui) && ui.available_width() < 640.0 {
        // deux lignes par sauvegarde : numéro et date, puis nom et carte
        for f in rows {
            let date_w = layout::widest(ui, [f.date.clone()]);
            let w = [ui.available_width() - 2.0 * ROW_PAD - ROW_GAP - date_w, date_w];
            let resp = table_row(ui, &w, 46.0, f.key == current, |i, ui| {
                if i == 1 {
                    return cell_text(ui, muted(&f.date));
                }
                ui.vertical(|ui| {
                    ui.add_space(3.0);
                    cell_text(ui, RichText::new(trf(lang, "source.slot", &[("n", &f.index)])).size(12.5).strong());
                    cell_text(ui, muted([f.name, f.map].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ")));
                });
            });
            if resp.on_hover_text(format!("{} · {}", f.name, f.map)).clicked() {
                picked = Some(f.key.clone());
            }
        }
        return picked;
    }
    let w = col_widths(ui.available_width(), &[1.1, 1.6, 1.6, 1.0]);
    for f in rows {
        let resp = table_row(ui, &w, 30.0, f.key == current, |i, ui| match i {
            0 => cell_text(ui, RichText::new(trf(lang, "source.slot", &[("n", &f.index)])).size(12.5).strong()),
            1 => cell_text(ui, RichText::new(f.name).size(12.5)),
            2 => cell_text(ui, muted(f.map)),
            _ => cell_text(ui, muted(&f.date)),
        });
        if resp.clicked() {
            picked = Some(f.key.clone());
        }
    }
    picked
}

/// Carte « Source des données » des Paramètres. `edit` est le texte du champ en cours de saisie. Renvoie true si un réglage change.
/// `game_edit` est celui du dossier du jeu, `server_edit` la saisie de l'adresse d'un serveur (et les demandes à lui transmettre).
pub fn settings_card(ui: &mut egui::Ui, lang: Lang, settings: &mut Settings, edit: &mut String, game_edit: &mut String, server_edit: &mut server::Edit, save: Option<&SaveView>) -> bool {
    let mut changed = false;
    // au changement de source, l'état affiché est encore celui de l'autre pendant une seconde
    let save = save.filter(|v| v.server.is_some() == (settings.source == Source::Server));
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(tr(lang, "source.title")).strong());
        segmented(ui, |ui| {
            changed |= choice(ui, &mut settings.source, Source::Mod, tr(lang, "source.mod")).changed();
            changed |= choice(ui, &mut settings.source, Source::Save, tr(lang, "source.save")).changed();
            changed |= choice(ui, &mut settings.source, Source::Server, tr(lang, "source.server")).changed();
        });
        match settings.source {
            Source::Mod => {
                wrapped(ui, muted(tr(lang, "source.mod_hint")));
                return;
            }
            Source::Save => changed |= local_save(ui, lang, settings, edit, save),
            Source::Server => changed |= server::show(ui, lang, settings, server_edit, save.and_then(|v| v.server.as_ref())),
        }
        let Some(save) = save else { return };
        ui.add_space(10.0);
        match save.status() {
            // la partie « serveur » vient de le dire
            Status::NoPath | Status::Reading | Status::Failed if save.server.is_some() && save.problem.is_none() => {}
            Status::NoPath => {}
            Status::Reading => {
                ui.label(muted(tr(lang, "source.reading")));
            }
            Status::Failed => wrapped(ui, RichText::new(save.problem.as_ref().map(|p| p.text(lang)).unwrap_or_default()).size(12.5).color(pal().red)),
            Status::ChooseFarm | Status::Ready => {
                let name = save.info.as_ref().map(|i| i.name.clone()).unwrap_or_default();
                wrapped(ui, RichText::new([name, save_title(lang, save)].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ")).size(12.5).color(pal().green));
                if let Some(text) = origin_text(lang, save) {
                    wrapped(ui, RichText::new(text).size(12.5).color(pal().orange));
                }
                // un problème du serveur est déjà écrit au-dessus
                if let Some(text) = kept_text(lang, save).filter(|_| save.server.is_none() || save.problem.is_some()) {
                    wrapped(ui, RichText::new(text).size(12.5).color(pal().orange));
                }
                if let Some(info) = save.info.as_ref().filter(|i| i.farms.len() > 1) {
                    ui.add_space(10.0);
                    ui.label(RichText::new(tr(lang, "source.your_farm")).strong());
                    if let Some(id) = farm_chips(ui, lang, save) {
                        settings.save_farms.insert(info.id.clone(), id);
                        changed = true;
                    }
                }
            }
        }
        ui.add_space(10.0);
        changed |= game_folder(ui, lang, settings, game_edit, save);
    });
    changed
}

/// Une sauvegarde de ce PC : dans le dossier du jeu, ou à un autre endroit.
fn local_save(ui: &mut egui::Ui, lang: Lang, settings: &mut Settings, edit: &mut String, save: Option<&SaveView>) -> bool {
    let mut changed = false;
    wrapped(ui, muted(tr(lang, "source.save_hint")));
    ui.add_space(10.0);
    ui.label(RichText::new(tr(lang, "source.on_this_pc")).strong());
    let found = save.map(|v| v.found.as_slice()).unwrap_or(&[]);
    let rows: Vec<Row> = found.iter().map(|f| Row { key: f.path.display().to_string(), index: f.index, name: &f.name, map: &f.map, date: show_date(lang, &f.date) }).collect();
    if rows.is_empty() {
        ui.label(muted(tr(lang, "source.none_here")));
    } else if let Some(path) = save_table(ui, lang, &rows, &settings.save_path) {
        changed |= path != settings.save_path;
        *edit = path.clone();
        settings.save_path = path;
    }
    ui.add_space(10.0);
    ui.label(RichText::new(tr(lang, "source.other")).strong());
    let resp = text_input(ui, edit, tr(lang, "source.path_hint"), f32::INFINITY);
    if resp.lost_focus() && *edit != settings.save_path {
        settings.save_path = edit.clone();
        changed = true;
    }
    wrapped(ui, muted(tr(lang, "source.drop_hint")));
    changed
}

/// Où est le jeu : trouvé tout seul, ou saisi. Ses fichiers donnent les noms, prix et moteurs des véhicules.
fn game_folder(ui: &mut egui::Ui, lang: Lang, settings: &mut Settings, edit: &mut String, save: &SaveView) -> bool {
    ui.label(RichText::new(tr(lang, "source.game")).strong());
    let resp = text_input(ui, edit, tr(lang, "source.game_path_hint"), f32::INFINITY);
    let changed = resp.lost_focus() && *edit != settings.game_dir;
    if changed {
        settings.game_dir = edit.clone();
    }
    if save.wrong_game {
        wrapped(ui, RichText::new(tr(lang, "source.game_wrong")).size(12.5).color(pal().orange));
    }
    match &save.game {
        Some(path) => wrapped(ui, RichText::new(trf(lang, "source.game_found", &[("path", &path.display())])).size(12.5).color(pal().green)),
        None => wrapped(ui, RichText::new(tr(lang, "source.game_missing")).size(12.5).color(pal().orange)),
    }
    wrapped(ui, muted(tr(lang, "source.game_hint")));
    changed
}

/// (libellé, valeur) du diagnostic. Le chemin n'y est pas : il contient souvent le nom du joueur, et ce texte se colle dans une conversation.
fn report(snap: &Snapshot, lang: Lang, save: &SaveView) -> Vec<(String, String)> {
    let mut rows = vec![(
        tr(lang, "diagnostic.savegame").to_string(),
        match save.status() {
            Status::NoPath | Status::Reading | Status::Failed if save.server.is_some() => status_text(lang, save).1,
            Status::Ready | Status::ChooseFarm => save_title(lang, save),
            Status::NoPath => tr(lang, "status.save_none").into(),
            Status::Reading => tr(lang, "status.save_reading").into(),
            Status::Failed => tr(lang, "status.save_failed").into(),
        },
    )];
    let mut add = |key: &'static str, value: String| rows.push((tr(lang, key).to_string(), value));
    // l'état de la connexion, jamais l'hôte ni le compte
    if let Some(view) = &save.server {
        add("source.server", server::headline(lang, view));
    }
    if let Some(text) = origin_text(lang, save) {
        add("source.diag_origin", text);
    }
    if let Some(p) = &save.problem {
        add("source.diag_problem", p.text(lang));
    }
    if let Some(info) = &save.info {
        add("source.diag_map", info.map.clone());
        add("source.diag_farms", info.farms.len().to_string());
        add("source.diag_files", save.files.join(", "));
    }
    add("source.game", tr(lang, if save.game.is_some() { "source.diag_found" } else { "source.diag_not_found" }).into());
    let vehicles = list(snap.data("vehicles"));
    if save.no_vehicles {
        add("nav.vehicles", tr(lang, "source.no_vehicles").into());
    } else if !vehicles.is_empty() {
        let without = |reason: &'static str| vehicles.iter().filter(move |v| s(v, "sheet") == reason);
        add("source.diag_sheets", format!("{} / {}", vehicles.iter().filter(|v| s(v, "sheet").is_empty()).count(), vehicles.len()));
        let absent: std::collections::BTreeSet<&str> = without("no_mod").map(|v| s(v, "source")).collect();
        if !absent.is_empty() {
            add("source.diag_absent_mods", absent.into_iter().collect::<Vec<_>>().join(", "));
        }
    }
    let herds = list(snap.data("husbandries"));
    if save.no_animals {
        add("nav.animals", tr(lang, "source.no_animals").into());
    } else if !herds.is_empty() {
        add("source.diag_barns", format!("{} / {}", herds.iter().filter(|h| s(h, "sheet").is_empty()).count(), herds.len()));
        add("source.diag_rules", tr(lang, if herds.iter().any(|h| !s(h, "rules").is_empty()) { "source.diag_not_found" } else { "source.diag_found" }).into());
    }
    // un bâtiment peut être une usine et un entrepôt : compté une fois
    let works: std::collections::BTreeMap<&str, bool> = list(snap.data("productions")).iter().chain(arr(snap.data("storage"), "silos")).map(|v| (s(v, "id"), s(v, "sheet").is_empty())).collect();
    if !works.is_empty() {
        add("source.diag_works", format!("{} / {}", works.values().filter(|known| **known).count(), works.len()));
    }
    if save.farm.is_some() && save.no_items {
        add("nav.storage", tr(lang, "source.no_bales").into());
    }
    if save.farm.is_some() {
        for (missing, page, text) in [(save.no_market, "nav.market", "source.no_market"), (save.no_economy, "nav.market", "source.no_economy"), (save.no_contracts, "nav.contracts", "source.no_contracts")] {
            if missing {
                add(page, tr(lang, text).into());
            }
        }
    }
    if save.farm.is_some() {
        add("source.fields_diag", ground_text(lang, &save.ground).map_or(tr(lang, "source.diag_found"), |(text, _)| text).into());
        if save.ground.no_precision {
            rows.push(("Precision Farming".into(), tr(lang, "source.no_precision").into()));
        }
    }
    let rules = snap.data("rules");
    if !rules.is_null() {
        for (name, key) in [("Bank And Credit", "bank"), ("Advanced Damage System", "ads")] {
            let present = rules.get(key).filter(|m| b(m, "present"));
            let value = present.map(|m| trf(lang, "diagnostic.detected", &[("version", &s(m, "version"))])).unwrap_or_else(|| tr(lang, "diagnostic.mod_not_found").into());
            rows.push((name.into(), value));
        }
    }
    rows
}

/// Diagnostic quand on lit une sauvegarde : rien sur le mod Almanach, qui n'est pas attendu ici.
pub fn diagnostic(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, save: &SaveView, app_version: &str) {
    let rows = report(snap, lang, save);
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "diagnostic.title")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, tr(lang, "diagnostic.copy")).clicked() {
                    let lines = rows.iter().map(|(k, v)| format!("{k}: {v}\n")).collect::<String>();
                    ui.ctx().copy_text(format!("Almanach {app_version}\n{lines}"));
                }
            });
        });
        ui.add_space(6.0);
        for (k, v) in &rows {
            if layout::tight(ui) {
                layout::pair(ui, muted(k), RichText::new(v).size(12.0));
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(muted(k));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(v).size(12.0)).truncate()).on_hover_text(v);
                });
            });
        }
    });
}

/// Pendant qu'un fichier survole la fenêtre.
pub fn drop_overlay(ctx: &egui::Context, lang: Lang) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop_overlay")));
    let rect = ctx.content_rect();
    painter.rect_filled(rect, 0.0, alpha(pal().bg, 215));
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, tr(lang, "source.drop_here"), egui::FontId::proportional(20.0), pal().accent);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::{Info, Problem};

    #[test]
    fn copied_diagnostic_has_no_path_and_does_not_ask_for_the_mod() {
        let info = Info { id: "x".into(), name: "Test".into(), map: "Carte".into(), date: "2026-01-31".into(), farms: vec![(1, "A".into())], more_farms: false };
        let save = SaveView { chosen: true, info: Some(info), farm: Some(1), problem: Some(Problem::Unreadable("farms.xml")), ..Default::default() };
        let rows = report(&Snapshot::default(), Lang::Fr, &save);
        let text = rows.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n");
        assert!(text.contains("31/01/2026") && text.contains("farms.xml"), "{text}");
        assert!(!text.to_lowercase().contains("mod "), "{text}");
        assert!(kept_text(Lang::Fr, &save).unwrap().contains("farms.xml"));
        assert!(kept_text(Lang::Fr, &SaveView { problem: None, ..save }).is_none());
    }
}
