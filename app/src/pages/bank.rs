//! Prêts du mod « Bank And Credit » (FS25_BankCredit, lu dans ses sources 1.1.0.1) : lecture de `bank.json`, estimation de la
//! prochaine échéance, et les cartes affichées par l'écran Finances quand le mod est présent.
//!
//! Ce mod remplace le prêt du jeu de base (`farm.loan` est remis à 0 au lancement) : sans lui, l'écran Finances garde son
//! affichage d'origine. Les règles de calcul des mensualités viennent de `LoanService.lua` (prélèvement au changement de période).
use crate::data::*;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf};
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

/// Commission de non-utilisation du crédit renouvelable : 1 %/an sur la part non tirée (`LoanService.COMMITMENT_FEE_RATE`).
const COMMITMENT_FEE: f64 = 0.01;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Annuity,
    Bullet,
    Revolving,
}

#[derive(Clone, Debug)]
pub struct Loan {
    pub id: u32,
    pub kind: Kind,
    /// montant emprunté, ou plafond du crédit renouvelable
    pub amount: f64,
    /// capital restant dû (crédit renouvelable : part tirée)
    pub rest: f64,
    /// taux annuel en %
    pub rate: f64,
    /// 1 faible … 5 refusé
    pub risk: u8,
    pub duration: u32,
    pub rest_duration: u32,
    pub monthly: f64,
    pub paid_off: bool,
}

/// Ce que le prochain changement de période va prélever sur un prêt.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Due {
    pub interest: f64,
    pub principal: f64,
}

impl Due {
    pub fn total(&self) -> f64 {
        self.interest + self.principal
    }
}

