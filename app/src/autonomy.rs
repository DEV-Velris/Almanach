//! « Combien de temps ça tient » : durée restante d'un stock (matière d'entrée d'une usine, nourriture, paille d'un bâtiment).
//!
//! Deux sources, la mesure passe devant :
//! - observée : on relit les niveaux enregistrés (un point par heure de jeu, table `levels` de la sauvegarde) et on additionne
//!   les BAISSES entre deux points (les remplissages ne comptent pas) ; consommation par jour = baisses / durée couverte ;
//! - théorique (usines seulement) : chaînes activées × quantité par cycle × cycles par heure, à plein régime, donc une durée
//!   MINIMALE : consommation maximale, donc le stock tient « au moins » ce temps-là. Utilisée tant qu'on n'a pas de mesure.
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
    /// plein régime : le stock tient AU MOINS cette durée (jours)
    AtLeast(f64),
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
    Some(Estimate::AtLeast(level / (per_hour * 24.0)))
}

/// Mesure si on en a une, sinon plein régime.
pub fn input_estimate(points: Option<&Vec<(f64, f64)>>, site: &Value, fill: &str, level: f64) -> Option<Estimate> {
    points.and_then(|p| from_points(p, level)).or_else(|| theoretical_input(site, fill, level))
}

/// « ≈ 12 j », « ≈ 5 h », « au moins ≈ 3 j (plein régime) », « stable »…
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
        // déjà vide : « vide » tout court (« tient vide » n'a pas de sens, ni « tient au moins vide »)
        Estimate::Observed(d) | Estimate::AtLeast(d) if d < 0.05 => span(d),
        Estimate::Observed(d) => format!("{} {}", if fr { "tient" } else { "lasts" }, span(d)),
        Estimate::AtLeast(d) => format!("{} {} ({})", if fr { "tient au moins" } else { "lasts at least" }, span(d), if fr { "plein régime" } else { "full speed" }),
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

/// Durée restante exacte d'un stock d'après la consommation par jour exportée par le mod (débit du moteur) ; None si inconnue ou nulle.
pub fn flow_days(stock: f64, per_day: f64) -> Option<f64> {
    if per_day > 0.0 {
        Some((stock / per_day).max(0.0))
    } else {
        None
    }
}

/// Pourcentage écrit dans le titre d'une ligne de nourriture du jeu (« Céréales (25%) »).
fn title_percent(title: &str) -> Option<f64> {
    let inner = title.rsplit_once('(')?.1;
    inner.split_once('%')?.0.trim().parse().ok()
}

/// Le mod exporte le type de consommation tel que le moteur le donne : un nombre (1 = en série, 2 = en parallèle). Lu dans le jeu
/// (19 déc.) : porcs et chevaux = 2, vaches = 1, ce qui colle avec les règles de GIANTS (porcs et chevaux en parallèle, vaches en série).
fn is_parallel(consumption_type: &str) -> bool {
    consumption_type.eq_ignore_ascii_case("PARALLEL") || consumption_type == "2"
}

/// Durée restante de CHAQUE aliment (même ordre que `food`), au rythme où le jeu le consomme. Le moteur consomme en parallèle
/// (porcs, chevaux…) chaque groupe pour `eatWeight` du débit total : durée = niveau / (débit par jour × poids normalisé).
/// None si le mod ne donne pas les règles, si la consommation n'est pas parallèle (le jeu mange alors les groupes l'un après l'autre)
/// ou si les groupes ne correspondent pas aux lignes (contrôle : le pourcentage du titre = poids de production exporté).
pub fn food_group_days(h: &Value) -> Option<Vec<Option<f64>>> {
    let per_day = f(h, "foodPerDay");
    let rules = h.get("foodRules")?;
    let groups = arr(rules, "groups");
    let rows = arr(h, "food");
    if per_day <= 0.0 || !is_parallel(s(rules, "consumptionType")) || groups.is_empty() || groups.len() != rows.len() {
        return None;
    }
    for (g, r) in groups.iter().zip(rows) {
        let pct = title_percent(s(r, "title"))?;
        if (pct - (f(g, "productionWeight") * 100.0).round()).abs() > 1.0 {
            return None;
        }
    }
    let total: f64 = groups.iter().map(|g| f(g, "eatWeight")).sum();
    if total <= 0.0 {
        return None;
    }
    Some(groups.iter().zip(rows).map(|(g, r)| {
        let share = f(g, "eatWeight") / total;
        if share > 0.0 { Some(f(r, "value") / (per_day * share)) } else { None }
    }).collect())
}

