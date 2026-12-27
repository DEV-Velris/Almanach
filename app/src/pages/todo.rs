//! Écran « À faire » : le travail des champs à faire maintenant (récolter, désherber, chauler, fertiliser, semer, contrats),
//! trié par urgence, avec les prévisions de pluie. Ce n'est pas une alerte : une alerte prévient d'un problème, ici on liste
//! le travail. Tout est déduit des données déjà exportées par le mod (états des champs, Precision Farming, contrats, météo).
use crate::alerts::weed_level_name;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{fmt_dec, fmt_int};
use crate::pages::fields::{build_rows, n_target, LIME_LOW};
use crate::settings::{Lang, Settings};
use crate::theme::*;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Contract,
    Withered,
    Harvest,
    Weeds,
    Nitrogen,
    Lime,
    Sow,
    Stones,
}

impl Kind {
    /// ordre d'urgence de base (plus petit = plus urgent)
    fn rank(self) -> f64 {
        match self {
            Kind::Contract => 1.0,
            Kind::Withered => 2.0,
            Kind::Harvest => 3.0,
            Kind::Weeds => 4.0,
            Kind::Nitrogen => 5.0,
            Kind::Lime => 6.0,
            Kind::Sow => 7.0,
            Kind::Stones => 8.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Contracts,
    Harvest,
    Treat,
    Sow,
}

fn in_filter(k: Kind, f: Filter) -> bool {
    match f {
        Filter::All => true,
        Filter::Contracts => k == Kind::Contract,
        Filter::Harvest => matches!(k, Kind::Harvest | Kind::Withered),
        Filter::Treat => matches!(k, Kind::Weeds | Kind::Nitrogen | Kind::Lime),
        Filter::Sow => matches!(k, Kind::Sow | Kind::Stones),
    }
}

#[derive(Clone, Debug)]
pub struct Task {
    pub kind: Kind,
    pub field: String,
    pub crop: String,
    pub area: f64,
    /// tri par défaut : petit = urgent
    pub score: f64,
    /// valeurs de la ligne de détail (selon le type)
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub text: String,
}

/// Un travail par besoin constaté, pour les champs à toi qui ne sont pas des pâturages, plus les contrats acceptés.
pub fn compute(snap: &Snapshot, ignored: &[String], settings: &Settings) -> Vec<Task> {
    let rules = &settings.rules;
    let rows = build_rows(snap, ignored, settings);
    let mut out: Vec<Task> = Vec::new();
    let mk = |kind: Kind, r: &crate::pages::fields::Row, urgency: f64, a: f64, b: f64| Task {
        kind,
        field: r.id.to_string(),
        crop: r.crop.to_string(),
        area: r.field_area,
        // l'urgence (0..1) départage les travaux du même type : les plus pressants d'abord
        score: kind.rank() * 10.0 + (1.0 - urgency.clamp(0.0, 1.0)) * 9.0,
        a,
        b,
        c: 0.0,
        text: String::new(),
    };
    for r in rows.iter().filter(|r| !r.pasture) {
        let soil = r.v.get("soil").unwrap_or(&Value::Null);
        if r.withered {
            out.push(mk(Kind::Withered, r, 1.0, 0.0, 0.0));
        }
        if r.ready {
            out.push(mk(Kind::Harvest, r, (r.field_area / 8.0).min(1.0), 0.0, 0.0));
        }
        let growing = !r.empty && !r.ready && !r.withered;
        if growing && !r.weeds_na && rules.weeds_warn(r.v, &r.wd) {
            let mut t = mk(Kind::Weeds, r, r.wd.active, r.wd.active, r.wd.dominant as f64);
            t.c = r.wd.treated;
            out.push(t);
        }
        if !r.ready && !r.withered && !r.plantation {
            match &r.pf {
                Some(pf) if pf.analysed() => {
                    if let Some(target) = pf.ph_target.filter(|_| rules.ph_low(pf.ph, pf.ph_target)) {
                        let mut t = mk(Kind::Lime, r, ((target - pf.ph) / 1.5).min(1.0), pf.ph, target);
                        t.c = 1.0; // mesuré en pH (Precision Farming), pas en niveau de chaux du jeu de base
                        out.push(t);
                    }
                    if growing {
                        if let Some(target) = n_target(r.crop_key, pf.soil) {
                            if pf.nitrogen < target * 0.8 {
                                out.push(mk(Kind::Nitrogen, r, ((target - pf.nitrogen) / target).min(1.0), pf.nitrogen, target));
                            }
                        }
                    }
                }
                Some(_) => {} // parcelle pas encore analysée : PF masque les valeurs, on ne devine pas
                None => {
                    if r.lime < LIME_LOW {
                        out.push(mk(Kind::Lime, r, (LIME_LOW - r.lime).clamp(0.0, 1.0), r.lime, LIME_LOW));
                    }
                }
            }
        }
        if r.empty {
            let ground = s(r.v, "groundType");
            // sol déjà préparé (labouré, cultivé, lit de semences) = on peut semer ; sinon il faut d'abord le travailler
            let prepared = matches!(ground, "CULTIVATED" | "PLOWED" | "SEEDBED" | "ROLLED_SEEDBED" | "RIDGE");
            out.push(mk(Kind::Sow, r, if prepared { 0.8 } else { 0.4 }, if prepared { 1.0 } else { 0.0 }, 0.0));
            let stone = f(soil, "stone");
            if stone >= 0.5 {
                out.push(mk(Kind::Stones, r, (stone / 3.0).min(1.0), stone, 0.0));
            }
        }
    }
    // contrats acceptés et pas terminés
    for c in list(snap.data("contracts")).iter().filter(|c| b(c, "mine") && !b(c, "finished")) {
        let fid = (f(c, "field") as i64).to_string();
        let left = f(c, "minutesLeft").max(0.0);
        let (crop, area) = rows.iter().find(|r| r.id == fid).map(|r| (r.crop.to_string(), r.field_area)).unwrap_or_default();
        out.push(Task {
            kind: Kind::Contract,
            field: fid,
            crop,
            area,
            // moins de 12 h de jeu : devant tout le reste ; sinon rang normal
            score: if left < 720.0 { left / 720.0 } else { Kind::Contract.rank() * 10.0 + (left / 4320.0).min(1.0) * 9.0 },
            a: left / 60.0,
            b: f(c, "reward"),
            c: f(c, "completion"),
            text: s(c, "title").to_string(),
        });
    }
    out.sort_by(|x, y| x.score.partial_cmp(&y.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| x.field.parse::<i64>().unwrap_or(0).cmp(&y.field.parse::<i64>().unwrap_or(0))));
    out
}

pub fn label(lang: Lang, k: Kind) -> &'static str {
    let fr = lang == Lang::Fr;
    match k {
        Kind::Contract => if fr { "Contrat" } else { "Contract" },
        Kind::Withered => if fr { "Retourner" } else { "Till under" },
        Kind::Harvest => if fr { "Récolter" } else { "Harvest" },
        Kind::Weeds => if fr { "Désherber" } else { "Weed" },
        Kind::Nitrogen => if fr { "Fertiliser" } else { "Fertilise" },
        Kind::Lime => if fr { "Chauler" } else { "Lime" },
        Kind::Sow => if fr { "Semer" } else { "Sow" },
        Kind::Stones => if fr { "Ramasser les pierres" } else { "Pick stones" },
    }
}

fn dot_color(t: &Task) -> Color32 {
    match t.kind {
        Kind::Contract => if t.a * 60.0 < 720.0 { pal().red } else { pal().accent },
        Kind::Withered => pal().red,
        Kind::Harvest => pal().green,
        Kind::Weeds | Kind::Nitrogen | Kind::Lime => pal().orange,
        Kind::Sow => pal().accent,
        Kind::Stones => pal().muted,
    }
}

/// Phrase de détail d'un travail.
pub fn detail(lang: Lang, t: &Task) -> String {
    let fr = lang == Lang::Fr;
    match t.kind {
        Kind::Contract => format!("{} · {} € · {} {} · {:.0} %", t.text, fmt_int(lang, t.b), (t.a).ceil() as i64, if fr { "h restantes" } else { "h left" }, t.c),
        Kind::Withered => (if fr { "Culture flétrie : à retourner avant de ressemer" } else { "Withered crop: till it under before sowing again" }).to_string(),
        Kind::Harvest => (if fr { "Prêt à récolter" } else { "Ready to harvest" }).to_string(),
        Kind::Weeds => format!(
            "{:.0} % {}{}",
            t.a * 100.0,
            if fr { "du champ" } else { "of the field" },
            if t.b > 0.0 { format!(" · {}", weed_level_name(lang, t.b as u8)) } else { String::new() }
        ),
        Kind::Nitrogen => format!("{} {} / {} kg/ha", if fr { "Azote" } else { "Nitrogen" }, t.a.round() as i64, t.b.round() as i64),
        Kind::Lime => {
            if t.c > 0.0 {
                format!("pH {} ({} {})", fmt_dec(lang, t.a, 2), if fr { "visé" } else { "target" }, fmt_dec(lang, t.b, 2))
            } else {
                format!("{} {} / 3", if fr { "Niveau de chaux" } else { "Lime level" }, fmt_dec(lang, t.a, 1))
            }
        }
        Kind::Sow => (if t.a > 0.0 { if fr { "Sol préparé : prêt à semer" } else { "Soil prepared: ready to sow" } } else if fr { "Sol à travailler, puis semer" } else { "Work the soil, then sow" }).to_string(),
        Kind::Stones => format!("{} {}", if fr { "Niveau de pierres" } else { "Stone level" }, fmt_dec(lang, t.a, 1)),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Météo : prochaine pluie et plus longue période sèche
// ---------------------------------------------------------------------------------------------------------------------

pub struct Forecast {
    /// (jours avant ce jour-là : 1 = demain, type de météo du jeu)
    pub days: Vec<(i64, String)>,
    pub raining_now: bool,
    /// jours avant la prochaine pluie ou neige (1 = demain)
    pub next_wet: Option<i64>,
    /// plus longue suite de jours secs : (premier jour, nombre de jours)
    pub dry_run: Option<(i64, i64)>,
    /// heures pleines (0..23) annoncées pluvieuses ou neigeuses dans les prochaines heures, dans l'ordre
    pub wet_hours: Vec<i64>,
    /// nombre d'heures couvertes par les prévisions horaires (0 = export sans prévisions horaires)
    pub hourly_span: i64,
    /// heure d'horloge à laquelle la pluie en cours s'arrête (prévisions horaires)
    pub rain_until: Option<i64>,
}

fn is_wet(ty: &str) -> bool {
    crate::weather::is_wet(ty)
}

pub fn forecast(snap: &Snapshot) -> Forecast {
    let w = snap.data("farm").get("weather").unwrap_or(&Value::Null);
    let today = snap.sections.get("farm").map(|sec| f(&sec.game_time, "monotonicDay")).filter(|d| *d > 0.0);
    let daily = arr(w, "daily");
    let days: Vec<(i64, String)> = daily
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let off = today.map(|t| (f(d, "day") - t) as i64).filter(|o| *o >= 0).unwrap_or(i as i64 + 1);
            (off, s(d, "type").to_string())
        })
        .collect();
    let next_wet = days.iter().find(|(_, ty)| is_wet(ty)).map(|(o, _)| *o);
    let mut best: Option<(i64, i64)> = None;
    let mut cur: Option<(i64, i64)> = None;
    for (o, ty) in &days {
        if is_wet(ty) {
            cur = None;
        } else {
            cur = Some(match cur {
                Some((start, n)) => (start, n + 1),
                None => (*o, 1),
            });
            if best.map(|b| cur.unwrap().1 > b.1).unwrap_or(true) {
                best = cur;
            }
        }
    }
    // prévisions horaires : le jeu annonce la pluie heure par heure ; la prévision d'un JOUR ne donne que le temps
    // dominant (une journée « soleil » peut avoir deux averses), et aujourd'hui n'y figure pas du tout
    let slots = crate::weather::slots_of(w);
    let wet_hours = crate::weather::wet_hours(&slots);
    Forecast { days, raining_now: b(w, "isRaining"), next_wet, dry_run: best, wet_hours, hourly_span: slots.len() as i64, rain_until: crate::weather::outlook(&slots).dry_at.map(|x| x.1) }
}

/// « 12 h–14 h, 22 h » : heures consécutives regroupées.
pub fn wet_ranges(hours: &[i64]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < hours.len() {
        let mut j = i;
        while j + 1 < hours.len() && hours[j + 1] == (hours[j] + 1) % 24 {
            j += 1;
        }
        out.push(if j > i { format!("{} h–{} h", hours[i], hours[j]) } else { format!("{} h", hours[i]) });
        i = j + 1;
    }
    if out.len() > 3 {
        out.truncate(3);
        out.push("…".into());
    }
    out.join(", ")
}

fn in_days(lang: Lang, n: i64) -> String {
    let fr = lang == Lang::Fr;
    match (n, fr) {
        (0, true) => "aujourd'hui".into(),
        (0, false) => "today".into(),
        (1, true) => "demain".into(),
        (1, false) => "tomorrow".into(),
        (n, true) => format!("dans {n} j"),
        (n, false) => format!("in {n} d"),
    }
}

pub fn forecast_sentence(lang: Lang, fc: &Forecast) -> String {
    let fr = lang == Lang::Fr;
    if fc.days.is_empty() {
        return (if fr { "Pas de prévisions." } else { "No forecast." }).to_string();
    }
    if fc.raining_now {
        return match (fc.rain_until, fr) {
            (Some(h), true) => format!("Pluie jusqu'à {h} h"),
            (Some(h), false) => format!("Rain until {h} h"),
            (None, true) => "Il pleut en ce moment.".to_string(),
            (None, false) => "It is raining right now.".to_string(),
        };
    }
    if !fc.wet_hours.is_empty() {
        let r = wet_ranges(&fc.wet_hours);
        return if fr { format!("Pluie prévue à {r}") } else { format!("Rain expected at {r}") };
    }
    match fc.next_wet {
        Some(n) => format!("{} {}", if fr { "Prochaine pluie :" } else { "Next rain:" }, in_days(lang, n)),
        None if fc.hourly_span > 0 => if fr { format!("Aucune pluie annoncée ({} h, puis {} jours)", fc.hourly_span, fc.days.len()) } else { format!("No rain announced ({} h, then {} days)", fc.hourly_span, fc.days.len()) },
        None => format!("{} {}", if fr { "Aucune pluie sur" } else { "No rain over" }, if fr { format!("{} jours", fc.days.len()) } else { format!("{} days", fc.days.len()) }),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Écran
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Priority,
    Field,
    Crop,
    Area,
}

pub struct TodoState {
    pub filter: Filter,
    pub sort: Col,
    pub asc: bool,
    pub selected: Option<(Kind, String)>,
    pub page: usize,
}

impl Default for TodoState {
    fn default() -> Self {
        Self { filter: Filter::All, sort: Col::Priority, asc: true, selected: None, page: 0 }
    }
}

const ROW_H: f32 = 30.0;

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, hist: &HistoryView, st: &mut TodoState) -> Option<(&'static str, String)> {
    let fr = lang == Lang::Fr;
    let tasks = compute(snap, &hist.ignored, settings);
    let fc = forecast(snap);
    let mut go: Option<(&'static str, String)> = None;
    // information (sans conclusion sur la récolte) : pluie en cours ou prévue sous 12 h, affichée sur les champs à récolter
    let rain_tag: Option<String> = {
        let o = crate::weather::outlook(&crate::weather::slots(snap));
        if o.wet_now {
            Some(if fr { "il pleut".to_string() } else { "raining now".to_string() })
        } else {
            o.rain_at.filter(|(n, _)| *n <= 12).map(|(n, h)| if fr { format!("pluie à {h} h (dans {n} h)") } else { format!("rain at {h} h (in {n} h)") })
        }
    };

    // --- KPI ---
    let count = |ks: &[Kind]| tasks.iter().filter(|t| ks.contains(&t.kind)).count();
    let ha = |ks: &[Kind]| tasks.iter().filter(|t| ks.contains(&t.kind)).fold(0.0, |acc, t| acc + t.area);
    let treat = [Kind::Weeds, Kind::Nitrogen, Kind::Lime];
    split(ui, &[1.0, 1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => kpi(ui, if fr { "Travaux à faire" } else { "Jobs to do" }, &tasks.len().to_string(), &forecast_sentence(lang, &fc), if fc.next_wet == Some(1) || fc.raining_now || !fc.wet_hours.is_empty() { pal().blue } else { pal().muted }, pal().text),
        1 => kpi(ui, if fr { "À récolter" } else { "To harvest" }, &count(&[Kind::Harvest]).to_string(), &format!("{} ha", fmt_dec(lang, ha(&[Kind::Harvest]), 1)), pal().green, if count(&[Kind::Harvest]) > 0 { pal().green } else { pal().text }),
        2 => kpi(ui, if fr { "Traitements" } else { "Treatments" }, &count(&treat).to_string(), &format!("{} · {} · {}", if fr { "herbes" } else { "weeds" }, if fr { "azote" } else { "nitrogen" }, if fr { "chaux" } else { "lime" }), pal().muted, pal().text),
        _ => kpi(ui, if fr { "À semer" } else { "To sow" }, &count(&[Kind::Sow]).to_string(), &format!("{} ha", fmt_dec(lang, ha(&[Kind::Sow]), 1)), pal().accent, pal().text),
    });
    ui.add_space(16.0);

    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    for (flt, name, ks) in [
                        (Filter::All, if fr { "Tout" } else { "All" }, None),
                        (Filter::Contracts, if fr { "Contrats" } else { "Contracts" }, Some(Filter::Contracts)),
                        (Filter::Harvest, if fr { "Récolte" } else { "Harvest" }, Some(Filter::Harvest)),
                        (Filter::Treat, if fr { "Traitements" } else { "Treatments" }, Some(Filter::Treat)),
                        (Filter::Sow, if fr { "Semis" } else { "Sowing" }, Some(Filter::Sow)),
                    ] {
                        let n = tasks.iter().filter(|t| in_filter(t.kind, ks.unwrap_or(Filter::All))).count();
                        if chip(ui, st.filter == flt, &format!("{name} {n}")).clicked() {
                            st.filter = flt;
                            st.page = 0;
                        }
                    }
                });
                ui.add_space(8.0);

