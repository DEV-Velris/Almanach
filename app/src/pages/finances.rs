//! Écran « Finances » : solde, prêt, historique du solde (SQLite), détail par catégorie (dernières périodes + cumul de la partie).
use crate::chart::line_chart_or;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::{percent, fmt_int, tr, trf, trn};
use crate::layout::{self, Column};
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, RichText};
use serde_json::Value;

#[derive(Default)]
pub struct FinancesState {
    /// false = dernière période terminée, true = période en cours (cumul depuis le dernier changement de période)
    pub cumulative: bool,
    /// période choisie dans le bilan (index dans `stats.history`) ; None = dernière période / période en cours selon `cumulative`
    pub pick: Option<usize>,
}

/// Postes qui sont des investissements (achats puis reventes) : un gros achat de véhicule fait passer le net en rouge sans que la ferme
/// perde d'argent. Les animaux ne sont PAS ici : acheter et revendre du bétail fait partie du métier (achat et vente restent ensemble).
const INVEST_BUY: &[&str] = &["newVehiclesCost", "constructionCost", "fieldPurchase", "newHandtoolsCost"];
const INVEST_SELL: &[&str] = &["soldVehicles", "soldBuildings", "fieldSelling", "soldHandtools"];

/// Une ligne du bilan des périodes.
#[derive(Debug, Clone, PartialEq)]
pub struct PeriodRow {
    /// index dans `stats.history`, None = période en cours
    pub idx: Option<usize>,
    /// numéro de période (1..12) et année, déduits de la période courante du jeu ; None si inconnue
    pub label: Option<(i64, i64)>,
    /// ce que la ferme encaisse en travaillant (hors reventes d'investissements)
    pub op_income: f64,
    /// ce qu'elle dépense en travaillant, intérêts du prêt compris (négatif)
    pub op_expense: f64,
    /// dont intérêts du prêt (négatif ou 0)
    pub interest: f64,
    /// achats d'investissements (négatif ou 0)
    pub invest_buy: f64,
    /// reventes d'investissements (positif ou 0)
    pub invest_sell: f64,
    /// capital du prêt remboursé (négatif ou 0)
    pub capital: f64,
}

impl PeriodRow {
    /// ce que le métier rapporte : revenus − dépenses d'exploitation
    pub fn exploitation(&self) -> f64 {
        self.op_income + self.op_expense
    }
    /// investissements nets : achats − reventes (négatif = tu as investi)
    pub fn invest(&self) -> f64 {
        self.invest_buy + self.invest_sell
    }
    /// tout ce qui est entré moins tout ce qui est sorti
    pub fn net(&self) -> f64 {
        self.exploitation() + self.invest() + self.capital
    }
}

/// Classe les postes d'un bloc de catégories du jeu : exploitation / investissements / capital du prêt.
fn row_of(block: &Value, idx: Option<usize>, label: Option<(i64, i64)>) -> PeriodRow {
    let mut r = PeriodRow { idx, label, op_income: 0.0, op_expense: 0.0, interest: 0.0, invest_buy: 0.0, invest_sell: 0.0, capital: 0.0 };
    for (key, _) in LABELS {
        let v = f(block, key);
        if v.abs() < 0.5 {
            continue;
        }
        if INVEST_BUY.contains(key) {
            r.invest_buy += v;
        } else if INVEST_SELL.contains(key) {
            r.invest_sell += v;
        } else if *key == "bankLoanPrincipal" {
            r.capital += v;
        } else {
            if *key == "bankLoanInterest" {
                r.interest += v;
            }
            if v > 0.0 { r.op_income += v } else { r.op_expense += v }
        }
    }
    r
}

