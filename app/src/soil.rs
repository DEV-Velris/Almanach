//! Sections `fields`, `otherfields`, `fieldshapes`, `farmlands`, `plantations` et `catalog` (cultures) d'après une sauvegarde, sous la forme
//! de l'export du mod.
//!
//! Trois sources : `fields.xml` (l'état de chaque champ en un seul point), les couches du terrain (`.gdm`, `.grle`), lues aux mêmes points que
//! le mod, et la carte installée sur ce PC (contours, parcelles, ordre des cultures). Les couches l'emportent ; sans elles ou sans la carte,
//! il reste la valeur de `fields.xml`. Une valeur que rien ne donne est absente, et un champ dont l'état manque n'est pas montré.
//! En plus de l'export : `unsure` (la fiche de la culture manque : prêt, récolté ou en pousse, on ne sait pas).
//!
//! Écarts connus avec le mod : le centre d'un champ, calculé par le moteur, est retrouvé à moins d'un mètre en général, 20 m au pire ; les
//! mauvaises herbes sont lues par le jeu selon une règle inconnue, approchée ici par l'état le plus fréquent autour du point.
use crate::catalog::{Catalog, El, Missing};
use crate::herd::round;
use crate::layers::{cell, most,scan_i3d, Gdm, Grle, Scene, MAX_FIELDS};
use crate::products;
use crate::save::{attr, child, children, document, put, Cut, Cuts};
use crate::settings::Lang;
use roxmltree::Document;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

const FRUITS: &str = "densityMap_fruits.gdm";
const GROUND: &str = "densityMap_ground.gdm";
const WEEDS: &str = "densityMap_weed.gdm";
const STONES: &str = "densityMap_stones.gdm";
const SPRAY: &str = "infoLayer_sprayLevel.grle";
const LIME: &str = "infoLayer_limeLevel.grle";
const PLOW: &str = "infoLayer_plowLevel.grle";
const MULCH: &str = "infoLayer_stubbleShredLevel.grle";
const ROLLER: &str = "infoLayer_rollerLevel.grle";
const PF_XML: &str = "precisionFarming.xml";
const PF_COVER: &str = "precisionFarming_coverMap.grle";
const PF_NITROGEN: &str = "precisionFarming_nitrogenMap.grle";
const PF_PH: &str = "precisionFarming_phMap.grle";
const PF_SOIL: &str = "precisionFarming_soilMap.grle";
const PF_YIELD: &str = "precisionFarming_yieldMap.grle";
const PF_SEED: &str = "precisionFarming_seedRateMap.grle";

/// Les couches du terrain, à part des XML : elles sont grosses et facultatives. Les petites d'abord.
pub const LAYERS: [&str; 16] = [PF_XML, PF_COVER, PF_NITROGEN, PF_PH, PF_SOIL, PF_YIELD, PF_SEED, WEEDS, PLOW, ROLLER, MULCH, LIME, SPRAY, STONES, GROUND, FRUITS];
/// Taille maximale d'une couche (11 Mo pour les cultures d'un terrain de 2 km) et de toutes ensemble.
pub const MAX_LAYER: u64 = 64 * 1024 * 1024;
pub const MAX_LAYERS: u64 = 128 * 1024 * 1024;

/// Taille maximale de la couche des parcelles d'une carte (140 Ko en vrai).
const MAX_LANDS: u64 = 16 * 1024 * 1024;

pub type Layers =HashMap<&'static str, Arc<Vec<u8>>>;

/// Terrain accepté, en mètres.
const MIN_TERRAIN: f64 = 256.0;
const MAX_TERRAIN: f64 = 16_384.0;
/// Points lus par champ, comme le mod : 20 pour les tiens, 9 pour les autres.
const POINTS: usize = 20;
const OTHER_POINTS: usize = 9;
/// Points d'un champ regardés pour savoir quelle part est analysée.
const COVER_POINTS: f64 = 10_000.0;
/// Croisements entre les lignes de ces points et les contours, pour toute une carte (moins de 100 000 en vrai). Un contour qui dépasse ce
/// qu'il en reste est écarté, et compté parmi ceux qui ne se lisent pas.
const MAX_CROSSINGS: usize = 2_000_000;
/// Mauvaises herbes : rayon, en points de la couche (0,5 m), où leur état est cherché, et premier état visible (1 et 2 : pas encore
/// levées). La meilleure des règles essayées : même répartition que le jeu sur 107 champs sur 136, contre 96 en lisant le seul point.
const WEED_RADIUS: usize = 6;
const WEED_VISIBLE: u32 = 3;
/// Pierres : 1 = jamais de pierres ici, 5 et 6 = ramassées.
const STONES_LEFT: std::ops::RangeInclusive<u32> = 2..=4;
/// Grille des plantations du mod, en mètres, points essayés dans une case, et cases exportées.
const STEP: f64 = 16.0;
const OFFSETS: [[f64; 2]; 5] = [[0.0, 0.0], [-4.0, -4.0], [4.0, 4.0], [-4.0, 4.0], [4.0, -4.0]];
/// Rangées de la grille lues ensemble : un grand terrain a un million de cases.
const BAND: usize = 64;
const MAX_CELLS: usize = 12_000;
const MAX_CROPS: usize = 1000;

/// Les cultures du jeu, dans son ordre (`data/maps/maps_fruitTypes.xml`), quand il n'est pas sur ce PC.
const GAME_CROPS: [&str; 25] = [
    "wheat", "barley", "canola", "oat", "maize", "sunflower", "soybean", "potato", "rice", "riceLongGrain", "sugarbeet", "sugarcane", "cotton", "sorghum", "grape", "olive", "poplar", "beetRoot", "carrot",
    "parsnip", "greenBean", "pea", "spinach", "grass", "oilseedRadish",
];

// --- carte --------------------------------------------------------------------------------------------------------------------

/// Les stades d'une culture, d'après sa fiche.
#[derive(Clone, Debug, Default, PartialEq)]
struct Stages {
    /// bits du stade ; les suivants disent autre chose (la fane des pois)
    mask: u32,
    ready: BTreeSet<u32>,
    withered: BTreeSet<u32>,
    cut: BTreeSet<u32>,
    liters: Option<f64>,
    plants_weed: bool,
    color: Option<Vec<f64>>,
}

impl Stages {
    fn read(sheet: &El) -> Option<Stages> {
        let (fruit, layer) = (sheet.at(&["fruitType"])?, sheet.at(&["foliageLayer"])?);
        let bits = layer.number("numDensityMapChannels").filter(|n| (1.0..=16.0).contains(n))? as u32;
        let having = |flag: &str| (1..).zip(layer.all("foliageState")).filter(|(_, s)| s.attr(flag) == Some("true")).map(|(i, _)| i).collect();
        let color = fruit.at(&["mapColors"]).and_then(|c| c.attr("default")).map(|c| c.split_ascii_whitespace().filter_map(|n| n.parse::<f64>().ok()).take(3).map(|v| round(v, 4)).collect::<Vec<_>>());
        Some(Stages {
            mask: (1 << bits) - 1,
            ready: having("isHarvestReady"),
            withered: having("isWithered"),
            // une culture en a parfois deux (épis coupés, chaumes) : le jeu retient le dernier
            cut: having("isCut"),
            liters: fruit.at(&["harvest"]).and_then(|h| h.number("litersPerSqm")),
            plants_weed: fruit.at(&["seeding"]).and_then(|s| s.attr("plantsWeed")) != Some("false"),
            color: color.filter(|c| c.len() == 3 && c.iter().all(|v| (0.0..=1.0).contains(v))),
        })
    }
}

