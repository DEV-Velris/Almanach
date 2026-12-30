//! Sections `productions` et `storage` d'après une sauvegarde (`placeables.xml`, `vehicles.xml` pour les palettes, `items.xml` pour
//! les balles au sol) et les fiches des bâtiments, sous la forme de l'export du mod. Ce que les fichiers ne donnent pas est absent.
//! En plus de l'export :
//! - `sheet` et `source` : la fiche du bâtiment manque (voir `herd::identity`) ; ses capacités et ses recettes sont alors inconnues,
//!   et `stocks` liste ce qu'une usine contient sans dire si c'est une entrée ou une sortie ;
//! - chaîne `status: "unsure"` : activée, sans qu'on puisse dire si elle tourne ;
//! - `unknown` : contenu inconnu (un tas de fumier est dans une carte de hauteurs, pas dans les XML) ;
//! - `unread` : objets d'un entrepôt dont le contenu n'est pas reconnu.
//!
//! L'état des chaînes n'est pas dans la sauvegarde. Il est recalculé : une chaîne activée tourne s'il y a de quoi tenir une minute de
//! jeu, en entrée et en place de sortie. Règle vérifiée contre l'export du mod sur des chaînes en marche ou désactivées seulement :
//! aucune chaîne bloquée n'a pu être comparée.
use crate::catalog::{Catalog, El};
use crate::herd::{identity, levels, round, size};
use crate::i18n::tr;
use crate::products;
use crate::save::{attr, child, children, clean, document, put, usable_id, Cut, Cuts};
use roxmltree::Node;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Bâtiments d'une ferme examinés, et lignes montrées par écran (245 et 35 dans une grande partie) : un fichier abîmé ou piégé ne
/// doit pas bloquer la lecture.
pub const MAX_BUILDINGS: usize = 5000;
pub const MAX_ROWS: usize = 1000;
/// Chaînes d'une usine (moins de 30 en vrai), matières d'une chaîne, produits d'un stockage, lots d'un entrepôt.
const MAX_CHAINS: usize = 100;
const MAX_INGREDIENTS: usize = 32;
const MAX_PRODUCTS: usize = 256;
const MAX_LOTS: usize = 500;
/// Chaînes et matières de toutes les usines réunies (quelques centaines en vrai) : chaque usine reste sous ses bornes, pas leur produit.
const MAX_CHAIN_ROWS: usize = 100_000;
/// Mods dont on lit les noms de produits, parmi ceux des bâtiments et des palettes.
const MAX_MODS: usize = 64;
/// Places d'un entrepôt quand la fiche n'en donne pas : la valeur du jeu, retrouvée dans l'export du mod.
const DEFAULT_PLACES: f64 = 250.0;

// --- fiche d'un bâtiment ------------------------------------------------------------------------------------------------

/// Contenance : commune à tous les produits, ou propre à certains.
#[derive(Clone, Debug, Default, PartialEq)]
struct Store {
    common: Option<f64>,
    each: BTreeMap<String, f64>,
}

impl Store {
    fn read(el: &El) -> Store {
        let each = el.all("capacity").filter_map(|c| Some((product(c.attr("fillType")?), size(c, "capacity")?))).take(MAX_PRODUCTS).collect();
        Store { common: size(el, "capacity"), each }
    }

    fn of(&self, product: &str) -> Option<f64> {
        self.each.get(product).copied().or(self.common)
    }

