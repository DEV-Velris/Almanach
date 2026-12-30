//! Écran « Carte » : fond de carte du jeu (PDA) avec zoom (molette) et déplacement (glisser), contours de tous les champs
//! colorés selon un filtre (types de cultures, croissance) et repères (véhicules, animaux, production, stockage).
//! Un clic sur un champ ou un repère ouvre sa fiche à droite.
//!
//! Repère du jeu : x vers l'est, z vers le sud ; la carte du Mechet couvre 2 048 m centrés sur (0, 0) (calage vérifié
//! à l'œil : les repères tombent sur les cours de ferme et les prairies). Les autres cartes n'ont pas de fond : contours et repères seuls.
//! Contours : section `fieldshapes` du mod (≥ 0.4.1.0) ; sans elle, les champs que tu possèdes sont dessinés en ronds.
//! État des champs des autres : section `otherfields` (lecture lente, quelques champs à la fois).
use crate::alerts::{merged_silos, silo_pct};
use crate::data::*;
use crate::geom;
use crate::i18n::{percent, fmt_dec, fmt_int, tr, trf};
use crate::layout::{self, kv};
use crate::mapimg;
use crate::pages::map_layers;
use crate::pages::{fields, productions, vehicles};
use crate::settings::{Lang, Settings};
use crate::theme::*;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Vec2};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Fond de carte intégré d'un DLC connu (vue de dessus publiée par l'éditeur, recadrée sur la carte : 1 pixel = 1 m, centrée sur (0, 0), nord en haut).
pub struct MapArt {
    pub id: &'static str,
    pub png: &'static [u8],
    /// côté de la carte en mètres
    pub extent: f32,
}

const ARTS: &[MapArt] = &[
    // Catuaí (DLC Beans & Alpacas) : l'archive du DLC est chiffrée, donc pas d'`overview.dds` lisible. Image d'aperçu publiée par
    // l'éditeur (actualité « Ready for Catuaí? »), recadrée sur le terrain de 2 048 m (1 340 px, 0,654 px/m, centre du monde en (1280, 720) de l'image source) : l'échelle et le centre
    // viennent d'un ajustement sur les contours des 49 champs exportés par le mod (ils tombent sur les parcelles aux 4 coins). 256 couleurs.
    MapArt { id: "pdlc_beansAndAlpacasPack.beansAndAlpacasMap", png: include_bytes!("../../assets/catuai_map.png"), extent: 2048.0 },
    // Kinlaig (DLC Highlands Fishing) : même situation que Catuaí (archive chiffrée). Vue de dessus 2560x1440 publiée par l'éditeur sur le blog de Farming Simulator (comme celle de Catuaí),
    // recadrée sur le terrain de 2 048 m (1 438 px, 0,702 px/m, centre du monde en (1319,5 ; 729,5) de l'image source ; les 8 px manquant
    // en bas, soit 12 m de bord de carte, sont complétés par la dernière ligne). Échelle et centre ajustés sur les contours des 48 champs
    // exportés par le mod (97,5 % de la surface des contours tombe sur des pixels de couleur « champ », 91 % au plus bas, sans dérive
    // d'échelle d'un bord à l'autre). 256 couleurs.
    MapArt { id: "pdlc_highlandsFishingPack.HighlandsFishingMap", png: include_bytes!("../../assets/kinlaig_map.png"), extent: 2048.0 },
];

fn map_art(map_id: &str) -> Option<&'static MapArt> {
    ARTS.iter().find(|a| a.id == map_id)
}
const MAX_ZOOM: f32 = 4.0;
/// Largeur du panneau de droite en fenêtre étroite : les noms de cultures et le sélecteur de page y tiennent.
const PANEL_W: f32 = 300.0;
/// Largeur utile sous laquelle le panneau passe sous la carte.
const MAP_MIN: f32 = 700.0;

/// Zoom le plus fort : jamais sous le zoom « tout voir », qui dépasse 4 sur une petite carte dans une très grande fenêtre (`clamp` paniquerait).
fn max_zoom(min_zoom: f32) -> f32 {
    MAX_ZOOM.max(min_zoom)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Field,
    Storage,
    Production,
    Husbandry,
    Vehicle,
}

impl Kind {
    /// Ordre de dessin et de priorité au clic (le plus grand passe devant).
    fn prio(self) -> u8 {
        match self {
            Kind::Field => 0,
            Kind::Storage => 1,
            Kind::Production => 2,
            Kind::Husbandry => 3,
            Kind::Vehicle => 4,
        }
    }

    fn page(self) -> &'static str {
        match self {
            Kind::Field => "fields",
            Kind::Storage => "storage",
            Kind::Production => "productions",
            Kind::Husbandry => "animals",
            Kind::Vehicle => "machines",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Crops,
    Growth,
    /// composition du sol : labour, pierres, mauvaises herbes, plombage, arrosage
    Soil,
    /// terres : à toi / sélectionnée / pas à toi
    Lands,
    /// travail à faire par champ (écran À faire)
    Todo,
    /// Agriculture de précision
    PfSoil,
    PfPh,
    PfNitrogen,
    /// rendement de la dernière récolte (% du rendement attendu)
    PfYield,
    /// taux de semis utilisé (faible / standard / élevé)
    PfSeed,
}

const MODES: [Mode; 10] = [Mode::Crops, Mode::Growth, Mode::Soil, Mode::Lands, Mode::Todo, Mode::PfSoil, Mode::PfPh, Mode::PfNitrogen, Mode::PfYield, Mode::PfSeed];

fn mode_idx(m: Mode) -> usize {
    MODES.iter().position(|x| *x == m).unwrap_or(0)
}

#[derive(Clone, Copy)]
pub struct Layers {
    pub fields: bool,
    /// champs des autres (ceux qui ne sont pas à toi)
    pub others: bool,
    pub vehicles: bool,
    pub animals: bool,
    pub production: bool,
    pub storage: bool,
    pub contracts: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self { fields: true, others: true, vehicles: true, animals: true, production: true, storage: true, contracts: true }
    }
}

pub struct FieldShape {
    pub farmland: i64,
    pub id: String,
    /// contours extérieurs et trous (poteaux, arbres…) du champ ; le jeu les relie par des « ponts » que l'on ne dessine pas
    pub pieces: Vec<geom::Piece>,
    /// sommets et triangles du remplissage (trous exclus)
    pub verts: Vec<geom::P>,
    pub tris: Vec<[u32; 3]>,
    pub bb: ([f32; 2], [f32; 2]),
    pub area_ha: f32,
    /// plantation (parcelle sans objet champ pour le moteur, lue sur une grille par le mod) : contour lissé à partir des cellules
    pub plantation: bool,
}

impl FieldShape {
    /// Plantation lue sur une grille de `step` mètres (centres des cellules occupées) : contour lissé (voir `geom::smooth_cells`) ;
    /// une plantation trop petite pour être lissée (une cellule) garde ses carrés.
    pub fn from_cells(farmland: i64, id: &str, area_ha: f32, cells: &[geom::P], step: f32) -> Option<Self> {
        if cells.is_empty() || step <= 0.0 {
            return None;
        }
        let mut pieces = geom::smooth_cells(cells, step);
        if pieces.is_empty() {
            let h = step / 2.0;
            pieces = cells.iter().map(|c| geom::Piece { outer: vec![[c[0] - h, c[1] - h], [c[0] + h, c[1] - h], [c[0] + h, c[1] + h], [c[0] - h, c[1] + h]], holes: Vec::new() }).collect();
        }
        let (verts, tris) = geom::triangulate_pieces(&pieces);
        let all: Vec<geom::P> = pieces.iter().flat_map(|p| p.outer.iter().copied()).collect();
        let bb = geom::bbox(&all);
        Some(Self { farmland, id: id.to_string(), pieces, verts, tris, bb, area_ha, plantation: true })
    }

    /// Construit un champ depuis le contour brut du jeu ; None si ce n'est pas une surface.
    pub fn build(farmland: i64, id: &str, area_ha: f32, points: &[geom::P]) -> Option<Self> {
        let pieces = geom::pieces(points);
        if pieces.is_empty() {
            return None;
        }
        let (verts, tris) = geom::triangulate_pieces(&pieces);
        let all: Vec<geom::P> = pieces.iter().flat_map(|p| p.outer.iter().copied()).collect();
        let bb = geom::bbox(&all);
        Some(Self { farmland, id: id.to_string(), pieces, verts, tris, bb, area_ha, plantation: false })
    }

    /// Le point est dans le champ (un trou compte comme dans le champ : on clique le poteau comme le champ qui l'entoure).
    pub fn contains(&self, w: geom::P) -> bool {
        if !(w[0] >= self.bb.0[0] && w[0] <= self.bb.1[0] && w[1] >= self.bb.0[1] && w[1] <= self.bb.1[1]) {
            return false;
        }
        self.pieces.iter().any(|p| geom::point_in_polygon(w, &p.outer))
    }
}

pub struct MapState {
    /// centre de la vue, en mètres du jeu (x, z)
    pub center: Vec2,
    /// pixels d'écran par mètre
    pub zoom: f32,
    pub min_zoom: f32,
    pub fit: bool,
    pub layers: Layers,
    pub mode: Mode,
    /// page du panneau de filtres (index dans PAGES) : 0 types de cultures, 1 croissance, 2 points importants
    pub page: usize,
    /// entrées de légende décochées, par filtre (cultures, croissance) : les champs concernés n'ont plus de couleur
    pub hidden: Vec<HashSet<String>>,
    /// sous-page d'Agriculture de précision : 0 types de sol, 1 pH, 2 azote
    pub pf_sub: usize,
    pub selected: Option<(Kind, String)>,
    shapes: Vec<FieldShape>,
    shapes_key: Option<(u64, u64, String)>,
    tex: Option<egui::TextureHandle>,
    tex_failed: bool,
    /// carte à laquelle appartient `tex` (l'application reste ouverte d'une sauvegarde à l'autre)
    tex_map: String,
    /// fond en cours de lecture dans un thread (fichier du jeu ou zip du mod : voir `mapimg`)
    loading: Option<std::sync::mpsc::Receiver<Result<mapimg::Loaded, mapimg::Missing>>>,
    /// côté en mètres du fond effectivement chargé
    art_extent: Option<f32>,
    /// pourquoi il n'y a pas de fond (affiché sur le quadrillage)
    art_missing: Option<mapimg::Missing>,
}

impl MapState {
    /// Libère le fond de carte (≈ 30 Mo en mémoire avec ses mipmaps) ; il est relu quand on revient sur l'écran Carte.
    /// Sert aussi aux tests de rendu : la texture appartient à un contexte egui, et ils en créent un par image.
    pub fn release_texture(&mut self) {
        self.tex = None;
        self.tex_failed = false;
        self.loading = None;
        self.art_missing = None;
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self { center: Vec2::ZERO, zoom: 0.4, min_zoom: 0.2, fit: true, layers: Layers::default(), mode: Mode::Crops, page: 0, hidden: vec![HashSet::new(); MODES.len()], pf_sub: 0, selected: None, shapes: Vec::new(), shapes_key: None, tex: None, tex_failed: false, tex_map: String::new(), loading: None, art_extent: None, art_missing: None }
    }
}