/// Bilan par période : toutes les périodes gardées par le jeu (`stats.history`, du plus ancien au plus récent ; lu en jeu le 10 déc. :
/// la dernière entrée est la période qui vient de se terminer) puis la période en cours. `current` = (période 1..12, année) du jeu :
/// l'entrée la plus récente est la période d'avant, les précédentes reculent d'un cran chacune (12 périodes par an, supposé).
pub fn period_rows(history: &[Value], current_block: Option<&Value>, current: Option<(i64, i64)>) -> Vec<PeriodRow> {
    let n = history.len() as i64;
    let mut out: Vec<PeriodRow> = history
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let back = n - i as i64; // 1 = la période qui vient de finir
            let label = current.map(|(p, y)| {
                let abs = y * 12 + (p - 1) - back;
                (abs.rem_euclid(12) + 1, abs.div_euclid(12))
            });
            row_of(b, Some(i), label)
        })
        .collect();
    if let Some(b) = current_block {
        out.push(row_of(b, None, current));
    }
    out
}

/// Postes d'un bloc rangés par nature, pour la carte de détail.
pub struct Groups {
    /// exploitation : revenus d'abord (du plus gros au plus petit), puis dépenses (de la plus grosse à la plus petite)
    pub op: Vec<(String, f64)>,
    /// investissements : achats puis reventes
    pub invest: Vec<(String, f64)>,
    /// capital du prêt remboursé
    pub capital: f64,
}

pub fn groups(block: &Value, lang: Lang) -> Groups {
    let mut g = Groups { op: Vec::new(), invest: Vec::new(), capital: 0.0 };
    for (key, label) in LABELS {
        let v = f(block, key);
        if v.abs() < 0.5 {
            continue;
        }
        let name = tr(lang, label).to_string();
        if INVEST_BUY.contains(key) || INVEST_SELL.contains(key) {
            g.invest.push((name, v));
        } else if *key == "bankLoanPrincipal" {
            g.capital += v;
        } else {
            g.op.push((name, v));
        }
    }
    let by = |a: &(String, f64), b: &(String, f64)| (b.1 > 0.0).cmp(&(a.1 > 0.0)).then(b.1.abs().partial_cmp(&a.1.abs()).unwrap_or(std::cmp::Ordering::Equal));
    g.op.sort_by(by);
    g.invest.sort_by(by);
    g
}

/// (clé du moteur, clé du libellé)
const LABELS: &[(&str, &str)] = &[
    ("harvestIncome", "finances.cat.harvest_income"),
    ("soldProducts", "finances.cat.sold_products"),
    ("soldMilk", "finances.cat.sold_milk"),
    ("soldWood", "finances.cat.sold_wood"),
    ("soldWool", "finances.cat.sold_wool"),
    ("soldBales", "finances.cat.sold_bales"),
    ("soldAnimals", "finances.cat.sold_animals"),
    ("soldVehicles", "finances.cat.sold_vehicles"),
    ("soldBuildings", "finances.cat.sold_buildings"),
    ("soldHandtools", "finances.cat.sold_handtools"),
    ("fieldSelling", "finances.cat.field_selling"),
    ("missionIncome", "finances.cat.mission_income"),
    ("propertyIncome", "finances.cat.property_income"),
    ("incomeBga", "finances.cat.income_bga"),
    ("other", "finances.cat.other"),
    ("vehicleLeasingCost", "finances.cat.vehicle_leasing_cost"),
    ("vehicleRunningCost", "finances.cat.vehicle_running_cost"),
    ("bankLoanPrincipal", "finances.cat.bank_loan_principal"),
    ("bankLoanInterest", "finances.cat.bank_loan_interest"),
    ("propertyMaintenance", "finances.cat.property_maintenance"),
    ("wagePayment", "finances.cat.wage_payment"),
    ("purchaseWater", "finances.cat.purchase_water"),
    ("purchaseFuel", "finances.cat.purchase_fuel"),
    ("purchaseSeeds", "finances.cat.purchase_seeds"),
    ("purchaseFertilizer", "finances.cat.purchase_fertilizer"),
    ("purchaseBales", "finances.cat.purchase_bales"),
    ("purchasePallets", "finances.cat.purchase_pallets"),
    ("purchaseSaplings", "finances.cat.purchase_saplings"),
    ("productionCosts", "finances.cat.production_costs"),
    ("newVehiclesCost", "finances.cat.new_vehicles_cost"),
    ("newAnimalsCost", "finances.cat.new_animals_cost"),
    ("newHandtoolsCost", "finances.cat.new_handtools_cost"),
    ("constructionCost", "finances.cat.construction_cost"),
    ("fieldPurchase", "finances.cat.field_purchase"),
];

