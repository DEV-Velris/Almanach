//! Écran « Alertes » : journal daté (conservé par sauvegarde), règles réglables, notifications Windows.
use crate::alerts::{category_of, title_for, Severity};
use crate::history::{AlertRow, HistoryView};
use crate::icons;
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

fn category_label(lang: Lang, cat: &str) -> &'static str {
    let fr = lang == Lang::Fr;
    match cat {
        "fields" => if fr { "Champs" } else { "Fields" },
        "animals" => if fr { "Animaux" } else { "Animals" },
        "machines" => if fr { "Machines" } else { "Machines" },
        "contracts" => if fr { "Contrats" } else { "Contracts" },
        "storage" => if fr { "Stockage" } else { "Storage" },
        "finances" => if fr { "Finances" } else { "Finances" },
        "productions" => if fr { "Productions" } else { "Productions" },
        "market" => if fr { "Marché" } else { "Market" },
        _ => "",
    }
}

fn rule_row(ui: &mut egui::Ui, label: &str, on: &mut bool, threshold: Option<(&mut f64, f64, f64, &str)>) -> bool {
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
                changed |= drag_value(ui, v, lo..=hi, 0.1, unit, false).changed();
            }
        });
    });
    changed
}

pub fn show(ui: &mut egui::Ui, hist: &HistoryView, settings: &mut Settings, st: &mut AlertsState) -> AlertsAction {
    let lang = settings.lang;
    let fr = lang == Lang::Fr;
    let mut act = AlertsAction::default();

    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                // filtres
                ui.horizontal_wrapped(|ui| {
                    let n_unread = hist.unread;
                    if chip(ui, st.filter.is_none(), &if fr { "Toutes" } else { "All" }).clicked() {
                        st.filter = None;
                    }
                    if chip(ui, st.filter.as_deref() == Some("unread"), &format!("{} {}", if fr { "Non lues" } else { "Unread" }, n_unread)).clicked() {
                        st.filter = Some("unread".into());
                    }
                    for cat in ["fields", "animals", "machines", "contracts", "storage", "productions", "finances", "market"] {
                        if chip(ui, st.filter.as_deref() == Some(cat), &category_label(lang, cat)).clicked() {
                            st.filter = Some(cat.into());
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if hist.unread > 0 && button(ui, if fr { "Tout marquer comme lu" } else { "Mark all as read" }).clicked() {
                            act.mark_all = true;
                        }
                    });
                });
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.set_min_height(CTRL_H + 2.0);
                    ui.label(muted(if fr { "Trier :" } else { "Sort:" }));
                    segmented(ui, |ui| {
                        if segment(ui, !st.by_severity, &if fr { "Récentes" } else { "Latest" }).clicked() {
                            st.by_severity = false;
                        }
                        if segment(ui, st.by_severity, &if fr { "Par gravité" } else { "By severity" }).clicked() {
                            st.by_severity = true;
                        }
                    });
                });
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
                    ui.label(muted(if fr { "Aucune alerte pour l'instant." } else { "No alert right now." }));
                }
                let h = (ui.ctx().content_rect().bottom() - ui.cursor().top() - 40.0).max(200.0);
                egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                    let mut last_group = i64::MIN;
                    for r in rows {
                        // en-tête de groupe : jour de jeu, ou gravité quand le tri est par gravité
                        let group = if st.by_severity { r.severity } else { r.day };
                        if group != last_group {
                            last_group = group;
                            ui.add_space(6.0);
                            let head = if st.by_severity {
                                match r.severity {
                                    2 => if fr { "CRITIQUE".to_string() } else { "CRITICAL".to_string() },
                                    1 => if fr { "AVERTISSEMENT".to_string() } else { "WARNING".to_string() },
                                    _ => "INFO".to_string(),
                                }
                            } else {
                                format!("{} {}", if fr { "JOUR" } else { "DAY" }, r.day)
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
                                ui.horizontal(|ui| {
                                    dot(ui, sev_color(r.severity));
                                    ui.vertical(|ui| {
                                        let t = RichText::new(row_text(lang, r)).size(13.0);
                                        ui.label(if r.read { t.color(pal().muted) } else { t.strong() });
                                        if !r.detail.is_empty() {
                                            ui.label(muted(&r.detail));
                                        }
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(RichText::new(&r.clock).size(11.0).color(pal().faint));
                                        if button_small(ui, if fr { "Voir" } else { "Open" }).clicked() {
                                            act.go = Some((category_of(&r.kind), r.obj_id.clone()));
                                            if !r.read {
                                                act.mark_read.push(r.id);
                                            }
                                        }
                                        // sourdine : l'alerte disparaît pour N jours de jeu, puis revient si le problème dure
                                        ui.scope(|ui| {
                                            ui.spacing_mut().interact_size.y = CTRL_H_SM;
                                            ui.spacing_mut().button_padding = egui::vec2(10.0, 0.0);
                                            ui.menu_button(medium(if fr { "Sourdine" } else { "Snooze" }, 12.0), |ui| {
                                                for days in [1i64, 3, 10, 30] {
                                                    let label = if fr { format!("{days} jour{}", if days > 1 { "s" } else { "" }) } else { format!("{days} day{}", if days > 1 { "s" } else { "" }) };
                                                    if button(ui, label).clicked() {
                                                        act.snooze = Some((format!("{}:{}", r.kind, r.obj_id), r.kind.clone(), r.subject.clone(), r.value, days));
                                                        ui.close();
                                                    }
                                                }
                                            });
                                        });
                                    });
                                });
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
                    ui.label(RichText::new(if fr { "Règles d'alerte" } else { "Alert rules" }).strong());
                    ui.add_space(6.0);
                    let r = &mut settings.rules;
                    let mut ch = false;
                    ch |= rule_row(ui, if fr { "Champ prêt à récolter (hors pâturages)" } else { "Field ready to harvest (not pastures)" }, &mut r.harvest, None);
                    ch |= rule_row(ui, if fr { "pH sous l'optimum du sol de plus de" } else { "pH below the soil's optimum by over" }, &mut r.ph, Some((&mut r.ph_margin, 0.0, 1.0, "")));
                    ch |= rule_row(ui, if fr { "Mauvaises herbes vivantes sur plus de" } else { "Live weeds on more than" }, &mut r.weeds, Some((&mut r.weeds_pct, 5.0, 100.0, " %")));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(muted(if fr { "dont les herbes sont au moins :" } else { "counting weeds at least:" }));
                        for st in 3u8..=6 {
                            if chip(ui, r.weeds_min_stage == st, crate::alerts::weed_level_name(lang, st)).clicked() {
                                r.weeds_min_stage = st;
                                ch = true;
                            }
                        }
                    });
                    ch |= checkbox(ui, &mut r.weeds_idle, if fr { "aussi les champs récoltés ou vides" } else { "harvested and empty fields too" }).changed();
                    ch |= rule_row(ui, if fr { "Nourriture d'un bâtiment sous" } else { "Building food below" }, &mut r.food, Some((&mut r.food_min, 5.0, 90.0, " %")));
                    ch |= rule_row(ui, if fr { "Eau d'un bâtiment (abreuvoir manuel) sous" } else { "Building water (manual trough) below" }, &mut r.water, Some((&mut r.water_min, 5.0, 90.0, " %")));
                    ch |= rule_row(ui, if fr { "Nourriture ou eau d'un bâtiment pour moins de (consommation du jeu)" } else { "Building food or water for less than (game consumption)" }, &mut r.days_left, Some((&mut r.days_min, 0.25, 10.0, if fr { " j" } else { " d" })));
                    ch |= rule_row(ui, if fr { "Paille d'un bâtiment sous" } else { "Building straw below" }, &mut r.straw, Some((&mut r.straw_min, 5.0, 90.0, " %")));
                    ch |= rule_row(ui, if fr { "Contrat accepté expirant sous" } else { "Accepted contract expiring within" }, &mut r.contract, Some((&mut r.contract_hours, 1.0, 48.0, " h")));
                    ch |= rule_row(ui, if fr { "Carburant d'une machine sous" } else { "Machine fuel below" }, &mut r.fuel, Some((&mut r.fuel_min, 5.0, 50.0, " %")));
                    ch |= rule_row(ui, if fr { "Silo presque plein, au-dessus de" } else { "Silo almost full, above" }, &mut r.silo, Some((&mut r.silo_max, 50.0, 100.0, " %")));
                    ch |= rule_row(ui, if fr { "Chaîne de production activée mais arrêtée" } else { "Production chain switched on but stopped" }, &mut r.production, None);
                    ch |= rule_row(ui, if fr { "Stock d'entrée d'une usine sous" } else { "Factory input stock below" }, &mut r.prod_in, Some((&mut r.prod_in_min, 2.0, 80.0, " %")));
                    ch |= rule_row(ui, if fr { "Place restante en sortie d'une usine sous" } else { "Factory output room left below" }, &mut r.prod_out, Some((&mut r.prod_out_free, 2.0, 80.0, " %")));
                    ch |= rule_row(ui, if fr { "Solde sous le prélèvement des prêts, marge de" } else { "Balance below the loan payment, margin of" }, &mut r.loan_due, Some((&mut r.loan_margin, 0.0, 200.0, " %")));
                    ch |= rule_row(ui, if fr { "Silo-couloir fermenté, prêt à ouvrir" } else { "Bunker silo fermented, ready to open" }, &mut r.bunker, None);
                    ch |= rule_row(ui, if fr { "Pluie annoncée alors que des champs sont prêts, dans moins de" } else { "Rain announced while fields are ready, within" }, &mut r.rain, Some((&mut r.rain_hours, 1.0, 24.0, " h")));
                    ch |= rule_row(ui, if fr { "Grande demande pour un produit en stock" } else { "Great demand for a product in stock" }, &mut r.demand, None);
                    act.settings_changed |= ch;
                });
                if !hist.snoozed.is_empty() {
                    ui.add_space(16.0);
                    card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(if fr { "En sourdine" } else { "Snoozed" }).strong());
                        ui.add_space(6.0);
                        for sn in &hist.snoozed {
                            let left = (sn.until_day - hist.game_day).max(0);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 92.0).max(120.0));
                                    ui.add(egui::Label::new(RichText::new(title_for(lang, &sn.kind, &sn.subject, sn.value)).size(12.5)).truncate());
                                    ui.label(muted(if fr { format!("revient dans {left} jour{} de jeu (jour {})", if left > 1 { "s" } else { "" }, sn.until_day) } else { format!("back in {left} game day{} (day {})", if left > 1 { "s" } else { "" }, sn.until_day) }));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if button_small(ui, if fr { "Réactiver" } else { "Restore" }).clicked() {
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
                    ui.label(RichText::new(if fr { "Notifications Windows" } else { "Windows notifications" }).strong());
                    ui.add_space(6.0);
                    let mut ch = false;
                    ch |= rule_row(ui, if fr { "Afficher une notification" } else { "Show a notification" }, &mut settings.notify, None);
                    ch |= rule_row(ui, if fr { "Seulement les alertes graves (rouges)" } else { "Only serious (red) alerts" }, &mut settings.notify_critical_only, None);
                    ui.horizontal(|ui| {
                        if button(ui, if fr { "Envoyer une notification de test" } else { "Send a test notification" }).clicked() {
                            act.test_toast = true;
                        }
                    });
                    ui.label(muted(if fr { "Seules les nouvelles alertes notifient, pas celles déjà présentes à l'ouverture." } else { "Only new alerts notify, not the ones already present when the app opens." }));
                    act.settings_changed |= ch;
                });
            });
        }
    });
    let _ = icons::BELL;
    act
}
