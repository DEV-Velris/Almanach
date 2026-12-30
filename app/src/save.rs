//! Lecture directe d'une sauvegarde FS25 (dossier `savegameN` ou zip d'un serveur), sans le mod et en lecture seule.
//! Les fichiers XML sont traduits dans les mêmes sections que celles du mod (`farm`, `finances`, `rules`, `bank`, `vehicles` dans
//! `fleet.rs`, `husbandries` dans `herd.rs`, `productions` et `storage` dans `works.rs`, `market` et `contracts` dans `trade.rs`, champs et terres dans `soil.rs`) : les écrans ne changent pas de source, ils savent seulement (par `Snapshot::save`) que certaines valeurs manquent.
//! Une valeur absente de la sauvegarde est ABSENTE de la section, jamais mise à 0.
//!
//! Un zip vient d'un serveur, donc non fiable : lu en mémoire, chaque entrée est bornée, et rien n'est écrit sur le disque.
//! Une sauvegarde lue directement sur un serveur (`remote.rs`) arrive ici par `Content::received`, avec les mêmes bornes.
use crate::catalog::Catalog;
use crate::data::{Section, Shared};
use crate::history::{self, History, HistoryView, SharedView};
use crate::i18n::{tr, trf};
use crate::remote::link::{Link, Remote, ServerView};
use crate::settings::{Lang, Settings, Source};
use crate::soil::{self, Layers, LAYERS, MAX_LAYER, MAX_LAYERS};
use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

pub const CAREER: &str = "careerSavegame.xml";
const FARMS: &str = "farms.xml";
const ENVIRONMENT: &str = "environment.xml";
const FARMLAND: &str = "farmland.xml";
const FIELDS: &str = "fields.xml";
const BANK: &str = "bankCredit.xml";
pub const VEHICLES: &str = "vehicles.xml";
pub const PLACEABLES: &str = "placeables.xml";
/// Réglages du mod Animal Food Calculator, qui peut changer la consommation des animaux.
const FOOD_SCALING: &str = "afcConsumptionScaling.xml";
/// Les balles au sol.
pub const ITEMS: &str = "items.xml";
/// L'historique des prix et les grandes demandes.
pub const ECONOMY: &str = "economy.xml";
/// Les contrats.
pub const MISSIONS: &str = "missions.xml";
/// Les fichiers lus. Les trois premiers sont indispensables.
pub const WANTED: [&str; 12] = [CAREER, FARMS, ENVIRONMENT, FARMLAND, FIELDS, BANK, VEHICLES, PLACEABLES, FOOD_SCALING, ITEMS, ECONOMY, MISSIONS];
const REQUIRED: usize = 3;
/// Un de ces fichiers illisible n'empêche pas de lire le reste.
const SPARE: [&str; 6] = [VEHICLES, PLACEABLES, FOOD_SCALING, ITEMS, ECONOMY, MISSIONS];

/// Taille maximale d'un fichier lu (les vrais font moins de 1 Mo).
pub const MAX_FILE: u64 = 16 * 1024 * 1024;
/// Longueur maximale d'une balise : ses attributs sont comparés deux à deux pour trouver les doublons.
const MAX_TAG: usize = 16 * 1024;
/// Balises imbriquées et déclarations `xmlns` : la bibliothèque recopie à chaque niveau celles du parent, ce qui épuiserait la mémoire.
const MAX_NESTING: usize = 256;
const MAX_NAMESPACES: usize = 64;
const MAX_NODES: u32 = 500_000;

// Listes d'une sauvegarde : très au-dessus d'une vraie partie. Une liste coupée est signalée à l'écran (`Cut`).
const MAX_FARMS: usize = 64;
/// Prêts en cours affichés, et prêts remboursés comptés.
const MAX_LOANS: usize = 200;
const MAX_REPAID: usize = 1000;
const MAX_YEARS: usize = 100;
/// Longueur d'un identifiant du jeu (une quarantaine de caractères en vrai) : il est recopié à chaque objet qui le cite.
const MAX_ID: usize = 128;

const HOUR_MS: f64 = 3_600_000.0;
const DAY_MS: f64 = 24.0 * HOUR_MS;

/// Le jeu écrit ses fichiers un par un : on ne lit la sauvegarde que si plus rien n'y a bougé depuis ce délai.
pub const QUIET: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(5);

/// Délai avant de relire une sauvegarde refusée qui n'a pas changé : 5 s, puis le double à chaque échec, 5 min 20 au plus.
fn retry_after(failures: u32) -> Duration {
    RETRY * 2u32.pow(failures.min(6))
}

const SCAN_EVERY: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    NotFound,
    NotASave,
    Several,
    BadZip,
    Missing(&'static str),
    /// XML coupé, mal formé ou trop gros
    Unreadable(&'static str),
    NoFarm,
}

impl Problem {
    pub fn text(&self, lang: Lang) -> String {
        match self {
            Problem::NotFound => tr(lang, "source.problem.not_found").into(),
            Problem::NotASave => tr(lang, "source.problem.not_a_save").into(),
            Problem::Several => tr(lang, "source.problem.several").into(),
            Problem::BadZip => tr(lang, "source.problem.bad_zip").into(),
            Problem::Missing(file) => trf(lang, "source.problem.missing", &[("file", file)]),
            Problem::Unreadable(file) => trf(lang, "source.problem.unreadable", &[("file", file)]),
            Problem::NoFarm => tr(lang, "source.problem.no_farm").into(),
        }
    }
}

/// Une liste de la sauvegarde lue en partie seulement : l'écran qui la montre le dit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cut {
    Vehicles,
    /// outils attelés ou réservoirs d'un véhicule
    Details,
    Loans,
    Years,
    Barns,
    /// produits d'un élevage
    Products,
    /// usines et stockages
    Sites,
    /// ce qu'ils contiennent, ou ce qui est au sol
    Stocks,
    /// points de vente, ou ce qu'ils achètent
    Market,
    Contracts,
    Fields,
}

pub type Cuts = BTreeSet<Cut>;

impl Cut {
    pub const ALL: [Cut; 11] = [Cut::Vehicles, Cut::Details, Cut::Loans, Cut::Years, Cut::Barns, Cut::Products, Cut::Sites, Cut::Stocks, Cut::Market, Cut::Contracts, Cut::Fields];

    pub fn text(self, lang: Lang) -> String {
        match self {
            Cut::Vehicles => trf(lang, "source.cut_vehicles", &[("n", &crate::fleet::MAX_VEHICLES)]),
            Cut::Details => tr(lang, "source.cut_details").into(),
            Cut::Loans => trf(lang, "source.cut_loans", &[("n", &MAX_LOANS)]),
            Cut::Years => trf(lang, "source.cut_years", &[("n", &MAX_YEARS)]),
            Cut::Barns => trf(lang, "source.cut_barns", &[("n", &crate::herd::MAX_BARNS)]),
            Cut::Products => tr(lang, "source.cut_products").into(),
            Cut::Sites => trf(lang, "source.cut_sites", &[("n", &crate::works::MAX_ROWS)]),
            Cut::Stocks => tr(lang, "source.cut_stocks").into(),
            Cut::Market => trf(lang, "source.cut_market", &[("n", &crate::trade::MAX_STATIONS)]),
            Cut::Contracts => trf(lang, "source.cut_contracts", &[("n", &crate::trade::MAX_CONTRACTS)]),
            Cut::Fields => trf(lang, "source.cut_fields", &[("n", &crate::layers::MAX_FIELDS)]),
        }
    }
}

pub fn cut_farms_text(lang: Lang) -> String {
    trf(lang, "source.cut_farms", &[("n", &MAX_FARMS)])
}

/// Un identifiant démesuré est ignoré, et l'objet qui le porte est compté comme non lu.
pub fn usable_id(id: &str) -> bool {
    id.len() <= MAX_ID
}

/// Ce que l'on sait d'une sauvegarde avant de choisir la ferme.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// identité de la partie, tirée de son contenu : ne dépend ni du nom du zip ni de son dossier
    pub id: String,
    pub name: String,
    pub map: String,
    /// « AAAA-MM-JJ »
    pub date: String,
    pub farms: Vec<(i64, String)>,
    /// la sauvegarde en déclare plus que `MAX_FARMS` : la liste est coupée
    pub more_farms: bool,
}

