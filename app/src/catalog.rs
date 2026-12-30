//! Fiches XML des véhicules (nom, marque, catégorie, prix, moteur, capacités) et des bâtiments (élevages, usines, stockages), règles des
//! animaux et noms des produits de la carte, quand on lit une sauvegarde sans le mod.
//! Elles viennent du jeu installé (`data/…`) et des mods du joueur (`$moddir$NomDuMod/…`, zip ou dossier) ; rien n'est extrait
//! ni modifié. Les DLC sont chiffrés : leurs fiches restent inconnues (`Missing::Dlc`).
//!
//! Fiches et zips viennent de tiers : tailles bornées, aucun chemin ne sort de son dossier, une fiche illisible est une fiche
//! absente. Seules les fiches demandées sont lues, puis gardées en mémoire tant que leurs fichiers ne changent pas.
use crate::herd::{AnimalRules, Barn};
use crate::i18n::tr;
use crate::save::{child, children, clean, document, number, read_bounded};
use crate::settings::Lang;
use crate::soil::Ground;
use crate::works::Building;
use roxmltree::Node;
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Délai entre deux regards sur le jeu et les dossiers de mods.
const SCAN_EVERY: Duration = Duration::from_secs(15);
/// Profondeur d'éléments au-delà de laquelle une fiche est refusée (les vraies restent sous 15).
const MAX_DEPTH: usize = 48;
/// Une fiche peut en compléter une autre (`parentFile`), qui peut elle-même en compléter une.
const MAX_PARENTS: usize = 4;
/// Plus grand rang accepté dans un chemin comme `designConfiguration(3)`.
const MAX_INDEX: usize = 256;
/// Éléments qu'une fiche peut ajouter à celle de son parent.
const MAX_CREATED: usize = 10_000;
/// Modifications (`set`, `remove`, `clearList`) d'une fiche à celle de son parent ; au-delà, la fiche est refusée.
const MAX_CHANGES: usize = 10_000;
/// Mémoire (approximative) des fiches gardées. Une vraie fiche en prend quelques Ko : c'est la place de plusieurs milliers.
const MAX_KEPT: usize = 64 * 1024 * 1024;
/// Longueur d'un chemin de fiche ou d'un nom de mod, en octets (une centaine en vrai) : au-delà, le fichier est donné pour illisible.
const MAX_PATH: usize = 512;
/// Ce qu'une clé gardée coûte en plus de son texte, à peu près.
const KEY_COST: usize = 128;
/// Noms de produits lus dans les fichiers d'une carte et de ses mods (300 environ dans une grande partie).
const MAX_NAMES: usize = 5_000;

/// Pourquoi une fiche manque.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Missing {
    /// contenu additionnel officiel : archive chiffrée
    Dlc,
    /// le jeu n'a pas été trouvé sur ce PC
    NoGame,
    /// le mod n'est pas dans les dossiers de mods de ce PC
    NoMod,
    /// fichier absent, illisible, mal formé ou trop gros
    Unreadable,
    /// dans l'archive chiffrée du jeu (`$dataS`)
    Locked,
}

impl Missing {
    pub fn code(self) -> &'static str {
        match self {
            Missing::Dlc => "dlc",
            Missing::NoGame => "no_game",
            Missing::NoMod => "no_mod",
            Missing::Unreadable => "unreadable",
            Missing::Locked => "locked",
        }
    }
}

/// Une variante proposée par le magasin (`<motorConfiguration …>`, `<designConfiguration …>`…).
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// identifiant enregistré dans la sauvegarde ; sans lui, c'est le rang (à partir de 1)
    save_id: Option<String>,
    /// nom affiché de la variante, s'il est lisible
    pub name: String,
    /// nom et marque que cette variante donne au véhicule
    pub vehicle_name: String,
    pub vehicle_brand: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motor {
    pub max_rpm: Option<f64>,
    pub power_kw: Option<f64>,
    pub torque_nm: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String,
    pub brand: String,
    /// clé du magasin en majuscules, comme dans l'export du mod
    pub category: String,
    pub price: Option<f64>,
    /// durée de vie (600 par défaut dans le jeu) et présence d'une puissance : règlent la perte de valeur
    pub lifetime: f64,
    pub has_power: bool,
    pub motorized: bool,
    /// « motor » -> variantes, dans l'ordre de la fiche
    items: HashMap<String, Vec<Item>>,
    motors: Vec<Motor>,
    /// par variante de `fillUnit` : capacité de chaque réservoir
    units: Vec<Vec<Option<f64>>>,
}

impl Sheet {
    /// Mémoire occupée, à peu près.
    fn weight(&self) -> usize {
        let item = |i: &Item| size_of::<Item>() + i.save_id.as_ref().map_or(0, String::len) + i.name.len() + i.vehicle_name.len() + i.vehicle_brand.len();
        let items: usize = self.items.iter().map(|(config, list)| config.len() + list.iter().map(item).sum::<usize>()).sum();
        let units: usize = self.units.iter().map(|u| size_of::<Vec<Option<f64>>>() + u.len() * size_of::<Option<f64>>()).sum();
        size_of::<Sheet>() + items + units + self.motors.len() * size_of::<Motor>()
    }

    /// Rang de la variante `id` d'une configuration.
    fn index(&self, config: &str, id: &str) -> Option<usize> {
        let items = self.items.get(config)?;
        items.iter().position(|i| i.save_id.as_deref() == Some(id)).or_else(|| id.parse::<usize>().ok()?.checked_sub(1).filter(|i| *i < items.len()))
    }

    pub fn item(&self, config: &str, id: &str) -> Option<&Item> {
        self.items.get(config)?.get(self.index(config, id)?)
    }

    /// Moteur de la variante choisie, la première à défaut.
    pub fn motor(&self, id: Option<&str>) -> Option<Motor> {
        self.motors.get(id.and_then(|id| self.index("motor", id)).unwrap_or(0)).copied()
    }

    /// Capacité du réservoir `unit` (à partir de 1) de la variante choisie.
    pub fn capacity(&self, id: Option<&str>, unit: usize) -> Option<f64> {
        let units = self.units.get(id.and_then(|id| self.index("fillUnit", id)).unwrap_or(0))?;
        (*units.get(unit.checked_sub(1)?)?).filter(|c| *c > 0.0 && *c < 1e9)
    }
}

// --- arbre modifiable ---------------------------------------------------------------------------------------------------

/// Élément XML recopié : une fiche avec `parentFile` part de celle du parent, qu'elle modifie.
#[derive(Clone, Debug, Default)]
pub struct El {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<El>,
}

