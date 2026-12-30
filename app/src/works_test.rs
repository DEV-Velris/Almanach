//! Usines et stockages inventés : un moulin, un silo double, un silo-couloir, des entrepôts, une usine de DLC et une d'un mod absent.
use super::*;
use crate::data::{arr, f, s};
use crate::herd::tests::MAP;
use crate::settings::Lang;
use std::path::PathBuf;

const MILL: &str = "<placeable><storeData><name>Moulin des Prés</name></storeData><productionPoint><productions>\
    <production id=\"farine\" name=\"%s (%s)\" params=\"$l10n_fillType_flour|$l10n_fillType_wheat\" cyclesPerHour=\"60\" costsPerActiveHour=\"2\">\
    <inputs><input fillType=\"wheat\" amount=\"10\"/></inputs><outputs><output fillType=\"FLOUR\" amount=\"8\"/></outputs></production>\
    <production id=\"huile\" cyclesPerMonth=\"240\" costsPerActiveMonth=\"24\"><inputs><input fillType=\"SUNFLOWER\" amount=\"6\"/></inputs><outputs><output fillType=\"SUNFLOWER_OIL\"/></outputs></production>\
    <production id=\"gaz\" name=\"Gaz\" cyclesPerMinute=\"1\" costsPerActiveMinute=\"0.5\"><inputs><input fillType=\"MANURE\" amount=\"1\"/></inputs>\
    <outputs><output fillType=\"ELECTRICCHARGE\" amount=\"5\" sellDirectly=\"true\"/><output fillType=\"DIGESTATE\" amount=\"2\"/></outputs></production>\
    <production id=\"melange\" name=\"Mélange\" cyclesPerHour=\"1\"><inputs><input fillType=\"OAT\" amount=\"1\" mix=\"1\"/><input fillType=\"BARLEY\" amount=\"1\" mix=\"1\"/></inputs><outputs><output fillType=\"FLOUR\"/></outputs></production>\
    <production id=\"brut\" name=\"Brut\" cyclesPerHour=\"1\"><inputs/><outputs><output fillType=\"RESINE\"/></outputs></production></productions>\
    <storage><capacity fillType=\"WHEAT\" capacity=\"1000\"/><capacity fillType=\"FLOUR\" capacity=\"500\"/><capacity fillType=\"SUNFLOWER\" capacity=\"300\"/>\
    <capacity fillType=\"SUNFLOWER_OIL\" capacity=\"100\"/><capacity fillType=\"MANURE\" capacity=\"50\"/><capacity fillType=\"DIGESTATE\" capacity=\"10\"/></storage></productionPoint></placeable>";

const SILO: &str = "<placeable><storeData><name>$l10n_shopItem_farmSilo</name></storeData><silo><storages><storage fillTypeCategories=\"farmSilo\" capacity=\"4000\"/>\
    <storage fillTypes=\"SUGARBEET POTATO\"><capacity fillType=\"SUGARBEET\" capacity=\"600\"/><capacity fillType=\"POTATO\" capacity=\"900\"/></storage></storages></silo></placeable>";

const BUNKER: &str = "<placeable><storeData><name>Couloir</name></storeData><bunkerSilo acceptedFillTypes=\"chaff\" inputFillType=\"chaff\" outputFillType=\"silage\"/></placeable>";
const BARN: &str = "<placeable><storeData><name>Hangar</name></storeData><objectStorage capacity=\"40\"/><manureHeap capacity=\"9000\"/></placeable>";
const SHED: &str = "<placeable><storeData><name>Remise</name></storeData><objectStorage/></placeable>";
const SHOP: &str = "<placeable><storeData><name>Boutique</name></storeData><productionPoint/></placeable>";