#[derive(Default)]
pub struct MapAction {
    /// (page, objet) à ouvrir, même convention que les alertes
    pub go: Option<(&'static str, String)>,
}

// ---------------------------------------------------------------------------------------------------------------------------
// Champs : contours, état, couleurs
// ---------------------------------------------------------------------------------------------------------------------------

/// Contours de la section `fieldshapes`. Vide si le fichier vient d'une autre carte (`mapId` différent).
pub fn parse_shapes(data: &Value, map_id: &str) -> Vec<FieldShape> {
    let file_map = s(data, "mapId");
    if !file_map.is_empty() && !map_id.is_empty() && file_map != map_id {
        return Vec::new();
    }
    arr(data, "fields")
        .iter()
        .filter_map(|v| {
            let flat: Vec<f32> = v.get("poly")?.as_array()?.iter().filter_map(|n| n.as_f64().map(|x| x as f32)).collect();
            let pts: Vec<geom::P> = flat.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
            FieldShape::build(f(v, "farmlandId") as i64, s(v, "id"), f(v, "areaHa") as f32, &pts)
        })
        .collect()
}

/// Index de culture à ne pas dessiner : l'herbe naturelle couvre la plupart des parcelles sans champ, ce n'est pas une plantation.
/// (Le mod ≥ 1.3.1 ne l'exporte plus ; ce filtre sert aux exports plus anciens.)
fn ignored_fruits(catalog: &Value) -> HashSet<i64> {
    arr(catalog, "fruitTypes").iter().filter(|ft| matches!(s(ft, "name"), "GRASS" | "MEADOW")).map(|ft| f(ft, "index") as i64).collect()
}

/// Plantations de la section `plantations` (mod ≥ 1.3) : parcelles sans objet champ (caféiers, bananiers…) que le jeu colore quand même.
pub fn parse_plantations(data: &Value, catalog: &Value, map_id: &str) -> Vec<FieldShape> {
    let file_map = s(data, "mapId");
    if !file_map.is_empty() && !map_id.is_empty() && file_map != map_id {
        return Vec::new();
    }
    let skip = ignored_fruits(catalog);
    arr(data, "plantations")
        .iter()
        .filter(|v| !skip.contains(&(f(v, "fruit") as i64)))
        .filter_map(|v| {
            let flat: Vec<f32> = v.get("cells")?.as_array()?.iter().filter_map(|n| n.as_f64().map(|x| x as f32)).collect();
            let cells: Vec<geom::P> = flat.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
            FieldShape::from_cells(f(v, "farmlandId") as i64, s(v, "id"), f(v, "areaHa") as f32, &cells, f(v, "step") as f32)
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct FieldInfo {
    pub owned: bool,
    /// un état a été lu pour ce champ (sinon : « pas encore lu »)
    pub known: bool,
    /// culture connue, mais pas ce que son stade veut dire (voir `fields::St::Unsure`)
    pub unsure: bool,
    /// clé de la culture du jeu (WHEAT…), vide = pas de culture
    pub crop: String,
    pub crop_title: String,
    pub gs: f64,
    pub gmax: f64,
    pub ready: bool,
    pub withered: bool,
    pub cut: bool,
    pub ground: String,
    /// couleur de la culture sur la carte du jeu (linéaire), lue par le mod dans le moteur
    pub engine_color: Option<[f32; 3]>,
    /// niveaux du sol (labour, pierres, herbes, plombage, arrosage) : champs à toi, et ceux des autres avec le mod ≥ 0.5
    pub soil: Option<SoilInfo>,
    /// Precision Farming (seulement tes champs)
    pub pf: Option<PfInfo>,
    /// champ sélectionné sur la carte (filtre « Terres »)
    pub selected: bool,
    /// travail le plus urgent à faire sur ce champ (écran À faire), tes champs seulement
    pub todo: Option<crate::pages::todo::Kind>,
}

#[derive(Clone, Debug, Default)]
pub struct SoilInfo {
    /// 0 = à labourer, 1 = labouré
    pub plow: f32,
    /// part des points à plomber (0..1)
    pub roller: f32,
    pub stone: f32,
    pub water: f32,
    /// part des points avec des mauvaises herbes vivantes (états 3 à 6)
    pub weed_active: f32,
    /// la culture plante des mauvaises herbes (sinon les herbes ne comptent pas)
    pub weeds_apply: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PfInfo {
    pub nitrogen: f64,
    pub ph: f64,
    pub soil: i64,
    /// parcelle analysée (≥ 99 %) : sinon PF masque ces valeurs
    pub analysed: bool,
    /// rendement moyen de la dernière récolte, en % du rendement attendu (50 à 125) ; None = aucune récolte enregistrée
    pub yield_pct: Option<f64>,
    /// part (0..1) des points du champ qui ont un rendement enregistré
    pub yield_share: f64,
    /// taux de semis utilisé : 1 faible, 2 standard, 3 élevé ; None = aucun enregistré
    pub seed_rate: Option<u8>,
}

fn info_from(v: &Value, owned: bool, engine: &HashMap<String, [f32; 3]>) -> FieldInfo {
    FieldInfo {
        owned,
        known: true,
        unsure: b(v, "unsure"),
        crop: s(v, "crop").to_string(),
        crop_title: s(v, "cropTitle").to_string(),
        gs: f(v, "growthState"),
        gmax: f(v, "maxHarvestState").max(1.0),
        ready: b(v, "harvestReady"),
        withered: b(v, "withered"),
        cut: fields::past_harvest(v),
        ground: s(v, "groundType").to_string(),
        engine_color: engine.get(s(v, "crop")).copied(),
        soil: v.get("soil").map(|so| SoilInfo {
            plow: f(so, "plow") as f32,
            roller: f(so, "roller") as f32,
            stone: f(so, "stone") as f32,
            water: f(so, "water") as f32,
            weed_active: crate::alerts::weeds(v).active as f32,
            weeds_apply: crate::alerts::weeds_apply(v),
        }),
        pf: v.get("pf").map(|p| PfInfo { nitrogen: f(p, "nitrogen"), ph: f(p, "ph"), soil: f(p, "soilType") as i64, analysed: f(p, "sampled") >= 0.99 && p.get("ph").is_some(), yield_pct: p.get("yield").and_then(Value::as_f64), yield_share: f(p, "yieldShare"), seed_rate: p.get("seedRate").and_then(Value::as_f64).map(|v| v as u8) }),
        selected: false,
        todo: None,
    }
}

/// État de chaque parcelle (par identifiant de parcelle) : les tiennes viennent de `fields`, les autres de `otherfields`.
pub fn field_infos(snap: &Snapshot) -> HashMap<i64, FieldInfo> {
    let engine: HashMap<String, [f32; 3]> = arr(snap.data("catalog"), "fruitTypes")
        .iter()
        .filter_map(|ft| {
            let c = ft.get("mapColor")?.as_array()?;
            Some((s(ft, "name").to_string(), [c.first()?.as_f64()? as f32, c.get(1)?.as_f64()? as f32, c.get(2)?.as_f64()? as f32]))
        })
        .collect();
    let mut m: HashMap<i64, FieldInfo> = HashMap::new();
    for v in list(snap.data("otherfields")) {
        m.insert(f(v, "farmlandId") as i64, info_from(v, false, &engine));
    }
    for v in list(snap.data("fields")) {
        m.insert(f(v, "farmlandId") as i64, info_from(v, true, &engine));
    }
    // plantations : culture dominante et stade lus par le mod, convertis avec les réglages de la culture (catalogue)
    let skip = ignored_fruits(snap.data("catalog"));
    let plants: Vec<&Value> = arr(snap.data("plantations"), "plantations").iter().filter(|p| !skip.contains(&(f(p, "fruit") as i64))).collect();
    if !plants.is_empty() {
        let fruits: HashMap<i64, &Value> = arr(snap.data("catalog"), "fruitTypes").iter().map(|ft| (f(ft, "index") as i64, ft)).collect();
        let owned: HashSet<i64> = arr(snap.data("farmlands"), "farmlands").iter().filter(|fl| b(fl, "owned")).map(|fl| f(fl, "id") as i64).collect();
        for p in plants {
            let id = f(p, "farmlandId") as i64;
            let gs = f(p, "gs");
            let ft = fruits.get(&(f(p, "fruit") as i64));
            let (name, title, gmax, ready, withered, cut) = match ft {
                Some(ft) => {
                    let (lo, hi) = (f(ft, "minHarvestState"), f(ft, "maxHarvestState"));
                    (s(ft, "name").to_string(), s(ft, "title").to_string(), hi.max(1.0), gs >= lo && gs <= hi, f(ft, "witheredState") > 0.0 && gs == f(ft, "witheredState"), f(ft, "cutState") > 0.0 && gs == f(ft, "cutState"))
                }
                None => (String::new(), String::new(), 1.0, false, false, false),
            };
            m.insert(id, FieldInfo { owned: owned.contains(&id), known: true, engine_color: engine.get(&name).copied(), crop: name, crop_title: title, gs, gmax, ready, withered, cut, ..Default::default() });
        }
    }
    m
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Growth {
    Stubble,
    Cultivated,
    Plowed,
    Seedbed,
    Growing,
    Ready,
    Harvested,
    Withered,
    Other,
    Unsure,
    Unknown,
}

pub const GROWTH_ORDER: [Growth; 11] = [Growth::Stubble, Growth::Cultivated, Growth::Plowed, Growth::Seedbed, Growth::Growing, Growth::Ready, Growth::Harvested, Growth::Withered, Growth::Other, Growth::Unsure, Growth::Unknown];

pub fn growth_class(i: &FieldInfo) -> Growth {
    if !i.known {
        return Growth::Unknown;
    }
    if !i.crop.is_empty() {
        return if i.unsure {
            Growth::Unsure
        } else if i.withered {
            Growth::Withered
        } else if i.ready {
            Growth::Ready
        } else if i.cut {
            Growth::Harvested
        } else {
            Growth::Growing
        };
    }
    match i.ground.as_str() {
        "STUBBLE_TILLAGE" => Growth::Stubble,
        "CULTIVATED" => Growth::Cultivated,
        "PLOWED" => Growth::Plowed,
        "SEEDBED" | "ROLLED_SEEDBED" => Growth::Seedbed,
        _ => Growth::Other,
    }
}

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

const NO_CROP: u32 = 0x5a4a3a;
const UNKNOWN: u32 = 0x33403a;
const GROW_FROM: u32 = 0x96e42b;
const GROW_TO: u32 = 0x286a1e;

/// Couleurs de la légende « Croissance » du jeu (relevées sur ses captures d'écran).
pub fn growth_color(g: Growth, frac: f32) -> Color32 {
    match g {
        Growth::Stubble => rgb(0x83d3a5),
        Growth::Cultivated => rgb(0x53befe),
        Growth::Plowed => rgb(0x573a56),
        Growth::Seedbed => rgb(0x56f3c2),
        Growth::Growing => lerp(rgb(GROW_FROM), rgb(GROW_TO), frac.clamp(0.0, 1.0)),
        Growth::Ready => rgb(0xffab20),
        Growth::Harvested => rgb(0xa159c1),
        Growth::Withered => rgb(0x73391d),
        Growth::Other => rgb(NO_CROP),
        Growth::Unsure | Growth::Unknown => rgb(UNKNOWN),
    }
}

/// Rampe de la pastille « croissance en cours ».
pub fn growth_stops() -> Vec<Color32> {
    (0..5).map(|k| lerp(rgb(GROW_FROM), rgb(GROW_TO), k as f32 / 4.0)).collect()
}

pub fn growth_label(lang: Lang, g: Growth) -> &'static str {
    match g {
        Growth::Stubble => tr(lang, "map.growth.stubble"),
        Growth::Cultivated => tr(lang, "map.growth.cultivated"),
        Growth::Plowed => tr(lang, "map.growth.plowed"),
        Growth::Seedbed => tr(lang, "map.growth.seedbed"),
        Growth::Growing => tr(lang, "map.growth.growing"),
        Growth::Ready => tr(lang, "map.growth.ready"),
        Growth::Harvested => tr(lang, "map.growth.harvested"),
        Growth::Withered => tr(lang, "map.growth.withered"),
        Growth::Other => tr(lang, "map.growth.no_crop"),
        Growth::Unsure => tr(lang, "fields.state.unsure"),
        Growth::Unknown => tr(lang, "map.growth.unread"),
    }
}

/// Couleur de chaque culture = le fond de l'icône dans le filtre « Types de cultures » du jeu (relevé pixel par pixel sur des captures
/// d'écran du jeu en français, 42 cultures du catalogue exporté par le mod). Les cultures ajoutées par un mod reçoivent une teinte
/// stable tirée de leur nom.
pub fn crop_color(key: &str) -> Color32 {
    measured_crop_color(key).unwrap_or_else(|| hashed_color(key))
}

/// Couleur relevée sur les captures du jeu, None si la culture n'y figure pas.
fn measured_crop_color(key: &str) -> Option<Color32> {
    let hex = match key {
        "WHEAT" => 0xefc445, // Blé de printemps
        "BARLEY" => 0x9a783f, // Orge de printemps
        "CANOLA" => 0xb5e04e, // Colza
        "OAT" => 0xd46e2a, // Avoine
        "MAIZE" => 0xffae2a, // Maïs
        "SUNFLOWER" => 0xffeb20, // Tournesols
        "SOYBEAN" => 0x8e9325, // Soja
        "POTATO" => 0xa1654a, // Pommes de terre
        "RICE" => 0xfffeba, // Riz
        "RICELONGGRAIN" => 0x542113, // Riz long grain
        "SUGARBEET" => 0xffb999, // Betteraves sucrières
        "SUGARCANE" => 0xe2f7a3, // Canne à sucre
        "COTTON" => 0xfefcf9, // Coton
        "SORGHUM" => 0x794b3b, // Sorgho
        "GRAPE" => 0x5857a4, // Raisin
        "OLIVE" => 0x573a56, // Olives
        "POPLAR" => 0x6b8974, // Peuplier
        "BEETROOT" => 0xd91c5d, // Betterave
        "CARROT" => 0xff6831, // Carottes
        "PARSNIP" => 0xfbdca7, // Panais
        "GREENBEAN" => 0x2ef7c6, // Haricots verts
        "PEA" => 0x2c9d61, // Petits pois
        "SPINACH" => 0xb9ef31, // Épinards
        "GRASS" => 0x386525, // Herbe
        "OILSEEDRADISH" => 0x4acf8c, // Radis oléagineux
        "MUSTARD" => 0xbbb018, // Moutarde
        "SILAGEMAIZE" => 0xceac21, // Maïs pour ensilage
        "RYE" => 0xf5dab8, // Seigle
        "TRITICALE" => 0xefbd6d, // Triticale
        "SPELT" => 0xebbd3d, // Épeautre
        "VETCHRYE" => 0x8d54bb, // Vesce-seigle
        "GREENRYE" => 0x74cc2c, // Seigle vert
        "FLOWERINGCATCHCROP" => 0x28362a, // Couvert végétal
        "FIELDGRASS" => 0x3e7f27, // Herbe de prairie
        "ALFALFA" => 0x725a84, // Luzerne
        "CLOVER" => 0x2f881e, // Trèfle
        "WINTERWHEAT" => 0xffea54, // Blé d'hiver
        "WINTERBARLEY" => 0xdfb15b, // Orge d'hiver
        "MEADOW" => 0x386525, // Herbe
        "ONION" => 0xffefca, // Oignons
        "BANANA" => 0xf2f664, // Bananes
        "COFFEECHERRIES" => 0xb8392e, // Cerises de café
        _ => return None,
    };
    Some(rgb(hex))
}

/// Teinte stable tirée du nom (dernier recours : culture inconnue et sans couleur exportée par le mod).
fn hashed_color(key: &str) -> Color32 {
    let h = key.bytes().fold(2166136261u32, |a, c| (a ^ c as u32).wrapping_mul(16777619));
    let hue = (h % 360) as f32;
    let c = egui::ecolor::Hsva::new(hue / 360.0, 0.55, 0.85, 1.0);
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgb(r, g, b)
}

/// Couleur du jeu (`<mapColors default>` de la culture, linéaire 0..1, lue par le mod dans le moteur) -> couleur affichée par le jeu.
/// Le jeu éclaircit et sature un peu : conversion sRGB + saturation 1,05 + luminosité x1,2, ajustée sur les 30 cultures du jeu de base
/// dont on a aussi la couleur relevée (écart moyen 4/255 par canal, pires cas ~30 : haricots verts). Sert aux cultures de mods.
pub fn display_color(lin: [f32; 3]) -> Color32 {
    let srgb = |x: f32| -> f32 {
        let x = x.clamp(0.0, 1.0).powf(1.15);
        255.0 * if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
    };
    let c = [srgb(lin[0]), srgb(lin[1]), srgb(lin[2])];
    let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let m = |v: f32| ((l + 1.05 * (v - l)) * 1.2).clamp(0.0, 255.0).round() as u8;
    Color32::from_rgb(m(c[0]), m(c[1]), m(c[2]))
}


/// (clé de légende, couleur) d'un champ pour le filtre actif ; None = le champ n'a pas de couleur (entrée décochée, ou rien à montrer).
pub fn field_style(mode: Mode, i: &FieldInfo, hidden: &HashSet<String>) -> Option<(String, Color32)> {
    let (key, color) = match mode {
        Mode::Crops => {
            if !i.known {
                ("?".to_string(), rgb(UNKNOWN))
            } else if i.crop.is_empty() {
                ("".to_string(), rgb(NO_CROP))
            } else {
                (i.crop.clone(), measured_crop_color(&i.crop).or_else(|| i.engine_color.map(display_color)).unwrap_or_else(|| hashed_color(&i.crop)))
            }
        }
        Mode::Growth => {
            let g = growth_class(i);
            (format!("{g:?}"), growth_color(g, (i.gs / i.gmax) as f32))
        }
        _ => return map_layers::field_style(mode, i, hidden),
    };
    if hidden.contains(&key) {
        None
    } else {
        Some((key, color))
    }
}

/// Couleur du champ sans tenir compte des entrées décochées (repères de secours, légende).
pub fn color_for(mode: Mode, i: &FieldInfo) -> (String, Color32) {
    field_style(mode, i, &HashSet::new()).unwrap_or_else(|| ("?".to_string(), rgb(UNKNOWN)))
}

pub struct LegendEntry {
    pub key: String,
    pub label: String,
    pub color: Color32,
    pub count: usize,
    pub ha: f32,
    /// dégradé de la pastille (croissance en cours, herbes, pierres) ; vide = couleur unie
    pub stops: Vec<Color32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    Crops,
    Growth,
    Soil,
    Points,
    Lands,
    Todo,
    Pf,
}

/// Pages du panneau, dans l'ordre du jeu ; « Agriculture de précision » seulement si Precision Farming est détecté.
pub fn pages(has_pf: bool) -> Vec<Page> {
    let mut v = vec![Page::Crops, Page::Growth, Page::Soil, Page::Points, Page::Lands, Page::Todo];
    if has_pf {
        v.push(Page::Pf);
    }
    v
}

pub fn page_title(lang: Lang, p: Page) -> &'static str {
    match p {
        Page::Crops => tr(lang, "map.title.crop_types"),
        Page::Growth => tr(lang, "map.title.growth"),
        Page::Soil => tr(lang, "map.title.soil"),
        Page::Points => tr(lang, "map.title.points"),
        Page::Lands => tr(lang, "map.title.lands"),
        Page::Todo => tr(lang, "map.title.todo"),
        Page::Pf => tr(lang, "map.title.pf"),
    }
}

pub const PF_SUBS: usize = 5;

pub fn pf_sub_title(lang: Lang, i: usize) -> &'static str {
    match i {
        0 => tr(lang, "map.title.soil_types"),
        1 => "pH",
        2 => tr(lang, "map.title.nitrogen"),
        3 => tr(lang, "map.title.yield"),
        _ => tr(lang, "map.title.seed_rate"),
    }
}

/// Filtre de couleur des champs pour une page (la page « Points importants » garde les couleurs de culture).
pub fn page_mode(p: Page, pf_sub: usize) -> Mode {
    match p {
        Page::Crops | Page::Points => Mode::Crops,
        Page::Growth => Mode::Growth,
        Page::Soil => Mode::Soil,
        Page::Lands => Mode::Lands,
        Page::Todo => Mode::Todo,
        Page::Pf => match pf_sub {
            0 => Mode::PfSoil,
            1 => Mode::PfPh,
            2 => Mode::PfNitrogen,
            3 => Mode::PfYield,
            _ => Mode::PfSeed,
        },
    }
}

/// Catégories de cultures du panneau. Le jeu affiche une liste à plat ; ce regroupement est le nôtre (agronomie courante), pas celui du jeu.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CropCat {
    Cereals,
    Oilseeds,
    Roots,
    Vegetables,
    Forage,
    Cover,
    Special,
    Other,
}

pub const CROP_CATS: [CropCat; 8] = [CropCat::Cereals, CropCat::Oilseeds, CropCat::Roots, CropCat::Vegetables, CropCat::Forage, CropCat::Cover, CropCat::Special, CropCat::Other];

pub fn crop_cat(key: &str) -> CropCat {
    match key {
        "WHEAT" | "WINTERWHEAT" | "BARLEY" | "WINTERBARLEY" | "OAT" | "RYE" | "TRITICALE" | "SPELT" | "MAIZE" | "SORGHUM" | "RICE" | "RICELONGGRAIN" => CropCat::Cereals,
        "CANOLA" | "SUNFLOWER" | "SOYBEAN" | "MUSTARD" => CropCat::Oilseeds,
        "POTATO" | "SUGARBEET" | "BEETROOT" | "CARROT" | "PARSNIP" => CropCat::Roots,
        "GREENBEAN" | "PEA" | "SPINACH" | "ONION" => CropCat::Vegetables,
        "GRASS" | "MEADOW" | "FIELDGRASS" | "ALFALFA" | "CLOVER" | "SILAGEMAIZE" => CropCat::Forage,
        "OILSEEDRADISH" | "GREENRYE" | "VETCHRYE" | "FLOWERINGCATCHCROP" => CropCat::Cover,
        "GRAPE" | "OLIVE" | "BANANA" | "COFFEECHERRIES" | "COTTON" | "SUGARCANE" | "POPLAR" => CropCat::Special,
        _ => CropCat::Other,
    }
}

pub fn crop_cat_label(lang: Lang, c: CropCat) -> &'static str {
    match c {
        CropCat::Cereals => tr(lang, "map.cat.cereals"),
        CropCat::Oilseeds => tr(lang, "map.cat.oilseeds"),
        CropCat::Roots => tr(lang, "map.cat.roots"),
        CropCat::Vegetables => tr(lang, "map.cat.vegetables"),
        CropCat::Forage => tr(lang, "map.cat.forage"),
        CropCat::Cover => tr(lang, "map.cat.cover"),
        CropCat::Special => tr(lang, "map.cat.special"),
        CropCat::Other => tr(lang, "map.cat.other"),
    }
}

pub fn mode_title(lang: Lang, m: Mode) -> &'static str {
    match m {
        Mode::Crops => tr(lang, "map.title.crops"),
        Mode::Growth => tr(lang, "map.title.growth"),
        Mode::Soil => tr(lang, "map.title.soil"),
        Mode::Lands => tr(lang, "map.title.lands"),
        Mode::Todo => tr(lang, "map.title.todo"),
        Mode::PfSoil => tr(lang, "map.title.soil_types"),
        Mode::PfPh => "pH",
        Mode::PfNitrogen => tr(lang, "map.title.nitrogen"),
        Mode::PfYield => tr(lang, "map.title.yield"),
        Mode::PfSeed => tr(lang, "map.title.seed_rate"),
    }
}

