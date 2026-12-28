//! Écran « Véhicules » : liste triable, filtres, fiche de la machine (réservoirs, moteur, état, valeur).
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf};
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

/// Part (0..1) du réservoir de diesel, None si la machine n'en a pas.
pub fn diesel_frac(v: &Value) -> Option<f64> {
    arr(v, "fuels").iter().find(|fu| s(fu, "type") == "DIESEL").map(|fu| f(fu, "level") / f(fu, "capacity").max(1.0))
}

fn is_tractor(v: &Value) -> bool {
    s(v, "category").starts_with("TRACTORS")
}

fn matches(v: &Value, f: Filter) -> bool {
    match f {
        Filter::All => true,
        Filter::Tractors => is_tractor(v),
        Filter::Tools => !b(v, "motorized"),
        Filter::Ai => b(v, "ai"),
        Filter::Repair => needs_repair(v),
        Filter::Wash => f_(v, "dirt") >= DIRT_FROM,
        Filter::Repaint => f_(v, "wear") >= PAINT_FROM,
        Filter::FuelLow => diesel_frac(v).map(|x| x * 100.0 < FUEL_LOW).unwrap_or(false),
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

fn state_tag(ui: &mut egui::Ui, lang: Lang, st: St) {
    match st {
        St::Driven => tag(ui, tr(lang, "vehicles.state.driven"), pal().green),
        St::Ai => tag(ui, tr(lang, "vehicles.state.ai"), pal().blue),
        St::Engine => tag(ui, tr(lang, "vehicles.state.engine"), pal().accent),
        St::Contract => tag(ui, tr(lang, "vehicles.state.contract"), pal().accent),
        St::Stopped => tag(ui, tr(lang, "vehicles.state.stopped"), pal().muted),
        St::Workshop => tag(ui, tr(lang, "vehicles.state.workshop"), pal().blue),
        St::Broken => tag(ui, tr(lang, "vehicles.state.broken"), pal().red),
    }
}

fn sort_cmp(a: &Value, b: &Value, col: Col) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    match col {
        Col::Name => s(a, "fullName").to_lowercase().cmp(&s(b, "fullName").to_lowercase()),
        Col::Fuel => diesel_frac(a).unwrap_or(-1.0).partial_cmp(&diesel_frac(b).unwrap_or(-1.0)).unwrap_or(Equal),
        Col::Condition => condition(a).partial_cmp(&condition(b)).unwrap_or(Equal),
        Col::Paint => f(a, "wear").partial_cmp(&f(b, "wear")).unwrap_or(Equal),
        Col::Dirt => f(a, "dirt").partial_cmp(&f(b, "dirt")).unwrap_or(Equal),
        Col::Hours => f(a, "hours").partial_cmp(&f(b, "hours")).unwrap_or(Equal),
        Col::Value => f(a, "sellValue").partial_cmp(&f(b, "sellValue")).unwrap_or(Equal),
        Col::State => state(a).cmp(&state(b)),
    }
}

fn kv(ui: &mut egui::Ui, k: &str, v: impl Into<String>, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(muted(k));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v.into()).size(12.0).strong().color(color)));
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
    let all: Vec<&Value> = list(snap.data("vehicles")).iter().collect();
    let n_motor = all.iter().filter(|v| b(v, "motorized")).count();
    let n_service = all.iter().filter(|v| matches!(state(v), St::Driven | St::Ai | St::Engine)).count();
    let counts = |fl: Filter| all.iter().filter(|v| matches(v, fl)).count();
    let value_total: f64 = all.iter().map(|v| f(v, "sellValue")).sum();
    let upkeep: f64 = f(snap.data("placeables"), "totalDailyUpkeep");

    ui.horizontal(|ui| {
        ui.label(muted(trf(lang, "vehicles.summary", &[("total", &all.len()), ("motorised", &n_motor), ("in_use", &n_service)])));
        ui.label(muted(trf(lang, "vehicles.summary_value", &[("value", &fmt_int(lang, value_total))])));
    });
    let _ = upkeep;
    ui.add_space(10.0);

    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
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
                    chip(ui, Filter::Tractors, tr(lang, "vehicles.filter.tractors"));
                    chip(ui, Filter::Tools, tr(lang, "vehicles.filter.tools"));
                    chip(ui, Filter::Ai, tr(lang, "vehicles.filter.ai"));
                    chip(ui, Filter::Repair, tr(lang, "vehicles.filter.repair"));
                    chip(ui, Filter::FuelLow, tr(lang, "vehicles.filter.fuel_low"));
                    chip(ui, Filter::Wash, tr(lang, "vehicles.filter.wash"));
                    chip(ui, Filter::Repaint, tr(lang, "vehicles.filter.repaint"));
                    ui.separator();
                    crate::theme::checkbox(ui, &mut st.extra, tr(lang, "vehicles.filter.extra_columns"));
                });
                ui.add_space(8.0);

                let mut shown: Vec<&Value> = all.iter().copied().filter(|v| matches(v, st.filter)).collect();
                shown.sort_by(|a, b2| {
                    let o = sort_cmp(a, b2, st.sort);
                    if st.asc { o } else { o.reverse() }
                });
                let fit = rows_that_fit(ui, ROW_H + ui.spacing().item_spacing.y, 96.0);
                let per_page = if shown.len() <= fit { shown.len().max(1) } else { fit };
                let pages = shown.len().div_ceil(per_page).max(1);
                if reveal {
                    if let Some(ix) = st.selected.as_deref().and_then(|id| shown.iter().position(|v| s(v, "id") == id)) {
                        st.page = ix / per_page;
                    }
                }
                st.page = st.page.min(pages - 1);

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
                cols.push((Col::Value, tr(lang, "vehicles.col.value"), 1.3));
                cols.push((Col::State, tr(lang, "vehicles.col.status"), 1.5));
                let widths = col_widths(ui.available_width(), &cols.iter().map(|c| c.2).collect::<Vec<_>>());
                table_header(ui, &widths, |i, ui| {
                    let (col, name, _) = cols[i];
                    let state = if st.sort == col { Some(st.asc) } else { None };
                    if sort_header(ui, name, state) {
                        if st.sort == col {
                            st.asc = !st.asc;
                        } else {
                            st.sort = col;
                            st.asc = matches!(col, Col::Name);
                        }
                    }
                });
                for v in shown.iter().skip(st.page * per_page).take(per_page) {
                    let id = s(v, "id");
                    let sel = st.selected.as_deref() == Some(id);
                    let resp = table_row(ui, &widths, ROW_H, sel, |i, ui| match cols[i].0 {
                        Col::Name => cell_text(ui, RichText::new(s(v, "fullName")).size(12.5).strong()),
                        Col::Fuel => match diesel_frac(v) {
                            Some(fr_) => {
                                bar(ui, fr_ as f32, if fr_ * 100.0 < FUEL_LOW { pal().orange } else { pal().green }, 70.0);
                            }
                            None => {
                                ui.label(muted("—"));
                            }
                        },
                        Col::Condition => cell_text(ui, RichText::new(pct_text(lang, condition_known(v), 0)).size(12.0).color(if condition_low(v) { pal().orange } else { pal().text })),
                        Col::Paint => cell_text(ui, RichText::new(pct_text(lang, known(v, "wear"), 0)).size(12.0).color(if f(v, "wear") >= PAINT_FROM { pal().orange } else { pal().text })),
                        Col::Dirt => cell_text(ui, RichText::new(pct_text(lang, known(v, "dirt"), 0)).size(12.0).color(if f(v, "dirt") >= DIRT_FROM { pal().orange } else { pal().text })),
                        Col::Hours => cell_text(ui, RichText::new(format!("{} h", fmt_dec(lang, f(v, "hours"), 1))).size(12.0)),
                        Col::Value => cell_text(ui, RichText::new(format!("{} €", fmt_int(lang, f(v, "sellValue")))).size(12.0).strong()),
                        Col::State => state_tag(ui, lang, state(v)),
                    });
                    if resp.clicked() {
                        st.selected = Some(id.to_string());
                    }
                }
                pin_footer(ui, 36.0);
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
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s(v, "fullName")).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| state_tag(ui, lang, state(v)));
                });
                let attached: Vec<&str> = arr(v, "attached").iter().filter_map(|a| a.as_str()).filter_map(|id| all.iter().find(|o| s(o, "id") == id).map(|o| s(o, "name"))).collect();
                ui.label(muted(trf(lang, "vehicles.sheet.subtitle", &[("brand", &s(v, "brand")), ("category", &category_label(lang, s(v, "category"))), ("age", &(f(v, "age") as i64)), ("attached", &if attached.is_empty() { String::new() } else { format!(" · {}", attached.join(", ")) })])));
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
                        meter(ui, label, format!("{} / {} {}", fmt_dec(lang, lvl, 0), fmt_dec(lang, cap, 0), if s(fu, "type") == "ELECTRICCHARGE" { "kWh" } else { "L" }), (lvl / cap.max(1.0)) as f32, col);
                    }
                }
                if let Some(m) = v.get("motor").filter(|_| b(v, "motorized")) {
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
                    if bds.is_empty() {
                        ui.label(muted(tr(lang, "vehicles.sheet.no_breakdown")));
                    }
                    for (name, level) in &bds {
                        kv(ui, name, level.map(|l| if l <= 1.0 { format!("{:.0}{pc}", l * 100.0, pc = percent(lang)) } else { trf(lang, "vehicles.sheet.stage", &[("n", &(l as i64))]) }).unwrap_or_default(), pal().orange);
                    }
                }

                ui.label(RichText::new(tr(lang, "vehicles.section.value")).size(10.0).color(pal().faint).strong());
                let (price, new_price) = (f(v, "price"), f(v, "newPrice"));
                kv(ui, tr(lang, "vehicles.sheet.purchase_price"), format!("{} €", fmt_int(lang, price)), pal().text);
                if price - new_price > 1.0 {
                    kv(ui, tr(lang, "vehicles.sheet.options"), format!("+{} €", fmt_int(lang, price - new_price)), pal().muted);
                }
                kv(ui, tr(lang, "vehicles.sheet.base_price"), format!("{} €", fmt_int(lang, new_price)), pal().text);
                kv(ui, tr(lang, "vehicles.sheet.resale_value"), format!("{} €", fmt_int(lang, f(v, "sellValue"))), pal().accent);
                kv(ui, tr(lang, "vehicles.sheet.repair_cost"), format!("{} €", fmt_int(lang, f(v, "repairCost"))), if f(v, "repairCost") > 0.0 { pal().orange } else { pal().text });
                kv(ui, tr(lang, "vehicles.sheet.engine_hours"), format!("{} h", fmt_dec(lang, f(v, "hours"), 1)), pal().muted);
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
