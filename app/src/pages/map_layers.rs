//! Filtres de la carte autres que cultures / croissance : composition du sol, terres, Agriculture de précision (type de sol, pH, azote).
//! Couleurs : relevées pixel par pixel sur les légendes du jeu (captures de l'auteur du 9 déc.). Un champ n'a qu'une couleur (pas de
//! texture ni de points comme le jeu) ; ce qu'on ne sait pas lire reste sans couleur.
use super::map::{FieldInfo, FieldShape, LegendEntry, Mode};
use crate::i18n::fmt_dec;
use crate::settings::Lang;
use eframe::egui::Color32;
use std::collections::{HashMap, HashSet};

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Interpolation linéaire dans une rampe de couleurs régulièrement espacée (t de 0 à 1).
pub fn ramp(stops: &[Color32], t: f32) -> Color32 {
    if stops.len() == 1 {
        return stops[0];
    }
    let x = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let i = (x.floor() as usize).min(stops.len() - 2);
    lerp(stops[i], stops[i + 1], x - i as f32)
}

/// Champ sans problème signalé dans la composition du sol, et champ qu'on ne peut pas qualifier : terre brune du jeu / gris-vert sombre.
pub const SOIL_OK: u32 = 0x6f5238;
pub const UNKNOWN: u32 = 0x33403a;

// ---------------------------------------------------------------------------------------------------------------------------
// Composition du sol
// ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Cond {
    Plow,
    Stones,
    Weeds,
    Roll,
    Water,
}

/// Ordre de priorité quand plusieurs conditions s'appliquent au même champ (la première non masquée donne la couleur).
pub const COND_ORDER: [Cond; 5] = [Cond::Plow, Cond::Stones, Cond::Weeds, Cond::Roll, Cond::Water];

/// Ordre d'affichage de la légende : celui du jeu.
pub const COND_LEGEND: [Cond; 5] = [Cond::Weeds, Cond::Plow, Cond::Roll, Cond::Stones, Cond::Water];

pub fn cond_key(c: Cond) -> &'static str {
    match c {
        Cond::Plow => "plow",
        Cond::Stones => "stones",
        Cond::Weeds => "weeds",
        Cond::Roll => "roll",
        Cond::Water => "water",
    }
}

pub fn cond_label(lang: Lang, c: Cond) -> &'static str {
    let fr = lang == Lang::Fr;
    match c {
        Cond::Plow => if fr { "Doit être labouré" } else { "Needs plowing" },
        Cond::Stones => if fr { "Pierres" } else { "Stones" },
        Cond::Weeds => if fr { "Mauvaises herbes" } else { "Weeds" },
        Cond::Roll => if fr { "Doit être plombé" } else { "Needs rolling" },
        Cond::Water => if fr { "Arrosé" } else { "Irrigated" },
    }
}

/// Rampe des mauvaises herbes du jeu (vert clair -> brun), des stones (jaune -> rouge).
pub fn weed_stops() -> Vec<Color32> {
    [0x95e32b, 0x7ed029, 0x69bc24, 0x54a622, 0x733a1f].map(rgb).to_vec()
}
pub fn stone_stops() -> Vec<Color32> {
    [0xfff819, 0xff8b1c, 0xfd1f1c].map(rgb).to_vec()
}

pub fn cond_stops(c: Cond) -> Vec<Color32> {
    match c {
        Cond::Weeds => weed_stops(),
        Cond::Stones => stone_stops(),
        _ => Vec::new(),
    }
}

pub fn cond_applies(c: Cond, i: &FieldInfo) -> bool {
    let Some(s) = &i.soil else { return false };
    match c {
        Cond::Plow => s.plow < 0.5,
        Cond::Stones => s.stone > 0.05,
        Cond::Weeds => s.weeds_apply && s.weed_active >= 0.1,
        Cond::Roll => s.roller > 0.04,
        Cond::Water => s.water >= 0.5,
    }
}