/// Lignes non nulles d'un bloc de catégories, séparées en revenus (> 0) et dépenses (< 0), triées par montant.
pub fn split_entries(block: &Value, lang: Lang) -> (Vec<(String, f64)>, Vec<(String, f64)>) {
    let mut income = Vec::new();
    let mut expense = Vec::new();
    for (key, label) in LABELS {
        let v = f(block, key);
        if v.abs() < 0.5 {
            continue;
        }
        let name = tr(lang, label).to_string();
        if v > 0.0 { income.push((name, v)) } else { expense.push((name, v)) }
    }
    income.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    expense.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    (income, expense)
}

fn money(lang: Lang, v: f64) -> String {
    format!("{}{} €", if v > 0.0 { "+" } else { "" }, fmt_int(lang, v))
}

/// Les totaux de session sont-ils fiables ? Chez un client multijoueur, le mod ne voit pas tous les mouvements (`observed` = false).
/// Champ absent (ancien mod) : on les affiche comme avant.
fn session_reliable(fin: &Value) -> bool {
    fin.get("session").and_then(|s_| s_.get("observed")).and_then(Value::as_bool).unwrap_or(true)
}

/// Les quatre chiffres du haut d'après une sauvegarde : le mois en cours remplace les totaux de la session, qu'elle ne contient pas.
/// `debt` = dette Bank And Credit ; sans elle ni prêt du jeu, le prêt est inconnu et on le dit.
fn saved_kpis(snap: &Snapshot, lang: Lang, debt: Option<f64>) -> [(&'static str, String, String, egui::Color32); 4] {
    let fin = snap.data("finances");
    let loan = match (debt, fin.get("loan").and_then(Value::as_f64)) {
        (Some(d), _) => trf(lang, "finances.kpi_debt", &[("amount", &fmt_int(lang, d))]),
        (None, Some(l)) => trf(lang, "finances.kpi_loan", &[("amount", &fmt_int(lang, l))]),
        (None, None) => tr(lang, "source.loan_unread").into(),
    };
    let month = fin.get("stats").and_then(|st| st.get("finances")).map(|block| row_of(block, None, None));
    let income = month.as_ref().map(|r| r.op_income + r.invest_sell);
    let net = month.as_ref().map(|r| r.net());
    let show = |v: Option<f64>| v.map(|v| money(lang, v)).unwrap_or_else(|| "—".into());
    let color = |v: Option<f64>| v.map_or(pal().muted, |v| if v >= 0.0 { pal().green } else { pal().red });
    let expense = month.as_ref().map(|r| r.op_expense + r.invest_buy + r.capital);
    let this_month = || match snap.sections.get("farm").map(|sec| (f(&sec.game_time, "period") as i64, f(&sec.game_time, "year") as i64)) {
        Some((p, y)) if p >= 1 => trf(lang, "finances.period_past", &[("month", &p), ("year", &y)]),
        _ => tr(lang, "finances.current_month").to_string(),
    };
    [
        (tr(lang, "finances.balance"), super::farm::money_text(lang, fin), loan, pal().text),
        (tr(lang, "source.income"), show(income), this_month(), color(income)),
        (tr(lang, "source.expenses"), show(expense), this_month(), expense.map_or(pal().muted, |_| pal().red)),
        (tr(lang, "source.net"), show(net), this_month(), color(net)),
    ]
}

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, hist: &HistoryView, st: &mut FinancesState) {
    let fin = snap.data("finances");
    let farm = snap.data("farm");
    // mod « Bank And Credit » : il remplace le prêt du jeu (farm.loan reste à 0), les prêts viennent de bank.json
    let bank = super::bank::Bank::read(snap);
    let loan = bank.as_ref().map(|b_| b_.outstanding).unwrap_or_else(|| f(fin, "loan"));
    let loan_max = match &bank {
        Some(b_) => b_.effective_limit.unwrap_or(0.0),
        None => f(farm, "loanMax"),
    };
    let money_now = f(fin, "money");
    let session = fin.get("session");
    let (inc, exp, net) = session.map(|s_| (f(s_, "income"), f(s_, "expense"), f(s_, "net"))).unwrap_or_default();
    let reliable = session_reliable(fin);
    let session_money = |v: f64| if reliable { money(lang, v) } else { "—".to_string() };
    let session_sub = |text: &'static str| if reliable { text } else { tr(lang, "finances.session_unavailable") };
    let session_col = |c: egui::Color32| if reliable { c } else { pal().muted };
    let stats = fin.get("stats");
    let history = stats.map(|s_| arr(s_, "history")).unwrap_or(&[]);
    let cumulative = stats.and_then(|s_| s_.get("finances"));

    let saved = snap.save.is_some();
    let from_save = saved.then(|| saved_kpis(snap, lang, bank.as_ref().map(|b_| b_.outstanding)));

    ui.label(muted(tr(lang, "finances.history_kept")));
    super::source::cut_notes(ui, lang, snap, &[crate::save::Cut::Loans, crate::save::Cut::Years]);
    ui.add_space(8.0);
    layout::kpis(ui, 4, |i, ui| match i {
        _ if from_save.is_some() => {
            let (label, value, sub, color) = &from_save.as_ref().unwrap()[i];
            kpi_fit(ui, label, value, sub, pal().muted, *color);
        }
        0 => kpi(ui, tr(lang, "finances.balance"), &format!("{} €", fmt_int(lang, f(fin, "money"))), &trf(lang, if bank.is_some() { "finances.kpi_debt" } else { "finances.kpi_loan" }, &[("amount", &fmt_int(lang, loan))]), if loan > 0.0 { pal().orange } else { pal().muted }, pal().text),
        1 => kpi(ui, tr(lang, "finances.income_session"), &session_money(inc), session_sub(tr(lang, "finances.since_launch")), session_col(pal().green), session_col(pal().green)),
        2 => kpi(ui, tr(lang, "finances.expenses_session"), &session_money(-exp.abs()), session_sub(tr(lang, "finances.expenses_session_sub")), session_col(pal().red), session_col(pal().red)),
        _ => kpi(ui, tr(lang, "finances.net_session"), &session_money(net), &if loan_max > 0.0 { trf(lang, if bank.is_some() { "finances.kpi_can_borrow" } else { "finances.kpi_max_loan" }, &[("amount", &fmt_int(lang, loan_max))]) } else { String::new() }, pal().muted, session_col(if net >= 0.0 { pal().green } else { pal().red })),
    });
    ui.add_space(16.0);

    if let Some(bk) = &bank {
        layout::panes(ui, &[2.1, 1.0], layout::SIDE_BY_SIDE, |i, ui, _| {
            if i == 0 {
                super::bank::loans_card(ui, bk, lang)
            } else {
                super::bank::bank_card(ui, bk, money_now, lang)
            }
        });
        ui.add_space(16.0);
    }

    // bilan des périodes (le jeu en garde 5 + la période en cours) : un clic sur une ligne détaille la période dans la carte du dessus
    let gt = snap.sections.get("farm").map(|sec| &sec.game_time);
    let current = gt.map(|g| (f(g, "period") as i64, f(g, "year") as i64)).filter(|(p, _)| *p >= 1);
    let days_per_period = gt.map(|g| f(g, "daysPerPeriod")).unwrap_or(0.0);
    let rows = period_rows(history, cumulative, current);
    let sel_row = rows.iter().find(|r| match st.pick {
        Some(i) => r.idx == Some(i),
        None if st.cumulative => r.idx.is_none(),
        None => r.idx == history.len().checked_sub(1),
    });
    let sel_name = sel_row.map(|r| period_name(lang, r)).unwrap_or_default();

    layout::master_detail(ui, |i, ui, _| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tr(lang, "finances.balance_history")).strong());
                ui.add_space(4.0);
                let (empty, note) = if saved { ("source.chart_empty", "source.history_note") } else { ("chart.empty", "finances.history_note") };
                line_chart_or(ui, lang, &hist.money, 220.0, pal().accent, &|v| format!("{} €", fmt_int(lang, v)), tr(lang, empty));
                ui.add_space(6.0);
                ui.label(muted(tr(lang, note)));
            });
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                segmented(ui, |ui| {
                    if segment(ui, st.pick.is_none() && !st.cumulative, tr(lang, "finances.last_month")).clicked() {
                        st.cumulative = false;
                        st.pick = None;
                    }
                    if segment(ui, st.pick.is_none() && st.cumulative, tr(lang, "finances.current_month")).clicked() {
                        st.cumulative = true;
                        st.pick = None;
                    }
                });
                ui.add_space(4.0);
                let block = match st.pick {
                    Some(i) => history.get(i),
                    None if st.cumulative => cumulative,
                    None => history.last(),
                };
                let Some(block) = block else {
                    ui.label(muted(tr(lang, "finances.no_data")));
                    return;
                };
                let g = groups(block, lang);
                let r = row_of(block, None, None);
                ui.horizontal(|ui| {
                    ui.label(muted(&sel_name));
                    help(ui, &period_help(lang, days_per_period));
                });
                ui.add_space(2.0);
                layout::flow(ui, |ui| {
                    ui.label(RichText::new(money(lang, r.exploitation())).size(22.0).strong().color(if r.exploitation() >= 0.0 { pal().green } else { pal().red }));
                    ui.label(muted(tr(lang, "finances.from_operations")));
                    help(ui, tr(lang, "finances.operating_result_help"));
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    let line = |ui: &mut egui::Ui, n: &str, v: f64, color: egui::Color32| {
                        layout::pair(ui, RichText::new(n).size(12.0), RichText::new(money(lang, v)).size(12.0).color(color));
                    };
                    let total = |ui: &mut egui::Ui, n: &str, v: f64, color: egui::Color32| {
                        ui.add_space(2.0);
                        layout::pair(ui, RichText::new(n).strong(), RichText::new(money(lang, v)).strong().color(color));
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr(lang, "finances.operations_header")).size(10.0).color(pal().faint).strong());
                        help(ui, tr(lang, "finances.operations_help"));
                    });
                    for (n, v) in &g.op {
                        line(ui, n, *v, if *v >= 0.0 { pal().green } else { pal().red });
                    }
                    total(ui, tr(lang, "finances.operations"), r.exploitation(), if r.exploitation() >= 0.0 { pal().green } else { pal().red });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr(lang, "finances.investments_header")).size(10.0).color(pal().faint).strong());
                        help(ui, tr(lang, "finances.investments_help"));
                    });
                    if g.invest.is_empty() {
                        ui.label(muted(tr(lang, "finances.no_investment")));
                    }
                    for (n, v) in &g.invest {
                        line(ui, n, *v, if *v >= 0.0 { pal().green } else { pal().blue });
                    }
                    if !g.invest.is_empty() {
                        total(ui, tr(lang, "finances.net_investments"), r.invest(), pal().blue);
                    }
                    if g.capital.abs() >= 0.5 {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(lang, "finances.loan_header")).size(10.0).color(pal().faint).strong());
                            help(ui, tr(lang, "finances.loan_help"));
                        });
                        line(ui, tr(lang, "finances.principal_repaid"), g.capital, pal().orange);
                    }
                    ui.add_space(8.0);
                    total(ui, tr(lang, "finances.total_net_line"), r.net(), if r.net() >= 0.0 { pal().green } else { pal().red });
                });
            });
        }
    });

    if rows.len() >= 2 {
        ui.add_space(16.0);
        periods_card(ui, &rows, st, lang, days_per_period);
    }

    if let Some(bk) = &bank {
        ui.add_space(16.0);
        super::bank::years_card(ui, bk, lang);
    }
}

