//! Textes de l'interface, français et anglais.
use crate::settings::Lang;

pub fn t(lang: Lang, key: &str) -> &'static str {
    let (fr, en) = match key {
        "nav.farm" => ("Ferme", "Farm"),
        "nav.todo" => ("À faire", "To do"),
        "nav.map" => ("Carte", "Map"),
        "nav.vehicles" => ("Véhicules", "Vehicles"),
        "nav.fields" => ("Champs", "Fields"),
        "nav.storage" => ("Stockage", "Storage"),
        "nav.productions" => ("Productions", "Productions"),
        "nav.animals" => ("Animaux", "Animals"),
        "nav.market" => ("Marché", "Market"),
        "nav.finances" => ("Finances", "Finances"),
        "nav.contracts" => ("Contrats", "Contracts"),
        "nav.alerts" => ("Alertes", "Alerts"),
        "nav.settings" => ("Paramètres", "Settings"),
        "status.connected" => ("Jeu connecté", "Game connected"),
        "status.waiting" => ("En attente du jeu", "Waiting for the game"),
        "status.stale" => ("Jeu fermé ou en pause", "Game closed or paused"),
        "status.no_data" => ("Aucune donnée trouvée", "No data found"),
        "status.ago" => ("Données il y a", "Data"),
        "top.money" => ("Argent", "Money"),
        "farm.title_sub" => ("Vue d'ensemble de la ferme", "Farm overview"),
        "kpi.money" => ("Argent", "Money"),
        "kpi.fields_ready" => ("Champs prêts à récolter", "Fields ready to harvest"),
        "kpi.productions" => ("Productions en marche", "Productions running"),
        "kpi.contracts" => ("Contrats disponibles", "Available contracts"),
        "kpi.loan" => ("Prêt", "Loan"),
        "kpi.upkeep" => ("Entretien des bâtiments", "Property upkeep"),
        "watch.title" => ("À surveiller", "Watch list"),
        "watch.none" => ("Rien à signaler.", "Nothing to report."),
        "machines.title" => ("Machines en service", "Machines in use"),
        "machines.none" => ("Aucune machine en service.", "No machine in use."),
        "weather.title" => ("Météo", "Weather"),
        "weather.wind" => ("Vent", "Wind"),
        "settings.title" => ("Paramètres", "Settings"),
        "settings.language" => ("Langue", "Language"),
        "settings.qty" => ("Quantités", "Quantities"),
        "settings.price" => ("Prix", "Prices"),
        "settings.dir" => ("Dossier des données du mod", "Mod data folder"),
        "settings.dir_hint" => ("Laisser vide pour le dossier par défaut de FS25.", "Leave empty for the default FS25 folder."),
        "qty.auto" => ("Auto", "Auto"),
        "qty.liters" => ("Litres", "Liters"),
        "qty.tonnes" => ("Tonnes", "Tonnes"),
        "price.1000l" => ("1 000 L", "1,000 L"),
        "price.tonne" => ("1 tonne", "1 tonne"),
        "price.100kg" => ("100 kg", "100 kg"),
        "coming" => ("Cet écran arrive bientôt.", "This screen is coming soon."),
        "kpi.since_open" => ("depuis l'ouverture", "since opening"),
        "kpi.loan_max" => ("maximum autorisé", "maximum allowed"),
        "kpi.area" => ("Surface cultivable", "Farmland area"),
        "kpi.fields" => ("champs", "fields"),
        "kpi.parcels" => ("parcelles", "parcels"),
        "kpi.per_day" => ("/jour", "/day"),
        "kpi.buildings" => ("bâtiments", "buildings"),
        "chart.money" => ("Argent — 30 derniers jours", "Money — last 30 days"),
        "watch.more" => ("autres alertes", "more alerts"),
        "contracts.title" => ("Contrats en cours", "Contracts in progress"),
        "contracts.accepted" => ("acceptés", "accepted"),
        "contracts.none" => ("Aucun contrat accepté.", "No accepted contract."),
        "contracts.rental" => ("Location", "Rental"),
        "contracts.no_rental" => ("Sans location", "No rental"),
        "contracts.left" => ("restantes", "left"),
        "field" => ("champ", "field"),
        "machines.ai" => ("Ouvrier IA", "AI worker"),
        "machines.driven" => ("Conduit", "Driven"),
        "machines.engine" => ("Moteur allumé", "Engine on"),
        "machines.battery" => ("batterie", "battery"),
        "machines.methane" => ("méthane", "methane"),
        "machines.fuel" => ("carburant", "fuel"),
        "alert.harvest" => ("prêt à récolter", "ready to harvest"),
        "alert.ph" => ("pH bas", "Low pH"),
        "alert.weeds" => ("Mauvaises herbes", "Weeds"),
        "alert.food" => ("nourriture basse", "food running low"),
        "alert.water" => ("eau basse", "water running low"),
        "alert.straw" => ("paille basse", "straw running low"),
        "alert.contract" => ("expire bientôt", "expires soon"),
        "alert.fuel" => ("carburant bas", "fuel low"),
        _ => (key_static(key), key_static(key)),
    };
    match lang {
        Lang::Fr => fr,
        Lang::En => en,
    }
}

fn key_static(_k: &str) -> &'static str {
    "?"
}

/// 1234567.8 -> « 1 234 568 » (fr) / « 1,234,568 » (en)
pub fn fmt_int(lang: Lang, v: f64) -> String {
    let neg = v < 0.0;
    let n = v.abs().round() as u64;
    let digits = n.to_string();
    let sep = if lang == Lang::Fr { ' ' } else { ',' };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

pub fn fmt_dec(lang: Lang, v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    if lang == Lang::Fr {
        s.replace('.', ",")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        assert_eq!(fmt_int(Lang::Fr, 1234567.8), "1 234 568");
        assert_eq!(fmt_int(Lang::En, -171818.19), "-171,818");
        assert_eq!(fmt_dec(Lang::Fr, 6.6, 1), "6,6");
    }
    #[test]
    fn keys_exist() {
        assert_eq!(t(Lang::Fr, "nav.farm"), "Ferme");
        assert_eq!(t(Lang::En, "nav.farm"), "Farm");
    }
}