/// Une sauvegarde du dossier du jeu.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub index: u32,
    pub path: PathBuf,
    pub name: String,
    pub map: String,
    pub date: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    NoPath,
    Reading,
    Failed,
    ChooseFarm,
    Ready,
}

/// L'état de la source « sauvegarde », pour l'interface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaveView {
    pub chosen: bool,
    pub found: Vec<Found>,
    pub info: Option<Info>,
    /// la ferme affichée ; `None` tant que le joueur n'a pas choisi
    pub farm: Option<i64>,
    /// date du fichier lu
    pub modified: Option<SystemTime>,
    /// lu dans une copie de secours du serveur, pas dans le dossier de la partie
    pub copy: bool,
    pub files: Vec<&'static str>,
    /// avec une ferme affichée : la dernière relecture a échoué, l'état précédent est gardé
    pub problem: Option<Problem>,
    /// `vehicles.xml` est absent ou illisible ; le reste de la sauvegarde s'affiche quand même
    pub no_vehicles: bool,
    /// la même chose pour `placeables.xml`, où sont les élevages, les usines et les silos
    pub no_animals: bool,
    /// la même chose pour `items.xml`, où sont les balles au sol
    pub no_items: bool,
    /// pas de prix : `placeables.xml` ou la difficulté économique ne se lit pas
    pub no_market: bool,
    /// `economy.xml` est absent ou illisible : ni historique des prix, ni grandes demandes
    pub no_economy: bool,
    /// `missions.xml` est absent ou illisible
    pub no_contracts: bool,
    /// d'où vient l'état des champs, et ce qui en manque
    pub ground: soil::Report,
    /// listes lues en partie seulement
    pub cut: Cuts,
    /// dossier du jeu installé, d'où viennent les fiches des véhicules et des bâtiments
    pub game: Option<PathBuf>,
    /// le jeu n'est pas dans le dossier saisi par le joueur
    pub wrong_game: bool,
    /// l'état de la connexion, quand la sauvegarde est lue sur un serveur
    pub server: Option<ServerView>,
}

impl SaveView {
    pub fn status(&self) -> Status {
        if let (Some(server), None, None, None) = (&self.server, self.farm, &self.info, &self.problem) {
            return server.status();
        }
        match (self.chosen, self.farm, &self.info, &self.problem) {
            (false, ..) => Status::NoPath,
            (_, Some(_), ..) => Status::Ready,
            (_, _, Some(_), _) => Status::ChooseFarm,
            (_, _, _, Some(_)) => Status::Failed,
            _ => Status::Reading,
        }
    }

    pub fn farm_name(&self, lang: Lang) -> String {
        let farm = self.info.iter().flat_map(|i| &i.farms).find(|(id, _)| Some(*id) == self.farm);
        farm.map(|(id, name)| farm_label(lang, *id, name)).unwrap_or_default()
    }
}

pub fn farm_label(lang: Lang, id: i64, name: &str) -> String {
    if name.is_empty() { trf(lang, "source.farm_n", &[("n", &id)]) } else { name.to_string() }
}

/// « 2026-01-31 » dans l'ordre de la langue ; un autre format est rendu tel quel.
pub fn show_date(lang: Lang, iso: &str) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    match parts[..] {
        [y, m, d] if parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) => trf(lang, "fmt.date", &[("y", &y), ("m", &m), ("d", &d)]),
        _ => iso.to_string(),
    }
}

// --- fichiers -----------------------------------------------------------------------------------------------------------

type Files = HashMap<&'static str, String>;

/// Où est la sauvegarde, et les dates et tailles de ses fichiers.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    path: PathBuf,
    zip: bool,
    stamp: Vec<(PathBuf, Option<SystemTime>, u64)>,
}

fn stamp_of(path: PathBuf, meta: std::io::Result<std::fs::Metadata>) -> (PathBuf, Option<SystemTime>, u64) {
    let (modified, len) = meta.map(|m| (m.modified().ok(), m.len())).unwrap_or((None, 0));
    (path, modified, len)
}

/// Le dossier lui-même, ou son unique sous-dossier qui contient une sauvegarde (zip décompressé à la main).
fn save_dir(path: &Path) -> Result<PathBuf, Problem> {
    if path.join(CAREER).is_file() {
        return Ok(path.to_path_buf());
    }
    let entries = std::fs::read_dir(path).map_err(|_| Problem::NotFound)?;
    let mut inside = entries.flatten().map(|e| e.path()).filter(|p| p.join(CAREER).is_file());
    match (inside.next(), inside.next()) {
        (Some(only), None) => Ok(only),
        (Some(_), Some(_)) => Err(Problem::Several),
        _ => Err(Problem::NotASave),
    }
}

fn observe(path: &Path) -> Result<Place, Problem> {
    let meta = std::fs::metadata(path).map_err(|_| Problem::NotFound)?;
    if !meta.is_dir() {
        return Ok(Place { path: path.to_path_buf(), zip: true, stamp: vec![stamp_of(path.to_path_buf(), Ok(meta))] });
    }
    let dir = save_dir(path)?;
    // tous les fichiers comptent : le jeu peut avoir fini les nôtres et écrire encore les autres. La date donnée par la liste du
    // dossier peut être en retard sous Windows, donc celle des fichiers lus est demandée au fichier lui-même.
    let mut stamp: Vec<_> = std::fs::read_dir(&dir).map_err(|_| Problem::NotFound)?.flatten().map(|e| stamp_of(e.path(), e.metadata())).collect();
    stamp.extend(WANTED.iter().chain(&LAYERS).map(|w| dir.join(w)).map(|p| stamp_of(p.clone(), std::fs::metadata(&p))));
    stamp.sort();
    Ok(Place { path: dir, zip: false, stamp })
}

/// `read_bounded` pour un fichier de la sauvegarde. Un fichier de `SPARE` illisible donne un texte vide.
fn read_wanted(source: impl Read, name: &'static str) -> Result<String, Problem> {
    read_bounded(source, name).or_else(|p| if SPARE.contains(&name) { Ok(String::new()) } else { Err(p) })
}

pub fn read_bounded(source: impl Read, name: &'static str) -> Result<String, Problem> {
    let mut bytes = Vec::new();
    source.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| Problem::Unreadable(name))?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(Problem::Unreadable(name));
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn read_files(place: &Place) -> Result<Files, Problem> {
    complete(if place.zip { read_zip(&place.path)? } else { read_dir(&place.path)? })
}

fn complete(files: Files) -> Result<Files, Problem> {
    match WANTED[..REQUIRED].iter().find(|w| !files.contains_key(**w)) {
        Some(missing) => Err(Problem::Missing(missing)),
        None => Ok(files),
    }
}

fn read_dir(dir: &Path) -> Result<Files, Problem> {
    let mut files = Files::new();
    for name in WANTED {
        match std::fs::File::open(dir.join(name)) {
            Ok(f) => {
                files.insert(name, read_wanted(f, name)?);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Problem::Unreadable(name)), // verrouillé par le jeu
        }
    }
    Ok(files)
}

/// Les couches du terrain, facultatives : celle qui ne se lit pas manque, c'est tout.
fn read_layers(place: &Place) -> Layers {
    let mut out = Layers::new();
    let mut left = MAX_LAYERS;
    let mut keep = |name: &'static str, source: &mut dyn Read| {
        let mut bytes = Vec::new();
        if source.take(MAX_LAYER.min(left) + 1).read_to_end(&mut bytes).is_ok() && bytes.len() as u64 <= MAX_LAYER.min(left) {
            left -= bytes.len() as u64;
            out.insert(name, Arc::new(bytes));
        }
    };
    if !place.zip {
        for name in LAYERS {
            if let Ok(mut file) = std::fs::File::open(place.path.join(name)) {
                keep(name, &mut file);
            }
        }
    } else if let Ok((mut zip, found)) = open_zip(&place.path) {
        for name in LAYERS {
            if let Some(mut entry) = found.get(name).and_then(|i| zip.by_index(*i).ok()) {
                keep(name, &mut entry);
            }
        }
    }
    out
}

fn read_zip(path: &Path) -> Result<Files, Problem> {
    let (mut zip, found) = open_zip(path)?;
    let mut files = Files::new();
    for name in WANTED {
        let Some(index) = found.get(name) else { continue };
        let entry = zip.by_index(*index).map_err(|_| Problem::Unreadable(name))?;
        files.insert(name, read_wanted(entry, name)?);
    }
    Ok(files)
}

type Archive = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

