//! Écran « Stockage » : stock par produit (tous silos, bunkers, tas, hangars et palettes), valeur au meilleur prix,
//! filtre vendable / non vendable, évolution du stock du produit choisi, liste des silos.
use crate::alerts::silo_pct;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf, trn};
use crate::layout::{self, column};
use crate::settings::{Lang, Settings};
use crate::theme::*;
use crate::units::Units;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;
use std::collections::HashMap;

const ROW_H: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Name,
    Qty,
    Price,
    Buyer,
    Value,
    Trend,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Cereals,
    Fodder,
    Dairy,
    Sellable,
    NotSellable,
}

pub struct StorageState {
    pub sort: Col,
    pub asc: bool,
    pub filter: Filter,
    pub selected: Option<String>,
    pub page: usize,
}

impl Default for StorageState {
    fn default() -> Self {
        Self { sort: Col::Value, asc: false, filter: Filter::All, selected: None, page: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Trend {
    None,
    Falling,
    Stable,
    Climbing,
    /// « grande demande » du jeu : prix gonflé pour un temps limité
    Demand,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Silo,
    Bales,
    Pallets,
}

#[derive(Clone, Debug)]
pub struct Stock {
    /// clé de ligne : « WHEAT|silo »
    pub key: String,
    pub fill: String,
    pub title: String,
    pub source: Source,
    pub liters: f64,
    /// € par litre au meilleur acheteur
    pub price: Option<f64>,
    /// prix estimé (d'après une sauvegarde)
    pub approx: bool,
    pub buyer: String,
    pub trend: Trend,
    pub value: f64,
}

impl Stock {
    pub fn sellable(&self) -> bool {
        self.price.map(|p| p > 0.0).unwrap_or(false)
    }
}

pub fn category(fill: &str) -> Filter {
    let f = fill;
    if f.contains("MILK") || f.contains("CHEESE") || f.contains("BUTTER") || f.contains("CREAM") || f.contains("YOGHURT") || f.contains("YOGURT") {
        Filter::Dairy
    } else if f.contains("SILAGE") || f.contains("STRAW") || f.contains("GRASS") || f.contains("HAY") || f.contains("ALFALFA") || f.contains("CLOVER") || f.contains("FORAGE") || f.contains("TMR") || f.contains("MIXED") {
        Filter::Fodder
    } else if matches!(f, "WHEAT" | "BARLEY" | "OAT" | "CANOLA" | "SORGHUM" | "MAIZE" | "SOYBEAN" | "SUNFLOWER" | "RICE" | "RICELONGGRAIN" | "RYE" | "TRITICALE" | "SPELT" | "MUSTARD" | "PEA") {
        Filter::Cereals
    } else {
        Filter::All
    }
}

fn trend_of(t: &str) -> Trend {
    match t {
        "GREAT_DEMAND" => Trend::Demand,
        "CLIMBING" | "RISING" => Trend::Climbing,
        "FALLING" => Trend::Falling,
        "STABLE" => Trend::Stable,
        _ => Trend::None,
    }
}

/// Stock par produit et par source (silos/bunkers/tas, balles en hangar, palettes), avec le meilleur prix du marché.
pub fn build(snap: &Snapshot) -> Vec<Stock> {
    let storage = snap.data("storage");
    let market = snap.data("market");
    let mut best: HashMap<&str, (f64, &str)> = HashMap::new();
    let mut guessed: std::collections::HashSet<&str> = Default::default();
    for m in arr(market, "fillTypes") {
        best.insert(s(m, "fillType"), (f(m, "bestPrice"), s(m, "bestStation")));
        if b(m, "approx") {
            guessed.insert(s(m, "fillType"));
        }
    }
    // tendance du meilleur acheteur
    let mut trends: HashMap<(&str, &str), Trend> = HashMap::new();
    for st in arr(market, "stations") {
        for ft in arr(st, "fillTypes") {
            trends.insert((s(st, "name"), s(ft, "fillType")), trend_of(s(ft, "trend")));
        }
    }
    let mut acc: HashMap<(String, u8), (String, f64)> = HashMap::new();
    let mut add = |fill: &str, title: &str, source: Source, liters: f64| {
        if liters <= 0.0 || fill.is_empty() {
            return;
        }
        let e = acc.entry((fill.to_string(), source as u8)).or_insert((title.to_string(), 0.0));
        e.1 += liters;
    };
    for si in arr(storage, "silos") {
        let src = if s(si, "kind") == "objectStorage" { Source::Bales } else { Source::Silo };
        for c in arr(si, "contents") {
            add(s(c, "fillType"), s(c, "title"), src, f(c, "level"));
        }
    }
    for p in arr(storage, "pallets") {
        add(s(p, "fillType"), s(p, "title"), Source::Pallets, f(p, "level"));
    }
    for b in arr(storage, "bales") {
        add(s(b, "fillType"), s(b, "title"), Source::Bales, f(b, "level"));
    }
    let mut out: Vec<Stock> = acc
        .into_iter()
        .map(|((fill, src), (title, liters))| {
            let source = match src {
                0 => Source::Silo,
                1 => Source::Bales,
                _ => Source::Pallets,
            };
            let (price, buyer) = match best.get(fill.as_str()) {
                Some((p, st)) if *p > 0.0 => (Some(*p), st.to_string()),
                _ => (None, String::new()),
            };
            let trend = trends.get(&(buyer.as_str(), fill.as_str())).copied().unwrap_or(Trend::None);
            let value = price.map(|p| p * liters).unwrap_or(0.0);
            let approx = guessed.contains(fill.as_str());
            Stock { key: format!("{fill}|{}", src), fill, title, source, liters, price, approx, buyer, trend, value }
        })
        .collect();
    out.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal).then(a.title.cmp(&b.title)));
    out
}

fn display_name(lang: Lang, r: &Stock) -> String {
    match r.source {
        Source::Silo => r.title.clone(),
        Source::Bales => trf(lang, "storage.name_bales", &[("title", &r.title)]),
        Source::Pallets => trf(lang, "storage.name_pallets", &[("title", &r.title)]),
    }
}

fn trend_style(lang: Lang, t: Trend) -> Option<(&'static str, Color32)> {
    Some(match t {
        Trend::Demand => (tr(lang, "storage.great_demand"), pal().accent),
        Trend::Climbing => (tr(lang, "storage.rising_tag"), pal().green),
        Trend::Falling => (tr(lang, "storage.falling_tag"), pal().red),
        Trend::Stable => (tr(lang, "storage.stable_tag"), pal().muted),
        Trend::None => return None,
    })
}

fn trend_tag(ui: &mut egui::Ui, lang: Lang, t: Trend) {
    match trend_style(lang, t) {
        Some((text, color)) => tag(ui, text, color),
        None => {
            ui.label(muted("—"));
        }
    }
}

/// Titre de la courbe : le total de toutes les sources du produit (c'est ce qui est enregistré), pas celui de la ligne choisie (balles, palettes).
fn trend_title(lang: Lang, r: &Stock) -> String {
    trf(lang, "storage.trend_title", &[("title", &r.title.to_uppercase())])
}

/// État d'un silo-couloir, tel que le mod l'exporte : FILL (remplissage), CLOSED (couvert, en fermentation), FERMENTED (prêt à ouvrir), DRAIN (ouvert).
fn silo_state_label(lang: Lang, si: &Value) -> Option<(String, Color32)> {
    if s(si, "kind") != "bunkerSilo" {
        return None;
    }
    match s(si, "state") {
        "FILL" => Some((tr(lang, "storage.filling").to_string(), pal().accent)),
        "CLOSED" => {
            let pct = si.get("fermentingPct").and_then(Value::as_f64).map(|p| format!(" {:.0}{pc}", p.clamp(0.0, 100.0), pc = percent(lang))).unwrap_or_default();
            Some((trf(lang, "storage.fermenting", &[("pct", &pct)]), pal().blue))
        }
        "FERMENTED" => Some((tr(lang, "storage.ready_to_open").to_string(), pal().green)),
        "DRAIN" => Some((tr(lang, "storage.ready").to_string(), pal().green)),
        _ => None,
    }
}

/// Part remplie (0..1) pour la barre d'un stockage ; `None` sans capacité connue (silo-couloir : le mod n'en exporte pas), donc pas de barre.
/// Une donnée incohérente (plus de 100 %) reste affichée pleine.
fn fill_frac(si: &Value) -> Option<f32> {
    if f(si, "capacity") <= 0.0 {
        return None;
    }
    Some(silo_pct(si).map(|p| (p / 100.0) as f32).unwrap_or(1.0).clamp(0.0, 1.0))
}

/// Le contenu d'un stockage d'après une sauvegarde : ce que ni elle ni la fiche ne donnent est dit, jamais remplacé par 0.
fn saved_fill(lang: Lang, units: &Units, si: &Value) -> String {
    if b(si, "unknown") {
        return tr(lang, "source.unknown_qty").into();
    }
    let known = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64).filter(|c| *c > 0.0);
    let contents = arr(si, "contents");
    let room = known(si, "capacity");
    if s(si, "kind") == "objectStorage" {
        let stored = fmt_int(lang, f(si, "stored"));
        return match room {
            Some(room) => trf(lang, "storage.object_fill", &[("stored", &stored), ("capacity", &fmt_int(lang, room))]),
            None => trf(lang, "source.objects", &[("n", &stored)]),
        };
    }
    let qty = |v: f64| match contents {
        [only] => units.qty(lang, s(only, "fillType"), v),
        _ => units.liters(lang, v),
    };
    let total: f64 = contents.iter().map(|c| f(c, "level")).sum();
    let room = if let [only] = contents { known(only, "capacity").or(room) } else { room };
    match room {
        _ if total <= 0.0 => tr(lang, "storage.empty").into(),
        // silo-couloir sans fiche : ce volume n'est pas dans le tableau des produits
        _ if contents.iter().any(|c| s(c, "fillType").is_empty()) => format!("{} · {}", qty(total), tr(lang, "source.unknown_product").to_lowercase()),
        Some(room) => format!("{} / {}", qty(total), qty(room)),
        None => qty(total),
    }
}

