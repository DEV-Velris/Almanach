//! Écran « Marché » : prix par produit (meilleur acheteur, tendance, saison), fiche avec facteurs saisonniers, acheteurs, « attendre ou vendre ? ».
//! D'après une sauvegarde : pas de tendance, « ≈ » devant un prix estimé, et l'historique du jeu à la place des prix mesurés.
use crate::data::*;
use crate::i18n::{fmt_dec, fmt_int, tr, trf, trn};
use crate::layout::{self, column};
use crate::pages::storage::{self, Trend};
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
    Owned,
    Price,
    Buyer,
    Trend,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    MyStock,
    Cereals,
    Fodder,
    Dairy,
    Rising,
}

pub struct MarketState {
    pub sort: Col,
    pub asc: bool,
    pub filter: Filter,
    pub selected: Option<String>,
    pub page: usize,
}

impl Default for MarketState {
    fn default() -> Self {
        Self { sort: Col::Name, asc: true, filter: Filter::All, selected: None, page: 0 }
    }
}

struct Row<'a> {
    fill: &'a str,
    title: &'a str,
    best: f64,
    buyer: &'a str,
    trend: Trend,
    season: &'a [Value],
    base: f64,
    /// prix estimé, et prix de chaque mois gardé par le jeu : seulement d'après une sauvegarde
    approx: bool,
    history: &'a [Value],
}

/// Un prix, précédé de « ≈ » s'il est estimé.
pub fn marked(approx: bool, price: String) -> String {
    if approx { format!("≈ {price}") } else { price }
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

/// Une « grande demande » en cours : un acheteur paie un produit plus cher pour un temps limité.
#[derive(Debug, Clone, PartialEq)]
pub struct Demand {
    pub station: String,
    pub fill: String,
    pub title: String,
    /// € par litre chez cet acheteur
    pub price: f64,
    /// prix estimé (d'après une sauvegarde)
    pub approx: bool,
    /// multiplicateur de prix (mod >= 0.8.1 : lu dans `market.greatDemands`, nom du champ du jeu `demandMultiplier`) ; None si inconnu
    pub multiplier: Option<f64>,
    /// durée totale en heures de jeu (`demandDuration`, unité supposée) ; None si inconnue
    pub duration: Option<f64>,
    /// litres que tu as en stock de ce produit (silos, balles, palettes)
    pub stock: f64,
}

/// Les grandes demandes en cours, d'après la tendance `GREAT_DEMAND` de chaque acheteur (export de n'importe quelle version du mod) ;
/// multiplicateur et durée viennent de `market.greatDemands` quand le mod les exporte. Triées : produit en stock d'abord, puis prix.
pub fn great_demands(snap: &Snapshot) -> Vec<Demand> {
    let market = snap.data("market");
    let titles: HashMap<&str, &str> = arr(market, "fillTypes").iter().map(|m| (s(m, "fillType"), s(m, "title"))).collect();
    let raw = arr(market, "greatDemands");
    let stock = storage::build(snap);
    let mut out = Vec::new();
    for st in arr(market, "stations") {
        for ft in arr(st, "fillTypes") {
            if s(ft, "trend") != "GREAT_DEMAND" {
                continue;
            }
            let (name, fill) = (s(st, "name"), s(ft, "fillType"));
            let extra = raw.iter().find(|g| s(g, "station") == name && s(g, "fillType") == fill);
            let pos = |k: &str| extra.and_then(|g| g.get(k)).and_then(Value::as_f64).filter(|v| *v > 0.0);
            out.push(Demand {
                station: name.to_string(),
                fill: fill.to_string(),
                title: titles.get(fill).copied().filter(|t| !t.is_empty()).unwrap_or(fill).to_string(),
                price: f(ft, "price"),
                approx: b(ft, "approx"),
                multiplier: pos("demandMultiplier"),
                duration: pos("demandDuration"),
                stock: stock.iter().filter(|r| r.fill == fill).map(|r| r.liters).sum(),
            });
        }
    }
    out.sort_by(|a, b| (b.stock > 0.0).cmp(&(a.stock > 0.0)).then(b.price.partial_cmp(&a.price).unwrap_or(std::cmp::Ordering::Equal)));
    out
}

/// Bandeau « Grande demande » en haut de l'écran Marché.
fn demand_banner(ui: &mut egui::Ui, lang: Lang, units: &Units, demands: &[Demand]) {
    egui::Frame::new()
        .fill(alpha(pal().accent, 28))
        .stroke(egui::Stroke::new(1.0, pal().accent))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            layout::flow(ui, |ui| {
                tag(ui, tr(lang, "market.great_demand"), pal().accent);
                ui.label(muted(tr(lang, "market.great_demand_note")));
            });
            ui.add_space(4.0);
            for d in demands.iter().take(6) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&d.title).strong());
                    ui.label(muted(trf(lang, "market.demand_at", &[("station", &d.station)])));
                    ui.label(RichText::new(marked(d.approx, units.price(lang, &d.fill, d.price))).strong().color(pal().green));
                    if let Some(m) = d.multiplier {
                        ui.label(muted(format!("(×{})", fmt_dec(lang, m, 2))));
                    }
                    if let Some(h) = d.duration {
                        ui.label(muted(trf(lang, "market.demand_lasts", &[("hours", &fmt_int(lang, h))])));
                    }
                    if d.stock > 0.0 {
                        ui.label(RichText::new(trf(lang, "market.demand_in_stock", &[("qty", &units.qty(lang, &d.fill, d.stock))])).color(pal().accent));
                    } else {
                        ui.label(muted(tr(lang, "market.demand_no_stock")));
                    }
                });
            }
            if demands.len() > 6 {
                ui.label(muted(trf(lang, "market.more_demands", &[("n", &(demands.len() - 6))])));
            }
        });
    ui.add_space(12.0);
}

