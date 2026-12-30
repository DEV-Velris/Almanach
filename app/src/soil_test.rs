//! Une petite carte inventée de 256 m, un champ par quart de terrain et une vigne, lue avec et sans ses couches.
use super::*;
use crate::data::{arr, f, list, s};
use crate::layers::tests::{gdm, grle, i3d};
use crate::save::tests::{tmp, write_zip};
use std::path::PathBuf;

pub const MAP: &str = "FS25_ValDEssai.Carte";
/// Types de la couche des cultures ; `mystery` n'a pas de fiche.
const TYPES: [&str; 6] = ["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"];

fn sheet(name: &str, states: &[&str], more: &str) -> String {
    let states: String = states.iter().map(|flags| format!("<foliageState name=\"x\" {flags}/>")).collect();
    format!("<foliageType><fruitType name=\"{name}\"><mapColors default=\"0.6 0.4 0.1 1\"/><harvest litersPerSqm=\"0.89\"/><seeding {more}/></fruitType><foliageLayer numDensityMapChannels=\"4\">{states}</foliageLayer></foliageType>")
}

/// (dossier FS25 du joueur, dossier du jeu). `types` : l'ordre des cultures dans la carte de ce PC.
pub fn world(tag: &str, types: &[&str]) -> (PathBuf, PathBuf) {
    let root = tmp(tag);
    let (docs, game) = (root.join("docs"), root.join("game"));
    let put = |path: &str, text: &str| {
        let path = game.join("data").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    std::fs::create_dir_all(game.join("data/vehicles")).unwrap();
    std::fs::create_dir_all(docs.join("mods")).unwrap();
    let ready = "isHarvestReady=\"true\"";
    let wheat = ["", "", "", ready, "isWithered=\"true\"", "", "isCut=\"true\""];
    put("maps/maps_fruitTypes.xml", "<map><fruitTypes><fruitType filename=\"$data/foliage/wheat/wheat.xml\"/><fruitType filename=\"$data/foliage/mystery/mystery.xml\"/><fruitType filename=\"$data/foliage/grass/grass.xml\"/></fruitTypes></map>");
    put("foliage/wheat/wheat.xml", &sheet("wheat", &wheat, ""));
    put("foliage/grass/grass.xml", &sheet("grass", &["", ready], "plantsWeed=\"false\""));
    put("maps/maps_fieldGround.xml", "<fieldGround><densityMaps><groundTypes firstChannel=\"0\" numChannels=\"4\"><stubbleTillage value=\"1\"/><cultivated value=\"2\"/><harvestReady value=\"12\"/><ranges><sowable firstValue=\"1\" lastValue=\"6\"/></ranges></groundTypes><sprayTypes firstChannel=\"7\" numChannels=\"3\"><liquidManure value=\"3\"/></sprayTypes><water firstChannel=\"10\" numChannels=\"1\"/></densityMaps></fieldGround>");
    let map = "<map width=\"256\" height=\"256\" imageFilename=\"maps/overview.png\"><filename>maps/carte.i3d</filename><farmlands filename=\"maps/farmlands.xml\"/><fruitTypes><fruitType filename=\"maps/grape.xml\"/></fruitTypes></map>";
    let lands = "<map><farmlands infoLayer=\"farmlands\" pricePerHa=\"50000\"><farmland id=\"1\" priceScale=\"1\"/><farmland id=\"2\" priceScale=\"0.5\"/><farmland id=\"3\" price=\"12345\"/><farmland id=\"4\"/><farmland id=\"5\"/><farmland id=\"6\" showOnFarmlandsScreen=\"false\"/><farmland id=\"999\"/></farmlands></map>";
    let outlines: Vec<Vec<[f64; 2]>> = FIELDS.iter().map(|(_, b)| vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]).chain([vec![[900.0, 0.0], [990.0, 0.0], [990.0, 90.0]]]).collect();
    // la même en carte du jeu, qui nomme elle-même la couche de ses parcelles, comme MapEU
    let here = |text: &str| text.replace("maps/", "$data/maps/mapEssai/").replace("infoLayer=\"farmlands\"", "densityMapFilename=\"$data/maps/mapEssai/data/infoLayer_farmlands.png\" numChannels=\"8\"");
    put("maps/mapEssai/mapEssai.xml", &here(map));
    put("maps/mapEssai/farmlands.xml", &here(lands));
    put("maps/mapEssai/grape.xml", &sheet("grape", &["", ready, "isCut=\"true\""], ""));
    put("maps/mapEssai/carte.i3d", &i3d(&outlines, types, 3, ""));
    std::fs::create_dir_all(game.join("data/maps/mapEssai/data")).unwrap();
    std::fs::write(game.join("data/maps/mapEssai/data/infoLayer_farmlands.grle"), grle(1, 1, |x, z| parcel(x as f64 - 127.5, z as f64 - 127.5) as u8)).unwrap();
    write_zip(&docs.join("mods/FS25_ValDEssai.zip"), &[
        ("modDesc.xml".into(), b"<modDesc><maps><map id=\"Carte\" configFilename=\"maps/carte.xml\"/></maps></modDesc>".to_vec()),
        ("maps/carte.xml".into(), map.into()),
        ("maps/farmlands.xml".into(), lands.into()),
        ("maps/grape.xml".into(), sheet("grape", &["", ready, "isCut=\"true\""], "").into_bytes()),
        ("maps/carte.i3d".into(), i3d(&outlines, types, 3, "").into_bytes()),
        ("maps/data/infoLayer_farmlands.grle".into(), grle(1, 1, |x, z| parcel(x as f64 - 127.5, z as f64 - 127.5) as u8)),
    ]);
    (docs, game)
}

