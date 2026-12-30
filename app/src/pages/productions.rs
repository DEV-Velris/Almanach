//! Écran « Productions » : un bloc par site (chaînes, entrées, sorties), débit partagé ou indépendant, coûts, blocages.
use crate::autonomy;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf};
use crate::layout;
use crate::settings::{Lang, Rules, Settings};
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
    /// d'après une sauvegarde : chaînes activées dont l'état n'a pas pu être calculé
    Unsure,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chain {
    Running,
    Blocked(Why),
    Off,
    Unsure,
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
        return (format!("{} ?", tr(lang, "productions.margin")), pal().faint);
    }
    let v = m.per_hour;
    (format!("{} {}{} €/h", tr(lang, "productions.margin"), if v > 0.0 { "+" } else { "" }, fmt_int(lang, v)), if v >= 0.0 { pal().green } else { pal().red })
}

/// Bulle d'aide d'une marge : le calcul détaillé.
fn margin_tip(lang: Lang, m: &Margin) -> String {
    let e = |v: f64| format!("{} €", fmt_int(lang, v));
    let mut t = trf(lang, "productions.margin_tip", &[("out", &e(m.out_value)), ("in", &e(m.in_value)), ("cost", &e(m.cost)), ("total", &e(m.per_cycle())), ("cycles", &fmt_dec(lang, m.cycles_per_hour, 1))]);
    if !m.complete() {
        t.push_str(&format!("\n{} {}", tr(lang, "productions.margin_unpriced"), m.missing.join(", ")));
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
    // seulement d'après une sauvegarde (`works.rs`) : le mod ne l'écrit jamais
    if status == "unsure" {
        return Chain::Unsure;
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
    } else if states.contains(&Chain::Unsure) {
        Site::Unsure
    } else {
        Site::Idle
    }
}

fn mode_tag(ui: &mut egui::Ui, lang: Lang, mode: &str) {
    match mode {
        "keep" => tag(ui, tr(lang, "productions.mode_keep"), pal().muted),
        "sell" => tag(ui, tr(lang, "productions.mode_sell"), pal().accent),
        "deliver" | "distribute" => tag(ui, tr(lang, "productions.mode_deliver"), pal().blue),
        "" => {}
        o => tag(ui, o, pal().muted),
    }
}

/// Stock dont la sauvegarde donne la quantité mais dont aucune fiche ne donne la contenance : ni « / 0 L », ni barre.
fn bare_row(ui: &mut egui::Ui, units: &Units, lang: Lang, item: &Value) {
    layout::pair(ui, RichText::new(s(item, "title")).size(12.0), RichText::new(units.qty(lang, s(item, "fillType"), f(item, "level"))).size(12.0).strong());
    ui.add_space(4.0);
}

fn level_row(ui: &mut egui::Ui, units: &Units, lang: Lang, item: &Value, color: Color32, mode: Option<&str>, remaining: Option<(String, Color32)>) {
    let (lvl, cap) = (f(item, "level"), f(item, "capacity"));
    let fill = s(item, "fillType");
    let amount = RichText::new(format!("{} / {}", units.qty(lang, fill, lvl), units.qty(lang, fill, cap))).size(12.0).strong();
    if layout::tight(ui) {
        // la quantité face au nom ; étiquette et durée sur une seconde ligne si tout ne tient pas sur la première
        let name = RichText::new(s(item, "title")).size(12.0);
        let extra = mode.filter(|m| !m.is_empty()).map_or(0.0, |_| 90.0) + remaining.as_ref().map_or(0.0, |(t, _)| layout::width_of(ui, &RichText::new(t).size(11.0)) + 8.0);
        if layout::width_of(ui, &name) + layout::width_of(ui, &amount) + extra + 16.0 > ui.available_width() {
            layout::pair(ui, name, amount);
            if extra > 0.0 {
                ui.horizontal_wrapped(|ui| {
                    if let Some(m) = mode {
                        mode_tag(ui, lang, m);
                    }
                    if let Some((text, col)) = remaining {
                        ui.label(RichText::new(text).size(11.0).color(col));
                    }
                });
            }
            bar(ui, (lvl / cap.max(1.0)) as f32, color, ui.available_width());
            ui.add_space(4.0);
            return;
        }
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(s(item, "title")).size(12.0));
        if let Some(m) = mode {
            mode_tag(ui, lang, m);
        }
        if let Some((text, col)) = remaining {
            ui.label(RichText::new(text).size(11.0).color(col));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(amount);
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

/// Sens d'un seuil d'usine : stock d'une matière d'entrée (sous X % de la capacité) ou place restante d'une sortie (sous X %).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    In,
    Out,
}

/// D'où vient le seuil appliqué : la matière elle-même, l'usine, ou le réglage global de l'écran Alertes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Item,
    Site,
    Global,
}

/// Clé d'un seuil personnalisé dans la sauvegarde : `fill` = None pour l'usine entière (`site:<id>:in`), Some pour une matière (`in:<id>:<produit>`).
pub fn threshold_key(site_id: &str, dir: Dir, fill: Option<&str>) -> String {
    let d = if dir == Dir::In { "in" } else { "out" };
    match fill {
        Some(f) => format!("{d}:{site_id}:{f}"),
        None => format!("site:{site_id}:{d}"),
    }
}

/// Seuil appliqué à une matière : celui de la matière s'il existe, sinon celui de l'usine, sinon `global`.
pub fn effective_threshold(custom: &HashMap<String, f64>, global: f64, site_id: &str, dir: Dir, fill: &str) -> (f64, Source) {
    if let Some(v) = custom.get(&threshold_key(site_id, dir, Some(fill))) {
        return (*v, Source::Item);
    }
    if let Some(v) = custom.get(&threshold_key(site_id, dir, None)) {
        return (*v, Source::Site);
    }
    (global, Source::Global)
}

/// Seuil de l'usine entière (celui que les matières sans seuil propre héritent).
pub fn site_threshold(custom: &HashMap<String, f64>, global: f64, site_id: &str, dir: Dir) -> (f64, Source) {
    match custom.get(&threshold_key(site_id, dir, None)) {
        Some(v) => (*v, Source::Site),
        None => (global, Source::Global),
    }
}

/// Chaîne activée par le joueur (qu'elle tourne ou non). Export 0.7.0 sans `enabled` : tout état autre que « inactive ».
fn is_enabled(c: &Value) -> bool {
    c.get("enabled").and_then(Value::as_bool).unwrap_or_else(|| b(c, "active") || s(c, "status") != "inactive")
}

/// Ce que l'écran demande à l'application d'enregistrer.
#[derive(Default)]
pub struct ProductionsAction {
    /// (clé du site, ne plus surveiller)
    pub mute: Option<(String, bool)>,
    /// (clé de seuil, `Some(pct)` = fixer, `None` = revenir à l'héritage)
    pub threshold: Option<(String, Option<f64>)>,
}

/// Une ligne de seuil : étiquette, valeur modifiable (en accent quand elle est propre à cette ligne), origine de la valeur héritée sinon,
/// bouton pour revenir à l'héritage. `own` = niveau de la ligne (Item ou Site). Renvoie `Some(Some(v))` si la valeur change, `Some(None)` pour l'héritage.
fn thr_row(ui: &mut egui::Ui, lang: Lang, indent: bool, label: &str, value: f64, source: Source, own: Source, off: bool) -> Option<Option<f64>> {
    let mut out = None;
    let custom = source == own;
    let text = RichText::new(label).size(12.0).color(if off { pal().faint } else { pal().text });
    // 270 : champ, bouton et provenance ; un libellé qui ne tient pas à côté passe au-dessus
    let above = layout::tight(ui) && layout::width_of(ui, &text) + 270.0 > ui.available_width();
    if above {
        ui.add(egui::Label::new(text.clone()).wrap());
    }
    ui.horizontal(|ui| {
        ui.set_min_height(CTRL_H);
        if indent {
            ui.add_space(12.0);
        }
        if !above {
            ui.add(egui::Label::new(text).truncate());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // emplacement de largeur fixe, vide quand la valeur est héritée : les champs restent alignés d'une ligne à l'autre
            ui.allocate_ui_with_layout(egui::vec2(92.0, CTRL_H), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if custom && button_ghost_small(ui, tr(lang, "productions.thr_reset")).clicked() {
                    out = Some(None);
                }
            });
            let mut v = value;
            if drag_value(ui, lang, &mut v, 2.0..=80.0, 0.1, percent(lang), custom).changed() {
                out = Some(Some(v));
            }
            if !custom {
                let from = match source {
                    Source::Site => tr(lang, "productions.thr_from_site"),
                    _ => tr(lang, "productions.thr_from_global"),
                };
                ui.label(RichText::new(from).size(10.5).color(pal().faint));
            }
        });
    });
    out
}

