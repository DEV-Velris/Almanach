//! Carte « Diagnostic » de l'écran Paramètres : ce que le mod a écrit, sa version, ses erreurs et ses temps de calcul. Sert à voir
//! d'un coup d'œil pourquoi une donnée manque (mod trop ancien, fichier pas réécrit, erreur du mod) et à me transmettre l'état exact
//! (bouton « Copier le diagnostic »).
use crate::data::*;
use crate::i18n::{fmt_dec, tr, trf};
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::BTreeMap;

/// Version du mod que cette version de l'application attend (à relever à chaque nouvelle version du mod utile à l'application).
pub const EXPECTED_MOD: &str = "1.3.8.0";

/// Fonctions de l'application qui demandent une version minimale du mod : (version, clé du texte).
const FEATURES: &[(&str, &str)] = &[
    ("0.4.1.0", "diagnostic.feature_field_outlines"),
    ("0.5.0.0", "diagnostic.feature_others_soil"),
    ("0.6.0.0", "diagnostic.feature_bank_loans"),
    ("0.7.1.0", "diagnostic.feature_stopped_chains"),
    ("0.8.0.0", "diagnostic.feature_yield_seeding"),
    ("0.8.1.0", "diagnostic.feature_great_demand"),
    ("1.2.0.0", "diagnostic.feature_map_background"),
    ("1.3.0.0", "diagnostic.feature_plantations"),
    ("1.3.4.0", "diagnostic.feature_animal_consumption"),
    ("1.3.5.0", "diagnostic.feature_pf_stats"),
    ("1.3.7.0", "diagnostic.feature_mixed_soil_ph"),
    ("1.3.8.0", "diagnostic.feature_ground_bales"),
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
    /// fonctions indisponibles avec la version installée : (clé du texte, version requise)
    pub missing: Vec<(&'static str, &'static str)>,
    pub errors: Vec<(String, String)>,
    /// du plus lent au plus rapide
    pub timings: Vec<Timing>,
    /// (section, âge du fichier en secondes) ; None = fichier absent
    pub files: Vec<(String, Option<u64>)>,
    /// (nom, valeur) : mods détectés par le mod et état de lecture de quelques données
    pub compat: Vec<(String, String)>,
}