/// Légende du filtre : une ligne par culture présente (triées par nombre de champs) ou, en croissance, les états dans l'ordre du jeu.
/// Culture du catalogue du jeu (toutes celles chargées, présentes sur la carte ou non).
#[derive(Clone, Debug)]
pub struct CatalogCrop {
    pub key: String,
    pub title: String,
    pub engine_color: Option<[f32; 3]>,
}

/// Cultures du catalogue exporté par le mod, dans l'ordre du jeu (c'est l'ordre de sa liste « Types de cultures »).
pub fn catalog_crops(snap: &Snapshot) -> Vec<CatalogCrop> {
    arr(snap.data("catalog"), "fruitTypes")
        .iter()
        .map(|ft| {
            let engine_color = ft.get("mapColor").and_then(|c| c.as_array()).and_then(|c| Some([c.first()?.as_f64()? as f32, c.get(1)?.as_f64()? as f32, c.get(2)?.as_f64()? as f32]));
            CatalogCrop { key: s(ft, "name").to_string(), title: s(ft, "title").to_string(), engine_color }
        })
        .collect()
}

pub fn legend(lang: Lang, mode: Mode, shapes: &[FieldShape], infos: &HashMap<i64, FieldInfo>, include_others: bool, catalog: &[CatalogCrop]) -> Vec<LegendEntry> {
    if !matches!(mode, Mode::Crops | Mode::Growth) {
        return map_layers::legend(lang, mode, shapes, infos, include_others);
    }
    let mut acc: HashMap<String, LegendEntry> = HashMap::new();
    for sh in shapes {
        let info = infos.get(&sh.farmland).cloned().unwrap_or_default();
        if !info.owned && !include_others {
            continue;
        }
        let (key, color) = color_for(mode, &info);
        let label = match mode {
            Mode::Crops => match key.as_str() {
                "" => tr(lang, "map.growth.no_crop").to_string(),
                "?" => tr(lang, "map.growth.unread").to_string(),
                _ => if info.crop_title.is_empty() { key.clone() } else { info.crop_title.clone() },
            },
            Mode::Growth => growth_label(lang, growth_class(&info)).to_string(),
            _ => String::new(),
        };
        let stops = if mode == Mode::Growth && key == "Growing" { growth_stops() } else { Vec::new() };
        let e = acc.entry(key.clone()).or_insert(LegendEntry { key, label, color, count: 0, ha: 0.0, stops });
        e.count += 1;
        e.ha += sh.area_ha;
    }
    let mut out: Vec<LegendEntry> = Vec::new();
    match mode {
        Mode::Growth => {
            for g in GROWTH_ORDER {
                let key = format!("{g:?}");
                match acc.remove(&key) {
                    Some(e) => out.push(e),
                    None if !matches!(g, Growth::Other | Growth::Unsure | Growth::Unknown) => out.push(LegendEntry { key, label: growth_label(lang, g).to_string(), color: growth_color(g, 0.0), count: 0, ha: 0.0, stops: if g == Growth::Growing { growth_stops() } else { Vec::new() } }),
                    None => {}
                }
            }
        }
        Mode::Crops => {
            // comme le jeu : toute la liste des cultures chargées, dans son ordre ; celles qui ne poussent sur aucun champ sont
            // grisées (0) et rangées après celles de la carte. « Sans culture » / « Pas encore lu » en dernier.
            let mut present: Vec<LegendEntry> = Vec::new();
            let mut absent: Vec<LegendEntry> = Vec::new();
            let mut seen_titles: HashSet<String> = HashSet::new();
            for c in catalog {
                match acc.remove(&c.key) {
                    Some(e) => {
                        seen_titles.insert(c.title.clone());
                        present.push(e);
                    }
                    None => {
                        // deux cultures de même nom (herbe / herbe de pré) : une seule ligne grisée
                        if !seen_titles.insert(c.title.clone()) {
                            continue;
                        }
                        let color = measured_crop_color(&c.key).or_else(|| c.engine_color.map(display_color)).unwrap_or_else(|| hashed_color(&c.key));
                        absent.push(LegendEntry { key: c.key.clone(), label: c.title.clone(), color, count: 0, ha: 0.0, stops: Vec::new() });
                    }
                }
            }
            // cultures présentes sur des champs mais absentes du catalogue (ne devrait pas arriver) : en fin de liste, par nombre de champs
            let mut rest: Vec<LegendEntry> = acc.into_values().collect();
            let tail = |k: &str| k.is_empty() || k == "?";
            rest.sort_by(|a, b| tail(&a.key).cmp(&tail(&b.key)).then(b.count.cmp(&a.count)).then(a.label.cmp(&b.label)));
            let (specials, unknown): (Vec<_>, Vec<_>) = rest.into_iter().partition(|e| tail(&e.key));
            out.extend(present);
            out.extend(unknown);
            out.extend(absent);
            out.extend(specials);
        }
        _ => {}
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------
// Repères (véhicules, animaux, production, stockage) et, à défaut de contours, champs en ronds
// ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Marker {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub sub: String,
    pub pos: (f32, f32),
    pub color: Color32,
    /// contrat en cours sur ce champ
    pub ring: bool,
}

/// Repères à dessiner d'après les JSON du mod (fonction pure, testée sur les JSON réels).
/// `field_dots` : dessiner aussi les champs que tu possèdes en ronds (utile seulement sans contours).
#[allow(clippy::too_many_arguments)]
pub fn markers(snap: &Snapshot, lang: Lang, settings: &Settings, ignored: &[String], layers: &Layers, mode: Mode, infos: &HashMap<i64, FieldInfo>, field_dots: bool) -> Vec<Marker> {
    let mut out: Vec<Marker> = Vec::new();
    let xz = |v: &Value| (f(v, "x") as f32, f(v, "z") as f32);

    let contract_fields: HashSet<i64> = list(snap.data("contracts")).iter().filter(|c| b(c, "mine") && !b(c, "finished")).map(|c| f(c, "field") as i64).collect();
    if layers.fields && field_dots {
        // les plantations n'ont pas de position : elles sont dessinées par leur contour, pas par un rond
        for r in fields::build_rows(snap, ignored, settings).into_iter().filter(|r| !r.plantation) {
            let info = infos.get(&(f(r.v, "farmlandId") as i64)).cloned().unwrap_or_default();
            let (_, color) = color_for(mode, &info);
            let ring = layers.contracts && r.id.parse::<i64>().map(|i| contract_fields.contains(&i)).unwrap_or(false);
            let (label, _) = fields::state_style(lang, r.state);
            out.push(Marker { kind: Kind::Field, id: r.id.to_string(), title: trf(lang, "map.field_n", &[("id", &r.id)]), sub: format!("{} · {}", if r.crop.is_empty() { "—" } else { r.crop }, label), pos: xz(r.v), color, ring });
        }
    }

    // positions des bâtiments (placeables) par identifiant et par nom, pour la production et le stockage
    let placeables = arr(snap.data("placeables"), "placeables");
    let by_id: HashMap<&str, (f32, f32)> = placeables.iter().filter(|p| !s(p, "id").is_empty()).map(|p| (s(p, "id"), xz(p))).collect();
    let by_name: HashMap<&str, (f32, f32)> = placeables.iter().map(|p| (s(p, "name"), xz(p))).collect();
    // une sauvegarde donne la position avec l'usine ou le stockage lui-même
    let saved = snap.save.is_some();
    let own = |v: &Value| (saved && v.get("x").is_some()).then(|| xz(v));
    let placed = |v: &&Value| !saved || v.get("x").is_some();

    if layers.storage {
        // bâtiment -> (repère, remplissage affiché)
        let mut seen: HashMap<String, (usize, f64)> = HashMap::new();
        for si in &merged_silos(snap.data("storage")) {
            if s(si, "kind") == "manureHeap" {
                continue;
            }
            let id = s(si, "id").to_string();
            let Some(pos) = own(si).or_else(|| by_id.get(id.as_str()).copied()) else { continue };
            let pct = silo_pct(si);
            let color = match pct {
                Some(p) if p > settings.rules.silo_max => pal().orange,
                _ => pal().green,
            };
            let sub = pct.map(|p| trf(lang, "map.marker.filled", &[("pct", &format!("{p:.0}"))])).unwrap_or_default();
            // plusieurs stockages dans un même bâtiment : un seul repère, le plus rempli
            match seen.get_mut(&id) {
                Some((i, fullest)) => {
                    if pct.unwrap_or(0.0) > *fullest {
                        *fullest = pct.unwrap_or(0.0);
                        out[*i].sub = sub;
                        out[*i].color = color;
                    }
                }
                None => {
                    seen.insert(id.clone(), (out.len(), pct.unwrap_or(0.0)));
                    out.push(Marker { kind: Kind::Storage, id, title: s(si, "name").to_string(), sub, pos, color, ring: false });
                }
            }
        }
    }

    if layers.production {
        for p in list(snap.data("productions")) {
            // par identifiant (deux usines peuvent porter le même nom) ; le nom ne sert que si l'identifiant est inconnu
            let Some(pos) = own(p).or_else(|| by_id.get(s(p, "id")).or_else(|| by_name.get(s(p, "name"))).copied()) else { continue };
            let (label, color) = match productions::site_state(p) {
                productions::Site::Running => (tr(lang, "map.marker.running"), pal().green),
                productions::Site::Blocked => (tr(lang, "map.marker.blocked"), pal().red),
                productions::Site::Idle => (tr(lang, "map.marker.idle"), pal().muted),
                // d'après une sauvegarde seulement
                productions::Site::Unsure => (tr(lang, "source.chain_unsure"), pal().muted),
            };
            out.push(Marker { kind: Kind::Production, id: s(p, "id").to_string(), title: s(p, "name").replace('\u{a0}', " "), sub: label.to_string(), pos, color, ring: false });
        }
    }

    if layers.animals {
        for h in list(snap.data("husbandries")).iter().filter(placed) {
            let count = if saved && h.get("animals").is_none() { String::new() } else { trf(lang, "map.marker.animals", &[("n", &(f(h, "animals") as i64))]) };
            out.push(Marker { kind: Kind::Husbandry, id: s(h, "id").to_string(), title: s(h, "name").to_string(), sub: count, pos: xz(h), color: pal().accent, ring: false });
        }
    }

    if layers.vehicles {
        for v in list(snap.data("vehicles")).iter().filter(placed) {
            // un outil attelé voyage avec son tracteur : pas de repère en double
            if v.get("rootId").and_then(Value::as_str).is_some() {
                continue;
            }
            let st = vehicles::state(v);
            let (label, color) = match st {
                vehicles::St::Driven => (tr(lang, "map.marker.driven"), pal().green),
                vehicles::St::Ai => (tr(lang, "map.marker.ai"), pal().blue),
                vehicles::St::Engine => (tr(lang, "map.marker.engine"), pal().accent),
                vehicles::St::Broken => (tr(lang, "map.marker.broken"), pal().red),
                vehicles::St::Workshop => (tr(lang, "map.marker.workshop"), pal().orange),
                vehicles::St::Contract => (tr(lang, "map.marker.contract"), pal().accent),
                // une sauvegarde ne dit pas quels moteurs tournaient
                vehicles::St::Stopped => (if saved { "" } else { tr(lang, "map.marker.stopped") }, Color32::from_rgb(214, 222, 216)),
            };
            out.push(Marker { kind: Kind::Vehicle, id: s(v, "id").to_string(), title: s(v, "fullName").to_string(), sub: label.to_string(), pos: xz(v), color, ring: false });
        }
    }
    out.sort_by_key(|m| m.kind.prio());
    out
}

/// Limites du monde affichées : la carte entière si on a son fond (`extent` en mètres), sinon l'enveloppe des repères et des champs (+ marge).
fn world_bounds(extent: Option<f32>, markers: &[Marker], shapes: &[FieldShape]) -> Rect {
    if let Some(e) = extent {
        let h = e / 2.0;
        return Rect::from_min_max(Pos2::new(-h, -h), Pos2::new(h, h));
    }
    let (mut x0, mut z0, mut x1, mut z1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for m in markers {
        x0 = x0.min(m.pos.0);
        x1 = x1.max(m.pos.0);
        z0 = z0.min(m.pos.1);
        z1 = z1.max(m.pos.1);
    }
    for sh in shapes {
        x0 = x0.min(sh.bb.0[0]);
        z0 = z0.min(sh.bb.0[1]);
        x1 = x1.max(sh.bb.1[0]);
        z1 = z1.max(sh.bb.1[1]);
    }
    if x0 > x1 {
        return Rect::from_min_max(Pos2::new(-500.0, -500.0), Pos2::new(500.0, 500.0));
    }
    Rect::from_min_max(Pos2::new(x0 - 150.0, z0 - 150.0), Pos2::new(x1 + 150.0, z1 + 150.0))
}

/// Ce que le mod sait de la carte (`farm.json` → `map`) + les dossiers de l'utilisateur.
fn map_hints(snap: &Snapshot, settings: &Settings) -> mapimg::Hints {
    let farm = snap.data("farm");
    let id = farm.get("savegame").map(|g| s(g, "mapId")).unwrap_or("").to_string();
    let m = farm.get("map");
    let text = |k: &str| m.map(|m| s(m, k)).filter(|v| !v.is_empty()).map(str::to_string);
    let dd = settings.resolved_data_dir();
    // …/FarmingSimulator2025/modSettings/FS25_Almanach → …/FarmingSimulator2025
    let docs_root = dd.parent().filter(|p| p.file_name().map(|n| n == "modSettings").unwrap_or(false)).and_then(|p| p.parent()).map(|p| p.to_path_buf());
    mapimg::Hints {
        map_id: id,
        terrain: m.map(|m| f(m, "terrainSize") as f32).filter(|v| *v > 0.0),
        image_path: text("imagePath"),
        mod_file: text("modFile"),
        game_dir: text("gameDir"),
        docs_root,
        typed_game: settings.game_dir.clone(),
        cache_dir: crate::history::base_dir().join("maps"),
        max_side: None,
    }
}

fn no_background_message(loading: bool, why: Option<&mapimg::Missing>, lang: Lang) -> String {
    use mapimg::Missing::*;
    if loading {
        return tr(lang, "map.bg.loading").into();
    }
    match why {
        Some(Dlc) => tr(lang, "map.bg.dlc").into(),
        Some(NoTerrain) => tr(lang, "map.bg.no_terrain").into(),
        Some(Unreadable(e)) => trf(lang, "map.bg.unreadable", &[("error", &crate::i18n::detail(lang, e))]),
        Some(NotFound) => tr(lang, "map.bg.not_found").into(),
        None => tr(lang, "map.bg.none").into(),
    }
}

fn load_art(ctx: &egui::Context, art: &MapArt) -> Option<egui::TextureHandle> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(art.png));
    decoder.set_transformations(png::Transformations::EXPAND); // images à palette -> RVB
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let size = [info.width as usize, info.height as usize];
    let img = match info.color_type {
        png::ColorType::Rgb => egui::ColorImage::from_rgb(size, &buf[..info.buffer_size()]),
        png::ColorType::Rgba => egui::ColorImage::from_rgba_unmultiplied(size, &buf[..info.buffer_size()]),
        _ => return None,
    };
    let opts = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    Some(ctx.load_texture(format!("map_{}", art.id), img, opts))
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Fond des étiquettes et des marqueurs posés sur l'image de la carte : toujours sombre (leur texte est blanc), quel que soit le thème.
const OVERLAY: Color32 = Color32::from_rgb(14, 20, 16);

fn draw_marker(p: &egui::Painter, m: &Marker, c: Pos2, zoom: f32, selected: bool, hovered: bool) {
    let dark = OVERLAY;
    let boost = if hovered || selected { 2.0 } else { 0.0 };
    match m.kind {
        Kind::Field => {
            let r = 9.0 + boost;
            if m.ring {
                p.circle_stroke(c, r + 4.0, egui::Stroke::new(2.0, Color32::WHITE));
            }
            p.circle_filled(c, r, m.color);
            p.circle_stroke(c, r, egui::Stroke::new(1.5, dark));
            let label = m.id.rsplit(' ').next().unwrap_or("");
            p.text(c, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(if label.len() > 2 { 8.5 } else { 10.0 }), dark);
        }
        Kind::Vehicle => {
            let r = 4.5 + boost;
            p.circle_filled(c, r, m.color);
            p.circle_stroke(c, r, egui::Stroke::new(1.2, dark));
        }
        Kind::Husbandry => {
            let r = 7.0 + boost;
            let rect = Rect::from_center_size(c, Vec2::splat(r * 2.0));
            p.rect_filled(rect, 3.0, m.color);
            p.rect_stroke(rect, 3.0, egui::Stroke::new(1.5, dark), egui::StrokeKind::Inside);
        }
        Kind::Production => {
            let r = 9.0 + boost;
            let pts = vec![c + Vec2::new(0.0, -r), c + Vec2::new(r, 0.0), c + Vec2::new(0.0, r), c + Vec2::new(-r, 0.0)];
            p.add(egui::Shape::convex_polygon(pts, m.color, egui::Stroke::new(1.5, dark)));
        }
        Kind::Storage => {
            let r = 6.0 + boost;
            let rect = Rect::from_center_size(c, Vec2::splat(r * 2.0));
            p.rect_filled(rect, 5.0, dark);
            p.rect_stroke(rect, 5.0, egui::Stroke::new(2.5, m.color), egui::StrokeKind::Inside);
        }
    }
    if selected {
        p.circle_stroke(c, 15.0, egui::Stroke::new(2.0, Color32::WHITE));
    }
    // noms visibles quand on est assez près (bâtiments dès 0,9 px/m, véhicules dès 1,6)
    let show_name = match m.kind {
        Kind::Field => false,
        Kind::Vehicle => zoom >= 1.6,
        _ => zoom >= 0.9,
    };
    if show_name || hovered {
        pill(p, c + Vec2::new(12.0, 0.0), &m.title, 11.0, Color32::WHITE);
    }
}

/// Petit texte sur fond sombre translucide, ancré à gauche et centré en hauteur.
fn pill(p: &egui::Painter, at_left_mid: Pos2, text: &str, size: f32, color: Color32) {
    let galley = p.layout_no_wrap(text.to_string(), egui::FontId::proportional(size), color);
    let at = at_left_mid - Vec2::new(0.0, galley.size().y / 2.0);
    p.rect_filled(Rect::from_min_size(at - Vec2::new(3.0, 1.0), galley.size() + Vec2::new(6.0, 2.0)), 3.0, alpha(OVERLAY, 210));
    p.galley(at, galley, color);
}

/// Ligne de légende : case, pastille de couleur, nom, nombre de champs. Un clic coche / décoche.
fn legend_row(ui: &mut egui::Ui, lang: Lang, e: &LegendEntry, hidden: &mut HashSet<String>) {
    let on = !hidden.contains(&e.key);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, pal().panel2);
    }
    let box_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.center().y - 9.0), Vec2::splat(18.0));
    paint_check_box(ui.painter(), box_rect, on, resp.hovered(), true);
    let sw = Rect::from_min_size(Pos2::new(box_rect.right() + 10.0, rect.center().y - 7.0), Vec2::new(22.0, 14.0));
    let mut sw_ui = ui.new_child(egui::UiBuilder::new().max_rect(sw));
    swatch(&mut sw_ui, e.color, &e.stops);
    let faded = e.count == 0 || !on;
    let (at, color) = (Pos2::new(sw.right() + 8.0, rect.center().y), if faded { pal().muted } else { pal().text });
    if layout::tight(ui) {
        // un nom trop long s'abrège avant le nombre de champs
        let name = layout::elided(ui, &e.label, 12.5, color, rect.right() - 36.0 - at.x);
        ui.painter().galley(at - Vec2::new(0.0, name.size().y / 2.0), name, color);
    } else {
        ui.painter().text(at, egui::Align2::LEFT_CENTER, &e.label, egui::FontId::proportional(12.5), color);
    }
    ui.painter().text(Pos2::new(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, e.count.to_string(), egui::FontId::proportional(12.0), mix(pal().muted, pal().text, 0.3));
    if resp.on_hover_text(format!("{} ha", fmt_dec(lang, e.ha as f64, 1))).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        if on {
            hidden.insert(e.key.clone());
        } else {
            hidden.remove(&e.key);
        }
    }
}

