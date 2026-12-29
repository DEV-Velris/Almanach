//! Élevages inventés : une carte de mod avec ses règles, une étable, une bergerie, une écurie de DLC et un bâtiment d'un mod absent.
use super::*;
use std::path::{Path, PathBuf};

pub const MAP: &str = "FS25_Carte.Vallee";

const ANIMALS: &str = "<animals><animal type=\"COW\"><pasture sqmPerAnimal=\"100\"/><subType subType=\"COW_HOLSTEIN\"><reproduction minAgeMonth=\"18\"/>\
    <sellPrice><key ageMonth=\"10\" value=\"1100\"/><key ageMonth=\"0\" value=\"100\"/></sellPrice><input><food><key ageMonth=\"0\" value=\"100\"/><key ageMonth=\"10\" value=\"300\"/></food>\
    <water><key ageMonth=\"0\" value=\"50\"/></water><straw><key ageMonth=\"0\" value=\"20\"/></straw></input><output><manure><key ageMonth=\"0\" value=\"40\"/></manure>\
    <liquidManure><key ageMonth=\"0\" value=\"60\"/></liquidManure></output></subType></animal>\
    <animal type=\"SHEEP\"><pasture sqmPerAnimal=\"50\"/><subType subType=\"GOAT\"><reproduction supported=\"false\"/><input><food><key ageMonth=\"0\" value=\"30\"/></food><water><key ageMonth=\"0\" value=\"4\"/></water></input></subType></animal>\
    <animal type=\"HORSE\"><pasture sqmPerAnimal=\"100\"/><subType subType=\"HORSE_DUN\"><reproduction minAgeMonth=\"22\"/><sellPrice><key ageMonth=\"0\" value=\"500\"/><key ageMonth=\"10\" value=\"1500\"/></sellPrice>\
    <input><food><key ageMonth=\"0\" value=\"50\"/></food><straw><key ageMonth=\"0\" value=\"10\"/></straw></input></subType></animal></animals>";

const FOOD: &str = "<animalFood><animals><animal animalType=\"COW\" consumptionType=\"SERIAL\"><foodGroup title=\"$l10n_fillTypeGroup_forage\" productionWeight=\"1.0\" fillTypes=\"FORAGE\"/>\
    <foodGroup title=\"$l10n_frais\" productionWeight=\"0.55\" fillTypes=\"GRASS_WINDROW\"/></animal>\
    <animal animalType=\"SHEEP\" consumptionType=\"PARALLEL\"><foodGroup title=\"$l10n_fillTypeGroup_hay\" productionWeight=\"0.75\" fillTypes=\"DRYGRASS_WINDROW\"/>\
    <foodGroup title=\"$l10n_fillTypeGroup_grass\" productionWeight=\"0.45\" fillTypes=\"GRASS_WINDROW\"/></animal></animals></animalFood>";

const COWS: &str = "<placeable type=\"x\"><storeData><name>Étable des Prés</name></storeData><husbandry><storage fillTypes=\"STRAW\"><capacity fillType=\"STRAW\" capacity=\"1000\"/>\
    <capacity fillType=\"LIQUIDMANURE\" capacity=\"500\"/><capacity fillType=\"MANURE\" capacity=\"0\"/><capacity fillType=\"MILK\" capacity=\"800\"/></storage>\
    <unloadingStation supportsExtension=\"true\" storageRadius=\"20\"/><animals type=\"COW\" baseMaxNumAnimals=\"10\" maxNumAnimals=\"12\"/><straw/><liquidManure/><water automaticWaterSupply=\"true\"/>\
    <food capacity=\"2000\"/></husbandry><manureHeap capacity=\"9000\"/></placeable>";

const SHEEP: &str = "<placeable type=\"x\"><storeData><name>$l10n_storeItem_animalBarnSheepSmall</name></storeData><husbandry><storage><capacity fillType=\"WATER\" capacity=\"300\"/></storage>\
    <animals type=\"SHEEP\" maxNumAnimals=\"30\"/><water automaticWaterSupply=\"false\"/><food capacity=\"1000\"/></husbandry></placeable>";

