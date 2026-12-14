//! « Combien de temps ça tient » : durée restante d'un stock (matière d'entrée d'une usine, nourriture, paille d'un bâtiment).
//!
//! Deux sources, la mesure passe devant :
//! - observée : on relit les niveaux enregistrés (un point par heure de jeu, table `levels` de la sauvegarde) et on additionne
//!   les BAISSES entre deux points (les remplissages ne comptent pas) ; consommation par jour = baisses / durée couverte ;
//! - théorique (usines seulement) : chaînes activées × quantité par cycle × cycles par heure, à plein régime, donc une durée
//!   MAXIMALE de consommation, c'est-à-dire un minimum de temps restant (« au plus »). Utilisée tant qu'on n'a pas de mesure.
//!
//! Les durées sont en jours de jeu.
use crate::data::*;
use crate::settings::Lang;
use serde_json::Value;

/// Fenêtre de mesure : les 10 derniers jours de jeu.
pub const WINDOW_HOURS: f64 = 10.0 * 24.0;
/// Durée minimale couverte par les points avant de se fier à la mesure.
const MIN_SPAN_HOURS: f64 = 6.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Estimate {
    /// mesure sur l'historique : durée en jours
    Observed(f64),
    /// plein régime : le stock tient AU PLUS cette durée (jours)
    AtMost(f64),
    /// niveau mesuré sans aucune baisse sur la fenêtre : rien ne s'use
    Steady,
}

/// Consommation observée (unités par jour) d'après des points (heure de jeu, niveau) triés par heure.
pub fn observed_rate(points: &[(f64, f64)]) -> Option<f64> {
    let last = points.last()?.0;
    let pts: Vec<&(f64, f64)> = points.iter().filter(|p| p.0 >= last - WINDOW_HOURS).collect();
    let span = pts.last()?.0 - pts.first()?.0;
    if pts.len() < 2 || span < MIN_SPAN_HOURS {
        return None;
    }
    let drops: f64 = pts.windows(2).map(|w| (w[0].1 - w[1].1).max(0.0)).sum();
    Some(drops / span * 24.0)
}

pub fn from_points(points: &[(f64, f64)], level_now: f64) -> Option<Estimate> {
    let rate = observed_rate(points)?;
    if level_now <= 0.0 {
        return Some(Estimate::Observed(0.0));
    }
    // moins de 0,1 % du niveau par jour : on considère que rien ne s'use
    if rate <= level_now * 0.001 || rate <= 1e-6 {
        Some(Estimate::Steady)
    } else {
        Some(Estimate::Observed(level_now / rate))
    }
}

fn is_enabled(c: &Value) -> bool {
    c.get("enabled").and_then(Value::as_bool).unwrap_or_else(|| b(c, "active") || s(c, "status") != "inactive")
}

/// Durée à plein régime d'une matière d'entrée de l'usine : somme de la consommation des chaînes activées qui l'utilisent.
pub fn theoretical_input(site: &Value, fill: &str, level: f64) -> Option<Estimate> {
    let chains = arr(site, "chains");
    let enabled = chains.iter().filter(|c| is_enabled(c)).count().max(1) as f64;
    let share = if b(site, "sharedThroughput") { 1.0 / enabled } else { 1.0 };
    let per_hour: f64 = chains
        .iter()
        .filter(|c| is_enabled(c))
        .flat_map(|c| {
            let cph = f(c, "cyclesPerHour");
            arr(c, "inputs").iter().filter(move |i| s(i, "fillType") == fill).map(move |i| f(i, "amountPerCycle") * cph * share)
        })
        .sum();
    if per_hour <= 0.0 {
        return None;
    }
    Some(Estimate::AtMost(level / (per_hour * 24.0)))
}

/// Mesure si on en a une, sinon plein régime.
pub fn input_estimate(points: Option<&Vec<(f64, f64)>>, site: &Value, fill: &str, level: f64) -> Option<Estimate> {
    points.and_then(|p| from_points(p, level)).or_else(|| theoretical_input(site, fill, level))
}

