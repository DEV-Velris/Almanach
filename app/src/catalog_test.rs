//! Fiches inventées, dans un faux dossier de jeu et de faux dossiers de mods.
use super::*;
use crate::save::tests::{tmp, write_zip};

const TRACTOR: &str = "\u{feff}<?xml version=\"1.0\"?><vehicle type=\"tractor\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><storeData><name>Série T</name><specs><power>90</power></specs><price>50000</price>\
    <brand>JOHNDEERE</brand><category>tractorsS animals</category></storeData><motorized><motorConfigurations>\
    <motorConfiguration name=\"T90\"><motor torqueScale=\"0.4\" maxRpm=\"2000\"><torque normRpm=\"0.5\" torque=\"1\"/><torque normRpm=\"1\" torque=\"0.4\"/></motor></motorConfiguration>\
    <motorConfiguration name=\"T120\" saveId=\"BIG\"><motor torqueScale=\"0.5\"/></motorConfiguration></motorConfigurations></motorized>\
    <fillUnit><fillUnitConfigurations><fillUnitConfiguration><fillUnits><fillUnit fillTypes=\"diesel\" capacity=\"200\"/><fillUnit fillTypes=\"air\"/></fillUnits></fillUnitConfiguration>\
    <fillUnitConfiguration><fillUnits><fillUnit fillTypes=\"diesel\" capacity=\"300\"/></fillUnits></fillUnitConfiguration></fillUnitConfigurations></fillUnit></vehicle>";

/// Une fiche de mod qui part de celle du tracteur.
const CHILD: &str = "<vehicle><parentFile xmlFilename=\"$data/vehicles/acme/t/tractor.xml\"><attributes>\
    <set path=\"vehicle.storeData.name\" value=\"$l10n_nom\"/><set path=\"vehicle.storeData.brand\" value=\"ACME_FARM\"/><set path=\"vehicle.storeData.specs.weight(1)#value\" value=\"3\"/>\
    <remove path=\"vehicle.storeData.specs.power\"/><set path=\"vehicle.motorized.motorConfigurations.motorConfiguration(1)#vehicleName\" value=\"T150 spécial\"/>\
    <clearList path=\"vehicle.motorized.motorConfigurations.motorConfiguration\" keepIndex=\"2\"/></attributes></parentFile></vehicle>";

const DESC: &str = "<modDesc><brands><brand name=\"ACME_FARM\" title=\"Acmé\"/></brands><l10n filenamePrefix=\"texts/l10n\"><text name=\"court\"><en>Short</en><fr>Court</fr></text></l10n></modDesc>";

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// (dossier FS25, dossier du jeu)
pub fn world(tag: &str) -> (PathBuf, PathBuf) {
    let dir = tmp(tag);
    let (docs, game) = (dir.join("docs"), dir.join("Farming Simulator 25"));
    write(game.join("data/vehicles/acme/T/Tractor.xml"), TRACTOR);
    write(game.join("data/vehicles/acme/broken.xml"), "<vehicle><storeData>");
    write(game.join("secret.xml"), TRACTOR);
    let mut entries = vec![("modDesc.xml", DESC), ("xml/Child.xml", CHILD), ("texts/l10n_en.xml", "<l10n><elements><e k=\"nom\" v=\"English name\"/></elements></l10n>")];
    entries.push(("texts/l10n_fr.xml", "<l10n><texts><text name=\"nom\" text=\"Nom français\"/></texts></l10n>"));
    std::fs::create_dir_all(docs.join("mods")).unwrap();
    write_zip(&docs.join("mods/FS25_Pack.zip"), &entries.into_iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect::<Vec<_>>());
    write(docs.join("mods/FS25_Open/modDesc.xml"), "<modDesc/>");
    write(docs.join("mods/FS25_Open/a/b.xml"), "<vehicle><parentFile xmlFilename=\"a/c.xml\"/></vehicle>");
    write(docs.join("mods/FS25_Open/a/near.xml"), "<vehicle><parentFile xmlFilename=\"c.xml\"/></vehicle>");
    write(docs.join("mods/FS25_Open/a/c.xml"), "<vehicle><storeData><name params=\"X1|$l10n_shopItem_someNewTool\">%s (%s)</name></storeData></vehicle>");
    write(docs.join("mods/FS25_Open/a/loop.xml"), "<vehicle><parentFile xmlFilename=\"a/loop.xml\"/></vehicle>");
    write(docs.join("modSettings/FS25_Trap/modDesc.xml"), "<modDesc/>");
    (docs, game)
}

