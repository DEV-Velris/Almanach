//! Réglages de l'app (langue, unités, dossier des données), enregistrés dans %APPDATA%\Almanach\settings.json.
use serde::{Deserialize, Serialize};
use eframe::egui::Color32;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Lang {
    Fr,
    En,
    Pl,
}

impl Lang {
    /// Toutes les langues, dans l'ordre du sélecteur.
    pub const ALL: [Lang; 3] = [Lang::Fr, Lang::En, Lang::Pl];

    /// Le code passé par l'installeur (`--set-lang`), qui est aussi le nom du fichier de langue.
    fn from_code(code: &str) -> Option<Lang> {
        match code {
            "fr" => Some(Lang::Fr),
            "en" => Some(Lang::En),
            "pl" => Some(Lang::Pl),
            _ => None,
        }
    }

    /// La langue d'un identifiant de langue Windows : français (toutes variantes) ou polonais, anglais sinon.
    fn for_windows(id: Option<u16>) -> Lang {
        match id.map(|i| i & 0x3ff) {
            Some(0x0c) => Lang::Fr,
            Some(0x15) => Lang::Pl,
            _ => Lang::En,
        }
    }
}

/// Appel de l'installeur à la première installation : `--set-lang fr|en|pl`. `None` si ce n'est pas cette commande.
pub fn cli(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<i32> {
    if args.next()?.to_str()? != "--set-lang" {
        return None;
    }
    let code = args.next();
    Some(match settings_path() {
        Some(path) => set_lang_at(&path, code.as_deref().and_then(|c| c.to_str()).unwrap_or("")),
        None => 4,
    })
}

/// 0 = enregistré ; 4 = code inconnu ou écriture impossible (les mêmes codes que la pose du mod).
fn set_lang_at(path: &std::path::Path, code: &str) -> i32 {
    let Some(lang) = Lang::from_code(code) else { return 4 };
    let settings = Settings { lang, ..Settings::load_from(path) };
    if settings.save_to(path).is_ok() {
        0
    } else {
        4
    }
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

/// D'où viennent les données : le mod pendant la partie, ou une sauvegarde lue directement. Choisi par le joueur, jamais deviné.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Source {
    Mod,
    Save,
    /// une sauvegarde aussi, mais lue sur un serveur (`remote.rs`)
    Server,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Protocol {
    Sftp,
    Ftps,
    /// en clair, mot de passe compris
    Ftp,
}

/// Le serveur dont on lit la sauvegarde. Son mot de passe n'est jamais ici : il est dans le gestionnaire d'identifiants (`secret.rs`).
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Server {
    pub protocol: Protocol,
    pub host: String,
    /// 0 = celui du protocole
    pub port: u16,
    pub user: String,
    /// dossier où sont les `savegameN` ; vide = celui où la connexion arrive
    pub folder: String,
    /// numéro de la sauvegarde suivie ; 0 = pas encore choisie
    pub slot: u32,
    /// case « Retenir le mot de passe »
    pub remember: bool,
}

impl Default for Server {
    fn default() -> Self {
        Self { protocol: Protocol::Sftp, host: String::new(), port: 0, user: String::new(), folder: String::new(), slot: 0, remember: true }
    }
}

/// Règles d'alerte : activées ou non, avec leurs seuils.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Rules {
    pub harvest: bool,
    pub ph: bool,
    /// écart toléré sous le pH optimal du sol (Precision Farming avance par pas de 0,125)
    pub ph_margin: f64,
    pub weeds: bool,
    /// part du champ (en %) couverte de mauvaises herbes vivantes au-delà de laquelle on alerte
    pub weeds_pct: f64,
    /// stade le plus petit compté pour l'alerte : 3 petites, 4 moyennes, 5 grandes, 6 affaiblies
    pub weeds_min_stage: u8,
    /// signaler aussi les herbes des champs récoltés ou vides
    pub weeds_idle: bool,
    pub food: bool,
    pub food_min: f64,
    pub straw: bool,
    pub straw_min: f64,
    /// eau d'un bâtiment sans abreuvoir automatique (cuve à remplir à la main) sous ce pourcentage de la capacité
    pub water: bool,
    pub water_min: f64,
    /// nourriture ou eau (cuve manuelle) d'un bâtiment qui tient moins de N jours au rythme de consommation du jeu (mod 1.3.4+)
    pub days_left: bool,
    pub days_min: f64,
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

impl Rules {
    /// Part (0..1) du champ comptée pour l'alerte herbes : stades vivants >= `weeds_min_stage`.
    pub fn weeds_share(&self, w: &crate::alerts::Weeds) -> f64 {
        w.active_from(self.weeds_min_stage)
    }

    /// pH trop bas : plus de `ph_margin` sous la cible du sol (`alerts::ph_target`).
    pub fn ph_low(&self, ph: f64, target: Option<f64>) -> bool {
        ph > 0.0 && target.map(|t| ph < t - self.ph_margin).unwrap_or(false)
    }

    /// Le champ dépasse le seuil d'alerte (part du champ ET stade minimum).
    pub fn weeds_hit(&self, w: &crate::alerts::Weeds) -> bool {
        self.weeds_share(w) >= self.weeds_pct / 100.0
    }

    /// Les herbes de ce champ sont à signaler : seuil dépassé, et champ en culture sauf si `weeds_idle`.
    pub fn weeds_warn(&self, field: &serde_json::Value, w: &crate::alerts::Weeds) -> bool {
        self.weeds_hit(w) && (self.weeds_idle || !crate::alerts::is_idle(field))
    }
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            harvest: true,
            ph: true,
            ph_margin: 0.2,
            weeds: true,
            weeds_pct: 20.0,
            weeds_min_stage: 3,
            weeds_idle: false,
            food: true,
            food_min: 30.0,
            straw: true,
            straw_min: 20.0,
            water: true,
            water_min: 20.0,
            days_left: true,
            days_min: 1.0,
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

/// Thème de l'interface : un préréglage de départ, et les couleurs que le joueur a changées par-dessus.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct ThemeSettings {
    /// « forest » (d'origine), « night », « charcoal » ou « light » ; un identifiant inconnu donne « forest »
    pub preset: String,
    /// couleurs choisies, par-dessus le préréglage : nom (voir `theme::BASE_KEYS` et `DERIVED_KEYS`) -> « #rrggbb »
    pub custom: BTreeMap<String, String>,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self { preset: "forest".into(), custom: BTreeMap::new() }
    }
}

impl ThemeSettings {
    /// La palette à afficher : le préréglage, puis les couleurs choisies. Quand une des quatre couleurs de base dont les autres se
    /// déduisent (fond, panneau, texte, texte atténué) est changée, `panel2`, `hover`, `border` et `faint` sont recalculées ;
    /// celles que le joueur a réglées lui-même (« Avancé ») passent en dernier et l'emportent. Une valeur illisible est ignorée.
    pub fn palette(&self) -> crate::theme::Palette {
        use crate::theme::{from_hex, Palette, BASE_KEYS, DERIVED_KEYS};
        let mut p = Palette::preset(&self.preset);
        let mut shifts_derived = false;
        for key in BASE_KEYS {
            if let Some(c) = self.custom.get(key).and_then(|h| from_hex(h)) {
                p.set(key, c);
                shifts_derived |= matches!(key, "bg" | "panel" | "text" | "muted");
            }
        }
        if shifts_derived {
            p.derive();
        }
        for key in DERIVED_KEYS {
            if let Some(c) = self.custom.get(key).and_then(|h| from_hex(h)) {
                p.set(key, c);
            }
        }
        p
    }
}

/// Présence Discord (`discord.rs`) : rien n'est affiché tant que le joueur ne l'active pas.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Discord {
    pub enabled: bool,
    /// ne garder que le bouton « Découvrir Almanach »
    pub hide_second: bool,
    /// second bouton du joueur : utilisé si le texte et l'adresse sont tous deux valables
    pub label: String,
    pub url: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub qty: QtyMode,
    pub price: PriceMode,
    /// Dossier des JSON du mod ; vide = dossier par défaut de FS25.
    pub data_dir: String,
    pub source: Source,
    /// Sauvegarde à lire (dossier ou zip) quand `source` vaut `Save` ; vide = pas encore choisie.
    pub save_path: String,
    /// Ferme du joueur dans les sauvegardes qui en ont plusieurs : identité de la partie (`save::Info::id`) -> numéro de ferme.
    pub save_farms: BTreeMap<String, i64>,
    pub server: Server,
    /// Clés SSH acceptées par le joueur : machine (`Server::key_id`) -> empreinte.
    pub server_keys: BTreeMap<String, String>,
    /// Dossier d'installation du jeu, pour les fiches des véhicules (source « sauvegarde ») ; vide = cherché.
    pub game_dir: String,
    pub rules: Rules,
    /// Notifications Windows pour les nouvelles alertes
    pub notify: bool,
    /// ... seulement les alertes graves (rouge)
    pub notify_critical_only: bool,
    pub theme: ThemeSettings,
    /// chercher une nouvelle version à l'ouverture
    pub check_updates: bool,
    pub discord: Discord,
    /// où et comment la fenêtre était à la fermeture (`window.rs`)
    pub window: Option<crate::window::Place>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { lang: Lang::Fr, qty: QtyMode::Auto, price: PriceMode::Auto, data_dir: String::new(), source: Source::Mod, save_path: String::new(), save_farms: BTreeMap::new(), server: Server::default(), server_keys: BTreeMap::new(), game_dir: String::new(), rules: Rules::default(), notify: true, notify_critical_only: false, theme: ThemeSettings::default(), check_updates: true, discord: Discord::default(), window: None }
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
        settings_path().map_or_else(Self::first_run, |p| Self::load_from(&p))
    }

    fn load_from(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(Self::first_run)
    }

    /// Aucun réglage enregistré : la langue suit celle de Windows.
    fn first_run() -> Self {
        Self { lang: Lang::for_windows(system_language()), ..Self::default() }
    }

    pub fn save(&self) {
        if let Some(p) = settings_path() {
            let _ = self.save_to(&p);
        }
    }

    /// Écrit à côté puis renomme : une coupure pendant l'écriture laisse l'ancien fichier intact.
    fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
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
        data_dir_in(known_documents(), &home_dir())
    }
}