/// (parcelle, champ en x0, z0, x1, z1)
const FIELDS: [(i64, [f64; 4]); 4] = [(1, [-110.0, -110.0, -20.0, -20.0]), (2, [20.0, -110.0, 110.0, -20.0]), (3, [-110.0, 20.0, -20.0, 110.0]), (5, [20.0, 70.0, 110.0, 120.0])];

fn parcel(x: f64, z: f64) -> i64 {
    match (x < 0.0, z < 0.0) {
        (true, true) => 1,
        (false, true) => 2,
        (true, false) => 3,
        (false, false) => if z < 64.0 { 4 } else { 5 },
    }
}

/// Les couches de la sauvegarde. Champ 1 : blé mûr analysé ; 2 : cultivé, sans culture ; 3 (au voisin) : herbe ; 5 : culture sans fiche ;
/// parcelle 4 : vigne, une rangée sur deux.
pub fn invented_layers() -> Layers {
    let at = |x: usize, z: usize, scale: f64| parcel((x as f64 + 0.5) * scale - 128.0, (z as f64 + 0.5) * scale - 128.0);
    let mut out = Layers::new();
    let mut put = |name: &'static str, bytes: Vec<u8>| drop(out.insert(name, Arc::new(bytes)));
    // la fane des pois : un bit au-dessus du stade, que la fiche dit d'ignorer
    put(FRUITS, gdm(4, 8, Some(3), |x, z| match at(x, z, 0.5) { 1 => 2 | (4 + 16) << 3, 3 => 5 | 1 << 3, 4 if x % 32 < 16 => 4 | 2 << 3, 5 => 3 | 4 << 3, _ => 0 }));
    put(GROUND, gdm(3, 11, None, |x, z| match at(x, z, 1.0) { 1 => 12 | 3 << 7, 2 => 2, _ => 1 | 1 << 10 }));
    put(WEEDS, gdm(4, 4, None, |x, z| match at(x, z, 0.5) { 1 => 5 * (x % 4 == 0) as u32, 2 => 1, _ => 0 }));
    put(STONES, gdm(3, 3, None, |x, z| match at(x, z, 1.0) { 2 => 3, 1 => 1, _ => 5 }));
    let level = |values: [u8; 5]| grle(1, 1, move |x, z| values[at(x, z, 1.0) as usize - 1]);
    put(SPRAY, level([2, 1, 0, 0, 0]));
    put(LIME, level([3, 0, 1, 1, 1]));
    put(PLOW, level([1; 5]));
    put(MULCH, level([0, 1, 0, 0, 0]));
    put(ROLLER, level([0; 5]));
    put(PF_COVER, level([2, 0, 2, 2, 2]));
    put(PF_NITROGEN, level([21, 40, 0, 0, 0]));
    put(PF_PH, level([13, 20, 0, 0, 0]));
    put(PF_SOIL, level([4 | 2, 1, 0, 0, 0]));
    put(PF_YIELD, level([21, 0, 0, 0, 0]));
    put(PF_SEED, level([2, 0, 0, 0, 0]));
    put(PF_XML, b"<precisionFarming><farmlandStatistics><farmlandStatistic farmlandId=\"1\"><periodCounter usedLime=\"10.5\"/><totalCounter usedLime=\"99.125\" yieldWeight=\"3\"/></farmlandStatistic></farmlandStatistics></precisionFarming>".to_vec());
    out
}