/// Titre de groupe (comme « VÉHICULES » / « BÂTIMENTS » du jeu). Avec `state` (Some(true) = tout coché, Some(false) = rien, None = mixte)
/// le titre est cliquable et la case de droite montre l'état du groupe ; renvoie true au clic.
fn group_title(ui: &mut egui::Ui, text: &str, state: Option<Option<bool>>, tip: &str) -> bool {
    ui.add_space(8.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::click());
    let clickable = state.is_some();
    if clickable && resp.hovered() {
        ui.painter().rect_filled(rect, 5.0, pal().panel2);
    }
    ui.painter().text(Pos2::new(rect.left() + 6.0, rect.center().y), egui::Align2::LEFT_CENTER, text.to_uppercase(), egui::FontId::proportional(11.5), if clickable && resp.hovered() { pal().text } else { mix(pal().muted, pal().text, 0.4) });
    if let Some(st) = state {
        let b = Rect::from_center_size(Pos2::new(rect.right() - 16.0, rect.center().y), Vec2::splat(18.0));
        paint_check_box(ui.painter(), b, st == Some(true), resp.hovered(), true);
        if st.is_none() {
            ui.painter().line_segment([b.left_center() + Vec2::new(4.5, 0.0), b.right_center() - Vec2::new(4.5, 0.0)], egui::Stroke::new(2.2, pal().accent));
        }
    }
    ui.painter().line_segment([Pos2::new(rect.left() + 6.0, rect.bottom()), Pos2::new(rect.right() - 6.0, rect.bottom())], egui::Stroke::new(1.0, pal().border));
    ui.add_space(2.0);
    if clickable {
        resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

/// Sélecteur façon jeu : ‹ titre › avec des pastilles de page dessous. `big` = boutons jaunes (page), sinon gris (sous-page).
/// Renvoie true quand l'index change.
fn selector(ui: &mut egui::Ui, id: &str, title: &str, count: usize, idx: &mut usize, big: bool) -> bool {
    let mut changed = false;
    let h = if big { 34.0 } else { 28.0 };
    let r = h / 2.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    let arrow = |ui: &mut egui::Ui, center: Pos2, glyph: &str, key: String| -> bool {
        let area = Rect::from_center_size(center, Vec2::splat(h));
        let resp = ui.interact(area, egui::Id::new(key), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = match (big, resp.hovered()) {
            (true, true) => mix(pal().accent, Color32::WHITE, 0.3),
            (true, false) => pal().accent,
            (false, true) => pal().hover,
            (false, false) => pal().panel2,
        };
        ui.painter().circle_filled(center, r, fill);
        crate::icons::paint(ui, center, glyph, if big { 16.0 } else { 14.0 }, if big { pal().bg } else { pal().text });
        resp.clicked()
    };
    if arrow(ui, Pos2::new(rect.left() + r, rect.center().y), crate::icons::CHEV_LEFT, format!("{id}_prev")) {
        *idx = (*idx + count - 1) % count;
        changed = true;
    }
    if arrow(ui, Pos2::new(rect.right() - r, rect.center().y), crate::icons::CHEV_RIGHT, format!("{id}_next")) {
        *idx = (*idx + 1) % count;
        changed = true;
    }
    let (title, mut size) = (if big { title.to_uppercase() } else { title.to_string() }, if big { 14.5 } else { 13.0 });
    if layout::tight(ui) {
        // le titre tient entre les deux flèches, quitte à être un peu plus petit
        let room = rect.width() - 2.0 * h - 12.0;
        size = (size * room / layout::width_of(ui, &RichText::new(&title).size(size)).max(1.0)).clamp(9.0, size);
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, title, egui::FontId::proportional(size), pal().text);
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let w = count as f32 * 16.0;
        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
        for i in 0..count {
            let (rc, resp) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::click());
            ui.painter().circle_filled(rc.center(), 4.0, if i == *idx { pal().accent } else if resp.hovered() { pal().text } else { pal().faint });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *idx = i;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    changed
}

/// Case à cocher d'une couche de la carte avec, à droite, le symbole qui la représente sur la carte (rond, carré, losange…).
/// `kind` = type de repère ; `outline` = contour coloré (contrats en cours).
fn layer_row(ui: &mut egui::Ui, on: &mut bool, label: &str, kind: Option<Kind>, outline: Option<Color32>) {
    ui.horizontal(|ui| {
        checkbox(ui, on, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 18.0), egui::Sense::hover());
            let m = Marker { kind: kind.unwrap_or(Kind::Field), id: String::new(), title: String::new(), sub: String::new(), pos: (0.0, 0.0), color: pal().green, ring: false };
            match (kind, outline) {
                (Some(k), _) => {
                    let col = match k {
                        Kind::Vehicle => pal().green,
                        Kind::Husbandry => pal().accent,
                        Kind::Production => pal().green,
                        _ => pal().green,
                    };
                    draw_marker(ui.painter(), &Marker { color: col, ..m }, r.center(), 0.0, false, false);
                }
                (None, Some(c)) => {
                    ui.painter().rect_stroke(Rect::from_center_size(r.center(), Vec2::new(18.0, 12.0)), 2.0, egui::Stroke::new(2.5, c), egui::StrokeKind::Inside);
                }
                _ => {}
            }
        });
    });
}

