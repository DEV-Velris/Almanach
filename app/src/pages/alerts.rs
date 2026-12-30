//! Écran « Alertes » : journal daté (conservé par sauvegarde), règles réglables, notifications Windows.
use crate::alerts::{category_of, title_for, Severity};
use crate::data::Snapshot;
use crate::save::{Cut, SaveView};
use crate::history::{AlertRow, HistoryView};
use crate::i18n::{percent, tr, trf, trn};
use crate::icons;
use crate::layout;
use crate::settings::{Lang, Settings};
use crate::theme::*;
use eframe::egui::{self, Color32, RichText};

#[derive(Default)]
pub struct AlertsState {
    /// None = toutes ; "unread" ; sinon une catégorie (fields, animals, machines, contracts, storage)
    pub filter: Option<String>,
    /// false = récentes d'abord, groupées par jour ; true = par gravité (critique d'abord), récentes d'abord dans chaque gravité
    pub by_severity: bool,
}

/// Ce que l'écran demande à l'application.
#[derive(Default)]
pub struct AlertsAction {
    pub mark_read: Vec<i64>,
    pub mark_all: bool,
    /// catégorie à ouvrir (fields, animals, machines, contracts, storage)
    pub go: Option<(&'static str, String)>,
    pub settings_changed: bool,
    pub test_toast: bool,
    /// mise en sourdine : (clé de l'alerte, type, objet, valeur, nombre de jours de jeu)
    pub snooze: Option<(String, String, String, f64, i64)>,
    /// clé d'une alerte à réactiver
    pub unsnooze: Option<String>,
}

fn sev_color(sev: i64) -> Color32 {
    match Severity::from_i64(sev) {
        Severity::Critical => pal().red,
        Severity::Warn => pal().orange,
        Severity::Info => pal().green,
    }
}

fn row_text(lang: Lang, r: &AlertRow) -> String {
    title_for(lang, &r.kind, &r.subject, r.value)
}

pub fn category_label(lang: Lang, cat: &str) -> &'static str {
    match cat {
        "fields" => tr(lang, "alerts_page.cat_fields"),
        "animals" => tr(lang, "alerts_page.cat_animals"),
        "machines" => tr(lang, "alerts_page.cat_machines"),
        "contracts" => tr(lang, "alerts_page.cat_contracts"),
        "storage" => tr(lang, "alerts_page.cat_storage"),
        "finances" => tr(lang, "alerts_page.cat_finances"),
        "productions" => tr(lang, "alerts_page.cat_productions"),
        "market" => tr(lang, "alerts_page.cat_market"),
        _ => "",
    }
}

fn rule_row(ui: &mut egui::Ui, lang: Lang, label: &str, on: &mut bool, threshold: Option<(&mut f64, f64, f64, &str)>) -> bool {
    let mut changed = false;
    // largeur gardée pour l'interrupteur (et le champ) : le libellé passe à la ligne plutôt que de glisser dessous
    let controls_w = if threshold.is_some() { 156.0 } else { 52.0 };
    ui.horizontal(|ui| {
        ui.set_min_height(CTRL_H);
        let label_w = (ui.available_width() - controls_w).max(80.0);
        ui.allocate_ui_with_layout(egui::vec2(label_w, CTRL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(label).size(12.5)).wrap());
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            changed |= toggle(ui, on);
            if let Some((v, lo, hi, unit)) = threshold {
                changed |= drag_value(ui, lang, v, lo..=hi, 0.1, unit, false).changed();
            }
        });
    });
    changed
}

