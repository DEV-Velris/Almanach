use super::*;
use crate::catalog::tests::world;
use crate::pages::vehicles::{breakdowns as shown_breakdowns, condition_known, needs_repair};
use crate::settings::Lang;

const ADS_09: &str = "0.9.2.8";

fn one(id: &str, file: &str, state: &str, inside: &str) -> String {
    format!("<vehicle filename=\"{file}\" uniqueId=\"{id}\" age=\"24.6\" price=\"60000\" farmId=\"1\" propertyState=\"{state}\" operatingTime=\"36000\">{inside}</vehicle>")
}

/// Une petite flotte : un tracteur du jeu et sa remorque de mod, un DLC, un mod absent, trois machines suivies par ADS.
pub fn invented_vehicles() -> String {
    let worn = "<wearable damage=\"0.25\"><wearNode amount=\"0.36\"/></wearable><washable><dirtNode amount=\"0.6\"/><dirtNode amount=\"0\"/></washable>";
    let tank = "<fillUnit><unit index=\"1\" fillType=\"DIESEL\" fillLevel=\"40\"/><unit index=\"2\" fillType=\"AIR\" fillLevel=\"900\"/></fillUnit>";
    let ads = |more: &str| format!("<wearable damage=\"0\"><wearNode amount=\"0.1\"/></wearable><AdvancedDamageSystem {more}/>");
    let tractor = "data/vehicles/acme/t/tractor.xml";
    [
        one("tracteur", tractor, "OWNED", &format!("<component index=\"1\" position=\"10.04 2 -3.5\"/><configuration name=\"motor\" id=\"1\" isActive=\"false\"/><configuration name=\"motor\" id=\"BIG\" isActive=\"true\"/>{worn}{tank}<attacherJoints><attachedImplement attachedVehicleUniqueId=\"remorque\"/></attacherJoints>")),
        one("remorque", "$moddir$FS25_Pack/xml/Child.xml", "LEASED", &format!("{worn}<consumable><type typeName=\"BALE_NET\"/></consumable><fillUnit><unit index=\"1\" fillType=\"BALE_NET\" fillLevel=\"3\"/><unit index=\"2\" fillType=\"UNKNOWN\" fillLevel=\"0\"/></fillUnit>")),
        one("dlc", "$pdlcdir$grosPack/vehicles/marque/m1240/m1240.xml", "OWNED", &format!("{worn}{tank}<drivable/>")).replacen("<vehicle ", "<vehicle modName=\"pdlc_grosPack\" ", 1),
        one("absent", "$moddir$FS25_Absent/Outil_13.xml", "MISSION", worn),
        one("cachée", tractor, "OWNED", &ads("isExcludedByPlayer=\"false\" condition=\"0.5631\" state=\"ads_spec_state_ready\" breakdowns=\"GENERAL_WEAR,1,0.00,0,1,1,0.00,1;BEARING_WEAR,2,1786250.00,0,1,1,0.00,1\"")),
        one("saine", tractor, "OWNED", &ads("isExcludedByPlayer=\"false\" condition=\"0.5631\" state=\"ads_spec_state_ready\" breakdowns=\"\"")),
        one("connue", tractor, "OWNED", &ads("isExcludedByPlayer=\"false\" condition=\"0.9\" state=\"ads_spec_state_repair\" breakdowns=\"BEARING_WEAR,2,1786250.00,1,1,1,0.00,1;TURBO,1,0,0,1,1,0,1\"")),
        one("exclue", tractor, "OWNED", "<wearable damage=\"0.4\"><wearNode amount=\"0\"/></wearable><AdvancedDamageSystem isExcludedByPlayer=\"true\" condition=\"1\"/>"),
        one("palette", "data/objects/p.xml", "OWNED", "<pallet age=\"0\"/>"),
        one("voisin", tractor, "OWNED", worn).replace("farmId=\"1\"", "farmId=\"2\""),
    ]
    .concat()
}

pub fn invented_mods(ads: &str) -> Vec<(String, String, String)> {
    [("FS25_AdvancedDamageSystem", "ADS", ads), ("pdlc_grosPack", "Gros Pack", "1.0.0.0"), ("FS25_Pack", "Pack", "1.0.0.0")].map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).to_vec()
}

fn fleet(tag: &str, body: &str, ads: &str) -> Vec<Value> {
    let (docs, game) = world(tag);
    let mut catalog = Catalog::default();
    catalog.refresh(Lang::Fr, game.to_str().unwrap(), || vec![docs.clone()]);
    let list = section(&format!("<vehicles>{body}</vehicles>"), 1, &invented_mods(ads), &mut catalog, &mut Cuts::new()).unwrap();
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    list.as_array().unwrap().clone()
}

