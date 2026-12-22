//! Écran « Stockage » : stock par produit (tous silos, bunkers, tas, hangars et palettes), valeur au meilleur prix,
//! filtre vendable / non vendable, évolution du stock du produit choisi, liste des silos.
use crate::alerts::silo_pct;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, fmt_int};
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
    for m in arr(market, "fillTypes") {
        best.insert(s(m, "fillType"), (f(m, "bestPrice"), s(m, "bestStation")));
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
            Stock { key: format!("{fill}|{}", src), fill, title, source, liters, price, buyer, trend, value }
        })
        .collect();
    out.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal).then(a.title.cmp(&b.title)));
    out
}

fn display_name(lang: Lang, r: &Stock) -> String {
    let fr = lang == Lang::Fr;
    match r.source {
        Source::Silo => r.title.clone(),
        Source::Bales => format!("{} ({})", r.title, if fr { "balles" } else { "bales" }),
        Source::Pallets => format!("{} ({})", r.title, if fr { "palettes" } else { "pallets" }),
    }
}

fn trend_tag(ui: &mut egui::Ui, lang: Lang, t: Trend) {
    let fr = lang == Lang::Fr;
    match t {
        Trend::Demand => tag(ui, if fr { "Grande demande" } else { "Great demand" }, pal().accent),
        Trend::Climbing => tag(ui, if fr { "Hausse" } else { "Rising" }, pal().green),
        Trend::Falling => tag(ui, if fr { "Baisse" } else { "Falling" }, pal().red),
        Trend::Stable => tag(ui, if fr { "Stable" } else { "Stable" }, pal().muted),
        Trend::None => {
            ui.label(muted("—"));
        }
    }
}

/// Titre de la courbe : le total de toutes les sources du produit (c'est ce qui est enregistré), pas celui de la ligne choisie (balles, palettes).
fn trend_title(lang: Lang, r: &Stock) -> String {
    let fr = lang == Lang::Fr;
    format!("{} — {} ({})", if fr { "ÉVOLUTION" } else { "TREND" }, r.title.to_uppercase(), if fr { "STOCK TOTAL" } else { "TOTAL STOCK" })
}

