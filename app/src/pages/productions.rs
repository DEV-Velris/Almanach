//! Écran « Productions » : un bloc par site (chaînes, entrées, sorties), débit partagé ou indépendant, coûts, blocages.
use crate::autonomy;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, fmt_int};
use crate::settings::{Lang, Settings};
use crate::theme::*;
use crate::units::Units;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Running,
    Blocked,
    Idle,
}

pub struct ProductionsState {
    pub filter: Filter,
}

impl Default for ProductionsState {
    fn default() -> Self {
        Self { filter: Filter::All }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Site {
    Running,
    Blocked,
    Idle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chain {
    Running,
    Blocked(Why),
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    MissingInput,
    OutputFull,
    Unknown,
}

/// Marge estimée d'une chaîne de production : valeur des sorties − valeur des entrées − coût d'exploitation.
/// Tout est valorisé au MEILLEUR PRIX DE VENTE actuel (`market.fillTypes[].bestPrice`, € par litre) : une entrée que tu produis toi-même
/// est donc comptée pour ce que tu en tirerais en la vendant (coût d'opportunité), pas pour zéro. Une matière sans prix de vente connu
/// (électricité du biogaz, par exemple, payée à part) rend la marge incomplète : `missing` la liste.
#[derive(Debug, Clone, PartialEq)]
pub struct Margin {
    /// valeur des sorties par cycle (€)
    pub out_value: f64,
    /// valeur des entrées par cycle (€)
    pub in_value: f64,
    /// coût d'exploitation par cycle (€)
    pub cost: f64,
    /// marge par heure à la cadence donnée (€)
    pub per_hour: f64,
    pub cycles_per_hour: f64,
    /// matières dont le prix de vente est inconnu (titre)
    pub missing: Vec<String>,
}

impl Margin {
    pub fn per_cycle(&self) -> f64 {
        self.out_value - self.in_value - self.cost
    }
    /// true si tous les prix sont connus
    pub fn complete(&self) -> bool {
        self.missing.is_empty()
    }
}

/// `prices` : produit → € par litre au meilleur acheteur ; `cycles_per_hour` : cadence réelle (divisée par le nombre de chaînes
/// activées quand le débit du site est partagé).
pub fn chain_margin(chain: &Value, prices: &HashMap<String, f64>, cycles_per_hour: f64) -> Margin {
    let mut missing = Vec::new();
    let mut value = |items: &[Value]| -> f64 {
        items
            .iter()
            .map(|i| match prices.get(s(i, "fillType")) {
                Some(p) => f(i, "amountPerCycle") * p,
                None => {
                    let t = if s(i, "title").is_empty() { s(i, "fillType") } else { s(i, "title") };
                    if !missing.iter().any(|m: &String| m == t) {
                        missing.push(t.to_string());
                    }
                    0.0
                }
            })
            .sum()
    };
    let out_value = value(arr(chain, "outputs"));
    let in_value = value(arr(chain, "inputs"));
    let cph = f(chain, "cyclesPerHour");
    let cost = if cph > 0.0 { f(chain, "costsPerActiveHour") / cph } else { 0.0 };
    let per_hour = (out_value - in_value - cost) * cycles_per_hour;
    Margin { out_value, in_value, cost, per_hour, cycles_per_hour, missing }
}

/// Prix de vente actuel de chaque produit coté (€ par litre).
pub fn best_prices(market: &Value) -> HashMap<String, f64> {
    arr(market, "fillTypes").iter().filter(|m| f(m, "bestPrice") > 0.0).map(|m| (s(m, "fillType").to_string(), f(m, "bestPrice"))).collect()
}

/// Texte affiché pour une marge (« +120 €/h » ou « ? ») et sa couleur.
fn margin_label(lang: Lang, m: &Margin) -> (String, Color32) {
    if !m.complete() {
        return (format!("{} ?", if lang == Lang::Fr { "marge" } else { "margin" }), FAINT);
    }
    let v = m.per_hour;
    (format!("{} {}{} €/h", if lang == Lang::Fr { "marge" } else { "margin" }, if v > 0.0 { "+" } else { "" }, fmt_int(lang, v)), if v >= 0.0 { GREEN } else { RED })
}

/// Bulle d'aide d'une marge : le calcul détaillé.
fn margin_tip(lang: Lang, m: &Margin) -> String {
    let fr = lang == Lang::Fr;
    let e = |v: f64| format!("{} €", fmt_int(lang, v));
    let mut t = if fr {
        format!("Par cycle : sorties {} − entrées {} − coût d'exploitation {} = {}. À {} cycles par heure.\nTout est compté au meilleur prix de vente actuel ; une entrée que tu produis toi-même est comptée pour ce que tu en tirerais en la vendant.\nUne étape intermédiaire (lavage, conditionnement) peut paraître perdante alors que toute la chaîne gagne : regarde les étapes ensemble.", e(m.out_value), e(m.in_value), e(m.cost), e(m.per_cycle()), fmt_dec(lang, m.cycles_per_hour, 1))
    } else {
        format!("Per cycle: outputs {} − inputs {} − running cost {} = {}. At {} cycles per hour.\nEverything is valued at the current best selling price; an input you produce yourself counts for what you would get by selling it.\nAn intermediate step (washing, packaging) can look like a loss while the whole chain earns: look at the steps together.", e(m.out_value), e(m.in_value), e(m.cost), e(m.per_cycle()), fmt_dec(lang, m.cycles_per_hour, 1))
    };
    if !m.complete() {
        t.push_str(&format!("\n{} {}", if fr { "Prix de vente inconnu, donc marge non calculée :" } else { "Unknown selling price, so no margin:" }, m.missing.join(", ")));
    }
    t
}

fn level_of(items: &[Value], fill: &str) -> Option<(f64, f64)> {
    items.iter().find(|i| s(i, "fillType") == fill).map(|i| (f(i, "level"), f(i, "capacity")))
}

/// État d'une chaîne : en marche, activée mais arrêtée (avec la raison probable lue dans les stocks du site) ou désactivée.
pub fn chain_state(site: &Value, chain: &Value) -> Chain {
    let status = s(chain, "status");
    if status == "running" {
        return Chain::Running;
    }
    // `enabled` (mod 0.7.1+) = activée par le joueur, qu'elle tourne ou non. Avant, le mod n'exportait que `active` (= en marche) :
    // une chaîne arrêtée faute de matière passait pour désactivée. Repli : tout état autre que « inactive » = activée.
    let enabled = chain.get("enabled").and_then(Value::as_bool).unwrap_or_else(|| b(chain, "active") || status != "inactive");
    if !enabled {
        return Chain::Off;
    }
    // le jeu donne lui-même la raison de l'arrêt (mod 0.7.1+)
    match status {
        "missing_inputs" => return Chain::Blocked(Why::MissingInput),
        "no_output_space" => return Chain::Blocked(Why::OutputFull),
        _ => {}
    }
    let inputs = arr(site, "inputs");
    for i in arr(chain, "inputs") {
        let need = f(i, "amountPerCycle");
        if let Some((lvl, _)) = level_of(inputs, s(i, "fillType")) {
            if lvl < need {
                return Chain::Blocked(Why::MissingInput);
            }
        }
    }
    let outputs = arr(site, "outputs");
    for o in arr(chain, "outputs") {
        if let Some((lvl, cap)) = level_of(outputs, s(o, "fillType")) {
            if cap > 0.0 && lvl + f(o, "amountPerCycle") > cap {
                return Chain::Blocked(Why::OutputFull);
            }
        }
    }
    Chain::Blocked(Why::Unknown)
}

pub fn site_state(site: &Value) -> Site {
    let states: Vec<Chain> = arr(site, "chains").iter().map(|c| chain_state(site, c)).collect();
    if states.iter().any(|c| *c == Chain::Running) {
        Site::Running
    } else if states.iter().any(|c| matches!(c, Chain::Blocked(_))) {
        Site::Blocked
    } else {
        Site::Idle
    }
}

fn mode_tag(ui: &mut egui::Ui, lang: Lang, mode: &str) {
    let fr = lang == Lang::Fr;
    match mode {
        "keep" => tag(ui, if fr { "Garder" } else { "Keep" }, MUTED),
        "sell" => tag(ui, if fr { "Vendre" } else { "Sell" }, ACCENT),
        "deliver" | "distribute" => tag(ui, if fr { "Livrer" } else { "Deliver" }, BLUE),
        "" => {}
        o => tag(ui, o, MUTED),
    }
}

fn level_row(ui: &mut egui::Ui, units: &Units, lang: Lang, item: &Value, color: Color32, mode: Option<&str>, remaining: Option<(String, Color32)>) {
    let (lvl, cap) = (f(item, "level"), f(item, "capacity"));
    let fill = s(item, "fillType");
    ui.horizontal(|ui| {
        ui.label(RichText::new(s(item, "title")).size(12.0));
        if let Some(m) = mode {
            mode_tag(ui, lang, m);
        }
        if let Some((text, col)) = remaining {
            ui.label(RichText::new(text).size(11.0).color(col));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{} / {}", units.qty(lang, fill, lvl), units.qty(lang, fill, cap))).size(12.0).strong());
        });
    });
    bar(ui, (lvl / cap.max(1.0)) as f32, color, ui.available_width());
    ui.add_space(4.0);
}

/// Clé du site dans la liste des éléments ignorés de la sauvegarde (même table que les champs « pâturage » et les bâtiments d'animaux).
pub fn mute_key(site_id: &str) -> String {
    format!("prod:{site_id}")
}

pub fn is_muted(ignored: &[String], site_id: &str) -> bool {
    ignored.iter().any(|i| i.strip_prefix("prod:") == Some(site_id))
}

/// Chaîne activée par le joueur (qu'elle tourne ou non). Export 0.7.0 sans `enabled` : tout état autre que « inactive ».
fn is_enabled(c: &Value) -> bool {
    c.get("enabled").and_then(Value::as_bool).unwrap_or_else(|| b(c, "active") || s(c, "status") != "inactive")
}

/// Dessine le bloc d'un site ; renvoie `Some(on)` si le joueur a cliqué sur « ne plus surveiller » (on) / « surveiller à nouveau » (off).
fn site_card(ui: &mut egui::Ui, lang: Lang, units: &Units, site: &Value, muted_now: bool, hist: &HistoryView, prices: &HashMap<String, f64>) -> Option<bool> {
    let mut toggle: Option<bool> = None;
    let fr = lang == Lang::Fr;
    let chains = arr(site, "chains");
    let states: Vec<Chain> = chains.iter().map(|c| chain_state(site, c)).collect();
    let st = site_state(site);
    let shared = b(site, "sharedThroughput");
    let n_enabled = chains.iter().filter(|c| is_enabled(c)).count().max(1);
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            // le nom prend la place qui reste à gauche des étiquettes et se tronque (sinon il passe sous « En marche »)
            let reserve = if muted_now { 190.0 } else { 90.0 };
            ui.allocate_ui_with_layout(egui::vec2((ui.available_width() - reserve).max(60.0), 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(s(site, "name").replace('\u{a0}', " ")).strong().color(if muted_now { MUTED } else { TEXT })).truncate());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match st {
                    Site::Running => tag(ui, if fr { "En marche" } else { "Running" }, GREEN),
                    Site::Blocked => tag(ui, if fr { "Bloquée" } else { "Blocked" }, RED),
                    Site::Idle => tag(ui, if fr { "À l'arrêt" } else { "Idle" }, MUTED),
                }
                if muted_now {
                    tag(ui, if fr { "Non surveillée" } else { "Not monitored" }, MUTED);
                }
            });
        });
        let label = match (muted_now, fr) {
            (false, true) => "Ne plus surveiller (alertes, bandeaux)",
            (false, false) => "Stop monitoring (alerts, banners)",
            (true, true) => "Surveiller à nouveau cette usine",
            (true, false) => "Monitor this factory again",
        };
        if ui.small_button(label).clicked() {
            toggle = Some(!muted_now);
        }
        ui.add_space(4.0);
        // débit partagé ou indépendant (valeur lue dans le jeu pour chaque site)
        let (title, text, col) = if shared {
            (
                if fr { "Débit partagé" } else { "Shared throughput" },
                if fr { "Les chaînes activées se partagent le débit du site : chacune tourne à 1 / nombre de chaînes activées." } else { "Enabled chains share the site's throughput: each runs at 1 / number of enabled chains." },
                ORANGE,
            )
        } else {
            (
                if fr { "Débit indépendant" } else { "Independent throughput" },
                if fr { "Chaque chaîne activée tourne à 100 % : le débit n'est pas partagé." } else { "Each enabled chain runs at 100 %: throughput is not shared." },
                GREEN,
            )
        };
        egui::Frame::new().fill(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 30)).corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(11.5).strong().color(col));
            ui.label(RichText::new(text).size(11.0).color(MUTED));
        });
        ui.add_space(8.0);

        ui.label(RichText::new(if fr { "CHAÎNES" } else { "CHAINS" }).size(10.0).color(FAINT).strong());
        let mut shown = 0;
        for (c, cs) in chains.iter().zip(&states) {
            if *cs == Chain::Off {
                continue;
            }
            shown += 1;
            ui.horizontal(|ui| {
                dot(ui, match cs {
                    Chain::Running => GREEN,
                    Chain::Blocked(_) => ORANGE,
                    Chain::Off => FAINT,
                });
                ui.label(RichText::new(s(c, "name")).size(12.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match cs {
                    Chain::Blocked(why) => {
                        let t = match (why, fr) {
                            (Why::MissingInput, true) => "entrée manquante",
                            (Why::MissingInput, false) => "missing input",
                            (Why::OutputFull, true) => "sortie pleine",
                            (Why::OutputFull, false) => "output full",
                            (Why::Unknown, true) => "arrêtée",
                            (Why::Unknown, false) => "stopped",
                        };
                        ui.label(RichText::new(t).size(11.0).color(ORANGE));
                    }
                    _ => {
                        let cph = f(c, "cyclesPerHour");
                        let eff = if shared { cph / n_enabled as f64 } else { cph };
                        ui.label(muted(format!("{}/h · {} €/h", fmt_dec(lang, eff, 1), fmt_dec(lang, f(c, "costsPerActiveHour"), 0))));
                        let m = chain_margin(c, prices, eff);
                        let (txt, col) = margin_label(lang, &m);
                        ui.label(RichText::new(txt).size(11.5).strong().color(col)).on_hover_ui(|ui| {
                            ui.set_max_width(340.0);
                            ui.label(margin_tip(lang, &m));
                        });
                    }
                });
            });
        }
        if shown == 0 {
            ui.label(muted(if fr { "Aucune chaîne activée." } else { "No enabled chain." }));
        }
        let off: Vec<&Value> = chains.iter().zip(&states).filter(|(_, s)| **s == Chain::Off).map(|(c, _)| c).collect();
        if !off.is_empty() {
            egui::CollapsingHeader::new(RichText::new(format!("{} {}", off.len(), if fr { "chaînes désactivées" } else { "disabled chains" })).size(11.0).color(MUTED)).id_salt(("off", s(site, "id"))).show(ui, |ui| {
                for c in off {
                    ui.horizontal(|ui| {
                        dot(ui, FAINT);
                        ui.label(muted(s(c, "name")));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(muted(format!("{}/h", fmt_dec(lang, f(c, "cyclesPerHour"), 1))));
                            // marge si cette chaîne tournait seule : aide à choisir laquelle activer
                            let m = chain_margin(c, prices, f(c, "cyclesPerHour"));
                            let (txt, col) = margin_label(lang, &m);
                            ui.label(RichText::new(txt).size(11.0).color(col)).on_hover_ui(|ui| {
                                ui.set_max_width(340.0);
                                ui.label(margin_tip(lang, &m));
                            });
                        });
                    });
                }
            });
        }

        // entrées / sorties utiles : celles des chaînes activées, ou qui contiennent quelque chose
        let used_in: HashSet<&str> = chains.iter().filter(|c| is_enabled(c)).flat_map(|c| arr(c, "inputs")).map(|i| s(i, "fillType")).collect();
        let used_out: HashSet<&str> = chains.iter().filter(|c| is_enabled(c)).flat_map(|c| arr(c, "outputs")).map(|i| s(i, "fillType")).collect();
        let inputs: Vec<&Value> = arr(site, "inputs").iter().filter(|i| used_in.contains(s(i, "fillType")) || f(i, "level") > 0.0).collect();
        let outputs: Vec<&Value> = arr(site, "outputs").iter().filter(|o| used_out.contains(s(o, "fillType")) || f(o, "level") > 0.0).collect();
        if !inputs.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(if fr { "ENTRÉES" } else { "INPUTS" }).size(10.0).color(FAINT).strong());
            for i in inputs {
                let frac = f(i, "level") / f(i, "capacity").max(1.0);
                // « tient N jours » : mesuré sur l'historique des niveaux, sinon plein régime (matières consommées par une chaîne activée)
                let remaining = if b(i, "needed") {
                    let key = format!("in:{}:{}", s(site, "id"), s(i, "fillType"));
                    autonomy::input_estimate(hist.levels.get(&key), site, s(i, "fillType"), f(i, "level")).map(|e| {
                        let urgent = autonomy::days(e).map(|d| d < 3.0).unwrap_or(false);
                        (autonomy::describe(lang, e), if urgent { ORANGE } else { MUTED })
                    })
                } else {
                    None
                };
                level_row(ui, units, lang, i, if frac < 0.15 { ORANGE } else { BLUE }, None, remaining);
            }
        }
        if !outputs.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(if fr { "SORTIES" } else { "OUTPUTS" }).size(10.0).color(FAINT).strong());
            for o in outputs {
                let frac = f(o, "level") / f(o, "capacity").max(1.0);
                level_row(ui, units, lang, o, if frac > 0.9 { ORANGE } else { GREEN }, Some(s(o, "mode")), None);
            }
        }
    });
    toggle
}