/// Le zip, et le rang des fichiers de la sauvegarde qu'il contient.
fn open_zip(path: &Path) -> Result<(Archive, BTreeMap<&'static str, usize>), Problem> {
    let file = std::fs::File::open(path).map_err(|_| Problem::BadZip)?;
    let zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| Problem::BadZip)?;
    // dossier dans le zip -> fichiers voulus qu'il contient, un seul par nom : des noms qui ne diffèrent que par la casse ne sont pas
    // tous décompressés, celui écrit comme le jeu l'écrit passe devant
    let mut dirs: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
    for i in 0..zip.len() {
        let Some(Ok(name)) = zip.name_for_index(i).map(|n| n.map(|n| n.replace('\\', "/"))) else { continue };
        let (dir, file) = name.rsplit_once('/').unwrap_or(("", &name));
        if let Some(wanted) = WANTED.iter().chain(&LAYERS).find(|w| w.eq_ignore_ascii_case(file)) {
            let found = dirs.entry(dir.to_string()).or_default();
            if *wanted == file || !found.contains_key(wanted) {
                found.insert(*wanted, i);
            }
        }
    }
    dirs.retain(|_, found| found.contains_key(CAREER));
    // la sauvegarde la moins enfouie ; deux au même niveau : on ne choisit pas à la place du joueur
    let depth = |dir: &str| if dir.is_empty() { 0 } else { 1 + dir.matches('/').count() };
    let top = dirs.keys().map(|d| depth(d)).min().ok_or(Problem::NotASave)?;
    let mut candidates = dirs.into_iter().filter(|(d, _)| depth(d) == top).map(|(_, found)| found);
    let (Some(found), None) = (candidates.next(), candidates.next()) else { return Err(Problem::Several) };
    Ok((zip, found))
}

// --- XML ----------------------------------------------------------------------------------------------------------------

/// Ce qui peut rendre un XML très coûteux à analyser : sa plus longue balise, sa profondeur, ses déclarations `xmlns`.
#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    tag: usize,
    nesting: usize,
    namespaces: usize,
}

/// Mesure un XML en une passe, avant de l'analyser. `None` : une balise, un commentaire ou un texte brut n'est pas refermé.
fn shape(text: &str) -> Option<Shape> {
    let mut out = Shape::default();
    let (mut at, mut depth) = (0, 0usize);
    while let Some(start) = text[at..].find('<').map(|i| at + i) {
        let rest = &text[start..];
        // ni balises ni attributs là-dedans : la longueur ne coûte rien
        let raw = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")].into_iter().find(|(open, _)| rest.starts_with(open));
        if let Some((open, close)) = raw {
            at = start + open.len() + rest[open.len()..].find(close)? + close.len();
            continue;
        }
        // un « > » entre guillemets ne ferme pas la balise
        let mut quote = None;
        let len = rest.bytes().position(|b| {
            match quote {
                Some(q) if q == b => quote = None,
                Some(_) => {}
                None if b == b'"' || b == b'\'' => quote = Some(b),
                None => return b == b'>',
            }
            false
        })?;
        let tag = &rest[..len];
        if tag.starts_with("</") {
            depth = depth.saturating_sub(1);
        } else if !tag.ends_with('/') {
            depth += 1;
        }
        out.tag = out.tag.max(len);
        out.nesting = out.nesting.max(depth);
        out.namespaces += tag.matches("xmlns").count();
        at = start + len + 1;
    }
    Some(out)
}

/// Un XML non fiable ; `None` s'il est mal formé ou démesuré.
pub fn document(text: &str) -> Option<Document<'_>> {
    shape(text).filter(|s| s.tag <= MAX_TAG && s.nesting <= MAX_NESTING && s.namespaces <= MAX_NAMESPACES)?;
    // les DTD restent refusées (réglage par défaut) : pas d'entités à déplier
    let options = ParsingOptions { nodes_limit: MAX_NODES, ..Default::default() };
    Document::parse_with_options(text, options).ok()
}

fn parse<'a>(files: &'a Files, name: &'static str, root: &str) -> Result<Document<'a>, Problem> {
    let text = files.get(name).ok_or(Problem::Missing(name))?;
    document(text).filter(|doc| doc.root_element().has_tag_name(root)).ok_or(Problem::Unreadable(name))
}

/// Comme `parse`, pour un fichier facultatif : `None` s'il n'est pas dans la sauvegarde.
fn parse_optional<'a>(files: &'a Files, name: &'static str, root: &str) -> Result<Option<Document<'a>>, Problem> {
    if files.contains_key(name) { parse(files, name, root).map(Some) } else { Ok(None) }
}

pub fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

pub fn children<'a, 'i: 'a>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |c| c.has_tag_name(name))
}

pub fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn attr(node: Node, name: &str) -> Option<f64> {
    node.attribute(name).and_then(number)
}

fn child_number(node: Node, name: &str) -> Option<f64> {
    child(node, name).and_then(|c| c.text()).and_then(number)
}

/// Texte écrit par un joueur ou un serveur : une ligne, longueur raisonnable.
pub fn clean(text: &str) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(60).collect()
}

fn child_text(node: Node, name: &str) -> String {
    child(node, name).and_then(|c| c.text()).map(clean).unwrap_or_default()
}

/// FNV-1a sur 64 bits : la même valeur d'une version de l'application à l'autre (elle nomme la base d'historique).
pub fn fingerprint(parts: &[&str]) -> String {
    let bytes = parts.iter().flat_map(|p| p.bytes().chain(std::iter::once(0x1f)));
    format!("{:016x}", bytes.fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)))
}

fn career_settings<'a, 'i>(career: &'a Document<'i>) -> Result<Node<'a, 'i>, Problem> {
    let root = career.root_element();
    // le jeu marque lui-même une sauvegarde inachevée
    if root.attribute("valid") == Some("false") {
        return Err(Problem::Unreadable(CAREER));
    }
    child(root, "settings").ok_or(Problem::Unreadable(CAREER))
}

fn info(files: &Files) -> Result<Info, Problem> {
    let career = parse(files, CAREER, "careerSavegame")?;
    let settings = career_settings(&career)?;
    let farms = parse(files, FARMS, "farms")?;
    // sans doublon : `build` lit la première ferme qui porte le numéro
    let mut seen = HashSet::new();
    let mut farms: Vec<(i64, String)> = children(farms.root_element(), "farm")
        .filter_map(|f| Some((attr(f, "farmId")? as i64, f)))
        .filter(|(id, _)| *id > 0 && seen.insert(*id))
        .take(MAX_FARMS + 1)
        .map(|(id, f)| (id, clean(f.attribute("name").unwrap_or(""))))
        .collect();
    if farms.is_empty() {
        return Err(Problem::NoFarm);
    }
    let more_farms = farms.len() > MAX_FARMS;
    farms.truncate(MAX_FARMS);
    let text = |name: &str| child_text(settings, name);
    Ok(Info {
        id: fingerprint(&[&text("mapId"), &text("creationDate"), &text("savegameName"), &text("initialMoney")]),
        name: text("savegameName"),
        map: text("mapTitle"),
        date: text("saveDate"),
        farms,
        more_farms,
    })
}

// --- sections -----------------------------------------------------------------------------------------------------------

/// Les sections d'une ferme et l'heure de jeu.
struct Built {
    sections: Vec<(&'static str, Value)>,
    game_time: Value,
    hour: i64,
    minute: i64,
    money: f64,
    cut: Cuts,
}

pub fn put(map: &mut Map<String, Value>, key: &str, value: Option<impl Into<Value>>) {
    if let Some(v) = value {
        map.insert(key.into(), v.into());
    }
}

struct Clock {
    /// jour du calendrier (saisons)
    day: i64,
    /// jours écoulés : celui des prévisions et de l'historique
    monotonic: i64,
    days_per_period: i64,
    ms: f64,
}

impl Clock {
    fn read(env: Node) -> Option<Clock> {
        let whole = |name: &str, max: f64| child_number(env, name).filter(|v| (1.0..=max).contains(v)).map(|v| v as i64);
        Some(Clock {
            day: whole("currentDay", 1e6)?,
            monotonic: whole("currentMonotonicDay", 1e6)?,
            days_per_period: whole("daysPerPeriod", 1000.0)?,
            ms: child_number(env, "dayTime").filter(|v| (0.0..=1440.0).contains(v))? * 60_000.0,
        })
    }