const TANK: &str = "<placeable type=\"siloExtension\"><siloExtension><storage fillTypes=\"LIQUIDMANURE\" capacity=\"4000\"/></siloExtension></placeable>";

/// `catalog_test::world`, plus une carte de mod et une carte du jeu dont les règles sont dans l'archive chiffrée.
pub fn world(tag: &str) -> (PathBuf, PathBuf) {
    let (docs, game) = crate::catalog::tests::world(tag);
    let put = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let carte = docs.join("mods/FS25_Carte");
    put(carte.join("modDesc.xml"), "<modDesc><maps><map id=\"Autre\" configFilename=\"x.xml\"/><map id=\"Vallee\" configFilename=\"maps/map.xml\"/></maps><l10n><text name=\"frais\"><fr>Fourrage frais</fr><en>Fresh fodder</en></text></l10n></modDesc>");
    put(carte.join("maps/map.xml"), "<map><animals filename=\"maps/animaux.xml\"><names filename=\"$dataS/noms.xml\"/><food filename=\"maps/aliments.xml\"/></animals></map>");
    put(carte.join("maps/animaux.xml"), ANIMALS);
    put(carte.join("maps/aliments.xml"), FOOD);
    put(carte.join("etable.xml"), COWS);
    put(carte.join("bergerie.xml"), SHEEP);
    put(carte.join("cuve.xml"), TANK);
    put(game.join("data/maps/mapEU/mapEU.xml"), "<map><animals filename=\"$dataS/character/animals.xml\"><food filename=\"$dataS/character/animalFood.xml\"/></animals></map>");
    (docs, game)
}

fn one(id: &str, file: &str, at: &str, inside: &str) -> String {
    format!("<placeable filename=\"{file}\" uniqueId=\"{id}\" position=\"{at}\" farmId=\"1\">{inside}</placeable>")
}

const STATE: &str = "<husbandry globalProductionFactor=\"0.5\" productionFactor=\"0.9\">";

