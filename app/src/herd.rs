//! Section `husbandries` d'après `placeables.xml` d'une sauvegarde, les fiches des bâtiments et les règles des animaux de la carte,
//! sous la forme de l'export du mod. Ce que les fichiers ne donnent pas est absent. En plus de l'export :
//! - `sheet` et `source` : la fiche du bâtiment manque (`catalog::Missing::code`, titre du mod ou du DLC) ;
//! - `rules` : les règles des animaux de la carte manquent (même code) ; `scaled` : un mod change la consommation ;
//! - `outputs` : un fumier sans `level` a une quantité inconnue (les tas sont dans une carte de hauteurs, pas dans les XML) ;
//!   `atLeast` est alors ce que contient le bâtiment, sans les tas.
use crate::catalog::{Catalog, El, Missing};
use crate::i18n::{tr, trf};
use crate::save::{attr, child, children, clean, document, number, put, usable_id, Cut, Cuts};
use crate::settings::Lang;
use roxmltree::Node;
use serde_json::{json, Map, Value};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Groupes d'animaux gardés par bâtiment (comme le mod).
const MAX_GROUPS: usize = 40;
/// Élevages, et extensions, lus au plus : un fichier abîmé ou piégé ne doit pas bloquer la lecture.
pub const MAX_BARNS: usize = 500;
/// Produits montrés par élevage (une dizaine en vrai), et produits lus par stockage (une cuve ou un silo en accepte parfois une centaine).
const MAX_PRODUCTS: usize = 64;
const MAX_STORED: usize = 1000;
/// Groupes d'aliments d'un type d'animal (moins de 10 en vrai) ; au-delà, les règles d'alimentation de la carte sont refusées.
const MAX_FOOD_GROUPS: usize = 64;
/// Au-delà, une clôture n'est pas mesurée (les vraies ont moins de 100 segments).
const MAX_SEGMENTS: usize = 1000;
/// Portée des extensions quand la fiche ne la donne pas.
const DEFAULT_RADIUS: f64 = 50.0;
/// Animal Food Calculator peut changer la consommation et les places ; il range ses réglages dans la sauvegarde.
const SCALING_MOD: &str = "FS25_AnimalFoodCalculator";

fn round(v: f64, dec: i32) -> f64 {
    let k = 10f64.powi(dec);
    (v * k).round() / k
}

// --- fiche d'un bâtiment ------------------------------------------------------------------------------------------------

/// Ce que la fiche d'un bâtiment dit d'un élevage, ou d'une extension de stockage (cuve à lisier).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Barn {
    pub name: String,
    /// type d'animal (COW, PIG…)
    kind: String,
    base_places: Option<f64>,
    max_places: Option<f64>,
    sqm: Option<f64>,
    food: Option<f64>,
    /// contenance propre par produit
    stocks: BTreeMap<String, f64>,
    water: bool,
    straw: bool,
    slurry: bool,
    /// portée des extensions ; `None` : le bâtiment n'en accepte pas
    radius: Option<f64>,
    /// ce que le bâtiment ajoute à ses voisins, s'il est une extension
    extension: BTreeMap<String, f64>,
}

fn size(el: &El, name: &str) -> Option<f64> {
    el.number(name).filter(|c| (0.0..1e9).contains(c))
}

/// Contenance par produit d'un `<storage>` : une ligne par produit, ou une contenance commune à une liste de produits.
fn storage(el: &El) -> BTreeMap<String, f64> {
    let common = size(el, "capacity");
    let listed = el.attr("fillTypes").unwrap_or("").split_whitespace().filter_map(|t| Some((clean(t).to_uppercase(), common?)));
    let mut out: BTreeMap<String, f64> = listed.take(MAX_STORED).collect();
    out.extend(el.all("capacity").filter_map(|c| Some((clean(c.attr("fillType")?).to_uppercase(), size(c, "capacity")?))).take(MAX_STORED));
    out
}

impl Barn {
    /// Mémoire occupée, à peu près.
    pub fn weight(&self) -> usize {
        size_of::<Barn>() + self.name.len() + self.stocks.keys().chain(self.extension.keys()).map(|p| p.len() + size_of::<(String, f64)>()).sum::<usize>()
    }