    /// Celle du stockage entier : la plus grande de ses contenances propres, comme le mod.
    fn whole(&self) -> Option<f64> {
        self.each.values().copied().reduce(f64::max).or(self.common)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Recipe {
    id: String,
    name: String,
    cycles_per_hour: Option<f64>,
    cost_per_hour: Option<f64>,
    /// (produit, quantité par cycle)
    inputs: Vec<(String, f64)>,
    outputs: Vec<(String, f64)>,
    /// sorties vendues sans passer par le stock (électricité d'un biogaz)
    direct: Vec<String>,
    /// matières interchangeables ou facultatives : le calcul simple de l'état ne vaut plus
    mixed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Factory {
    shared: bool,
    recipes: Vec<Recipe>,
    store: Store,
}

impl Factory {
    /// Lignes qu'une usine de ce modèle ajoute au plus : ses chaînes, leurs matières, puis ses entrées et ses sorties.
    fn rows(&self) -> usize {
        self.recipes.iter().map(|r| 1 + 2 * (r.inputs.len() + r.outputs.len())).sum()
    }
}

/// Ce que la fiche d'un bâtiment dit de ses chaînes et de ses stockages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Building {
    pub name: String,
    factory: Option<Factory>,
    silos: Vec<Store>,
    extension: Option<Store>,
    /// (produit mis en place, produit obtenu) d'un silo-couloir
    bunker: Option<(String, String)>,
    heap: Option<Option<f64>>,
    /// places d'un entrepôt à balles et palettes
    objects: Option<f64>,
    /// ce que le bâtiment achète et la part du prix qu'il paie (seulement les produits nommés un par un, pas les catégories)
    pub buys: Vec<(String, f64)>,
    /// ce point de vente ne se montre pas dans les prix du jeu
    pub unlisted: bool,
}

/// Les produits qu'un point de vente ou une usine accepte. Seul le `priceScale` d'un `<fillType>` est lu : celui des déclencheurs ne
/// change presque aucun prix dans l'export du mod.
fn purchases(station: &El) -> Vec<(String, f64)> {
    let names = |t: &El, key: &str| t.attr(key).unwrap_or("").split_whitespace().map(product).collect::<Vec<_>>();
    let scales: HashMap<String, f64> = station.all("fillType").take(MAX_PRODUCTS).filter_map(|f| Some((product(f.attr("name")?), size(f, "priceScale").filter(|s| *s > 0.0)?))).collect();
    let mut out: BTreeSet<String> = BTreeSet::new();
    for t in ["unloadTrigger", "palletTrigger", "baleTrigger", "woodTrigger"].into_iter().flat_map(|kind| station.all(kind)).take(MAX_CHAINS) {
        let except = names(t, "fillTypesExclude");
        out.extend(names(t, "fillTypes").into_iter().filter(|p| !except.contains(p)).take(MAX_PRODUCTS));
    }
    out.into_iter().take(MAX_PRODUCTS).map(|p| (scales.get(&p).copied().unwrap_or(1.0), p)).map(|(scale, p)| (p, scale)).collect()
}

fn product(name: &str) -> String {
    clean(name).to_uppercase()
}

/// Un débit écrit par mois (24 heures de jeu), par heure ou par minute.
fn hourly(el: &El, month: &str, hour: &str, minute: &str) -> Option<f64> {
    size(el, month).map(|v| v / 24.0).or_else(|| size(el, hour)).or_else(|| size(el, minute).map(|v| v * 60.0))
}

fn recipe(el: &El, text: &mut dyn FnMut(&str, &str) -> String) -> Recipe {
    let list = |group: &'static str, item: &'static str| el.at(&[group]).into_iter().flat_map(move |g| g.all(item)).filter(|i| i.attr("fillType").is_some()).take(MAX_INGREDIENTS);
    let amounts = |group, item| list(group, item).map(|i| (product(i.attr("fillType").unwrap_or("")), size(i, "amount").unwrap_or(1.0))).collect();
    Recipe {
        id: clean(el.attr("id").unwrap_or("")),
        name: el.attr("name").map(|n| text(n, el.attr("params").unwrap_or(""))).unwrap_or_default(),
        cycles_per_hour: hourly(el, "cyclesPerMonth", "cyclesPerHour", "cyclesPerMinute"),
        cost_per_hour: hourly(el, "costsPerActiveMonth", "costsPerActiveHour", "costsPerActiveMinute"),
        inputs: amounts("inputs", "input"),
        outputs: amounts("outputs", "output"),
        direct: list("outputs", "output").filter(|o| o.attr("sellDirectly") == Some("true")).map(|o| product(o.attr("fillType").unwrap_or(""))).collect(),
        mixed: list("inputs", "input").any(|i| i.attr("mix").is_some()),
    }
}

impl Building {
    /// `text` traduit un nom de la fiche et ses paramètres.
    pub fn read(root: &El, name: String, text: &mut dyn FnMut(&str, &str) -> String) -> Building {
        let factory = root.at(&["productionPoint"]).and_then(|p| {
            let chains = p.at(&["productions"])?;
            Some(Factory {
                shared: chains.attr("sharedThroughputCapacity") != Some("false"),
                recipes: chains.all("production").take(MAX_CHAINS).map(|c| recipe(c, text)).collect(),
                store: p.at(&["storage"]).map(Store::read).unwrap_or_default(),
            })
        });
        let station = root.at(&["productionPoint", "sellingStation"]).or_else(|| root.at(&["sellingStation"]));
        let kind = |b: &El, key: &str, default: &str| product(b.attr(key).and_then(|t| t.split_whitespace().next()).unwrap_or(default));
        Building {
            name,
            factory: factory.filter(|f| !f.recipes.is_empty()),
            silos: root.at(&["silo", "storages"]).into_iter().flat_map(|s| s.all("storage")).take(MAX_CHAINS).map(Store::read).collect(),
            extension: root.at(&["siloExtension", "storage"]).map(Store::read),
            bunker: root.at(&["bunkerSilo"]).map(|b| (kind(b, "inputFillType", "CHAFF"), kind(b, "outputFillType", "SILAGE"))),
            heap: root.at(&["manureHeap"]).map(|h| size(h, "capacity")),
            objects: root.at(&["objectStorage"]).map(|o| size(o, "capacity").unwrap_or(DEFAULT_PLACES)),
            buys: station.map(purchases).unwrap_or_default(),
            unlisted: station.is_some_and(|s| s.attr("hideFromPricesMenu") == Some("true")),
        }
    }

    /// Mémoire occupée, à peu près.
    pub fn weight(&self) -> usize {
        let store = |s: &Store| size_of::<Store>() + s.each.keys().map(|p| p.len() + size_of::<(String, f64)>()).sum::<usize>();
        let list = |l: &[(String, f64)]| l.iter().map(|(p, _)| p.len() + size_of::<(String, f64)>()).sum::<usize>();
        let recipe = |r: &Recipe| size_of::<Recipe>() + r.id.len() + r.name.len() + list(&r.inputs) + 2 * list(&r.outputs);
        let factory = self.factory.as_ref().map_or(0, |f| store(&f.store) + f.recipes.iter().map(recipe).sum::<usize>());
        size_of::<Building>() + self.name.len() + list(&self.buys) + factory + self.silos.iter().chain(&self.extension).map(store).sum::<usize>()
    }
}

// --- sections -----------------------------------------------------------------------------------------------------------

/// Ce que la sauvegarde dit en dehors des fichiers lus ici.
pub struct Context<'a> {
    pub farm: i64,
    pub map_id: &'a str,
    /// (nom, titre, version) des mods déclarés
    pub mods: &'a [(String, String, String)],
}

pub struct Read {
    /// `None` : `placeables.xml` est absent ou illisible
    pub productions: Option<Value>,
    /// sans `silos`, `pallets` ou `bales` quand le fichier d'où ils viennent est absent ou illisible
    pub storage: Value,
    pub no_items: bool,
}

/// Le nom d'un produit : celui de la carte ou d'un mod, sinon le nôtre.
struct Names<'a> {
    own: &'a HashMap<String, String>,
    lang: crate::settings::Lang,
}