pub const LANDS: &str = "<farmlands><farmland id=\"1\" farmId=\"1\"/><farmland id=\"2\" farmId=\"1\"/><farmland id=\"3\" farmId=\"2\"/><farmland id=\"4\" farmId=\"1\"/><farmland id=\"5\" farmId=\"1\"/><farmland id=\"6\" farmId=\"0\"/></farmlands>";

pub fn saved_list() -> String {
    let field = |id: i64, crop: &str, stage: u32, ground: &str| format!("<field id=\"{id}\" plannedFruit=\"OAT\" fruitType=\"{crop}\" growthState=\"{stage}\" weedState=\"0\" stoneLevel=\"0\" groundType=\"{ground}\" sprayType=\"NONE\" sprayLevel=\"1\" limeLevel=\"2\" rollerLevel=\"0\" plowLevel=\"1\" stubbleShredLevel=\"0\" waterLevel=\"0\"/>");
    format!("<fields>{}{}{}{}</fields>", field(1, "WHEAT", 4, "HARVEST_READY"), field(2, "UNKNOWN", 0, "CULTIVATED"), field(3, "GRASS", 1, "STUBBLE_TILLAGE"), field(5, "MYSTERY", 4, "STUBBLE_TILLAGE"))
}

struct Bench {
    catalog: Catalog,
    root: PathBuf,
}

impl Bench {
    fn new(tag: &str, types: &[&str], game: bool, mods: bool) -> Bench {
        let (docs, game_dir) = world(tag, types);
        let mut catalog = Catalog::default();
        catalog.refresh(Lang::Fr, &if game { game_dir.display().to_string() } else { String::new() }, || if mods { vec![docs.clone()] } else { Vec::new() });
        Bench { catalog, root: docs.parent().unwrap().to_path_buf() }
    }

    fn read(&mut self, fields: &str, layers: &Layers, map_id: &str, pending: bool) -> Read {
        read(Some(fields), Some(LANDS), layers, &Context { farm: 1, map_id, mods: &[], precision: true, pending }, &mut self.catalog, &mut Cuts::new())
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn section<'a>(read: &'a Read, name: &str) -> &'a Value {
    read.sections.iter().find(|(n, _)| *n == name).map(|(_, v)| v).unwrap_or(&Value::Null)
}

fn field<'a>(read: &'a Read, name: &str, id: &str) -> &'a Value {
    list(section(read, name)).iter().find(|v| s(v, "id") == id).unwrap_or(&Value::Null)
}

