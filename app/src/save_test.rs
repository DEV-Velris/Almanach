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
         <mapId>MapTest</mapId><mapTitle>Val d'Essai</mapTitle><saveDate>2026-01-31</saveDate><initialMoney>1000</initialMoney><timeScale>5.000000</timeScale></settings>{mods}</careerSavegame>"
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
    Some(snapshot_of(&read_at(&root.join("save")).unwrap(), &mut real_catalog(&root, lang, game, mods)))
}

fn real_catalog(root: &Path, lang: Lang, game: bool, mods: bool) -> Catalog {
    let mut catalog = Catalog::default();
    let game = if game { root.join("game").display().to_string() } else { String::new() };
    catalog.refresh(lang, &game, || if mods { vec![root.to_path_buf()] } else { Vec::new() });
    catalog
}

fn snapshot_of(files: &Files, catalog: &mut Catalog) -> Snapshot {
    let info = info(files).unwrap();
    let farm = info.farms[0].0;
    let mut built = build(files, farm).unwrap();
    let mut cut = std::mem::take(&mut built.cut);
    let fleet = vehicles(files, farm, catalog, &mut cut);
    let (no_vehicles, game) = (fleet.is_none(), catalog.game().map(Path::to_path_buf));
    built.sections.extend(fleet.map(|v| ("vehicles", v)));
    let herds = husbandries(files, farm, catalog, &mut cut);
    let no_animals = herds.is_none();
    built.sections.extend(herds.map(|v| ("husbandries", v)));
    let now = SystemTime::now() - Duration::from_secs(3 * 3600);
    let mut snap = Snapshot::default();
    for (name, data) in built.sections {
        snap.sections.insert(name.into(), Arc::new(Section { seq: 1, wall: String::new(), modified: now, game_time: built.game_time.clone(), data, mod_version: String::new(), role: String::new(), session: String::new() }));
    }
    let present = WANTED.into_iter().filter(|w| files.contains_key(w)).collect();
    snap.save = Some(Arc::new(SaveView { chosen: true, info: Some(info), farm: Some(farm), modified: Some(now), files: present, no_vehicles, no_animals, cut, game, ..Default::default() }));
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
    assert_eq!(tally["lot.sellPrice"], (35, 35, 0));
    assert_eq!((tally["foodPerDay"], tally["slurryPerDay"], tally["maxAnimals"]), ((7, 7, 0), (4, 4, 0), (7, 7, 0)));
    assert_eq!(tally["fumier.level"], (0, 0, 4), "les tas ne sont pas dans la sauvegarde");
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
    assert_eq!(tally["fullName"], (69, 69, 9), "9 véhicules de DLC");
    assert_eq!(tally["ads.condition"], (15, 15, 0));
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