/// `herd::tests::world`, plus les fiches ci-dessus dans la carte, qui nomme aussi ses produits.
pub fn world(tag: &str) -> (PathBuf, PathBuf) {
    let (docs, game) = crate::herd::tests::world(tag);
    let map = docs.join("mods/FS25_Carte");
    for (name, text) in [("moulin.xml", MILL), ("silo.xml", SILO), ("couloir.xml", BUNKER), ("hangar.xml", BARN), ("remise.xml", SHED), ("boutique.xml", SHOP)] {
        std::fs::write(map.join(name), text).unwrap();
    }
    let types = "<map><fillTypes><fillType name=\"wheat\" title=\"Blé du pays\"/><fillType name=\"TOMME\" title=\"$l10n_frais\"/><fillType name=\"PERDU\" title=\"$l10n_introuvable\"/></fillTypes></map>";
    std::fs::write(map.join("maps/produits.xml"), types).unwrap();
    std::fs::write(map.join("maps/map.xml"), "<map><fillTypes filename=\"maps/produits.xml\"/><animals filename=\"maps/animaux.xml\"><food filename=\"maps/aliments.xml\"/></animals></map>").unwrap();
    (docs, game)
}

fn one(id: &str, file: &str, farm: u32, inside: &str) -> String {
    format!("<placeable filename=\"{file}\" uniqueId=\"{id}\" position=\"0 0 0\" farmId=\"{farm}\">{inside}</placeable>")
}

fn stock(rows: &[(&str, f64)]) -> String {
    rows.iter().map(|(p, l)| format!("<node fillType=\"{p}\" fillLevel=\"{l}\"/>")).collect()
}

fn mill(chains: &[&str], more: &str, rows: &[(&str, f64)]) -> String {
    let on: String = chains.iter().map(|c| format!("<production id=\"{c}\" isEnabled=\"true\"/>")).collect();
    format!("<productionPoint productionCostsToClaim=\"1.234\">{on}{more}<storage farmId=\"1\">{}</storage></productionPoint>", stock(rows))
}

pub fn invented_placeables() -> String {
    let bale = |kind: &str, level: u32| format!("<object className=\"Bale\" filename=\"b.xml\" fillType=\"{kind}\" fillLevel=\"{level}\" farmId=\"1\"/>");
    let bales = bale("STRAW", 4000).repeat(3) + &bale("STRAW", 1200) + &bale("SILAGE", 5000).repeat(2) + "<object className=\"Vehicle\" filename=\"p.xml\"/>";
    [
        one("moulin", "$moddir$FS25_Carte/moulin.xml", 1, &mill(&["farine", "gaz"], "<directSellFillType>FLOUR</directSellFillType><autoDeliverFillType> DIGESTATE </autoDeliverFillType>", &[("WHEAT", 500.4), ("FLOUR", 20.0), ("SUNFLOWER_OIL", 7.0)])),
        one("usine_dlc", "$pdlcdir$grosPack/placeables/conserverie.xml", 1, &mill(&["bocaux"], "", &[("CARROT", 800.0), ("PRESERVEDCARROTS", 40.0)])).replacen("<placeable ", "<placeable modName=\"pdlc_grosPack\" ", 1),
        one("silo", "$moddir$FS25_Carte/silo.xml", 1, &format!("<silo><storage index=\"1\" farmId=\"1\">{}</storage><storage index=\"2\" farmId=\"1\">{}</storage></silo>", stock(&[("WHEAT", 3000.0), ("OAT", 0.0), ("MAIZE", 500.0)]), stock(&[("SUGARBEET", 590.0)]))),
        one("silo_absent", "$moddir$FS25_Absent/cuve.xml", 1, &format!("<silo><storage index=\"1\" farmId=\"1\">{}</storage></silo>", stock(&[("TOMME", 60.0)]))),
        one("cuve", "$moddir$FS25_Carte/cuve.xml", 1, &format!("<siloExtension farmId=\"1\">{}</siloExtension>", stock(&[("LIQUIDMANURE", 200.0)]))),
        one("couloir", "$moddir$FS25_Carte/couloir.xml", 1, "<bunkerSilo state=\"0\" fillLevel=\"2000\" compactedFillLevel=\"310\" fermentingTime=\"0\"/>"),
        one("hangar", "$moddir$FS25_Carte/hangar.xml", 1, &format!("<objectStorage>{bales}</objectStorage><manureHeap manureToDrop=\"0\"/>")),
        one("remise", "$moddir$FS25_Carte/remise.xml", 1, ""),
        one("boutique", "$moddir$FS25_Carte/boutique.xml", 1, "<productionPoint/>"),
        one("commun", "$moddir$FS25_Carte/remise.xml", 0, &format!("<objectStorage>{}</objectStorage>", bale("DRYGRASS_WINDROW", 100))),
        one("commun_vide", "$moddir$FS25_Carte/remise.xml", 0, ""),
        one("voisin", "$moddir$FS25_Carte/moulin.xml", 2, &mill(&["farine"], "", &[])),
        one("maison", "data/maison.xml", 1, "<farmhouse/>"),
    ]
    .concat()
}

