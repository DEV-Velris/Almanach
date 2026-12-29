use super::*;
use serde_json::json;
use std::cell::Cell;
use std::sync::mpsc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

fn section(data: Value, age: u64) -> Section {
    Section {
        seq: 1,
        wall: "2026-12-27T21:26:12".into(),
        modified: SystemTime::now() - Duration::from_secs(age),
        game_time: json!({"period": 8, "dayInPeriod": 3, "year": 8}),
        data,
        mod_version: String::new(),
        role: "single".into(),
        session: "20261227202220-39996-1".into(),
    }
}

/// Une partie écrite par le mod il y a `age` secondes, avec ces machines.
fn game(vehicles: Value, age: u64) -> Snapshot {
    let farm = json!({
        "running": true, "money": 588374.4, "loan": 120000, "farmName": "Ferme de Jean", "sessionTimeMs": 1207291.0,
        "mp": {"hasFarm": true, "multiplayer": false, "role": "single"},
        "savegame": {"map": "Le Mechet", "index": 4, "directory": "C:/Users/Jean/savegame4"},
        "weather": {"type": "RAIN", "temperature": 11.2},
    });
    let mut snap = Snapshot { epoch: 1, ..Default::default() };
    snap.sections.insert("farm".into(), Arc::new(section(farm, age)));
    snap.sections.insert("vehicles".into(), Arc::new(section(vehicles, age)));
    snap.sections.insert("finances".into(), Arc::new(section(json!({"stats": {"statistics": {"playTime": {"session": 20.1, "total": 22261.88}}}}), age)));
    snap
}

fn edit(snap: &mut Snapshot, name: &str, change: impl FnOnce(&mut Section)) {
    change(Arc::get_mut(snap.sections.get_mut(name).unwrap()).unwrap());
}

fn on(lang: Lang) -> Settings {
    Settings { lang, discord: Discord { enabled: true, ..Default::default() }, ..Default::default() }
}

fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

fn combine() -> Value {
    json!([{"fullName": "Fendt 942 Vario", "entered": false, "motorOn": true}, {"fullName": "Claas Lexion", "entered": true}])
}

#[test]
fn exact_content_sent_to_discord() {
    let p = presence(&game(combine(), 0), &on(Lang::Fr), Some(1_700_000_000_000), 0).unwrap();
    // tout le contenu, tel qu'il part : ni argent, ni nom, ni chemin, ni image
    assert_eq!(
        serde_json::to_value(p.activity()).unwrap(),
        json!({
            "details": "Au volant : Claas Lexion",
            "state": "Le Mechet · 371 h sur la partie",
            "timestamps": {"start": 1_700_000_000_000i64},
            "buttons": [
                {"label": "Découvrir Almanach", "url": "https://github.com/DEV-Velris/Almanach"},
                {"label": "Aide et idées", "url": "https://discord.gg/gsAmzJgNsu"},
            ],
        })
    );
}

/// Les noms de champs sont ceux que le mod écrit vraiment : aucune ligne ne manque.
#[test]
fn real_export_fills_every_line_if_available() {
    let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
    let snap = Shared::default();
    assert!(data::poll_once(&dir.into(), &snap));
    let snap = snap.read().unwrap();
    let got = lines(&snap, Lang::En);
    assert!(got.activity.is_some(), "{got:?}");
    assert!(got.place.as_ref().is_some_and(|p| p.ends_with(" h on this savegame")), "{got:?}");
    assert!(got.weather.as_ref().is_some_and(|w| w.contains(", day ") && w.ends_with(" °C")), "{got:?}");
    assert!(session_start(&snap.sections["farm"]).is_some());
}

#[test]
fn second_line_alternates_in_every_language() {
    let snap = game(json!([]), 0);
    let state = |lang, turn| presence(&snap, &on(lang), None, turn).unwrap().state.unwrap();
    assert_eq!(state(Lang::Fr, 1), "Octobre, jour 3 · pluie, 11 °C");
    assert_eq!(state(Lang::Fr, 2), state(Lang::Fr, 0));
    assert_eq!(state(Lang::En, 0), "Le Mechet · 371 h on this savegame");
    assert_eq!(state(Lang::En, 1), "October, day 3 · rain, 11 °C");
    assert_eq!(state(Lang::Pl, 0), "Le Mechet · 371 h w tej grze");
    assert_eq!(state(Lang::Pl, 1), "Październik, dzień 3 · deszcz, 11 °C");
    let doing = |lang| lines(&snap, lang).activity.unwrap();
    assert_eq!([doing(Lang::Fr), doing(Lang::En), doing(Lang::Pl)], ["À pied", "On foot", "Pieszo"]);
    assert_eq!(month(Lang::En, 1), Some("March"));
    assert_eq!(month(Lang::En, 12), Some("February"));
    assert_eq!((month(Lang::En, 0), month(Lang::En, 13)), (None, None));
}