impl El {
    pub fn copy(node: Node, depth: usize) -> Option<El> {
        if depth > MAX_DEPTH {
            return None;
        }
        Some(El {
            name: node.tag_name().name().to_string(),
            attrs: node.attributes().map(|a| (a.name().to_string(), a.value().to_string())).collect(),
            text: node.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect::<String>().trim().to_string(),
            children: node.children().filter(|c| c.is_element()).map(|c| El::copy(c, depth + 1)).collect::<Option<_>>()?,
        })
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.attr(name).and_then(number)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn at(&self, path: &[&str]) -> Option<&El> {
        path.iter().try_fold(self, |el, name| el.children.iter().find(|c| c.name == *name))
    }

    pub fn children(&self) -> impl Iterator<Item = (&str, &El)> {
        self.children.iter().map(|c| (c.name.as_str(), c))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn each<'a>(&'a self, visit: &mut impl FnMut(&'a El)) {
        for c in &self.children {
            visit(c);
            c.each(visit);
        }
    }

    /// `designConfiguration(3)` -> (nom, rang)
    fn step(segment: &str) -> Option<(&str, usize)> {
        match segment.split_once('(') {
            None => Some((segment, 0)),
            Some((name, rank)) => rank.strip_suffix(')')?.parse().ok().filter(|i| *i <= MAX_INDEX).map(|i| (name, i)),
        }
    }

    /// Chemin « vehicle.a.b(2)#attribut » : les étapes sous la racine, et l'attribut.
    fn path(path: &str) -> Option<(Vec<(&str, usize)>, Option<&str>)> {
        let (path, attr) = path.split_once('#').map_or((path, None), |(p, a)| (p, Some(a)));
        let steps = path.split('.').skip(1).map(El::step).collect::<Option<Vec<_>>>()?;
        (steps.len() <= MAX_DEPTH).then_some((steps, attr))
    }

    fn position(&self, name: &str, rank: usize) -> Option<usize> {
        self.children.iter().enumerate().filter(|(_, c)| c.name == name).nth(rank).map(|(i, _)| i)
    }

    /// `budget` : nombre d'éléments que la fiche peut encore créer.
    fn set(&mut self, path: &str, value: &str, budget: &mut usize) {
        let Some((steps, attr)) = El::path(path) else { return };
        let mut el = self;
        for (name, rank) in steps {
            while el.position(name, rank).is_none() {
                let Some(left) = budget.checked_sub(1) else { return };
                *budget = left;
                el.children.push(El { name: name.to_string(), ..Default::default() });
            }
            let i = el.position(name, rank).unwrap();
            el = &mut el.children[i];
        }
        match attr {
            None => el.text = value.to_string(),
            Some(attr) => {
                el.attrs.retain(|(k, _)| k != attr);
                el.attrs.push((attr.to_string(), value.to_string()));
            }
        }
    }

    fn remove(&mut self, path: &str) {
        let Some((mut steps, attr)) = El::path(path) else { return };
        let last = if attr.is_none() { steps.pop() } else { None };
        let mut el = self;
        for (name, rank) in steps {
            let Some(i) = el.position(name, rank) else { return };
            el = &mut el.children[i];
        }
        if let Some(attr) = attr {
            el.attrs.retain(|(k, _)| k != attr);
        } else if let Some(i) = last.and_then(|(name, rank)| el.position(name, rank)) {
            el.children.remove(i);
        }
    }

    /// Vide une liste d'éléments de même nom, sauf celui de rang `keep` (à partir de 1, d'après les fiches du jeu).
    fn clear_list(&mut self, path: &str, keep: Option<usize>) {
        let Some((mut steps, None)) = El::path(path) else { return };
        let Some((list, _)) = steps.pop() else { return };
        let mut el = self;
        for (name, rank) in steps {
            let Some(i) = el.position(name, rank) else { return };
            el = &mut el.children[i];
        }
        let mut rank = 0;
        el.children.retain(|c| {
            rank += (c.name == list) as usize;
            c.name != list || Some(rank) == keep
        });
    }
}

// --- emplacements -------------------------------------------------------------------------------------------------------

/// Où se trouve une fiche.
#[derive(Clone, Debug, PartialEq)]
enum Loc {
    Game(Vec<String>),
    Mod(String, Vec<String>),
    Dlc,
}

/// Les étapes d'un chemin relatif ; `None` s'il est vide, sort de son dossier ou désigne un disque.
fn parts(path: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            p if p.contains(':') => return None,
            p => out.push(p.to_string()),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Chemin écrit dans la sauvegarde ou dans une fiche. `base` : le mod de la fiche qui le cite, pour un chemin sans préfixe.
fn locate(path: &str, base: Option<&str>) -> Option<Loc> {
    if path.len() > MAX_PATH || base.is_some_and(|b| b.len() > MAX_PATH) {
        return None;
    }
    let path = path.trim().replace('\\', "/");
    if let Some(rest) = path.strip_prefix("$moddir$") {
        let (name, rest) = rest.split_once('/')?;
        return Some(Loc::Mod(name.to_string(), parts(rest)?));
    }
    if path.starts_with("$pdlcdir$") {
        return Some(Loc::Dlc);
    }
    let plain = path.strip_prefix('$').unwrap_or(&path);
    if plain.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data/")) {
        // après simplification, on doit toujours être dans `data`
        return parts(plain).filter(|p| p.len() > 1 && p[0].eq_ignore_ascii_case("data")).map(Loc::Game);
    }
    Some(Loc::Mod(base?.to_string(), parts(&path)?))
}

/// Un fichier sous `root`, sans tenir compte de la casse. Chaque étape est cherchée dans la liste du dossier : un nom réservé de
/// Windows (`CON`…) ne peut donc pas être ouvert.
fn walk(root: &Path, parts: &[String]) -> Option<PathBuf> {
    let found = parts.iter().try_fold(root.to_path_buf(), |dir, wanted| {
        let names: Vec<_> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.file_name()).collect();
        let exact = names.iter().find(|n| n.to_str() == Some(wanted.as_str()));
        let name = exact.or_else(|| names.iter().find(|n| n.to_string_lossy().to_lowercase() == wanted.to_lowercase()))?;
        Some(dir.join(name))
    })?;
    found.is_file().then_some(found)
}

#[derive(Clone, Debug, PartialEq)]
struct ModFile {
    path: PathBuf,
    unpacked: bool,
    modified: Option<SystemTime>,
    len: u64,
}

/// Les mods d'un dossier : nom en minuscules -> fichier.
type Folder = HashMap<String, ModFile>;

fn scan_folder(dir: &Path) -> Folder {
    let mut mods = Folder::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        // un lien est suivi ; sinon les informations de la liste suffisent
        let meta = if entry.file_type().is_ok_and(|t| t.is_symlink()) { std::fs::metadata(&path) } else { entry.metadata() };
        let Ok(meta) = meta else { continue };
        let zip = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        let name = if meta.is_dir() { path.file_name() } else if zip { path.file_stem() } else { None };
        let Some(name) = name.map(|n| n.to_string_lossy().to_lowercase()) else { continue };
        // zip et dossier du même nom : le zip
        if meta.is_dir() && mods.contains_key(&name) {
            continue;
        }
        mods.insert(name, ModFile { path, unpacked: meta.is_dir(), modified: meta.modified().ok(), len: meta.len() });
    }
    mods
}

