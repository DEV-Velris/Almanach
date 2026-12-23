//! Écran « Finances » : solde, prêt, historique du solde (SQLite), détail par catégorie (dernières périodes + cumul de la partie).
use crate::chart::line_chart;
use crate::data::*;
use crate::history::HistoryView;
use crate::i18n::fmt_int;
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
    for (key, _, _) in LABELS {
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
    for (key, fr, en) in LABELS {
        let v = f(block, key);
        if v.abs() < 0.5 {
            continue;
        }
        let name = if lang == Lang::Fr { *fr } else { *en }.to_string();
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

/// (clé du moteur, libellé FR, libellé EN)
const LABELS: &[(&str, &str, &str)] = &[
    ("harvestIncome", "Récoltes", "Harvests"),
    ("soldProducts", "Produits vendus", "Products sold"),
    ("soldMilk", "Lait vendu", "Milk sold"),
    ("soldWood", "Bois vendu", "Wood sold"),
    ("soldWool", "Laine vendue", "Wool sold"),
    ("soldBales", "Balles vendues", "Bales sold"),
    ("soldAnimals", "Animaux vendus", "Animals sold"),
    ("soldVehicles", "Véhicules vendus", "Vehicles sold"),
    ("soldBuildings", "Bâtiments vendus", "Buildings sold"),
    ("soldHandtools", "Outils vendus", "Tools sold"),
    ("fieldSelling", "Champs vendus", "Fields sold"),
    ("missionIncome", "Contrats", "Contracts"),
    ("propertyIncome", "Revenus de propriété", "Property income"),
    ("incomeBga", "Biogaz", "Biogas"),
    ("other", "Autres", "Other"),
    ("vehicleLeasingCost", "Location de véhicules", "Vehicle leasing"),
    ("vehicleRunningCost", "Frais des véhicules", "Vehicle running costs"),
    ("bankLoanPrincipal", "Remboursement du prêt", "Loan repayment"),
    ("bankLoanInterest", "Intérêts du prêt", "Loan interest"),
    ("propertyMaintenance", "Entretien des bâtiments", "Property maintenance"),
    ("wagePayment", "Salaires", "Wages"),
    ("purchaseWater", "Eau", "Water"),
    ("purchaseFuel", "Carburant", "Fuel"),
    ("purchaseSeeds", "Semences", "Seeds"),
    ("purchaseFertilizer", "Engrais", "Fertiliser"),
    ("purchaseBales", "Balles achetées", "Bales bought"),
    ("purchasePallets", "Palettes achetées", "Pallets bought"),
    ("purchaseSaplings", "Jeunes plants", "Saplings"),
    ("productionCosts", "Production", "Production"),
    ("newVehiclesCost", "Véhicules achetés", "Vehicles bought"),
    ("newAnimalsCost", "Animaux achetés", "Animals bought"),
    ("newHandtoolsCost", "Outils achetés", "Tools bought"),
    ("constructionCost", "Construction", "Construction"),
    ("fieldPurchase", "Champs achetés", "Fields bought"),
];

/// Lignes non nulles d'un bloc de catégories, séparées en revenus (> 0) et dépenses (< 0), triées par montant.
pub fn split_entries(block: &Value, lang: Lang) -> (Vec<(String, f64)>, Vec<(String, f64)>) {
    let mut income = Vec::new();
    let mut expense = Vec::new();
    for (key, fr, en) in LABELS {
        let v = f(block, key);
        if v.abs() < 0.5 {
            continue;
        }
        let name = if lang == Lang::Fr { *fr } else { *en }.to_string();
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

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, hist: &HistoryView, st: &mut FinancesState) {
    let fr = lang == Lang::Fr;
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
    let session_sub = |text: &'static str| if reliable { text } else if fr { "indisponible en multijoueur (client)" } else { "not available in multiplayer (client)" };
    let session_col = |c: egui::Color32| if reliable { c } else { pal().muted };
    let stats = fin.get("stats");
    let history = stats.map(|s_| arr(s_, "history")).unwrap_or(&[]);
    let cumulative = stats.and_then(|s_| s_.get("finances"));

    ui.label(muted(if fr { "Historique conservé en local · revenus, dépenses, catégories" } else { "History kept locally · income, expenses, categories" }));
    ui.add_space(8.0);
    split(ui, &[1.0, 1.0, 1.0, 1.0], 16.0, |i, ui| match i {
        0 => kpi(ui, if fr { "Solde" } else { "Balance" }, &format!("{} €", fmt_int(lang, f(fin, "money"))), &format!("{} {} €", if bank.is_some() { if fr { "dette" } else { "debt" } } else if fr { "prêt" } else { "loan" }, fmt_int(lang, loan)), if loan > 0.0 { pal().orange } else { pal().muted }, pal().text),
        1 => kpi(ui, if fr { "Revenus (session)" } else { "Income (session)" }, &session_money(inc), session_sub(if fr { "depuis le lancement" } else { "since launch" }), session_col(pal().green), session_col(pal().green)),
        2 => kpi(ui, if fr { "Dépenses (session)" } else { "Expenses (session)" }, &session_money(-exp.abs()), session_sub(if fr { "salaires, eau, production" } else { "wages, water, production" }), session_col(pal().red), session_col(pal().red)),
        _ => kpi(ui, if fr { "Net (session)" } else { "Net (session)" }, &session_money(net), &if loan_max > 0.0 { format!("{} {} €", if bank.is_some() { if fr { "empruntable" } else { "can borrow" } } else if fr { "prêt max." } else { "max loan" }, fmt_int(lang, loan_max)) } else { String::new() }, pal().muted, session_col(if net >= 0.0 { pal().green } else { pal().red })),
    });
    ui.add_space(16.0);

    if let Some(bk) = &bank {
        split(ui, &[2.1, 1.0], 16.0, |i, ui| {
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

    split(ui, &[2.1, 1.0], 16.0, |i, ui| {
        if i == 0 {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if fr { "Solde — historique" } else { "Balance — history" }).strong());
                ui.add_space(4.0);
                line_chart(ui, lang, &hist.money, 220.0, pal().accent, &|v| format!("{} €", fmt_int(lang, v)));
                ui.add_space(6.0);
                ui.label(muted(if fr { "Un point par heure de jeu, enregistré localement pour cette sauvegarde." } else { "One point per game hour, stored locally for this savegame." }));
            });
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                segmented(ui, |ui| {
                    if segment(ui, st.pick.is_none() && !st.cumulative, &if fr { "Dernier mois" } else { "Last month" }).clicked() {
                        st.cumulative = false;
                        st.pick = None;
                    }
                    if segment(ui, st.pick.is_none() && st.cumulative, &if fr { "Mois en cours" } else { "Current month" }).clicked() {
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
                    ui.label(muted(if fr { "Pas encore de données." } else { "No data yet." }));
                    return;
                };
                let g = groups(block, lang);
                let r = row_of(block, None, None);
                ui.horizontal(|ui| {
                    ui.label(muted(&sel_name));
                    help(ui, &period_help(lang, days_per_period));
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(money(lang, r.exploitation())).size(22.0).strong().color(if r.exploitation() >= 0.0 { pal().green } else { pal().red }));
                    ui.label(muted(if fr { "d'exploitation" } else { "from operations" }));
                    help(ui, if fr { "Ce que le métier a rapporté pendant le mois, sans les achats de gros matériel ni le capital remboursé. Les intérêts du prêt sont comptés : c'est un vrai coût." } else { "What the farm actually earned during the month, without big purchases or repaid loan capital. Loan interest is counted: it is a real cost." });
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    let line = |ui: &mut egui::Ui, n: &str, v: f64, color: egui::Color32| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(n).size(12.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(money(lang, v)).size(12.0).color(color)));
                        });
                    };
                    let total = |ui: &mut egui::Ui, n: &str, v: f64, color: egui::Color32| {
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(n).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(money(lang, v)).strong().color(color)));
                        });
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if fr { "EXPLOITATION" } else { "OPERATIONS" }).size(10.0).color(pal().faint).strong());
                        help(ui, if fr { "Ce que la ferme encaisse et dépense en travaillant : récoltes, ventes, salaires, semences, carburant, intérêts du prêt…" } else { "What the farm earns and spends while working: harvests, sales, wages, seeds, fuel, loan interest…" });
                    });
                    for (n, v) in &g.op {
                        line(ui, n, *v, if *v >= 0.0 { pal().green } else { pal().red });
                    }
                    total(ui, if fr { "Exploitation" } else { "Operations" }, r.exploitation(), if r.exploitation() >= 0.0 { pal().green } else { pal().red });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if fr { "INVESTISSEMENTS" } else { "INVESTMENTS" }).size(10.0).color(pal().faint).strong());
                        help(ui, if fr { "Gros achats (véhicules, constructions, champs, outils) moins ce que tu as revendu. Ce n'est pas une perte : tu transformes de l'argent en matériel." } else { "Big purchases (vehicles, buildings, fields, tools) minus what you resold. Not a loss: you turn cash into equipment." });
                    });
                    if g.invest.is_empty() {
                        ui.label(muted(if fr { "Aucun achat ni revente" } else { "No purchase or resale" }));
                    }
                    for (n, v) in &g.invest {
                        line(ui, n, *v, if *v >= 0.0 { pal().green } else { pal().blue });
                    }
                    if !g.invest.is_empty() {
                        total(ui, if fr { "Investissements nets" } else { "Net investments" }, r.invest(), pal().blue);
                    }
                    if g.capital.abs() >= 0.5 {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if fr { "PRÊT" } else { "LOAN" }).size(10.0).color(pal().faint).strong());
                            help(ui, if fr { "Part du capital de ton prêt remboursée pendant le mois. Les intérêts, eux, sont dans l'exploitation." } else { "Part of your loan principal repaid during the month. Interest is counted in operations." });
                        });
                        line(ui, if fr { "Capital remboursé" } else { "Principal repaid" }, g.capital, pal().orange);
                    }
                    ui.add_space(8.0);
                    total(ui, if fr { "Net total" } else { "Total net" }, r.net(), if r.net() >= 0.0 { pal().green } else { pal().red });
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
    let fr = lang == Lang::Fr;
    match (r.idx, r.label) {
        (None, Some((p, y))) => format!("{} {p} · {} {y} ({})", if fr { "Mois" } else { "Month" }, if fr { "an" } else { "year" }, if fr { "en cours" } else { "current" }),
        (None, None) => (if fr { "Mois en cours" } else { "Current month" }).to_string(),
        (Some(_), Some((p, y))) => format!("{} {p} · {} {y}", if fr { "Mois" } else { "Month" }, if fr { "an" } else { "year" }),
        (Some(i), None) => format!("{} #{}", if fr { "Mois" } else { "Month" }, i + 1),
    }
}