pub fn report(snap: &Snapshot, lang: Lang) -> Report {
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
        Some(v) => FEATURES.iter().filter(|(min, _)| older(v, min)).map(|(min, key)| (*key, *min)).collect(),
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

    let yes = |b: bool| tr(lang, if b { "diagnostic.yes" } else { "diagnostic.no" }).to_string();
    let present = |key: &str| -> String {
        let r = rules.get(key);
        match r.and_then(|x| x.get("present")).and_then(Value::as_bool) {
            Some(true) => trf(lang, "diagnostic.detected", &[("version", &r.map(|x| s_of(x, "version")).unwrap_or_default())]).trim().to_string(),
            Some(false) => tr(lang, "diagnostic.mod_not_found").to_string(),
            None => "?".to_string(),
        }
    };
    let mut compat = vec![
        ("Advanced Damage System".to_string(), present("ads")),
        ("Bank And Credit".to_string(), present("bank")),
        ("Precision Farming".to_string(), yes(rules.get("pf").and_then(|p| p.get("found")).and_then(Value::as_bool).unwrap_or(false))),
        (tr(lang, "diagnostic.liters_to_tonnes").to_string(), yes(rules.get("units").and_then(|u| u.get("litersToTonnes")).and_then(Value::as_bool).unwrap_or(false))),
    ];
    // données des versions récentes du mod : présentes dans les fichiers lus ?
    let fields = list(snap.data("fields"));
    if rules.get("pf").and_then(|p| p.get("found")).and_then(Value::as_bool).unwrap_or(false) {
        let with = |k: &str| fields.iter().filter(|x| x.get("pf").and_then(|p| p.get(k)).is_some()).count();
        compat.push((tr(lang, "diagnostic.fields_with_yield").to_string(), format!("{} / {}", with("yield"), fields.len())));
        compat.push((tr(lang, "diagnostic.fields_with_seed_rate").to_string(), format!("{} / {}", with("seedRate"), fields.len())));
    }
    let market = snap.data("market");
    if market.get("greatDemandsListFound").is_some() {
        compat.push((tr(lang, "diagnostic.great_demand_list").to_string(), yes(b(market, "greatDemandsListFound"))));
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

pub fn ago(lang: Lang, secs: u64) -> String {
    let (key, n) = match secs {
        0..=59 => ("diagnostic.ago_seconds", secs),
        60..=3599 => ("diagnostic.ago_minutes", secs / 60),
        3600..=86399 => ("diagnostic.ago_hours", secs / 3600),
        _ => ("diagnostic.ago_days", secs / 86400),
    };
    trf(lang, key, &[("n", &n)])
}

/// Remplace « C:/Users/<nom> » par « ~ » : une erreur Lua peut citer un chemin complet. Sans séparateur après le nom, le reste du
/// mot part avec lui : mieux vaut en cacher trop.
fn hide_home(text: &str) -> String {
    let lower = text.to_ascii_lowercase(); // mêmes positions que `text`
    let separator = ['/', '\\'];
    let (mut out, mut at) = (String::new(), 0);
    while let Some(found) = lower[at..].find("users").map(|i| at + i) {
        let after = &text[found + "users".len()..];
        let name = after.trim_start_matches(separator);
        if name.len() == after.len() {
            out.push_str(&text[at..found + "users".len()]);
            at = found + "users".len();
            continue;
        }
        let before = &text[at..found];
        // la lettre du disque part aussi
        let disk = before.trim_end_matches(separator).strip_suffix(':').and_then(|d| d.strip_suffix(|c: char| c.is_ascii_alphabetic()));
        out.push_str(disk.unwrap_or(before));
        out.push('~');
        let end = name.find(separator).or_else(|| name.find([' ', '"', '\'', '\n'])).unwrap_or(name.len());
        at = text.len() - name.len() + end;
    }
    out.push_str(&text[at..]);
    out
}

/// Le diagnostic en texte brut, à coller dans une conversation.
pub fn text(r: &Report, lang: Lang, app_version: &str) -> String {
    let mut o = String::new();
    let mut line = |l: &str| {
        o.push_str(&hide_home(l));
        o.push('\n');
    };
    line(&trf(lang, "diagnostic.report_header", &[("app", &app_version), ("mod", &EXPECTED_MOD)]));
    line(&trf(lang, "diagnostic.report_connected", &[("connected", &r.connected), ("age", &r.age_secs.map(|a| ago(lang, a)).unwrap_or_else(|| "-".into()))]));
    line(&trf(lang, "diagnostic.report_mod", &[("version", &r.mod_version.clone().unwrap_or_else(|| "?".into())), ("role", &r.role), ("savegame", &r.savegame)]));
    line(&trf(lang, "diagnostic.report_file_versions", &[("versions", &r.file_versions.iter().map(|(v, n)| format!("{v} ×{n}")).collect::<Vec<_>>().join(", "))]));
    for (key, min) in &r.missing {
        line(&trf(lang, "diagnostic.report_missing", &[("min", min), ("feature", &tr(lang, key))]));
    }
    if r.errors.is_empty() {
        line(tr(lang, "diagnostic.report_no_errors"));
    }
    for (k, v) in &r.errors {
        line(&trf(lang, "diagnostic.report_error", &[("section", k), ("error", v)]));
    }
    for (k, v) in &r.compat {
        line(&format!("{k}: {v}"));
    }
    line(tr(lang, "diagnostic.report_timings"));
    for t in &r.timings {
        line(&format!("  {}: {:.1} / {:.1} ({}×)", t.section, t.last, t.max, t.runs));
    }
    line(tr(lang, "diagnostic.report_files"));
    for (n, age) in &r.files {
        line(&format!("  {n}: {}", age.map(|a| ago(lang, a)).unwrap_or_else(|| tr(lang, "diagnostic.file_missing").into())));
    }
    o
}

/// Carte « Diagnostic » (écran Paramètres).
pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, app_version: &str) {
    let r = report(snap, lang);
    card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "diagnostic.title")).strong());
            help(ui, tr(lang, "diagnostic.help"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, tr(lang, "diagnostic.copy")).clicked() {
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
            row(ui, tr(lang, "diagnostic.game"), &trf(lang, "diagnostic.connected", &[("age", &age)]), pal().green);
        } else {
            row(ui, tr(lang, "diagnostic.game"), &if r.age_secs.is_some() { trf(lang, "diagnostic.stale", &[("age", &age)]) } else { tr(lang, "diagnostic.no_mod_file").to_string() }, pal().orange);
        }
        if !r.savegame.is_empty() {
            row(ui, tr(lang, "diagnostic.savegame"), &format!("{} · {}", r.savegame, r.role), pal().text);
        }
        match &r.mod_version {
            Some(v) => {
                let old = older(v, EXPECTED_MOD);
                row(ui, tr(lang, "diagnostic.game_mod"), &if old { trf(lang, "diagnostic.version_outdated", &[("version", v), ("mod", &EXPECTED_MOD)]) } else { v.clone() }, if old { pal().orange } else { pal().green });
            }
            None => row(ui, tr(lang, "diagnostic.game_mod"), tr(lang, "diagnostic.version_unknown"), pal().muted),
        }
        if r.file_versions.len() > 1 {
            row(ui, tr(lang, "diagnostic.file_versions"), &r.file_versions.iter().map(|(v, n)| format!("{v} ×{n}")).collect::<Vec<_>>().join(" · "), pal().orange);
            ui.label(muted(tr(lang, "diagnostic.several_versions")));
        }
        for (key, min) in &r.missing {
            ui.label(RichText::new(trf(lang, "diagnostic.missing", &[("min", min), ("feature", &tr(lang, key))])).size(12.0).color(pal().orange));
        }
        ui.add_space(4.0);
        if r.errors.is_empty() {
            row(ui, tr(lang, "diagnostic.mod_errors"), tr(lang, "diagnostic.no_errors"), pal().green);
        } else {
            for (k, v) in &r.errors {
                ui.label(RichText::new(format!("{k} : {v}")).size(12.0).color(pal().red));
            }
        }
        for (k, v) in &r.compat {
            row(ui, k, v, pal().text);
        }
        ui.add_space(4.0);
        collapsing(ui, "diag_timing", RichText::new(tr(lang, "diagnostic.timing_title")).size(12.0), |ui| {
            ui.label(muted(tr(lang, "diagnostic.timing_help")));
            for t in &r.timings {
                row(ui, &format!("{} ({}×)", t.section, t.runs), &format!("{} / {}", fmt_dec(lang, t.last, 1), fmt_dec(lang, t.max, 1)), if t.last > 40.0 { pal().red } else if t.last > 25.0 { pal().orange } else { pal().text });
            }
        });
        collapsing(ui, "diag_files", RichText::new(tr(lang, "diagnostic.files_title")).size(12.0), |ui| {
            for (n, a) in &r.files {
                row(ui, &format!("{n}.json"), &a.map(|a| ago(lang, a)).unwrap_or_else(|| tr(lang, "diagnostic.file_missing").into()), if a.is_some() { pal().text } else { pal().faint });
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
        let mins: Vec<&str> = r.missing.iter().map(|m| m.1).collect();
        assert_eq!(mins, vec!["0.8.0.0", "0.8.1.0", "1.2.0.0", "1.3.0.0", "1.3.4.0", "1.3.5.0", "1.3.7.0", "1.3.8.0"]);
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
    fn copied_errors_do_not_name_the_player() {
        for (error, shown) in [
            ("C:/Users/Jean Dupont/Documents/My Games/x.lua:12: attempt", "~/Documents/My Games/x.lua:12: attempt"),
            ("open 'c:\\users\\jean\\mods\\a.zip' and D:/Users/Jean/b", "open '~\\mods\\a.zip' and ~/b"),
            ("...Users/Jean/a.lua", "...~/a.lua"),
            ("no file C:/Users/Jean", "no file ~"),
            ("table 'users' is nil, é", "table 'users' is nil, é"),
        ] {
            assert_eq!(hide_home(error), shown);
        }
        let mut snap = Snapshot::default();
        put(&mut snap, "status", serde_json::json!({"mod": EXPECTED_MOD, "errors": {"fields": "C:/Users/Jean/a.lua:1: boom"}, "timingMs": {}}));
        let t = text(&report(&snap, Lang::Fr), Lang::Fr, "x");
        assert!(t.contains("~/a.lua:1: boom") && !t.contains("Jean"), "{t}");
    }

    #[test]
    fn up_to_date_mod_has_nothing_missing() {
        let mut snap = Snapshot::default();
        put(&mut snap, "status", serde_json::json!({"mod": "1.3.8.0", "errors": {}, "timingMs": {}}));
        let r = report(&snap, Lang::En);
        assert!(r.missing.is_empty() && r.errors.is_empty());
        assert!(text(&r, Lang::En, "x").contains("Mod errors: none"));
    }
}