#[test]
fn a_pause_keeps_the_display_while_the_game_runs() {
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();
    let mut hold = Hold::new(Box::new(move || r.load(Ordering::Relaxed)));
    let (base, cfg) = (Instant::now(), on(Lang::Fr));
    let (live, stale) = (game(combine(), 0), game(combine(), 60));
    let mut shown = |snap: &Snapshot, cfg: &Settings, t: u64| hold.presence(snap, cfg, None, base + Duration::from_secs(t), t as i64 * 1000, 0).is_some();
    assert!(!shown(&stale, &cfg, 0), "jeu ouvert mais rien reçu en direct : ce serait une ancienne partie");
    assert!(shown(&live, &cfg, 1));
    assert!(shown(&stale, &cfg, 2), "pause");
    assert!(shown(&stale, &cfg, 600), "longue pause");
    running.store(false, Ordering::Relaxed);
    assert!(!shown(&stale, &cfg, 620), "jeu fermé");
    running.store(true, Ordering::Relaxed);
    assert!(!shown(&stale, &cfg, 640), "relancé, encore au menu");
    assert!(shown(&live, &cfg, 650));
    assert!(!shown(&stale, &Settings::default(), 660), "option coupée");
    assert!(!shown(&stale, &cfg, 661), "réactivée en pause : attend des données en direct");
}

#[test]
fn nothing_is_shown_unless_the_game_runs_with_the_mod() {
    let snap = game(combine(), 0);
    assert!(presence(&snap, &Settings::default(), None, 0).is_none(), "désactivé par défaut");
    assert!(presence(&game(combine(), 20), &on(Lang::Fr), None, 0).is_none(), "jeu fermé");
    assert!(presence(&Snapshot::default(), &on(Lang::Fr), None, 0).is_none(), "aucune donnée");
    assert!(presence(&snap, &Settings { source: Source::Save, ..on(Lang::Fr) }, None, 0).is_none(), "lecture d'une sauvegarde");
}

#[test]
fn multiplayer_never_shows_someone_elses_machine() {
    let mut snap = game(json!([{"fullName": "Fendt 942 Vario", "entered": false, "motorOn": true, "speed": 32.0}]), 0);
    edit(&mut snap, "farm", |s| s.data["mp"] = json!({"hasFarm": true, "multiplayer": true, "role": "client", "serverName": "Chez Jean"}));
    assert_eq!(lines(&snap, Lang::Fr).activity, some("À pied"), "une machine qui roule est conduite par un autre");
    edit(&mut snap, "vehicles", |s| s.data = json!([{"fullName": "A 1", "entered": true}, {"fullName": "B 2", "entered": true}]));
    assert_eq!(lines(&snap, Lang::Fr).activity, None, "deux machines occupées : on ne sait pas laquelle est la sienne");
    edit(&mut snap, "vehicles", |s| s.data = json!([]));
    edit(&mut snap, "farm", |s| s.data["mp"]["hasFarm"] = false.into());
    assert_eq!(lines(&snap, Lang::Fr).activity, None, "sans ferme, ses machines ne sont pas exportées");
}

