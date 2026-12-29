//! Écran « Animaux » : un bâtiment par ligne (animaux, santé, productivité, nourriture, paille), fiche du bâtiment.
use crate::data::*;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf, trn};
use crate::history::HistoryView;
use crate::layout::{self, column, kv};
use crate::settings::{Lang, Settings};
use crate::theme::*;
use crate::units::Units;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

const ROW_H: f32 = 44.0;

#[derive(Default)]
pub struct AnimalsAction {
    /// (identifiant du bâtiment, ne plus surveiller)
    pub mute: Option<(String, bool)>,
}

pub fn is_muted(hist: &HistoryView, id: &str) -> bool {
    hist.ignored.iter().any(|i| i.strip_prefix("husb:") == Some(id))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Name,
    Animals,
    Health,
    Productivity,
    Food,
    Straw,
    Water,
}

pub struct AnimalsState {
    pub sort: Col,
    pub asc: bool,
    /// type d'animal filtré (COW, SHEEP...), None = tous
    pub filter: Option<String>,
    pub selected: Option<String>,
}

impl Default for AnimalsState {
    fn default() -> Self {
        Self { sort: Col::Name, asc: true, filter: None, selected: None }
    }
}

pub fn type_label(lang: Lang, ty: &str, plural: bool) -> &'static str {
    let key = match (ty, plural) {
        ("COW", true) => "animals.type.cow",
        ("COW", false) => "animals.type.cow_single",
        ("SHEEP", true) => "animals.type.sheep",
        ("SHEEP", false) => "animals.type.sheep_single",
        ("PIG", true) => "animals.type.pig",
        ("PIG", false) => "animals.type.pig_single",
        ("HORSE", true) => "animals.type.horse",
        ("HORSE", false) => "animals.type.horse_single",
        ("CHICKEN", _) => "animals.type.chicken",
        ("ALPACA", _) => "animals.type.alpaca",
        ("GOAT", _) => "animals.type.goat",
        ("WATERBUFFALO", _) | ("WATER_BUFFALO", _) => "animals.type.buffalo",
        // depuis une sauvegarde : ni fiche, ni animal pour le dire
        ("UNKNOWN", _) => "animals.type.unknown",
        _ => return "?",
    };
    tr(lang, key)
}

/// Espèces présentes dans un bâtiment. Le jeu range les chèvres dans le type « SHEEP » (une bergerie accueille les deux) : pour ce type
/// on lit la race de chaque groupe (`GOAT` = chèvre, le reste = mouton). Chèvres avant moutons ; autre type : l'espèce du bâtiment.
pub fn species<'a>(h: &'a Value) -> Vec<&'a str> {
    let ty = s(h, "animalType");
    if ty != "SHEEP" {
        return vec![ty];
    }
    let clusters = arr(h, "clusters");
    let goats = clusters.iter().any(|c| s(c, "subType").starts_with("GOAT"));
    let sheep = clusters.is_empty() || clusters.iter().any(|c| !s(c, "subType").starts_with("GOAT"));
    let mut out = Vec::new();
    if goats {
        out.push("GOAT");
    }
    if sheep {
        out.push("SHEEP");
    }
    out
}

/// « Moutons », « Chèvres » ou « Chèvres · Moutons » (les deux dans le même enclos).
pub fn building_label(lang: Lang, h: &Value) -> String {
    species(h).iter().map(|t| type_label(lang, t, true)).collect::<Vec<_>>().join(" · ")
}

/// Races et robes : (clé du jeu, clé de traduction). Le jeu fournit ces noms en anglais seulement, on les traduit ici.
const BREEDS: &[(&str, &str)] = &[
    ("COW_HOLSTEIN", "animals.breed.cow_holstein"),
    ("COW_ANGUS", "animals.breed.cow_angus"),
    ("COW_LIMOUSIN", "animals.breed.cow_limousin"),
    ("COW_SWISS_BROWN", "animals.breed.cow_swiss_brown"),
    ("COW_BROWN_SWISS", "animals.breed.cow_brown_swiss"),
    ("COW_CHAROLAISE", "animals.breed.cow_charolaise"),
    ("COW_MONTBELIARDE", "animals.breed.cow_montbeliarde"),
    ("COW_HEREFORD", "animals.breed.cow_hereford"),
    ("COW_WATERBUFFALO", "animals.breed.cow_waterbuffalo"),
    ("WATERBUFFALO_BULL", "animals.breed.waterbuffalo_bull"),
    ("PIG_LANDRACE", "animals.breed.pig_landrace"),
    ("PIG_BLACK_PIED", "animals.breed.pig_black_pied"),
    ("PIG_PIETRAIN", "animals.breed.pig_pietrain"),
    ("HORSE_GRAY", "animals.breed.horse_gray"),
    ("HORSE_GREY", "animals.breed.horse_grey"),
    ("HORSE_BAY", "animals.breed.horse_bay"),
    ("HORSE_BLACK", "animals.breed.horse_black"),
    ("HORSE_CHESTNUT", "animals.breed.horse_chestnut"),
    ("HORSE_DUN", "animals.breed.horse_dun"),
    ("HORSE_PALOMINO", "animals.breed.horse_palomino"),
    ("HORSE_SEAL_BROWN", "animals.breed.horse_seal_brown"),
    ("HORSE_PINTO", "animals.breed.horse_pinto"),
    ("HORSE_BUCKSKIN", "animals.breed.horse_buckskin"),
    ("HORSE_ROAN", "animals.breed.horse_roan"),
    ("GOAT", "animals.breed.goat"),
    ("SHEEP_BLACK_WELSH", "animals.breed.sheep_black_welsh"),
    ("SHEEP_LANDRACE", "animals.breed.sheep_landrace"),
    ("SHEEP_SWISS_MOUNTAIN", "animals.breed.sheep_swiss_mountain"),
    ("CHICKEN_BROWN", "animals.breed.chicken_brown"),
    ("CHICKEN_WHITE", "animals.breed.chicken_white"),
    ("CHICKEN_ROOSTER", "animals.breed.chicken_rooster"),
    ("ALPACA", "animals.breed.alpaca"),
];