fn catalog(lang: Lang, docs: &Path, game: &Path) -> Catalog {
    let mut c = Catalog::default();
    assert!(c.refresh(lang, game.to_str().unwrap(), || vec![docs.to_path_buf()]));
    c.begin(std::iter::empty());
    c
}

#[test]
fn sheets_give_names_motors_and_tanks() {
    let (docs, game) = world("sheets");
    let mut c = catalog(Lang::Fr, &docs, &game);
    // la sauvegarde ne respecte pas la casse des fichiers
    let s = c.sheet("data/vehicles/ACME/t/tractor.xml").unwrap();
    assert_eq!((s.name.as_str(), s.brand.as_str(), s.category.as_str(), s.price, s.lifetime, s.has_power, s.motorized), ("Série T", "John Deere", "TRACTORSS", Some(50000.0), 600.0, true, true));
    let small = s.motor(Some("1")).unwrap();
    assert_eq!((small.max_rpm, small.torque_nm), (Some(2000.0), Some(400.0)));
    // la puissance culmine entre les deux points de la courbe : 41,9 kW à 1 000 tr/min, 33,5 à 2 000, 44,7 entre les deux
    assert!((small.power_kw.unwrap() - 44.68).abs() < 0.05, "{small:?}");
    assert_eq!(s.motor(Some("BIG")).unwrap().torque_nm, Some(500.0), "courbe héritée de la première variante");
    assert_eq!(s.item("motor", "BIG").unwrap().name, "T120");
    assert!(s.item("motor", "7").is_none() && s.item("inconnu", "1").is_none());
    assert_eq!((s.capacity(Some("2"), 1), s.capacity(None, 1), s.capacity(None, 2), s.capacity(None, 9), s.capacity(None, 0)), (Some(300.0), Some(200.0), None, None, None));
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn a_mod_sheet_completes_its_parent_in_the_language_of_the_player() {
    let (docs, game) = world("parent");
    for (lang, name) in [(Lang::Fr, "Nom français"), (Lang::En, "English name"), (Lang::Pl, "English name")] {
        let s = catalog(lang, &docs, &game).sheet("$moddir$fs25_pack/xml/child.xml").unwrap();
        assert_eq!((s.name.as_str(), s.brand.as_str(), s.price, s.has_power), (name, "Acmé", Some(50000.0), false));
        assert_eq!(s.item("motor", "BIG").unwrap().vehicle_name, "T150 spécial");
        assert!(s.item("motor", "2").is_none(), "clearList n'en garde qu'une");
    }
    // mod décompressé ; un parent sans préfixe part de la racine du mod, ou à défaut du dossier de la fiche ; clé inconnue : lisible
    let mut c = catalog(Lang::Fr, &docs, &game);
    for file in ["$moddir$FS25_Open/a/b.xml", "$moddir$FS25_Open/a/near.xml"] {
        assert_eq!(c.sheet(file).unwrap().name, "X1 (Some new tool)", "{file}");
    }
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn a_missing_sheet_says_why_and_no_path_leaves_its_folder() {
    let (docs, game) = world("missing");
    let mut c = catalog(Lang::Fr, &docs, &game);
    let mut why = |file: &str| c.sheet(file).err();
    assert_eq!(why("$pdlcdir$pack/vehicles/x.xml"), Some(Missing::Dlc));
    assert_eq!(why("$moddir$pdlc_pack/vehicles/x.xml"), Some(Missing::Dlc));
    assert_eq!(why("$moddir$FS25_Absent/x.xml"), Some(Missing::NoMod));
    assert_eq!(why("$moddir$FS25_Trap/modDesc.xml"), Some(Missing::NoMod), "modSettings n'est pas un dossier de mods");
    for file in ["data/vehicles/acme/broken.xml", "data/vehicles/absent.xml", "$moddir$FS25_Pack/absent.xml", "$moddir$FS25_Pack/modDesc.xml", "$moddir$FS25_Open/a/loop.xml", "", "data", "x.xml"] {
        assert_eq!(why(file), Some(Missing::Unreadable), "{file}");
    }
    for file in ["data/../secret.xml", "data/vehicles/../../secret.xml", "$data\\..\\secret.xml", "$moddir$FS25_Open/../FS25_Open/a/c.xml", "data/C:/secret.xml", "/etc/passwd", "$moddir$../x.xml"] {
        assert!(why(file).is_some(), "{file} sort du dossier");
    }
    assert_eq!(parts("a/./b/../c"), Some(vec!["a".to_string(), "c".to_string()]));

    let mut without = Catalog::default();
    without.refresh(Lang::Fr, "/nulle/part", Vec::new);
    assert_eq!(without.sheet("data/vehicles/acme/t/tractor.xml").err(), Some(Missing::NoGame));
    assert!(without.wrong_folder() && without.game().is_none());
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn hostile_sheets_are_refused_without_crashing() {
    let (docs, game) = world("hostile");
    let put = |name: &str, text: String| write(game.join("data").join(name), &text);
    put("deep.xml", format!("<vehicle>{}{}</vehicle>", "<a>".repeat(20_000), "</a>".repeat(20_000)));
    put("big.xml", format!("<vehicle>{}</vehicle>", " ".repeat(17 * 1024 * 1024)));
    put("wide.xml", format!("<vehicle><parentFile xmlFilename=\"data/vehicles/acme/t/tractor.xml\"><attributes>{}</attributes></parentFile></vehicle>", (0..2000).map(|i| format!("<set path=\"vehicle.x{i}(255).y(255)\" value=\"1\"/><set path=\"vehicle.a(99999999999)\" value=\"1\"/><remove path=\"vehicle\"/>")).collect::<String>()));
    let mut c = catalog(Lang::Fr, &docs, &game);
    assert_eq!(c.sheet("data/deep.xml").err(), Some(Missing::Unreadable));
    assert_eq!(c.sheet("data/big.xml").err(), Some(Missing::Unreadable));
    assert_eq!(c.sheet("data/wide.xml").unwrap().name, "Série T", "ajouts limités, la fiche reste lisible");
    std::fs::write(docs.join("mods/FS25_Bad.zip"), b"pas un zip").unwrap();
    let mut c = catalog(Lang::Fr, &docs, &game);
    assert_eq!(c.sheet("$moddir$FS25_Bad/x.xml").err(), Some(Missing::Unreadable));
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Ce qu'une fiche fait recopier à chaque véhicule reste court, ses modifications et la mémoire des fiches sont bornées.
#[test]
fn a_sheet_cannot_fill_the_memory() {
    let (docs, game) = world("bounded");
    let put = |name: &str, text: String| write(game.join("data").join(name), &text);
    let long = "x".repeat(5000);
    put("long.xml", format!("<vehicle><storeData><name>{long}</name><brand>{long}</brand><category>{long}</category></storeData></vehicle>"));
    let changes = |n: usize| format!("<vehicle><parentFile xmlFilename=\"data/vehicles/acme/t/tractor.xml\"><attributes>{}</attributes></parentFile></vehicle>", "<remove path=\"vehicle.x\"/>".repeat(n));
    put("full.xml", changes(MAX_CHANGES));
    put("over.xml", changes(MAX_CHANGES + 1));
    let mut c = catalog(Lang::Fr, &docs, &game);
    let s = c.sheet("data/long.xml").unwrap();
    assert_eq!((s.name.len(), s.brand.len(), s.category.len()), (60, 60, 60));
    assert_eq!(c.sheet("data/full.xml").unwrap().name, "Série T");
    assert_eq!(c.sheet("data/over.xml").err(), Some(Missing::Unreadable));

    // plus de place : le cache est vidé une fois ; plein de nouveau dans la même lecture, la fiche suivante est refusée et celles qui sont
    // là restent, jusqu'à la lecture d'après
    let weight = s.weight();
    assert!(weight < 1000, "{weight}");
    let one = weight + "data/long.xml".len() + KEY_COST;
    c.forget();
    c.room = one;
    assert!(c.sheet("data/long.xml").is_ok() && c.room == 0);
    assert!(c.sheet("data/full.xml").is_ok());
    assert_eq!((c.sheets.len(), c.emptied), (1, true), "vidé, puis rempli de nouveau");
    c.room = one;
    assert!(c.sheet("data/long.xml").is_ok());
    assert_eq!(c.sheet("data/over.xml").err(), Some(Missing::Unreadable));
    assert_eq!(c.sheets.len(), 2, "rien n'est vidé ni retenu de plus");
    c.begin(std::iter::empty());
    assert!(c.sheet("data/vehicles/acme/t/tractor.xml").is_ok());
    assert_eq!(c.sheets.len(), 1);
    c.forget();
    assert!(c.sheet("data/full.xml").is_ok() && c.room > MAX_KEPT - 10_000);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Un serveur qui invente d'autres noms de fiches à chaque version : ce qui en est retenu reste borné, et les vraies fiches se lisent.
#[test]
fn endless_missing_sheets_do_not_fill_the_memory() {
    let (docs, game) = world("endless");
    let mut c = catalog(Lang::Fr, &docs, &game);
    let kept = |c: &Catalog| {
        let keys = c.sheets.keys().chain(c.barns.keys()).chain(c.buildings.keys()).chain(&c.used);
        keys.map(|k| k.len() + KEY_COST).sum::<usize>()
    };
    let long = "x".repeat(200);
    let start = Instant::now();
    let (mut most, mut sent) = (0, 0);
    for version in 0..60 {
        c.begin(std::iter::empty());
        for n in 0..1000 {
            let file = format!("$moddir$FS25_{version}_{n}_{long}/{long}.xml");
            sent += 3 * file.len();
            let found = [c.sheet(&file).err(), c.barn(&file).err(), c.building(&file).err()];
            assert_eq!(found, [Some(Missing::NoMod); 3]);
        }
        assert!(c.sheet("$moddir$FS25_Pack/xml/child.xml").is_ok(), "version {version}");
        assert!(c.used.contains("fs25_pack"), "un mod présent reste suivi");
        c.end();
        most = most.max(kept(&c));
    }
    println!("{} Mo de noms reçus, {} Mo gardés au plus, en {:?}", sent >> 20, most >> 20, start.elapsed());
    assert!(sent > MAX_KEPT && most > MAX_KEPT / 2 && most <= MAX_KEPT, "{sent} {most}");

    // un nom démesuré n'est pas retenu du tout, ni celui de son mod
    let (sheets, used) = (c.buildings.len(), c.used.len());
    for n in 0..100 {
        let name = format!("{n}{}", "y".repeat(16_000));
        assert_eq!(c.building(&format!("$moddir$FS25/{name}.xml")).err(), Some(Missing::Unreadable));
        assert!(c.product_names("", vec![name]).is_empty());
    }
    assert_eq!((c.buildings.len(), c.used.len()), (sheets, used));
    assert!(c.building(&format!("data/{}", "z".repeat(MAX_PATH - 5))).is_err() && c.buildings.len() == sheets + 1, "la limite elle-même est permise");
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn mods_come_from_the_folder_made_for_this_save() {
    let (docs, game) = world("folders");
    let other = |name: &str| format!("<vehicle><storeData><name>{name}</name></storeData></vehicle>").into_bytes();
    let moved = docs.parent().unwrap().join("ailleurs");
    for (dir, name) in [(docs.join("mods Deutschland"), "voisin"), (moved.clone(), "déplacé")] {
        std::fs::create_dir_all(&dir).unwrap();
        write_zip(&dir.join("FS25_Both.zip"), &[("v.xml".to_string(), other(name))]);
    }
    write_zip(&docs.join("mods/FS25_Both.zip"), &[("v.xml".to_string(), other("mods"))]);
    write_zip(&docs.join("mods Deutschland/FS25_Map.zip"), &[("x".to_string(), Vec::new())]);
    let name = |mods: &[&str]| {
        let mut c = catalog(Lang::Fr, &docs, &game);
        c.begin(mods.iter().copied());
        c.sheet("$moddir$FS25_Both/v.xml").unwrap().name.clone()
    };
    assert_eq!(name(&["FS25_Both"]), "mods");
    assert_eq!(name(&["FS25_Both", "FS25_Map"]), "voisin", "le dossier qui a tous les mods de la sauvegarde");
    let settings = |active: bool| std::fs::write(docs.join("gameSettings.xml"), format!("<gameSettings><modsDirectoryOverride active=\"{active}\" directory=\"{}\"/></gameSettings>", moved.display())).unwrap();
    settings(false);
    assert_eq!(name(&["FS25_Both"]), "mods");
    settings(true);
    assert_eq!(name(&["FS25_Both"]), "déplacé");
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn sheets_are_kept_until_a_used_mod_changes() {
    let (docs, game) = world("cache");
    let mut c = catalog(Lang::Fr, &docs, &game);
    let look = |c: &mut Catalog| {
        c.scanned = Some(Instant::now() - SCAN_EVERY);
        c.refresh(Lang::Fr, game.to_str().unwrap(), || vec![docs.clone()])
    };
    assert!(c.sheet("$moddir$FS25_Pack/xml/child.xml").is_ok());
    assert_eq!(c.sheet("$moddir$FS25_New/v.xml").err(), Some(Missing::NoMod));
    c.end();
    assert!(!look(&mut c), "rien n'a bougé");
    write_zip(&docs.join("mods/FS25_Autre.zip"), &[("x".to_string(), Vec::new())]);
    assert!(!look(&mut c), "un mod qui ne sert pas ici");
    assert_eq!(c.sheets.len(), 2);
    write_zip(&docs.join("mods/FS25_New.zip"), &[("v.xml".to_string(), b"<vehicle/>".to_vec())]);
    assert!(look(&mut c), "le mod qui manquait est arrivé");
    c.begin(std::iter::empty());
    assert!(c.sheet("$moddir$FS25_New/v.xml").is_ok());
    assert!(c.refresh(Lang::En, game.to_str().unwrap(), || vec![docs.clone()]), "autre langue");
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn the_game_is_found_from_steam_or_a_typed_folder() {
    let (docs, game) = world("steam");
    for typed in [game.clone(), game.join("data"), game.join("FarmingSimulator2025.exe")] {
        assert_eq!(game_root(&typed), Some(game.clone()));
    }
    assert_eq!(game_root(&docs), None);
    let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Jeux\"\n\t}\n}\n";
    assert_eq!(steam_libraries(vdf), vec![PathBuf::from("C:\\Program Files (x86)\\Steam"), PathBuf::from("D:\\Jeux")]);
    let steam = docs.parent().unwrap().join("Steam");
    write(steam.join("steamapps/libraryfolders.vdf"), "\"path\" \"/autre/disque\"");
    assert_eq!(steam_games(&[steam.clone()]), vec![steam.join("steamapps/common/Farming Simulator 25"), PathBuf::from("/autre/disque/steamapps/common/Farming Simulator 25")]);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

#[test]
fn names_stay_readable_without_the_game_texts() {
    assert_eq!(readable("shopItem_frontloaderLogFork"), "Frontloader log fork");
    assert_eq!(readable("x"), "X");
    assert_eq!((brand_title("FENDT"), brand_title("TAYLOR_ATTACHMENTS"), brand_title("VAEDERSTAD")), ("Fendt".into(), "Taylor Attachments".into(), "Väderstad".into()));
    for (key, _) in GAME_TEXTS {
        for lang in Lang::ALL {
            assert_ne!(game_text(lang, key), Some("?"), "{key}");
        }
    }
}