pub fn invented_pallets() -> String {
    let pallet = |farm: u32, kind: &str, level: f64, mark: &str| format!("<vehicle filename=\"data/objects/p.xml\" uniqueId=\"p{farm}{kind}{level}\" farmId=\"{farm}\"><fillUnit><unit index=\"1\" fillType=\"{kind}\" fillLevel=\"{level}\"/></fillUnit>{mark}</vehicle>");
    [pallet(1, "LIME", 1000.0, "<pallet/>"), pallet(1, "LIME", 436.3, "<pallet/>"), pallet(1, "SEEDS", 0.0, "<pallet/>"), pallet(2, "LIME", 5.0, "<pallet/>"), pallet(1, "WHEAT", 9000.0, "")].concat()
}

pub fn invented_items() -> String {
    let bale = |class: &str, farm: &str, kind: &str, more: &str| format!("<item className=\"{class}\" farmId=\"{farm}\" fillType=\"{kind}\" fillLevel=\"6000\">{more}</item>");
    let wet = "<fermentation isFermenting=\"true\" time=\"5\"/>";
    ["<items>", &bale("Bale", "1", "GRASS_WINDROW", wet), &bale("PackedBale", "0", "GRASS_WINDROW", ""), &bale("Bale", "2", "STRAW", ""), &bale("Bale", "1", "STRAW", "<fermentation isFermenting=\"false\"/>"), &bale("Autre", "1", "STRAW", ""), "</items>"].concat()
}

struct Bench {
    dir: PathBuf,
    catalog: Catalog,
}

impl Bench {
    fn new(tag: &str) -> Bench {
        let (docs, game) = world(tag);
        let mut catalog = Catalog::default();
        catalog.refresh(Lang::Fr, game.to_str().unwrap(), || vec![docs.clone()]);
        Bench { dir: docs.parent().unwrap().to_path_buf(), catalog }
    }
    fn read(&mut self, placeables: &str, cut: &mut Cuts) -> Read {
        let mods = [("pdlc_grosPack".to_string(), "Gros Pack".to_string(), "1".to_string())];
        let ctx = Context { farm: 1, map_id: MAP, mods: &mods };
        let vehicles = format!("<vehicles>{}</vehicles>", invented_pallets());
        read(Some(&format!("<placeables>{placeables}</placeables>")), Some(&vehicles), Some(&invented_items()), &ctx, &mut self.catalog, cut)
    }
    /// Le moulin dans cet état.
    fn mill(&mut self, chains: &[&str], more: &str, rows: &[(&str, f64)]) -> Value {
        let read = self.read(&one("moulin", "$moddir$FS25_Carte/moulin.xml", 1, &mill(chains, more, rows)), &mut Cuts::new());
        read.productions.unwrap()[0].clone()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn get<'a>(list: &'a Value, key: &str, wanted: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|v| v[key] == wanted).unwrap_or(&Value::Null)
}