pub fn invented_placeables() -> String {
    // une clôture de 20 m sur 10 : le troisième segment est enregistré à l'envers, le quatrième côté est le bâtiment
    let fence = "<husbandryFence><fence><segment start=\"0 1 0\" end=\"20 1 0\"/><segment start=\"0 1 10\" end=\"20 1 10\"/><segment start=\"20 1 0\" end=\"20 1 10\"/></fence></husbandryFence>";
    let horse = |more: &str| format!("<animal subType=\"HORSE_DUN\" numAnimals=\"1\" age=\"17\" health=\"100\" reproduction=\"0\" {more} dirt=\"10\"/>");
    let tank = |id: &str, at: &str, level: &str| one(id, "$moddir$FS25_Carte/cuve.xml", at, &format!("<siloExtension farmId=\"1\"><node fillType=\"LIQUIDMANURE\" fillLevel=\"{level}\"/></siloExtension>"));
    [
        one("etable", "$moddir$FS25_Carte/etable.xml", "10.04 2 -3.5", &format!("{STATE}<storage farmId=\"1\"><node fillType=\"STRAW\" fillLevel=\"100\"/><node fillType=\"LIQUIDMANURE\" fillLevel=\"50\"/></storage></husbandry>\
            <husbandryAnimals><clusters><animal subType=\"COW_HOLSTEIN\" numAnimals=\"4\" age=\"5\" health=\"50\" reproduction=\"0\"/><animal subType=\"COW_HOLSTEIN\" numAnimals=\"6\" age=\"20\" health=\"100\" reproduction=\"30\"/></clusters></husbandryAnimals>\
            <husbandryFood><fillLevel fillType=\"FORAGE\" fillLevel=\"500\"/><fillLevel fillType=\"TRUC_BIZARRE\" fillLevel=\"20\"/></husbandryFood>{fence}<manureHeap manureToDrop=\"3\"/>")),
        tank("cuve", "10 2 10", "200"),
        tank("loin", "10 2 90", "999"),
        one("bergerie", "$moddir$FS25_Carte/bergerie.xml", "300 2 300", &format!("{STATE}<storage farmId=\"1\"/></husbandry><husbandryAnimals><clusters><animal subType=\"GOAT\" numAnimals=\"5\" age=\"10\" health=\"100\" reproduction=\"0\"/></clusters></husbandryAnimals>\
            <husbandryFood><fillLevel fillType=\"DRYGRASS_WINDROW\" fillLevel=\"700\"/></husbandryFood><husbandryMeadow><fillType name=\"GRASS_WINDROW\" fillLevel=\"40\" capacity=\"60\"/></husbandryMeadow>")),
        one("dlc", "$pdlcdir$grosPack/placeables/ecurie.xml", "500 2 500", &format!("{STATE}<storage farmId=\"1\"><node fillType=\"STRAW\" fillLevel=\"30\"/></storage></husbandry><husbandryAnimals><clusters>{}{}</clusters></husbandryAnimals>", horse("name=\"Inca\" fitness=\"100\" riding=\"0\""), horse("name=\"Jazz\" fitness=\"50\" riding=\"20\""))).replacen("<placeable ", "<placeable modName=\"pdlc_grosPack\" ", 1),
        one("absent", "$moddir$FS25_Absent/poules.xml", "0 0 0", &format!("{STATE}<storage farmId=\"1\"/></husbandry>")),
        one("voisin", "$moddir$FS25_Carte/etable.xml", "0 0 0", &format!("{STATE}</husbandry>")).replace("farmId=\"1\"", "farmId=\"2\""),
        one("maison", "data/maison.xml", "0 0 0", "<farmhouse/>"),
    ]
    .concat()
}

fn mods() -> Vec<(String, String, String)> {
    [("pdlc_grosPack", "Gros Pack"), ("FS25_Carte", "La Vallée"), (SCALING_MOD, "AFC")].map(|(a, b)| (a.to_string(), b.to_string(), "1".to_string())).to_vec()
}

fn herds(tag: &str, map_id: &str, game: bool, scaling: Option<&str>) -> Vec<Value> {
    let (docs, dir) = world(tag);
    let mut catalog = Catalog::default();
    let typed = if game { dir.display().to_string() } else { String::new() };
    catalog.refresh(Lang::Fr, &typed, || if game { vec![docs.clone()] } else { Vec::new() });
    let ctx = Context { farm: 1, map_id, days_per_period: 2.0, mods: &mods(), scaling };
    let list = section(&format!("<placeables>{}</placeables>", invented_placeables()), &ctx, &mut catalog, &mut Cuts::new()).unwrap();
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    list.as_array().unwrap().clone()
}

fn get<'a>(list: &'a [Value], id: &str) -> &'a Value {
    list.iter().find(|v| v["id"] == id).unwrap_or_else(|| panic!("{id} absent"))
}

fn output<'a>(h: &'a Value, product: &str) -> &'a Value {
    h["outputs"].as_array().unwrap().iter().find(|o| o["fillType"] == product).unwrap_or(&Value::Null)
}