#[derive(Clone, Debug)]
struct Crop {
    name: String,
    title: String,
    stages: Option<Stages>,
}

/// Où une valeur est rangée dans une couche, et ses noms.
#[derive(Clone, Debug, Default)]
struct Channel {
    first: u32,
    mask: u32,
    names: BTreeMap<u32, String>,
}

impl Channel {
    /// `<groundTypes firstChannel numChannels><stubbleTillage value="1"/>…` : les noms du moteur sont en majuscules (STUBBLE_TILLAGE).
    fn read(el: &El) -> Option<Channel> {
        let bits = |name: &str| el.number(name).filter(|v| (0.0..=16.0).contains(v)).map(|v| v as u32);
        let names = el.children().filter_map(|(name, e)| Some((e.number("value").filter(|v| (0.0..=65_535.0).contains(v))? as u32, screaming(name)))).take(MAX_CROPS).collect();
        Some(Channel { first: bits("firstChannel")?, mask: (1 << bits("numChannels")?) - 1, names })
    }

    fn of(&self, raw: u32) -> u32 {
        (raw >> self.first) & self.mask
    }

    fn name(&self, raw: u32) -> Option<&str> {
        match self.of(raw) {
            0 => Some("NONE"),
            v => self.names.get(&v).map(String::as_str),
        }
    }
}

fn screaming(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

struct Outline {
    farmland: i64,
    poly: Vec<[f64; 2]>,
    hectares: f64,
    centre: [f64; 2],
    cover: Cover,
}

#[derive(Clone, Copy, Debug, Default)]
struct Land {
    hectares: f64,
    price: Option<f64>,
    /// absente de la liste des terres du jeu
    hidden: bool,
}

/// Une case de 16 m d'une parcelle sans champ. Quelques octets : un terrain peut en avoir un million, dont on ne garde pas les points.
#[derive(Clone, Copy)]
struct Tile {
    farmland: u8,
    /// un bit par point de `OFFSETS` qui est dans la parcelle
    inside: u8,
    x: u16,
    z: u16,
}

impl Tile {
    fn centre(&self, terrain: f64) -> [f64; 2] {
        [self.x, self.z].map(|k| -terrain / 2.0 + (k as f64 + 0.5) * STEP)
    }

    fn around(&self, terrain: f64) -> [[f64; 2]; OFFSETS.len()] {
        let c = self.centre(terrain);
        OFFSETS.map(|o| [c[0] + o[0], c[1] + o[1]])
    }

    fn points(&self, terrain: f64) -> impl Iterator<Item = [f64; 2]> {
        let inside = self.inside;
        self.around(terrain).into_iter().enumerate().filter(move |(k, _)| inside >> k & 1 == 1).map(|(_, p)| p)
    }
}

/// Ce que la carte installée sur ce PC dit de ses terres. Ne dépend pas de la sauvegarde.
#[derive(Default)]
pub struct Ground {
    /// pourquoi les contours et les parcelles manquent
    pub missing: Option<Missing>,
    /// langue des noms de cultures
    lang: Option<Lang>,
    terrain: f64,
    /// image de la carte sur le disque
    image: Option<String>,
    price_per_ha: Option<f64>,
    fields: Vec<Outline>,
    /// contours de la carte qu'Almanach n'a pas pu lire
    skipped: usize,
    lands: BTreeMap<i64, Land>,
    tiles: Vec<Tile>,
    /// dans l'ordre du jeu ; le rang (à partir de 1) sert d'identifiant aux plantations
    crops: Vec<Crop>,
    /// type 1, 2… de la couche des cultures -> rang dans `crops`
    types: Vec<Option<usize>>,
    type_bits: u32,
    ground: Option<Channel>,
    spray: Option<Channel>,
    water: Option<Channel>,
}

/// Un fichier que `.i3d` désigne depuis son dossier.
fn beside(file: &str, base: Option<&str>, folder: &[String]) -> String {
    match base {
        _ if file.starts_with('$') => file.to_string(),
        Some(name) => format!("$moddir${name}/{}/{file}", folder.join("/")),
        None => format!("{}/{file}", folder.join("/")),
    }
}

fn area(poly: &[[f64; 2]]) -> f64 {
    poly.iter().zip(poly.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>().abs() / 2.0
}

fn centroid(poly: &[[f64; 2]]) -> [f64; 2] {
    let (mut sum, mut out) = (0.0, [0.0; 2]);
    let origin = poly[0]; // calcul près de zéro : les coordonnées sont grandes devant la surface
    for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let (a, b) = ([a[0] - origin[0], a[1] - origin[1]], [b[0] - origin[0], b[1] - origin[1]]);
        let cross = a[0] * b[1] - b[0] * a[1];
        sum += cross;
        out = [out[0] + (a[0] + b[0]) * cross, out[1] + (a[1] + b[1]) * cross];
    }
    [origin[0] + out[0] / (3.0 * sum), origin[1] + out[1] / (3.0 * sum)]
}

/// Distance au bord le plus proche, négative hors du contour.
fn depth(poly: &[[f64; 2]], p: [f64; 2]) -> f64 {
    let to_side = |(a, b): (&[f64; 2], &[f64; 2])| {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / (dx * dx + dz * dz).max(1e-9)).clamp(0.0, 1.0);
        (a[0] + t * dx - p[0]).powi(2) + (a[1] + t * dz - p[1]).powi(2)
    };
    let near = poly.iter().zip(poly.iter().cycle().skip(1)).map(to_side).fold(f64::MAX, f64::min).sqrt();
    if inside(poly, p) { near } else { -near }
}