#[test]
fn a_factory_joins_the_save_and_its_recipes() {
    let mut b = Bench::new("works");
    let mut cut = Cuts::new();
    let read = b.read(&invented_placeables(), &mut cut);
    assert!(cut.is_empty() && !read.no_items);
    let sites = read.productions.unwrap();
    assert_eq!(sites.as_array().unwrap().iter().map(|v| s(v, "id")).collect::<Vec<_>>(), ["moulin", "usine_dlc"], "ni voisin, ni bâtiment sans chaîne");
    let m = get(&sites, "id", "moulin");
    assert_eq!((s(m, "name"), &m["active"], &m["enabledChains"], &m["sharedThroughput"], &m["costToClaim"]), ("Moulin des Prés", &json!(true), &json!(2), &json!(true), &json!(1.23)));
    let chains = &m["chains"];
    let flour = get(chains, "id", "farine");
    assert_eq!((s(flour, "name"), f(flour, "cyclesPerHour"), f(flour, "cyclesPerMonth"), f(flour, "costsPerActiveHour")), ("Farine (Blé)", 60.0, 1440.0, 2.0));
    assert_eq!(flour["inputs"], json!([{"fillType": "WHEAT", "title": "Blé du pays", "amountPerCycle": 10.0}]), "le produit garde le nom de la carte");
    let oil = get(chains, "id", "huile");
    assert_eq!((s(oil, "name"), f(oil, "cyclesPerHour"), f(oil, "costsPerActiveHour"), s(oil, "status")), ("Huile de tournesol", 10.0, 1.0, "inactive"));
    let gas = get(chains, "id", "gaz");
    assert_eq!((f(gas, "cyclesPerHour"), f(gas, "costsPerActiveHour"), arr(gas, "outputs").len()), (60.0, 30.0, 2));
    assert!(get(chains, "id", "melange").get("costsPerActiveHour").is_none(), "coût absent : pas 0");

    assert_eq!(get(&m["inputs"], "fillType", "WHEAT"), &json!({"fillType": "WHEAT", "title": "Blé du pays", "level": 500.0, "capacity": 1000.0, "needed": true}));
    assert_eq!(get(&m["inputs"], "fillType", "SUNFLOWER"), &json!({"fillType": "SUNFLOWER", "title": "Tournesols", "level": 0.0, "capacity": 300.0, "needed": false}), "vide : le jeu n'écrit rien");
    assert!(get(&m["inputs"], "fillType", "OAT").get("capacity").is_none(), "contenance que la fiche ne donne pas");
    let mode = |p: &str| s(get(&m["outputs"], "fillType", p), "mode").to_string();
    assert_eq!((mode("FLOUR"), mode("DIGESTATE"), mode("SUNFLOWER_OIL")), ("sell".into(), "deliver".into(), "keep".into()));
    assert!(get(&m["outputs"], "fillType", "ELECTRICCHARGE").is_null(), "vendue sans stock");
}

/// L'état est recalculé : il faut de quoi tenir une minute, en entrée comme en place de sortie.
#[test]
fn a_chain_state_follows_one_minute_of_stock() {
    let mut b = Bench::new("works_state");
    let mut state = |chains: &[&str], more: &str, rows: &[(&str, f64)]| {
        let m = b.mill(chains, more, rows);
        let c = get(&m["chains"], "id", chains[0]).clone();
        assert_eq!(c["active"], json!(c["status"] == "running"));
        s(&c, "status").to_string()
    };
    assert_eq!(state(&["farine"], "", &[]), "missing_inputs");
    assert_eq!(state(&["farine"], "", &[("WHEAT", 9.9)]), "missing_inputs");
    assert_eq!(state(&["farine"], "", &[("WHEAT", 10.0)]), "running");
    assert_eq!(state(&["farine", "huile"], "", &[("WHEAT", 5.0)]), "running", "débit partagé en deux");
    assert_eq!(state(&["farine"], "", &[("WHEAT", 500.0), ("FLOUR", 493.0)]), "no_output_space");
    assert_eq!(state(&["farine"], "", &[("WHEAT", 500.0), ("FLOUR", 492.0)]), "running");
    assert_eq!(state(&["farine"], "<directSellFillType>FLOUR</directSellFillType>", &[("WHEAT", 500.0), ("FLOUR", 500.0)]), "running", "sortie vendue");
    assert_eq!(state(&["gaz"], "", &[("MANURE", 40.0), ("DIGESTATE", 10.0)]), "no_output_space");
    assert_eq!(state(&["gaz"], "", &[("MANURE", 40.0)]), "running", "l'électricité ne se stocke pas");
    // ce qu'on ne sait pas calculer n'est ni « en marche » ni « bloqué »
    assert_eq!(state(&["melange"], "", &[]), "unsure");
    assert_eq!(state(&["brut"], "", &[]), "unsure", "contenance de sortie inconnue");
    assert_eq!(state(&["disparue"], "", &[]), "unsure", "chaîne que la fiche n'a pas");
}

