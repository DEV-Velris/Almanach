//! Écran « Véhicules » : liste triable, filtres, fiche de la machine (réservoirs, moteur, état, valeur).
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf, trn};
use crate::layout::{self, column};
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

const ROW_H: f32 = 30.0;
/// À réparer : dégâts à partir de ce pourcentage (seuil provisoire, à valider avec l'auteur).
pub const REPAIR_FROM: f64 = 20.0;
/// Carburant bas : diesel sous ce pourcentage.
pub const FUEL_LOW: f64 = 25.0;
/// À laver : saleté à partir de ce pourcentage (valeurs réelles du 8 déc. : médiane 6 %, 11 machines sur 70 à 50 % ou plus).
pub const DIRT_FROM: f64 = 50.0;
/// À repeindre : peinture usée à partir de ce pourcentage (13 machines sur 70 à 80 % ou plus).
pub const PAINT_FROM: f64 = 80.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Name,
    Fuel,
    Condition,
    Paint,
    Dirt,
    Hours,
    Value,
    State,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Tractors,
    Tools,
    Ai,
    Repair,
    FuelLow,
    Wash,
    Repaint,
}

pub struct VehiclesState {
    pub sort: Col,
    pub asc: bool,
    pub filter: Filter,
    pub selected: Option<String>,
    pub page: usize,
    /// colonnes Peinture et Saleté affichées dans le tableau
    pub extra: bool,
    /// arrivée depuis un autre écran : filtre « Tous » et page du véhicule sélectionné
    pub reveal: bool,
}