#[test]
fn unknown_values_are_left_out() {
    let mut snap = game(combine(), 0);
    snap.sections.remove("finances");
    snap.sections.remove("vehicles");
    assert_eq!(lines(&snap, Lang::Fr), Lines { activity: None, place: some("Le Mechet"), weather: some("Octobre, jour 3 · pluie, 11 °C") });
    edit(&mut snap, "farm", |s| s.data["weather"] = json!({"type": "RAIN"}));
    assert_eq!(lines(&snap, Lang::Fr).weather, some("Octobre, jour 3 · pluie"));
    edit(&mut snap, "farm", |s| s.data["weather"] = json!({"type": "VOLCANO", "temperature": -0.3}));
    assert_eq!(lines(&snap, Lang::Fr).weather, some("Octobre, jour 3 · 0 °C"));
    edit(&mut snap, "farm", |s| {
        s.data = json!({"money": 1.0});
        s.game_time = Value::Null;
    });
    assert_eq!(lines(&snap, Lang::Fr), Lines::default());
    let p = presence(&snap, &on(Lang::Fr), None, 0).unwrap();
    let sent = serde_json::to_value(p.activity()).unwrap();
    assert_eq!(sent.as_object().unwrap().keys().collect::<Vec<_>>(), ["buttons"]);
    // une seule des deux secondes lignes : elle reste, sans alterner avec du vide
    let mut snap = game(json!([{"entered": true, "brand": "", "name": ""}]), 0);
    edit(&mut snap, "farm", |s| s.game_time = Value::Null);
    edit(&mut snap, "farm", |s| s.data["weather"] = Value::Null);
    assert_eq!(lines(&snap, Lang::Fr).activity, None, "au volant d'une machine sans nom");
    assert_eq!(presence(&snap, &on(Lang::Fr), None, 1).unwrap().state, some("Le Mechet · 371 h sur la partie"));
}

#[test]
fn texts_from_the_game_are_bounded() {
    let long = lines(&game(json!([{"fullName": "🚜".repeat(300), "entered": true}]), 0), Lang::Fr).activity.unwrap();
    assert!(length(&long) <= 128 && length(&long) > 120 && long.ends_with('…'), "{long}");
    assert_eq!(line("a\nb\u{0}\t c"), some("a b c"));
    assert_eq!((line("x"), line(" "), line("xy")), (None, None, some("xy")));
    assert_eq!(line(&"é".repeat(128)), Some("é".repeat(128)));
    let mut snap = game(json!([]), 0);
    edit(&mut snap, "farm", |s| s.data["savegame"]["map"] = "M".repeat(500).into());
    assert!(lines(&snap, Lang::Fr).place.unwrap().ends_with("· 371 h sur la partie"));
}

#[test]
fn second_button_and_refused_links() {
    let second = |label: &str, url: &str| buttons(Lang::Fr, &Discord { enabled: true, hide_second: false, label: label.into(), url: url.into() })[1].clone();
    let own = |label: &str, url: &str| (label.to_string(), url.to_string());
    let help = own("Aide et idées", HELP_URL);
    assert_eq!(second(" Ma chaîne ", " https://example.com/x "), own("Ma chaîne", "https://example.com/x"));
    assert_eq!(second("Ma chaîne", ""), help);
    assert_eq!(second("", "https://example.com"), help);
    assert_eq!(second(&"x".repeat(33), "https://example.com"), help);
    for bad in ["http://example.com", "javascript:alert(1)", "example.com", "https://", "https:///x", "https://a b.com", "https://localhost", "file:///C:/x", "HTTPS//example.com"] {
        assert_eq!(second("Ma chaîne", bad), help, "{bad}");
    }
    let url = |n: usize| format!("https://example.com/{}", "a".repeat(n - 20));
    assert!(url_ok(&url(512)) && !url_ok(&url(513)));
    assert!(label_ok(&"x".repeat(32)) && !label_ok("  "));
    assert_eq!(buttons(Lang::Fr, &Discord { hide_second: true, ..Default::default() }).len(), 1);
    for lang in Lang::ALL {
        assert!(buttons(lang, &Discord::default()).iter().all(|(label, url)| label_ok(label) && url_ok(url)), "{lang:?}");
    }
}

#[test]
fn the_timer_counts_since_the_savegame_was_loaded() {
    let elapsed = |s: &Section| s.modified.duration_since(UNIX_EPOCH).unwrap().as_millis() as i64 - session_start(s).unwrap();
    let mut farm = section(json!({"sessionTimeMs": 1207291.0}), 0);
    assert_eq!(elapsed(&farm), 3832 * 1000, "1 h 03 min 52 s, pauses comprises");
    farm.session = "20261231235959-1-1".into();
    farm.wall = "2027-01-01T00:00:09".into();
    assert_eq!(elapsed(&farm), 10_000);
    farm.session = "20280228235959-1-1".into();
    farm.wall = "2028-03-01T00:00:00".into();
    assert_eq!(elapsed(&farm), 86_401_000, "année bissextile");
    farm.session = String::new();
    assert_eq!(elapsed(&farm), 1_207_291, "mod sans identifiant de session");
    farm.data = json!({});
    assert_eq!(session_start(&farm), None);
}

// --- sauvegarde -------------------------------------------------------------------------------------------------------------

fn from_save(lang: Lang) -> Settings {
    Settings { source: Source::Save, ..on(lang) }
}

