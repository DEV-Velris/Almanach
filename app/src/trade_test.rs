//! Points de vente et contrats inventés : un kiosque et un comptoir, une usine qui achète, une usine de DLC, une grande demande.
use super::*;
use crate::data::{arr, b, f, list, s};
use crate::herd::tests::MAP;
use std::path::PathBuf;

/// Facteurs en ligne droite : la courbe entre deux mois est alors la moyenne pondérée, facile à vérifier.
fn economy(base: f64) -> String {
    let factors: String = (1..=12).map(|m| format!("<factor period=\"{m}\" value=\"{}\"/>", 0.5 + m as f64 / 10.0)).collect();
    format!("<economy pricePerLiter=\"{base}\"><factors>{factors}</factors></economy>")
}

/// `works::tests::world`, plus des prix : le blé et le maïs par le jeu, l'orge par la carte, la confiture par un mod d'aucun bâtiment.
pub fn world(tag: &str) -> (PathBuf, PathBuf) {
    let (docs, game) = crate::works::tests::world(tag);
    let put = |path: PathBuf, text: String| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    put(game.join("data/maps/maps_fillTypes.xml"), format!("<map><fillTypes><fillType name=\"WHEAT\" title=\"$l10n_fillType_wheat\">{}</fillType><fillType name=\"MAIZE\">{}</fillType><fillType name=\"BARLEY\">{}</fillType></fillTypes></map>", economy(1.0), economy(0.5), economy(9.0)));
    let map = docs.join("mods/FS25_Carte");
    put(map.join("maps/produits.xml"), format!("<map><fillTypes><fillType name=\"wheat\" title=\"Blé du pays\"/><fillType name=\"barley\">{}</fillType></fillTypes></map>", economy(2.0)));
    put(map.join("kiosque.xml"), "<placeable><storeData><name>Kiosque</name></storeData><sellingStation><unloadTrigger fillTypeCategories=\"TOUT\" priceScale=\"0.85\"/></sellingStation></placeable>".into());
    put(map.join("cache.xml"), "<placeable><storeData><name>Caché</name></storeData><sellingStation hideFromPricesMenu=\"true\"/></placeable>".into());
    let triggers = "<unloadTrigger fillTypes=\"WHEAT maize\" fillTypesExclude=\"\"/><palletTrigger fillTypes=\"MAIZE OAT\" fillTypesExclude=\"OAT\"/><fillType name=\"MAIZE\" priceScale=\"1.5\"/>";
    put(map.join("fabrique.xml"), format!("<placeable><storeData><name>Fabrique</name></storeData><productionPoint><sellingStation>{triggers}</sellingStation><productions/></productionPoint></placeable>"));
    let jams = docs.join("mods/FS25_Confitures");
    put(jams.join("modDesc.xml"), "<modDesc><fillTypes filename=\"types.xml\"/></modDesc>".into());
    put(jams.join("types.xml"), format!("<map><fillTypes><fillType name=\"JAM\" title=\"Confiture\">{}</fillType></fillTypes></map>", economy(4.0)));
    (docs, game)
}

/// Une onde au sommet : elle ajoute `wave` × 0,3 au prix.
fn stats(kind: &str, base: f64, wave: f64) -> String {
    let curve = |name: &str, amplitude: f64| format!("<{name} nominalAmplitude=\"{}\" amplitude=\"{amplitude}\" period=\"4000\" time=\"1000\"/>", base * 0.04);
    format!("<stats fillType=\"{kind}\" meanValue=\"0.000000\">{}{}</stats>", curve("curveBaseCurve", wave), curve("curve1", 0.0))
}

fn place(id: &str, file: &str, farm: u32, inside: &str) -> String {
    format!("<placeable filename=\"{file}\" uniqueId=\"{id}\" position=\"0 0 0\" farmId=\"{farm}\">{inside}</placeable>")
}

fn station(id: &str, file: &str, stats: &[String]) -> String {
    place(id, file, 0, &format!("<sellingStation>{}</sellingStation>", stats.concat()))
}

