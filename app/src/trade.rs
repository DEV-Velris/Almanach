//! Sections `market` et `contracts` d'après une sauvegarde (`placeables.xml` pour les points de vente, `economy.xml` pour l'historique
//! et les grandes demandes, `missions.xml`), sous la forme de l'export du mod. Ce que les fichiers ne donnent pas est absent.
//! En plus de l'export :
//! - `approx` sur un prix : estimé (voir plus bas) ; `history` : les 12 mois gardés par le jeu, en € par litre ;
//! - `hidden` : usines sans fiche lisible, dont on ne sait pas ce qu'elles achètent ;
//! - contrat : `crop`, `liters`, `delivered` ; `unsure` : état écrit par le jeu mais inconnu ici ; `reward` est absent tant que le jeu n'a pas enregistré de gain.
//! Jamais donnés : la tendance (sauf une grande demande en cours), la location du matériel des contrats.
//!
//! Prix d'un point de vente = difficulté × (prix de base × saison + 0,3 × ondes), où la saison passe d'un mois à l'autre par une courbe de
//! Catmull-Rom et les ondes sont les deux sinusoïdes que le jeu enregistre pour chaque produit. Formule déduite d'une comparaison
//! avec l'export du mod (une seule partie, tous les prix à l'arrondi près), pas du code du jeu. Une usine n'enregistre pas ses ondes : son prix est
//! estimé sans elles, comme celui d'un produit dont aucune fiche ne donne les saisons (l'historique du jeu les remplace).
use crate::catalog::{readable, Catalog, Goods};
use crate::herd::{identity, round};
use crate::i18n::tr;
use crate::products;
use crate::save::{attr, child, children, clean, document, number, put, usable_id, Cut, Cuts};
use crate::settings::Lang;
use roxmltree::{Document, Node};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Points de vente (58 dans une grande partie), produits de chacun (118), contrats (19) : un fichier abîmé ou piégé ne doit pas bloquer
/// la lecture.
pub const MAX_STATIONS: usize = 500;
const MAX_GOODS: usize = 1000;
const MAX_OFFERS: usize = 20_000;
pub const MAX_CONTRACTS: usize = 500;
/// Mods dont on lit les produits.
const MAX_MODS: usize = 500;

/// Amplitude nominale de l'onde principale, en part du prix de base.
const NOMINAL: f64 = 0.04;
/// Part des ondes qui passe dans le prix.
const WAVES: f64 = 0.3;

const MONTHS: [&str; 12] = ["EARLY_SPRING", "MID_SPRING", "LATE_SPRING", "EARLY_SUMMER", "MID_SUMMER", "LATE_SUMMER", "EARLY_AUTUMN", "MID_AUTUMN", "LATE_AUTUMN", "EARLY_WINTER", "MID_WINTER", "LATE_WINTER"];

/// L'instant de la sauvegarde.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// mois, de 0 à 11, et part écoulée de ce mois
    pub month: usize,
    pub progress: f64,
    /// jour écoulé et heure en millisecondes
    pub day: i64,
    pub ms: f64,
}

pub struct Context<'a> {
    pub farm: i64,
    pub map_id: &'a str,
    /// (nom, titre, version) des mods déclarés
    pub mods: &'a [(String, String, String)],
    pub now: Option<Now>,
    /// difficulté économique, telle que la sauvegarde l'écrit
    pub difficulty: &'a str,
}

pub struct Read {
    /// `None` : `placeables.xml`, l'heure ou la difficulté économique ne se lisent pas
    pub market: Option<Value>,
    /// `None` : `missions.xml` est absent ou illisible
    pub contracts: Option<Value>,
    pub no_economy: bool,
}

/// Multiplicateur des prix de vente. Seul NORMAL a pu être comparé à l'export du mod.
fn multiplier(difficulty: &str) -> Option<f64> {
    match difficulty {
        "EASY" => Some(3.0),
        "NORMAL" => Some(1.8),
        "HARD" => Some(1.0),
        _ => None,
    }
}

/// Facteur de saison à cet instant : courbe de Catmull-Rom entre le mois en cours et le suivant.
fn season(factors: &[f64; 12], now: &Now) -> f64 {
    let t = now.progress;
    let (t2, t3) = (t * t, t * t * t);
    let weights = [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2];
    weights.iter().enumerate().map(|(i, w)| w * factors[(now.month + 11 + i) % 12]).sum()
}

fn product(name: &str) -> String {
    clean(name).to_uppercase()
}

// --- points de vente ----------------------------------------------------------------------------------------------------