impl Default for VehiclesState {
    fn default() -> Self {
        Self { sort: Col::Value, asc: false, filter: Filter::All, selected: None, page: 0, extra: false, reveal: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum St {
    Stopped,
    Workshop,
    Broken,
    Contract,
    Engine,
    Ai,
    Driven,
}

/// Données Advanced Damage System si la machine est gérée par ADS et non exclue (versions 0.9.x et 0.12.x exportées pareil).
/// ADS remet les dégâts du jeu à 0 et garde son propre état global : sans lui on afficherait 100 % pour toutes ces machines.
pub fn ads(v: &Value) -> Option<&Value> {
    v.get("ads").filter(|a| a.is_object() && !b(a, "excluded"))
}

/// État affiché : celui d'ADS (0..100) si la machine est gérée par ADS, sinon celui du jeu = 100 % − dégâts.
/// La « peinture » / usure visuelle est une autre jauge : `wear`.
pub fn condition(v: &Value) -> f64 {
    if let Some(c) = ads(v).and_then(|a| a.get("condition")).and_then(Value::as_f64) {
        return c.clamp(0.0, 100.0);
    }
    (100.0 - f(v, "damage")).clamp(0.0, 100.0)
}

/// État pour l'affichage : `None` quand le mod n'a pas pu lire les dégâts (champ absent), à ne pas montrer comme « 100 % ».
pub fn condition_known(v: &Value) -> Option<f64> {
    let from_ads = ads(v).and_then(|a| a.get("condition")).and_then(Value::as_f64).is_some();
    (from_ads || known(v, "damage").is_some()).then(|| condition(v))
}

fn known(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

pub fn pct_text(lang: Lang, v: Option<f64>, dec: usize) -> String {
    v.map(|x| format!("{}{pc}", fmt_dec(lang, x, dec), pc = percent(lang))).unwrap_or_else(|| "—".into())
}

/// Pannes découvertes par le joueur (ADS) : « engine_overheat » -> « Engine overheat ».
pub fn breakdowns(v: &Value) -> Vec<(String, Option<f64>)> {
    ads(v)
        .map(|a| {
            arr(a, "breakdowns")
                .iter()
                .map(|bd| {
                    let name = s(bd, "id").replace('_', " ");
                    let mut c = name.chars();
                    let title = match c.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::new(),
                    };
                    (title, bd.get("stage").and_then(Value::as_f64).or_else(|| bd.get("progress").and_then(Value::as_f64)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// À réparer : machine ADS = en panne ou avec une panne connue ; sinon dégâts du jeu ≥ seuil.
pub fn needs_repair(v: &Value) -> bool {
    match ads(v) {
        Some(a) => s(a, "status") == "broken" || !arr(a, "breakdowns").is_empty(),
        None => f(v, "damage") >= REPAIR_FROM,
    }
}

/// État orange dans l'interface : machine à réparer ou état sous (100 − seuil).
pub fn condition_low(v: &Value) -> bool {
    needs_repair(v) || (ads(v).is_none() && condition(v) <= 100.0 - REPAIR_FROM)
}

pub fn state(v: &Value) -> St {
    let ads_status = ads(v).map(|a| s(a, "status")).unwrap_or("");
    if ads_status == "broken" {
        St::Broken
    } else if b(v, "entered") {
        St::Driven
    } else if b(v, "ai") {
        St::Ai
    } else if b(v, "motorOn") {
        St::Engine
    } else if matches!(ads_status, "inspection" | "maintenance" | "repair" | "overhaul") {
        St::Workshop
    } else if b(v, "missionVehicle") {
        St::Contract
    } else {
        St::Stopped
    }
}

fn diesel(v: &Value) -> Option<&Value> {
    arr(v, "fuels").iter().find(|fu| s(fu, "type") == "DIESEL")
}

/// Part (0..1) du réservoir de diesel, None si la machine n'en a pas ou si sa capacité est inconnue (sauvegarde sans la fiche).
pub fn diesel_frac(v: &Value) -> Option<f64> {
    diesel(v).and_then(|fu| Some(f(fu, "level") / known(fu, "capacity")?.max(1.0)))
}

pub fn fuel_low(v: &Value) -> bool {
    diesel_frac(v).map(|x| x * 100.0 < FUEL_LOW).unwrap_or(false)
}

/// Nom affiché. Depuis une sauvegarde, une machine dont la fiche manque porte le nom de son fichier et la raison.
pub fn title(lang: Lang, v: &Value) -> String {
    let key = match s(v, "sheet") {
        "" => return s(v, "fullName").to_string(),
        "dlc" => "source.vehicle_dlc",
        "no_mod" => "source.vehicle_no_mod",
        _ => "source.vehicle_no_sheet",
    };
    trf(lang, key, &[("file", &s(v, "file"))])
}

/// Au moins une machine a sa fiche.
pub fn has_sheets(snap: &Snapshot) -> bool {
    list(snap.data("vehicles")).iter().any(|v| s(v, "sheet").is_empty())
}

/// Combien de véhicules pour ce filtre (écran Ferme, d'après une sauvegarde).
pub fn count(snap: &Snapshot, filter: Filter) -> usize {
    list(snap.data("vehicles")).iter().filter(|v| matches(v, filter)).count()
}

/// Ce que la sauvegarde ne permet pas de savoir, faute de fiches : (texte, le joueur peut y remédier).
fn missing_sheets(lang: Lang, all: &[&Value]) -> Vec<(String, bool)> {
    let of = |reason: &str| all.iter().filter(|v| s(v, "sheet") == reason).copied().collect::<Vec<_>>();
    let mut out = Vec::new();
    let mut add = |vehicles: Vec<&Value>, key: &str, fixable: bool| {
        if !vehicles.is_empty() {
            out.push((trn(lang, key, vehicles.len() as i64, &[("n", &vehicles.len()), ("mods", &sources(&vehicles))]), fixable));
        }
    };
    add(of("no_game"), "source.fleet_no_game", true);
    add(of("no_mod"), "source.fleet_no_mod", true);
    add(of("unreadable"), "source.fleet_unreadable", false);
    add(of("dlc"), "source.fleet_dlc", false);
    out
}

/// Les mods ou DLC de ces véhicules, sans doublon ; au plus trois noms.
fn sources(vehicles: &[&Value]) -> String {
    let names: std::collections::BTreeSet<&str> = vehicles.iter().map(|v| s(v, "source")).filter(|n| !n.is_empty()).collect();
    let mut text = names.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    if names.len() > 3 {
        text += &format!(" +{}", names.len() - 3);
    }
    text
}

fn is_tractor(v: &Value) -> bool {
    s(v, "category").starts_with("TRACTORS")
}

fn matches(v: &Value, f: Filter) -> bool {
    match f {
        Filter::All => true,
        Filter::Tractors => is_tractor(v),
        // absent (sauvegarde sans la fiche) : on ne sait pas
        Filter::Tools => v.get("motorized").and_then(Value::as_bool) == Some(false),
        Filter::Ai => b(v, "ai"),
        Filter::Repair => needs_repair(v),
        Filter::Wash => f_(v, "dirt") >= DIRT_FROM,
        Filter::Repaint => f_(v, "wear") >= PAINT_FROM,
        Filter::FuelLow => fuel_low(v),
    }
}

fn f_(v: &Value, k: &str) -> f64 {
    f(v, k)
}

/// Catégories du magasin : (clé du jeu, clé de traduction). Le jeu les affiche déjà traduites, mais l'export ne fournit que la clé.
const CATEGORIES: &[(&str, &str)] = &[
    ("TRACTORSS", "vehicles.cat.tractorss"),
    ("TRACTORSM", "vehicles.cat.tractorsm"),
    ("TRACTORSL", "vehicles.cat.tractorsl"),
    ("TRUCKS", "vehicles.cat.trucks"),
    ("CARS", "vehicles.cat.cars"),
    ("HARVESTERS", "vehicles.cat.harvesters"),
    ("CUTTERS", "vehicles.cat.cutters"),
    ("CUTTERTRAILERS", "vehicles.cat.cuttertrailers"),
    ("CORNHEADERS", "vehicles.cat.cornheaders"),
    ("FORAGEHARVESTERS", "vehicles.cat.forageharvesters"),
    ("FORAGEHARVESTERCUTTERS", "vehicles.cat.forageharvestercutters"),
    ("FORAGEHARVESTERCUTTERTRAILERS", "vehicles.cat.forageharvestercuttertrailers"),
    ("FORAGEMIXERS", "vehicles.cat.foragemixers"),
    ("TELELOADERVEHICLES", "vehicles.cat.teleloadervehicles"),
    ("TELELOADERTOOLS", "vehicles.cat.teleloadertools"),
    ("WHEELLOADERVEHICLES", "vehicles.cat.wheelloadervehicles"),
    ("WHEELLOADERTOOLS", "vehicles.cat.wheelloadertools"),
    ("FRONTLOADERS", "vehicles.cat.frontloaders"),
    ("FRONTLOADERTOOLS", "vehicles.cat.frontloadertools"),
    ("SKIDSTEERVEHICLES", "vehicles.cat.skidsteervehicles"),
    ("SKIDSTEERTOOLS", "vehicles.cat.skidsteertools"),
    ("FORKLIFTS", "vehicles.cat.forklifts"),
    ("TRAILERS", "vehicles.cat.trailers"),
    ("LOADERWAGONS", "vehicles.cat.loaderwagons"),
    ("AUGERWAGONS", "vehicles.cat.augerwagons"),
    ("ANIMALTRANSPORT", "vehicles.cat.animaltransport"),
    ("SLURRYTANKS", "vehicles.cat.slurrytanks"),
    ("SLURRYTOOLS", "vehicles.cat.slurrytools"),
    ("MANURESPREADERS", "vehicles.cat.manurespreaders"),
    ("SPRAYERS", "vehicles.cat.sprayers"),
    ("FERTILIZERSPREADERS", "vehicles.cat.fertilizerspreaders"),
    ("SEEDERS", "vehicles.cat.seeders"),
    ("PLANTERS", "vehicles.cat.planters"),
    ("SEEDTANKS", "vehicles.cat.seedtanks"),
    ("PLOWS", "vehicles.cat.plows"),
    ("CULTIVATORS", "vehicles.cat.cultivators"),
    ("DISCHARROWS", "vehicles.cat.discharrows"),
    ("POWERHARROWS", "vehicles.cat.powerharrows"),
    ("SUBSOILERS", "vehicles.cat.subsoilers"),
    ("ROLLERS", "vehicles.cat.rollers"),
    ("WEEDERS", "vehicles.cat.weeders"),
    ("STONEPICKERS", "vehicles.cat.stonepickers"),
    ("MULCHERS", "vehicles.cat.mulchers"),
    ("MOWERS", "vehicles.cat.mowers"),
    ("TEDDERS", "vehicles.cat.tedders"),
    ("WINDROWERS", "vehicles.cat.windrowers"),
    ("BALERSSQUARE", "vehicles.cat.balerssquare"),
    ("BALERSROUND", "vehicles.cat.balersround"),
    ("BALEWRAPPERS", "vehicles.cat.balewrappers"),
    ("BALELOADERS", "vehicles.cat.baleloaders"),
    ("BALINGMISC", "vehicles.cat.balingmisc"),
    ("STRAWBLOWERS", "vehicles.cat.strawblowers"),
    ("GRAPEHARVESTERS", "vehicles.cat.grapeharvesters"),
    ("GRAPETRAILERS", "vehicles.cat.grapetrailers"),
    ("GRAPETOOLS", "vehicles.cat.grapetools"),
    ("BEETHARVESTERS", "vehicles.cat.beetharvesters"),
    ("POTATOHARVESTERS", "vehicles.cat.potatoharvesters"),
    ("VEGETABLEHARVESTERS", "vehicles.cat.vegetableharvesters"),
    ("BARRELS", "vehicles.cat.barrels"),
    ("WEIGHTS", "vehicles.cat.weights"),
    ("HANDTOOLSMISC", "vehicles.cat.handtoolsmisc"),
    ("MISC", "vehicles.cat.misc"),
];

pub fn category_label(lang: Lang, key: &str) -> String {
    if let Some((_, text)) = CATEGORIES.iter().find(|(k, _)| *k == key) {
        return tr(lang, text).to_string();
    }
    let mut c = key.to_lowercase().replace('_', " ");
    if let Some(first) = c.get(0..1) {
        c = first.to_uppercase() + &c[1..];
    }
    c
}

fn state_style(lang: Lang, st: St) -> (&'static str, Color32) {
    match st {
        St::Driven => (tr(lang, "vehicles.state.driven"), pal().green),
        St::Ai => (tr(lang, "vehicles.state.ai"), pal().blue),
        St::Engine => (tr(lang, "vehicles.state.engine"), pal().accent),
        St::Contract => (tr(lang, "vehicles.state.contract"), pal().accent),
        St::Stopped => (tr(lang, "vehicles.state.stopped"), pal().muted),
        St::Workshop => (tr(lang, "vehicles.state.workshop"), pal().blue),
        St::Broken => (tr(lang, "vehicles.state.broken"), pal().red),
    }
}

fn state_tag(ui: &mut egui::Ui, lang: Lang, st: St) {
    let (text, color) = state_style(lang, st);
    tag(ui, text, color);
}

/// Champ de la colonne « Valeur ». Une sauvegarde donne le prix d'achat de toutes les machines, mais pas toujours la revente.
fn value_key(saved: bool) -> &'static str {
    if saved { "price" } else { "sellValue" }
}

fn sort_cmp(lang: Lang, saved: bool, a: &Value, b: &Value, col: Col) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    match col {
        Col::Name => title(lang, a).to_lowercase().cmp(&title(lang, b).to_lowercase()),
        Col::Fuel => diesel_frac(a).unwrap_or(-1.0).partial_cmp(&diesel_frac(b).unwrap_or(-1.0)).unwrap_or(Equal),
        Col::Condition => condition(a).partial_cmp(&condition(b)).unwrap_or(Equal),
        Col::Paint => f(a, "wear").partial_cmp(&f(b, "wear")).unwrap_or(Equal),
        Col::Dirt => f(a, "dirt").partial_cmp(&f(b, "dirt")).unwrap_or(Equal),
        Col::Hours => f(a, "hours").partial_cmp(&f(b, "hours")).unwrap_or(Equal),
        Col::Value => f(a, value_key(saved)).partial_cmp(&f(b, value_key(saved))).unwrap_or(Equal),
        Col::State => state(a).cmp(&state(b)),
    }
}

fn kv(ui: &mut egui::Ui, k: &str, v: impl Into<String>, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(muted(k));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v.into()).size(12.0).strong().color(color)));
    });
}

/// Le libellé et la valeur tiennent côte à côte.
fn fits(ui: &egui::Ui, label: &str, value: &str) -> bool {
    let width = |t: &str| ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(12.0), pal().text).size().x;
    width(label) + width(value) + 12.0 <= ui.available_width()
}

/// Comme `kv`, le libellé au-dessus.
fn kv_stacked(ui: &mut egui::Ui, k: &str, v: String, color: Color32) {
    ui.add(egui::Label::new(muted(k)).wrap());
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v).size(12.0).strong().color(color)));
    });
}