pub fn invented_placeables() -> String {
    [
        station("kiosque", "$moddir$FS25_Carte/kiosque.xml", &[stats("WHEAT", 1.0, 0.1), stats("BARLEY", 2.0, 0.0), stats("OAT", 1.0, 0.0), stats("JAM", 4.0, 0.0), stats("MYSTERE", 3.0, 0.0), stats("UNKNOWN", 1.0, 0.0)]),
        station("comptoir", "$moddir$FS25_Absent/comptoir.xml", &[stats("WHEAT", 1.0, -0.1), stats("BARLEY", 2.0, 0.2)]),
        station("cache", "$moddir$FS25_Carte/cache.xml", &[stats("WHEAT", 9.0, 0.0)]),
        place("fabrique", "$moddir$FS25_Carte/fabrique.xml", 1, "<productionPoint/>"),
        place("usine_fermee", "$pdlcdir$grosPack/placeables/usine.xml", 2, "<productionPoint/>"),
    ]
    .concat()
}

pub fn invented_economy() -> String {
    let months = |price: u32| MONTHS.iter().enumerate().map(|(i, m)| format!("<period period=\"{m}\">{}</period>", price + 10 * i as u32)).collect::<String>();
    let row = |kind: &str, price: u32| format!("<fillType fillType=\"{kind}\"><history>{}</history></fillType>", months(price));
    let demand = |kind: &str, running: bool| format!("<greatDemand uniqueId=\"comptoir\" fillTypeName=\"{kind}\" demandMultiplier=\"1.5\" demandDuration=\"12\" isRunning=\"{running}\" isValid=\"true\"/>");
    format!("<economy><greatDemands>{}{}</greatDemands><fillTypes><fillType fillType=\"UNKNOWN\"/>{}{}</fillTypes></economy>", demand("BARLEY", true), demand("WHEAT", false), row("WHEAT", 900), row("OAT", 400))
}

/// Jour 10 : l'échéance d'un contrat est le lendemain à midi.
pub fn invented_missions() -> String {
    let one = |tag: &str, id: &str, more: &str, reward: f64, done: f64, inside: &str| format!("<{tag} uniqueId=\"{id}\" {more}><info reward=\"{reward}\" completion=\"{done}\"/><vehicles spawned=\"false\" group=\"1\"/><endDate endDay=\"11\" endDayTime=\"43200000\"/>{inside}</{tag}>");
    [
        "<missions>",
        &one("harvestMission", "moisson", "status=\"CREATED\"", 0.0, 0.0, "<harvest fruitType=\"WHEAT\" expectedLiters=\"2131.6\" depositedLiters=\"0\"/><field id=\"12\"/>"),
        &one("plowMission", "labour", "status=\"RUNNING\" farmId=\"1\"", 1500.4, 0.45, "<field id=\"3\"/>"),
        &one("plowMission", "voisin", "status=\"RUNNING\" farmId=\"2\"", 900.0, 0.1, "<field id=\"4\"/>"),
        &one("deadwoodMission", "bois", "status=\"CREATED\"", 2250.0, 0.0, ""),
        &one("sowMission", "fini", "status=\"FINISHED\" farmId=\"1\" fruitType=\"BARLEY\"", 800.0, 1.0, "<field id=\"5\"/>"),
        &one("superTrucMission", "autre", "status=\"CREATED\"", 0.0, 0.0, "<field id=\"-1\"/>"),
        "</missions>",
    ]
    .concat()
}

/// Mois 6, écoulé à un quart ; jour 10, 10 h.
const NOW: Now = Now { month: 5, progress: 0.25, day: 10, ms: 36_000_000.0 };

fn mods() -> Vec<(String, String, String)> {
    ["FS25_Carte", "FS25_Rien", "FS25_Confitures", "pdlc_grosPack"].map(|m| (m.to_string(), String::new(), "1".to_string())).to_vec()
}