/// Ce qu'un point de vente dit d'un produit qu'il achète.
#[derive(Clone, Copy, Debug)]
struct Offer {
    /// prix de base enregistré ; `None` : usine, ou onde illisible
    base: Option<f64>,
    /// ondes du moment ; `None` : inconnues
    waves: Option<f64>,
    /// part du prix que l'usine paie, d'après sa fiche
    scale: f64,
}

fn offer(stats: Node) -> Offer {
    let wave = |name: &str| -> Option<f64> {
        let c = child(stats, name)?;
        let period = attr(c, "period").filter(|p| *p > 0.0)?;
        Some(attr(c, "amplitude")? * (attr(c, "time")? / period * std::f64::consts::TAU).sin())
    };
    let base = child(stats, "curveBaseCurve").and_then(|c| attr(c, "nominalAmplitude")).map(|a| a / NOMINAL).filter(|b| *b > 0.0 && *b < 1e6);
    // une moyenne non nulle n'a jamais été observée : on ne sait pas ce qu'elle change
    let centred = attr(stats, "meanValue").unwrap_or(0.0) == 0.0;
    Offer { base, waves: wave("curveBaseCurve").zip(wave("curve1")).map(|(a, b)| WAVES * (a + b)).filter(|_| centred), scale: 1.0 }
}

struct Station {
    id: String,
    head: Map<String, Value>,
    offers: BTreeMap<String, Offer>,
}

/// Les points de vente de la carte et des fermes, et le nombre d'usines dont la fiche manque.
fn stations(root: Node, ctx: &Context, catalog: &mut Catalog, cut: &mut Cuts) -> (Vec<Station>, usize) {
    let titles: HashMap<String, String> = ctx.mods.iter().filter(|(_, title, _)| !title.is_empty()).map(|(name, title, _)| (name.to_lowercase(), title.clone())).collect();
    let (mut out, mut hidden, mut total) = (Vec::new(), 0, 0);
    let mut seen = 0;
    for p in children(root, "placeable") {
        let stats = || child(p, "sellingStation").into_iter().flat_map(|s| children(s, "stats"));
        // le prix de base enregistré est propre au point de vente : le bois vaut 0,85 au train et 1 ailleurs
        let factory = child(p, "productionPoint").is_some();
        // une boutique de la ferme peut ne rien enregistrer de ses ventes : elle n'est pas vue
        if !factory && stats().next().is_none() {
            continue;
        }
        let Some((id, file)) = p.attribute("uniqueId").zip(p.attribute("filename")) else { continue };
        seen += 1;
        if !usable_id(id) || seen > MAX_STATIONS {
            cut.insert(Cut::Market);
            continue;
        }
        let sheet = catalog.building(file);
        let mut offers: BTreeMap<String, Offer> = BTreeMap::new();
        for s in stats() {
            let Some(kind) = s.attribute("fillType").map(product).filter(|k| !k.is_empty() && k != "UNKNOWN") else { continue };
            if offers.len() >= MAX_GOODS || total >= MAX_OFFERS {
                cut.insert(Cut::Market);
                break;
            }
            total += offers.insert(kind, offer(s)).is_none() as usize;
        }
        match &sheet {
            Ok(b) if b.unlisted => continue,
            Ok(b) if offers.is_empty() => {
                offers = b.buys.iter().take(MAX_OFFERS - total).map(|(kind, scale)| (kind.clone(), Offer { base: None, waves: None, scale: *scale })).collect();
                total += offers.len();
            }
            Err(_) if offers.is_empty() => hidden += 1,
            _ => {}
        }
        if !offers.is_empty() {
            let head = identity(p, file, sheet.as_ref().map(|b| b.name.as_str()).map_err(|why| *why), catalog.lang(), &titles);
            out.push(Station { id: id.to_string(), head, offers });
        }
    }
    (out, hidden)
}

// --- marché -------------------------------------------------------------------------------------------------------------

