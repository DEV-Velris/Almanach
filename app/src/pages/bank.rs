//! Prêts du mod « Bank And Credit » (FS25_BankCredit, lu dans ses sources 1.1.0.1) : lecture de `bank.json`, estimation de la
//! prochaine échéance, et les cartes affichées par l'écran Finances quand le mod est présent.
//!
//! Ce mod remplace le prêt du jeu de base (`farm.loan` est remis à 0 au lancement) : sans lui, l'écran Finances garde son
//! affichage d'origine. Les règles de calcul des mensualités viennent de `LoanService.lua` (prélèvement au changement de période).
use crate::data::*;
use crate::i18n::{fmt_dec, fmt_int};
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
        Some(Self::parse(d))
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

fn type_name(k: Kind, fr: bool) -> &'static str {
    match (k, fr) {
        (Kind::Annuity, true) => "Amortissable",
        (Kind::Annuity, false) => "Annuity",
        (Kind::Bullet, true) => "In fine",
        (Kind::Bullet, false) => "Bullet",
        (Kind::Revolving, _) => "Revolving",
    }
}

fn risk_name(r: u8, fr: bool) -> (&'static str, Color32) {
    match (r, fr) {
        (1, true) => ("Faible", pal().green),
        (1, false) => ("Low", pal().green),
        (2, true) => ("Modéré", pal().blue),
        (2, false) => ("Moderate", pal().blue),
        (3, true) => ("Élevé", pal().orange),
        (3, false) => ("High", pal().orange),
        (_, true) => ("Critique", pal().red),
        (_, false) => ("Critical", pal().red),
    }
}

fn eur(lang: Lang, v: f64) -> String {
    format!("{} €", fmt_int(lang, v))
}

fn trend_text(t: u8, fr: bool) -> (&'static str, Color32) {
    match (t, fr) {
        (2, true) => ("en hausse", pal().red),
        (2, false) => ("rising", pal().red),
        (0, true) => ("en baisse", pal().green),
        (0, false) => ("falling", pal().green),
        (_, true) => ("stable", pal().muted),
        (_, false) => ("stable", pal().muted),
    }
}

/// Carte « Prêts » : une ligne par prêt en cours.
pub fn loans_card(ui: &mut egui::Ui, bank: &Bank, lang: Lang) {
    let fr = lang == Lang::Fr;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(if fr { "Prêts en cours" } else { "Active loans" }).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(muted("Bank And Credit")));
        });
        ui.add_space(6.0);
        let active: Vec<&Loan> = bank.active().collect();
        if active.is_empty() {
            ui.label(muted(if fr { "Aucun prêt en cours." } else { "No active loan." }));
        } else {
            let w = col_widths(ui.available_width(), &[1.6, 1.1, 1.1, 0.8, 1.2, 1.0, 0.9]);
            let heads: [&str; 7] = if fr {
                ["Type", "Montant", "Reste dû", "Taux", "Prochain prélèvement", "Mois restants", "Risque"]
            } else {
                ["Type", "Amount", "Balance", "Rate", "Next payment", "Months left", "Risk"]
            };
            table_header(ui, &w, |i, ui| {
                ui.label(RichText::new(heads[i]).size(10.5).color(pal().faint).strong());
            });
            for l in &active {
                let due = l.next_due();
                table_row(ui, &w, 30.0, false, |i, ui| match i {
                    0 => cell_text(ui, RichText::new(format!("#{} {}", l.id, type_name(l.kind, fr))).size(12.5)),
                    1 => cell_text(ui, RichText::new(eur(lang, l.amount)).size(12.5).color(if l.kind == Kind::Revolving { pal().muted } else { pal().text })),
                    2 => cell_text(ui, RichText::new(eur(lang, l.rest)).size(12.5).strong().color(if l.rest > 0.0 { pal().orange } else { pal().muted })),
                    3 => cell_text(ui, RichText::new(format!("{} %", fmt_dec(lang, l.rate, 2))).size(12.5)),
                    4 => cell_text(ui, RichText::new(eur(lang, due.total())).size(12.5)),
                    5 => cell_text(ui, RichText::new(if l.kind == Kind::Revolving { "—".to_string() } else { format!("{} / {}", l.rest_duration, l.duration) }).size(12.5).color(pal().muted)),
                    _ => {
                        let (n, c) = risk_name(l.risk, fr);
                        cell_text(ui, pill_text(n, c));
                    }
                });
            }
            let paid = bank.loans.iter().filter(|l| l.paid_off).count();
            if paid > 0 {
                ui.add_space(6.0);
                ui.label(muted(if fr { format!("{paid} prêt(s) déjà remboursé(s)") } else { format!("{paid} loan(s) already repaid") }));
            }
            if active.iter().any(|l| l.kind == Kind::Revolving) {
                ui.add_space(2.0);
                ui.label(muted(if fr {
                    "Crédit renouvelable : montant = plafond, reste dû = part tirée ; prélèvement = intérêts + 1 %/an sur la part non tirée."
                } else {
                    "Revolving credit: amount = limit, balance = drawn part; payment = interest + 1 %/year on the undrawn part."
                }));
            }
        }
    });
}

