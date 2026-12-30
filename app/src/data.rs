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
    /// identifiant de la partie en cours (en-tête `session`, mod ≥ 1.3.3) : change à chaque chargement d'une sauvegarde ; vide si absent
    pub session: String,
}

#[derive(Default, Clone)]
pub struct Snapshot {
    pub sections: HashMap<String, Arc<Section>>,
    /// numéro de la partie lue : augmente quand une autre sauvegarde (ou la même, rechargée) prend la place de la précédente.
    /// Tout ce qui est « depuis l'ouverture » (argent de départ, sélections des écrans) repart de zéro quand il change.
    pub epoch: u64,
    /// présent quand les sections viennent d'une sauvegarde lue directement (`save.rs`) et non du mod : des valeurs manquent
    /// alors, et rien n'est « en direct »
    pub save: Option<Arc<crate::save::SaveView>>,
}

impl Snapshot {
    pub fn data(&self, name: &str) -> &Value {
        static NULL: Value = Value::Null;
        self.sections.get(name).map(|s| &s.data).unwrap_or(&NULL)
    }

    /// Tes champs, plus tes plantations (vignes, caféiers… : des parcelles sans objet champ pour le moteur), voir
    /// `merge_plantations`.
    pub fn fields(&self) -> &[Value] {
        list(self.data(if self.sections.contains_key(ALL_FIELDS) { ALL_FIELDS } else { "fields" }))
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

/// Section calculée par l'app (aucun fichier du mod) : `fields` suivie des plantations du joueur.
const ALL_FIELDS: &str = "allfields";
/// Sections dont dépend la section calculée.
const ALL_FIELDS_SOURCES: &[&str] = &["fields", "plantations", "catalog", "farmlands"];

/// Ajoute à la liste des champs les parcelles du joueur plantées sans objet champ, avec la forme d'un champ
/// (`plantation: true`, pas de données de sol). L'herbe naturelle n'est pas une plantation.
pub fn merge_plantations(snap: &mut Snapshot) {
    let extra: Vec<Value> = {
        let owned: std::collections::HashMap<i64, f64> =
            arr(snap.data("farmlands"), "farmlands").iter().filter(|fl| b(fl, "owned")).map(|fl| (f(fl, "id") as i64, f(fl, "areaHa"))).collect();
        let fruits: std::collections::HashMap<i64, &Value> = arr(snap.data("catalog"), "fruitTypes").iter().map(|ft| (f(ft, "index") as i64, ft)).collect();
        arr(snap.data("plantations"), "plantations")
            .iter()
            .filter_map(|p| {
                let farmland = f(p, "farmlandId") as i64;
                let area = *owned.get(&farmland)?;
                let ft = fruits.get(&(f(p, "fruit") as i64))?;
                if matches!(s(ft, "name"), "GRASS" | "MEADOW") {
                    return None;
                }
                let gs = f(p, "gs");
                let (low, high) = (f(ft, "minHarvestState"), f(ft, "maxHarvestState"));
                let is = |state: &str| f(ft, state) > 0.0 && gs == f(ft, state);
                Some(serde_json::json!({
                    "id": s(p, "id"), "farmlandId": farmland, "areaHa": area, "plantation": true,
                    "crop": s(ft, "name"), "cropTitle": s(ft, "title"), "growthState": gs, "maxHarvestState": high,
                    "harvestReady": gs >= low && gs <= high, "withered": is("witheredState"), "cut": is("cutState"),
                }))
            })
            .collect()
    };
    match snap.sections.get("fields") {
        Some(base) if !extra.is_empty() => {
            let mut all = list(&base.data).to_vec();
            all.extend(extra);
            let merged = Section {
                seq: base.seq,
                wall: base.wall.clone(),
                modified: base.modified,
                game_time: base.game_time.clone(),
                data: Value::Array(all),
                mod_version: base.mod_version.clone(),
                role: base.role.clone(),
                session: base.session.clone(),
            };
            snap.sections.insert(ALL_FIELDS.into(), Arc::new(merged));
        }
        _ => {
            snap.sections.remove(ALL_FIELDS);
        }
    }
}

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
        session: v.get("session").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

/// Clé de la base d'historique d'une sauvegarde (carte + numéro), lue dans `farm.json` ; vide si le mod ne la donne pas.
pub fn save_key_of(farm_data: &Value) -> String {
    match farm_data.get("savegame") {
        Some(sg) => crate::history::save_key(s(sg, "map"), f(sg, "index") as i64),
        None => String::new(),
    }
}

/// Marge appliquée avec un mod sans identifiant de session : un fichier est « de la nouvelle partie » s'il a été écrit
/// moins de 8 s avant le premier `farm.json` vu (le mod écrit `farm` en premier, les autres suivent dans la foulée ;
/// charger une sauvegarde prend bien plus longtemps que 8 s).
const SWITCH_MARGIN: Duration = Duration::from_secs(8);

/// Mémoire de la lecture : à quelle partie appartiennent les fichiers acceptés. Sans elle, au changement de sauvegarde,
/// `farm.json` est neuf mais marché, stocks, usines… sont ceux de l'ancienne partie jusqu'à leur prochaine écriture
/// (jusqu'à 60 s), et finiraient dans l'historique de la nouvelle.
#[derive(Default)]
pub struct Gate {
    key: String,
    session: String,
    session_ms: Option<f64>,
    seen_farm: bool,
    /// mod sans session : seuls les fichiers écrits depuis cet instant sont de la partie en cours (None = pas de changement vu)
    since: Option<SystemTime>,
    /// fichiers refusés et date de leur version : inutile de les relire tant qu'ils ne changent pas
    rejected: HashMap<String, SystemTime>,
}

/// Un tour de lecture sans mémoire (tests, outils) : tout fichier valide est accepté.
pub fn poll_once(dir: &PathBuf, snap: &Shared) -> bool {
    poll_with(dir, snap, &mut Gate::default())
}

/// Un tour de lecture : met à jour `snap` et renvoie true si quelque chose a changé. `farm` est lu en premier (ordre de `SECTIONS`) :
/// s'il annonce une autre partie, les sections de l'ancienne sont retirées et les fichiers qui n'en sont pas refusés.
pub fn poll_with(dir: &PathBuf, snap: &Shared, gate: &mut Gate) -> bool {
    let mut changed = false;
    let mut fields_changed = false;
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
        if gate.rejected.get(*name) == Some(&modified) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Some(sec) = parse_section(&text, modified) else { continue }; // incomplet : on réessaie au prochain tour
        if *name == "farm" {
            let key = save_key_of(&sec.data);
            let ms = sec.data.get("sessionTimeMs").and_then(Value::as_f64);
            // une autre partie : autre sauvegarde, autre identifiant de session, ou horloge de la partie revenue en arrière (même sauvegarde relancée)
            let first = !gate.seen_farm;
            let switched = !first
                && ((!key.is_empty() && key != gate.key)
                    || (!sec.session.is_empty() && sec.session != gate.session)
                    || matches!((ms, gate.session_ms), (Some(now), Some(before)) if now < before));
            if switched {
                gate.since = if sec.session.is_empty() { Some(sec.modified - SWITCH_MARGIN) } else { None };
                gate.rejected.clear();
            }
            gate.seen_farm = true;
            if !key.is_empty() {
                gate.key = key;
            }
            gate.session = sec.session.clone();
            gate.session_ms = ms.or(gate.session_ms);
            let mut g = snap.write().unwrap();
            if switched || first {
                g.sections.clear();
                g.epoch += 1;
            }
            g.sections.insert((*name).to_string(), Arc::new(sec));
            changed = true;
            continue;
        }
        let ours = if !gate.session.is_empty() { sec.session == gate.session } else { gate.since.map_or(true, |t| sec.modified >= t) };
        if !ours {
            gate.rejected.insert((*name).to_string(), modified);
            continue;
        }
        let mut g = snap.write().unwrap();
        g.sections.insert((*name).to_string(), Arc::new(sec));
        changed = true;
        fields_changed |= ALL_FIELDS_SOURCES.contains(name);
    }
    if fields_changed {
        merge_plantations(&mut snap.write().unwrap());
    }
    changed
}

/// Sections dont dépendent les alertes : au chargement d'une partie, `farm.json` arrive avant elles.
const ALERT_SECTIONS: &[&str] = &["fields", "husbandries", "contracts", "vehicles", "storage", "productions", "market", "rules"];
/// Délai après lequel les notifications sont permises même si une section n'est jamais arrivée (erreur du mod, joueur sans ferme).
const ARM_DELAY: Duration = Duration::from_secs(90);
/// Délai entre deux essais d'ouverture d'une base qui ne s'ouvre pas.
const DB_RETRY: Duration = Duration::from_secs(5);

fn bank_mod_present(snap: &Snapshot) -> bool {
    snap.data("rules").get("bank").map(|x| b(x, "present")).unwrap_or(false)
}

/// Toutes les sections qui servent aux alertes ont été lues pour la partie en cours.
fn alert_sections_ready(snap: &Snapshot) -> bool {
    ALERT_SECTIONS.iter().all(|n| snap.sections.contains_key(*n)) && (!bank_mod_present(snap) || snap.sections.contains_key("bank"))
}

/// Les données d'où vient ce type d'alerte ont été lues : sinon, l'absence de l'alerte ne veut pas dire que le problème est réglé.
fn alert_source_read(snap: &Snapshot, kind: &str) -> bool {
    let has = |n: &str| snap.sections.contains_key(n);
    match kind {
        "harvest" | "ph" | "weeds" | "rain" => has("fields") && has("husbandries"),
        "food" | "water" | "straw" | "fooddays" | "waterdays" => has("husbandries"),
        "contract" => has("contracts"),
        "fuel" => has("vehicles"),
        "silo" | "bunker" => has("storage"),
        "production" | "prodin" | "prodout" => has("productions"),
        "demand" => has("market") && has("storage"),
        "loan" => has("rules") && (has("bank") || !bank_mod_present(snap)),
        _ => true,
    }
}

/// Une alerte absente des données n'est « réglée » que si on aurait pu la voir. Une récolte sur une parcelle qui n'est pas un
/// champ (plantation) demande le catalogue, les parcelles et un relevé des plantations terminé : ils arrivent après les champs au
/// chargement d'une partie.
fn alert_can_resolve(snap: &Snapshot, key: &str) -> bool {
    // une sauvegarde arrive d'un bloc : ce qui n'y est pas ne viendra plus, et une alerte ne repose jamais sur une valeur inconnue
    if snap.save.is_some() {
        return true;
    }
    let (kind, id) = key.split_once(':').unwrap_or((key, ""));
    if !alert_source_read(snap, kind) {
        return false;
    }
    if kind != "harvest" || list(snap.data("fields")).iter().any(|v| s(v, "id") == id) {
        return true;
    }
    let Some(farmland) = arr(snap.data("farmlands"), "farmlands").iter().find(|fl| (f(fl, "id") as i64).to_string() == id) else {
        return false;
    };
    !b(farmland, "owned") || (snap.sections.contains_key("catalog") && b(snap.data("plantations"), "scanned"))
}

/// Met le journal en accord avec les alertes du moment (`now`) et renvoie (titre, détail) des notifications à envoyer (aucune si `notify`
/// est vide). `active` : clé -> (ligne du journal, gravité). Une alerte qui s'aggrave est traitée comme une nouvelle alerte ; une alerte
/// absente n'est retirée que si ses données ont été lues.
pub fn sync_alerts(
    db: &crate::history::History,
    snap: &Snapshot,
    now: &[crate::alerts::Alert],
    active: &mut HashMap<String, (i64, i64)>,
    (day, clock, hour): (i64, &str, i64),
    notify: Option<&crate::settings::Settings>,
) -> Vec<(String, String)> {
    let mut to_notify = Vec::new();
    for a in now {
        let (k, sev) = (a.key(), a.severity as i64);
        let known = active.get(&k).copied();
        if let Some((row, before)) = known {
            // même gravité ou moindre : la ligne suit le niveau actuel (la base n'est écrite que si elle change)
            if sev <= before {
                if db.update_alert(row, a).is_ok() {
                    active.insert(k, (row, sev));
                }
                continue;
            }
        }
        let Ok(row) = db.insert_alert(a, day, clock, hour, false) else { continue };
        if let Some((old, _)) = known {
            let _ = db.resolve_alert(old, hour);
        }
        active.insert(k, (row, sev));
        if let Some(cfg) = notify {
            if !cfg.notify_critical_only || a.severity == crate::alerts::Severity::Critical {
                to_notify.push((a.title(cfg.lang), a.detail.clone()));
            }
        }
    }
    let live: std::collections::HashSet<String> = now.iter().map(|a| a.key()).collect();
    let gone: Vec<String> = active.keys().filter(|k| !live.contains(*k) && alert_can_resolve(snap, k)).cloned().collect();
    for k in gone {
        if let Some((row, _)) = active.remove(&k) {
            let _ = db.resolve_alert(row, hour);
        }
    }
    to_notify
}

/// Retour en arrière d'une partie, examiné une fois par chargement : la base contient des points plus récents que l'heure de jeu
/// (sauvegarde plus ancienne rechargée, nouvelle carrière au même emplacement). Il faut deux `farm.json` d'accord avant d'agir, et la base
/// est copiée d'abord. Client d'un serveur (ou rôle inconnu) : l'heure n'est pas forcément synchronisée, on ne supprime rien.
#[derive(Default)]
struct Rewind {
    /// examen terminé : l'historique peut être complété
    done: bool,
    seen: Option<SystemTime>,
    failed_at: Option<std::time::Instant>,
}

impl Rewind {
    /// À n'appeler qu'avec une heure de jeu connue. Err = la copie de sécurité a échoué (nouvel essai une minute plus tard).
    fn step(&mut self, db: &crate::history::History, backups: &std::path::Path, key: &str, farm: &Section, hour: i64, clock: &str) -> Result<(), String> {
        if self.done {
            return Ok(());
        }
        let Ok(last) = db.last_hour() else { return Ok(()) };
        let Some(last) = last.filter(|l| *l > hour && matches!(farm.role.as_str(), "single" | "host")) else {
            self.done = true;
            return Ok(());
        };
        match self.seen {
            None => self.seen = Some(farm.modified),
            Some(t) if t != farm.modified && self.failed_at.map_or(true, |f| f.elapsed() >= Duration::from_secs(60)) => {
                if let Err(e) = db.rewind(backups, key, last, hour, clock) {
                    self.failed_at = Some(std::time::Instant::now());
                    return Err(e);
                }
                self.done = true;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Points à montrer : rien de postérieur à l'heure de jeu.
fn upto(mut pts: Vec<(f64, f64)>, to: f64) -> Vec<(f64, f64)> {
    pts.retain(|p| p.0 <= to);
    pts
}

fn upto_all(series: HashMap<String, Vec<(f64, f64)>>, to: f64) -> HashMap<String, Vec<(f64, f64)>> {
    series.into_iter().map(|(k, v)| (k, upto(v, to))).filter(|(_, v)| !v.is_empty()).collect()
}

/// Thread de lecture : toutes les secondes, relit les JSON ; si quelque chose a changé, enregistre l'historique
/// (argent), recalcule les alertes, tient le journal à jour dans la base de la sauvegarde en cours et envoie les
/// notifications Windows des nouvelles alertes.
pub fn spawn_loader(
    dir: Arc<RwLock<PathBuf>>,
    snap: Shared,
    hist: crate::history::SharedView,
    settings: Arc<RwLock<crate::settings::Settings>>,
    remote: crate::remote::link::Remote,
    ctx: eframe::egui::Context,
) {
    use crate::history::{edit, HistoryView, Problem};
    std::thread::spawn(move || {
        let mut last_dir = PathBuf::new();
        let mut gate = Gate::default();
        let mut last_epoch = 0u64;
        let mut db: Option<crate::history::History> = None;
        let mut db_key = String::new();
        let mut db_tried: Option<std::time::Instant> = None;
        let mut rewind = Rewind::default();
        let mut loaded_at = std::time::Instant::now();
        let mut last_written = (i64::MIN, f64::NAN);
        let mut last_stock_hour = i64::MIN;
        let mut last_level_hour = i64::MIN;
        let mut last_price_hour = i64::MIN;
        let mut fuel_acc: HashMap<String, (f64, u64)> = HashMap::new();
        let mut fuel_flush = std::time::Instant::now();
        let mut active: HashMap<String, (i64, i64)> = HashMap::new();
        let mut armed = false;
        let mut last_rules = settings.read().unwrap().rules.clone();
        let mut force = true;
        let mut follower: Option<crate::save::Follower> = None;
        loop {
            // source « sauvegarde » ou « serveur » : un autre lecteur, une autre base d'historique (où il tient ses alertes), et ses propres notifications
            if settings.read().unwrap().source != crate::settings::Source::Mod {
                if follower.is_none() {
                    if let Some(old) = db.take() {
                        if !fuel_acc.is_empty() {
                            let _ = old.add_fuel(&fuel_acc);
                        }
                    }
                    fuel_acc.clear();
                    db_key.clear();
                    active.clear();
                }
                let cfg = settings.read().unwrap().clone();
                if follower.get_or_insert_with(|| crate::save::Follower::new(crate::save::QUIET, remote.clone())).step(&cfg, &snap, &hist) {
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_secs(2));
                }
                std::thread::sleep(Duration::from_millis(1000));
                continue;
            }
            if follower.take().is_some() {
                // retour au mod : tout est relu, comme au démarrage
                let mut g = snap.write().unwrap();
                g.sections.clear();
                g.save = None;
                g.epoch += 1;
                drop(g);
                edit(&hist, |h| *h = HistoryView::default());
                gate = Gate::default();
                force = true;
            }
            let d = dir.read().unwrap().clone();
            if d != last_dir {
                snap.write().unwrap().sections.clear();
                gate = Gate::default();
                last_dir = d.clone();
            }
            let changed = poll_with(&d, &snap, &mut gate);
            let cfg = settings.read().unwrap().clone();
            if cfg.rules != last_rules {
                last_rules = cfg.rules.clone();
                force = true;
            }
            let dirty = hist.read().unwrap().dirty;
            if dirty {
                edit(&hist, |h| h.dirty = false);
            }
            let reopen = db.is_none() && !db_key.is_empty() && db_tried.map_or(true, |t| t.elapsed() >= DB_RETRY);
            let recompute = changed || force || dirty || reopen;
            if recompute {
                let g = snap.read().unwrap().clone();
                if let Some(farm) = g.sections.get("farm") {
                    let key = save_key_of(&farm.data);
                    // autre partie (autre sauvegarde, ou la même rechargée) : on repart de zéro, rien de l'ancienne ne doit rester affiché
                    // ni être écrit dans l'historique de la nouvelle
                    if g.epoch != last_epoch || (!key.is_empty() && key != db_key) {
                        last_epoch = g.epoch;
                        // la consommation pas encore écrite est celle de l'ancienne partie : elle va dans son historique
                        if let Some(old) = &db {
                            if !fuel_acc.is_empty() && old.add_fuel(&fuel_acc).is_ok() {
                                fuel_acc.clear();
                            }
                        }
                        fuel_acc.clear();
                        if key != db_key {
                            db = None;
                            db_key = key.clone();
                        }
                        db_tried = None;
                        rewind = Rewind::default();
                        loaded_at = std::time::Instant::now();
                        last_written = (i64::MIN, f64::NAN);
                        last_stock_hour = i64::MIN;
                        last_level_hour = i64::MIN;
                        last_price_hour = i64::MIN;
                        active = db.as_ref().and_then(|d| d.open_alerts().ok()).unwrap_or_default();
                        armed = false;
                        force = true;
                        let save_key = if db.is_some() { db_key.clone() } else { String::new() };
                        edit(&hist, |h| *h = HistoryView { save_key, ..Default::default() });
                    }
                    // base pas encore ouverte (autre sauvegarde), ou qui n'a pas pu l'être : (nouvel) essai
                    if db.is_none() && !db_key.is_empty() && db_tried.map_or(true, |t| t.elapsed() >= DB_RETRY) {
                        db_tried = Some(std::time::Instant::now());
                        match crate::history::History::open(&db_key) {
                            Ok(d) => {
                                active = d.open_alerts().unwrap_or_default();
                                db = Some(d);
                                force = true;
                                edit(&hist, |h| {
                                    h.save_key = db_key.clone();
                                    h.problem = None;
                                });
                            }
                            Err(e) => edit(&hist, |h| h.problem = Some(Problem::Open(e.to_string()))),
                        }
                    }
                    let gt = &farm.game_time;
                    let (day, hh, mm) = (f(gt, "monotonicDay") as i64, f(gt, "hour") as i64, f(gt, "minute") as i64);
                    let hour_index = day * 24 + hh;
                    let clock = format!("{hh:02}:{mm:02}");
                    // sans heure de jeu lisible, rien n'est écrit ni supprimé
                    let time_known = day >= 1 && gt.get("hour").and_then(Value::as_f64).is_some();
                    let view_to = if time_known { hour_index as f64 } else { f64::INFINITY };
                    if let Some(db) = &db {
                        if time_known && !rewind.done {
                            match rewind.step(db, &crate::history::base_dir().join("backups"), &db_key, farm, hour_index, &clock) {
                                Err(e) => edit(&hist, |h| h.problem = Some(Problem::Backup(e))),
                                Ok(()) if rewind.done => {
                                    force = true;
                                    edit(&hist, |h| h.problem = None);
                                }
                                Ok(()) => {}
                            }
                        }
                        let record = changed && time_known && rewind.done;
                        // `money` est absent pour un joueur sans ferme (multijoueur) : ce n'est pas 0 €
                        if let Some(money) = farm.data.get("money").and_then(Value::as_f64) {
                            if record && farm.data.get("running").and_then(Value::as_bool).unwrap_or(true) && (hour_index, money) != last_written {
                                if db.record_money(hour_index, money).is_ok() {
                                    last_written = (hour_index, money);
                                }
                            }
                        }
                        if recompute {
                            if let Ok(series) = db.money_since(hour_index - 30 * 24) {
                                edit(&hist, |h| h.money = upto(series, view_to));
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
                                    edit(&hist, |h| h.fuel_avg = all);
                                }
                            }
                            // stock par produit : un point par heure de jeu (ce que le jeu ne conserve pas)
                            if force {
                                if let Ok(series) = db.stock_since(hour_index - 30 * 24) {
                                    edit(&hist, |h| h.stock = upto_all(series, view_to));
                                }
                            }
                            if record && hour_index != last_stock_hour && g.sections.contains_key("storage") {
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
                                        edit(&hist, |h| h.stock = upto_all(series, view_to));
                                    }
                                }
                            }
                            // meilleur prix de vente de chaque produit : un point par heure de jeu (courbe de l'écran Marché)
                            let mut reload_prices = force;
                            if record && hour_index != last_price_hour && g.sections.contains_key("market") {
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
                                    edit(&hist, |h| h.prices = upto_all(pr, view_to));
                                }
                            }
                            // niveaux des stocks d'usine, nourriture et paille : un point par heure de jeu (pour « tient N jours »)
                            let mut reload_levels = force;
                            if record && hour_index != last_level_hour {
                                let lv = crate::autonomy::tracked_levels(&g);
                                if !lv.is_empty() && db.record_levels(hour_index, &lv).is_ok() {
                                    last_level_hour = hour_index;
                                    reload_levels = true;
                                }
                            }
                            if reload_levels {
                                if let Ok(lv) = db.levels_since(hour_index - crate::autonomy::WINDOW_HOURS as i64) {
                                    edit(&hist, |h| h.levels = upto_all(lv, view_to));
                                }
                            }
                            // alertes : nouvelles -> journal (+ notification), disparues -> résolues
                            let ignored = db.ignored_fields().unwrap_or_default();
                            let prod_thr = db.prod_thresholds().unwrap_or_default();
                            let mut now = crate::alerts::compute(&g, &cfg.rules, &ignored, &prod_thr);
                            // alertes en sourdine : retirées tant que leur jour de fin n'est pas atteint (elles reviennent ensuite si le problème dure)
                            let snoozed = db.snoozed_active(day).unwrap_or_default();
                            now.retain(|a| !snoozed.iter().any(|sn| sn.key == a.key()));
                            edit(&hist, |h| {
                                h.ignored = ignored;
                                h.prod_thr = prod_thr;
                                h.snoozed = snoozed;
                                h.game_day = day;
                            });
                            let to_notify = sync_alerts(db, &g, &now, &mut active, (day, &clock, hour_index), (armed && cfg.notify).then_some(&cfg));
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
                            // les alertes déjà là au chargement ne notifient pas : on attend d'avoir lu toutes les sections
                            armed = armed || alert_sections_ready(&g) || loaded_at.elapsed() >= ARM_DELAY;
                            edit(&hist, |h| h.current = now);
                        }
                        let journal = db.journal(300).unwrap_or_default();
                        let unread = db.unread_count().unwrap_or(0);
                        edit(&hist, |h| {
                            h.journal = journal;
                            h.unread = unread;
                        });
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

/// `APPDATA` est global au processus : les tests qui le déplacent (base d'historique temporaire) passent l'un après l'autre.
#[cfg(test)]
pub static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Écrit un fichier de section comme le mod, daté de « il y a `age_s` secondes ».
    fn put(dir: &Path, name: &str, session: Option<&str>, data: Value, age_s: u64) {
        let mut v = serde_json::json!({"seq": 1, "role": "single", "gameTime": {"monotonicDay": 10, "hour": 8, "minute": 0}, "data": data});
        if let Some(s) = session {
            v["session"] = Value::String(s.to_string());
        }
        let path = dir.join(format!("{name}.json"));
        std::fs::write(&path, v.to_string()).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age_s)).unwrap();
    }

    fn farm(index: i64, money: f64, session_ms: f64) -> Value {
        serde_json::json!({"money": money, "sessionTimeMs": session_ms, "savegame": {"map": "Le Mechet", "index": index}})
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("almanach_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn has(snap: &Shared, name: &str) -> bool {
        snap.read().unwrap().sections.contains_key(name)
    }

    /// Changer de sauvegarde sans quitter le jeu : les fichiers de l'ancienne partie ne doivent jamais être montrés (mod ≥ 1.3.3, identifiant de session).
    #[test]
    fn switching_savegame_drops_files_of_the_previous_session() {
        let dir = tmp_dir("gate_session");
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let mut gate = Gate::default();
        put(&dir, "farm", Some("S1"), farm(4, 1_000_000.0, 60_000.0), 0);
        put(&dir, "market", Some("S1"), serde_json::json!({"fillTypes": []}), 0);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert_eq!(snap.read().unwrap().epoch, 1);
        assert!(has(&snap, "market"));
        // 2e sauvegarde : le marché est resté celui de la 1re
        put(&dir, "farm", Some("S2"), farm(5, 200_000.0, 5_000.0), 0);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert_eq!(snap.read().unwrap().epoch, 2);
        assert_eq!(f(snap.read().unwrap().data("farm"), "money"), 200_000.0);
        assert!(!has(&snap, "market"), "le marché de l'ancienne partie est encore là");
        assert!(!poll_with(&dir, &snap, &mut gate), "un fichier refusé ne doit pas être relu à chaque tour");
        assert!(!has(&snap, "market"));
        // le mod écrit le marché de la nouvelle partie
        put(&dir, "market", Some("S2"), serde_json::json!({"fillTypes": [1]}), 0);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert!(has(&snap, "market"));
        // même sauvegarde rechargée : autre session, autre époque
        put(&dir, "farm", Some("S3"), farm(5, 200_000.0, 1_000.0), 0);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert_eq!(snap.read().unwrap().epoch, 3);
        assert!(!has(&snap, "market"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Mod plus ancien que 1.3.3 (pas d'identifiant) : on s'en remet à la date des fichiers, sans jamais écarter ceux d'un démarrage en cours de partie.
    #[test]
    fn switching_savegame_with_an_older_mod_uses_file_dates() {
        let dir = tmp_dir("gate_dates");
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let mut gate = Gate::default();
        // l'app démarre en pleine partie : contours écrits il y a 3 h, marché il y a 25 s, farm maintenant : tout est gardé
        put(&dir, "farm", None, farm(4, 1_000_000.0, 600_000.0), 0);
        put(&dir, "fieldshapes", None, serde_json::json!({"fields": []}), 3 * 3600);
        put(&dir, "market", None, serde_json::json!({"fillTypes": []}), 25);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert!(has(&snap, "fieldshapes") && has(&snap, "market"));
        assert_eq!(snap.read().unwrap().epoch, 1);
        // autre sauvegarde : ni les contours ni le marché (plus vieux que le nouveau farm de plus de 8 s) ne passent
        put(&dir, "farm", None, farm(5, 200_000.0, 3_000.0), 0);
        put(&dir, "market", None, serde_json::json!({"fillTypes": []}), 40);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert_eq!(snap.read().unwrap().epoch, 2);
        assert!(!has(&snap, "fieldshapes") && !has(&snap, "market"));
        // les fichiers de la nouvelle partie, écrits à son chargement, sont acceptés
        put(&dir, "market", None, serde_json::json!({"fillTypes": []}), 0);
        put(&dir, "fieldshapes", None, serde_json::json!({"fields": []}), 1);
        assert!(poll_with(&dir, &snap, &mut gate));
        assert!(has(&snap, "fieldshapes") && has(&snap, "market"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Même sauvegarde relancée avec un mod sans identifiant : l'horloge de la partie (`sessionTimeMs`) revient en arrière.
    #[test]
    fn restarting_the_same_savegame_is_a_new_epoch() {
        let dir = tmp_dir("gate_clock");
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let mut gate = Gate::default();
        put(&dir, "farm", None, farm(4, 1_000_000.0, 600_000.0), 0);
        poll_with(&dir, &snap, &mut gate);
        put(&dir, "farm", None, farm(4, 1_001_000.0, 700_000.0), 0);
        poll_with(&dir, &snap, &mut gate);
        assert_eq!(snap.read().unwrap().epoch, 1, "une partie qui avance ne change pas d'époque");
        put(&dir, "farm", None, farm(4, 1_001_000.0, 4_000.0), 0);
        poll_with(&dir, &snap, &mut gate);
        assert_eq!(snap.read().unwrap().epoch, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Le symptôme rapporté, de bout en bout : 1 M€ puis une autre sauvegarde à 200 k€. Rien de la première (stock, argent) ne doit se retrouver
    /// dans l'historique ni à l'écran de la seconde, et l'époque change pour que l'écran Ferme reparte de zéro.
    #[test]
    fn loader_switching_savegame_keeps_histories_apart() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tmp_dir("loader_switch");
        std::env::set_var("APPDATA", &tmp);
        let dir = tmp.join("export");
        std::fs::create_dir_all(&dir).unwrap();
        let storage = serde_json::json!({"silos": [{"contents": [{"fillType": "WHEAT", "level": 5000.0}]}], "pallets": [], "bales": []});
        put(&dir, "farm", Some("S1"), farm(4, 1_000_000.0, 60_000.0), 0);
        put(&dir, "storage", Some("S1"), storage, 0);
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let hist = crate::history::SharedView::default();
        let settings = Arc::new(RwLock::new(crate::settings::Settings { notify: false, ..Default::default() }));
        spawn_loader(Arc::new(RwLock::new(dir.clone())), snap.clone(), hist.clone(), settings, Default::default(), eframe::egui::Context::default());
        std::thread::sleep(Duration::from_millis(2500));
        {
            let h = hist.read().unwrap();
            assert_eq!(h.save_key, "Le_Mechet_4");
            assert_eq!(h.money.last().map(|m| m.1), Some(1_000_000.0));
            assert!(h.stock.contains_key("WHEAT"));
        }
        // autre sauvegarde : le stockage reste celui de la première (session S1) jusqu'à ce que le mod le réécrive
        put(&dir, "farm", Some("S2"), farm(5, 200_000.0, 5_000.0), 0);
        std::thread::sleep(Duration::from_millis(2500));
        {
            let h = hist.read().unwrap();
            assert_eq!(h.save_key, "Le_Mechet_5");
            assert_eq!(h.money.iter().map(|m| m.1).collect::<Vec<_>>(), vec![200_000.0], "l'argent de l'ancienne partie est encore dans la courbe");
            assert!(h.stock.is_empty(), "le stock de l'ancienne partie est encore affiché");
        }
        assert_eq!(snap.read().unwrap().epoch, 2);
        assert!(!has(&snap, "storage"));
        let old = crate::history::History::open("Le_Mechet_4").unwrap();
        let new = crate::history::History::open("Le_Mechet_5").unwrap();
        assert!(old.stock_since(0).unwrap().contains_key("WHEAT"));
        assert!(new.stock_since(0).unwrap().is_empty(), "le stockage de l'ancienne partie a été écrit dans l'historique de la nouvelle");
        assert_eq!(old.money_since(0).unwrap().iter().map(|m| m.1).collect::<Vec<_>>(), vec![1_000_000.0]);
        let _ = std::fs::remove_dir_all(tmp);
    }

    fn section(data: Value, role: &str, modified: SystemTime) -> Section {
        Section { seq: 1, wall: String::new(), modified, game_time: Value::Null, data, mod_version: String::new(), role: role.into(), session: String::new() }
    }

    fn snap_of(sections: &[(&str, Value)]) -> Snapshot {
        let mut snap = Snapshot::default();
        for (n, d) in sections {
            snap.sections.insert((*n).to_string(), Arc::new(section(d.clone(), "single", SystemTime::now())));
        }
        snap
    }

    fn alert(kind: &str, severity: crate::alerts::Severity, value: f64) -> crate::alerts::Alert {
        crate::alerts::Alert { severity, kind: kind.into(), id: "a".into(), subject: "Étable".into(), value, detail: String::new() }
    }

    /// « Seulement les alertes graves » : une alerte orange qui devient rouge doit notifier, et le journal suivre la gravité dans les deux sens.
    #[test]
    fn worsening_alert_notifies_and_updates_the_journal() {
        use crate::alerts::Severity::{Critical, Warn};
        let dir = tmp_dir("sync_worse");
        let db = crate::history::History::open_at(&dir.join("s.sqlite")).unwrap();
        let g = snap_of(&[("husbandries", serde_json::json!([]))]);
        let cfg = crate::settings::Settings { notify_critical_only: true, ..Default::default() };
        let mut active = HashMap::new();
        let mut run = |a: crate::alerts::Alert, hour: i64| sync_alerts(&db, &g, &[a], &mut active, (hour / 24, "08:00", hour), Some(&cfg)).len();
        assert_eq!(run(alert("food", Warn, 29.0), 240), 0, "orange : pas de notification dans ce réglage");
        db.mark_all_read().unwrap();
        assert_eq!(run(alert("food", Critical, 14.0), 264), 1, "devient rouge : notification");
        let j = db.journal(10).unwrap();
        assert_eq!((j.len(), j[0].severity, j[0].value, j[0].day, j[0].read), (1, 2, 14.0, 11, false));
        assert_eq!(run(alert("food", Critical, 10.0), 265), 0, "toujours rouge : une seule notification");
        db.mark_all_read().unwrap();
        assert_eq!(run(alert("food", Warn, 25.0), 266), 0);
        let j = db.journal(10).unwrap();
        assert_eq!((j.len(), j[0].severity, j[0].value, j[0].read), (1, 1, 25.0, true), "s'améliore : mise à jour discrète");
        assert_eq!(run(alert("food", Critical, 12.0), 267), 1, "s'aggrave de nouveau");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Chargement partiel : une section pas encore lue n'efface pas ses alertes ; lue et sans problème, elle les efface.
    #[test]
    fn vine_alert_survives_a_game_load() {
        let base = [("fields", serde_json::json!([{"id": "1"}])), ("husbandries", serde_json::json!([]))];
        let lands = ("farmlands", serde_json::json!({"farmlands": [{"id": 246, "owned": true}, {"id": 250, "owned": false}]}));
        let catalog = ("catalog", serde_json::json!({"fruitTypes": []}));
        let scan = |done: bool| ("plantations", serde_json::json!({"scanned": done, "plantations": []}));
        let with = |extra: &[(&str, Value)]| snap_of(&base.iter().chain(extra).cloned().collect::<Vec<_>>());
        assert!(alert_can_resolve(&with(&[]), "harvest:1"), "un vrai champ : les champs suffisent");
        assert!(!alert_can_resolve(&with(&[]), "harvest:246"));
        assert!(!alert_can_resolve(&with(&[lands.clone(), scan(true)]), "harvest:246"), "sans catalogue");
        assert!(!alert_can_resolve(&with(&[lands.clone(), catalog.clone(), scan(false)]), "harvest:246"), "relevé en cours");
        assert!(alert_can_resolve(&with(&[lands.clone(), catalog, scan(true)]), "harvest:246"));
        assert!(alert_can_resolve(&with(&[lands]), "harvest:250"), "parcelle vendue");
    }

    /// Même gravité mais niveau différent : la ligne du journal suit, sans nouvelle alerte ni notification.
    #[test]
    fn open_alert_follows_its_value() {
        use crate::alerts::Severity::Critical;
        let dir = tmp_dir("sync_value");
        let db = crate::history::History::open_at(&dir.join("s.sqlite")).unwrap();
        let mut active = HashMap::new();
        let snap = snap_of(&[("husbandries", serde_json::json!([]))]);
        let cfg = crate::settings::Settings::default();
        sync_alerts(&db, &snap, &[alert("food", Critical, 6.75)], &mut active, (10, "08:00", 248), Some(&cfg));
        let before = db.journal(10).unwrap().remove(0);
        db.mark_all_read().unwrap();
        let mut now = alert("food", Critical, 0.0);
        now.detail = "16 / 18".into();
        assert!(sync_alerts(&db, &snap, &[now], &mut active, (11, "09:00", 273), Some(&cfg)).is_empty());
        let rows = db.journal(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].id, rows[0].value, rows[0].detail.as_str()), (before.id, 0.0, "16 / 18"));
        assert_eq!((rows[0].day, rows[0].clock.as_str(), rows[0].read), (10, "08:00", true));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn partial_load_keeps_alerts_until_their_section_is_read() {
        use crate::alerts::Severity::Warn;
        let dir = tmp_dir("sync_partial");
        let db = crate::history::History::open_at(&dir.join("s.sqlite")).unwrap();
        let mut active = HashMap::new();
        let full = snap_of(&[("husbandries", serde_json::json!([])), ("storage", serde_json::json!({}))]);
        sync_alerts(&db, &full, &[alert("food", Warn, 20.0), alert("silo", Warn, 95.0)], &mut active, (10, "08:00", 248), None);
        let partial = snap_of(&[("farm", serde_json::json!({})), ("storage", serde_json::json!({}))]);
        sync_alerts(&db, &partial, &[], &mut active, (10, "08:00", 248), None);
        assert_eq!(active.keys().cloned().collect::<Vec<_>>(), vec!["food:a"], "le silo est lu (réglé), les animaux ne le sont pas");
        assert_eq!(db.journal(10).unwrap().len(), 1);
        sync_alerts(&db, &full, &[], &mut active, (10, "08:00", 248), None);
        assert!(active.is_empty() && db.journal(10).unwrap().is_empty());
        // notifications permises seulement quand tout est là ; les prêts comptent si leur mod est présent
        let all: Vec<(&str, Value)> = ALERT_SECTIONS.iter().map(|n| (*n, serde_json::json!({}))).collect();
        assert!(alert_sections_ready(&snap_of(&all)) && !alert_sections_ready(&snap_of(&all[1..])));
        let mut bank = all.clone();
        bank.push(("rules", serde_json::json!({"bank": {"present": true}})));
        assert!(!alert_sections_ready(&snap_of(&bank)) && !alert_source_read(&snap_of(&bank), "loan"));
        bank.push(("bank", serde_json::json!({})));
        assert!(alert_sections_ready(&snap_of(&bank)) && alert_source_read(&snap_of(&bank), "loan"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Retour en arrière : jamais sur une seule lecture, jamais pour le client d'un serveur, et rien à faire quand la partie avance.
    #[test]
    fn rewind_needs_two_reads_and_a_trusted_clock() {
        let dir = tmp_dir("rewind_step");
        let db = crate::history::History::open_at(&dir.join("s.sqlite")).unwrap();
        db.record_money(400, 1.0).unwrap();
        let backups = dir.join("backups");
        let t = SystemTime::now();
        let farm = |role: &str, s: u64| section(Value::Null, role, t + Duration::from_secs(s));
        let mut client = Rewind::default();
        for s in 0..3 {
            client.step(&db, &backups, "K", &farm("client", s), 248, "08:00").unwrap();
        }
        assert!(client.done && db.last_hour().unwrap() == Some(400) && !backups.exists());
        let mut r = Rewind::default();
        r.step(&db, &backups, "K", &farm("single", 0), 248, "08:00").unwrap();
        r.step(&db, &backups, "K", &farm("single", 0), 248, "08:00").unwrap();
        assert!(!r.done && db.last_hour().unwrap() == Some(400), "le même fichier relu ne confirme rien");
        r.step(&db, &backups, "K", &farm("single", 2), 248, "08:00").unwrap();
        assert!(r.done && db.last_hour().unwrap().is_none());
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
        let mut ahead = Rewind::default();
        db.record_money(248, 1.0).unwrap();
        ahead.step(&db, &backups, "K", &farm("single", 0), 249, "09:00").unwrap();
        assert!(ahead.done && db.last_hour().unwrap() == Some(248));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// De bout en bout : la base va jusqu'à l'heure 400, la partie rechargée est à l'heure 248.
    #[test]
    fn loader_rewinds_history_after_a_copy() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tmp_dir("loader_rewind");
        std::env::set_var("APPDATA", &tmp);
        let dir = tmp.join("export");
        std::fs::create_dir_all(&dir).unwrap();
        let old = crate::history::History::open("Le_Mechet_4").unwrap();
        old.record_money(247, 5.0).unwrap();
        old.record_money(248, 6.0).unwrap();
        old.record_money(400, 9.0).unwrap();
        put(&dir, "farm", Some("S1"), farm(4, 7.0, 60_000.0), 2);
        let hist = crate::history::SharedView::default();
        let settings = Arc::new(RwLock::new(crate::settings::Settings { notify: false, ..Default::default() }));
        spawn_loader(Arc::new(RwLock::new(dir.clone())), Arc::new(RwLock::new(Snapshot::default())), hist.clone(), settings, Default::default(), eframe::egui::Context::default());
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(hist.read().unwrap().money, vec![(247.0, 5.0), (248.0, 6.0)], "le futur n'est pas affiché");
        assert_eq!(old.money_since(0).unwrap(), vec![(247.0, 5.0), (248.0, 6.0), (400.0, 9.0)], "une seule lecture : rien n'est écrit ni supprimé");
        put(&dir, "farm", Some("S1"), farm(4, 7.0, 62_000.0), 0);
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(old.money_since(0).unwrap(), vec![(247.0, 5.0), (248.0, 7.0)]);
        let copies: Vec<PathBuf> = std::fs::read_dir(crate::history::base_dir().join("backups")).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(crate::history::History::open_at(&copies[0]).unwrap().money_since(0).unwrap(), vec![(247.0, 5.0), (248.0, 6.0), (400.0, 9.0)]);
        let _ = std::fs::remove_dir_all(tmp);
    }

    /// Base impossible à ouvrir : le problème est signalé, puis l'historique repart tout seul. Joueur sans ferme (`money` absent) : pas de point à 0 €.
    #[test]
    fn loader_retries_a_locked_database_and_skips_missing_money() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tmp_dir("loader_retry");
        std::env::set_var("APPDATA", &tmp);
        let dir = tmp.join("export");
        std::fs::create_dir_all(&dir).unwrap();
        // un dossier à la place du fichier de la base
        let blocker = crate::history::base_dir().join("Le_Mechet_4.sqlite");
        std::fs::create_dir_all(&blocker).unwrap();
        let mut data = farm(4, 0.0, 60_000.0);
        data.as_object_mut().unwrap().remove("money");
        put(&dir, "farm", Some("S1"), data, 0);
        let hist = crate::history::SharedView::default();
        let settings = Arc::new(RwLock::new(crate::settings::Settings { notify: false, ..Default::default() }));
        spawn_loader(Arc::new(RwLock::new(dir.clone())), Arc::new(RwLock::new(Snapshot::default())), hist.clone(), settings, Default::default(), eframe::egui::Context::default());
        std::thread::sleep(Duration::from_millis(1500));
        {
            let h = hist.read().unwrap();
            assert!(matches!(h.problem, Some(crate::history::Problem::Open(_))) && h.save_key.is_empty());
        }
        std::fs::remove_dir(&blocker).unwrap();
        std::thread::sleep(DB_RETRY + Duration::from_millis(2500));
        {
            let h = hist.read().unwrap();
            assert_eq!((h.problem.clone(), h.save_key.as_str()), (None, "Le_Mechet_4"));
        }
        // une écriture de plus du mod, toujours sans argent
        let mut data = farm(4, 0.0, 62_000.0);
        data.as_object_mut().unwrap().remove("money");
        put(&dir, "farm", Some("S1"), data, 0);
        std::thread::sleep(Duration::from_millis(1500));
        assert!(crate::history::History::open("Le_Mechet_4").unwrap().money_since(0).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(tmp);
    }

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
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("almanach_loader_{}", std::process::id()));
        std::env::set_var("APPDATA", &tmp);
        let dir = Arc::new(RwLock::new(PathBuf::from(data_dir)));
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let hist = crate::history::SharedView::default();
        let settings = Arc::new(RwLock::new(crate::settings::Settings { notify: false, ..Default::default() }));
        spawn_loader(dir, snap, hist.clone(), settings, Default::default(), eframe::egui::Context::default());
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