    /// (mois 1..12, jour dans le mois) d'un jour écoulé
    fn period(&self, monotonic: i64) -> (i64, i64) {
        let day = monotonic + self.day - self.monotonic - 1;
        (day.div_euclid(self.days_per_period).rem_euclid(12) + 1, day.rem_euclid(self.days_per_period) + 1)
    }

    /// Le même instant, pour les prix et les échéances.
    fn now(&self) -> crate::trade::Now {
        let (month, day) = self.period(self.monotonic);
        let progress = ((day - 1) as f64 + self.ms / DAY_MS) / self.days_per_period as f64;
        crate::trade::Now { month: (month - 1) as usize, progress, day: self.monotonic, ms: self.ms }
    }

    fn hour_minute(&self) -> (i64, i64) {
        let minutes = ((self.ms / 60_000.0) as i64).min(24 * 60 - 1);
        (minutes / 60, minutes % 60)
    }

    fn json(&self) -> Value {
        let ((period, day_in_period), (hour, minute)) = (self.period(self.monotonic), self.hour_minute());
        json!({
            "day": self.day, "monotonicDay": self.monotonic, "dayTime": self.ms, "hour": hour, "minute": minute, "daysPerPeriod": self.days_per_period,
            "period": period, "dayInPeriod": day_in_period, "year": (self.day - 1) / (12 * self.days_per_period) + 1,
        })
    }
}

/// Un temps annoncé, en millisecondes de jeu depuis le jour 0.
struct Spell {
    kind: String,
    from: f64,
    to: f64,
}

/// Le temps d'une journée d'après les épisodes qui la touchent : une précipitation l'emporte ; soleil et nuages = éclaircies.
/// Règle déduite d'une comparaison avec l'export du mod, pas du code du jeu.
fn day_kind(kinds: &[&str]) -> Option<String> {
    let has = |k: &str| kinds.contains(&k);
    if let Some(wet) = ["SNOW", "RAIN", "HAIL"].into_iter().find(|k| has(k)) {
        return Some(wet.into());
    }
    if has("SUN") && has("CLOUDY") {
        return Some("PARTIALLY_CLOUDY".into());
    }
    kinds.first().map(|k| k.to_string())
}

/// Temps du moment, des 24 heures à venir et des 7 jours suivants ; s'arrête là où les prévisions s'arrêtent.
/// Températures et vent ne sont pas dans la sauvegarde (ils viennent des fichiers de la carte).
fn weather(env: Node, clock: &Clock) -> Option<Value> {
    let forecast = child(child(env, "weather")?, "forecast")?;
    let mut spells: Vec<Spell> = children(forecast, "instance")
        .filter_map(|i| {
            let from = attr(i, "startDay")? * DAY_MS + attr(i, "startDayTime")?;
            Some(Spell { kind: clean(i.attribute("typeName")?), from, to: from + attr(i, "duration")? })
        })
        .collect();
    spells.sort_by(|a, b| a.from.total_cmp(&b.from));
    let now = clock.monotonic as f64 * DAY_MS + clock.ms;
    let at = |t: f64| spells.iter().find(|s| s.from <= t && t < s.to).map(|s| s.kind.clone());
    let hourly: Vec<Value> = (0..24)
        .map(|h| now + h as f64 * HOUR_MS)
        .map_while(|t| at(t).map(|kind| json!({"type": kind, "timeMs": t.rem_euclid(DAY_MS)})))
        .collect();
    let daily: Vec<Value> = (1..=7)
        .map_while(|n| {
            let day = clock.monotonic + n;
            let (start, end) = (day as f64 * DAY_MS, (day + 1) as f64 * DAY_MS);
            let touching: Vec<&Spell> = spells.iter().filter(|s| s.from < end && s.to > start).collect();
            // journée couverte sans trou, sinon on ne sait pas
            let covered = touching.iter().fold(start, |t, s| if s.from <= t { t.max(s.to) } else { t });
            if covered < end {
                return None;
            }
            let (period, day_in_period) = clock.period(day);
            let kind = day_kind(&touching.iter().map(|s| s.kind.as_str()).collect::<Vec<_>>())?;
            Some(json!({"day": day, "type": kind, "period": period, "dayInPeriod": day_in_period}))
        })
        .collect();
    Some(json!({"type": at(now)?, "hourly": hourly, "daily": daily}))
}

/// Mois en cours (`day="0"`) et mois gardés par le jeu, du plus ancien au plus récent (14 au plus, comme le mod).
fn finance_stats(farm: Node) -> Value {
    let mut days: Vec<(i64, Value)> = child(farm, "finances")
        .map(|f| {
            children(f, "stats")
                .filter_map(|s| {
                    let block: Map<String, Value> = s.children().filter(|c| c.is_element()).filter_map(|c| Some((c.tag_name().name().to_string(), number(c.text()?)?.into()))).collect();
                    Some((attr(s, "day")? as i64, Value::Object(block)))
                })
                .collect()
        })
        .unwrap_or_default();
    days.sort_by_key(|(day, _)| *day);
    let current = days.iter().find(|(day, _)| *day == 0).map(|(_, block)| block.clone());
    let past: Vec<Value> = days.into_iter().filter(|(day, _)| *day > 0).map(|(_, block)| block).collect();
    let mut out = Map::new();
    put(&mut out, "finances", current);
    out.insert("history".into(), past[past.len().saturating_sub(14)..].to_vec().into());
    // minutes jouées, à la même place que dans l'export du mod
    let played = child(farm, "statistics").and_then(|s| child_number(s, "playTime"));
    put(&mut out, "statistics", played.map(|total| json!({"playTime": {"total": total}})));
    Value::Object(out)
}

/// Parcelles et champs possédés. Un champ porte le numéro de sa parcelle.
fn counts(files: &Files, farm: i64) -> Result<Option<Value>, Problem> {
    let Some(lands) = parse_optional(files, FARMLAND, "farmlands")? else { return Ok(None) };
    let owned: Vec<&str> = children(lands.root_element(), "farmland").filter(|l| attr(*l, "farmId") == Some(farm as f64)).filter_map(|l| l.attribute("id")).collect();
    let mut out = Map::new();
    out.insert("farmlandsOwned".into(), owned.len().into());
    if let Some(fields) = parse_optional(files, FIELDS, "fields")? {
        let owned: HashSet<&str> = owned.into_iter().collect();
        out.insert("fieldsOwned".into(), children(fields.root_element(), "field").filter(|f| f.attribute("id").is_some_and(|id| owned.contains(id))).count().into());
    }
    Ok(Some(Value::Object(out)))
}

/// Prêts du mod « Bank And Credit ». Seulement ce que le fichier contient : la capacité d'emprunt et le patrimoine dépendent de la
/// valeur des biens, que le mod calcule en jeu. `None` si un prêt n'a pas la forme attendue : mieux vaut ne rien dire de la dette.
/// La dette compte tous les prêts, même ceux qu'une liste coupée ne montre pas.
fn bank(root: Node, farm: i64, version: Option<&str>) -> Option<(Value, Cuts)> {
    let mine = |n: &Node| attr(*n, "farmId") == Some(farm as f64);
    let numbers = |n: Node, keys: &[&str]| -> Option<Map<String, Value>> { keys.iter().map(|k| Some((k.to_string(), attr(n, k)?.into()))).collect() };
    let mut cut = Cuts::new();
    let mut loans = Vec::new();
    let (mut active, mut repaid) = (0, 0);
    let mut outstanding = 0.0;
    for l in children(root, "loan").filter(mine) {
        let mut loan = numbers(l, &["id", "type", "amount", "restAmount", "interestRate", "riskLevel", "duration", "restDuration", "monthlyPayment"])?;
        let paid_off = match l.attribute("paidOff")? {
            "true" | "1" => true,
            "false" | "0" => false,
            _ => return None,
        };
        loan.insert("paidOff".into(), paid_off.into());
        put(&mut loan, "createdDay", attr(l, "createdDay"));
        put(&mut loan, "ltv", attr(l, "ltv"));
        put(&mut loan, "dscr", attr(l, "dscr").filter(|v| *v >= 0.0));
        if !paid_off {
            outstanding += attr(l, "restAmount")?;
        }
        let (kept, max) = if paid_off { (&mut repaid, MAX_REPAID) } else { (&mut active, MAX_LOANS) };
        if *kept == max {
            cut.insert(Cut::Loans);
            continue;
        }
        *kept += 1;
        loans.push(loan);
    }
    let mut out = Map::new();
    put(&mut out, "version", version);
    out.insert("loans".into(), loans.into());
    out.insert("outstanding".into(), outstanding.into());
    if let Some(m) = child(root, "rateModel") {
        if let (Some(base), Some(trend)) = (attr(m, "currentRate"), attr(m, "trend")) {
            // pas affiché : une borne suffit
            let history: Vec<_> = children(m, "history").take(1000).filter_map(|h| numbers(h, &["year", "rate"])).collect();
            let mut rate = Map::from_iter([("base".to_string(), base.into()), ("trend".to_string(), trend.into()), ("history".to_string(), history.into())]);
            put(&mut rate, "trendMonthsRemaining", attr(m, "trendMonthsRemaining"));
            out.insert("rate".into(), Value::Object(rate));
        }
    }
    put(&mut out, "bank", child(root, "ledger").and_then(|l| numbers(l, &["equity", "initialCapital", "totalInterestEarned", "totalOutstanding"])));
    if let Some(report) = child(root, "annualReport") {
        let mut years: Vec<_> = children(report, "entry").filter(mine).filter_map(|e| numbers(e, &["year", "interestPaid", "principalPaid", "loansOpened", "loansClosed"])).collect();
        years.sort_by(|a, b| a["year"].as_f64().unwrap_or(0.0).total_cmp(&b["year"].as_f64().unwrap_or(0.0)));
        if years.len() > MAX_YEARS {
            cut.insert(Cut::Years);
            years.drain(..years.len() - MAX_YEARS); // les plus récentes restent
        }
        out.insert("years".into(), years.into());
    }
    Some((Value::Object(out), cut))
}

fn build(files: &Files, farm_id: i64) -> Result<Built, Problem> {
    let career = parse(files, CAREER, "careerSavegame")?;
    let settings = career_settings(&career)?;
    let farms = parse(files, FARMS, "farms")?;
    let farm = children(farms.root_element(), "farm").find(|f| attr(*f, "farmId") == Some(farm_id as f64)).ok_or(Problem::NoFarm)?;
    let env = parse(files, ENVIRONMENT, "environment")?;
    let clock = Clock::read(env.root_element()).ok_or(Problem::Unreadable(ENVIRONMENT))?;
    let money = attr(farm, "money").ok_or(Problem::Unreadable(FARMS))?;

    let version_of = |name: &str| children(career.root_element(), "mod").find(|m| m.attribute("modName") == Some(name)).map(|m| clean(m.attribute("version").unwrap_or("")));
    let presence = |name: &str| match version_of(name) {
        Some(version) => json!({"present": true, "version": version}),
        None => json!({"present": false}),
    };
    let bank_version = version_of("FS25_BankCredit");
    let mut sections = vec![(
        "rules",
        json!({
            "ads": presence("FS25_AdvancedDamageSystem"),
            "bank": presence("FS25_BankCredit"),
            "pf": {"found": version_of("FS25_precisionFarming").is_some()},
            "units": {"litersToTonnes": version_of("FS25_ChangeLiter2Tonnes").is_some()},
        }),
    )];
    // Bank And Credit remet le prêt du jeu à 0 : le prêt de `farms.xml` ne vaut que sans ce mod
    let loan = if bank_version.is_none() { attr(farm, "loan") } else { None };
    let mut cut = Cuts::new();
    if bank_version.is_some() {
        if let Some(doc) = parse_optional(files, BANK, "bankcredit")? {
            if let Some((bank, lists)) = bank(doc.root_element(), farm_id, bank_version.as_deref()) {
                sections.push(("bank", bank));
                cut.extend(lists);
            }
        }
    }

    let text = |name: &str| child_text(settings, name);
    let mut out = Map::new();
    out.insert("farmName".into(), clean(farm.attribute("name").unwrap_or("")).into());
    out.insert("money".into(), money.into());
    put(&mut out, "loan", loan);
    out.insert("savegame".into(), json!({"map": text("mapTitle"), "mapId": text("mapId"), "saveDate": text("saveDate")}));
    put(&mut out, "timeScale", child_number(settings, "timeScale"));
    put(&mut out, "counts", counts(files, farm_id)?);
    put(&mut out, "weather", weather(env.root_element(), &clock));
    sections.push(("farm", Value::Object(out)));

    let mut finances = Map::from_iter([("money".to_string(), money.into()), ("stats".to_string(), finance_stats(farm))]);
    put(&mut finances, "loan", loan);
    sections.push(("finances", Value::Object(finances)));

    let (hour, minute) = clock.hour_minute();
    Ok(Built { sections, game_time: clock.json(), hour: clock.monotonic * 24 + hour, minute, money, cut })
}

/// Les mods que la sauvegarde déclare : (nom, titre, version).
fn mods(files: &Files) -> Vec<(String, String, String)> {
    let Ok(career) = parse(files, CAREER, "careerSavegame") else { return Vec::new() };
    let text = |m: Node, key: &str| clean(m.attribute(key).unwrap_or(""));
    children(career.root_element(), "mod").map(|m| (m.attribute("modName").unwrap_or("").to_string(), text(m, "title"), text(m, "version"))).filter(|(name, ..)| !name.is_empty()).collect()
}

/// La section des véhicules ; `None` si `vehicles.xml` est absent ou illisible.
fn vehicles(files: &Files, farm: i64, catalog: &mut Catalog, cut: &mut Cuts) -> Option<Value> {
    crate::fleet::section(files.get(VEHICLES)?, farm, &mods(files), catalog, cut)
}

/// La section des élevages ; `None` si `placeables.xml` est absent ou illisible.
fn husbandries(files: &Files, farm: i64, catalog: &mut Catalog, cut: &mut Cuts) -> Option<Value> {
    let career = parse(files, CAREER, "careerSavegame").ok()?;
    let env = parse(files, ENVIRONMENT, "environment").ok()?;
    let clock = Clock::read(env.root_element())?;
    let ctx = crate::herd::Context {
        farm,
        map_id: map_id(&career),
        days_per_period: clock.days_per_period as f64,
        mods: &mods(files),
        scaling: files.get(FOOD_SCALING).map(String::as_str),
    };
    crate::herd::section(files.get(PLACEABLES)?, &ctx, catalog, cut)
}

/// « MapEU » pour une carte du jeu, « NomDuMod.Carte » sinon.
fn map_id<'a>(career: &'a Document) -> &'a str {
    child(career.root_element(), "settings").and_then(|s| child(s, "mapId")).and_then(|m| m.text()).unwrap_or("").trim()
}

