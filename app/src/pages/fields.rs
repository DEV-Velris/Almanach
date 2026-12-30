//! Écran « Champs » : tableau triable (mode normal ou Precision Farming), pâturages à part, fiche du champ.
use crate::alerts::{is_pasture, ph_target, weed_level_name, weeds, weeds_apply, Weeds};
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf};
use crate::layout::{self, column, kv};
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
    /// d'après une sauvegarde : la culture n'a pas de fiche sur ce PC, son stade ne dit rien
    Unsure,
    Growing,
    /// récolté : chaumes (le mod exporte `cut`), le stade de croissance dépasse alors le maximum (11 / 8)
    Harvested,
    Empty,
    Pasture,
}

pub struct Pf {
    pub nitrogen: f64,
    pub ph: f64,
    /// pH à viser d'après les sols du champ (`alerts::ph_target`), `None` si aucun sol connu
    pub ph_target: Option<f64>,
    pub soil: i64,
    pub sampled: f64,
    /// d'après une sauvegarde : Precision Farming est actif mais ses relevés ne se lisent pas ; ce n'est pas « non analysé »
    pub unread: bool,
}

impl Pf {
    pub fn analysed(&self) -> bool {
        self.sampled >= 0.99
    }
}

pub struct Row<'a> {
    pub v: &'a Value,
    pub id: &'a str,
    /// surface de la parcelle (ha)
    pub area: f64,
    /// surface du champ lui-même (ha), souvent plus petite que la parcelle : c'est elle qu'on travaille
    pub field_area: f64,
    pub crop_key: &'a str,
    pub crop: &'a str,
    pub gs: f64,
    pub gmax: f64,
    pub ready: bool,
    pub withered: bool,
    pub empty: bool,
    pub cut: bool,
    /// voir `St::Unsure`
    pub unsure: bool,
    pub pasture: bool,
    pub forced: bool,
    /// parcelle plantée sans objet champ (vigne, caféiers…) : culture et stade seulement, aucune donnée de sol
    pub plantation: bool,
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

/// Une surface ; « — » si la source ne la donne pas (sauvegarde sans la carte).
pub fn hectares(lang: Lang, v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_f64).map_or("—".into(), |ha| format!("{} ha", fmt_dec(lang, ha, 2)))
}

pub fn soil_name(lang: Lang, soil: i64) -> &'static str {
    match soil {
        1 => tr(lang, "fields.soil.loamy_sand"),
        2 => tr(lang, "fields.soil.sandy_loam"),
        3 => tr(lang, "fields.soil.loam"),
        4 => tr(lang, "fields.soil.silty_clay"),
        _ => "?",
    }
}

fn spray_name(lang: Lang, ty: &str) -> String {
    match ty {
        "FERTILIZER" => tr(lang, "fields.spray.fertilizer").into(),
        "LIME" => tr(lang, "fields.spray.lime").into(),
        "MANURE" => tr(lang, "fields.spray.manure").into(),
        "LIQUIDMANURE" | "SLURRY" => tr(lang, "fields.spray.slurry").into(),
        "DIGESTATE" => tr(lang, "fields.spray.digestate").into(),
        "HERBICIDE" => tr(lang, "fields.spray.herbicide").into(),
        "LIQUIDFERTILIZER" => tr(lang, "fields.spray.liquid_fertilizer").into(),
        "NONE" | "" => String::new(),
        o => o.to_lowercase(),
    }
}

/// Le champ est après la récolte : chaumes (`cut` du mod) OU un état de croissance au-dessus du dernier état récoltable. Le jeu a
/// plusieurs états de ce genre (coupé, broyé, andain roulé : blé à 10 et 11 pour 8 stades, luzerne à 7 pour 4) et le mod ne reconnaît
/// que `getIsCut` ; la règle sur les états marche aussi avec un mod plus ancien. « Prêt » et « Flétri » passent avant dans `classify`
/// (un état flétri est lui aussi au-dessus du maximum).
pub fn past_harvest(v: &Value) -> bool {
    let max_harvest = f(v, "maxHarvestState");
    b(v, "cut") || (max_harvest > 0.0 && f(v, "growthState") > max_harvest)
}