#[test]
fn a_factory_without_its_sheet_shows_only_what_is_saved() {
    let mut b = Bench::new("works_dlc");
    let read = b.read(&invented_placeables(), &mut Cuts::new());
    let sites = read.productions.unwrap();
    let d = get(&sites, "id", "usine_dlc");
    assert_eq!((s(d, "name"), s(d, "sheet"), s(d, "source")), ("conserverie (DLC)", "dlc", "Gros Pack"));
    assert_eq!(d["chains"], json!([{"id": "bocaux", "name": "bocaux", "status": "unsure", "enabled": true, "active": false, "inputs": [], "outputs": []}]));
    assert_eq!(d["stocks"], json!([{"fillType": "CARROT", "title": "Carottes", "level": 800.0}, {"fillType": "PRESERVEDCARROTS", "title": "Carottes en conserve", "level": 40.0}]));
    for key in ["sharedThroughput", "inputs", "outputs"] {
        assert!(d.get(key).is_none(), "{key} inventé");
    }
}

#[test]
fn stores_give_what_they_hold_and_never_an_invented_zero() {
    let mut b = Bench::new("works_stores");
    let storage = b.read(&invented_placeables(), &mut Cuts::new()).storage;
    let rows: Vec<(&str, &str)> = arr(&storage, "silos").iter().map(|v| (s(v, "id"), s(v, "kind"))).collect();
    let expected = [("silo", "silo"), ("silo", "silo"), ("silo_absent", "silo"), ("cuve", "siloExtension"), ("couloir", "bunkerSilo"), ("hangar", "manureHeap"), ("hangar", "objectStorage"), ("remise", "objectStorage"), ("commun", "objectStorage")];
    assert_eq!(rows, expected, "un entrepôt vide de la ferme se voit, pas celui de la carte");
    let row = |i: usize| &arr(&storage, "silos")[i];
    assert_eq!((s(row(0), "name"), f(row(0), "capacity"), f(row(1), "capacity")), ("Silo de ferme", 4000.0, 900.0));
    assert_eq!(row(0)["contents"], json!([{"fillType": "MAIZE", "title": "Maïs", "level": 500.0}, {"fillType": "WHEAT", "title": "Blé du pays", "level": 3000.0}]));
    assert_eq!(row(1)["contents"], json!([{"fillType": "SUGARBEET", "title": "Betteraves sucrières", "level": 590.0, "capacity": 600.0}]));
    assert_eq!((s(row(2), "sheet"), row(2).get("capacity")), ("no_mod", None));
    assert_eq!(row(2)["contents"], json!([{"fillType": "TOMME", "title": "Fourrage frais", "level": 60.0}]), "texte de la carte");
    assert_eq!((f(row(3), "capacity"), f(&row(3)["contents"][0], "level")), (4000.0, 200.0));
    assert_eq!((s(row(4), "state"), f(row(4), "compactedPct"), s(&row(4)["contents"][0], "fillType"), row(4).get("capacity")), ("FILL", 15.0, "CHAFF", None));
    assert_eq!((&row(5)["unknown"], f(row(5), "capacity"), arr(row(5), "contents").len()), (&json!(true), 9000.0, 0), "tas : contenu inconnu, pas vide");
    assert_eq!((f(row(6), "stored"), f(row(6), "capacity"), f(row(6), "unread")), (7.0, 40.0, 1.0));
    let lots: Vec<(&str, f64, f64)> = arr(row(6), "contents").iter().map(|c| (s(c, "fillType"), f(c, "level"), f(c, "count"))).collect();
    assert_eq!(lots, [("STRAW", 12000.0, 3.0), ("STRAW", 1200.0, 1.0), ("SILAGE", 10000.0, 2.0)]);
    assert_eq!((f(row(7), "stored"), f(row(7), "capacity")), (0.0, 250.0));
    assert_eq!(storage["pallets"], json!([{"fillType": "LIME", "title": "Chaux", "count": 2, "level": 1436.0, "fermenting": 0}]));
    assert_eq!(storage["bales"], json!([{"fillType": "GRASS_WINDROW", "title": "Herbe", "count": 2, "level": 12000.0, "fermenting": 1}, {"fillType": "STRAW", "title": "Paille", "count": 1, "level": 6000.0, "fermenting": 0}]));
}