impl Names<'_> {
    fn of(&self, product: &str) -> String {
        self.own.get(product).cloned().unwrap_or_else(|| products::name(self.lang, product))
    }
}

/// État d'une chaîne activée. `share` : sa part du débit de l'usine.
fn status(r: &Recipe, share: f64, stock: &BTreeMap<String, f64>, store: &Store, sold: &HashSet<String>) -> &'static str {
    let Some(cycles) = r.cycles_per_hour.map(|c| c / 60.0 * share).filter(|_| !r.mixed) else { return "unsure" };
    let level = |p: &String| stock.get(p).copied().unwrap_or(0.0);
    if r.inputs.iter().any(|(p, amount)| level(p) < amount * cycles) {
        return "missing_inputs";
    }
    let mut sure = true;
    for (p, amount) in r.outputs.iter().filter(|(p, _)| !r.direct.contains(p) && !sold.contains(p)) {
        match store.of(p) {
            Some(room) if room - level(p) < amount * cycles => return "no_output_space",
            Some(_) => {}
            None => sure = false,
        }
    }
    if sure { "running" } else { "unsure" }
}

/// Chaîne activée dont la recette est inconnue : son identifiant pour tout nom.
fn unknown_chain(id: &str) -> Value {
    json!({"id": clean(id), "name": clean(id), "status": "unsure", "enabled": true, "active": false, "inputs": [], "outputs": []})
}