/// Explication du mot « période » (le jeu découpe l'année en 12 périodes = 12 mois de jeu).
fn period_help(lang: Lang, days_per_period: f64) -> String {
    let d = days_per_period.round() as i64;
    if lang == Lang::Fr {
        format!("Un « mois » du jeu est ce que le jeu appelle une période : l'année en compte 12. {}« an 8 » = huitième année de la partie. Le jeu ne garde que les 5 derniers mois terminés, plus celui en cours.", if d > 0 { format!("Dans ta partie, un mois dure {d} jour{} de jeu. ", if d > 1 { "s" } else { "" }) } else { String::new() })
    } else {
        format!("A game \"month\" is what the game calls a period: a year has 12 of them. {}\"year 8\" = the eighth year of the savegame. The game only keeps the last 5 finished months, plus the current one.", if d > 0 { format!("In your game a month lasts {d} game day{}. ", if d > 1 { "s" } else { "" }) } else { String::new() })
    }
}

/// Barre de répartition d'une période : exploitation (vert, rouge si négative), investissements (bleu), capital remboursé (orange).
fn split_bar(ui: &mut egui::Ui, lang: Lang, r: &PeriodRow) {
    let fr = lang == Lang::Fr;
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
    let pct = |v: f64| format!("{} %", fmt_int(lang, (v / total * 100.0).round()));
    resp.on_hover_ui(|ui| {
        ui.set_max_width(340.0);
        ui.label(format!("{} {} · {} {} · {} {}", if fr { "Exploitation" } else { "Operations" }, pct(parts[0].0), if fr { "Investissements" } else { "Investments" }, pct(parts[1].0), if fr { "Capital remboursé" } else { "Principal repaid" }, pct(parts[2].0)));
        ui.label(muted(if fr { "Part de chaque poste dans l'activité du mois (valeurs absolues). Vert = exploitation positive, rouge = exploitation négative, bleu = investissements, orange = capital remboursé." } else { "Share of each item in the month's activity (absolute values). Green = positive operations, red = negative operations, blue = investments, orange = principal repaid." }));
    });
}