/// Les 12 mois gardés par le jeu, en € par litre avant la difficulté ; `None` s'il en manque un.
fn history(economy: Option<&Document>, wanted: &BTreeSet<String>) -> HashMap<String, [f64; 12]> {
    let list = economy.and_then(|d| child(d.root_element(), "fillTypes"));
    let months = |t: Node| -> Option<[f64; 12]> {
        let mut out = [None; 12];
        for p in children(child(t, "history")?, "period") {
            let at = MONTHS.iter().position(|m| p.attribute("period") == Some(m))?;
            out[at] = p.text().and_then(number).filter(|v| (0.0..1e9).contains(v)).map(|v| v / 1000.0);
        }
        let all: Vec<f64> = out.into_iter().collect::<Option<_>>()?;
        all.try_into().ok().filter(|m: &[f64; 12]| m.iter().any(|v| *v > 0.0))
    };
    list.into_iter()
        .flat_map(|l| children(l, "fillType"))
        .filter_map(|t| Some((product(t.attribute("fillType")?), t)))
        .filter(|(kind, _)| wanted.contains(kind))
        .filter_map(|(kind, t)| Some((kind, months(t)?)))
        .collect()
}

/// Grandes demandes en cours : (point de vente, produit) -> (multiplicateur, durée en heures).
fn demands(economy: Option<&Document>) -> HashMap<(String, String), (f64, Option<f64>)> {
    let list = economy.and_then(|d| child(d.root_element(), "greatDemands"));
    list.into_iter()
        .flat_map(|l| children(l, "greatDemand"))
        .filter(|g| g.attribute("isRunning") == Some("true") && g.attribute("isValid") != Some("false"))
        .take(MAX_GOODS)
        .filter_map(|g| {
            let times = attr(g, "demandMultiplier").filter(|m| (1.0..=100.0).contains(m))?;
            Some(((g.attribute("uniqueId")?.to_string(), product(g.attribute("fillTypeName")?)), (times, attr(g, "demandDuration").filter(|d| *d > 0.0))))
        })
        .collect()
}

/// Ce qu'on sait d'un produit, tous points de vente confondus.
struct Quote {
    base: Option<f64>,
    factors: Option<[f64; 12]>,
    /// facteur du moment, et s'il vient de la fiche du produit
    season: Option<(f64, bool)>,
}