/// Matières d'une usine, dans l'ordre de la fiche ; `true` : une chaîne activée s'en sert.
#[derive(Default)]
struct Goods<'a> {
    list: Vec<(&'a String, bool)>,
    known: HashMap<&'a str, usize>,
}

impl<'a> Goods<'a> {
    fn note(&mut self, product: &'a String, on: bool) {
        let at = *self.known.entry(product).or_insert(self.list.len());
        match self.list.get_mut(at) {
            Some(known) => known.1 |= on,
            None => self.list.push((product, on)),
        }
    }
}

/// Les chaînes et les stocks d'une usine, ajoutés à `out`. `left` : lignes encore permises ; s'il n'en reste pas assez, faux, et l'usine
/// n'est pas montrée.
fn factory(state: Node, sheet: Option<&Factory>, names: &Names, out: &mut Map<String, Value>, left: &mut usize, cut: &mut Cuts) -> bool {
    let mut enabled: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for id in children(state, "production").filter(|p| p.attribute("isEnabled") == Some("true")).filter_map(|p| p.attribute("id")) {
        if seen.insert(id) {
            enabled.push(id);
        }
    }
    let stock = levels(child(state, "storage"), "node", Cut::Stocks, cut);
    let rows = enabled.len().min(MAX_CHAINS) + sheet.map_or(stock.len().min(MAX_PRODUCTS), Factory::rows);
    let Some(rest) = left.checked_sub(rows) else {
        cut.insert(Cut::Sites);
        return false;
    };
    *left = rest;
    out.insert("active".into(), (!enabled.is_empty()).into());
    out.insert("enabledChains".into(), enabled.len().into());
    out.insert("costToClaim".into(), round(attr(state, "productionCostsToClaim").unwrap_or(0.0), 2).into());
    let Some(f) = sheet else {
        if enabled.len() > MAX_CHAINS || stock.len() > MAX_PRODUCTS {
            cut.insert(Cut::Stocks);
        }
        out.insert("chains".into(), enabled.iter().take(MAX_CHAINS).map(|id| unknown_chain(id)).collect::<Vec<_>>().into());
        let held = stock.iter().filter(|(_, l)| **l > 0.0).take(MAX_PRODUCTS);
        out.insert("stocks".into(), held.map(|(p, l)| json!({"fillType": p, "title": names.of(p), "level": round(*l, 0)})).collect::<Vec<_>>().into());
        return true;
    };
    let listed = |tag: &'static str| children(state, tag).filter_map(|n| n.text()).map(product).collect::<HashSet<_>>();
    let (sold, delivered) = (listed("directSellFillType"), listed("autoDeliverFillType"));
    let share = if f.shared { 1.0 / enabled.len().max(1) as f64 } else { 1.0 };

    // la sauvegarde garde l'identifiant tel quel, la fiche en donne une version nettoyée
    let on_ids: HashSet<String> = enabled.iter().map(|id| clean(id)).collect();
    let (mut inputs, mut outputs) = (Goods::default(), Goods::default());
    let mut chains = Vec::new();
    for r in &f.recipes {
        let on = on_ids.contains(&r.id);
        r.inputs.iter().for_each(|(p, _)| inputs.note(p, on));
        r.outputs.iter().filter(|(p, _)| !r.direct.contains(p)).for_each(|(p, _)| outputs.note(p, on));
        let state = if on { status(r, share, &stock, &f.store, &sold) } else { "inactive" };
        let list = |l: &[(String, f64)]| l.iter().map(|(p, amount)| json!({"fillType": p, "title": names.of(p), "amountPerCycle": amount})).collect::<Vec<_>>();
        let name = if r.name.is_empty() { r.outputs.first().map(|(p, _)| names.of(p)).unwrap_or_else(|| r.id.clone()) } else { r.name.clone() };
        let mut chain = Map::from_iter([("id".to_string(), r.id.as_str().into()), ("name".to_string(), name.into())]);
        chain.insert("status".into(), state.into());
        chain.insert("enabled".into(), on.into());
        chain.insert("active".into(), (state == "running").into());
        put(&mut chain, "cyclesPerHour", r.cycles_per_hour);
        put(&mut chain, "cyclesPerMonth", r.cycles_per_hour.map(|c| c * 24.0));
        put(&mut chain, "costsPerActiveHour", r.cost_per_hour);
        chain.insert("inputs".into(), list(&r.inputs).into());
        chain.insert("outputs".into(), list(&r.outputs).into());
        chains.push(Value::Object(chain));
    }
    // activée dans la sauvegarde, absente de la fiche : une autre version du mod
    let in_sheet: HashSet<&str> = f.recipes.iter().map(|r| r.id.as_str()).collect();
    chains.extend(enabled.iter().filter(|id| !in_sheet.contains(clean(id).as_str())).take(MAX_CHAINS).map(|id| unknown_chain(id)));
    out.insert("sharedThroughput".into(), f.shared.into());
    out.insert("chains".into(), chains.into());

    let row = |p: &String, needed: bool| -> Option<Map<String, Value>> {
        // absent de la sauvegarde : vide, puisque la fiche dit que ce produit se stocke ici
        let (level, room) = (stock.get(p).copied().unwrap_or(0.0), f.store.of(p));
        if level <= 0.0 && room == Some(0.0) && !needed {
            return None;
        }
        let mut row = Map::from_iter([("fillType".to_string(), p.as_str().into()), ("title".to_string(), names.of(p).into()), ("level".to_string(), round(level, 0).into())]);
        put(&mut row, "capacity", room.map(|c| round(c, 0)));
        row.insert("needed".into(), needed.into());
        Some(row)
    };
    out.insert("inputs".into(), inputs.list.iter().filter_map(|(p, on)| row(p, *on).map(Value::Object)).collect::<Vec<_>>().into());
    let with_mode = |(p, on): &(&String, bool)| {
        let mut row = row(p, *on)?;
        row.insert("mode".into(), if delivered.contains(*p) { "deliver" } else if sold.contains(*p) { "sell" } else { "keep" }.into());
        Some(Value::Object(row))
    };
    out.insert("outputs".into(), outputs.list.iter().filter_map(with_mode).collect::<Vec<_>>().into());
    true
}

