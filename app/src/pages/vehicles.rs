//! Écran « Véhicules » : liste triable, filtres, fiche de la machine (réservoirs, moteur, état, valeur).
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, fmt_int};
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
    v.map(|x| format!("{} %", fmt_dec(lang, x, dec))).unwrap_or_else(|| "—".into())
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

/// Catégories du magasin : (clé du jeu, français, anglais). Le jeu les affiche déjà traduites, mais l'export ne fournit que la clé.
const CATEGORIES: &[(&str, &str, &str)] = &[
    ("TRACTORSS", "Tracteurs S", "Tractors S"),
    ("TRACTORSM", "Tracteurs M", "Tractors M"),
    ("TRACTORSL", "Tracteurs L", "Tractors L"),
    ("TRUCKS", "Camions", "Trucks"),
    ("CARS", "Voitures", "Cars"),
    ("HARVESTERS", "Moissonneuses-batteuses", "Combines"),
    ("CUTTERS", "Coupes", "Headers"),
    ("CUTTERTRAILERS", "Remorques de coupe", "Header trailers"),
    ("CORNHEADERS", "Cueilleurs à maïs", "Corn headers"),
    ("FORAGEHARVESTERS", "Ensileuses", "Forage harvesters"),
    ("FORAGEHARVESTERCUTTERS", "Becs d'ensileuse", "Forage harvester headers"),
    ("FORAGEHARVESTERCUTTERTRAILERS", "Remorques de becs d'ensileuse", "Forage header trailers"),
    ("FORAGEMIXERS", "Désileuses-mélangeuses", "Mixer wagons"),
    ("TELELOADERVEHICLES", "Chargeurs télescopiques", "Telehandlers"),
    ("TELELOADERTOOLS", "Outils de chargeur télescopique", "Telehandler tools"),
    ("WHEELLOADERVEHICLES", "Chargeuses sur pneus", "Wheel loaders"),
    ("WHEELLOADERTOOLS", "Outils de chargeuse", "Wheel loader tools"),
    ("FRONTLOADERS", "Chargeurs frontaux", "Front loaders"),
    ("FRONTLOADERTOOLS", "Outils de chargeur frontal", "Front loader tools"),
    ("SKIDSTEERVEHICLES", "Chargeuses compactes", "Skid steers"),
    ("SKIDSTEERTOOLS", "Outils de chargeuse compacte", "Skid steer tools"),
    ("FORKLIFTS", "Chariots élévateurs", "Forklifts"),
    ("TRAILERS", "Remorques", "Trailers"),
    ("LOADERWAGONS", "Autochargeuses", "Loader wagons"),
    ("AUGERWAGONS", "Bennes à vis", "Auger wagons"),
    ("ANIMALTRANSPORT", "Transport d'animaux", "Livestock trailers"),
    ("SLURRYTANKS", "Tonnes à lisier", "Slurry tankers"),
    ("SLURRYTOOLS", "Outils à lisier", "Slurry tools"),
    ("MANURESPREADERS", "Épandeurs à fumier", "Manure spreaders"),
    ("SPRAYERS", "Pulvérisateurs", "Sprayers"),
    ("FERTILIZERSPREADERS", "Épandeurs d'engrais", "Fertiliser spreaders"),
    ("SEEDERS", "Semoirs", "Seeders"),
    ("PLANTERS", "Planteuses", "Planters"),
    ("SEEDTANKS", "Trémies de semis", "Seed tanks"),
    ("PLOWS", "Charrues", "Plows"),
    ("CULTIVATORS", "Cultivateurs", "Cultivators"),
    ("DISCHARROWS", "Déchaumeurs à disques", "Disc harrows"),
    ("POWERHARROWS", "Herses rotatives", "Power harrows"),
    ("SUBSOILERS", "Sous-soleuses", "Subsoilers"),
    ("ROLLERS", "Rouleaux", "Rollers"),
    ("WEEDERS", "Herses étrilles", "Weeders"),
    ("STONEPICKERS", "Ramasse-pierres", "Stone pickers"),
    ("MULCHERS", "Broyeurs", "Mulchers"),
    ("MOWERS", "Faucheuses", "Mowers"),
    ("TEDDERS", "Faneuses", "Tedders"),
    ("WINDROWERS", "Andaineurs", "Windrowers"),
    ("BALERSSQUARE", "Presses à balles carrées", "Square balers"),
    ("BALERSROUND", "Presses à balles rondes", "Round balers"),
    ("BALEWRAPPERS", "Enrubanneuses", "Bale wrappers"),
    ("BALELOADERS", "Chargeurs de balles", "Bale loaders"),
    ("BALINGMISC", "Équipement de pressage", "Baling equipment"),
    ("STRAWBLOWERS", "Pailleuses", "Straw blowers"),
    ("GRAPEHARVESTERS", "Machines à vendanger", "Grape harvesters"),
    ("GRAPETRAILERS", "Remorques à raisin", "Grape trailers"),
    ("GRAPETOOLS", "Outils de vigne", "Vineyard tools"),
    ("BEETHARVESTERS", "Arracheuses de betteraves", "Beet harvesters"),
    ("POTATOHARVESTERS", "Arracheuses de pommes de terre", "Potato harvesters"),
    ("VEGETABLEHARVESTERS", "Récolteuses de légumes", "Vegetable harvesters"),
    ("BARRELS", "Tonneaux", "Barrels"),
    ("WEIGHTS", "Masses", "Weights"),
    ("HANDTOOLSMISC", "Petit matériel", "Hand tools"),
    ("MISC", "Divers", "Miscellaneous"),
];