    pub fn read(root: &El, name: String) -> Barn {
        let extension = root.at(&["siloExtension", "storage"]).map(storage).unwrap_or_default();
        let Some(h) = root.at(&["husbandry"]) else { return Barn { name, extension, ..Default::default() } };
        let animals = h.at(&["animals"]);
        let places = |key: &str| animals.and_then(|a| size(a, key)).map(f64::floor);
        let station = h.at(&["unloadingStation"]).filter(|s| s.attr("supportsExtension") == Some("true"));
        Barn {
            name,
            kind: clean(animals.and_then(|a| a.attr("type")).unwrap_or("")).to_uppercase(),
            base_places: places("baseMaxNumAnimals"),
            max_places: places("maxNumAnimals"),
            sqm: animals.and_then(|a| size(a, "sqmPerAnimal")),
            food: h.at(&["food"]).and_then(|f| size(f, "capacity")).filter(|c| *c > 0.0),
            stocks: h.at(&["storage"]).map(storage).unwrap_or_default(),
            water: h.at(&["water"]).is_some(),
            straw: h.at(&["straw"]).is_some(),
            slurry: h.at(&["liquidManure"]).is_some(),
            radius: station.map(|s| size(s, "storageRadius").unwrap_or(DEFAULT_RADIUS)),
            extension,
        }
    }

    /// Places du bâtiment : celles de la fiche, plus une par `sqm` mètres carrés de clôture. Règle déduite d'une comparaison avec
    /// l'export du mod, pas du code du jeu ; les chevaux n'en gagnent pas quand la fiche ne donne qu'un maximum.
    fn places(&self, area: Option<f64>, sqm: Option<f64>) -> Option<f64> {
        if self.kind == "HORSE" && self.base_places.is_none() {
            return self.max_places;
        }
        let base = self.base_places.or(self.max_places)?;
        match area? {
            area if area > 0.0 => Some(base + (area / self.sqm.or(sqm).filter(|s| *s > 0.0)?).floor()),
            _ => Some(base),
        }
    }
}

// --- règles des animaux -------------------------------------------------------------------------------------------------

/// Valeur selon l'âge en mois, interpolée entre deux points.
#[derive(Clone, Debug, Default, PartialEq)]
struct Curve(Vec<(f64, f64)>);

impl Curve {
    fn read(el: Option<&El>) -> Curve {
        let mut keys: Vec<(f64, f64)> = el.into_iter().flat_map(|e| e.all("key")).filter_map(|k| Some((k.number("ageMonth")?, k.number("value")?))).collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        Curve(keys)
    }