fn trend_style(lang: Lang, t: Trend) -> Option<(&'static str, Color32)> {
    Some(match t {
        Trend::Demand => (tr(lang, "market.great_demand"), pal().accent),
        Trend::Climbing => (tr(lang, "market.rising_tag"), pal().green),
        Trend::Falling => (tr(lang, "market.falling_tag"), pal().red),
        Trend::Stable => (tr(lang, "market.stable_tag"), pal().muted),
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

/// Litres possédés par produit, toutes sources confondues (silos, balles, palettes) : mêmes chiffres que l'écran Stockage.
fn owned_liters(stock: &[storage::Stock]) -> HashMap<&str, f64> {
    let mut out = HashMap::new();
    for r in stock {
        *out.entry(r.fill.as_str()).or_insert(0.0) += r.liters;
    }
    out
}

/// Facteur saisonnier de la période (1..12) ; 1.0 si absent.
pub fn season_factor(season: &[Value], period: i64) -> f64 {
    season.get(((period - 1).rem_euclid(12)) as usize).and_then(Value::as_f64).unwrap_or(1.0)
}

/// Meilleure période (index 1..12) et son facteur.
pub fn best_period(season: &[Value]) -> Option<(i64, f64)> {
    season.iter().enumerate().filter_map(|(i, v)| v.as_f64().map(|f| (i as i64 + 1, f))).max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
}

fn rows(snap: &Snapshot) -> Vec<Row<'_>> {
    let market = snap.data("market");
    let mut trends: HashMap<(&str, &str), Trend> = HashMap::new();
    for st in arr(market, "stations") {
        for ft in arr(st, "fillTypes") {
            trends.insert((s(st, "name"), s(ft, "fillType")), trend_of(s(ft, "trend")));
        }
    }
    arr(market, "fillTypes")
        .iter()
        .filter(|m| f(m, "bestPrice") > 0.0)
        .map(|m| {
            let buyer = s(m, "bestStation");
            let fill = s(m, "fillType");
            Row { fill, title: s(m, "title"), best: f(m, "bestPrice"), buyer, trend: trends.get(&(buyer, fill)).copied().unwrap_or(Trend::None), season: arr(m, "seasonFactors"), base: f(m, "basePrice"), approx: b(m, "approx"), history: arr(m, "history") }
        })
        .collect()
}

/// Au-dessus de l'écran, d'après une sauvegarde : d'où viennent les prix, et ce qui manque.
fn saved_notes(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, no_economy: bool) {
    let mut note = |text: String, color: Color32| {
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap());
    };
    note(tr(lang, "source.market_note").into(), pal().muted);
    if no_economy {
        note(tr(lang, "source.no_economy").into(), pal().orange);
    }
    let hidden = f(snap.data("market"), "hidden") as i64;
    if hidden > 0 {
        note(trn(lang, "source.market_hidden", hidden, &[("n", &hidden)]), pal().muted);
    }
    super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Market]);
    ui.add_space(8.0);
}

