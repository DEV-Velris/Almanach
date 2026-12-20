//! Écran « Champs » : tableau triable (mode normal ou Precision Farming), pâturages à part, fiche du champ.
use crate::alerts::{is_pasture, weed_level_name, weeds, weeds_apply, Weeds};
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, fmt_int};
use crate::settings::{Lang, Settings};
use crate::theme::*;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

/// Seuil provisoire « à chauler » hors Precision Farming (niveau moyen de chaux sur 3).
pub const LIME_LOW: f64 = 1.0;
const ROW_H: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Id,
    Area,
    Crop,
    Growth,
    Lime,
    Spray,
    Nitrogen,
    Ph,
    Soil,
    Weed,
    State,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Growing,
    Empty,
    Ready,
    Pasture,
    NeedLime,
    LowPh,
    Weeds,
    Unanalysed,
}

pub struct FieldsState {
    pub sort: Col,
    pub asc: bool,
    pub filter: Filter,
    pub selected: Option<String>,
    pub page: usize,
}

impl Default for FieldsState {
    fn default() -> Self {
        Self { sort: Col::Id, asc: true, filter: Filter::All, selected: None, page: 0 }
    }
}

/// Ce que l'écran demande à l'application : (champ, traiter comme pâturage ?)
#[derive(Default)]
pub struct FieldsAction {
    pub set_pasture: Option<(String, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum St {
    Ready,
    Withered,
    Weeds,
    LowPh,
    Lime,
    Unanalysed,
    Growing,
    Empty,
    Pasture,
}

pub struct Pf {
    pub nitrogen: f64,
    pub ph: f64,
    pub soil: i64,
    pub sampled: f64,
}

impl Pf {
    pub fn analysed(&self) -> bool {
        self.sampled >= 0.99
    }
}

pub struct Row<'a> {
    pub v: &'a Value,
    pub id: &'a str,
    pub area: f64,
    pub crop_key: &'a str,
    pub crop: &'a str,
    pub gs: f64,
    pub gmax: f64,
    pub ready: bool,
    pub withered: bool,
    pub empty: bool,
    pub pasture: bool,
    pub forced: bool,
    pub wd: Weeds,
    /// false = la culture ne plante pas de mauvaises herbes (herbe de prairie) : colonne « sans objet »
    pub weeds_na: bool,
    pub lime: f64,
    pub spray: f64,
    pub pf: Option<Pf>,
    pub state: St,
}

/// Cibles d'azote (kg/ha) par culture et type de sol 1..4, lues dans PrecisionFarming.xml (v1.5.2.0).
pub fn n_target(crop: &str, soil: i64) -> Option<f64> {
    let t: [f64; 4] = match crop {
        "WHEAT" => [140.0, 180.0, 200.0, 160.0],
        "BARLEY" => [120.0, 140.0, 180.0, 120.0],
        "OAT" => [80.0, 100.0, 140.0, 100.0],
        "CANOLA" => [140.0, 180.0, 200.0, 160.0],
        "MAIZE" => [120.0, 160.0, 200.0, 180.0],
        "SORGHUM" => [100.0, 120.0, 160.0, 140.0],
        "SUNFLOWER" => [60.0, 80.0, 120.0, 80.0],
        "COTTON" => [80.0, 100.0, 120.0, 100.0],
        "GREENBEAN" => [100.0, 110.0, 130.0, 120.0],
        "SPINACH" => [150.0, 160.0, 170.0, 160.0],
        "RICE" | "RICELONGGRAIN" => [100.0, 120.0, 140.0, 130.0],
        "ONION" => [110.0, 130.0, 140.0, 120.0],
        _ => return None,
    };
    if (1..=4).contains(&soil) {
        Some(t[(soil - 1) as usize])
    } else {
        None
    }
}

pub fn soil_name(lang: Lang, soil: i64) -> &'static str {
    match (soil, lang) {
        (1, Lang::Fr) => "Sable glaiseux",
        (2, Lang::Fr) => "Glaise sableuse",
        (3, Lang::Fr) => "Glaise",
        (4, Lang::Fr) => "Argile limoneuse",
        (1, Lang::En) => "Loamy sand",
        (2, Lang::En) => "Sandy loam",
        (3, Lang::En) => "Loam",
        (4, Lang::En) => "Silty clay",
        _ => "?",
    }
}

