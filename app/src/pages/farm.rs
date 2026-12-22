//! Écran « Ferme » : argent, historique, météo, à surveiller, contrats en cours, machines en service.
use crate::alerts::{Alert, Severity};
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, fmt_int, t};
use crate::icons;
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, Color32, CornerRadius, RichText};
use serde_json::Value;

/// (libellé, icône, couleur) d'un type de météo du jeu.
pub fn weather(lang: Lang, ty: &str) -> (&'static str, &'static str, Color32) {
    let fr = lang == Lang::Fr;
    match ty {
        "SUN" => (if fr { "Soleil" } else { "Sunny" }, icons::SUN, pal().accent),
        "PARTIALLY_CLOUDY" => (if fr { "Éclaircies" } else { "Partly cloudy" }, icons::CLOUD_SUN, pal().accent),
        "CLOUDY" => (if fr { "Nuageux" } else { "Cloudy" }, icons::CLOUD, pal().muted),
        "RAIN" => (if fr { "Pluie" } else { "Rain" }, icons::RAIN, pal().blue),
        "SNOW" => (if fr { "Neige" } else { "Snow" }, icons::SNOW, pal().text),
        "HAIL" => (if fr { "Grêle" } else { "Hail" }, icons::HAIL, pal().blue),
        "FOG" => (if fr { "Brouillard" } else { "Fog" }, icons::FOG, pal().muted),
        _ => ("—", icons::CLOUD, pal().muted),
    }
}

fn season(lang: Lang, period: i64) -> &'static str {
    let fr = lang == Lang::Fr;
    match ((period - 1).rem_euclid(12)) / 3 {
        0 => if fr { "Printemps" } else { "Spring" },
        1 => if fr { "Été" } else { "Summer" },
        2 => if fr { "Automne" } else { "Autumn" },
        _ => if fr { "Hiver" } else { "Winter" },
    }
}

pub fn season_of(snap: &Snapshot, lang: Lang) -> &'static str {
    snap.sections.get("farm").map(|s| season(lang, f(&s.game_time, "period") as i64)).unwrap_or("")
}

fn clock(h: i64) -> String {
    format!("{} h", h)
}

fn in_hours(lang: Lang, n: i64) -> String {
    if lang == Lang::Fr { if n <= 0 { "maintenant".into() } else { format!("dans {n} h") } } else if n <= 0 { "now".into() } else { format!("in {n} h") }
}

/// Lignes de résumé des prochaines heures : fin de la pluie en cours, retour du soleil, prochaine averse.
pub fn outlook_lines(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang) {
    use crate::weather as wx;
    let fr = lang == Lang::Fr;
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
            Some((n, h)) => line(ui, if fr { format!("Pluie jusqu'à {} ({})", clock(h), in_hours(lang, n)) } else { format!("Rain until {} ({})", clock(h), in_hours(lang, n)) }, pal().blue),
            None => line(ui, if fr { format!("Pluie pendant au moins {} h", o.span) } else { format!("Rain for at least {} h", o.span) }, pal().blue),
        }
    } else {
        match (o.rain_at, o.rain_len) {
            (Some((n, h)), len) => {
                let l = len.unwrap_or(1);
                line(ui, if fr { format!("Prochaine pluie à {} ({}){}", clock(h), in_hours(lang, n), if l > 1 { format!(", pendant {l} h") } else { String::new() }) } else { format!("Next rain at {} ({}){}", clock(h), in_hours(lang, n), if l > 1 { format!(", for {l} h") } else { String::new() }) }, pal().blue);
            }
            _ => line(ui, if fr { format!("Aucune pluie annoncée sur {} h", o.span) } else { format!("No rain announced for {} h", o.span) }, pal().green),
        }
    }
    if !o.sunny_now {
        match o.sun_at {
            Some((n, h)) => line(ui, if fr { format!("Retour du beau temps à {} ({})", clock(h), in_hours(lang, n)) } else { format!("Fair weather back at {} ({})", clock(h), in_hours(lang, n)) }, pal().accent),
            None => line(ui, if fr { format!("Pas de beau temps annoncé sur {} h", o.span) } else { format!("No fair weather announced for {} h", o.span) }, pal().muted),
        }
    }

}