/// Langue d'affichage de Windows (celle que l'installeur propose aussi).
#[cfg(windows)]
fn system_language() -> Option<u16> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: fonction sans argument, qui ne peut pas échouer.
    Some(unsafe { GetUserDefaultUILanguage() })
}

#[cfg(not(windows))]
fn system_language() -> Option<u16> {
    None
}

/// Emplacements possibles du dossier de FS25 (réglages, sauvegardes), sans doublon : le Documents déclaré par Windows
/// (déplaçable) d'abord, puis les habituels.
fn game_dirs_in(documents: Option<PathBuf>, home: &std::path::Path) -> Vec<PathBuf> {
    let usual = home.join("Documents");
    let preferred = documents.unwrap_or_else(|| usual.clone());
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in [preferred, usual, home.join("OneDrive").join("Documents"), home.join("OneDrive").join("Documenti")] {
        let dir = root.join("My Games").join("FarmingSimulator2025");
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

pub fn game_dirs() -> Vec<PathBuf> {
    game_dirs_in(known_documents(), &home_dir())
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// Le premier dossier du mod qui existe ; à défaut, celui où il écrirait.
fn data_dir_in(documents: Option<PathBuf>, home: &std::path::Path) -> PathBuf {
    let candidates = game_dirs_in(documents, home);
    let with = |game: &std::path::Path, name: &str| game.join("modSettings").join(name);
    for name in ["FS25_Almanach", "FS25_FarmExport"] {
        for c in &candidates {
            let p = with(c, name);
            if p.is_dir() {
                return p;
            }
        }
    }
    with(&candidates[0], "FS25_Almanach")
}

/// Le dossier Documents de l'utilisateur, tel que Windows le déclare (le même que celui où le jeu écrit).
#[cfg(windows)]
fn known_documents() -> Option<PathBuf> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    // FOLDERID_Documents
    const DOCUMENTS: Guid = Guid(0xFDD39AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7]);
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: *mut c_void, path: *mut *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoTaskMemFree(memory: *mut c_void);
    }
    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: en cas de succès, `raw` est une chaîne UTF-16 terminée par zéro ; Windows demande de la libérer dans tous les cas.
    unsafe {
        let found = SHGetKnownFolderPath(&DOCUMENTS, 0, std::ptr::null_mut(), &mut raw) >= 0 && !raw.is_null();
        let path = found.then(|| {
            let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(raw, len)))
        });
        CoTaskMemFree(raw.cast());
        path
    }
}

