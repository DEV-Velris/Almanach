//! Tests de la lecture d'une sauvegarde : petits XML inventés, plus une comparaison avec un export du mod si `ALMANACH_SAVE_TEST`
//! désigne un dossier contenant `save/` (la sauvegarde) et `mod/` (l'export de la même partie au même instant).
use super::*;
use crate::data::{arr, f, s, Snapshot};
use std::io::Write;
use std::sync::RwLock;

/// Longueur d'un identifiant refusé.
pub const LONG_ID: usize = MAX_ID + 1;

pub fn career(name: &str, mods: &str) -> String {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><careerSavegame revision=\"2\" valid=\"true\"><settings><savegameName>{name}</savegameName><creationDate>2026-01-02</creationDate>\
         <mapId>MapTest</mapId><mapTitle>Val d'Essai</mapTitle><saveDate>2026-01-31</saveDate><initialMoney>1000</initialMoney><timeScale>5.000000</timeScale><economicDifficulty>NORMAL</economicDifficulty></settings>{mods}</careerSavegame>"
    )
}

/// Deux mois terminés et le mois en cours.
fn farm(id: i64, name: &str, money: f64, loan: f64) -> String {
    format!(
        "<farm farmId=\"{id}\" name=\"{name}\" loan=\"{loan}\" money=\"{money}\"><finances><stats day=\"0\"><soldMilk>300.5</soldMilk><wagePayment>-100</wagePayment><newVehiclesCost>-1000</newVehiclesCost></stats>\
         <stats day=\"2\"><propertyMaintenance>-60</propertyMaintenance><soldMilk>20</soldMilk></stats><stats day=\"1\"><propertyMaintenance>-50</propertyMaintenance><soldMilk>10</soldMilk></stats></finances><statistics><playTime>7265.5</playTime></statistics></farm>"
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

/// Les fichiers d'une sauvegarde inventée, pour un faux serveur.
pub fn on_a_server(name: &str, money: f64) -> Vec<(&'static str, Vec<u8>)> {
    let mut list = base("");
    list[0].1 = career(name, "");
    list[1].1 = format!("<farms>{}</farms>", farm(1, "Les Essarts", money, 0.0));
    list.into_iter().map(|(n, t)| (n, t.into_bytes())).collect()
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

pub fn write_zip(path: &Path, entries: &[(String, Vec<u8>)]) {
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
    assert_eq!(fin["stats"]["statistics"], json!({"playTime": {"total": 7265.5}}));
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

/// Ce qui rend l'analyse très coûteuse est vu avant elle. Tout reste petit ici : quelques Ko, jamais les Go d'un vrai piège.
#[test]
fn costly_xml_is_refused_before_it_is_parsed() {
    let nested = |n: usize, attribute: &dyn Fn(usize) -> String| format!("{}{}", (0..n).map(|i| format!("<a {}>", attribute(i))).collect::<String>(), "</a>".repeat(n));
    let declare = |i: usize| format!("xmlns:b{i}=\"\"");
    assert!(document(&nested(MAX_NAMESPACES + 1, &declare)).is_none(), "déclarations imbriquées");
    assert!(document(&nested(MAX_NESTING, &|_| String::new())).is_some());
    assert!(document(&nested(MAX_NESTING + 1, &|_| String::new())).is_none(), "trop profond");
    let tag = |n: usize| format!("<a b=\"{}\"/>", "x".repeat(n));
    assert!(document(&tag(MAX_TAG - 100)).is_some() && document(&tag(MAX_TAG)).is_none(), "balise démesurée");
    // les longs textes ne coûtent rien ; « < » et « > » dans un commentaire, un texte brut ou un attribut ne comptent pas
    let odd = format!("<?xml version=\"1.0\"?><a t=\"x > y\" u='\"'><!-- <b 'c {long}--><![CDATA[<z \"{long}]]><b/>{long}</a>", long = "é ".repeat(MAX_TAG));
    let doc = document(&odd).unwrap();
    assert_eq!((doc.root_element().attribute("t"), child(doc.root_element(), "b").is_some()), (Some("x > y"), true));
    let s = shape(&odd).unwrap();
    assert_eq!((s.nesting, s.namespaces), (1, 0));
    assert!(s.tag < 30, "{s:?}");
    for broken in ["<a><!-- ", "<a b=\"", "<a", "<![CDATA["] {
        assert!(document(broken).is_none(), "{broken}");
    }
}

/// Les vrais XML (sauvegarde, jeu et mods) : rien de lisible avec l'ancienne limite n'est refusé, et les limites sont loin.
#[test]
fn real_files_stay_far_below_the_limits() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
        for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            let name = path.display().to_string();
            if path.is_dir() {
                walk(&path, out);
            } else if name.ends_with(".xml") {
                out.push((name, read_bounded(std::fs::File::open(&path).unwrap(), "").unwrap()));
            } else if name.ends_with(".zip") {
                let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
                for i in 0..zip.len() {
                    let entry = zip.by_index(i).unwrap();
                    let inside = format!("{name}/{}", entry.name().unwrap());
                    if inside.ends_with(".xml") {
                        out.push((inside, read_bounded(entry, "").unwrap()));
                    }
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(&root, &mut files);
    let (mut most, mut attributes, mut refused) = (Shape::default(), 0, Vec::new());
    for (name, text) in &files {
        let before = text.split('<').all(|part| part.len() <= 64 * 1024) && Document::parse_with_options(text, ParsingOptions { nodes_limit: MAX_NODES, ..Default::default() }).is_ok();
        let now = document(text);
        if before && now.is_none() {
            refused.push(name);
        }
        let Some(doc) = now else { continue };
        attributes = doc.descendants().map(|n| n.attributes().len()).max().unwrap_or(0).max(attributes);
        let s = shape(text).unwrap();
        most = Shape { tag: most.tag.max(s.tag), nesting: most.nesting.max(s.nesting), namespaces: most.namespaces.max(s.namespaces) };
    }
    println!("{} XML, au plus : {most:?}, {attributes} attributs", files.len());
    assert!(refused.is_empty(), "{refused:?}");
    assert!(most.tag * 2 < MAX_TAG && most.nesting * 4 < MAX_NESTING && most.namespaces * 4 < MAX_NAMESPACES, "{most:?}");
}

#[test]
fn long_lists_are_cut_and_say_so() {
    let mut list = base(BANK_MOD);
    let farms = |n: i64| format!("<farms>{}{}</farms>", (1..=n).map(|id| farm(id, "F", 1.0, 0.0)).collect::<String>(), farm(1, "Doublon", 2.0, 0.0));
    let look = |list: &[(&'static str, String)]| info(&files(list)).unwrap();
    list[1].1 = farms(MAX_FARMS as i64);
    assert_eq!((look(&list).farms.len(), look(&list).more_farms, look(&list).farms[0].1.as_str()), (MAX_FARMS, false, "F"), "le doublon ne compte pas");
    list[1].1 = farms(MAX_FARMS as i64 + 1);
    assert_eq!((look(&list).farms.len(), look(&list).more_farms), (MAX_FARMS, true));

    let loan = |id: usize, paid: bool| format!("<loan id=\"{id}\" farmId=\"1\" type=\"1\" amount=\"9\" restAmount=\"2\" interestRate=\"4\" riskLevel=\"1\" duration=\"12\" restDuration=\"6\" paidOff=\"{paid}\" monthlyPayment=\"1\"/>");
    let year = |y: usize| format!("<entry farmId=\"1\" year=\"{y}\" interestPaid=\"5\" principalPaid=\"5\" loansOpened=\"1\" loansClosed=\"0\"/>");
    let bank = |active: usize, repaid: usize, years: usize| {
        let mut list = base(BANK_MOD);
        let loans: String = (0..repaid).map(|i| loan(i, true)).chain((0..active).map(|i| loan(5000 + i, false))).collect();
        list.push((BANK, format!("<bankcredit>{loans}<annualReport>{}</annualReport></bankcredit>", (1..=years).map(year).collect::<String>())));
        let built = build(&files(&list), 1).unwrap();
        (section(&built, "bank").unwrap().clone(), built.cut)
    };
    let (full, cut) = bank(MAX_LOANS, MAX_REPAID, MAX_YEARS);
    assert_eq!((arr(&full, "loans").len(), arr(&full, "years").len(), cut), (MAX_LOANS + MAX_REPAID, MAX_YEARS, Cuts::new()), "à la limite : tout est là");
    let (long, cut) = bank(MAX_LOANS + 5, MAX_REPAID + 5, MAX_YEARS + 5);
    assert_eq!((arr(&long, "loans").len(), arr(&long, "years").len(), cut), (MAX_LOANS + MAX_REPAID, MAX_YEARS, Cuts::from([Cut::Loans, Cut::Years])));
    assert_eq!((f(&long, "outstanding"), f(&arr(&long, "years")[0], "year")), (2.0 * (MAX_LOANS + 5) as f64, 6.0), "la dette compte tout ; les dernières années restent");
    // le texte existe dans chaque langue
    for lang in Lang::ALL {
        for text in Cut::ALL.map(|c| c.text(lang)).into_iter().chain([cut_farms_text(lang)]) {
            assert!(text.len() > 20 && !text.contains('{'), "{text}");
        }
    }
}

/// Des noms qui ne diffèrent que par la casse : un seul est lu, celui du jeu s'il y est.
#[test]
fn a_zip_gives_one_file_per_name() {
    let dir = tmp("case");
    let good: Vec<_> = base("").into_iter().map(|(n, t)| (n.to_string(), t.into_bytes())).collect();
    let bad = || (FARMS.to_uppercase(), vec![b' '; 100]);
    let (mut before, mut after) = (vec![bad()], good.clone());
    before.extend(good.clone());
    after.push(bad());
    for (name, entries) in [("before.zip", before), ("after.zip", after)] {
        write_zip(&dir.join(name), &entries);
        assert_eq!(read_at(&dir.join(name)).as_ref(), Ok(&files(&base(""))), "{name}");
    }
    let upper: Vec<_> = good.into_iter().map(|(n, t)| (n.to_uppercase(), t)).collect();
    write_zip(&dir.join("upper.zip"), &upper);
    assert_eq!(read_at(&dir.join("upper.zip")).as_ref(), Ok(&files(&base(""))), "aucun au nom exact : lu quand même");
    let _ = std::fs::remove_dir_all(dir);
}

/// Une sauvegarde refusée est relue de moins en moins souvent, et tout de suite dès qu'elle change.
#[test]
fn a_refused_save_is_read_again_less_and_less() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("retry");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let mut list = base("");
    list[1].1 = "<farms>".into();
    write_dir(&dir.join("s"), &list);
    let mut b = Bench::new(&dir.join("s"));
    b.step();
    assert_eq!((b.view().status(), b.follower.failures), (Status::Failed, 0));
    // (temps écoulé depuis le dernier essai, relectures ratées ensuite)
    for (waited, failures) in [(4, 0), (5, 1), (9, 1), (10, 2), (19, 2), (20, 3)] {
        b.follower.tried = Some(Instant::now() - Duration::from_secs(waited));
        b.step();
        assert_eq!(b.follower.failures, failures, "après {waited} s");
    }
    assert_eq!((retry_after(6), retry_after(u32::MAX)), (Duration::from_secs(320), Duration::from_secs(320)));
    std::fs::write(dir.join("s").join(FARMS), &base("")[1].1).unwrap();
    b.step();
    assert_eq!((b.view().status(), b.money(), b.follower.failures), (Status::Ready, Some(5000.25), 0));
    let _ = std::fs::remove_dir_all(dir);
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
        Bench { follower: Follower::new(Duration::ZERO, Default::default()), cfg, snap: Arc::new(RwLock::new(Snapshot::default())), hist: SharedView::default() }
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
    crate::data::spawn_loader(Arc::new(RwLock::new(export)), snap.clone(), hist.clone(), settings.clone(), Default::default(), eframe::egui::Context::default());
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
    // la base ouverte est celle de la sauvegarde, pas celle du mod
    wait("base de la sauvegarde", &|| hist.read().unwrap().save_key.starts_with("sauvegarde-"));
    settings.write().unwrap().source = crate::settings::Source::Mod;
    wait("retour au mod", &|| shows(42.0, false));
    assert_eq!(hist.read().unwrap().save_key, "M_1");
    assert_eq!(hist.read().unwrap().money.len(), 1, "aucun point de la sauvegarde");
    let _ = std::fs::remove_dir_all(dir);
}

/// Alertes d'une sauvegarde : journal, sourdines, bâtiments mis de côté et lectures dans la base de la partie ; rien sur ce qui ne se lit
/// plus ; une sauvegarde plus ancienne ou plus récente ne fait rien perdre.
#[test]
fn alerts_follow_the_save_and_stay_in_its_own_database() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow_alerts");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let (docs, game) = crate::herd::tests::world("follow_alerts_world");
    let mut list = base("");
    list[0].1 = list[0].1.replace("MapTest", crate::herd::tests::MAP);
    list.push((PLACEABLES, format!("<placeables>{}</placeables>", crate::herd::tests::invented_placeables())));
    let save = dir.join("s");
    write_dir(&save, &list);
    let mut b = Bench::new(&save);
    // tout est sous le seuil : chaque niveau connu donne une alerte
    (b.cfg.rules.food_min, b.cfg.rules.straw_min) = (90.0, 90.0);
    let keys = |b: &Bench| b.hist.read().unwrap().current.iter().map(|a| a.key()).collect::<BTreeSet<_>>();
    let rows = |b: &Bench| b.hist.read().unwrap().journal.iter().map(|r| (format!("{}:{}", r.kind, r.obj_id), r.day, r.read)).collect::<Vec<_>>();
    b.step();
    assert!(keys(&b).is_empty(), "sans le jeu, aucune contenance n'est connue : {:?}", keys(&b));
    // le jeu et les mods de ce monde inventé, puis la sauvegarde réécrite (chaque fois avec une autre taille : la date seule peut ne pas bouger)
    b.cfg.game_dir = game.display().to_string();
    b.follower.catalog.refresh(b.cfg.lang, &b.cfg.game_dir, || vec![docs.clone()]);
    std::fs::write(save.join(ENVIRONMENT), environment(600.5)).unwrap();
    b.step();
    assert!(keys(&b).contains("food:etable") && keys(&b).iter().all(|k| !k.ends_with(":dlc") && !k.ends_with(":absent")), "{:?}", keys(&b));
    assert!(rows(&b).len() == keys(&b).len() && rows(&b).iter().all(|(_, day, read)| (*day, *read) == (10, false)));
    assert!(!b.step(), "rien de neuf : rien n'est recalculé");

    // ce que fait l'interface, par sa propre connexion
    let key = b.hist.read().unwrap().save_key.clone();
    assert!(key.starts_with("sauvegarde-"));
    let db = History::open(&key).unwrap();
    let ask = |b: &mut Bench| {
        history::edit(&b.hist, |h| h.dirty = true);
        assert!(b.step() && !b.hist.read().unwrap().dirty);
    };
    db.mark_all_read().unwrap();
    db.snooze("food:etable", "food", "Étable", 5.0, 12).unwrap();
    ask(&mut b);
    assert!(!keys(&b).contains("food:etable") && b.hist.read().unwrap().snoozed.len() == 1 && b.hist.read().unwrap().unread == 0);

    // une sauvegarde bien plus récente : la sourdine est finie ; retour à la première : elle court toujours
    let at_day = |day: i64| environment(600.0).replace("<currentMonotonicDay>10<", &format!("<currentMonotonicDay>{day}<"));
    std::fs::write(save.join(ENVIRONMENT), at_day(20)).unwrap();
    b.step();
    assert!(rows(&b).contains(&("food:etable".to_string(), 20, false)));
    std::fs::write(save.join(ENVIRONMENT), at_day(9)).unwrap();
    b.step();
    assert!(!keys(&b).contains("food:etable") && rows(&b).iter().all(|r| r.1 == 9), "aucune alerte ne date d'après la sauvegarde : {:?}", rows(&b));
    db.unsnooze("food:etable").unwrap();
    db.set_ignored("husb:bergerie", true).unwrap();
    ask(&mut b);
    assert!(keys(&b).contains("food:etable") && keys(&b).iter().all(|k| !k.ends_with(":bergerie")), "{:?}", keys(&b));

    // une règle coupée agit tout de suite ; un fichier illisible retire ce qui venait de lui
    b.cfg.rules.food = false;
    assert!(b.step() && keys(&b).iter().all(|k| !k.starts_with("food:")));
    b.cfg.rules.food = true;
    b.step();
    std::fs::write(save.join(PLACEABLES), "<placeables><").unwrap();
    b.step();
    assert!(keys(&b).is_empty() && rows(&b).is_empty() && b.money() == Some(5000.25));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Notifications Windows : seulement pour une alerte nouvelle dans une sauvegarde plus avancée de la même partie et de la même ferme.
#[test]
fn only_new_alerts_of_a_newer_save_notify() {
    thread_local!(static SENT: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) });
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("notify");
    std::env::set_var("APPDATA", dir.join("appdata"));
    // des contrats qui finissent dans 5 h (`soon`) ou 2 h (`urgent`), quelle que soit l'heure de la sauvegarde
    let write = |path: &str, game: &str, minutes: i64, farm_id: i64, soon: &[&str], urgent: &[&str]| {
        let one = |id: &&str, left: i64| format!("<plowMission uniqueId=\"{id}\" status=\"RUNNING\" farmId=\"{farm_id}\"><endDate endDay=\"10\" endDayTime=\"{}\"/><field id=\"3\"/></plowMission>", (minutes + left) * 60_000);
        let mut list = base("");
        list[0].1 = career(game, "");
        list[1].1 = format!("<farms>{}{}</farms>", farm(1, "A", 1.0, 0.0), farm(2, "B", 2.0, 0.0));
        list[2].1 = environment(minutes as f64);
        list.push((MISSIONS, format!("<missions>{}{}</missions>", soon.iter().map(|i| one(i, 300)).collect::<String>(), urgent.iter().map(|i| one(i, 120)).collect::<String>())));
        write_dir(&dir.join(path), &list);
    };
    let bench = |path: &str| {
        let mut b = Bench::new(&dir.join(path));
        b.follower.toast = |title, body| SENT.with(|s| s.borrow_mut().push((title.into(), body.into())));
        b.cfg.lang = Lang::Fr;
        for game in ["Essai", "Autre"] {
            let text = career(game, "");
            b.cfg.save_farms.insert(info(&files(&[(CAREER, text), (FARMS, format!("<farms>{}</farms>", farm(1, "A", 1.0, 0.0)))])).unwrap().id, 1);
        }
        b
    };
    let read = |b: &mut Bench| {
        // la date d'un fichier réécrit aussitôt peut ne pas bouger : la relecture est forcée
        b.follower.read = None;
        b.step();
        SENT.with(|s| s.take())
    };
    let keys = |b: &Bench| b.hist.read().unwrap().current.len();

    write("s", "Essai", 600, 1, &["a"], &[]);
    let mut b = bench("s");
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "première lecture");
    write("s", "Essai", 610, 1, &["a", "b"], &[]);
    let sent = read(&mut b);
    assert!(sent.len() == 1 && sent[0].0 == "Labourage : expire dans 5 h" && sent[0].1.contains("31/01/2026"), "{sent:?}");
    write("s", "Essai", 620, 1, &["a", "b"], &[]);
    assert!(read(&mut b).is_empty(), "déjà connues");
    write("s", "Essai", 630, 1, &["a", "b", "c", "d"], &[]);
    let sent = read(&mut b);
    assert!(sent.len() == 1 && sent[0].0.starts_with("2 nouvelles alertes"), "un seul message : {sent:?}");
    write("s", "Essai", 630, 1, &["a", "e"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 2, "même heure de jeu");
    write("s", "Essai", 605, 1, &["a", "f"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 2, "plus ancienne");

    // réglages : graves seulement, sourdine, notifications coupées, règle changée en même temps
    b.cfg.notify_critical_only = true;
    write("s", "Essai", 640, 1, &["a", "g"], &["h"]);
    assert_eq!(read(&mut b).iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["Labourage : expire dans 2 h"]);
    b.cfg.notify_critical_only = false;
    History::open(&b.hist.read().unwrap().save_key).unwrap().snooze("contract:i", "contract", "x", 5.0, 12).unwrap();
    write("s", "Essai", 650, 1, &["a", "i"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "sourdine");
    b.cfg.notify = false;
    write("s", "Essai", 660, 1, &["a", "j"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 2, "coupées");
    b.cfg.notify = true;
    b.cfg.rules.contract_hours = 1.0;
    assert!(read(&mut b).is_empty() && keys(&b) == 0);
    b.cfg.rules.contract_hours = 12.0;
    write("s", "Essai", 670, 1, &["a"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "la règle vient de changer");

    // un fichier illisible, puis lisible : ses alertes reviennent, elles ne sont pas nouvelles
    std::fs::write(dir.join("s").join(MISSIONS), "<missions><").unwrap();
    std::fs::write(dir.join("s").join(ENVIRONMENT), environment(680.0)).unwrap();
    assert!(read(&mut b).is_empty() && keys(&b) == 0);
    write("s", "Essai", 690, 1, &["a"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "de nouveau lisible");

    // un autre fichier : la suite de la même partie notifie, une autre partie non, ni le retour à la première
    write("suite", "Essai", 700, 1, &["a", "k"], &[]);
    b.cfg.save_path = dir.join("suite").display().to_string();
    assert_eq!(read(&mut b).len(), 1, "sauvegarde suivante sous un autre nom");
    write("autre", "Autre", 720, 1, &["l"], &[]);
    b.cfg.save_path = dir.join("autre").display().to_string();
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "autre partie");
    write("suite", "Essai", 730, 1, &["m"], &[]);
    b.cfg.save_path = dir.join("suite").display().to_string();
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "retour à la première partie");

    // autre ferme, avec une sauvegarde plus récente
    let id = b.view().info.clone().unwrap().id;
    b.cfg.save_farms.insert(id.clone(), 2);
    write("suite", "Essai", 740, 2, &["n"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "autre ferme");
    write("suite", "Essai", 750, 2, &["n", "o"], &[]);
    assert_eq!(read(&mut b).len(), 1, "puis elle est suivie");

    // autre source, puis retour : une première lecture à chaque fois
    b.cfg.source = Source::Server;
    read(&mut b);
    b.cfg.source = Source::Save;
    write("suite", "Essai", 760, 2, &["p"], &[]);
    assert!(read(&mut b).is_empty() && keys(&b) == 1, "changement de source");
    // l'application rouverte : des alertes apparues entre-temps ne notifient pas
    write("suite", "Essai", 770, 2, &["q"], &[]);
    let mut again = bench("suite");
    again.cfg.save_farms.insert(id, 2);
    assert!(read(&mut again).is_empty() && keys(&again) == 1, "ouverture de l'application");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_notification_gives_the_date_of_the_save() {
    let message = saved_message(&[("A".into(), "3 / 4".into())], Lang::Fr, "2026-01-31").unwrap();
    assert_eq!(message, ("A".to_string(), "3 / 4 · Sauvegarde du 31/01/2026".to_string()));
    assert!(saved_message(&[], Lang::Fr, "").is_none());
}

/// Une valeur absente ou un état incertain ne donne jamais d'alerte ; en mode mod, rien ne change.
#[test]
fn unknown_values_raise_no_alert() {
    let look = |saved: bool, sections: &[(&str, Value)], cut: Cuts| {
        let mut snap = Snapshot::default();
        for (name, data) in sections {
            let text = json!({"gameTime": {"daysPerPeriod": 1, "dayInPeriod": 1, "hour": 8, "minute": 0}, "data": data}).to_string();
            snap.sections.insert((*name).into(), Arc::new(crate::data::parse_section(&text, SystemTime::now()).unwrap()));
        }
        snap.save = saved.then(|| Arc::new(SaveView { cut, ..Default::default() }));
        // coupée au départ
        let rules = crate::settings::Rules { fuel: true, ..Default::default() };
        crate::alerts::compute(&snap, &rules, &[], &Default::default())
    };
    let keys = |sections: &[(&str, Value)]| look(true, sections, Cuts::new()).iter().map(|a| a.key()).collect::<Vec<_>>();
    assert!(keys(&[("husbandries", json!([{"id": "a", "animals": 5, "foodTotal": 0, "straw": {"level": 0}, "water": {"level": 0}}]))]).is_empty(), "contenances inconnues");
    assert!(keys(&[("contracts", json!([{"id": "a", "mine": true, "finished": false}, {"id": "b", "mine": true, "finished": false, "unsure": true, "minutesLeft": 60}]))]).is_empty());
    let site = |status: &str, stock: Value| ("productions", json!([{"id": "u", "chains": [{"id": "c", "enabled": true, "status": status, "inputs": [], "outputs": []}], "inputs": [stock], "outputs": []}]));
    assert!(keys(&[site("unsure", json!({"fillType": "WHEAT", "level": 0, "needed": true}))]).is_empty(), "état et contenance inconnus");
    assert!(keys(&[("storage", json!({"silos": [{"id": "s", "kind": "silo", "contents": [{"fillType": "WHEAT", "level": 9e6}]}, {"id": "t", "kind": "manureHeap", "unknown": true, "capacity": 100, "contents": []}]}))]).is_empty());
    // moteur à l'arrêt : le niveau compte d'après une sauvegarde, pas en mode mod
    let machine = ("vehicles", json!([{"id": "v", "name": "Tracteur", "fuels": [{"type": "DIESEL", "level": 1, "capacity": 100}]}, {"id": "w", "fuels": [{"type": "DIESEL", "level": 1}]}]));
    assert_eq!((keys(&[machine.clone()]), look(false, &[machine], Cuts::new()).len()), (vec!["fuel:v".to_string()], 0));
    // prêts : pas de prélèvement calculé sur une liste coupée
    let loans = [("rules", json!({"bank": {"present": true}})), ("farm", json!({"money": 1})), ("bank", json!({"loans": [{"id": 1, "type": 1, "amount": 9000, "restAmount": 4000, "interestRate": 4, "restDuration": 6, "monthlyPayment": 700, "paidOff": false}]}))];
    assert_eq!((keys(&loans), look(true, &loans, Cuts::from([Cut::Loans])).len()), (vec!["loan:due".to_string()], 0));
}

/// Les alertes de la vraie sauvegarde contre celles de l'export du mod, mêmes règles : seules changent celles que la sauvegarde ne peut
/// pas donner, et le carburant des machines à l'arrêt.
#[test]
fn real_alerts_match_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let export: Shared = Default::default();
    crate::data::poll_once(&root.join("mod"), &export);
    let ours = real_snapshot(Lang::Fr, true, true).unwrap();
    // le travail des champs (À faire) : le même, sauf désherber
    let tasks = |snap: &Snapshot| crate::pages::todo::compute(snap, &[], &Settings::default()).iter().map(|t| format!("{:?} {}", t.kind, t.field)).collect::<BTreeSet<_>>();
    let (a, b) = (tasks(&ours), tasks(&export.read().unwrap()));
    println!("à faire : {} travaux, {} en mode mod ; en moins {:?}, en plus {:?}", a.len(), b.len(), b.difference(&a).collect::<Vec<_>>(), a.difference(&b).collect::<Vec<_>>());
    assert!(!b.is_empty() && a.symmetric_difference(&b).all(|t| t.starts_with("Weeds")) && a.symmetric_difference(&b).count() <= 1);
    let look = |snap: &Snapshot| crate::alerts::compute(snap, &Default::default(), &[], &Default::default()).into_iter().map(|a| (a.key(), a)).collect::<BTreeMap<_, _>>();
    let (ours, theirs) = (look(&ours), look(&export.read().unwrap()));
    let count = |of: &BTreeMap<String, crate::alerts::Alert>| of.values().fold(BTreeMap::<String, usize>::new(), |mut n, a| {
        *n.entry(a.kind.clone()).or_default() += 1;
        n
    });
    println!("sauvegarde {:?}\nmod {:?}", count(&ours), count(&theirs));
    let missing: Vec<_> = theirs.iter().filter(|(k, _)| !ours.contains_key(*k)).map(|(_, a)| a).collect();
    let extra: Vec<_> = ours.iter().filter(|(k, a)| a.kind != "fuel" && !theirs.contains_key(*k)).map(|(_, a)| a).collect();
    let changed: Vec<_> = ours.iter().filter_map(|(k, a)| Some((a, theirs.get(k)?))).filter(|(a, b)| a.severity != b.severity || (a.value - b.value).abs() > 0.5).collect();
    println!("absentes {missing:#?}\nen plus {extra:#?}\ndifférentes {changed:#?}");
    // les herbes sont approchées : un champ juste au seuil
    assert!(missing.iter().all(|a| a.kind == "weeds") && missing.len() <= 1 && extra.is_empty() && changed.is_empty());
}

// --- comparaison avec l'export du mod -----------------------------------------------------------------------------------

/// Écart permis : l'export a été écrit quelques secondes après la sauvegarde, et le mod arrondit certaines valeurs.
fn tolerance(path: &str) -> f64 {
    let parts: Vec<&str> = path.split('.').collect();
    match parts[..] {
        [.., "timeMs" | "dayTime"] => 60_000.0,
        [.., "minute"] | [.., "playTime", "total"] => 1.0,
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

/// Le contenu de `ALMANACH_SAVE_TEST/save`, mis en sections, pour les rendus, avec ou sans le jeu et les mods.
pub fn real_snapshot(lang: Lang, game: bool, mods: bool) -> Option<Snapshot> {
    let root = PathBuf::from(std::env::var_os("ALMANACH_SAVE_TEST")?);
    let layers = real_layers(&root);
    Some(snapshot_with(&read_at(&root.join("save")).unwrap(), &layers, &mut real_catalog(&root, lang, game, mods)))
}

fn real_layers(root: &Path) -> Layers {
    read_layers(&observe(&root.join("save")).unwrap())
}

fn real_catalog(root: &Path, lang: Lang, game: bool, mods: bool) -> Catalog {
    let mut catalog = Catalog::default();
    let game = if game { root.join("game").display().to_string() } else { String::new() };
    catalog.refresh(lang, &game, || if mods { vec![real_docs(root)] } else { Vec::new() });
    catalog
}

/// Les mods de `ALMANACH_SAVE_TEST`, dont la carte est en deux zips (`mods/` et `map/`) : réunis ici, comme sur le PC du joueur. Le
/// dossier temporaire est gardé d'un test à l'autre.
fn real_docs(root: &Path) -> PathBuf {
    static DOCS: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DOCS.get_or_init(|| {
        let docs = std::env::temp_dir().join("almanach_essai_carte");
        let mods = docs.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        for file in std::fs::read_dir(root.join("mods")).unwrap().flatten() {
            let copy = mods.join(file.file_name());
            if file.file_name() != "FS25_The_Mechet.zip" && !copy.exists() {
                let _ = std::fs::copy(file.path(), copy);
            }
        }
        let (mut entries, mut seen) = (Vec::new(), HashSet::new());
        for part in ["map/FS25_The_Mechet_carte.zip", "mods/FS25_The_Mechet.zip"] {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(root.join(part)).unwrap()).unwrap();
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).unwrap();
                let name = entry.name().unwrap().to_string();
                if !name.ends_with('/') && seen.insert(name.clone()) {
                    let mut bytes = Vec::new();
                    entry.read_to_end(&mut bytes).unwrap();
                    entries.push((name, bytes));
                }
            }
        }
        // un autre test lancé au même moment ne doit pas voir un zip à moitié écrit
        let half = docs.join(format!("{}.tmp", std::process::id()));
        write_zip(&half, &entries);
        std::fs::rename(half, mods.join("FS25_The_Mechet.zip")).unwrap();
        docs
    })
    .clone()
}

fn snapshot_of(files: &Files, catalog: &mut Catalog) -> Snapshot {
    snapshot_with(files, &Layers::new(), catalog)
}

fn snapshot_with(files: &Files, layers: &Layers, catalog: &mut Catalog) -> Snapshot {
    let info = info(files).unwrap();
    let farm = info.farms[0].0;
    let mut built = build(files, farm).unwrap();
    let mut cut = std::mem::take(&mut built.cut);
    let (sections, [no_vehicles, no_animals, no_items, no_market, no_economy, no_contracts]) = sheet_sections(files, farm, catalog, &mut cut);
    let game = catalog.game().map(Path::to_path_buf);
    built.sections.extend(sections);
    let ground = add_ground(&mut built.sections, (files, layers), farm, false, catalog, &mut cut);
    let now = SystemTime::now() - Duration::from_secs(3 * 3600);
    let mut snap = Snapshot::default();
    for (name, data) in built.sections {
        snap.sections.insert(name.into(), Arc::new(Section { seq: 1, wall: String::new(), modified: now, game_time: built.game_time.clone(), data, mod_version: String::new(), role: String::new(), session: String::new() }));
    }
    crate::data::merge_plantations(&mut snap);
    let present = WANTED.into_iter().filter(|w| files.contains_key(w)).collect();
    snap.save = Some(Arc::new(SaveView { chosen: true, info: Some(info), farm: Some(farm), modified: Some(now), files: present, no_vehicles, no_animals, no_items, no_market, no_economy, no_contracts, ground, cut, game, ..Default::default() }));
    snap
}

/// Une petite partie inventée. `bank` : Bank And Credit actif, avec ou sans son fichier.
pub fn invented_snapshot(bank: Option<bool>) -> Snapshot {
    let mut list = base(if bank.is_some() { BANK_MOD } else { "" });
    if bank == Some(true) {
        list.push((BANK, LOANS.into()));
    }
    snapshot_of(&files(&list), &mut Catalog::default())
}

/// La même partie avec une petite flotte inventée. `game` : le jeu et les mods sont là. `ads` : version d'Advanced Damage System.
pub fn invented_fleet(tag: &str, lang: Lang, game: bool, ads: &str) -> Snapshot {
    let (docs, game_dir) = crate::catalog::tests::world(tag);
    let mods: String = crate::fleet::tests::invented_mods(ads).iter().map(|(name, title, version)| format!("<mod modName=\"{name}\" title=\"{title}\" version=\"{version}\"/>")).collect();
    let mut list = base(&mods);
    list.push((VEHICLES, format!("<vehicles>{}</vehicles>", crate::fleet::tests::invented_vehicles())));
    let mut catalog = Catalog::default();
    let typed = if game { game_dir.display().to_string() } else { String::new() };
    catalog.refresh(lang, &typed, || if game { vec![docs.clone()] } else { Vec::new() });
    let snap = snapshot_of(&files(&list), &mut catalog);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    snap
}

/// La même partie avec de petits élevages inventés. `map_id` : la carte, donc l'origine des règles. `game` : le jeu et les mods sont là.
pub fn invented_herds(tag: &str, lang: Lang, game: bool, map_id: &str) -> Snapshot {
    let (docs, game_dir) = crate::herd::tests::world(tag);
    let mut list = base("<mod modName=\"pdlc_grosPack\" title=\"Gros Pack\" version=\"1\"/>");
    list[0].1 = list[0].1.replace("MapTest", map_id);
    list.push((PLACEABLES, format!("<placeables>{}</placeables>", crate::herd::tests::invented_placeables())));
    let mut catalog = Catalog::default();
    let typed = if game { game_dir.display().to_string() } else { String::new() };
    catalog.refresh(lang, &typed, || if game { vec![docs.clone()] } else { Vec::new() });
    let snap = snapshot_of(&files(&list), &mut catalog);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    snap
}

/// La même partie avec des usines, des silos, des palettes et des balles inventés. `game` : le jeu et les mods sont là.
pub fn invented_works(tag: &str, lang: Lang, game: bool) -> Snapshot {
    let (docs, game_dir) = crate::works::tests::world(tag);
    let mut list = base("<mod modName=\"pdlc_grosPack\" title=\"Gros Pack\" version=\"1\"/>");
    list[0].1 = list[0].1.replace("MapTest", crate::herd::tests::MAP);
    list.push((PLACEABLES, format!("<placeables>{}</placeables>", crate::works::tests::invented_placeables())));
    list.push((VEHICLES, format!("<vehicles>{}</vehicles>", crate::works::tests::invented_pallets())));
    list.push((ITEMS, crate::works::tests::invented_items()));
    let mut catalog = Catalog::default();
    let typed = if game { game_dir.display().to_string() } else { String::new() };
    catalog.refresh(lang, &typed, || if game { vec![docs.clone()] } else { Vec::new() });
    let snap = snapshot_of(&files(&list), &mut catalog);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    snap
}

/// Les usines et les stockages de `invented_works`, avec des points de vente, un historique des prix et des contrats inventés.
pub fn invented_trade(tag: &str, lang: Lang, game: bool) -> Snapshot {
    let (docs, game_dir) = crate::trade::tests::world(tag);
    let mut catalog = Catalog::default();
    let typed = if game { game_dir.display().to_string() } else { String::new() };
    catalog.refresh(lang, &typed, || if game { vec![docs.clone()] } else { Vec::new() });
    let snap = snapshot_of(&files(&trade_files()), &mut catalog);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    snap
}

fn field_files() -> Vec<(&'static str, String)> {
    let mut list = base("<mod modName=\"FS25_precisionFarming\" title=\"Precision Farming\" version=\"1\"/>");
    list[0].1 = list[0].1.replace("MapTest", crate::soil::tests::MAP);
    list[3].1 = crate::soil::tests::LANDS.into();
    list[4].1 = crate::soil::tests::saved_list();
    list
}

/// La même partie avec des champs, des terres et une vigne inventés. `map` : le jeu, la carte et les couches sont là.
pub fn invented_fields(tag: &str, lang: Lang, map: bool) -> Snapshot {
    let (docs, game_dir) = crate::soil::tests::world(tag, &["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"]);
    let mut catalog = Catalog::default();
    let typed = if map { game_dir.display().to_string() } else { String::new() };
    catalog.refresh(lang, &typed, || if map { vec![docs.clone()] } else { Vec::new() });
    let layers = if map { crate::soil::tests::invented_layers() } else { Layers::new() };
    let snap = snapshot_with(&files(&field_files()), &layers, &mut catalog);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
    snap
}

/// Donne à ce suivi les mods de `docs` et le jeu de `cfg`, jusqu'au prochain regard sur les dossiers.
pub fn give_mods(follower: &mut Follower, cfg: &Settings, docs: &Path) {
    follower.catalog.refresh(cfg.lang, &cfg.game_dir, || vec![docs.to_path_buf()]);
}

/// Les fichiers de `invented_fields`, couches comprises, pour un faux serveur.
pub fn fields_on_a_server(money: f64) -> Vec<(&'static str, Vec<u8>)> {
    let mut list = field_files();
    list[1].1 = format!("<farms>{}</farms>", farm(1, "Les Essarts", money, 0.0));
    let layers = crate::soil::tests::invented_layers();
    list.into_iter().map(|(n, t)| (n, t.into_bytes())).chain(layers.into_iter().map(|(n, b)| (n, b.to_vec()))).collect()
}

/// Champs, carte et plantations arrivent par le suivi, dossier ou zip ; les couches ne restent pas en mémoire et se relisent au besoin ;
/// À faire et Alertes suivent.
#[test]
fn fields_follow_the_save() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow_fields");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let (docs, game) = crate::soil::tests::world("follow_fields_world", &["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"]);
    let all = fields_on_a_server(5000.25);
    let save = dir.join("s");
    std::fs::create_dir_all(&save).unwrap();
    all.iter().for_each(|(name, bytes)| std::fs::write(save.join(name), bytes).unwrap());
    let mut b = Bench::new(&save);
    let samples = |b: &Bench| b.snap.read().unwrap().fields().iter().map(|v| (s(v, "id").to_string(), f(v, "samples"))).collect::<Vec<_>>();
    let seq = |b: &Bench, name: &str| b.snap.read().unwrap().sections.get(name).map(|s| s.seq);
    b.step();
    assert_eq!((b.view().ground.no_map, samples(&b)[0].clone()), (Some(crate::catalog::Missing::NoMod), ("1".to_string(), 1.0)), "la carte n'est pas là");
    assert!(b.follower.current.as_ref().unwrap().layers.is_empty(), "les couches ne restent pas en mémoire");

    b.cfg.game_dir = game.display().to_string();
    b.follower.catalog.refresh(b.cfg.lang, &b.cfg.game_dir, || vec![docs.clone()]);
    let text = |n: &str| all.iter().find(|(name, _)| *name == n).map(|(_, t)| String::from_utf8(t.clone()).unwrap()).unwrap();
    std::fs::write(save.join(ENVIRONMENT), environment(600.5)).unwrap();
    b.step();
    assert_eq!((b.view().ground.detail, b.view().ground.no_map), (soil::Detail::Full, None));
    let ids: Vec<String> = samples(&b).into_iter().map(|x| x.0).collect();
    assert_eq!(ids, ["1", "2", "5", "4"], "tes champs, puis ta vigne");
    let g = b.snap.read().unwrap().clone();
    assert_eq!((f(&g.data("farm")["counts"], "areaHa"), f(&g.data("farm")["map"], "terrainSize")), (4.92, 256.0));
    let alerts: BTreeSet<String> = b.hist.read().unwrap().current.iter().map(|a| a.key()).collect();
    assert!(alerts.contains("harvest:1") && alerts.contains("harvest:4") && !alerts.contains("harvest:5") && !alerts.contains("weeds:5"), "{alerts:?}");
    assert!(!alerts.contains("harvest:3"), "le champ du voisin");
    let jobs = crate::pages::chores::jobs(&g, &[], &[], &b.cfg);
    assert!(jobs.iter().any(|j| j.what == "todo.kind.harvest" && j.id == "1") && jobs.iter().any(|j| j.what == "todo.kind.sow" && j.id == "2") && !jobs.iter().any(|j| j.id == "5"), "{jobs:?}");

    // la partie avance sans que la carte change : ses contours gardent leur numéro, les champs non
    let before = (seq(&b, "fieldshapes"), seq(&b, "fields"));
    let mut layers = crate::soil::tests::invented_layers();
    std::fs::write(save.join("infoLayer_limeLevel.grle"), crate::layers::tests::grle(1, 1, |x, _| 1 + (x % 2) as u8)).unwrap();
    b.step();
    assert!(before.0.is_some() && seq(&b, "fieldshapes") == before.0 && seq(&b, "fields") != before.1);

    // une autre ferme de la même sauvegarde : les couches se relisent
    std::fs::write(save.join(FARMS), text(FARMS).replace("</farms>", &format!("{}</farms>", farm(2, "Voisin", 7.0, 0.0)))).unwrap();
    b.step();
    let id = b.view().info.clone().unwrap().id;
    b.cfg.save_farms.insert(id, 2);
    b.step();
    assert_eq!((samples(&b), b.view().ground.detail), (vec![("3".to_string(), 20.0)], soil::Detail::Full));

    // un zip, dont une couche est démesurée : elle seule manque
    layers.insert("densityMap_stones.gdm", Arc::new(vec![0; MAX_LAYER as usize + 1]));
    let mut entries: Vec<(String, Vec<u8>)> = all.iter().filter(|(n, _)| WANTED.contains(n)).map(|(n, t)| (format!("savegame1/{n}"), t.clone())).collect();
    entries.extend(layers.into_iter().map(|(n, t)| (format!("savegame1/{n}"), t.to_vec())));
    write_zip(&dir.join("s.zip"), &entries);
    b.cfg.save_path = dir.join("s.zip").display().to_string();
    b.step();
    assert_eq!((b.view().ground.detail, samples(&b)[0].clone()), (soil::Detail::Single, ("1".to_string(), 20.0)));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

fn trade_files() -> Vec<(&'static str, String)> {
    let mut list = base("<mod modName=\"pdlc_grosPack\" title=\"Gros Pack\" version=\"1\"/><mod modName=\"FS25_Confitures\" title=\"Confitures\" version=\"1\"/>");
    list[0].1 = list[0].1.replace("MapTest", crate::herd::tests::MAP);
    list.push((PLACEABLES, format!("<placeables>{}{}</placeables>", crate::works::tests::invented_placeables(), crate::trade::tests::invented_placeables())));
    list.push((VEHICLES, format!("<vehicles>{}</vehicles>", crate::works::tests::invented_pallets())));
    list.push((ITEMS, crate::works::tests::invented_items()));
    list.push((ECONOMY, crate::trade::tests::invented_economy()));
    list.push((MISSIONS, crate::trade::tests::invented_missions()));
    list
}

/// Marché et contrats arrivent par le suivi d'une sauvegarde, dossier, zip ou serveur ; un fichier illisible ne cache que ce qu'il contient.
#[test]
fn trade_follows_the_save_and_never_hides_the_farm() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow_trade");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let (docs, game) = crate::trade::tests::world("follow_trade_world");
    let list = trade_files();
    write_dir(&dir.join("s"), &list);
    let mut b = Bench::new(&dir.join("s"));
    b.cfg.game_dir = game.display().to_string();
    let count = |b: &Bench, section: &str, key: &str| {
        let g = b.snap.read().unwrap();
        let data = g.data(section);
        if key.is_empty() { data.as_array().map(Vec::len) } else { data.get(key).and_then(Value::as_array).map(Vec::len) }
    };
    let missing = |b: &Bench| [b.view().no_market, b.view().no_economy, b.view().no_contracts];
    b.step();
    assert_eq!((count(&b, "market", "greatDemands"), count(&b, "contracts", ""), missing(&b)), (Some(1), Some(5), [false; 3]));
    assert!(count(&b, "market", "stations").unwrap() >= 2 && b.view().files.ends_with(&[ECONOMY, MISSIONS]));
    // l'heure de la partie arrive jusqu'aux échéances : jour 10, 10 h, pour le lendemain midi
    assert_eq!(f(&b.snap.read().unwrap().data("contracts")[0], "minutesLeft"), 1560.0);

    std::fs::write(dir.join("s").join(MISSIONS), "<missions><").unwrap();
    std::fs::remove_file(dir.join("s").join(ECONOMY)).unwrap();
    assert!(b.step());
    assert_eq!((b.money(), count(&b, "market", "greatDemands"), count(&b, "contracts", ""), missing(&b), b.view().problem.clone()), (Some(5000.25), Some(0), None, [false, true, true], None));
    std::fs::remove_file(dir.join("s").join(PLACEABLES)).unwrap();
    b.step();
    assert_eq!((b.money(), count(&b, "market", "stations"), missing(&b)), (Some(5000.25), None, [true; 3]));

    let entries: Vec<_> = list.iter().map(|(n, t)| (n.to_string(), t.clone().into_bytes())).collect();
    write_zip(&dir.join("s.zip"), &entries);
    b.cfg.save_path = dir.join("s.zip").display().to_string();
    assert!(b.step());
    assert_eq!((count(&b, "contracts", ""), missing(&b)), (Some(5), [false; 3]));

    // reçu d'un serveur : un fichier trop gros ne fait perdre que son contenu
    let mut received: Vec<(&'static str, Vec<u8>)> = list.into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
    received.last_mut().unwrap().1 = vec![b' '; MAX_FILE as usize + 1];
    let content = Content::received(received, None).unwrap();
    let read = trade(&content.files, 1, &mut Catalog::default(), &mut Cuts::new());
    assert!(read.contracts.is_none() && read.market.is_some() && !read.no_economy);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Usines et stocks arrivent par le suivi d'une sauvegarde, dossier ou zip ; un fichier illisible ne cache que ce qu'il contient.
#[test]
fn works_follow_the_save_and_never_hide_the_farm() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow_works");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let (docs, game) = crate::works::tests::world("follow_works_world");
    let mut list = base("");
    list.push((PLACEABLES, format!("<placeables>{}</placeables>", crate::works::tests::invented_placeables())));
    list.push((VEHICLES, format!("<vehicles>{}</vehicles>", crate::works::tests::invented_pallets())));
    list.push((ITEMS, crate::works::tests::invented_items()));
    write_dir(&dir.join("s"), &list);
    let mut b = Bench::new(&dir.join("s"));
    let rows = |b: &Bench, key: &str| b.snap.read().unwrap().data("storage").get(key).and_then(Value::as_array).map(Vec::len);
    let sites = |b: &Bench| b.snap.read().unwrap().data("productions").as_array().map(Vec::len);
    b.step();
    // sans le jeu ni les mods : l'entrepôt vide ne se voit pas, et le bâtiment sans chaîne ne se distingue pas d'une usine
    assert_eq!((sites(&b), rows(&b, "silos"), rows(&b, "pallets"), rows(&b, "bales"), b.view().no_items), (Some(3), Some(8), Some(1), Some(2), false));
    b.cfg.game_dir = game.display().to_string();
    assert!(b.step());
    assert!(b.view().files.contains(&ITEMS));
    std::fs::write(dir.join("s").join(ITEMS), "<items><item").unwrap();
    assert!(b.step());
    assert_eq!((b.money(), rows(&b, "bales"), rows(&b, "pallets"), b.view().no_items, b.view().problem.clone()), (Some(5000.25), None, Some(1), true, None));
    std::fs::remove_file(dir.join("s").join(PLACEABLES)).unwrap();
    b.step();
    assert_eq!((b.money(), sites(&b), rows(&b, "silos"), b.view().no_animals), (Some(5000.25), None, None, true));

    let entries: Vec<_> = list.into_iter().map(|(n, t)| (format!("savegame3/{n}"), t.into_bytes())).collect();
    write_zip(&dir.join("s.zip"), &entries);
    b.cfg.save_path = dir.join("s.zip").display().to_string();
    assert!(b.step());
    assert_eq!((rows(&b, "bales"), rows(&b, "pallets"), b.view().no_items), (Some(2), Some(1), false));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Champ par champ contre l'export du mod : (concordants, comparés, absents chez nous) et la liste des écarts.
#[derive(Default)]
struct Tally {
    fields: BTreeMap<String, (usize, usize, usize)>,
    wrong: Vec<String>,
}

impl Tally {
    /// Tolérance d'un litre : les deux arrondissent, et l'export a été écrit quelques secondes après la sauvegarde.
    fn field(&mut self, place: &str, name: &str, ours: Option<&Value>, theirs: Option<&Value>) {
        let Some(theirs) = theirs else {
            if let Some(a) = ours {
                self.wrong.push(format!("{place} · {name} : {a} en trop"));
            }
            return;
        };
        let n = self.fields.entry(name.to_string()).or_default();
        let Some(ours) = ours else {
            n.2 += 1;
            return;
        };
        n.1 += 1;
        // le moteur calcule surfaces, prix et contours en simple précision
        let slack = if name.ends_with("level") || name == "parcelle.price" { 1.0 } else if name == "costToClaim" || name == "parcelle.areaHa" { 0.011 } else if name.starts_with("champ.total.") || name.starts_with("champ.period.") { 0.011 + 1e-5 * theirs.as_f64().unwrap_or(0.0).abs() } else { 1e-3 };
        if let Some((a, b)) = ours.as_array().zip(theirs.as_array()).filter(|_| name.ends_with(".poly")) {
            if a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 0.11) {
                n.0 += 1;
            } else {
                self.wrong.push(format!("{place} · {name} : contour différent"));
            }
            return;
        }
        let same = match (ours.as_f64(), theirs.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= slack,
            _ => match (ours.as_str(), theirs.as_str()) {
                (Some(a), Some(b)) => a.split_whitespace().eq(b.split_whitespace()),
                _ => ours == theirs,
            },
        };
        if same {
            n.0 += 1;
        } else {
            self.wrong.push(format!("{place} · {name} : {ours} contre {theirs}"));
        }
    }

    /// Deux listes dont les éléments s'apparient par `key`.
    fn rows(&mut self, place: &str, name: &str, key: &str, fields: &[&str], ours: &[Value], theirs: &[Value]) {
        for t in theirs {
            let o = ours.iter().find(|o| o[key] == t[key]);
            self.field(place, &format!("{name} (présence)"), Some(&o.is_some().into()), Some(&true.into()));
            for f in fields {
                self.field(&format!("{place} · {}", s(t, key)), &format!("{name}.{f}"), o.and_then(|o| o.get(*f)), t.get(*f));
            }
        }
        for o in ours.iter().filter(|o| !theirs.iter().any(|t| t[key] == o[key])) {
            self.wrong.push(format!("{place} · {name} : {o} en trop"));
        }
    }

    /// Tout ce que l'export en dit est donné, et concorde.
    fn whole(&self, names: &[&str]) {
        names.iter().for_each(|name| whole(name, self.fields[*name]));
    }

    fn show(&self, title: &str) {
        println!("##### {title}");
        for (name, (same, compared, absent)) in &self.fields {
            println!("{name:<34} {same}/{compared} concordants, {absent} non fournis");
        }
        println!("écarts :\n{}", self.wrong.join("\n"));
    }
}

/// Une ligne du décompte (concordants, comparés, absents chez nous) : rien ne manque, tout concorde, et il y avait de quoi comparer.
/// Aucun total de la vraie partie n'est écrit dans ces tests : c'est l'export qui dit combien de valeurs sont attendues.
fn whole(name: &str, (same, compared, absent): (usize, usize, usize)) {
    assert!(compared > 0 && same == compared && absent == 0, "{name} : {same}/{compared}, {absent} absents");
}

fn exported(root: &Path, name: &str) -> Value {
    let text = std::fs::read_to_string(root.join("mod").join(format!("{name}.json"))).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["data"].take()
}

/// Chaque champ des usines contre l'export du mod.
#[test]
fn real_productions_match_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let start = Instant::now();
    let mut cut = Cuts::new();
    let ours = works(&files, farm, &mut real_catalog(&root, Lang::Fr, true, true), &mut cut).productions.unwrap();
    assert!(cut.is_empty(), "{cut:?}");
    println!("lues en {:?}", start.elapsed());
    let theirs = exported(&root, "productions");
    let (ours, theirs) = (ours.as_array().unwrap(), theirs.as_array().unwrap());
    let mut t = Tally::default();
    t.rows("", "usine", "id", &["name", "active", "enabledChains", "sharedThroughput", "costToClaim"], ours, theirs);
    for b in theirs {
        let Some(a) = ours.iter().find(|a| a["id"] == b["id"]) else { continue };
        let place = s(b, "name");
        t.rows(place, "chaîne", "id", &["name", "status", "enabled", "active", "cyclesPerHour", "cyclesPerMonth", "costsPerActiveHour"], arr(a, "chains"), arr(b, "chains"));
        for (x, y) in arr(a, "chains").iter().zip(arr(b, "chains")) {
            for list in ["inputs", "outputs"] {
                t.rows(&format!("{place} · {}", s(y, "id")), &format!("recette {list}"), "fillType", &["title", "amountPerCycle"], arr(x, list), arr(y, list));
            }
        }
        for list in ["inputs", "outputs"] {
            t.rows(place, list, "fillType", &["title", "level", "capacity", "needed", "mode"], arr(a, list), arr(b, list));
        }
    }
    t.show("Productions");
    t.whole(&["usine (présence)", "chaîne.status", "chaîne.enabled", "inputs.capacity", "outputs.capacity", "outputs.mode"]);
    // la biogaz tournait encore quand le mod a écrit : 2 à 4 L, et quelques centimes de coût accumulé
    assert!(t.wrong.iter().all(|w| w.contains("biogaz") || w.contains("BGA")), "{} écarts", t.wrong.len());
}

/// Chaque champ des stockages contre l'export du mod.
#[test]
fn real_storage_matches_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let mut cut = Cuts::new();
    let read = works(&files, farm, &mut real_catalog(&root, Lang::Fr, true, true), &mut cut);
    assert!(cut.is_empty() && !read.no_items, "{cut:?}");
    let (ours, theirs) = (read.storage, exported(&root, "storage"));
    // un bâtiment peut avoir deux silos : apparié par identifiant, sorte et rang
    let numbered = |v: &Value| {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let rows = arr(v, "silos").iter().map(|r| {
            let base = format!("{} {}", s(r, "kind"), s(r, "id"));
            let n = seen.entry(base.clone()).or_default();
            *n += 1;
            let mut r = r.clone();
            r["row"] = format!("{base} {n}").into();
            r
        });
        rows.collect::<Vec<_>>()
    };
    let (a, b) = (numbered(&ours), numbered(&theirs));
    let mut t = Tally::default();
    t.rows("", "stockage", "row", &["name", "capacity", "state", "compactedPct", "fermentingPct", "stored"], &a, &b);
    for y in &b {
        let Some(x) = a.iter().find(|x| x["row"] == y["row"]) else { continue };
        let place = s(y, "row");
        match s(y, "kind") {
            // contenu inconnu chez nous : il doit être annoncé comme tel
            "manureHeap" => t.field(place, "tas : contenu annoncé inconnu", x.get("unknown"), Some(&true.into())),
            "objectStorage" => {
                let lots = |v: &Value| {
                    let mut l: Vec<String> = arr(v, "contents").iter().map(|c| format!("{} {} ×{}", s(c, "title"), f(c, "level"), f(c, "count"))).collect();
                    l.sort();
                    Value::from(l)
                };
                t.field(place, "entrepôt : lots", Some(&lots(x)), Some(&lots(y)));
            }
            _ => t.rows(place, "contenu", "fillType", &["title", "level", "capacity"], arr(x, "contents"), arr(y, "contents")),
        }
    }
    t.rows("", "palettes", "fillType", &["title", "count", "level"], arr(&ours, "pallets"), arr(&theirs, "pallets"));
    t.show("Stockage");
    println!("balles au sol (l'export, plus ancien que la correction du mod, n'en a aucune) : {}", ours["bales"]);
    assert_eq!(a.len(), b.len());
    t.whole(&["stockage (présence)", "palettes.count", "entrepôt : lots", "tas : contenu annoncé inconnu"]);
    // les silos de DLC, et eux seuls : ni nom, ni capacité
    let dlc = a.iter().filter(|x| s(x, "sheet") == "dlc").count();
    let (same, compared, absent) = t.fields["stockage.capacity"];
    assert_eq!((same, absent), (compared, dlc));
    assert!(t.wrong.iter().all(|w| w.contains("(DLC)")) && t.wrong.len() == dlc, "{} écarts", t.wrong.len());
}

/// Chaque champ, parcelle et plantation contre l'export du mod.
#[test]
fn real_fields_match_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    // mémoire du processus en Mo : (maintenant, au plus haut) ; n'a de sens que si ce test est lancé seul
    let memory = |what: &str| {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let of = |key: &str| status.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) / 1024;
        println!("mémoire, {what} : {} Mo, au plus {} Mo", of("VmRSS:"), of("VmHWM:"));
    };
    real_docs(&root); // réunir les zips d'essai ne compte pas
    memory("avant");
    let start = Instant::now();
    let layers = real_layers(&root);
    memory("couches lues");
    println!("{} couches, {} octets, lues en {:?}", layers.len(), layers.values().map(|b| b.len()).sum::<usize>(), start.elapsed());
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let mut catalog = real_catalog(&root, Lang::Fr, true, true);
    let look = |catalog: &mut Catalog| {
        let (start, mut cut) = (Instant::now(), Cuts::new());
        let mut sections = vec![("farm", json!({"counts": {}}))];
        let report = add_ground(&mut sections, (&files, &layers), farm, false, catalog, &mut cut);
        assert!(cut.is_empty());
        (sections, report, start.elapsed())
    };
    let first = look(&mut catalog).2;
    memory("champs calculés");
    let (sections, report, again) = look(&mut catalog);
    println!("champs calculés en {first:?} la première fois (carte comprise), puis {again:?}\n{report:?}");
    let ours = |name: &str| sections.iter().find(|(n, _)| *n == name).unwrap().1.clone();
    println!("ferme : {}", ours("farm"));

    // les dizaines de kilomètres carrés de l'export sont comparés ligne à ligne
    let flat = |list: &Value| -> Vec<Value> {
        let inner = |v: &Value, group: &str, out: &mut Map<String, Value>| v.get(group).and_then(Value::as_object).into_iter().flatten().for_each(|(k, v)| drop(out.insert(format!("{group}.{k}"), v.clone())));
        list.as_array().unwrap().iter().map(|f| {
            let mut out = f.as_object().unwrap().clone();
            for group in ["soil", "pf"] {
                inner(f, group, &mut out);
            }
            for part in ["period", "total"] {
                inner(&f["pfStats"], part, &mut out);
            }
            Value::Object(out)
        }).collect()
    };
    crate::soil::tests::check_real_map(&catalog.ground("FS25_The_Mechet.FS25_Le_Mechet"), &layers, &|name| exported(&root, name));
    let soil = ["soil.spray", "soil.lime", "soil.plow", "soil.mulch", "soil.roller", "soil.weed", "soil.stone", "soil.water"];
    let crop = ["crop", "cropTitle", "growthState", "maxHarvestState", "plantsWeed", "harvestReady", "withered", "cut", "groundType", "sprayTypeName", "samples", "weedStates"];
    let mine = ["areaHa", "fieldAreaHa", "x", "z", "readyPct", "cropPct", "minHarvestState", "literPerSqm"];
    let pf = ["pf.sampled", "pf.nitrogen", "pf.ph", "pf.soilType", "pf.soilCounts", "pf.yield", "pf.yieldShare", "pf.seedRate"];
    for (name, extra) in [("fields", [&mine[..], &pf[..]].concat()), ("otherfields", Vec::new())] {
        let mut t = Tally::default();
        let (ours, theirs) = (flat(&ours(name)), flat(&exported(&root, name)));
        // les compteurs de Precision Farming sont recopiés : tous ceux de l'export
        let counters: BTreeSet<&str> = theirs.iter().flat_map(|t| t.as_object().unwrap().keys()).filter(|k| k.starts_with("period.") || k.starts_with("total.")).map(String::as_str).collect();
        t.rows("", "champ", "id", &[&crop[..], &soil[..], &extra[..], &counters.into_iter().collect::<Vec<_>>()].concat(), &ours, &theirs);
        let (same, compared) = t.fields.iter().filter(|(k, _)| k.starts_with("champ.period.") || k.starts_with("champ.total.")).fold((0, 0), |n, (_, v)| (n.0 + v.0, n.1 + v.1 + v.2));
        t.fields.retain(|k, _| !k.starts_with("champ.period.") && !k.starts_with("champ.total."));
        t.show(name);
        println!("compteurs de Precision Farming : {same}/{compared}");
        assert_eq!(same, compared);
        let n = theirs.len();
        for exact in ["crop", "cropTitle", "growthState", "harvestReady", "withered", "maxHarvestState", "plantsWeed", "groundType", "sprayTypeName", "samples"] {
            let (same, compared, _) = t.fields[&format!("champ.{exact}")];
            assert_eq!(same, compared, "{name} {exact}");
        }
        // moyennes : un champ en cours de travail change avec un point sur vingt ; herbes : règle du jeu inconnue
        for (key, (same, compared, absent)) in &t.fields {
            let worst = if key.contains("eed") { n * 11 / 20 } else if key.ends_with(".x") || key.ends_with(".z") { n } else { 3 };
            assert!(compared - same <= worst, "{name} {key} : {same}/{compared}");
            // sans la fiche des cultures du jeu (absente des données d'essai), et là où rien n'est analysé
            assert!(*absent <= n / 10, "{name} {key} : {absent} absents");
        }
        assert_eq!(t.fields["champ (présence)"], (n, n, 0));
    }
    let mut t = Tally::default();
    t.rows("", "parcelle", "id", &["areaHa", "price", "owner", "owned", "forSale", "hasField", "fieldAreaHa"], arr(&ours("farmlands"), "farmlands"), arr(&exported(&root, "farmlands"), "farmlands"));
    t.rows("", "contour", "farmlandId", &["areaHa", "poly", "id"], arr(&ours("fieldshapes"), "fields"), arr(&exported(&root, "fieldshapes"), "fields"));
    t.rows("", "plantation", "farmlandId", &["areaHa", "gs", "step", "cells"], arr(&ours("plantations"), "plantations"), arr(&exported(&root, "plantations"), "plantations"));
    t.rows("", "culture", "name", &["title", "index", "minHarvestState", "maxHarvestState", "witheredState", "cutState", "literPerSqm", "plantsWeed", "mapColor"], arr(&ours("catalog"), "fruitTypes"), arr(&exported(&root, "catalog"), "fruitTypes"));
    t.wrong.iter_mut().for_each(|w| *w = w.chars().take(260).collect());
    t.show("Terres et cultures");
    t.whole(&["contour (présence)", "contour.poly", "contour.areaHa", "parcelle (présence)", "parcelle.areaHa", "parcelle.price", "parcelle.owner", "parcelle.fieldAreaHa"]);
    // des cultures ajoutées par un mod manquent dans les données d'essai
    let (same, compared, absent) = t.fields["culture.index"];
    assert!(same == compared && absent * 10 < compared, "culture.index : {same}/{compared}, {absent} absents");
    assert_eq!(f(&ours("farm")["counts"], "areaHa"), f(&exported(&root, "farm")["counts"], "areaHa"));
}

/// Chaque prix contre l'export du mod, à la même heure de jeu.
#[test]
fn real_market_matches_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let look = |game: bool| {
        let (start, mut cut) = (Instant::now(), Cuts::new());
        let read = trade(&files, farm, &mut real_catalog(&root, Lang::Fr, game, game), &mut cut);
        assert!(cut.is_empty() && !read.no_economy, "{cut:?}");
        println!("marché lu en {:?}", start.elapsed());
        read.market.unwrap()
    };
    let theirs = exported(&root, "market");
    let share = |errors: &mut Vec<f64>| {
        errors.sort_by(f64::total_cmp);
        let at = |k: usize| errors.get(errors.len() * k / 100).copied().unwrap_or(0.0) * 100.0;
        format!("{} prix, écart médian {:.3} %, 9 sur 10 sous {:.2} %, au plus {:.2} %", errors.len(), at(50), at(90), errors.last().unwrap_or(&0.0) * 100.0)
    };
    for game in [true, false] {
        let ours = look(game);
        println!("##### Marché, {} jeu ni mods", if game { "avec" } else { "sans" });
        let (mut sure, mut guess, mut wrong, mut absent) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut names = (0, 0);
        for t in arr(&theirs, "stations").iter().filter(|t| !arr(t, "fillTypes").is_empty()) {
            let place = s(t, "placeable");
            let Some(o) = arr(&ours, "stations").iter().find(|o| s(o, "placeable") == place) else {
                absent.push(format!("{place} ({})", arr(t, "fillTypes").len()));
                continue;
            };
            names = (names.0 + (o["name"] == t["name"]) as usize, names.1 + 1);
            if o["name"] != t["name"] {
                println!("nom : {} contre {}", o["name"], t["name"]);
            }
            for y in arr(t, "fillTypes") {
                let Some(x) = arr(o, "fillTypes").iter().find(|x| x["fillType"] == y["fillType"]) else {
                    absent.push(format!("{place} {}", s(y, "fillType")));
                    continue;
                };
                let error = (f(x, "price") - f(y, "price")).abs();
                let relative = error / f(y, "price");
                if x.get("approx").is_some() {
                    guess.push(relative);
                } else {
                    // les deux arrondissent à 0,0001 €, et la sauvegarde garde 6 décimales des amplitudes (0,002 % du prix)
                    if error > 0.00011 + 2e-5 * f(y, "price") {
                        wrong.push(format!("{place} {} : {} contre {}", s(y, "fillType"), x["price"], y["price"]));
                    }
                    sure.push(relative);
                }
            }
            for x in arr(o, "fillTypes").iter().filter(|x| !arr(t, "fillTypes").iter().any(|y| y["fillType"] == x["fillType"])) {
                wrong.push(format!("{place} {} en trop", s(x, "fillType")));
            }
        }
        for o in arr(&ours, "stations").iter().filter(|o| !arr(&theirs, "stations").iter().any(|t| t["placeable"] == o["placeable"])) {
            wrong.push(format!("point de vente en trop : {}", s(o, "placeable")));
        }
        println!("noms {}/{} ; usines sans fiche : {}", names.0, names.1, f(&ours, "hidden"));
        println!("prix donnés pour sûrs : {}\nprix estimés : {}", share(&mut sure), share(&mut guess));
        println!("absents chez nous : {absent:?}\nécarts :\n{}", wrong.join("\n"));

        let mut t = Tally::default();
        t.rows("", "produit", "fillType", &["title", "basePrice", "bestStation"], arr(&ours, "fillTypes"), arr(&theirs, "fillTypes"));
        let (mut seasons, mut best) = ((0, 0), Vec::new());
        for y in arr(&theirs, "fillTypes") {
            let Some(x) = arr(&ours, "fillTypes").iter().find(|x| x["fillType"] == y["fillType"]) else { continue };
            best.push((f(x, "bestPrice") - f(y, "bestPrice")).abs() / f(y, "bestPrice"));
            if x.get("seasonFactors").is_some() {
                let same = arr(x, "seasonFactors").iter().zip(arr(y, "seasonFactors")).all(|(a, b)| (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 0.0011);
                seasons = (seasons.0 + same as usize, seasons.1 + 1);
            }
        }
        t.show("produits");
        println!("saisons {}/{} ; meilleur prix : {}", seasons.0, seasons.1, share(&mut best));
        assert!(arr(&ours, "greatDemands").is_empty(), "la seule demande enregistrée n'a pas commencé");
        assert!(arr(&ours, "stations").iter().all(|o| arr(o, "fillTypes").iter().all(|x| x.get("trend").is_none())));
        if game {
            assert!(sure.len() > guess.len() && wrong.is_empty(), "{} écarts", wrong.len());
            // une boutique de la ferme qui n'enregistre rien, et quelques produits que la fiche d'une usine ne nomme pas
            assert!(absent.len() * 100 < sure.len() + guess.len() && guess.last().unwrap() < &0.06, "{absent:?}");
            assert_eq!(seasons.0, seasons.1);
        } else {
            assert!(sure.is_empty());
        }
    }
}

/// Chaque champ des contrats contre l'export du mod.
#[test]
fn real_contracts_match_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let ours = trade(&files, farm, &mut real_catalog(&root, Lang::Fr, true, true), &mut Cuts::new()).contracts.unwrap();
    let theirs = exported(&root, "contracts");
    let mut t = Tally::default();
    t.rows("", "contrat", "id", &["type", "title", "field", "minutesLeft", "inProgress", "finished", "mine", "farmId", "completion", "reward", "vehicleCosts"], ours.as_array().unwrap(), theirs.as_array().unwrap());
    t.show("Contrats");
    for c in ours.as_array().unwrap() {
        println!("{} · {} · {}", s(c, "title"), s(c, "crop"), f(c, "liters"));
    }
    assert!(t.wrong.is_empty(), "{} écarts", t.wrong.len());
    t.whole(&["contrat (présence)", "contrat.title", "contrat.minutesLeft"]);
    // le gain n'est enregistré que pour les contrats forestiers, dont le champ, lui, ne l'est pas ; la location, jamais
    let (field, reward, costs) = (t.fields["contrat.field"], t.fields["contrat.reward"], t.fields["contrat.vehicleCosts"]);
    assert_eq!((field.0, reward.0, field.2, costs.1), (field.1, reward.1, reward.1, 0));
}

/// Les élevages suivent la sauvegarde et le dossier du jeu ; illisibles, ils ne cachent pas la ferme.
#[test]
fn animals_follow_the_save_and_never_hide_the_farm() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow_animals");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let (_docs, game) = crate::herd::tests::world("follow_herds");
    let herds = |body: &str| format!("<placeables>{body}</placeables>");
    let mut list = base("");
    list[0].1 = list[0].1.replace("MapTest", "MapEU");
    list.push((PLACEABLES, herds(&crate::herd::tests::invented_placeables())));
    write_dir(&dir.join("s"), &list);
    let mut b = Bench::new(&dir.join("s"));
    let first = |b: &Bench| b.snap.read().unwrap().data("husbandries")[0].clone();
    b.step();
    assert_eq!((s(&first(&b), "rules"), f(&first(&b), "animals"), b.view().no_animals), ("no_game", 10.0, false));
    b.cfg.game_dir = game.display().to_string();
    assert!(b.step());
    assert_eq!(s(&first(&b), "rules"), "locked");
    std::fs::write(dir.join("s").join(PLACEABLES), herds("")).unwrap();
    b.step();
    assert!(b.snap.read().unwrap().data("husbandries").as_array().unwrap().is_empty() && !b.view().no_animals, "aucun élevage, et on le sait");
    std::fs::write(dir.join("s").join(PLACEABLES), "<placeables><placeable").unwrap();
    assert!(b.step());
    assert_eq!((b.money(), b.view().no_animals, b.view().problem.clone()), (Some(5000.25), true, None));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(game.parent().unwrap());
}

/// Chaque champ des élevages contre l'export du mod : combien concordent, combien manquent, et la liste exacte des écarts.
#[test]
fn real_herds_match_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let start = Instant::now();
    let mut cut = Cuts::new();
    let ours = husbandries(&files, farm, &mut real_catalog(&root, Lang::Fr, true, true), &mut cut).unwrap();
    assert!(cut.is_empty(), "{cut:?}");
    let ours = ours.as_array().unwrap();
    println!("{} élevages lus en {:?}", ours.len(), start.elapsed());
    let export: Value = serde_json::from_str(&std::fs::read_to_string(root.join("mod/husbandries.json")).unwrap()).unwrap();
    let theirs = export["data"].as_array().unwrap();
    let ids = |l: &[Value]| l.iter().map(|v| s(v, "id").to_string()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids(ours), ids(theirs));

    let mut tally: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut wrong = Vec::new();
    let none = Vec::new();
    for t in theirs {
        let o = ours.iter().find(|o| o["id"] == t["id"]).unwrap();
        let rows = |v: &'static str, of: &Value| of.get(v).and_then(Value::as_array).unwrap_or(&none).clone();
        let mut field = |name: String, a: Option<&Value>, b: Option<&Value>| {
            let Some(b) = b else {
                // absent de l'export : on ne doit rien donner non plus
                if a.is_some() {
                    wrong.push(format!("{} · {name} : {} en trop", s(t, "name"), a.unwrap()));
                }
                return;
            };
            let n = tally.entry(name.clone()).or_default();
            let Some(a) = a else {
                n.2 += 1;
                return;
            };
            n.1 += 1;
            // les deux arrondissent au litre ou à l'euro
            let near = a.as_f64().zip(b.as_f64()).is_some_and(|(x, y)| (x - y).abs() <= if name.ends_with("ratio") { 0.0011 } else { 1.0 });
            if if name == "productivity" || name == "x" || name == "z" { close(&name, a, b) } else { near || close(&name, a, b) } {
                n.0 += 1;
            } else {
                wrong.push(format!("{} · {name} : {a} contre {b}", s(t, "name")));
            }
        };
        for key in ["name", "x", "z", "animalType", "animals", "maxAnimals", "health", "productivity", "foodTotal", "foodCapacity", "foodPerDay", "waterPerDay", "strawPerDay", "manurePerDay", "slurryPerDay"] {
            field(key.into(), o.get(key), t.get(key));
        }
        // comparées nombre par nombre : l'export écrit « 1 », nous « 1.0 »
        let mut different = Vec::new();
        compare("foodRules", &o["foodRules"], &t["foodRules"], &mut different);
        field("foodRules".into(), Some(&different.into()), Some(&json!([])));
        let extra = |o: &&Value| !arr(t, "outputs").iter().any(|b| b["fillType"] == o["fillType"]);
        println!("{} · stocks que l'export n'a pas : {:?}", s(t, "name"), arr(o, "outputs").iter().filter(extra).collect::<Vec<_>>());
        for stock in ["water", "straw"] {
            for key in ["level", "capacity"] {
                field(format!("{stock}.{key}"), o.get(stock).and_then(|x| x.get(key)), t.get(stock).and_then(|x| x.get(key)));
            }
        }
        for b in rows("outputs", t) {
            let a = rows("outputs", o).into_iter().find(|a| a["fillType"] == b["fillType"]);
            let group = if s(&b, "fillType") == "MANURE" { "fumier" } else if ["SEPARATED_MANURE", "STRAW_PELLETS"].contains(&s(&b, "fillType")) { "produits de DLC" } else { "lait, lisier" };
            for key in ["title", "level", "capacity"] {
                field(format!("{group}.{key}"), a.as_ref().and_then(|a| a.get(key)), b.get(key));
            }
        }
        let (a, b) = (rows("food", o), rows("food", t));
        for (i, b) in b.iter().enumerate() {
            let a = a.iter().find(|a| s(a, "title") == s(b, "title")).or(a.get(i));
            for key in ["title", "value", "capacity"] {
                field(format!("food.{key}"), a.and_then(|a| a.get(key)), b.get(key));
            }
        }
        let (a, b) = (rows("clusters", o), rows("clusters", t));
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            for key in ["subType", "animals", "age", "health", "sellPrice"] {
                field(format!("lot.{key}"), a.get(key), b.get(key));
            }
            // le mod garde la ligne « Santé », que l'écran masque
            let (a, b): (Vec<Value>, Vec<Value>) = (rows("infos", a), rows("infos", b).into_iter().filter(|i| s(i, "title") != "Santé").collect());
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(&b) {
                for key in ["title", "text", "ratio"] {
                    field(format!("lot.info.{key}"), a.get(key), b.get(key));
                }
            }
        }
    }
    for (name, (same, compared, absent)) in &tally {
        println!("{name:<22} {same}/{compared} concordants, {absent} non fournis");
    }
    println!("écarts :\n{}", wrong.join("\n"));
    println!("fumier : {:?}", ours.iter().map(|o| arr(o, "outputs").iter().find(|x| s(x, "fillType") == "MANURE").cloned()).collect::<Vec<_>>());
    ["lot.sellPrice", "foodPerDay", "slurryPerDay", "maxAnimals"].iter().for_each(|name| whole(name, tally[*name]));
    assert_eq!(tally["fumier.level"].1, 0, "les tas ne sont pas dans la sauvegarde");
    // le seul aliment qu'aucun groupe de la carte ne cite a sa propre ligne chez nous
    assert!(wrong.iter().all(|w| w.contains("· food.")) && wrong.len() <= 3, "{} écarts", wrong.len());
}