fn get<'a>(list: &'a [Value], id: &str) -> &'a Value {
    list.iter().find(|v| v["id"] == id).unwrap_or_else(|| panic!("{id} absent"))
}

#[test]
fn a_vehicle_joins_the_save_and_its_sheet() {
    let list = fleet("fleet", &invented_vehicles(), ADS_09);
    assert_eq!(list.len(), 8, "ni palette, ni véhicule d'une autre ferme");
    let t = get(&list, "tracteur");
    assert_eq!((&t["fullName"], &t["category"], &t["motorized"], &t["newPrice"]), (&json!("John Deere T120"), &json!("TRACTORSS"), &json!(true), &json!(50000.0)));
    assert_eq!((&t["hours"], &t["age"], &t["price"], &t["x"], &t["z"]), (&json!(10.0), &json!(24.0), &json!(60000.0), &json!(10.0), &json!(-3.5)));
    assert_eq!((&t["damage"], &t["wear"], &t["dirt"]), (&json!(25.0), &json!(36.0), &json!(60.0)));
    assert_eq!(t["fuels"], json!([{"type": "DIESEL", "level": 40.0, "capacity": 200.0}]), "l'air ne compte pas");
    assert_eq!((&t["motor"]["torqueNm"], &t["attached"]), (&json!(500.0), &json!(["remorque"])));
    // 60 000 × (1 − 10/600) × 0,6807 (2 ans) − réparation 675 − peinture 7 200
    assert_eq!((&t["repairCost"], &t["sellValue"]), (&json!(675.0), &json!(32285.0)));
    let r = get(&list, "remorque");
    assert_eq!((&r["fullName"], &r["leased"], &r["rootId"]), (&json!("Acmé Nom français"), &json!(true), &json!("tracteur")));
    assert_eq!(r["loads"], json!([{"fillType": "BALE_NET", "level": 3.0, "unit": 1}]), "capacité d'un consommable : inconnue");
}

#[test]
fn without_a_sheet_only_the_state_is_given() {
    let list = fleet("nosheet", &invented_vehicles(), ADS_09);
    let d = get(&list, "dlc");
    assert_eq!((&d["sheet"], &d["file"], &d["source"], &d["motorized"]), (&json!("dlc"), &json!("m1240"), &json!("Gros Pack"), &json!(true)));
    assert_eq!(d["fuels"], json!([{"type": "DIESEL", "level": 40.0}]));
    assert_eq!((&d["damage"], &d["hours"]), (&json!(25.0), &json!(10.0)));
    let a = get(&list, "absent");
    assert_eq!((&a["sheet"], &a["file"], &a["source"], &a["missionVehicle"]), (&json!("no_mod"), &json!("Outil_13"), &json!("FS25_Absent"), &json!(true)));
    for v in [d, a] {
        for key in ["name", "fullName", "brand", "category", "newPrice", "sellValue", "motor"] {
            assert!(v.get(key).is_none(), "{key} inventé");
        }
    }
    assert!(a.get("motorized").is_none(), "on ne sait pas");
}

#[test]
fn a_hidden_breakdown_cannot_be_guessed() {
    let list = fleet("ads", &invented_vehicles(), ADS_09);
    // mêmes champs, mêmes valeurs : rien ne distingue la machine qui a une panne cachée
    let (mut hidden, mut sound) = (get(&list, "cachée").clone(), get(&list, "saine").clone());
    hidden["id"] = Value::Null;
    sound["id"] = Value::Null;
    assert_eq!(hidden, sound);
    assert_eq!((condition_known(&sound), needs_repair(&sound)), (Some(56.3), false));
    for key in ["damage", "repairCost", "sellValue"] {
        assert!(sound.get(key).is_none(), "{key} : ADS le fausse");
    }
    let known = get(&list, "connue");
    assert_eq!(shown_breakdowns(known), vec![("BEARING WEAR".to_string(), Some(2.0))], "la panne découverte seulement");
    assert_eq!(known["ads"]["status"], "repair");
    // exclue d'ADS : les dégâts du jeu
    assert_eq!(condition_known(get(&list, "exclue")), Some(60.0));
    // autre version : l'état, mais rien sur les pannes, qu'il y en ait ou non
    let list = fleet("ads12", &invented_vehicles(), "0.12.2.2");
    assert!(["cachée", "saine", "connue"].iter().all(|id| get(&list, id)["ads"].get("breakdowns").is_none()));
    // état illisible : « — », pas 100 %
    let list = fleet("adsbad", &one("x", "data/vehicles/acme/t/tractor.xml", "OWNED", "<wearable damage=\"0\"/><AdvancedDamageSystem condition=\"?\"/>"), ADS_09);
    assert_eq!(condition_known(&list[0]), None);
}