/// La partie de `game`, lue dans une sauvegarde vieille de trois heures.
fn saved() -> Snapshot {
    Snapshot { save: Some(Arc::default()), ..game(combine(), 3 * 3600) }
}

#[test]
fn a_savegame_shows_only_the_map_the_hours_and_the_date() {
    let sent = |lang, turn| serde_json::to_value(save_presence(&saved(), &from_save(lang), Some(1_700_000_000_000), turn).unwrap().activity()).unwrap();
    assert_eq!(
        sent(Lang::Fr, 0),
        json!({
            "details": "Le Mechet",
            "state": "371 h sur la partie",
            "timestamps": {"start": 1_700_000_000_000i64},
            "buttons": [
                {"label": "Découvrir Almanach", "url": "https://github.com/DEV-Velris/Almanach"},
                {"label": "Aide et idées", "url": "https://discord.gg/gsAmzJgNsu"},
            ],
        })
    );
    assert_eq!((&sent(Lang::Fr, 1)["state"], &sent(Lang::En, 1)["state"]), (&json!("Octobre, jour 3"), &json!("October, day 3")));
    assert_eq!((&sent(Lang::En, 0)["state"], &sent(Lang::Pl, 0)["state"]), (&json!("371 h on this savegame"), &json!("371 h w tej grze")));
}

#[test]
fn unknown_values_of_a_savegame_are_left_out() {
    let state = |snap: &Snapshot, turn| save_presence(snap, &from_save(Lang::Fr), Some(5), turn).unwrap().state;
    let mut snap = saved();
    snap.sections.remove("finances");
    assert_eq!((state(&snap, 0), state(&snap, 1)), (some("Octobre, jour 3"), some("Octobre, jour 3")));
    let mut snap = saved();
    edit(&mut snap, "farm", |s| s.game_time = Value::Null);
    assert_eq!((state(&snap, 0), state(&snap, 1)), (some("371 h sur la partie"), some("371 h sur la partie")));
    snap.sections.remove("finances");
    edit(&mut snap, "farm", |s| s.data["savegame"]["map"] = "".into());
    assert_eq!(save_lines(&snap, Lang::Fr), Lines::default());
    let sent = serde_json::to_value(save_presence(&snap, &from_save(Lang::Fr), Some(5), 0).unwrap().activity()).unwrap();
    assert_eq!(sent.as_object().unwrap().keys().collect::<Vec<_>>(), ["buttons", "timestamps"]);
}

/// Les heures jouées viennent vraiment du fichier de la sauvegarde.
#[test]
fn real_savegame_fills_every_line_if_available() {
    let Some(snap) = crate::save::tests::real_snapshot(Lang::En, false, false) else { return };
    let got = save_lines(&snap, Lang::En);
    assert!(got.activity.is_some() && got.place == some("371 h on this savegame"), "{got:?}");
    assert!(got.weather.as_ref().is_some_and(|w| w.contains(", day ") && !w.contains('·')), "{got:?}");
}

#[test]
fn a_savegame_is_shown_only_while_the_game_runs() {
    let (running, looks) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let (r, l) = (running.clone(), looks.clone());
    let mut watch = GameWatch::new(Box::new(move || {
        l.fetch_add(1, Ordering::Relaxed);
        r.load(Ordering::Relaxed)
    }));
    let base = Instant::now();
    // le début affiché à cette seconde ; None = rien
    let mut at = |snap: &Snapshot, cfg: &Settings, t: u64| watch.presence(snap, cfg, base + Duration::from_secs(t), t as i64 * 1000, 0).map(|p| p.start.unwrap());
    let (snap, cfg) = (saved(), from_save(Lang::Fr));
    let none = Snapshot { save: Some(Arc::default()), ..Default::default() };

    // option coupée ou mode mod : on ne regarde même pas
    assert_eq!(at(&snap, &Settings { source: Source::Save, ..Default::default() }, 0), None);
    assert_eq!(at(&game(combine(), 0), &on(Lang::Fr), 1), None);
    assert_eq!(looks.load(Ordering::Relaxed), 0);

    assert_eq!(at(&snap, &cfg, 10), None, "jeu fermé");
    running.store(true, Ordering::Relaxed);
    assert_eq!(at(&snap, &cfg, 24), None, "pas regardé avant 15 s");
    assert_eq!(at(&snap, &cfg, 25), Some(25_000));
    assert_eq!(at(&none, &cfg, 30), None, "aucune sauvegarde chargée");
    assert_eq!(at(&Snapshot::default(), &cfg, 31), None);
    assert_eq!(at(&game(combine(), 0), &cfg, 32), None, "restes du mod juste après le changement de source");
    assert_eq!(at(&snap, &cfg, 60), Some(25_000), "autre sauvegarde, même session de jeu");
    running.store(false, Ordering::Relaxed);
    assert_eq!(at(&snap, &cfg, 75), None, "jeu fermé");
    running.store(true, Ordering::Relaxed);
    assert_eq!(at(&snap, &cfg, 90), Some(90_000), "jeu relancé");
    assert_eq!(looks.load(Ordering::Relaxed), 5);
    // passage par le mod, puis retour : l'affichage s'efface et le chronomètre repart
    assert_eq!(at(&snap, &on(Lang::Fr), 91), None);
    assert_eq!(at(&snap, &cfg, 92), None);
    assert_eq!(at(&snap, &cfg, 105), Some(105_000));
}