/// Un silo-couloir fermé, fermenté, puis ouvert ; sans fiche, son contenu garde son volume mais pas de nom.
#[test]
fn bunkers_say_their_stage() {
    let mut b = Bench::new("works_bunker");
    let mut look = |file: &str, state: &str, time: &str| {
        let body = one("c", file, 1, &format!("<bunkerSilo state=\"{state}\" fillLevel=\"100\" compactedFillLevel=\"900\" fermentingTime=\"{time}\"/>"));
        let row = b.read(&body, &mut Cuts::new()).storage["silos"][0].clone();
        (s(&row, "state").to_string(), s(&row["contents"][0], "fillType").to_string(), row.get("fermentingPct").is_some(), f(&row, "compactedPct"))
    };
    let own = "$moddir$FS25_Carte/couloir.xml";
    assert_eq!(look(own, "1", "5000"), ("CLOSED".into(), "CHAFF".into(), false, 100.0), "durée non vérifiée : pas de pourcentage");
    assert_eq!(look(own, "2", "0"), ("FERMENTED".into(), "SILAGE".into(), true, 100.0));
    assert_eq!(look(own, "3", "0"), ("DRAIN".into(), "SILAGE".into(), true, 100.0));
    assert_eq!(look("$moddir$FS25_Absent/x.xml", "3", "0").1, "");
    assert_eq!(look(own, "9", "0"), ("".into(), "".into(), true, 100.0), "état inconnu : produit inconnu");
}

/// Un stockage du bâtiment sans contenance connue : le total de l'écran serait faux, aucune n'est donnée.
#[test]
fn a_partly_known_silo_has_no_capacity() {
    let mut b = Bench::new("works_partial");
    let body = one("s", "$moddir$FS25_Carte/silo.xml", 1, "<silo><storage index=\"1\"/><storage index=\"7\"/><storage index=\"0\"/><storage index=\"2\" farmId=\"2\"/></silo>");
    let storage = b.read(&body, &mut Cuts::new()).storage;
    assert_eq!((arr(&storage, "silos").len(), arr(&storage, "silos").iter().any(|v| v.get("capacity").is_some())), (3, false));
}

#[test]
fn a_missing_file_hides_only_its_own_part() {
    let ctx = Context { farm: 1, map_id: "", mods: &[] };
    let look = |p: Option<&str>, v: Option<&str>, i: Option<&str>| {
        let r = read(p, v, i, &ctx, &mut Catalog::default(), &mut Cuts::new());
        (r.productions.is_some(), ["silos", "pallets", "bales"].map(|k| r.storage.get(k).is_some()), r.no_items)
    };
    assert_eq!(look(None, None, None), (false, [false; 3], true));
    assert_eq!(look(Some("<placeables/>"), Some("<vehicles/>"), Some("<items/>")), (true, [true; 3], false));
    assert_eq!(look(Some("<placeables><placeable"), Some("<vehicles/>"), Some("<autre/>")), (false, [false, true, false], true));
    // valeurs absurdes : ni panique, ni nombre inventé
    let odd = "<placeables><placeable farmId=\"1\"><silo/></placeable><placeable farmId=\"1\" uniqueId=\"a\" filename=\"x\"><silo><storage index=\"-4\"><node fillType=\"WHEAT\" fillLevel=\"NaN\"/><node/></storage></silo>\
        <bunkerSilo fillLevel=\"-1\"/><productionPoint productionCostsToClaim=\"x\"><production/></productionPoint><objectStorage><object fillType=\"A\" fillLevel=\"-3\"/></objectStorage></placeable></placeables>";
    let r = read(Some(odd), None, None, &ctx, &mut Catalog::default(), &mut Cuts::new());
    assert_eq!(arr(&r.storage, "silos").len(), 3);
    assert_eq!((arr(&r.storage["silos"][0], "contents").len(), &r.storage["silos"][1]["unknown"], f(&r.storage["silos"][2], "unread")), (0, &json!(true), 1.0));
}

