//! Écran « Ferme » : argent, historique, météo, à surveiller, contrats en cours, machines en service.
use crate::alerts::{Alert, Severity};
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf, trn};
use crate::icons;
use crate::layout;
use crate::settings::{Lang, Rules};
use crate::theme::*;
use eframe::egui::{self, Color32, CornerRadius, RichText};
use serde_json::Value;

/// (libellé, icône, couleur) d'un type de météo du jeu.
pub fn weather(lang: Lang, ty: &str) -> (&'static str, &'static str, Color32) {
    match ty {
        "SUN" => (tr(lang, "farm.sunny"), icons::SUN, pal().accent),
        "PARTIALLY_CLOUDY" => (tr(lang, "farm.partly_cloudy"), icons::CLOUD_SUN, pal().accent),
        "CLOUDY" => (tr(lang, "farm.cloudy"), icons::CLOUD, pal().muted),
        "RAIN" => (tr(lang, "farm.rain"), icons::RAIN, pal().blue),
        "SNOW" => (tr(lang, "farm.snow"), icons::SNOW, pal().text),
        "HAIL" => (tr(lang, "farm.hail"), icons::HAIL, pal().blue),
        "FOG" => (tr(lang, "farm.fog"), icons::FOG, pal().muted),
        _ => ("—", icons::CLOUD, pal().muted),
    }
}

fn season(lang: Lang, period: i64) -> &'static str {
    match ((period - 1).rem_euclid(12)) / 3 {
        0 => tr(lang, "farm.spring"),
        1 => tr(lang, "farm.summer"),
        2 => tr(lang, "farm.autumn"),
        _ => tr(lang, "farm.winter"),
    }
}

pub fn season_of(snap: &Snapshot, lang: Lang) -> &'static str {
    snap.sections.get("farm").map(|s| season(lang, f(&s.game_time, "period") as i64)).unwrap_or("")
}

fn clock(lang: Lang, h: i64) -> String {
    trf(lang, "fmt.hour", &[("h", &h)])
}

/// « 3 champs », au pluriel de la langue.
fn counted(lang: Lang, key: &str, n: i64) -> String {
    trn(lang, key, n, &[("n", &n)])
}

fn in_hours(lang: Lang, n: i64) -> String {
    if n <= 0 { tr(lang, "farm.now").into() } else { trf(lang, "farm.in_hours", &[("n", &n)]) }
}

/// Lignes de résumé des prochaines heures : fin de la pluie en cours, retour du soleil, prochaine averse.
pub fn outlook_lines(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang) {
    use crate::weather as wx;
    let slots = wx::slots(snap);
    if slots.is_empty() {
        return;
    }
    let o = wx::outlook(&slots);
    let mut line = |ui: &mut egui::Ui, text: String, color: Color32| {
        ui.label(RichText::new(text).size(12.5).strong().color(color));
    };
    if o.wet_now {
        match o.dry_at {
            Some((n, h)) => line(ui, trf(lang, "farm.rain_until", &[("time", &clock(lang, h)), ("when", &in_hours(lang, n))]), pal().blue),
            None => line(ui, trf(lang, "farm.rain_at_least", &[("n", &o.span)]), pal().blue),
        }
    } else {
        match (o.rain_at, o.rain_len) {
            (Some((n, h)), len) => {
                let l = len.unwrap_or(1);
                let key = if l > 1 { "farm.next_rain_for" } else { "farm.next_rain" };
                line(ui, trf(lang, key, &[("time", &clock(lang, h)), ("when", &in_hours(lang, n)), ("n", &l)]), pal().blue);
            }
            _ => line(ui, trf(lang, "farm.no_rain", &[("n", &o.span)]), pal().green),
        }
    }
    if !o.sunny_now {
        match o.sun_at {
            Some((n, h)) => line(ui, trf(lang, "farm.fair_back", &[("time", &clock(lang, h)), ("when", &in_hours(lang, n))]), pal().accent),
            None => line(ui, trf(lang, "farm.no_fair", &[("n", &o.span)]), pal().muted),
        }
    }

}