/// Les usines et les stocks, d'après ceux des trois fichiers qui se lisent.
fn works(files: &Files, farm: i64, catalog: &mut Catalog, cut: &mut Cuts) -> crate::works::Read {
    let career = parse(files, CAREER, "careerSavegame").ok();
    let ctx = crate::works::Context { farm, map_id: career.as_ref().map(map_id).unwrap_or(""), mods: &mods(files) };
    let text = |name: &str| files.get(name).map(String::as_str);
    crate::works::read(text(PLACEABLES), text(VEHICLES), text(ITEMS), &ctx, catalog, cut)
}

/// Le marché et les contrats, d'après ceux des fichiers qui se lisent.
fn trade(files: &Files, farm: i64, catalog: &mut Catalog, cut: &mut Cuts) -> crate::trade::Read {
    let career = parse(files, CAREER, "careerSavegame").ok();
    let settings = career.as_ref().and_then(|c| child(c.root_element(), "settings"));
    let difficulty = settings.map(|s| child_text(s, "economicDifficulty")).unwrap_or_default();
    let now = parse(files, ENVIRONMENT, "environment").ok().and_then(|env| Clock::read(env.root_element())).map(|c| c.now());
    let ctx = crate::trade::Context { farm, map_id: career.as_ref().map(map_id).unwrap_or(""), mods: &mods(files), now, difficulty: &difficulty };
    let text = |name: &str| files.get(name).map(String::as_str);
    crate::trade::read(text(PLACEABLES), text(ECONOMY), text(MISSIONS), &ctx, catalog, cut)
}