fn spray_name(lang: Lang, ty: &str) -> String {
    let fr = lang == Lang::Fr;
    match ty {
        "FERTILIZER" => if fr { "engrais" } else { "fertilizer" }.into(),
        "LIME" => if fr { "chaux" } else { "lime" }.into(),
        "MANURE" => if fr { "fumier" } else { "manure" }.into(),
        "LIQUIDMANURE" | "SLURRY" => if fr { "lisier" } else { "slurry" }.into(),
        "DIGESTATE" => if fr { "digestat" } else { "digestate" }.into(),
        "HERBICIDE" => if fr { "herbicide" } else { "herbicide" }.into(),
        "LIQUIDFERTILIZER" => if fr { "engrais liquide" } else { "liquid fertilizer" }.into(),
        "NONE" | "" => String::new(),
        o => o.to_lowercase(),
    }
}

pub fn build_rows<'a>(snap: &'a Snapshot, ignored: &[String], settings: &Settings) -> Vec<Row<'a>> {
    let husb = list(snap.data("husbandries"));
    list(snap.data("fields"))
        .iter()
        .map(|v| {
            let id = s(v, "id");
            let forced = ignored.iter().any(|i| i == id);
            let pasture = forced || is_pasture(v, husb);
            let soil = v.get("soil").unwrap_or(&Value::Null);
            let crop_key = s(v, "crop");
            let pf = v.get("pf").map(|p| Pf { nitrogen: f(p, "nitrogen"), ph: f(p, "ph"), soil: f(p, "soilType") as i64, sampled: f(p, "sampled") });
            let mut r = Row {
                v,
                id,
                area: f(v, "areaHa"),
                crop_key,
                crop: s(v, "cropTitle"),
                gs: f(v, "growthState"),
                gmax: f(v, "maxHarvestState").max(1.0),
                ready: b(v, "harvestReady"),
                withered: b(v, "withered"),
                empty: crop_key.is_empty(),
                pasture,
                forced,
                wd: weeds(v),
                weeds_na: !weeds_apply(v),
                lime: f(soil, "lime"),
                spray: f(soil, "spray"),
                pf,
                state: St::Growing,
            };
            r.state = classify(&r, settings);
            r
        })
        .collect()
}

pub fn classify(r: &Row, settings: &Settings) -> St {
    let rules = &settings.rules;
    if r.pasture {
        St::Pasture
    } else if r.ready {
        St::Ready
    } else if r.withered {
        St::Withered
    } else if r.empty {
        St::Empty
    } else if rules.weeds_hit(&r.wd) {
        St::Weeds
    } else if let Some(pf) = &r.pf {
        if !pf.analysed() {
            St::Unanalysed
        } else if pf.ph > 0.0 && pf.ph < rules.ph_min {
            St::LowPh
        } else {
            St::Growing
        }
    } else if r.lime < LIME_LOW {
        St::Lime
    } else {
        St::Growing
    }
}

/// Libellé et couleur d'un état de champ (écran Champs et carte).
pub fn state_style(lang: Lang, st: St) -> (&'static str, Color32) {
    let fr = lang == Lang::Fr;
    match st {
        St::Pasture => (if fr { "Pâturage" } else { "Pasture" }, pal().blue),
        St::Ready => (if fr { "Prêt" } else { "Ready" }, pal().green),
        St::Withered => (if fr { "Flétri" } else { "Withered" }, pal().red),
        St::Empty => (if fr { "Vide" } else { "Empty" }, pal().muted),
        St::Weeds => (if fr { "Désherber" } else { "Weed" }, pal().orange),
        St::LowPh => (if fr { "pH bas" } else { "Low pH" }, pal().orange),
        St::Lime => (if fr { "Chauler" } else { "Lime" }, pal().orange),
        St::Unanalysed => (if fr { "Non analysé" } else { "Not analysed" }, pal().muted),
        St::Growing => (if fr { "Pousse" } else { "Growing" }, pal().accent),
    }
}

pub fn state_tag(ui: &mut egui::Ui, lang: Lang, st: St) {
    let (txt, col) = state_style(lang, st);
    tag(ui, txt, col);
}

fn pips(ui: &mut egui::Ui, level: f64, max: f64) {
    let n = max.ceil().max(1.0) as usize;
    let col = if level / max.max(1.0) < 0.34 { pal().orange } else { pal().green };
    ui.spacing_mut().item_spacing.x = 3.0;
    for i in 0..n {
        let (r, _) = ui.allocate_exact_size(egui::vec2(15.0, 6.0), egui::Sense::hover());
        let filled = level - i as f64;
        ui.painter().rect_filled(r, egui::CornerRadius::same(3), pal().border);
        if filled > 0.05 {
            let mut fr = r;
            fr.set_width(r.width() * filled.min(1.0) as f32);
            ui.painter().rect_filled(fr, egui::CornerRadius::same(3), col);
        }
    }
}