/// Météo des prochaines heures : résumé, frise de 24 h, phases.
fn hourly_outlook(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang) {
    use crate::weather as wx;
    let slots = wx::slots(snap);
    if slots.is_empty() {
        return;
    }
    ui.add_space(6.0);
    outlook_lines(ui, snap, lang);
    // frise : un segment par heure, colorée selon le temps ; survol = détail
    ui.add_space(6.0);
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::hover());
    let n = slots.len() as f32;
    let seg = width / n;
    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(width, 14.0));
    for (i, sl) in slots.iter().enumerate() {
        let (_, _, col) = weather(lang, &sl.ty);
        let col = if sl.ty == "CLOUDY" { col.gamma_multiply(0.55) } else { col };
        let r = egui::Rect::from_min_size(egui::pos2(bar.min.x + seg * i as f32, bar.min.y), egui::vec2(seg - 1.0, bar.height()));
        ui.painter().rect_filled(r, CornerRadius::same(2), col);
        // pas de repère trop près du premier : les deux textes se chevaucheraient
        if i == 0 || (sl.hour % 6 == 0 && seg * i as f32 > 26.0) {
            ui.painter().text(egui::pos2(r.min.x, bar.max.y + 3.0), egui::Align2::LEFT_TOP, clock(lang, sl.hour), egui::FontId::proportional(10.0), pal().muted);
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let i = (((pos.x - rect.min.x) / seg) as usize).min(slots.len() - 1);
        let sl = &slots[i];
        let (label, _, _) = weather(lang, &sl.ty);
        if snap.save.is_some() {
            // ni température ni vent dans une sauvegarde
            resp.on_hover_text(format!("{} · {label}", clock(lang, sl.hour)));
        } else {
            resp.on_hover_text(trf(lang, "farm.hour_tooltip",&[("time", &clock(lang, sl.hour)), ("label", &label), ("temp", &fmt_dec(lang, sl.temp, 1)), ("wind", &fmt_dec(lang, sl.wind, 0))]));
        }
    }

    // phases : « Pluie 13 h → 14 h (1 h) »
    ui.add_space(4.0);
    for p in wx::phases(&slots).iter().take(5) {
        let (mut label, glyph, col) = weather(lang, &p.ty);
        // « Soleil » à 23 h n'a pas de sens : la nuit, le jeu garde le type SUN, on affiche « Dégagé »
        if p.ty == "SUN" && (p.from_hour >= 21 || p.from_hour < 6) {
            label = tr(lang, "farm.clear");
        }
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            icons::paint(ui, r.center(), glyph, 14.0, col);
            ui.allocate_ui_with_layout(egui::vec2(84.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new(label).size(12.0));
            });
            let from = if p.from_ahead == 0 { tr(lang, "farm.now").to_string() } else { clock(lang, p.from_hour) };
            let range = match p.to_hour {
                Some(to) => format!("{from} – {}", clock(lang, to)),
                None => if p.from_ahead == 0 { from } else { trf(lang, "farm.from_time", &[("time", &from)]) },
            };
            ui.label(muted(format!("{range}  ·  {} h", p.hours)));
        });
    }
}

fn machines_in_use(snap: &Snapshot) -> Vec<&Value> {
    list(snap.data("vehicles"))
        .iter()
        .filter(|v| b(v, "motorized") && s(v, "category") != "HANDTOOLSMISC" && (b(v, "motorOn") || b(v, "entered") || b(v, "ai")))
        .collect()
}

fn alert_tag(lang: Lang, key: &str) -> (&'static str, Color32) {
    match key.split(':').next().unwrap_or("") {
        "harvest" => (tr(lang, "farm.tag_ready"), pal().green),
        "ph" => ("pH", pal().orange),
        "weeds" => (tr(lang, "farm.tag_weeds"), pal().orange),
        "food" => (tr(lang, "farm.tag_food"), pal().orange),
        "water" => (tr(lang, "farm.tag_water"), pal().orange),
        "straw" => (tr(lang, "farm.tag_straw"), pal().orange),
        "silo" => (tr(lang, "farm.tag_silo"), pal().orange),
        "production" => (tr(lang, "farm.tag_production"), pal().orange),
        "loan" => (tr(lang, "farm.tag_loan"), pal().red),
        "demand" => (tr(lang, "farm.tag_demand"), pal().accent),
        "bunker" => (tr(lang, "farm.tag_bunker"), pal().green),
        "rain" => (tr(lang, "farm.tag_rain"), pal().blue),
        "prodin" => (tr(lang, "farm.tag_factory_stock"), pal().orange),
        "prodout" => (tr(lang, "farm.tag_factory_output"), pal().orange),
        "contract" => (tr(lang, "farm.tag_contract"), pal().accent),
        "fuel" => (tr(lang, "farm.tag_fuel"), pal().orange),
        _ => ("", pal().muted),
    }
}