/// D'après une sauvegarde : de quand datent les alertes, et ce qu'elles ne voient pas.
fn saved_notes(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, hist: &HistoryView, save: &SaveView) {
    use super::source;
    source::as_of(ui, lang, save);
    if !crate::data::list(snap.data("productions")).is_empty() {
        ui.add(egui::Label::new(muted(tr(lang, "source.sites_note"))).wrap());
    }
    source::cut_notes(ui, lang, snap, &Cut::ALL);
    source::blind_spots(ui, lang, snap, save);
    let mut warn = |text: String| ui.add(egui::Label::new(RichText::new(text).size(12.0).color(pal().orange)).wrap());
    if save.no_contracts {
        warn(tr(lang, "source.no_contracts").into());
    }
    if save.no_market || save.no_economy {
        warn(tr(lang, if save.no_market { "source.no_market" } else { "source.no_economy" }).into());
    }
    if hist.current.len() >= crate::alerts::MAX_SAVED {
        warn(trf(lang, "source.alerts_cut", &[("n", &crate::alerts::MAX_SAVED)]));
    }
    ui.add_space(8.0);
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, hist: &HistoryView, settings: &mut Settings, st: &mut AlertsState) -> AlertsAction {
    let lang = settings.lang;
    let mut act = AlertsAction::default();
    let saved = snap.save.is_some();
    if let Some(save) = snap.save.as_deref() {
        saved_notes(ui, snap, lang, hist, save);
    }

    layout::panes(ui, &[2.1, 1.0], layout::SIDE_BY_SIDE, |i, ui, stacked| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                // filtres
                ui.horizontal_wrapped(|ui| {
                    let n_unread = hist.unread;
                    if chip(ui, st.filter.is_none(), tr(lang, "alerts_page.all")).clicked() {
                        st.filter = None;
                    }
                    if chip(ui, st.filter.as_deref() == Some("unread"), &trf(lang, "alerts_page.unread", &[("n", &n_unread)])).clicked() {
                        st.filter = Some("unread".into());
                    }
                    for cat in ["fields", "animals", "machines", "contracts", "storage", "productions", "finances", "market"] {
                        if chip(ui, st.filter.as_deref() == Some(cat), &category_label(lang, cat)).clicked() {
                            st.filter = Some(cat.into());
                        }
                    }
                });
                ui.add_space(8.0);

                let mut sort = |ui: &mut egui::Ui| {
                    ui.label(muted(tr(lang, "alerts_page.sort")));
                    segmented(ui, |ui| {
                        if segment(ui, !st.by_severity, tr(lang, "alerts_page.sort_latest")).clicked() {
                            st.by_severity = false;
                        }
                        if segment(ui, st.by_severity, tr(lang, "alerts_page.sort_severity")).clicked() {
                            st.by_severity = true;
                        }
                    });
                };
                let mut mark = |ui: &mut egui::Ui| {
                    if hist.unread > 0 && button(ui, tr(lang, "alerts_page.mark_all")).clicked() {
                        act.mark_all = true;
                    }
                };
                if layout::tight(ui) && ui.available_width() < 560.0 {
                    sort(ui);
                    mark(ui);
                } else {
                    ui.horizontal(|ui| {
                        ui.set_min_height(CTRL_H + 2.0);
                        sort(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), mark);
                    });
                }
                ui.add_space(6.0);

                let mut rows: Vec<&AlertRow> = hist
                    .journal
                    .iter()
                    .filter(|r| match st.filter.as_deref() {
                        None => true,
                        Some("unread") => !r.read,
                        Some(cat) => category_of(&r.kind) == cat,
                    })
                    .collect();
                if st.by_severity {
                    // tri stable : le journal est déjà du plus récent au plus ancien
                    rows.sort_by(|a, b| b.severity.cmp(&a.severity));
                }
                if rows.is_empty() {
                    ui.add_space(20.0);
                    let key = match saved {
                        true if hist.save_key.is_empty() => "source.alerts_no_base",
                        true => "watch.none",
                        false => "alerts_page.empty",
                    };
                    ui.add(egui::Label::new(muted(tr(lang, key))).wrap());
                }
                // empilé, le journal garde une hauteur fixe : les règles sont dessous
                let screen = ui.ctx().content_rect();
                let h = if stacked { (screen.height() * 0.6).max(200.0) } else { (screen.bottom() - ui.cursor().top() - 40.0).max(200.0) };
                egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                    let mut last_group = i64::MIN;
                    for r in rows {
                        // en-tête de groupe : jour de jeu, ou gravité quand le tri est par gravité
                        let group = if st.by_severity { r.severity } else { r.day };
                        if group != last_group {
                            last_group = group;
                            ui.add_space(6.0);
                            let head = if st.by_severity {
                                let key = match r.severity {
                                    2 => "alerts_page.sev_critical",
                                    1 => "alerts_page.sev_warning",
                                    _ => "alerts_page.sev_info",
                                };
                                tr(lang, key).to_string()
                            } else {
                                trf(lang, "alerts_page.day", &[("n", &r.day)])
                            };
                            ui.label(RichText::new(head).size(10.0).color(pal().faint).strong());
                            ui.add_space(2.0);
                        }
                        let resp = egui::Frame::new()
                            .fill(if r.read { Color32::TRANSPARENT } else { pal().hover })
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let words = |ui: &mut egui::Ui| {
                                    dot(ui, sev_color(r.severity));
                                    ui.vertical(|ui| {
                                        let t = RichText::new(row_text(lang, r)).size(13.0);
                                        ui.label(if r.read { t.color(pal().muted) } else { t.strong() });
                                        if !r.detail.is_empty() {
                                            ui.label(muted(&r.detail));
                                        }
                                    });
                                };
                                let controls = |ui: &mut egui::Ui| {
                                    ui.label(RichText::new(&r.clock).size(11.0).color(pal().faint));
                                    if button_small(ui, tr(lang, "alerts_page.open")).clicked() {
                                        act.go = Some((category_of(&r.kind), r.obj_id.clone()));
                                        if !r.read {
                                            act.mark_read.push(r.id);
                                        }
                                    }
                                    // sourdine : l'alerte disparaît pour N jours de jeu, puis revient si le problème dure
                                    ui.scope(|ui| {
                                        ui.spacing_mut().interact_size.y = CTRL_H_SM;
                                        ui.spacing_mut().button_padding = egui::vec2(10.0, 0.0);
                                        ui.menu_button(medium(tr(lang, "alerts_page.snooze"), 12.0), |ui| {
                                            for days in [1i64, 3, 10, 30] {
                                                let label = trn(lang, "alerts_page.snooze_days", days, &[("n", &days)]);
                                                if button(ui, label).clicked() {
                                                    act.snooze = Some((format!("{}:{}", r.kind, r.obj_id), r.kind.clone(), r.subject.clone(), r.value, days));
                                                    ui.close();
                                                }
                                            }
                                        });
                                    });
                                };
                                if !layout::tight(ui) {
                                    ui.horizontal(|ui| {
                                        words(ui);
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), controls);
                                    });
                                } else if ui.available_width() > 460.0 {
                                    // les boutons d'abord : le texte passe à la ligne dans la place qui reste
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                        layout::centred_right(ui, CTRL_H_SM, controls);
                                        ui.with_layout(egui::Layout::left_to_right(egui::Align::TOP), words);
                                    });
                                } else {
                                    ui.horizontal_top(words);
                                    layout::centred_right(ui, CTRL_H_SM, controls);
                                }
                            })
                            .response;
                        if !r.read && resp.interact(egui::Sense::click()).clicked() {
                            act.mark_read.push(r.id);
                        }
                    }
                });
            });
        } else {
            ui.vertical(|ui| {
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr(lang, "alerts_page.rules_title")).strong());
                    ui.add_space(6.0);
                    let r = &mut settings.rules;
                    let mut ch = false;
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_harvest"), &mut r.harvest, None);
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_ph"), &mut r.ph, Some((&mut r.ph_margin, 0.0, 1.0, "")));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_weeds"), &mut r.weeds, Some((&mut r.weeds_pct, 5.0, 100.0, percent(lang))));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(muted(tr(lang, "alerts_page.weeds_min_stage")));
                        for st in 3u8..=6 {
                            if chip(ui, r.weeds_min_stage == st, crate::alerts::weed_level_name(lang, st)).clicked() {
                                r.weeds_min_stage = st;
                                ch = true;
                            }
                        }
                    });
                    ch |= checkbox(ui, &mut r.weeds_idle, tr(lang, "alerts_page.weeds_idle")).changed();
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_food"), &mut r.food, Some((&mut r.food_min, 5.0, 90.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_water"), &mut r.water, Some((&mut r.water_min, 5.0, 90.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_days_left"), &mut r.days_left, Some((&mut r.days_min, 0.25, 10.0, tr(lang, "alerts_page.unit_days"))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_straw"), &mut r.straw, Some((&mut r.straw_min, 5.0, 90.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_contract"), &mut r.contract, Some((&mut r.contract_hours, 1.0, 48.0, " h")));
                    ch |= rule_row(ui, lang, tr(lang, if saved { "source.rule_fuel" } else { "alerts_page.rule_fuel" }), &mut r.fuel, Some((&mut r.fuel_min, 5.0, 50.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_silo"), &mut r.silo, Some((&mut r.silo_max, 50.0, 100.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_production"), &mut r.production, None);
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_prod_in"), &mut r.prod_in, Some((&mut r.prod_in_min, 2.0, 80.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_prod_out"), &mut r.prod_out, Some((&mut r.prod_out_free, 2.0, 80.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_loan"), &mut r.loan_due, Some((&mut r.loan_margin, 0.0, 200.0, percent(lang))));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_bunker"), &mut r.bunker, None);
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_rain"), &mut r.rain, Some((&mut r.rain_hours, 1.0, 24.0, " h")));
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.rule_demand"), &mut r.demand, None);
                    act.settings_changed |= ch;
                });
                if !hist.snoozed.is_empty() {
                    ui.add_space(16.0);
                    card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(tr(lang, "alerts_page.snoozed")).strong());
                        ui.add_space(6.0);
                        for sn in &hist.snoozed {
                            let left = (sn.until_day - hist.game_day).max(0);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 92.0).max(120.0));
                                    let title = egui::Label::new(RichText::new(title_for(lang, &sn.kind, &sn.subject, sn.value)).size(12.5));
                                    ui.add(if layout::tight(ui) { title.wrap() } else { title.truncate() });
                                    // 0 jour reste au singulier : la forme est choisie sur au moins 1, la valeur affichée est la vraie
                                    ui.label(muted(trn(lang, "alerts_page.back_in", left, &[("n", &left), ("day", &sn.until_day)])));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if button_small(ui, tr(lang, "alerts_page.restore")).clicked() {
                                        act.unsnooze = Some(sn.key.clone());
                                    }
                                });
                            });
                        }
                    });
                }
                ui.add_space(16.0);
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr(lang, "alerts_page.notifications")).strong());
                    ui.add_space(6.0);
                    let mut ch = false;
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.notify_show"), &mut settings.notify, None);
                    ch |= rule_row(ui, lang, tr(lang, "alerts_page.notify_critical"), &mut settings.notify_critical_only, None);
                    ui.horizontal(|ui| {
                        if button(ui, tr(lang, "alerts_page.notify_test")).clicked() {
                            act.test_toast = true;
                        }
                    });
                    ui.label(muted(tr(lang, if saved { "source.notify_help" } else { "alerts_page.notify_help" })));
                    act.settings_changed |= ch;
                });
            });
        }
    });
    let _ = icons::BELL;
    act
}
