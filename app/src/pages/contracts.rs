//! Écran « Contrats » : ce qui rapporte vraiment (gain moins location du matériel), tri par colonne, filtre par type, détail.
//! D'après une sauvegarde, la location est inconnue et le gain aussi tant que le contrat n'est pas pris : ni net, ni 0 à la place.
use crate::data::*;
use crate::i18n::{percent, fmt_int, tr, trf};
use crate::layout::{self, column};
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, RichText};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Type,
    Field,
    Reward,
    Rental,
    Net,
    Left,
}

pub struct ContractsState {
    pub sort: Col,
    pub asc: bool,
    pub filter: Option<String>,
    pub selected: Option<String>,
    pub page: usize,
}

impl Default for ContractsState {
    fn default() -> Self {
        Self { sort: Col::Net, asc: false, filter: None, selected: None, page: 0 }
    }
}

const ROW_H: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Available,
    InProgress,
    Done,
}

fn state(c: &Value) -> State {
    if b(c, "finished") {
        State::Done
    } else if b(c, "mine") || b(c, "inProgress") {
        State::InProgress
    } else {
        State::Available
    }
}

pub fn net(c: &Value) -> f64 {
    f(c, "reward") - f(c, "vehicleCosts")
}

fn sort_key(c: &Value, col: Col) -> (String, f64) {
    match col {
        Col::Type => (s(c, "title").to_lowercase(), 0.0),
        Col::Field => (String::new(), f(c, "field")),
        Col::Reward => (String::new(), f(c, "reward")),
        Col::Rental => (String::new(), f(c, "vehicleCosts")),
        Col::Net => (String::new(), net(c)),
        Col::Left => (String::new(), f(c, "minutesLeft")),
    }
}

fn state_tag(ui: &mut egui::Ui, lang: Lang, st: State) {
    let color = match st {
        State::Available => pal().green,
        State::InProgress => pal().accent,
        State::Done => pal().muted,
    };
    tag(ui, state_name(lang, st), color);
}

fn state_name(lang: Lang, st: State) -> &'static str {
    match st {
        State::Available => tr(lang, "contracts.state_available"),
        State::InProgress => tr(lang, "contracts.in_progress"),
        State::Done => tr(lang, "contracts.state_done"),
    }
}

fn eur(lang: Lang, v: f64) -> String {
    format!("{} €", fmt_int(lang, v))
}

fn rent_text(lang: Lang, c: &Value) -> String {
    let rent = f(c, "vehicleCosts");
    if rent > 0.0 { format!("−{}", eur(lang, rent)) } else { "—".into() }
}

fn net_text(lang: Lang, c: &Value) -> String {
    format!("{}{}", if net(c) >= 0.0 { "+" } else { "" }, eur(lang, net(c)))
}

fn hours(min: f64) -> String {
    format!("{:.0} h", (min / 60.0).ceil())
}

/// Les textes d'un contrat ; « — » pour ce qu'une sauvegarde ne donne pas (l'export du mod donne tout).
pub fn reward_text(lang: Lang, c: &Value, saved: bool) -> String {
    if saved && c.get("reward").is_none() { "—".into() } else { eur(lang, f(c, "reward")) }
}

pub fn left_text(c: &Value, saved: bool) -> String {
    if saved && c.get("minutesLeft").is_none() { "—".into() } else { hours(f(c, "minutesLeft")) }
}

fn field_text(c: &Value, saved: bool) -> String {
    if saved && c.get("field").is_none() { "—".into() } else { (f(c, "field") as i64).to_string() }
}

/// « Labourage · champ 12 » ; le type seul quand le champ est inconnu.
pub fn name(lang: Lang, c: &Value, saved: bool) -> String {
    if saved && c.get("field").is_none() {
        return s(c, "title").to_string();
    }
    trf(lang, "contracts.title_field", &[("title", &s(c, "title")), ("field", &(f(c, "field") as i64))])
}