/// Prix de chaque mois, gardés par le jeu.
fn month_prices(ui: &mut egui::Ui, lang: Lang, units: &Units, r: &Row, period: i64) {
    let values: Vec<f64> = r.history.iter().filter_map(Value::as_f64).collect();
    let Some((low, high)) = values.iter().copied().reduce(f64::min).zip(values.iter().copied().reduce(f64::max)) else { return };
    ui.label(RichText::new(tr(lang, "source.price_history")).size(10.0).color(pal().faint).strong());
    season_chart(ui, r.history, period, 90.0);
    ui.add(egui::Label::new(muted(trf(lang, "source.price_range", &[("low", &units.price(lang, r.fill, low)), ("high", &units.price(lang, r.fill, high))]))).wrap());
    ui.add_space(8.0);
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &crate::history::HistoryView, st: &mut MarketState) {
    let saved = snap.save.is_some();
    if let Some(save) = &snap.save {
        if save.no_market {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(muted(tr(lang, "source.no_market"))).wrap());
            });
            return;
        }
        saved_notes(ui, snap, lang, save.no_economy);
    }
    let units = Units::new(snap, settings);
    let period = snap.sections.get("farm").map(|s| f(&s.game_time, "period") as i64).unwrap_or(1).max(1);
    let market = snap.data("market");
    let all = rows(snap);
    let stations = arr(market, "stations");
    let stock = storage::build(snap);
    let owned = owned_liters(&stock);
    let mult = f(market, "priceMultiplier");

    // paires produit x acheteur en hausse / en baisse
    let (mut up, mut down) = (0, 0);
    for stn in stations {
        for ft in arr(stn, "fillTypes") {
            match trend_of(s(ft, "trend")) {
                Trend::Climbing | Trend::Demand => up += 1,
                Trend::Falling => down += 1,
                _ => {}
            }
        }
    }
    // stock à bon prix : produit en stock dont le meilleur prix monte, ou dont la période en cours est parmi les 3 meilleures facteurs
    let good: Vec<&storage::Stock> = stock.iter().filter(|r| r.sellable()).filter(|r| all.iter().find(|m| m.fill == r.fill).map(|m| matches!(m.trend, Trend::Climbing | Trend::Demand) || season_factor(m.season, period) >= 1.05).unwrap_or(false)).collect();

    let demands = great_demands(snap);
    if !demands.is_empty() {
        demand_banner(ui, lang, &units, &demands);
    }
    let difficulty = if mult > 0.0 { trf(lang, "market.summary_difficulty", &[("mult", &fmt_dec(lang, mult, 1))]) } else { String::new() };
    ui.label(muted(trf(lang, "market.summary", &[("stations", &stations.len()), ("products", &all.len()), ("difficulty", &difficulty)])));
    ui.add_space(8.0);
    layout::kpis(ui, 4, |i, ui| match i {
        // la sauvegarde ne donne pas les tendances
        1 if saved => kpi(ui, tr(lang, "source.priced_products"), &all.len().to_string(), &trf(lang, "source.priced_guess", &[("n", &all.iter().filter(|r| r.approx).count())]), pal().muted, pal().text),
        2 if saved => kpi(ui, tr(lang, "market.great_demand"), &if snap.save.as_ref().is_some_and(|v| v.no_economy) { "—".into() } else { demands.len().to_string() }, tr(lang, "source.at_save"), pal().muted, pal().text),
        3 if saved => kpi(ui, tr(lang, "market.good_price_stock"), &trf(lang, "market.products_count", &[("n", &good.len())]), tr(lang, "source.good_season"), pal().accent, pal().text),
        0 => kpi(ui, tr(lang, "market.selling_points"), &stations.len().to_string(), "", pal().muted, pal().text),
        1 => kpi(ui, tr(lang, "market.rising_prices"), &up.to_string(), tr(lang, "market.product_by_buyer"), pal().green, pal().text),
        2 => kpi(ui, tr(lang, "market.falling_prices"), &down.to_string(), tr(lang, "market.product_by_buyer"), pal().red, pal().text),
        _ => kpi(ui, tr(lang, "market.good_price_stock"), &trf(lang, "market.products_count", &[("n", &good.len())]), tr(lang, "market.good_price_stock_sub"), pal().accent, pal().text),
    });
    ui.add_space(16.0);

    let mine = |fill: &str| owned.get(fill).map(|l| units.qty(lang, fill, *l)).unwrap_or("—".into());
    // la quantité possédée n'est dans la fiche que si le tableau ne la montre pas (prix, acheteur, tendance et saison y sont déjà)
    let mut owned_hidden = false;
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
                    chip(ui, Filter::All, tr(lang, "market.filter_all"));
                    chip(ui, Filter::MyStock, tr(lang, "market.filter_my_stock"));
                    chip(ui, Filter::Cereals, tr(lang, "market.filter_cereals"));
                    chip(ui, Filter::Fodder, tr(lang, "market.filter_fodder"));
                    chip(ui, Filter::Dairy, tr(lang, "market.filter_dairy"));
                    if !saved {
                        chip(ui, Filter::Rising, tr(lang, "market.filter_rising"));
                    }
                });
                ui.add_space(8.0);
                let mut shown: Vec<&Row> = all
                    .iter()
                    .filter(|r| match st.filter {
                        Filter::All => true,
                        Filter::MyStock => owned.contains_key(r.fill),
                        Filter::Rising => matches!(r.trend, Trend::Climbing | Trend::Demand),
                        Filter::Cereals => storage::category(r.fill) == storage::Filter::Cereals,
                        Filter::Fodder => storage::category(r.fill) == storage::Filter::Fodder,
                        Filter::Dairy => storage::category(r.fill) == storage::Filter::Dairy,
                    })
                    .collect();
                shown.sort_by(|a, b| {
                    let o = match st.sort {
                        Col::Name => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
                        Col::Owned => {
                            let q = |r: &Row| units.qty_value(r.fill, owned.get(r.fill).copied().unwrap_or(0.0));
                            q(a).partial_cmp(&q(b)).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        Col::Price => units.price_value(a.fill, a.best).partial_cmp(&units.price_value(b.fill, b.best)).unwrap_or(std::cmp::Ordering::Equal),
                        Col::Buyer => a.buyer.to_lowercase().cmp(&b.buyer.to_lowercase()),
                        Col::Trend => a.trend.cmp(&b.trend),
                    };
                    if st.asc { o } else { o.reverse() }
                });
                let heads = [(Col::Name, tr(lang, "market.col_product")), (Col::Owned, tr(lang, "market.col_owned")), (Col::Price, tr(lang, "market.col_price")), (Col::Buyer, tr(lang, "market.col_best_buyer")), (Col::Trend, tr(lang, "market.col_trend")), (Col::Name, tr(lang, "market.col_season"))];
                // pas de tendance d'après une sauvegarde ; `used[k]` : la colonne de `heads` à la place k
                let used: Vec<usize> = (0..heads.len()).filter(|i| !saved || *i != 4).collect();
                let spec = [
                    column(ui, heads[0].1, 2.2, 0, 110.0),
                    column(ui, heads[1].1, 1.8, 1, layout::widest(ui, all.iter().map(|r| mine(r.fill)))),
                    column(ui, heads[2].1, 1.7, 0, layout::widest(ui, all.iter().map(|r| marked(r.approx, units.price(lang, r.fill, r.best))))),
                    column(ui, heads[3].1, 2.2, 3, 120.0),
                    column(ui, heads[4].1, 1.1, 2, layout::widest_tag(ui, all.iter().filter_map(|r| trend_style(lang, r.trend)).map(|t| t.0))),
                    column(ui, heads[5].1, 1.6, 4, 86.0),
                ];
                let cols = layout::columns(ui, &used.iter().map(|i| spec[*i]).collect::<Vec<_>>());
                owned_hidden = cols.hides(1);
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let sorts: Vec<(&str, Option<Option<bool>>)> = used.iter().map(|i| (heads[*i].1, (*i < 5).then(|| sorted(heads[*i].0)))).collect();
                let mut clicked = layout::hidden_sorts(ui, lang, &cols, &sorts);
                let fit = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, 96.0, stacked);
                let per_page = if shown.len() <= fit { shown.len().max(1) } else { fit };
                let pages = shown.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);
                table_header(ui, &cols.widths, |k, ui| {
                    let (name, sort) = sorts[cols.show[k]];
                    let Some(state) = sort else {
                        ui.label(muted(name));
                        return;
                    };
                    if sort_header(ui, name, state) {
                        clicked = Some(cols.show[k]);
                    }
                });
                if let Some((col, _)) = clicked.map(|i| heads[used[i]]) {
                    st.asc = if st.sort == col { !st.asc } else { matches!(col, Col::Name | Col::Buyer) };
                    st.sort = col;
                }
                for r in shown.iter().skip(st.page * per_page).take(per_page) {
                    let sel = st.selected.as_deref() == Some(r.fill);
                    let resp = table_row(ui, &cols.widths, ROW_H, sel, |k, ui| match used[cols.show[k]] {
                        0 => cell_text(ui, RichText::new(r.title).size(12.5).strong()),
                        1 => match owned.get(r.fill) {
                            Some(_) => cell_text(ui, RichText::new(mine(r.fill)).size(12.0)),
                            None => cell_text(ui, muted("—")),
                        },
                        2 => cell_text(ui, RichText::new(marked(r.approx, units.price(lang, r.fill, r.best))).size(12.0).color(pal().accent)),
                        3 => cell_text(ui, RichText::new(r.buyer).size(12.0)),
                        4 => trend_tag(ui, lang, r.trend),
                        _ => season_bars(ui, r.season, period),
                    });
                    if resp.clicked() {
                        st.selected = Some(r.fill.to_string());
                        layout::reveal_detail(ui.ctx());
                    }
                }
                if !stacked {
                    pin_footer(ui, 36.0);
                }
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 { trf(lang, "market.page_range", &[("from", &(st.page * per_page + 1)), ("to", &((st.page + 1) * per_page).min(shown.len())), ("total", &shown.len())]) } else { trf(lang, "market.products_count", &[("n", &shown.len())]) }));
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
                let sel = st.selected.as_deref().and_then(|k| all.iter().find(|r| r.fill == k)).or_else(|| all.iter().find(|r| owned.contains_key(r.fill))).or_else(|| all.first());
                let Some(r) = sel else {
                    ui.label(muted(tr(lang, "market.no_price")));
                    return;
                };
                layout::lead(ui, None, RichText::new(r.title).strong(), |ui| {
                    if !saved || r.trend == Trend::Demand {
                        trend_tag(ui, lang, r.trend);
                    }
                });
                ui.label(RichText::new(marked(r.approx, units.price(lang, r.fill, r.best))).size(22.0).strong().color(pal().accent));
                let cur = season_factor(r.season, period);
                if saved && (r.season.is_empty() || r.base <= 0.0) {
                    // aucune fiche lisible pour ce produit : ni prix de base sûr, ni saisons
                    ui.add(egui::Label::new(muted(trf(lang, "source.no_season", &[("buyer", &r.buyer)]))).wrap());
                } else {
                    ui.label(muted(trf(lang, "market.detail_summary", &[("price", &units.price(lang, r.fill, r.base)), ("factor", &fmt_dec(lang, cur, 2)), ("buyer", &r.buyer)])));
                }
                if owned_hidden {
                    layout::kv(ui, tr(lang, "market.col_owned"), mine(r.fill), pal().text);
                }
                ui.add_space(8.0);
                if saved {
                    month_prices(ui, lang, &units, r, period);
                } else {
                    // courbe du meilleur prix mesuré (un point par heure de jeu, enregistré localement par sauvegarde), dans l'unité affichée
                    ui.label(RichText::new(tr(lang, "market.price_30_days")).size(10.0).color(pal().faint).strong());
                    let series: Vec<(f64, f64)> = hist.prices.get(r.fill).map(|v| v.iter().map(|(h, p)| (*h, units.price_value(r.fill, *p))).collect()).unwrap_or_default();
                    let fill_name = r.fill.to_string();
                    crate::chart::line_chart(ui, lang, &series, 90.0, pal().accent, &|v| {
                        let unit = units.price(lang, &fill_name, 0.0);
                        let suffix = unit.split_once(' ').map(|x| x.1.to_string()).unwrap_or_default();
                        format!("{} {}", fmt_int(lang, v), suffix)
                    });
                    ui.add_space(8.0);
                }
                if !saved || !r.season.is_empty() {
                    ui.label(RichText::new(tr(lang, "market.seasonal_factor_header")).size(10.0).color(pal().faint).strong());
                    season_chart(ui, r.season, period, 90.0);
                }
                if let Some((bp, bf)) = best_period(r.season) {
                    ui.label(muted(trf(lang, "market.season_summary", &[("period", &period), ("best", &fmt_dec(lang, bf, 2)), ("month", &bp), ("current", &fmt_dec(lang, cur, 2))])));
                    // « attendre ou vendre ? » : seulement si on a du stock de ce produit
                    let owned: f64 = owned.get(r.fill).copied().unwrap_or(0.0);
                    if owned > 0.0 && cur > 0.0 {
                        let now = owned * r.best;
                        let later = now / cur * bf;
                        let diff = later - now;
                        egui::Frame::new().fill(alpha(pal().accent, 30)).corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(tr(lang, "market.wait_or_sell")).strong().color(pal().accent).size(12.5));
                            ui.label(RichText::new(trf(lang, "market.wait_or_sell_text", &[("qty", &units.qty(lang, r.fill, owned)), ("now", &fmt_int(lang, now)), ("month", &bp), ("later", &fmt_int(lang, later)), ("sign", &if diff >= 0.0 { "+" } else { "" }), ("diff", &fmt_int(lang, diff))])).size(11.5));
                            ui.label(muted(tr(lang, "market.estimate_note")));
                        });
                    }
                }
                ui.add_space(8.0);
                ui.label(RichText::new(tr(lang, "market.buyers_header")).size(10.0).color(pal().faint).strong());
                let mut buyers: Vec<(&str, f64, Trend, bool)> = stations.iter().filter_map(|stn| arr(stn, "fillTypes").iter().find(|ft| s(ft, "fillType") == r.fill).map(|ft| (s(stn, "name"), f(ft, "price"), trend_of(s(ft, "trend")), b(ft, "approx")))).collect();
                buyers.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                for (name, price, tr, approx) in buyers.iter().take(12) {
                    layout::lead(ui, None, RichText::new(*name).size(12.0), |ui| {
                        if !saved || *tr == Trend::Demand {
                            trend_tag(ui, lang, *tr);
                        }
                        ui.label(RichText::new(marked(*approx, units.price(lang, r.fill, *price))).size(12.0).strong());
                    });
                }
            });
        }
    });
}