/// Solde affiché ; « — » quand le mod ne l'exporte pas (joueur sans ferme en multijoueur), plutôt que 0 €.
pub fn money_text(lang: Lang, farm: &Value) -> String {
    farm.get("money").and_then(Value::as_f64).map(|m| format!("{} €", fmt_int(lang, m))).unwrap_or("—".into())
}

/// Prêt en cours et ligne du dessous. Avec « Bank And Credit », `farm.loan` reste à 0 : les prêts viennent de `bank.json`, comme sur l'écran Finances.
fn loan_kpi(snap: &Snapshot, lang: Lang) -> (String, String) {
    let farm = snap.data("farm");
    let eur = |v: f64| format!("{} €", fmt_int(lang, v));
    if snap.save.is_some() {
        return match (super::bank::Bank::read(snap), farm.get("loan").and_then(Value::as_f64)) {
            (Some(bank), _) => (eur(bank.outstanding), "Bank And Credit".into()),
            (None, Some(loan)) => (eur(loan), String::new()),
            // Bank And Credit actif mais ses prêts illisibles : surtout pas 0
            (None, None) => ("—".into(), tr(lang, "source.loan_unread").into()),
        };
    }
    match super::bank::Bank::read(snap) {
        Some(bank) => (eur(bank.outstanding), bank.effective_limit.filter(|v| *v > 0.0).map(|v| trf(lang, "farm.can_borrow", &[("amount", &eur(v))])).unwrap_or_default()),
        None => (eur(f(farm, "loan")), format!("{} {}", tr(lang, "kpi.loan_max"), eur(f(farm, "loanMax")))),
    }
}

fn money_chart(ui: &mut egui::Ui, lang: Lang, hist: &HistoryView, saved: bool) {
    let empty = tr(lang, if saved { "source.chart_empty" } else { "chart.empty" });
    crate::chart::line_chart_or(ui, lang, &hist.money, 190.0, pal().accent, &|v| format!("{} €", fmt_int(lang, v)), empty);
}