/// Le dossier de mods choisi dans les réglages du jeu (`modsDirectoryOverride`).
fn moved_mods(game_dir: &Path) -> Option<PathBuf> {
    let settings = read_bounded(std::fs::File::open(game_dir.join("gameSettings.xml")).ok()?, "gameSettings.xml").ok()?;
    let doc = document(&settings)?;
    let moved = child(doc.root_element(), "modsDirectoryOverride").filter(|o| o.attribute("active") == Some("true"))?;
    moved.attribute("directory").map(str::trim).filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// Dossiers que le joueur a lui-même choisis ou installés : `docs` et les dossiers habituels de FS25, leurs mods déplacés, le jeu.
/// Un chemin réseau écrit par un mod ou dans un export n'est ouvert que s'il est dans l'un d'eux. `typed` : dossier du jeu saisi.
pub fn player_folders(docs: Option<&Path>, typed: &str) -> Vec<PathBuf> {
    let mut dirs = crate::settings::game_dirs();
    dirs.extend(docs.map(Path::to_path_buf));
    let moved: Vec<PathBuf> = dirs.iter().filter_map(|d| moved_mods(d)).collect();
    dirs.extend(moved);
    let typed = typed.trim().trim_matches('"');
    if !typed.is_empty() {
        dirs.extend(game_root(Path::new(typed)));
    }
    dirs.extend(installed_games());
    dirs
}

/// Dossiers de mods d'un dossier FS25 : celui des réglages du jeu, `mods`, puis ses voisins (« mods Deutschland »), que certains
/// joueurs échangent d'une carte à l'autre.
fn mods_folders(game_dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = moved_mods(game_dir).into_iter().collect();
    dirs.push(game_dir.join("mods"));
    let mut others: Vec<PathBuf> = std::fs::read_dir(game_dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    others.retain(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).is_some_and(|n| n.starts_with("mods") && n != "modsettings"));
    others.sort();
    for d in others {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

/// Le dossier du jeu désigné par `path` : lui-même, son dossier `data`, ou un fichier posé dedans (l'exécutable).
fn game_root(path: &Path) -> Option<PathBuf> {
    path.ancestors().take(3).find(|d| d.join("data").join("vehicles").is_dir()).map(Path::to_path_buf)
}

/// Bibliothèques Steam (`libraryfolders.vdf`) : les lignes `"path"  "D:\\SteamLibrary"`.
fn steam_libraries(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|l| {
            let mut words = l.split('"').skip(1).step_by(2);
            (words.next()?.eq_ignore_ascii_case("path")).then(|| words.next())?.map(|p| PathBuf::from(p.replace("\\\\", "\\")))
        })
        .collect()
}

/// Le jeu dans les bibliothèques de ces installations de Steam.
fn steam_games(steam: &[PathBuf]) -> Vec<PathBuf> {
    let mut libraries = steam.to_vec();
    for s in steam {
        let vdf = std::fs::File::open(s.join("steamapps").join("libraryfolders.vdf")).ok().and_then(|f| read_bounded(f, "libraryfolders.vdf").ok());
        libraries.extend(steam_libraries(vdf.as_deref().unwrap_or("")));
    }
    libraries.iter().map(|l| l.join("steamapps").join("common").join("Farming Simulator 25")).collect()
}

/// Où le jeu peut être installé : Steam, puis les programmes installés de Windows, puis les dossiers habituels.
fn installed_games() -> Vec<PathBuf> {
    let mut candidates = steam_games(&registry::steam());
    candidates.extend(registry::installed());
    for root in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"].iter().filter_map(std::env::var_os) {
        candidates.extend(["Farming Simulator 2025", "Farming Simulator 25"].map(|name| Path::new(&root).join(name)));
        candidates.extend(steam_games(&[Path::new(&root).join("Steam")]));
    }
    candidates.retain(|c| c.is_absolute());
    candidates
}

fn find_game() -> Option<PathBuf> {
    installed_games().iter().find_map(|c| game_root(c))
}

#[cfg(windows)]
mod registry {
    use std::ffi::c_void;
    use std::path::PathBuf;

    type Key = isize;
    // les clés prédéfinies sont des entiers signés de 32 bits étendus à la taille d'un pointeur
    const CURRENT_USER: Key = 0x8000_0001u32 as i32 as isize;
    const LOCAL_MACHINE: Key = 0x8000_0002u32 as i32 as isize;
    const TEXT_ONLY: u32 = 0x2;
    const READ: u32 = 0x2_0019;
    const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    /// vues 64 et 32 bits du registre : (option de `RegGetValueW`, option de `RegOpenKeyExW`)
    const VIEWS: [(u32, u32); 2] = [(0x1_0000, 0x100), (0x2_0000, 0x200)];

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: Key, subkey: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
        fn RegOpenKeyExW(key: Key, subkey: *const u16, options: u32, access: u32, out: *mut Key) -> i32;
        fn RegEnumKeyExW(key: Key, index: u32, name: *mut u16, len: *mut u32, reserved: *mut u32, class: *mut u16, class_len: *mut u32, time: *mut c_void) -> i32;
        fn RegCloseKey(key: Key) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn text(key: Key, subkey: &str, value: &str, view: u32) -> Option<String> {
        let (subkey, value) = (wide(subkey), wide(value));
        let mut buffer = [0u16; 2048];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        // SAFETY: les chaînes finissent par zéro et `size` est la taille du tampon en octets ; Windows n'écrit pas au-delà.
        let status = unsafe { RegGetValueW(key, subkey.as_ptr(), value.as_ptr(), TEXT_ONLY | view, std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut size) };
        let len = buffer.iter().position(|c| *c == 0)?;
        (status == 0 && len > 0).then(|| String::from_utf16_lossy(&buffer[..len]))
    }

    fn subkeys(key: Key, path: &str, view: u32) -> Vec<String> {
        let mut names = Vec::new();
        let mut opened: Key = 0;
        // SAFETY: `opened` n'est utilisée que si l'ouverture a réussi, et refermée une fois ; `len` est la taille du tampon en caractères.
        unsafe {
            if RegOpenKeyExW(key, wide(path).as_ptr(), 0, READ | view, &mut opened) != 0 {
                return names;
            }
            for index in 0..10_000 {
                let mut buffer = [0u16; 256];
                let mut len = buffer.len() as u32;
                if RegEnumKeyExW(opened, index, buffer.as_mut_ptr(), &mut len, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) != 0 {
                    break;
                }
                names.push(String::from_utf16_lossy(&buffer[..(len as usize).min(buffer.len())]));
            }
            RegCloseKey(opened);
        }
        names
    }

    /// Dossiers d'installation de Steam.
    pub fn steam() -> Vec<PathBuf> {
        let user = text(CURRENT_USER, "Software\\Valve\\Steam", "SteamPath", 0);
        let machine = VIEWS.iter().filter_map(|(view, _)| text(LOCAL_MACHINE, "SOFTWARE\\Valve\\Steam", "InstallPath", *view));
        user.into_iter().chain(machine).map(PathBuf::from).collect()
    }

    /// Dossiers des programmes installés qui s'appellent Farming Simulator 25 (installation GIANTS, ou Steam).
    pub fn installed() -> Vec<PathBuf> {
        let mut found = Vec::new();
        for key in [LOCAL_MACHINE, CURRENT_USER] {
            for (get, open) in VIEWS {
                for name in subkeys(key, UNINSTALL, open) {
                    let path = format!("{UNINSTALL}\\{name}");
                    let is_game = text(key, &path, "DisplayName", get).is_some_and(|n| n.starts_with("Farming Simulator 25") || n.starts_with("Farming Simulator 2025"));
                    found.extend(is_game.then(|| text(key, &path, "InstallLocation", get)).flatten().map(|p| PathBuf::from(p.trim_matches('"'))));
                }
            }
        }
        found
    }
}

#[cfg(not(windows))]
mod registry {
    pub fn steam() -> Vec<std::path::PathBuf> {
        Vec::new()
    }
    pub fn installed() -> Vec<std::path::PathBuf> {
        Vec::new()
    }
}

// --- un mod ouvert ------------------------------------------------------------------------------------------------------

enum Store {
    /// l'archive et ses entrées : nom en minuscules -> rang
    Zip(Box<zip::ZipArchive<std::io::BufReader<std::fs::File>>>, HashMap<String, usize>),
    Dir(PathBuf),
}

impl Store {
    fn open(file: &ModFile) -> Option<Store> {
        if file.unpacked {
            return Some(Store::Dir(file.path.clone()));
        }
        // seul l'index du zip est lu ici : une carte de plus d'un Go s'ouvre aussi vite qu'un petit mod
        let zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(&file.path).ok()?)).ok()?;
        let names = (0..zip.len()).filter_map(|i| Some((zip.name_for_index(i)?.ok()?.replace('\\', "/").to_lowercase(), i))).collect();
        Some(Store::Zip(Box::new(zip), names))
    }

    fn read(&mut self, parts: &[String]) -> Option<String> {
        match self {
            Store::Dir(root) => read_bounded(std::fs::File::open(walk(root, parts)?).ok()?, "").ok(),
            Store::Zip(zip, names) => {
                let index = *names.get(&parts.join("/").to_lowercase())?;
                read_bounded(zip.by_index(index).ok()?, "").ok()
            }
        }
    }

    /// Donne un fichier à lire en flux ; `None` s'il est absent.
    fn stream(&mut self, parts: &[String], read: &mut dyn FnMut(&mut dyn BufRead)) -> Option<()> {
        match self {
            Store::Dir(root) => read(&mut BufReader::new(std::fs::File::open(walk(root, parts)?).ok()?)),
            Store::Zip(zip, names) => {
                let index = *names.get(&parts.join("/").to_lowercase())?;
                read(&mut BufReader::new(zip.by_index(index).ok()?));
            }
        }
        Some(())
    }
}

/// Textes et marques déclarés par un mod.
#[derive(Default)]
struct Words {
    texts: HashMap<String, String>,
    brands: HashMap<String, String>,
}

/// Langues essayées dans l'ordre, comme le jeu : celle du joueur, l'anglais, l'allemand.
fn languages(lang: Lang) -> [&'static str; 3] {
    let own = match lang {
        Lang::Fr => "fr",
        Lang::En => "en",
        Lang::Pl => "pl",
    };
    [own, "en", "de"]
}

fn read_words(store: &mut Store, lang: Lang) -> Words {
    let mut words = Words::default();
    let Some(desc) = store.read(&["modDesc.xml".to_string()]) else { return words };
    let Some(doc) = document(&desc) else { return words };
    let root = doc.root_element();
    read_texts(store, root, lang, &mut words.texts);
    for b in child(root, "brands").into_iter().flat_map(|b| children(b, "brand")) {
        if let (Some(name), Some(title)) = (b.attribute("name"), b.attribute("title")) {
            let title = match title.strip_prefix("$l10n_") {
                Some(key) => words.texts.get(key).cloned(),
                None => Some(clean(title)),
            };
            words.brands.extend(title.map(|t| (name.to_uppercase(), t)));
        }
    }
    words
}

fn read_texts(store: &mut Store, desc: Node, lang: Lang, texts: &mut HashMap<String, String>) {
    let Some(l10n) = child(desc, "l10n") else { return };
    // de la langue de repli à celle du joueur : la dernière lue l'emporte
    for code in languages(lang).iter().rev() {
        for t in children(l10n, "text") {
            if let (Some(name), Some(text)) = (t.attribute("name"), child(t, code).and_then(|c| c.text())) {
                texts.insert(name.to_string(), clean(text));
            }
        }
        let file = l10n.attribute("filenamePrefix").and_then(|p| parts(&format!("{}_{code}.xml", p.replace('\\', "/"))));
        let Some(text) = file.and_then(|f| store.read(&f)) else { continue };
        let Some(doc) = document(&text) else { continue };
        for n in doc.descendants() {
            // deux formes : <e k="clé" v="texte"/> et <text name="clé" text="texte"/>
            let pair = n.attribute("k").zip(n.attribute("v")).or_else(|| n.attribute("name").zip(n.attribute("text")));
            if let Some((key, text)) = pair {
                texts.insert(key.to_string(), clean(text));
            }
        }
    }
}

struct OpenMod {
    store: Store,
    words: Option<Words>,
}

// --- catalogue ----------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
struct Places {
    game: Option<PathBuf>,
    /// dans l'ordre de préférence des réglages du jeu
    folders: Vec<Folder>,
}

/// Prix de base d'un produit (€ par litre) et son facteur chaque mois.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Economy {
    pub base: f64,
    pub factors: [f64; 12],
}

impl Economy {
    /// `<economy pricePerLiter><factors><factor period value/>…` ; un mois absent vaut 1, comme dans le jeu.
    fn read(fill_type: &El) -> Option<Economy> {
        let el = fill_type.at(&["economy"])?;
        let base = el.number("pricePerLiter").filter(|p| (0.0..1e6).contains(p))?;
        let mut factors = [1.0; 12];
        for f in el.at(&["factors"]).into_iter().flat_map(|f| f.all("factor")) {
            let month = f.attr("period").and_then(|p| p.trim().parse::<usize>().ok()).filter(|p| (1..=12).contains(p));
            if let Some((month, value)) = month.zip(f.number("value").filter(|v| (0.0..=100.0).contains(v))) {
                factors[month - 1] = value;
            }
        }
        Some(Economy { base, factors })
    }
}