#[test]
fn fields_come_from_the_layers_and_the_map() {
    let mut b = Bench::new("soil_full", &TYPES, true, true);
    let r = b.read(&saved_list(), &invented_layers(), MAP, false);
    assert_eq!(r.report, Report { skipped: 1, ..Default::default() }, "un contour hors du terrain n'est pas dessiné");
    let one = field(&r, "fields", "1");
    // au plus 20 points, comme le mod ; stade sans le bit de trop
    assert_eq!((s(one, "crop"), s(one, "cropTitle"), f(one, "growthState"), f(one, "maxHarvestState"), f(one, "samples")), ("WHEAT", "Blé", 4.0, 4.0, 20.0));
    assert_eq!((&one["harvestReady"], &one["withered"], &one["cut"], &one["readyPct"], &one["cropPct"]), (&json!(true), &json!(false), &json!(false), &json!(100), &json!(100)));
    assert_eq!((s(one, "groundType"), s(one, "sprayTypeName"), f(one, "areaHa"), f(one, "fieldAreaHa"), f(one, "x"), f(one, "z")), ("HARVEST_READY", "LIQUID_MANURE", 1.64, 0.81, -65.0, -65.0));
    assert_eq!(one["soil"], json!({"spray": 2.0, "lime": 3.0, "plow": 1.0, "mulch": 0.0, "roller": 0.0, "weed": 5.0, "stone": 0.0, "water": 0.0}), "1 : jamais de pierres");
    assert_eq!(arr(one, "weedStates")[5], json!(20), "les herbes sont cherchées autour du point");
    assert_eq!(one["pf"], json!({"sampled": 1.0, "nitrogen": 100.0, "ph": 6.0, "soilType": 3, "soilCounts": [0, 0, 20, 0], "yield": 100.0, "yieldShare": 1.0, "seedRate": 2}));
    assert_eq!(one["pfStats"], json!({"period": {"usedLime": 10.5}, "total": {"usedLime": 99.13, "yieldWeight": 3.0}}));

    let two = field(&r, "fields", "2");
    assert!(two.get("crop").is_none() && two.get("growthState").is_none(), "{two}");
    assert_eq!((s(two, "groundType"), f(&two["soil"], "stone"), f(&two["soil"], "weed")), ("CULTIVATED", 3.0, 0.0), "herbes pas encore levées");
    assert_eq!(two["pf"], json!({"sampled": 0.0, "yieldShare": 0.0}), "parcelle pas analysée : ni azote, ni pH, ni sol");

    let five = field(&r, "fields", "5");
    assert_eq!((s(five, "crop"), &five["unsure"], five.get("growthState"), five.get("harvestReady")), ("MYSTERY", &json!(true), None, None), "culture sans fiche");
    let three = field(&r, "otherfields", "3");
    assert_eq!((s(three, "crop"), s(three, "cropTitle"), &three["plantsWeed"], f(three, "samples"), three.get("pf")), ("GRASS", "Herbe", &json!(false), 9.0, None));
    assert_eq!((list(section(&r, "fields")).len(), list(section(&r, "otherfields")).len()), (3, 1));

    // terres, contours, vigne
    let lands = arr(section(&r, "farmlands"), "farmlands");
    let land = |id: i64| lands.iter().find(|l| f(l, "id") as i64 == id).unwrap();
    assert_eq!(lands.len(), 5, "ni la parcelle masquée ou sans surface, ni l'identifiant impossible");
    assert_eq!((f(land(1), "price"), f(land(2), "price"), f(land(3), "price"), &land(3)["owned"], &land(4)["hasField"]), (81_920.0, 40_960.0, 12_345.0, &json!(false), &json!(false)));
    assert_eq!(r.hectares, Some(4.92));
    let shapes = section(&r, "fieldshapes");
    assert_eq!((s(shapes, "mapId"), arr(shapes, "fields").len(), &arr(shapes, "fields")[0]["poly"]), (MAP, 4, &json!([-110.0, -110.0, -20.0, -110.0, -20.0, -20.0, -110.0, -20.0])));
    let vines = &arr(section(&r, "plantations"), "plantations")[0];
    let crops = arr(section(&r, "catalog"), "fruitTypes");
    assert_eq!(crops.iter().map(|c| s(c, "name")).collect::<Vec<_>>(), ["WHEAT", "MYSTERY", "GRASS", "GRAPE"], "celles du jeu puis celles de la carte");
    assert_eq!((f(vines, "farmlandId"), f(vines, "gs"), s(&crops[f(vines, "fruit") as usize - 1], "name"), arr(vines, "cells").len()), (4.0, 2.0, "GRAPE", 2 * 32), "toute la parcelle est peinte");
    let map = r.map.clone().unwrap();
    assert!(f(&map, "terrainSize") == 256.0 && s(&map, "imagePath").ends_with("mods/FS25_ValDEssai.zip/maps/overview.png"), "{map}");

    // une carte du jeu, lue dans son dossier : les mêmes champs
    let base = b.read(&saved_list(), &invented_layers(), "MapEssai", false);
    assert_eq!((&base.report, base.hectares), (&r.report, r.hectares));
    for name in ["fields", "otherfields", "farmlands", "catalog"] {
        assert_eq!(section(&base, name), section(&r, name), "{name}");
    }
    assert!(s(&base.map.unwrap(), "imagePath").ends_with("game/data/maps/mapEssai/overview.png"));
}