/// Contenu de la section « Seuils d'alerte » d'un site : une ligne pour l'usine entière (entrées, sorties), puis une par matière suivie
/// (celles qu'une chaîne activée consomme ou produit). Renvoie (clé de seuil, nouvelle valeur ou `None` pour l'héritage) quand le joueur agit.
pub fn thresholds_ui(ui: &mut egui::Ui, lang: Lang, site: &Value, hist: &HistoryView, rules: &Rules) -> Option<(String, Option<f64>)> {
    let site_id = s(site, "id");
    let mut changed = None;
    let watched = |items: &'static str| -> Vec<&Value> { arr(site, items).iter().filter(|i| b(i, "needed") && f(i, "capacity") > 0.0).collect() };
    let (w_in, w_out) = (watched("inputs"), watched("outputs"));
    ui.label(RichText::new(tr(lang, "productions.thr_help")).size(11.0).color(pal().muted));
    ui.add_space(4.0);
    for (dir, label_site, label_item, global, on, items) in [
        (Dir::In, tr(lang, "productions.thr_in_site"), tr(lang, "productions.thr_in_item"), rules.prod_in_min, rules.prod_in, &w_in),
        (Dir::Out, tr(lang, "productions.thr_out_site"), tr(lang, "productions.thr_out_item"), rules.prod_out_free, rules.prod_out, &w_out),
    ] {
        let (v, src) = site_threshold(&hist.prod_thr, global, site_id, dir);
        if let Some(ch) = thr_row(ui, lang, false, label_site, v, src, Source::Site, !on) {
            changed = Some((threshold_key(site_id, dir, None), ch));
        }
        for it in items {
            let fill = s(it, "fillType");
            let (v, src) = effective_threshold(&hist.prod_thr, global, site_id, dir, fill);
            if let Some(ch) = thr_row(ui, lang, true, &format!("{} · {label_item}", s(it, "title")), v, src, Source::Item, !on) {
                changed = Some((threshold_key(site_id, dir, Some(fill)), ch));
            }
        }
        if !on {
            ui.label(RichText::new(tr(lang, "productions.thr_rule_off")).size(10.5).color(pal().faint));
        }
    }
    changed
}