fn season_bars(ui: &mut egui::Ui, season: &[Value], period: i64) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(84.0, 18.0), egui::Sense::hover());
    if season.is_empty() {
        return;
    }
    let max = season.iter().filter_map(Value::as_f64).fold(f64::MIN, f64::max).max(0.01);
    let best = best_period(season).map(|b| b.0).unwrap_or(0);
    for (i, v) in season.iter().enumerate() {
        let h = (v.as_f64().unwrap_or(0.0) / max) as f32 * rect.height();
        let x = rect.left() + i as f32 * 7.0;
        let col = if i as i64 + 1 == period { pal().accent } else if i as i64 + 1 == best { pal().green } else { pal().border };
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(x, rect.bottom() - h), egui::pos2(x + 5.0, rect.bottom())), 1.0, col);
    }
}

fn season_chart(ui: &mut egui::Ui, season: &[Value], period: i64, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height + 16.0), egui::Sense::hover());
    if season.is_empty() {
        return;
    }
    let lo = season.iter().filter_map(Value::as_f64).fold(f64::MAX, f64::min);
    let hi = season.iter().filter_map(Value::as_f64).fold(f64::MIN, f64::max);
    let best = best_period(season).map(|b| b.0).unwrap_or(0);
    let w = rect.width() / 12.0;
    for (i, v) in season.iter().enumerate() {
        let frac = if hi > lo { ((v.as_f64().unwrap_or(lo) - lo) / (hi - lo)) as f32 } else { 0.5 };
        let h = 8.0 + frac * (height - 8.0);
        let x = rect.left() + i as f32 * w;
        let col = if i as i64 + 1 == period { pal().accent } else if i as i64 + 1 == best { pal().green } else { pal().border };
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(x + 2.0, rect.top() + height - h), egui::pos2(x + w - 2.0, rect.top() + height)), 3.0, col);
        ui.painter().text(egui::pos2(x + w / 2.0, rect.bottom() - 6.0), egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(10.0), if i as i64 + 1 == period { pal().accent } else { pal().faint });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn season_helpers() {
        let s = json!([1.05, 1.02, 0.96, 0.93, 0.9, 0.9, 0.93, 0.99, 1.05, 1.08, 1.11, 1.11]);
        let a = s.as_array().unwrap();
        assert_eq!(season_factor(a, 1), 1.05);
        assert_eq!(season_factor(a, 13), 1.05);
        assert_eq!(best_period(a).unwrap().1, 1.11);
        assert_eq!(season_factor(&[], 3), 1.0);
    }

    fn demand_snap(with_extra: bool, stock: f64) -> Snapshot {
        let mut snap = Snapshot::default();
        let mut market = json!({
            "stations": [
                {"name": "Coopérative", "fillTypes": [{"fillType": "WHEAT", "price": 0.31, "trend": "GREAT_DEMAND"}, {"fillType": "BARLEY", "price": 0.25, "trend": "CLIMBING"}]},
                {"name": "Moulin", "fillTypes": [{"fillType": "WHEAT", "price": 0.28, "trend": "STABLE"}, {"fillType": "CANOLA", "price": 0.6, "trend": "GREAT_DEMAND"}]}
            ],
            "fillTypes": [{"fillType": "WHEAT", "title": "Blé", "bestPrice": 0.31, "bestStation": "Coopérative"}, {"fillType": "CANOLA", "title": "Colza", "bestPrice": 0.6, "bestStation": "Moulin"}]
        });
        if with_extra {
            market["greatDemands"] = json!([{"station": "Coopérative", "fillType": "WHEAT", "demandMultiplier": 1.4, "demandDuration": 12.0, "isRunning": true}]);
        }
        let storage = json!({"silos": [{"id": "1", "kind": "silo", "name": "Silo", "contents": [{"fillType": "WHEAT", "title": "Blé", "level": stock}]}]});
        for (name, data) in [("market", market), ("storage", storage)] {
            let j = json!({"seq": 1, "gameTime": null, "data": data});
            snap.sections.insert(name.into(), std::sync::Arc::new(crate::data::parse_section(&j.to_string(), std::time::SystemTime::now()).unwrap()));
        }
        snap
    }

    #[test]
    fn great_demands_read_from_trends_and_enriched_by_the_mod() {
        // mod récent : multiplicateur et durée ; produit en stock d'abord
        let d = great_demands(&demand_snap(true, 5000.0));
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].fill.as_str(), d[0].station.as_str(), d[0].title.as_str()), ("WHEAT", "Coopérative", "Blé"));
        assert_eq!((d[0].multiplier, d[0].duration, d[0].stock), (Some(1.4), Some(12.0), 5000.0));
        assert_eq!((d[1].fill.as_str(), d[1].stock, d[1].multiplier), ("CANOLA", 0.0, None));
        // ancien export : la tendance suffit, rien d'inventé
        let d = great_demands(&demand_snap(false, 5000.0));
        assert_eq!((d[0].multiplier, d[0].duration), (None, None));
        assert_eq!(trend_of("GREAT_DEMAND"), Trend::Demand);
    }

    #[test]
    fn owned_quantity_adds_every_source() {
        let mut snap = Snapshot::default();
        let storage = json!({
            "silos": [{"id": "1", "kind": "silo", "contents": [{"fillType": "WHEAT", "level": 3000.0}]}],
            "bales": [{"fillType": "STRAW", "level": 4000.0}],
            "pallets": [{"fillType": "WHEAT", "level": 500.0}]
        });
        let j = json!({"seq": 1, "gameTime": null, "data": storage});
        snap.sections.insert("storage".into(), std::sync::Arc::new(crate::data::parse_section(&j.to_string(), std::time::SystemTime::now()).unwrap()));
        let stock = storage::build(&snap);
        let owned = owned_liters(&stock);
        assert_eq!((owned.get("WHEAT"), owned.get("STRAW"), owned.get("CANOLA")), (Some(&3500.0), Some(&4000.0), None));
    }

    #[test]
    fn demand_alert_only_for_stocked_products() {
        let a = crate::alerts::demand_alerts(&demand_snap(true, 5000.0));
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].kind.as_str(), a[0].key().as_str()), ("demand", "demand:Coopérative|WHEAT"));
        assert_eq!(a[0].title(Lang::Fr), "Grande demande : Blé chez Coopérative (×1,40), tu en as en stock");
        assert_eq!(a[0].title(Lang::En), "Great demand: Blé at Coopérative (×1.40), you have it in stock");
        assert_eq!(crate::alerts::category_of("demand"), "market");
        // rien en stock : pas d'alerte (le bandeau du Marché reste)
        assert!(crate::alerts::demand_alerts(&demand_snap(true, 0.0)).is_empty());
    }
}