/// Identifiants démesurés et listes sans fin : rien n'est recopié en masse, et ce qui manque est signalé.
#[test]
fn huge_identifiers_and_lists_are_cut_and_say_so() {
    let read = |body: &str| {
        let mut cut = Cuts::new();
        let list = section(&format!("<vehicles>{body}</vehicles>"), 1, &[], &mut Catalog::default(), &mut cut).unwrap();
        (list.as_array().unwrap().clone(), cut)
    };
    let hitch = |tools: &[String]| format!("<attacherJoints>{}</attacherJoints>", tools.iter().map(|t| format!("<attachedImplement attachedVehicleUniqueId=\"{t}\"/>")).collect::<String>());
    let ids = |n: usize| (0..n).map(|i| format!("t{i}")).collect::<Vec<_>>();
    let long = "x".repeat(crate::save::tests::LONG_ID);

    // le tracteur au nom géant n'est pas lu, et son nom n'est pas recopié dans l'outil qu'il tire
    let (list, cut) = read(&(one(&long, "x", "OWNED", &hitch(&ids(1))) + &one("t0", "x", "OWNED", "")));
    assert_eq!((list.len(), &list[0]["id"], list[0].get("rootId"), cut), (1, &json!("t0"), None, Cuts::from([Cut::Vehicles])));
    let (list, cut) = read(&one("a", "x", "OWNED", &hitch(&[long, "t0".into()])));
    assert_eq!((&list[0]["attached"], cut), (&json!(["t0"]), Cuts::from([Cut::Details])));

    for (n, expected) in [(MAX_ATTACHED, Cuts::new()), (MAX_ATTACHED + 1, Cuts::from([Cut::Details]))] {
        let (list, cut) = read(&one("a", "x", "OWNED", &hitch(&ids(n))));
        assert_eq!((list[0]["attached"].as_array().unwrap().len(), cut), (MAX_ATTACHED, expected));
    }
    for (n, expected) in [(MAX_TANKS, Cuts::new()), (MAX_TANKS + 1, Cuts::from([Cut::Details]))] {
        let units: String = (1..=n).map(|i| format!("<unit index=\"{i}\" fillType=\"WHEAT\" fillLevel=\"5\"/>")).collect();
        let (list, cut) = read(&one("a", "x", "OWNED", &format!("<fillUnit>{units}</fillUnit>")));
        assert_eq!((list[0]["loads"].as_array().unwrap().len(), cut), (MAX_TANKS, expected));
    }
    // les véhicules d'une autre ferme ne comptent pas
    let many = |n: usize| (0..n).map(|i| format!("<vehicle farmId=\"1\" uniqueId=\"v{i}\" filename=\"x\"/>")).collect::<String>() + "<vehicle farmId=\"2\" uniqueId=\"w\" filename=\"x\"/>";
    let (list, cut) = read(&many(MAX_VEHICLES));
    assert_eq!((list.len(), cut), (MAX_VEHICLES, Cuts::new()));
    let (list, cut) = read(&many(MAX_VEHICLES + 1));
    assert_eq!((list.len(), cut), (MAX_VEHICLES, Cuts::from([Cut::Vehicles])));
}

#[test]
fn odd_files_do_not_crash() {
    let mut catalog = Catalog::default();
    let mut read = |text: &str| section(text, 1, &[], &mut catalog, &mut Cuts::new());
    assert!(read("").is_none() && read("<vehicles><vehicle").is_none() && read("<autre/>").is_none());
    assert_eq!(read("<vehicles/>"), Some(json!([])));
    // sans identifiant ni fiche : ignoré ; valeurs absentes ou absurdes : absentes
    let list = read("<vehicles><vehicle farmId=\"1\"/><vehicle farmId=\"1\" uniqueId=\"a\" filename=\"x\" operatingTime=\"-5\" price=\"abc\"/></vehicles>").unwrap();
    let v = &list.as_array().unwrap()[0];
    for key in ["hours", "price", "age", "damage", "wear", "dirt", "x"] {
        assert!(v.get(key).is_none(), "{key}");
    }
    // deux machines attelées l'une à l'autre
    let hitch = |id: &str, other: &str| format!("<vehicle farmId=\"1\" uniqueId=\"{id}\" filename=\"x\"><attacherJoints><attachedImplement attachedVehicleUniqueId=\"{other}\"/></attacherJoints></vehicle>");
    assert_eq!(read(&format!("<vehicles>{}{}</vehicles>", hitch("a", "b"), hitch("b", "a"))).unwrap().as_array().unwrap().len(), 2);
}
