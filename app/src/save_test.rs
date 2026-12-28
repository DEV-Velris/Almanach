//! Tests de la lecture d'une sauvegarde : petits XML inventés, plus une comparaison avec un export du mod si `ALMANACH_SAVE_TEST`
//! désigne un dossier contenant `save/` (la sauvegarde) et `mod/` (l'export de la même partie au même instant).
use super::*;
use crate::data::{f, s, Snapshot};
use std::io::Write;
use std::sync::RwLock;

pub fn career(name: &str, mods: &str) -> String {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><careerSavegame revision=\"2\" valid=\"true\"><settings><savegameName>{name}</savegameName><creationDate>2026-01-02</creationDate>\
         <mapId>MapTest</mapId><mapTitle>Val d'Essai</mapTitle><saveDate>2026-01-31</saveDate><initialMoney>1000</initialMoney><timeScale>5.000000</timeScale></settings>{mods}</careerSavegame>"
    )
}

/// Deux mois terminés et le mois en cours.
fn farm(id: i64, name: &str, money: f64, loan: f64) -> String {
    format!(
        "<farm farmId=\"{id}\" name=\"{name}\" loan=\"{loan}\" money=\"{money}\"><finances><stats day=\"0\"><soldMilk>300.5</soldMilk><wagePayment>-100</wagePayment><newVehiclesCost>-1000</newVehiclesCost></stats>\
         <stats day=\"2\"><propertyMaintenance>-60</propertyMaintenance><soldMilk>20</soldMilk></stats><stats day=\"1\"><propertyMaintenance>-50</propertyMaintenance><soldMilk>10</soldMilk></stats></finances></farm>"
    )
}

/// Jour écoulé 10 (jour 12 du calendrier), 2 jours par mois : mois 6. Prévisions : soleil, puis nuages, puis pluie jusqu'au lendemain.
pub fn environment(minutes: f64) -> String {
    let spell = |kind: &str, day: i64, start_h: i64, hours: i64| format!("<instance typeName=\"{kind}\" startDay=\"{day}\" startDayTime=\"{}\" duration=\"{}\"/>", start_h * 3_600_000, hours * 3_600_000);
    let forecast = [spell("SUN", 10, 6, 6), spell("CLOUDY", 10, 12, 8), spell("RAIN", 10, 20, 6), spell("SUN", 11, 2, 22), spell("SUN", 12, 0, 12), spell("CLOUDY", 12, 12, 12), spell("SNOW", 13, 0, 5)].concat();
    format!("<environment><dayTime>{minutes}</dayTime><currentDay>12</currentDay><currentMonotonicDay>10</currentMonotonicDay><daysPerPeriod>2</daysPerPeriod><weather><forecast>{forecast}</forecast></weather></environment>")
}

const LANDS: &str = "<farmlands><farmland id=\"1\" farmId=\"1\"/><farmland id=\"2\" farmId=\"1\"/><farmland id=\"3\" farmId=\"2\"/></farmlands>";
const FIELD_LIST: &str = "<fields><field id=\"1\"/><field id=\"3\"/></fields>";
const BANK_MOD: &str = "<mod modName=\"FS25_BankCredit\" title=\"Bank\" version=\"1.1.0.1\"/>";
const LOANS: &str = "<bankcredit version=\"1\"><rateModel currentRate=\"4.5\" trend=\"1\"/>\
    <loan id=\"1\" farmId=\"1\" type=\"1\" amount=\"9000\" restAmount=\"4000\" interestRate=\"4\" riskLevel=\"1\" duration=\"12\" restDuration=\"6\" dscr=\"-1\" paidOff=\"false\" monthlyPayment=\"700\"/>\
    <loan id=\"2\" farmId=\"1\" type=\"1\" amount=\"500\" restAmount=\"0\" interestRate=\"4\" riskLevel=\"1\" duration=\"12\" restDuration=\"0\" paidOff=\"true\" monthlyPayment=\"50\"/>\
    <loan id=\"3\" farmId=\"2\" type=\"1\" amount=\"800\" restAmount=\"800\" interestRate=\"4\" riskLevel=\"1\" duration=\"12\" restDuration=\"12\" paidOff=\"false\" monthlyPayment=\"70\"/>\
    <annualReport><entry farmId=\"2\" year=\"1\" interestPaid=\"5\" principalPaid=\"5\" loansOpened=\"1\" loansClosed=\"0\"/></annualReport></bankcredit>";