/// État d'un silo-couloir, tel que le mod l'exporte : FILL (remplissage), CLOSED (couvert, en fermentation), FERMENTED (prêt à ouvrir), DRAIN (ouvert).
fn silo_state_label(lang: Lang, si: &Value) -> Option<(String, Color32)> {
    let fr = lang == Lang::Fr;
    if s(si, "kind") != "bunkerSilo" {
        return None;
    }
    match s(si, "state") {
        "FILL" => Some(((if fr { "Remplissage" } else { "Filling" }).to_string(), pal().accent)),
        "CLOSED" => {
            let pct = si.get("fermentingPct").and_then(Value::as_f64).map(|p| format!(" {:.0} %", p.clamp(0.0, 100.0))).unwrap_or_default();
            Some((format!("{}{pct}", if fr { "Fermentation" } else { "Fermenting" }), pal().blue))
        }
        "FERMENTED" => Some(((if fr { "Prêt à ouvrir" } else { "Ready to open" }).to_string(), pal().green)),
        "DRAIN" => Some(((if fr { "Prêt" } else { "Ready" }).to_string(), pal().green)),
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
    let fr = lang == Lang::Fr;
    let units = Units::new(snap, settings);
    let rows = build(snap);
    let silos_v = crate::alerts::merged_silos(snap.data("storage"));
    let silos: &[Value] = &silos_v;
    let pallets = arr(snap.data("storage"), "pallets");

    let total_value: f64 = rows.iter().filter(|r| r.sellable()).map(|r| r.value).sum();
    let climbing: Vec<&Stock> = rows.iter().filter(|r| r.sellable() && matches!(r.trend, Trend::Climbing | Trend::Demand)).collect();
    let near_full = silos.iter().filter(|si| silo_pct(si).map(|p| p > settings.rules.silo_max).unwrap_or(false)).count();
    let n_silos = silos.iter().filter(|si| s(si, "kind") == "silo").count();
    let n_bunkers = silos.iter().filter(|si| s(si, "kind") == "bunkerSilo").count();
    let n_heaps = silos.iter().filter(|si| s(si, "kind") == "manureHeap").count();

    split(ui, &[1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => kpi(ui, if fr { "Valeur au meilleur prix" } else { "Value at best price" }, &format!("{} €", fmt_int(lang, total_value)), &format!("{} {}", rows.iter().filter(|r| r.sellable()).count(), if fr { "produits vendables en stock" } else { "sellable products in stock" }), pal().accent, pal().text),
        1 => kpi(
            ui,
            if fr { "Prix en hausse (mon stock)" } else { "Rising prices (my stock)" },
            &format!("{} {}", climbing.len(), if fr { "produits" } else { "products" }),
            &climbing.iter().take(3).map(|r| r.title.to_lowercase()).collect::<Vec<_>>().join(" · "),
            pal().green,
            pal().text,
        ),
        _ => kpi(
            ui,
            if fr { "Silos presque pleins" } else { "Almost full silos" },
            &near_full.to_string(),
            &if near_full == 0 { format!("{} {:.0} %", if fr { "aucun silo au-dessus de" } else { "no silo above" }, settings.rules.silo_max) } else { format!("{} {:.0} %", if fr { "au-dessus de" } else { "above" }, settings.rules.silo_max) },
            if near_full > 0 { pal().orange } else { pal().muted },
            if near_full > 0 { pal().orange } else { pal().text },
        ),
    });
    ui.add_space(16.0);

    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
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
                    chip(ui, Filter::All, if fr { "Tout" } else { "All" });
                    chip(ui, Filter::Cereals, if fr { "Céréales" } else { "Cereals" });
                    chip(ui, Filter::Fodder, if fr { "Fourrages" } else { "Fodder" });
                    chip(ui, Filter::Dairy, if fr { "Produits laitiers" } else { "Dairy" });
                    chip(ui, Filter::Sellable, if fr { "Vendable" } else { "Sellable" });
                    chip(ui, Filter::NotSellable, if fr { "Non vendable" } else { "Not sellable" });
                });
                ui.add_space(8.0);

                let mut shown: Vec<&Stock> = rows.iter().filter(|r| matches(r, st.filter)).collect();
                shown.sort_by(|a, b| {
                    let o = sort_cmp(a, b, st.sort, &units);
                    if st.asc { o } else { o.reverse() }
                });
                let fit = rows_that_fit(ui, ROW_H + ui.spacing().item_spacing.y, 96.0);
                let per_page = if shown.len() <= fit { shown.len().max(1) } else { fit };
                let pages = shown.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);

                let heads = [
                    (Col::Name, if fr { "Produit" } else { "Product" }),
                    (Col::Qty, if fr { "Quantité" } else { "Quantity" }),
                    (Col::Price, if fr { "Prix" } else { "Price" }),
                    (Col::Buyer, if fr { "Meilleur acheteur" } else { "Best buyer" }),
                    (Col::Value, if fr { "Valeur" } else { "Value" }),
                    (Col::Trend, if fr { "Tendance" } else { "Trend" }),
                ];
                let widths = col_widths(ui.available_width(), &[2.2, 1.2, 1.7, 2.2, 1.2, 1.0]);
                table_header(ui, &widths, |i, ui| {
                    let (col, name) = heads[i];
                    let state = if st.sort == col { Some(st.asc) } else { None };
                    if sort_header(ui, name, state) {
                        if st.sort == col {
                            st.asc = !st.asc;
                        } else {
                            st.sort = col;
                            st.asc = matches!(col, Col::Name | Col::Buyer);
                        }
                    }
                });
                for r in shown.iter().skip(st.page * per_page).take(per_page) {
                    let sel = st.selected.as_deref() == Some(r.key.as_str());
                    let resp = table_row(ui, &widths, ROW_H, sel, |i, ui| match i {
                        0 => cell_text(ui, RichText::new(display_name(lang, r)).size(12.5).strong()),
                        1 => cell_text(ui, RichText::new(units.qty(lang, &r.fill, r.liters)).size(12.0)),
                        2 => match r.price {
                            Some(p) => cell_text(ui, RichText::new(units.price(lang, &r.fill, p)).size(12.0)),
                            None => {
                                ui.label(muted("—"));
                            }
                        },
                        3 => {
                            if r.sellable() {
                                cell_text(ui, RichText::new(&r.buyer).size(12.0));
                            } else {
                                ui.label(muted(if fr { "non vendable" } else { "not sellable" }));
                            }
                        }
                        4 => {
                            if r.sellable() {
                                cell_text(ui, RichText::new(format!("{} €", fmt_int(lang, r.value))).size(12.0).strong().color(pal().accent));
                            } else {
                                ui.label(muted("—"));
                            }
                        }
                        _ => trend_tag(ui, lang, r.trend),
                    });
                    if resp.clicked() {
                        st.selected = Some(r.key.clone());
                    }
                }
                pin_footer(ui, 36.0);
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 { format!("{}–{} {} {}", st.page * per_page + 1, ((st.page + 1) * per_page).min(shown.len()), if fr { "sur" } else { "of" }, shown.len()) } else { format!("{} {}", shown.len(), if fr { "produits" } else { "products" }) }));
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
                ui.label(RichText::new(if fr { "Silos & bunkers" } else { "Silos & bunkers" }).strong());
                ui.label(muted(format!("{n_silos} silos · {n_bunkers} bunkers · {n_heaps} {}", if fr { "tas de fumier" } else { "manure heaps" })));
                ui.add_space(6.0);
                if let Some(r) = sel {
                    ui.label(RichText::new(trend_title(lang, r)).size(10.0).color(pal().faint).strong());
                    let series: Vec<(f64, f64)> = hist.stock.get(&r.fill).map(|v| v.iter().map(|(h, l)| (*h, *l)).collect()).unwrap_or_default();
                    let fill = r.fill.clone();
                    crate::chart::line_chart(ui, lang, &series, 90.0, pal().green, &|v| units.qty(lang, &fill, v));
                    ui.add_space(6.0);
                }
                let h = (ui.ctx().content_rect().bottom() - ui.cursor().top() - 70.0).max(160.0);
                egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                    for si in silos {
                        let cap = f(si, "capacity");
                        let is_obj = s(si, "kind") == "objectStorage";
                        let contents = arr(si, "contents");
                        let total: f64 = if is_obj { f(si, "stored") } else { contents.iter().map(|c| f(c, "level")).sum() };
                        // un seul produit : sa capacité propre (un bâtiment peut en avoir une par produit) ; sinon la capacité du stockage
                        let single_cap = if contents.len() == 1 && f(&contents[0], "capacity") > 0.0 { f(&contents[0], "capacity") } else { cap };
                        let frac = fill_frac(si);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(s(si, "name")).size(12.5));
                            if let Some((txt, col)) = silo_state_label(lang, si) {
                                tag(ui, &txt, col);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let txt = if is_obj {
                                    format!("{} / {} {}", fmt_int(lang, total), fmt_int(lang, cap), if fr { "balles/palettes" } else { "items" })
                                } else if total <= 0.0 {
                                    (if fr { "vide" } else { "empty" }).to_string()
                                } else if contents.len() == 1 && single_cap <= 0.0 {
                                    units.qty(lang, s(&contents[0], "fillType"), total)
                                } else if contents.len() == 1 {
                                    format!("{} / {}", units.qty(lang, s(&contents[0], "fillType"), total), units.qty(lang, s(&contents[0], "fillType"), single_cap))
                                } else {
                                    format!("{} / {}", units.liters(lang, total), units.liters(lang, cap))
                                };
                                ui.label(muted(txt));
                            });
                        });
                        if let Some(frac) = frac {
                            let col = if frac > 0.9 { pal().orange } else { pal().green };
                            bar(ui, frac, col, ui.available_width());
                        }
                        ui.add_space(6.0);
                    }
                    if !pallets.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(if fr { "PALETTES AU SOL" } else { "PALLETS ON THE GROUND" }).size(10.0).color(pal().faint).strong());
                        let line = pallets.iter().map(|p| format!("{} {}", s(p, "title"), f(p, "count") as i64)).collect::<Vec<_>>().join(" · ");
                        ui.label(muted(line));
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

    #[test]
    fn trend_title_says_it_is_the_total() {
        let r = Stock { key: "WHEAT|1".into(), fill: "WHEAT".into(), title: "Blé".into(), source: Source::Bales, liters: 1.0, price: None, buyer: String::new(), trend: Trend::None, value: 0.0 };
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