/// Carte « Banque » : taux, prochain prélèvement, capacité d'emprunt.
pub fn bank_card(ui: &mut egui::Ui, bank: &Bank, money: f64, lang: Lang) {
    let fr = lang == Lang::Fr;
    let row = |ui: &mut egui::Ui, label: &str, value: String, color: Color32| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.0).color(pal().muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(value).size(12.5).strong().color(color)));
        });
    };
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(if fr { "Banque" } else { "Bank" }).strong());
        ui.add_space(4.0);
        let (tt, tc) = trend_text(bank.trend, fr);
        row(ui, if fr { "Taux de base" } else { "Base rate" }, format!("{} %", fmt_dec(lang, bank.base_rate, 2)), pal().text);
        row(ui, if fr { "Tendance" } else { "Trend" }, tt.to_string(), tc);
        ui.add_space(6.0);
        let due = bank.next_due();
        row(ui, if fr { "Prélevé au prochain mois" } else { "Due next month" }, eur(lang, due.total()), if due.total() > money { pal().red } else { pal().text });
        row(ui, if fr { "dont intérêts" } else { "of which interest" }, eur(lang, due.interest), pal().muted);
        row(ui, if fr { "dont capital" } else { "of which principal" }, eur(lang, due.principal), pal().muted);
        if due.total() > money {
            ui.add_space(2.0);
            ui.label(RichText::new(if fr { "Le solde ne couvre pas le prochain prélèvement." } else { "The balance does not cover the next payment." }).size(11.5).color(pal().red));
        }
        ui.add_space(6.0);
        if let Some(v) = bank.effective_limit {
            row(ui, if fr { "Vous pouvez emprunter" } else { "You can borrow" }, eur(lang, v), pal().green);
        }
        if let Some(v) = bank.borrower_limit {
            row(ui, if fr { "Plafond selon vos actifs" } else { "Limit from your assets" }, eur(lang, v), pal().muted);
        }
        if let Some(v) = bank.avg_income {
            row(ui, if fr { "Revenu mensuel retenu" } else { "Monthly income used" }, eur(lang, v), pal().muted);
        }
        if let Some(v) = bank.available_capacity {
            row(ui, if fr { "Capacité restante de la banque" } else { "Bank capacity left" }, eur(lang, v), pal().muted);
        }
    });
}

/// Carte « Par année » : intérêts et capital remboursés, prêts ouverts / soldés (rapport annuel du mod).
pub fn years_card(ui: &mut egui::Ui, bank: &Bank, lang: Lang) {
    if bank.years.is_empty() {
        return;
    }
    let fr = lang == Lang::Fr;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(if fr { "Remboursements par année" } else { "Repayments by year" }).strong());
        ui.add_space(6.0);
        let w = col_widths(ui.available_width(), &[0.8, 1.2, 1.2, 1.2, 1.0]);
        let heads: [&str; 5] = if fr { ["Année", "Intérêts", "Capital", "Total", "Prêts ouverts / soldés"] } else { ["Year", "Interest", "Principal", "Total", "Loans opened / closed"] };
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