/// Le jeu, un mod ou la langue changent pendant qu'on regarde la même sauvegarde ; des véhicules illisibles ne cachent pas la ferme.
#[test]
fn vehicles_follow_the_game_folder_and_never_hide_the_farm() {
    let _env = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("follow_vehicles");
    std::env::set_var("APPDATA", dir.join("appdata"));
    let (docs, game) = crate::catalog::tests::world("follow_world");
    let mut list = base("");
    list.push((VEHICLES, format!("<vehicles>{}</vehicles>", crate::fleet::tests::invented_vehicles())));
    write_dir(&dir.join("s"), &list);
    let mut b = Bench::new(&dir.join("s"));
    let first = |b: &Bench| b.snap.read().unwrap().data("vehicles")[0].clone();
    b.step();
    assert_eq!((s(&first(&b), "sheet"), b.view().game.is_some(), b.view().no_vehicles), ("no_game", false, false));
    let epoch = b.snap.read().unwrap().epoch;
    b.cfg.game_dir = format!("\"{}\"", game.display());
    assert!(b.step());
    assert_eq!((s(&first(&b), "fullName"), b.view().game.clone()), ("John Deere T120", Some(game.clone())));
    assert_eq!(b.snap.read().unwrap().epoch, epoch, "les sélections des écrans sont gardées");
    assert!(!b.step(), "rien n'a changé");
    b.cfg.game_dir = docs.display().to_string();
    assert!(b.step());
    assert!(b.view().wrong_game);
    std::fs::write(dir.join("s").join(VEHICLES), "<vehicles><vehicle").unwrap();
    assert!(b.step());
    assert_eq!((b.money(), b.view().no_vehicles, b.view().problem.clone()), (Some(5000.25), true, None));
    assert!(b.snap.read().unwrap().data("vehicles").is_null());
    std::fs::remove_file(dir.join("s").join(VEHICLES)).unwrap();
    b.step();
    assert!(b.view().no_vehicles);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Écart permis entre la sauvegarde et l'export du mod, écrits à quelques secondes l'un de l'autre.
fn close(key: &str, a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.split_whitespace().eq(b.split_whitespace()),
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= match key { "sellValue" => 2.01, "x" | "y" | "z" => 0.151, "hours" => 0.011, _ => 0.101 },
            _ => a == b,
        },
    }
}