/// Sans la carte, sans le jeu ou sans les couches : un seul point par champ, pas de surface, et la raison.
#[test]
fn what_is_missing_is_never_invented() {
    let layers = invented_layers();
    let none = Layers::new();
    let mut b = Bench::new("soil_nomod", &TYPES, true, false);
    let r = b.read(&saved_list(), &layers, MAP, false);
    assert_eq!((r.report.no_map, r.report.detail, r.report.no_precision, r.hectares), (Some(Missing::NoMod), Detail::Single, true, None));
    let one = field(&r, "fields", "1");
    assert!(["areaHa", "fieldAreaHa", "x", "z"].iter().all(|k| one.get(*k).is_none()), "{one}");
    assert_eq!((s(one, "crop"), &one["harvestReady"], f(&one["soil"], "lime"), f(one, "samples"), &one["pf"]), ("WHEAT", &json!(true), 2.0, 1.0, &json!({"unread": true})));
    assert!(section(&r, "fieldshapes").is_null() && section(&r, "farmlands").is_null() && section(&r, "plantations").is_null() && r.map.is_none());
    assert_eq!(b.read(&saved_list(), &layers, "pdlc_grosPack.Carte", false).report.no_map, Some(Missing::Dlc));
    assert_eq!(b.read(&saved_list(), &layers, "MapInconnue", true).report, Report { no_map: Some(Missing::Unreadable), detail: Detail::Single, no_precision: true, ..Default::default() }, "rien à attendre du serveur");

    let mut b = Bench::new("soil_nogame", &TYPES, false, true);
    let r = b.read(&saved_list(), &layers, MAP, false);
    assert_eq!((r.report.no_map, r.report.detail), (None, Detail::Single), "sans le jeu, les types de sol n'ont pas de nom : fields.xml les donne");
    let one = field(&r, "fields", "1");
    assert_eq!((s(one, "crop"), &one["unsure"], s(one, "groundType"), f(one, "areaHa")), ("WHEAT", &json!(true), "HARVEST_READY", 1.64));

    // une culture qu'aucun fichier de ce PC ne nomme : la couche n'y voit rien, `fields.xml` dit laquelle
    let mut b = Bench::new("soil_foreign", &["decoFoliage", "wheat", "autre", "grape", "grass"], true, true);
    let r = b.read(&saved_list().replace("MYSTERY", "SAFRAN"), &layers, MAP, false);
    let five = field(&r, "fields", "5");
    assert_eq!((s(five, "crop"), s(five, "cropTitle"), &five["unsure"]), ("SAFRAN", "Safran", &json!(true)), "pas « vide »");

    // la carte est là, pas les couches : en attente, ou absentes
    let mut b = Bench::new("soil_nolayers", &TYPES, true, true);
    for (pending, detail) in [(true, Detail::Pending), (false, Detail::Single)] {
        let r = b.read(&saved_list(), &none, MAP, pending);
        assert_eq!((r.report.detail, r.report.no_precision, f(field(&r, "fields", "1"), "areaHa"), f(field(&r, "fields", "1"), "samples")), (detail, !pending, 1.64, 20.0f64.min(1.0)));
    }
    // une seule couche abîmée : la valeur de fields.xml pour elle seule
    let mut bad = invented_layers();
    bad.insert(LIME, Arc::new(vec![1, 2, 3]));
    let r = b.read(&saved_list(), &bad, MAP, false);
    assert_eq!((f(&field(&r, "fields", "1")["soil"], "lime"), f(&field(&r, "fields", "1")["soil"], "spray"), r.report.detail), (2.0, 2.0, Detail::Single));
    // ni couche ni valeur : le champ n'est pas montré
    let r = b.read(&saved_list().replace("limeLevel=\"2\"", ""), &bad, MAP, false);
    assert_eq!((list(section(&r, "fields")).len(), r.report.unread), (0, 4));
    // fichiers de la sauvegarde absents ou abîmés
    let ctx = Context { farm: 1, map_id: MAP, mods: &[], precision: false, pending: false };
    for (fields, lands) in [(None, Some(LANDS)), (Some("<fields>"), Some(LANDS)), (Some("<fields/>"), None), (Some("<autre/>"), Some(LANDS))] {
        let r = read(fields, lands, &layers, &ctx, &mut b.catalog, &mut Cuts::new());
        assert!(r.report.no_fields && r.sections.is_empty());
    }
}