fn meter(ui: &mut egui::Ui, label: &str, right: String, frac: f32, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(right).size(12.0).strong()));
    });
    bar(ui, frac, color, ui.available_width());
    ui.add_space(4.0);
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, hist: &HistoryView, st: &mut VehiclesState) {
    let reveal = std::mem::take(&mut st.reveal);
    if reveal {
        st.filter = Filter::All;
    }
    let saved = snap.save.is_some();
    if snap.save.as_ref().is_some_and(|save| save.no_vehicles) {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(muted(tr(lang, "source.no_vehicles"))).wrap());
        });
        return;
    }
    let all: Vec<&Value> = list(snap.data("vehicles")).iter().collect();
    let any_sheet = !saved || has_sheets(snap);
    // dans une colonne étroite, un libellé trop long passe au-dessus de sa valeur au lieu de la recouvrir
    let wraps = saved || layout::tight(ui);
    let kv = |ui: &mut egui::Ui, k: &str, v: String, color: Color32| if wraps && !fits(ui, k, &v) { kv_stacked(ui, k, v, color) } else { kv(ui, k, v, color) };
    let meter = |ui: &mut egui::Ui, label: &str, right: String, frac: f32, color: Color32| {
        if wraps && !fits(ui, label, &right) {
            ui.add(egui::Label::new(RichText::new(label).size(12.0)).wrap());
            meter(ui, "", right, frac, color);
        } else {
            meter(ui, label, right, frac, color);
        }
    };
    // depuis une sauvegarde, une valeur absente n'est pas 0
    let euros = |v: &Value, key: &str| match known(v, key) {
        None if saved => "—".to_string(),
        amount => format!("{} €", fmt_int(lang, amount.unwrap_or(0.0))),
    };
    let n_motor = all.iter().filter(|v| b(v, "motorized")).count();
    let n_service = all.iter().filter(|v| matches!(state(v), St::Driven | St::Ai | St::Engine)).count();
    let counts = |fl: Filter| all.iter().filter(|v| matches(v, fl)).count();
    let value_total: f64 = all.iter().map(|v| f(v, "sellValue")).sum();
    let upkeep: f64 = f(snap.data("placeables"), "totalDailyUpkeep");

    if saved {
        let mut parts = vec![trf(lang, "vehicles.footer.count", &[("n", &all.len())])];
        if all.iter().all(|v| v.get("motorized").is_some()) {
            parts.push(trf(lang, "source.fleet_motorised", &[("n", &n_motor)]));
        }
        let valued = all.iter().filter(|v| known(v, "sellValue").is_some()).count();
        if valued > 0 {
            parts.push(trf(lang, "source.fleet_value", &[("value", &fmt_int(lang, value_total)), ("n", &valued), ("total", &all.len())]));
        }
        ui.add(egui::Label::new(muted(parts.join(" · "))).wrap());
        super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Vehicles, crate::save::Cut::Details]);
        for (text, fixable) in missing_sheets(lang, &all) {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(if fixable { pal().orange } else { pal().muted })).wrap());
        }
    } else {
        let fleet = trf(lang, "vehicles.summary", &[("total", &all.len()), ("motorised", &n_motor), ("in_use", &n_service)]);
        let value = trf(lang, "vehicles.summary_value", &[("value", &fmt_int(lang, value_total))]);
        if layout::tight(ui) {
            ui.label(muted(format!("{} {}", fleet.trim_end(), value.trim_start())));
        } else {
            ui.horizontal(|ui| {
                ui.label(muted(fleet));
                ui.label(muted(value));
            });
        }
    }
    let _ = upkeep;
    ui.add_space(10.0);

    layout::master_detail(ui, |i, ui, stacked| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let mut chip = |ui: &mut egui::Ui, f: Filter, label: &str| {
                        if chip(ui, st.filter == f, &format!("{label} {}", counts(f))).clicked() {
                            st.filter = f;
                            st.page = 0;
                        }
                    };
                    chip(ui, Filter::All, tr(lang, "vehicles.filter.all"));
                    // sans aucune fiche, ni catégorie ni taille de réservoir : « 0 » serait faux
                    if any_sheet {
                        chip(ui, Filter::Tractors, tr(lang, "vehicles.filter.tractors"));
                        chip(ui, Filter::Tools, tr(lang, "vehicles.filter.tools"));
                    }
                    if !saved {
                        chip(ui, Filter::Ai, tr(lang, "vehicles.filter.ai"));
                    }
                    chip(ui, Filter::Repair, tr(lang, "vehicles.filter.repair"));
                    if any_sheet {
                        chip(ui, Filter::FuelLow, tr(lang, "vehicles.filter.fuel_low"));
                    }
                    chip(ui, Filter::Wash, tr(lang, "vehicles.filter.wash"));
                    chip(ui, Filter::Repaint, tr(lang, "vehicles.filter.repaint"));
                    ui.separator();
                    crate::theme::checkbox(ui, &mut st.extra, tr(lang, "vehicles.filter.extra_columns"));
                });
                ui.add_space(8.0);

                let mut shown: Vec<&Value> = all.iter().copied().filter(|v| matches(v, st.filter)).collect();
                shown.sort_by(|a, b2| {
                    let o = sort_cmp(lang, saved, a, b2, st.sort);
                    if st.asc { o } else { o.reverse() }
                });
                let mut cols: Vec<(Col, &str, f32)> = vec![
                    (Col::Name, tr(lang, "vehicles.col.name"), 3.0),
                    (Col::Fuel, tr(lang, "vehicles.col.fuel"), 1.5),
                    (Col::Condition, tr(lang, "vehicles.condition"), 0.9),
                ];
                if st.extra {
                    cols.push((Col::Paint, tr(lang, "vehicles.col.paint"), 1.0));
                    cols.push((Col::Dirt, tr(lang, "vehicles.dirt"), 0.9));
                }
                cols.push((Col::Hours, tr(lang, "vehicles.col.hours"), 1.0));
                cols.push((Col::Value, tr(lang, if saved { "source.col_price" } else { "vehicles.col.value" }), 1.3));
                // une sauvegarde ne dit pas quels moteurs tournent : la colonne ne sert que pour l'atelier, une panne ou un prêt ;
                // sans la place, la fiche de la machine le dit
                if !saved || all.iter().any(|v| state(v) != St::Stopped) {
                    cols.push((Col::State, tr(lang, "vehicles.col.status"), 1.5));
                }
                if saved {
                    // un prix d'achat à six chiffres doit tenir dans la plus petite fenêtre : coupé, il se lirait comme un autre montant
                    for (col, _, ratio) in &mut cols {
                        *ratio = match col {
                            Col::Name => 2.7,
                            Col::Fuel => 1.5,
                            Col::Hours => 0.9,
                            Col::Value => 1.6,
                            _ => *ratio,
                        };
                    }
                }
                let hours = |v: &Value| format!("{} h", fmt_dec(lang, f(v, "hours"), 1));
                let fit = {
                    let widest = |text: &dyn Fn(&Value) -> String| layout::widest(ui, all.iter().map(|v| text(v)));
                    let spec: Vec<layout::Column> = cols
                        .iter()
                        .map(|(col, name, ratio)| {
                            // (rang, contenu) ; Peinture et Saleté, demandées par le joueur, restent plus longtemps
                            let (rank, content) = match col {
                                Col::Name => (0, 120.0),
                                Col::Fuel => (3, 72.0),
                                Col::Condition => (1, widest(&|v| pct_text(lang, condition_known(v), 0))),
                                Col::Paint | Col::Dirt => (2, layout::widest(ui, [pct_text(lang, Some(100.0), 0)])),
                                Col::Hours => (4, widest(&hours)),
                                Col::Value => (0, widest(&|v| euros(v, value_key(saved)))),
                                Col::State => (5, layout::widest_tag(ui, all.iter().map(|v| state_style(lang, state(v)).0))),
                            };
                            column(ui, name, *ratio, rank, content)
                        })
                        .collect();
                    layout::columns(ui, &spec)
                };
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let sorts: Vec<(&str, Option<Option<bool>>)> = cols.iter().map(|(col, name, _)| (*name, Some(sorted(*col)))).collect();
                let mut clicked = layout::hidden_sorts(ui, lang, &fit, &sorts);
                let rows_fit = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, 96.0, stacked);
                let per_page = if shown.len() <= rows_fit { shown.len().max(1) } else { rows_fit };
                let pages = shown.len().div_ceil(per_page).max(1);
                if reveal {
                    if let Some(ix) = st.selected.as_deref().and_then(|id| shown.iter().position(|v| s(v, "id") == id)) {
                        st.page = ix / per_page;
                    }
                }
                st.page = st.page.min(pages - 1);
                table_header(ui, &fit.widths, |k, ui| {
                    let (col, name, _) = cols[fit.show[k]];
                    if sort_header(ui, name, sorted(col)) {
                        clicked = Some(fit.show[k]);
                    }
                });
                if let Some((col, _, _)) = clicked.map(|i| cols[i]) {
                    st.asc = if st.sort == col { !st.asc } else { matches!(col, Col::Name) };
                    st.sort = col;
                }
                for v in shown.iter().skip(st.page * per_page).take(per_page) {
                    let id = s(v, "id");
                    let sel = st.selected.as_deref() == Some(id);
                    let resp = table_row(ui, &fit.widths, ROW_H, sel, |k, ui| match cols[fit.show[k]].0 {
                        Col::Name => cell_text(ui, RichText::new(title(lang, v)).size(12.5).strong()),
                        Col::Fuel => match (diesel_frac(v), diesel(v)) {
                            (Some(fr_), _) => {
                                bar(ui, fr_ as f32, if fr_ * 100.0 < FUEL_LOW { pal().orange } else { pal().green }, 70.0);
                            }
                            // capacité inconnue : les litres
                            (None, Some(fu)) => cell_text(ui, RichText::new(format!("{} L", fmt_int(lang, f(fu, "level")))).size(12.0)),
                            (None, None) => {
                                ui.label(muted("—"));
                            }
                        },
                        Col::Condition => cell_text(ui, RichText::new(pct_text(lang, condition_known(v), 0)).size(12.0).color(if condition_low(v) { pal().orange } else { pal().text })),
                        Col::Paint => cell_text(ui, RichText::new(pct_text(lang, known(v, "wear"), 0)).size(12.0).color(if f(v, "wear") >= PAINT_FROM { pal().orange } else { pal().text })),
                        Col::Dirt => cell_text(ui, RichText::new(pct_text(lang, known(v, "dirt"), 0)).size(12.0).color(if f(v, "dirt") >= DIRT_FROM { pal().orange } else { pal().text })),
                        Col::Hours => cell_text(ui, RichText::new(hours(v)).size(12.0)),
                        Col::Value => cell_text(ui, RichText::new(euros(v, value_key(saved))).size(12.0).strong()),
                        Col::State if saved && state(v) == St::Stopped => {}
                        Col::State => state_tag(ui, lang, state(v)),
                    });
                    if resp.clicked() {
                        st.selected = Some(id.to_string());
                        layout::reveal_detail(ui.ctx());
                    }
                }
                if !stacked {
                    pin_footer(ui, 36.0);
                }
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 { trf(lang, "vehicles.footer.range", &[("from", &(st.page * per_page + 1)), ("to", &((st.page + 1) * per_page).min(shown.len())), ("total", &shown.len())]) } else { trf(lang, "vehicles.footer.count", &[("n", &shown.len())]) }));
                    if pages > 1 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, crate::icons::CHEV_RIGHT, st.page + 1 < pages).clicked() {
                                st.page += 1;
                            }
                            ui.label(muted(format!("{} / {}", st.page + 1, pages)));
                            if icon_button(ui, crate::icons::CHEV_LEFT, st.page > 0).clicked() {
                                st.page -= 1;
                            }
                        });
                    }
                });
            });
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let sel = st.selected.as_deref().and_then(|id| all.iter().copied().find(|v| s(v, "id") == id)).or_else(|| all.first().copied());
                let Some(v) = sel else {
                    ui.label(muted(tr(lang, "vehicles.none")));
                    return;
                };
                if saved {
                    ui.add(egui::Label::new(RichText::new(title(lang, v)).strong()).wrap());
                    if state(v) != St::Stopped {
                        state_tag(ui, lang, state(v));
                    }
                } else {
                    layout::lead(ui, None, RichText::new(s(v, "fullName")).strong(), |ui| state_tag(ui, lang, state(v)));
                }
                let name = |o: &Value| if s(o, "name").is_empty() { title(lang, o) } else { s(o, "name").to_string() };
                let attached: Vec<String> = arr(v, "attached").iter().filter_map(|a| a.as_str()).filter_map(|id| all.iter().find(|o| s(o, "id") == id).map(|o| name(o))).collect();
                if saved {
                    let age = known(v, "age").map(|a| trf(lang, "source.age", &[("age", &(a as i64))])).unwrap_or_default();
                    let parts = [s(v, "brand").to_string(), category_label(lang, s(v, "category")), age, attached.join(", ")];
                    ui.add(egui::Label::new(muted(parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · "))).wrap());
                    let why = match s(v, "sheet") {
                        "" => None,
                        "dlc" => Some("source.sheet_dlc"),
                        "no_mod" => Some("source.sheet_no_mod"),
                        "no_game" => Some("source.sheet_no_game"),
                        _ => Some("source.sheet_unreadable"),
                    };
                    if let Some(key) = why {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(trf(lang, key, &[("source", &s(v, "source"))])).size(12.0).color(pal().orange)).wrap());
                    }
                } else {
                    ui.label(muted(trf(lang, "vehicles.sheet.subtitle", &[("brand", &s(v, "brand")), ("category", &category_label(lang, s(v, "category"))), ("age", &(f(v, "age") as i64)), ("attached", &if attached.is_empty() { String::new() } else { format!(" · {}", attached.join(", ")) })])));
                }
                ui.add_space(6.0);

                let fuels = arr(v, "fuels");
                if !fuels.is_empty() {
                    ui.label(RichText::new(tr(lang, "vehicles.section.tanks")).size(10.0).color(pal().faint).strong());
                    for fu in fuels {
                        let (label, col) = match s(fu, "type") {
                            "DIESEL" => (tr(lang, "vehicles.fuel.diesel"), pal().green),
                            "DEF" => ("AdBlue", pal().blue),
                            "ELECTRICCHARGE" => (tr(lang, "vehicles.fuel.battery"), pal().green),
                            "METHANE" => (tr(lang, "vehicles.fuel.methane"), pal().green),
                            _ => continue,
                        };
                        let (lvl, cap) = (f(fu, "level"), f(fu, "capacity"));
                        let unit = if s(fu, "type") == "ELECTRICCHARGE" { "kWh" } else { "L" };
                        if saved && known(fu, "capacity").is_none() {
                            kv(ui, label, format!("{} {unit}", fmt_dec(lang, lvl, 0)), pal().text);
                            continue;
                        }
                        meter(ui, label, format!("{} / {} {unit}", fmt_dec(lang, lvl, 0), fmt_dec(lang, cap, 0)), (lvl / cap.max(1.0)) as f32, col);
                    }
                }
                if saved {
                    // la consommation se mesure en jeu : pas de ligne ici
                    let motor = v.get("motor").and_then(|m| known(m, "powerKw").zip(known(m, "torqueNm")));
                    if let Some((power, torque)) = motor {
                        ui.label(RichText::new(tr(lang, "vehicles.section.engine")).size(10.0).color(pal().faint).strong());
                        kv(ui, tr(lang, "vehicles.sheet.power_torque"), format!("{} kW · {} Nm", fmt_dec(lang, power, 0), fmt_int(lang, torque)), pal().text);
                    }
                } else if let Some(m) = v.get("motor").filter(|_| b(v, "motorized")) {
                    ui.label(RichText::new(tr(lang, "vehicles.section.engine")).size(10.0).color(pal().faint).strong());
                    let avg = hist.fuel_avg.get(s(v, "id")).filter(|(_, n)| *n >= 3).map(|(sum, n)| sum / *n as f64);
                    kv(ui, tr(lang, "vehicles.sheet.avg_consumption"), avg.map(|a| format!("{} L/h", fmt_dec(lang, a, 1))).unwrap_or_else(|| tr(lang, "vehicles.sheet.measuring").to_string()), if avg.is_some() { pal().text } else { pal().muted });
                    kv(ui, tr(lang, "vehicles.sheet.power_torque"), format!("{} kW · {} Nm", fmt_dec(lang, f(m, "powerKw"), 0), fmt_int(lang, f(m, "torqueNm"))), pal().text);
                }
                ui.label(RichText::new(tr(lang, "vehicles.section.condition")).size(10.0).color(pal().faint).strong());
                let ads_on = ads(v).is_some();
                meter(ui, tr(lang, if ads_on { "vehicles.sheet.condition_ads" } else { "vehicles.condition" }), pct_text(lang, condition_known(v), 0), (condition_known(v).unwrap_or(0.0) / 100.0) as f32, if condition_low(v) { pal().orange } else { pal().green });
                if !ads_on {
                    meter(ui, tr(lang, "vehicles.sheet.damage"), pct_text(lang, known(v, "damage"), 1), (f(v, "damage") / 100.0) as f32, if f(v, "damage") >= REPAIR_FROM { pal().orange } else { pal().green });
                }
                meter(ui, tr(lang, "vehicles.sheet.paint"), pct_text(lang, known(v, "wear"), 0), (f(v, "wear") / 100.0) as f32, if f(v, "wear") >= PAINT_FROM { pal().orange } else { pal().muted });
                meter(ui, tr(lang, "vehicles.dirt"), pct_text(lang, known(v, "dirt"), 0), (f(v, "dirt") / 100.0) as f32, pal().orange);
                let bds = breakdowns(v);
                if ads_on {
                    ui.label(RichText::new(tr(lang, "vehicles.section.breakdowns")).size(10.0).color(pal().faint).strong());
                    if saved && ads(v).is_some_and(|a| a.get("breakdowns").is_none()) {
                        ui.add(egui::Label::new(muted(tr(lang, "source.breakdowns_unread"))).wrap());
                    } else if bds.is_empty() {
                        ui.label(muted(tr(lang, "vehicles.sheet.no_breakdown")));
                    }
                    for (name, level) in &bds {
                        kv(ui, name, level.map(|l| if l <= 1.0 { format!("{:.0}{pc}", l * 100.0, pc = percent(lang)) } else { trf(lang, "vehicles.sheet.stage", &[("n", &(l as i64))]) }).unwrap_or_default(), pal().orange);
                    }
                }

                ui.label(RichText::new(tr(lang, "vehicles.section.value")).size(10.0).color(pal().faint).strong());
                let (price, new_price) = (f(v, "price"), f(v, "newPrice"));
                kv(ui, tr(lang, "vehicles.sheet.purchase_price"), euros(v, "price"), pal().text);
                if price - new_price > 1.0 && (!saved || known(v, "newPrice").is_some()) {
                    kv(ui, tr(lang, "vehicles.sheet.options"), format!("+{} €", fmt_int(lang, price - new_price)), pal().muted);
                }
                kv(ui, tr(lang, "vehicles.sheet.base_price"), euros(v, "newPrice"), pal().text);
                kv(ui, tr(lang, "vehicles.sheet.resale_value"), euros(v, "sellValue"), pal().accent);
                kv(ui, tr(lang, "vehicles.sheet.repair_cost"), euros(v, "repairCost"), if f(v, "repairCost") > 0.0 { pal().orange } else { pal().text });
                kv(ui, tr(lang, "vehicles.sheet.engine_hours"), format!("{} h", fmt_dec(lang, f(v, "hours"), 1)), pal().muted);
                if saved && ads_on {
                    ui.add(egui::Label::new(muted(tr(lang, "source.ads_value"))).wrap());
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn states_and_filters() {
        assert_eq!(state(&json!({"entered": true, "motorOn": true})), St::Driven);
        assert_eq!(state(&json!({"ai": true})), St::Ai);
        assert_eq!(state(&json!({"motorOn": true})), St::Engine);
        assert_eq!(state(&json!({})), St::Stopped);
        let tractor = json!({"category": "TRACTORSL", "motorized": true, "fuels": [{"type": "DIESEL", "level": 10.0, "capacity": 100.0}], "damage": 30.0});
        assert!(matches(&tractor, Filter::Tractors) && matches(&tractor, Filter::FuelLow) && matches(&tractor, Filter::Repair));
        assert!(!matches(&tractor, Filter::Tools));
        let dirty = json!({"dirt": 55.0, "wear": 85.0});
        assert!(matches(&dirty, Filter::Wash) && matches(&dirty, Filter::Repaint));
        assert!(!matches(&json!({"dirt": 10.0, "wear": 20.0}), Filter::Wash));
        assert!((diesel_frac(&tractor).unwrap() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn ads_overrides_game_damage() {
        // ADS 0.9.x : dégâts du jeu forcés à 0, état propre à ADS, panne connue
        let a09 = json!({"damage": 0.0, "ads": {"excluded": false, "condition": 62.0, "status": "ready", "breakdowns": [{"id": "engine_overheat", "stage": 2}]}});
        assert_eq!(condition(&a09), 62.0);
        assert!(needs_repair(&a09) && condition_low(&a09));
        assert_eq!(breakdowns(&a09), vec![("Engine overheat".to_string(), Some(2.0))]);
        // ADS 0.12.x : pas de `stage`, `progress` 0..1 ; machine saine = pas à réparer même à 62 %
        let a012 = json!({"damage": 0.0, "ads": {"excluded": false, "condition": 62.0, "status": "ready", "breakdowns": []}});
        assert!(!needs_repair(&a012) && !condition_low(&a012));
        let prog = json!({"ads": {"excluded": false, "condition": 90.0, "status": "ready", "breakdowns": [{"id": "battery_weak", "progress": 0.46}]}});
        assert_eq!(breakdowns(&prog)[0].1, Some(0.46));
        // machine exclue d'ADS : on retombe sur les dégâts du jeu
        let ex = json!({"damage": 30.0, "ads": {"excluded": true, "condition": 100.0, "status": "ready", "breakdowns": []}});
        assert_eq!(condition(&ex), 70.0);
        assert!(needs_repair(&ex));
        // statuts
        assert_eq!(state(&json!({"ads": {"excluded": false, "status": "broken"}, "motorOn": true})), St::Broken);
        assert_eq!(state(&json!({"ads": {"excluded": false, "status": "overhaul"}})), St::Workshop);
        assert_eq!(state(&json!({"ads": {"excluded": false, "status": "repair"}, "motorOn": true})), St::Engine);
    }

    #[test]
    fn unreadable_damage_is_not_a_perfect_condition() {
        assert_eq!(condition_known(&json!({"wear": 10.0})), None);
        assert_eq!(condition_known(&json!({"damage": 30.0})), Some(70.0));
        assert_eq!(condition_known(&json!({"ads": {"excluded": false, "condition": 62.0, "status": "ready"}})), Some(62.0));
        assert_eq!(pct_text(Lang::Fr, None, 0), "—");
        assert_eq!(pct_text(Lang::Fr, Some(0.0), 0), "0 %");
        assert!(!needs_repair(&json!({})));
    }

    #[test]
    fn category_names() {
        assert_eq!(category_label(Lang::Fr, "TRACTORSL"), "Tracteurs L");
        assert_eq!(category_label(Lang::Fr, "GRAPETOOLS"), "Outils de vigne");
        assert_eq!(category_label(Lang::Fr, "SUBSOILERS"), "Sous-soleuses");
        assert_eq!(category_label(Lang::Fr, "FRONTLOADERTOOLS"), "Outils de chargeur frontal");
        assert_eq!(category_label(Lang::Fr, "NEWCATEGORY"), "Newcategory");
    }
}