pub fn cond_color(c: Cond, i: &FieldInfo) -> Color32 {
    let Some(s) = &i.soil else { return rgb(UNKNOWN) };
    match c {
        Cond::Plow => rgb(0xf43d3e),
        Cond::Roll => rgb(0x53befe),
        // le jeu utilise le même bleu pour les deux ; on le fonce pour « Arrosé » afin qu'un champ bleu ne soit pas ambigu
        Cond::Water => rgb(0x2a6fd6),
        Cond::Stones => ramp(&stone_stops(), s.stone / 3.0),
        Cond::Weeds => ramp(&weed_stops(), s.weed_active),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// Agriculture de précision
// ---------------------------------------------------------------------------------------------------------------------------

/// pH affichés par la légende du jeu (14 lignes ; le jeu saute 7,75) et leurs couleurs.
pub const PH_STOPS: [f32; 14] = [4.5, 4.75, 5.0, 5.25, 5.5, 5.75, 6.0, 6.25, 6.5, 6.75, 7.0, 7.25, 7.5, 8.0];
pub fn ph_colors() -> Vec<Color32> {
    [0xff3129, 0xff5828, 0xff8b24, 0xffc11f, 0xfff81a, 0xfffe1d, 0xf6fe23, 0xcaf034, 0x90e13f, 0x6fdd67, 0x44d67d, 0x15c0f7, 0x2e80de, 0x2f53c4].map(rgb).to_vec()
}

/// Azote : 0 à 220 kg/ha par pas de 20.
pub fn n_colors() -> Vec<Color32> {
    [0xff191b, 0xff3c1f, 0xff5c1e, 0xff7b1c, 0xffae1b, 0xffe019, 0xefdd17, 0xb2d822, 0x6fd331, 0x35cf3c, 0x1eb44b, 0x1a9460].map(rgb).to_vec()
}

/// Types de sol de Precision Farming : couleurs des légendes du jeu (1 sable glaiseux, 2 glaise sableuse, 3 glaise, 4 argile limoneuse).
pub fn soil_type_color(t: i64) -> Color32 {
    rgb(match t {
        1 => 0xfff046,
        2 => 0x85b178,
        3 => 0x9c8975,
        4 => 0x0f2630,
        _ => UNKNOWN,
    })
}

fn nearest(stops: &[f32], v: f32) -> usize {
    stops.iter().enumerate().min_by(|a, b| (a.1 - v).abs().partial_cmp(&(b.1 - v).abs()).unwrap()).map(|x| x.0).unwrap_or(0)
}

/// Palier d'azote (index 0..=11) le plus proche.
pub fn n_bin(n: f64) -> usize {
    ((n / 20.0).round() as i64).clamp(0, 11) as usize
}

pub fn ph_bin(ph: f64) -> usize {
    nearest(&PH_STOPS, ph as f32)
}

/// Couleur exacte (dégradé continu) pour le pH et l'azote : un champ à pH 6,1 se distingue d'un champ à 6,0.
fn ph_color(ph: f64) -> Color32 {
    let v = ph as f32;
    let i = PH_STOPS.iter().rposition(|s| *s <= v).unwrap_or(0).min(PH_STOPS.len() - 2);
    let t = ((v - PH_STOPS[i]) / (PH_STOPS[i + 1] - PH_STOPS[i])).clamp(0.0, 1.0);
    lerp(ph_colors()[i], ph_colors()[i + 1], t)
}

fn n_color(n: f64) -> Color32 {
    ramp(&n_colors(), (n / 220.0) as f32)
}

/// Rendement de la dernière récolte : 50 % à 125 % du rendement attendu, par pas de 12,5 pour la légende. Même dégradé rouge → vert que
/// l'azote (la légende du jeu utilise `gradient_red_green` pour les deux).
pub fn yield_bin(pct: f64) -> usize {
    (((pct - 50.0) / 12.5).round() as i64).clamp(0, 6) as usize
}

fn yield_color(pct: f64) -> Color32 {
    ramp(&n_colors(), ((pct - 50.0) / 75.0) as f32)
}

/// Taux de semis : faible / standard / élevé. Couleurs choisies par nous (non relevées sur le jeu) : bleus de plus en plus soutenus.
pub fn seed_color(rate: u8) -> Color32 {
    rgb(match rate {
        1 => 0x8fc7f0,
        2 => 0x4b97dc,
        _ => 0x2358a8,
    })
}

pub fn seed_name(lang: Lang, rate: u8) -> &'static str {
    match (rate, lang) {
        (1, Lang::Fr) => "Faible",
        (2, Lang::Fr) => "Standard",
        (_, Lang::Fr) => "Élevé",
        (1, Lang::En) => "Low",
        (2, Lang::En) => "Standard",
        (_, Lang::En) => "High",
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// Couleur d'un champ pour un filtre, et légendes
// ---------------------------------------------------------------------------------------------------------------------------

const TODO_NONE: u32 = 0x3d6b4b;
const TODO_KINDS: [crate::pages::todo::Kind; 8] = {
    use crate::pages::todo::Kind::*;
    [Contract, Withered, Harvest, Weeds, Nitrogen, Lime, Sow, Stones]
};

pub fn todo_key(k: crate::pages::todo::Kind) -> &'static str {
    use crate::pages::todo::Kind::*;
    match k {
        Contract => "contract",
        Withered => "withered",
        Harvest => "harvest",
        Weeds => "weeds",
        Nitrogen => "nitrogen",
        Lime => "lime",
        Sow => "sow",
        Stones => "stones",
    }
}

pub fn todo_color(k: crate::pages::todo::Kind) -> Color32 {
    use crate::pages::todo::Kind::*;
    rgb(match k {
        Contract => 0xff5d8f,
        Withered => 0x8d5a3b,
        Harvest => 0x4bd16b,
        Weeds => 0xff8c42,
        Nitrogen => 0xb06cff,
        Lime => 0xe0e0e0,
        Sow => 0xf2e05c,
        Stones => 0x8a8f98,
    })
}

/// (clé de légende, couleur) du champ pour un des filtres de ce module ; None = sans couleur (masqué, ou pas de donnée à montrer).
pub fn field_style(mode: Mode, i: &FieldInfo, hidden: &HashSet<String>) -> Option<(String, Color32)> {
    let keep = |key: String, c: Color32| if hidden.contains(&key) { None } else { Some((key, c)) };
    match mode {
        Mode::Soil => {
            if i.soil.is_none() {
                return keep("?".into(), rgb(UNKNOWN));
            }
            let applicable: Vec<Cond> = COND_ORDER.iter().copied().filter(|c| cond_applies(*c, i)).collect();
            if applicable.is_empty() {
                return Some(("ok".into(), rgb(SOIL_OK)));
            }
            applicable.into_iter().find(|c| !hidden.contains(cond_key(*c))).map(|c| (cond_key(c).to_string(), cond_color(c, i)))
        }
        Mode::Todo => {
            if !i.owned {
                return None;
            }
            match i.todo {
                Some(k) => keep(todo_key(k).into(), todo_color(k)),
                None => keep("none".into(), rgb(TODO_NONE)),
            }
        }
        Mode::Lands => {
            if i.selected {
                keep("selected".into(), rgb(0x5f9a1c))
            } else if i.owned {
                keep("own".into(), rgb(0x93c421))
            } else {
                keep("other".into(), rgb(0x3a434a))
            }
        }
        // rendement et taux de semis : valeurs enregistrées par le jeu lors de la récolte / du semis, lisibles sans analyse de sol
        Mode::PfYield => {
            if !i.owned {
                return None;
            }
            match i.pf.as_ref().and_then(|p| p.yield_pct) {
                Some(y) => keep(format!("y{}", yield_bin(y)), yield_color(y)),
                None => keep("?".into(), rgb(UNKNOWN)),
            }
        }
        Mode::PfSeed => {
            if !i.owned {
                return None;
            }
            match i.pf.as_ref().and_then(|p| p.seed_rate) {
                Some(r) => keep(format!("s{r}"), seed_color(r)),
                None => keep("?".into(), rgb(UNKNOWN)),
            }
        }
        Mode::PfSoil | Mode::PfPh | Mode::PfNitrogen => {
            // Precision Farming ne cartographie que tes champs analysés ; les autres restent sans couleur
            if !i.owned {
                return None;
            }
            let Some(pf) = i.pf.as_ref().filter(|p| p.analysed) else { return keep("?".into(), rgb(UNKNOWN)) };
            match mode {
                Mode::PfSoil => keep(pf.soil.to_string(), soil_type_color(pf.soil)),
                Mode::PfPh => keep(format!("ph{}", ph_bin(pf.ph)), ph_color(pf.ph)),
                _ => keep(format!("n{}", n_bin(pf.nitrogen)), n_color(pf.nitrogen)),
            }
        }
        _ => None,
    }
}

fn entry(key: String, label: String, color: Color32, stops: Vec<Color32>) -> LegendEntry {
    LegendEntry { key, label, color, count: 0, ha: 0.0, stops }
}

/// Lignes de légende du filtre, toutes présentes (même à 0 champ), avec le nombre de champs et la surface de chacune.
pub fn legend(lang: Lang, mode: Mode, shapes: &[FieldShape], infos: &HashMap<i64, FieldInfo>, include_others: bool) -> Vec<LegendEntry> {
    let fr = lang == Lang::Fr;
    let mut rows: Vec<LegendEntry> = match mode {
        Mode::Soil => {
            let mut v: Vec<LegendEntry> = COND_LEGEND
                .iter()
                .map(|c| {
                    let stops = cond_stops(*c);
                    let color = if stops.is_empty() { cond_color(*c, &FieldInfo { soil: Some(Default::default()), ..Default::default() }) } else { stops[stops.len() / 2] };
                    entry(cond_key(*c).to_string(), cond_label(lang, *c).to_string(), color, stops)
                })
                .collect();
            // les champs sans problème et ceux pas encore lus ont leur propre ligne (sinon leur couleur n'est expliquée nulle part)
            v.push(entry("ok".into(), (if fr { "Rien à signaler" } else { "Nothing to report" }).into(), rgb(SOIL_OK), vec![]));
            v.push(entry("?".into(), (if fr { "Pas encore lu" } else { "Not read yet" }).into(), rgb(UNKNOWN), vec![]));
            v
        }
        Mode::Todo => {
            let mut v: Vec<LegendEntry> = TODO_KINDS.iter().map(|k| entry(todo_key(*k).into(), super::todo::label(lang, *k).to_string(), todo_color(*k), vec![])).collect();
            v.push(entry("none".into(), (if fr { "Rien à faire" } else { "Nothing to do" }).into(), rgb(TODO_NONE), vec![]));
            v
        }
        Mode::Lands => vec![
            entry("other".into(), (if fr { "Non en votre possession" } else { "Not owned" }).into(), rgb(0x3a434a), vec![]),
            entry("selected".into(), (if fr { "Actuellement sélectionné" } else { "Currently selected" }).into(), rgb(0x5f9a1c), vec![]),
            entry("own".into(), (if fr { "Ma ferme" } else { "My farm" }).into(), rgb(0x93c421), vec![]),
        ],
        Mode::PfSoil => {
            let mut v: Vec<LegendEntry> = (1..=4).map(|t| entry(t.to_string(), super::fields::soil_name(lang, t).to_string(), soil_type_color(t), vec![])).collect();
            v.push(entry("?".into(), (if fr { "Non analysé" } else { "Not analysed" }).into(), rgb(UNKNOWN), vec![]));
            v
        }
        Mode::PfPh => {
            let cols = ph_colors();
            let mut v: Vec<LegendEntry> = PH_STOPS.iter().enumerate().map(|(i, p)| entry(format!("ph{i}"), fmt_dec(lang, *p as f64, 2), cols[i], vec![])).collect();
            v.push(entry("?".into(), (if fr { "Non analysé" } else { "Not analysed" }).into(), rgb(UNKNOWN), vec![]));
            v
        }
        Mode::PfNitrogen => {
            let cols = n_colors();
            let mut v: Vec<LegendEntry> = (0..12).map(|i| entry(format!("n{i}"), format!("{} kg/ha", i * 20), cols[i], vec![])).collect();
            v.push(entry("?".into(), (if fr { "Non analysé" } else { "Not analysed" }).into(), rgb(UNKNOWN), vec![]));
            v
        }
        Mode::PfYield => {
            let cols: Vec<Color32> = (0..7).map(|b| yield_color(50.0 + 12.5 * b as f64)).collect();
            let mut v: Vec<LegendEntry> = (0..7).map(|b| entry(format!("y{b}"), format!("{} %", fmt_dec(lang, 50.0 + 12.5 * b as f64, 1)), cols[b], vec![])).collect();
            v.push(entry("?".into(), (if fr { "Pas de récolte enregistrée" } else { "No harvest recorded" }).into(), rgb(UNKNOWN), vec![]));
            v
        }
        Mode::PfSeed => {
            let mut v: Vec<LegendEntry> = (1..=3u8).map(|r| entry(format!("s{r}"), seed_name(lang, r).to_string(), seed_color(r), vec![])).collect();
            v.push(entry("?".into(), (if fr { "Pas de semis enregistré" } else { "No sowing recorded" }).into(), rgb(UNKNOWN), vec![]));
            v
        }
        _ => Vec::new(),
    };
    for sh in shapes {
        let info = infos.get(&sh.farmland).cloned().unwrap_or_default();
        if !info.owned && !include_others && !matches!(mode, Mode::PfSoil | Mode::PfPh | Mode::PfNitrogen | Mode::PfYield | Mode::PfSeed) {
            continue;
        }
        let keys: Vec<String> = match mode {
            // une condition par ligne : un champ peut compter dans plusieurs lignes
            Mode::Soil => {
                let mut k: Vec<String> = COND_ORDER.iter().filter(|c| info.soil.is_some() && cond_applies(**c, &info)).map(|c| cond_key(*c).to_string()).collect();
                if k.is_empty() {
                    k.push(if info.soil.is_none() { "?" } else { "ok" }.to_string()); // aucun problème / pas encore lu
                }
                k
            }
            _ => field_style(mode, &info, &HashSet::new()).map(|(k, _)| k).into_iter().collect(),
        };
        for k in keys {
            if let Some(e) = rows.iter_mut().find(|e| e.key == k) {
                e.count += 1;
                e.ha += sh.area_ha;
            }
        }
    }
    rows
}

/// Phrase de l'infobulle d'un champ pour ce filtre.
pub fn summary(lang: Lang, mode: Mode, i: &FieldInfo) -> String {
    let fr = lang == Lang::Fr;
    match mode {
        Mode::Soil => {
            let l: Vec<&str> = COND_ORDER.iter().filter(|c| cond_applies(**c, i)).map(|c| cond_label(lang, *c)).collect();
            if i.soil.is_none() {
                (if fr { "pas encore lu" } else { "not read yet" }).to_string()
            } else if l.is_empty() {
                (if fr { "rien à signaler" } else { "nothing to report" }).to_string()
            } else {
                l.join(", ").to_lowercase()
            }
        }
        Mode::Todo => match i.todo {
            Some(k) => super::todo::label(lang, k).to_lowercase(),
            None => (if fr { "rien à faire" } else { "nothing to do" }).to_string(),
        },
        Mode::Lands => (if i.selected { if fr { "sélectionné" } else { "selected" } } else if i.owned { if fr { "ma ferme" } else { "my farm" } } else if fr { "pas à toi" } else { "not yours" }).to_string(),
        Mode::PfSoil | Mode::PfPh | Mode::PfNitrogen => match i.pf.as_ref().filter(|p| p.analysed) {
            None => (if fr { "non analysé" } else { "not analysed" }).to_string(),
            Some(p) => match mode {
                Mode::PfSoil => super::fields::soil_name(lang, p.soil).to_string(),
                Mode::PfPh => format!("pH {}", fmt_dec(lang, p.ph, 2)),
                _ => format!("{} kg/ha", p.nitrogen.round() as i64),
            },
        },
        Mode::PfYield => match i.pf.as_ref().and_then(|p| p.yield_pct) {
            None => (if fr { "pas de récolte enregistrée" } else { "no harvest recorded" }).to_string(),
            Some(y) => format!("{} % {}", fmt_dec(lang, y, 1), if fr { "du rendement attendu" } else { "of the expected yield" }),
        },
        Mode::PfSeed => match i.pf.as_ref().and_then(|p| p.seed_rate) {
            None => (if fr { "pas de semis enregistré" } else { "no sowing recorded" }).to_string(),
            Some(r) => format!("{} {}", if fr { "taux de semis" } else { "seeding rate" }, seed_name(lang, r).to_lowercase()),
        },
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::map::{PfInfo, SoilInfo};
    use super::*;

    fn info(soil: SoilInfo) -> FieldInfo {
        FieldInfo { known: true, owned: true, soil: Some(soil), ..Default::default() }
    }

    #[test]
    fn soil_conditions_follow_game_rules_and_priority() {
        let ok = SoilInfo { plow: 1.0, ..Default::default() };
        assert!(COND_ORDER.iter().all(|c| !cond_applies(*c, &info(ok.clone()))));
        let hidden = HashSet::new();
        assert_eq!(field_style(Mode::Soil, &info(ok.clone()), &hidden).unwrap().0, "ok");
        // labourage prioritaire sur le reste
        let both = SoilInfo { plow: 0.0, stone: 1.0, weeds_apply: true, weed_active: 0.9, ..Default::default() };
        assert_eq!(field_style(Mode::Soil, &info(both.clone()), &hidden).unwrap().0, "plow");
        // masquer « labourer » laisse la condition suivante
        let mut h = HashSet::new();
        h.insert("plow".to_string());
        assert_eq!(field_style(Mode::Soil, &info(both.clone()), &h).unwrap().0, "stones");
        h.insert("stones".to_string());
        h.insert("weeds".to_string());
        assert!(field_style(Mode::Soil, &info(both), &h).is_none(), "toutes les conditions masquées : plus de couleur");
        // les herbes d'une culture qui n'en plante pas ne comptent pas
        let grass = SoilInfo { plow: 1.0, weeds_apply: false, weed_active: 0.9, ..Default::default() };
        assert!(!cond_applies(Cond::Weeds, &info(grass)));
    }

    #[test]
    fn ramps_hit_the_measured_end_colours() {
        assert_eq!(ramp(&weed_stops(), 0.0), rgb(0x95e32b));
        assert_eq!(ramp(&weed_stops(), 1.0), rgb(0x733a1f));
        assert_eq!(ph_color(4.5), rgb(0xff3129));
        assert_eq!(ph_color(8.0), rgb(0x2f53c4));
        assert_eq!(ph_color(6.25), rgb(0xcaf034));
        assert_eq!(n_color(0.0), rgb(0xff191b));
        assert_eq!(n_color(220.0), rgb(0x1a9460));
        assert_eq!(n_bin(188.0), 9);
        assert_eq!(ph_bin(6.6), 8);
        assert_eq!(ph_bin(7.9), 13);
    }

    #[test]
    fn pf_modes_only_colour_analysed_own_fields() {
        let pf = |s: f64| FieldInfo { known: true, owned: true, pf: Some(PfInfo { nitrogen: 188.0, ph: 6.6, soil: 3, analysed: s >= 0.99, yield_pct: Some(108.5), yield_share: 1.0, seed_rate: Some(2) }), ..Default::default() };
        let h = HashSet::new();
        assert_eq!(field_style(Mode::PfSoil, &pf(1.0), &h).unwrap().1, soil_type_color(3));
        assert_eq!(field_style(Mode::PfPh, &pf(1.0), &h).unwrap().0, "ph8");
        assert_eq!(field_style(Mode::PfNitrogen, &pf(1.0), &h).unwrap().0, "n9");
        assert_eq!(field_style(Mode::PfPh, &pf(0.0), &h).unwrap().0, "?");
        // rendement et taux de semis : lisibles même si le sol n'est pas analysé
        assert_eq!(field_style(Mode::PfYield, &pf(0.0), &h).unwrap().0, "y5");
        assert_eq!(field_style(Mode::PfSeed, &pf(0.0), &h).unwrap().0, "s2");
        assert_eq!(yield_bin(50.0), 0);
        assert_eq!(yield_bin(125.0), 6);
        assert_eq!(yield_bin(100.0), 4);
        let none = FieldInfo { known: true, owned: true, pf: Some(PfInfo { nitrogen: 0.0, ph: 0.0, soil: 0, analysed: false, yield_pct: None, yield_share: 0.0, seed_rate: None }), ..Default::default() };
        assert_eq!(field_style(Mode::PfYield, &none, &h).unwrap().0, "?");
        assert_eq!(field_style(Mode::PfSeed, &none, &h).unwrap().0, "?");
        assert_eq!(summary(Lang::Fr, Mode::PfYield, &pf(1.0)), "108,5 % du rendement attendu");
        assert_eq!(summary(Lang::En, Mode::PfSeed, &pf(1.0)), "seeding rate standard");
        assert_eq!(ramp(&n_colors(), 0.0), rgb(0xff191b), "50 % = rouge");
        let other = FieldInfo { known: true, owned: false, ..Default::default() };
        assert!(field_style(Mode::PfPh, &other, &h).is_none(), "PF ne couvre pas les champs des autres");
    }

    #[test]
    fn lands_selected_beats_owned() {
        let h = HashSet::new();
        let mut i = FieldInfo { owned: true, known: true, ..Default::default() };
        assert_eq!(field_style(Mode::Lands, &i, &h).unwrap().0, "own");
        i.selected = true;
        assert_eq!(field_style(Mode::Lands, &i, &h).unwrap().0, "selected");
        let other = FieldInfo::default();
        assert_eq!(field_style(Mode::Lands, &other, &h).unwrap().0, "other");
    }
}