/// « ≈ 12 j », « ≈ 5 h », « au plus ≈ 3 j (plein régime) », « stable »…
pub fn describe(lang: Lang, e: Estimate) -> String {
    let fr = lang == Lang::Fr;
    let span = |days: f64| -> String {
        if days < 0.05 {
            if fr { "vide".to_string() } else { "empty".to_string() }
        } else if days < 1.0 {
            format!("≈ {} h", (days * 24.0).round().max(1.0) as i64)
        } else if days >= 100.0 {
            format!("> 100 {}", if fr { "j" } else { "d" })
        } else {
            format!("≈ {} {}", days.round() as i64, if fr { "j" } else { "d" })
        }
    };
    match e {
        Estimate::Observed(d) => format!("{} {}", if fr { "tient" } else { "lasts" }, span(d)),
        Estimate::AtMost(d) => format!("{} {} ({})", if fr { "tient au plus" } else { "lasts at most" }, span(d), if fr { "plein régime" } else { "full speed" }),
        Estimate::Steady => if fr { "consommation nulle observée".to_string() } else { "no consumption observed".to_string() },
    }
}

/// Stocks à enregistrer chaque heure de jeu : matières d'entrée des usines (`in:<site>:<produit>`, seulement celles qu'une chaîne
/// activée consomme), nourriture (`food:<id>`), paille (`straw:<id>`) et eau (`water:<id>`) des bâtiments qui ont des animaux.
pub fn tracked_levels(snap: &Snapshot) -> std::collections::HashMap<String, f64> {
    let mut out = std::collections::HashMap::new();
    for site in list(snap.data("productions")) {
        for i in arr(site, "inputs") {
            if b(i, "needed") {
                out.insert(format!("in:{}:{}", s(site, "id"), s(i, "fillType")), f(i, "level"));
            }
        }
    }
    for h in list(snap.data("husbandries")) {
        if f(h, "animals") <= 0.0 {
            continue;
        }
        let id = s(h, "id");
        if f(h, "foodCapacity") > 0.0 {
            out.insert(format!("food:{id}"), f(h, "foodTotal"));
        }
        if let Some(st) = h.get("straw") {
            if f(st, "capacity") > 0.0 {
                out.insert(format!("straw:{id}"), f(st, "level"));
            }
        }
        if let Some(w) = h.get("water") {
            if f(w, "capacity") > 0.0 {
                out.insert(format!("water:{id}"), f(w, "level"));
            }
        }
    }
    out
}