fn periods_card(ui: &mut egui::Ui, rows: &[PeriodRow], st: &mut FinancesState, lang: Lang, days_per_period: f64) {
    let fr = lang == Lang::Fr;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(if fr { "Bilan des mois" } else { "Monthly summary" }).strong());
            help(ui, &period_help(lang, days_per_period));
        });
        ui.label(muted(if fr { "Le net total mélange le métier et les gros achats : « Exploitation » isole ce que la ferme rapporte vraiment. Survole les en-têtes pour les définitions, clique une ligne pour la détailler ci-dessus." } else { "Total net mixes day-to-day work and big purchases: \"Operations\" isolates what the farm really earns. Hover the headers for definitions, click a row to see it above." }));
        ui.add_space(6.0);
        let w = col_widths(ui.available_width(), &[1.9, 1.3, 1.2, 1.3, 1.2, 1.6]);
        let heads: [(&str, &str); 6] = if fr {
            [
                ("Mois", "Un mois du jeu (12 par an). Survole le « ? » du titre pour le détail. La dernière ligne est le mois en cours, pas encore terminé."),
                ("Revenus d'exploitation", "Ce que la ferme encaisse en travaillant : récoltes, ventes de produits, lait, bois, contrats, biogaz, revenus de propriétés. Les reventes de véhicules ou de bâtiments n'en font pas partie."),
                ("Net total", "Tout ce qui est entré moins tout ce qui est sorti pendant le mois, achats de matériel et remboursement du capital du prêt compris."),
                ("Investissements", "Achats moins reventes de véhicules, constructions, champs et outils. Négatif = tu as dépensé plus que tu n'as revendu. Un gros achat fait passer le net en rouge sans que la ferme perde d'argent."),
                ("Exploitation", "Le net sans les investissements ni le capital remboursé : ce que le métier rapporte vraiment. Les intérêts du prêt restent comptés."),
                ("Répartition", "Part de chaque poste dans le mois. Vert = exploitation, bleu = investissements, orange = capital remboursé."),
            ]
        } else {
            [
                ("Month", "A game month (12 per year). Hover the \"?\" next to the title for details. The last row is the current month, not finished yet."),
                ("Operating income", "What the farm earns while working: harvests, product sales, milk, wood, contracts, biogas, property income. Resales of vehicles or buildings are not included."),
                ("Total net", "Everything that came in minus everything that went out during the month, equipment purchases and loan principal included."),
                ("Investments", "Purchases minus resales of vehicles, buildings, fields and tools. Negative = you spent more than you resold. A big purchase turns the net red without the farm losing money."),
                ("Operations", "Net without investments or repaid principal: what the farm really earns. Loan interest is still counted."),
                ("Breakdown", "Share of each item in the month. Green = operations, blue = investments, orange = principal repaid."),
            ]
        };
        table_header(ui, &w, |i, ui| {
            let (name, tip) = heads[i];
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
            let resp = table_row(ui, &w, 28.0, selected, |i, ui| match i {
                0 => cell_text(ui, RichText::new(period_name(lang, r)).size(12.0).strong()),
                1 => cell_text(ui, RichText::new(money(lang, r.op_income)).size(12.0).color(pal().green)),
                2 => cell_tip(ui, RichText::new(money(lang, r.net())).size(12.0).strong().color(if r.net() >= 0.0 { pal().green } else { pal().red }), &if fr { format!("Exploitation {} + investissements {} + capital remboursé {}", money(lang, r.exploitation()), money(lang, r.invest()), money(lang, r.capital)) } else { format!("Operations {} + investments {} + principal repaid {}", money(lang, r.exploitation()), money(lang, r.invest()), money(lang, r.capital)) }),
                3 => {
                    if r.invest().abs() < 0.5 {
                        cell_text(ui, RichText::new("—").size(12.0).color(pal().faint))
                    } else {
                        cell_tip(ui, RichText::new(money(lang, r.invest())).size(12.0).color(if r.invest() >= 0.0 { pal().green } else { pal().blue }), &if fr { format!("Achats : {} · reventes : {}", money(lang, r.invest_buy), money(lang, r.invest_sell)) } else { format!("Purchases: {} · resales: {}", money(lang, r.invest_buy), money(lang, r.invest_sell)) })
                    }
                }
                4 => cell_tip(ui, RichText::new(money(lang, r.exploitation())).size(12.0).strong().color(if r.exploitation() >= 0.0 { pal().green } else { pal().red }), &if fr { format!("Revenus d'exploitation {} − dépenses {} (dont intérêts du prêt {})", money(lang, r.op_income), money(lang, -r.op_expense), money(lang, -r.interest)) } else { format!("Operating income {} − expenses {} (loan interest {} included)", money(lang, r.op_income), money(lang, -r.op_expense), money(lang, -r.interest)) }),
                _ => split_bar(ui, lang, r),
            });
            if resp.clicked() {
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
        // lu en jeu le 10 déc. : `stats.history` va du plus ancien au plus récent (5 périodes) ; l'intérêt du prêt baisse d'une
        // période à l'autre (4 041 → 3 636 €) et la dernière entrée = le prélèvement qui venait d'avoir lieu
        let h = vec![json!({"bankLoanInterest": -4040.977}), json!({"bankLoanInterest": -3940.135}), json!({"bankLoanInterest": -3635.696})];
        assert_eq!(h.last().map(|x| f(x, "bankLoanInterest")), Some(-3635.696));
    }

    #[test]
    fn period_summary_separates_operations_investments_and_principal() {
        // postes réels de P2 an 8 (10 déc., les petits postes sont omis ici : la somme exacte est contrôlée plus bas)
        let p2 = json!({"soldProducts": 69216.0, "harvestIncome": 22792.0, "incomeBga": 28603.0, "propertyIncome": 10159.0, "other": 46776.0, "vehicleRunningCost": -13460.0,
            "wagePayment": -7712.0, "purchaseSeeds": -6300.0, "purchaseFertilizer": -5760.0, "propertyMaintenance": -4402.0, "bankLoanInterest": -3737.0,
            "purchaseWater": -1707.0, "productionCosts": -1073.0, "newVehiclesCost": -809530.0, "soldVehicles": 587054.0, "bankLoanPrincipal": -32571.0});
        let r = row_of(&p2, Some(3), None);
        assert_eq!(r.invest_buy, -809530.0);
        assert_eq!(r.invest_sell, 587054.0);
        assert_eq!(r.invest(), -222476.0);
        assert_eq!(r.capital, -32571.0);
        assert_eq!(r.interest, -3737.0);
        assert_eq!(r.exploitation(), 133395.0);
        // le net est la somme de tout : identique à l'ancien « Total » de la carte de détail (revenus + dépenses de `split_entries`)
        let (inc, exp) = split_entries(&p2, Lang::Fr);
        let old_total: f64 = inc.iter().chain(exp.iter()).map(|x| x.1).sum();
        assert!((r.net() - old_total).abs() < 1e-6, "{} {}", r.net(), old_total);
        assert_eq!(r.net(), 133395.0 - 222476.0 - 32571.0);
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