fn texts(h: &Value, list: &str, key: &str) -> Vec<String> {
    h[list].as_array().unwrap().iter().map(|r| r[key].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_barn_joins_the_save_its_sheet_and_the_map_rules() {
    let list = herds("herd", MAP, true, None);
    assert_eq!(list.len(), 4, "ni autre ferme, ni maison, ni cuve");
    let h = get(&list, "etable");
    assert_eq!((&h["name"], &h["animalType"], &h["x"], &h["z"]), (&json!("Étable des Prés"), &json!("COW"), &json!(10.0), &json!(-3.5)));
    // 10 places et 200 m² de clôture à 100 m² par vache
    assert_eq!((&h["animals"], &h["maxAnimals"], &h["health"], &h["productivity"]), (&json!(10.0), &json!(12.0), &json!(80.0), &json!(45.0)));
    let (young, old) = (&h["clusters"][0], &h["clusters"][1]);
    // 5 mois : 600 € à pleine santé, × (0,4 + 0,6 × 50 %)
    assert_eq!((&young["sellPrice"], &old["sellPrice"]), (&json!(420.0), &json!(1100.0)));
    assert_eq!((texts(young, "infos", "title"), texts(young, "infos", "text")), (vec!["Puberté".to_string()], vec!["27 %".to_string()]));
    assert_eq!((texts(old, "infos", "title"), texts(old, "infos", "text")), (vec!["Reproduction".to_string()], vec!["30 %".to_string()]));
    // (4 × 200 + 6 × 300) L par mois de 2 jours
    assert_eq!((&h["foodPerDay"], &h["waterPerDay"], &h["strawPerDay"], &h["manurePerDay"], &h["slurryPerDay"]), (&json!(1300.0), &json!(250.0), &json!(100.0), &json!(200.0), &json!(300.0)));
    assert_eq!((&h["foodTotal"], &h["foodCapacity"]), (&json!(520.0), &json!(2000.0)));
    assert_eq!(texts(h, "food", "title"), ["Ration totale mélangée (100%)", "Fourrage frais (55%)", "Truc bizarre"], "un produit d'aucun groupe garde sa ligne");
    assert_eq!(h["straw"], json!({"level": 100.0, "capacity": 1000.0}));
    assert_eq!((&output(h, "LIQUIDMANURE")["level"], &output(h, "LIQUIDMANURE")["capacity"]), (&json!(250.0), &json!(4500.0)), "la cuve voisine, pas la lointaine");
    assert_eq!(output(h, "MILK")["level"], json!(0.0), "vide : le jeu n'écrit rien");
    assert!(h.get("water").is_none() && h.get("rules").is_none() && h.get("sheet").is_none());

    let b = get(&list, "bergerie");
    assert_eq!(b["name"], "Pâturage pour moutons");
    assert_eq!(texts(b, "food", "title"), ["Foin (63%)", "Herbe (37%)", "Pré (37%)"]);
    assert_eq!((&b["water"], &b["maxAnimals"], &b["foodPerDay"]), (&json!({"level": 0.0, "capacity": 300.0}), &json!(30.0), &json!(75.0)));
    assert_eq!(b["foodRules"]["groups"][0], json!({"eatWeight": 0.5, "productionWeight": 0.625}));
    assert!(b["clusters"][0].get("sellPrice").is_none(), "pas de courbe de prix : pas 0 €");
    assert!(b["clusters"][0]["infos"].as_array().unwrap().is_empty() && b.get("strawPerDay").is_none());
}

#[test]
fn unknown_manure_is_never_a_number() {
    let list = herds("manure", MAP, true, None);
    let m = output(get(&list, "etable"), "MANURE");
    assert_eq!(m, &json!({"fillType": "MANURE", "title": "Fumier"}), "tas : ni quantité ni 0");
    // une partie dans le bâtiment, le reste en tas : un minimum
    let mut catalog = Catalog::default();
    let ctx = Context { farm: 1, map_id: MAP, days_per_period: 1.0, mods: &[], scaling: None };
    let body = one("p", "x.xml", "0 0 0", &format!("{STATE}<storage><node fillType=\"MANURE\" fillLevel=\"14083.07\"/></storage></husbandry>"));
    let list = section(&format!("<placeables>{body}</placeables>"), &ctx, &mut catalog, &mut Cuts::new()).unwrap();
    assert_eq!(output(&list[0], "MANURE"), &json!({"fillType": "MANURE", "title": "Manure", "atLeast": 14083.0}));
}

#[test]
fn without_a_sheet_only_the_state_is_given() {
    let list = herds("herd_nosheet", MAP, true, None);
    let d = get(&list, "dlc");
    assert_eq!((&d["name"], &d["sheet"], &d["source"], &d["animalType"]), (&json!("ecurie (DLC)"), &json!("dlc"), &json!("Gros Pack"), &json!("HORSE")));
    assert_eq!((&d["animals"], &d["straw"], &d["foodPerDay"]), (&json!(2.0), &json!({"level": 30.0}), &json!(50.0)));
    for key in ["maxAnimals", "foodCapacity", "foodTotal", "water"] {
        assert!(d.get(key).is_none(), "{key} inventé");
    }
    // le prix d'un cheval n'est connu qu'en pleine forme et non monté
    assert_eq!((&d["clusters"][0]["sellPrice"], d["clusters"][1].get("sellPrice")), (&json!(1500.0), None));
    assert_eq!(texts(&d["clusters"][1], "infos", "text"), ["77 %", "90 %", "50 %", "20 %"]);
    let a = get(&list, "absent");
    assert_eq!((&a["name"], &a["sheet"], &a["animalType"], &a["animals"]), (&json!("poules (mod absent)"), &json!("no_mod"), &json!("UNKNOWN"), &json!(0.0)));
}

#[test]
fn without_the_map_rules_nothing_is_guessed() {
    for (map_id, game, code) in [("MapEU", true, "locked"), ("pdlc_x.Carte", true, "dlc"), ("FS25_Absent.Carte", true, "no_mod"), ("FS25_Carte.Inconnue", true, "unreadable"), ("../../secret", true, "no_mod"), ("", true, "unreadable"), ("MapEU", false, "no_game")] {
        let list = herds("herd_norules", map_id, game, None);
        let h = get(&list, "etable");
        assert_eq!(h["rules"], code, "{map_id}");
        for key in ["foodPerDay", "strawPerDay", "manurePerDay", "slurryPerDay", "foodRules", "maxAnimals"] {
            assert!(h.get(key).is_none(), "{key} inventé pour {map_id}");
        }
        assert!(h["clusters"][0].get("sellPrice").is_none());
        assert_eq!((&h["animalType"], &h["animals"], &h["health"]), (&json!("COW"), &json!(10.0), &json!(80.0)));
        assert_eq!(texts(h, "food", "title"), ["Ration totale mélangée", "Truc bizarre"], "un produit par ligne, sans pourcentage");
        // aucune bête : elle ne mange rien, et c'est sûr
        assert_eq!(get(&list, "absent")["foodPerDay"], json!(0.0));
        assert_eq!(get(&list, "bergerie").get("maxAnimals").is_some(), game, "sans clôture, la fiche suffit");
    }
}

#[test]
fn a_mod_that_changes_the_rules_hides_what_it_changes() {
    let settings = |enabled: bool, inside: &str| format!("<afcConsumptionScaling><settings enabled=\"{enabled}\"/><husbandryCapacity>{inside}</husbandryCapacity></afcConsumptionScaling>");
    let has = |h: &Value| (h.get("foodPerDay").is_some(), h.get("maxAnimals").is_some(), h.get("scaled").is_some());
    let look = |text: &str| has(get(&herds("herd_scaled", MAP, true, Some(text)), "etable"));
    assert_eq!(look(&settings(false, "")), (true, true, false));
    assert_eq!(look(&settings(true, "")), (false, true, true));
    assert_eq!(look(&settings(false, "<husbandry id=\"x\" capacity=\"99\"/>")), (true, false, true));
    assert_eq!(look("<afc"), (false, false, true), "réglages illisibles");
}

#[test]
fn curves_and_fences() {
    let c = Curve(vec![(0.0, 100.0), (10.0, 300.0)]);
    assert_eq!((c.at(-1.0), c.at(0.0), c.at(5.0), c.at(10.0), c.at(99.0), Curve::default().at(3.0)), (100.0, 100.0, 200.0, 300.0, 300.0, 0.0));
    let area = |inside: &str| {
        let text = format!("<placeable><husbandryFence><fence>{inside}</fence></husbandryFence></placeable>");
        fenced_area(document(&text).unwrap().root_element())
    };
    assert_eq!((area(""), area("<segment start=\"0 0 0\" end=\"x\"/>")), (Some(0.0), None));
    let long = "<segment start=\"0 0 0\" end=\"1 0 1\"/>".repeat(MAX_SEGMENTS + 1);
    assert_eq!(area(&long), None, "clôture démesurée : pas mesurée");
}

/// Produits, élevages et lots sans fin : listes coupées et signalées ; les totaux comptent encore tout.
#[test]
fn endless_lists_are_cut_and_say_so() {
    let ctx = Context { farm: 1, map_id: "", days_per_period: 1.0, mods: &[], scaling: None };
    let read = |body: &str| {
        let mut cut = Cuts::new();
        let list = section(&format!("<placeables>{body}</placeables>"), &ctx, &mut Catalog::default(), &mut cut).unwrap();
        (list.as_array().unwrap().clone(), cut)
    };
    let rows = |tag: &str, n: usize| (0..n).map(|i| format!("<{tag} fillType=\"P{i}\" fillLevel=\"2\"/>")).collect::<String>();
    let barn = |food: usize, stock: usize| one("a", "x.xml", "0 0 0", &format!("{STATE}<storage>{}</storage></husbandry><husbandryFood>{}</husbandryFood>", rows("node", stock), rows("fillLevel", food)));
    for (food, stock, expected) in [(MAX_PRODUCTS, MAX_PRODUCTS, Cuts::new()), (MAX_PRODUCTS + 3, 1, Cuts::from([Cut::Products])), (1, MAX_PRODUCTS + 3, Cuts::from([Cut::Products]))] {
        let (list, cut) = read(&barn(food, stock));
        let len = |key: &str| list[0][key].as_array().unwrap().len();
        assert_eq!((len("food"), len("outputs"), cut), (food.min(MAX_PRODUCTS), stock.min(MAX_PRODUCTS), expected));
        assert_eq!(list[0]["foodTotal"], json!(2.0 * food as f64));
    }
    assert_eq!(read(&barn(MAX_STORED + 1, 0)).1, Cuts::from([Cut::Products]));

    let many = |n: usize| (0..n).map(|i| one(&format!("b{i}"), "x.xml", "0 0 0", "<husbandry/>")).collect::<String>();
    let (list, cut) = read(&many(MAX_BARNS));
    assert_eq!((list.len(), cut), (MAX_BARNS, Cuts::new()));
    let (list, cut) = read(&many(MAX_BARNS + 1));
    assert_eq!((list.len(), cut), (MAX_BARNS, Cuts::from([Cut::Barns])));
    let (list, cut) = read(&(one(&"x".repeat(crate::save::tests::LONG_ID), "x.xml", "0 0 0", "<husbandry/>") + &many(1)));
    assert_eq!((list.len(), cut), (1, Cuts::from([Cut::Barns])));

    let lots = |n: usize| read(&one("a", "x.xml", "0 0 0", &format!("<husbandry/><husbandryAnimals><clusters>{}</clusters></husbandryAnimals>", "<animal subType=\"GOAT\" numAnimals=\"2\" age=\"1\"/>".repeat(n)))).0.remove(0);
    assert!(lots(MAX_GROUPS).get("moreGroups").is_none());
    let h = lots(MAX_GROUPS + 2);
    assert_eq!((h["clusters"].as_array().unwrap().len(), &h["moreGroups"], &h["animals"]), (MAX_GROUPS, &json!(2), &json!(2.0 * (MAX_GROUPS + 2) as f64)));

    // des règles de mod démesurées sont données pour illisibles
    let food = format!("<animalFood><animals><animal animalType=\"COW\">{}</animal></animals></animalFood>", "<foodGroup fillTypes=\"X\"/>".repeat(MAX_FOOD_GROUPS + 1));
    let mut rules = AnimalRules::default();
    rules.read_food(&El::copy(document(&food).unwrap().root_element(), 0).unwrap(), &mut |t| t.to_string());
    assert_eq!((rules.food, rules.diets.len()), (Some(Missing::Unreadable), 0));
}

/// Une cuve partagée par deux élevages est lue une fois et compte pour les deux.
#[test]
fn a_shared_tank_serves_every_barn_around() {
    let (docs, game) = world("herd_shared");
    let mut catalog = Catalog::default();
    catalog.refresh(Lang::Fr, game.to_str().unwrap(), || vec![docs.clone()]);
    let barn = |id: &str, at: &str| one(id, "$moddir$FS25_Carte/etable.xml", at, "<husbandry/>");
    let tank = one("cuve", "$moddir$FS25_Carte/cuve.xml", "0 0 10", "<siloExtension><node fillType=\"LIQUIDMANURE\" fillLevel=\"200\"/></siloExtension>");
    let ctx = Context { farm: 1, map_id: MAP, days_per_period: 1.0, mods: &[], scaling: None };
    let list = section(&format!("<placeables>{}{}{tank}{}</placeables>", barn("a", "0 0 0"), barn("b", "0 0 20"), barn("loin", "0 0 90")), &ctx, &mut catalog, &mut Cuts::new()).unwrap();
    let slurry = |i: usize| (output(&list[i], "LIQUIDMANURE")["level"].clone(), output(&list[i], "LIQUIDMANURE")["capacity"].clone());
    assert_eq!((slurry(0), slurry(1), slurry(2)), ((json!(200.0), json!(4500.0)), (json!(200.0), json!(4500.0)), (json!(0.0), json!(500.0))));
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn odd_files_do_not_crash() {
    let mut catalog = Catalog::default();
    let ctx = Context { farm: 1, map_id: "", days_per_period: 0.0, mods: &[], scaling: None };
    let mut read = |text: &str| section(text, &ctx, &mut catalog, &mut Cuts::new());
    assert!(read("").is_none() && read("<placeables><placeable").is_none() && read("<vehicles/>").is_none());
    assert_eq!(read("<placeables/>"), Some(json!([])));
    let odd = "<placeables><placeable farmId=\"1\"><husbandry/></placeable><placeable farmId=\"1\" uniqueId=\"a\" filename=\"x\" position=\"1 2\"><husbandry globalProductionFactor=\"NaN\" productionFactor=\"1\"/>\
        <husbandryAnimals><clusters><animal subType=\"COW_X\" numAnimals=\"-5\" age=\"1\" health=\"900\"/></clusters></husbandryAnimals><husbandryFood><fillLevel fillType=\"FORAGE\" fillLevel=\"abc\"/></husbandryFood></placeable></placeables>";
    let list = read(odd).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "sans identifiant ni fiche : ignoré");
    for key in ["animals", "health", "productivity", "maxAnimals", "x", "foodPerDay"] {
        assert!(list[0].get(key).is_none(), "{key}");
    }
}

#[test]
fn rules_are_kept_until_the_map_changes() {
    let (docs, game) = world("herd_cache");
    let mut catalog = Catalog::default();
    let refresh = |c: &mut Catalog, docs: &Path| c.refresh(Lang::Fr, game.to_str().unwrap(), || vec![docs.to_path_buf()]);
    refresh(&mut catalog, &docs);
    catalog.begin(std::iter::empty());
    let first = catalog.animal_rules(MAP);
    assert!(std::sync::Arc::ptr_eq(&first, &catalog.animal_rules(MAP)), "lues une fois");
    assert_eq!(catalog.animal_rules("MapEU").animals, Some(Missing::Locked));
    assert!(catalog.animal_rules(MAP).animals.is_none());
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}
