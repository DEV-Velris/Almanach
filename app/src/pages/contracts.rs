//! Écran « Contrats » : ce qui rapporte vraiment (gain moins location du matériel), tri par colonne, filtre par type, détail.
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

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, st: &mut ContractsState) {
    let all: Vec<&Value> = list(snap.data("contracts")).iter().collect();
    let open: Vec<&Value> = all.iter().copied().filter(|c| state(c) == State::Available).collect();
    let mine: Vec<&Value> = all.iter().copied().filter(|c| state(c) == State::InProgress).collect();
    let open_total: f64 = open.iter().map(|c| f(c, "reward")).sum();
    let best = open.iter().copied().max_by(|a, b2| net(a).partial_cmp(&net(b2)).unwrap_or(std::cmp::Ordering::Equal));
    let soon = open.iter().filter(|c| f(c, "minutesLeft") > 0.0 && f(c, "minutesLeft") < 720.0).count();

    layout::kpis(ui, 4, |i, ui| match i {
        0 => kpi(ui, tr(lang, "contracts.available"), &open.len().to_string(), &trf(lang, "contracts.total_value", &[("amount", &fmt_int(lang, open_total))]), pal().muted, pal().text),
        1 => kpi(ui, tr(lang, "contracts.in_progress"), &mine.len().to_string(), &format!("{} €", fmt_int(lang, mine.iter().map(|c| f(c, "reward")).sum())), pal().accent, pal().text),
        2 => kpi(
            ui,
            tr(lang, "contracts.best_net"),
            &best.map(|c| format!("{}{} €", if net(c) >= 0.0 { "+" } else { "" }, fmt_int(lang, net(c)))).unwrap_or("—".into()),
            &best.map(|c| trf(lang, "contracts.title_field", &[("title", &s(c, "title")), ("field", &(f(c, "field") as i64))])).unwrap_or_default(),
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
                layout::lead(ui, None, RichText::new(trf(lang, "contracts.title_field", &[("title", &s(c, "title")), ("field", &(f(c, "field") as i64))])).size(13.0).strong(), |ui| {
                    ui.label(RichText::new(format!("{} €", fmt_int(lang, f(c, "reward")))).color(pal().accent).strong());
                    ui.label(muted(format!("{:.0}{pc} · {}", f(c, "completion"), hours(f(c, "minutesLeft")), pc = percent(lang))));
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
                let cols = {
                    let widest = |text: &dyn Fn(&Value) -> String| layout::widest(ui, all.iter().map(|c| text(c)));
                    layout::columns(ui, &[
                        column(ui, heads[0].1, 2.2, 0, 110.0),
                        column(ui, heads[1].1, 0.9, 0, 0.0),
                        column(ui, heads[2].1, 1.3, 3, widest(&|c| eur(lang, f(c, "reward")))),
                        column(ui, heads[3].1, 1.3, 4, widest(&|c| rent_text(lang, c))),
                        column(ui, heads[4].1, 1.3, 0, widest(&|c| net_text(lang, c))),
                        column(ui, heads[5].1, 1.0, 1, widest(&|c| hours(f(c, "minutesLeft")))),
                        column(ui, heads[6].1, 1.4, 2, layout::widest_tag(ui, all.iter().map(|c| state_name(lang, state(c))))),
                    ])
                };
                let sorted = |col: Col| if st.sort == col { Some(st.asc) } else { None };
                let mut clicked = layout::hidden_sorts(ui, lang, &cols, &heads.map(|(col, name)| (name, col.map(sorted))));
                // nombre de lignes adapté à la hauteur de la fenêtre ; la pagination n'apparaît que si tout ne tient pas
                let fit = layout::page_rows(ui, ROW_H + ui.spacing().item_spacing.y, 100.0, stacked);
                let per_page = if rows.len() <= fit { rows.len().max(1) } else { fit };
                let pages = rows.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);
                table_header(ui, &cols.widths, |k, ui| {
                    let (col, name) = heads[cols.show[k]];
                    let Some(col) = col else {
                        ui.label(RichText::new(name).size(11.0).color(pal().faint).strong());
                        return;
                    };
                    if sort_header(ui, name, sorted(col)) {
                        clicked = Some(cols.show[k]);
                    }
                });
                if let Some(col) = clicked.and_then(|i| heads[i].0) {
                    st.asc = if st.sort == col { !st.asc } else { matches!(col, Col::Type | Col::Field | Col::Rental | Col::Left) };
                    st.sort = col;
                }
                for c in rows.iter().skip(st.page * per_page).take(per_page) {
                    let id = s(c, "id").to_string();
                    let sel = st.selected.as_deref() == Some(id.as_str());
                    let resp = table_row(ui, &cols.widths, ROW_H, sel, |k, ui| match cols.show[k] {
                        0 => cell_text(ui, RichText::new(s(c, "title")).size(12.5).strong()),
                        1 => cell_text(ui, RichText::new((f(c, "field") as i64).to_string()).size(12.0)),
                        2 => cell_text(ui, RichText::new(eur(lang, f(c, "reward"))).size(12.0)),
                        3 => cell_text(ui, RichText::new(rent_text(lang, c)).size(12.0).color(if f(c, "vehicleCosts") > 0.0 { pal().red } else { pal().muted })),
                        4 => cell_text(ui, RichText::new(net_text(lang, c)).size(12.0).strong().color(if net(c) >= 0.0 { pal().green } else { pal().red })),
                        5 => cell_text(ui, RichText::new(hours(f(c, "minutesLeft"))).size(12.0).color(if f(c, "minutesLeft") < 720.0 { pal().orange } else { pal().text })),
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
                let sel = st.selected.as_deref().and_then(|id| all.iter().copied().find(|c| s(c, "id") == id)).or(best);
                let Some(c) = sel else {
                    ui.label(muted(tr(lang, "contracts.empty")));
                    return;
                };
                layout::lead(ui, None, RichText::new(trf(lang, "contracts.title_field", &[("title", &s(c, "title")), ("field", &(f(c, "field") as i64))])).strong(), |ui| state_tag(ui, lang, state(c)));
                ui.add_space(6.0);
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