/// Le centre d'un champ selon le jeu : le point le plus loin du bord (constaté sur 136 champs). Des carrés de plus en plus petits,
/// en ne gardant que ceux qui peuvent encore contenir mieux ; `CENTRE_STEPS` borne le travail sur un contour piégé.
fn centre(poly: &[[f64; 2]]) -> [f64; 2] {
    const CENTRE_STEPS: usize = 400;
    let (lo, hi) = bounds(poly);
    let half = ((hi[0] - lo[0]).min(hi[1] - lo[1]) / 2.0).max((hi[0] - lo[0]).max(hi[1] - lo[1]) / 16.0);
    let mut cells: Vec<(f64, f64, [f64; 2])> = Vec::new();
    // (au mieux dans ce carré, demi-côté, centre)
    let cell = |half: f64, at: [f64; 2]| (depth(poly, at) + half * std::f64::consts::SQRT_2, half, at);
    let mut z = lo[1] + half;
    while z - half < hi[1] {
        let mut x = lo[0] + half;
        while x - half < hi[0] {
            cells.push(cell(half, [x, z]));
            x += 2.0 * half;
        }
        z += 2.0 * half;
    }
    let first = centroid(poly);
    let mut best = (depth(poly, first), first);
    for _ in 0..CENTRE_STEPS {
        let Some(k) = (0..cells.len()).max_by(|a, b| cells[*a].0.total_cmp(&cells[*b].0)) else { break };
        let (most, half, at) = cells.swap_remove(k);
        if most <= best.0 + 0.1 {
            break;
        }
        let here = most - half * std::f64::consts::SQRT_2;
        if here > best.0 {
            best = (here, at);
        }
        let h = half / 2.0;
        cells.extend([[-h, -h], [h, -h], [-h, h], [h, h]].map(|o| cell(h, [at[0] + o[0], at[1] + o[1]])));
    }
    best.1
}

fn bounds(poly: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    poly.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
}

/// L'abscisse où ce côté coupe la ligne `z`.
fn crossing(a: &[f64; 2], b: &[f64; 2], z: f64) -> Option<f64> {
    ((a[1] > z) != (b[1] > z)).then(|| (b[0] - a[0]) * (z - a[1]) / (b[1] - a[1]) + a[0])
}

fn inside(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let sides = poly.iter().zip(poly.iter().cycle().skip(1));
    sides.filter_map(|(a, b)| crossing(a, b, p[1])).filter(|x| p[0] < *x).count() % 2 == 1
}

/// Les points de lecture du mod : le centre, puis une grille de 5 × 5 sur le rectangle qui entoure le champ.
fn sample_points(poly: &[[f64; 2]], centre: [f64; 2]) -> Vec<[f64; 2]> {
    let (lo, hi) = bounds(poly);
    let at = |k: usize, i: usize| lo[k] + (hi[k] - lo[k]) * (i as f64 + 0.5) / 5.0;
    let grid = (0..25).map(|i| [at(0, i / 5), at(1, i % 5)]).filter(|p| inside(poly, *p));
    std::iter::once(centre).chain(grid).take(POINTS).collect()
}

/// Une grille régulière dans le champ, d'un pas d'au moins 2 m. Calculée une fois par carte, et gardée ligne par ligne.
#[derive(Default)]
struct Cover {
    step: f64,
    /// (z, de x, à x) : les morceaux de ligne qui sont dans le champ et portent au moins un point
    spans: Vec<[f64; 3]>,
}

impl Cover {
    /// `left` : croisements encore permis ; `None` si ce contour en demande plus.
    fn read(poly: &[[f64; 2]], left: &mut usize) -> Option<Cover> {
        let (lo, hi) = bounds(poly);
        let step = ((hi[0] - lo[0]) * (hi[1] - lo[1]) / COVER_POINTS).sqrt().max(2.0);
        let rows = ((hi[1] - lo[1]) / step) as usize + 1;
        // les lignes qu'un côté peut couper, une de trop au plus à chaque bout
        let crossed = |a: &[f64; 2], b: &[f64; 2]| {
            let row = |z: f64| ((z - lo[1]) / step) as usize;
            row(a[1].min(b[1])).saturating_sub(1)..(row(a[1].max(b[1])) + 1).min(rows)
        };
        let sides = || poly.iter().zip(poly.iter().cycle().skip(1));
        *left = left.checked_sub(sides().map(|(a, b)| crossed(a, b).len()).sum())?;
        let mut found: Vec<(usize, f64)> = Vec::new();
        for (a, b) in sides() {
            found.extend(crossed(a, b).filter_map(|row| Some((row, crossing(a, b, lo[1] + (row as f64 + 0.5) * step)?))));
        }
        found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // sur une ligne, l'intérieur est entre le premier croisement et le deuxième, etc.
        let pairs = found.chunk_by(|a, b| a.0 == b.0).flat_map(|row| row.chunks_exact(2));
        let spans = pairs.map(|p| [lo[1] + (p[0].0 as f64 + 0.5) * step, p[0].1, p[1].1]).filter(|s| s[1] + step / 2.0 < s[2]).collect();
        Some(Cover { step, spans })
    }

    fn points(&self, out: &mut Vec<[f64; 2]>) {
        for [z, from, to] in &self.spans {
            let mut x = from + self.step / 2.0;
            while x < *to {
                out.push([x, *z]);
                x += self.step;
            }
        }
    }
}

impl Ground {
    pub fn read(catalog: &mut Catalog, map_id: &str) -> Ground {
        let mut out = Ground { lang: Some(catalog.lang()), ..Default::default() };
        let map = catalog.map_file(map_id);
        // les cultures du jeu puis celles de la carte : leurs fiches se lisent même quand la carte est un DLC
        out.read_crops(catalog, map.as_ref().ok().map(|(el, base, folder)| (el, base.as_deref(), folder.as_slice())), map_id);
        let read = map.and_then(|(map, base, folder)| out.read_map(catalog, &map, base.as_deref(), &folder));
        if let Err(why) = read {
            out.missing = Some(why);
            (out.fields, out.lands, out.tiles) = Default::default();
        }
        out
    }