/// « COW_MONTBELIARDE » -> « Montbéliarde » (traduit si connu, sinon le nom du jeu mis en forme)
pub fn subtype_label(lang: Lang, sub: &str) -> String {
    if let Some((_, text)) = BREEDS.iter().find(|(k, _)| *k == sub) {
        return tr(lang, text).to_string();
    }
    let name = sub.split_once('_').map(|(_, r)| r).unwrap_or(sub).replace('_', " ").to_lowercase();
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub fn food_pct(h: &Value) -> Option<f64> {
    let cap = f(h, "foodCapacity");
    if cap > 0.0 {
        Some(f(h, "foodTotal") / cap * 100.0)
    } else {
        None
    }
}

/// Niveau (en %) d'un stock du bâtiment exporté sous la forme `{level, capacity}` ; `None` s'il n'existe pas.
fn stock_pct(h: &Value, key: &str) -> Option<f64> {
    let st = h.get(key)?;
    let cap = f(st, "capacity");
    if cap > 0.0 {
        Some(f(st, "level") / cap * 100.0)
    } else {
        None
    }
}

pub fn straw_pct(h: &Value) -> Option<f64> {
    stock_pct(h, "straw")
}

/// Eau d'une cuve à remplir à la main ; `None` quand le bâtiment a un abreuvoir automatique (le mod n'exporte alors rien).
pub fn water_pct(h: &Value) -> Option<f64> {
    stock_pct(h, "water")
}

/// Santé d'un bâtiment, pondérée par le nombre d'animaux de chaque groupe. La moyenne du mod (non pondérée avec un ancien mod) ne
/// sert que si les groupes exportés ne couvrent pas tous les animaux (liste coupée à 40, santé inconnue).
pub fn health(h: &Value) -> Option<f64> {
    let known: Vec<(f64, f64)> = arr(h, "clusters").iter().filter_map(|c| Some((f(c, "animals"), c.get("health")?.as_f64()?))).collect();
    let n: f64 = known.iter().map(|c| c.0).sum();
    if n > 0.0 && n == f(h, "animals") {
        return Some(known.iter().map(|c| c.0 * c.1).sum::<f64>() / n);
    }
    h.get("health").and_then(Value::as_f64)
}

/// Santé moyenne des animaux de ces bâtiments (ceux dont la santé est connue) ; `None` s'il n'y en a pas.
fn average_health(buildings: &[&Value]) -> Option<f64> {
    let known: Vec<(f64, f64)> = buildings.iter().filter_map(|h| Some((f(h, "animals"), health(h)?))).collect();
    let n: f64 = known.iter().map(|x| x.0).sum();
    (n > 0.0).then(|| known.iter().map(|x| x.0 * x.1).sum::<f64>() / n)
}

fn pct_cell(ui: &mut egui::Ui, lang: Lang, v: Option<f64>, low: f64) {
    match v {
        Some(p) => {
            ui.label(RichText::new(format!("{:.0}{pc}", p, pc = percent(lang))).size(12.0).color(if p < low { pal().orange } else { pal().text }));
        }
        None => {
            ui.label(muted("—"));
        }
    }
}

fn sort_cmp(a: &Value, b: &Value, col: Col) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    let key = |v: &Value| -> f64 {
        match col {
            Col::Animals => f(v, "animals"),
            Col::Health => health(v).unwrap_or(-1.0),
            Col::Productivity => v.get("productivity").and_then(Value::as_f64).unwrap_or(-1.0),
            Col::Food => food_pct(v).unwrap_or(-1.0),
            Col::Straw => straw_pct(v).unwrap_or(-1.0),
            Col::Water => water_pct(v).unwrap_or(-1.0),
            Col::Name => 0.0,
        }
    };
    if col == Col::Name {
        s(a, "name").to_lowercase().cmp(&s(b, "name").to_lowercase())
    } else {
        key(a).partial_cmp(&key(b)).unwrap_or(Equal)
    }
}

fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.5), pal().text).size().x
}

/// Libellé à gauche et valeur à droite, l'un sous l'autre quand la colonne est trop étroite pour les deux.
fn pair(ui: &mut egui::Ui, k: RichText, v: RichText) {
    if text_width(ui, k.text()) + text_width(ui, v.text()) + 12.0 <= ui.available_width() {
        ui.horizontal(|ui| {
            ui.label(k);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(v));
        });
    } else {
        ui.add(egui::Label::new(k).wrap());
        ui.add(egui::Label::new(v).wrap());
    }
}