/// Ce que les fichiers du jeu, de la carte et des mods disent des produits.
#[derive(Clone, Debug, Default)]
pub struct Goods {
    /// noms donnés par la carte ou un mod ; ceux du jeu sont illisibles (voir `products.rs`)
    pub names: HashMap<String, String>,
    pub prices: HashMap<String, Economy>,
}

pub struct Catalog {
    lang: Lang,
    /// dossier du jeu saisi dans les Paramètres ; vide = cherché
    wanted: String,
    places: Places,
    /// rangs de `places.folders`, le dossier qui contient le plus de mods de la sauvegarde d'abord
    order: Vec<usize>,
    scanned: Option<Instant>,
    sheets: HashMap<String, Result<Arc<Sheet>, Missing>>,
    barns: HashMap<String, Result<Arc<Barn>, Missing>>,
    buildings: HashMap<String, Result<Arc<Building>, Missing>>,
    /// place encore libre pour les fiches gardées, leurs chemins (ceux des fiches absentes aussi) et `used`
    room: usize,
    /// le cache a déjà été vidé depuis `begin`
    emptied: bool,
    /// (carte, mods lus, noms de leurs produits)
    names: Option<(String, Vec<String>, Arc<HashMap<String, String>>)>,
    /// (carte, mods qu'on peut lire, produits cherchés, ce qu'on en sait)
    goods: Option<(String, Vec<String>, BTreeSet<String>, Arc<Goods>)>,
    /// (carte, règles de ses animaux)
    rules: Option<(String, Arc<AnimalRules>)>,
    /// (carte, ses champs, ses parcelles et ses cultures)
    ground: Option<(String, Arc<Ground>)>,
    /// mods cherchés pour les fiches en mémoire, parents compris : seuls leurs changements comptent
    used: BTreeSet<String>,
    open: HashMap<String, Option<OpenMod>>,
}

impl Default for Catalog {
    fn default() -> Self {
        Catalog { lang: Lang::En, wanted: String::new(), places: Places::default(), order: Vec::new(), scanned: None, sheets: HashMap::new(), barns: HashMap::new(), buildings: HashMap::new(), room: MAX_KEPT, emptied: false, names: None, goods: None, rules: None, ground: None, used: BTreeSet::new(), open: HashMap::new() }
    }
}

impl Catalog {
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Oublie ce qui a été lu.
    fn forget(&mut self) {
        self.sheets.clear();
        self.barns.clear();
        self.buildings.clear();
        self.names = None;
        self.goods = None;
        self.room = MAX_KEPT;
        self.rules = None;
        self.ground = None;
    }

    /// Réserve de la place. Cache plein : il est vidé, mais une seule fois par lecture d'une sauvegarde, sinon des fiches énormes citées à
    /// tour de rôle seraient relues sans fin. Ensuite, ce qui n'a plus de place est donné pour illisible, jusqu'à ce que le cache soit vidé de nouveau.
    fn reserve(&mut self, weight: usize) -> Result<(), Missing> {
        if self.room < weight && !self.emptied {
            self.emptied = true;
            self.forget();
            // seuls les noms de mods absents peuvent être sans fin
            let Catalog { used, places, .. } = self;
            used.retain(|m| places.folders.iter().any(|f| f.contains_key(m)));
        }
        self.room = self.room.checked_sub(weight).ok_or(Missing::Unreadable)?;
        Ok(())
    }

    /// Réserve la place d'une fiche. Plus de place : elle est donnée pour illisible.
    fn keep<T>(&mut self, sheet: T, weight: usize) -> Result<Arc<T>, Missing> {
        self.reserve(weight)?;
        Ok(Arc::new(sheet))
    }

    /// La clé sous laquelle une fiche sera gardée, lisible ou non. Refusée : rien n'est retenu.
    fn key(&mut self, key: String) -> Result<String, Missing> {
        if key.len() > MAX_PATH {
            return Err(Missing::Unreadable);
        }
        self.reserve(key.len() + KEY_COST)?;
        Ok(key)
    }

    /// Ce mod a servi, ou aurait servi s'il était là.
    fn uses(&mut self, name: &str) {
        let name = name.to_lowercase();
        if !self.used.contains(&name) && self.reserve(name.len() + KEY_COST).is_ok() {
            self.used.insert(name);
        }
    }

    /// Suit les réglages et les dossiers. Renvoie true si des fiches peuvent avoir changé : elles seront relues.
    pub fn refresh(&mut self, lang: Lang, game_dir: &str, docs: impl FnOnce() -> Vec<PathBuf>) -> bool {
        let wanted = game_dir.trim().trim_matches('"');
        let asked = lang != self.lang || wanted != self.wanted || self.scanned.is_none();
        if !asked && self.scanned.is_some_and(|t| t.elapsed() < SCAN_EVERY) {
            return false;
        }
        self.scanned = Some(Instant::now());
        (self.lang, self.wanted) = (lang, wanted.to_string());
        let typed = if wanted.is_empty() { None } else { game_root(Path::new(wanted)) };
        let places = Places {
            // le jeu ne se déplace pas pendant qu'on lit : pas de nouvelle recherche tant qu'il est là
            game: typed.or_else(|| self.places.game.clone().filter(|_| !asked).and_then(|g| game_root(&g))).or_else(find_game),
            folders: docs().iter().flat_map(|d| mods_folders(d)).map(|d| scan_folder(&d)).collect(),
        };
        let old = std::mem::replace(&mut self.places, places);
        let find = |p: &Places, order: &[usize], name: &str| order.iter().filter_map(|i| p.folders.get(*i)).chain(&p.folders).find_map(|f| f.get(name)).cloned();
        let changed = asked || old.game != self.places.game || self.used.iter().any(|m| find(&old, &self.order, m) != find(&self.places, &self.order, m));
        if changed {
            self.forget();
            self.used.clear();
        }
        changed
    }

    pub fn game(&self) -> Option<&Path> {
        self.places.game.as_deref()
    }

    /// Un dossier du jeu est saisi, mais le jeu n'y est pas.
    pub fn wrong_folder(&self) -> bool {
        !self.wanted.is_empty() && game_root(Path::new(&self.wanted)).is_none()
    }