/// Les quatre chiffres du haut d'après une sauvegarde : (libellé, valeur, ligne du dessous). « — » pour ce qu'elle ne donne pas.
fn saved_kpis(snap: &Snapshot, lang: Lang) -> [(&'static str, String, String); 4] {
    let farm = snap.data("farm");
    let (loan, loan_sub) = loan_kpi(snap, lang);
    let count = |key: &str, field: &str| farm.get("counts").and_then(|c| c.get(field)).and_then(Value::as_f64).map(|n| counted(lang, key, n as i64));
    let lands = [count("farm.fields_count", "fieldsOwned"), count("farm.parcels_count", "farmlandsOwned")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let days = snap.sections.get("farm").map(|sec| f(&sec.game_time, "daysPerPeriod")).unwrap_or(1.0);
    let last_month = snap.data("finances").get("stats").and_then(|st| arr(st, "history").last());
    let (upkeep, upkeep_sub) = match last_month.and_then(|m| m.get("propertyMaintenance")).and_then(Value::as_f64).map(f64::abs) {
        Some(v) if days > 1.0 => (trf(lang, "farm.per_month", &[("amount", &fmt_int(lang, v))]), trf(lang, "source.per_day", &[("amount", &fmt_int(lang, v / days))])),
        Some(v) => (trf(lang, "farm.per_month", &[("amount", &fmt_int(lang, v))]), tr(lang, "finances.last_month").into()),
        None => ("—".into(), tr(lang, "source.upkeep_unknown").into()),
    };
    [
        (tr(lang, "kpi.money"), money_text(lang, farm), tr(lang, "source.at_save").into()),
        (tr(lang, "kpi.loan"), loan, loan_sub),
        (tr(lang, "kpi.area"), farm.get("counts").and_then(|c| c.get("areaHa")).and_then(Value::as_f64).map_or("—".into(), |ha| format!("{} ha", fmt_dec(lang, ha, 1))), lands),
        (tr(lang, "kpi.upkeep"), upkeep, upkeep_sub),
    ]
}

/// Une chose à surveiller : (raison, nom, écran, identifiant).
type Watch = (&'static str, String, &'static str, String);

/// Les lignes d'une catégorie, groupées par raison. Rend l'écran et l'objet cliqués.
fn watch_rows(ui: &mut egui::Ui, lang: Lang, rows: &[Watch]) -> Option<(&'static str, String)> {
    const SHOWN: usize = 5;
    let mut clicked = None;
    let mut heading = "";
    for (reason, name, page, id) in rows.iter().take(SHOWN) {
        // la raison en titre de groupe : le nom garde toute la largeur
        if heading != *reason {
            heading = reason;
            ui.label(RichText::new(tr(lang, reason)).size(11.0).strong().color(pal().orange));
        }
        let widths = col_widths(ui.available_width(), &[1.0]);
        let resp = table_row(ui, &widths, 28.0, false, |_, ui| cell_text(ui, RichText::new(name).size(12.5)));
        if resp.clicked() {
            clicked = Some((*page, id.clone()));
        }
    }
    if rows.len() > SHOWN {
        ui.label(muted(trf(lang, "source.watch_more", &[("n", &(rows.len() - SHOWN))])));
    }
    clicked
}

/// Les alertes d'une sauvegarde en lignes, par groupe : échéances, animaux, usines et stockages, machines, ventes, champs. Le niveau
/// passe devant le nom : il reste lisible quand la colonne est étroite.
fn saved_groups(alerts: &[Alert], lang: Lang) -> [Vec<Watch>; 9] {
    // (groupe, raison, types d'alerte) : dans un groupe, les raisons se suivent dans cet ordre. Les champs ont un groupe par raison :
    // chacun ne montre que ses premières lignes
    const REASONS: [(usize, &str, &[&str]); 16] = [
        (5, "source.watch_harvest", &["harvest"]),
        (6, "source.watch_rain", &["rain"]),
        (7, "source.watch_weeds", &["weeds"]),
        (8, "source.watch_ph", &["ph"]),
        (0, "source.watch_contract", &["contract"]),
        (0, "source.watch_loan", &["loan"]),
        (1, "source.watch_food", &["food", "fooddays"]),
        (1, "source.watch_water", &["water", "waterdays"]),
        (1, "source.watch_straw", &["straw"]),
        (2, "source.watch_stopped", &["production"]),
        (2, "source.watch_input", &["prodin"]),
        (2, "source.watch_output", &["prodout"]),
        (2, "source.watch_silo", &["silo"]),
        (2, "source.watch_bunker", &["bunker"]),
        (3, "vehicles.filter.fuel_low", &["fuel"]),
        (4, "source.watch_demand", &["demand"]),
    ];
    let text = |a: &Alert| match a.kind.as_str() {
        "production" => a.subject.clone(),
        "harvest" | "weeds" | "ph" => {
            let level = match a.kind.as_str() {
                "weeds" => Some(format!("{:.0}{}", a.value, percent(lang))),
                "ph" => Some(format!("pH {}", fmt_dec(lang, a.value, 2))),
                _ => None,
            };
            let crop = Some(a.detail.clone()).filter(|c| !c.is_empty());
            level.into_iter().chain([trf(lang, "map.field_n", &[("id", &a.subject)])]).chain(crop).collect::<Vec<_>>().join(" · ")
        }
        "fooddays" | "waterdays" => format!("{} · {}", crate::autonomy::describe(lang, crate::autonomy::Estimate::Observed(a.value)), a.subject),
        "contract" => format!("{:.0} h · {} {}", a.value, a.subject, a.detail),
        "loan" | "bunker" | "demand" | "rain" => a.title(lang),
        _ => format!("{:.0}{} · {}", a.value, percent(lang), a.subject),
    };
    let mut out: [Vec<Watch>; 9] = Default::default();
    for (group, reason, kinds) in REASONS {
        // l'ordre des alertes reste : la plus pressée devant
        out[group].extend(alerts.iter().filter(|a| kinds.contains(&a.kind.as_str())).map(|a| (reason, text(a), a.category(), a.id.clone())));
    }
    out
}

/// « À surveiller » d'après une sauvegarde : ses alertes et les machines à réparer. Rend l'écran et l'objet cliqués.
fn saved_watch(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, rules: &Rules, hist: &HistoryView, save: &crate::save::SaveView) -> Option<(&'static str, String)> {
    use super::vehicles::{fuel_low, needs_repair, title};
    let mut groups = saved_groups(&crate::alerts::of_save(snap, hist, rules), lang);
    let all = list(snap.data("vehicles"));
    let machine = |v: &Value, reason| (reason, title(lang, v), "machines", s(v, "id").to_string());
    groups[3].splice(0..0, all.iter().filter(|v| needs_repair(v)).map(|v| machine(v, "vehicles.filter.repair")));
    // la règle du carburant est coupée au départ : la liste suit alors le filtre de l'écran Véhicules
    if !rules.fuel {
        groups[3].extend(all.iter().filter(|v| fuel_low(v)).map(|v| machine(v, "vehicles.filter.fuel_low")));
    }
    let mut clicked = None;
    for rows in &groups {
        clicked = watch_rows(ui, lang, rows).or(clicked);
    }
    if groups.iter().all(Vec::is_empty) {
        ui.label(muted(tr(lang, "watch.none")));
    }
    ui.add_space(4.0);
    super::source::blind_spots(ui, lang, snap, save);
    clicked
}

/// La carte des machines d'après une sauvegarde, qui ne dit pas lesquelles étaient en marche.
fn saved_machines(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang) {
    use super::vehicles::{count, has_sheets, Filter};
    ui.label(RichText::new(trf(lang, "vehicles.footer.count", &[("n", &count(snap, Filter::All))])).size(12.5));
    for (filter, key) in [(Filter::Repair, "vehicles.filter.repair"), (Filter::FuelLow, "vehicles.filter.fuel_low"), (Filter::Wash, "vehicles.filter.wash"), (Filter::Repaint, "vehicles.filter.repaint")] {
        // la taille des réservoirs vient des fiches
        if filter == Filter::FuelLow && !has_sheets(snap) {
            continue;
        }
        ui.horizontal(|ui| {
            ui.label(muted(tr(lang, key)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(count(snap, filter).to_string()).size(12.0).strong()));
        });
    }
    ui.add_space(4.0);
    ui.add(egui::Label::new(muted(tr(lang, "source.machines_note"))).wrap());
}

/// Les contrats acceptés d'après une sauvegarde. Rend celui qu'on clique.
fn saved_contracts(ui: &mut egui::Ui, lang: Lang, mine: &[&Value]) -> Option<(&'static str, String)> {
    use super::contracts::{left_text, name, reward_text};
    let mut clicked = None;
    if mine.is_empty() {
        ui.label(muted(tr(lang, "contracts.none")));
    }
    for c in mine.iter().take(3) {
        let widths = col_widths(ui.available_width(), &[1.0]);
        if table_row(ui, &widths, 28.0, false, |_, ui| cell_text(ui, RichText::new(name(lang, c, true)).size(12.5))).clicked() {
            clicked = Some(("contracts", s(c, "id").to_string()));
        }
        ui.label(muted(format!("{} · {:.0}{} · {} {}", reward_text(lang, c, true), f(c, "completion"), percent(lang), left_text(c, true), tr(lang, "contracts.left"))));
        bar(ui, (f(c, "completion") / 100.0) as f32, pal().accent, ui.available_width());
        ui.add_space(8.0);
    }
    if mine.len() > 3 {
        ui.label(muted(trf(lang, "source.watch_more", &[("n", &(mine.len() - 3))])));
    }
    clicked
}

/// Rend l'écran et l'objet que le joueur veut ouvrir (« machines » ou « animals », identifiant).
pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, rules: &Rules, alerts: &[Alert], hist: &HistoryView, money_start: Option<f64>) -> Option<(&'static str, String)> {
    let mut open: Option<(&'static str, String)> = None;
    let farm = snap.data("farm");
    let money = f(farm, "money");
    let counts = farm.get("counts").unwrap_or(&Value::Null);
    let place = snap.data("placeables");
    let saved = snap.save.is_some();
    if saved {
        ui.add(egui::Label::new(muted(tr(lang, "source.note"))).wrap());
        super::source::cut_notes(ui, lang, snap, &crate::save::Cut::ALL);
        ui.add_space(8.0);
    }

    // --- KPI ---
    let from_save = saved.then(|| saved_kpis(snap, lang));
    layout::kpis(ui, 4, |i, ui| match i {
        _ if from_save.is_some() => {
            let (label, value, sub) = &from_save.as_ref().unwrap()[i];
            kpi_fit(ui, label, value, sub, pal().muted, pal().text);
        }
        0 => {
            let delta = money_start.map(|m| money - m).unwrap_or(0.0);
            let (txt, col) = if delta >= 0.0 { (format!("+{} € {}", fmt_int(lang, delta), tr(lang, "kpi.since_open")), pal().green) } else { (format!("{} € {}", fmt_int(lang, delta), tr(lang, "kpi.since_open")), pal().red) };
            kpi(ui, tr(lang, "kpi.money"), &money_text(lang, farm), &txt, col, pal().text);
        }
        1 => {
            let (loan, sub) = loan_kpi(snap, lang);
            kpi(ui, tr(lang, "kpi.loan"), &loan, &sub, pal().muted, pal().text)
        }
        2 => kpi(ui, tr(lang, "kpi.area"), &format!("{} ha", fmt_dec(lang, f(counts, "areaHa"), 1)), &format!("{} · {}", counted(lang, "farm.fields_count", f(counts, "fieldsOwned") as i64), counted(lang, "farm.parcels_count", f(counts, "farmlandsOwned") as i64)), pal().muted, pal().text),
        _ => {
            // entretien réel prélevé par le jeu : dernière entrée de l'historique (mois écoulé), pas la somme
            // des « frais journaliers » des bâtiments (c'est le montant d'UN MOIS du jeu, pas d'un jour)
            let hist_last = snap.data("finances").get("stats").map(|s_| arr(s_, "history")).and_then(|h| h.last());
            let real = hist_last.map(|h| -f(h, "propertyMaintenance")).filter(|v| *v > 0.0);
            let days = snap.sections.get("farm").map(|sec| f(&sec.game_time, "daysPerPeriod")).filter(|d| *d >= 1.0).unwrap_or(1.0);
            let with_upkeep = arr(place, "placeables").iter().filter(|x| f(x, "dailyUpkeep") > 0.0).count();
            let (value, sub) = match real {
                Some(v) => (
                    trf(lang, "farm.per_month", &[("amount", &fmt_int(lang, v))]),
                    {
                        // le singulier vaut aussi pour 0, dans toutes les langues
                        let n = trn(lang, "farm.paid_buildings", with_upkeep as i64, &[("n", &with_upkeep)]);
                        if days > 1.0 {
                            trf(lang, "farm.per_day", &[("amount", &fmt_int(lang, v / days)), ("buildings", &n)])
                        } else {
                            n
                        }
                    },
                ),
                None => (
                    trf(lang, "farm.per_month_estimate", &[("amount", &fmt_int(lang, f(place, "totalDailyUpkeep")))]),
                    trf(lang, "farm.upkeep_buildings", &[("n", &with_upkeep)]),
                ),
            };
            kpi(ui, tr(lang, "kpi.upkeep"), &value, &sub, pal().orange, pal().text)
        }
    });
    ui.add_space(16.0);

    // --- argent + météo ---
    layout::panes(ui, &[1.7, 1.0], layout::SIDE_BY_SIDE, |i, ui, stacked| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                // même hauteur que la carte météo (qui s'allonge avec les prévisions horaires)
                ui.set_min_height(if stacked { 0.0 } else if crate::weather::slots(snap).is_empty() { 300.0 } else if saved { 384.0 } else { 412.0 });
                ui.label(RichText::new(tr(lang, "chart.money")).strong());
                ui.add_space(6.0);
                money_chart(ui, lang, hist, saved);
            });
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !stacked {
                    ui.set_min_height(300.0);
                }
                let w = farm.get("weather").unwrap_or(&Value::Null);
                let (label, _glyph, color) = weather(lang, s(w, "type"));
                ui.label(RichText::new(tr(lang, "weather.title")).strong());
                if saved {
                    ui.label(RichText::new(label).size(22.0).color(color).strong());
                    ui.add(egui::Label::new(muted(tr(lang, "source.no_temperature"))).wrap());
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} °C", fmt_dec(lang, f(w, "temperature"), 1))).size(28.0).strong());
                        ui.vertical(|ui| {
                            ui.label(RichText::new(label).color(color).strong());
                            ui.label(muted(format!("{} {} km/h · {}", tr(lang, "weather.wind"), fmt_dec(lang, f(w, "windSpeed"), 0), s(w, "windCardinal"))));
                        });
                    });
                }
                hourly_outlook(ui, snap, lang);
                ui.add_space(8.0);
                // carte étroite : la vitesse seule, le mot « Vent » est déjà au-dessus
                let short_wind = layout::tight(ui) && ui.available_width() < 370.0;
                for d in arr(w, "daily").iter().take(7) {
                    let (dl, dg, dc) = weather(lang, s(d, "type"));
                    ui.horizontal(|ui| {
                        ui.add_sized([62.0, 20.0], egui::Label::new(muted(trf(lang, "farm.day", &[("n", &(f(d, "day") as i64))]))));
                        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 20.0), egui::Sense::hover());
                        icons::paint(ui, r.center(), dg, 15.0, dc);
                        ui.add_sized([84.0, 20.0], egui::Label::new(RichText::new(dl).size(12.0)));
                        if saved {
                            return;
                        }
                        ui.add_sized([62.0, 20.0], egui::Label::new(RichText::new(format!("{:.0}° / {:.0}°", f(d, "high"), f(d, "low"))).size(12.0).strong()));
                        let speed = format!("{:.0} km/h", f(d, "windSpeed"));
                        ui.label(muted(if short_wind { speed } else { format!("{} {speed}", tr(lang, "weather.wind")) }));
                    });
                }
            });
        }
    });
    ui.add_space(16.0);

    // --- à surveiller / contrats en cours / machines ---
    let mine: Vec<&Value> = list(snap.data("contracts")).iter().filter(|c| b(c, "mine") && !b(c, "finished")).collect();
    let machines = machines_in_use(snap);
    layout::panes(ui, &[1.0, 1.0, 1.0], layout::SIDE_BY_SIDE, |i, ui, stacked| {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if saved {
                ui.label(RichText::new(tr(lang, ["watch.title", "contracts.title", "source.machines"][i])).strong());
                ui.add_space(6.0);
                let save = snap.save.as_deref().unwrap();
                match i {
                    0 => open = saved_watch(ui, snap, lang, rules, hist, save).or(open.take()),
                    2 if save.no_vehicles => {
                        ui.add(egui::Label::new(muted(tr(lang, "source.no_vehicles"))).wrap());
                    }
                    2 => saved_machines(ui, snap, lang),
                    _ if save.no_contracts => {
                        ui.add(egui::Label::new(muted(tr(lang, "source.no_contracts"))).wrap());
                    }
                    _ => open = saved_contracts(ui, lang, &mine).or(open.take()),
                }
                return;
            }
            if !stacked {
                ui.set_min_height(230.0);
            }
            match i {
                0 => {
                    layout::lead(ui, None, RichText::new(tr(lang, "watch.title")).strong(), |ui| {
                        if !alerts.is_empty() {
                            tag(ui, &alerts.len().to_string(), pal().accent);
                        }
                    });
                    ui.add_space(6.0);
                    if alerts.is_empty() {
                        ui.label(muted(tr(lang, "watch.none")));
                    }
                    for a in alerts.iter().take(6) {
                        let color = match a.severity {
                            Severity::Critical => pal().red,
                            Severity::Warn => pal().orange,
                            Severity::Info => pal().green,
                        };
                        let (tg, tc) = alert_tag(lang, &a.key());
                        layout::lead(ui, Some(color), RichText::new(a.title(lang)).size(12.5), |ui| {
                            if !tg.is_empty() {
                                tag(ui, tg, tc);
                            }
                        });
                    }
                    if alerts.len() > 6 {
                        ui.label(muted(trf(lang, "watch.more", &[("n", &(alerts.len() - 6))])));
                    }
                }
                1 => {
                    layout::lead(ui, None, RichText::new(tr(lang, "contracts.title")).strong(), |ui| {
                        tag(ui, &format!("{} {}", mine.len(), tr(lang, "contracts.accepted")), pal().blue);
                    });
                    ui.add_space(6.0);
                    if mine.is_empty() {
                        ui.label(muted(tr(lang, "contracts.none")));
                    }
                    for c in mine.iter().take(3) {
                        layout::lead(ui, None, RichText::new(format!("{} · {} {}", s(c, "title"), tr(lang, "field"), f(c, "field") as i64)).size(12.5), |ui| {
                            ui.label(RichText::new(format!("{} €", fmt_int(lang, f(c, "reward")))).color(pal().accent).strong());
                        });
                        ui.horizontal(|ui| {
                            let costs = f(c, "vehicleCosts");
                            if costs > 0.0 {
                                tag(ui, &format!("{} −{} €", tr(lang, "contracts.rental"), fmt_int(lang, costs)), pal().orange);
                            } else {
                                tag(ui, tr(lang, "contracts.no_rental"), pal().muted);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(muted(format!("{:.0}{pc} · {:.0} h {}", f(c, "completion"), (f(c, "minutesLeft") / 60.0).ceil(), tr(lang, "contracts.left"), pc = percent(lang))));
                            });
                        });
                        bar(ui, (f(c, "completion") / 100.0) as f32, pal().accent, ui.available_width());
                        ui.add_space(8.0);
                    }
                }
                _ => {
                    layout::lead(ui, None, RichText::new(tr(lang, "machines.title")).strong(), |ui| {
                        if !machines.is_empty() {
                            tag(ui, &machines.len().to_string(), pal().green);
                        }
                    });
                    ui.add_space(6.0);
                    if machines.is_empty() {
                        ui.label(muted(tr(lang, "machines.none")));
                    }
                    for v in machines.iter().take(4) {
                        // toute la ligne (nom, étiquette, réservoirs) est cliquable et ouvre le véhicule dans l'écran Véhicules
                        let bg = ui.painter().add(egui::Shape::Noop);
                        let block = ui.scope(|ui| {
                        layout::lead(ui, None, RichText::new(s(v, "name")).size(12.5), |ui| {
                            if b(v, "ai") {
                                tag(ui, tr(lang, "machines.ai"), pal().blue);
                            } else if b(v, "entered") {
                                tag(ui, tr(lang, "machines.driven"), pal().green);
                            } else {
                                tag(ui, tr(lang, "machines.engine"), pal().muted);
                            }
                        });
                        // carburant + AdBlue (ou batterie) côte à côte : un libellé et une barre par réservoir
                        let tanks: Vec<(&str, f32)> = arr(v, "fuels")
                            .iter()
                            .filter_map(|fu| {
                                let label = match s(fu, "type") {
                                    "DIESEL" => tr(lang, "farm.fuel"),
                                    "DEF" => "AdBlue",
                                    "ELECTRICCHARGE" => tr(lang, "farm.battery"),
                                    "METHANE" => tr(lang, "farm.methane"),
                                    _ => return None,
                                };
                                Some((label, (f(fu, "level") / f(fu, "capacity").max(1.0)) as f32))
                            })
                            .collect();
                        if !tanks.is_empty() {
                            let gap = 12.0;
                            let w = (ui.available_width() - gap * (tanks.len() as f32 - 1.0)) / tanks.len() as f32;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for (label, frac) in &tanks {
                                    ui.vertical(|ui| {
                                        ui.set_width(w);
                                        ui.label(muted(format!("{} {:.0}{pc}", label, frac * 100.0, pc = percent(lang))));
                                        bar(ui, *frac, if *frac < 0.25 { pal().orange } else { pal().green }, w);
                                    });
                                }
                            });
                        }
                        });
                        let rect = block.response.rect.expand2(egui::vec2(6.0, 3.0));
                        let resp = ui.interact(rect, egui::Id::new(("farm_machine", s(v, "id"))), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.hovered() {
                            ui.painter().set(bg, egui::Shape::rect_filled(rect, 6.0, pal().panel2));
                        }
                        if resp.clicked() {
                            open = Some(("machines", s(v, "id").to_string()));
                        }
                        ui.add_space(8.0);
                    }
                }
            }
        });
    });
    let _ = CornerRadius::same(0);
    open
}