    fn read_crops(&mut self, catalog: &mut Catalog, map: Option<(&El, Option<&str>, &[String])>, map_id: &str) {
        let list = |el: &El| el.at(&["fruitTypes"]).map(|l| l.all("fruitType").filter_map(|f| f.attr("filename")).map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();
        // sans le jeu : les noms de ses cultures, sans leurs fiches ; un champ de blé ne doit pas passer pour vide
        let known = || GAME_CROPS.iter().map(|c| format!("$data/foliage/{c}/{c}.xml")).collect();
        let game = catalog.tree("data/maps/maps_fruitTypes.xml", None, None, "").map(|(el, ..)| list(&el)).ok().filter(|l| !l.is_empty()).unwrap_or_else(known);
        let mut own: Vec<(String, Option<String>, Vec<String>)> = Vec::new();
        if let Some((map, base, folder)) = map {
            let other = map.at(&["fruitTypes"]).and_then(|l| l.attr("filename")).and_then(|file| catalog.tree(file, base, Some(folder), "").ok());
            let (files, base, folder) = match &other {
                Some((el, base, folder)) => (list(el), base.as_deref(), folder.as_slice()),
                None => (list(map), base, folder),
            };
            own.extend(files.into_iter().map(|f| (f, base.map(str::to_string), folder.to_vec())));
        }
        let names = catalog.product_names(map_id, Vec::new());
        let lang = catalog.lang();
        for (file, base, folder) in game.into_iter().map(|f| (f, None, Vec::new())).chain(own).take(MAX_CROPS) {
            let sheet = catalog.tree(&file, base.as_deref(), Some(&folder), "foliageType").ok().map(|(el, ..)| el);
            let declared = sheet.as_ref().and_then(|s| s.at(&["fruitType"])).and_then(|f| f.attr("name"));
            // sans la fiche, le nom du fichier : « …/potato/potato.xml »
            let name = declared.unwrap_or_else(|| file.rsplit(['/', '\\']).next().unwrap_or("").trim_end_matches(".xml"));
            let name = crate::save::clean(name).to_uppercase();
            if name.is_empty() {
                continue;
            }
            let title = names.get(&name).cloned().unwrap_or_else(|| products::crop_name(lang, &name));
            let crop = Crop { name, title, stages: sheet.as_ref().and_then(Stages::read) };
            match self.crops.iter_mut().find(|c| c.name == crop.name) {
                // la carte remplace la culture du jeu
                Some(known) => *known = crop,
                None => self.crops.push(crop),
            }
        }
    }

    fn crop(&self, name: &str) -> Option<usize> {
        self.crops.iter().position(|c| c.name.eq_ignore_ascii_case(name))
    }

    fn read_map(&mut self, catalog: &mut Catalog, map: &El, base: Option<&str>, folder: &[String]) -> Result<(), Missing> {
        let size = |name: &str| map.number(name).filter(|v| (MIN_TERRAIN..=MAX_TERRAIN).contains(v) && (*v as u32).is_power_of_two());
        // un terrain qui n'est pas carré n'a jamais été vu : mieux vaut ne rien placer
        self.terrain = size("width").filter(|w| size("height") == Some(*w)).ok_or(Missing::Unreadable)?;
        self.image = map.attr("imageFilename").and_then(|file| catalog.on_disk(file, base));

        // ce que la carte ne dit pas de ses couches vient du jeu
        let sheet = |catalog: &mut Catalog, el: &str| map.at(&[el]).and_then(|e| e.attr("filename")).and_then(|f| catalog.tree(f, base, Some(folder), "").ok()).map(|(el, ..)| el);
        let own = sheet(catalog, "fieldGround");
        let game = catalog.tree("data/maps/maps_fieldGround.xml", None, None, "").ok().map(|(el, ..)| el);
        let channel = |name: &str| [&own, &game].into_iter().flatten().find_map(|el| Channel::read(el.at(&["densityMaps", name])?));
        (self.ground, self.spray, self.water) = (channel("groundTypes"), channel("sprayTypes"), channel("water"));

        let file = map.at(&["filename"]).map(|f| f.text().to_string()).filter(|f| !f.is_empty()).ok_or(Missing::Unreadable)?;
        let mut scene = Scene::default();
        catalog.stream(&file, base, &mut |source| scene = scan_i3d(source))?;
        if let Some(fruits) = scene.foliage("densityMap_fruits").filter(|f| f.type_bits > 0) {
            self.types = fruits.types.iter().map(|t| self.crop(t)).collect();
            self.type_bits = fruits.type_bits;
        }

        let folder = file.replace('\\', "/").trim_start_matches('$').rsplit_once('/').map(|(dir, _)| dir.split('/').map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();
        let config = sheet(catalog, "farmlands").ok_or(Missing::Unreadable)?;
        let config = config.at(&["farmlands"]).ok_or(Missing::Unreadable)?;
        // la carte peut désigner l'image d'origine : le jeu livre le `.grle`
        let grle = |file: &str| format!("{}.grle", file.rsplit_once('.').map_or(file, |(stem, _)| stem));
        // la couche est nommée directement (MapEU, MapAS), ou c'est une de celles du terrain (MapUS et la plupart des mods)
        let bytes = match config.attr("densityMapFilename") {
            Some(layer) => catalog.bytes(&grle(layer), base, MAX_LANDS)?,
            None => {
                let layer = scene.layer(config.attr("infoLayer").unwrap_or("farmlands")).ok_or(Missing::Unreadable)?;
                // un mod peut reprendre le terrain d'une carte du jeu
                catalog.bytes(&beside(&grle(layer), base.filter(|_| !file.starts_with('$')), &folder), None, MAX_LANDS)?
            }
        };
        self.read_lands(config, &Grle::open(&bytes).ok_or(Missing::Unreadable)?, scene).ok_or(Missing::Unreadable)
    }

    fn read_lands(&mut self, config: &El, layer: &Grle, scene: Scene) -> Option<()> {
        let mut pixels = [0usize; 256];
        layer.runs(|id, _, len| pixels[id as usize] += len)?;
        let per_pixel = self.terrain * self.terrain / (layer.width * layer.height) as f64 / 10_000.0;
        self.price_per_ha = config.number("pricePerHa").filter(|p| (0.0..1e9).contains(p));
        for land in config.all("farmland") {
            let Some(id) = land.number("id").filter(|id| (1.0..256.0).contains(id)).map(|id| id as i64) else { continue };
            let hectares = pixels[id as usize] as f64 * per_pixel;
            if hectares > 0.0 {
                let per_ha = land.number("pricePerHa").or(self.price_per_ha);
                let price = land.number("price").or_else(|| Some(hectares * per_ha? * land.number("priceScale").unwrap_or(1.0)));
                self.lands.insert(id, Land { hectares, price, hidden: land.attr("showOnFarmlandsScreen") == Some("false") });
            }
        }

        let edge = self.terrain / 2.0 + 1.0;
        let found = scene.fields.len() + scene.skipped;
        let polys: Vec<Vec<[f64; 2]>> = scene.fields.into_iter().filter(|p| area(p) > 1.0 && p.iter().flatten().all(|v| v.abs() <= edge)).collect();
        // la parcelle d'un champ : celle de la plupart de ses points
        let sampled: Vec<Vec<[f64; 2]>> = polys.iter().map(|p| sample_points(p, centroid(p))[1..].to_vec()).collect();
        let ids = layer.sample(&sampled.concat(), self.terrain)?;
        let mut ids = ids.into_iter();
        let mut by_land: BTreeMap<i64, Outline> = BTreeMap::new();
        for (poly, points) in polys.into_iter().zip(&sampled) {
            let land = most(count(ids.by_ref().take(points.len()))).map_or(0, |id| id as i64);
            let hectares = area(&poly) / 10_000.0;
            // le jeu n'a qu'un champ par parcelle
            if self.lands.contains_key(&land) && by_land.get(&land).is_none_or(|known| known.hectares < hectares) {
                by_land.insert(land, Outline { farmland: land, hectares, centre: centre(&poly), cover: Cover::default(), poly });
            }
        }
        let mut left = MAX_CROSSINGS;
        by_land.retain(|_, field| Cover::read(&field.poly, &mut left).map(|cover| field.cover = cover).is_some());
        self.skipped = found - by_land.len();
        self.fields = by_land.into_values().collect();

        // parcelles sans champ : les cases du mod
        let mut bare = [false; 256];
        self.lands.keys().for_each(|id| bare[*id as usize] = true);
        self.fields.iter().for_each(|f| bare[f.farmland as usize] = false);
        let side = (self.terrain / STEP) as u16;
        for from in (0..side).step_by(BAND) {
            let rows = from..side.min(from + BAND as u16);
            let cells: Vec<Tile> = rows.flat_map(|z| (0..side).map(move |x| Tile { farmland: 0, inside: 0, x, z })).collect();
            let around: Vec<[f64; 2]> = cells.iter().flat_map(|t| t.around(self.terrain)).collect();
            let ids = layer.sample(&around, self.terrain)?;
            for (cell, ids) in cells.into_iter().zip(ids.chunks_exact(OFFSETS.len())) {
                if bare[ids[0] as usize] {
                    let inside = (0..OFFSETS.len()).filter(|k| ids[*k] == ids[0]).fold(0, |bits, k| bits | 1 << k);
                    self.tiles.push(Tile { farmland: ids[0], inside, ..cell });
                }
            }
        }
        self.tiles.shrink_to_fit();
        Some(())
    }
}

fn count<K: Ord>(values: impl IntoIterator<Item = K>) -> BTreeMap<K, usize> {
    let mut out = BTreeMap::new();
    for v in values {
        *out.entry(v).or_insert(0) += 1;
    }
    out
}

// --- sauvegarde ---------------------------------------------------------------------------------------------------------------

pub struct Context<'a> {
    pub farm: i64,
    pub map_id: &'a str,
    /// (nom, titre, version) des mods déclarés
    pub mods: &'a [(String, String, String)],
    /// Precision Farming est actif
    pub precision: bool,
    /// les couches viennent d'un serveur et ne sont pas encore là
    pub pending: bool,
}

/// D'où vient l'état des champs, pour l'écran.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Detail {
    /// les couches, en plusieurs points par champ
    #[default]
    Full,
    /// un seul point par champ : les couches sont en cours de téléchargement
    Pending,
    /// … les couches manquent, sont illisibles, ou la carte ne l'est pas
    Single,
    /// … la carte de ce PC ne correspond pas à la sauvegarde
    Mismatch,
}