// --- rythme -----------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Fake {
    /// (seconde, contenu ; None = effacé)
    log: Vec<(u64, Option<String>)>,
    now: u64,
    absent: bool,
    dead: bool,
    /// secondes que prend un envoi
    slow: u64,
}

struct Seat<'a>(&'a mut Fake, &'a Cell<u64>);

impl Client for Seat<'_> {
    fn show(&mut self, p: &Presence) -> bool {
        self.0.log.push((self.1.get(), p.details.clone()));
        self.1.set(self.1.get() + self.0.slow);
        self.0.dead = false;
        !self.0.absent
    }
    fn clear(&mut self) {
        self.0.log.push((self.1.get(), None));
    }
    fn alive(&mut self) -> bool {
        !self.0.dead
    }
}

/// Un tour par seconde jusqu'à `until`, avec ce contenu.
fn run(pacer: &mut Pacer, fake: &mut Fake, base: Instant, until: u64, want: impl Fn(u64) -> Option<&'static str>) {
    while fake.now < until {
        let now = Cell::new(fake.now);
        let p = want(fake.now).map(|t| Presence { details: some(t), state: None, start: None, buttons: vec![] });
        pacer.step(&|| base + Duration::from_secs(now.get()), p, &mut Seat(fake, &now));
        fake.now = now.get() + 1;
    }
}

fn log(entries: &[(u64, &str)]) -> Vec<(u64, Option<String>)> {
    entries.iter().map(|(t, s)| (*t, (!s.is_empty()).then(|| s.to_string()))).collect()
}

#[test]
fn only_changes_are_sent_and_never_too_often() {
    let (mut pacer, mut fake, base) = (Pacer::default(), Fake::default(), Instant::now());
    // change à 5, 8 et 40 s : le second changement attend, celui de 5 s n'est jamais envoyé
    run(&mut pacer, &mut fake, base, 100, |t| Some(match t { 0..5 => "a", 5..8 => "b", 8..40 => "c", _ => "d" }));
    assert_eq!(fake.log, log(&[(0, "a"), (15, "c"), (40, "d")]));
    // l'effacement n'attend pas, n'est fait qu'une fois, et le retour respecte l'écart
    fake.log.clear();
    run(&mut pacer, &mut fake, base, 101, |_| Some("e"));
    run(&mut pacer, &mut fake, base, 104, |_| None);
    run(&mut pacer, &mut fake, base, 130, |_| Some("e"));
    assert_eq!(fake.log, log(&[(100, "e"), (101, ""), (115, "e")]));
}

#[test]
fn a_slow_discord_does_not_shorten_the_spacing() {
    let (mut pacer, mut fake) = (Pacer::default(), Fake { slow: 4, ..Default::default() });
    run(&mut pacer, &mut fake, Instant::now(), 45, |t| Some(if t / 5 % 2 == 0 { "a" } else { "b" }));
    let times: Vec<u64> = fake.log.iter().map(|l| l.0).collect();
    assert!(times.len() >= 2 && times.windows(2).all(|w| w[1] - w[0] >= 15 + 4), "{times:?}");
}