fn look(placeables: Option<&str>, economy: Option<&str>, missions: Option<&str>, catalog: &mut Catalog, difficulty: &str, cut: &mut Cuts) -> Read {
    read(placeables, economy, missions, &Context { farm: 1, map_id: MAP, mods: &mods(), now: Some(NOW), difficulty }, catalog, cut)
}

fn invented(tag: &str, game: bool) -> Read {
    let (docs, folder) = world(tag);
    let mut catalog = Catalog::default();
    catalog.refresh(Lang::Fr, if game { folder.to_str().unwrap() } else { "" }, || if game { vec![docs.clone()] } else { Vec::new() });
    let mut cut = Cuts::new();
    let out = look(Some(&format!("<placeables>{}</placeables>", invented_placeables())), Some(&invented_economy()), Some(&invented_missions()), &mut catalog, "NORMAL", &mut cut);
    assert!(cut.is_empty(), "{cut:?}");
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    out
}

fn get<'a>(of: &'a Value, key: &str, wanted: &str) -> &'a Value {
    list(of).iter().find(|v| v[key] == wanted).unwrap_or(&Value::Null)
}

/// (prix, estimé) d'un produit dans un point de vente.
fn price(market: &Value, station: &str, kind: &str) -> Option<(f64, bool)> {
    let row = get(&get(&market["stations"], "placeable", station)["fillTypes"], "fillType", kind);
    row.get("price").and_then(Value::as_f64).map(|p| (p, b(row, "approx")))
}

#[test]
fn a_price_adds_the_season_and_the_waves() {
    let m = invented("trade", true).market.unwrap();
    assert_eq!(f(&m, "priceMultiplier"), 1.8);
    // facteur du moment : 1,1 au mois 6, 1,2 au mois 7, un quart du chemin
    let season = 1.125;
    assert_eq!(price(&m, "kiosque", "WHEAT"), Some((round(1.8 * (season + 0.03), 4), false)));
    assert_eq!(price(&m, "comptoir", "WHEAT"), Some((round(1.8 * (season - 0.03), 4), false)), "sans sa fiche, un point de vente garde ses prix");
    assert_eq!(price(&m, "kiosque", "BARLEY"), Some((4.05, false)), "la carte l'emporte sur le jeu");
    assert_eq!(price(&m, "kiosque", "JAM"), Some((8.1, false)), "produit d'un mod sans bâtiment ici");
    // sans fiche de produit : l'historique du mois en cours
    assert_eq!(price(&m, "kiosque", "OAT"), Some((round(1.8 * 0.45, 4), true)));
    assert_eq!(price(&m, "kiosque", "MYSTERE"), None, "ni saisons, ni historique : pas de prix inventé");
    // une usine n'enregistre pas ses ondes ; sa fiche peut fixer sa part du prix
    assert_eq!(price(&m, "fabrique", "WHEAT"), Some((round(1.8 * season, 4), true)));
    assert_eq!(price(&m, "fabrique", "MAIZE"), Some((round(1.8 * 0.5 * 1.5 * season, 4), true)));
    assert_eq!(price(&m, "fabrique", "OAT"), None, "exclu par la fiche");
    let names: Vec<&str> = arr(&m, "stations").iter().map(|v| s(v, "name")).collect();
    assert_eq!((names, f(&m, "hidden")), (vec!["Fabrique", "Kiosque", "comptoir (mod absent)"], 1.0), "ni point de vente caché, ni usine de DLC");
}

#[test]
fn the_best_buyer_is_a_known_price() {
    let m = invented("trade_best", true).market.unwrap();
    let kind = |k: &str| get(&m["fillTypes"], "fillType", k);
    let wheat = kind("WHEAT");
    assert_eq!((s(wheat, "title"), s(wheat, "bestStation"), b(wheat, "approx"), f(wheat, "basePrice")), ("Blé du pays", "Kiosque", false, 1.0));
    assert_eq!((arr(wheat, "seasonFactors").len(), f(wheat, "bestPrice")), (12, price(&m, "kiosque", "WHEAT").unwrap().0));
    assert_eq!((wheat["history"][0].as_f64(), wheat["history"][11].as_f64()), (Some(1.62), Some(1.818)));
    let oat = kind("OAT");
    assert!(b(oat, "approx") && oat.get("seasonFactors").is_none() && f(oat, "basePrice") == 1.0);
    assert_eq!((s(kind("MAIZE"), "bestStation"), b(kind("MAIZE"), "approx"), kind("MAIZE").get("history")), ("Fabrique", true, None));
    assert_eq!(s(kind("JAM"), "title"), "Confiture");
    assert!(kind("MYSTERE").is_null());
}