/// « plein dans ≈ 12 j au plus tôt » : temps pour remplir le reste d'un stockage qui reçoit AU PLUS `per_day` par jour
/// (le fumier et le lisier sont multipliés par l'état d'alimentation du jeu, donc le débit exporté est un maximum).
pub fn describe_fill(lang: Lang, free: f64, per_day: f64) -> Option<String> {
    if per_day <= 0.0 {
        return None;
    }
    let fr = lang == Lang::Fr;
    if free <= 0.0 {
        return Some(if fr { "plein".to_string() } else { "full".to_string() });
    }
    let days = free / per_day;
    let span = if days < 1.0 {
        format!("≈ {} h", (days * 24.0).round().max(1.0) as i64)
    } else if days >= 100.0 {
        format!("> 100 {}", if fr { "j" } else { "d" })
    } else {
        format!("≈ {} {}", days.round() as i64, if fr { "j" } else { "d" })
    };
    Some(format!("{} {} {}", if fr { "plein dans" } else { "full in" }, span, if fr { "au plus tôt" } else { "at the earliest" }))
}

/// Durée en jours quand elle est connue (pour colorer : moins de 3 jours = orange).
pub fn days(e: Estimate) -> Option<f64> {
    match e {
        Estimate::Observed(d) | Estimate::AtLeast(d) => Some(d),
        Estimate::Steady => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fill_time_is_a_minimum() {
        // lisier de la porcherie (export du 19 déc.) : 74 986 / 128 250 L ; à 6 000 L/jour au plus
        assert_eq!(describe_fill(Lang::Fr, 128250.0 - 74986.0, 6000.0).unwrap(), "plein dans ≈ 9 j au plus tôt");
        assert_eq!(describe_fill(Lang::En, 3000.0, 6000.0).unwrap(), "full in ≈ 12 h at the earliest");
        assert_eq!(describe_fill(Lang::Fr, 0.0, 10.0).unwrap(), "plein");
        assert!(describe_fill(Lang::Fr, 100.0, 0.0).is_none());
    }

    #[test]
    fn food_group_days_follow_the_game_mixture() {
        // porcherie (export réel du 19 déc.) : 4 675 L/jour, mélange 50/25/20/5 consommé en parallèle
        let h = json!({"foodPerDay": 4675.0,
            "food": [{"title": "Aliments de base (50%)", "value": 10743.0}, {"title": "Céréales (25%)", "value": 2336.0},
                     {"title": "Protéines (20%)", "value": 5751.0}, {"title": "Tubercules (5%)", "value": 4590.0}],
            "foodRules": {"consumptionType": "PARALLEL", "groups": [{"eatWeight": 0.5, "productionWeight": 0.5}, {"eatWeight": 0.25, "productionWeight": 0.25},
                                                                    {"eatWeight": 0.2, "productionWeight": 0.2}, {"eatWeight": 0.05, "productionWeight": 0.05}]}});
        let d: Vec<f64> = food_group_days(&h).unwrap().into_iter().map(|x| x.unwrap()).collect();
        assert!((d[0] - 4.6).abs() < 0.05 && (d[1] - 2.0).abs() < 0.05 && (d[2] - 6.15).abs() < 0.05 && (d[3] - 19.6).abs() < 0.05, "{d:?}");
        // le mod exporte le nombre du moteur : "2" = parallèle (porcherie, 19 déc.), "1" = série (vaches)
        let mut num = h.clone();
        num["foodRules"]["consumptionType"] = json!("2");
        assert!(food_group_days(&num).is_some());
        // pas de règles, consommation en série, groupes qui ne correspondent pas aux lignes : rien (jamais de chiffre inventé)
        let mut serial = h.clone();
        serial["foodRules"]["consumptionType"] = json!("1");
        assert!(food_group_days(&serial).is_none());
        serial["foodRules"]["consumptionType"] = json!("SERIAL");
        assert!(food_group_days(&serial).is_none());
        let mut shifted = h.clone();
        shifted["foodRules"]["groups"][0]["productionWeight"] = json!(0.4);
        assert!(food_group_days(&shifted).is_none());
        let mut none = h.clone();
        none.as_object_mut().unwrap().remove("foodRules");
        assert!(food_group_days(&none).is_none());
    }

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
        assert_eq!(describe(Lang::Fr, Estimate::AtLeast(3.0)), "tient au moins ≈ 3 j (plein régime)");
        assert_eq!(describe(Lang::En, Estimate::AtLeast(3.0)), "lasts at least ≈ 3 d (full speed)");
        assert_eq!(describe(Lang::Fr, Estimate::Observed(0.0)), "vide");
        assert_eq!(describe(Lang::En, Estimate::Observed(0.0)), "empty");
        assert_eq!(describe(Lang::Fr, Estimate::AtLeast(0.0)), "vide");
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
            Estimate::AtLeast(d) => assert!((d - 2.0).abs() < 1e-9),
            e => panic!("{e:?}"),
        }
        assert!(theoretical_input(&site, "SUGAR", 10.0).is_none());
        // la mesure passe devant le plein régime
        let pts = vec![(0.0, 100.0), (24.0, 90.0)];
        assert!(matches!(input_estimate(Some(&pts), &site, "FLOUR", 90.0), Some(Estimate::Observed(_))));
        assert!(matches!(input_estimate(None, &site, "FLOUR", 1440.0), Some(Estimate::AtLeast(_))));
    }
}