/// Dessine le bloc d'un site ; renvoie ce que le joueur a demandé : « ne plus surveiller » / « surveiller à nouveau », ou un seuil d'alerte modifié.
/// `saved` : d'après une sauvegarde, donc des valeurs qui peuvent manquer (`prices` vide : aucune marge).
fn site_card(ui: &mut egui::Ui, lang: Lang, units: &Units, site: &Value, muted_now: bool, hist: &HistoryView, prices: &HashMap<String, f64>, rules: &Rules, saved: bool) -> ProductionsAction {
    let missing = |v: &Value, key: &str| saved && v.get(key).is_none();
    // sans prix, ou sans cadence ni coût, pas de marge
    let gains = |c: &Value| !prices.is_empty() && !missing(c, "cyclesPerHour") && !missing(c, "costsPerActiveHour");
    let margin = |ui: &mut egui::Ui, c: &Value, cycles: f64, size: f32| {
        let m = chain_margin(c, prices, cycles);
        let (txt, col) = margin_label(lang, &m);
        let text = RichText::new(txt).size(size).color(col);
        ui.label(if size > 11.0 { text.strong() } else { text }).on_hover_ui(|ui| {
            ui.set_max_width(340.0);
            ui.label(margin_tip(lang, &m));
        });
    };
    let rate = |c: &Value, share: f64| if missing(c, "cyclesPerHour") { "—/h".to_string() } else { format!("{}/h", fmt_dec(lang, f(c, "cyclesPerHour") / share, 1)) };
    let mut toggle: Option<bool> = None;
    let mut threshold: Option<(String, Option<f64>)> = None;
    let site_id = s(site, "id");
    let chains = arr(site, "chains");
    let states: Vec<Chain> = chains.iter().map(|c| chain_state(site, c)).collect();
    let st = site_state(site);
    let shared = b(site, "sharedThroughput");
    let n_enabled = chains.iter().filter(|c| is_enabled(c)).count().max(1);
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let name = RichText::new(s(site, "name").replace('\u{a0}', " ")).strong().color(if muted_now { pal().muted } else { pal().text });
        let tags = |ui: &mut egui::Ui| {
            match st {
                Site::Running => tag_dot(ui, tr(lang, "productions.site_running"), pal().green),
                Site::Blocked => tag_dot(ui, tr(lang, "productions.site_blocked"), pal().red),
                Site::Idle => tag_dot(ui, tr(lang, "productions.site_idle"), pal().muted),
                Site::Unsure => tag_dot(ui, tr(lang, "source.chain_unsure"), pal().muted),
            }
            if muted_now {
                tag(ui, tr(lang, "productions.not_monitored"), pal().muted);
            }
        };
        if layout::tight(ui) {
            layout::lead(ui, None, name, tags);
        } else {
            ui.horizontal(|ui| {
                // le nom prend la place qui reste à gauche des étiquettes et se tronque (sinon il passe sous « En marche »)
                let reserve = if muted_now { 190.0 } else { 90.0 };
                ui.allocate_ui_with_layout(egui::vec2((ui.available_width() - reserve).max(60.0), 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(name).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), tags);
            });
        }
        let label = tr(lang, if muted_now { "productions.unmute" } else { "productions.mute" });
        if button_small(ui, label).clicked() {
            toggle = Some(!muted_now);
        }
        ui.add_space(4.0);
        // débit partagé ou indépendant (valeur lue dans le jeu pour chaque site)
        let (title, text, col) = if shared {
            (
                tr(lang, "productions.shared_title"),
                tr(lang, "productions.shared_text"),
                pal().orange,
            )
        } else {
            (
                tr(lang, "productions.independent_title"),
                tr(lang, "productions.independent_text"),
                pal().green,
            )
        };
        if missing(site, "sharedThroughput") {
            ui.add(egui::Label::new(muted(tr(lang, "source.no_recipes"))).wrap());
        } else {
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 30)).corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(title).size(11.5).strong().color(col));
                ui.label(RichText::new(text).size(11.0).color(pal().muted));
            });
        }
        ui.add_space(8.0);

        ui.label(RichText::new(tr(lang, "productions.chains_head")).size(10.0).color(pal().faint).strong());
        let mut shown = 0;
        for (c, cs) in chains.iter().zip(&states) {
            if *cs == Chain::Off {
                continue;
            }
            shown += 1;
            let color = match cs {
                Chain::Running => pal().green,
                Chain::Blocked(_) => pal().orange,
                Chain::Off | Chain::Unsure => pal().faint,
            };
            layout::lead(ui, Some(color), RichText::new(s(c, "name")).size(12.5), |ui| match cs {
                Chain::Blocked(why) => {
                    let key = match why {
                        Why::MissingInput => "productions.why_missing_input",
                        Why::OutputFull => "productions.why_output_full",
                        Why::Unknown => "productions.why_unknown",
                    };
                    ui.label(RichText::new(tr(lang, key)).size(11.0).color(pal().orange));
                }
                Chain::Unsure => {
                    ui.label(muted(tr(lang, "source.chain_unsure")));
                }
                _ if saved => {
                    let cost = if missing(c, "costsPerActiveHour") { "—".into() } else { fmt_dec(lang, f(c, "costsPerActiveHour"), 0) };
                    let share = if shared { n_enabled as f64 } else { 1.0 };
                    ui.label(muted(format!("{} · {cost} €/h", rate(c, share))));
                    if gains(c) {
                        margin(ui, c, f(c, "cyclesPerHour") / share, 11.5);
                    }
                }
                _ => {
                    let cph = f(c, "cyclesPerHour");
                    let eff = if shared { cph / n_enabled as f64 } else { cph };
                    ui.label(muted(format!("{}/h · {} €/h", fmt_dec(lang, eff, 1), fmt_dec(lang, f(c, "costsPerActiveHour"), 0))));
                    margin(ui, c, eff, 11.5);
                }
            });
        }
        if shown == 0 {
            ui.label(muted(tr(lang, "productions.no_enabled_chain")));
        }
        let off: Vec<&Value> = chains.iter().zip(&states).filter(|(_, s)| **s == Chain::Off).map(|(c, _)| c).collect();
        if !off.is_empty() {
            collapsing(ui, ("off", s(site, "id")), RichText::new(trf(lang, "productions.disabled_chains", &[("n", &off.len())])).size(11.0).color(pal().muted), |ui| {
                for c in off {
                    layout::lead(ui, Some(pal().faint), muted(s(c, "name")), |ui| {
                        ui.label(muted(rate(c, 1.0)));
                        if saved && !gains(c) {
                            return;
                        }
                        // marge si cette chaîne tournait seule : aide à choisir laquelle activer
                        margin(ui, c, f(c, "cyclesPerHour"), 11.0);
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
            ui.label(RichText::new(tr(lang, "productions.inputs_head")).size(10.0).color(pal().faint).strong());
            for i in inputs {
                if missing(i, "capacity") {
                    bare_row(ui, units, lang, i);
                    continue;
                }
                let frac = f(i, "level") / f(i, "capacity").max(1.0);
                // « tient N jours » : mesuré sur l'historique des niveaux, sinon plein régime (matières consommées par une chaîne activée)
                let remaining = if b(i, "needed") {
                    let key = format!("in:{}:{}", s(site, "id"), s(i, "fillType"));
                    autonomy::input_estimate(hist.levels.get(&key), site, s(i, "fillType"), f(i, "level")).map(|e| {
                        let urgent = autonomy::days(e).map(|d| d < 3.0).unwrap_or(false);
                        (autonomy::describe(lang, e), if urgent { pal().orange } else { pal().muted })
                    })
                } else {
                    None
                };
                let min = effective_threshold(&hist.prod_thr, rules.prod_in_min, site_id, Dir::In, s(i, "fillType")).0;
                level_row(ui, units, lang, i, if frac * 100.0 < min { pal().orange } else { pal().blue }, None, remaining);
            }
        }
        if !outputs.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(tr(lang, "productions.outputs_head")).size(10.0).color(pal().faint).strong());
            for o in outputs {
                if missing(o, "capacity") {
                    bare_row(ui, units, lang, o);
                    continue;
                }
                let frac = f(o, "level") / f(o, "capacity").max(1.0);
                let min = effective_threshold(&hist.prod_thr, rules.prod_out_free, site_id, Dir::Out, s(o, "fillType")).0;
                level_row(ui, units, lang, o, if (1.0 - frac) * 100.0 < min { pal().orange } else { pal().green }, Some(s(o, "mode")), None);
            }
        }
        // sans fiche : ce que contient l'usine, entrées et sorties confondues (jamais dans l'export du mod)
        let stocks = arr(site, "stocks");
        if !stocks.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(tr(lang, "source.stocks_head")).size(10.0).color(pal().faint).strong());
            stocks.iter().for_each(|i| bare_row(ui, units, lang, i));
        }
        // sans contenance connue : pas de seuil à régler
        if saved && !arr(site, "inputs").iter().chain(arr(site, "outputs")).any(|i| b(i, "needed") && f(i, "capacity") > 0.0) {
            return;
        }

        // seuils d'alerte : usine entière, puis chaque matière suivie
        let n_custom = hist.prod_thr.keys().filter(|k| k.split(':').nth(1) == Some(site_id)).count();
        ui.add_space(6.0);
        let head = format!("{}{}", tr(lang, "productions.thr_title"), if n_custom > 0 { format!(" · {}", trf(lang, "productions.thr_custom", &[("n", &n_custom)])) } else { String::new() });
        collapsing(ui, ("thr", site_id), RichText::new(head).size(11.0).color(if n_custom > 0 { pal().accent } else { pal().muted }), |ui| {
            threshold = thresholds_ui(ui, lang, site, hist, rules);
        });
    });
    ProductionsAction { mute: toggle.map(|on| (mute_key(site_id), on)), threshold }
}