/// Ce que contient un stockage, produit par produit ; la contenance d'un produit n'est donnée que s'il a la sienne, comme le mod.
fn contents(stock: &BTreeMap<String, f64>, store: Option<&Store>, names: &Names, cut: &mut Cuts) -> Vec<Value> {
    if stock.len() > MAX_PRODUCTS {
        cut.insert(Cut::Stocks);
    }
    let held = stock.iter().filter(|(_, l)| **l > 0.0).take(MAX_PRODUCTS);
    held.map(|(p, l)| {
        let mut row = Map::from_iter([("fillType".to_string(), p.as_str().into()), ("title".to_string(), names.of(p).into()), ("level".to_string(), round(*l, 0).into())]);
        put(&mut row, "capacity", store.and_then(|s| s.each.get(p)).map(|c| round(*c, 0)));
        Value::Object(row)
    })
    .collect()
}

/// Silo-couloir. La part fermentée n'est donnée qu'à 0 : sa durée totale n'a pas pu être vérifiée.
fn bunker(state: Node, kinds: Option<&(String, String)>, names: &Names) -> Map<String, Value> {
    let stage = match state.attribute("state") {
        Some("0") => Some("FILL"),
        Some("1") => Some("CLOSED"),
        Some("2") => Some("FERMENTED"),
        Some("3") => Some("DRAIN"),
        _ => None,
    };
    let of = |key: &str| attr(state, key).filter(|v| *v >= 0.0);
    let level = of("fillLevel");
    let mut out = Map::new();
    put(&mut out, "state", stage);
    let packed = level.zip(of("compactedFillLevel")).map(|(l, c)| if l > 0.0 { (c.min(l) / l * 100.0).floor() } else { 0.0 });
    put(&mut out, "compactedPct", packed);
    put(&mut out, "fermentingPct", of("fermentingTime").filter(|t| *t == 0.0));
    let kind = kinds.zip(stage).map(|((before, after), stage)| if matches!(stage, "FERMENTED" | "DRAIN") { after } else { before });
    let held = level.filter(|l| *l > 0.0).map(|l| match kind {
        Some(p) => json!({"fillType": p, "title": names.of(p), "level": round(l, 0)}),
        // sans fiche : le volume, sans dire de quoi
        None => json!({"fillType": "", "title": tr(names.lang, "source.unknown_product"), "level": round(l, 0)}),
    });
    out.insert("contents".into(), held.into_iter().collect::<Vec<_>>().into());
    if level.is_none() {
        out.insert("unknown".into(), true.into());
    }
    out
}