pub fn build_rows<'a>(snap: &'a Snapshot, ignored: &[String], settings: &Settings) -> Vec<Row<'a>> {
    let husb = list(snap.data("husbandries"));
    snap.fields()
        .iter()
        .map(|v| {
            let id = s(v, "id");
            let forced = ignored.iter().any(|i| i == id);
            let plantation = b(v, "plantation");
            let pasture = !plantation && (forced || is_pasture(v, husb));
            let soil = v.get("soil").unwrap_or(&Value::Null);
            let crop_key = s(v, "crop");
            let pf = v.get("pf").map(|p| Pf { nitrogen: f(p, "nitrogen"), ph: f(p, "ph"), ph_target: ph_target(p), soil: f(p, "soilType") as i64, sampled: f(p, "sampled"), unread: b(p, "unread") });
            let mut r = Row {
                v,
                id,
                area: f(v, "areaHa"),
                field_area: if f(v, "fieldAreaHa") > 0.0 { f(v, "fieldAreaHa") } else { f(v, "areaHa") },
                crop_key,
                crop: s(v, "cropTitle"),
                gs: f(v, "growthState"),
                gmax: f(v, "maxHarvestState").max(1.0),
                ready: b(v, "harvestReady"),
                withered: b(v, "withered"),
                empty: crop_key.is_empty(),
                cut: past_harvest(v),
                unsure: b(v, "unsure"),
                pasture,
                forced,
                plantation,
                wd: weeds(v),
                weeds_na: plantation || !weeds_apply(v),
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
    } else if r.unsure {
        St::Unsure
    } else if r.cut {
        St::Harvested
    } else if r.plantation {
        St::Growing
    } else if rules.weeds_hit(&r.wd) {
        St::Weeds
    } else if let Some(pf) = &r.pf {
        if pf.unread {
            St::Growing
        } else if !pf.analysed() {
            St::Unanalysed
        } else if rules.ph_low(pf.ph, pf.ph_target) {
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
    match st {
        St::Pasture => (tr(lang, "fields.state.pasture"), pal().blue),
        St::Ready => (tr(lang, "fields.state.ready"), pal().green),
        St::Withered => (tr(lang, "fields.state.withered"), pal().red),
        St::Empty => (tr(lang, "fields.state.empty"), pal().muted),
        St::Harvested => (tr(lang, "fields.state.harvested"), pal().muted),
        St::Weeds => (tr(lang, "fields.state.weeds"), pal().orange),
        St::LowPh => (tr(lang, "fields.state.low_ph"), pal().orange),
        St::Lime => (tr(lang, "fields.state.lime"), pal().orange),
        St::Unanalysed => (tr(lang, "fields.state.unanalysed"), pal().muted),
        St::Unsure => (tr(lang, "fields.state.unsure"), pal().muted),
        St::Growing => (tr(lang, "fields.state.growing"), pal().accent),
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
        Col::Growth => (String::new(), if r.empty || r.cut || r.unsure { -1.0 } else { r.gs / r.gmax }),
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
        Filter::Growing => !r.empty && !r.cut && !r.unsure && !r.pasture,
        Filter::Empty => (r.empty || r.cut) && !r.pasture,
        Filter::Ready => r.state == St::Ready,
        Filter::Pasture => r.pasture,
        Filter::NeedLime => r.state == St::Lime || (r.pf.is_none() && !r.pasture && !r.plantation && r.lime < LIME_LOW),
        Filter::LowPh => !r.pasture && r.pf.as_ref().map(|p| p.analysed() && rules.ph_low(p.ph, p.ph_target)).unwrap_or(false),
        Filter::Weeds => !r.pasture && !r.unsure && rules.weeds_warn(r.v, &r.wd),
        Filter::Unanalysed => r.pf.as_ref().map(|p| !p.analysed() && !p.unread).unwrap_or(false) && !r.pasture,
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
    } else {
        tr(lang, "fields.weeds.treated")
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
    let tip: Vec<String> = parts.iter().enumerate().filter(|(_, p)| **p >= 0.005).map(|(i, p)| format!("{} : {:.0}{pc}", weed_part_name(lang, i), p * 100.0, pc = percent(lang))).collect();
    if !tip.is_empty() {
        resp.on_hover_text(tip.join("\n"));
    }
}

/// Mise en forme d'un compteur de Precision Farming.
#[derive(Clone, Copy)]
enum StatFmt {
    /// tonnes (le jeu donne déjà le poids en tonnes)
    Tonnes,
    /// litres, quelle que soit la matière
    Liters,
    /// quantité d'une matière connue : litres ou tonnes selon le réglage d'unités
    Qty(&'static str),
    Money,
}

/// (clé du compteur, clé du libellé, format). Unités vérifiées sur un export réel (Le Mechet) : le rendement est en litres
/// et `yieldWeight` en tonnes (rapport 0,00078 pour le blé, 0,0003 pour l'herbe) ; les frais sont en euros (24 analyses = 4 200 €).
const PF_STAT_ROWS: &[(&str, &str, StatFmt)] = &[
    ("yieldWeight", "fields.stats.yield_weight", StatFmt::Tonnes),
    ("usedSeeds", "fields.stats.used_seeds", StatFmt::Liters),
    ("usedMineralFertilizer", "fields.stats.used_mineral_fertilizer", StatFmt::Qty("FERTILIZER")),
    ("usedLiquidFertilizer", "fields.stats.used_liquid_fertilizer", StatFmt::Liters),
    ("usedManure", "fields.stats.used_manure", StatFmt::Qty("MANURE")),
    ("usedLiquidManure", "fields.stats.used_liquid_manure", StatFmt::Liters),
    ("usedLime", "fields.stats.used_lime", StatFmt::Qty("LIME")),
    ("usedHerbicide", "fields.stats.used_herbicide", StatFmt::Liters),
    ("usedFuel", "fields.stats.used_fuel", StatFmt::Liters),
    ("vehicleCosts", "fields.stats.vehicle_costs", StatFmt::Money),
    ("helperCosts", "fields.stats.helper_costs", StatFmt::Money),
    ("subsidies", "fields.stats.subsidies", StatFmt::Money),
    ("soilSampleCosts", "fields.stats.soil_sample_costs", StatFmt::Money),
];

/// Lignes toujours affichées, même à zéro ; les autres disparaissent quand les deux compteurs sont à zéro.
const PF_STAT_ALWAYS: &[&str] = &["yieldWeight", "usedFuel"];

fn stat_text(lang: Lang, units: &crate::units::Units, fmt: StatFmt, v: f64) -> String {
    if v.abs() < 0.005 {
        return "—".into();
    }
    match fmt {
        StatFmt::Tonnes => crate::units::fmt_tonnes(lang, v),
        StatFmt::Liters => units.liters(lang, v),
        StatFmt::Qty(fill) => units.qty(lang, fill, v),
        StatFmt::Money => format!("{} €", fmt_int(lang, v)),
    }
}

/// Une ligne à trois colonnes dans la fiche : libellé à gauche, deux valeurs alignées à droite de leur colonne. Texte posé à la main
/// (pas de mise en page imbriquée, qui laissait les valeurs flotter) ; pas un tableau de page : ni survol ni clic.
fn stat_cells(ui: &mut egui::Ui, w: [f32; 3], size: f32, label: (&str, Color32), a: (String, Color32), b: (String, Color32)) {
    let font = egui::FontId::proportional(size);
    if layout::tight(ui) {
        let width = |t: &str| ui.painter().layout_no_wrap(t.to_string(), font.clone(), pal().text).size().x;
        if width(label.0) + width(&a.0) + 8.0 > w[0] + w[1] || width(&b.0) + 8.0 > w[2] {
            // pas la place sur une ligne : le libellé au-dessus, les deux valeurs à la suite
            if !label.0.is_empty() {
                ui.add(egui::Label::new(RichText::new(label.0).size(size).color(label.1)).wrap());
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| ui.add(egui::Label::new(RichText::new(format!("{}  |  {}", a.0, b.0)).size(size).color(b.1)).wrap()));
            return;
        }
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
    let cy = rect.center().y;
    let mut put = |text: &str, color: Color32, x: f32, right: bool| {
        let g = ui.painter().layout_no_wrap(text.to_string(), font.clone(), color);
        let x = if right { x - g.size().x } else { x };
        ui.painter().galley(egui::pos2(x, cy - g.size().y / 2.0), g, color);
    };
    put(label.0, label.1, rect.left(), false);
    put(&a.0, a.1, rect.left() + w[0] + w[1], true);
    put(&b.0, b.1, rect.left() + w[0] + w[1] + w[2], true);
}

/// Carte « Statistiques Precision Farming » de la fiche du champ : les compteurs que PF tient pour la parcelle (mod >= 1.3.5.0).
fn pf_stats_card(ui: &mut egui::Ui, lang: Lang, units: &crate::units::Units, stats: &Value) {
    let period = stats.get("period").unwrap_or(&Value::Null);
    let total = stats.get("total").unwrap_or(&Value::Null);
    if !period.is_object() && !total.is_object() {
        return;
    }
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr(lang, "fields.stats.title")).strong());
        help(ui, tr(lang, "fields.stats.help"));
    });
    ui.add_space(2.0);
    let full = ui.available_width();
    let w = [full * 0.38, full * 0.31, full * 0.31];
    let (faint, muted_c, text_c) = (pal().faint, pal().muted, pal().text);
    stat_cells(ui, w, 11.0, ("", muted_c), (tr(lang, "fields.stats.current").to_string(), muted_c), (tr(lang, "fields.stats.since_start").to_string(), muted_c));
    for (key, label, fmt) in PF_STAT_ROWS {
        let (p, t) = (f(period, key), f(total, key));
        if p.abs() < 0.005 && t.abs() < 0.005 && !PF_STAT_ALWAYS.contains(key) {
            continue;
        }
        let mut b = stat_text(lang, units, *fmt, t);
        if *key == "soilSampleCosts" {
            let n = f(total, "numSoilSamples");
            if n >= 1.0 {
                b = format!("{} · {}", fmt_int(lang, n), b);
            }
        }
        let col = |txt: &str| if txt.starts_with('—') { faint } else { text_c };
        let pt = stat_text(lang, units, *fmt, p);
        let (cp, cb) = (col(&pt), col(&b));
        stat_cells(ui, w, 12.0, (tr(lang, label), muted_c), (pt, cp), (b, cb));
    }
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut FieldsState) -> FieldsAction {
    let mut act = FieldsAction::default();
    if let Some(save) = snap.save.as_deref() {
        super::source::ground_notes(ui, lang, snap, save, true);
        // rien de lisible : des zéros se liraient comme « aucun champ »
        if save.ground.no_fields || (snap.fields().is_empty() && save.ground.unread > 0) {
            return act;
        }
        ui.add_space(8.0);
    }
    let rows = build_rows(snap, &hist.ignored, settings);
    let units = crate::units::Units::new(snap, settings);
    let pf_mode = rows.iter().any(|r| r.pf.is_some());
    let rules = &settings.rules;
    let rules_json = snap.data("rules");
    let lime_max = rules_json.get("limits").map(|l| f(l, "LIME_LEVEL")).filter(|m| *m > 0.0).unwrap_or(3.0);
    let spray_max = rules_json.get("limits").map(|l| f(l, "SPRAY_LEVEL")).filter(|m| *m > 0.0).unwrap_or(2.0).max(rows.iter().map(|r| r.spray).fold(0.0, f64::max).ceil());

    // --- KPI ---
    let total = rows.len();
    let growing = rows.iter().filter(|r| matches(r, Filter::Growing, rules)).count();
    let empty = rows.iter().filter(|r| (r.empty || r.cut) && !r.pasture).count();
    let pastures = rows.iter().filter(|r| r.pasture).count();
    let ready = rows.iter().filter(|r| r.state == St::Ready).count();
    let weeds_n = rows.iter().filter(|r| matches(r, Filter::Weeds, rules)).count();
    let analysed = rows.iter().filter(|r| r.pf.as_ref().map(|p| p.analysed()).unwrap_or(false)).count();
    let low_ph = rows.iter().filter(|r| matches(r, Filter::LowPh, rules)).count();
    let need_lime = rows.iter().filter(|r| !r.pasture && !r.plantation && r.pf.is_none() && r.lime < LIME_LOW).count();
    // Precision Farming actif mais illisible : pas un champ à 0 % analysé
    let unread = rows.iter().any(|r| r.pf.as_ref().is_some_and(|p| p.unread));
    let soiled = || rows.iter().filter(|r| !r.pasture && !r.plantation);
    let lime_avg = if total > 0 { soiled().map(|r| r.lime).sum::<f64>() / soiled().count().max(1) as f64 } else { 0.0 };

    layout::kpis(ui, 4, |i, ui| match i {
        0 => kpi(ui, tr(lang, "fields.kpi.growing"), &format!("{growing} / {total}"), &trf(lang, "fields.kpi.growing_detail", &[("empty", &empty), ("pastures", &pastures)]), pal().muted, pal().text),
        1 => kpi(ui, tr(lang, "fields.kpi.ready"), &ready.to_string(), &trf(lang, "fields.kpi.ready_detail", &[("n", &pastures)]), pal().muted, if ready > 0 { pal().green } else { pal().text }),
        2 if unread => kpi(ui, tr(lang, "fields.kpi.low_ph"), "—", tr(lang, "source.pf_unread"), pal().muted, pal().text),
        3 if unread => kpi(ui, tr(lang, "fields.kpi.analysed"), "—", tr(lang, "source.pf_unread"), pal().muted, pal().text),
        2 => {
            if pf_mode {
                kpi(ui, tr(lang, "fields.kpi.low_ph"), &trf(lang, "fields.n_fields", &[("n", &low_ph)]), &trf(lang, "fields.kpi.low_ph_detail", &[("n", &analysed)]), pal().orange, if low_ph > 0 { pal().orange } else { pal().text })
            } else {
                kpi(ui, tr(lang, "fields.kpi.lime"), &trf(lang, "fields.n_fields", &[("n", &need_lime)]), &trf(lang, "fields.kpi.lime_detail", &[("avg", &fmt_dec(lang, lime_avg, 1)), ("max", &(lime_max as i64))]), pal().orange, if need_lime > 0 { pal().orange } else { pal().text })
            }
        }
        _ => {
            if pf_mode {
                let unanalysed = rows.iter().filter(|r| !r.pasture && r.pf.as_ref().map(|p| !p.analysed()).unwrap_or(false)).count();
                kpi(ui, tr(lang, "fields.kpi.analysed"), &format!("{analysed} / {}", rows.iter().filter(|r| !r.plantation).count()), &if unanalysed > 0 { trf(lang, "fields.kpi.unanalysed", &[("n", &unanalysed)]) } else { tr(lang, "fields.kpi.all_analysed").to_string() }, pal().orange, pal().text)
            } else {
                kpi(ui, tr(lang, "fields.weeds.title"), &trf(lang, "fields.n_fields", &[("n", &weeds_n)]), &trf(lang, "fields.kpi.weeds_detail", &[("pct", &format!("{:.0}", rules.weeds_pct))]), pal().orange, if weeds_n > 0 { pal().orange } else { pal().text })
            }
        }
    });
    ui.add_space(16.0);

    // --- tableau + fiche ---
    layout::master_detail(ui, |i, ui, stacked| {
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
                    chip(ui, Filter::All, trf(lang, "fields.filter.all", &[("n", &total)]));
                    chip(ui, Filter::Growing, trf(lang, "fields.filter.growing", &[("n", &growing)]));
                    chip(ui, Filter::Empty, trf(lang, "fields.filter.empty", &[("n", &empty)]));
                    chip(ui, Filter::Ready, trf(lang, "fields.filter.ready", &[("n", &ready)]));
                    chip(ui, Filter::Pasture, trf(lang, "fields.filter.pasture", &[("n", &pastures)]));
                    if pf_mode {
                        chip(ui, Filter::LowPh, trf(lang, "fields.filter.low_ph", &[("n", &low_ph)]));
                        chip(ui, Filter::Unanalysed, trf(lang, "fields.filter.unanalysed", &[("n", &rows.iter().filter(|r| matches(r, Filter::Unanalysed, rules)).count())]));
                    } else {
                        chip(ui, Filter::NeedLime, trf(lang, "fields.filter.lime", &[("n", &need_lime)]));
                    }
                    chip(ui, Filter::Weeds, trf(lang, "fields.filter.weeds", &[("n", &weeds_n)]));
                });
                ui.add_space(8.0);

                let mut shown: Vec<&Row> = rows.iter().filter(|r| matches(r, st.filter, rules)).collect();
                shown.sort_by(|a, b2| {
                    let (ka, kb) = (sort_value(a, st.sort), sort_value(b2, st.sort));
                    let o = ka.0.cmp(&kb.0).then(ka.1.partial_cmp(&kb.1).unwrap_or(std::cmp::Ordering::Equal));
                    if st.asc { o } else { o.reverse() }
                });
                let heads: Vec<(Col, &str)> = if pf_mode {
                    vec![(Col::Id, tr(lang, "fields.col.field")), (Col::Area, tr(lang, "fields.col.area")), (Col::Crop, tr(lang, "fields.col.crop")), (Col::Growth, tr(lang, "fields.col.growth")), (Col::Nitrogen, tr(lang, "fields.col.nitrogen")), (Col::Ph, "pH"), (Col::Soil, tr(lang, "fields.col.soil")), (Col::Weed, tr(lang, "fields.col.weed")), (Col::State, tr(lang, "fields.col.state"))]
                } else {
                    vec![(Col::Id, tr(lang, "fields.col.field")), (Col::Area, tr(lang, "fields.col.area")), (Col::Crop, tr(lang, "fields.col.crop")), (Col::Growth, tr(lang, "fields.col.growth")), (Col::Lime, tr(lang, "fields.col.lime")), (Col::Spray, tr(lang, "fields.col.spray")), (Col::Weed, tr(lang, "fields.col.weed")), (Col::State, tr(lang, "fields.col.state"))]
                };
                let kinds: Vec<Col> = heads.iter().map(|(c, _)| *c).collect();
                let area = |r: &Row| hectares(lang, r.v, "areaHa");
                let gap = ui.spacing().item_spacing.x;
                let spec: Vec<layout::Column> = heads
                    .iter()
                    .map(|(c, name)| {
                        // (part de la largeur, rang, contenu)
                        let (ratio, rank, content) = match c {
                            Col::Id => (0.8, 0, layout::widest(ui, rows.iter().map(|r| r.id.to_string()))),
                            Col::Area => (1.1, 4, layout::widest(ui, rows.iter().map(area))),
                            Col::Crop => (1.8, 0, 90.0),
                            Col::Growth => (1.4, 1, layout::widest(ui, [tr(lang, "fields.cell.harvested").to_string()]).max(54.0 + gap + layout::widest(ui, ["88/88".to_string()]))),
                            Col::Nitrogen => (1.3, 3, 40.0 + gap + layout::widest(ui, ["888".to_string()])),
                            Col::Ph => (0.9, 2, layout::widest(ui, ["8,88".to_string()])),
                            Col::Soil => (1.4, 6, layout::widest(ui, (1..=4).map(|n| soil_name(lang, n).to_string()))),
                            Col::Lime => (1.3, 2, 18.0 * lime_max.ceil() as f32),
                            Col::Spray => (1.3, 3, 18.0 * spray_max.ceil() as f32),
                            Col::Weed => (1.9, 5, 88.0),
                            Col::State => (1.3, 0, layout::widest_tag(ui, rows.iter().map(|r| state_style(lang, r.state).0))),
                        };
                        column(ui, name, ratio, rank, content)
                    })
                    .collect();
                let cols = layout::columns(ui, &spec);
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let sorts: Vec<(&str, Option<Option<bool>>)> = heads.iter().map(|(col, name)| (*name, Some(sorted(*col)))).collect();
                let mut clicked = layout::hidden_sorts(ui, lang, &cols, &sorts);
                let fit = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, if pf_mode { 122.0 } else { 90.0 }, stacked);
                let per_page = if shown.len() <= fit { shown.len().max(1) } else { fit };
                let pages = shown.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);
                table_header(ui, &cols.widths, |k, ui| {
                    let (col, name) = heads[cols.show[k]];
                    if sort_header(ui, name, sorted(col)) {
                        clicked = Some(cols.show[k]);
                    }
                });
                if let Some((col, _)) = clicked.map(|i| heads[i]) {
                    st.asc = if st.sort == col { !st.asc } else { !matches!(col, Col::Area | Col::Growth | Col::Lime | Col::Spray | Col::Nitrogen | Col::Ph | Col::Weed) };
                    st.sort = col;
                }
                for r in shown.iter().skip(st.page * per_page).take(per_page) {
                    let sel = st.selected.as_deref() == Some(r.id);
                    let pfv = r.pf.as_ref().filter(|p| p.analysed() && (!r.pasture || p.nitrogen > 0.0));
                    let resp = table_row(ui, &cols.widths, ROW_H, sel, |k, ui| match kinds[cols.show[k]] {
                        Col::Nitrogen | Col::Ph | Col::Soil | Col::Lime | Col::Spray if r.plantation => {
                            ui.label(muted("—"));
                        }
                        Col::Id => cell_text(ui, RichText::new(r.id).size(12.5).strong()),
                        Col::Area => cell_text(ui, RichText::new(area(r)).size(12.0)),
                        Col::Crop => cell_text(ui, RichText::new(if r.empty { tr(lang, "fields.cell.empty") } else { r.crop }).size(12.0).color(if r.empty { pal().muted } else { pal().text })),
                        Col::Growth => {
                            if r.empty || r.unsure {
                                ui.label(muted("—"));
                            } else if r.cut {
                                ui.label(muted(tr(lang, "fields.cell.harvested")));
                            } else {
                                bar(ui, (r.gs / r.gmax).min(1.0) as f32, if r.ready { pal().green } else if r.pasture { pal().blue } else { pal().accent }, 54.0);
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
                            Some(p) => cell_text(ui, RichText::new(fmt_dec(lang, p.ph, 2)).size(12.0).color(if rules.ph_low(p.ph, p.ph_target) { pal().orange } else { pal().text })),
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
                                weed_bar(ui, lang, &r.wd, 84.0, 10.0, !r.unsure && rules.weeds_warn(r.v, &r.wd));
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
                        layout::reveal_detail(ui.ctx());
                    }
                }
                if !stacked {
                    pin_footer(ui, if pf_mode { 70.0 } else { 36.0 });
                }
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 { trf(lang, "fields.pager.range", &[("from", &(st.page * per_page + 1)), ("to", &((st.page + 1) * per_page).min(shown.len())), ("total", &shown.len())]) } else { trf(lang, "fields.n_fields", &[("n", &shown.len())]) }));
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
                if pf_mode && !unread {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr(lang, "fields.table.pf_note")).size(11.0).color(pal().faint));
                }
            });
        } else {
            // --- fiche du champ ---
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let sel = st.selected.as_deref().and_then(|id| rows.iter().find(|r| r.id == id));
                let Some(r) = sel else {
                    ui.label(muted(tr(lang, "fields.card.hint")));
                    return;
                };
                let title = if r.plantation { "fields.card.title_plantation" } else { "fields.card.title_field" };
                let title = format!("{}{}", trf(lang, title, &[("id", &r.id)]), if r.empty { String::new() } else { format!(" · {}", r.crop) });
                layout::lead(ui, None, RichText::new(title).strong(), |ui| state_tag(ui, lang, r.state));
                ui.add_space(6.0);
                if r.unsure {
                    kv(ui, tr(lang, "fields.card.growth"), tr(lang, "fields.state.unsure"), pal().muted);
                } else if r.cut && !r.empty {
                    kv(ui, tr(lang, "fields.card.growth"), tr(lang, "fields.card.stubble"), pal().muted);
                } else if !r.empty {
                    layout::pair(ui, muted(tr(lang, "fields.card.growth")), RichText::new(trf(lang, "fields.card.stage", &[("stage", &(r.gs as i64)), ("max", &(r.gmax as i64))])).size(12.0).strong());
                    bar(ui, (r.gs / r.gmax).min(1.0) as f32, if r.ready { pal().green } else { pal().accent }, ui.available_width());
                    ui.add_space(4.0);
                }
                if r.plantation {
                    kv(ui, tr(lang, "fields.card.parcel_area"), format!("{} ha", fmt_dec(lang, r.area, 2)), pal().text);
                    ui.add_space(6.0);
                    ui.label(muted(tr(lang, "fields.card.plantation_note")));
                    return;
                }
                kv(ui, tr(lang, "fields.card.area"), if r.v.get("areaHa").is_none() { "—".to_string() } else { trf(lang, "fields.card.area_value", &[("area", &fmt_dec(lang, r.area, 2)), ("field", &fmt_dec(lang, f(r.v, "fieldAreaHa"), 2))]) }, pal().text);
                let soil = r.v.get("soil").unwrap_or(&Value::Null);
                if r.pf.as_ref().is_some_and(|p| p.unread) {
                    kv(ui, tr(lang, "fields.card.nitrogen_ph_soil"), tr(lang, "source.pf_unread"), pal().muted);
                } else if let Some(p) = &r.pf {
                    if p.analysed() {
                        let target = n_target(r.crop_key, p.soil);
                        kv(ui, tr(lang, "fields.card.nitrogen"), match target { Some(t) => format!("{:.0} / {:.0} kg/ha", p.nitrogen, t), None => format!("{:.0} kg/ha", p.nitrogen) }, n_color(p.nitrogen, target));
                        kv(ui, "pH", match p.ph_target { Some(t) => trf(lang, "fields.card.ph_value", &[("value", &fmt_dec(lang, p.ph, 2)), ("target", &fmt_dec(lang, t, 2))]), None => fmt_dec(lang, p.ph, 2) }, if rules.ph_low(p.ph, p.ph_target) { pal().orange } else { pal().text });
                        kv(ui, tr(lang, "fields.card.soil_type"), soil_name(lang, p.soil), pal().text);
                    } else {
                        kv(ui, tr(lang, "fields.card.nitrogen_ph_soil"), tr(lang, "fields.card.not_analysed"), pal().muted);
                    }
                    kv(ui, tr(lang, "fields.card.soil_samples"), trf(lang, "fields.card.sampled", &[("pct", &format!("{:.0}", p.sampled * 100.0))]), if p.analysed() { pal().green } else { pal().orange });
                    // rendement de la dernière récolte et taux de semis (mod >= 0.8) : lus sans analyse du sol
                    let pfv = r.v.get("pf").unwrap_or(&Value::Null);
                    match pfv.get("yield").and_then(Value::as_f64) {
                        Some(y) => kv(ui, tr(lang, "fields.card.yield"), trf(lang, "fields.card.yield_value", &[("pct", &fmt_dec(lang, y, 1))]), if y >= 100.0 { pal().green } else if y < 85.0 { pal().orange } else { pal().text }),
                        None => kv(ui, tr(lang, "fields.card.yield"), tr(lang, "fields.card.no_harvest"), pal().muted),
                    }
                    match pfv.get("seedRate").and_then(Value::as_f64) {
                        Some(r) => kv(ui, tr(lang, "fields.card.seed_rate"), super::map_layers::seed_name(lang, r as u8), pal().text),
                        None => kv(ui, tr(lang, "fields.card.seed_rate"), tr(lang, "fields.card.no_sowing"), pal().muted),
                    }
                } else {
                    kv(ui, tr(lang, "fields.card.lime"), format!("{} / {}", fmt_dec(lang, r.lime, 1), lime_max as i64), if r.lime < LIME_LOW { pal().orange } else { pal().text });
                    let sp = spray_name(lang, s(r.v, "sprayTypeName"));
                    kv(ui, tr(lang, "fields.card.fertilizer"), format!("{} / {}{}", fmt_dec(lang, r.spray, 1), spray_max as i64, if sp.is_empty() { String::new() } else { format!(" · {sp}") }), pal().text);
                }
                kv(ui, tr(lang, "fields.card.plowing"), if f(soil, "plow") >= 0.5 { tr(lang, "fields.card.done") } else { tr(lang, "fields.card.to_do") }, pal().text);
                kv(ui, tr(lang, "fields.card.mulched"), format!("{:.0}{pc}", f(soil, "mulch") * 100.0, pc = percent(lang)), pal().text);
                kv(ui, tr(lang, "fields.card.roller"), format!("{:.0}{pc}", f(soil, "roller") * 100.0, pc = percent(lang)), pal().text);
                if r.weeds_na {
                    kv(ui, tr(lang, "fields.weeds.title"), tr(lang, "fields.card.weeds_na"), pal().muted);
                } else if r.wd.active >= 0.05 {
                    kv(ui, tr(lang, "fields.weeds.title"), format!("{:.0}{pc} · {}", r.wd.active * 100.0, weed_level_name(lang, r.wd.dominant), pc = percent(lang)), if !r.unsure && rules.weeds_warn(r.v, &r.wd) { pal().orange } else { pal().text });
                } else if r.wd.treated < 0.05 {
                    kv(ui, tr(lang, "fields.weeds.title"), tr(lang, "fields.card.weeds_none"), pal().green);
                }
                if !r.weeds_na && r.wd.active + r.wd.treated >= 0.01 {
                    ui.add_space(2.0);
                    weed_bar(ui, lang, &r.wd, ui.available_width(), 12.0, false);
                    ui.add_space(2.0);
                    for (i, p) in weed_parts(&r.wd).iter().enumerate() {
                        if *p >= 0.005 {
                            kv(ui, weed_part_name(lang, i), format!("{:.0}{pc}", p * 100.0, pc = percent(lang)), WEED_COLORS[i]);
                        }
                    }
                }
                kv(ui, tr(lang, "fields.card.stones"), format!("{} / 3", fmt_dec(lang, f(soil, "stone"), 1)), pal().text);
                kv(ui, tr(lang, "fields.card.sample_points"), fmt_int(lang, f(r.v, "samples")), pal().muted);
                if let Some(stats) = r.v.get("pfStats") {
                    pf_stats_card(ui, lang, &units, stats);
                }
                ui.add_space(10.0);
                if r.forced {
                    if button(ui, tr(lang, "fields.card.unset_pasture")).clicked() {
                        act.set_pasture = Some((r.id.to_string(), false));
                    }
                } else if r.pasture {
                    ui.label(muted(tr(lang, "fields.card.pasture_detected")));
                } else if button(ui, tr(lang, "fields.card.set_pasture")).clicked() {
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
    fn pf_stat_formats() {
        let u = crate::units::Units::new(&Snapshot::default(), &Settings::default());
        assert_eq!(stat_text(Lang::Fr, &u, StatFmt::Money, 4200.0), "4 200 €");
        assert_eq!(stat_text(Lang::Fr, &u, StatFmt::Liters, 872.5), "873 L");
        assert_eq!(stat_text(Lang::Fr, &u, StatFmt::Tonnes, 398.03), "398,0 t");
        // zéro = tiret (pas « 0 L »), y compris pour une quantité à fine échelle
        assert_eq!(stat_text(Lang::En, &u, StatFmt::Liters, 0.0), "—");
        assert_eq!(stat_text(Lang::En, &u, StatFmt::Qty("LIME"), 0.001), "—");
    }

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
    fn owned_vines_are_ready_to_harvest_without_soil_work() {
        let mut snap = Snapshot::default();
        let mut put = |name: &str, data: Value| {
            let json = serde_json::json!({"seq": 1, "data": data});
            snap.sections.insert(name.into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        };
        put("fields", serde_json::json!([{"id": "1", "areaHa": 1.0, "crop": "WHEAT", "growthState": 2, "maxHarvestState": 8, "soil": {"lime": 2.0}}]));
        put("farmlands", serde_json::json!({"farmlands": [{"id": 246, "areaHa": 1.22, "owned": true}, {"id": 247, "areaHa": 1.11, "owned": true}, {"id": 250, "areaHa": 1.0, "owned": false}]}));
        put("catalog", serde_json::json!({"fruitTypes": [{"index": 15, "name": "GRAPE", "title": "Raisin", "minHarvestState": 10, "maxHarvestState": 11, "cutState": 13, "witheredState": 14}]}));
        put("plantations", serde_json::json!({"plantations": [{"farmlandId": 246, "id": "246", "fruit": 15, "gs": 10}, {"farmlandId": 247, "id": "247", "fruit": 15, "gs": 13}, {"farmlandId": 250, "id": "250", "fruit": 15, "gs": 10}]}));
        crate::data::merge_plantations(&mut snap);
        let settings = Settings::default();
        let state: Vec<(String, St)> = build_rows(&snap, &[], &settings).iter().map(|r| (r.id.to_string(), r.state)).collect();
        assert_eq!(state.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["1", "246", "247"], "pas la parcelle d'un autre");
        assert_eq!((state[1].1, state[2].1), (St::Ready, St::Harvested));
        let alerts = crate::alerts::compute(&snap, &settings.rules, &[], &Default::default());
        assert_eq!(alerts.iter().filter(|a| a.kind == "harvest").map(|a| a.id.as_str()).collect::<Vec<_>>(), ["246"]);
        let tasks = crate::pages::todo::compute(&snap, &[], &settings);
        let vines: Vec<_> = tasks.iter().filter(|t| t.field == "246" || t.field == "247").collect();
        assert_eq!(vines.len(), 1, "ni chaux ni semis sur une vigne");
        assert!(vines[0].kind == crate::pages::todo::Kind::Harvest);
    }

    #[test]
    fn harvested_field_is_not_growing() {
        // champ 23 de l'export réel après la récolte : stade 11 sur un maximum de 8, `cut` vrai
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        let json = serde_json::json!({"seq":1,"data":[
            {"id":"23","areaHa":2.0,"crop":"WHEAT","cropTitle":"Blé","growthState":11,"maxState":8,"maxHarvestState":8,"cut":true,"harvestReady":false,"soil":{"weed":0.0,"lime":2.0},"x":0.0,"z":0.0}]});
        snap.write().unwrap().sections.insert("fields".into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        let g = snap.read().unwrap();
        let settings = Settings::default();
        let rows = build_rows(&g, &[], &settings);
        assert_eq!(rows[0].state, St::Harvested);
        assert!(!matches(&rows[0], Filter::Growing, &settings.rules) && matches(&rows[0], Filter::Empty, &settings.rules));
    }

    #[test]
    fn post_harvest_states_above_the_harvest_range() {
        // export réel du 21 déc. : blé au stade 10 (8 stades, flétri 9, coupé 11) et luzerne au stade 7 (4 stades), `cut` faux
        let v = |gs: u32, max: u32, cut: bool| serde_json::json!({"growthState": gs, "maxHarvestState": max, "cut": cut});
        assert!(past_harvest(&v(10, 8, false)) && past_harvest(&v(7, 4, false)) && past_harvest(&v(11, 8, true)));
        // en pousse, prêt (= dans la plage), ou maximum inconnu : pas « récolté »
        assert!(!past_harvest(&v(6, 8, false)) && !past_harvest(&v(8, 8, false)) && !past_harvest(&v(4, 4, false)) && !past_harvest(&v(5, 0, false)));
        // le blé au stade 9 (flétri) reste « Flétri » : `classify` teste `withered` avant `cut`
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        let json = serde_json::json!({"seq":1,"data":[
            {"id":"6","areaHa":2.0,"crop":"WHEAT","cropTitle":"Blé","growthState":10,"maxState":8,"maxHarvestState":8,"cut":false,"harvestReady":false,"soil":{"weed":0.0,"lime":2.0},"x":0.0,"z":0.0},
            {"id":"110","areaHa":1.0,"crop":"ALFALFA","cropTitle":"Luzerne","growthState":7,"maxState":4,"maxHarvestState":4,"cut":false,"harvestReady":false,"soil":{"weed":0.0,"lime":2.0},"x":0.0,"z":0.0},
            {"id":"7","areaHa":2.0,"crop":"WHEAT","cropTitle":"Blé","growthState":9,"maxState":8,"maxHarvestState":8,"cut":false,"withered":true,"harvestReady":false,"soil":{"weed":0.0,"lime":2.0},"x":0.0,"z":0.0}]});
        snap.write().unwrap().sections.insert("fields".into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        let g = snap.read().unwrap();
        let rows = build_rows(&g, &[], &Settings::default());
        assert_eq!((rows[0].state, rows[1].state, rows[2].state), (St::Harvested, St::Harvested, St::Withered));
    }

    #[test]
    fn real_fields_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        let g = snap.read().unwrap();
        let rows = build_rows(&g, &[], &Settings::default());
        assert_eq!(rows.iter().filter(|r| !r.plantation).count(), 30);
        for r in rows.iter().filter(|r| r.plantation) {
            println!("plantation {} {} {:.2} ha stade {} état {:?}", r.id, r.crop, r.area, r.gs, r.state);
        }
        let by = |st: St| rows.iter().filter(|r| r.state == st).count();
        println!("prêts {} pâturages {} vides {} herbes {} pH bas {} non analysés {} pousse {}", by(St::Ready), by(St::Pasture), by(St::Empty), by(St::Weeds), by(St::LowPh), by(St::Unanalysed), by(St::Growing));
        assert_eq!(by(St::Pasture), 1);
        assert!(rows.iter().find(|r| r.id == "136").unwrap().pasture);
        assert!(rows.iter().any(|r| r.pf.is_some()));
    }
}