fn market(places: &[Station], hidden: usize, economy: Option<&Document>, goods: &Goods, names: &Names, now: &Now, times: f64) -> Value {
    let wanted: BTreeSet<String> = places.iter().flat_map(|s| s.offers.keys().cloned()).collect();
    let past = history(economy, &wanted);
    let running = demands(economy);
    let mut saved: HashMap<&str, Vec<f64>> = HashMap::new();
    for (kind, offer) in places.iter().flat_map(|s| &s.offers) {
        saved.entry(kind).or_default().extend(offer.base);
    }
    let quotes: HashMap<&str, Quote> = wanted
        .iter()
        .map(|kind| {
            let sheet = goods.prices.get(kind);
            // la valeur du milieu : un point de vente peut avoir son propre prix de base
            let middle = saved.get_mut(kind.as_str()).filter(|l| !l.is_empty()).map(|l| {
                l.sort_by(f64::total_cmp);
                l[l.len() / 2]
            });
            let base = sheet.map(|s| s.base).or(middle);
            let factors = sheet.map(|s| s.factors);
            let known = factors.map(|f| (season(&f, now), true));
            // l'historique contient déjà la saison : le mois en cours, rapporté au prix de base
            let guess = || Some((past.get(kind)?[now.month] / base?, false)).filter(|(s, _)| *s > 0.0);
            (kind.as_str(), Quote { base, factors, season: known.or_else(guess) })
        })
        .collect();

    // produit -> (prix, point de vente, usine au prix estimé, prix estimé)
    let mut best: BTreeMap<&str, (f64, &str, bool, bool)> = BTreeMap::new();
    let mut great = Vec::new();
    let mut rows: Vec<(String, Value)> = Vec::new();
    for st in places {
        let name = st.head.get("name").and_then(Value::as_str).unwrap_or("");
        let mut list = Vec::new();
        for (kind, offer) in &st.offers {
            let quote = &quotes[kind.as_str()];
            let Some((base, (factor, sure))) = offer.base.or_else(|| Some(quote.base? * offer.scale)).zip(quote.season) else { continue };
            let demand = running.get(&(st.id.clone(), kind.clone()));
            let price = round(times * (base * factor + offer.waves.unwrap_or(0.0)) * demand.map_or(1.0, |d| d.0), 4);
            if !(price > 0.0) {
                continue;
            }
            // l'effet d'une grande demande sur le prix n'a pas pu être vérifié
            let approx = !sure || offer.waves.is_none() || demand.is_some();
            let mut row = Map::from_iter([("fillType".to_string(), kind.as_str().into()), ("price".to_string(), price.into())]);
            put(&mut row, "approx", approx.then_some(true));
            if let Some((times, hours)) = demand {
                row.insert("trend".into(), "GREAT_DEMAND".into());
                let mut g = Map::from_iter([("station".to_string(), name.into()), ("fillType".to_string(), kind.as_str().into()), ("demandMultiplier".to_string(), (*times).into())]);
                put(&mut g, "demandDuration", *hours);
                g.insert("isRunning".into(), true.into());
                great.push(Value::Object(g));
            }
            list.push(Value::Object(row));
            // une usine au prix estimé ne passe pas devant un prix connu, sauf si sa fiche dit qu'elle paie plus
            let guessed = offer.waves.is_none() && offer.scale <= 1.0;
            let better = best.get(kind.as_str()).is_none_or(|(p, _, was, _)| (guessed, -price) < (*was, -*p));
            if better {
                best.insert(kind, (price, name, guessed, approx));
            }
        }
        if !list.is_empty() {
            let mut out = st.head.clone();
            out.insert("placeable".into(), st.id.as_str().into());
            out.insert("fillTypes".into(), list.into());
            rows.push((name.to_string(), Value::Object(out)));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    let kinds: Vec<Value> = best
        .iter()
        .map(|(kind, (price, station, _, approx))| {
            let quote = &quotes[kind];
            let mut out = Map::from_iter([("fillType".to_string(), (*kind).into()), ("title".to_string(), names.of(kind).into()), ("bestPrice".to_string(), (*price).into()), ("bestStation".to_string(), (*station).into())]);
            put(&mut out, "approx", approx.then_some(true));
            put(&mut out, "basePrice", quote.base.map(|b| round(b, 4)));
            put(&mut out, "seasonFactors", quote.factors.map(|f| f.map(|v| round(v, 3)).to_vec()));
            put(&mut out, "history", past.get(*kind).map(|h| h.map(|v| round(v * times, 4)).to_vec()));
            Value::Object(out)
        })
        .collect();
    json!({"priceMultiplier": times, "stations": rows.into_iter().map(|r| r.1).collect::<Vec<_>>(), "fillTypes": kinds, "greatDemands": great, "hidden": hidden})
}

// --- contrats -----------------------------------------------------------------------------------------------------------

/// Le nom d'un contrat d'après sa balise ; ceux du jeu sont dans une archive illisible, d'où nos traductions.
fn title(lang: Lang, tag: &str) -> String {
    let kind = tag.strip_suffix("Mission").unwrap_or(tag);
    let key = match kind {
        "harvest" => "contracts.type.harvest",
        "sow" => "contracts.type.sow",
        "plow" => "contracts.type.plow",
        "cultivate" => "contracts.type.cultivate",
        "mow" => "contracts.type.mow",
        "tedder" => "contracts.type.tedder",
        "bale" => "contracts.type.bale",
        "baleWrap" => "contracts.type.bale_wrap",
        "fertilize" => "contracts.type.fertilize",
        "herbicide" => "contracts.type.herbicide",
        "hoe" => "contracts.type.hoe",
        "weed" => "contracts.type.weed",
        "stonePick" => "contracts.type.stones",
        "deadwood" => "contracts.type.deadwood",
        "treeTransport" => "contracts.type.trees",
        "destructibleRock" => "contracts.type.rocks",
        _ => return clean(&readable(kind)),
    };
    tr(lang, key).to_string()
}

fn contracts(root: Node, farm: i64, now: Option<Now>, names: &Names, cut: &mut Cuts) -> Value {
    let mut out = Vec::new();
    for m in root.children().filter(|m| m.is_element()) {
        let Some(id) = m.attribute("uniqueId") else { continue };
        if !usable_id(id) || out.len() >= MAX_CONTRACTS {
            cut.insert(Cut::Contracts);
            continue;
        }
        // une valeur absurde est une valeur absente
        let within = |node: Option<Node>, key: &str, max: f64| node.and_then(|n| attr(n, key)).filter(|v| (0.0..=max).contains(v));
        let status = m.attribute("status").unwrap_or("");
        let finished = matches!(status, "FINISHED" | "DISMISSED");
        let owner = attr(m, "farmId").map_or(0, |f| f as i64);
        if owner > 0 && owner != farm {
            continue; // pris par une autre ferme : ni disponible, ni à toi
        }
        let tag = m.tag_name().name();
        let mut c = Map::from_iter([("id".to_string(), id.into()), ("type".to_string(), clean(tag).into()), ("title".to_string(), title(names.lang, tag).into())]);
        c.insert("finished".into(), finished.into());
        // un état inconnu ne compte comme commencé que si une ferme a pris le contrat
        c.insert("inProgress".into(), (!finished && (matches!(status, "PREPARING" | "RUNNING") || owner > 0)).into());
        put(&mut c, "unsure", (!matches!(status, "CREATED" | "PREPARING" | "RUNNING" | "FINISHED" | "DISMISSED")).then_some(true));
        c.insert("mine".into(), (owner == farm).into());
        c.insert("farmId".into(), owner.into());
        put(&mut c, "field", child(m, "field").and_then(|f| attr(f, "id")).map(|f| f as i64).filter(|f| *f > 0));
        let left = child(m, "endDate").zip(now).and_then(|(end, now)| Some((attr(end, "endDay")? - now.day as f64) * 1440.0 + (attr(end, "endDayTime")? - now.ms) / 60_000.0));
        put(&mut c, "minutesLeft", left.map(|v| round(v.max(0.0), 0)));
        let info = child(m, "info");
        // 0 : pas encore calculé, le jeu ne l'enregistre qu'une fois le contrat pris (sauf les contrats forestiers)
        put(&mut c, "reward", within(info, "reward", 1e9).filter(|r| *r > 0.0).map(|r| round(r, 0)));
        put(&mut c, "completion", within(info, "completion", 1.0).map(|v| round(v * 100.0, 1)));
        let harvest = child(m, "harvest");
        let crop = harvest.and_then(|h| h.attribute("fruitType")).or(m.attribute("fruitType")).map(product).filter(|p| !p.is_empty());
        put(&mut c, "crop", crop.map(|p| names.of(&p)));
        put(&mut c, "liters", within(harvest, "expectedLiters", 1e9).filter(|l| *l > 0.0).map(|l| round(l, 0)));
        put(&mut c, "delivered", within(harvest, "depositedLiters", 1e9).filter(|l| *l > 0.0).map(|l| round(l, 0)));
        out.push(Value::Object(c));
    }
    out.into()
}

// --- lecture ------------------------------------------------------------------------------------------------------------

/// Le nom d'un produit : celui de la carte ou d'un mod, sinon le nôtre.
struct Names<'a> {
    goods: &'a Goods,
    lang: Lang,
}

impl Names<'_> {
    fn of(&self, product: &str) -> String {
        self.goods.names.get(product).cloned().unwrap_or_else(|| products::name(self.lang, product))
    }
}