/// Balles et palettes d'un entrepôt, regroupées comme le jeu : même objet, même produit, même quantité.
fn objects(state: Option<Node>, names: &Names, cut: &mut Cuts) -> Map<String, Value> {
    let mut lots: Vec<(String, f64, usize)> = Vec::new();
    let mut known: HashMap<[Option<&str>; 6], usize> = HashMap::new();
    // produit -> son premier lot
    let mut first: HashMap<String, usize> = HashMap::new();
    let (mut stored, mut unread) = (0usize, 0usize);
    for o in state.into_iter().flat_map(|s| children(s, "object")) {
        stored += 1;
        let Some((kind, level)) = o.attribute("fillType").zip(attr(o, "fillLevel").filter(|l| *l > 0.0)) else {
            unread += 1;
            continue;
        };
        let key = ["filename", "fillType", "fillLevel", "wrappingColor", "isMissionBale", "farmId"].map(|k| o.attribute(k));
        let lot = known.get(&key).copied().or_else(|| {
            let kind = product(kind);
            if lots.len() >= MAX_LOTS {
                // plein : la suite rejoint le lot du même produit, les totaux restent justes
                return first.get(&kind).copied();
            }
            lots.push((kind.clone(), 0.0, 0));
            known.insert(key, lots.len() - 1);
            first.entry(kind).or_insert(lots.len() - 1);
            Some(lots.len() - 1)
        });
        let Some(lot) = lot else {
            // plus de produits différents que de lots permis : fichier piégé
            cut.insert(Cut::Stocks);
            continue;
        };
        lots[lot].1 += level;
        lots[lot].2 += 1;
    }
    let rows: Vec<Value> = lots.iter().map(|(p, level, count)| json!({"fillType": p, "title": names.of(p), "level": round(*level, 0), "count": count})).collect();
    let mut out = Map::from_iter([("stored".to_string(), stored.into()), ("contents".to_string(), rows.into())]);
    put(&mut out, "unread", Some(unread).filter(|n| *n > 0));
    out
}