/// Les sections qui demandent les fiches du jeu et des mods, et ce qui n'a pas pu être lu : (véhicules, bâtiments, balles, prix,
/// historique des prix, contrats).
fn sheet_sections(files: &Files, farm: i64, catalog: &mut Catalog, cut: &mut Cuts) -> (Vec<(&'static str, Value)>, [bool; 6]) {
    let fleet = vehicles(files, farm, catalog, cut);
    let herds = husbandries(files, farm, catalog, cut);
    let works = works(files, farm, catalog, cut);
    let trade = trade(files, farm, catalog, cut);
    let missing = [fleet.is_none(), herds.is_none(), works.no_items, trade.market.is_none(), trade.no_economy, trade.contracts.is_none()];
    let sections = [("vehicles", fleet), ("husbandries", herds), ("productions", works.productions), ("storage", Some(works.storage)), ("market", trade.market), ("contracts", trade.contracts)];
    (sections.into_iter().filter_map(|(name, data)| Some((name, data?))).collect(), missing)
}

/// Ajoute les champs, les terres et les cultures aux sections ; la surface de la ferme, la taille et l'image de la carte vont dans `farm`.
fn add_ground(sections: &mut Vec<(&'static str, Value)>, content: (&Files, &Layers), farm: i64, pending: bool, catalog: &mut Catalog, cut: &mut Cuts) -> soil::Report {
    let (files, layers) = content;
    let (career, mods) = (parse(files, CAREER, "careerSavegame").ok(), mods(files));
    let precision = mods.iter().any(|(name, ..)| name.eq_ignore_ascii_case("FS25_precisionFarming"));
    let ctx = soil::Context { farm, map_id: career.as_ref().map(map_id).unwrap_or(""), mods: &mods, precision, pending };
    let text = |name: &str| files.get(name).map(String::as_str);
    let read = soil::read(text(FIELDS), text(FARMLAND), layers, &ctx, catalog, cut);
    if let Some(Value::Object(farm)) = sections.iter_mut().find(|(name, _)| *name == "farm").map(|(_, data)| data) {
        put(farm, "map", read.map);
        if let Some(Value::Object(counts)) = farm.get_mut("counts") {
            put(counts, "areaHa", read.hectares);
        }
    }
    sections.extend(read.sections);
    read.report
}

/// Un numéro de version par section : le même tant que son contenu ne change pas, pour que la carte ne recalcule pas ses contours.
fn seq_of(before: Option<&Arc<Section>>, data: &Value) -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    before.filter(|s| s.data == *data).map_or_else(|| NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), |s| s.seq)
}

// --- suivi --------------------------------------------------------------------------------------------------------------

pub struct Content {
    files: Files,
    /// vidées une fois lues quand elles viennent de ce PC : 20 Mo ou plus, qui se relisent sur le disque
    layers: Layers,
    /// `None` : reçue d'un serveur
    place: Option<Place>,
    /// les couches n'ont pas encore été demandées au serveur
    pending: bool,
    info: Info,
    modified: Option<SystemTime>,
    /// vient d'une copie de secours du serveur
    copy: bool,
}