fn files(list: &[(&'static str, String)]) -> Files {
    list.iter().map(|(n, t)| (*n, t.trim_start_matches('\u{feff}').to_string())).collect()
}

fn base(mods: &str) -> Vec<(&'static str, String)> {
    vec![(CAREER, career("Essai", mods)), (FARMS, format!("<farms>{}</farms>", farm(1, "Les Essarts", 5000.25, 700.0))), (ENVIRONMENT, environment(600.0)), (FARMLAND, LANDS.into()), (FIELDS, FIELD_LIST.into())]
}

fn section<'a>(built: &'a Built, name: &str) -> Option<&'a Value> {
    built.sections.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
}

pub fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("almanach_save_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write_dir(dir: &Path, list: &[(&'static str, String)]) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, text) in list {
        std::fs::write(dir.join(name), text).unwrap();
    }
}

fn write_zip(path: &Path, entries: &[(String, Vec<u8>)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in entries {
        zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

fn read_at(path: &Path) -> Result<Files, Problem> {
    observe(path).and_then(|place| read_files(&place))
}

#[test]
fn sections_hold_what_the_save_gives_and_nothing_else() {
    let b = build(&files(&base("")), 1).unwrap();
    let farm = section(&b, "farm").unwrap();
    assert_eq!((f(farm, "money"), f(farm, "loan"), s(farm, "farmName")), (5000.25, 700.0, "Les Essarts"));
    assert_eq!(farm["counts"], json!({"farmlandsOwned": 2, "fieldsOwned": 1}), "pas de surface");
    assert!(farm.get("loanMax").is_none() && farm["weather"].get("temperature").is_none());
    let gt = &b.game_time;
    assert_eq!((f(gt, "period"), f(gt, "dayInPeriod"), f(gt, "year"), f(gt, "hour"), f(gt, "minute")), (6.0, 2.0, 1.0, 10.0, 0.0));
    assert_eq!((b.hour, b.minute), (10 * 24 + 10, 0), "l'historique suit les jours écoulés, pas le calendrier");
    let fin = section(&b, "finances").unwrap();
    assert!(fin.get("session").is_none());
    let history = fin["stats"]["history"].as_array().unwrap();
    assert_eq!(history.iter().map(|h| f(h, "soldMilk")).collect::<Vec<_>>(), vec![10.0, 20.0], "du plus ancien au plus récent, quel que soit l'ordre du fichier");
    assert_eq!(f(&fin["stats"]["finances"], "soldMilk"), 300.5);
    assert!(section(&b, "bank").is_none());
}

#[test]
fn weather_stops_where_the_forecast_stops() {
    let b = build(&files(&base("")), 1).unwrap();
    let w = &section(&b, "farm").unwrap()["weather"];
    assert_eq!(s(w, "type"), "SUN");
    let kinds: Vec<&str> = w["hourly"].as_array().unwrap().iter().map(|h| s(h, "type")).collect();
    assert_eq!((kinds.len(), kinds[1], kinds[2], kinds[9], kinds[10], kinds[15], kinds[16]), (24, "SUN", "CLOUDY", "CLOUDY", "RAIN", "RAIN", "SUN"));
    let daily: Vec<(f64, &str)> = w["daily"].as_array().unwrap().iter().map(|d| (f(d, "day"), s(d, "type"))).collect();
    assert_eq!(daily, vec![(11.0, "RAIN"), (12.0, "PARTIALLY_CLOUDY")], "le jour 13 n'est couvert qu'en partie : pas annoncé");
    // ni prévisions, ni temps du moment : pas de météo du tout
    let mut bare = base("");
    bare[2].1 = "<environment><dayTime>600</dayTime><currentDay>1</currentDay><currentMonotonicDay>1</currentMonotonicDay><daysPerPeriod>1</daysPerPeriod></environment>".into();
    assert!(section(&build(&files(&bare), 1).unwrap(), "farm").unwrap().get("weather").is_none());
}

#[test]
fn bank_and_credit_debt_is_never_shown_as_zero() {
    let mut list = base(BANK_MOD);
    list[1].1 = format!("<farms>{}</farms>", farm(1, "A", 5000.0, 0.0));
    let without_file = build(&files(&list), 1).unwrap();
    assert!(section(&without_file, "bank").is_none());
    assert!(section(&without_file, "farm").unwrap().get("loan").is_none(), "prêt inconnu, pas 0");
    assert_eq!(section(&without_file, "rules").unwrap()["bank"], json!({"present": true, "version": "1.1.0.1"}));

    list.push((BANK, LOANS.into()));
    let b = build(&files(&list), 1).unwrap();
    let bank = section(&b, "bank").unwrap();
    assert_eq!((f(bank, "outstanding"), bank["loans"].as_array().unwrap().len(), bank["years"].as_array().unwrap().len()), (4000.0, 2, 0), "seulement cette ferme");
    assert!(bank["loans"][0].get("dscr").is_none() && bank.get("effectiveLimit").is_none() && bank.get("avgIncome").is_none());

    // un prêt d'une forme inconnue : on ne dit rien plutôt qu'un total faux
    list.last_mut().unwrap().1 = LOANS.replace("restAmount=\"4000\"", "remaining=\"4000\"");
    let odd = build(&files(&list), 1).unwrap();
    assert!(section(&odd, "bank").is_none() && section(&odd, "farm").unwrap().get("loan").is_none());

    // fichier resté d'une partie où le mod était actif : le prêt du jeu compte
    let mut gone = base("");
    gone.push((BANK, LOANS.into()));
    let gone = build(&files(&gone), 1).unwrap();
    assert!(section(&gone, "bank").is_none() && f(section(&gone, "farm").unwrap(), "loan") == 700.0);
}

#[test]
fn broken_files_are_refused() {
    let with = |i: usize, text: &str| {
        let mut list = base("");
        list[i].1 = text.to_string();
        let files = files(&list);
        info(&files).and_then(|_| build(&files, 1)).err()
    };
    let whole = environment(600.0);
    assert_eq!(with(2, &whole[..whole.len() - 20]), Some(Problem::Unreadable(ENVIRONMENT)), "fichier coupé");
    assert_eq!(with(2, &environment(99999.0)), Some(Problem::Unreadable(ENVIRONMENT)));
    assert_eq!(with(0, &career("X", "").replace("valid=\"true\"", "valid=\"false\"")), Some(Problem::Unreadable(CAREER)));
    assert_eq!(with(1, "<farms><farm farmId=\"0\" money=\"1\"/></farms>"), Some(Problem::NoFarm));
    assert_eq!(with(1, "<farms><farm farmId=\"1\" name=\"A\"/></farms>"), Some(Problem::Unreadable(FARMS)), "argent absent : pas 0 €");
    assert_eq!(with(1, "<!DOCTYPE farms [<!ENTITY a \"aaaa\">]><farms>&a;</farms>"), Some(Problem::Unreadable(FARMS)));
    let wide = format!("<farms><farm {}/></farms>", (0..20_000).map(|i| format!("a{i}=\"\" ")).collect::<String>());
    assert_eq!(with(1, &wide), Some(Problem::Unreadable(FARMS)), "balise démesurée");
}

#[test]
fn zips_are_read_wherever_the_save_is() {
    let dir = tmp("zip");
    let at = |prefix: &str| base("").into_iter().map(|(n, t)| (format!("{prefix}{n}"), t.into_bytes())).collect::<Vec<_>>();
    let zip = |name: &str, entries: &[(String, Vec<u8>)]| {
        write_zip(&dir.join(name), entries);
        dir.join(name)
    };
    let expected = files(&base(""));
    for (name, prefix) in [("root.zip", ""), ("sub.zip", "savegame1/"), ("deep.zip", "a/b/"), ("windows.zip", "savegame1\\")] {
        assert_eq!(read_at(&zip(name, &at(prefix))).as_ref(), Ok(&expected), "{name}");
    }
    let mut nested = at("");
    nested.extend(at("backup/"));
    assert_eq!(read_at(&zip("nested.zip", &nested)).as_ref(), Ok(&expected), "la moins enfouie");
    let mut two = at("savegame1/");
    two.extend(at("savegame2/"));
    assert_eq!(read_at(&zip("two.zip", &two)), Err(Problem::Several));
    assert_eq!(read_at(&zip("other.zip", &[("readme.txt".into(), b"x".to_vec())])), Err(Problem::NotASave));
    assert_eq!(read_at(&zip("part.zip", &at("")[..2])), Err(Problem::Missing(ENVIRONMENT)));
    // une entrée qui se déplie au-delà de la limite
    let mut bomb = at("");
    bomb[1].1 = vec![b' '; MAX_FILE as usize + 1];
    assert_eq!(read_at(&zip("bomb.zip", &bomb)), Err(Problem::Unreadable(FARMS)));
    std::fs::write(dir.join("not.zip"), b"hello").unwrap();
    assert_eq!(read_at(&dir.join("not.zip")), Err(Problem::BadZip));
    assert_eq!(read_at(&dir.join("absent")), Err(Problem::NotFound));
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().is_dir()).collect();
    assert!(names.is_empty(), "rien n'est extrait sur le disque");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn folders_and_the_list_of_local_saves() {
    let dir = tmp("dirs");
    write_dir(&dir.join("savegame2"), &base(""));
    assert_eq!(read_at(&dir).as_ref(), Ok(&files(&base(""))), "un dossier qui contient la sauvegarde");
    write_dir(&dir.join("savegame10"), &base(""));
    write_dir(&dir.join("savegameBackup"), &base(""));
    std::fs::create_dir_all(dir.join("savegame3")).unwrap();
    assert_eq!(read_at(&dir), Err(Problem::Several));
    let found = scan_dirs(&[dir.clone(), dir.join("absent")], &mut HashMap::new());
    assert_eq!(found.iter().map(|x| (x.index, x.name.as_str(), x.map.as_str(), x.date.as_str())).collect::<Vec<_>>(), vec![(2, "Essai", "Val d'Essai", "2026-01-31"), (10, "Essai", "Val d'Essai", "2026-01-31")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dates_follow_the_language() {
    assert_eq!(show_date(Lang::Fr, "2026-01-31"), "31/01/2026");
    assert_eq!(show_date(Lang::Pl, "2026-01-31"), "31.01.2026");
    assert_eq!(show_date(Lang::En, "2026-01-31"), "2026-01-31");
    assert_eq!(show_date(Lang::Fr, "bientôt"), "bientôt");
}

/// Un joueur, sa sauvegarde et l'affichage : tout ce que l'application enchaîne, sans attendre les 3 secondes de calme.
struct Bench {
    follower: Follower,
    cfg: Settings,
    snap: Shared,
    hist: SharedView,
}

impl Bench {
    fn new(path: &Path) -> Self {
        let cfg = Settings { save_path: path.display().to_string(), ..Default::default() };
        Bench { follower: Follower::new(Duration::ZERO), cfg, snap: Arc::new(RwLock::new(Snapshot::default())), hist: SharedView::default() }
    }
    fn step(&mut self) -> bool {
        self.follower.step(&self.cfg, &self.snap, &self.hist)
    }
    fn view(&self) -> Arc<SaveView> {
        self.snap.read().unwrap().save.clone().unwrap()
    }
    fn money(&self) -> Option<f64> {
        self.snap.read().unwrap().data("farm").get("money").and_then(Value::as_f64)
    }
    fn curve(&self) -> Vec<(f64, f64)> {
        self.hist.read().unwrap().money.clone()
    }
}

#[test]
fn follows_a_save_and_keeps_the_last_good_state() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let game = dir.join("savegame1");
    write_dir(&game, &base(""));
    let mut b = Bench::new(&game);
    assert!(b.step());
    assert_eq!((b.view().status(), b.money(), b.view().farm), (Status::Ready, Some(5000.25), Some(1)), "une seule ferme : prise d'office");
    let epoch = b.snap.read().unwrap().epoch;
    assert!(!b.step(), "rien n'a changé");

    // le jeu réécrit : fichier coupé, l'ancien état reste et le problème est dit
    let next = format!("<farms>{}</farms>", farm(1, "Les Essarts", 9000.0, 0.0));
    std::fs::write(game.join(FARMS), &next[..60]).unwrap();
    assert!(b.step());
    assert_eq!((b.view().status(), b.money(), b.view().problem.clone()), (Status::Ready, Some(5000.25), Some(Problem::Unreadable(FARMS))));
    std::fs::write(game.join(FARMS), &next).unwrap();
    std::fs::write(game.join(ENVIRONMENT), environment(11.0 * 60.0)).unwrap();
    assert!(b.step());
    assert_eq!((b.money(), b.view().problem.clone()), (Some(9000.0), None));
    assert_eq!(b.snap.read().unwrap().epoch, epoch, "la même partie qui avance garde les sélections des écrans");
    assert_eq!(b.curve(), vec![(250.0, 5000.25), (251.0, 9000.0)]);

    // attend le calme avant de lire
    b.follower.quiet = Duration::from_secs(60);
    std::fs::write(game.join(FARMS), format!("<farms>{}</farms>", farm(1, "Les Essarts", 1.0, 0.0))).unwrap();
    b.step();
    assert_eq!(b.money(), Some(9000.0));

    // autre chemin : l'ancienne ferme disparaît tout de suite
    b.cfg.save_path = dir.join("absent").display().to_string();
    b.follower.quiet = Duration::ZERO;
    b.step();
    assert_eq!((b.view().status(), b.money(), b.curve().len()), (Status::Failed, None, 0));
    b.cfg.save_path = String::new();
    b.step();
    assert_eq!(b.view().status(), Status::NoPath);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn several_farms_wait_for_the_player() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("farms");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let mut list = base("");
    list[1].1 = format!("<farms><farm farmId=\"0\" name=\"spectateur\"/>{}{}</farms>", farm(1, "A", 100.0, 0.0), farm(2, "", 200.0, 0.0));
    write_dir(&dir.join("s"), &list);
    let mut b = Bench::new(&dir.join("s"));
    b.step();
    assert_eq!((b.view().status(), b.money()), (Status::ChooseFarm, None));
    let info = b.view().info.clone().unwrap();
    assert_eq!(info.farms, vec![(1, "A".to_string()), (2, String::new())]);
    b.cfg.save_farms.insert(info.id.clone(), 2);
    assert!(b.step());
    assert_eq!((b.view().status(), b.money(), b.view().farm_name(Lang::Fr)), (Status::Ready, Some(200.0), "Ferme 2".to_string()));
    assert_eq!(b.curve(), vec![(250.0, 200.0)]);
    // une ferme a sa propre courbe
    b.cfg.save_farms.insert(info.id, 1);
    b.step();
    assert_eq!((b.money(), b.curve()), (Some(100.0), vec![(250.0, 100.0)]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn history_survives_a_renamed_zip_and_an_older_save() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("history");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let zip = |name: &str, minutes: f64, money: f64| {
        let mut list = base("");
        list[1].1 = format!("<farms>{}</farms>", farm(1, "A", money, 0.0));
        list[2].1 = environment(minutes);
        write_zip(&dir.join(name), &list.into_iter().map(|(n, t)| (n.to_string(), t.into_bytes())).collect::<Vec<_>>());
        dir.join(name)
    };
    let mut b = Bench::new(&zip("samedi.zip", 600.0, 1.0));
    let mut open = |path: PathBuf| {
        b.cfg.save_path = path.display().to_string();
        b.step();
        (b.money(), b.curve())
    };
    open(dir.join("samedi.zip"));
    assert_eq!(open(zip("dimanche.zip", 725.0, 2.0)).1, vec![(250.0, 1.0), (252.0, 2.0)], "autre nom, même partie");
    assert_eq!(open(zip("plus tard.zip", 750.0, 3.0)).1, vec![(250.0, 1.0), (252.0, 3.0)]);
    assert_eq!(open(dir.join("samedi.zip")), (Some(1.0), vec![(250.0, 1.0)]), "la courbe s'arrête à la sauvegarde ouverte");
    assert_eq!(open(dir.join("dimanche.zip")).0, Some(2.0));
    assert_eq!(open(dir.join("plus tard.zip")).1, vec![(250.0, 1.0), (252.0, 3.0)], "rien n'a été perdu");
    // une base à part : son nom ne peut pas être celui d'une base du mod
    let bases: Vec<String> = std::fs::read_dir(history::base_dir()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".sqlite")).collect();
    assert_eq!(bases.len(), 1);
    assert!(bases[0].starts_with("sauvegarde-") && !history::save_key("sauvegarde-x", 1).contains('-'));
    let _ = std::fs::remove_dir_all(dir);
}

/// Le vrai fil de lecture passe du mod à une sauvegarde et retour, sans mélanger ni garder les données de l'autre.
#[test]
fn switching_the_source_changes_everything() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("switch");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let export = dir.join("export");
    write_dir(&dir.join("s"), &base(""));
    std::fs::create_dir_all(&export).unwrap();
    let from_mod = json!({"seq": 1, "role": "single", "session": "S", "gameTime": {"monotonicDay": 3, "hour": 8, "minute": 0}, "data": {"money": 42.0, "savegame": {"map": "M", "index": 1}}});
    std::fs::write(export.join("farm.json"), from_mod.to_string()).unwrap();
    let cfg = Settings { notify: false, save_path: dir.join("s").display().to_string(), ..Default::default() };
    let (settings, snap, hist) = (Arc::new(RwLock::new(cfg)), Shared::default(), SharedView::default());
    crate::data::spawn_loader(Arc::new(RwLock::new(export)), snap.clone(), hist.clone(), settings.clone(), eframe::egui::Context::default());
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(15), "{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let shows = |money: f64, saved: bool| {
        let g = snap.read().unwrap();
        f(g.data("farm"), "money") == money && g.save.is_some() == saved && hist.read().unwrap().money.last().map(|p| p.1) == Some(money)
    };
    wait("mod", &|| shows(42.0, false));
    settings.write().unwrap().source = crate::settings::Source::Save;
    wait("sauvegarde", &|| shows(5000.25, true));
    assert!(hist.read().unwrap().save_key.is_empty() && hist.read().unwrap().current.is_empty(), "ni base du mod, ni alertes");
    settings.write().unwrap().source = crate::settings::Source::Mod;
    wait("retour au mod", &|| shows(42.0, false));
    assert_eq!(hist.read().unwrap().save_key, "M_1");
    assert_eq!(hist.read().unwrap().money.len(), 1, "aucun point de la sauvegarde");
    let _ = std::fs::remove_dir_all(dir);
}

// --- comparaison avec l'export du mod -----------------------------------------------------------------------------------

/// Écart permis : l'export a été écrit quelques secondes après la sauvegarde, et le mod arrondit certaines valeurs.
fn tolerance(path: &str) -> f64 {
    let parts: Vec<&str> = path.split('.').collect();
    match parts[..] {
        [.., "timeMs" | "dayTime"] => 60_000.0,
        [.., "minute"] => 1.0,
        ["bank", "bank" | "years", ..] => 0.51,
        _ => 0.02,
    }
}

/// Chaque valeur de `ours` doit être dans `theirs`. Renvoie le nombre de valeurs comparées.
fn compare(path: &str, ours: &Value, theirs: &Value, wrong: &mut Vec<String>) -> usize {
    match (ours, theirs) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .map(|(k, v)| {
                let p = format!("{path}.{k}");
                match b.get(k) {
                    Some(other) => compare(&p, v, other, wrong),
                    None => {
                        wrong.push(format!("{p} : absent de l'export"));
                        0
                    }
                }
            })
            .sum(),
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                wrong.push(format!("{path} : {} éléments contre {}", a.len(), b.len()));
            }
            a.iter().zip(b).enumerate().map(|(i, (x, y))| compare(&format!("{path}.{i}"), x, y, wrong)).sum()
        }
        _ => {
            let same = match (ours.as_f64(), theirs.as_f64()) {
                (Some(x), Some(y)) => (x - y).abs() <= tolerance(path),
                _ => ours == theirs,
            };
            if !same {
                wrong.push(format!("{path} : {ours} contre {theirs}"));
            }
            1
        }
    }
}

/// Clés de l'export que la sauvegarde ne fournit pas (premier niveau et météo), pour le rapport.
fn not_provided(name: &str, ours: &Value, theirs: &Value) -> Vec<String> {
    let keys = |v: &Value| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    keys(theirs).into_iter().filter(|k| ours.get(k).is_none()).map(|k| format!("{name}.{k}")).collect()
}

/// Le contenu de `ALMANACH_SAVE_TEST/save`, mis en sections, pour les rendus.
pub fn real_snapshot() -> Option<Snapshot> {
    let path = PathBuf::from(std::env::var_os("ALMANACH_SAVE_TEST")?).join("save");
    Some(snapshot_of(&read_at(&path).unwrap()))
}

fn snapshot_of(files: &Files) -> Snapshot {
    let info = info(files).unwrap();
    let farm = info.farms[0].0;
    let built = build(files, farm).unwrap();
    let now = SystemTime::now() - Duration::from_secs(3 * 3600);
    let mut snap = Snapshot::default();
    for (name, data) in built.sections {
        snap.sections.insert(name.into(), Arc::new(Section { seq: 1, wall: String::new(), modified: now, game_time: built.game_time.clone(), data, mod_version: String::new(), role: String::new(), session: String::new() }));
    }
    let present = WANTED.into_iter().filter(|w| files.contains_key(w)).collect();
    snap.save = Some(Arc::new(SaveView { chosen: true, info: Some(info), farm: Some(farm), modified: Some(now), files: present, ..Default::default() }));
    snap
}

/// Une petite partie inventée. `bank` : Bank And Credit actif, avec ou sans son fichier.
pub fn invented_snapshot(bank: Option<bool>) -> Snapshot {
    let mut list = base(if bank.is_some() { BANK_MOD } else { "" });
    if bank == Some(true) {
        list.push((BANK, LOANS.into()));
    }
    snapshot_of(&files(&list))
}

#[test]
fn real_save_matches_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let from_dir = read_at(&root.join("save")).unwrap();
    // le même contenu dans un zip, dans un sous-dossier, avec tous les autres fichiers de la sauvegarde
    let dir = tmp("real");
    let entries: Vec<(String, Vec<u8>)> = std::fs::read_dir(root.join("save"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "xml"))
        .map(|e| (format!("savegame/{}", e.file_name().to_string_lossy()), std::fs::read(e.path()).unwrap()))
        .collect();
    write_zip(&dir.join("server.zip"), &entries);
    assert!(read_at(&dir.join("server.zip")).unwrap() == from_dir, "zip et dossier diffèrent");
    let _ = std::fs::remove_dir_all(dir);

    let farm = info(&from_dir).unwrap().farms[0].0;
    let built = build(&from_dir, farm).unwrap();
    let (mut wrong, mut total) = (Vec::new(), 0);
    for (name, ours) in &built.sections {
        let export: Value = serde_json::from_str(&std::fs::read_to_string(root.join("mod").join(format!("{name}.json"))).unwrap()).unwrap();
        let n = compare(name, ours, &export["data"], &mut wrong);
        println!("{name} : {n} valeurs comparées ; pas fourni : {:?}", not_provided(name, ours, &export["data"]));
        total += n;
        if *name == "farm" {
            println!("météo, pas fourni : {:?}", not_provided("weather", &ours["weather"], &export["data"]["weather"]));
            println!("heure de jeu : {} valeurs", compare("gameTime", &built.game_time, &export["gameTime"], &mut wrong));
            assert_eq!((ours["weather"]["hourly"].as_array().unwrap().len(), ours["weather"]["daily"].as_array().unwrap().len()), (24, 7));
        }
    }
    assert!(wrong.is_empty(), "{} écarts :\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(built.sections.len(), 4, "rules, bank, farm, finances");
    assert!(total > 300, "{total} valeurs seulement");
}