/// Les stockages d'un bâtiment, une ligne chacun, dans l'ordre du mod.
fn stores(p: Node, sheet: Option<&Building>, head: &Map<String, Value>, names: &Names, cut: &mut Cuts) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut row = |kind: &str, fields: Map<String, Value>| {
        let mut out = head.clone();
        out.insert("kind".into(), kind.into());
        out.extend(fields);
        rows.push(Value::Object(out));
    };
    let mut tank = |node: Node, store: Option<&Store>, room: Option<f64>| {
        let stock = levels(Some(node), "node", Cut::Stocks, cut);
        let mut out = Map::from_iter([("contents".to_string(), contents(&stock, store, names, cut).into())]);
        put(&mut out, "capacity", room.map(|c| round(c, 0)));
        out
    };
    if let Some(silo) = child(p, "silo") {
        // un silo de coopérative a un stockage par ferme ; le bâtiment est à elle, donc seul le sien compte
        let mine = |s: &Node| s.attribute("farmId").is_none() || s.attribute("farmId") == p.attribute("farmId");
        let store = |s: Node| sheet?.silos.get((attr(s, "index").unwrap_or(1.0) as usize).checked_sub(1)?);
        let all: Vec<Node> = children(silo, "storage").filter(mine).take(MAX_CHAINS).collect();
        // l'écran additionne les stockages d'un même bâtiment : un total sans l'un d'eux serait faux
        let complete = all.iter().all(|s| store(*s).and_then(Store::whole).is_some());
        for s in all {
            let known = store(s).filter(|_| complete);
            row("silo", tank(s, known, known.and_then(Store::whole)));
        }
    }
    if let Some(extension) = child(p, "siloExtension") {
        let store = sheet.and_then(|b| b.extension.as_ref());
        row("siloExtension", tank(extension, store, store.and_then(Store::whole)));
    }
    if let Some(state) = child(p, "bunkerSilo") {
        row("bunkerSilo", bunker(state, sheet.and_then(|b| b.bunker.as_ref()), names));
    }
    let heap = sheet.and_then(|b| b.heap);
    if heap.is_some() || child(p, "manureHeap").is_some() {
        let mut out = Map::from_iter([("contents".to_string(), json!([])), ("unknown".to_string(), true.into())]);
        put(&mut out, "capacity", heap.flatten().map(|c| round(c, 0)));
        row("manureHeap", out);
    }
    // vide, un entrepôt ne laisse rien dans la sauvegarde : seule sa fiche dit qu'il existe
    let places = sheet.and_then(|b| b.objects);
    let state = child(p, "objectStorage");
    if places.is_some() || state.is_some() {
        let mut out = objects(state, names, cut);
        put(&mut out, "capacity", places);
        row("objectStorage", out);
    }
    rows
}

/// Objets posés au sol, regroupés par produit.
#[derive(Default)]
struct Ground(BTreeMap<String, (usize, f64, usize)>);

impl Ground {
    fn add(&mut self, kind: &str, level: f64, fermenting: bool, cut: &mut Cuts) {
        let kind = product(kind);
        if self.0.len() >= MAX_PRODUCTS && !self.0.contains_key(&kind) {
            cut.insert(Cut::Stocks);
            return;
        }
        let group = self.0.entry(kind).or_default();
        *group = (group.0 + 1, group.1 + level, group.2 + fermenting as usize);
    }

    fn rows(&self, names: &Names) -> Value {
        self.0.iter().map(|(p, (count, level, fermenting))| json!({"fillType": p, "title": names.of(p), "count": count, "level": round(*level, 0), "fermenting": fermenting})).collect::<Vec<_>>().into()
    }
}

fn pallets(root: Node, farm: i64, cut: &mut Cuts) -> Ground {
    let mut out = Ground::default();
    for v in children(root, "vehicle").filter(|v| attr(*v, "farmId") == Some(farm as f64) && child(*v, "pallet").is_some()) {
        let first = child(v, "fillUnit").and_then(|f| children(f, "unit").find(|u| attr(*u, "index") == Some(1.0)));
        if let Some((kind, level)) = first.and_then(|u| u.attribute("fillType").zip(attr(u, "fillLevel").filter(|l| *l > 0.0))) {
            out.add(kind, level, false, cut);
        }
    }
    out
}

/// Balles au sol de la ferme et celles qui ne sont à personne, comme le mod.
fn bales(root: Node, farm: i64, cut: &mut Cuts) -> Ground {
    let mut out = Ground::default();
    for i in children(root, "item").filter(|i| i.attribute("className").is_some_and(|c| c.ends_with("Bale"))) {
        if !attr(i, "farmId").is_some_and(|f| f == farm as f64 || f == 0.0) {
            continue;
        }
        if let Some((kind, level)) = i.attribute("fillType").zip(attr(i, "fillLevel").filter(|l| *l > 0.0)) {
            out.add(kind, level, child(i, "fermentation").is_some_and(|f| f.attribute("isFermenting") == Some("true")), cut);
        }
    }
    out
}