fn n_color(n: f64, target: Option<f64>) -> Color32 {
    match target {
        Some(t) if t > 0.0 => {
            let q = n / t;
            if q >= 0.9 {
                pal().green
            } else if q >= 0.6 {
                pal().orange
            } else {
                pal().red
            }
        }
        _ => pal().blue,
    }
}

fn sort_value(r: &Row, col: Col) -> (String, f64) {
    match col {
        Col::Id => (String::new(), r.id.parse::<f64>().unwrap_or(0.0)),
        Col::Area => (String::new(), r.area),
        Col::Crop => (r.crop.to_lowercase(), 0.0),
        Col::Growth => (String::new(), if r.empty { -1.0 } else { r.gs / r.gmax }),
        Col::Lime => (String::new(), r.lime),
        Col::Spray => (String::new(), r.spray),
        Col::Nitrogen => (String::new(), r.pf.as_ref().filter(|p| p.analysed()).map(|p| p.nitrogen).unwrap_or(-1.0)),
        Col::Ph => (String::new(), r.pf.as_ref().filter(|p| p.analysed()).map(|p| p.ph).unwrap_or(-1.0)),
        Col::Soil => (String::new(), r.pf.as_ref().filter(|p| p.analysed()).map(|p| p.soil as f64).unwrap_or(-1.0)),
        Col::Weed => (String::new(), r.wd.active),
        Col::State => (String::new(), r.state as i32 as f64),
    }
}

fn matches(r: &Row, f: Filter, rules: &crate::settings::Rules) -> bool {
    match f {
        Filter::All => true,
        Filter::Growing => !r.empty && !r.pasture,
        Filter::Empty => r.empty && !r.pasture,
        Filter::Ready => r.state == St::Ready,
        Filter::Pasture => r.pasture,
        Filter::NeedLime => r.state == St::Lime || (r.pf.is_none() && !r.pasture && r.lime < LIME_LOW),
        Filter::LowPh => !r.pasture && r.pf.as_ref().map(|p| p.analysed() && p.ph > 0.0 && p.ph < rules.ph_min).unwrap_or(false),
        Filter::Weeds => !r.pasture && rules.weeds_hit(&r.wd),
        Filter::Unanalysed => r.pf.as_ref().map(|p| !p.analysed()).unwrap_or(false) && !r.pasture,
    }
}

/// Couleurs de la légende « Mauvaises herbes » du jeu (relevées sur une capture de la légende) :
/// quatre verts de plus en plus foncés (états 3 à 6) puis le marron des herbes grillées (7 à 9).
const WEED_COLORS: [Color32; 5] = [
    Color32::from_rgb(149, 227, 43),
    Color32::from_rgb(126, 208, 41),
    Color32::from_rgb(105, 188, 36),
    Color32::from_rgb(84, 167, 34),
    Color32::from_rgb(115, 58, 31),
];

/// Parts (0..1) dans l'ordre de la légende : petites, moyennes, grandes, affaiblies, traitées.
fn weed_parts(w: &Weeds) -> [f64; 5] {
    [w.shares[0], w.shares[1], w.shares[2], w.shares[3], w.treated]
}

fn weed_part_name(lang: Lang, i: usize) -> &'static str {
    if i < 4 {
        weed_level_name(lang, 3 + i as u8)
    } else if lang == Lang::Fr {
        "traitées (herbicide)"
    } else {
        "treated (herbicide)"
    }
}

/// Barre à tranches comme la légende du jeu : chaque tranche = part du champ dans ce stade, le reste (sans herbes) en fond.
fn weed_bar(ui: &mut egui::Ui, lang: Lang, w: &Weeds, width: f32, height: f32, alert: bool) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let radius = egui::CornerRadius::same(2);
    ui.painter().rect_filled(rect, radius, pal().muted.gamma_multiply(0.12));
    let parts = weed_parts(w);
    let total: f64 = parts.iter().sum::<f64>().max(1.0);
    let mut x = rect.min.x;
    for (i, p) in parts.iter().enumerate() {
        let wpx = (rect.width() as f64 * p / total.max(1.0)) as f32;
        if wpx >= 0.5 {
            let seg = egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(wpx, rect.height()));
            ui.painter().rect_filled(seg, radius, WEED_COLORS[i]);
            x += wpx;
        }
    }
    if alert {
        ui.painter().rect_stroke(rect.expand(1.5), egui::CornerRadius::same(3), egui::Stroke::new(1.5, pal().orange), egui::StrokeKind::Outside);
    }
    let tip: Vec<String> = parts.iter().enumerate().filter(|(_, p)| **p >= 0.005).map(|(i, p)| format!("{} : {:.0} %", weed_part_name(lang, i), p * 100.0)).collect();
    if !tip.is_empty() {
        resp.on_hover_text(tip.join("\n"));
    }
}

