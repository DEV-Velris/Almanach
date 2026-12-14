//! Lecture des JSON écrits par le mod Almanach. Le mod écrit sans rename atomique : un fichier peut être
//! incomplet au moment de la lecture, on garde alors la dernière version valide et on réessaie au tour suivant.
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

pub const SECTIONS: &[&str] = &[
    "farm", "finances", "vehicles", "storage", "productions", "husbandries", "fields", "market", "contracts", "farmlands",
    "placeables", "rules", "catalog", "status", "fieldshapes", "otherfields", "bank", "plantations",
];

pub struct Section {
    pub seq: u64,
    pub wall: String,
    pub modified: SystemTime,
    pub game_time: Value,
    pub data: Value,
    /// version du mod qui a écrit le fichier (en-tête `mod`) ; vide si absente
    pub mod_version: String,
    /// rôle du joueur (en-tête `role` : single / host / client) ; vide si absent
    pub role: String,
}

#[derive(Default, Clone)]
pub struct Snapshot {
    pub sections: HashMap<String, Arc<Section>>,
}

impl Snapshot {
    pub fn data(&self, name: &str) -> &Value {
        static NULL: Value = Value::Null;
        self.sections.get(name).map(|s| &s.data).unwrap_or(&NULL)
    }

    /// Jeu considéré connecté si le mod a écrit farm.json il y a moins de 15 s.
    pub fn connected(&self) -> bool {
        match self.sections.get("farm") {
            Some(s) => s.modified.elapsed().map(|d| d < Duration::from_secs(15)).unwrap_or(false),
            None => false,
        }
    }

    pub fn age_secs(&self) -> Option<u64> {
        self.sections.get("farm").and_then(|s| s.modified.elapsed().ok()).map(|d| d.as_secs())
    }
}

pub type Shared = Arc<RwLock<Snapshot>>;

