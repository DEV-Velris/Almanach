//! Écran « À faire » d'après une sauvegarde : les contrats pris, ce que demandent les alertes (nourrir, approvisionner, faire le plein…),
//! le travail des champs, comme en mode mod, et les machines à réparer. Mêmes seuils, sourdines et bâtiments mis de côté que les alertes.
use super::alerts::category_label;
use super::contracts::{left_text, name, reward_text};
use super::{source, todo, vehicles};
use crate::alerts::{of_save, Alert, Severity};
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, percent, tr, trf};
use crate::layout;
use crate::save::Cut;
use crate::settings::{Lang, Settings};
use crate::theme::*;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

/// Un contrat qui finit dans moins de temps passe en tête, comme en mode mod (minutes de jeu).
const SOON: f64 = 720.0;
const ROW_H: f32 = 46.0;

#[derive(Default)]
pub struct State {
    /// catégorie montrée ; `None` : toutes
    pub filter: Option<&'static str>,
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// clé de texte du travail
    pub what: &'static str,
    pub detail: String,
    pub severity: Severity,
    /// catégorie, qui est aussi l'écran à ouvrir, et objet
    pub category: &'static str,
    pub id: String,
}

/// Le travail que demande une alerte ; `None` : elle n'en demande pas (prêt), ou il est déjà dans la liste (contrat).
fn job_of(a: &Alert) -> Option<&'static str> {
    Some(match a.kind.as_str() {
        "food" | "fooddays" => "source.job_feed",
        "water" | "waterdays" => "source.job_water",
        "straw" => "source.job_straw",
        "prodin" => "source.job_supply",
        // valeur : 2 = sortie pleine
        "production" if a.value == 2.0 => "source.job_empty",
        "production" => "source.job_supply",
        "prodout" | "silo" => "source.job_empty",
        "bunker" => "source.job_open",
        "fuel" => "source.job_refuel",
        "demand" => "source.job_sell",
        _ => return None,
    })
}

/// Le travail d'un champ. Récolter passe avant les traitements, comme en mode mod, sans être un problème (voir `color`).
fn field_job(t: &todo::Task, lang: Lang) -> Job {
    use todo::Kind::*;
    let area = if t.area > 0.0 { Some(format!("{} ha", fmt_dec(lang, t.area, 1))) } else { None };
    let parts = [Some(trf(lang, "map.field_n", &[("id", &t.field)])), Some(t.crop.clone()).filter(|c| !c.is_empty()), Some(todo::detail(lang, t)), area];
    let severity = match t.kind {
        Withered | Harvest | Weeds | Nitrogen | Lime => Severity::Warn,
        _ => Severity::Info,
    };
    Job { what: todo::label_key(t.kind), detail: parts.into_iter().flatten().collect::<Vec<_>>().join(" · "), severity, category: "fields", id: t.field.clone() }
}

/// Les travaux, du plus pressé au moins pressé. `ignored` : champs traités comme des pâturages.
pub fn jobs(snap: &Snapshot, alerts: &[Alert], ignored: &[String], settings: &Settings) -> Vec<Job> {
    let lang = settings.lang;
    let mut mine: Vec<&Value> = list(snap.data("contracts")).iter().filter(|c| b(c, "mine") && !b(c, "finished")).collect();
    // échéance inconnue : après les autres
    let left = |c: &Value| c.get("minutesLeft").and_then(Value::as_f64).unwrap_or(f64::INFINITY);
    mine.sort_by(|x, y| left(x).total_cmp(&left(y)));
    let contracts = mine.into_iter().map(|c| {
        let done = c.get("completion").and_then(Value::as_f64).map_or("—".into(), |v| format!("{v:.0}{}", percent(lang)));
        let detail = format!("{} · {} · {done} · {} {}", name(lang, c, true), reward_text(lang, c, true), left_text(c, true), tr(lang, "contracts.left"));
        let severity = if left(c) < SOON { Severity::Critical } else { Severity::Info };
        Job { what: "todo.kind.contract", detail, severity, category: "contracts", id: s(c, "id").into() }
    });
    let asked = alerts.iter().filter_map(|a| Some(Job { what: job_of(a)?, detail: a.title(lang), severity: a.severity, category: a.category(), id: a.id.clone() }));
    let repairs = list(snap.data("vehicles")).iter().filter(|v| vehicles::needs_repair(v)).map(|v| Job { what: "source.job_repair", detail: vehicles::title(lang, v), severity: Severity::Warn, category: "machines", id: s(v, "id").into() });
    // les contrats ont déjà leur ligne
    let fields = todo::compute(snap, ignored, settings).into_iter().filter(|t| t.kind != todo::Kind::Contract).map(|t| field_job(&t, lang));
    let mut out: Vec<Job> = contracts.chain(asked).chain(fields).chain(repairs).collect();
    out.sort_by(|x, y| y.severity.cmp(&x.severity)); // tri stable : l'ordre des alertes reste
    out
}

fn color(job: &Job) -> Color32 {
    match job.severity {
        _ if job.what == todo::label_key(todo::Kind::Harvest) => pal().green,
        Severity::Critical => pal().red,
        Severity::Warn => pal().orange,
        Severity::Info if job.category == "contracts" => pal().accent,
        Severity::Info => pal().green,
    }
}