/// Météo des prochaines heures : résumé, frise de 24 h, phases.
fn hourly_outlook(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang) {
    use crate::weather as wx;
    let fr = lang == Lang::Fr;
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
        if sl.hour % 6 == 0 || i == 0 {
            ui.painter().text(egui::pos2(r.min.x, bar.max.y + 3.0), egui::Align2::LEFT_TOP, clock(sl.hour), egui::FontId::proportional(10.0), pal().muted);
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let i = (((pos.x - rect.min.x) / seg) as usize).min(slots.len() - 1);
        let sl = &slots[i];
        let (label, _, _) = weather(lang, &sl.ty);
        resp.on_hover_text(format!("{} · {} · {} °C · {} {} km/h", clock(sl.hour), label, fmt_dec(lang, sl.temp, 1), if fr { "vent" } else { "wind" }, fmt_dec(lang, sl.wind, 0)));
    }

    // phases : « Pluie 13 h → 14 h (1 h) »
    ui.add_space(4.0);
    for p in wx::phases(&slots).iter().take(5) {
        let (mut label, glyph, col) = weather(lang, &p.ty);
        // « Soleil » à 23 h n'a pas de sens : la nuit, le jeu garde le type SUN, on affiche « Dégagé »
        if p.ty == "SUN" && (p.from_hour >= 21 || p.from_hour < 6) {
            label = if fr { "Dégagé" } else { "Clear" };
        }
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            icons::paint(ui, r.center(), glyph, 14.0, col);
            ui.allocate_ui_with_layout(egui::vec2(84.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new(label).size(12.0));
            });
            let from = if p.from_ahead == 0 { if fr { "maintenant".to_string() } else { "now".to_string() } } else { clock(p.from_hour) };
            let range = match p.to_hour {
                Some(to) => format!("{from} – {}", clock(to)),
                None => if p.from_ahead == 0 { from } else if fr { format!("dès {from}") } else { format!("from {from}") },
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
    let fr = lang == Lang::Fr;
    match key.split(':').next().unwrap_or("") {
        "harvest" => (if fr { "Prêt" } else { "Ready" }, pal().green),
        "ph" => ("pH", pal().orange),
        "weeds" => (if fr { "Herbes" } else { "Weeds" }, pal().orange),
        "food" => (if fr { "Nourriture" } else { "Food" }, pal().orange),
        "water" => (if fr { "Eau" } else { "Water" }, pal().orange),
        "straw" => (if fr { "Paille" } else { "Straw" }, pal().orange),
        "silo" => (if fr { "Silo" } else { "Silo" }, pal().orange),
        "production" => (if fr { "Production" } else { "Production" }, pal().orange),
        "loan" => (if fr { "Prêt" } else { "Loan" }, pal().red),
        "demand" => (if fr { "Demande" } else { "Demand" }, pal().accent),
        "bunker" => (if fr { "Silo prêt" } else { "Silo ready" }, pal().green),
        "rain" => (if fr { "Pluie" } else { "Rain" }, pal().blue),
        "prodin" => (if fr { "Stock usine" } else { "Factory stock" }, pal().orange),
        "prodout" => (if fr { "Sortie usine" } else { "Factory output" }, pal().orange),
        "contract" => (if fr { "Contrat" } else { "Contract" }, pal().accent),
        "fuel" => (if fr { "Carburant" } else { "Fuel" }, pal().orange),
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
    match super::bank::Bank::read(snap) {
        Some(bank) => (eur(bank.outstanding), bank.effective_limit.filter(|v| *v > 0.0).map(|v| format!("{} {}", if lang == Lang::Fr { "empruntable" } else { "can borrow" }, eur(v))).unwrap_or_default()),
        None => (eur(f(farm, "loan")), format!("{} {}", t(lang, "kpi.loan_max"), eur(f(farm, "loanMax")))),
    }
}

fn money_chart(ui: &mut egui::Ui, lang: Lang, hist: &HistoryView) {
    crate::chart::line_chart(ui, lang, &hist.money, 190.0, pal().accent, &|v| format!("{} €", fmt_int(lang, v)));
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, alerts: &[Alert], hist: &HistoryView, money_start: Option<f64>) -> Option<String> {
    let mut open_vehicle: Option<String> = None;
    let farm = snap.data("farm");
    let money = f(farm, "money");
    let counts = farm.get("counts").unwrap_or(&Value::Null);
    let place = snap.data("placeables");

    // --- KPI ---
    split(ui, &[1.0, 1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => {
            let delta = money_start.map(|m| money - m).unwrap_or(0.0);
            let (txt, col) = if delta >= 0.0 { (format!("+{} € {}", fmt_int(lang, delta), t(lang, "kpi.since_open")), pal().green) } else { (format!("{} € {}", fmt_int(lang, delta), t(lang, "kpi.since_open")), pal().red) };
            kpi(ui, t(lang, "kpi.money"), &money_text(lang, farm), &txt, col, pal().text);
        }
        1 => {
            let (loan, sub) = loan_kpi(snap, lang);
            kpi(ui, t(lang, "kpi.loan"), &loan, &sub, pal().muted, pal().text)
        }
        2 => kpi(ui, t(lang, "kpi.area"), &format!("{} ha", fmt_dec(lang, f(counts, "areaHa"), 1)), &format!("{} {} · {} {}", f(counts, "fieldsOwned") as i64, t(lang, "kpi.fields"), f(counts, "farmlandsOwned") as i64, t(lang, "kpi.parcels")), pal().muted, pal().text),
        _ => {
            // entretien réel prélevé par le jeu : dernière entrée de l'historique (mois écoulé), pas la somme
            // des « frais journaliers » des bâtiments (c'est le montant d'UN MOIS du jeu, pas d'un jour)
            let fr = lang == Lang::Fr;
            let hist_last = snap.data("finances").get("stats").map(|s_| arr(s_, "history")).and_then(|h| h.last());
            let real = hist_last.map(|h| -f(h, "propertyMaintenance")).filter(|v| *v > 0.0);
            let days = snap.sections.get("farm").map(|sec| f(&sec.game_time, "daysPerPeriod")).filter(|d| *d >= 1.0).unwrap_or(1.0);
            let with_upkeep = arr(place, "placeables").iter().filter(|x| f(x, "dailyUpkeep") > 0.0).count();
            let (value, sub) = match real {
                Some(v) => (
                    format!("{} €{}", fmt_int(lang, v), if fr { " / mois" } else { " / month" }),
                    {
                        let n = format!("{} {}", with_upkeep, if fr { if with_upkeep > 1 { "bâtiments payants" } else { "bâtiment payant" } } else if with_upkeep > 1 { "paid buildings" } else { "paid building" });
                        if days > 1.0 {
                            if fr { format!("≈ {} € / jour · {}", fmt_int(lang, v / days), n) } else { format!("≈ {} € / day · {}", fmt_int(lang, v / days), n) }
                        } else {
                            n
                        }
                    },
                ),
                None => (
                    format!("{} €{}", fmt_int(lang, f(place, "totalDailyUpkeep")), if fr { " / mois (estimé)" } else { " / month (estimate)" }),
                    format!("{} {}", with_upkeep, if fr { "bâtiments avec entretien" } else { "buildings with upkeep" }),
                ),
            };
            kpi(ui, t(lang, "kpi.upkeep"), &value, &sub, pal().orange, pal().text)
        }
    });
    ui.add_space(16.0);

    // --- argent + météo ---
    split(ui, &[1.7, 1.0], 16.0, |i, ui| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                // même hauteur que la carte météo (qui s'allonge avec les prévisions horaires)
                ui.set_min_height(if crate::weather::slots(snap).is_empty() { 300.0 } else { 412.0 });
                ui.label(RichText::new(t(lang, "chart.money")).strong());
                ui.add_space(6.0);
                money_chart(ui, lang, hist);
            });
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(300.0);
                let w = farm.get("weather").unwrap_or(&Value::Null);
                let (label, _glyph, color) = weather(lang, s(w, "type"));
                ui.label(RichText::new(t(lang, "weather.title")).strong());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} °C", fmt_dec(lang, f(w, "temperature"), 1))).size(28.0).strong());
                    ui.vertical(|ui| {
                        ui.label(RichText::new(label).color(color).strong());
                        ui.label(muted(format!("{} {} km/h · {}", t(lang, "weather.wind"), fmt_dec(lang, f(w, "windSpeed"), 0), s(w, "windCardinal"))));
                    });
                });
                hourly_outlook(ui, snap, lang);
                ui.add_space(8.0);
                for d in arr(w, "daily").iter().take(7) {
                    let (dl, dg, dc) = weather(lang, s(d, "type"));
                    ui.horizontal(|ui| {
                        ui.add_sized([62.0, 20.0], egui::Label::new(muted(format!("{} {}", if lang == Lang::Fr { "Jour" } else { "Day" }, f(d, "day") as i64))));
                        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 20.0), egui::Sense::hover());
                        icons::paint(ui, r.center(), dg, 15.0, dc);
                        ui.add_sized([84.0, 20.0], egui::Label::new(RichText::new(dl).size(12.0)));
                        ui.add_sized([62.0, 20.0], egui::Label::new(RichText::new(format!("{:.0}° / {:.0}°", f(d, "high"), f(d, "low"))).size(12.0).strong()));
                        ui.label(muted(format!("{} {:.0} km/h", t(lang, "weather.wind"), f(d, "windSpeed"))));
                    });
                }
            });
        }
    });
    ui.add_space(16.0);

    // --- à surveiller / contrats en cours / machines ---
    let mine: Vec<&Value> = list(snap.data("contracts")).iter().filter(|c| b(c, "mine") && !b(c, "finished")).collect();
    let machines = machines_in_use(snap);
    split(ui, &[1.0, 1.0, 1.0], 16.0, |i, ui| {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(230.0);
            match i {
                0 => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(lang, "watch.title")).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !alerts.is_empty() {
                                tag(ui, &alerts.len().to_string(), pal().accent);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if alerts.is_empty() {
                        ui.label(muted(t(lang, "watch.none")));
                    }
                    for a in alerts.iter().take(6) {
                        ui.horizontal(|ui| {
                            dot(ui, match a.severity {
                                Severity::Critical => pal().red,
                                Severity::Warn => pal().orange,
                                Severity::Info => pal().green,
                            });
                            ui.label(RichText::new(a.title(lang)).size(12.5));
                            let (tg, tc) = alert_tag(lang, &a.key());
                            if !tg.is_empty() {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| tag(ui, tg, tc));
                            }
                        });
                    }
                    if alerts.len() > 6 {
                        ui.label(muted(format!("+ {} {}", alerts.len() - 6, t(lang, "watch.more"))));
                    }
                }
                1 => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(lang, "contracts.title")).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            tag(ui, &format!("{} {}", mine.len(), t(lang, "contracts.accepted")), pal().blue);
                        });
                    });
                    ui.add_space(6.0);
                    if mine.is_empty() {
                        ui.label(muted(t(lang, "contracts.none")));
                    }
                    for c in mine.iter().take(3) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{} · {} {}", s(c, "title"), t(lang, "field"), f(c, "field") as i64)).size(12.5));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format!("{} €", fmt_int(lang, f(c, "reward")))).color(pal().accent).strong());
                            });
                        });
                        ui.horizontal(|ui| {
                            let costs = f(c, "vehicleCosts");
                            if costs > 0.0 {
                                tag(ui, &format!("{} −{} €", t(lang, "contracts.rental"), fmt_int(lang, costs)), pal().orange);
                            } else {
                                tag(ui, t(lang, "contracts.no_rental"), pal().muted);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(muted(format!("{:.0} % · {:.0} h {}", f(c, "completion"), (f(c, "minutesLeft") / 60.0).ceil(), t(lang, "contracts.left"))));
                            });
                        });
                        bar(ui, (f(c, "completion") / 100.0) as f32, pal().accent, ui.available_width());
                        ui.add_space(8.0);
                    }
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(lang, "machines.title")).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !machines.is_empty() {
                                tag(ui, &machines.len().to_string(), pal().green);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if machines.is_empty() {
                        ui.label(muted(t(lang, "machines.none")));
                    }
                    for v in machines.iter().take(4) {
                        // toute la ligne (nom, étiquette, réservoirs) est cliquable et ouvre le véhicule dans l'écran Véhicules
                        let bg = ui.painter().add(egui::Shape::Noop);
                        let block = ui.scope(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(s(v, "name")).size(12.5));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if b(v, "ai") {
                                    tag(ui, t(lang, "machines.ai"), pal().blue);
                                } else if b(v, "entered") {
                                    tag(ui, t(lang, "machines.driven"), pal().green);
                                } else {
                                    tag(ui, t(lang, "machines.engine"), pal().muted);
                                }
                            });
                        });
                        // carburant + AdBlue (ou batterie) côte à côte : un libellé et une barre par réservoir
                        let tanks: Vec<(&str, f32)> = arr(v, "fuels")
                            .iter()
                            .filter_map(|fu| {
                                let label = match (s(fu, "type"), lang) {
                                    ("DIESEL", Lang::Fr) => "Carburant",
                                    ("DIESEL", Lang::En) => "Fuel",
                                    ("DEF", _) => "AdBlue",
                                    ("ELECTRICCHARGE", Lang::Fr) => "Batterie",
                                    ("ELECTRICCHARGE", Lang::En) => "Battery",
                                    ("METHANE", Lang::Fr) => "Méthane",
                                    ("METHANE", Lang::En) => "Methane",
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
                                        ui.label(muted(format!("{} {:.0} %", label, frac * 100.0)));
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
                            open_vehicle = Some(s(v, "id").to_string());
                        }
                        ui.add_space(8.0);
                    }
                }
            }
        });
    });
    let _ = CornerRadius::same(0);
    open_vehicle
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
        assert_eq!(loan_kpi(&with, Lang::Fr), ("190 000 €".to_string(), "empruntable 450 000 €".to_string()));
        // sans le mod (fichier resté d'une ancienne partie) : prêt du jeu de base
        let without = snap(&[("farm", json!({"loan": 1000.0, "loanMax": 500000.0})), ("rules", json!({"bank": {"present": false}})), ("bank", bank)]);
        assert_eq!(loan_kpi(&without, Lang::Fr), ("1 000 €".to_string(), "maximum autorisé 500 000 €".to_string()));
    }

    #[test]
    fn missing_money_is_not_zero() {
        assert_eq!(money_text(Lang::Fr, &json!({"loan": 0})), "—");
        assert_eq!(money_text(Lang::Fr, &json!({"money": 0.0})), "0 €");
        assert_eq!(money_text(Lang::En, &json!({"money": 1500.0})), "1,500 €");
    }
}