#[test]
fn missing_or_restarted_discord_is_retried_calmly() {
    let (mut pacer, mut fake, base) = (Pacer::default(), Fake { absent: true, ..Default::default() }, Instant::now());
    run(&mut pacer, &mut fake, base, 460, |_| Some("a"));
    assert_eq!(fake.log.iter().map(|l| l.0).collect::<Vec<_>>(), [0, 15, 45, 105, 225, 345]);
    fake.absent = false;
    run(&mut pacer, &mut fake, base, 600, |_| Some("a"));
    assert_eq!(fake.log.len(), 7, "revenu : un seul envoi");
    // relancé pendant que rien ne change : la même activité est remise
    fake.dead = true;
    run(&mut pacer, &mut fake, base, 650, |_| Some("a"));
    assert_eq!(fake.log.last(), Some(&(600, some("a"))));
    assert_eq!(fake.log.len(), 8);
    // rien d'affiché : rien à effacer
    let (mut pacer, mut fake) = (Pacer::default(), Fake { absent: true, ..Default::default() });
    run(&mut pacer, &mut fake, base, 5, |t| (t == 0).then_some("a"));
    assert_eq!(fake.log.len(), 1);
}

// --- tuyau, avec un faux Discord sur une vraie connexion --------------------------------------------------------------------

fn receive(s: &mut Stream) -> Option<(u32, Value)> {
    let mut head = [0u8; 8];
    s.read_exact(&mut head).ok()?;
    let word = |r: std::ops::Range<usize>| u32::from_le_bytes(head[r].try_into().unwrap());
    let mut body = vec![0u8; word(4..8) as usize];
    s.read_exact(&mut body).ok()?;
    Some((word(0..4), serde_json::from_slice(&body).unwrap()))
}

fn answer(s: &mut Stream, op: u32, body: &str) {
    let mut out = [op.to_le_bytes(), (body.len() as u32).to_le_bytes()].concat();
    out.extend(body.as_bytes());
    let _ = s.write_all(&out);
}

/// Un tuyau relié à un faux Discord ; chaque message qu'il reçoit arrive aussi au test.
fn pipe(patience: u64, mut discord: impl FnMut(&mut Stream, u32) + Send + 'static) -> (Pipe, mpsc::Receiver<(u32, Value)>) {
    let (ours, mut theirs) = Stream::pair().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while let Some((op, message)) = receive(&mut theirs) {
            let _ = tx.send((op, message));
            discord(&mut theirs, op);
        }
    });
    let mut ours = Some(ours);
    (Pipe::new(Box::new(move || ours.take()), Duration::from_millis(patience)), rx)
}

#[test]
fn talks_to_discord_then_clears_and_leaves() {
    let (mut pipe, seen) = pipe(3000, |s, op| match op {
        0 => answer(s, 1, r#"{"cmd":"DISPATCH","evt":"READY"}"#),
        1 => {
            answer(s, 3, r#"{"ping":1}"#);
            answer(s, 1, r#"{"cmd":"SET_ACTIVITY","evt":null}"#);
        }
        _ => {}
    });
    let p = presence(&game(combine(), 0), &on(Lang::Fr), Some(5), 0).unwrap();
    assert!(pipe.show(&p) && pipe.alive());
    pipe.clear();
    assert!(!pipe.alive());
    drop(pipe);
    let got: Vec<(u32, Value)> = seen.iter().collect();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [0, 1, 4, 1, 4, 2], "bonjour, activité, réponse au ping, effacement, réponse au ping, au revoir");
    assert_eq!(got[0].1, json!({"v": 1, "client_id": "1587395559461752874"}));
    assert_eq!(got[1].1["args"]["activity"], serde_json::to_value(p.activity()).unwrap());
    assert_eq!(got[3].1["args"]["activity"], Value::Null);
}

#[test]
fn a_silent_closed_or_rude_discord_is_dropped_quickly() {
    let p = Presence { details: some("ab"), state: None, start: None, buttons: vec![] };
    let fails = |mut pipe: Pipe| {
        let start = Instant::now();
        assert!(!pipe.show(&p));
        assert!(!pipe.alive() && start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        pipe.clear(); // sans connexion : ne fait rien
    };
    fails(pipe(200, |_, _| {}).0);
    fails(pipe(200, |s, op| if op == 0 { answer(s, 1, "{}") }).0);
    fails(pipe(200, |s, _| drop(s.shutdown(std::net::Shutdown::Both))).0);
    fails(pipe(200, |s, _| answer(s, 2, r#"{"code":4000,"message":"Invalid Client ID"}"#)).0);
    fails(pipe(200, |s, _| drop(s.write_all(&[1, 0, 0, 0, 255, 255, 255, 255]))).0);
    fails(Pipe::new(Box::new(|| None), Duration::from_millis(200)));
}