pub fn category_label(lang: Lang, key: &str) -> String {
    if let Some((_, fr, en)) = CATEGORIES.iter().find(|(k, _, _)| *k == key) {
        return (if lang == Lang::Fr { *fr } else { *en }).to_string();
    }
    let mut c = key.to_lowercase().replace('_', " ");
    if let Some(first) = c.get(0..1) {
        c = first.to_uppercase() + &c[1..];
    }
    c
}

fn state_tag(ui: &mut egui::Ui, lang: Lang, st: St) {
    let fr = lang == Lang::Fr;
    match st {
        St::Driven => tag(ui, if fr { "Conduit" } else { "Driven" }, pal().green),
        St::Ai => tag(ui, if fr { "Ouvrier IA" } else { "AI worker" }, pal().blue),
        St::Engine => tag(ui, if fr { "Moteur allumé" } else { "Engine on" }, pal().accent),
        St::Contract => tag(ui, if fr { "Prêt contrat" } else { "Contract" }, pal().accent),
        St::Stopped => tag(ui, if fr { "Arrêté" } else { "Stopped" }, pal().muted),
        St::Workshop => tag(ui, if fr { "Atelier" } else { "Workshop" }, pal().blue),
        St::Broken => tag(ui, if fr { "En panne" } else { "Broken down" }, pal().red),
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
    let fr = lang == Lang::Fr;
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
        ui.label(muted(format!("{} {} · {} {} · {} {}", all.len(), if fr { "véhicules" } else { "vehicles" }, n_motor, if fr { "motorisés" } else { "motorised" }, n_service, if fr { "en service" } else { "in use" })));
        ui.label(muted(format!("· {} {} €", if fr { "valeur de revente" } else { "resale value" }, fmt_int(lang, value_total))));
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
                    chip(ui, Filter::All, if fr { "Tous" } else { "All" });
                    chip(ui, Filter::Tractors, if fr { "Tracteurs" } else { "Tractors" });
                    chip(ui, Filter::Tools, if fr { "Outils" } else { "Tools" });
                    chip(ui, Filter::Ai, if fr { "Ouvrier IA" } else { "AI worker" });
                    chip(ui, Filter::Repair, if fr { "À réparer" } else { "To repair" });
                    chip(ui, Filter::FuelLow, if fr { "Carburant bas" } else { "Low fuel" });
                    chip(ui, Filter::Wash, if fr { "À laver" } else { "To wash" });
                    chip(ui, Filter::Repaint, if fr { "À repeindre" } else { "To repaint" });
                    ui.separator();
                    crate::theme::checkbox(ui, &mut st.extra, if fr { "Peinture et saleté" } else { "Paint and dirt" });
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
                    (Col::Name, if fr { "Véhicule" } else { "Vehicle" }, 3.0),
                    (Col::Fuel, if fr { "Carburant" } else { "Fuel" }, 1.5),
                    (Col::Condition, if fr { "État" } else { "Condition" }, 0.9),
                ];
                if st.extra {
                    cols.push((Col::Paint, if fr { "Peinture" } else { "Paint" }, 1.0));
                    cols.push((Col::Dirt, if fr { "Saleté" } else { "Dirt" }, 0.9));
                }
                cols.push((Col::Hours, if fr { "Heures" } else { "Hours" }, 1.0));
                cols.push((Col::Value, if fr { "Valeur" } else { "Value" }, 1.3));
                cols.push((Col::State, if fr { "Statut" } else { "Status" }, 1.5));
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
                    ui.label(muted(if pages > 1 { format!("{}–{} {} {}", st.page * per_page + 1, ((st.page + 1) * per_page).min(shown.len()), if fr { "sur" } else { "of" }, shown.len()) } else { format!("{} {}", shown.len(), if fr { "véhicules" } else { "vehicles" }) }));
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
                    ui.label(muted(if fr { "Aucun véhicule." } else { "No vehicle." }));
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s(v, "fullName")).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| state_tag(ui, lang, state(v)));
                });
                let attached: Vec<&str> = arr(v, "attached").iter().filter_map(|a| a.as_str()).filter_map(|id| all.iter().find(|o| s(o, "id") == id).map(|o| s(o, "name"))).collect();
                ui.label(muted(format!("{} · {} · {} {} {}{}", s(v, "brand"), category_label(lang, s(v, "category")), if fr { "âge" } else { "age" }, f(v, "age") as i64, if fr { "mois" } else { "months" }, if attached.is_empty() { String::new() } else { format!(" · {}", attached.join(", ")) })));
                ui.add_space(6.0);

                let fuels = arr(v, "fuels");
                if !fuels.is_empty() {
                    ui.label(RichText::new(if fr { "RÉSERVOIRS" } else { "TANKS" }).size(10.0).color(pal().faint).strong());
                    for fu in fuels {
                        let (label, col) = match s(fu, "type") {
                            "DIESEL" => (if fr { "Diesel" } else { "Diesel" }, pal().green),
                            "DEF" => ("AdBlue", pal().blue),
                            "ELECTRICCHARGE" => (if fr { "Batterie" } else { "Battery" }, pal().green),
                            "METHANE" => (if fr { "Méthane" } else { "Methane" }, pal().green),
                            _ => continue,
                        };
                        let (lvl, cap) = (f(fu, "level"), f(fu, "capacity"));
                        meter(ui, label, format!("{} / {} {}", fmt_dec(lang, lvl, 0), fmt_dec(lang, cap, 0), if s(fu, "type") == "ELECTRICCHARGE" { "kWh" } else { "L" }), (lvl / cap.max(1.0)) as f32, col);
                    }
                }
                if let Some(m) = v.get("motor").filter(|_| b(v, "motorized")) {
                    ui.label(RichText::new(if fr { "MOTEUR" } else { "ENGINE" }).size(10.0).color(pal().faint).strong());
                    let avg = hist.fuel_avg.get(s(v, "id")).filter(|(_, n)| *n >= 3).map(|(sum, n)| sum / *n as f64);
                    kv(ui, if fr { "Conso. moyenne" } else { "Avg. consumption" }, avg.map(|a| format!("{} L/h", fmt_dec(lang, a, 1))).unwrap_or_else(|| if fr { "mesure en cours".to_string() } else { "measuring".to_string() }), if avg.is_some() { pal().text } else { pal().muted });
                    kv(ui, if fr { "Puissance · couple" } else { "Power · torque" }, format!("{} kW · {} Nm", fmt_dec(lang, f(m, "powerKw"), 0), fmt_int(lang, f(m, "torqueNm"))), pal().text);
                }
                ui.label(RichText::new(if fr { "ÉTAT" } else { "CONDITION" }).size(10.0).color(pal().faint).strong());
                let ads_on = ads(v).is_some();
                meter(ui, if ads_on { if fr { "État (ADS)" } else { "Condition (ADS)" } } else if fr { "État" } else { "Condition" }, pct_text(lang, condition_known(v), 0), (condition_known(v).unwrap_or(0.0) / 100.0) as f32, if condition_low(v) { pal().orange } else { pal().green });
                if !ads_on {
                    meter(ui, if fr { "Dégâts" } else { "Damage" }, pct_text(lang, known(v, "damage"), 1), (f(v, "damage") / 100.0) as f32, if f(v, "damage") >= REPAIR_FROM { pal().orange } else { pal().green });
                }
                meter(ui, if fr { "Peinture (usure visuelle)" } else { "Paint (visual wear)" }, pct_text(lang, known(v, "wear"), 0), (f(v, "wear") / 100.0) as f32, if f(v, "wear") >= PAINT_FROM { pal().orange } else { pal().muted });
                meter(ui, if fr { "Saleté" } else { "Dirt" }, pct_text(lang, known(v, "dirt"), 0), (f(v, "dirt") / 100.0) as f32, pal().orange);
                let bds = breakdowns(v);
                if ads_on {
                    ui.label(RichText::new(if fr { "PANNES (ADS)" } else { "BREAKDOWNS (ADS)" }).size(10.0).color(pal().faint).strong());
                    if bds.is_empty() {
                        ui.label(muted(if fr { "Aucune panne connue." } else { "No known breakdown." }));
                    }
                    for (name, level) in &bds {
                        kv(ui, name, level.map(|l| if l <= 1.0 { format!("{:.0} %", l * 100.0) } else { format!("{} {}", if fr { "stade" } else { "stage" }, l as i64) }).unwrap_or_default(), pal().orange);
                    }
                }

                ui.label(RichText::new(if fr { "VALEUR" } else { "VALUE" }).size(10.0).color(pal().faint).strong());
                let (price, new_price) = (f(v, "price"), f(v, "newPrice"));
                kv(ui, if fr { "Prix d'achat (options incluses)" } else { "Purchase price (options included)" }, format!("{} €", fmt_int(lang, price)), pal().text);
                if price - new_price > 1.0 {
                    kv(ui, if fr { "dont options choisies" } else { "of which options" }, format!("+{} €", fmt_int(lang, price - new_price)), pal().muted);
                }
                kv(ui, if fr { "Prix catalogue de base" } else { "Base catalogue price" }, format!("{} €", fmt_int(lang, new_price)), pal().text);
                kv(ui, if fr { "Valeur de revente" } else { "Resale value" }, format!("{} €", fmt_int(lang, f(v, "sellValue"))), pal().accent);
                kv(ui, if fr { "Réparation" } else { "Repair" }, format!("{} €", fmt_int(lang, f(v, "repairCost"))), if f(v, "repairCost") > 0.0 { pal().orange } else { pal().text });
                kv(ui, if fr { "Heures moteur" } else { "Engine hours" }, format!("{} h", fmt_dec(lang, f(v, "hours"), 1)), pal().muted);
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
