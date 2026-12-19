//! Météo heure par heure (prévisions du jeu, `farm.weather.hourly`) : phases, fin de la pluie, retour du soleil.
//! Logique pure, sans interface : l'écran Ferme et l'écran À faire s'en servent.

use crate::data::{arr, f, s, Snapshot};
use serde_json::Value;

/// Un créneau d'une heure. `ahead` = nombre d'heures avant ce créneau (0 = maintenant).
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub ahead: i64,
    /// heure d'horloge du jeu (0..23), arrondie à l'heure la plus proche
    pub hour: i64,
    pub ty: String,
    pub temp: f64,
    pub wind: f64,
}

/// Plage de créneaux consécutifs de même temps.
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    pub ty: String,
    pub from_ahead: i64,
    /// heure d'horloge du début
    pub from_hour: i64,
    /// premier créneau APRÈS la phase (None = la phase dure jusqu'à la fin des prévisions)
    pub to_ahead: Option<i64>,
    pub to_hour: Option<i64>,
    pub hours: i64,
}

pub fn is_wet(ty: &str) -> bool {
    matches!(ty, "RAIN" | "SNOW" | "HAIL")
}

pub fn is_sunny(ty: &str) -> bool {
    matches!(ty, "SUN" | "PARTIALLY_CLOUDY")
}

pub fn slots_of(w: &Value) -> Vec<Slot> {
    arr(w, "hourly")
        .iter()
        .enumerate()
        .map(|(i, h)| Slot {
            ahead: i as i64,
            hour: ((f(h, "timeMs") / 3_600_000.0).round() as i64).rem_euclid(24),
            ty: s(h, "type").to_string(),
            temp: f(h, "temperature"),
            wind: f(h, "windSpeed"),
        })
        .collect()
}

pub fn slots(snap: &Snapshot) -> Vec<Slot> {
    slots_of(snap.data("farm").get("weather").unwrap_or(&Value::Null))
}

/// Regroupe les créneaux consécutifs de même type.
pub fn phases(slots: &[Slot]) -> Vec<Phase> {
    let mut out: Vec<Phase> = Vec::new();
    let mut i = 0;
    while i < slots.len() {
        let mut j = i;
        while j + 1 < slots.len() && slots[j + 1].ty == slots[i].ty {
            j += 1;
        }
        out.push(Phase {
            ty: slots[i].ty.clone(),
            from_ahead: slots[i].ahead,
            from_hour: slots[i].hour,
            to_ahead: slots.get(j + 1).map(|x| x.ahead),
            to_hour: slots.get(j + 1).map(|x| x.hour),
            hours: (j - i + 1) as i64,
        });
        i = j + 1;
    }
    out
}

/// Résumé des prochaines heures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outlook {
    /// la pluie / neige tombe maintenant
    pub wet_now: bool,
    /// (heures avant, heure d'horloge) de la fin de la pluie en cours
    pub dry_at: Option<(i64, i64)>,
    /// (heures avant, heure d'horloge) de la prochaine averse, si ce n'est pas maintenant
    pub rain_at: Option<(i64, i64)>,
    /// durée de la prochaine averse (heures consécutives)
    pub rain_len: Option<i64>,
    /// (heures avant, heure d'horloge) du premier créneau ensoleillé (soleil ou éclaircies), s'il ne fait pas beau maintenant
    pub sun_at: Option<(i64, i64)>,
    /// il fait déjà beau maintenant
    pub sunny_now: bool,
    /// heures couvertes par les prévisions (0 = pas de prévisions horaires)
    pub span: i64,
}