impl Content {
    /// `received` pour une copie de secours, que le serveur est peut-être en train de recopier : ce que le jeu écrit toujours doit y
    /// être en entier, même ce dont l'affichage pourrait se passer. Balles, prix et contrats font exception, comme dans `savegameN` : s'ils
    /// ne se lisent pas, leur écran le dit, et s'ils arrivent plus tard le dossier a changé, donc il est relu.
    pub fn received_copy(received: Vec<(&'static str, Vec<u8>)>, modified: Option<SystemTime>) -> Result<Self, Problem> {
        if let Some((name, _)) = received.iter().find(|(name, bytes)| bytes.is_empty() && ![ITEMS, ECONOMY, MISSIONS].contains(name)) {
            return Err(Problem::Unreadable(name));
        }
        let content = Self::received(received, modified)?;
        for name in [VEHICLES, PLACEABLES] {
            let text = content.files.get(name).ok_or(Problem::Missing(name))?;
            // vide : trop gros, déjà écarté par `read_wanted`
            if !text.is_empty() && document(text).is_none() {
                return Err(Problem::Unreadable(name));
            }
        }
        Ok(Content { copy: true, ..content })
    }

    /// Les couches du terrain reçues avec elle. `None` : pas demandées.
    pub fn with_layers(self, layers: Option<Layers>) -> Self {
        Content { pending: layers.is_none(), layers: layers.unwrap_or_default(), ..self }
    }

    /// Les fichiers reçus d'un serveur, dans l'ordre de `WANTED`. Refusés tant que les trois indispensables ne se lisent pas : le jeu
    /// était peut-être en train d'écrire.
    pub fn received(received: Vec<(&'static str, Vec<u8>)>, modified: Option<SystemTime>) -> Result<Self, Problem> {
        let mut files = Files::new();
        for (name, bytes) in received {
            files.insert(name, read_wanted(&bytes[..], name)?);
        }
        let files = complete(files)?;
        let info = info(&files)?;
        Clock::read(parse(&files, ENVIRONMENT, "environment")?.root_element()).ok_or(Problem::Unreadable(ENVIRONMENT))?;
        Ok(Content { files, layers: Layers::new(), place: None, pending: true, info, modified, copy: false })
    }
}

struct Point {
    hour: i64,
    minute: i64,
    money: f64,
}

/// Ce qu'il faut savoir de la lecture précédente pour ne notifier que ce qui vient d'arriver dans la partie.
struct Told {
    served: bool,
    /// base de la partie et de la ferme
    key: String,
    /// minutes de jeu écoulées : rien n'est notifié avant ce moment-là
    at: i64,
    /// date du fichier le plus récent déjà lu
    newest: Option<SystemTime>,
    rules: crate::settings::Rules,
    view: SaveView,
    no_bank: bool,
}

impl Told {
    /// `view` montre un état plus ancien parce que le serveur est passé de `savegameN` à une copie de secours, ou l'inverse : la partie
    /// n'est pas revenue en arrière. Un retour voulu écrit un fichier plus récent que tous les autres.
    fn detour(&self, view: &SaveView) -> bool {
        let written = matches!((view.modified, self.newest), (Some(now), Some(newest)) if now > newest);
        (view.copy || self.view.copy) && !written
    }

    /// Les données d'où vient ce type d'alerte n'avaient pas été lues : on ne sait pas si l'alerte est nouvelle.
    fn blind(&self, kind: &str, now: &SaveView) -> bool {
        let v = &self.view;
        match kind {
            // un point par champ, puis vingt : une alerte peut ne venir que de là
            "harvest" | "ph" | "weeds" | "rain" => v.ground != now.ground || v.ground.no_fields || v.no_animals,
            "fuel" => v.no_vehicles,
            "contract" => v.no_contracts,
            "loan" => self.no_bank,
            "demand" => v.no_market || v.no_economy || v.no_animals || v.no_vehicles || v.no_items,
            _ => v.no_animals,
        }
    }
}

/// Suit la sauvegarde choisie : la relit quand elle change, garde le dernier état valide sinon, et tient son historique.
pub struct Follower {
    quiet: Duration,
    /// `None` : pas encore commencé
    path: Option<String>,
    seen: Option<(Result<Place, Problem>, Instant)>,
    read: Option<Result<Place, Problem>>,
    tried: Option<Instant>,
    /// relectures ratées de la même version : chacune éloigne la suivante
    failures: u32,
    current: Option<Content>,
    view: SaveView,
    remote: Remote,
    /// connexion au serveur, quand c'est la source
    link: Option<Link>,
    /// base d'historique de la partie et de la ferme affichées
    key: String,
    /// début du nom de cette base si elle vient d'un serveur : leur nombre est limité
    served: Option<String>,
    db: Option<History>,
    db_tried: Option<Instant>,
    point: Option<Point>,
    /// alertes ouvertes dans `db` : clé -> (ligne du journal, gravité) ; `None` : pas encore lues
    active: Option<HashMap<String, (i64, i64)>>,
    /// règles des alertes affichées ; `None` : à recalculer
    rules: Option<crate::settings::Rules>,
    /// la dernière lecture dont les alertes ont été calculées ; `None` : la prochaine ne notifie rien
    told: Option<Told>,
    /// envoi d'une notification (titre, texte), remplacé dans les tests
    pub toast: fn(&str, &str),
    scanned: Option<Instant>,
    known: HashMap<PathBuf, (Option<SystemTime>, Option<Found>)>,
    catalog: Catalog,
}

impl Follower {
    pub fn new(quiet: Duration, remote: Remote) -> Self {
        Self { catalog: Catalog::default(), quiet, remote, link: None, path: None, seen: None, read: None, tried: None, failures: 0, current: None, view: SaveView::default(), key: String::new(), served: None, db: None, db_tried: None, point: None, active: None, rules: None, told: None, toast: crate::notify::toast, scanned: None, known: HashMap::new() }
    }

    /// Un tour. Renvoie true si l'affichage doit changer.
    pub fn step(&mut self, cfg: &Settings, snap: &Shared, hist: &SharedView) -> bool {
        let served = cfg.source == Source::Server;
        // « Copier en tant que chemin » de Windows met des guillemets. Un vrai chemin ne contient pas de caractère nul : celui d'un
        // serveur ne peut pas être pris pour un dossier
        let path = if served { format!("\0{}\n{}", cfg.server.identity(), cfg.server.slot) } else { cfg.save_path.trim().trim_matches('"').to_string() };
        let before = self.view.clone();
        let restarted = self.path.as_ref() != Some(&path);
        if restarted {
            let (scanned, known, catalog) = (self.scanned, std::mem::take(&mut self.known), std::mem::take(&mut self.catalog));
            let chosen = if served { cfg.server.ready() && cfg.server.slot != 0 } else { !path.is_empty() };
            let view = SaveView { chosen, found: before.found.clone(), ..Default::default() };
            // une autre sauvegarde du même serveur garde la connexion
            let link = self.link.take().filter(|l| served && l.serves(&cfg.server));
            // un autre fichier de la même partie peut en être la suite (zip d'un serveur) ; un changement de source repart de zéro
            let told = self.told.take().filter(|t| t.served == served);
            *self = Follower { path: Some(path.clone()), view, scanned, known, catalog, link, told, toast: self.toast, ..Follower::new(self.quiet, self.remote.clone()) };
            let mut g = snap.write().unwrap();
            g.sections.clear();
            g.epoch += 1;
            drop(g);
            history::edit(hist, |h| *h = HistoryView::default());
        }
        self.scan();
        let sheets_changed = self.catalog.refresh(cfg.lang, &cfg.game_dir, crate::settings::game_dirs);
        self.view.game = self.catalog.game().map(Path::to_path_buf);
        self.view.wrong_game = self.catalog.wrong_folder();
        let next = if served {
            self.receive(cfg)
        } else if path.is_empty() {
            None
        } else {
            self.watch(Path::new(&path))
        };
        let shown = self.show(next, sheets_changed, cfg, snap, hist);
        if let Some(link) = &self.link {
            // des dizaines de Mo : seulement si la carte de ce PC permet de s'en servir
            link.want_layers(self.view.farm.is_some() && !self.view.ground.no_fields && self.view.ground.no_map.is_none());
        }
        let recorded = self.record(hist) | self.raise_alerts(cfg, sheets_changed, snap, hist);
        let changed = restarted || shown || self.view != before;
        if changed {
            snap.write().unwrap().save = Some(Arc::new(self.view.clone()));
        }
        changed || recorded
    }

    /// Ce que le serveur vient d'envoyer. N'attend jamais : la connexion a son propre fil.
    fn receive(&mut self, cfg: &Settings) -> Option<Content> {
        if !cfg.server.ready() {
            self.link = None;
            self.view.server = Some(ServerView::default());
            return None;
        }
        let trusted = cfg.server_keys.get(&cfg.server.key_id());
        let link = self.link.get_or_insert_with(|| Link::start(&cfg.server, trusted, &self.remote));
        link.sync(&cfg.server, trusted, &self.remote);
        self.view.server = Some(link.view());
        link.take()
    }

    /// Une version stable et complète de la sauvegarde, si elle vient d'apparaître.
    fn watch(&mut self, path: &Path) -> Option<Content> {
        let now = observe(path);
        if self.seen.as_ref().map(|(seen, _)| seen) != Some(&now) {
            self.seen = Some((now.clone(), Instant::now()));
        }
        let still = self.seen.as_ref().is_some_and(|(_, since)| since.elapsed() >= self.quiet);
        let retry = self.view.problem.is_some() && self.tried.map_or(true, |t| t.elapsed() >= retry_after(self.failures));
        if !still || (self.read.as_ref() == Some(&now) && !retry) {
            return None;
        }
        self.tried = Some(Instant::now());
        self.failures = if self.read.as_ref() == Some(&now) { self.failures + 1 } else { 0 };
        let result = now.clone().and_then(|place| {
            let files = read_files(&place)?;
            let info = info(&files)?;
            let modified = std::fs::metadata(if place.zip { place.path.clone() } else { place.path.join(CAREER) }).and_then(|m| m.modified()).ok();
            Ok(Content { files, layers: read_layers(&place), place: Some(place), pending: false, info, modified, copy: false })
        });
        if observe(path) != now {
            return None; // réécrite pendant la lecture
        }
        self.read = Some(now);
        match result {
            Ok(content) => Some(content),
            Err(p) => {
                self.view.problem = Some(p);
                None
            }
        }
    }

    /// Publie les sections si la sauvegarde, la ferme choisie ou les fiches des véhicules ont changé.
    fn show(&mut self, mut next: Option<Content>, sheets_changed: bool, cfg: &Settings, snap: &Shared, hist: &SharedView) -> bool {
        let fresh = next.is_some();
        let Some(content) = next.as_ref().or(self.current.as_ref()) else { return false };
        // une seule ferme : prise d'office ; plusieurs : celle que le joueur a choisie pour cette partie
        let farm = match &content.info.farms[..] {
            [(only, _)] => Some(*only),
            many => cfg.save_farms.get(&content.info.id).copied().filter(|id| many.iter().any(|(f, _)| f == id)),
        };
        let other_farm = farm != self.view.farm;
        if !fresh && !other_farm && !(sheets_changed && farm.is_some()) {
            return false;
        }
        let mut built = match farm.map(|id| build(&content.files, id)).transpose() {
            Ok(built) => built,
            Err(p) => {
                self.view.problem = Some(p);
                return false;
            }
        };
        // les fiches se lisent sur le disque : avant de prendre le verrou de l'affichage
        self.view.cut = Cuts::new();
        if let (Some(b), Some(id)) = (&mut built, farm) {
            let mut cut = std::mem::take(&mut b.cut);
            let (sections, missing) = sheet_sections(&content.files, id, &mut self.catalog, &mut cut);
            b.sections.extend(sections);
            // une autre ferme ou d'autres fiches : les couches de ce PC sont relues sur le disque
            let again = content.place.as_ref().filter(|_| content.layers.is_empty()).map(read_layers);
            self.view.ground = add_ground(&mut b.sections, (&content.files, again.as_ref().unwrap_or(&content.layers)), id, content.pending, &mut self.catalog, &mut cut);
            [self.view.no_vehicles, self.view.no_animals, self.view.no_items, self.view.no_market, self.view.no_economy, self.view.no_contracts] = missing;
            self.view.cut = cut;
        }
        let served = (cfg.source == Source::Server).then(|| cfg.server.history_base());
        let key = farm.map(|id| format!("{}-{}-f{id}", served.as_deref().unwrap_or("sauvegarde"), content.info.id)).unwrap_or_default();
        let (modified, copy) = (content.modified, content.copy);
        // comparées avant de prendre le verrou de l'affichage
        let before = snap.read().unwrap().sections.clone();
        let versions: Vec<u64> = built.iter().flat_map(|b| &b.sections).map(|(name, data)| seq_of(before.get(*name), data)).collect();
        let mut g = snap.write().unwrap();
        g.sections.clear();
        if let Some(b) = built {
            for ((name, data), seq) in b.sections.into_iter().zip(versions) {
                let section = Section { seq, wall: String::new(), modified: modified.unwrap_or(SystemTime::UNIX_EPOCH), game_time: b.game_time.clone(), data, mod_version: String::new(), role: String::new(), session: String::new() };
                g.sections.insert(name.into(), Arc::new(section));
            }
            crate::data::merge_plantations(&mut g);
            self.point = Some(Point { hour: b.hour, minute: b.minute, money: b.money });
        } else {
            self.point = None;
        }
        if key != self.key {
            g.epoch += 1;
            self.db = None;
            self.db_tried = None;
            self.active = None;
            (self.key, self.served) = (key, served);
            history::edit(hist, |h| *h = HistoryView::default());
        }
        self.view.info = Some(content.info.clone());
        self.view.files = WANTED.into_iter().filter(|w| content.files.contains_key(w)).collect();
        self.view.farm = farm;
        (self.view.modified, self.view.copy) = (modified, copy);
        // seules les fiches ont changé : une relecture ratée de la sauvegarde reste signalée
        if fresh || other_farm {
            self.view.problem = None;
        }
        g.save = Some(Arc::new(self.view.clone()));
        drop(g);
        self.rules = None;
        if let Some(content) = next.as_mut().filter(|c| c.place.is_some()) {
            content.layers = Layers::new();
        }
        if fresh {
            self.current = next;
        }
        true
    }

    /// Un point d'argent par sauvegarde lue. Rien n'est jamais supprimé quand une sauvegarde plus ancienne est rouverte.
    fn record(&mut self, hist: &SharedView) -> bool {
        let Some(p) = &self.point else { return false };
        if self.db_tried.is_some_and(|t| t.elapsed() < RETRY) {
            return false;
        }
        if self.db.is_none() && self.served.as_ref().is_some_and(|base| !history::has_room(base, &self.key)) {
            self.db_tried = Some(Instant::now());
            history::edit(hist, |h| h.problem = Some(history::Problem::TooMany));
            return true;
        }
        let written = (|| {
            if self.db.is_none() {
                self.db = Some(History::open(&self.key)?);
            }
            let db = self.db.as_ref().unwrap();
            db.record_saved_money(p.hour, p.minute, p.money)?;
            db.money_since(p.hour - 30 * 24)
        })();
        match written {
            Ok(mut series) => {
                series.retain(|(hour, _)| *hour <= p.hour as f64);
                history::edit(hist, |h| {
                    h.money = series;
                    h.game_day = p.hour / 24;
                    h.problem = None;
                });
                self.point = None;
                self.db_tried = None;
            }
            Err(e) => {
                self.db_tried = Some(Instant::now());
                history::edit(hist, |h| h.problem = Some(history::Problem::Open(e.to_string())));
            }
        }
        true
    }

    /// Alertes de la sauvegarde affichée, avec leur journal, leurs sourdines et leurs réglages dans la base de la partie. Recalculées
    /// quand la sauvegarde, une fiche ou une règle change, ou à la demande de l'interface (`dirty`).
    /// Notification Windows : seulement pour les alertes nouvelles d'une sauvegarde plus avancée que la précédente, même partie et même
    /// ferme. Rien si une règle ou une fiche (`sheets_changed`) a changé en même temps : l'alerte peut ne venir que de là.
    fn raise_alerts(&mut self, cfg: &Settings, sheets_changed: bool, snap: &Shared, hist: &SharedView) -> bool {
        let Some(db) = &self.db else { return false };
        let asked = hist.read().unwrap().dirty;
        if asked {
            history::edit(hist, |h| h.dirty = false);
        }
        if !asked && self.rules.as_ref() == Some(&cfg.rules) {
            return false;
        }
        let g = snap.read().unwrap().clone();
        let Some(farm) = g.sections.get("farm") else { return false };
        let at = |key: &str| crate::data::f(&farm.game_time, key) as i64;
        let (day, hour) = (at("monotonicDay"), at("monotonicDay") * 24 + at("hour"));
        let clock = format!("{:02}:{:02}", at("hour"), at("minute"));

        let _ = db.date_alerts_back(day, &clock, hour);
        // une lecture ratée (base occupée) ne doit pas passer pour « aucune sourdine » ou « aucune alerte connue » : nouvel essai au tour suivant
        let stored = || -> rusqlite::Result<_> { Ok((db.ignored_fields()?, db.prod_thresholds()?, db.snoozed_at(day)?, db.open_alerts()?)) };
        let Ok((ignored, prod_thr, snoozed, open)) = stored() else {
            self.rules = None;
            return false;
        };
        let mut now = crate::alerts::compute(&g, &cfg.rules, &ignored, &prod_thr);
        now.retain(|a| !snoozed.iter().any(|sn| sn.key == a.key()));
        now.truncate(crate::alerts::MAX_SAVED);
        let active = self.active.get_or_insert(open);
        let at = hour * 60 + at("minute");
        let newer = self.told.as_ref().filter(|t| t.key == self.key && at > t.at && t.rules == cfg.rules && !sheets_changed);
        let unsure: HashSet<String> = newer.iter().flat_map(|t| now.iter().filter(|a| t.blind(&a.kind, &self.view))).map(|a| a.title(cfg.lang)).collect();
        let mut fresh = crate::data::sync_alerts(db, &g, &now, active, (day, &clock, hour), (newer.is_some() && cfg.notify).then_some(cfg));
        fresh.retain(|(title, _)| !unsure.contains(title));
        if let Some((title, body)) = saved_message(&fresh, cfg.lang, self.view.info.as_ref().map_or("", |i| &i.date)) {
            (self.toast)(&title, &body);
        }
        let bank_mod = g.data("rules").get("bank").is_some_and(|m| crate::data::b(m, "present"));
        let before = self.told.as_ref().filter(|t| t.key == self.key);
        // après un détour par des données plus anciennes, ce qui a déjà été notifié ne l'est pas une deuxième fois
        let at = before.filter(|t| at < t.at && t.detour(&self.view)).map_or(at, |t| t.at);
        let newest = before.and_then(|t| t.newest).max(self.view.modified);
        self.told = Some(Told { served: cfg.source == Source::Server, key: self.key.clone(), at, newest, rules: cfg.rules.clone(), view: self.view.clone(), no_bank: bank_mod && g.data("bank").is_null() });
        let journal = db.journal(300).unwrap_or_default();
        let unread = db.unread_count().unwrap_or(0);
        history::edit(hist, |h| {
            h.save_key = self.key.clone();
            h.game_day = day;
            h.ignored = ignored;
            h.prod_thr = prod_thr;
            h.snoozed = snoozed;
            h.current = now;
            h.journal = journal;
            h.unread = unread;
        });
        self.rules = Some(cfg.rules.clone());
        true
    }

    /// Liste les `savegameN` du dossier du jeu ; seuls ceux qui ont changé sont relus.
    fn scan(&mut self) {
        if self.scanned.is_some_and(|t| t.elapsed() < SCAN_EVERY) {
            return;
        }
        self.scanned = Some(Instant::now());
        self.view.found = scan_dirs(&crate::settings::game_dirs(), &mut self.known);
    }
}

/// Une seule notification par lecture, avec la date de la sauvegarde : ce n'est pas du direct.
fn saved_message(fresh: &[(String, String)], lang: Lang, date: &str) -> Option<(String, String)> {
    let from = if date.is_empty() { tr(lang, "status.save").to_string() } else { trf(lang, "source.save_of", &[("date", &show_date(lang, date))]) };
    let joined = |a: &str, b: &str| [a, b].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
    match fresh {
        [] => None,
        [(title, detail)] => Some((title.clone(), joined(detail, &from))),
        many => {
            let titles: Vec<String> = many.iter().map(|(title, _)| title.clone()).collect();
            let (head, body) = crate::notify::digest(&titles, lang);
            Some((joined(&head, &from), body))
        }
    }
}

fn scan_dirs(dirs: &[PathBuf], known: &mut HashMap<PathBuf, (Option<SystemTime>, Option<Found>)>) -> Vec<Found> {
    let mut found = Vec::new();
    for entry in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(index) = name.strip_prefix("savegame").and_then(|n| n.parse::<u32>().ok()) else { continue };
        let path = entry.path();
        let Ok(modified) = std::fs::metadata(path.join(CAREER)).map(|m| m.modified().ok()) else { continue };
        if known.get(&path).map(|(m, _)| m) != Some(&modified) {
            known.insert(path.clone(), (modified, describe(index, &path)));
        }
        found.extend(known[&path].1.clone());
    }
    found.sort_by(|a, b| (a.index, &a.path).cmp(&(b.index, &b.path)));
    found
}

fn describe(index: u32, path: &Path) -> Option<Found> {
    let (name, map, date) = career_summary(std::fs::File::open(path.join(CAREER)).ok()?)?;
    Some(Found { index, path: path.to_path_buf(), name, map, date })
}

/// (nom, carte, date) d'après `careerSavegame.xml`.
pub fn career_summary(source: impl Read) -> Option<(String, String, String)> {
    let files = Files::from([(CAREER, read_bounded(source, CAREER).ok()?)]);
    let career = parse(&files, CAREER, "careerSavegame").ok()?;
    let settings = career_settings(&career).ok()?;
    Some((child_text(settings, "savegameName"), child_text(settings, "mapTitle"), child_text(settings, "saveDate")))
}

#[cfg(test)]
#[path = "save_test.rs"]
pub mod tests;