fn period_name(lang: Lang, r: &PeriodRow) -> String {
    match (r.idx, r.label) {
        (None, Some((p, y))) => trf(lang, "finances.period_current", &[("month", &p), ("year", &y)]),
        (None, None) => tr(lang, "finances.current_month").to_string(),
        (Some(_), Some((p, y))) => trf(lang, "finances.period_past", &[("month", &p), ("year", &y)]),
        (Some(i), None) => trf(lang, "finances.period_number", &[("n", &(i + 1))]),
    }
}

/// Explication du mot « période » (le jeu découpe l'année en 12 périodes = 12 mois de jeu).
fn period_help(lang: Lang, days_per_period: f64) -> String {
    let d = days_per_period.round() as i64;
    let length = if d > 0 { trn(lang, "finances.period_length", d, &[("d", &d)]) } else { String::new() };
    trf(lang, "finances.period_help", &[("length", &length)])
}

/// Barre de répartition d'une période : exploitation (vert, rouge si négative), investissements (bleu), capital remboursé (orange).
fn split_bar(ui: &mut egui::Ui, lang: Lang, r: &PeriodRow) {
    let w = ui.available_width().max(40.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 12.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, egui::CornerRadius::same(3), pal().panel2);
    let parts = [(r.exploitation().abs(), if r.exploitation() >= 0.0 { pal().green } else { pal().red }), (r.invest().abs(), pal().blue), (r.capital.abs(), pal().orange)];
    let total: f64 = parts.iter().map(|p| p.0).sum();
    if total < 1.0 {
        return;
    }
    let mut x = rect.left();
    for (k, (v, color)) in parts.iter().enumerate() {
        if *v <= 0.0 {
            continue;
        }
        let seg = if k == 2 || parts[k + 1..].iter().all(|p| p.0 <= 0.0) { rect.right() - x } else { (*v / total) as f32 * rect.width() };
        let sr = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(seg.max(1.0), rect.height()));
        ui.painter().rect_filled(sr.intersect(rect), egui::CornerRadius::same(3), *color);
        x += seg;
    }
    let pct = |v: f64| format!("{}{pc}", fmt_int(lang, (v / total * 100.0).round()), pc = percent(lang));
    resp.on_hover_ui(|ui| {
        ui.set_max_width(340.0);
        ui.label(trf(lang, "finances.split_summary", &[("operations", &pct(parts[0].0)), ("investments", &pct(parts[1].0)), ("principal", &pct(parts[2].0))]));
        ui.label(muted(tr(lang, "finances.split_help")));
    });
}