/// La fiche d'un contrat d'après une sauvegarde, sous son titre.
fn saved_detail(ui: &mut egui::Ui, lang: Lang, c: &Value) {
    let known = |key: &str| c.get(key).and_then(Value::as_f64);
    match known("reward") {
        Some(r) => {
            ui.label(RichText::new(eur(lang, r)).size(28.0).strong().color(pal().green));
            ui.label(muted(tr(lang, "contracts.reward")));
        }
        None => {
            ui.add(egui::Label::new(muted(tr(lang, "source.reward_unknown"))).wrap());
        }
    }
    ui.add_space(10.0);
    let liters = |v: f64| format!("{} L", fmt_int(lang, v));
    let crop = Some(s(c, "crop")).filter(|t| !t.is_empty()).map(str::to_string);
    let progress = known("completion").filter(|_| state(c) != State::Available).map(|v| format!("{v:.0}{}", percent(lang)));
    for (key, value) in [
        ("source.contract_crop", crop),
        ("source.contract_expected", known("liters").map(liters)),
        ("source.contract_delivered", known("delivered").map(liters)),
        ("contracts.time_left", known("minutesLeft").map(|m| trf(lang, "contracts.game_time_left", &[("time", &hours(m))]))),
        ("contracts.progress", progress),
    ] {
        if let Some(value) = value {
            layout::kv(ui, tr(lang, key), value, pal().text);
        }
    }
    ui.add_space(8.0);
    ui.add(egui::Label::new(muted(tr(lang, "source.rental_unknown"))).wrap());
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, st: &mut ContractsState) {
    let saved = snap.save.is_some();
    if snap.save.as_ref().is_some_and(|save| save.no_contracts) {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(muted(tr(lang, "source.no_contracts"))).wrap());
        });
        return;
    }
    super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Contracts]);
    let all: Vec<&Value> = list(snap.data("contracts")).iter().collect();
    let open: Vec<&Value> = all.iter().copied().filter(|c| state(c) == State::Available).collect();
    let mine: Vec<&Value> = all.iter().copied().filter(|c| state(c) == State::InProgress).collect();
    let open_total: f64 = open.iter().map(|c| f(c, "reward")).sum();
    let best = open.iter().copied().max_by(|a, b2| net(a).partial_cmp(&net(b2)).unwrap_or(std::cmp::Ordering::Equal));
    let soon = open.iter().filter(|c| f(c, "minutesLeft") > 0.0 && f(c, "minutesLeft") < 720.0).count();
    let unpaid = open.iter().filter(|c| c.get("reward").is_none()).count();
    if saved && matches!(st.sort, Col::Rental | Col::Net) {
        // le net, tri d'origine, est inconnu : le plus pressé d'abord
        (st.sort, st.asc) = (Col::Left, true);
    }

    layout::kpis(ui, 4, |i, ui| match i {
        0 if saved => kpi_fit(ui, tr(lang, "contracts.available"), &open.len().to_string(), tr(lang, "source.at_save"), pal().muted, pal().text),
        1 if saved => {
            let sum = if mine.iter().all(|c| c.get("reward").is_some()) { eur(lang, mine.iter().map(|c| f(c, "reward")).sum()) } else { "—".into() };
            kpi_fit(ui, tr(lang, "contracts.in_progress"), &mine.len().to_string(), &if mine.is_empty() { String::new() } else { sum }, pal().accent, pal().text)
        }
        2 if saved => kpi_fit(ui, tr(lang, "source.rewards_unknown"), &format!("{unpaid} / {}", open.len()), tr(lang, "source.rewards_unknown_sub"), pal().muted, pal().text),
        0 => kpi(ui, tr(lang, "contracts.available"), &open.len().to_string(), &trf(lang, "contracts.total_value", &[("amount", &fmt_int(lang, open_total))]), pal().muted, pal().text),
        1 => kpi(ui, tr(lang, "contracts.in_progress"), &mine.len().to_string(), &format!("{} €", fmt_int(lang, mine.iter().map(|c| f(c, "reward")).sum())), pal().accent, pal().text),
        2 => kpi(
            ui,
            tr(lang, "contracts.best_net"),
            &best.map(|c| format!("{}{} €", if net(c) >= 0.0 { "+" } else { "" }, fmt_int(lang, net(c)))).unwrap_or("—".into()),
            &best.map(|c| name(lang, c, false)).unwrap_or_default(),
            pal().green,
            pal().text,
        ),
        _ => kpi(ui, tr(lang, "contracts.expiring_soon"), &soon.to_string(), tr(lang, "contracts.expiring_soon_sub"), if soon > 0 { pal().orange } else { pal().muted }, if soon > 0 { pal().orange } else { pal().text }),
    });
    ui.add_space(16.0);

    // --- en cours ---
    if !mine.is_empty() {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr(lang, "contracts.in_progress")).strong());
            ui.add_space(4.0);
            for c in &mine {
                layout::lead(ui, None, RichText::new(name(lang, c, saved)).size(13.0).strong(), |ui| {
                    ui.label(RichText::new(reward_text(lang, c, saved)).color(pal().accent).strong());
                    ui.label(muted(format!("{:.0}{pc} · {}", f(c, "completion"), left_text(c, saved), pc = percent(lang))));
                });
                bar(ui, (f(c, "completion") / 100.0) as f32, pal().accent, ui.available_width());
                ui.add_space(6.0);
            }
        });
        ui.add_space(16.0);
    }

    // --- filtres (types présents) ---
    let mut types: Vec<String> = all.iter().map(|c| s(c, "title").to_string()).collect();
    types.sort();
    types.dedup();

    layout::master_detail(ui, |i, ui, stacked| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if chip(ui, st.filter.is_none(), &trf(lang, "contracts.all_count", &[("n", &all.len())])).clicked() {
                        st.filter = None;
                        st.page = 0;
                    }
                    for ty in &types {
                        let n = all.iter().filter(|c| s(c, "title") == ty).count();
                        if chip(ui, st.filter.as_deref() == Some(ty.as_str()), &format!("{ty} {n}")).clicked() {
                            st.filter = Some(ty.clone());
                            st.page = 0;
                        }
                    }
                });
                ui.add_space(8.0);

                let mut rows: Vec<&Value> = all.iter().copied().filter(|c| st.filter.as_deref().map(|f| s(c, "title") == f).unwrap_or(true)).collect();
                rows.sort_by(|a, b2| {
                    let (ka, kb) = (sort_key(a, st.sort), sort_key(b2, st.sort));
                    let o = ka.0.cmp(&kb.0).then(ka.1.partial_cmp(&kb.1).unwrap_or(std::cmp::Ordering::Equal));
                    if st.asc { o } else { o.reverse() }
                });
                let heads: [(Option<Col>, &str); 7] = [
                    (Some(Col::Type), tr(lang, "contracts.col_type")),
                    (Some(Col::Field), tr(lang, "contracts.col_field")),
                    (Some(Col::Reward), tr(lang, "contracts.reward")),
                    (Some(Col::Rental), tr(lang, "contracts.col_rental")),
                    (Some(Col::Net), tr(lang, "contracts.col_net")),
                    (Some(Col::Left), tr(lang, "contracts.col_left")),
                    (None, tr(lang, "contracts.col_state")),
                ];
                // ni location ni net d'après une sauvegarde ; `used[k]` : la colonne de `heads` à la place k
                let used: Vec<usize> = (0..heads.len()).filter(|i| !saved || !matches!(heads[*i].0, Some(Col::Rental | Col::Net))).collect();
                let cols = {
                    let widest = |text: &dyn Fn(&Value) -> String| layout::widest(ui, all.iter().map(|c| text(c)));
                    let spec = [
                        column(ui, heads[0].1, 2.2, 0, 110.0),
                        column(ui, heads[1].1, 0.9, 0, 0.0),
                        column(ui, heads[2].1, 1.3, 3, widest(&|c| reward_text(lang, c, saved))),
                        column(ui, heads[3].1, 1.3, 4, widest(&|c| rent_text(lang, c))),
                        column(ui, heads[4].1, 1.3, 0, widest(&|c| net_text(lang, c))),
                        column(ui, heads[5].1, 1.0, 1, widest(&|c| left_text(c, saved))),
                        column(ui, heads[6].1, 1.4, 2, layout::widest_tag(ui, all.iter().map(|c| state_name(lang, state(c))))),
                    ];
                    layout::columns(ui, &used.iter().map(|i| spec[*i]).collect::<Vec<_>>())
                };
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let mut clicked = layout::hidden_sorts(ui, lang, &cols, &used.iter().map(|i| (heads[*i].1, heads[*i].0.map(sorted))).collect::<Vec<_>>());
                // nombre de lignes adapté à la hauteur de la fenêtre ; la pagination n'apparaît que si tout ne tient pas
                let fit = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, 100.0, stacked);
                let per_page = if rows.len() <= fit { rows.len().max(1) } else { fit };
                let pages = rows.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);
                table_header(ui, &cols.widths, |k, ui| {
                    let (col, name) = heads[used[cols.show[k]]];
                    let Some(col) = col else {
                        ui.label(RichText::new(name).size(11.0).color(pal().faint).strong());
                        return;
                    };
                    if sort_header(ui, name, sorted(col)) {
                        clicked = Some(cols.show[k]);
                    }
                });
                if let Some(col) = clicked.and_then(|i| heads[used[i]].0) {
                    st.asc = if st.sort == col { !st.asc } else { matches!(col, Col::Type | Col::Field | Col::Rental | Col::Left) };
                    st.sort = col;
                }
                for c in rows.iter().skip(st.page * per_page).take(per_page) {
                    let id = s(c, "id").to_string();
                    let sel = st.selected.as_deref() == Some(id.as_str());
                    let urgent = f(c, "minutesLeft") < 720.0 && !(saved && c.get("minutesLeft").is_none());
                    let resp = table_row(ui, &cols.widths, ROW_H, sel, |k, ui| match used[cols.show[k]] {
                        0 => cell_text(ui, RichText::new(s(c, "title")).size(12.5).strong()),
                        1 => cell_text(ui, RichText::new(field_text(c, saved)).size(12.0)),
                        2 => cell_text(ui, RichText::new(reward_text(lang, c, saved)).size(12.0)),
                        3 => cell_text(ui, RichText::new(rent_text(lang, c)).size(12.0).color(if f(c, "vehicleCosts") > 0.0 { pal().red } else { pal().muted })),
                        4 => cell_text(ui, RichText::new(net_text(lang, c)).size(12.0).strong().color(if net(c) >= 0.0 { pal().green } else { pal().red })),
                        5 => cell_text(ui, RichText::new(left_text(c, saved)).size(12.0).color(if urgent { pal().orange } else { pal().text })),
                        _ => state_tag(ui, lang, state(c)),
                    });
                    if resp.clicked() {
                        st.selected = Some(id);
                        layout::reveal_detail(ui.ctx());
                    }
                }
                if !stacked {
                    pin_footer(ui, 36.0);
                }
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 {
                        trf(lang, "contracts.page_range", &[("from", &(st.page * per_page + 1)), ("to", &((st.page + 1) * per_page).min(rows.len())), ("total", &rows.len())])
                    } else {
                        trf(lang, "contracts.count", &[("n", &rows.len())])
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
            // --- détail ---
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let sel = st.selected.as_deref().and_then(|id| all.iter().copied().find(|c| s(c, "id") == id)).or(if saved { all.first().copied() } else { best });
                let Some(c) = sel else {
                    ui.label(muted(tr(lang, "contracts.empty")));
                    return;
                };
                layout::lead(ui, None, RichText::new(name(lang, c, saved)).strong(), |ui| state_tag(ui, lang, state(c)));
                ui.add_space(6.0);
                if saved {
                    saved_detail(ui, lang, c);
                    return;
                }
                let n = net(c);
                ui.label(RichText::new(format!("{}{} €", if n >= 0.0 { "+" } else { "" }, fmt_int(lang, n))).size(28.0).strong().color(if n >= 0.0 { pal().green } else { pal().red }));
                ui.label(muted(tr(lang, "contracts.net_rented")));
                ui.label(muted(trf(lang, "contracts.own_machines", &[("amount", &fmt_int(lang, f(c, "reward")))])));
                ui.add_space(10.0);
                for (k, v, col) in [
                    (tr(lang, "contracts.reward"), format!("{} €", fmt_int(lang, f(c, "reward"))), pal().accent),
                    (tr(lang, "contracts.equipment_rental"), format!("−{} €", fmt_int(lang, f(c, "vehicleCosts"))), pal().red),
                    (tr(lang, "contracts.time_left"), trf(lang, "contracts.game_time_left", &[("time", &hours(f(c, "minutesLeft")))]), pal().text),
                    (tr(lang, "contracts.progress"), format!("{:.0}{pc}", f(c, "completion"), pc = percent(lang)), pal().text),
                ] {
                    layout::kv(ui, k, v, col);
                }
                ui.add_space(8.0);
                ui.label(muted(tr(lang, "contracts.alert_note")));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn net_and_state() {
        let c = json!({"reward": 7873.0, "vehicleCosts": 780.0, "mine": false, "finished": false, "inProgress": false});
        assert_eq!(net(&c), 7093.0);
        assert!(state(&c) == State::Available);
        assert!(state(&json!({"mine": true})) == State::InProgress);
        assert!(state(&json!({"finished": true, "mine": true})) == State::Done);
    }

    /// D'après une sauvegarde, un gain, une échéance ou un champ inconnus se disent « — », jamais 0.
    #[test]
    fn unknown_values_are_dashes() {
        let bare = json!({"title": "Bois mort"});
        assert_eq!((reward_text(Lang::Fr, &bare, true), left_text(&bare, true), field_text(&bare, true), name(Lang::Fr, &bare, true)), ("—".into(), "—".into(), "—".into(), "Bois mort".into()));
        let full = json!({"title": "Labourage", "reward": 1200.0, "minutesLeft": 61.0, "field": 12});
        assert_eq!((reward_text(Lang::Fr, &full, true).replace('\u{a0}', " "), left_text(&full, true), name(Lang::Fr, &full, true)), ("1 200 €".into(), "2 h".into(), "Labourage · champ 12".into()));
    }

    #[test]
    fn real_contracts_if_available() {
        let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        let g = snap.read().unwrap();
        let all = list(g.data("contracts"));
        assert!(!all.is_empty());
        let best = all.iter().filter(|c| state(c) == State::Available).map(net).fold(f64::MIN, f64::max);
        println!("{} contrats, meilleur net {best}", all.len());
    }
}