/// Marché et contrats. `cut` reçoit les listes coupées.
pub fn read(placeables: Option<&str>, economy: Option<&str>, missions: Option<&str>, ctx: &Context, catalog: &mut Catalog, cut: &mut Cuts) -> Read {
    fn open<'a>(text: Option<&'a str>, root: &str) -> Option<Document<'a>> {
        document(text?).filter(|d| d.root_element().has_tag_name(root))
    }
    let (placeables, economy, missions) = (open(placeables, "placeables"), open(economy, "economy"), open(missions, "missions"));
    catalog.begin(ctx.mods.iter().map(|(name, ..)| name.as_str()));
    let trading = placeables.as_ref().zip(ctx.now).zip(multiplier(ctx.difficulty));
    let (places, hidden) = trading.as_ref().map(|((d, _), _)| stations(d.root_element(), ctx, catalog, cut)).unwrap_or_default();

    // un produit vient du jeu, de la carte ou d'un mod : ceux des bâtiments d'abord, les autres seulement s'il en manque encore
    let files = placeables.iter().flat_map(|d| children(d.root_element(), "placeable")).filter_map(|p| p.attribute("filename"));
    let used: BTreeSet<&str> = files.filter_map(|f| Some(f.strip_prefix("$moddir$")?.split_once('/')?.0)).collect();
    let declared = ctx.mods.iter().map(|(name, ..)| name.as_str()).filter(|n| !used.contains(n));
    let mods: Vec<String> = used.iter().copied().chain(declared).take(MAX_MODS).map(str::to_string).collect();
    let wanted: BTreeSet<String> = places.iter().flat_map(|s| s.offers.keys().cloned()).collect();
    let goods = catalog.goods(ctx.map_id, mods, wanted);
    let names = Names { goods: &goods, lang: catalog.lang() };
    let read = Read {
        market: trading.map(|((_, now), times)| market(&places, hidden, economy.as_ref(), &goods, &names, &now, times)),
        contracts: missions.as_ref().map(|d| contracts(d.root_element(), ctx.farm, ctx.now, &names, cut)),
        no_economy: economy.is_none(),
    };
    catalog.end();
    read
}

#[cfg(test)]
#[path = "trade_test.rs"]
pub mod tests;