/// Ce qui n'a pas pu être lu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// `fields.xml` ou `farmland.xml` manque : aucun champ
    pub no_fields: bool,
    /// pourquoi il n'y a ni contours ni surfaces
    pub no_map: Option<Missing>,
    pub detail: Detail,
    /// contours de la carte pas lus
    pub skipped: usize,
    /// champs dont l'état ne se lit pas
    pub unread: usize,
    /// Precision Farming est actif, mais ses couches ne se lisent pas
    pub no_precision: bool,
}

#[derive(Default)]
pub struct Read {
    pub sections: Vec<(&'static str, Value)>,
    pub report: Report,
    /// surface des parcelles de la ferme
    pub hectares: Option<f64>,
    /// `farm.map` : taille et image de la carte
    pub map: Option<Value>,
}

/// L'état d'un champ d'après `fields.xml`.
struct Saved {
    crop: Option<String>,
    stage: Option<u32>,
    ground: Option<String>,
    spray: Option<String>,
    /// dans l'ordre de `LEVELS`, puis herbes, pierres et eau
    levels: [Option<f64>; 8],
}

/// (clé de l'export, attribut de `fields.xml`, couche)
const LEVELS: [(&str, &str, &str); 8] = [
    ("spray", "sprayLevel", SPRAY),
    ("lime", "limeLevel", LIME),
    ("plow", "plowLevel", PLOW),
    ("mulch", "stubbleShredLevel", MULCH),
    ("roller", "rollerLevel", ROLLER),
    ("weed", "weedState", WEEDS),
    ("stone", "stoneLevel", STONES),
    ("water", "waterLevel", GROUND),
];
const WEED: usize = 5;

fn saved_fields(doc: &Document, cut: &mut Cuts) -> BTreeMap<i64, Saved> {
    let mut out = BTreeMap::new();
    for f in children(doc.root_element(), "field") {
        let Some(id) = attr(f, "id").filter(|id| (1.0..1e6).contains(id)).map(|id| id as i64) else { continue };
        if out.len() >= MAX_FIELDS {
            cut.insert(Cut::Fields);
            break;
        }
        let name = |key: &str| f.attribute(key).map(|t| crate::save::clean(t).to_uppercase()).filter(|t| !t.is_empty());
        let level = |key: &str| attr(f, key).filter(|v| (0.0..=15.0).contains(v));
        out.entry(id).or_insert(Saved { crop: name("fruitType"), stage: level("growthState").map(|v| v as u32), ground: name("groundType"), spray: name("sprayType"), levels: LEVELS.map(|(_, key, _)| level(key)) });
    }
    out
}

/// Les couches lues à tous les points de lecture ; `None` : absente ou illisible.
struct Samples {
    fruits: Option<Vec<u32>>,
    ground: Option<Vec<u32>>,
    levels: [Option<Vec<u32>>; 8],
}

impl Samples {
    fn read(layers: &Layers, points: &[[f64; 2]], map: &Ground) -> Samples {
        let gdm = |name: &str| layers.get(name).and_then(|b| Gdm::open(b));
        let grle = |name: &str| layers.get(name).and_then(|b| Grle::open(b)?.sample(points, map.terrain));
        let ground = gdm(GROUND).and_then(|g| g.sample(points, map.terrain));
        // deux bits pour l'engrais et la chaux, un pour les autres
        let level = |name: &str, mask: u32| grle(name).map(|v| v.into_iter().map(|v| v as u32 & mask).collect());
        let water = ground.as_ref().zip(map.water.as_ref()).map(|(g, c)| g.iter().map(|raw| c.of(*raw)).collect());
        let weeds = gdm(WEEDS).and_then(|g| g.sample_near(points, map.terrain, WEED_RADIUS, WEED_VISIBLE));
        let stones = gdm(STONES).and_then(|g| g.sample(points, map.terrain)).map(|v| v.into_iter().map(|v| if STONES_LEFT.contains(&v) { v } else { 0 }).collect());
        Samples {
            fruits: gdm(FRUITS).filter(|_| !map.types.is_empty()).and_then(|g| g.sample(points, map.terrain)),
            levels: [level(SPRAY, 3), level(LIME, 3), level(PLOW, 1), level(MULCH, 1), level(ROLLER, 1), weeds, stones, water],
            ground,
        }
    }
}

impl Ground {
    /// (culture, stade) à un point ; culture `None` : rien, ou une plante qui n'est pas une culture. `Err` : un type que la carte ne connaît pas.
    fn plant(&self, raw: u32) -> Result<Option<(usize, u32)>, ()> {
        let kind = raw & ((1 << self.type_bits) - 1);
        if kind == 0 {
            return Ok(None);
        }
        let crop = self.types.get(kind as usize - 1).ok_or(())?;
        Ok(crop.map(|c| (c, (raw >> self.type_bits) & self.crops[c].stages.as_ref().map_or(u32::MAX, |s| s.mask))))
    }
}

/// Un champ à décrire : ses points de lecture sont une tranche de ceux de `Samples`.
struct Target<'a> {
    id: i64,
    outline: Option<&'a Outline>,
    saved: Option<&'a Saved>,
    points: std::ops::Range<usize>,
}