/// Contenu ou capacité inconnus : ce stockage ne peut pas compter parmi les « presque pleins ». Un silo-couloir n'a jamais de capacité.
fn unmeasured(si: &Value) -> bool {
    b(si, "unknown") || (s(si, "kind") != "bunkerSilo" && si.get("capacity").and_then(Value::as_f64).is_none_or(|c| c <= 0.0))
}

/// Au-dessus de l'écran, d'après une sauvegarde : ce qui manque, et pourquoi.
fn saved_notes(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, silos: &[Value]) {
    let Some(save) = &snap.save else { return };
    for (missing, key) in [(save.no_animals, "source.no_silos"), (save.no_vehicles, "source.no_pallets"), (save.no_items, "source.no_bales")] {
        if missing {
            ui.add(egui::Label::new(RichText::new(tr(lang, key)).size(12.0).color(pal().orange)).wrap());
        }
    }
    super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Sites, crate::save::Cut::Stocks]);
    super::source::sheet_notes(ui, super::source::missing_sheets(lang, &silos.iter().collect::<Vec<_>>(), super::source::WORKS_NOTES));
    if silos.iter().any(|si| s(si, "kind") == "manureHeap") {
        ui.add(egui::Label::new(muted(tr(lang, "source.manure_hint"))).wrap());
    }
    ui.add_space(8.0);
}