/// Renvoie ce que le joueur a changé : surveillance d'un site, ou seuil d'alerte d'une usine / d'une matière.
pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut ProductionsState) -> ProductionsAction {
    let mut action = ProductionsAction::default();
    let saved = snap.save.is_some();
    if snap.save.as_ref().is_some_and(|save| save.no_animals) {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(muted(tr(lang, "source.no_sites"))).wrap());
        });
        return action;
    }
    let units = Units::new(snap, settings);
    let sites: Vec<&Value> = list(snap.data("productions")).iter().collect();
    if saved {
        super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Sites, crate::save::Cut::Stocks]);
        super::source::sheet_notes(ui, super::source::missing_sheets(lang, &sites, super::source::WORKS_NOTES));
        if !sites.is_empty() {
            ui.add(egui::Label::new(muted(tr(lang, "source.sites_note"))).wrap());
        }
        ui.add_space(8.0);
    }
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

    let margin_text = format!("{} {}{} €/h{}", tr(lang, "productions.kpi_margin"), if margin_sum > 0.0 { "+" } else { "" }, fmt_int(lang, margin_sum), if margin_unknown > 0 { trf(lang, "productions.kpi_unpriced", &[("n", &margin_unknown)]) } else { String::new() });

    // d'après une sauvegarde : le coût des chaînes dont on ne sait pas si elles tournent n'est pas compté, et leur marge non plus
    let count = |wanted: fn(Chain) -> bool| sites.iter().flat_map(|p| arr(p, "chains").iter().map(move |c| chain_state(p, c))).filter(|c| wanted(*c)).count();
    let unsure = count(|c| c == Chain::Unsure);
    let blocked = count(|c| matches!(c, Chain::Blocked(_)));
    // aucune chaîne activée dont l'état se calcule : un 0 passerait pour une mesure
    let blind = unsure > 0 && running + blocked == 0;
    let or_dash = |value: String| if blind { "—".to_string() } else { value };
    let unknown = trf(lang, "source.chains_unsure", &[("n", &unsure)]);
    let saved_cost = if unsure > 0 { trf(lang, "source.at_least", &[("qty", &format!("{} €/h", fmt_int(lang, cost)))]) } else { format!("{} €/h", fmt_int(lang, cost)) };
    layout::kpis(ui, 4, |i, ui| match i {
        0 if blind => kpi_fit(ui, tr(lang, "productions.kpi_sites"), &sites.len().to_string(), "", pal().muted, pal().text),
        1 if unsure > 0 => kpi_fit(ui, tr(lang, "productions.kpi_chains"), &or_dash(format!("{running} / {total_chains}")), &unknown, pal().muted, pal().text),
        2 if saved && !prices.is_empty() && unsure == 0 => kpi_fit(ui, tr(lang, "productions.kpi_cost"), &saved_cost, &margin_text, if margin_sum >= 0.0 { pal().green } else { pal().red }, pal().text),
        2 if saved => kpi_fit(ui, tr(lang, "productions.kpi_cost"), &or_dash(saved_cost.clone()), "", pal().muted, pal().text),
        3 if unsure > 0 => kpi_fit(ui, tr(lang, "productions.kpi_blockages"), &or_dash(blocked_sites.to_string()), &unknown, pal().muted, if blocked_sites > 0 { pal().orange } else { pal().text }),
        0 => kpi(ui, tr(lang, "productions.kpi_sites"), &sites.len().to_string(), &trf(lang, "productions.kpi_sites_sub", &[("n", &active_sites)]), pal().muted, pal().text),
        1 => kpi(ui, tr(lang, "productions.kpi_chains"), &format!("{running} / {total_chains}"), &trf(lang, "productions.kpi_chains_sub", &[("n", &active_sites)]), pal().green, pal().text),
        2 => kpi(ui, tr(lang, "productions.kpi_cost"), &format!("{} €/h", fmt_int(lang, cost)), &margin_text, if margin_sum >= 0.0 { pal().green } else { pal().red }, pal().text),
        _ => kpi(ui, tr(lang, "productions.kpi_blockages"), &blocked_sites.to_string(), tr(lang, "productions.kpi_blockages_sub"), if blocked_sites > 0 { pal().orange } else { pal().muted }, if blocked_sites > 0 { pal().orange } else { pal().text }),
    });
    ui.add_space(12.0);

    segmented(ui, |ui| {
        let mut seg = |ui: &mut egui::Ui, f: Filter, label: &str| {
            if segment(ui, st.filter == f, label).clicked() {
                st.filter = f;
            }
        };
        seg(ui, Filter::All, tr(lang, "productions.filter_all"));
        seg(ui, Filter::Running, tr(lang, "productions.filter_running"));
        seg(ui, Filter::Blocked, tr(lang, "productions.filter_blocked"));
        seg(ui, Filter::Idle, tr(lang, "productions.filter_idle"));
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
                let a = site_card(ui, lang, &units, site, is_muted(&hist.ignored, s(site, "id")), hist, &prices, &settings.rules, saved);
                action.mute = action.mute.take().or(a.mute);
                action.threshold = action.threshold.take().or(a.threshold);
            }
        });
        ui.add_space(16.0);
    }
    if shown.is_empty() {
        ui.label(muted(tr(lang, "productions.no_site_in_filter")));
    }
    action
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
        // sauvegarde sans fiche : ni en marche, ni bloquée, ni à l'arrêt
        let unsure = json!({"status": "unsure", "enabled": true, "active": false});
        assert_eq!(chain_state(&site, &unsure), Chain::Unsure);
        assert_eq!(site_state(&json!({"chains": [unsure, {"status": "inactive", "enabled": false}]})), Site::Unsure);
        assert_eq!(site_state(&json!({"chains": [unsure, {"status": "running", "enabled": true}]})), Site::Running);
    }

    #[test]
    fn threshold_resolution_item_then_site_then_global() {
        let custom: HashMap<String, f64> = [(threshold_key("A", Dir::In, None), 8.0), (threshold_key("A", Dir::In, Some("MILK")), 25.0)].into_iter().collect();
        assert_eq!(effective_threshold(&custom, 15.0, "A", Dir::In, "MILK"), (25.0, Source::Item));
        assert_eq!(effective_threshold(&custom, 15.0, "A", Dir::In, "EGG"), (8.0, Source::Site));
        // les sorties ne lisent pas les seuils des entrées, ni une autre usine ceux de A
        assert_eq!(effective_threshold(&custom, 10.0, "A", Dir::Out, "MILK"), (10.0, Source::Global));
        assert_eq!(effective_threshold(&custom, 15.0, "B", Dir::In, "MILK"), (15.0, Source::Global));
        assert_eq!(site_threshold(&custom, 15.0, "A", Dir::In), (8.0, Source::Site));
        assert_eq!(site_threshold(&custom, 15.0, "B", Dir::In), (15.0, Source::Global));
        // le réglage global suit : sans seuil personnalisé, changer le global change tout
        assert_eq!(effective_threshold(&HashMap::new(), 22.0, "A", Dir::In, "MILK").0, 22.0);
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
