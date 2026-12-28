//! Quantités et prix selon le réglage « Litres / Tonnes » (Auto = suit le mod « Litres en Tonnes » détecté par le mod Almanach).
//! Règle du mod, lue dans ses scripts : tonnes = litres × masse par litre pour les produits solides ; les liquides restent en litres.
use crate::data::{arr, f, s, Snapshot};
use crate::i18n::{fmt_dec, fmt_int, trf};
use crate::settings::{Lang, PriceMode, QtyMode, Settings};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Price {
    Per1000L,
    PerTonne,
    Per100Kg,
}

pub struct Units {
    tonnes: bool,
    price: Price,
    /// tonnes par litre, par type de produit (catalog.json)
    mass: HashMap<String, f64>,
}

/// Produits qui restent en litres même en mode tonnes (liste du mod « Litres en Tonnes »).
pub fn is_liquid(fill: &str) -> bool {
    matches!(
        fill,
        "WATER" | "DIESEL" | "DEF" | "MILK" | "GOATMILK" | "BUFFALOMILK" | "LIQUIDMANURE" | "DIGESTATE" | "LIQUIDFERTILIZER" | "HERBICIDE" | "LIQUIDSEEDTREATMENT"
    )
}

impl Units {
    pub fn new(snap: &Snapshot, settings: &Settings) -> Self {
        let mod_units = snap.data("rules").get("units");
        let mod_tonnes = mod_units.and_then(|u| u.get("litersToTonnes")).and_then(|v| v.as_bool()).unwrap_or(false);
        let mod_price_t = mod_units.and_then(|u| u.get("pricePerTonne")).and_then(|v| v.as_bool()).unwrap_or(true);
        let tonnes = match settings.qty {
            QtyMode::Auto => mod_tonnes,
            QtyMode::Liters => false,
            QtyMode::Tonnes => true,
        };
        let price = match settings.price {
            PriceMode::Per1000L => Price::Per1000L,
            PriceMode::PerTonne => Price::PerTonne,
            PriceMode::Per100Kg => Price::Per100Kg,
            PriceMode::Auto => {
                if !tonnes {
                    Price::Per1000L
                } else if mod_price_t {
                    Price::PerTonne
                } else {
                    Price::Per100Kg
                }
            }
        };
        let mass = arr(snap.data("catalog"), "fillTypes").iter().map(|ft| (s(ft, "name").to_string(), f(ft, "massPerLiter"))).filter(|(_, m)| *m > 0.0).collect();
        Self { tonnes, price, mass }
    }

    fn mass_of(&self, fill: &str) -> Option<f64> {
        if is_liquid(fill) {
            None
        } else {
            self.mass.get(fill).copied()
        }
    }

    /// « 48 200 L » ou « 38,6 t »
    pub fn qty(&self, lang: Lang, fill: &str, liters: f64) -> String {
        if self.tonnes {
            if let Some(m) = self.mass_of(fill) {
                return fmt_tonnes(lang, liters * m);
            }
        }
        format!("{} L", fmt_int(lang, liters))
    }

    /// Quantité sans unité de produit connu (somme de produits mélangés) : toujours en litres.
    pub fn liters(&self, lang: Lang, liters: f64) -> String {
        format!("{} L", fmt_int(lang, liters))
    }

    /// Quantité comparable d'un produit à l'autre, pour trier : tonnes si affichées en tonnes, sinon milliers de litres
    /// (un liquide reste en litres même en mode tonnes, et 1 000 L pèsent à peu près 1 t).
    pub fn qty_value(&self, fill: &str, liters: f64) -> f64 {
        match self.mass_of(fill) {
            Some(m) if self.tonnes => liters * m,
            _ => liters / 1000.0,
        }
    }

    /// Valeur numérique du prix dans l'unité AFFICHÉE (€/t, €/100 kg ou €/1 000 L) : à utiliser pour trier,
    /// car le prix au litre du jeu ne suit pas l'ordre du prix à la tonne (masse par litre différente selon le produit).
    pub fn price_value(&self, fill: &str, per_liter: f64) -> f64 {
        match (self.price, self.mass_of(fill)) {
            (Price::PerTonne, Some(m)) => per_liter / m,
            (Price::Per100Kg, Some(m)) => per_liter / m / 10.0,
            _ => per_liter * 1000.0,
        }
    }