/// Seules les grandes demandes en cours comptent ; aucune autre tendance n'est donnée.
#[test]
fn only_a_running_demand_has_a_trend() {
    let m = invented("trade_demand", true).market.unwrap();
    let trends: Vec<(&str, &str)> = arr(&m, "stations").iter().flat_map(|st| arr(st, "fillTypes").iter().filter(|t| t.get("trend").is_some()).map(move |t| (s(st, "placeable"), s(t, "fillType")))).collect();
    assert_eq!(trends, [("comptoir", "BARLEY")]);
    assert_eq!(price(&m, "comptoir", "BARLEY"), Some((round(1.8 * (2.0 * 1.125 + 0.06) * 1.5, 4), true)));
    assert_eq!(m["greatDemands"], json!([{"station": "comptoir (mod absent)", "fillType": "BARLEY", "demandMultiplier": 1.5, "demandDuration": 12.0, "isRunning": true}]));
}

/// Sans le jeu ni les mods, l'historique de la sauvegarde donne encore des prix, tous estimés.
#[test]
fn without_the_game_prices_come_from_the_history() {
    let m = invented("trade_bare", false).market.unwrap();
    assert_eq!(price(&m, "kiosque", "WHEAT"), Some((round(1.8 * (0.95 + 0.03), 4), true)));
    assert_eq!((price(&m, "kiosque", "BARLEY"), f(&m, "hidden")), (None, 2.0));
}

#[test]
fn a_contract_says_what_the_save_knows() {
    let c = invented("trade_contracts", true).contracts.unwrap();
    assert_eq!(list(&c).iter().map(|v| s(v, "id")).collect::<Vec<_>>(), ["moisson", "labour", "bois", "fini", "autre"], "celui d'une autre ferme n'est ni à prendre, ni à toi");
    let harvest = get(&c, "id", "moisson");
    assert_eq!((s(harvest, "title"), f(harvest, "field"), f(harvest, "minutesLeft"), s(harvest, "crop"), f(harvest, "liters")), ("Récolte", 12.0, 1560.0, "Blé du pays", 2132.0));
    assert!(harvest.get("reward").is_none() && harvest.get("vehicleCosts").is_none(), "gain inconnu, pas 0");
    assert!(!b(harvest, "mine") && !b(harvest, "inProgress") && !b(harvest, "finished"));
    let plow = get(&c, "id", "labour");
    assert!(b(plow, "mine") && b(plow, "inProgress"));
    assert_eq!((f(plow, "reward"), f(plow, "completion")), (1500.0, 45.0));
    let wood = get(&c, "id", "bois");
    assert_eq!((s(wood, "title"), f(wood, "reward"), wood.get("field")), ("Bois mort", 2250.0, None));
    assert!(b(get(&c, "id", "fini"), "finished") && !b(get(&c, "id", "fini"), "inProgress"));
    let odd = get(&c, "id", "autre");
    assert_eq!((s(odd, "title"), odd.get("field")), ("Super truc", None), "type inconnu : son nom rendu lisible");
}