/// Renvoie (clé du site, ne plus surveiller) quand le joueur bascule la surveillance d'un site.
pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut ProductionsState) -> Option<(String, bool)> {
    let fr = lang == Lang::Fr;
    let mut mute: Option<(String, bool)> = None;
    let units = Units::new(snap, settings);
    let sites: Vec<&Value> = list(snap.data("productions")).iter().collect();
    let total_chains: usize = sites.iter().map(|p| arr(p, "chains").len()).sum();
    let running: usize = sites.iter().map(|p| arr(p, "chains").iter().filter(|c| chain_state(p, c) == Chain::Running).count()).sum();
    let blocked_sites = sites.iter().filter(|p| site_state(p) == Site::Blocked && !is_muted(&hist.ignored, s(p, "id"))).count();
    let cost: f64 = sites.iter().flat_map(|p| arr(p, "chains").iter().filter(move |c| chain_state(p, c) == Chain::Running)).map(|c| f(c, "costsPerActiveHour")).sum();
    let active_sites = sites.iter().filter(|p| site_state(p) == Site::Running).count();
    let prices = best_prices(snap.data("market"));
    // marge estimée des chaînes en marche (cadence réelle : débit partagé = divisé par le nombre de chaînes activées)
    let (mut margin_sum, mut margin_unknown) = (0.0, 0usize);
    for p in &sites {
        let n_on = arr(p, "chains").iter().filter(|c| is_enabled(c)).count().max(1) as f64;
        for c in arr(p, "chains").iter().filter(|c| chain_state(p, c) == Chain::Running) {
            let cph = f(c, "cyclesPerHour");
            let m = chain_margin(c, &prices, if b(p, "sharedThroughput") { cph / n_on } else { cph });
            if m.complete() { margin_sum += m.per_hour } else { margin_unknown += 1 }
        }
    }

    split(ui, &[1.0, 1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => kpi(ui, if fr { "Sites de production" } else { "Production sites" }, &sites.len().to_string(), &format!("{active_sites} {}", if fr { "en marche" } else { "running" }), MUTED, TEXT),
        1 => kpi(ui, if fr { "Chaînes en marche" } else { "Chains running" }, &format!("{running} / {total_chains}"), &format!("{} {active_sites} {}", if fr { "sur" } else { "on" }, if fr { "sites" } else { "sites" }), GREEN, TEXT),
        2 => kpi(ui, if fr { "Coût d'exploitation" } else { "Operating cost" }, &format!("{} €/h", fmt_int(lang, cost)), &format!("{} {}{} €/h{}", if fr { "marge estimée" } else { "estimated margin" }, if margin_sum > 0.0 { "+" } else { "" }, fmt_int(lang, margin_sum), if margin_unknown > 0 { if fr { format!(" ({margin_unknown} sans prix)") } else { format!(" ({margin_unknown} unpriced)") } } else { String::new() }), if margin_sum >= 0.0 { GREEN } else { RED }, TEXT),
        _ => kpi(ui, if fr { "Blocages" } else { "Blockages" }, &blocked_sites.to_string(), if fr { "sites avec une chaîne activée arrêtée" } else { "sites with a stopped enabled chain" }, if blocked_sites > 0 { ORANGE } else { MUTED }, if blocked_sites > 0 { ORANGE } else { TEXT }),
    });
    ui.add_space(12.0);

    ui.horizontal(|ui| {
        let mut chip = |ui: &mut egui::Ui, f: Filter, label: &str| {
            if ui.selectable_label(st.filter == f, label).clicked() {
                st.filter = f;
            }
        };
        chip(ui, Filter::All, if fr { "Tous" } else { "All" });
        chip(ui, Filter::Running, if fr { "En marche" } else { "Running" });
        chip(ui, Filter::Blocked, if fr { "Bloqués" } else { "Blocked" });
        chip(ui, Filter::Idle, if fr { "À l'arrêt" } else { "Idle" });
    });
    ui.add_space(8.0);

    let shown: Vec<&Value> = sites
        .iter()
        .copied()
        .filter(|p| match st.filter {
            Filter::All => true,
            Filter::Running => site_state(p) == Site::Running,
            Filter::Blocked => site_state(p) == Site::Blocked,
            Filter::Idle => site_state(p) == Site::Idle,
        })
        .collect();
    let per_row = ((ui.available_width() / 400.0).floor() as usize).clamp(1, 4);
    for row in shown.chunks(per_row) {
        let ratios = vec![1.0f32; per_row];
        split(ui, &ratios, 16.0, |i, ui| {
            if let Some(site) = row.get(i) {
                if let Some(on) = site_card(ui, lang, &units, site, is_muted(&hist.ignored, s(site, "id")), hist, &prices) {
                    mute = Some((mute_key(s(site, "id")), on));
                }
            }
        });
        ui.add_space(16.0);
    }
    if shown.is_empty() {
        ui.label(muted(if fr { "Aucun site dans ce filtre." } else { "No site in this filter." }));
    }
    mute
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blocked_chain_reason() {
        let site = json!({"inputs": [{"fillType": "EGG", "level": 0.0, "capacity": 2000.0}], "outputs": [{"fillType": "CAKE", "level": 0.0, "capacity": 100.0}]});
        let chain = json!({"active": true, "status": "inactive", "inputs": [{"fillType": "EGG", "amountPerCycle": 4.0}], "outputs": [{"fillType": "CAKE", "amountPerCycle": 2.0}]});
        assert_eq!(chain_state(&site, &chain), Chain::Blocked(Why::MissingInput));
        let full = json!({"inputs": [{"fillType": "EGG", "level": 100.0, "capacity": 2000.0}], "outputs": [{"fillType": "CAKE", "level": 99.0, "capacity": 100.0}]});
        assert_eq!(chain_state(&full, &chain), Chain::Blocked(Why::OutputFull));
        assert_eq!(chain_state(&site, &json!({"active": false, "status": "inactive"})), Chain::Off);
        assert_eq!(chain_state(&site, &json!({"active": true, "status": "running"})), Chain::Running);
        // mod 0.7.1 : la raison vient du jeu, `enabled` distingue « activée mais arrêtée » de « désactivée »
        let bga = json!({"status": "missing_inputs", "enabled": true, "active": false});
        assert_eq!(chain_state(&site, &bga), Chain::Blocked(Why::MissingInput));
        assert_eq!(chain_state(&site, &json!({"status": "no_output_space", "enabled": true, "active": false})), Chain::Blocked(Why::OutputFull));
        assert_eq!(chain_state(&site, &json!({"status": "inactive", "enabled": false, "active": false})), Chain::Off);
        // export 0.7.0 (sans `enabled`, `active` = en marche) : une chaîne « stopped » est bien activée
        assert_eq!(chain_state(&site, &json!({"status": "stopped", "active": false})), Chain::Blocked(Why::Unknown));
    }

    #[test]
    fn chain_margin_values_outputs_minus_inputs_minus_cost() {
        // 10 L de lait à 0,6 €/L -> 4 kg de fromage à 5 €/L, 3 € par heure à 6 cycles/h : 20 − 6 − 0,5 = 13,5 € par cycle
        let chain = json!({"cyclesPerHour": 6.0, "costsPerActiveHour": 3.0, "inputs": [{"fillType": "MILK", "title": "Lait", "amountPerCycle": 10.0}], "outputs": [{"fillType": "CHEESE", "title": "Fromage", "amountPerCycle": 4.0}]});
        let prices: HashMap<String, f64> = [("MILK".to_string(), 0.6), ("CHEESE".to_string(), 5.0)].into_iter().collect();
        let m = chain_margin(&chain, &prices, 6.0);
        assert!(m.complete());
        assert_eq!((m.out_value, m.in_value, m.cost), (20.0, 6.0, 0.5));
        assert_eq!(m.per_cycle(), 13.5);
        assert_eq!(m.per_hour, 81.0);
        // débit partagé entre 2 chaînes : la moitié des cycles
        assert_eq!(chain_margin(&chain, &prices, 3.0).per_hour, 40.5);
        // un prix inconnu rend la marge incomplète (et la nomme) au lieu de la fausser
        let partial = chain_margin(&chain, &[("MILK".to_string(), 0.6)].into_iter().collect(), 6.0);
        assert!(!partial.complete());
        assert_eq!(partial.missing, vec!["Fromage".to_string()]);
        let (txt, _) = margin_label(Lang::Fr, &partial);
        assert_eq!(txt, "marge ?");
        assert_eq!(margin_label(Lang::Fr, &m).0, "marge +81 €/h");
        assert!(margin_tip(Lang::Fr, &partial).contains("Fromage"));
        // marge négative
        let loss = chain_margin(&json!({"cyclesPerHour": 1.0, "costsPerActiveHour": 50.0, "inputs": [{"fillType": "MILK", "amountPerCycle": 100.0}], "outputs": [{"fillType": "CHEESE", "amountPerCycle": 1.0}]}), &prices, 1.0);
        assert!(loss.per_hour < 0.0);
        assert_eq!(best_prices(&json!({"fillTypes": [{"fillType": "A", "bestPrice": 2.0}, {"fillType": "B", "bestPrice": 0.0}]})).len(), 1);
    }

    #[test]
    fn real_productions_if_available() {
        let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        let g = snap.read().unwrap();
        for p in list(g.data("productions")) {
            let states: Vec<_> = arr(p, "chains").iter().map(|c| chain_state(p, c)).collect();
            println!("{:48} {:?} en marche {} bloquées {} off {}", s(p, "name"), site_state(p), states.iter().filter(|c| **c == Chain::Running).count(), states.iter().filter(|c| matches!(c, Chain::Blocked(_))).count(), states.iter().filter(|c| **c == Chain::Off).count());
        }
    }
}