#[cfg(not(windows))]
fn known_documents() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{contrast, from_hex, to_hex, Palette, BASE_KEYS, DERIVED_KEYS, PRESETS};

    #[test]
    fn default_theme_is_the_original_palette() {
        assert_eq!(ThemeSettings::default().palette(), Palette::forest());
        // un fichier de réglages d'avant les thèmes se lit toujours, avec le thème d'origine
        let old: Settings = serde_json::from_str(r#"{"lang":"En","notify":false}"#).unwrap();
        assert_eq!(old.theme.palette(), Palette::forest());
        assert_eq!(old.lang, Lang::En);
        assert_eq!(old.source, Source::Mod, "des réglages d'avant le choix de la source gardent le mod");
        assert!(!old.discord.enabled, "la présence Discord ne s'active pas toute seule");
    }

    #[test]
    fn language_follows_windows_until_one_is_saved() {
        assert_eq!(Lang::for_windows(Some(0x040c)), Lang::Fr, "français (France)");
        assert_eq!(Lang::for_windows(Some(0x0c0c)), Lang::Fr, "français (Canada)");
        assert_eq!(Lang::for_windows(Some(0x0409)), Lang::En);
        assert_eq!(Lang::for_windows(Some(0x0407)), Lang::En, "allemand : pas encore traduit");
        assert_eq!(Lang::for_windows(Some(0x0415)), Lang::Pl);
        assert_eq!(Lang::for_windows(None), Lang::En);
        let dir = std::env::temp_dir().join(format!("almanach_lang_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        assert_eq!(set_lang_at(&path, "fr"), 0);
        assert_eq!(Settings::load_from(&path).lang, Lang::Fr);
        Settings { notify: false, ..Settings::load_from(&path) }.save_to(&path).unwrap();
        assert_eq!(set_lang_at(&path, "en"), 0);
        let read = Settings::load_from(&path);
        assert_eq!((read.lang, read.notify), (Lang::En, false), "les autres réglages sont gardés");
        assert_eq!(set_lang_at(&path, "de"), 4);
        assert_eq!(Settings::load_from(&path).lang, Lang::En);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn data_folder_follows_a_moved_documents() {
        let root = std::env::temp_dir().join(format!("almanach_docs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, moved) = (root.join("home"), root.join("D"));
        let data = |documents: &std::path::Path| documents.join("My Games").join("FarmingSimulator2025").join("modSettings").join("FS25_Almanach");
        // rien encore : on attend les données là où Windows place Documents
        assert_eq!(data_dir_in(Some(moved.clone()), &home), data(&moved));
        assert_eq!(data_dir_in(None, &home), data(&home.join("Documents")));
        std::fs::create_dir_all(data(&home.join("Documents"))).unwrap();
        assert_eq!(data_dir_in(Some(moved.clone()), &home), data(&home.join("Documents")), "seul dossier existant");
        std::fs::create_dir_all(data(&moved)).unwrap();
        assert_eq!(data_dir_in(Some(moved.clone()), &home), data(&moved));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn saving_replaces_the_file_only_once_complete() {
        let dir = std::env::temp_dir().join(format!("almanach_settings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let read = || serde_json::from_str::<Settings>(&std::fs::read_to_string(&path).unwrap()).unwrap();
        Settings::default().save_to(&path).unwrap();
        Settings { lang: Lang::En, ..Default::default() }.save_to(&path).unwrap();
        assert_eq!(read().lang, Lang::En);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "pas de fichier temporaire oublié");
        // écriture impossible (le fichier temporaire est un dossier) : l'ancien fichier reste entier
        std::fs::create_dir(dir.join("settings.json.tmp")).unwrap();
        assert!(Settings::default().save_to(&path).is_err());
        assert_eq!(read().lang, Lang::En);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn theme_roundtrips_through_json_and_ignores_garbage() {
        let mut th = ThemeSettings { preset: "night".into(), ..Default::default() };
        th.custom.insert("accent".into(), "#ff8800".into());
        th.custom.insert("text".into(), "not a colour".into());
        th.custom.insert("unknown".into(), "#123456".into());
        let s = Settings { theme: th.clone(), ..Default::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.theme, th);
        let p = back.theme.palette();
        assert_eq!(p.accent, from_hex("ff8800").unwrap());
        // la valeur illisible est ignorée : le texte reste celui du préréglage ; un préréglage inconnu retombe sur le thème d'origine
        assert_eq!(p.text, Palette::preset("night").text);
        assert_eq!(ThemeSettings { preset: "nope".into(), ..Default::default() }.palette(), Palette::forest());
    }

    #[test]
    fn changing_a_base_colour_rederives_the_others_and_explicit_overrides_win() {
        let forest = Palette::forest();
        let mut th = ThemeSettings::default();
        th.custom.insert("accent".into(), "#3366ff".into());
        // l'accent ne déplace aucune couleur déduite : celles du thème d'origine restent exactes
        let p = th.palette();
        assert_eq!((p.panel2, p.hover, p.border, p.faint), (forest.panel2, forest.hover, forest.border, forest.faint));
        th.custom.insert("panel".into(), "#202830".into());
        let p = th.palette();
        assert_ne!(p.panel2, forest.panel2);
        assert_eq!(p.panel, from_hex("#202830").unwrap());
        th.custom.insert("border".into(), "#abcdef".into());
        assert_eq!(th.palette().border, from_hex("#abcdef").unwrap());
    }

    #[test]
    fn hex_conversion() {
        assert_eq!(to_hex(Color32::from_rgb(0xF0, 0xC4, 0x3C)), "#f0c43c");
        for s in ["#F0C43C", "f0c43c", " #f0c43c "] {
            assert_eq!(from_hex(s), Some(Color32::from_rgb(0xF0, 0xC4, 0x3C)), "{s}");
        }
        assert_eq!(from_hex("#fc3"), Some(Color32::from_rgb(0xFF, 0xCC, 0x33)));
        for bad in ["", "#", "#12345", "#1234567", "#gg0000", "rouge"] {
            assert_eq!(from_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn derived_formulas_stay_close_to_the_original_theme() {
        // `derive` appliquée aux couleurs de base du thème d'origine retrouve ses couleurs déduites à quelques niveaux près
        let (mut d, f) = (Palette::forest(), Palette::forest());
        d.derive();
        for key in DERIVED_KEYS {
            let (a, b) = (d.get(key).unwrap(), f.get(key).unwrap());
            let worst = (0..3).map(|k| (a[k] as i32 - b[k] as i32).abs()).max().unwrap();
            assert!(worst <= 6, "{key} : {} contre {} (écart {worst})", to_hex(a), to_hex(b));
        }
    }

    #[test]
    fn presets_are_readable() {
        for id in PRESETS {
            let p = Palette::preset(id);
            assert!(contrast(p.text, p.panel) >= 7.0, "{id} : texte / panneau {:.1}", contrast(p.text, p.panel));
            assert!(contrast(p.text, p.bg) >= 7.0, "{id} : texte / fond {:.1}", contrast(p.text, p.bg));
            assert!(contrast(p.muted, p.panel) >= 4.5, "{id} : texte atténué / panneau {:.1}", contrast(p.muted, p.panel));
            for key in ["accent", "green", "red", "orange", "blue"] {
                let c = contrast(p.get(key).unwrap(), p.panel);
                assert!(c >= 3.0, "{id} : {key} / panneau {c:.1}");
            }
            // le texte posé sur le fond d'accent reste lisible
            assert!(contrast(p.ink(), p.accent) >= 4.5, "{id} : texte sur accent {:.1}", contrast(p.ink(), p.accent));
            // chaque couleur de base et déduite est bien lisible par sa clé
            for key in BASE_KEYS.iter().chain(DERIVED_KEYS.iter()) {
                assert!(p.get(key).is_some(), "{id} : clé {key}");
            }
        }
        let (dark, light) = (Palette::preset("forest"), Palette::preset("light"));
        assert!(dark.is_dark() && !light.is_dark());
        let all: Vec<_> = PRESETS.iter().map(|id| Palette::preset(id)).collect();
        assert!(all.iter().enumerate().all(|(i, a)| all.iter().skip(i + 1).all(|b| a != b)), "préréglages distincts");
    }
}