/// Fichiers démesurés : listes coupées et signalées.
#[test]
fn endless_works_are_cut_and_say_so() {
    let ctx = Context { farm: 1, map_id: "", mods: &[] };
    let look = |body: &str, items: &str| {
        let mut cut = Cuts::new();
        let r = read(Some(&format!("<placeables>{body}</placeables>")), None, Some(&format!("<items>{items}</items>")), &ctx, &mut Catalog::default(), &mut cut);
        (r, cut)
    };
    let silos = |n: usize| (0..n).map(|i| one(&format!("s{i}"), "x.xml", 1, "<silo><storage/></silo>")).collect::<String>();
    let (r, cut) = look(&silos(MAX_ROWS), "");
    assert_eq!((arr(&r.storage, "silos").len(), cut), (MAX_ROWS, Cuts::new()));
    let (r, cut) = look(&silos(MAX_ROWS + 1), "");
    assert_eq!((arr(&r.storage, "silos").len(), cut), (MAX_ROWS, Cuts::from([Cut::Sites])));
    let (r, cut) = look(&one(&"x".repeat(crate::save::tests::LONG_ID), "x.xml", 1, "<silo><storage/></silo>"), "");
    assert_eq!((arr(&r.storage, "silos").len(), cut), (0, Cuts::from([Cut::Sites])));

    let rows = |n: usize| (0..n).map(|i| format!("<node fillType=\"P{i}\" fillLevel=\"2\"/>")).collect::<String>();
    let full = |n: usize| look(&one("s", "x.xml", 1, &format!("<silo><storage>{}</storage></silo>", rows(n))), "");
    assert_eq!((arr(&full(MAX_PRODUCTS).0.storage["silos"][0], "contents").len(), full(MAX_PRODUCTS).1), (MAX_PRODUCTS, Cuts::new()));
    assert_eq!((arr(&full(MAX_PRODUCTS + 1).0.storage["silos"][0], "contents").len(), full(MAX_PRODUCTS + 1).1), (MAX_PRODUCTS, Cuts::from([Cut::Stocks])));

    // un entrepôt aux lots sans fin : les lots se regroupent, le total reste juste
    let object = |i: usize, kind: &str| format!("<object fillType=\"{kind}\" fillLevel=\"{}\"/>", i + 1);
    let n = MAX_LOTS + 50;
    let (r, cut) = look(&one("h", "x.xml", 1, &format!("<objectStorage>{}</objectStorage>", (0..n).map(|i| object(i, "STRAW")).collect::<String>())), "");
    let row = &r.storage["silos"][0];
    let sum = |key: &str| arr(row, "contents").iter().map(|c| f(c, key)).sum::<f64>();
    assert_eq!((arr(row, "contents").len(), f(row, "stored"), sum("count"), sum("level"), cut), (MAX_LOTS, n as f64, n as f64, (n * (n + 1) / 2) as f64, Cuts::new()));
    let (r, cut) = look(&one("h", "x.xml", 1, &format!("<objectStorage>{}</objectStorage>", (0..n).map(|i| object(i, &format!("P{i}"))).collect::<String>())), "");
    assert_eq!((arr(&r.storage["silos"][0], "contents").len(), cut), (MAX_LOTS, Cuts::from([Cut::Stocks])));

    let bales = |n: usize| (0..n).map(|i| format!("<item className=\"Bale\" farmId=\"1\" fillType=\"P{i}\" fillLevel=\"1\"/>")).collect::<String>();
    let (r, cut) = look("", &bales(MAX_PRODUCTS + 1));
    assert_eq!((arr(&r.storage, "bales").len(), cut), (MAX_PRODUCTS, Cuts::from([Cut::Stocks])));

    // chaînes activées sans fin, sans fiche
    let on: String = (0..=MAX_CHAINS).map(|i| format!("<production id=\"c{i}\" isEnabled=\"true\"/>")).collect();
    let (r, cut) = look(&one("u", "x.xml", 1, &format!("<productionPoint>{on}</productionPoint>")), "");
    assert_eq!((arr(&r.productions.unwrap()[0], "chains").len(), cut), (MAX_CHAINS, Cuts::from([Cut::Stocks])));
}