/// Rend l'écran et l'objet à ouvrir.
pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut State) -> Option<(&'static str, String)> {
    let mut go = None;
    let Some(save) = snap.save.as_deref() else { return go };
    source::as_of(ui, lang, save);
    source::cut_notes(ui, lang, snap, &Cut::ALL);
    source::blind_spots(ui, lang, snap, save);
    if save.no_contracts {
        ui.add(egui::Label::new(RichText::new(tr(lang, "source.no_contracts")).size(12.0).color(pal().orange)).wrap());
    }
    ui.add_space(8.0);
    let all = jobs(snap, &of_save(snap, hist, &settings.rules), &hist.ignored, settings);
    layout::master_detail(ui, |i, ui, stacked| {
        if i == 1 {
            todo::forecast_card(ui, snap, lang, &todo::forecast(snap));
            return;
        }
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let mut pick = |ui: &mut egui::Ui, filter: Option<&'static str>, label: &str| {
                    let n = all.iter().filter(|j| filter.is_none_or(|f| j.category == f)).count();
                    if chip(ui, st.filter == filter, &format!("{label} {n}")).clicked() {
                        (st.filter, st.page) = (filter, 0);
                    }
                };
                pick(ui, None, tr(lang, "todo.filter.all"));
                for category in ["contracts", "fields", "animals", "productions", "storage", "machines", "market"] {
                    pick(ui, Some(category), category_label(lang, category));
                }
            });
            ui.add_space(8.0);
            let rows: Vec<&Job> = all.iter().filter(|j| st.filter.is_none_or(|f| j.category == f)).collect();
            if rows.is_empty() {
                ui.label(muted(tr(lang, if all.is_empty() { "watch.none" } else { "todo.empty.filter" })));
                return;
            }
            let per_page = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, 60.0, stacked).max(1);
            let pages = rows.len().div_ceil(per_page);
            st.page = st.page.min(pages - 1);
            let widths = col_widths(ui.available_width(), &[1.0]);
            for job in rows.iter().skip(st.page * per_page).take(per_page) {
                let resp = table_row(ui, &widths, ROW_H, false, |_, ui| {
                    dot(ui, color(job));
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        cell_text(ui, RichText::new(tr(lang, job.what)).size(12.5).strong());
                        cell_text(ui, muted(&job.detail));
                    });
                });
                if resp.on_hover_text(&job.detail).clicked() {
                    go = Some((job.category, job.id.clone()));
                }
            }
            if !stacked {
                pin_footer(ui, 36.0);
            }
            ui.horizontal(|ui| {
                ui.label(muted(if pages > 1 {
                    trf(lang, "todo.footer.range", &[("from", &(st.page * per_page + 1)), ("to", &((st.page + 1) * per_page).min(rows.len())), ("total", &rows.len())])
                } else {
                    trf(lang, "todo.footer.jobs", &[("n", &rows.len())])
                }));
                if pages > 1 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(ui, crate::icons::CHEV_RIGHT, st.page + 1 < pages).clicked() {
                            st.page += 1;
                        }
                        ui.label(muted(format!("{} / {pages}", st.page + 1)));
                        if icon_button(ui, crate::icons::CHEV_LEFT, st.page > 0).clicked() {
                            st.page -= 1;
                        }
                    });
                }
            });
        });
    });
    go
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les contrats pris, ce que demandent les alertes et les réparations ; rien sur les champs, et rien d'inconnu affiché à 0.
    #[test]
    fn jobs_come_from_contracts_alerts_and_repairs() {
        let settings = Settings { lang: Lang::Fr, ..Default::default() };
        let of = |snap: &Snapshot| jobs(snap, &of_save(snap, &HistoryView::default(), &settings.rules), &[], &settings);
        let trade = of(&crate::save::tests::invented_trade("chores", Lang::Fr, true));
        let contracts: Vec<&Job> = trade.iter().filter(|j| j.category == "contracts").collect();
        assert_eq!(contracts.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["labour"], "ni libre, ni au voisin, ni fini");
        assert!(contracts[0].detail.contains("26 h") && contracts[0].detail.contains("45"), "{}", contracts[0].detail);
        let herds = of(&crate::save::tests::invented_herds("chores_herds", Lang::Fr, true, crate::herd::tests::MAP));
        assert!(herds.iter().any(|j| j.what == "source.job_feed") && herds.iter().all(|j| j.category == "animals"), "{herds:?}");
        let fleet = of(&crate::save::tests::invented_fleet("chores_fleet", Lang::Fr, true, "0.9.2.8"));
        assert!(fleet.iter().any(|j| j.what == "source.job_repair"), "{fleet:?}");
        // échéance, gain et avancement absents
        let mut snap = Snapshot::default();
        let text = serde_json::json!({"gameTime": {}, "data": [{"id": "x", "title": "Labour", "mine": true, "finished": false}]}).to_string();
        snap.sections.insert("contracts".into(), std::sync::Arc::new(parse_section(&text, std::time::SystemTime::now()).unwrap()));
        assert_eq!((of(&snap)[0].severity, of(&snap)[0].detail.matches('—').count()), (Severity::Info, 3), "{}", of(&snap)[0].detail);
    }
}
