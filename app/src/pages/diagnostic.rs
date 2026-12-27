//! Carte « Diagnostic » de l'écran Paramètres : ce que le mod a écrit, sa version, ses erreurs et ses temps de calcul. Sert à voir
//! d'un coup d'œil pourquoi une donnée manque (mod trop ancien, fichier pas réécrit, erreur du mod) et à me transmettre l'état exact
//! (bouton « Copier le diagnostic »).
use crate::data::*;
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::BTreeMap;

/// Version du mod que cette version de l'application attend (à relever à chaque nouvelle version du mod utile à l'application).
pub const EXPECTED_MOD: &str = "1.3.7.0";

/// Fonctions de l'application qui demandent une version minimale du mod : (version, français, anglais).
const FEATURES: &[(&str, &str, &str)] = &[
    ("0.4.1.0", "contours des champs sur la carte", "field outlines on the map"),
    ("0.5.0.0", "sol et herbes des champs des autres", "soil and weeds of other people's fields"),
    ("0.6.0.0", "prêts de Bank And Credit", "Bank And Credit loans"),
    ("0.7.1.0", "chaînes de production arrêtées (entrée manquante, sortie pleine)", "stopped production chains (missing input, full output)"),
    ("0.8.0.0", "rendement et taux de semis (Precision Farming)", "yield and seeding rate (Precision Farming)"),
    ("0.8.1.0", "multiplicateur et durée des grandes demandes", "great demand multiplier and duration"),
    ("1.2.0.0", "fond de la carte lu depuis le jeu (taille du terrain, emplacement de l'image)", "map background read from the game (terrain size, image location)"),
    ("1.3.0.0", "plantations sans champ (caféiers, bananiers…) sur la carte", "plantations without a field (coffee, bananas…) on the map"),
    ("1.3.4.0", "consommation de nourriture et d'eau par jour des bâtiments d'animaux", "daily food and water consumption of animal buildings"),
    ("1.3.5.0", "statistiques Precision Farming par parcelle", "Precision Farming statistics per parcel"),
    ("1.3.7.0", "pH visé selon chaque sol des champs mélangés", "target pH from every soil of mixed fields"),
];