    /// Avant de lire les fiches d'une sauvegarde : `mods` = les mods qu'elle déclare. Le dossier qui en a le plus passe devant, pour
    /// ne pas prendre la version d'un mod destinée à une autre carte.
    pub fn begin<'a>(&mut self, mods: impl Iterator<Item = &'a str>) {
        self.emptied = false;
        let mods: Vec<String> = mods.map(str::to_lowercase).collect();
        let score = |i: &usize| mods.iter().filter(|m| self.places.folders[*i].contains_key(*m)).count();
        let mut order: Vec<usize> = (0..self.places.folders.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(score(i)));
        if order != self.order {
            self.order = order;
            self.forget();
        }
    }

    /// Les fiches sont lues : ferme les zips (le jeu et le joueur doivent pouvoir les remplacer).
    pub fn end(&mut self) {
        self.open.clear();
    }

    /// La fiche désignée par la sauvegarde.
    pub fn sheet(&mut self, file: &str) -> Result<Arc<Sheet>, Missing> {
        let key = file.to_lowercase();
        if let Some(known) = self.sheets.get(&key) {
            return known.clone();
        }
        let key = self.key(key)?;
        let sheet = self.load(file, None, None, 0, "vehicle").and_then(|(root, name)| {
            let sheet = self.extract(&root, name.as_deref());
            let weight = sheet.weight();
            self.keep(sheet, weight)
        });
        self.sheets.insert(key, sheet.clone());
        sheet
    }

    /// La fiche d'un bâtiment désignée par la sauvegarde.
    pub fn barn(&mut self, file: &str) -> Result<Arc<Barn>, Missing> {
        let key = file.to_lowercase();
        if let Some(known) = self.barns.get(&key) {
            return known.clone();
        }
        let key = self.key(key)?;
        let barn = self.load(file, None, None, 0, "placeable").and_then(|(root, name)| {
            let title = self.title(root.at(&["storeData"]), name.as_deref());
            let barn = Barn::read(&root, title);
            let weight = barn.weight();
            self.keep(barn, weight)
        });
        self.barns.insert(key, barn.clone());
        barn
    }

    /// Les chaînes et les stockages d'un bâtiment désigné par la sauvegarde.
    pub fn building(&mut self, file: &str) -> Result<Arc<Building>, Missing> {
        let key = file.to_lowercase();
        if let Some(known) = self.buildings.get(&key) {
            return known.clone();
        }
        let key = self.key(key)?;
        let building = self.load(file, None, None, 0, "placeable").and_then(|(root, name)| {
            let title = self.title(root.at(&["storeData"]), name.as_deref());
            let building = Building::read(&root, title, &mut |raw, params| self.text(raw, params, name.as_deref()));
            let weight = building.weight();
            self.keep(building, weight)
        });
        self.buildings.insert(key, building.clone());
        building
    }

    /// Les noms de produits que la carte puis ces mods définissent, par clé de produit. Un nom que rien ne traduit n'y est pas.
    pub fn product_names(&mut self, map_id: &str, mods: Vec<String>) -> Arc<HashMap<String, String>> {
        if let Some((.., names)) = self.names.as_ref().filter(|(map, from, _)| map == map_id && *from == mods) {
            return names.clone();
        }
        let mut names = HashMap::new();
        if let Ok((map, base, folder)) = self.map_file(map_id) {
            self.add_names(&map, base.as_deref(), &folder, &mut names);
        }
        for name in &mods {
            if let Ok((desc, base, folder)) = self.tree("modDesc.xml", Some(name), None, "modDesc") {
                self.add_names(&desc, base.as_deref(), &folder, &mut names);
            }
        }
        let names = Arc::new(names);
        self.names = Some((map_id.to_string(), mods, names.clone()));
        names
    }

    /// Les produits du fichier que `el` désigne par `<fillTypes filename>`, ou qu'il contient lui-même.
    fn add_names(&mut self, el: &El, base: Option<&str>, folder: &[String], names: &mut HashMap<String, String>) {
        let Some(list) = el.at(&["fillTypes"]) else { return };
        let other = list.attr("filename").and_then(|file| self.tree(file, base, Some(folder), "").ok());
        let (list, base) = other.as_ref().map_or((list, base), |(el, base, _)| (el, base.as_deref()));
        let mut found: Vec<(String, String)> = Vec::new();
        list.each(&mut |e| {
            if e.name == "fillType" && found.len() < MAX_NAMES {
                found.extend(e.attr("name").zip(e.attr("title")).map(|(name, title)| (clean(name).to_uppercase(), title.to_string())));
            }
        });
        for (product, title) in found {
            let title = match title.trim().strip_prefix("$l10n_") {
                Some(key) => self.translate(key, base),
                None => Some(clean(&title)),
            };
            if let Some(title) = title.filter(|t| !t.is_empty() && (names.len() < MAX_NAMES || names.contains_key(&product))) {
                names.insert(product, title);
            }
        }
    }

    /// Prix et noms des produits : ceux de la carte, puis du jeu, puis de ces mods, lus dans l'ordre jusqu'à connaître tous les produits
    /// `wanted`. Le premier qui parle d'un produit l'emporte.
    pub fn goods(&mut self, map_id: &str, mods: Vec<String>, wanted: BTreeSet<String>) -> Arc<Goods> {
        if let Some((.., goods)) = self.goods.as_ref().filter(|(map, from, asked, _)| map == map_id && *from == mods && *asked == wanted) {
            return goods.clone();
        }
        let mut goods = Goods::default();
        if let Ok((map, base, folder)) = self.map_file(map_id) {
            self.add_goods(&map, base.as_deref(), &folder, &mut goods);
        }
        if let Ok((game, ..)) = self.tree("data/maps/maps_fillTypes.xml", None, None, "") {
            self.add_goods(&game, None, &[], &mut goods);
        }
        for name in &mods {
            if wanted.iter().all(|p| goods.prices.contains_key(p)) {
                break;
            }
            let opened = self.open.contains_key(&name.to_lowercase());
            if let Ok((desc, base, folder)) = self.tree("modDesc.xml", Some(name), None, "modDesc") {
                self.add_goods(&desc, base.as_deref(), &folder, &mut goods);
            }
            if !opened {
                // une partie déclare parfois des centaines de mods : pas tous ouverts à la fois
                self.open.remove(&name.to_lowercase());
            }
        }
        let goods = Arc::new(goods);
        self.goods = Some((map_id.to_string(), mods, wanted, goods.clone()));
        goods
    }

    /// Comme `add_names`, avec les prix. `base` vaut `None` pour le fichier du jeu, dont les noms ne se lisent pas.
    fn add_goods(&mut self, el: &El, base: Option<&str>, folder: &[String], goods: &mut Goods) {
        let Some(list) = el.at(&["fillTypes"]) else { return };
        let other = list.attr("filename").and_then(|file| self.tree(file, base, Some(folder), "").ok());
        let (list, base) = other.as_ref().map_or((list, base), |(el, base, _)| (el, base.as_deref()));
        let mut found: Vec<&El> = Vec::new();
        list.each(&mut |e| {
            if e.name == "fillType" && found.len() < MAX_NAMES {
                found.push(e);
            }
        });
        for e in found {
            let Some(product) = e.attr("name").map(|n| clean(n).to_uppercase()) else { continue };
            if let Some(economy) = Economy::read(e).filter(|_| goods.prices.len() < MAX_NAMES) {
                goods.prices.entry(product.clone()).or_insert(economy);
            }
            let title = e.attr("title").filter(|_| base.is_some() && goods.names.len() < MAX_NAMES && !goods.names.contains_key(&product));
            let title = title.and_then(|t| match t.trim().strip_prefix("$l10n_") {
                Some(key) => self.translate(key, base),
                None => Some(clean(t)),
            });
            if let Some(title) = title.filter(|t| !t.is_empty()) {
                goods.names.insert(product, title);
            }
        }
    }

    /// Les règles des animaux de la carte : `map_id` est « MapEU » pour une carte du jeu, « NomDuMod.Carte » sinon.
    pub fn animal_rules(&mut self, map_id: &str) -> Arc<AnimalRules> {
        if let Some((_, rules)) = self.rules.as_ref().filter(|(id, _)| id == map_id) {
            return rules.clone();
        }
        let mut rules = AnimalRules::default();
        match self.map_animals(map_id) {
            Err(why) => (rules.animals, rules.food) = (Some(why), Some(why)),
            Ok((animals, base, folder)) => {
                let tree = |c: &mut Catalog, el: Option<&El>, root: &str| {
                    let file = el.and_then(|a| a.attr("filename")).ok_or(Missing::Locked)?; // sans déclaration : les règles du jeu
                    if file.trim().get(..7).is_some_and(|p| p.eq_ignore_ascii_case("$dataS/")) {
                        return Err(Missing::Locked);
                    }
                    c.tree(file, base.as_deref(), Some(&folder), root).map(|(el, ..)| el)
                };
                match tree(self, Some(&animals), "animals") {
                    Ok(el) => rules.read_animals(&el),
                    Err(why) => rules.animals = Some(why),
                }
                match tree(self, animals.at(&["food"]), "animalFood") {
                    Ok(el) => rules.read_food(&el, &mut |title| self.text(title, "", base.as_deref())),
                    Err(why) => rules.food = Some(why),
                }
            }
        }
        let rules = Arc::new(rules);
        self.rules = Some((map_id.to_string(), rules.clone()));
        rules
    }

    /// L'élément `<animals>` du fichier de la carte (vide s'il n'y en a pas), le mod d'où elle vient et le dossier de ce fichier.
    fn map_animals(&mut self, map_id: &str) -> Result<(El, Option<String>, Vec<String>), Missing> {
        let (map, base, folder) = self.map_file(map_id)?;
        Ok((map.at(&["animals"]).cloned().unwrap_or_default(), base, folder))
    }

    /// Les champs, les parcelles et les cultures de la carte.
    pub fn ground(&mut self, map_id: &str) -> Arc<Ground> {
        if let Some((_, ground)) = self.ground.as_ref().filter(|(id, _)| id == map_id) {
            return ground.clone();
        }
        let ground = Arc::new(Ground::read(self, map_id));
        self.ground = Some((map_id.to_string(), ground.clone()));
        ground
    }

    /// Lit en flux un fichier désigné par une fiche.
    pub fn stream(&mut self, file: &str, base: Option<&str>, read: &mut dyn FnMut(&mut dyn BufRead)) -> Result<(), Missing> {
        match locate(file, base).ok_or(Missing::Unreadable)? {
            Loc::Dlc => Err(Missing::Dlc),
            Loc::Game(parts) => {
                let root = self.places.game.as_ref().ok_or(Missing::NoGame)?;
                let file = walk(root, &parts).and_then(|p| std::fs::File::open(p).ok()).ok_or(Missing::Unreadable)?;
                read(&mut BufReader::new(file));
                Ok(())
            }
            Loc::Mod(name, _) if name.to_lowercase().starts_with("pdlc_") => Err(Missing::Dlc),
            Loc::Mod(name, parts) => {
                self.uses(&name);
                if !self.has_mod(&name) {
                    return Err(Missing::NoMod);
                }
                self.open(&name).and_then(|m| m.store.stream(&parts, read)).ok_or(Missing::Unreadable)
            }
        }
    }

    /// Un fichier entier, refusé au-delà de `max` octets.
    pub fn bytes(&mut self, file: &str, base: Option<&str>, max: u64) -> Result<Vec<u8>, Missing> {
        let mut out = Vec::new();
        let mut whole = false;
        self.stream(file, base, &mut |source| whole = source.take(max + 1).read_to_end(&mut out).is_ok())?;
        if whole && out.len() as u64 <= max { Ok(out) } else { Err(Missing::Unreadable) }
    }

    /// Où est ce fichier sur le disque, comme le mod l'écrit : « …/Mod.zip/dossier/fichier » dans un zip.
    pub fn on_disk(&mut self, file: &str, base: Option<&str>) -> Option<String> {
        let (root, parts) = match locate(file, base)? {
            Loc::Dlc => return None,
            Loc::Game(parts) => (self.places.game.clone()?, parts),
            Loc::Mod(name, parts) => {
                let key = name.to_lowercase();
                let found = self.order.iter().filter_map(|i| self.places.folders.get(*i)).find_map(|f| f.get(&key))?;
                (found.path.clone(), parts)
            }
        };
        Some(format!("{}/{}", root.display(), parts.join("/")))
    }

    /// Le fichier de la carte, le mod d'où elle vient et le dossier de ce fichier.
    pub fn map_file(&mut self, map_id: &str) -> Result<(El, Option<String>, Vec<String>), Missing> {
        let (file, base) = match map_id.split_once('.') {
            None => (format!("data/maps/{map_id}/{map_id}.xml"), None),
            Some((name, id)) => {
                let (desc, ..) = self.tree("modDesc.xml", Some(name), None, "modDesc")?;
                let map = desc.at(&["maps"]).and_then(|m| m.all("map").find(|m| m.attr("id") == Some(id))).ok_or(Missing::Unreadable)?;
                (map.attr("configFilename").ok_or(Missing::Unreadable)?.to_string(), Some(name))
            }
        };
        self.tree(&file, base, None, "map")
    }

    fn open(&mut self, name: &str) -> Option<&mut OpenMod> {
        let key = name.to_lowercase();
        let Catalog { open, places, order, .. } = self;
        let opened = open.entry(key.clone()).or_insert_with(|| {
            let file = order.iter().filter_map(|i| places.folders.get(*i)).find_map(|f| f.get(&key))?;
            Some(OpenMod { store: Store::open(file)?, words: None })
        });
        opened.as_mut()
    }

    fn has_mod(&self, name: &str) -> bool {
        self.places.folders.iter().any(|f| f.contains_key(&name.to_lowercase()))
    }

    fn read(&mut self, loc: &Loc) -> Result<String, Missing> {
        match loc {
            Loc::Dlc => Err(Missing::Dlc),
            Loc::Game(parts) => {
                let root = self.places.game.as_ref().ok_or(Missing::NoGame)?;
                let file = walk(root, parts).and_then(|p| std::fs::File::open(p).ok()).ok_or(Missing::Unreadable)?;
                read_bounded(file, "").map_err(|_| Missing::Unreadable)
            }
            Loc::Mod(name, _) if name.to_lowercase().starts_with("pdlc_") => Err(Missing::Dlc),
            Loc::Mod(name, _) if !self.has_mod(name) => Err(Missing::NoMod),
            Loc::Mod(name, parts) => self.open(name).and_then(|m| m.store.read(parts)).ok_or(Missing::Unreadable),
        }
    }

    /// L'arbre d'un fichier dont la racine s'appelle `kind` (vide : n'importe laquelle), le mod d'où il vient et son dossier. `folder` : dossier du fichier qui le cite.
    pub fn tree(&mut self, file: &str, base: Option<&str>, folder: Option<&[String]>, kind: &str) -> Result<(El, Option<String>, Vec<String>), Missing> {
        let mut loc = locate(file, base).ok_or(Missing::Unreadable)?;
        if let Loc::Mod(name, _) = &loc {
            self.uses(name);
        }
        let mut text = self.read(&loc);
        if let (Err(Missing::Unreadable), Loc::Mod(name, below), Some(folder)) = (&text, &loc, folder) {
            // un chemin sans préfixe part de la racine du mod ; à défaut, du dossier de la fiche
            let near = Loc::Mod(name.clone(), folder.iter().chain(below).cloned().collect());
            let found = self.read(&near);
            if found.is_ok() {
                (text, loc) = (found, near);
            }
        }
        let text = text?;
        let doc = document(&text).ok_or(Missing::Unreadable)?;
        let root = El::copy(doc.root_element(), 0).filter(|r| kind.is_empty() || r.name == kind).ok_or(Missing::Unreadable)?;
        let (name, mut parts) = match loc {
            Loc::Mod(name, parts) => (Some(name), parts),
            Loc::Game(parts) => (None, parts),
            Loc::Dlc => return Err(Missing::Dlc),
        };
        parts.pop();
        Ok((root, name, parts))
    }

    /// L'arbre d'une fiche, parents appliqués, et le mod d'où elle vient.
    fn load(&mut self, file: &str, base: Option<&str>, folder: Option<&[String]>, depth: usize, kind: &str) -> Result<(El, Option<String>), Missing> {
        let (root, name, folder) = self.tree(file, base, folder, kind)?;
        let Some(parent) = root.at(&["parentFile"]) else { return Ok((root, name)) };
        if depth >= MAX_PARENTS {
            return Err(Missing::Unreadable);
        }
        let from = parent.attr("xmlFilename").ok_or(Missing::Unreadable)?;
        let changes = parent.at(&["attributes"]).map(|a| a.children.as_slice()).unwrap_or(&[]);
        if changes.len() > MAX_CHANGES {
            return Err(Missing::Unreadable);
        }
        let (mut merged, _) = self.load(from, name.as_deref(), Some(&folder), depth + 1, kind)?;
        let mut budget = MAX_CREATED;
        for change in changes {
            match (change.name.as_str(), change.attr("path"), change.attr("value")) {
                ("set", Some(path), Some(value)) => merged.set(path, value, &mut budget),
                ("remove", Some(path), _) => merged.remove(path),
                ("clearList", Some(path), _) => merged.clear_list(path, change.attr("keepIndex").and_then(|k| k.parse().ok())),
                _ => {}
            }
        }
        Ok((merged, name))
    }

    /// Le texte d'une clé `$l10n_…` : du mod, sinon du jeu ; ses propres textes sont dans une archive illisible, d'où `game_text`.
    fn translate(&mut self, key: &str, name: Option<&str>) -> Option<String> {
        let lang = self.lang;
        let own = name.and_then(|n| self.open(n)).and_then(|m| {
            let OpenMod { store, words } = m;
            words.get_or_insert_with(|| read_words(store, lang)).texts.get(key).cloned()
        });
        own.or_else(|| game_text(lang, key).map(str::to_string))
    }

    /// Un texte de fiche, où `%s` est remplacé par les paramètres (« a|$l10n_b »).
    fn text(&mut self, raw: &str, params: &str, name: Option<&str>) -> String {
        let mut one = |raw: &str| match raw.trim().strip_prefix("$l10n_") {
            Some(key) => self.translate(key, name).unwrap_or_else(|| readable(key)),
            None => raw.trim().to_string(),
        };
        let mut out = one(raw);
        for p in params.split('|').filter(|p| !p.is_empty()).take(8) {
            out = out.replacen("%s", &one(p), 1);
        }
        clean(&out)
    }

    fn brand(&mut self, code: &str, name: Option<&str>) -> String {
        let code = clean(code).to_uppercase();
        if code.is_empty() || code == "NONE" {
            return String::new();
        }
        let lang = self.lang;
        let own = name.and_then(|n| self.open(n)).and_then(|m| {
            let OpenMod { store, words } = m;
            words.get_or_insert_with(|| read_words(store, lang)).brands.get(&code).cloned()
        });
        // un mod recopie parfois le code en guise de titre
        own.filter(|title| *title != code || known_brand(&code).is_none()).unwrap_or_else(|| brand_title(&code))
    }

    /// Nom de magasin : <name>Texte</name>, ou un élément par langue.
    fn title(&mut self, store: Option<&El>, name: Option<&str>) -> String {
        let Some(title) = store.and_then(|s| s.at(&["name"])) else { return String::new() };
        let by_lang = languages(self.lang).iter().find_map(|l| title.at(&[l])).or(title.children.first());
        let raw = if title.text.is_empty() { by_lang.map(|e| e.text.as_str()).unwrap_or("") } else { title.text.as_str() };
        self.text(raw, title.attr("params").unwrap_or(""), name)
    }

    fn extract(&mut self, root: &El, name: Option<&str>) -> Sheet {
        let store = root.at(&["storeData"]);
        let value = |key: &str| store.and_then(|s| s.at(&[key])).map(|e| e.text.as_str()).unwrap_or("");
        let mut found: Vec<(&str, &El)> = Vec::new();
        root.each(&mut |el| found.extend(el.name.strip_suffix("Configuration").filter(|n| !n.is_empty()).map(|n| (n, el))));
        let mut items: HashMap<String, Vec<Item>> = HashMap::new();
        for (config, el) in &found {
            let params = el.attr("params").unwrap_or("");
            // le nom d'une variante sert au véhicule : une clé que rien ne traduit ne vaut pas un nom
            let own = el.attr("name").filter(|n| !n.starts_with('$')).map(|n| self.text(n, params, name)).unwrap_or_default();
            let item = Item {
                save_id: el.attr("saveId").map(str::to_string),
                name: own,
                vehicle_name: el.attr("vehicleName").map(|n| self.text(n, params, name)).unwrap_or_default(),
                vehicle_brand: el.attr("vehicleBrand").map(|b| self.brand(b, name)).unwrap_or_default(),
            };
            items.entry(config.to_string()).or_default().push(item);
        }
        let variants = |config: &str| found.iter().filter(|(c, _)| *c == config).map(|(_, el)| *el).collect::<Vec<_>>();
        let motors = variants("motor");
        let units = variants("fillUnit").iter().map(|u| u.at(&["fillUnits"]).into_iter().flat_map(|f| f.all("fillUnit")).map(|f| f.number("capacity")).collect()).collect();
        Sheet {
            name: self.title(store, name),
            brand: self.brand(value("brand"), name),
            // recopiée pour chaque véhicule qui a cette fiche
            category: clean(value("category").split_whitespace().next().unwrap_or("")).to_uppercase(),
            price: number(value("price")),
            lifetime: number(value("lifetime")).filter(|l| *l > 0.0).unwrap_or(600.0),
            has_power: store.is_some_and(|s| s.at(&["specs", "power"]).is_some()),
            motorized: root.at(&["motorized"]).is_some(),
            motors: motors.iter().map(|m| motor(m, motors[0])).collect(),
            items,
            units,
        }
    }
}