/// La culture et ses stades, sous les clés de l'export. `stages` : un stade par point où elle pousse ; vide = inconnu.
fn crop_entry(out: &mut Map<String, Value>, crop: &Crop, stages: &[u32], points: usize, mine: bool) {
    out.insert("crop".into(), crop.name.as_str().into());
    out.insert("cropTitle".into(), crop.title.as_str().into());
    let Some(sheet) = crop.stages.as_ref().filter(|_| !stages.is_empty()) else {
        out.insert("unsure".into(), true.into());
        return;
    };
    let n = stages.len();
    let among = |set: &BTreeSet<u32>| stages.iter().filter(|s| set.contains(s)).count();
    put(out, "growthState", most(count(stages.iter().copied())));
    put(out, "maxHarvestState", sheet.ready.last().copied());
    out.insert("plantsWeed".into(), sheet.plants_weed.into());
    for (key, set) in [("harvestReady", &sheet.ready), ("withered", &sheet.withered), ("cut", &sheet.cut)] {
        out.insert(key.into(), (among(set) * 2 >= n).into());
    }
    if mine {
        put(out, "minHarvestState", sheet.ready.first().copied());
        put(out, "literPerSqm", sheet.liters);
        out.insert("readyPct".into(), percent(among(&sheet.ready), n).into());
        out.insert("cropPct".into(), percent(n, points).into());
    }
}

fn percent(part: usize, whole: usize) -> i64 {
    (part as f64 * 100.0 / whole as f64).round() as i64
}

/// Un champ, sous la forme de l'export ; `None` si une partie de son état ne se lit nulle part.
fn entry(t: &Target, map: &Ground, samples: &Samples, mine: bool) -> Option<Map<String, Value>> {
    // le mod lit moins de points chez les autres : le premier, puis un sur deux
    let points: Vec<usize> = t.points.clone().enumerate().filter(|(k, _)| mine || *k == 0 || (k % 2 == 1 && *k < 2 * OTHER_POINTS - 1)).map(|(_, i)| i).collect();
    let mut out = Map::from_iter([("id".to_string(), t.id.to_string().into()), ("farmlandId".to_string(), t.id.into())]);
    if mine {
        put(&mut out, "areaHa", map.lands.get(&t.id).map(|l| round(l.hectares, 2)));
        put(&mut out, "fieldAreaHa", t.outline.map(|o| round(o.hectares, 2)));
        put(&mut out, "x", t.outline.map(|o| round(o.centre[0], 1)));
        put(&mut out, "z", t.outline.map(|o| round(o.centre[1], 1)));
    }

    let plants = samples.fruits.as_ref().filter(|_| !points.is_empty()).map(|f| points.iter().map(|i| map.plant(f[*i])).collect::<Vec<_>>());
    // un type que la carte ne connaît pas (culture ajoutée par un autre mod) : `fields.xml` sait laquelle
    let plants = plants.filter(|p| p.iter().filter(|p| p.is_err()).count() * 2 < p.len());
    // … de même quand la couche n'y voit qu'une plante sans nom
    let foreign = t.saved.and_then(|s| s.crop.as_deref()).is_some_and(|c| c != "UNKNOWN" && map.crop(c).is_none());
    let plants = plants.filter(|p| !foreign || p.iter().any(|p| matches!(p, Ok(Some(_)))));
    let mut single = points.is_empty();
    match plants {
        Some(plants) => {
            let found: Vec<(usize, u32)> = plants.iter().filter_map(|p| p.ok().flatten()).collect();
            if let Some(c) = most(count(found.iter().map(|p| p.0))) {
                let crop = &map.crops[c];
                let stages: Vec<u32> = found.iter().filter(|p| p.0 == c).map(|p| p.1).collect();
                crop_entry(&mut out, crop, &stages, points.len(), mine);
            }
        }
        None => {
            single = true;
            let name = t.saved?.crop.as_deref()?;
            if name != "UNKNOWN" {
                let unknown = Crop { name: name.to_string(), title: products::crop_name(map.lang.unwrap_or(Lang::En), name), stages: None };
                let crop = map.crop(name).map_or(&unknown, |c| &map.crops[c]);
                crop_entry(&mut out, crop, t.saved?.stage.as_slice(), 1, mine);
            }
        }
    }

    let named = |channel: &Option<Channel>, saved: Option<&String>| -> Option<String> {
        let layer = samples.ground.as_ref().zip(channel.as_ref()).filter(|_| !points.is_empty());
        let read = layer.and_then(|(g, c)| most(count(points.iter().map(|i| c.name(g[*i])))).flatten().map(str::to_string));
        read.or_else(|| saved.cloned())
    };
    out.insert("groundType".into(), named(&map.ground, t.saved.and_then(|s| s.ground.as_ref()))?.into());
    put(&mut out, "sprayTypeName", named(&map.spray, t.saved.and_then(|s| s.spray.as_ref())));

    let mut soil = Map::new();
    let mut weeds = vec![0; 16];
    for (k, (key, ..)) in LEVELS.iter().enumerate() {
        let values: Vec<f64> = match samples.levels[k].as_ref().filter(|_| !points.is_empty()) {
            Some(layer) => points.iter().map(|i| layer[*i] as f64).collect(),
            None => vec![t.saved?.levels[k]?],
        };
        if k == WEED {
            values.iter().for_each(|v| weeds[(*v as usize).min(15)] += 1);
        }
        soil.insert((*key).into(), round(values.iter().sum::<f64>() / values.len() as f64, 2).into());
    }
    out.insert("soil".into(), soil.into());
    out.insert("weedStates".into(), weeds.into());
    out.insert("samples".into(), if single { 1 } else { points.len() }.into());
    Some(out)
}

/// Assez de champs pour juger d'une carte, et la part (sur 10) qui doit concorder avec `fields.xml`.
const JUDGED: usize = 5;
const AGREE: usize = 6;

/// La couche et `fields.xml` disent-ils la même chose ? Une carte d'une autre version, dont les cultures sont dans un autre ordre, donnerait
/// des noms faux partout. `said` : (valeur de `fields.xml`, présente parmi les points du champ).
fn agrees(said: impl Iterator<Item = bool>) -> bool {
    let (mut yes, mut all) = (0, 0);
    said.for_each(|ok| (yes, all) = (yes + ok as usize, all + 1));
    all < JUDGED || yes * 10 >= all * AGREE
}

/// Precision Farming aux points de lecture. Conversions du mod, relues dans ses propres barèmes.
struct Precision {
    /// part analysée de chaque champ demandé
    cover: HashMap<i64, f64>,
    nitrogen: Vec<u8>,
    ph: Vec<u8>,
    soil: Vec<u8>,
    yields: Option<Vec<u8>>,
    seed: Option<Vec<u8>>,
}