    /// Prix du jeu (€ par litre) -> « 800 € / t », « 640 € / 1 000 L » ou « 80 € / 100 kg »
    pub fn price(&self, lang: Lang, fill: &str, per_liter: f64) -> String {
        let v = self.price_value(fill, per_liter);
        match (self.price, self.mass_of(fill)) {
            (Price::PerTonne, Some(_)) => format!("{} € / t", fmt_int(lang, v)),
            (Price::Per100Kg, Some(_)) => format!("{} € / 100 kg", fmt_dec(lang, v, 1)),
            _ => trf(lang, "units.per_1000l", &[("amount", &fmt_int(lang, v))]),
        }
    }
}

pub fn fmt_tonnes(lang: Lang, t: f64) -> String {
    if t >= 1000.0 {
        format!("{} t", fmt_int(lang, t))
    } else if t >= 100.0 {
        format!("{} t", fmt_dec(lang, t, 1))
    } else {
        format!("{} t", fmt_dec(lang, t, 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(tonnes: bool, price: Price) -> Units {
        let mut mass = HashMap::new();
        mass.insert("WHEAT".to_string(), 0.0008);
        mass.insert("MILK".to_string(), 0.001);
        Units { tonnes, price, mass }
    }

    #[test]
    fn solids_in_tonnes_liquids_stay_liters() {
        let u = units(true, Price::PerTonne);
        assert_eq!(u.qty(Lang::Fr, "WHEAT", 48200.0), "38,56 t");
        assert_eq!(u.qty(Lang::Fr, "MILK", 3476.0), "3 476 L");
        assert_eq!(u.qty(Lang::Fr, "UNKNOWN", 100.0), "100 L");
    }

    #[test]
    fn sort_value_follows_displayed_unit() {
        // seau léger (0,2 kg/L) à 3,7 €/L = 18 500 €/t ; blé (0,8 kg/L) à 0,64 €/L = 800 €/t ; jus (1 kg/L) à 58 €/L = 58 000 €/t
        let mut mass = HashMap::new();
        mass.insert("PAINT".to_string(), 0.0002);
        mass.insert("WHEAT".to_string(), 0.0008);
        mass.insert("JUICE".to_string(), 0.001);
        let u = Units { tonnes: true, price: Price::PerTonne, mass };
        // au litre : le jus (58) > le seau (3,7) ; à la tonne : le jus (58 000) > le seau (18 500) > le blé (800)
        assert!(u.price_value("JUICE", 58.0) > u.price_value("PAINT", 3.7));
        assert!(u.price_value("PAINT", 3.7) > u.price_value("WHEAT", 0.64));
        // un produit lourd peut dépasser en €/L mais pas en €/t : l'ordre doit suivre l'unité affichée
        assert!(u.price_value("PAINT", 0.5) > u.price_value("JUICE", 1.0)); // 2 500 €/t > 1 000 €/t alors que 0,5 €/L < 1 €/L
        assert_eq!(u.price(Lang::Fr, "PAINT", 3.7), "18 500 € / t");
    }

    #[test]
    fn prices_follow_the_mode() {
        // blé : 0,64 €/L et 0,8 kg/L -> 800 €/t = 640 €/1000 L = 80 €/100 kg
        assert_eq!(units(true, Price::PerTonne).price(Lang::Fr, "WHEAT", 0.64), "800 € / t");
        assert_eq!(units(false, Price::Per1000L).price(Lang::Fr, "WHEAT", 0.64), "640 € / 1 000 L");
        assert_eq!(units(true, Price::Per100Kg).price(Lang::Fr, "WHEAT", 0.64), "80,0 € / 100 kg");
        // un liquide garde le prix aux 1000 L même en mode tonne
        assert_eq!(units(true, Price::PerTonne).price(Lang::Fr, "MILK", 1.12), "1 120 € / 1 000 L");
    }
}