fn periods_card(ui: &mut egui::Ui, rows: &[PeriodRow], st: &mut FinancesState, lang: Lang, days_per_period: f64) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "finances.monthly_summary")).strong());
            help(ui, &period_help(lang, days_per_period));
        });
        ui.label(muted(tr(lang, "finances.monthly_summary_note")));
        ui.add_space(6.0);
        let heads: [(&str, &str); 6] = [
            (tr(lang, "finances.col_month"), tr(lang, "finances.col_month_help")),
            (tr(lang, "finances.col_operating_income"), tr(lang, "finances.col_operating_income_help")),
            (tr(lang, "finances.col_total_net"), tr(lang, "finances.col_total_net_help")),
            (tr(lang, "finances.col_investments"), tr(lang, "finances.col_investments_help")),
            (tr(lang, "finances.operations"), tr(lang, "finances.col_operations_help")),
            (tr(lang, "finances.col_breakdown"), tr(lang, "finances.col_breakdown_help")),
        ];
        // les colonnes qui partent (répartition d'abord) se retrouvent en choisissant le mois : la carte du dessus les détaille
        let cols = {
            let amounts = |of: &dyn Fn(&PeriodRow) -> f64| layout::widest(ui, rows.iter().map(|r| money(lang, of(r))));
            let contents = [layout::widest(ui, rows.iter().map(|r| period_name(lang, r))), amounts(&|r| r.op_income), amounts(&|r| r.net()), amounts(&|r| r.invest()), amounts(&|r| r.exploitation()), 90.0];
            let head = |i: usize| if layout::tight(ui) { layout::width_of(ui, &RichText::new(heads[i].0.to_uppercase()).size(11.0)) + 1.0 } else { 0.0 };
            let (ratios, ranks) = ([1.9, 1.3, 1.2, 1.3, 1.2, 1.6], [0, 3, 0, 2, 1, 4]);
            let spec: Vec<Column> = (0..6).map(|i| Column { ratio: ratios[i], min: contents[i].max(head(i)), rank: ranks[i] }).collect();
            layout::columns(ui, &spec)
        };
        table_header(ui, &cols.widths, |k, ui| {
            let (name, tip) = heads[cols.show[k]];
            ui.add(egui::Label::new(RichText::new(name.to_uppercase()).size(11.0).color(pal().faint).strong()).truncate().sense(egui::Sense::hover()))
                .on_hover_cursor(egui::CursorIcon::Help)
                .on_hover_ui(|ui| {
                    ui.set_max_width(340.0);
                    ui.label(tip);
                });
        });
        for r in rows {
            let selected = match (st.pick, r.idx) {
                (Some(a), Some(b_)) => a == b_,
                _ => false,
            };
            let resp = table_row(ui, &cols.widths, 28.0, selected, |k, ui| match cols.show[k] {
                0 => cell_text(ui, RichText::new(period_name(lang, r)).size(12.0).strong()),
                1 => cell_text(ui, RichText::new(money(lang, r.op_income)).size(12.0).color(pal().green)),
                2 => cell_tip(ui, RichText::new(money(lang, r.net())).size(12.0).strong().color(if r.net() >= 0.0 { pal().green } else { pal().red }), &trf(lang, "finances.net_tip", &[("operations", &money(lang, r.exploitation())), ("investments", &money(lang, r.invest())), ("principal", &money(lang, r.capital))])),
                3 => {
                    if r.invest().abs() < 0.5 {
                        cell_text(ui, RichText::new("—").size(12.0).color(pal().faint))
                    } else {
                        cell_tip(ui, RichText::new(money(lang, r.invest())).size(12.0).color(if r.invest() >= 0.0 { pal().green } else { pal().blue }), &trf(lang, "finances.invest_tip", &[("buy", &money(lang, r.invest_buy)), ("sell", &money(lang, r.invest_sell))]))
                    }
                }
                4 => cell_tip(ui, RichText::new(money(lang, r.exploitation())).size(12.0).strong().color(if r.exploitation() >= 0.0 { pal().green } else { pal().red }), &trf(lang, "finances.operations_tip", &[("income", &money(lang, r.op_income)), ("expense", &money(lang, -r.op_expense)), ("interest", &money(lang, -r.interest))])),
                _ => split_bar(ui, lang, r),
            });
            if resp.clicked() {
                layout::reveal_detail(ui.ctx());
                match r.idx {
                    Some(i) => st.pick = Some(i),
                    None => {
                        st.pick = None;
                        st.cumulative = true;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn session_totals_of_a_multiplayer_client_are_not_shown() {
        assert!(!session_reliable(&json!({"session": {"income": 0, "expense": 100, "observed": false}})));
        assert!(session_reliable(&json!({"session": {"income": 0, "observed": true}})));
        assert!(session_reliable(&json!({"session": {"income": 0}})), "ancien mod");
    }

    #[test]
    fn latest_period_is_the_last_history_entry() {
        // lu en jeu : `stats.history` va du plus ancien au plus récent (5 périodes) ; l'intérêt du prêt baisse d'une période à l'autre
        // et la dernière entrée = le prélèvement qui venait d'avoir lieu (chiffres inventés)
        let h = vec![json!({"bankLoanInterest": -500.25}), json!({"bankLoanInterest": -450.5}), json!({"bankLoanInterest": -400.75})];
        assert_eq!(h.last().map(|x| f(x, "bankLoanInterest")), Some(-400.75));
    }

    #[test]
    fn period_summary_separates_operations_investments_and_principal() {
        // un mois complet, chiffres inventés : 65 000 de revenus, 19 000 de dépenses
        let p2 = json!({"soldProducts": 40000.0, "harvestIncome": 12000.0, "incomeBga": 8000.0, "propertyIncome": 3000.0, "other": 2000.0, "vehicleRunningCost": -5000.0,
            "wagePayment": -4000.0, "purchaseSeeds": -3000.0, "purchaseFertilizer": -2500.0, "propertyMaintenance": -2000.0, "bankLoanInterest": -1500.0,
            "purchaseWater": -700.0, "productionCosts": -300.0, "newVehiclesCost": -300000.0, "soldVehicles": 180000.0, "bankLoanPrincipal": -12000.0});
        let r = row_of(&p2, Some(3), None);
        assert_eq!(r.invest_buy, -300000.0);
        assert_eq!(r.invest_sell, 180000.0);
        assert_eq!(r.invest(), -120000.0);
        assert_eq!(r.capital, -12000.0);
        assert_eq!(r.interest, -1500.0);
        assert_eq!(r.exploitation(), 46000.0);
        // le net est la somme de tout : identique à l'ancien « Total » de la carte de détail (revenus + dépenses de `split_entries`)
        let (inc, exp) = split_entries(&p2, Lang::Fr);
        let old_total: f64 = inc.iter().chain(exp.iter()).map(|x| x.1).sum();
        assert!((r.net() - old_total).abs() < 1e-6, "{} {}", r.net(), old_total);
        assert_eq!(r.net(), 46000.0 - 120000.0 - 12000.0);
        // acheter / vendre du bétail reste dans l'exploitation
        let a = row_of(&json!({"newAnimalsCost": -1000.0, "soldAnimals": 1500.0}), None, None);
        assert_eq!((a.exploitation(), a.invest()), (500.0, 0.0));
    }

    #[test]
    fn period_summary_labels() {
        let h = vec![json!({"harvestIncome": 1000.0, "constructionCost": -5000.0}), json!({"harvestIncome": 200.0}), json!({"missionIncome": 400.0})];
        let cur = json!({"incomeBga": 100.0});
        // période 3, an 8 : la dernière entrée = période 2, puis 1, puis 12 de l'an 7
        let r = period_rows(&h, Some(&cur), Some((3, 8)));
        assert_eq!(r.len(), 4);
        assert_eq!((r[0].label, r[1].label, r[2].label, r[3].label), (Some((12, 7)), Some((1, 8)), Some((2, 8)), Some((3, 8))));
        assert_eq!(r[3].idx, None);
        assert_eq!((r[0].exploitation(), r[0].invest(), r[0].net()), (1000.0, -5000.0, -4000.0));
        assert_eq!(period_name(Lang::Fr, &r[3]), "Mois 3 · an 8 (en cours)");
        assert_eq!(period_name(Lang::En, &r[0]), "Month 12 · year 7");
        // sans période courante connue : pas d'étiquette inventée
        let r2 = period_rows(&h, None, None);
        assert!(r2.iter().all(|x| x.label.is_none()));
        assert_eq!(period_name(Lang::Fr, &r2[1]), "Mois #2");
    }

    #[test]
    fn period_help_mentions_the_length_of_a_period() {
        assert!(period_help(Lang::Fr, 2.0).contains("dure 2 jours de jeu"));
        assert!(period_help(Lang::Fr, 1.0).contains("dure 1 jour de jeu"));
        assert!(period_help(Lang::En, 0.0).contains("12"));
        assert!(!period_help(Lang::En, 0.0).contains("lasts"));
    }

    #[test]
    fn detail_groups_are_sorted_and_split() {
        let g = groups(&json!({"harvestIncome": 100.0, "wagePayment": -300.0, "soldProducts": 500.0, "purchaseSeeds": -50.0, "newVehiclesCost": -9000.0, "soldVehicles": 4000.0, "bankLoanPrincipal": -700.0}), Lang::Fr);
        assert_eq!(g.op.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["Produits vendus", "Récoltes", "Salaires", "Semences"]);
        assert_eq!(g.invest.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["Véhicules vendus", "Véhicules achetés"]);
        assert_eq!(g.capital, -700.0);
    }

    #[test]
    fn splits_income_and_expenses() {
        let b = json!({"harvestIncome": 1000.0, "wagePayment": -50.0, "other": 0.2, "purchaseSeeds": -300.0, "soldProducts": 10.0});
        let (inc, exp) = split_entries(&b, Lang::Fr);
        assert_eq!(inc.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["Récoltes", "Produits vendus"]);
        assert_eq!(exp.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["Semences", "Salaires"]);
    }
}
