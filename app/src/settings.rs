//! Réglages de l'app (langue, unités, dossier des données), enregistrés dans %APPDATA%\Almanach\settings.json.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Lang {
    Fr,
    En,
}

/// Affichage des quantités : Auto suit le mod « Litres en Tonnes » (lu dans rules.json).
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum QtyMode {
    Auto,
    Liters,
    Tonnes,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum PriceMode {
    Auto,
    Per1000L,
    PerTonne,
    Per100Kg,
}

/// Règles d'alerte : activées ou non, avec leurs seuils.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Rules {
    pub harvest: bool,
    pub ph: bool,
    pub ph_min: f64,
    pub weeds: bool,
    /// part du champ (en %) couverte de mauvaises herbes vivantes au-delà de laquelle on alerte
    pub weeds_pct: f64,
    pub food: bool,
    pub food_min: f64,
    pub straw: bool,
    pub straw_min: f64,
    pub contract: bool,
    pub contract_hours: f64,
    pub fuel: bool,
    pub fuel_min: f64,
    pub silo: bool,
    pub silo_max: f64,
    /// chaîne de production activée mais arrêtée (matière manquante ou sortie pleine)
    pub production: bool,
    /// stock d'une matière d'entrée (d'une chaîne activée) sous ce pourcentage de la capacité
    pub prod_in: bool,
    pub prod_in_min: f64,
    /// place restante d'une sortie sous ce pourcentage de la capacité
    pub prod_out: bool,
    pub prod_out_free: f64,
    /// prêts (mod « Bank And Credit ») : le solde ne couvre pas le prochain prélèvement, avec une marge en %
    pub loan_due: bool,
    pub loan_margin: f64,
    /// grande demande chez un acheteur pour un produit que tu as en stock
    pub demand: bool,
    /// silo-couloir (ensilage, compost) dont la fermentation est terminée : prêt à ouvrir
    pub bunker: bool,
    /// pluie annoncée dans les prochaines heures alors que des champs sont prêts à être récoltés
    pub rain: bool,
    /// l'averse doit commencer dans moins de N heures
    pub rain_hours: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            harvest: true,
            ph: true,
            ph_min: 6.3,
            weeds: true,
            weeds_pct: 20.0,
            food: true,
            food_min: 30.0,
            straw: true,
            straw_min: 20.0,
            contract: true,
            contract_hours: 12.0,
            fuel: false,
            fuel_min: 15.0,
            silo: true,
            silo_max: 90.0,
            production: true,
            prod_in: true,
            prod_in_min: 15.0,
            prod_out: true,
            prod_out_free: 10.0,
            loan_due: true,
            loan_margin: 20.0,
            demand: true,
            bunker: true,
            rain: true,
            rain_hours: 8.0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub qty: QtyMode,
    pub price: PriceMode,
    /// Dossier des JSON du mod ; vide = dossier par défaut de FS25.
    pub data_dir: String,
    pub rules: Rules,
    /// Notifications Windows pour les nouvelles alertes
    pub notify: bool,
    /// ... seulement les alertes graves (rouge)
    pub notify_critical_only: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { lang: Lang::Fr, qty: QtyMode::Auto, price: PriceMode::Auto, data_dir: String::new(), rules: Rules::default(), notify: true, notify_critical_only: false }
    }
}

fn settings_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
    })?;
    Some(base.join("Almanach").join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        settings_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = settings_path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(s) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(p, s);
            }
        }
    }

    /// Dossier où le mod Almanach écrit ses JSON (`FS25_Almanach`). Avant la 1.1.0 le mod s'appelait
    /// `FS25_FarmExport` : si seul l'ancien dossier existe, on le lit encore.
    pub fn resolved_data_dir(&self) -> PathBuf {
        if !self.data_dir.trim().is_empty() {
            return PathBuf::from(self.data_dir.trim());
        }
        if let Some(p) = std::env::var_os("ALMANACH_DATA") {
            return PathBuf::from(p);
        }
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        let candidates = [home.join("Documents"), home.join("OneDrive").join("Documents"), home.join("OneDrive").join("Documenti")];
        let with = |root: &PathBuf, name: &str| {
            let mut p = root.clone();
            for t in ["My Games", "FarmingSimulator2025", "modSettings", name] {
                p = p.join(t);
            }
            p
        };
        for name in ["FS25_Almanach", "FS25_FarmExport"] {
            for c in &candidates {
                let p = with(c, name);
                if p.is_dir() {
                    return p;
                }
            }
        }
        with(&home.join("Documents"), "FS25_Almanach")
    }
}