/// Usines et stocks de la ferme. `cut` reçoit les listes coupées.
pub fn read(placeables: Option<&str>, vehicles: Option<&str>, items: Option<&str>, ctx: &Context, catalog: &mut Catalog, cut: &mut Cuts) -> Read {
    fn open<'a>(text: Option<&'a str>, root: &str) -> Option<roxmltree::Document<'a>> {
        document(text?).filter(|d| d.root_element().has_tag_name(root))
    }
    let (placeables, vehicles, items) = (open(placeables, "placeables"), open(vehicles, "vehicles"), open(items, "items"));

    let mine = |p: &Node| attr(*p, "farmId") == Some(ctx.farm as f64);
    // un entrepôt sans propriétaire compte s'il contient quelque chose, comme dans le mod
    let shared = |p: &Node| attr(*p, "farmId") == Some(0.0) && child(*p, "objectStorage").is_some();
    let mut buildings: Vec<Node> = placeables.iter().flat_map(|d| children(d.root_element(), "placeable")).filter(|p| mine(p) || shared(p)).collect();
    let found = buildings.len();
    buildings.retain(|p| p.attribute("uniqueId").is_none_or(usable_id));
    if buildings.len() < found || buildings.len() > MAX_BUILDINGS {
        cut.insert(Cut::Sites);
    }
    buildings.truncate(MAX_BUILDINGS);

    // un produit de mod est défini par la carte, ou par le mod d'un bâtiment ou d'une palette
    let on_ground = vehicles.iter().flat_map(|d| children(d.root_element(), "vehicle")).filter(|v| mine(v) && child(*v, "pallet").is_some());
    let files = buildings.iter().copied().chain(on_ground).filter_map(|n| n.attribute("filename"));
    let used: BTreeSet<String> = files.filter_map(|f| Some(f.strip_prefix("$moddir$")?.split_once('/')?.0.to_string())).collect();
    catalog.begin(ctx.mods.iter().map(|(name, ..)| name.as_str()));
    let own = catalog.product_names(ctx.map_id, used.into_iter().take(MAX_MODS).collect());
    let names = Names { own: &own, lang: catalog.lang() };
    let titles: HashMap<String, String> = ctx.mods.iter().filter(|(_, title, _)| !title.is_empty()).map(|(name, title, _)| (name.to_lowercase(), title.clone())).collect();

    let (mut sites, mut silos) = (Vec::new(), Vec::new());
    let mut left = MAX_CHAIN_ROWS;
    for p in buildings {
        let Some((id, file)) = p.attribute("uniqueId").zip(p.attribute("filename")) else { continue };
        let sheet = catalog.building(file);
        let mut head = Map::from_iter([("id".to_string(), id.into())]);
        head.extend(identity(p, file, sheet.as_ref().map(|b| b.name.as_str()).map_err(|why| *why), names.lang, &titles));
        let sheet = sheet.ok();
        let rows = if mine(&p) {
            // une fiche lue sans aucune chaîne : ce n'est pas une usine
            let chains = sheet.as_ref().map(|b| b.factory.as_ref());
            if let Some(state) = child(p, "productionPoint").filter(|_| chains != Some(None)) {
                let mut out = head.clone();
                if factory(state, chains.flatten(), &names, &mut out, &mut left, cut) {
                    sites.push(Value::Object(out));
                }
            }
            stores(p, sheet.as_deref(), &head, &names, cut)
        } else {
            let mut out = objects(child(p, "objectStorage"), &names, cut);
            put(&mut out, "capacity", sheet.as_ref().and_then(|b| b.objects));
            head.insert("kind".into(), "objectStorage".into());
            head.extend(out);
            vec![Value::Object(head)]
        };
        silos.extend(rows);
        if sites.len() > MAX_ROWS || silos.len() > MAX_ROWS {
            cut.insert(Cut::Sites);
            sites.truncate(MAX_ROWS);
            silos.truncate(MAX_ROWS);
            break;
        }
    }
    catalog.end();

    let mut storage = Map::new();
    if placeables.is_some() {
        storage.insert("silos".into(), silos.into());
    }
    if let Some(d) = &vehicles {
        storage.insert("pallets".into(), pallets(d.root_element(), ctx.farm, cut).rows(&names));
    }
    if let Some(d) = &items {
        storage.insert("bales".into(), bales(d.root_element(), ctx.farm, cut).rows(&names));
    }
    Read { productions: placeables.is_some().then(|| sites.into()), storage: Value::Object(storage), no_items: items.is_none() }
}

#[cfg(test)]
#[path = "works_test.rs"]
pub mod tests;
