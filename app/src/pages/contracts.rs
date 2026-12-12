//! Écran « Contrats » : ce qui rapporte vraiment (gain moins location du matériel), tri par colonne, filtre par type, détail.
use crate::data::*;
use crate::i18n::fmt_int;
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
    let fr = lang == Lang::Fr;
    match st {
        State::Available => tag(ui, if fr { "Disponible" } else { "Available" }, GREEN),
        State::InProgress => tag(ui, if fr { "En cours" } else { "In progress" }, ACCENT),
        State::Done => tag(ui, if fr { "Terminé" } else { "Done" }, MUTED),
    }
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
    let fr = lang == Lang::Fr;

    split(ui, &[1.0, 1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => kpi(ui, if fr { "Contrats disponibles" } else { "Available contracts" }, &open.len().to_string(), &format!("{} {} €", if fr { "valeur totale" } else { "total value" }, fmt_int(lang, open_total)), MUTED, TEXT),
        1 => kpi(ui, if fr { "En cours" } else { "In progress" }, &mine.len().to_string(), &format!("{} €", fmt_int(lang, mine.iter().map(|c| f(c, "reward")).sum())), ACCENT, TEXT),
        2 => kpi(
            ui,
            if fr { "Meilleur net" } else { "Best net" },
            &best.map(|c| format!("{}{} €", if net(c) >= 0.0 { "+" } else { "" }, fmt_int(lang, net(c)))).unwrap_or("—".into()),
            &best.map(|c| format!("{} · {} {}", s(c, "title"), if fr { "champ" } else { "field" }, f(c, "field") as i64)).unwrap_or_default(),
            GREEN,
            TEXT,
        ),
        _ => kpi(ui, if fr { "Expirent bientôt" } else { "Expiring soon" }, &soon.to_string(), if fr { "dans moins de 12 h de jeu" } else { "in under 12 game hours" }, if soon > 0 { ORANGE } else { MUTED }, if soon > 0 { ORANGE } else { TEXT }),
    });
    ui.add_space(16.0);

    // --- en cours ---
    if !mine.is_empty() {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(if fr { "En cours" } else { "In progress" }).strong());
            ui.add_space(4.0);
            for c in &mine {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} · {} {}", s(c, "title"), if fr { "champ" } else { "field" }, f(c, "field") as i64)).size(13.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} €", fmt_int(lang, f(c, "reward")))).color(ACCENT).strong());
                        ui.label(muted(format!("{:.0} % · {}", f(c, "completion"), hours(f(c, "minutesLeft")))));
                    });
                });
                bar(ui, (f(c, "completion") / 100.0) as f32, ACCENT, ui.available_width());
                ui.add_space(6.0);
            }
        });
        ui.add_space(16.0);
    }

    // --- filtres (types présents) ---
    let mut types: Vec<String> = all.iter().map(|c| s(c, "title").to_string()).collect();
    types.sort();
    types.dedup();

    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if ui.selectable_label(st.filter.is_none(), format!("{} {}", if fr { "Tous" } else { "All" }, all.len())).clicked() {
                        st.filter = None;
                        st.page = 0;
                    }
                    for ty in &types {
                        let n = all.iter().filter(|c| s(c, "title") == ty).count();
                        if ui.selectable_label(st.filter.as_deref() == Some(ty.as_str()), format!("{ty} {n}")).clicked() {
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
                // nombre de lignes adapté à la hauteur de la fenêtre ; la pagination n'apparaît que si tout ne tient pas
                let fit = rows_that_fit(ui, ROW_H + ui.spacing().item_spacing.y, 100.0);
                let per_page = if rows.len() <= fit { rows.len().max(1) } else { fit };
                let pages = rows.len().div_ceil(per_page).max(1);
                st.page = st.page.min(pages - 1);

                let widths = col_widths(ui.available_width(), &[2.2, 0.9, 1.3, 1.3, 1.3, 1.0, 1.4]);
                let heads: [(Col, &str); 6] = [
                    (Col::Type, "Type"),
                    (Col::Field, if fr { "Champ" } else { "Field" }),
                    (Col::Reward, if fr { "Gain" } else { "Reward" }),
                    (Col::Rental, if fr { "Location" } else { "Rental" }),
                    (Col::Net, "Net"),
                    (Col::Left, if fr { "Reste" } else { "Left" }),
                ];
                table_header(ui, &widths, |i, ui| {
                    if i == 6 {
                        ui.label(RichText::new(if fr { "État" } else { "State" }).size(11.0).color(FAINT).strong());
                        return;
                    }
                    let (col, name) = heads[i];
                    let state = if st.sort == col { Some(st.asc) } else { None };
                    if sort_header(ui, name, state) {
                        if st.sort == col {
                            st.asc = !st.asc;
                        } else {
                            st.sort = col;
                            st.asc = matches!(col, Col::Type | Col::Field | Col::Rental | Col::Left);
                        }
                    }
                });
                for c in rows.iter().skip(st.page * per_page).take(per_page) {
                    let id = s(c, "id").to_string();
                    let sel = st.selected.as_deref() == Some(id.as_str());
                    let resp = table_row(ui, &widths, ROW_H, sel, |i, ui| match i {
                        0 => cell_text(ui, RichText::new(s(c, "title")).size(12.5).strong()),
                        1 => cell_text(ui, RichText::new((f(c, "field") as i64).to_string()).size(12.0)),
                        2 => cell_text(ui, RichText::new(format!("{} €", fmt_int(lang, f(c, "reward")))).size(12.0)),
                        3 => {
                            let rent = f(c, "vehicleCosts");
                            cell_text(ui, RichText::new(if rent > 0.0 { format!("−{} €", fmt_int(lang, rent)) } else { "—".into() }).size(12.0).color(if rent > 0.0 { RED } else { MUTED }));
                        }
                        4 => {
                            let n = net(c);
                            cell_text(ui, RichText::new(format!("{}{} €", if n >= 0.0 { "+" } else { "" }, fmt_int(lang, n))).size(12.0).strong().color(if n >= 0.0 { GREEN } else { RED }));
                        }
                        5 => cell_text(ui, RichText::new(hours(f(c, "minutesLeft"))).size(12.0).color(if f(c, "minutesLeft") < 720.0 { ORANGE } else { TEXT })),
                        _ => state_tag(ui, lang, state(c)),
                    });
                    if resp.clicked() {
                        st.selected = Some(id);
                    }
                }
                pin_footer(ui, 36.0);
                ui.horizontal(|ui| {
                    ui.label(muted(if pages > 1 {
                        format!("{}–{} {} {}", st.page * per_page + 1, ((st.page + 1) * per_page).min(rows.len()), if fr { "sur" } else { "of" }, rows.len())
                    } else {
                        format!("{} {}", rows.len(), if fr { "contrats" } else { "contracts" })
                    }));
                    if pages > 1 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let nxt = egui::Button::new(RichText::new(crate::icons::CHEV_RIGHT).family(crate::icons::family()));
                            if ui.add_enabled(st.page + 1 < pages, nxt).clicked() {
                                st.page += 1;
                            }
                            ui.label(muted(format!("{} / {}", st.page + 1, pages)));
                            let prv = egui::Button::new(RichText::new(crate::icons::CHEV_LEFT).family(crate::icons::family()));
                            if ui.add_enabled(st.page > 0, prv).clicked() {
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
                    ui.label(muted(if fr { "Aucun contrat." } else { "No contract." }));
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} · {} {}", s(c, "title"), if fr { "champ" } else { "field" }, f(c, "field") as i64)).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| state_tag(ui, lang, state(c)));
                });
                ui.add_space(6.0);
                let n = net(c);
                ui.label(RichText::new(format!("{}{} €", if n >= 0.0 { "+" } else { "" }, fmt_int(lang, n))).size(28.0).strong().color(if n >= 0.0 { GREEN } else { RED }));
                ui.label(muted(if fr { "net avec matériel loué" } else { "net with rented equipment" }));
                ui.label(muted(format!("+{} € {}", fmt_int(lang, f(c, "reward")), if fr { "avec mes machines" } else { "with my machines" })));
                ui.add_space(10.0);
                for (k, v, col) in [
                    (if fr { "Gain" } else { "Reward" }, format!("{} €", fmt_int(lang, f(c, "reward"))), ACCENT),
                    (if fr { "Location du matériel" } else { "Equipment rental" }, format!("−{} €", fmt_int(lang, f(c, "vehicleCosts"))), RED),
                    (if fr { "Temps restant" } else { "Time left" }, format!("{} {}", hours(f(c, "minutesLeft")), if fr { "de jeu" } else { "game time" }), TEXT),
                    (if fr { "Avancement" } else { "Progress" }, format!("{:.0} %", f(c, "completion")), TEXT),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(muted(k));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v).size(12.0).strong().color(col)));
                    });
                }
                ui.add_space(8.0);
                ui.label(muted(if fr { "Une alerte te prévient quand un contrat accepté va expirer." } else { "An alert warns you when an accepted contract is about to expire." }));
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