fn kv(ui: &mut egui::Ui, k: &str, v: impl Into<String>, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(muted(k));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v.into()).size(12.0).strong().color(color)));
    });
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut FieldsState) -> FieldsAction {
    let fr = lang == Lang::Fr;
    let mut act = FieldsAction::default();
    let rows = build_rows(snap, &hist.ignored, settings);
    let pf_mode = rows.iter().any(|r| r.pf.is_some());
    let rules = &settings.rules;
    let rules_json = snap.data("rules");
    let lime_max = rules_json.get("limits").map(|l| f(l, "LIME_LEVEL")).filter(|m| *m > 0.0).unwrap_or(3.0);
    let spray_max = rules_json.get("limits").map(|l| f(l, "SPRAY_LEVEL")).filter(|m| *m > 0.0).unwrap_or(2.0).max(rows.iter().map(|r| r.spray).fold(0.0, f64::max).ceil());

    // --- KPI ---
    let total = rows.len();
    let growing = rows.iter().filter(|r| !r.empty && !r.pasture).count();
    let empty = rows.iter().filter(|r| r.empty && !r.pasture).count();
    let pastures = rows.iter().filter(|r| r.pasture).count();
    let ready = rows.iter().filter(|r| r.state == St::Ready).count();
    let weeds_n = rows.iter().filter(|r| !r.pasture && rules.weeds_hit(&r.wd)).count();
    let analysed = rows.iter().filter(|r| r.pf.as_ref().map(|p| p.analysed()).unwrap_or(false)).count();
    let low_ph = rows.iter().filter(|r| !r.pasture && r.pf.as_ref().map(|p| p.analysed() && p.ph > 0.0 && p.ph < rules.ph_min).unwrap_or(false)).count();
    let need_lime = rows.iter().filter(|r| !r.pasture && r.pf.is_none() && r.lime < LIME_LOW).count();
    let lime_avg = if total > 0 { rows.iter().filter(|r| !r.pasture).map(|r| r.lime).sum::<f64>() / rows.iter().filter(|r| !r.pasture).count().max(1) as f64 } else { 0.0 };

    split(ui, &[1.0, 1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => kpi(ui, if fr { "Cultures en cours" } else { "Crops growing" }, &format!("{growing} / {total}"), &format!("{empty} {} · {pastures} {}", if fr { "vides" } else { "empty" }, if fr { "pâturage(s)" } else { "pasture(s)" }), pal().muted, pal().text),
        1 => kpi(ui, if fr { "Prêts à récolter" } else { "Ready to harvest" }, &ready.to_string(), &format!("{pastures} {}", if fr { "pâturage(s) mis de côté" } else { "pasture(s) set aside" }), pal().muted, if ready > 0 { pal().green } else { pal().text }),
        2 => {
            if pf_mode {
                kpi(ui, &format!("{} ({} {})", if fr { "pH bas" } else { "Low pH" }, if fr { "seuil" } else { "below" }, fmt_dec(lang, rules.ph_min, 1)), &format!("{low_ph} {}", if fr { "champs" } else { "fields" }), &format!("{} {analysed} {}", if fr { "sur" } else { "of" }, if fr { "champs analysés" } else { "analysed fields" }), pal().orange, if low_ph > 0 { pal().orange } else { pal().text })
            } else {
                kpi(ui, if fr { "Chaux à prévoir" } else { "Lime needed" }, &format!("{need_lime} {}", if fr { "champs" } else { "fields" }), &format!("{} {} / {}", if fr { "niveau moyen" } else { "average level" }, fmt_dec(lang, lime_avg, 1), lime_max as i64), pal().orange, if need_lime > 0 { pal().orange } else { pal().text })
            }
        }
        _ => {
            if pf_mode {
                let unanalysed = rows.iter().filter(|r| !r.pasture && r.pf.as_ref().map(|p| !p.analysed()).unwrap_or(false)).count();
                kpi(ui, if fr { "Champs analysés" } else { "Analysed fields" }, &format!("{analysed} / {total}"), &if unanalysed > 0 { format!("{unanalysed} {}", if fr { "sans échantillon : valeurs masquées" } else { "without sample: values hidden" }) } else { if fr { "tous analysés" } else { "all analysed" }.to_string() }, pal().orange, pal().text)
            } else {
                kpi(ui, if fr { "Mauvaises herbes" } else { "Weeds" }, &format!("{weeds_n} {}", if fr { "champs" } else { "fields" }), &format!("{} {:.0} %", if fr { "au-dessus de" } else { "above" }, rules.weeds_pct), pal().orange, if weeds_n > 0 { pal().orange } else { pal().text })
            }
        }
    });
    ui.add_space(16.0);

    // --- tableau + fiche ---
    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let mut chip = |ui: &mut egui::Ui, f: Filter, label: String| {
                        if chip(ui, st.filter == f, &label).clicked() {
                            st.filter = f;
                            st.page = 0;
                        }
                    };
                    chip(ui, Filter::All, format!("{} {}", if fr { "Tous" } else { "All" }, total));
                    chip(ui, Filter::Growing, format!("{} {}", if fr { "En culture" } else { "Growing" }, growing));
                    chip(ui, Filter::Empty, format!("{} {}", if fr { "Vides" } else { "Empty" }, empty));
                    chip(ui, Filter::Ready, format!("{} {}", if fr { "Prêts" } else { "Ready" }, ready));
                    chip(ui, Filter::Pasture, format!("{} {}", if fr { "Pâturages" } else { "Pastures" }, pastures));
                    if pf_mode {
                        chip(ui, Filter::LowPh, format!("{} {}", if fr { "pH bas" } else { "Low pH" }, low_ph));
                        chip(ui, Filter::Unanalysed, format!("{} {}", if fr { "Non analysés" } else { "Not analysed" }, rows.iter().filter(|r| matches(r, Filter::Unanalysed, rules)).count()));
                    } else {
                        chip(ui, Filter::NeedLime, format!("{} {}", if fr { "À chauler" } else { "Lime" }, need_lime));
                    }
                    chip(ui, Filter::Weeds, format!("{} {}", if fr { "À désherber" } else { "To weed" }, weeds_n));
                });
                ui.add_space(8.0);

                let mut shown: Vec<&Row> = rows.iter().filter(|r| matches(r, st.filter, rules)).collect();
                shown.sort_by(|a, b2| {
                    let (ka, kb) = (sort_value(a, st.sort), sort_value(b2, st.sort));
                    let o = ka.0.cmp(&kb.0).then(ka.1.partial_cmp(&kb.1).unwrap_or(std::cmp::Ordering::Equal));
                    if st.asc { o } else { o.reverse() }
                });
                let fit = rows_that_fit(ui, ROW_H + ui.spacing().item_spacing.y, if pf_mode { 122.0 } else { 90.0 });
                let per_page = if shown.len() <= fit { shown.len().max(1) } else { fit };
                let pages = shown.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);

                let heads: Vec<(Col, &str)> = if pf_mode {
                    vec![(Col::Id, if fr { "Champ" } else { "Field" }), (Col::Area, if fr { "Surface" } else { "Area" }), (Col::Crop, if fr { "Culture" } else { "Crop" }), (Col::Growth, if fr { "Croissance" } else { "Growth" }), (Col::Nitrogen, if fr { "Azote" } else { "Nitrogen" }), (Col::Ph, "pH"), (Col::Soil, if fr { "Sol" } else { "Soil" }), (Col::Weed, if fr { "Herbes" } else { "Weeds" }), (Col::State, if fr { "État" } else { "State" })]
                } else {
                    vec![(Col::Id, if fr { "Champ" } else { "Field" }), (Col::Area, if fr { "Surface" } else { "Area" }), (Col::Crop, if fr { "Culture" } else { "Crop" }), (Col::Growth, if fr { "Croissance" } else { "Growth" }), (Col::Lime, if fr { "Chaux" } else { "Lime" }), (Col::Spray, if fr { "Engrais" } else { "Fertilizer" }), (Col::Weed, if fr { "Herbes" } else { "Weeds" }), (Col::State, if fr { "État" } else { "State" })]
                };
                let kinds: Vec<Col> = heads.iter().map(|(c, _)| *c).collect();
                let ratios: Vec<f32> = kinds
                    .iter()
                    .map(|c| match c {
                        Col::Id => 0.8,
                        Col::Area => 1.1,
                        Col::Crop => 1.8,
                        Col::Growth => 1.4,
                        Col::Nitrogen => 1.3,
                        Col::Ph => 0.9,
                        Col::Soil => 1.4,
                        Col::Lime | Col::Spray => 1.3,
                        Col::Weed => 1.9,
                        Col::State => 1.3,
                    })
                    .collect();
                let widths = col_widths(ui.available_width(), &ratios);
                table_header(ui, &widths, |i, ui| {
                    let (col, name) = &heads[i];
                    let state = if st.sort == *col { Some(st.asc) } else { None };
                    if sort_header(ui, name, state) {
                        if st.sort == *col {
                            st.asc = !st.asc;
                        } else {
                            st.sort = *col;
                            st.asc = !matches!(col, Col::Area | Col::Growth | Col::Lime | Col::Spray | Col::Nitrogen | Col::Ph | Col::Weed);
                        }
                    }
                });
                for r in shown.iter().skip(st.page * per_page).take(per_page) {
                    let sel = st.selected.as_deref() == Some(r.id);
                    let pfv = r.pf.as_ref().filter(|p| p.analysed() && (!r.pasture || p.nitrogen > 0.0));
                    let resp = table_row(ui, &widths, ROW_H, sel, |i, ui| match kinds[i] {
                        Col::Id => cell_text(ui, RichText::new(r.id).size(12.5).strong()),
                        Col::Area => cell_text(ui, RichText::new(format!("{} ha", fmt_dec(lang, r.area, 2))).size(12.0)),
                        Col::Crop => cell_text(ui, RichText::new(if r.empty { if fr { "— (vide)" } else { "— (empty)" } } else { r.crop }).size(12.0).color(if r.empty { pal().muted } else { pal().text })),
                        Col::Growth => {
                            if r.empty {
                                ui.label(muted("—"));
                            } else {
                                bar(ui, (r.gs / r.gmax) as f32, if r.ready { pal().green } else if r.pasture { pal().blue } else { pal().accent }, 54.0);
                                ui.label(muted(format!("{}/{}", r.gs as i64, r.gmax as i64)));
                            }
                        }
                        Col::Nitrogen => match pfv {
                            Some(p) => {
                                let target = n_target(r.crop_key, p.soil);
                                bar(ui, (p.nitrogen / target.unwrap_or(220.0)) as f32, n_color(p.nitrogen, target), 40.0);
                                ui.label(muted(format!("{:.0}", p.nitrogen)));
                            }
                            None => {
                                ui.label(muted("?"));
                            }
                        },
                        Col::Ph => match pfv {
                            Some(p) => cell_text(ui, RichText::new(fmt_dec(lang, p.ph, 2)).size(12.0).color(if p.ph < rules.ph_min { pal().orange } else { pal().text })),
                            None => {
                                ui.label(muted("?"));
                            }
                        },
                        Col::Soil => match pfv {
                            Some(p) => cell_text(ui, RichText::new(soil_name(lang, p.soil)).size(12.0)),
                            None => {
                                ui.label(muted("?"));
                            }
                        },
                        Col::Lime => pips(ui, r.lime, lime_max),
                        Col::Spray => pips(ui, r.spray, spray_max),
                        Col::Weed => {
                            if r.weeds_na {
                                ui.label(muted("—"));
                            } else if r.wd.active >= 0.05 {
                                weed_bar(ui, lang, &r.wd, 84.0, 10.0, rules.weeds_hit(&r.wd));
                            } else if r.wd.treated >= 0.5 {
                                weed_bar(ui, lang, &r.wd, 84.0, 10.0, false);
                            } else {
                                ui.label(muted("—"));
                            }
                        }
                        Col::State => state_tag(ui, lang, r.state),
                    });
                    if resp.clicked() {
                        st.selected = Some(r.id.to_string());
                    }
                }
                pin_footer(ui, if pf_mode { 70.0 } else { 36.0 });
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 { format!("{}–{} {} {}", st.page * per_page + 1, ((st.page + 1) * per_page).min(shown.len()), if fr { "sur" } else { "of" }, shown.len()) } else { format!("{} {}", shown.len(), if fr { "champs" } else { "fields" }) }));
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
                if pf_mode {
                    ui.add_space(6.0);
                    ui.label(RichText::new(if fr { "Valeurs masquées (?) tant que le champ n'a pas d'échantillon de sol, comme dans le jeu. Cible d'azote lue dans PrecisionFarming.xml selon la culture et le sol (pas de cible pour l'herbe ni le soja)." } else { "Values hidden (?) until the field has a soil sample, as in the game. Nitrogen target read from PrecisionFarming.xml by crop and soil (no target for grass or soybean)." }).size(11.0).color(pal().faint));
                }
            });
        } else {
            // --- fiche du champ ---
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let sel = st.selected.as_deref().and_then(|id| rows.iter().find(|r| r.id == id));
                let Some(r) = sel else {
                    ui.label(muted(if fr { "Clique sur un champ pour voir le détail." } else { "Click a field to see details." }));
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} {}{}", if fr { "Champ" } else { "Field" }, r.id, if r.empty { String::new() } else { format!(" · {}", r.crop) })).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| state_tag(ui, lang, r.state));
                });
                ui.add_space(6.0);
                if !r.empty {
                    ui.horizontal(|ui| {
                        ui.label(muted(if fr { "Croissance" } else { "Growth" }));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(format!("{} {} / {}", if fr { "stade" } else { "stage" }, r.gs as i64, r.gmax as i64)).size(12.0).strong()));
                    });
                    bar(ui, (r.gs / r.gmax) as f32, if r.ready { pal().green } else { pal().accent }, ui.available_width());
                    ui.add_space(4.0);
                }
                kv(ui, if fr { "Surface" } else { "Area" }, format!("{} ha ({} {} ha)", fmt_dec(lang, r.area, 2), if fr { "champ" } else { "field" }, fmt_dec(lang, f(r.v, "fieldAreaHa"), 2)), pal().text);
                let soil = r.v.get("soil").unwrap_or(&Value::Null);
                if let Some(p) = &r.pf {
                    if p.analysed() {
                        let target = n_target(r.crop_key, p.soil);
                        kv(ui, if fr { "Azote" } else { "Nitrogen" }, match target { Some(t) => format!("{:.0} / {:.0} kg/ha", p.nitrogen, t), None => format!("{:.0} kg/ha", p.nitrogen) }, n_color(p.nitrogen, target));
                        kv(ui, "pH", fmt_dec(lang, p.ph, 2), if p.ph < rules.ph_min { pal().orange } else { pal().text });
                        kv(ui, if fr { "Type de sol" } else { "Soil type" }, soil_name(lang, p.soil), pal().text);
                    } else {
                        kv(ui, if fr { "Azote · pH · sol" } else { "Nitrogen · pH · soil" }, if fr { "non analysé" } else { "not analysed" }, pal().muted);
                    }
                    kv(ui, if fr { "Échantillons de sol" } else { "Soil samples" }, format!("{:.0} % {}", p.sampled * 100.0, if fr { "de la parcelle" } else { "of the parcel" }), if p.analysed() { pal().green } else { pal().orange });
                    // rendement de la dernière récolte et taux de semis (mod >= 0.8) : lus sans analyse du sol
                    let pfv = r.v.get("pf").unwrap_or(&Value::Null);
                    match pfv.get("yield").and_then(Value::as_f64) {
                        Some(y) => kv(ui, if fr { "Rendement (dernière récolte)" } else { "Yield (last harvest)" }, format!("{} % {}", fmt_dec(lang, y, 1), if fr { "de l'attendu" } else { "of expected" }), if y >= 100.0 { pal().green } else if y < 85.0 { pal().orange } else { pal().text }),
                        None => kv(ui, if fr { "Rendement (dernière récolte)" } else { "Yield (last harvest)" }, if fr { "aucune récolte enregistrée" } else { "no harvest recorded" }, pal().muted),
                    }
                    match pfv.get("seedRate").and_then(Value::as_f64) {
                        Some(r) => kv(ui, if fr { "Taux de semis" } else { "Seeding rate" }, super::map_layers::seed_name(lang, r as u8), pal().text),
                        None => kv(ui, if fr { "Taux de semis" } else { "Seeding rate" }, if fr { "aucun semis enregistré" } else { "no sowing recorded" }, pal().muted),
                    }
                } else {
                    kv(ui, if fr { "Chaux" } else { "Lime" }, format!("{} / {}", fmt_dec(lang, r.lime, 1), lime_max as i64), if r.lime < LIME_LOW { pal().orange } else { pal().text });
                    let sp = spray_name(lang, s(r.v, "sprayTypeName"));
                    kv(ui, if fr { "Engrais" } else { "Fertilizer" }, format!("{} / {}{}", fmt_dec(lang, r.spray, 1), spray_max as i64, if sp.is_empty() { String::new() } else { format!(" · {sp}") }), pal().text);
                }
                kv(ui, if fr { "Labour" } else { "Plowing" }, if f(soil, "plow") >= 0.5 { if fr { "fait" } else { "done" } } else if fr { "à faire" } else { "to do" }, pal().text);
                kv(ui, if fr { "Chaumes broyés" } else { "Stubble shredded" }, format!("{:.0} %", f(soil, "mulch") * 100.0), pal().text);
                kv(ui, if fr { "Rouleau" } else { "Roller" }, format!("{:.0} %", f(soil, "roller") * 100.0), pal().text);
                if r.weeds_na {
                    kv(ui, if fr { "Mauvaises herbes" } else { "Weeds" }, if fr { "sans objet (culture sans herbes)" } else { "n/a (crop plants no weeds)" }, pal().muted);
                } else if r.wd.active >= 0.05 {
                    kv(ui, if fr { "Mauvaises herbes" } else { "Weeds" }, format!("{:.0} % · {}", r.wd.active * 100.0, weed_level_name(lang, r.wd.dominant)), if rules.weeds_hit(&r.wd) { pal().orange } else { pal().text });
                } else if r.wd.treated < 0.05 {
                    kv(ui, if fr { "Mauvaises herbes" } else { "Weeds" }, if fr { "aucune" } else { "none" }, pal().green);
                }
                if !r.weeds_na && r.wd.active + r.wd.treated >= 0.01 {
                    ui.add_space(2.0);
                    weed_bar(ui, lang, &r.wd, ui.available_width(), 12.0, false);
                    ui.add_space(2.0);
                    for (i, p) in weed_parts(&r.wd).iter().enumerate() {
                        if *p >= 0.005 {
                            kv(ui, weed_part_name(lang, i), format!("{:.0} %", p * 100.0), WEED_COLORS[i]);
                        }
                    }
                }
                kv(ui, if fr { "Pierres (niveau moyen)" } else { "Stones (average level)" }, format!("{} / 3", fmt_dec(lang, f(soil, "stone"), 1)), pal().text);
                kv(ui, if fr { "Points de mesure" } else { "Sample points" }, fmt_int(lang, f(r.v, "samples")), pal().muted);
                ui.add_space(10.0);
                if r.forced {
                    if button(ui, if fr { "Ne plus traiter comme pâturage" } else { "Stop treating as pasture" }).clicked() {
                        act.set_pasture = Some((r.id.to_string(), false));
                    }
                } else if r.pasture {
                    ui.label(muted(if fr { "Pâturage détecté : proche d'un bâtiment d'animaux." } else { "Pasture detected: close to an animal building." }));
                } else if button(ui, if fr { "Traiter comme pâturage" } else { "Treat as pasture" }).clicked() {
                    act.set_pasture = Some((r.id.to_string(), true));
                }
            });
        }
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nitrogen_targets_from_pf_xml() {
        assert_eq!(n_target("WHEAT", 3), Some(200.0));
        assert_eq!(n_target("SUNFLOWER", 1), Some(60.0));
        assert_eq!(n_target("GRASS", 3), None);
        assert_eq!(n_target("WHEAT", 0), None);
    }

    #[test]
    fn filter_counts_match_kpi_logic() {
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        let json = serde_json::json!({"seq":1,"data":[
            {"id":"1","areaHa":1.0,"crop":"WHEAT","cropTitle":"Blé","growthState":2,"maxHarvestState":8,"soil":{"weed":6.0,"lime":2.0},"pf":{"nitrogen":150.0,"ph":6.0,"sampled":1.0,"soilType":3},"x":0.0,"z":0.0},
            {"id":"2","areaHa":1.0,"soil":{"weed":0.0,"lime":0.2},"x":500.0,"z":500.0},
            {"id":"3","areaHa":1.0,"crop":"WHEAT","cropTitle":"Blé","growthState":2,"maxHarvestState":8,"soil":{"weed":7.6,"lime":2.0},"weedStates":[0,0,0,0,0,0,0,10,6,4,0,0,0,0,0,0],"x":900.0,"z":900.0}]});
        snap.write().unwrap().sections.insert("fields".into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        let g = snap.read().unwrap();
        let settings = Settings::default();
        let rows = build_rows(&g, &[], &settings);
        // champ 1 : herbes 6 (> 5) ET pH 6,0 (< 6,3) : il doit être dans les deux filtres, même si son « état » n'en affiche qu'un
        assert!(matches(&rows[0], Filter::Weeds, &settings.rules) && matches(&rows[0], Filter::LowPh, &settings.rules));
        assert_eq!(rows[0].state, St::Weeds);
        assert_eq!(rows[1].state, St::Empty);
        assert!(!matches(&rows[1], Filter::Growing, &settings.rules));
        // champ 3 : herbes flétries après herbicide (états 7-9) -> pas « à désherber »
        assert!(!matches(&rows[2], Filter::Weeds, &settings.rules) && rows[2].wd.treated == 1.0);
    }

    #[test]
    fn real_fields_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        let g = snap.read().unwrap();
        let rows = build_rows(&g, &[], &Settings::default());
        assert_eq!(rows.len(), 30);
        let by = |st: St| rows.iter().filter(|r| r.state == st).count();
        println!("prêts {} pâturages {} vides {} herbes {} pH bas {} non analysés {} pousse {}", by(St::Ready), by(St::Pasture), by(St::Empty), by(St::Weeds), by(St::LowPh), by(St::Unanalysed), by(St::Growing));
        assert_eq!(by(St::Pasture), 1);
        assert!(rows.iter().find(|r| r.id == "136").unwrap().pasture);
        assert!(rows.iter().any(|r| r.pf.is_some()));
    }
}