/// Régime, couple et puissance maximaux d'une variante ; ce qu'elle ne dit pas vient de la première.
fn motor(own: &El, first: &El) -> Motor {
    let value = |name: &str| [own, first].into_iter().flat_map(|e| e.all("motor")).find_map(|m| m.number(name));
    let max_rpm = value("maxRpm");
    let curve = [own, first].into_iter().map(|e| e.all("motor").flat_map(|m| m.all("torque")).collect::<Vec<_>>()).find(|c| !c.is_empty()).unwrap_or_default();
    let scale = value("torqueScale").unwrap_or(1.0);
    // 1 800 tr/min : la valeur du jeu quand la fiche n'en donne pas
    let top = max_rpm.unwrap_or(1800.0);
    let points: Option<Vec<(f64, f64)>> = curve.iter().map(|t| Some((t.number("rpm").or_else(|| Some(t.number("normRpm")? * top))?, t.number("torque")? * scale))).collect();
    let points = points.unwrap_or_default();
    let power = |rpm: f64, torque: f64| torque * rpm * std::f64::consts::PI / 30.0;
    // entre deux points de la courbe le couple est interpolé : la puissance peut y être plus haute qu'aux points
    let between = points.windows(2).flat_map(|w| (0..=20).map(|i| i as f64 / 20.0).map(|k| power(w[0].0 + (w[1].0 - w[0].0) * k, w[0].1 + (w[1].1 - w[0].1) * k)));
    let highest = |values: &mut dyn Iterator<Item = f64>| values.filter(|v| v.is_finite()).reduce(f64::max).filter(|v| *v > 0.0);
    Motor {
        max_rpm: (!curve.is_empty() || max_rpm.is_some()).then_some(top),
        power_kw: highest(&mut points.iter().map(|(r, t)| power(*r, *t)).chain(between)),
        torque_nm: highest(&mut points.iter().map(|(_, t)| t * 1000.0)),
    }
}