    /// 0 si la race n'a pas cette courbe : elle ne consomme ou ne produit rien de tel.
    fn at(&self, age: f64) -> f64 {
        let after = self.0.partition_point(|k| k.0 <= age);
        match (after.checked_sub(1).map(|i| self.0[i]), self.0.get(after)) {
            (Some((a, v)), Some((b, w))) => v + (w - v) * (age - a) / (b - a),
            (Some((_, v)), None) => v,
            (None, Some((_, w))) => *w,
            (None, None) => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Breed {
    kind: String,
    /// âge de la reproduction ; `None` : cette race ne se reproduit pas
    adult: Option<f64>,
    price: Curve,
    food: Curve,
    water: Curve,
    straw: Curve,
    manure: Curve,
    slurry: Curve,
}

/// Un groupe d'aliments : ils se remplacent l'un l'autre.
#[derive(Clone, Debug)]
struct Group {
    title: String,
    /// part de la productivité et part du mélange
    weight: f64,
    share: f64,
    products: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct Diet {
    /// tous les groupes mangés en même temps ; sinon l'un après l'autre
    parallel: bool,
    groups: Vec<Group>,
}

#[derive(Clone, Debug, Default)]
pub struct AnimalRules {
    /// pourquoi les races manquent, pourquoi les aliments manquent
    pub animals: Option<Missing>,
    pub food: Option<Missing>,
    breeds: HashMap<String, Breed>,
    /// mètres carrés de pâture par animal, selon le type
    sqm: HashMap<String, f64>,
    diets: HashMap<String, Diet>,
}

impl AnimalRules {
    pub fn read_animals(&mut self, root: &El) {
        for a in root.all("animal") {
            let kind = clean(a.attr("type").unwrap_or("")).to_uppercase();
            self.sqm.extend(a.at(&["pasture"]).and_then(|p| size(p, "sqmPerAnimal")).map(|s| (kind.clone(), s)));
            for b in a.all("subType") {
                let Some(name) = b.attr("subType") else { continue };
                let curve = |path: &[&str]| Curve::read(b.at(path));
                let breed = Breed {
                    kind: kind.clone(),
                    adult: b.at(&["reproduction"]).filter(|r| r.attr("supported") != Some("false")).and_then(|r| r.number("minAgeMonth")).filter(|m| *m > 0.0),
                    price: curve(&["sellPrice"]),
                    food: curve(&["input", "food"]),
                    water: curve(&["input", "water"]),
                    straw: curve(&["input", "straw"]),
                    manure: curve(&["output", "manure"]),
                    slurry: curve(&["output", "liquidManure"]),
                };
                self.breeds.insert(name.to_uppercase(), breed);
            }
        }
    }

    pub fn read_food(&mut self, root: &El, text: &mut dyn FnMut(&str) -> String) {
        for a in root.at(&["animals"]).into_iter().flat_map(|a| a.all("animal")) {
            if a.all("foodGroup").count() > MAX_FOOD_GROUPS {
                self.food = Some(Missing::Unreadable);
                self.diets.clear();
                return;
            }
            let parallel = a.attr("consumptionType").is_some_and(|t| t.eq_ignore_ascii_case("PARALLEL"));
            // le jeu garde ces poids en simple précision, ce qui décide de l'arrondi affiché (0,45 / 1,2 donne 37 %, pas 38)
            let weight = |g: &El, key: &str| g.number(key).filter(|w| (0.0..=1000.0).contains(w)).map(|w| w as f32 as f64);
            let mut groups: Vec<Group> = a
                .all("foodGroup")
                .map(|g| Group {
                    title: text(g.attr("title").unwrap_or("")),
                    weight: weight(g, "productionWeight").unwrap_or(0.0),
                    share: weight(g, "eatWeight").unwrap_or(1.0),
                    products: g.attr("fillTypes").unwrap_or("").split_whitespace().map(str::to_uppercase).collect(),
                })
                .collect();
            if parallel {
                let (weights, shares) = groups.iter().fold((0.0, 0.0), |(w, s), g| (w + g.weight, s + g.share));
                for g in &mut groups {
                    g.weight = if weights > 0.0 { g.weight / weights } else { 0.0 };
                    g.share = if shares > 0.0 { g.share / shares } else { 0.0 };
                }
            }
            self.diets.insert(a.attr("animalType").unwrap_or("").to_uppercase(), Diet { parallel, groups });
        }
    }
}

// --- textes -------------------------------------------------------------------------------------------------------------

/// Produits que l'écran Animaux peut nommer. Les noms du jeu sont dans une archive illisible : ce sont nos traductions.
const PRODUCTS: &[(&str, &str)] = &[
    ("MILK", "animals.product.milk"),
    ("BUFFALOMILK", "animals.product.buffalo_milk"),
    ("GOATMILK", "animals.product.goat_milk"),
    ("MANURE", "animals.product.manure"),
    ("LIQUIDMANURE", "animals.product.slurry"),
    ("FORAGE", "animals.food.forage"),
    ("SILAGE", "animals.food.silage"),
    ("DRYGRASS_WINDROW", "animals.food.hay"),
    ("GRASS_WINDROW", "animals.food.grass"),
    ("PIGFOOD", "animals.product.pig_food"),
    ("WHEAT", "animals.product.wheat"),
    ("BARLEY", "animals.product.barley"),
    ("OAT", "animals.product.oat"),
    ("MAIZE", "animals.product.maize"),
    ("SORGHUM", "animals.product.sorghum"),
    ("SOYBEAN", "animals.product.soybean"),
    ("CANOLA", "animals.product.canola"),
    ("SUNFLOWER", "animals.product.sunflower"),
    ("POTATO", "animals.product.potato"),
    ("SUGARBEET", "animals.product.sugar_beet"),
    ("SUGARBEET_CUT", "animals.product.sugar_beet_cut"),
    ("CARROT", "animals.product.carrot"),
    ("PARSNIP", "animals.product.parsnip"),
    ("BEETROOT", "animals.product.beetroot"),
];

fn product_name(lang: Lang, product: &str) -> String {
    if let Some((_, key)) = PRODUCTS.iter().find(|(p, _)| *p == product) {
        return tr(lang, key).to_string();
    }
    let words = clean(product).replace('_', " ").to_lowercase();
    let mut c = words.chars();
    c.next().map(|first| first.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Type d'animal d'après le nom de la race, quand aucun fichier ne le dit.
fn kind_of(breed: &str) -> &'static str {
    let known = [("COW_", "COW"), ("WATERBUFFALO", "COW"), ("PIG_", "PIG"), ("SHEEP_", "SHEEP"), ("GOAT", "SHEEP"), ("HORSE_", "HORSE"), ("CHICKEN", "CHICKEN"), ("ALPACA", "ALPACA")];
    known.iter().find(|(start, _)| breed.starts_with(start)).map(|(_, kind)| *kind).unwrap_or("")
}

// --- section ------------------------------------------------------------------------------------------------------------

/// Ce que la sauvegarde dit en dehors de `placeables.xml`.
pub struct Context<'a> {
    pub farm: i64,
    pub map_id: &'a str,
    pub days_per_period: f64,
    /// (nom, titre, version) des mods déclarés
    pub mods: &'a [(String, String, String)],
    /// réglages d'Animal Food Calculator, s'ils sont dans la sauvegarde
    pub scaling: Option<&'a str>,
}

impl Context<'_> {
    /// (consommations changées, places changées) par Animal Food Calculator. Des réglages illisibles comptent comme changés.
    fn scaled(&self) -> (bool, bool) {
        let Some(text) = self.scaling.filter(|_| self.mods.iter().any(|(name, ..)| name == SCALING_MOD)) else { return (false, false) };
        let Some(doc) = document(text) else { return (true, true) };
        let root = doc.root_element();
        let off = child(root, "settings").is_some_and(|s| s.attribute("enabled") == Some("false"));
        let places = child(root, "husbandryCapacity").is_some_and(|c| c.children().any(|e| e.is_element()));
        (!off, places)
    }
}

/// Un lot d'animaux de même race et de même âge.
struct Lot<'a, 'i> {
    node: Node<'a, 'i>,
    breed: String,
    count: f64,
    age: f64,
    health: Option<f64>,
}

fn lots<'a, 'i: 'a>(p: Node<'a, 'i>) -> Option<Vec<Lot<'a, 'i>>> {
    let list = child(p, "husbandryAnimals").and_then(|a| child(a, "clusters"));
    list.into_iter()
        .flat_map(|c| children(c, "animal"))
        .map(|a| {
            Some(Lot {
                node: a,
                breed: clean(a.attribute("subType")?).to_uppercase(),
                count: attr(a, "numAnimals").filter(|n| (0.0..=1e6).contains(n))?.floor(),
                age: attr(a, "age").filter(|n| (0.0..=1e5).contains(n))?.floor(),
                health: attr(a, "health").filter(|h| (0.0..=100.0).contains(h)),
            })
        })
        .collect()
}

fn position(p: Node) -> Option<(f64, f64)> {
    let at: Vec<f64> = p.attribute("position")?.split_whitespace().filter_map(number).collect();
    (at.len() == 3).then(|| (at[0], at[2]))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Surface de la clôture enregistrée, refermée entre ses deux bouts. 0 sans clôture ; `None` si elle n'est pas lisible.
fn fenced_area(p: Node) -> Option<f64> {
    let Some(fence) = child(p, "husbandryFence").and_then(|f| child(f, "fence")) else { return Some(0.0) };
    let point = |text: Option<&str>| -> Option<(f64, f64)> {
        let at: Vec<f64> = text?.split_whitespace().filter_map(number).collect();
        (at.len() == 3).then(|| (at[0], at[2]))
    };
    let mut rest: Vec<((f64, f64), (f64, f64))> = children(fence, "segment").take(MAX_SEGMENTS + 1).map(|s| Some((point(s.attribute("start"))?, point(s.attribute("end"))?))).collect::<Option<_>>()?;
    if rest.len() > MAX_SEGMENTS {
        return None;
    }
    if rest.is_empty() {
        return Some(0.0);
    }
    let (first, second) = rest.remove(0);
    let mut ring = vec![first, second];
    // le segment suivant est le plus proche du dernier point ; il peut être enregistré à l'envers
    while !rest.is_empty() {
        let last = ring[ring.len() - 1];
        let gap = |s: &((f64, f64), (f64, f64))| distance(last, s.0).min(distance(last, s.1));
        let next = (0..rest.len()).min_by(|a, b| gap(&rest[*a]).total_cmp(&gap(&rest[*b])))?;
        let (a, b) = rest.remove(next);
        ring.push(if distance(last, a) <= distance(last, b) { b } else { a });
    }
    let doubled: f64 = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    Some(doubled.abs() / 2.0)
}

/// Quantités enregistrées, par produit.
fn levels(node: Option<Node>, item: &'static str, cut: &mut Cuts) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for n in node.into_iter().flat_map(|n| children(n, item)) {
        if let Some((product, level)) = n.attribute("fillType").zip(attr(n, "fillLevel").filter(|l| *l >= 0.0)) {
            let product = clean(product).to_uppercase();
            if out.len() >= MAX_STORED && !out.contains_key(&product) {
                cut.insert(Cut::Products);
                continue;
            }
            *out.entry(product).or_insert(0.0) += level;
        }
    }
    out
}

fn tank(level: Option<f64>, capacity: Option<f64>) -> Map<String, Value> {
    let mut out = Map::new();
    put(&mut out, "level", level.map(|l| round(l, 0)));
    put(&mut out, "capacity", capacity.map(|c| round(c, 0)));
    out
}

fn group(lang: Lang, lot: &Lot, breed: Option<&Breed>) -> Value {
    let mut out = Map::from_iter([("subType".to_string(), lot.breed.as_str().into()), ("animals".to_string(), lot.count.into()), ("age".to_string(), lot.age.into())]);
    put(&mut out, "health", lot.health.map(|h| round(h, 1)));
    put(&mut out, "name", lot.node.attribute("name").map(clean));
    let of = |key: &str| attr(lot.node, key).filter(|v| (0.0..=100.0).contains(v));
    let horse = lot.node.attribute("fitness").is_some();
    // le prix d'un cheval dépend aussi de sa forme et de sa monte : la règle n'est vérifiée qu'en pleine forme et non monté
    if let (Some(b), Some(health)) = (breed.filter(|b| !b.price.0.is_empty()), lot.health) {
        if !horse || (of("fitness") == Some(100.0) && of("riding") == Some(0.0)) {
            out.insert("sellPrice".into(), round(b.price.at(lot.age) * (0.4 + 0.6 * health / 100.0), 0).into());
        }
    }
    let mut infos = Vec::new();
    let mut info = |key: &str, value: Option<f64>| {
        if let Some(v) = value {
            infos.push(json!({"title": tr(lang, key), "ratio": round(v, 3), "text": format!("{}{}", (v * 100.0 + 1e-6).floor(), crate::i18n::percent(lang))}));
        }
    };
    if let Some(adult) = breed.and_then(|b| b.adult) {
        if lot.age < adult {
            info("animals.info.puberty", Some(lot.age / adult));
        } else {
            info("animals.info.reproduction", of("reproduction").map(|r| r / 100.0));
        }
    }
    if horse {
        info("animals.info.clean", of("dirt").map(|d| 1.0 - d / 100.0));
        info("animals.info.fitness", of("fitness").map(|v| v / 100.0));
        info("animals.info.riding", of("riding").map(|v| v / 100.0));
    }
    out.insert("infos".into(), infos.into());
    Value::Object(out)
}

/// Lignes de nourriture : une par groupe d'aliments, puis les produits d'aucun groupe, puis l'herbe du pré.
fn food_rows(lang: Lang, food: &BTreeMap<String, f64>, meadow: Option<Node>, capacity: Option<f64>, diet: Option<&Diet>, cut: &mut Cuts) -> Vec<Value> {
    let percent = |title: &str, weight: f64| format!("{title} ({}%)", round(weight * 100.0, 0));
    let mut rows = Vec::new();
    let mut row = |title: String, value: f64, capacity: Option<f64>| {
        let mut out = Map::from_iter([("title".to_string(), title.into()), ("value".to_string(), value.into())]);
        put(&mut out, "capacity", capacity.map(|c| round(c, 0)));
        rows.push(Value::Object(out));
    };
    let groups = diet.map(|d| d.groups.as_slice()).unwrap_or(&[]);
    for g in groups {
        row(percent(&g.title, g.weight), g.products.iter().filter_map(|p| food.get(p)).fold(0.0, |a, v| a + v), capacity);
    }
    for (n, (product, level)) in food.iter().filter(|(p, l)| **l > 0.0 && !groups.iter().any(|g| g.products.contains(p))).enumerate() {
        if n == MAX_PRODUCTS {
            cut.insert(Cut::Products);
            break;
        }
        row(product_name(lang, product), *level, capacity);
    }
    for f in meadow.into_iter().flat_map(|m| children(m, "fillType")).take(4) {
        let Some(level) = attr(f, "fillLevel") else { continue };
        let eaten = f.attribute("name").and_then(|n| groups.iter().find(|g| g.products.iter().any(|p| p.eq_ignore_ascii_case(n))));
        let title = tr(lang, "animals.food.meadow");
        row(eaten.map(|g| percent(title, g.weight)).unwrap_or(title.into()), level, attr(f, "capacity"));
    }
    rows
}

/// Une cuve ou un tas de fumier qui agrandit les élevages voisins.
struct Extension<'a, 'i> {
    node: Node<'a, 'i>,
    at: Option<(f64, f64)>,
    /// lu une seule fois, pour le premier élevage à sa portée ; `None` : un tas, dont la quantité est inconnue
    tank: OnceCell<Option<Tank>>,
}

struct Tank {
    stored: BTreeMap<String, f64>,
    /// place ajoutée par produit ; `None` : fiche illisible
    adds: Option<BTreeMap<String, f64>>,
}

impl Extension<'_, '_> {
    fn tank(&self, catalog: &mut Catalog, cut: &mut Cuts) -> Option<&Tank> {
        let read = || {
            let extension = child(self.node, "siloExtension")?;
            let adds = self.node.attribute("filename").and_then(|f| catalog.barn(f).ok()).map(|b| b.extension.clone()).filter(|e| !e.is_empty());
            Some(Tank { stored: levels(Some(extension), "node", cut), adds })
        };
        self.tank.get_or_init(read).as_ref()
    }
}

/// Ce qui est commun à tous les bâtiments de la ferme.
struct Farm<'a, 'i> {
    extensions: Vec<Extension<'a, 'i>>,
    days_per_period: f64,
    /// (consommations, places) changées par un mod
    scaled: (bool, bool),
    titles: HashMap<String, String>,
    rules: std::sync::Arc<AnimalRules>,
}

fn husbandry(p: Node, farm: &Farm, catalog: &mut Catalog, cut: &mut Cuts) -> Option<Value> {
    let lang = catalog.lang();
    let (id, file) = (p.attribute("uniqueId")?, p.attribute("filename")?);
    let state = child(p, "husbandry")?;
    let mut out = Map::from_iter([("id".to_string(), id.into())]);

    let sheet = catalog.barn(file);
    let renamed = p.attribute("name").map(clean).filter(|n| !n.is_empty());
    match &sheet {
        Ok(b) => {
            let stem = file.rsplit(['/', '\\']).next().unwrap_or(file);
            let name = renamed.or_else(|| Some(b.name.clone()).filter(|n| !n.is_empty()));
            out.insert("name".into(), name.unwrap_or_else(|| clean(stem.strip_suffix(".xml").unwrap_or(stem))).into());
        }
        Err(why) => {
            out.insert("sheet".into(), why.code().into());
            let stem = file.rsplit(['/', '\\']).next().unwrap_or(file);
            let key = match why {
                Missing::Dlc => "source.vehicle_dlc",
                Missing::NoMod => "source.vehicle_no_mod",
                _ => "source.vehicle_no_sheet",
            };
            let unnamed = trf(lang, key, &[("file", &clean(stem.strip_suffix(".xml").unwrap_or(stem)))]);
            out.insert("name".into(), renamed.unwrap_or(unnamed).into());
            let source = p.attribute("modName").map(str::to_string).or_else(|| Some(file.strip_prefix("$moddir$")?.split_once('/')?.0.to_string()));
            put(&mut out, "source", source.map(|n| farm.titles.get(&n.to_lowercase()).cloned().unwrap_or_else(|| clean(&n))));
        }
    }
    let known = sheet.is_ok();
    let barn = sheet.unwrap_or_default();
    let rules = &farm.rules;

    let here = position(p);
    if let Some((x, z)) = here {
        out.insert("x".into(), round(x, 1).into());
        out.insert("z".into(), round(z, 1).into());
    }

    // --- animaux ---
    let lots = lots(p);
    let breed = |l: &Lot| rules.breeds.get(&l.breed);
    let kind = match (barn.kind.as_str(), lots.iter().flatten().next()) {
        ("", Some(l)) => breed(l).map(|b| b.kind.clone()).unwrap_or_else(|| kind_of(&l.breed).into()),
        (kind, _) => kind.to_string(),
    };
    out.insert("animalType".into(), if kind.is_empty() { "UNKNOWN" } else { kind.as_str() }.into());
    if let Some(lots) = &lots {
        let total = lots.iter().fold(0.0, |n, l| n + l.count);
        out.insert("animals".into(), total.into());
        let sum: Option<f64> = lots.iter().map(|l| Some(l.health? * l.count)).sum();
        put(&mut out, "health", sum.filter(|_| total > 0.0).map(|s| round(s / total, 1)));
        out.insert("clusters".into(), lots.iter().take(MAX_GROUPS).map(|l| group(lang, l, breed(l))).collect::<Vec<_>>().into());
        put(&mut out, "moreGroups", lots.len().checked_sub(MAX_GROUPS).filter(|n| *n > 0));
    }
    if !farm.scaled.1 {
        put(&mut out, "maxAnimals", barn.places(fenced_area(p), rules.sqm.get(&kind).copied()));
    }
    let factor = attr(state, "globalProductionFactor").zip(attr(state, "productionFactor")).map(|(a, b)| a * b * 100.0);
    put(&mut out, "productivity", factor.filter(|f| (0.0..=1000.0).contains(f)).map(|f| round(f, 1)));

    // --- nourriture ---
    // le jeu n'écrit rien pour une mangeoire vide : 0, si la fiche dit qu'il y en a une
    let saved_food = child(p, "husbandryFood");
    let food = levels(saved_food, "fillLevel", cut);
    let diet = rules.diets.get(&kind);
    if saved_food.is_some() || barn.food.is_some() {
        out.insert("foodTotal".into(), food.values().fold(0.0, |a, v| a + v).into());
        put(&mut out, "foodCapacity", barn.food);
        out.insert("food".into(), food_rows(lang, &food, child(p, "husbandryMeadow"), barn.food, diet, cut).into());
    }
    if let Some(d) = diet {
        let groups: Vec<Value> = d.groups.iter().map(|g| json!({"eatWeight": round(g.share, 4), "productionWeight": round(g.weight, 4)})).collect();
        out.insert("foodRules".into(), json!({"consumptionType": if d.parallel { "2" } else { "1" }, "groups": groups}));
    }

    // --- stocks du bâtiment et de ses extensions ---
    let inside = levels(child(state, "storage"), "node", cut);
    let mut held = inside.clone();
    let mut capacity: BTreeMap<String, Option<f64>> = barn.stocks.iter().map(|(p, c)| (p.clone(), Some(*c))).collect();
    let near = |other: &Extension| -> Option<bool> { Some(distance(other.at?, here?) <= barn.radius?) };
    // sans fiche, on ne sait pas quels voisins comptent
    let mut heap = child(p, "manureHeap").is_some() || !known;
    for other in farm.extensions.iter().filter(|o| near(o) == Some(true)) {
        let Some(Tank { stored, adds }) = other.tank(catalog, cut) else {
            heap = true;
            continue;
        };
        // fiche illisible : ce qu'elle contient se lit, pas la place qu'elle ajoute. Vide, c'est peut-être une cuve à lisier.
        let unsure: Vec<&str> = if stored.is_empty() { vec!["LIQUIDMANURE"] } else { stored.keys().map(String::as_str).collect() };
        for (product, room) in &mut capacity {
            match adds {
                Some(adds) => *room = room.map(|r| r + adds.get(product).copied().unwrap_or(0.0)),
                None if unsure.contains(&product.as_str()) => *room = None,
                None => {}
            }
        }
        for (product, level) in stored.iter().filter(|(p, _)| capacity.contains_key(*p)) {
            *held.entry(product.clone()).or_insert(0.0) += level;
        }
    }
    // un produit sans place n'est pas stocké ici
    capacity.retain(|_, room| *room != Some(0.0));
    let straw = barn.straw || inside.contains_key("STRAW");
    let mut products: BTreeSet<String> = capacity.keys().cloned().collect();
    products.extend(held.iter().filter(|(_, l)| **l > 0.0).map(|(p, _)| p.clone()));
    if straw && heap {
        products.insert("MANURE".into());
    }
    if products.len() > MAX_PRODUCTS {
        cut.insert(Cut::Products);
    }
    let stock = |product: &str| {
        let room = capacity.get(product).copied().flatten();
        // absent de la sauvegarde : vide, si la fiche dit que ce produit se stocke ici
        tank(held.get(product).copied().or(capacity.get(product).map(|_| 0.0)), room)
    };
    let mut outputs = Vec::new();
    for product in products.iter().take(MAX_PRODUCTS) {
        match product.as_str() {
            "WATER" => put(&mut out, "water", Some(Value::Object(stock(product)))),
            "STRAW" => put(&mut out, "straw", Some(Value::Object(stock(product)))),
            _ => {
                let partial = (product == "MANURE" && heap) || (product == "LIQUIDMANURE" && !known);
                let mut row = if partial { Map::new() } else { stock(product) };
                if partial {
                    put(&mut row, "atLeast", inside.get(product).filter(|l| **l > 0.0).map(|l| round(*l, 0)));
                }
                row.insert("fillType".into(), product.as_str().into());
                row.insert("title".into(), product_name(lang, product).into());
                outputs.push(Value::Object(row));
            }
        }
    }
    out.insert("outputs".into(), outputs.into());

    // --- débits par jour de jeu ---
    let per_day = |curve: fn(&Breed) -> &Curve| -> Option<f64> {
        let lots = lots.as_ref()?;
        if farm.scaled.0 && !lots.is_empty() {
            return None;
        }
        let total: Option<f64> = lots.iter().map(|l| Some(curve(breed(l)?).at(l.age) * l.count)).sum();
        Some(round(total? / farm.days_per_period, 0))
    };
    let slurry = barn.slurry || barn.stocks.contains_key("LIQUIDMANURE") || inside.contains_key("LIQUIDMANURE");
    put(&mut out, "foodPerDay", per_day(|b| &b.food));
    if barn.water || inside.contains_key("WATER") {
        put(&mut out, "waterPerDay", per_day(|b| &b.water));
    }
    if straw {
        put(&mut out, "strawPerDay", per_day(|b| &b.straw));
        put(&mut out, "manurePerDay", per_day(|b| &b.manure));
    }
    if slurry {
        put(&mut out, "slurryPerDay", per_day(|b| &b.slurry));
    }

    if let Some(why) = rules.animals.or(rules.food) {
        out.insert("rules".into(), why.code().into());
    }
    if farm.scaled.0 || (farm.scaled.1 && known) {
        out.insert("scaled".into(), true.into());
    }
    Some(Value::Object(out))
}

/// Les élevages de la ferme. `None` si `placeables.xml` est illisible. `cut` reçoit les listes coupées.
pub fn section(text: &str, ctx: &Context, catalog: &mut Catalog, cut: &mut Cuts) -> Option<Value> {
    let doc = document(text).filter(|d| d.root_element().has_tag_name("placeables"))?;
    let placeables: Vec<Node> = children(doc.root_element(), "placeable").filter(|p| attr(*p, "farmId") == Some(ctx.farm as f64)).collect();
    catalog.begin(ctx.mods.iter().map(|(name, ..)| name.as_str()));
    let (mut herds, mut others): (Vec<Node>, Vec<Node>) = placeables.into_iter().partition(|p| child(*p, "husbandry").is_some());
    others.retain(|p| child(*p, "siloExtension").or(child(*p, "manureHeap")).is_some());
    let found = herds.len();
    herds.retain(|p| p.attribute("uniqueId").is_none_or(usable_id));
    if herds.len() < found || herds.len() > MAX_BARNS || others.len() > MAX_BARNS {
        cut.insert(Cut::Barns);
    }
    let farm = Farm {
        extensions: others.into_iter().take(MAX_BARNS).map(|node| Extension { node, at: position(node), tank: OnceCell::new() }).collect(),
        days_per_period: ctx.days_per_period.max(1.0),
        scaled: ctx.scaled(),
        titles: ctx.mods.iter().filter(|(_, title, _)| !title.is_empty()).map(|(name, title, _)| (name.to_lowercase(), title.clone())).collect(),
        // sans élevage, pas besoin d'ouvrir la carte
        rules: if herds.is_empty() { Default::default() } else { catalog.animal_rules(ctx.map_id) },
    };
    let list: Vec<Value> = herds.into_iter().take(MAX_BARNS).filter_map(|p| husbandry(p, &farm, catalog, cut)).collect();
    catalog.end();
    Some(list.into())
}

#[cfg(test)]
#[path = "herd_test.rs"]
pub mod tests;