/// La carte de ce PC a ses cultures dans un autre ordre que celle de la sauvegarde : aucun nom faux.
#[test]
fn another_version_of_the_map_is_noticed() {
    let list_of = |n: i64| (0..n).map(|k| saved_list().replace("<fields>", "").replace("</fields>", "").replace("id=\"", &format!("id=\"{}", if k == 0 { String::new() } else { k.to_string() }))).collect::<String>();
    assert!(list_of(1).contains("id=\"5\""));
    // assez de champs pour juger : les mêmes contours, coupés en deux dans la vraie vie ; ici `agrees` est regardé directement
    assert!(agrees([false; JUDGED - 1].into_iter()) && !agrees([false; JUDGED].into_iter()) && agrees([true, true, true, false, false].into_iter()) && !agrees([true, true, false, false, false].into_iter()));
    let mut b = Bench::new("soil_types", &["wheat"], true, true);
    let r = b.read(&saved_list(), &invented_layers(), MAP, false);
    // la carte ne connaît que le type 1 : ce que `fields.xml` dit du champ, rien d'autre
    let one = field(&r, "fields", "1");
    assert_eq!((s(one, "crop"), f(one, "samples"), f(one, "areaHa")), ("WHEAT", 1.0, 1.64));
    assert_eq!(s(field(&r, "otherfields", "3"), "crop"), "GRASS");
}

#[test]
fn the_centre_is_far_from_every_side() {
    // un « L » : son centre de gravité est dehors ou au bord, pas le point le plus profond
    let l = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 20.0], [20.0, 20.0], [20.0, 100.0], [0.0, 100.0]];
    let c = centre(&l);
    assert!(depth(&l, c) > 11.0 && depth(&l, centroid(&l)) < 0.0, "{c:?}");
    // contours dégénérés : une réponse, vite
    let start = std::time::Instant::now();
    let spikes: Vec<[f64; 2]> = (0..4000).map(|i| [i as f64 / 100.0, if i % 2 == 0 { 0.0 } else { 90.0 }]).collect();
    for poly in [spikes, vec![[0.0; 2]; 3], vec![[0.0, 0.0], [1000.0, 0.001], [0.0, 0.002]]] {
        let c = centre(&poly);
        let mut grid = Vec::new();
        Cover::read(&poly, &mut { MAX_CROSSINGS }).unwrap().points(&mut grid);
        assert!(grid.len() <= 3 * COVER_POINTS as usize && sample_points(&poly, c).len() <= POINTS);
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
}