/// Un entrepôt de près de 400 000 produits différents, la taille maximale d'un fichier : lu en un temps proportionnel à sa taille.
#[test]
fn a_warehouse_of_endless_products_is_read_quickly() {
    const N: usize = 399_000;
    // les derniers objets reprennent le premier produit : son total reste juste une fois la liste pleine
    let objects: String = (0..N).map(|i| format!("<object fillType=\"P{i:06}\" fillLevel=\"1\"/>")).chain((2..5).map(|l| format!("<object fillType=\"P000000\" fillLevel=\"{l}\"/>"))).collect();
    let body = format!("<placeables>{}</placeables>", one("h", "x.xml", 1, &format!("<objectStorage>{objects}</objectStorage>")));
    assert!(body.len() as u64 <= crate::save::MAX_FILE);
    let ctx = Context { farm: 1, map_id: "", mods: &[] };
    let mut cut = Cuts::new();
    let start = std::time::Instant::now();
    let r = read(Some(&body), None, None, &ctx, &mut Catalog::default(), &mut cut);
    let time = start.elapsed();
    println!("entrepôt de {N} produits lu en {time:?}");
    let row = &r.storage["silos"][0];
    assert_eq!((arr(row, "contents").len(), f(row, "stored"), cut), (MAX_LOTS, (N + 3) as f64, Cuts::from([Cut::Stocks])));
    assert_eq!((f(&row["contents"][0], "level"), f(&row["contents"][0], "count")), (10.0, 4.0));
    assert!(time < std::time::Duration::from_secs(5), "{time:?}");
}

/// Mille usines dont la fiche est aussi grosse que permis : les lignes de toutes les usines réunies sont bornées, et l'écran le dit.
#[test]
fn a_huge_factory_sheet_cannot_be_multiplied() {
    let mut b = Bench::new("works_budget");
    let items = |tag: &str, c: usize| (0..MAX_INGREDIENTS).map(|i| format!("<{tag} fillType=\"{tag}{c}_{i}\" amount=\"1\"/>")).collect::<String>();
    let chains: String = (0..MAX_CHAINS).map(|c| format!("<production id=\"c{c}\" cyclesPerHour=\"1\"><inputs>{}</inputs><outputs>{}</outputs></production>", items("input", c), items("output", c))).collect();
    std::fs::write(b.dir.join("docs/mods/FS25_Carte/enorme.xml"), format!("<placeable><productionPoint><productions>{chains}</productions></productionPoint></placeable>")).unwrap();
    let huge: String = (0..1000).map(|i| one(&format!("u{i}"), "$moddir$FS25_Carte/enorme.xml", 1, "<productionPoint/>")).collect();
    let mut cut = Cuts::new();
    let start = std::time::Instant::now();
    let read = b.read(&(huge + &one("moulin", "$moddir$FS25_Carte/moulin.xml", 1, &mill(&["farine"], "", &[]))), &mut cut);
    let time = start.elapsed();
    let sites = read.productions.unwrap();
    let sites = sites.as_array().unwrap();
    let lists = |v: &Value| arr(v, "inputs").len() + arr(v, "outputs").len();
    let rows: usize = sites.iter().map(|u| lists(u) + arr(u, "chains").iter().map(|c| 1 + lists(c)).sum::<usize>()).sum();
    println!("{} usines gardées, {rows} lignes, en {time:?}", sites.len());
    assert!(rows > MAX_CHAIN_ROWS / 2 && rows <= MAX_CHAIN_ROWS, "{rows}");
    assert_eq!(cut, Cuts::from([Cut::Sites]));
    assert_eq!(s(sites.last().unwrap(), "id"), "moulin", "une usine ordinaire se lit encore après elles");
    assert!(time < std::time::Duration::from_secs(10), "{time:?}");
}