impl Loan {
    /// Estimation du prélèvement du mois suivant (même calcul que `LoanService:collectMonthlyPayment`).
    pub fn next_due(&self) -> Due {
        if self.paid_off {
            return Due::default();
        }
        let monthly_interest = self.rest * self.rate / 100.0 / 12.0;
        match self.kind {
            Kind::Revolving => {
                let undrawn = (self.amount - self.rest).max(0.0);
                Due { interest: monthly_interest + undrawn * COMMITMENT_FEE / 12.0, principal: 0.0 }
            }
            Kind::Bullet if self.rest_duration == 1 => Due { interest: monthly_interest, principal: self.rest },
            Kind::Bullet => Due { interest: monthly_interest, principal: 0.0 },
            Kind::Annuity => {
                let principal = (self.monthly - monthly_interest).max(0.0).min(self.rest);
                Due { interest: monthly_interest, principal }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Year {
    pub year: i64,
    pub interest: f64,
    pub principal: f64,
    pub opened: i64,
    pub closed: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Bank {
    pub version: String,
    pub loans: Vec<Loan>,
    pub outstanding: f64,
    pub base_rate: f64,
    /// faux si une sauvegarde lue directement ne donne pas le taux : il est alors masqué, pas montré à 0 %
    pub rate_known: bool,
    /// 0 baisse, 1 stable, 2 hausse
    pub trend: u8,
    pub borrower_limit: Option<f64>,
    pub effective_limit: Option<f64>,
    pub avg_income: Option<f64>,
    pub assets: Option<f64>,
    pub equity: Option<f64>,
    pub available_capacity: Option<f64>,
    pub years: Vec<Year>,
}

fn opt(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

impl Bank {
    /// `None` si le mod n'est pas chargé (`rules.bank.present` faux) ou si `bank.json` manque.
    pub fn read(snap: &Snapshot) -> Option<Bank> {
        let present = snap.data("rules").get("bank").map(|x| b(x, "present")).unwrap_or(false);
        let d = snap.data("bank");
        if !present || d.is_null() {
            return None;
        }
        Some(Bank { rate_known: snap.save.is_none() || d.get("rate").is_some(), ..Self::parse(d) })
    }

    pub fn parse(d: &Value) -> Bank {
        let mut loans: Vec<Loan> = arr(d, "loans")
            .iter()
            .map(|l| Loan {
                id: f(l, "id") as u32,
                kind: match f(l, "type") as u8 {
                    2 => Kind::Bullet,
                    3 => Kind::Revolving,
                    _ => Kind::Annuity,
                },
                amount: f(l, "amount"),
                rest: f(l, "restAmount"),
                rate: f(l, "interestRate"),
                risk: (f(l, "riskLevel") as u8).clamp(1, 5),
                duration: f(l, "duration") as u32,
                rest_duration: f(l, "restDuration") as u32,
                monthly: f(l, "monthlyPayment"),
                paid_off: b(l, "paidOff"),
            })
            .collect();
        loans.sort_by_key(|l| l.id);
        let rate = d.get("rate").cloned().unwrap_or(Value::Null);
        let bank = d.get("bank").cloned().unwrap_or(Value::Null);
        let years = arr(d, "years")
            .iter()
            .map(|y| Year { year: f(y, "year") as i64, interest: f(y, "interestPaid"), principal: f(y, "principalPaid"), opened: f(y, "loansOpened") as i64, closed: f(y, "loansClosed") as i64 })
            .collect();
        Bank {
            version: s(d, "version").to_string(),
            outstanding: f(d, "outstanding"),
            base_rate: f(&rate, "base"),
            rate_known: true,
            trend: (f(&rate, "trend") as u8).min(2),
            borrower_limit: opt(d, "borrowerLimit"),
            effective_limit: opt(d, "effectiveLimit"),
            avg_income: opt(d, "avgIncome"),
            assets: opt(d, "assets"),
            equity: opt(&bank, "equity"),
            available_capacity: opt(&bank, "availableCapacity"),
            years,
            loans,
        }
    }

    pub fn active(&self) -> impl Iterator<Item = &Loan> {
        self.loans.iter().filter(|l| !l.paid_off)
    }

    pub fn next_due(&self) -> Due {
        self.active().fold(Due::default(), |acc, l| {
            let d = l.next_due();
            Due { interest: acc.interest + d.interest, principal: acc.principal + d.principal }
        })
    }
}

fn type_name(k: Kind, lang: Lang) -> &'static str {
    match k {
        Kind::Annuity => tr(lang, "bank.type_annuity"),
        Kind::Bullet => tr(lang, "bank.type_bullet"),
        Kind::Revolving => tr(lang, "bank.type_revolving"),
    }
}

fn risk_name(r: u8, lang: Lang) -> (&'static str, Color32) {
    match r {
        1 => (tr(lang, "bank.risk_low"), pal().green),
        2 => (tr(lang, "bank.risk_moderate"), pal().blue),
        3 => (tr(lang, "bank.risk_high"), pal().orange),
        _ => (tr(lang, "bank.risk_critical"), pal().red),
    }
}

fn eur(lang: Lang, v: f64) -> String {
    format!("{} €", fmt_int(lang, v))
}

fn trend_text(t: u8, lang: Lang) -> (&'static str, Color32) {
    match t {
        2 => (tr(lang, "bank.trend_rising"), pal().red),
        0 => (tr(lang, "bank.trend_falling"), pal().green),
        _ => (tr(lang, "bank.trend_stable"), pal().muted),
    }
}

/// Carte « Prêts » : une ligne par prêt en cours.
pub fn loans_card(ui: &mut egui::Ui, bank: &Bank, lang: Lang) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "bank.active_loans")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(muted("Bank And Credit")));
        });
        ui.add_space(6.0);
        let active: Vec<&Loan> = bank.active().collect();
        if active.is_empty() {
            ui.label(muted(tr(lang, "bank.no_active_loan")));
        } else {
            let w = col_widths(ui.available_width(), &[1.6, 1.2, 1.05, 0.7, 1.2, 1.0, 0.85]);
            let heads: [&str; 7] = [tr(lang, "bank.col_type"), tr(lang, "bank.col_amount"), tr(lang, "bank.col_balance"), tr(lang, "bank.col_rate"), tr(lang, "bank.col_next_payment"), tr(lang, "bank.col_months_left"), tr(lang, "bank.col_risk")];
            table_header(ui, &w, |i, ui| {
                ui.label(RichText::new(heads[i]).size(10.5).color(pal().faint).strong());
            });
            for l in &active {
                let due = l.next_due();
                table_row(ui, &w, 30.0, false, |i, ui| match i {
                    0 => cell_text(ui, RichText::new(format!("#{} {}", l.id, type_name(l.kind, lang))).size(12.5)),
                    1 => cell_text(ui, RichText::new(eur(lang, l.amount)).size(12.5).color(if l.kind == Kind::Revolving { pal().muted } else { pal().text })),
                    2 => cell_text(ui, RichText::new(eur(lang, l.rest)).size(12.5).strong().color(if l.rest > 0.0 { pal().orange } else { pal().muted })),
                    3 => cell_text(ui, RichText::new(format!("{}{pc}", fmt_dec(lang, l.rate, 2), pc = percent(lang))).size(12.5)),
                    4 => cell_text(ui, RichText::new(eur(lang, due.total())).size(12.5)),
                    5 => cell_text(ui, RichText::new(if l.kind == Kind::Revolving { "—".to_string() } else { format!("{} / {}", l.rest_duration, l.duration) }).size(12.5).color(pal().muted)),
                    _ => {
                        let (n, c) = risk_name(l.risk, lang);
                        cell_text(ui, pill_text(n, c));
                    }
                });
            }
            let paid = bank.loans.iter().filter(|l| l.paid_off).count();
            if paid > 0 {
                ui.add_space(6.0);
                ui.label(muted(trf(lang, "bank.loans_repaid", &[("n", &paid)])));
            }
            if active.iter().any(|l| l.kind == Kind::Revolving) {
                ui.add_space(2.0);
                ui.label(muted(tr(lang, "bank.revolving_note")));
            }
        }
    });
}