/// Balles ou palettes au sol, sur une ligne : « Foin 23 · Paille 2 ».
fn on_ground(ui: &mut egui::Ui, title: &str, groups: &[Value]) {
    if !groups.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new(title).size(10.0).color(pal().faint).strong());
        let line = groups.iter().map(|p| format!("{} {}", s(p, "title"), f(p, "count") as i64)).collect::<Vec<_>>().join(" · ");
        ui.label(muted(line));
    }
}

fn sort_cmp(a: &Stock, b: &Stock, col: Col, units: &Units) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    match col {
        Col::Name => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
        Col::Qty => a.liters.partial_cmp(&b.liters).unwrap_or(Equal),
        Col::Price => a.price.map(|p| units.price_value(&a.fill, p)).unwrap_or(-1.0).partial_cmp(&b.price.map(|p| units.price_value(&b.fill, p)).unwrap_or(-1.0)).unwrap_or(Equal),
        Col::Buyer => a.buyer.to_lowercase().cmp(&b.buyer.to_lowercase()),
        Col::Value => a.value.partial_cmp(&b.value).unwrap_or(Equal),
        Col::Trend => a.trend.cmp(&b.trend),
    }
}

fn matches(r: &Stock, f: Filter) -> bool {
    match f {
        Filter::All => true,
        Filter::Sellable => r.sellable(),
        Filter::NotSellable => !r.sellable(),
        c => category(&r.fill) == c,
    }
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut StorageState) {
    let units = Units::new(snap, settings);
    let rows = build(snap);
    let silos_v = crate::alerts::merged_silos(snap.data("storage"));
    let silos: &[Value] = &silos_v;
    let pallets = arr(snap.data("storage"), "pallets");
    // une sauvegarde ne donne pas les tendances, et sans ses points de vente ni prix, ni valeur, ni acheteur ; un produit sans prix n'y est
    // pas forcément « non vendable »
    let saved = snap.save.is_some();
    let priced = snap.save.as_ref().is_none_or(|v| !v.no_market);
    saved_notes(ui, snap, lang, silos);
    // fichiers absents ou illisibles : ce qu'ils contiennent n'est pas « 0 »
    let (no_silos, partial) = snap.save.as_ref().map_or((false, false), |v| (v.no_animals, v.no_animals || v.no_vehicles || v.no_items));
    if snap.save.as_ref().is_some_and(|v| v.no_animals && v.no_vehicles && v.no_items) {
        return;
    }

    let total_value: f64 = rows.iter().filter(|r| r.sellable()).map(|r| r.value).sum();
    let climbing: Vec<&Stock> = rows.iter().filter(|r| r.sellable() && matches!(r.trend, Trend::Climbing | Trend::Demand)).collect();
    let near_full = silos.iter().filter(|si| silo_pct(si).map(|p| p > settings.rules.silo_max).unwrap_or(false)).count();
    let n_silos = silos.iter().filter(|si| s(si, "kind") == "silo").count();
    let n_bunkers = silos.iter().filter(|si| s(si, "kind") == "bunkerSilo").count();
    let n_heaps = silos.iter().filter(|si| s(si, "kind") == "manureHeap").count();

    let blind = silos.iter().filter(|si| unmeasured(si)).count();
    layout::kpis(ui, 3, |i, ui| match i {
        0 if saved => {
            let products: std::collections::BTreeSet<&str> = rows.iter().map(|r| r.fill.as_str()).collect();
            let n = if partial { trf(lang, "source.at_least", &[("qty", &products.len())]) } else { products.len().to_string() };
            kpi_fit(ui, tr(lang, "source.stock_products"), &n, tr(lang, "source.at_save"), pal().muted, pal().text)
        }
        2 if no_silos => kpi_fit(ui, tr(lang, "storage.almost_full_silos"), "—", "", pal().muted, pal().text),
        1 if saved && priced => {
            let guess = rows.iter().any(|r| r.approx && r.sellable());
            let value = super::market::marked(guess, format!("{} €", fmt_int(lang, total_value)));
            let value = if partial { trf(lang, "source.at_least", &[("qty", &value)]) } else { value };
            kpi_fit(ui, tr(lang, "storage.value_best_price"), &value, &trf(lang, "storage.sellable_in_stock", &[("n", &rows.iter().filter(|r| r.sellable()).count())]), pal().accent, pal().text)
        }
        1 if saved => kpi_fit(ui, tr(lang, "storage.value_best_price"), "—", tr(lang, "source.prices_unread"), pal().muted, pal().text),
        2 if saved && blind > 0 => kpi_fit(ui, tr(lang, "storage.almost_full_silos"), &if blind == silos.len() { "—".into() } else { near_full.to_string() }, &trf(lang, "source.silos_blind", &[("n", &blind)]), pal().muted, if near_full > 0 { pal().orange } else { pal().text }),
        0 => kpi(ui, tr(lang, "storage.value_best_price"), &format!("{} €", fmt_int(lang, total_value)), &trf(lang, "storage.sellable_in_stock", &[("n", &rows.iter().filter(|r| r.sellable()).count())]), pal().accent, pal().text),
        1 => kpi(
            ui,
            tr(lang, "storage.rising_my_stock"),
            &trf(lang, "storage.products_count", &[("n", &climbing.len())]),
            &climbing.iter().take(3).map(|r| r.title.to_lowercase()).collect::<Vec<_>>().join(" · "),
            pal().green,
            pal().text,
        ),
        _ => kpi(
            ui,
            tr(lang, "storage.almost_full_silos"),
            &near_full.to_string(),
            &trf(lang, if near_full == 0 { "storage.no_silo_above" } else { "storage.above" }, &[("pct", &format!("{:.0}", settings.rules.silo_max))]),
            if near_full > 0 { pal().orange } else { pal().muted },
            if near_full > 0 { pal().orange } else { pal().text },
        ),
    });
    ui.add_space(16.0);

    let price = |r: &Stock| r.price.map(|p| super::market::marked(r.approx, units.price(lang, &r.fill, p))).unwrap_or("—".into());
    let value = |r: &Stock| if r.sellable() { super::market::marked(r.approx, format!("{} €", fmt_int(lang, r.value))) } else { "—".into() };
    let buyer = |r: &Stock| if r.sellable() { r.buyer.clone() } else { tr(lang, if saved { "source.no_buyer" } else { "storage.not_sellable" }).to_string() };
    // colonnes que le tableau n'a pas la place de montrer : la fiche les donne
    let mut hidden: Vec<Col> = Vec::new();
    layout::master_detail(ui, |i, ui, stacked| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let mut chip = |ui: &mut egui::Ui, f: Filter, label: &str| {
                        if chip(ui, st.filter == f, &label).clicked() {
                            st.filter = f;
                            st.page = 0;
                        }
                    };
                    chip(ui, Filter::All, tr(lang, "storage.filter_all"));
                    chip(ui, Filter::Cereals, tr(lang, "storage.filter_cereals"));
                    chip(ui, Filter::Fodder, tr(lang, "storage.filter_fodder"));
                    chip(ui, Filter::Dairy, tr(lang, "storage.filter_dairy"));
                    if priced {
                        chip(ui, Filter::Sellable, tr(lang, "storage.filter_sellable"));
                    }
                    if !saved {
                        chip(ui, Filter::NotSellable, tr(lang, "storage.filter_not_sellable"));
                    }
                });
                ui.add_space(8.0);

                if !priced && !matches!(st.sort, Col::Name | Col::Qty) {
                    // la valeur, tri d'origine, est inconnue
                    (st.sort, st.asc) = (Col::Qty, false);
                }
                let mut shown: Vec<&Stock> = rows.iter().filter(|r| matches(r, st.filter)).collect();
                shown.sort_by(|a, b| {
                    let o = sort_cmp(a, b, st.sort, &units);
                    if st.asc { o } else { o.reverse() }
                });
                let heads = [
                    (Col::Name, tr(lang, "storage.col_product")),
                    (Col::Qty, tr(lang, "storage.col_quantity")),
                    (Col::Price, tr(lang, "storage.col_price")),
                    (Col::Buyer, tr(lang, "storage.col_best_buyer")),
                    (Col::Value, tr(lang, "storage.col_value")),
                    (Col::Trend, tr(lang, "storage.col_trend")),
                ];
                // la tendance est la dernière
                let known = if !priced { 2 } else if saved { heads.len() - 1 } else { heads.len() };
                let cols = layout::columns(ui, &[
                    column(ui, heads[0].1, 2.2, 0, 110.0),
                    column(ui, heads[1].1, 1.2, 0, layout::widest(ui, rows.iter().map(|r| units.qty(lang, &r.fill, r.liters)))),
                    column(ui, heads[2].1, 1.7, 1, layout::widest(ui, rows.iter().map(price))),
                    column(ui, heads[3].1, 2.2, 3, 120.0),
                    column(ui, heads[4].1, 1.2, 0, layout::widest(ui, rows.iter().map(value))),
                    column(ui, heads[5].1, 1.0, 2, layout::widest_tag(ui, rows.iter().filter_map(|r| trend_style(lang, r.trend)).map(|t| t.0))),
                ][..known]);
                hidden = heads.iter().enumerate().take(known).filter(|(i, _)| cols.hides(*i)).map(|(_, h)| h.0).collect();
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let mut clicked = layout::hidden_sorts(ui, lang, &cols, &heads.map(|(col, name)| (name, Some(sorted(col))))[..known]);
                let fit = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, 96.0, stacked);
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
                    st.asc = if st.sort == col { !st.asc } else { matches!(col, Col::Name | Col::Buyer) };
                    st.sort = col;
                }
                for r in shown.iter().skip(st.page * per_page).take(per_page) {
                    let sel = st.selected.as_deref() == Some(r.key.as_str());
                    let resp = table_row(ui, &cols.widths, ROW_H, sel, |k, ui| match cols.show[k] {
                        0 => cell_text(ui, RichText::new(display_name(lang, r)).size(12.5).strong()),
                        1 => cell_text(ui, RichText::new(units.qty(lang, &r.fill, r.liters)).size(12.0)),
                        2 => match r.price {
                            Some(_) => cell_text(ui, RichText::new(price(r)).size(12.0)),
                            None => {
                                ui.label(muted("—"));
                            }
                        },
                        3 => {
                            if r.sellable() {
                                cell_text(ui, RichText::new(&r.buyer).size(12.0));
                            } else if layout::tight(ui) {
                                cell_text(ui, muted(buyer(r)));
                            } else {
                                ui.label(muted(buyer(r)));
                            }
                        }
                        4 => {
                            if r.sellable() {
                                cell_text(ui, RichText::new(value(r)).size(12.0).strong().color(pal().accent));
                            } else {
                                ui.label(muted("—"));
                            }
                        }
                        _ => trend_tag(ui, lang, r.trend),
                    });
                    if resp.clicked() {
                        st.selected = Some(r.key.clone());
                        layout::reveal_detail(ui.ctx());
                    }
                }
                if !stacked {
                    pin_footer(ui, 36.0);
                }
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 { trf(lang, "storage.page_range", &[("from", &(st.page * per_page + 1)), ("to", &((st.page + 1) * per_page).min(shown.len())), ("total", &shown.len())]) } else { trf(lang, "storage.products_count", &[("n", &shown.len())]) }));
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
                let sel = st.selected.as_deref().and_then(|k| rows.iter().find(|r| r.key == k)).or_else(|| rows.first());
                if let Some(r) = sel.filter(|_| !hidden.is_empty()) {
                    ui.add(egui::Label::new(RichText::new(display_name(lang, r)).strong()).wrap());
                    for (col, key, text) in [(Col::Price, "storage.col_price", price(r)), (Col::Buyer, "storage.col_best_buyer", buyer(r)), (Col::Trend, "storage.col_trend", trend_style(lang, r.trend).map_or("—", |t| t.0).to_string())] {
                        if hidden.contains(&col) {
                            layout::kv(ui, tr(lang, key), text, pal().text);
                        }
                    }
                    ui.add_space(10.0);
                }
                ui.label(RichText::new(tr(lang, "storage.silos_and_bunkers")).strong());
                if no_silos {
                    ui.label(muted("—"));
                } else {
                    ui.label(muted(trf(lang, "storage.silo_counts", &[("silos", &n_silos), ("bunkers", &n_bunkers), ("heaps", &n_heaps)])));
                }
                ui.add_space(6.0);
                // d'après une sauvegarde, l'évolution des stocks n'est pas enregistrée
                if let Some(r) = sel.filter(|_| !saved) {
                    ui.label(RichText::new(trend_title(lang, r)).size(10.0).color(pal().faint).strong());
                    let series: Vec<(f64, f64)> = hist.stock.get(&r.fill).map(|v| v.iter().map(|(h, l)| (*h, *l)).collect()).unwrap_or_default();
                    let fill = r.fill.clone();
                    crate::chart::line_chart(ui, lang, &series, 90.0, pal().green, &|v| units.qty(lang, &fill, v));
                    ui.add_space(6.0);
                }
                // empilée, la liste suit le défilement de la page
                let h = if stacked { f32::INFINITY } else { (ui.ctx().content_rect().bottom() - ui.cursor().top() - 70.0).max(160.0) };
                egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                    for si in silos {
                        let cap = f(si, "capacity");
                        let is_obj = s(si, "kind") == "objectStorage";
                        let contents = arr(si, "contents");
                        let total: f64 = if is_obj { f(si, "stored") } else { contents.iter().map(|c| f(c, "level")).sum() };
                        // un seul produit : sa capacité propre (un bâtiment peut en avoir une par produit) ; sinon la capacité du stockage
                        let single_cap = if contents.len() == 1 && f(&contents[0], "capacity") > 0.0 { f(&contents[0], "capacity") } else { cap };
                        let frac = fill_frac(si).filter(|_| !b(si, "unknown"));
                        let txt = if saved {
                            saved_fill(lang, &units, si)
                        } else if is_obj {
                            trf(lang, "storage.object_fill", &[("stored", &fmt_int(lang, total)), ("capacity", &fmt_int(lang, cap))])
                        } else if total <= 0.0 {
                            tr(lang, "storage.empty").to_string()
                        } else if contents.len() == 1 && single_cap <= 0.0 {
                            units.qty(lang, s(&contents[0], "fillType"), total)
                        } else if contents.len() == 1 {
                            format!("{} / {}", units.qty(lang, s(&contents[0], "fillType"), total), units.qty(lang, s(&contents[0], "fillType"), single_cap))
                        } else {
                            format!("{} / {}", units.liters(lang, total), units.liters(lang, cap))
                        };
                        let (name, state) = (RichText::new(s(si, "name")).size(12.5), silo_state_label(lang, si));
                        if layout::tight(ui) {
                            // le nom sur toute la largeur s'il le faut, l'état dessous
                            layout::pair(ui, name, muted(txt));
                            if let Some((txt, col)) = state {
                                tag(ui, &txt, col);
                            }
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(name);
                                if let Some((txt, col)) = state {
                                    tag(ui, &txt, col);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(muted(txt)));
                            });
                        }
                        if let Some(frac) = frac {
                            let col = if frac > 0.9 { pal().orange } else { pal().green };
                            bar(ui, frac, col, ui.available_width());
                        }
                        // jamais dans l'export du mod
                        let unread = f(si, "unread") as i64;
                        if unread > 0 {
                            ui.add(egui::Label::new(RichText::new(trn(lang, "source.unread_objects", unread, &[("n", &unread)])).size(11.0).color(pal().faint)).wrap());
                        }
                        ui.add_space(6.0);
                    }
                    on_ground(ui, tr(lang, "storage.pallets_on_ground"), pallets);
                    if saved {
                        let bales = arr(snap.data("storage"), "bales");
                        on_ground(ui, tr(lang, "source.bales_on_ground"), bales);
                        let fermenting: f64 = bales.iter().map(|b| f(b, "fermenting")).sum();
                        if fermenting > 0.0 {
                            ui.label(muted(trf(lang, "source.bales_fermenting", &[("n", &(fermenting as i64))])));
                        }
                    }
                });
            });
        }
    });
    let _ = fmt_dec(lang, 0.0, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert_eq!(category("WHEAT"), Filter::Cereals);
        assert_eq!(category("SILAGEMAIZE"), Filter::Fodder);
        assert_eq!(category("GOATMILK"), Filter::Dairy);
        assert_eq!(category("DRYGRASS_WINDROW"), Filter::Fodder);
        assert_eq!(category("DIESEL"), Filter::All);
    }

    /// Silo-couloir tel que le mod l'exporte : pas de capacité, états FILL / CLOSED / FERMENTED / DRAIN.
    #[test]
    fn bunker_silo_has_no_bar_and_shows_its_state() {
        let si = |state: &str| serde_json::json!({"kind": "bunkerSilo", "state": state, "fermentingPct": 42.4, "contents": [{"fillType": "SILAGE", "level": 900.0}]});
        assert_eq!(fill_frac(&si("FILL")), None);
        assert_eq!(fill_frac(&serde_json::json!({"kind": "bunkerSilo", "contents": []})), None, "vide : pas de barre pleine");
        let label = |l: Lang, st: &str| silo_state_label(l, &si(st)).map(|x| x.0);
        assert_eq!(label(Lang::Fr, "CLOSED").as_deref(), Some("Fermentation 42 %"));
        assert_eq!(label(Lang::En, "FERMENTED").as_deref(), Some("Ready to open"));
        assert_eq!(label(Lang::Fr, "FILL").as_deref(), Some("Remplissage"));
        assert_eq!(label(Lang::Fr, "DRAIN").as_deref(), Some("Prêt"));
        let silo = serde_json::json!({"kind": "silo", "state": "FILL", "capacity": 1000.0, "contents": [{"fillType": "WHEAT", "level": 250.0}]});
        assert_eq!(fill_frac(&silo), Some(0.25));
        assert!(silo_state_label(Lang::Fr, &silo).is_none());
    }

    /// D'après une sauvegarde, une quantité ou une capacité inconnue est dite, jamais écrite 0.
    #[test]
    fn a_saved_store_never_shows_an_unknown_as_zero() {
        let units = Units::new(&Snapshot::default(), &Settings::default());
        let text = |v: Value| saved_fill(Lang::Fr, &units, &v).replace('\u{a0}', " ");
        let wheat = serde_json::json!({"fillType": "WHEAT", "level": 500.0});
        let oat = serde_json::json!({"fillType": "OAT", "level": 100.0});
        assert_eq!(text(serde_json::json!({"kind": "manureHeap", "capacity": 9000.0, "unknown": true, "contents": []})), "quantité inconnue");
        assert_eq!(text(serde_json::json!({"kind": "silo", "capacity": 9000.0, "contents": [wheat]})), "500 L / 9 000 L");
        assert_eq!(text(serde_json::json!({"kind": "silo", "contents": [wheat]})), "500 L");
        assert_eq!(text(serde_json::json!({"kind": "silo", "contents": [wheat, oat]})), "600 L");
        assert_eq!(text(serde_json::json!({"kind": "silo", "contents": []})), "vide");
        assert_eq!(text(serde_json::json!({"kind": "bunkerSilo", "contents": [{"fillType": "", "level": 70.0}]})), "70 L · produit inconnu");
        assert_eq!(text(serde_json::json!({"kind": "objectStorage", "stored": 12, "contents": []})), "12 balles/palettes");
        assert_eq!(text(serde_json::json!({"kind": "objectStorage", "stored": 0, "capacity": 250.0, "contents": []})), "0 / 250 balles/palettes");
        assert!(unmeasured(&serde_json::json!({"kind": "silo", "contents": []})) && !unmeasured(&serde_json::json!({"kind": "bunkerSilo", "contents": []})));
        assert!(unmeasured(&serde_json::json!({"kind": "manureHeap", "capacity": 9000.0, "unknown": true})));
    }

    #[test]
    fn trend_title_says_it_is_the_total() {
        let r = Stock { key: "WHEAT|1".into(), fill: "WHEAT".into(), title: "Blé".into(), source: Source::Bales, liters: 1.0, price: None, approx: false, buyer: String::new(), trend: Trend::None, value: 0.0 };
        assert_eq!(trend_title(Lang::Fr, &r), "ÉVOLUTION — BLÉ (STOCK TOTAL)");
        assert_eq!(trend_title(Lang::En, &r), "TREND — BLÉ (TOTAL STOCK)");
    }

    #[test]
    fn real_storage_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        let g = snap.read().unwrap();
        let rows = build(&g);
        assert!(!rows.is_empty());
        let u = Units::new(&g, &Settings::default());
        let total: f64 = rows.iter().filter(|r| r.sellable()).map(|r| r.value).sum();
        println!("{} lignes, valeur {total:.0} €", rows.len());
        for r in rows.iter().take(14) {
            println!("{:28} {:>14} {:>18} {:28} {:>9.0} {:?}", display_name(Lang::Fr, r), u.qty(Lang::Fr, &r.fill, r.liters), r.price.map(|p| u.price(Lang::Fr, &r.fill, p)).unwrap_or("—".into()), r.buyer, r.value, r.trend);
        }
        println!("non vendables : {:?}", rows.iter().filter(|r| !r.sellable()).map(|r| r.title.clone()).collect::<Vec<_>>());
    }
}