/// Une clé du jeu dont on n'a pas le texte, rendue lisible : « shopItem_frontloaderLogFork » -> « Frontloader log fork ».
pub fn readable(key: &str) -> String {
    let key = key.split_once('_').map_or(key, |(_, rest)| rest);
    let mut out = String::new();
    for c in key.chars() {
        if c == '_' || (c.is_uppercase() && !out.is_empty()) {
            out.push(' ');
        }
        if c != '_' {
            out.extend(if out.is_empty() { c.to_uppercase().collect::<Vec<_>>() } else { c.to_lowercase().collect() });
        }
    }
    out
}

/// Textes du jeu utilisés dans les noms de véhicules et de bâtiments, et groupes d'aliments (les produits sont dans `products.rs`). Les siens sont dans une archive illisible : ce sont nos traductions, et le jeu
/// peut dire autrement.
const GAME_TEXTS: &[(&str, &str)] = &[
    ("shopItem_frontloaderBaleFork", "vehicles.game.bale_fork"),
    ("shopItem_telehandlerBaleFork", "vehicles.game.bale_fork"),
    ("shopItem_skidSteerBaleFork", "vehicles.game.bale_fork"),
    ("shopItem_frontloaderRoundBaleFork", "vehicles.game.round_bale_fork"),
    ("shopItem_frontloaderBaleGrab", "vehicles.game.bale_grab"),
    ("shopItem_telehandlerBaleGrab", "vehicles.game.bale_grab"),
    ("shopItem_frontloaderLogFork", "vehicles.game.log_fork"),
    ("shopItem_telehandlerLogFork", "vehicles.game.log_fork"),
    ("shopItem_wheelLoaderLogFork", "vehicles.game.log_fork"),
    ("shopItem_skidSteerLogFork", "vehicles.game.log_fork"),
    ("shopItem_frontloaderManureFork", "vehicles.game.manure_fork"),
    ("shopItem_telehandlerManureFork", "vehicles.game.manure_fork"),
    ("shopItem_skidSteerManureFork", "vehicles.game.manure_fork"),
    ("shopItem_frontloaderManureGrabFork", "vehicles.game.manure_grab"),
    ("shopItem_frontloaderPalletFork", "vehicles.game.pallet_fork"),
    ("shopItem_telehandlerFork", "vehicles.game.pallet_fork"),
    ("shopItem_wheelLoaderFork", "vehicles.game.pallet_fork"),
    ("shopItem_wheelLoaderSilageFork", "vehicles.game.silage_fork"),
    ("shopItem_frontloaderSilageCutter", "vehicles.game.silage_cutter"),
    ("shopItem_frontloaderShovel", "vehicles.game.bucket"),
    ("shopItem_telehandlerShovel", "vehicles.game.bucket"),
    ("shopItem_wheelLoaderHighDumpBucket", "vehicles.game.high_dump_bucket"),
    ("shopItem_skidSteerHighDumpBucket", "vehicles.game.high_dump_bucket"),
    ("storeItem_wheelLoaderHighTipBucket", "vehicles.game.high_tip_bucket"),
    ("storeItem_wheelLoaderRockBucket", "vehicles.game.rock_bucket"),
    ("storeItem_wheelLoaderGeneralPurposeBucket", "vehicles.game.general_bucket"),
    ("storeItem_wheelLoaderUnloadingGrapple", "vehicles.game.unloading_grapple"),
    ("storeItem_bagLifter", "vehicles.game.bag_lifter"),
    ("shopItem_skidSteerStumpCutter", "vehicles.game.stump_cutter"),
    ("shopItem_comfortSupportWheel", "vehicles.game.support_wheel"),
    ("shopItem_flieglSemitrailer", "vehicles.game.semitrailer"),
    ("shopItem_timberTrailer", "vehicles.game.timber_trailer"),
    ("storeItem_headerTrailer", "vehicles.game.header_trailer"),
    ("storeItem_header", "vehicles.game.header"),
    ("storeItem_train", "vehicles.game.train"),
    ("shopItem_seriesX", "vehicles.game.series"),
    ("shopItem_seriesXUpper", "vehicles.game.series"),
    ("shopItem_seriesXAdd", "vehicles.game.series_add"),
    ("configuration_rigid", "vehicles.game.rigid"),
    ("configuration_foldable", "vehicles.game.foldable"),
    ("configuration_inputAttacherFrontLoader", "vehicles.game.front_loader"),
    ("configuration_inputAttacherTeleLoaders", "vehicles.game.telehandler"),
    ("configuration_inputAttacherWheelLoader", "vehicles.game.wheel_loader"),
    ("storeItem_animalBarnCowSmall", "animals.game.cow_small"),
    ("storeItem_animalBarnCowMedium", "animals.game.cow_medium"),
    ("storeItem_animalBarnCowBig", "animals.game.cow_big"),
    ("storeItem_animalBarnCowBigDairyFeed", "animals.game.cow_big"),
    ("storeItem_animalBarnCowBigVector", "animals.game.cow_big"),
    ("storeItem_animalBarnPigSmall", "animals.game.pig_small"),
    ("storeItem_animalBarnPigMedium", "animals.game.pig_medium"),
    ("storeItem_animalBarnPigBig", "animals.game.pig_big"),
    ("storeItem_animalBarnSheepSmall", "animals.game.sheep_small"),
    ("storeItem_animalBarnSheepMedium", "animals.game.sheep_medium"),
    ("storeItem_animalBarnSheepBig", "animals.game.sheep_big"),
    ("storeItem_animalBarnHorseSmall", "animals.game.horse_small"),
    ("storeItem_animalBarnHorseMedium", "animals.game.horse_medium"),
    ("storeItem_animalBarnHorseBig", "animals.game.horse_big"),
    ("storeItem_animalBarnChickenSmall", "animals.game.chicken_small"),
    ("storeItem_animalBarnChickenBig", "animals.game.chicken_big"),
    ("storeItem_bricksShedChicken", "animals.game.chicken_big"),
    ("storeItem_bricksShedPigs", "animals.game.pig_medium"),
    ("fillTypeGroup_forage", "animals.food.forage"),
    ("fillTypeGroup_silage", "animals.food.silage"),
    ("fillTypeGroup_hay", "animals.food.hay"),
    ("fillTypeGroup_grass", "animals.food.grass"),
    ("fillTypeGroup_base", "animals.food.base"),
    ("fillTypeGroup_bulk", "animals.food.base"),
    ("fillTypeGroup_grain", "animals.food.grain"),
    ("fillTypeGroup_protein", "animals.food.protein"),
    ("fillTypeGroup_earth", "animals.food.roots"),
    ("storeItem_bunkerSiloLarge", "works.bunker_large"),
    ("storeItem_planet_bunkerSiloLarge", "works.bunker_large"),
    ("storeItem_bunkerSiloMedium", "works.bunker_medium"),
    ("storeItem_bunkerSiloSmall", "works.bunker_small"),
    ("storeItem_dieselTank01", "works.diesel_small"),
    ("storeItem_dieselTank02", "works.diesel_medium"),
    ("storeItem_dieselTank03", "works.diesel_large"),
    ("storeItem_waterTank01", "works.water_tank"),
    ("storeItem_waterTank02", "works.water_tank"),
    ("storeItem_liquidManureTank", "works.slurry_tank"),
    ("storeItem_liquidManureTankExtensionLarge", "works.slurry_extension_large"),
    ("storeItem_liquidManureTankExtensionSmall", "works.slurry_extension_small"),
    ("manureHeap", "works.manure_heap"),
    ("shopItem_farmSilo", "works.silo"),
    ("shopItem_siloExtension", "works.silo_extension"),
    ("shopItem_hayLoft", "works.hayloft"),
    ("shopItem_limeStation", "works.lime_station"),
    ("storeItem_objectStorage", "works.warehouse"),
    ("storeItem_planET_bga99kw", "works.biogas_99"),
    ("storeItem_planET_bga250kw", "works.biogas_250"),
    ("storeItem_planET_bga500kw", "works.biogas_500"),
    ("storeItem_planET_bga1mw", "works.biogas_1000"),
    ("shopItem_greenHouseGlassLarge", "works.greenhouse_glass"),
    ("shopItem_greenHouseGlassMedium", "works.greenhouse_glass"),
    ("shopItem_greenHouseGlassSmall", "works.greenhouse_glass"),
    ("shopItem_greenHousesTarpLarge", "works.greenhouse_tarp"),
    ("shopItem_greenHousesTarpMedium", "works.greenhouse_tarp"),
    ("shopItem_greenHousesTarpSmall", "works.greenhouse_tarp"),
    ("shopItem_greenHouseMushroomsLarge", "works.greenhouse_mushrooms"),
    ("shopItem_greenHouseMushroomsMedium", "works.greenhouse_mushrooms"),
    ("shopItem_greenHouseMushroomsSmall", "works.greenhouse_mushrooms"),
    ("shopItem_greenHousesSaplings", "works.greenhouse_saplings"),
    ("shopItem_bakery", "works.bakery"),
    ("shopItem_bhp", "works.heating_plant"),
    ("shopItem_carpenter", "works.carpenter"),
    ("shopItem_cerealFactory", "works.cereal_factory"),
    ("shopItem_dairy", "works.dairy"),
    ("shopItem_grainMill", "works.grain_mill"),
    ("station_us_grainMill", "works.grain_mill"),
    ("shopItem_grapeProcessing", "works.grape_processing"),
    ("shopItem_oilMill", "works.oil_mill"),
    ("storeItem_paperFactory", "works.paper_factory"),
    ("shopItem_sawmill", "works.sawmill"),
    ("shopItem_spinnery", "works.spinnery"),
    ("shopItem_debrisCrusher", "works.debris_crusher"),
    ("shopItem_sugarMill", "works.sugar_mill"),
    ("shopItem_tailorShop", "works.tailor"),
    ("shopItem_preservedFoodFactory", "works.cannery"),
    ("shopItem_cannedPackagedFactory", "works.cannery"),
    ("shopItem_cementFactory", "works.cement_factory"),
    ("shopItem_soupFactory", "works.soup_factory"),
    ("shopItem_potatoProcessingPlant", "works.potato_plant"),
    ("shopItem_pianoFactory", "works.piano_factory"),
    ("shopItem_ropeMaker", "works.rope_maker"),
    ("storeItem_cooper", "works.cooper"),
];