/// « 0.8.1.0 » → [0, 8, 1, 0] ; None si ce n'est pas une version.
pub fn parse_version(v: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = v.trim().split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// true si `a` est strictement plus ancienne que `b`.
pub fn older(a: &str, b: &str) -> bool {
    match (parse_version(a), parse_version(b)) {
        (Some(mut x), Some(mut y)) => {
            let n = x.len().max(y.len());
            x.resize(n, 0);
            y.resize(n, 0);
            x < y
        }
        _ => false,
    }
}

pub struct Timing {
    pub section: String,
    pub last: f64,
    pub max: f64,
    pub runs: u64,
}

pub struct Report {
    pub connected: bool,
    pub age_secs: Option<u64>,
    /// version annoncée par le mod (status.json, sinon farm.json)
    pub mod_version: Option<String>,
    pub role: String,
    pub savegame: String,
    /// version → nombre de fichiers écrits par cette version (plusieurs versions = des fichiers pas réécrits depuis une ancienne partie)
    pub file_versions: BTreeMap<String, usize>,
    /// fonctions indisponibles avec la version installée : (français, anglais, version requise)
    pub missing: Vec<(&'static str, &'static str, &'static str)>,
    pub errors: Vec<(String, String)>,
    /// du plus lent au plus rapide
    pub timings: Vec<Timing>,
    /// (section, âge du fichier en secondes) ; None = fichier absent
    pub files: Vec<(String, Option<u64>)>,
    /// (nom, valeur) : mods détectés par le mod et état de lecture de quelques données
    pub compat: Vec<(String, String)>,
}

pub fn report(snap: &Snapshot, lang: Lang) -> Report {
    let fr = lang == Lang::Fr;
    let status = snap.data("status");
    let farm = snap.data("farm");
    let rules = snap.data("rules");
    let mod_version = snap.sections.get("status").map(|s| s_of(&s.data, "mod")).filter(|v| !v.is_empty()).or_else(|| snap.sections.get("farm").map(|s| s.mod_version.clone()).filter(|v| !v.is_empty()));
    let mut file_versions: BTreeMap<String, usize> = BTreeMap::new();
    for (name, sec) in &snap.sections {
        if name != "status" && !sec.mod_version.is_empty() {
            *file_versions.entry(sec.mod_version.clone()).or_default() += 1;
        }
    }
    let missing = match &mod_version {
        Some(v) => FEATURES.iter().filter(|(min, _, _)| older(v, min)).map(|(min, a, b)| (*a, *b, *min)).collect(),
        None => Vec::new(),
    };
    let errors = status.get("errors").and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect()).unwrap_or_default();
    let mut timings: Vec<Timing> = status
        .get("timingMs")
        .and_then(Value::as_object)
        .map(|o| o.iter().map(|(k, v)| Timing { section: k.clone(), last: f(v, "last"), max: f(v, "max"), runs: f(v, "runs") as u64 }).collect())
        .unwrap_or_default();
    timings.sort_by(|a, b| b.last.partial_cmp(&a.last).unwrap_or(std::cmp::Ordering::Equal));
    let files = SECTIONS.iter().map(|n| ((*n).to_string(), snap.sections.get(*n).and_then(|s| s.modified.elapsed().ok()).map(|d| d.as_secs()))).collect();

    let yes = |b: bool| (if b { if fr { "oui" } else { "yes" } } else if fr { "non" } else { "no" }).to_string();
    let present = |key: &str| -> String {
        let r = rules.get(key);
        match r.and_then(|x| x.get("present")).and_then(Value::as_bool) {
            Some(true) => format!("{} {}", if fr { "détecté" } else { "detected" }, r.map(|x| s_of(x, "version")).unwrap_or_default()).trim().to_string(),
            Some(false) => if fr { "absent" } else { "not found" }.to_string(),
            None => "?".to_string(),
        }
    };
    let mut compat = vec![
        ("Advanced Damage System".to_string(), present("ads")),
        ("Bank And Credit".to_string(), present("bank")),
        ("Precision Farming".to_string(), yes(rules.get("pf").and_then(|p| p.get("found")).and_then(Value::as_bool).unwrap_or(false))),
        (if fr { "Litres en tonnes" } else { "Litres to tonnes" }.to_string(), yes(rules.get("units").and_then(|u| u.get("litersToTonnes")).and_then(Value::as_bool).unwrap_or(false))),
    ];
    // données des versions récentes du mod : présentes dans les fichiers lus ?
    let fields = list(snap.data("fields"));
    if rules.get("pf").and_then(|p| p.get("found")).and_then(Value::as_bool).unwrap_or(false) {
        let with = |k: &str| fields.iter().filter(|x| x.get("pf").and_then(|p| p.get(k)).is_some()).count();
        compat.push((if fr { "Champs avec rendement lu" } else { "Fields with yield read" }.to_string(), format!("{} / {}", with("yield"), fields.len())));
        compat.push((if fr { "Champs avec taux de semis lu" } else { "Fields with seeding rate read" }.to_string(), format!("{} / {}", with("seedRate"), fields.len())));
    }
    let market = snap.data("market");
    if market.get("greatDemandsListFound").is_some() {
        compat.push((if fr { "Liste des grandes demandes du jeu" } else { "Game's great demand list" }.to_string(), yes(b(market, "greatDemandsListFound"))));
    }
    let sg = farm.get("savegame").unwrap_or(&Value::Null);
    let savegame = if sg.is_null() { String::new() } else { format!("{} (savegame{})", s_of(sg, "map"), f(sg, "index") as i64) };
    Report {
        connected: snap.connected(),
        age_secs: snap.age_secs(),
        mod_version,
        role: snap.sections.get("farm").map(|s| s.role.clone()).unwrap_or_default(),
        savegame,
        file_versions,
        missing,
        errors,
        timings,
        files,
        compat,
    }
}

fn s_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn ago(lang: Lang, secs: u64) -> String {
    let fr = lang == Lang::Fr;
    match secs {
        0..=59 => format!("{} {secs} s", if fr { "il y a" } else { "" }).trim().to_string(),
        60..=3599 => format!("{} {} min", if fr { "il y a" } else { "" }, secs / 60).trim().to_string(),
        3600..=86399 => format!("{} {} h", if fr { "il y a" } else { "" }, secs / 3600).trim().to_string(),
        _ => format!("{} {} j", if fr { "il y a" } else { "" }, secs / 86400).trim().to_string(),
    }
}

/// Le diagnostic en texte brut, à coller dans une conversation.
pub fn text(r: &Report, lang: Lang, app_version: &str) -> String {
    let fr = lang == Lang::Fr;
    let mut o = String::new();
    o.push_str(&format!("Almanach {app_version} · {} {}\n", if fr { "mod attendu" } else { "expected mod" }, EXPECTED_MOD));
    o.push_str(&format!("{}: {} · {} {}\n", if fr { "Jeu connecté" } else { "Game connected" }, r.connected, if fr { "dernier fichier" } else { "last file" }, r.age_secs.map(|a| ago(lang, a)).unwrap_or_else(|| "-".into())));
    o.push_str(&format!("{}: {} · {} {} · {}\n", if fr { "Mod installé" } else { "Installed mod" }, r.mod_version.clone().unwrap_or_else(|| "?".into()), if fr { "rôle" } else { "role" }, r.role, r.savegame));
    o.push_str(&format!("{}: {}\n", if fr { "Versions des fichiers" } else { "File versions" }, r.file_versions.iter().map(|(v, n)| format!("{v} ×{n}")).collect::<Vec<_>>().join(", ")));
    for (a, b, min) in &r.missing {
        o.push_str(&format!("{} {min}: {}\n", if fr { "Indisponible, demande le mod ≥" } else { "Unavailable, needs mod >=" }, if fr { a } else { b }));
    }
    if r.errors.is_empty() {
        o.push_str(&format!("{}: {}\n", if fr { "Erreurs du mod" } else { "Mod errors" }, if fr { "aucune" } else { "none" }));
    }
    for (k, v) in &r.errors {
        o.push_str(&format!("ERREUR {k}: {v}\n"));
    }
    for (k, v) in &r.compat {
        o.push_str(&format!("{k}: {v}\n"));
    }
    o.push_str(&format!("{}:\n", if fr { "Temps de calcul (dernier / max, ms)" } else { "Compute time (last / max, ms)" }));
    for t in &r.timings {
        o.push_str(&format!("  {}: {:.1} / {:.1} ({}×)\n", t.section, t.last, t.max, t.runs));
    }
    o.push_str(&format!("{}:\n", if fr { "Fichiers" } else { "Files" }));
    for (n, age) in &r.files {
        o.push_str(&format!("  {n}: {}\n", age.map(|a| ago(lang, a)).unwrap_or_else(|| if fr { "absent".into() } else { "missing".into() })));
    }
    o
}

/// Carte « Diagnostic » (écran Paramètres).
pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, app_version: &str) {
    let fr = lang == Lang::Fr;
    let r = report(snap, lang);
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(if fr { "Diagnostic" } else { "Diagnostics" }).strong());
            help(ui, if fr { "Montre ce que le mod du jeu a écrit : sa version, ses erreurs, le temps qu'il met à calculer chaque section et l'âge de chaque fichier. Utile si une donnée manque ou si le jeu rame. « Copier le diagnostic » met tout ça dans le presse-papiers pour le coller dans une conversation." } else { "Shows what the in-game mod wrote: its version, its errors, how long each section takes and the age of each file. Useful when data is missing or the game stutters. \"Copy diagnostics\" puts all of it on the clipboard." });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, if fr { "Copier le diagnostic" } else { "Copy diagnostics" }).clicked() {
                    ui.ctx().copy_text(text(&r, lang, app_version));
                }
            });
        });
        ui.add_space(6.0);
        let row = |ui: &mut egui::Ui, k: &str, v: &str, color: egui::Color32| {
            ui.horizontal(|ui| {
                ui.label(muted(k));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v).size(12.0).color(color)));
            });
        };
        let age = r.age_secs.map(|a| ago(lang, a)).unwrap_or_else(|| "—".into());
        if r.connected {
            row(ui, if fr { "Jeu" } else { "Game" }, &if fr { format!("connecté ({age})") } else { format!("connected ({age})") }, pal().green);
        } else {
            row(ui, if fr { "Jeu" } else { "Game" }, &if r.age_secs.is_some() { if fr { format!("pas de données fraîches (dernier fichier {age})") } else { format!("no fresh data (last file {age})") } } else if fr { "aucun fichier du mod trouvé".to_string() } else { "no mod file found".to_string() }, pal().orange);
        }
        if !r.savegame.is_empty() {
            row(ui, if fr { "Sauvegarde" } else { "Savegame" }, &format!("{} · {}", r.savegame, r.role), pal().text);
        }
        match &r.mod_version {
            Some(v) => {
                let old = older(v, EXPECTED_MOD);
                row(ui, if fr { "Mod du jeu" } else { "In-game mod" }, &format!("{v}{}", if old { format!(" ({} {EXPECTED_MOD})", if fr { "attendu" } else { "expected" }) } else { String::new() }), if old { pal().orange } else { pal().green });
            }
            None => row(ui, if fr { "Mod du jeu" } else { "In-game mod" }, if fr { "version inconnue" } else { "unknown version" }, pal().muted),
        }
        if r.file_versions.len() > 1 {
            row(ui, if fr { "Versions des fichiers" } else { "File versions" }, &r.file_versions.iter().map(|(v, n)| format!("{v} ×{n}")).collect::<Vec<_>>().join(" · "), pal().orange);
            ui.label(muted(if fr { "Plusieurs versions : certains fichiers datent d'une ancienne partie et n'ont pas été réécrits. Relance la partie." } else { "Several versions: some files come from an older session and were not rewritten. Restart the game." }));
        }
        for (a, b, min) in &r.missing {
            ui.label(RichText::new(format!("{} {min} : {}", if fr { "Indisponible, demande le mod ≥" } else { "Unavailable, needs mod ≥" }, if fr { a } else { b })).size(12.0).color(pal().orange));
        }
        ui.add_space(4.0);
        if r.errors.is_empty() {
            row(ui, if fr { "Erreurs du mod" } else { "Mod errors" }, if fr { "aucune" } else { "none" }, pal().green);
        } else {
            for (k, v) in &r.errors {
                ui.label(RichText::new(format!("{k} : {v}")).size(12.0).color(pal().red));
            }
        }
        for (k, v) in &r.compat {
            row(ui, k, v, pal().text);
        }
        ui.add_space(4.0);
        collapsing(ui, "diag_timing", RichText::new(if fr { "Temps de calcul du mod (ms)" } else { "Mod compute time (ms)" }).size(12.0), |ui| {
            ui.label(muted(if fr { "Dernier calcul / le plus long. Au-delà de 40 ms le mod ralentit lui-même la section pour ne pas gêner le jeu." } else { "Last run / longest. Above 40 ms the mod slows the section down by itself so the game is not disturbed." }));
            for t in &r.timings {
                row(ui, &format!("{} ({}×)", t.section, t.runs), &format!("{:.1} / {:.1}", t.last, t.max), if t.last > 40.0 { pal().red } else if t.last > 25.0 { pal().orange } else { pal().text });
            }
        });
        collapsing(ui, "diag_files", RichText::new(if fr { "Fichiers du mod" } else { "Mod files" }).size(12.0), |ui| {
            for (n, a) in &r.files {
                row(ui, &format!("{n}.json"), &a.map(|a| ago(lang, a)).unwrap_or_else(|| if fr { "absent".into() } else { "missing".into() }), if a.is_some() { pal().text } else { pal().faint });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn put(snap: &mut Snapshot, name: &str, json: Value) {
        snap.sections.insert(name.into(), Arc::new(parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(older("0.7.4.0", "0.8.0.0"));
        assert!(older("0.8.0.0", "0.8.1.0"));
        assert!(!older("0.8.1.0", "0.8.1.0"));
        assert!(!older("0.10.0.0", "0.9.0.0"), "0.10 est plus récent que 0.9 (pas une comparaison de texte)");
        assert!(older("0.8", "0.8.0.1"));
        assert!(!older("?", "0.8.0.0"));
        assert_eq!(parse_version("0.8.1.0"), Some(vec![0, 8, 1, 0]));
    }

    #[test]
    fn old_mod_lists_missing_features_and_stale_files() {
        let mut snap = Snapshot::default();
        put(&mut snap, "status", serde_json::json!({"mod": "0.7.1.0", "schema": 2, "seq": 1, "errors": {"fields": "boom"}, "timingMs": {"fields": {"last": 26.0, "max": 30.0, "runs": 3}, "bank": {"last": 0.6, "max": 2.3, "runs": 9}}}));
        put(&mut snap, "farm", serde_json::json!({"mod": "0.7.0.0", "role": "single", "seq": 1, "gameTime": null, "data": {"savegame": {"map": "Le Mechet", "index": 4}}}));
        put(&mut snap, "rules", serde_json::json!({"mod": "0.7.1.0", "seq": 1, "gameTime": null, "data": {"ads": {"present": true, "version": "0.9.2.8"}, "bank": {"present": false}, "pf": {"found": true}, "units": {"litersToTonnes": true}}}));
        put(&mut snap, "fields", serde_json::json!({"mod": "0.7.1.0", "seq": 1, "gameTime": null, "data": [{"id": "1", "pf": {"nitrogen": 1}}, {"id": "2", "pf": {"yield": 100.0, "seedRate": 2}}]}));
        let r = report(&snap, Lang::Fr);
        assert_eq!(r.mod_version.as_deref(), Some("0.7.1.0"));
        assert_eq!(r.role, "single");
        assert_eq!(r.savegame, "Le Mechet (savegame4)");
        // rendement (0.8.0.0), grandes demandes (0.8.1.0) et fond de carte (1.2.0.0) plantations (1.3.0.0), consommation des animaux (1.3.4.0) et statistiques PF (1.3.5.0) manquent ; les fonctions plus anciennes sont là
        let mins: Vec<&str> = r.missing.iter().map(|m| m.2).collect();
        assert_eq!(mins, vec!["0.8.0.0", "0.8.1.0", "1.2.0.0", "1.3.0.0", "1.3.4.0", "1.3.5.0", "1.3.7.0"]);
        assert_eq!(r.errors, vec![("fields".to_string(), "boom".to_string())]);
        assert_eq!(r.timings[0].section, "fields", "le plus lent d'abord");
        // une version par fichier : 0.7.0.0 (farm) et 0.7.1.0 (rules, fields)
        assert_eq!(r.file_versions.get("0.7.0.0"), Some(&1));
        assert_eq!(r.file_versions.get("0.7.1.0"), Some(&2));
        assert!(r.compat.iter().any(|c| c.0 == "Bank And Credit" && c.1 == "absent"));
        assert!(r.compat.iter().any(|c| c.0 == "Advanced Damage System" && c.1 == "détecté 0.9.2.8"));
        assert!(r.compat.iter().any(|c| c.0.starts_with("Champs avec rendement") && c.1 == "1 / 2"));
        let t = text(&r, Lang::Fr, "0.20.0");
        assert!(t.contains("Almanach 0.20.0") && t.contains("ERREUR fields: boom") && t.contains("0.8.0.0: rendement et taux de semis"), "{t}");
        // les fichiers jamais écrits sont signalés
        assert!(r.files.iter().any(|f| f.0 == "bank" && f.1.is_none()));
    }

    #[test]
    fn up_to_date_mod_has_nothing_missing() {
        let mut snap = Snapshot::default();
        put(&mut snap, "status", serde_json::json!({"mod": "1.3.7.0", "errors": {}, "timingMs": {}}));
        let r = report(&snap, Lang::En);
        assert!(r.missing.is_empty() && r.errors.is_empty());
        assert!(text(&r, Lang::En, "x").contains("Mod errors: none"));
    }
}