pub fn parse_section(text: &str, modified: SystemTime) -> Option<Section> {
    let v: Value = serde_json::from_str(text).ok()?;
    // status.json n'a pas d'enveloppe `data` : c'est lui-même l'état (errors, timingMs…) ; on ne l'accepte qu'avec `timingMs`
    let data = match v.get("data") {
        Some(d) => d.clone(),
        None if v.get("timingMs").is_some() => v.clone(),
        None => return None,
    };
    Some(Section {
        seq: v.get("seq").and_then(Value::as_u64).unwrap_or(0),
        wall: v.get("wall").and_then(Value::as_str).unwrap_or("").to_string(),
        modified,
        game_time: v.get("gameTime").cloned().unwrap_or(Value::Null),
        data,
        mod_version: v.get("mod").and_then(Value::as_str).unwrap_or("").to_string(),
        role: v.get("role").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

/// Un tour de lecture : met à jour `snap` et renvoie true si quelque chose a changé.
pub fn poll_once(dir: &PathBuf, snap: &Shared) -> bool {
    let mut changed = false;
    for name in SECTIONS {
        let path = dir.join(format!("{name}.json"));
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let Ok(modified) = meta.modified() else { continue };
        {
            let g = snap.read().unwrap();
            if let Some(cur) = g.sections.get(*name) {
                if cur.modified == modified {
                    continue;
                }
            }
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Some(sec) = parse_section(&text, modified) else { continue }; // incomplet : on réessaie au prochain tour
        let mut g = snap.write().unwrap();
        g.sections.insert((*name).to_string(), Arc::new(sec));
        changed = true;
    }
    changed
}

/// Thread de lecture : toutes les secondes, relit les JSON ; si quelque chose a changé, enregistre l'historique
/// (argent), recalcule les alertes, tient le journal à jour dans la base de la sauvegarde en cours et envoie les
/// notifications Windows des nouvelles alertes.
pub fn spawn_loader(
    dir: Arc<RwLock<PathBuf>>,
    snap: Shared,
    hist: Arc<RwLock<crate::history::HistoryView>>,
    settings: Arc<RwLock<crate::settings::Settings>>,
    ctx: eframe::egui::Context,
) {
    std::thread::spawn(move || {
        let mut last_dir = PathBuf::new();
        let mut db: Option<crate::history::History> = None;
        let mut db_key = String::new();
        let mut last_written = (i64::MIN, f64::NAN);
        let mut last_stock_hour = i64::MIN;
        let mut last_level_hour = i64::MIN;
        let mut last_price_hour = i64::MIN;
        let mut fuel_acc: HashMap<String, (f64, u64)> = HashMap::new();
        let mut fuel_flush = std::time::Instant::now();
        let mut active: HashMap<String, i64> = HashMap::new();
        let mut armed = false;
        let mut last_rules = settings.read().unwrap().rules.clone();
        let mut force = true;
        loop {
            let d = dir.read().unwrap().clone();
            if d != last_dir {
                snap.write().unwrap().sections.clear();
                last_dir = d.clone();
            }
            let changed = poll_once(&d, &snap);
            let cfg = settings.read().unwrap().clone();
            if cfg.rules != last_rules {
                last_rules = cfg.rules.clone();
                force = true;
            }
            let dirty = std::mem::take(&mut hist.write().unwrap().dirty);
            let recompute = changed || force || dirty;
            if recompute {
                let g = snap.read().unwrap().clone();
                if let Some(farm) = g.sections.get("farm") {
                    let sg = farm.data.get("savegame");
                    let key = match sg {
                        Some(sg) => crate::history::save_key(s(sg, "map"), f(sg, "index") as i64),
                        None => String::new(),
                    };
                    if !key.is_empty() && key != db_key {
                        db = crate::history::History::open(&key).ok();
                        db_key = key.clone();
                        last_written = (i64::MIN, f64::NAN);
                        last_stock_hour = i64::MIN;
                        last_level_hour = i64::MIN;
                        last_price_hour = i64::MIN;
                        active = db.as_ref().and_then(|d| d.open_alerts().ok()).unwrap_or_default();
                        armed = false;
                        force = true;
                        hist.write().unwrap().save_key = key;
                    }
                    let gt = &farm.game_time;
                    let (day, hh, mm) = (f(gt, "monotonicDay") as i64, f(gt, "hour") as i64, f(gt, "minute") as i64);
                    let hour_index = day * 24 + hh;
                    let money = f(&farm.data, "money");
                    if let Some(db) = &db {
                        if changed && farm.data.get("running").and_then(Value::as_bool).unwrap_or(true) && (hour_index, money) != last_written {
                            if db.record_money(hour_index, money).is_ok() {
                                last_written = (hour_index, money);
                            }
                        }
                        if recompute {
                            if let Ok(series) = db.money_since(hour_index - 30 * 24) {
                                hist.write().unwrap().money = series;
                            }
                            // consommation : moteur allumé et qui consomme (L/h), cumulée puis écrite toutes les 60 s
                            if changed {
                                for v in list(g.data("vehicles")) {
                                    let lph = v.get("motor").map(|m| f(m, "fuelUsage")).unwrap_or(0.0);
                                    if b(v, "motorOn") && lph > 0.0 && lph < 2000.0 {
                                        let e = fuel_acc.entry(s(v, "id").to_string()).or_insert((0.0, 0));
                                        e.0 += lph;
                                        e.1 += 1;
                                    }
                                }
                            }
                            if fuel_flush.elapsed() >= Duration::from_secs(60) || (force && fuel_acc.is_empty()) {
                                fuel_flush = std::time::Instant::now();
                                if !fuel_acc.is_empty() && db.add_fuel(&fuel_acc).is_ok() {
                                    fuel_acc.clear();
                                }
                                if let Ok(all) = db.fuel_all() {
                                    hist.write().unwrap().fuel_avg = all;
                                }
                            }
                            // stock par produit : un point par heure de jeu (ce que le jeu ne conserve pas)
                            if changed && hour_index != last_stock_hour && g.sections.contains_key("storage") {
                                let mut totals: HashMap<String, f64> = HashMap::new();
                                let st = g.data("storage");
                                for si in arr(st, "silos") {
                                    for c in arr(si, "contents") {
                                        *totals.entry(s(c, "fillType").to_string()).or_default() += f(c, "level");
                                    }
                                }
                                for p in arr(st, "pallets") {
                                    *totals.entry(s(p, "fillType").to_string()).or_default() += f(p, "level");
                                }
                                for b in arr(st, "bales") {
                                    *totals.entry(s(b, "fillType").to_string()).or_default() += f(b, "level");
                                }
                                if db.record_stock(hour_index, &totals).is_ok() {
                                    last_stock_hour = hour_index;
                                    if let Ok(series) = db.stock_since(hour_index - 30 * 24) {
                                        hist.write().unwrap().stock = series;
                                    }
                                }
                            }
                            // meilleur prix de vente de chaque produit : un point par heure de jeu (courbe de l'écran Marché)
                            let mut reload_prices = force;
                            if changed && hour_index != last_price_hour && g.sections.contains_key("market") {
                                let best: HashMap<String, f64> = arr(g.data("market"), "fillTypes")
                                    .iter()
                                    .filter(|m| f(m, "bestPrice") > 0.0)
                                    .map(|m| (s(m, "fillType").to_string(), f(m, "bestPrice")))
                                    .collect();
                                if !best.is_empty() && db.record_prices(hour_index, &best).is_ok() {
                                    last_price_hour = hour_index;
                                    reload_prices = true;
                                }
                            }
                            if reload_prices {
                                if let Ok(pr) = db.prices_since(hour_index - 30 * 24) {
                                    hist.write().unwrap().prices = pr;
                                }
                            }
                            // niveaux des stocks d'usine, nourriture et paille : un point par heure de jeu (pour « tient N jours »)
                            let mut reload_levels = force;
                            if changed && hour_index != last_level_hour {
                                let lv = crate::autonomy::tracked_levels(&g);
                                if !lv.is_empty() && db.record_levels(hour_index, &lv).is_ok() {
                                    last_level_hour = hour_index;
                                    reload_levels = true;
                                }
                            }
                            if reload_levels {
                                if let Ok(lv) = db.levels_since(hour_index - crate::autonomy::WINDOW_HOURS as i64) {
                                    hist.write().unwrap().levels = lv;
                                }
                            }
                            // alertes : nouvelles -> journal (+ notification), disparues -> résolues
                            let ignored = db.ignored_fields().unwrap_or_default();
                            let prod_thr = db.prod_thresholds().unwrap_or_default();
                            let mut now = crate::alerts::compute(&g, &cfg.rules, &ignored, &prod_thr);
                            // alertes en sourdine : retirées tant que leur jour de fin n'est pas atteint (elles reviennent ensuite si le problème dure)
                            let snoozed = db.snoozed_active(day).unwrap_or_default();
                            now.retain(|a| !snoozed.iter().any(|sn| sn.key == a.key()));
                            {
                                let mut h = hist.write().unwrap();
                                h.ignored = ignored;
                                h.prod_thr = prod_thr;
                                h.snoozed = snoozed;
                                h.game_day = day;
                            }
                            let mut to_notify: Vec<(String, String)> = Vec::new();
                            let clock = format!("{hh:02}:{mm:02}");
                            for a in &now {
                                let k = a.key();
                                if !active.contains_key(&k) {
                                    if let Ok(row) = db.insert_alert(a, day, &clock, hour_index, false) {
                                        active.insert(k, row);
                                        if armed && cfg.notify && (!cfg.notify_critical_only || a.severity == crate::alerts::Severity::Critical) {
                                            to_notify.push((a.title(cfg.lang), a.detail.clone()));
                                        }
                                    }
                                }
                            }
                            // une seule notification par lot : un toast s'il n'y en a qu'une, un résumé s'il y en a plusieurs
                            match to_notify.len() {
                                0 => {}
                                1 => crate::notify::toast(&to_notify[0].0, &to_notify[0].1),
                                _ => {
                                    let titles: Vec<String> = to_notify.iter().map(|t| t.0.clone()).collect();
                                    let (head, body) = crate::notify::digest(&titles, cfg.lang);
                                    crate::notify::toast(&head, &body);
                                }
                            }
                            let live: std::collections::HashSet<String> = now.iter().map(|a| a.key()).collect();
                            let gone: Vec<String> = active.keys().filter(|k| !live.contains(*k)).cloned().collect();
                            for k in gone {
                                if let Some(row) = active.remove(&k) {
                                    let _ = db.resolve_alert(row, hour_index);
                                }
                            }
                            armed = true;
                            hist.write().unwrap().current = now;
                        }
                        let journal = db.journal(300).unwrap_or_default();
                        let unread = db.unread_count().unwrap_or(0);
                        let mut h = hist.write().unwrap();
                        h.journal = journal;
                        h.unread = unread;
                    }
                }
                force = false;
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_secs(2));
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    });
}

// --- accès aux valeurs JSON -------------------------------------------------------------------------------------

pub fn f(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}
pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
pub fn b(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[])
}
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_json_is_ignored() {
        assert!(parse_section("{\"seq\":1,\"data\":[1,2", SystemTime::now()).is_none());
        let s = parse_section("{\"seq\":7,\"wall\":\"x\",\"data\":{\"a\":1}}", SystemTime::now()).unwrap();
        assert_eq!(s.seq, 7);
        assert_eq!(f(&s.data, "a"), 1.0);
    }

    /// Données réelles d'un test en jeu, si elles sont présentes (variable ALMANACH_TEST_DATA).
    #[test]
    fn real_export_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        assert!(poll_once(&PathBuf::from(dir), &snap));
        let g = snap.read().unwrap();
        assert!(g.sections.len() >= 12, "sections lues : {}", g.sections.len());
        assert_eq!(list(g.data("fields")).len(), 30);
        let alerts = crate::alerts::compute(&g, &crate::settings::Rules::default(), &[], &Default::default());
        // le champ 136 (pâturage) ne doit jamais apparaître en « prêt à récolter »
        assert!(!alerts.iter().any(|a| a.key() == "harvest:136"));
        println!("{} alertes", alerts.len());
        for a in &alerts {
            println!("{:?} {} | {}", a.severity, a.title(crate::settings::Lang::Fr), a.detail);
        }
    }

    /// Boucle complète (lecture -> alertes -> journal SQLite) sur les JSON réels, base temporaire.
    #[test]
    fn loader_fills_journal_if_available() {
        let Some(data_dir) = crate::data::mechet_test_dir() else { return };
        let tmp = std::env::temp_dir().join(format!("almanach_loader_{}", std::process::id()));
        std::env::set_var("APPDATA", &tmp);
        let dir = Arc::new(RwLock::new(PathBuf::from(data_dir)));
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let hist = Arc::new(RwLock::new(crate::history::HistoryView::default()));
        let settings = Arc::new(RwLock::new(crate::settings::Settings { notify: false, ..Default::default() }));
        spawn_loader(dir, snap, hist.clone(), settings, eframe::egui::Context::default());
        std::thread::sleep(Duration::from_millis(2500));
        let h = hist.read().unwrap();
        println!("save {} | actives {} | journal {} | non lues {}", h.save_key, h.current.len(), h.journal.len(), h.unread);
        assert_eq!(h.save_key, "Le_Mechet_4");
        assert!(!h.current.is_empty());
        assert_eq!(h.journal.len(), h.current.len());
        assert_eq!(h.unread, h.current.len());
        assert!(!h.money.is_empty());
        let _ = std::fs::remove_dir_all(tmp);
    }
}

/// Tests sur données réelles : leurs seuils (30 champs, 7 bâtiments d'animaux…) sont ceux de la sauvegarde Le Mechet de l'auteur.
/// Avec les JSON d'une autre carte (Catuaí…) ces tests ne s'appliquent pas et sont ignorés ; les tests propres à une carte
/// (`real_plantations_if_available`) lisent `ALMANACH_TEST_DATA` directement.
#[cfg(test)]
pub fn mechet_test_dir() -> Option<std::ffi::OsString> {
    let dir = std::env::var_os("ALMANACH_TEST_DATA")?;
    let farm = std::fs::read_to_string(std::path::Path::new(&dir).join("farm.json")).ok()?;
    farm.contains("FS25_The_Mechet").then_some(dir)
}