/// Les points de couverture gardés ligne par ligne sont ceux qu'on trouve en essayant tous les côtés sur chaque ligne.
#[test]
fn cover_points_are_those_of_every_line() {
    let slow = |poly: &[[f64; 2]]| {
        let (lo, hi) = bounds(poly);
        let step = ((hi[0] - lo[0]) * (hi[1] - lo[1]) / COVER_POINTS).sqrt().max(2.0);
        let mut out = Vec::new();
        for row in 0..((hi[1] - lo[1]) / step) as usize + 1 {
            let z = lo[1] + (row as f64 + 0.5) * step;
            let mut cuts: Vec<f64> = poly.iter().zip(poly.iter().cycle().skip(1)).filter_map(|(a, b)| crossing(a, b, z)).collect();
            cuts.sort_by(f64::total_cmp);
            for pair in cuts.chunks_exact(2) {
                let mut x = pair[0] + step / 2.0;
                while x < pair[1] {
                    out.push([x, z]);
                    x += step;
                }
            }
        }
        out
    };
    let star = |n: usize, size: f64| (0..n).map(|i| (i as f64 * std::f64::consts::TAU / n as f64, size * (0.4 + 0.6 * ((i * 7919) % 101) as f64 / 101.0))).map(|(a, r)| [r * a.cos() - 300.0, r * a.sin() + 77.7]).collect::<Vec<_>>();
    for poly in [star(5, 40.0), star(60, 300.0), star(701, 900.0), vec![[0.0, 0.0], [100.0, 0.0], [100.0, 20.0], [20.0, 20.0], [20.0, 100.0], [0.0, 100.0]], vec![[-3.0, -1000.0], [9.0, -1000.0], [14.0, 1000.0], [2.0, 1000.0]], vec![[5.0, 5.0]; 3]] {
        let (mut left, mut points) = (MAX_CROSSINGS, Vec::new());
        Cover::read(&poly, &mut left).unwrap().points(&mut points);
        assert_eq!(points, slow(&poly));
        assert!(poly.len() == 3 || points.len() > 100, "{}", points.len());
    }
}

/// Une carte de 16 km sans aucun champ, puis des champs très étroits aux milliers de sommets : mémoire et temps bornés, et ce qui est
/// écarté est compté.
#[test]
fn a_hostile_map_stays_light() {
    let lands = |n: usize| {
        let text = format!("<farmlands>{}</farmlands>", (1..=n).map(|id| format!("<farmland id=\"{id}\"/>")).collect::<String>());
        El::copy(document(&text).unwrap().root_element(), 0).unwrap()
    };
    let start = std::time::Instant::now();
    let mut map = Ground { terrain: MAX_TERRAIN, ..Default::default() };
    map.read_lands(&lands(1), &Grle::open(&grle(1, 1, |_, _| 1)).unwrap(), Scene::default()).unwrap();
    println!("{} cases, {} Ko, en {:?}", map.tiles.len(), map.tiles.capacity() * size_of::<Tile>() / 1024, start.elapsed());
    assert_eq!(map.tiles.len(), 1024 * 1024);
    assert!(map.tiles.capacity() * size_of::<Tile>() <= 8 * 1024 * 1024);
    assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());

    // une parcelle par bande de 64 m, un champ de 3 m de large et de 16 km de long dans chacune, dont chaque côté le traverse en entier
    // (les deux premiers sommets lui donnent une surface : sans elle, il serait écarté avant)
    let spikes = |k: usize| {
        let left = (k as f64 - 128.0) * 64.0 + 30.0;
        let zigzag = (0..3998).map(|i| [left + 3.0 + ((i * 7919) % 4000) as f64 * 3.0 / 4000.0, if i % 2 == 0 { -8100.0 } else { 8100.0 }]);
        let poly: Vec<[f64; 2]> = [[left, 8100.0], [left, -8100.0]].into_iter().chain(zigzag).collect();
        assert!(area(&poly) > 1000.0);
        poly
    };
    let plain = vec![[6400.0, 0.0], [6450.0, 0.0], [6450.0, 90.0], [6400.0, 90.0]];
    let layer = grle(1, 1, |x, _| if x < 50 { x as u8 + 1 } else { 60 });
    let mut map = Ground { terrain: MAX_TERRAIN, ..Default::default() };
    let mut scene = Scene::default();
    scene.fields = (0..49).map(spikes).chain([plain]).collect();
    let start = std::time::Instant::now();
    map.read_lands(&lands(60), &Grle::open(&layer).unwrap(), scene).unwrap();
    println!("{} contours écartés, en {:?}", map.skipped, start.elapsed());
    assert_eq!((map.skipped, map.fields.iter().map(|o| o.farmland).collect::<Vec<_>>()), (49, vec![60]), "un champ ordinaire se lit encore après eux");
    assert!(map.fields.iter().map(|o| o.cover.spans.len()).sum::<usize>() <= MAX_CROSSINGS / 2);
    assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());
}