/// Carte « Banque » : taux, prochain prélèvement, capacité d'emprunt.
pub fn bank_card(ui: &mut egui::Ui, bank: &Bank, money: f64, lang: Lang) {
    let row = |ui: &mut egui::Ui, label: &str, value: String, color: Color32| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.0).color(pal().muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(value).size(12.5).strong().color(color)));
        });
    };
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(tr(lang, "bank.bank")).strong());
        ui.add_space(4.0);
        if bank.rate_known {
            let (tt, tc) = trend_text(bank.trend, lang);
            row(ui, tr(lang, "bank.base_rate"), format!("{}{pc}", fmt_dec(lang, bank.base_rate, 2), pc = percent(lang)), pal().text);
            row(ui, tr(lang, "bank.trend"), tt.to_string(), tc);
            ui.add_space(6.0);
        }
        let due = bank.next_due();
        row(ui, tr(lang, "bank.due_next_month"), eur(lang, due.total()), if due.total() > money { pal().red } else { pal().text });
        row(ui, tr(lang, "bank.of_which_interest"), eur(lang, due.interest), pal().muted);
        row(ui, tr(lang, "bank.of_which_principal"), eur(lang, due.principal), pal().muted);
        if due.total() > money {
            ui.add_space(2.0);
            ui.label(RichText::new(tr(lang, "bank.balance_too_low")).size(11.5).color(pal().red));
        }
        ui.add_space(6.0);
        if let Some(v) = bank.effective_limit {
            row(ui, tr(lang, "bank.you_can_borrow"), eur(lang, v), pal().green);
        }
        if let Some(v) = bank.borrower_limit {
            row(ui, tr(lang, "bank.asset_limit"), eur(lang, v), pal().muted);
        }
        if let Some(v) = bank.avg_income {
            row(ui, tr(lang, "bank.monthly_income"), eur(lang, v), pal().muted);
        }
        if let Some(v) = bank.available_capacity {
            row(ui, tr(lang, "bank.capacity_left"), eur(lang, v), pal().muted);
        }
    });
}