/// Chaque champ des véhicules contre l'export du mod : combien concordent, combien manquent, et la liste exacte des écarts.
#[test]
fn real_fleet_matches_the_mod_export() {
    let Some(root) = std::env::var_os("ALMANACH_SAVE_TEST").map(PathBuf::from) else { return };
    let files = read_at(&root.join("save")).unwrap();
    let farm = info(&files).unwrap().farms[0].0;
    let start = Instant::now();
    let mut cut = Cuts::new();
    let ours = vehicles(&files, farm, &mut real_catalog(&root, Lang::Fr, true, true), &mut cut).unwrap();
    assert!(cut.is_empty(), "{cut:?}");
    println!("{} véhicules lus en {:?}", ours.as_array().unwrap().len(), start.elapsed());
    let export: Value = serde_json::from_str(&std::fs::read_to_string(root.join("mod/vehicles.json")).unwrap()).unwrap();
    let theirs = export["data"].as_array().unwrap();
    let ids = |l: &[Value]| l.iter().map(|v| s(v, "id").to_string()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids(ours.as_array().unwrap()), ids(theirs));

    // champ -> (concordants, comparés, absents chez nous)
    let mut tally: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut wrong = Vec::new();
    let empty = Vec::new();
    for t in theirs {
        let o = ours.as_array().unwrap().iter().find(|o| o["id"] == t["id"]).unwrap();
        let mut field = |name: &str, a: Option<&Value>, b: &Value| {
            let n = tally.entry(name.to_string()).or_default();
            match a {
                None => n.2 += 1,
                Some(a) => {
                    n.1 += 1;
                    if close(name.rsplit('.').next().unwrap(), a, b) {
                        n.0 += 1;
                    } else {
                        wrong.push(format!("{} · {name} : {a} contre {b}", s(t, "fullName")));
                    }
                }
            }
        };
        for key in ["name", "fullName", "storeName", "brand", "category", "motorized", "newPrice", "price", "age", "hours", "x", "y", "z", "damage", "wear", "dirt", "repairCost", "sellValue", "leased", "missionVehicle", "attached"] {
            field(key, o.get(key), &t[key]);
        }
        field("rootId", Some(o.get("rootId").unwrap_or(&Value::Null)), &t["rootId"]);
        if let Some(m) = t.get("motor") {
            for key in ["maxRpm", "powerKw", "torqueNm"] {
                field(&format!("motor.{key}"), o.get("motor").and_then(|m| m.get(key)), &m[key]);
            }
        }
        if let Some(ads) = t.get("ads").filter(|a| a["excluded"] == false) {
            for key in ["condition", "status", "breakdowns"] {
                field(&format!("ads.{key}"), o.get("ads").and_then(|a| a.get(key)), &ads[key]);
            }
        } else {
            field("ads (non géré)", Some(&Value::Bool(o.get("ads").is_none())), &Value::Bool(true));
        }
        for (group, kind) in [("fuels", "type"), ("loads", "fillType")] {
            let (a, b) = (o[group].as_array().unwrap(), t.get(group).and_then(Value::as_array).unwrap_or(&empty));
            for tank in b {
                let same = a.iter().find(|x| x[kind] == tank[kind]);
                field(&format!("{group}.level"), same.map(|x| &x["level"]), &tank["level"]);
                field(&format!("{group}.capacity"), same.and_then(|x| x.get("capacity")), &tank["capacity"]);
            }
            field(&format!("{group} en trop"), Some(&Value::from(a.iter().filter(|x| !b.iter().any(|y| y[kind] == x[kind])).count())), &Value::from(0));
        }
    }
    for (name, (same, compared, absent)) in &tally {
        println!("{name:<16} {same}/{compared} concordants, {absent} non fournis");
    }
    println!("écarts :\n{}", wrong.join("\n"));
    // seuls écarts admis : quatre machines qui travaillaient encore quand le mod a écrit
    assert!(wrong.iter().all(|w| w.contains("· wear :") || w.contains("· sellValue :")) && wrong.len() <= 5, "{} écarts", wrong.len());
    let (same, compared, absent) = tally["fullName"];
    let dlc = ours.as_array().unwrap().iter().filter(|v| s(v, "sheet") == "dlc").count();
    assert_eq!((same, absent), (compared, dlc), "seuls les véhicules de DLC n'ont pas de nom");
    whole("ads.condition", tally["ads.condition"]);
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
    assert!(built.cut.is_empty(), "{:?}", built.cut);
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