pub fn outlook(slots: &[Slot]) -> Outlook {
    let mut o = Outlook { span: slots.len() as i64, ..Default::default() };
    let Some(first) = slots.first() else { return o };
    o.wet_now = is_wet(&first.ty);
    o.sunny_now = is_sunny(&first.ty);
    if o.wet_now {
        if let Some(x) = slots.iter().find(|x| !is_wet(&x.ty)) {
            o.dry_at = Some((x.ahead, x.hour));
        }
    } else if let Some(x) = slots.iter().find(|x| is_wet(&x.ty)) {
        o.rain_at = Some((x.ahead, x.hour));
        o.rain_len = Some(slots[x.ahead as usize..].iter().take_while(|y| is_wet(&y.ty)).count() as i64);
    }
    if !o.sunny_now {
        if let Some(x) = slots.iter().find(|x| is_sunny(&x.ty)) {
            o.sun_at = Some((x.ahead, x.hour));
        }
    }
    o
}

/// Heures (0..23) pluvieuses des prochains créneaux, sans doublon, dans l'ordre.
pub fn wet_hours(slots: &[Slot]) -> Vec<i64> {
    let mut v: Vec<i64> = Vec::new();
    for x in slots.iter().filter(|x| is_wet(&x.ty)) {
        if !v.contains(&x.hour) {
            v.push(x.hour);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(list: &[(&str, i64)]) -> Vec<Slot> {
        list.iter().enumerate().map(|(i, (ty, hour))| Slot { ahead: i as i64, hour: *hour, ty: ty.to_string(), temp: 20.0, wind: 10.0 }).collect()
    }

    #[test]
    fn rain_now_then_clouds_then_sun() {
        // 13 h pluie, 14-20 h nuageux, 21-22 h pluie, 23 h soleil (données réelles du 12 déc.)
        let mut l: Vec<(&str, i64)> = vec![("RAIN", 13)];
        l.extend((14..=20).map(|h| ("CLOUDY", h)));
        l.extend([("RAIN", 21), ("RAIN", 22)]);
        l.extend([("SUN", 23), ("SUN", 0), ("SUN", 1)]);
        let sl = mk(&l);
        let o = outlook(&sl);
        assert!(o.wet_now && !o.sunny_now);
        assert_eq!(o.dry_at, Some((1, 14)));
        assert_eq!(o.sun_at, Some((10, 23)));
        assert_eq!(o.rain_at, None);
        let ph = phases(&sl);
        assert_eq!(ph.len(), 4);
        assert_eq!((ph[0].ty.as_str(), ph[0].hours, ph[0].to_hour), ("RAIN", 1, Some(14)));
        assert_eq!((ph[1].ty.as_str(), ph[1].hours, ph[1].to_hour), ("CLOUDY", 7, Some(21)));
        assert_eq!((ph[3].ty.as_str(), ph[3].to_ahead), ("SUN", None));
        assert_eq!(wet_hours(&sl), vec![13, 21, 22]);
    }

    #[test]
    fn dry_now_rain_later() {
        let sl = mk(&[("SUN", 10), ("SUN", 11), ("RAIN", 12), ("RAIN", 13), ("CLOUDY", 14)]);
        let o = outlook(&sl);
        assert!(o.sunny_now && !o.wet_now);
        assert_eq!(o.rain_at, Some((2, 12)));
        assert_eq!(o.rain_len, Some(2));
        assert_eq!(o.sun_at, None);
    }

    #[test]
    fn hail_counts_as_wet() {
        // export réel du 19 déc. : nuageux, grêle aux créneaux 15 h 30 / 16 h 30 (annoncés 16 h et 17 h), puis soleil
        let sl = mk(&[("CLOUDY", 14), ("HAIL", 16), ("HAIL", 17), ("SUN", 18)]);
        let o = outlook(&sl);
        assert!(!o.wet_now);
        assert_eq!(o.rain_at, Some((1, 16)));
        assert_eq!(o.rain_len, Some(2));
        assert_eq!(wet_hours(&sl), vec![16, 17]);
        assert!(outlook(&sl[1..]).wet_now);
    }

    #[test]
    fn empty_forecast() {
        assert_eq!(outlook(&[]).span, 0);
        assert!(phases(&[]).is_empty());
    }
}