impl Precision {
    fn read(layers: &Layers, points: &[[f64; 2]], terrain: f64, mine: &[&Outline]) -> Option<Precision> {
        let sample = |name: &str, points: &[[f64; 2]]| Grle::open(layers.get(name)?)?.sample(points, terrain);
        let (mut grid, mut ends) = (Vec::new(), Vec::new());
        for f in mine {
            f.cover.points(&mut grid);
            ends.push(grid.len());
        }
        let analysed = sample(PF_COVER, &grid)?;
        let mut start = 0;
        let mut cover = HashMap::new();
        for (f, end) in mine.iter().zip(ends) {
            let part = &analysed[start..end];
            if !part.is_empty() {
                cover.insert(f.farmland, part.iter().filter(|v| **v >> 1 > 0).count() as f64 / part.len() as f64);
            }
            start = end;
        }
        Some(Precision { cover, nitrogen: sample(PF_NITROGEN, points)?, ph: sample(PF_PH, points)?, soil: sample(PF_SOIL, points)?, yields: sample(PF_YIELD, points), seed: sample(PF_SEED, points) })
    }

    /// Azote, pH et type de sol seulement si toute la parcelle est analysée : le jeu les masque sinon.
    fn of(&self, t: &Target) -> Option<Value> {
        let sampled = *self.cover.get(&t.id)?;
        let points = t.points.clone();
        let n = points.len() as f64;
        let mean = |v: &[u8], bits: u8, unit: f64| points.clone().map(|i| (v[i] & bits).saturating_sub(1) as f64 * unit).sum::<f64>() / n;
        let mut out = Map::from_iter([("sampled".to_string(), round(sampled, 3).into())]);
        if sampled >= 0.99 {
            out.insert("nitrogen".into(), round(mean(&self.nitrogen, 63, 5.0), 1).into());
            out.insert("ph".into(), round(4.5 + mean(&self.ph, 31, 0.125), 2).into());
            let kinds = count(points.clone().map(|i| (self.soil[i] & 3) as usize));
            out.insert("soilCounts".into(), (0..4).map(|k| kinds.get(&k).copied().unwrap_or(0)).collect::<Vec<_>>().into());
            put(&mut out, "soilType", most(kinds).map(|k| k + 1));
        }
        if let Some(yields) = &self.yields {
            let known: Vec<f64> = points.clone().map(|i| yields[i] & 31).filter(|v| *v > 0).map(|v| 50.0 + 2.5 * (v - 1) as f64).collect();
            put(&mut out, "yield", (!known.is_empty()).then(|| round(known.iter().sum::<f64>() / known.len() as f64, 1)));
            out.insert("yieldShare".into(), round(known.len() as f64 / n, 2).into());
        }
        let rates = self.seed.as_ref().map(|s| count(points.map(|i| s[i] & 3).filter(|v| *v > 0)));
        put(&mut out, "seedRate", rates.and_then(most));
        Some(out.into())
    }
}

/// Les compteurs que Precision Farming tient par parcelle.
fn precision_stats(doc: &Document) -> HashMap<i64, Value> {
    let counters = |n: roxmltree::Node| -> Value {
        Value::Object(n.attributes().take(40).filter_map(|a| Some((a.name().to_string(), round(crate::save::number(a.value())?, 2).into()))).collect())
    };
    let lands = doc.descendants().filter(|n| n.has_tag_name("farmlandStatistic")).take(MAX_FIELDS);
    lands
        .filter_map(|n| {
            let part = |name: &str| child(n, name).map(counters);
            Some((attr(n, "farmlandId")? as i64, json!({"period": part("periodCounter")?, "total": part("totalCounter")?})))
        })
        .collect()
}

/// Les parcelles plantées sans champ (vigne, caféiers…), sur la grille du mod. `None` : la couche des cultures est abîmée.
fn plantations(map: &Ground, fruits: &Gdm) -> Option<Vec<Value>> {
    // parcelle -> (cases plantées, autres cases, cultures)
    type Parcel<'a> = (Vec<&'a Tile>, Vec<&'a Tile>, Vec<(usize, u32)>);
    let mut parcels: BTreeMap<i64, Parcel> = BTreeMap::new();
    let wild = |c: usize| matches!(map.crops[c].name.as_str(), "GRASS" | "MEADOW");
    for tile in &map.tiles {
        let mut plant = None;
        for p in tile.points(map.terrain) {
            let raw = fruits.at(cell(p[0], map.terrain, fruits.side), cell(p[1], map.terrain, fruits.side))?;
            plant = plant.or_else(|| map.plant(raw).ok().flatten());
        }
        let parcel = parcels.entry(tile.farmland as i64).or_default();
        match plant.filter(|(c, _)| !wild(*c)) {
            Some(plant) => {
                parcel.0.push(tile);
                parcel.2.push(plant);
            }
            None => parcel.1.push(tile),
        }
    }
    let mut left = MAX_CELLS;
    let mut out = Vec::new();
    for (id, (planted, others, plants)) in parcels {
        // quelques plants dans une cour ne font pas une plantation ; au-delà de 40 %, le jeu peint toute la parcelle
        let share = planted.len() as f64 / (planted.len() + others.len()) as f64;
        let Some(crop) = most(count(plants.iter().map(|p| p.0))).filter(|_| planted.len() >= 8 && share >= 0.25) else { continue };
        let stage = most(count(plants.iter().filter(|p| p.0 == crop).map(|p| p.1)));
        let cells: Vec<f64> = planted.into_iter().chain(others.into_iter().filter(|_| share >= 0.4)).take(left).flat_map(|t| t.centre(map.terrain)).collect();
        left -= cells.len() / 2;
        // sans fiche, le stade ne se compare à rien
        if !cells.is_empty() && map.crops[crop].stages.is_some() {
            out.push(json!({"farmlandId": id, "id": id.to_string(), "areaHa": round(map.lands[&id].hectares, 2), "fruit": crop + 1, "gs": stage, "step": STEP, "cells": cells}));
        }
    }
    Some(out)
}

fn catalog_section(map: &Ground) -> Value {
    let crops = map.crops.iter().enumerate().map(|(i, c)| {
        let mut out = Map::from_iter([("name".to_string(), c.name.as_str().into()), ("title".to_string(), c.title.as_str().into()), ("index".to_string(), (i + 1).into())]);
        if let Some(s) = &c.stages {
            put(&mut out, "minHarvestState", s.ready.first().copied());
            put(&mut out, "maxHarvestState", s.ready.last().copied());
            put(&mut out, "witheredState", s.withered.first().copied());
            put(&mut out, "cutState", s.cut.last().copied());
            put(&mut out, "literPerSqm", s.liters);
            put(&mut out, "mapColor", s.color.clone());
            out.insert("plantsWeed".into(), s.plants_weed.into());
        }
        Value::Object(out)
    });
    json!({"fruitTypes": crops.collect::<Vec<_>>()})
}