/// Durée en jours quand elle est connue (pour colorer : moins de 3 jours = orange).
pub fn days(e: Estimate) -> Option<f64> {
    match e {
        Estimate::Observed(d) | Estimate::AtMost(d) => Some(d),
        Estimate::Steady => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_drops_count_not_refills() {
        // 100 → 90 → 80 (−20 en 2 h), recharge à 500, puis 500 → 490 (−10 en 1 h) : 30 sur 24 h = 30/jour
        let mut p: Vec<(f64, f64)> = vec![(0.0, 100.0), (1.0, 90.0), (2.0, 80.0), (3.0, 500.0), (4.0, 490.0)];
        for h in 5..=24 {
            p.push((h as f64, 490.0));
        }
        let r = observed_rate(&p).unwrap();
        assert!((r - 30.0).abs() < 1e-9, "{r}");
        match from_points(&p, 300.0).unwrap() {
            Estimate::Observed(d) => assert!((d - 10.0).abs() < 1e-9),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn tracks_needed_inputs_food_straw_and_water() {
        use crate::data::Section;
        use std::sync::Arc;
        let mut snap = Snapshot::default();
        let mk = |data: Value| Arc::new(Section { seq: 1, wall: String::new(), modified: std::time::SystemTime::now(), game_time: Value::Null, data, session: String::new(), mod_version: String::new(), role: String::new() });
        snap.sections.insert("productions".into(), mk(json!([{"id": "BGA", "inputs": [
            {"fillType": "SILAGE", "level": 100.0, "needed": true}, {"fillType": "ALFALFA", "level": 5.0, "needed": false}]}])));
        snap.sections.insert("husbandries".into(), mk(json!([
            {"id": "h1", "animals": 10.0, "foodCapacity": 1000.0, "foodTotal": 400.0, "straw": {"capacity": 100.0, "level": 30.0}, "water": {"capacity": 500.0, "level": 120.0}},
            {"id": "h2", "animals": 0.0, "foodCapacity": 1000.0, "foodTotal": 400.0}])));
        let t = tracked_levels(&snap);
        let mut keys: Vec<_> = t.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, vec!["food:h1", "in:BGA:SILAGE", "straw:h1", "water:h1"]);
        assert_eq!(t["food:h1"], 400.0);
        assert_eq!(t["water:h1"], 120.0);
    }

    #[test]
    fn needs_a_few_hours_of_history_and_ignores_old_points() {
        assert!(observed_rate(&[(0.0, 10.0), (3.0, 5.0)]).is_none());
        assert!(observed_rate(&[(0.0, 10.0)]).is_none());
        // un vieux point très haut (avant la fenêtre de 10 jours) ne fausse pas le résultat
        let p = vec![(0.0, 9999.0), (500.0, 100.0), (524.0, 76.0)];
        assert!((observed_rate(&p).unwrap() - 24.0).abs() < 1e-9);
    }

    #[test]
    fn steady_empty_and_describe() {
        let flat: Vec<(f64, f64)> = (0..30).map(|h| (h as f64, 1000.0)).collect();
        assert_eq!(from_points(&flat, 1000.0), Some(Estimate::Steady));
        assert_eq!(from_points(&flat, 0.0), Some(Estimate::Observed(0.0)));
        assert_eq!(describe(Lang::Fr, Estimate::Observed(12.4)), "tient ≈ 12 j");
        assert_eq!(describe(Lang::Fr, Estimate::Observed(0.25)), "tient ≈ 6 h");
        assert_eq!(describe(Lang::En, Estimate::Observed(150.0)), "lasts > 100 d");
        assert_eq!(describe(Lang::Fr, Estimate::AtMost(3.0)), "tient au plus ≈ 3 j (plein régime)");
        assert_eq!(describe(Lang::Fr, Estimate::Observed(0.0)), "tient vide");
    }

    #[test]
    fn full_speed_estimate_follows_shared_throughput() {
        // 2 chaînes activées qui se partagent le débit : chacune tourne à 1/2 ; la farine sert à une seule
        let site = json!({"sharedThroughput": true, "chains": [
            {"id": "a", "enabled": true, "cyclesPerHour": 6.0, "inputs": [{"fillType": "FLOUR", "amountPerCycle": 10.0}]},
            {"id": "b", "enabled": true, "cyclesPerHour": 6.0, "inputs": [{"fillType": "EGG", "amountPerCycle": 1.0}]},
            {"id": "c", "enabled": false, "cyclesPerHour": 6.0, "inputs": [{"fillType": "FLOUR", "amountPerCycle": 100.0}]}
        ]});
        // 10 × 6 × 1/2 = 30 par heure = 720 par jour → 1440 L tiennent 2 jours
        match theoretical_input(&site, "FLOUR", 1440.0).unwrap() {
            Estimate::AtMost(d) => assert!((d - 2.0).abs() < 1e-9),
            e => panic!("{e:?}"),
        }
        assert!(theoretical_input(&site, "SUGAR", 10.0).is_none());
        // la mesure passe devant le plein régime
        let pts = vec![(0.0, 100.0), (24.0, 90.0)];
        assert!(matches!(input_estimate(Some(&pts), &site, "FLOUR", 90.0), Some(Estimate::Observed(_))));
        assert!(matches!(input_estimate(None, &site, "FLOUR", 1440.0), Some(Estimate::AtMost(_))));
    }
}