fn list_len(v: &Value, key: &str) -> usize {
    arr(v, key).len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snap(sections: &[(&str, Value)]) -> Snapshot {
        let mut out = Snapshot::default();
        for (name, data) in sections {
            let j = json!({"seq": 1, "gameTime": null, "data": data});
            out.sections.insert((*name).to_string(), std::sync::Arc::new(parse_section(&j.to_string(), std::time::SystemTime::now()).unwrap()));
        }
        out
    }

    #[test]
    fn loan_comes_from_the_bank_mod_when_present() {
        let farm = json!({"loan": 0.0, "loanMax": 500000.0});
        let bank = json!({"outstanding": 190000.0, "effectiveLimit": 450000.0, "loans": []});
        let with = snap(&[("farm", farm.clone()), ("rules", json!({"bank": {"present": true}})), ("bank", bank.clone())]);
        assert_eq!(loan_kpi(&with, Lang::Fr), ("190 000 €".to_string(), "empruntable 450 000 €".to_string()));
        // sans le mod (fichier resté d'une ancienne partie) : prêt du jeu de base
        let without = snap(&[("farm", json!({"loan": 1000.0, "loanMax": 500000.0})), ("rules", json!({"bank": {"present": false}})), ("bank", bank)]);
        assert_eq!(loan_kpi(&without, Lang::Fr), ("1 000 €".to_string(), "maximum autorisé 500 000 €".to_string()));
    }

    #[test]
    fn missing_money_is_not_zero() {
        assert_eq!(money_text(Lang::Fr, &json!({"loan": 0})), "—");
        assert_eq!(money_text(Lang::Fr, &json!({"money": 0.0})), "0 €");
        assert_eq!(money_text(Lang::En, &json!({"money": 1500.0})), "1,500 €");
    }
}