fn kv_wrapping(ui: &mut egui::Ui, k: &str, v: String, color: Color32) {
    pair(ui, muted(k), RichText::new(v).size(12.0).strong().color(color));
}

/// Barre suivie d'un texte qui doit rester lisible : la barre se réduit, puis disparaît quand la cellule est étroite.
fn bar_text(ui: &mut egui::Ui, frac: f32, bar_color: Color32, widest: f32, text: RichText) {
    let room = (ui.available_width() - text_width(ui, text.text()) - ui.spacing().item_spacing.x).min(widest);
    if room >= 14.0 {
        bar(ui, frac, bar_color, room);
    }
    ui.label(text);
}

fn known(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

/// Ce que la sauvegarde ne permet pas de savoir, et pourquoi : (texte, le joueur peut y remédier).
fn missing(lang: Lang, all: &[&Value]) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for (code, key, fixable) in [("no_game", "source.barns_no_game", true), ("no_mod", "source.barns_no_mod", true), ("unreadable", "source.barns_unreadable", false), ("dlc", "source.barns_dlc", false)] {
        let these: Vec<&&Value> = all.iter().filter(|h| s(h, "sheet") == code).collect();
        if !these.is_empty() {
            let names: std::collections::BTreeSet<&str> = these.iter().map(|h| s(h, "source")).filter(|n| !n.is_empty()).collect();
            let more = if names.len() > 3 { format!(" +{}", names.len() - 3) } else { String::new() };
            let mods = names.into_iter().take(3).collect::<Vec<_>>().join(", ") + &more;
            out.push((trn(lang, key, these.len() as i64, &[("n", &these.len()), ("mods", &mods)]), fixable));
        }
    }
    let rules = all.iter().map(|h| s(h, "rules")).find(|r| !r.is_empty()).unwrap_or("");
    let fixable = matches!(rules, "no_game" | "no_mod");
    out.extend(match rules {
        "" => None,
        "no_game" => Some("source.rules_no_game"),
        "no_mod" => Some("source.rules_no_mod"),
        "unreadable" => Some("source.rules_unreadable"),
        _ => Some("source.rules_locked"),
    }.map(|key| (tr(lang, key).to_string(), fixable)));
    if all.iter().any(|h| b(h, "scaled")) {
        out.push((tr(lang, "source.rules_scaled").into(), false));
    }
    out
}

/// Un stock d'après une sauvegarde : quantité, contenance si elle est connue, ou « quantité inconnue ».
fn saved_stock(lang: Lang, o: &Value, qty: &dyn Fn(f64) -> String) -> String {
    match (known(o, "level"), known(o, "capacity"), known(o, "atLeast")) {
        (Some(level), Some(room), _) => format!("{} / {}", qty(level), qty(room)),
        (Some(level), None, _) => qty(level),
        (None, _, Some(least)) => trf(lang, "source.at_least", &[("qty", &qty(least))]),
        (None, _, None) => tr(lang, "source.unknown_qty").into(),
    }
}

fn counted(lang: Lang, key: &str, n: usize) -> String {
    trn(lang, key, n as i64, &[("n", &n)])
}