#[test]
fn a_missing_file_hides_only_its_own_part() {
    let c = &mut Catalog::default();
    let mut seen = |p: Option<&str>, e: Option<&str>, m: Option<&str>, difficulty: &str| {
        let r = look(p, e, m, c, difficulty, &mut Cuts::new());
        (r.market.is_some(), r.no_economy, r.contracts.is_some())
    };
    assert_eq!(seen(None, None, None, "NORMAL"), (false, true, false));
    assert_eq!(seen(Some("<placeables/>"), Some("<economy/>"), Some("<missions/>"), "NORMAL"), (true, false, true));
    assert_eq!(seen(Some("<placeables/>"), Some("<economy"), Some("<autre/>"), "HARD"), (true, true, false));
    assert_eq!(seen(Some("<placeables/>"), None, None, "INCONNUE"), (false, true, false), "difficulté inconnue : aucun prix plutôt qu'un faux");
    // valeurs absurdes : ni panique, ni nombre inventé
    let odd = "<placeables><placeable uniqueId=\"a\" filename=\"x\"><sellingStation><stats/><stats fillType=\"A\"/><stats fillType=\"B\"><curveBaseCurve nominalAmplitude=\"NaN\" amplitude=\"1\" period=\"0\" time=\"1\"/></stats>\
        <stats fillType=\"C\"><curveBaseCurve nominalAmplitude=\"0.04\" amplitude=\"-1e300\" period=\"4\" time=\"1\"/><curve1 nominalAmplitude=\"1\" amplitude=\"-1e300\" period=\"4\" time=\"1\"/></stats></sellingStation></placeable><placeable><sellingStation><stats fillType=\"A\"/></sellingStation></placeable></placeables>";
    let past = invented_economy().replace("OAT", "C").replace("\">900<", "\">rien<");
    let r = look(Some(odd), Some(&past), Some("<missions><a/><b uniqueId=\"b\"><info reward=\"-5\" completion=\"7\"/><endDate endDay=\"1\" endDayTime=\"x\"/></b><c uniqueId=\"c\"><endDate endDay=\"1\" endDayTime=\"0\"/></c></missions>"), c, "NORMAL", &mut Cuts::new());
    assert!(arr(&r.market.unwrap(), "stations").is_empty());
    let contracts = r.contracts.unwrap();
    let first = &list(&contracts)[0];
    assert_eq!((list(&contracts).len(), first.get("reward"), first.get("completion"), first.get("minutesLeft")), (2, None, None, None));
    assert_eq!(f(&list(&contracts)[1], "minutesLeft"), 0.0, "échéance passée");
}

/// Fichiers démesurés : listes coupées et signalées.
#[test]
fn endless_lists_are_cut_and_say_so() {
    let size = |places: &str, missions: &str| {
        let mut cut = Cuts::new();
        let r = look(Some(&format!("<placeables>{places}</placeables>")), Some(&invented_economy()), Some(&format!("<missions>{missions}</missions>")), &mut Catalog::default(), "NORMAL", &mut cut);
        (arr(&r.market.unwrap(), "stations").len(), list(&r.contracts.unwrap()).len(), cut)
    };
    let shops = |n: usize| (0..n).map(|i| station(&format!("s{i}"), "x.xml", &[stats("WHEAT", 1.0, 0.0)])).collect::<String>();
    let jobs = |n: usize| (0..n).map(|i| format!("<plowMission uniqueId=\"c{i}\"/>")).collect::<String>();
    assert_eq!(size(&shops(MAX_STATIONS), &jobs(MAX_CONTRACTS)), (MAX_STATIONS, MAX_CONTRACTS, Cuts::new()));
    assert_eq!(size(&shops(MAX_STATIONS + 1), &jobs(MAX_CONTRACTS + 1)), (MAX_STATIONS, MAX_CONTRACTS, Cuts::from([Cut::Market, Cut::Contracts])));
    let long = "x".repeat(crate::save::tests::LONG_ID);
    assert_eq!(size(&station(&long, "x.xml", &[stats("WHEAT", 1.0, 0.0)]), &format!("<plowMission uniqueId=\"{long}\"/>")), (0, 0, Cuts::from([Cut::Market, Cut::Contracts])));
    let wide: Vec<String> = (0..=MAX_GOODS).map(|i| stats(&format!("P{i}"), 1.0, 0.0)).collect();
    assert_eq!(size(&station("s", "x.xml", &wide), "").2, Cuts::from([Cut::Market]));
}