/// Ce que la vraie carte permet de vérifier de plus que la comparaison champ par champ : le centre des champs, et les plantations, dont la
/// fiche de culture (celle du jeu) n'est pas dans les données d'essai.
pub fn check_real_map(map: &Ground, layers: &Layers, exported: &dyn Fn(&str) -> Value) {
    let shapes = exported("fieldshapes");
    let engine: HashMap<i64, [f64; 2]> = arr(&shapes, "fields").iter().map(|s| (f(s, "farmlandId") as i64, [f(s, "x"), f(s, "z")])).collect();
    let mut far: Vec<f64> = map.fields.iter().map(|o| (o.centre[0] - engine[&o.farmland][0]).hypot(o.centre[1] - engine[&o.farmland][1])).collect();
    far.sort_by(f64::total_cmp);
    println!("centre des champs : écart médian {:.1} m, 9 sur 10 sous {:.1}, au plus {:.1}", far[far.len() / 2], far[far.len() * 9 / 10], far[far.len() - 1]);
    assert!(far[far.len() / 2] < 1.0 && far[far.len() * 9 / 10] < 5.0);

    let mut left = MAX_CROSSINGS;
    assert!(map.fields.iter().all(|o| Cover::read(&o.poly, &mut left).is_some()));
    println!("croisements des lignes de couverture : {}, {} cases sans champ", MAX_CROSSINGS - left, map.tiles.len());
    assert!((MAX_CROSSINGS - left) * 10 < MAX_CROSSINGS, "la borne reste loin d'une vraie carte");
    let mut map = Ground { terrain: map.terrain, type_bits: map.type_bits, types: map.types.clone(), crops: map.crops.clone(), lands: map.lands.clone(), tiles: map.tiles.clone(), ..Default::default() };
    for c in map.crops.iter_mut().filter(|c| c.stages.is_none()) {
        c.stages = Some(Stages { mask: 15, ..Default::default() });
    }
    let (ours, theirs) = (plantations(&map, &Gdm::open(&layers[FRUITS]).unwrap()).unwrap(), exported("plantations"));
    let brief = |v: &Value| {
        let cells: BTreeSet<(i64, i64)> = arr(v, "cells").chunks(2).map(|c| (c[0].as_f64().unwrap() as i64, c[1].as_f64().unwrap() as i64)).collect();
        (f(v, "farmlandId"), f(v, "fruit"), f(v, "gs"), f(v, "areaHa"), cells)
    };
    assert_eq!(ours.iter().map(brief).collect::<Vec<_>>(), arr(&theirs, "plantations").iter().map(brief).collect::<Vec<_>>(), "culture, stade et cases des vignes");
}