                let mut rows: Vec<&Task> = tasks.iter().filter(|t| in_filter(t.kind, st.filter)).collect();
                rows.sort_by(|a, b2| {
                    let o = match st.sort {
                        Col::Priority => a.score.partial_cmp(&b2.score).unwrap_or(std::cmp::Ordering::Equal),
                        Col::Field => a.field.parse::<i64>().unwrap_or(0).cmp(&b2.field.parse::<i64>().unwrap_or(0)),
                        Col::Crop => a.crop.to_lowercase().cmp(&b2.crop.to_lowercase()),
                        Col::Area => a.area.partial_cmp(&b2.area).unwrap_or(std::cmp::Ordering::Equal),
                    };
                    if st.asc { o } else { o.reverse() }
                });
                if rows.is_empty() {
                    ui.add_space(20.0);
                    ui.label(muted(if tasks.is_empty() { if fr { "Rien à faire pour le moment." } else { "Nothing to do right now." } } else if fr { "Aucun travail dans cette catégorie." } else { "No job in this category." }));
                }
                let fit = rows_that_fit(ui, ROW_H + ui.spacing().item_spacing.y, 100.0);
                let per_page = if rows.len() <= fit { rows.len().max(1) } else { fit };
                let pages = rows.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);

                let widths = col_widths(ui.available_width(), &[1.7, 0.7, 1.5, 3.3, 0.8]);
                let heads: [(Option<Col>, &str); 5] = [
                    (Some(Col::Priority), if fr { "Travail" } else { "Job" }),
                    (Some(Col::Field), if fr { "Champ" } else { "Field" }),
                    (Some(Col::Crop), if fr { "Culture" } else { "Crop" }),
                    (None, if fr { "Détail" } else { "Detail" }),
                    (Some(Col::Area), if fr { "Surface" } else { "Area" }),
                ];
                table_header(ui, &widths, |i, ui| {
                    let (col, name) = heads[i];
                    let Some(col) = col else {
                        ui.label(RichText::new(name).size(11.0).color(pal().faint).strong());
                        return;
                    };
                    let state = if st.sort == col { Some(st.asc) } else { None };
                    if sort_header(ui, name, state) {
                        if st.sort == col {
                            st.asc = !st.asc;
                        } else {
                            st.sort = col;
                            st.asc = !matches!(col, Col::Area);
                        }
                    }
                });
                for t in rows.iter().skip(st.page * per_page).take(per_page) {
                    let sel = st.selected.as_ref().map(|(k, id)| *k == t.kind && *id == t.field).unwrap_or(false);
                    let resp = table_row(ui, &widths, ROW_H, sel, |i, ui| match i {
                        0 => {
                            dot(ui, dot_color(t));
                            cell_text(ui, RichText::new(label(lang, t.kind)).size(12.5).strong());
                        }
                        1 => cell_text(ui, RichText::new(&t.field).size(12.0)),
                        2 => cell_text(ui, RichText::new(if t.crop.is_empty() { "—" } else { &t.crop }).size(12.0)),
                        3 => cell_text(ui, RichText::new(match (t.kind, &rain_tag) { (Kind::Harvest, Some(tag)) => format!("{}  ·  {tag}", detail(lang, t)), _ => detail(lang, t) }).size(12.0).color(pal().muted)),
                        _ => cell_text(ui, RichText::new(if t.area > 0.0 { format!("{} ha", fmt_dec(lang, t.area, 1)) } else { "—".into() }).size(12.0)),
                    });
                    if resp.clicked() {
                        st.selected = Some((t.kind, t.field.clone()));
                    }
                }
                pin_footer(ui, 36.0);
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 {
                        format!("{}–{} {} {}", st.page * per_page + 1, ((st.page + 1) * per_page).min(rows.len()), if fr { "sur" } else { "of" }, rows.len())
                    } else {
                        format!("{} {}", rows.len(), if fr { "travaux" } else { "jobs" })
                    }));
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
            // --- prévisions + détail du travail sélectionné ---
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if fr { "Prévisions" } else { "Forecast" }).strong());
                ui.add_space(4.0);
                if crate::weather::slots(snap).is_empty() {
                    ui.label(RichText::new(forecast_sentence(lang, &fc)).size(13.0).strong().color(if fc.raining_now || fc.next_wet.is_some() { pal().blue } else { pal().green }));
                } else {
                    crate::pages::farm::outlook_lines(ui, snap, lang);
                }
                if let Some((start, n)) = fc.dry_run {
                    ui.label(muted(format!(
                        "{} : {} {} ({})",
                        if fr { "Plus longue période sèche" } else { "Longest dry spell" },
                        n,
                        if fr { if n > 1 { "jours" } else { "jour" } } else if n > 1 { "days" } else { "day" },
                        in_days(lang, start)
                    )));
                }
                ui.add_space(6.0);
                for (off, ty) in fc.days.iter().take(7) {
                    let (name, glyph, color) = crate::pages::farm::weather(lang, ty);
                    ui.horizontal(|ui| {
                        ui.add_sized([74.0, 18.0], egui::Label::new(muted(match *off { 1 => if fr { "Demain".to_string() } else { "Tomorrow".to_string() }, o => format!("+{o} {}", if fr { "j" } else { "d" }) })));
                        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                        crate::icons::paint(ui, r.center(), glyph, 14.0, color);
                        ui.label(RichText::new(name).size(12.0).color(if is_wet(ty) { pal().blue } else { pal().text }));
                    });
                }
            });
            ui.add_space(12.0);
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let sel = st.selected.as_ref().and_then(|(k, id)| tasks.iter().find(|t| t.kind == *k && t.field == *id)).or_else(|| tasks.first());
                let Some(t) = sel else {
                    ui.label(muted(if fr { "Aucun travail à détailler." } else { "No job to show." }));
                    return;
                };
                ui.horizontal(|ui| {
                    dot(ui, dot_color(t));
                    ui.label(RichText::new(format!("{} · {} {}", label(lang, t.kind), if fr { "champ" } else { "field" }, t.field)).strong());
                });
                ui.add_space(4.0);
                ui.label(RichText::new(detail(lang, t)).size(12.5));
                if !t.crop.is_empty() {
                    ui.label(muted(format!("{} · {} ha", t.crop, fmt_dec(lang, t.area, 1))));
                }
                ui.add_space(8.0);
                if chip(ui, true, if fr { "Ouvrir dans Champs" } else { "Open in Fields" }).clicked() {
                    go = Some(("fields", t.field.clone()));
                }
            });
        }
    });
    go
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, RwLock};

    fn snap_with(fields: serde_json::Value, contracts: serde_json::Value, farm: serde_json::Value) -> Snapshot {
        let mut snap = Snapshot::default();
        for (name, data, gt) in [("fields", fields, serde_json::Value::Null), ("contracts", contracts, serde_json::Value::Null), ("farm", farm, serde_json::json!({"monotonicDay": 166}))] {
            let json = serde_json::json!({"seq": 1, "gameTime": gt, "data": data});
            snap.sections.insert(name.into(), Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        }
        snap
    }

    fn weather(types: &[&str]) -> serde_json::Value {
        let daily: Vec<_> = types.iter().enumerate().map(|(i, t)| serde_json::json!({"day": 167 + i, "type": t})).collect();
        serde_json::json!({"weather": {"isRaining": false, "daily": daily}})
    }

    #[test]
    fn builds_and_orders_tasks() {
        let fields = serde_json::json!([
            // prêt à récolter
            {"id": "1", "areaHa": 3.0, "crop": "WHEAT", "cropTitle": "Blé", "harvestReady": true, "growthState": 8, "maxHarvestState": 8, "soil": {"lime": 2.0}},
            // flétri
            {"id": "2", "areaHa": 1.0, "crop": "WHEAT", "cropTitle": "Blé", "withered": true, "growthState": 9, "maxHarvestState": 8, "soil": {"lime": 2.0}},
            // vide, sol préparé, pierres
            {"id": "3", "areaHa": 2.0, "groundType": "SEEDBED", "soil": {"lime": 2.0, "stone": 1.5}},
            // PF : azote bas + pH bas
            {"id": "4", "areaHa": 2.0, "crop": "WHEAT", "cropTitle": "Blé", "growthState": 2, "maxHarvestState": 8, "soil": {"lime": 2.0}, "pf": {"nitrogen": 60.0, "ph": 5.9, "sampled": 1.0, "soilType": 3}},
            // PF pas encore analysé : aucune déduction
            {"id": "5", "areaHa": 2.0, "crop": "WHEAT", "cropTitle": "Blé", "growthState": 2, "maxHarvestState": 8, "soil": {"lime": 2.0}, "pf": {"nitrogen": 0.0, "ph": 0.0, "sampled": 0.0, "soilType": 3}},
            // hors PF : chaux basse + herbes
            {"id": "6", "areaHa": 1.0, "crop": "WHEAT", "cropTitle": "Blé", "growthState": 2, "maxHarvestState": 8, "soil": {"lime": 0.4}, "weedStates": [0,0,0,5,5,0,0,0,0,0,0,0,0,0,0,0]},
            // herbes déjà traitées : rien
            {"id": "7", "areaHa": 1.0, "crop": "WHEAT", "cropTitle": "Blé", "growthState": 2, "maxHarvestState": 8, "soil": {"lime": 2.0}, "weedStates": [0,0,0,0,0,0,0,0,10,0,0,0,0,0,0,0]},
        ]);
        let contracts = serde_json::json!([
            {"id": "c1", "title": "Moisson", "field": 1, "reward": 5000.0, "minutesLeft": 300.0, "completion": 10.0, "mine": true, "finished": false},
            {"id": "c2", "title": "Semis", "field": 3, "reward": 1000.0, "minutesLeft": 6000.0, "completion": 0.0, "mine": true, "finished": false},
            {"id": "c3", "title": "Autre", "field": 9, "reward": 1.0, "minutesLeft": 10.0, "mine": false, "finished": false},
        ]);
        let snap = snap_with(fields, contracts, weather(&["SUN", "RAIN", "RAIN", "SUN", "SUN", "SUN", "CLOUDY"]));
        let tasks = compute(&snap, &[], &Settings::default());
        let kinds: Vec<(Kind, &str)> = tasks.iter().map(|t| (t.kind, t.field.as_str())).collect();
        println!("{kinds:?}");
        // contrat urgent (< 12 h) en tête, puis flétri, récolte, herbes, azote, chaux, semis, contrat lointain…
        assert_eq!(kinds[0], (Kind::Contract, "1"));
        assert!(kinds.contains(&(Kind::Withered, "2")));
        assert!(kinds.contains(&(Kind::Harvest, "1")));
        assert!(kinds.contains(&(Kind::Weeds, "6")));
        assert!(kinds.contains(&(Kind::Lime, "6")));
        assert!(kinds.contains(&(Kind::Nitrogen, "4")));
        assert!(kinds.contains(&(Kind::Lime, "4")));
        assert!(kinds.contains(&(Kind::Sow, "3")));
        assert!(kinds.contains(&(Kind::Stones, "3")));
        // champ 5 (PF pas analysé) et 7 (herbes traitées) : rien
        assert!(!kinds.iter().any(|(_, f)| *f == "5" || *f == "7"));
        // contrat d'un autre : absent
        assert!(!kinds.iter().any(|(k, f)| *k == Kind::Contract && *f == "9"));
        // ordre = rang croissant
        let ranks: Vec<f64> = tasks.iter().map(|t| t.score).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]));
        let pos = |k: Kind, f: &str| kinds.iter().position(|x| *x == (k, f)).unwrap();
        assert!(pos(Kind::Withered, "2") < pos(Kind::Harvest, "1") && pos(Kind::Harvest, "1") < pos(Kind::Weeds, "6") && pos(Kind::Weeds, "6") < pos(Kind::Sow, "3"));
        // détail lisible
        let n = tasks.iter().find(|t| t.kind == Kind::Nitrogen).unwrap();
        assert_eq!(detail(Lang::Fr, n), "Azote 60 / 200 kg/ha");
    }

    /// Parcelle plus grande que son champ : on compte le champ ; export sans `fieldAreaHa` (ou à 0) : la parcelle.
    #[test]
    fn job_area_is_the_field_not_the_parcel() {
        let fields = serde_json::json!([
            {"id": "1", "areaHa": 5.0, "fieldAreaHa": 3.2, "crop": "WHEAT", "cropTitle": "Blé", "harvestReady": true, "soil": {"lime": 2.0}},
            {"id": "2", "areaHa": 1.5, "fieldAreaHa": 0.0, "crop": "WHEAT", "cropTitle": "Blé", "harvestReady": true, "soil": {"lime": 2.0}},
        ]);
        let contracts = serde_json::json!([{"id": "c1", "title": "Moisson", "field": 1, "minutesLeft": 300.0, "mine": true, "finished": false}]);
        let tasks = compute(&snap_with(fields, contracts, weather(&[])), &[], &Settings::default());
        let area = |k: Kind, id: &str| tasks.iter().find(|t| t.kind == k && t.field == id).unwrap().area;
        assert_eq!((area(Kind::Harvest, "1"), area(Kind::Harvest, "2"), area(Kind::Contract, "1")), (3.2, 1.5, 3.2));
    }

    #[test]
    fn pasture_and_ignored_fields_have_no_job() {
        let fields = serde_json::json!([
            {"id": "8", "areaHa": 1.0, "crop": "GRASS", "cropTitle": "Herbe", "harvestReady": true, "soil": {"lime": 0.1}},
            {"id": "9", "areaHa": 1.0, "crop": "WHEAT", "cropTitle": "Blé", "harvestReady": true, "soil": {"lime": 2.0}},
        ]);
        let snap = snap_with(fields, serde_json::json!([]), weather(&[]));
        // champ 8 marqué comme pâturage par l'utilisateur : aucun travail
        let tasks = compute(&snap, &["8".to_string()], &Settings::default());
        assert_eq!(tasks.iter().map(|t| t.field.as_str()).collect::<Vec<_>>(), vec!["9"]);
    }

    #[test]
    fn hourly_rain_is_reported() {
        // jour 169, 10 h 46 : pluie aux créneaux de 11 h 46, 12 h 46, 13 h 46 puis à 21 h 46 (annoncés 12 h, 13 h, 14 h, 22 h)
        let h = |t: f64, ty: &str| serde_json::json!({"type": ty, "timeMs": t * 3_600_000.0});
        let w = serde_json::json!({"weather": {"isRaining": false, "daily": [{"day": 170, "type": "SUN"}],
            "hourly": [h(10.78, "SUN"), h(11.78, "RAIN"), h(12.78, "RAIN"), h(13.78, "RAIN"), h(14.78, "CLOUDY"), h(21.78, "RAIN")]}});
        let snap = snap_with(serde_json::json!([]), serde_json::json!([]), w);
        let fc = forecast(&snap);
        assert_eq!(fc.wet_hours, vec![12, 13, 14, 22]);
        assert_eq!(forecast_sentence(Lang::Fr, &fc), "Pluie prévue à 12 h–14 h, 22 h");
        assert_eq!(forecast_sentence(Lang::En, &fc), "Rain expected at 12 h–14 h, 22 h");
        // passage minuit : 23 h, 0 h, 1 h = une seule plage
        assert_eq!(wet_ranges(&[23, 0, 1]), "23 h–1 h");
    }

    #[test]
    fn forecast_windows() {
        let snap = snap_with(serde_json::json!([]), serde_json::json!([]), weather(&["SUN", "RAIN", "RAIN", "SUN", "SUN", "SUN", "CLOUDY"]));
        let fc = forecast(&snap);
        // jour 167 avec monotonicDay 166 = demain
        assert_eq!(fc.days[0].0, 1);
        assert_eq!(fc.next_wet, Some(2));
        assert_eq!(fc.dry_run, Some((4, 4)));
        assert_eq!(forecast_sentence(Lang::Fr, &fc), "Prochaine pluie : dans 2 j");
        let dry = forecast(&snap_with(serde_json::json!([]), serde_json::json!([]), weather(&["SUN", "CLOUDY"])));
        assert_eq!(dry.next_wet, None);
        assert_eq!(forecast_sentence(Lang::Fr, &dry), "Aucune pluie sur 2 jours");
        assert_eq!(forecast_sentence(Lang::En, &forecast(&snap_with(serde_json::json!([]), serde_json::json!([]), weather(&["RAIN"])))), "Next rain: tomorrow");
        let _ = RwLock::new(0);
    }

    #[test]
    fn real_tasks_if_available() {
        let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
        let snap: crate::data::Shared = Arc::new(RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        let g = snap.read().unwrap();
        let tasks = compute(&g, &[], &Settings::default());
        let fc = forecast(&g);
        println!("{} travaux ; {}", tasks.len(), forecast_sentence(Lang::Fr, &fc));
        for t in &tasks {
            println!("  {:?} champ {} — {}", t.kind, t.field, detail(Lang::Fr, t));
        }
        assert!(!fc.days.is_empty());
        // aucun travail sur un pâturage (champ 136 de Le Mechet)
        assert!(!tasks.iter().any(|t| t.field == "136"));
    }
}