fn game_text(lang: Lang, key: &str) -> Option<&'static str> {
    GAME_TEXTS.iter().find(|(k, _)| *k == key).map(|(_, text)| tr(lang, text)).or_else(|| crate::products::game_text(lang, key))
}

/// Marques dont le titre n'est pas simplement le code avec une majuscule. La liste du jeu est dans la même archive illisible.
const BRANDS: &[(&str, &str)] = &[
    ("ABI", "ABI"),
    ("AGCO", "AGCO"),
    ("AGIBATCO", "AGI Batco"),
    ("AGISTORM", "AGI Storm"),
    ("AGIWESTFIELD", "AGI Westfield"),
    ("AGROMASZ", "Agro-Masz"),
    ("AMAZONE", "AMAZONE"),
    ("AMITYTECH", "Amity Technology"),
    ("ANDERSONGROUP", "Anderson Group"),
    ("ANTONIOCARRARO", "Antonio Carraro"),
    ("BRESSELUNDLADE", "Bressel und Lade"),
    ("CASEIH", "Case IH"),
    ("CLAAS", "CLAAS"),
    ("CONVEYALL", "Convey-All"),
    ("DEUTZFAHR", "Deutz-Fahr"),
    ("EINBOECK", "Einböck"),
    ("ELMERSMFG", "Elmer's MFG"),
    ("ERO", "ERO"),
    ("GOEWEIL", "Göweil"),
    ("GREATPLAINS", "Great Plains"),
    ("GREGOIRE", "Grégoire"),
    ("HORSCH", "HORSCH"),
    ("INTERNATIONAL", "INTERNATIONAL"),
    ("JCB", "JCB"),
    ("JENZ", "JENZ"),
    ("JMMANUFACTURING", "J&M Manufacturing"),
    ("JOHNDEERE", "John Deere"),
    ("JOSKIN", "JOSKIN"),
    ("KAERCHER", "Kärcher"),
    ("KEMPER", "KEMPER"),
    ("KOCKERLING", "Köckerling"),
    ("KROEGER", "Kröger"),
    ("KRONE", "KRONE"),
    ("KRONETRAILER", "KRONE"),
    ("KUHN", "KUHN"),
    ("LEMKEN", "LEMKEN"),
    ("LODEKING", "Lode King"),
    ("MACDON", "MacDon"),
    ("MAN", "MAN"),
    ("MASSEYFERGUSON", "Massey Ferguson"),
    ("MCCORMACK", "McCormack"),
    ("MCCORMICK", "McCormick"),
    ("MCCULLOCH", "McCulloch"),
    ("MERCEDESBENZ", "Mercedes-Benz"),
    ("NEWHOLLAND", "New Holland"),
    ("OXBO", "OXBO"),
    ("PITTSTRAILERS", "Pitts Trailers"),
    ("POETTINGER", "PÖTTINGER"),
    ("RANIPLAST", "Rani Plast"),
    ("ROPA", "ROPA"),
    ("SAME", "SAME"),
    ("SAMSONAGRO", "Samson Agro"),
    ("SCHAEFFER", "Schäffer"),
    ("SCHWARZMUELLER", "Schwarzmüller"),
    ("SEPPKNUSEL", "Sepp Knüsel"),
    ("SIP", "SIP"),
    ("SKODA", "Škoda"),
    ("STEMA", "STEMA"),
    ("STIHL", "STIHL"),
    ("SUMMERSMFG", "Summers Mfg"),
    ("THUNDERCREEK", "Thunder Creek"),
    ("TMCCANCELA", "TMC Cancela"),
    ("TT", "TT"),
    ("UNIA", "UNIA"),
    ("VAEDERSTAD", "Väderstad"),
];

fn known_brand(code: &str) -> Option<&'static str> {
    BRANDS.iter().find(|(c, _)| *c == code).map(|(_, title)| *title)
}

fn brand_title(code: &str) -> String {
    if let Some(title) = known_brand(code) {
        return title.to_string();
    }
    let word = |w: &str| {
        let mut c = w.chars();
        c.next().map(|first| first.to_string() + &c.as_str().to_lowercase()).unwrap_or_default()
    };
    code.split('_').map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[path = "catalog_test.rs"]
pub mod tests;