/// « 12 animaux · 1 bâtiment » : chaque nombre a son accord.
fn summary(lang: Lang, animals: f64, buildings: usize) -> String {
    let animals = trn(lang, "animals.count", animals as i64, &[("n", &fmt_int(lang, animals))]);
    trn(lang, "animals.summary", buildings as i64, &[("animals", &animals), ("n", &buildings)])
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut AnimalsState) -> AnimalsAction {
    let mut act = AnimalsAction::default();
    let saved = snap.save.is_some();
    if snap.save.as_ref().is_some_and(|save| save.no_animals) {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(muted(tr(lang, "source.no_animals"))).wrap());
        });
        return act;
    }
    let units = Units::new(snap, settings);
    let all: Vec<&Value> = list(snap.data("husbandries")).iter().collect();
    let with_animals: Vec<&Value> = all.iter().copied().filter(|h| f(h, "animals") > 0.0 && !is_muted(hist, s(h, "id"))).collect();
    let total: f64 = all.iter().map(|h| f(h, "animals")).sum();
    let health_avg = average_health(&with_animals);
    let (health_txt, health_ok) = (health_avg.map(|v| format!("{}{pc}", fmt_dec(lang, v, 0), pc = percent(lang))).unwrap_or("—".into()), health_avg.map(|v| v >= 99.5).unwrap_or(true));
    let min_prod = with_animals.iter().filter_map(|h| h.get("productivity").and_then(Value::as_f64).map(|p| (p, s(h, "name")))).min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let food_min = settings.rules.food_min;
    let critical: Vec<(&str, f64)> = with_animals.iter().filter_map(|h| food_pct(h).filter(|p| *p < food_min).map(|p| (s(h, "name"), p))).collect();

    ui.label(muted(summary(lang, total, all.len())));
    if saved {
        super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Barns, crate::save::Cut::Products]);
        for (text, fixable) in missing(lang, &all) {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(if fixable { pal().orange } else { pal().muted })).wrap());
        }
    }
    // depuis une sauvegarde, sans aucune taille de mangeoire, « 0 bâtiment » serait faux
    let food_known = !saved || with_animals.is_empty() || with_animals.iter().any(|h| food_pct(h).is_some());
    ui.add_space(8.0);
    layout::kpis(ui, 4, |i, ui| match i {
        0 => kpi(ui, tr(lang, "animals.animals"), &fmt_int(lang, total), &counted(lang, "animals.kpi.in_buildings", all.len()), pal().muted, pal().text),
        1 => kpi(ui, tr(lang, "animals.kpi.avg_health"), &health_txt, if health_avg.is_none() { "" } else { tr(lang, if health_ok { "animals.kpi.no_sick" } else { "animals.kpi.watch" }) }, if health_ok { pal().green } else { pal().orange }, pal().text),
        3 if saved => {
            let value = if food_known { counted(lang, "animals.kpi.n_buildings", critical.len()) } else { "—".into() };
            // les noms sont dans le tableau, en couleur : ici les trois premiers
            let mut names = critical.iter().take(3).map(|(n, p)| format!("{} {:.0}{pc}", n, p, pc = percent(lang))).collect::<Vec<_>>().join(" · ");
            if critical.len() > 3 {
                names += &format!(" · +{}", critical.len() - 3);
            }
            kpi_fit(ui, tr(lang, "animals.kpi.critical_food"), &value, &names, pal().red, if critical.is_empty() { pal().text } else { pal().red })
        }
        2 => kpi(ui, tr(lang, "animals.kpi.min_productivity"), &min_prod.map(|(p, _)| format!("{p:.0}{pc}", pc = percent(lang))).unwrap_or("—".into()), &min_prod.map(|(_, n)| n.to_string()).unwrap_or_default(), pal().orange, pal().text),
        _ => kpi(
            ui,
            tr(lang, "animals.kpi.critical_food"),
            &counted(lang, "animals.kpi.n_buildings", critical.len()),
            &critical.iter().map(|(n, p)| format!("{} {:.0}{pc}", n, p, pc = percent(lang))).collect::<Vec<_>>().join(" · "),
            pal().red,
            if critical.is_empty() { pal().text } else { pal().red },
        ),
    });
    ui.add_space(16.0);

    // colonnes que le tableau n'a pas la place de montrer : la fiche les donne
    let mut hidden: Vec<Col> = Vec::new();
    layout::master_detail(ui, |i, ui, _| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if chip(ui, st.filter.is_none(), &format!("{} {}", tr(lang, "animals.filter.all"), all.len())).clicked() {
                        st.filter = None;
                    }
                    let mut types: Vec<&str> = all.iter().flat_map(|h| species(h)).collect();
                    types.sort();
                    types.dedup();
                    for ty in types {
                        let n = all.iter().filter(|h| species(h).contains(&ty)).count();
                        if chip(ui, st.filter.as_deref() == Some(ty), &format!("{} {}", type_label(lang, ty, true), n)).clicked() {
                            st.filter = Some(ty.to_string());
                        }
                    }
                });
                ui.add_space(8.0);
                let mut shown: Vec<&Value> = all.iter().copied().filter(|h| st.filter.as_deref().map(|t| species(h).contains(&t)).unwrap_or(true)).collect();
                shown.sort_by(|a, b| {
                    let o = sort_cmp(a, b, st.sort);
                    if st.asc { o } else { o.reverse() }
                });
                let heads = [
                    (Col::Name, tr(lang, "animals.col.building")),
                    (Col::Animals, tr(lang, "animals.animals")),
                    (Col::Health, tr(lang, "animals.col.health")),
                    (Col::Productivity, tr(lang, "animals.col.productivity")),
                    (Col::Food, tr(lang, "animals.col.food")),
                    (Col::Straw, tr(lang, "animals.straw")),
                    (Col::Water, tr(lang, "animals.col.water")),
                ];
                let ratios: [f32; 7] = if saved { [2.4, 1.9, 1.25, 1.25, 1.2, 1.1, 1.0] } else { [3.0, 2.0, 1.0, 1.1, 1.4, 1.0, 1.0] };
                let pct = layout::widest(ui, [format!("100{}", percent(lang))]);
                let gap = ui.spacing().item_spacing.x;
                let places = layout::widest(ui, all.iter().map(|h| format!("{} / {}", f(h, "animals") as i64, f(h, "maxAnimals") as i64)));
                // contenu de chaque colonne : la barre qui précède un nombre peut se réduire
                let contents = [120.0, places + gap + 16.0, pct, pct, pct + gap + 16.0, pct, pct];
                let ranks = [0, 0, 4, 5, 0, 2, 3];
                let spec: Vec<layout::Column> = (0..7).map(|i| column(ui, heads[i].1, ratios[i], ranks[i], contents[i])).collect();
                let cols = layout::columns(ui, &spec);
                hidden = heads.iter().enumerate().filter(|(i, _)| cols.hides(*i)).map(|(_, h)| h.0).collect();
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let mut clicked = layout::hidden_sorts(ui, lang, &cols, &heads.map(|(col, name)| (name, Some(sorted(col)))));
                table_header(ui, &cols.widths, |k, ui| {
                    let (col, name) = heads[cols.show[k]];
                    if sort_header(ui, name, sorted(col)) {
                        clicked = Some(cols.show[k]);
                    }
                });
                if let Some((col, _)) = clicked.map(|i| heads[i]) {
                    st.asc = if st.sort == col { !st.asc } else { matches!(col, Col::Name) };
                    st.sort = col;
                }
                // la barre se réduit quand la colonne est étroite
                let shrinks = saved || layout::tight(ui);
                for h in &shown {
                    let id = s(h, "id");
                    let sel = st.selected.as_deref() == Some(id);
                    let (n, max) = (f(h, "animals"), f(h, "maxAnimals"));
                    let resp = table_row(ui, &cols.widths, ROW_H, sel, |k, ui| match cols.show[k] {
                        0 => {
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(s(h, "name")).size(12.5).strong().color(if is_muted(hist, id) { pal().muted } else { pal().text })).truncate());
                                if saved {
                                    cell_text(ui, muted(building_label(lang, h)));
                                    return;
                                }
                                let kind = muted(format!("{}{}", building_label(lang, h), if is_muted(hist, id) { tr(lang, "animals.not_monitored") } else { "" }));
                                if layout::tight(ui) {
                                    cell_text(ui, kind);
                                } else {
                                    ui.label(kind);
                                }
                            });
                        }
                        1 if saved && (known(h, "maxAnimals").is_none() || known(h, "animals").is_none()) => {
                            // places inconnues : l'effectif seul
                            ui.label(muted(known(h, "animals").map(|n| fmt_int(lang, n)).unwrap_or("—".into())));
                        }
                        1 if shrinks => {
                            let spaced = format!("{} / {}", n as i64, max as i64);
                            let text = if text_width(ui, &spaced) > ui.available_width() { spaced.replace(' ', "") } else { spaced };
                            bar_text(ui, (n / max.max(1.0)) as f32, pal().accent, 56.0, muted(text));
                        }
                        1 => {
                            bar(ui, (n / max.max(1.0)) as f32, pal().accent, 56.0);
                            ui.label(muted(format!("{} / {}", n as i64, max as i64)));
                        }
                        2 => match health(h) {
                            Some(v) if n > 0.0 => {
                                ui.label(RichText::new(format!("{v:.0}{pc}", pc = percent(lang))).size(12.0));
                            }
                            _ => {
                                ui.label(muted("—"));
                            }
                        },
                        3 => match h.get("productivity").and_then(Value::as_f64) {
                            Some(v) if n > 0.0 => {
                                ui.label(RichText::new(format!("{v:.0}{pc}", pc = percent(lang))).size(12.0));
                            }
                            _ => {
                                ui.label(muted("—"));
                            }
                        },
                        4 => {
                            let p = food_pct(h);
                            if let Some(p) = p.filter(|_| shrinks) {
                                let color = if p < food_min / 2.0 { pal().red } else if p < food_min { pal().orange } else { pal().green };
                                bar_text(ui, (p / 100.0) as f32, color, 44.0, RichText::new(format!("{p:.0}{}", percent(lang))).size(12.0).color(if p < food_min { pal().orange } else { pal().text }));
                                return;
                            }
                            if let Some(p) = p {
                                bar(ui, (p / 100.0) as f32, if p < food_min / 2.0 { pal().red } else if p < food_min { pal().orange } else { pal().green }, 44.0);
                            }
                            pct_cell(ui, lang, p, food_min);
                        }
                        5 => pct_cell(ui, lang, straw_pct(h), settings.rules.straw_min),
                        _ => pct_cell(ui, lang, water_pct(h), settings.rules.water_min),
                    });
                    if resp.clicked() {
                        st.selected = Some(id.to_string());
                        layout::reveal_detail(ui.ctx());
                    }
                }
            });
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let sel = st.selected.as_deref().and_then(|id| all.iter().copied().find(|h| s(h, "id") == id)).or_else(|| with_animals.first().copied());
                let Some(h) = sel else {
                    ui.label(muted(tr(lang, "animals.sheet.no_building")));
                    return;
                };
                if saved {
                    // le nom passe à la ligne au lieu d'élargir la carte ou de glisser sous l'étiquette
                    ui.add(egui::Label::new(RichText::new(s(h, "name")).strong()).wrap());
                    tag(ui, &building_label(lang, h), pal().accent);
                } else {
                    layout::lead(ui, None, RichText::new(s(h, "name")).strong(), |ui| tag(ui, &building_label(lang, h), pal().accent));
                }
                let whole = |v: Option<f64>| v.filter(|_| f(h, "animals") > 0.0).map(|v| format!("{v:.0}{}", percent(lang))).unwrap_or("—".into());
                for (col, key, value) in [
                    (Col::Health, "animals.col.health", whole(health(h))),
                    (Col::Productivity, "animals.col.productivity", whole(known(h, "productivity"))),
                ] {
                    if hidden.contains(&col) {
                        kv(ui, tr(lang, key), value, pal().text);
                    }
                }
                let muted_now = is_muted(hist, s(h, "id"));
                // pas d'alertes d'après une sauvegarde : rien à couper
                if !saved && button(ui, tr(lang, if muted_now { "animals.sheet.monitor" } else { "animals.sheet.mute" })).clicked() {
                    act.mute = Some((format!("husb:{}", s(h, "id")), !muted_now));
                }
                ui.add_space(4.0);
                let clusters = arr(h, "clusters");
                if clusters.is_empty() {
                    ui.label(muted(tr(lang, "animals.sheet.no_animal")));
                } else {
                    ui.label(RichText::new(tr(lang, "animals.section.groups")).size(10.0).color(pal().faint).strong());
                    for c in clusters {
                        egui::Frame::new().fill(pal().panel2).corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let n_c = f(c, "animals") as i64;
                            let title = RichText::new(trn(lang, "animals.group.title", n_c, &[("breed", &subtype_label(lang, s(c, "subType"))), ("n", &n_c)])).size(12.5).strong();
                            if saved {
                                // sans prix connu : la ligne s'arrête au nombre
                                match known(c, "sellPrice") {
                                    Some(p) => pair(ui, title, RichText::new(trf(lang, "animals.group.price", &[("price", &fmt_int(lang, p))])).size(12.0).strong().color(pal().accent)),
                                    None => {
                                        ui.add(egui::Label::new(title).wrap());
                                    }
                                }
                            } else {
                                layout::pair(ui, title, RichText::new(trf(lang, "animals.group.price", &[("price", &fmt_int(lang, f(c, "sellPrice")))])).size(12.0).strong().color(pal().accent));
                            }
                            let extra = arr(c, "infos").iter().filter(|i| s(i, "title") != "Santé").map(|i| format!("{} {}", s(i, "title").to_lowercase(), s(i, "text"))).collect::<Vec<_>>().join(" · ");
                            let health = if saved && known(c, "health").is_none() { "?".to_string() } else { format!("{:.0}", f(c, "health")) };
                            ui.label(muted(trf(lang, "animals.group.details", &[("age", &(f(c, "age") as i64)), ("health", &health), ("extra", &if extra.is_empty() { String::new() } else { format!(" · {extra}") })])));
                        });
                        ui.add_space(4.0);
                    }
                    // seulement d'après une sauvegarde
                    if let Some(n) = known(h, "moreGroups") {
                        ui.label(muted(counted(lang, "source.more_groups", n as usize)));
                    }
                }
                let food = arr(h, "food");
                if !food.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr(lang, "animals.section.food")).size(10.0).color(pal().faint).strong());
                    // durée restante : d'abord au rythme de consommation du jeu (mod 1.3.4+), sinon d'après la baisse observée du stock total
                    let food_flow = f(h, "foodPerDay");
                    let food_est = crate::autonomy::flow_days(f(h, "foodTotal"), food_flow).map(crate::autonomy::Estimate::Observed).or_else(|| crate::autonomy::from_points(hist.levels.get(&format!("food:{}", s(h, "id"))).map(|v| v.as_slice()).unwrap_or(&[]), f(h, "foodTotal")));
                    if food_flow > 0.0 {
                        ui.label(muted(trf(lang, "animals.sheet.uses_per_day", &[("qty", &units.liters(lang, food_flow))])));
                    }
                    if let Some(e) = food_est {
                        let urgent = crate::autonomy::days(e).map(|d| d < 3.0).unwrap_or(false);
                        ui.label(RichText::new(crate::autonomy::describe(lang, e)).size(11.0).color(if urgent { pal().orange } else { pal().muted }));
                    }
                    // durée de chaque aliment au rythme du mélange (le plus court est celui qui manquera en premier)
                    let group_days = crate::autonomy::food_group_days(h);
                    let shrunk = saved || layout::tight(ui); // la durée passe sous l'aliment
                    for (gi, fd) in food.iter().enumerate() {
                        let (v, cap) = (f(fd, "value"), f(fd, "capacity"));
                        if shrunk {
                            pair(ui, RichText::new(s(fd, "title")).size(12.0), RichText::new(format!("{} L", fmt_int(lang, v))).size(12.0).strong());
                            if let Some(Some(d)) = group_days.as_ref().and_then(|g| g.get(gi)) {
                                ui.label(RichText::new(crate::autonomy::describe(lang, crate::autonomy::Estimate::Observed(*d))).size(11.0).color(if *d < 3.0 { pal().orange } else { pal().muted }));
                            }
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(s(fd, "title")).size(12.0));
                                if let Some(Some(d)) = group_days.as_ref().and_then(|g| g.get(gi)) {
                                    ui.label(RichText::new(crate::autonomy::describe(lang, crate::autonomy::Estimate::Observed(*d))).size(11.0).color(if *d < 3.0 { pal().orange } else { pal().muted }));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(format!("{} L", fmt_int(lang, v))).size(12.0).strong()));
                            });
                        }
                        if !saved || cap > 0.0 {
                            bar(ui, (v / cap.max(1.0)) as f32, if v > 0.0 { pal().orange } else { pal().border }, ui.available_width());
                        }
                        ui.add_space(4.0);
                    }
                }
                ui.add_space(6.0);
                ui.label(RichText::new(tr(lang, "animals.section.stocks")).size(10.0).color(pal().faint).strong());
                if let Some(stw) = h.get("straw") {
                    let (v, cap) = (f(stw, "level"), f(stw, "capacity"));
                    if saved {
                        kv_wrapping(ui, tr(lang, "animals.straw"), saved_stock(lang, stw, &|q| units.qty(lang, "STRAW", q)), pal().text);
                    } else {
                        kv(ui, tr(lang, "animals.straw"), format!("{} / {}", units.qty(lang, "STRAW", v), units.qty(lang, "STRAW", cap)), pal().text);
                    }
                    let straw_flow = f(h, "strawPerDay");
                    if straw_flow > 0.0 {
                        ui.label(muted(trf(lang, "animals.sheet.uses_per_day", &[("qty", &units.qty(lang, "STRAW", straw_flow))])));
                    }
                    if let Some(e) = crate::autonomy::flow_days(v, straw_flow).map(crate::autonomy::Estimate::Observed).or_else(|| crate::autonomy::from_points(hist.levels.get(&format!("straw:{}", s(h, "id"))).map(|v| v.as_slice()).unwrap_or(&[]), v)) {
                        let urgent = crate::autonomy::days(e).map(|d| d < 3.0).unwrap_or(false);
                        ui.label(RichText::new(crate::autonomy::describe(lang, e)).size(11.0).color(if urgent { pal().orange } else { pal().muted }));
                    }
                    if !saved || cap > 0.0 {
                        bar(ui, (v / cap.max(1.0)) as f32, pal().green, ui.available_width());
                    }
                    ui.add_space(4.0);
                }
                if let Some(w) = h.get("water") {
                    let (v, cap) = (f(w, "level"), f(w, "capacity"));
                    let color = if water_pct(h).map(|p| p < settings.rules.water_min).unwrap_or(false) { pal().orange } else { pal().text };
                    if saved {
                        kv_wrapping(ui, tr(lang, "animals.sheet.water_manual"), saved_stock(lang, w, &|q| units.liters(lang, q)), color);
                    } else {
                        kv(ui, tr(lang, "animals.sheet.water_manual"), format!("{} / {}", units.liters(lang, v), units.liters(lang, cap)), color);
                    }
                    let water_flow = f(h, "waterPerDay");
                    if water_flow > 0.0 {
                        ui.label(muted(trf(lang, "animals.sheet.uses_per_day", &[("qty", &units.liters(lang, water_flow))])));
                    }
                    if let Some(e) = crate::autonomy::flow_days(v, water_flow).map(crate::autonomy::Estimate::Observed).or_else(|| crate::autonomy::from_points(hist.levels.get(&format!("water:{}", s(h, "id"))).map(|v| v.as_slice()).unwrap_or(&[]), v)) {
                        let urgent = crate::autonomy::days(e).map(|d| d < 3.0).unwrap_or(false);
                        ui.label(RichText::new(crate::autonomy::describe(lang, e)).size(11.0).color(if urgent { pal().orange } else { pal().muted }));
                    }
                    if !saved || cap > 0.0 {
                        bar(ui, (v / cap.max(1.0)) as f32, pal().blue, ui.available_width());
                    }
                    ui.add_space(4.0);
                }
                // depuis une sauvegarde, une quantité absente est inconnue, pas nulle : la ligne le dit
                for o in arr(h, "outputs").iter().filter(|o| f(o, "level") > 0.0 || (saved && known(o, "level").is_none())) {
                    let (v, cap) = (f(o, "level"), f(o, "capacity"));
                    if saved {
                        kv_wrapping(ui, s(o, "title"), saved_stock(lang, o, &|q| units.qty(lang, s(o, "fillType"), q)), pal().text);
                    } else {
                        kv(ui, s(o, "title"), format!("{} / {}", units.qty(lang, s(o, "fillType"), v), units.qty(lang, s(o, "fillType"), cap)), pal().text);
                    }
                    // fumier et lisier produits : débit maximal du jeu (multiplié ensuite par l'alimentation des animaux)
                    let made = match s(o, "fillType") {
                        "MANURE" => f(h, "manurePerDay"),
                        "LIQUIDMANURE" => f(h, "slurryPerDay"),
                        _ => 0.0,
                    };
                    if made > 0.0 {
                        ui.label(muted(trf(lang, "animals.sheet.makes_per_day", &[("qty", &units.qty(lang, s(o, "fillType"), made))])));
                        let measured = !saved || (known(o, "level").is_some() && cap > 0.0);
                        if let Some(t) = crate::autonomy::describe_fill(lang, cap - v, made).filter(|_| measured) {
                            ui.label(muted(t));
                        }
                    }
                    if saved && known(o, "level").is_none() && s(o, "fillType") == "MANURE" {
                        ui.add(egui::Label::new(RichText::new(tr(lang, "source.manure_hint")).size(11.0).color(pal().faint)).wrap());
                    }
                    if saved && cap <= 0.0 {
                        ui.add_space(4.0);
                        continue;
                    }
                    bar(ui, (v / cap.max(1.0)) as f32, pal().green, ui.available_width());
                    ui.add_space(4.0);
                }
            });
        }
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sheep_pen_shows_its_real_species() {
        let h = |subs: &[&str]| json!({"animalType": "SHEEP", "clusters": subs.iter().map(|x| json!({"subType": x})).collect::<Vec<_>>()});
        assert_eq!(building_label(Lang::Fr, &h(&["GOAT", "GOAT"])), "Chèvres");
        assert_eq!(building_label(Lang::Fr, &h(&["SHEEP_SWISS_MOUNTAIN"])), "Moutons");
        assert_eq!(building_label(Lang::Fr, &h(&["SHEEP_LANDRACE", "GOAT"])), "Chèvres · Moutons");
        assert_eq!(building_label(Lang::En, &h(&["GOAT", "SHEEP_BLACK_WELSH"])), "Goats · Sheep");
        assert_eq!(building_label(Lang::Fr, &json!({"animalType": "SHEEP"})), "Moutons");
        assert_eq!(building_label(Lang::Fr, &json!({"animalType": "COW", "clusters": [{"subType": "GOAT"}]})), "Vaches");
        assert_eq!(species(&h(&["GOAT"])), vec!["GOAT"]);
    }

    #[test]
    fn average_health_counts_the_same_animals_on_both_sides() {
        let a = json!({"animals": 100.0, "health": 100.0});
        let unknown = json!({"animals": 50.0});
        assert_eq!(average_health(&[&a, &unknown]), Some(100.0), "santé inconnue : hors du calcul");
        assert_eq!(average_health(&[&a, &json!({"animals": 100.0, "health": 50.0})]), Some(75.0));
        assert_eq!(average_health(&[]), None);
        // groupes de tailles différentes : pondérés (la moyenne par groupe du mod donnerait 50)
        let groups = json!({"animals": 100.0, "health": 50.0, "clusters": [{"animals": 90.0, "health": 100.0}, {"animals": 10.0, "health": 0.0}]});
        assert_eq!(health(&groups), Some(90.0));
        // groupes incomplets : valeur du mod
        let cut = json!({"animals": 200.0, "health": 50.0, "clusters": [{"animals": 90.0, "health": 100.0}]});
        assert_eq!(health(&cut), Some(50.0));
    }

    #[test]
    fn one_building_is_singular() {
        assert_eq!((summary(Lang::En, 1.0, 1), summary(Lang::En, 1200.0, 2)), ("1 animal · 1 building".into(), "1,200 animals · 2 buildings".into()));
        assert_eq!((summary(Lang::Fr, 1.0, 1), summary(Lang::Fr, 12.0, 3)), ("1 animal · 1 bâtiment".into(), "12 animaux · 3 bâtiments".into()));
        assert_eq!((summary(Lang::Pl, 1.0, 1), summary(Lang::Pl, 12.0, 3)), ("Zwierzęta: 1 · budynki: 1".into(), "Zwierzęta: 12 · budynki: 3".into()), "forme sans accord");
        let both = |lang, n| (counted(lang, "animals.kpi.in_buildings", n), counted(lang, "animals.kpi.n_buildings", n));
        assert_eq!((both(Lang::En, 1), both(Lang::En, 0)), (("in 1 building".into(), "1 building".into()), ("in 0 buildings".into(), "0 buildings".into())));
        assert_eq!((both(Lang::Fr, 1), both(Lang::Fr, 2)), (("dans 1 bâtiment".into(), "1 bâtiment".into()), ("dans 2 bâtiments".into(), "2 bâtiments".into())));
        assert_eq!((both(Lang::Pl, 1), both(Lang::Pl, 5)), (("w 1 budynku".into(), "1 budynek".into()), ("w 5 budynkach".into(), "5 budynków".into())));
        assert_eq!(both(Lang::Pl, 3), ("w 3 budynkach".into(), "3 budynki".into()));
    }

    #[test]
    fn labels_and_percentages() {
        assert_eq!(subtype_label(Lang::Fr, "COW_MONTBELIARDE"), "Montbéliarde");
        assert_eq!(subtype_label(Lang::Fr, "HORSE_SEAL_BROWN"), "Bai brun");
        assert_eq!(subtype_label(Lang::Fr, "PIG_BLACK_PIED"), "Noir pie");
        assert_eq!(subtype_label(Lang::En, "HORSE_SEAL_BROWN"), "Seal brown");
        assert_eq!(subtype_label(Lang::Fr, "COW_NEWBREED"), "Newbreed");
        assert_eq!(type_label(Lang::Fr, "HORSE", true), "Chevaux");
        let h = json!({"foodCapacity": 45000.0, "foodTotal": 9000.0, "straw": {"capacity": 40000.0, "level": 30000.0}});
        assert!((food_pct(&h).unwrap() - 20.0).abs() < 1e-9);
        assert!((straw_pct(&h).unwrap() - 75.0).abs() < 1e-9);
        assert!(food_pct(&json!({})).is_none());
        // eau : cuve à remplir à la main (niveau en %) ; abreuvoir automatique = rien d'exporté
        let w = json!({"water": {"capacity": 15000.0, "level": 3000.0}});
        assert!((water_pct(&w).unwrap() - 20.0).abs() < 1e-9);
        assert!(water_pct(&h).is_none());
        assert!(water_pct(&json!({"water": {"capacity": 0.0, "level": 0.0}})).is_none());
    }
}