/// Carte « Par année » : intérêts et capital remboursés, prêts ouverts / soldés (rapport annuel du mod).
pub fn years_card(ui: &mut egui::Ui, bank: &Bank, lang: Lang) {
    if bank.years.is_empty() {
        return;
    }
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(tr(lang, "bank.repayments_by_year")).strong());
        ui.add_space(6.0);
        let w = col_widths(ui.available_width(), &[0.8, 1.2, 1.2, 1.2, 1.0]);
        let heads: [&str; 5] = [tr(lang, "bank.year_col_year"), tr(lang, "bank.year_col_interest"), tr(lang, "bank.year_col_principal"), tr(lang, "bank.year_col_total"), tr(lang, "bank.year_col_opened_closed")];
        table_header(ui, &w, |i, ui| {
            ui.label(RichText::new(heads[i]).size(10.5).color(pal().faint).strong());
        });
        for y in bank.years.iter().rev() {
            table_row(ui, &w, 28.0, false, |i, ui| match i {
                0 => cell_text(ui, RichText::new(format!("{}", y.year)).size(12.5)),
                1 => cell_text(ui, RichText::new(eur(lang, y.interest)).size(12.5).color(pal().red)),
                2 => cell_text(ui, RichText::new(eur(lang, y.principal)).size(12.5)),
                3 => cell_text(ui, RichText::new(eur(lang, y.interest + y.principal)).size(12.5).strong()),
                _ => cell_text(ui, RichText::new(format!("{} / {}", y.opened, y.closed)).size(12.5).color(pal().muted)),
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "version": "1.1.0.1", "outstanding": 190000.46, "avgIncome": 52000, "assets": 800000, "borrowerLimit": 600000, "effectiveLimit": 450000,
            "rate": {"base": 3.5, "trend": 2},
            "bank": {"equity": 500000, "availableCapacity": 2000000},
            "loans": [
                {"id": 2, "type": 3, "amount": 100000, "restAmount": 40000, "interestRate": 8.5, "riskLevel": 1, "duration": 0, "restDuration": 0, "paidOff": false, "monthlyPayment": 0},
                {"id": 1, "type": 1, "amount": 200000, "restAmount": 150000, "interestRate": 3.75, "riskLevel": 2, "duration": 60, "restDuration": 44, "paidOff": false, "monthlyPayment": 3660.5},
                {"id": 3, "type": 2, "amount": 50000, "restAmount": 0, "interestRate": 4.5, "riskLevel": 3, "duration": 12, "restDuration": 0, "paidOff": true, "monthlyPayment": 187.5},
                {"id": 4, "type": 2, "amount": 30000, "restAmount": 30000, "interestRate": 6.0, "riskLevel": 4, "duration": 12, "restDuration": 1, "paidOff": false, "monthlyPayment": 150}
            ],
            "years": [{"year": 1, "interestPaid": 900, "principalPaid": 8000, "loansOpened": 2, "loansClosed": 1}]
        })
    }

    #[test]
    fn parses_and_sorts_loans() {
        let b = Bank::parse(&sample());
        assert_eq!(b.loans.iter().map(|l| l.id).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        assert_eq!(b.active().count(), 3);
        assert_eq!(b.loans[0].kind, Kind::Annuity);
        assert_eq!(b.trend, 2);
        assert_eq!(b.effective_limit, Some(450000.0));
        assert_eq!(b.years.len(), 1);
    }

    #[test]
    fn next_due_follows_the_mod_rules() {
        let b = Bank::parse(&sample());
        // annuité : intérêts = reste × taux / 12, le reste de la mensualité est du capital
        let a = b.loans[0].next_due();
        assert!((a.interest - 150000.0 * 3.75 / 1200.0).abs() < 0.01);
        assert!((a.total() - 3660.5).abs() < 0.01);
        // renouvelable : intérêts sur la part tirée + 1 %/an sur la part non tirée, pas de capital
        let r = b.loans[1].next_due();
        assert!((r.interest - (40000.0 * 8.5 / 1200.0 + 60000.0 * 0.01 / 12.0)).abs() < 0.01);
        assert_eq!(r.principal, 0.0);
        // in fine : le capital est prélevé à la dernière échéance
        let z = b.loans[3].next_due();
        assert_eq!(z.principal, 30000.0);
        assert!((z.interest - 150.0).abs() < 0.01);
        // remboursé : rien
        assert_eq!(b.loans[2].next_due(), Due::default());
        let t = b.next_due();
        assert!((t.total() - (a.total() + r.total() + z.total())).abs() < 0.01);
    }

    #[test]
    fn absent_without_the_mod() {
        let snap = Snapshot::default();
        assert!(Bank::read(&snap).is_none());
    }
}