fn swatch(ui: &mut egui::Ui, color: Color32, stops: &[Color32]) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 14.0), egui::Sense::hover());
    // contour clair : les couleurs très sombres du jeu (non possédé, argile limoneuse…) restent visibles sur le fond du panneau
    let edge = egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 60));
    if stops.len() >= 2 {
        // dégradé lisse : un maillage dont les sommets portent les couleurs des paliers (interpolées par le rendu)
        let mut mesh = egui::epaint::Mesh::default();
        let n = stops.len();
        for (k, c) in stops.iter().enumerate() {
            let x = r.left() + r.width() * k as f32 / (n - 1) as f32;
            mesh.colored_vertex(Pos2::new(x, r.top()), *c);
            mesh.colored_vertex(Pos2::new(x, r.bottom()), *c);
            if k > 0 {
                let i = (k as u32 - 1) * 2;
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i + 1, i + 3, i + 2);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    } else {
        ui.painter().rect_filled(r, 3.0, color);
    }
    ui.painter().rect_stroke(r, 3.0, edge, egui::StrokeKind::Inside);
}

// ---------------------------------------------------------------------------------------------------------------------------
// Écran
// ---------------------------------------------------------------------------------------------------------------------------

pub fn show(ui: &mut egui::Ui, snap: &Snapshot, lang: Lang, settings: &Settings, ignored: &[String], st: &mut MapState) -> MapAction {
    let mut act = MapAction::default();
    let save = snap.save.as_deref();
    // une ligne au plus, au-dessus de la carte ; le reste est dans Champs
    let trouble = save.and_then(|save| crate::pages::source::ground_text(lang, &save.ground));
    if let Some((text, fixable)) = trouble {
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(if fixable { pal().orange } else { pal().muted })).wrap());
        ui.add_space(6.0);
    }
    let hints = map_hints(snap, settings);
    let map_id = hints.map_id.as_str();
    if st.tex_map != map_id {
        // autre sauvegarde ouverte entre-temps : on ne garde pas le fond de la carte précédente
        st.tex = None;
        st.tex_failed = false;
        st.loading = None;
        st.art_extent = None;
        st.art_missing = None;
        st.tex_map = map_id.to_string();
        st.fit = true;
    }
    if st.tex.is_none() && st.loading.is_none() && !st.tex_failed && !map_id.is_empty() {
        // limite de la carte graphique : une texture plus grande arrêterait l'application
        st.loading = Some(mapimg::spawn(mapimg::Hints { max_side: Some(ui.ctx().input(|i| i.max_texture_side)), ..hints.clone() }));
    }
    if let Some(rx) = &st.loading {
        use std::sync::mpsc::TryRecvError;
        match rx.try_recv() {
            Ok(Ok(l)) => {
                let img = egui::ColorImage::from_rgb(l.size, &l.rgb);
                let opts = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
                st.tex = Some(ui.ctx().load_texture(format!("map_{map_id}"), img, opts));
                st.art_extent = Some(l.extent);
                st.loading = None;
            }
            Ok(Err(why)) => {
                // lecture impossible : image intégrée à l'exe pour les DLC connus (Catuaí, Kinlaig), sinon quadrillage
                st.loading = None;
                st.tex_failed = true;
                if let Some(a) = map_art(map_id) {
                    st.tex = load_art(ui.ctx(), a);
                    st.art_extent = st.tex.as_ref().map(|_| a.extent);
                }
                if st.tex.is_none() {
                    st.art_missing = Some(why);
                }
            }
            Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(120)),
            Err(TryRecvError::Disconnected) => {
                st.loading = None;
                st.tex_failed = true;
            }
        }
    }
    // l'étendue du fond réellement affiché prime (une image intégrée a la sienne) ; sans fond : la taille exportée par le mod
    let art_extent = st.art_extent.or(hints.terrain).or_else(|| mapimg::known_extent(map_id));
    // contours : relus seulement quand le fichier change
    let key = snap.sections.get("fieldshapes").map(|sec| (sec.seq, snap.sections.get("plantations").map(|p| p.seq).unwrap_or(0), map_id.to_string()));
    if key != st.shapes_key {
        st.shapes = if key.is_some() { parse_shapes(snap.data("fieldshapes"), map_id) } else { Vec::new() };
        if key.is_some() {
            st.shapes.extend(parse_plantations(snap.data("plantations"), snap.data("catalog"), map_id));
        }
        st.shapes_key = key;
    }
    let infos = field_infos(snap);
    let mut infos = infos;
    if let Some((Kind::Field, sel)) = &st.selected {
        if let Some(sh) = st.shapes.iter().find(|sh| sh.id == *sel) {
            if let Some(i) = infos.get_mut(&sh.farmland) {
                i.selected = true;
            }
        }
    }
    // travail le plus urgent par champ (les travaux sont déjà triés par urgence)
    {
        let farmland_of: HashMap<&str, i64> = snap.fields().iter().map(|v| (s(v, "id"), f(v, "farmlandId") as i64)).collect();
        for t in crate::pages::todo::compute(snap, ignored, settings) {
            if let Some(i) = farmland_of.get(t.field.as_str()).and_then(|fid| infos.get_mut(fid)) {
                if i.todo.is_none() {
                    i.todo = Some(t.kind);
                }
            }
        }
    }
    let has_pf = infos.values().any(|i| i.owned && i.pf.is_some());
    let catalog = catalog_crops(snap);
    let has_shapes = !st.shapes.is_empty();
    // d'après une sauvegarde, un champ sans contour n'a pas de position non plus : pas de rond
    let all = markers(snap, lang, settings, ignored, &st.layers, st.mode, &infos, !has_shapes && save.is_none());
    let bounds = world_bounds(art_extent, &all, &st.shapes);
    let contract_fields: HashSet<i64> = list(snap.data("contracts")).iter().filter(|c| b(c, "mine") && !b(c, "finished")).map(|c| f(c, "field") as i64).collect();
    let mode = st.mode;

    // le panneau ne descend pas sous `PANEL_W` ; sous `MAP_MIN`, il passe sous la carte
    let map_w = ui.available_width() - layout::GAP - PANEL_W;
    let ratios = if map_w > 3.0 * PANEL_W { [3.0, 1.0] } else { [map_w, PANEL_W] };
    layout::panes(ui, &ratios, MAP_MIN, |i, ui, stacked| {
        let screen = ui.ctx().content_rect();
        if i == 0 {
            // empilée, la carte laisse voir le haut du panneau : la molette y zoome, il faut de quoi faire défiler la page
            let h = if stacked { (screen.height() * 0.55).max(160.0) } else { (screen.bottom() - ui.cursor().top() - 24.0).max(320.0) };
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click_and_drag());
            st.min_zoom = (rect.width() / bounds.width()).min(rect.height() / bounds.height());
            if st.fit {
                st.zoom = st.min_zoom;
                st.center = bounds.center().to_vec2();
                st.fit = false;
            }
            if resp.double_clicked() {
                st.fit = true;
            }
            if resp.dragged() {
                st.center -= resp.drag_delta() / st.zoom;
            }
            if resp.hovered() {
                let (scroll, pinch, pointer) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
                let factor = (scroll * 0.0016).exp() * pinch;
                if (factor - 1.0).abs() > 1e-4 {
                    // le point sous le curseur reste fixe pendant le zoom
                    let at = pointer.unwrap_or(rect.center());
                    let before = st.center + (at - rect.center()) / st.zoom;
                    st.zoom = (st.zoom * factor).clamp(st.min_zoom, max_zoom(st.min_zoom));
                    st.center = before - (at - rect.center()) / st.zoom;
                    ui.ctx().input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
                }
            }
            st.zoom = st.zoom.clamp(st.min_zoom, max_zoom(st.min_zoom));
            st.center.x = st.center.x.clamp(bounds.min.x, bounds.max.x);
            st.center.y = st.center.y.clamp(bounds.min.y, bounds.max.y);

            let (center, zoom) = (st.center, st.zoom);
            let to_screen = |x: f32, z: f32| rect.center() + Vec2::new((x - center.x) * zoom, (z - center.y) * zoom);
            let to_world = |p: Pos2| -> geom::P { [center.x + (p.x - rect.center().x) / zoom, center.y + (p.y - rect.center().y) / zoom] };
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, mix(pal().bg, Color32::BLACK, 0.25));
            match &st.tex {
                Some(tex) => {
                    let img = Rect::from_min_max(to_screen(bounds.min.x, bounds.min.y), to_screen(bounds.max.x, bounds.max.y));
                    painter.image(tex.id(), img, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    // pas de fond pour cette carte : quadrillage tous les 250 m
                    let grid = egui::Stroke::new(1.0, alpha(pal().border, 160));
                    let mut x = (bounds.min.x / 250.0).floor() * 250.0;
                    while x <= bounds.max.x {
                        painter.line_segment([to_screen(x, bounds.min.y), to_screen(x, bounds.max.y)], grid);
                        x += 250.0;
                    }
                    let mut z = (bounds.min.y / 250.0).floor() * 250.0;
                    while z <= bounds.max.y {
                        painter.line_segment([to_screen(bounds.min.x, z), to_screen(bounds.max.x, z)], grid);
                        z += 250.0;
                    }
                    let msg = no_background_message(st.loading.is_some(), st.art_missing.as_ref(), lang);
                    painter.text(rect.left_top() + Vec2::new(12.0, 12.0), egui::Align2::LEFT_TOP, msg, egui::FontId::proportional(11.0), pal().muted);
                }
            }

            // --- champs : surfaces colorées d'un seul bloc (un mesh), puis contours et numéros
            let visible = |sh: &FieldShape| {
                let a = to_screen(sh.bb.0[0], sh.bb.0[1]);
                let b2 = to_screen(sh.bb.1[0], sh.bb.1[1]);
                rect.intersects(Rect::from_two_pos(a, b2))
            };
            let (show_fields, show_others) = (st.layers.fields, st.layers.others);
            let shown = |info: &FieldInfo| show_fields && (info.owned || show_others);
            let hidden_now = &st.hidden[mode_idx(mode)];
            let mut mesh = egui::epaint::Mesh::default();
            for sh in st.shapes.iter().filter(|sh| visible(sh)) {
                let info = infos.get(&sh.farmland).cloned().unwrap_or_default();
                if !shown(&info) {
                    continue;
                }
                // décoché dans la légende (ou rien à montrer pour ce filtre) : le champ n'a plus de couleur
                let Some((_, base)) = field_style(mode, &info, hidden_now) else { continue };
                // même opacité pour tous : sinon la même couleur paraît différente selon que le champ est à toi ou non
                let col = alpha(base, 215);
                let o = mesh.vertices.len() as u32;
                for p in &sh.verts {
                    mesh.colored_vertex(to_screen(p[0], p[1]), col);
                }
                for t in &sh.tris {
                    mesh.add_triangle(o + t[0], o + t[1], o + t[2]);
                }
            }
            painter.add(egui::Shape::mesh(mesh));

            // champ sous le curseur (les repères passent avant : testés plus bas)
            let pointer = resp.hover_pos();
            let hover_field: Option<usize> = pointer.and_then(|pp| {
                let w = to_world(pp);
                st.shapes.iter().position(|sh| shown(&infos.get(&sh.farmland).cloned().unwrap_or_default()) && sh.contains(w))
            });
            let sel_field = st.selected.as_ref().and_then(|(k, id)| (*k == Kind::Field).then_some(id.clone()));
            let show_contracts = st.layers.contracts;
            // numéros de champ : dessinés après les repères pour rester lisibles quand un véhicule ou un bâtiment est dessus
            let mut labels: Vec<(Pos2, String, bool)> = Vec::new();
            for (si, sh) in st.shapes.iter().enumerate().filter(|(_, sh)| visible(sh)) {
                let info = infos.get(&sh.farmland).cloned().unwrap_or_default();
                if !shown(&info) {
                    continue;
                }
                let is_sel = sel_field.as_deref() == Some(sh.id.as_str());
                let contract = show_contracts && sh.id.parse::<i64>().map(|n| contract_fields.contains(&n)).unwrap_or(false);
                let stroke = if is_sel {
                    egui::Stroke::new(3.0, Color32::WHITE)
                } else if hover_field == Some(si) {
                    egui::Stroke::new(2.0, Color32::WHITE)
                } else if contract {
                    egui::Stroke::new(3.0, pal().accent)
                } else if info.owned {
                    egui::Stroke::new(2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 235))
                } else {
                    egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 90))
                };
                // contour extérieur au trait normal ; trous (poteaux, arbres) plus fins, sans fill : le fond de carte y apparaît
                let hole_stroke = egui::Stroke::new((stroke.width * 0.5).max(0.8), alpha(stroke.color, (stroke.color.a() as f32 * 0.7) as u8));
                for piece in &sh.pieces {
                    painter.add(egui::Shape::closed_line(piece.outer.iter().map(|p| to_screen(p[0], p[1])).collect(), stroke));
                    for h in &piece.holes {
                        painter.add(egui::Shape::closed_line(h.iter().map(|p| to_screen(p[0], p[1])).collect(), hole_stroke));
                    }
                }
                // numéro : posé au centre de la boîte englobante quand le champ est assez grand à l'écran
                let (a, b2) = (to_screen(sh.bb.0[0], sh.bb.0[1]), to_screen(sh.bb.1[0], sh.bb.1[1]));
                let big = (b2.x - a.x).max(b2.y - a.y);
                if big >= 26.0 && rect.contains(a.lerp(b2, 0.5)) {
                    labels.push((a.lerp(b2, 0.5), sh.id.clone(), info.owned));
                }
            }

            // --- repère sous le curseur : le plus prioritaire parmi ceux à moins de 14 px
            let hover_idx = pointer.and_then(|pp| {
                all.iter()
                    .enumerate()
                    .filter_map(|(idx, m)| {
                        let d = to_screen(m.pos.0, m.pos.1).distance(pp);
                        (d <= 14.0).then_some((idx, m.kind.prio(), d))
                    })
                    .max_by(|a, b| a.1.cmp(&b.1).then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)))
                    .map(|t| t.0)
            });
            if resp.clicked() {
                st.selected = match (hover_idx, hover_field) {
                    (Some(idx), _) => Some((all[idx].kind, all[idx].id.clone())),
                    (None, Some(fi)) => Some((Kind::Field, st.shapes[fi].id.clone())),
                    _ => None,
                };
            }
            for (idx, m) in all.iter().enumerate() {
                let c = to_screen(m.pos.0, m.pos.1);
                if rect.expand(20.0).contains(c) {
                    let sel = st.selected.as_ref().map(|(k, id)| *k == m.kind && *id == m.id).unwrap_or(false);
                    draw_marker(&painter, m, c, zoom, sel, hover_idx == Some(idx));
                }
            }
            // numéros de champ par-dessus les repères
            for (c, id, owned) in &labels {
                let galley = painter.layout_no_wrap(id.clone(), egui::FontId::proportional(if *owned { 11.0 } else { 9.5 }), Color32::WHITE);
                let r = Rect::from_center_size(*c, galley.size() + Vec2::new(6.0, 2.0));
                painter.rect_filled(r, 4.0, alpha(OVERLAY, if *owned { 220 } else { 150 }));
                painter.galley(r.min + Vec2::new(3.0, 1.0), galley, Color32::WHITE);
            }
            // infobulle d'un champ (seulement si aucun repère n'est visé)
            if let (None, Some(fi), Some(pp)) = (hover_idx, hover_field, pointer) {
                let sh = &st.shapes[fi];
                let info = infos.get(&sh.farmland).cloned().unwrap_or_default();
                let what = match mode {
                    Mode::Crops => {
                        if !info.known {
                            tr(lang, "map.tip.unread").to_string()
                        } else if info.crop.is_empty() {
                            tr(lang, "map.tip.no_crop").to_string()
                        } else {
                            info.crop_title.clone()
                        }
                    }
                    Mode::Growth => growth_label(lang, growth_class(&info)).to_lowercase(),
                    _ => map_layers::summary(lang, mode, &info),
                };
                let name = trf(lang, if sh.plantation { "map.plantation_n" } else { "map.field_n" }, &[("id", &sh.id)]);
                pill(&painter, pp + Vec2::new(14.0, 18.0), &format!("{name} · {what} · {} ha", fmt_dec(lang, sh.area_ha as f64, 1)), 11.0, Color32::WHITE);
            }
            if hover_idx.is_some() || hover_field.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            } else if resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }

            // échelle (100 m) en bas à gauche
            let len = 100.0 * zoom;
            let base = rect.left_bottom() + Vec2::new(16.0, -16.0);
            let sc = egui::Stroke::new(2.5, Color32::WHITE);
            let shadow = egui::Stroke::new(5.0, Color32::from_rgba_unmultiplied(0, 0, 0, 150));
            painter.line_segment([base, base + Vec2::new(len, 0.0)], shadow);
            painter.line_segment([base, base + Vec2::new(len, 0.0)], sc);
            painter.text(base + Vec2::new(len + 8.0, 0.0), egui::Align2::LEFT_CENTER, "100 m", egui::FontId::proportional(11.0), Color32::WHITE);
            painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal().border), egui::StrokeKind::Inside);
        } else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let h = if stacked { f32::INFINITY } else { (screen.bottom() - ui.cursor().top() - 44.0).max(280.0) };
                egui::ScrollArea::vertical().max_height(h).auto_shrink([false, stacked]).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // --- sélecteur de page (comme le jeu) ; « Agriculture de précision » a en plus un sous-sélecteur
                    let avail = pages(has_pf);
                    st.page = st.page.min(avail.len() - 1);
                    selector(ui, "map_page", page_title(lang, avail[st.page]), avail.len(), &mut st.page, true);
                    let page = avail[st.page];
                    if page == Page::Pf {
                        selector(ui, "map_pf", pf_sub_title(lang, st.pf_sub), PF_SUBS, &mut st.pf_sub, false);
                    }
                    st.mode = page_mode(page, st.pf_sub);
                    let mi = mode_idx(st.mode);
                    let entries: Vec<LegendEntry> = if has_shapes && page != Page::Points { legend(lang, st.mode, &st.shapes, &infos, st.layers.others, &catalog) } else { Vec::new() };
                    // la liste prend la place disponible (le reste du panneau : boutons, zoom, aide, fiche, ~320 px) ; sinon elle défile
                    let list_h = if stacked { 260.0 } else { (h - 330.0).max(220.0) };
                    egui::ScrollArea::vertical().id_salt("map_page").max_height(list_h).auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match page {
                            Page::Crops if has_shapes => {
                                // un titre par catégorie ; cliquer le titre coche / décoche toute la catégorie
                                for cat in CROP_CATS {
                                    let group: Vec<&LegendEntry> = entries.iter().filter(|e| if e.key.is_empty() || e.key == "?" { cat == CropCat::Other } else { crop_cat(&e.key) == cat }).collect();
                                    if group.is_empty() {
                                        continue;
                                    }
                                    let shown_n = group.iter().filter(|e| !st.hidden[mi].contains(&e.key)).count();
                                    let state = if shown_n == group.len() { Some(true) } else if shown_n == 0 { Some(false) } else { None };
                                    let on_map = group.iter().filter(|e| e.count > 0).count();
                                    // « présentes sur la carte / cultures de la catégorie »
                                    let title = format!("{} · {}/{}", crop_cat_label(lang, cat), on_map, group.len());
                                    if group_title(ui, &title, Some(state), tr(lang, "map.group_toggle_tip")) {
                                        if state == Some(true) {
                                            for e in &group {
                                                st.hidden[mi].insert(e.key.clone());
                                            }
                                        } else {
                                            for e in &group {
                                                st.hidden[mi].remove(&e.key);
                                            }
                                        }
                                    }
                                    for e in group {
                                        legend_row(ui, lang, e, &mut st.hidden[mi]);
                                    }
                                }
                            }
                            Page::Growth | Page::Soil | Page::Lands | Page::Todo | Page::Pf if has_shapes => {
                                for e in &entries {
                                    legend_row(ui, lang, e, &mut st.hidden[mi]);
                                }
                            }
                            Page::Points => {
                                // mêmes couches que le jeu : champs, puis véhicules, puis bâtiments
                                let n = |k: Kind| all.iter().filter(|m| m.kind == k).count();
                                let l = &mut st.layers;
                                group_title(ui, tr(lang, "map.layer.fields"), None, "");
                                checkbox(ui, &mut l.fields, tr(lang, "map.layer.fields"));
                                let fields_on = l.fields;
                                ui.add_enabled_ui(fields_on, |ui| {
                                    ui.indent("map_field_opts", |ui| {
                                        checkbox(ui, &mut l.others, tr(lang, "map.layer.others"));
                                        layer_row(ui, &mut l.contracts, tr(lang, "map.layer.contracts"), None, Some(pal().accent));
                                    });
                                });
                                ui.label(muted(tr(lang, "map.layer.colours_note")));
                                group_title(ui, tr(lang, "map.layer.vehicles"), None, "");
                                layer_row(ui, &mut l.vehicles, &format!("{} ({})", tr(lang, "map.layer.vehicles"), n(Kind::Vehicle)), Some(Kind::Vehicle), None);
                                group_title(ui, tr(lang, "map.layer.buildings"), None, "");
                                layer_row(ui, &mut l.production, &format!("{} ({})", tr(lang, "map.layer.productions"), n(Kind::Production)), Some(Kind::Production), None);
                                layer_row(ui, &mut l.animals, &format!("{} ({})", tr(lang, "map.layer.animals"), n(Kind::Husbandry)), Some(Kind::Husbandry), None);
                                layer_row(ui, &mut l.storage, &format!("{} ({})", tr(lang, "map.layer.storage"), n(Kind::Storage)), Some(Kind::Storage), None);
                            }
                            _ => {
                                ui.label(muted(match (save, trouble) {
                                    (None, _) => tr(lang, "map.no_outlines"),
                                    (_, Some((text, _))) => text,
                                    _ => tr(lang, "source.ground_unreadable"),
                                }));
                            }
                        }
                    });
                    if has_shapes && page != Page::Points {
                        ui.add_space(4.0);
                        layout::flow(ui, |ui| {
                            if chip(ui, false, tr(lang, "map.hide_all")).clicked() {
                                st.hidden[mi] = entries.iter().map(|e| e.key.clone()).collect();
                            }
                            if chip(ui, false, tr(lang, "map.show_all")).clicked() {
                                st.hidden[mi].clear();
                            }
                        });
                        if !snap.sections.contains_key("otherfields") {
                            ui.label(muted(tr(lang, "map.note.old_mod")));
                        }
                        // notes de la page : toujours visibles (hors de la liste défilante)
                        match page {
                            Page::Soil => {
                                ui.label(muted(tr(lang, "map.note.soil")));
                                if save.is_none() && !infos.values().any(|i| !i.owned && i.soil.is_some()) {
                                    ui.label(muted(tr(lang, "map.note.soil_others")));
                                }
                            }
                            Page::Pf => {
                                ui.label(muted(tr(lang, if save.is_some_and(|s| s.ground.no_precision) { "source.no_precision" } else { "map.note.pf" })));
                            }
                            _ => {}
                        }
                    }
                    ui.separator();

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if icon_button(ui, crate::icons::ZOOM_OUT, true).on_hover_text(tr(lang, "map.zoom_out")).clicked() {
                            st.zoom = (st.zoom / 1.4).max(st.min_zoom);
                        }
                        if icon_button(ui, crate::icons::ZOOM_IN, true).on_hover_text(tr(lang, "map.zoom_in")).clicked() {
                            st.zoom = (st.zoom * 1.4).min(max_zoom(st.min_zoom));
                        }
                        if icon_button(ui, crate::icons::MAXIMIZE, true).on_hover_text(tr(lang, "map.fit_all")).clicked() {
                            st.fit = true;
                        }
                    });
                    ui.label(muted(tr(lang, "map.controls_help")));
                    ui.separator();

                    // --- fiche de l'objet cliqué
                    let sel_marker = st.selected.as_ref().and_then(|(k, id)| all.iter().find(|m| m.kind == *k && m.id == *id));
                    let sel_shape = st.selected.as_ref().and_then(|(k, id)| if *k == Kind::Field { st.shapes.iter().find(|sh| sh.id == *id) } else { None });
                    if let Some(sh) = sel_shape.filter(|_| sel_marker.is_none()) {
                        let info = infos.get(&sh.farmland).cloned().unwrap_or_default();
                        ui.label(RichText::new(trf(lang, if sh.plantation { "map.plantation_n" } else { "map.field_n" }, &[("id", &sh.id)])).strong());
                        ui.label(muted(tr(lang, if info.owned { "map.info.yours" } else { "map.info.not_yours" })));
                        kv(ui, tr(lang, "map.info.area"), format!("{} ha", fmt_dec(lang, sh.area_ha as f64, 2)), pal().text);
                        if info.known {
                            kv(ui, tr(lang, "map.info.crop"), if info.crop.is_empty() { tr(lang, "map.info.no_crop").to_string() } else { info.crop_title.clone() }, pal().text);
                            let g = growth_class(&info);
                            kv(ui, tr(lang, "map.info.state"), growth_label(lang, g), growth_color(g, (info.gs / info.gmax) as f32));
                            if g == Growth::Growing {
                                kv(ui, tr(lang, "map.title.growth"), format!("{:.0}{pc}", (info.gs / info.gmax * 100.0).clamp(0.0, 100.0), pc = percent(lang)), pal().text);
                            }
                        } else {
                            ui.label(muted(tr(lang, if save.is_some() { "source.field_unknown" } else { "map.info.not_read" })));
                        }
                        if info.owned && primary_button(ui, tr(lang, "map.open.fields")).clicked() {
                            act.go = Some(("fields", sh.id.clone()));
                        }
                    } else {
                        match sel_marker {
                            None => {
                                ui.label(muted(tr(lang, "map.info.click_hint")));
                            }
                            Some(m) => {
                                ui.horizontal(|ui| {
                                    dot(ui, m.color);
                                    let title = RichText::new(&m.title).strong();
                                    if layout::tight(ui) {
                                        ui.add(egui::Label::new(title).wrap());
                                    } else {
                                        ui.label(title);
                                    }
                                });
                                if !m.sub.is_empty() {
                                    ui.label(muted(&m.sub));
                                }
                                ui.add_space(4.0);
                                match m.kind {
                                    Kind::Field => {
                                        if let Some(r) = fields::build_rows(snap, ignored, settings).into_iter().find(|r| r.id == m.id) {
                                            kv(ui, tr(lang, "map.info.area"), format!("{} ha", fmt_dec(lang, r.area, 2)), pal().text);
                                            if r.ready {
                                                kv(ui, tr(lang, "map.info.harvest"), tr(lang, "map.info.ready"), pal().green);
                                            } else if !r.empty {
                                                kv(ui, tr(lang, "map.title.growth"), format!("{:.0}{pc}", (r.gs / r.gmax * 100.0).clamp(0.0, 100.0), pc = percent(lang)), pal().text);
                                            }
                                            if m.ring {
                                                kv(ui, tr(lang, "map.info.contract"), tr(lang, "map.info.active"), pal().accent);
                                            }
                                        }
                                    }
                                    Kind::Vehicle => {
                                        if let Some(v) = list(snap.data("vehicles")).iter().find(|v| s(v, "id") == m.id) {
                                            if let Some(fr_) = vehicles::diesel_frac(v) {
                                                kv(ui, tr(lang, "map.info.diesel"), format!("{:.0}{pc}", fr_ * 100.0, pc = percent(lang)), if fr_ * 100.0 < vehicles::FUEL_LOW { pal().orange } else { pal().text });
                                            }
                                            kv(ui, tr(lang, "map.info.condition"), vehicles::pct_text(lang, vehicles::condition_known(v), 0), if vehicles::condition_low(v) { pal().orange } else { pal().text });
                                            let value = if save.is_some() && v.get("sellValue").is_none() { "—".into() } else { format!("{} €", fmt_int(lang, f(v, "sellValue"))) };
                                            kv(ui, tr(lang, "map.info.value"), value, pal().text);
                                        }
                                    }
                                    _ => {}
                                }
                                ui.add_space(6.0);
                                let label = match m.kind {
                                    Kind::Field => tr(lang, "map.open.fields"),
                                    Kind::Vehicle => tr(lang, "map.open.vehicles"),
                                    Kind::Husbandry => tr(lang, "map.open.animals"),
                                    Kind::Production => tr(lang, "map.open.productions"),
                                    Kind::Storage => tr(lang, "map.open.storage"),
                                };
                                if button(ui, label).clicked() {
                                    act.go = Some((m.kind.page(), m.id.clone()));
                                }
                            }
                        }
                    }
                });
            });
        }
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snap_from(dir: &std::ffi::OsStr) -> Shared {
        let snap: Shared = std::sync::Arc::new(std::sync::RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        snap
    }

    /// Deux usines de même nom : chacune à sa place ; plusieurs stockages dans un bâtiment : le plus rempli (85 % devant 9 %).
    #[test]
    fn markers_use_ids_and_compare_numbers() {
        let mut snap = Snapshot::default();
        for (name, data) in [
            ("placeables", json!({"placeables": [{"id": "a", "name": "Moulin", "x": 10.0, "z": 20.0}, {"id": "b", "name": "Moulin", "x": 300.0, "z": 400.0}, {"id": "s", "name": "Silo", "x": 1.0, "z": 2.0}]})),
            ("productions", json!([{"id": "a", "name": "Moulin"}, {"id": "b", "name": "Moulin"}, {"id": "", "name": "Silo"}])),
            ("storage", json!({"silos": [
                {"id": "s", "kind": "silo", "name": "Silo", "capacity": 100.0, "contents": [{"fillType": "WHEAT", "level": 85.0}]},
                {"id": "s", "kind": "siloExtension", "name": "Silo", "capacity": 100.0, "contents": [{"fillType": "WHEAT", "level": 9.0}]}]})),
        ] {
            snap.sections.insert(name.into(), std::sync::Arc::new(crate::data::parse_section(&json!({"seq": 1, "data": data}).to_string(), std::time::SystemTime::now()).unwrap()));
        }
        let ms = markers(&snap, Lang::Fr, &Settings::default(), &[], &Layers::default(), Mode::Crops, &HashMap::new(), false);
        let prod: Vec<(f32, f32)> = ms.iter().filter(|m| m.kind == Kind::Production).map(|m| m.pos).collect();
        assert_eq!(prod, vec![(10.0, 20.0), (300.0, 400.0), (1.0, 2.0)], "sans identifiant : repli sur le nom");
        let st: Vec<&str> = ms.iter().filter(|m| m.kind == Kind::Storage).map(|m| m.sub.as_str()).collect();
        assert_eq!(st, vec!["rempli à 85 %"]);
    }

    #[test]
    fn zoom_range_is_never_inverted() {
        assert_eq!(max_zoom(0.3), 4.0);
        assert_eq!(max_zoom(5.5), 5.5);
    }

    #[test]
    fn real_markers_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap = snap_from(&dir);
        let g = snap.read().unwrap();
        let infos = field_infos(&g);
        let ms = markers(&g, Lang::Fr, &Settings::default(), &[], &Layers::default(), Mode::Crops, &infos, true);
        let count = |k: Kind| ms.iter().filter(|m| m.kind == k).count();
        println!("champs {} véhicules {} animaux {} production {} stockage {}", count(Kind::Field), count(Kind::Vehicle), count(Kind::Husbandry), count(Kind::Production), count(Kind::Storage));
        assert_eq!(count(Kind::Field), 30);
        assert_eq!(count(Kind::Husbandry), 7);
        assert_eq!(count(Kind::Production), 10, "chaque site de production doit retrouver son bâtiment par le nom");
        assert!(count(Kind::Storage) > 5);
        // tous les repères tombent dans la carte du Mechet (±1 024 m)
        for m in &ms {
            assert!(m.pos.0.abs() <= 1024.0 && m.pos.1.abs() <= 1024.0, "{} hors carte: {:?}", m.title, m.pos);
        }
        // un outil attelé n'a pas de repère propre
        assert!(count(Kind::Vehicle) < list(g.data("vehicles")).len());
        // avec contours, les champs ne sont plus dessinés en ronds
        let none = markers(&g, Lang::Fr, &Settings::default(), &[], &Layers::default(), Mode::Crops, &infos, false);
        assert_eq!(none.iter().filter(|m| m.kind == Kind::Field).count(), 0);
    }

    #[test]
    fn real_field_states_and_legends_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap = snap_from(&dir);
        let g = snap.read().unwrap();
        let infos = field_infos(&g);
        // les champs de `fields` sont tous à toi ; d'autres parcelles possédées (sans culture exportée) peuvent s'y ajouter
        let n_fields = list(g.data("fields")).len();
        assert!(n_fields > 0 && infos.values().filter(|i| i.owned).count() >= n_fields);
        // formes synthétiques : un carré de 100 m autour de chaque champ possédé
        let shapes: Vec<FieldShape> = list(g.data("fields"))
            .iter()
            .map(|v| {
                let (x, z) = (f(v, "x") as f32, f(v, "z") as f32);
                let poly = vec![[x - 50.0, z - 50.0], [x + 50.0, z - 50.0], [x + 50.0, z + 50.0], [x - 50.0, z + 50.0]];
                FieldShape::build(f(v, "farmlandId") as i64, s(v, "id"), f(v, "areaHa") as f32, &poly).unwrap()
            })
            .collect();
        for mode in MODES {
            let lg = legend(Lang::Fr, mode, &shapes, &infos, true, &catalog_crops(&g));
            println!("{:?} : {}", mode, lg.iter().map(|e| format!("{} {}", e.label, e.count)).collect::<Vec<_>>().join(" · "));
            let total = lg.iter().map(|e| e.count).sum::<usize>();
            match mode {
                // Sol : un champ compte dans chacune de ses conditions (≥ nombre de champs) ; PF ne colore que les champs possédés
                Mode::Soil => assert!(total >= shapes.len(), "{mode:?} : {total}"),
                _ => assert_eq!(total, shapes.len(), "{mode:?} : chaque champ est dans exactement une entrée de légende"),
            }
        }
    }

    #[test]
    fn real_shapes_if_available() {
        let Some(dir) = crate::data::mechet_test_dir() else { return };
        let snap = snap_from(&dir);
        let g = snap.read().unwrap();
        if !g.sections.contains_key("fieldshapes") {
            return; // jeu de données d'avant le mod 0.4.1
        }
        let map_id = g.data("farm").get("savegame").map(|x| s(x, "mapId")).unwrap_or("");
        let shapes = parse_shapes(g.data("fieldshapes"), map_id);
        let infos = field_infos(&g);
        println!("contours {} / états lus {}", shapes.len(), infos.len());
        assert!(shapes.len() >= 100, "tous les champs de la carte ont un contour");
        // chaque champ : aire remplie = aire de ses contours extérieurs moins celle de ses trous, et aucun triangle ne déborde sur un trou
        let mut with_holes = 0;
        for sh in &shapes {
            let tri: f32 = sh.tris.iter().map(|t| geom::area(&[sh.verts[t[0] as usize], sh.verts[t[1] as usize], sh.verts[t[2] as usize]])).sum();
            let expect: f32 = sh.pieces.iter().map(|p| geom::area(&p.outer) - p.holes.iter().map(|h| geom::area(h)).sum::<f32>()).sum();
            assert!((tri - expect).abs() <= expect * 0.01 + 1.0, "champ {} : remplissage {tri} ≠ surface {expect}", sh.id);
            // l'aire exportée par le jeu confirme que les trous sont bien retirés (écart < 3 %)
            assert!((expect / 10000.0 - sh.area_ha).abs() <= sh.area_ha * 0.03 + 0.02, "champ {} : surface {} ha ≠ jeu {} ha", sh.id, expect / 10000.0, sh.area_ha);
            if sh.pieces.iter().any(|p| !p.holes.is_empty()) {
                with_holes += 1;
            }
            assert!(infos.contains_key(&sh.farmland), "champ {} sans état", sh.id);
        }
        println!("champs avec trous : {with_holes}");
        assert!(with_holes >= 10, "les poteaux doivent être détectés comme trous");
        // les cas signalés par l'auteur : 110 (1 poteau) et 14 (2 poteaux), un seul morceau chacun
        for (id, holes) in [("110", 1usize), ("14", 2usize)] {
            if let Some(sh) = shapes.iter().find(|sh| sh.id == id) {
                assert_eq!(sh.pieces.len(), 1, "champ {id} : un seul contour");
                assert_eq!(sh.pieces[0].holes.len(), holes, "champ {id} : {holes} trou(s)");
            }
        }
        for mode in MODES {
            let lg = legend(Lang::Fr, mode, &shapes, &infos, true, &catalog_crops(&g));
            println!("{:?} : {}", mode, lg.iter().map(|e| format!("{} {}", e.label, e.count)).collect::<Vec<_>>().join(" · "));
            let total = lg.iter().map(|e| e.count).sum::<usize>();
            let owned = shapes.iter().filter(|sh| infos.get(&sh.farmland).map(|i| i.owned).unwrap_or(false)).count();
            match mode {
                Mode::Soil => assert!(total >= shapes.len(), "{mode:?} : {total}"), // un champ compte dans chacune de ses conditions
                Mode::PfSoil | Mode::PfPh | Mode::PfNitrogen | Mode::PfYield | Mode::PfSeed | Mode::Todo => assert_eq!(total, owned, "{mode:?} : seulement tes champs"),
                _ => assert_eq!(total, shapes.len(), "{mode:?}"),
            }
        }
        // la légende « Cultures » reprend toute la liste du jeu (catalogue exporté par le mod), pas seulement les cultures de la carte
        if !catalog_crops(&g).is_empty() {
            let lg = legend(Lang::Fr, Mode::Crops, &shapes, &infos, true, &catalog_crops(&g));
            let titles: HashSet<&str> = lg.iter().map(|e| e.label.as_str()).collect();
            for must in ["Blé de printemps", "Blé d'hiver", "Orge d'hiver", "Triticale", "Épeautre", "Bananes", "Cerises de café", "Raisin", "Olives", "Oignons"] {
                assert!(titles.contains(must), "culture manquante dans la légende : {must}");
            }
            assert!(lg.len() >= 41, "{} lignes", lg.len());
            let n0 = lg.iter().filter(|e| e.count == 0).count();
            println!("légende : {} lignes dont {} absentes de la carte", lg.len(), n0);
        }
    }

    #[test]
    fn every_game_crop_has_a_category() {
        // les 42 cultures du catalogue du Mechet : aucune ne doit tomber dans « Autres »
        let keys = "WHEAT BARLEY CANOLA OAT MAIZE SUNFLOWER SOYBEAN POTATO RICE RICELONGGRAIN SUGARBEET SUGARCANE COTTON SORGHUM GRAPE OLIVE POPLAR BEETROOT CARROT PARSNIP GREENBEAN PEA SPINACH GRASS OILSEEDRADISH MUSTARD SILAGEMAIZE RYE TRITICALE SPELT VETCHRYE GREENRYE FLOWERINGCATCHCROP FIELDGRASS ALFALFA CLOVER WINTERWHEAT WINTERBARLEY MEADOW ONION BANANA COFFEECHERRIES";
        let n = keys.split(' ').count();
        assert_eq!(n, 42);
        for k in keys.split(' ') {
            assert_ne!(crop_cat(k), CropCat::Other, "{k} sans catégorie");
        }
        assert_eq!(crop_cat("FS25_MODCROP"), CropCat::Other);
        assert_eq!(crop_cat("WINTERWHEAT"), crop_cat("WHEAT"));
        assert_eq!(pages(true).len(), 7);
        assert_eq!(pages(false).len(), 6);
        assert_eq!(page_mode(Page::Pf, 1), Mode::PfPh);
        assert_eq!(page_mode(Page::Points, 0), Mode::Crops);
    }

    #[test]
    fn growth_classes_follow_the_game_legend() {
        let mut i = FieldInfo { known: true, owned: true, gmax: 8.0, ..Default::default() };
        assert_eq!(growth_class(&i), Growth::Other);
        i.ground = "STUBBLE_TILLAGE".into();
        assert_eq!(growth_class(&i), Growth::Stubble);
        i.ground = "PLOWED".into();
        assert_eq!(growth_class(&i), Growth::Plowed);
        i.ground = "ROLLED_SEEDBED".into();
        assert_eq!(growth_class(&i), Growth::Seedbed);
        i.crop = "WHEAT".into();
        assert_eq!(growth_class(&i), Growth::Growing);
        i.cut = true;
        assert_eq!(growth_class(&i), Growth::Harvested);
        i.ready = true;
        assert_eq!(growth_class(&i), Growth::Ready, "prêt passe avant récolté");
        i.withered = true;
        assert_eq!(growth_class(&i), Growth::Withered, "fané passe avant tout");
        assert_eq!(growth_class(&FieldInfo::default()), Growth::Unknown);
        // dégradé de croissance : du vert clair au vert foncé
        assert_eq!(growth_color(Growth::Growing, 0.0), rgb(GROW_FROM));
        assert_eq!(growth_color(Growth::Growing, 1.0), rgb(GROW_TO));
        assert_eq!(growth_color(Growth::Ready, 0.5), rgb(0xffab20));
    }

    #[test]
    fn crop_colors_are_distinct_and_stable() {
        let keys = ["WHEAT", "BARLEY", "OAT", "CANOLA", "SUNFLOWER", "MAIZE", "SOYBEAN", "POTATO", "SUGARBEET", "SUGARCANE", "COTTON", "SORGHUM", "GRAPE", "OLIVE", "POPLAR", "GRASS", "ALFALFA", "CLOVER"];
        let cols: HashSet<[u8; 3]> = keys
            .iter()
            .map(|k| {
                let c = crop_color(k);
                [c.r(), c.g(), c.b()]
            })
            .collect();
        assert_eq!(cols.len(), keys.len(), "une couleur par culture");
        assert_eq!(crop_color("FS25_MODCROP_X"), crop_color("FS25_MODCROP_X"));
        assert_ne!(crop_color("FS25_MODCROP_X"), crop_color("FS25_MODCROP_Y"));
    }

    #[test]
    fn engine_colours_are_converted_close_to_the_game_display() {
        // blé : valeur du jeu 0,6172 0,4072 0,0782 -> affiché efc445 (relevé)
        let c = display_color([0.6172, 0.4072, 0.0782]);
        let (r, g, b) = (c.r() as i32, c.g() as i32, c.b() as i32);
        assert!((r - 0xef).abs() <= 12 && (g - 0xc4).abs() <= 12 && (b - 0x45).abs() <= 12, "{r:x} {g:x} {b:x}");
        // herbe : 0,0423 0,1221 0,0252 -> 386525 (relevé)
        let c = display_color([0.0423, 0.1221, 0.0252]);
        assert!((c.g() as i32 - 0x65).abs() <= 12 && (c.r() as i32 - 0x38).abs() <= 12);
        // une culture de mod absente de la table prend la couleur du moteur, pas une teinte au hasard
        let info = FieldInfo { known: true, crop: "MODCROP".into(), engine_color: Some([0.6172, 0.4072, 0.0782]), ..Default::default() };
        assert_eq!(color_for(Mode::Crops, &info).1, display_color([0.6172, 0.4072, 0.0782]));
        let none = FieldInfo { known: true, crop: "MODCROP".into(), ..Default::default() };
        assert_eq!(color_for(Mode::Crops, &none).1, hashed_color("MODCROP"));
        // une culture relevée garde sa couleur relevée même si le moteur en donne une autre
        let known = FieldInfo { known: true, crop: "WHEAT".into(), engine_color: Some([0.0, 0.0, 1.0]), ..Default::default() };
        assert_eq!(color_for(Mode::Crops, &known).1, rgb(0xefc445));
    }

    #[test]
    fn parses_shapes_and_rejects_another_map() {
        let data = json!({"mapId": "A.B", "fields": [
            {"id": "6", "farmlandId": 6, "areaHa": 1.0, "poly": [0, 0, 10, 0, 10, 10, 0, 10, 0, 0]},
            {"id": "7", "farmlandId": 7, "poly": [0, 0, 1, 1]}
        ]});
        let ok = parse_shapes(&data, "A.B");
        assert_eq!(ok.len(), 1, "le point de fermeture répété est retiré, le contour de 2 points est ignoré");
        assert_eq!(ok[0].pieces[0].outer.len(), 4);
        assert_eq!(ok[0].tris.len(), 2);
        assert!(parse_shapes(&data, "OTHER.MAP").is_empty(), "fichier d'une autre carte");
        assert_eq!(parse_shapes(&data, "").len(), 1, "carte inconnue : on garde");
    }

    #[test]
    fn plantations_become_cell_shapes_with_infos() {
        // un bloc de 6×6 cellules de 16 m ; culture 28 (cerises de café) au stade 10 (récolte entre 9 et 10)
        let mut snap = Snapshot::default();
        let put = |snap: &mut Snapshot, name: &str, data: Value| {
            snap.sections.insert(name.to_string(), std::sync::Arc::new(crate::data::Section { seq: 1, wall: String::new(), modified: std::time::SystemTime::now(), game_time: Value::Null, data, session: String::new(), mod_version: String::new(), role: String::new() }));
        };
        let cells: Vec<f64> = (0..6).flat_map(|y| (0..6).flat_map(move |x| [x as f64 * 16.0 + 8.0, y as f64 * 16.0 + 8.0])).collect();
        put(&mut snap, "plantations", json!({"mapId": "M.X", "plantations": [{"farmlandId": 88, "id": "88", "areaHa": 0.05, "fruit": 28, "gs": 10, "step": 16, "cells": cells}, {"farmlandId": 52, "id": "52", "areaHa": 3.0, "fruit": 26, "gs": 3, "step": 16, "cells": [8, 8, 24, 8]}]}));
        put(&mut snap, "catalog", json!({"fruitTypes": [{"index": 26, "name": "MEADOW", "title": "Herbe", "minHarvestState": 3, "maxHarvestState": 4}, {"index": 28, "name": "COFFEECHERRIES", "title": "Cerises de café", "minHarvestState": 9, "maxHarvestState": 10, "witheredState": 13, "cutState": 12}]}));
        put(&mut snap, "farmlands", json!({"farmlands": [{"id": 88, "owned": true}]}));
        let shapes = parse_plantations(snap.data("plantations"), snap.data("catalog"), "M.X");
        assert_eq!(shapes.len(), 1, "l'herbe (culture 26) n'est pas une plantation");
        let sh = &shapes[0];
        assert!(sh.plantation && sh.pieces.len() == 1 && sh.pieces[0].holes.is_empty());
        // contour lissé : à l'intérieur du bloc (0..96 m) et pas plus loin qu'une demi-cellule autour
        assert!(sh.bb.0[0] > -8.0 && sh.bb.0[1] > -8.0 && sh.bb.1[0] < 104.0 && sh.bb.1[1] < 104.0 && sh.bb.1[0] > 88.0);
        assert!(sh.contains([48.0, 48.0]) && !sh.contains([120.0, 48.0]) && !sh.contains([48.0, -20.0]));
        assert!(parse_plantations(snap.data("plantations"), snap.data("catalog"), "AUTRE.CARTE").is_empty(), "fichier d'une autre carte");
        let infos = field_infos(&snap);
        let i = &infos[&88];
        assert!(!infos.contains_key(&52), "pas d'état pour l'herbe");
        assert!(i.known && i.owned && i.ready && !i.withered && i.crop == "COFFEECHERRIES" && i.crop_title == "Cerises de café" && i.gmax == 10.0);
        assert_eq!(growth_class(i), Growth::Ready);
        // sans catalogue : parcelle connue mais culture inconnue, rien ne plante
        snap.sections.remove("catalog");
        assert!(field_infos(&snap)[&88].crop.is_empty());
    }

    /// Vraies plantations (jeu de données avec `plantations.json`) : le lissage garde la surface, un seul morceau par parcelle.
    #[test]
    fn real_plantations_if_available() {
        let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
        let snap = snap_from(&dir);
        let g = snap.read().unwrap();
        if !g.sections.contains_key("plantations") {
            return;
        }
        let map_id = g.data("farm").get("savegame").map(|x| s(x, "mapId")).unwrap_or("");
        let shapes = parse_plantations(g.data("plantations"), g.data("catalog"), map_id);
        for p in arr(g.data("plantations"), "plantations") {
            let Some(sh) = shapes.iter().find(|sh| sh.id == s(p, "id")) else { continue };
            let n = p.get("cells").and_then(Value::as_array).map(|c| c.len() / 2).unwrap_or(0);
            let raster = n as f32 * 256.0;
            let a: f32 = sh.pieces.iter().map(|q| geom::area(&q.outer) - q.holes.iter().map(|h| geom::area(h)).sum::<f32>()).sum();
            let pts: usize = sh.pieces.iter().map(|q| q.outer.len()).sum();
            println!("plantation {} : {} cellules {:.0} m² -> contour {:.0} m² ({} morceau(x), {} trou(s), {} points)", sh.id, n, raster, a, sh.pieces.len(), sh.pieces.iter().map(|q| q.holes.len()).sum::<usize>(), pts);
            // les petits lots épars (< 8 cellules, que le mod ≥ 1.3.2 n'exporte plus) s'amincissent au flou : seul le contrôle des vraies parcelles compte
            if n < 8 {
                continue;
            }
            assert!((a - raster).abs() <= raster * 0.12 + 300.0, "plantation {} : surface lissée {a} loin de {raster}", sh.id);
        }
    }

    #[test]
    fn bounds_and_priorities() {
        let b = world_bounds(Some(2048.0), &[], &[]);
        assert_eq!(b.width(), 2048.0);
        let m = |x: f32, z: f32| Marker { kind: Kind::Field, id: "1".into(), title: "t".into(), sub: String::new(), pos: (x, z), color: pal().green, ring: false };
        let b2 = world_bounds(None, &[m(0.0, 0.0), m(100.0, 300.0)], &[]);
        assert_eq!((b2.min.x, b2.max.y), (-150.0, 450.0));
        assert!(Kind::Vehicle.prio() > Kind::Field.prio());
    }

    #[test]
    fn embedded_maps_decode() {
        assert!(map_art("pdlc_beansAndAlpacasPack.beansAndAlpacasMap").is_some() && map_art("pdlc_highlandsFishingPack.HighlandsFishingMap").is_some() && map_art("FS25_The_Mechet.FS25_Le_Mechet").is_none() && map_art("autre").is_none());
        for art in ARTS {
            let mut dec = png::Decoder::new(std::io::Cursor::new(art.png));
            dec.set_transformations(png::Transformations::EXPAND);
            let mut r = dec.read_info().unwrap();
            // image carrée ; sa résolution n'est pas forcément 1 px/m (Catuaí : 0,654 px/m, la seule image disponible)
            assert_eq!(r.info().width, r.info().height, "{}", art.id);
            assert!(r.info().width >= 1024, "{}", art.id);
            let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
            let info = r.next_frame(&mut buf).unwrap();
            assert!(matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba), "{} : palette non développée", art.id);
        }
    }
}