/// Les champs et les terres. `cut` reçoit les listes coupées.
pub fn read(fields: Option<&str>, farmland: Option<&str>, layers: &Layers, ctx: &Context, catalog: &mut Catalog, cut: &mut Cuts) -> Read {
    let mut out = Read::default();
    let fields = fields.and_then(document).filter(|d| d.root_element().has_tag_name("fields"));
    let farmland = farmland.and_then(document).filter(|d| d.root_element().has_tag_name("farmlands"));
    let (Some(fields), Some(farmland)) = (fields, farmland) else {
        out.report.no_fields = true;
        return out;
    };
    catalog.begin(ctx.mods.iter().map(|(name, ..)| name.as_str()));
    let map = catalog.ground(ctx.map_id);
    catalog.end();
    let map = &*map;

    let owners: HashMap<i64, i64> = children(farmland.root_element(), "farmland").filter_map(|l| Some((attr(l, "id")? as i64, attr(l, "farmId")? as i64))).collect();
    let mine = |id: i64| owners.get(&id) == Some(&ctx.farm);
    let saved = saved_fields(&fields, cut);

    // les points de lecture de tous les champs, bout à bout
    let mut points: Vec<[f64; 2]> = Vec::new();
    let mut targets: Vec<Target> = Vec::new();
    for o in &map.fields {
        let start = points.len();
        points.extend(sample_points(&o.poly, o.centre));
        targets.push(Target { id: o.farmland, outline: Some(o), saved: saved.get(&o.farmland), points: start..points.len() });
    }
    let drawn: BTreeSet<i64> = targets.iter().map(|t| t.id).collect();
    targets.extend(saved.iter().filter(|(id, _)| !drawn.contains(id)).map(|(id, s)| Target { id: *id, outline: None, saved: Some(s), points: 0..0 }));
    targets.sort_by_key(|t| t.id);

    let mut samples = Samples::read(layers, &points, map);
    let judged = || targets.iter().filter(|t| !t.points.is_empty()).filter_map(|t| Some((t, t.saved?)));
    let same_crops = samples.fruits.as_ref().is_none_or(|f| {
        agrees(judged().filter_map(|(t, s)| {
            let name = s.crop.as_deref()?;
            Some(f[t.points.clone()].iter().any(|raw| map.plant(*raw).is_ok_and(|p| p.map_or("UNKNOWN", |(c, _)| map.crops[c].name.as_str()) == name)))
        }))
    });
    let same_ground = samples.ground.as_ref().zip(map.ground.as_ref()).is_none_or(|(g, c)| {
        agrees(judged().filter_map(|(t, s)| {
            let name = s.ground.as_deref()?;
            Some(g[t.points.clone()].iter().any(|raw| c.name(*raw) == Some(name)))
        }))
    });
    let same = same_crops && same_ground;
    if !same {
        samples = Samples { fruits: None, ground: None, levels: Default::default() };
        targets.iter_mut().for_each(|t| t.points = 0..0);
    }

    let own: Vec<&Outline> = map.fields.iter().filter(|o| mine(o.farmland)).collect();
    let precision = if ctx.precision && same && !own.is_empty() { Precision::read(layers, &points, map.terrain, &own) } else { None };
    let stats = layers.get(PF_XML).filter(|_| ctx.precision).map(|b| String::from_utf8_lossy(b)).and_then(|text| Some(precision_stats(&document(text.trim_start_matches('\u{feff}'))?))).unwrap_or_default();

    let (mut list, mut others) = (Vec::new(), Vec::new());
    for t in &targets {
        let own = mine(t.id);
        let Some(mut field) = entry(t, map, &samples, own) else {
            out.report.unread += 1;
            continue;
        };
        if own {
            // Precision Farming actif mais pas lu : l'écran ne doit pas se rabattre sur la chaux du jeu, que le mod remplace
            let pf = precision.as_ref().filter(|_| !t.points.is_empty()).and_then(|p| p.of(t));
            put(&mut field, "pf", pf.or_else(|| ctx.precision.then(|| json!({"unread": true}))));
            put(&mut field, "pfStats", stats.get(&t.id).cloned());
            list.push(Value::Object(field));
        } else {
            others.push(Value::Object(field));
        }
    }
    out.sections.extend([("fields", list.into()), ("otherfields", others.into()), ("catalog", catalog_section(map))]);

    let lands = map.missing.is_none();
    if lands {
        let shapes = map.fields.iter().map(|o| json!({"id": o.farmland.to_string(), "farmlandId": o.farmland, "areaHa": round(o.hectares, 2), "x": round(o.centre[0], 1), "z": round(o.centre[1], 1), "poly": o.poly.iter().flatten().map(|v| round(*v, 1)).collect::<Vec<_>>()}));
        out.sections.push(("fieldshapes", json!({"mapId": ctx.map_id, "fields": shapes.collect::<Vec<_>>()})));
        let area: HashMap<i64, f64> = map.fields.iter().map(|o| (o.farmland, round(o.hectares, 2))).collect();
        let rows = map.lands.iter().filter(|(_, l)| !l.hidden).map(|(id, l)| {
            let owner = owners.get(id).copied().unwrap_or(0);
            let mut row = Map::from_iter([("id".to_string(), (*id).into()), ("areaHa".to_string(), round(l.hectares, 2).into()), ("owner".to_string(), owner.into()), ("owned".to_string(), (owner == ctx.farm).into()), ("forSale".to_string(), (owner == 0).into()), ("hasField".to_string(), area.contains_key(id).into())]);
            put(&mut row, "price", l.price.map(|p| round(p, 0)));
            put(&mut row, "fieldAreaHa", area.get(id).copied());
            Value::Object(row)
        });
        let mut section = Map::from_iter([("farmlands".to_string(), rows.collect::<Vec<_>>().into())]);
        put(&mut section, "pricePerHa", map.price_per_ha);
        out.sections.push(("farmlands", section.into()));
        out.hectares = Some(round(map.lands.iter().filter(|(id, _)| mine(**id)).map(|(_, l)| l.hectares).sum(), 2));
        // la même couche, aux points des parcelles sans champ
        let planted = layers.get(FRUITS).filter(|_| same && !map.types.is_empty()).and_then(|b| plantations(map, &Gdm::open(b)?));
        if let Some(planted) = planted {
            out.sections.push(("plantations", json!({"mapId": ctx.map_id, "step": STEP, "scanned": true, "plantations": planted})));
        }
    }
    if map.terrain > 0.0 {
        let mut info = Map::from_iter([("terrainSize".to_string(), map.terrain.into())]);
        put(&mut info, "imagePath", map.image.clone());
        out.map = Some(info.into());
    }

    let whole = samples.fruits.is_some() && samples.ground.is_some() && samples.levels.iter().all(Option::is_some);
    out.report.no_map = map.missing;
    out.report.skipped = map.skipped;
    out.report.detail = if !same { Detail::Mismatch } else if whole && lands { Detail::Full } else if ctx.pending && lands { Detail::Pending } else { Detail::Single };
    out.report.no_precision = ctx.precision && precision.is_none() && targets.iter().any(|t| mine(t.id)) && out.report.detail != Detail::Pending;
    out
}

#[cfg(test)]
#[path = "soil_test.rs"]
pub mod tests;
