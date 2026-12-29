//! Discord Rich Presence, en option : la partie en cours sur le profil Discord du joueur. Almanach ne parle qu'au client Discord de ce PC,
//! par son tuyau local ; c'est Discord qui publie. Trois étages : le contenu (`lines`, `presence`), le rythme (`Pacer`), le tuyau (`Pipe`).
use crate::data::{self, Section, Shared, Snapshot};
use crate::i18n::{fmt_dec, fmt_int, tr, trf};
use crate::settings::{Discord, Lang, Settings, Source};
use discord_rich_presence::activity::{Activity, Button, Timestamps};
use discord_rich_presence::{error::Error, DiscordIpc};
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Identifiant public de l'application « Almanach » chez Discord.
const APP_ID: &str = "1587395559461752874";
const HOME_URL: &str = "https://github.com/DEV-Velris/Almanach";
const HELP_URL: &str = "https://discord.gg/gsAmzJgNsu";
/// Limites de Discord.
const TEXT_MAX: usize = 128;
const LABEL_MAX: usize = 32;
const URL_MAX: usize = 512;
/// La seconde ligne change de contenu à ce rythme.
const TURN: Duration = Duration::from_secs(30);
/// Écart minimal entre deux envois.
const SPACING: Duration = Duration::from_secs(15);
/// Discord absent : nouvel essai après `SPACING`, puis de plus en plus tard jusqu'à cette durée.
const RETRY_MAX: Duration = Duration::from_secs(120);
/// Attente maximale d'une réponse de Discord.
const PATIENCE: Duration = Duration::from_secs(5);

// --- contenu ----------------------------------------------------------------------------------------------------------------

/// Ce que Discord affiche. Aucune image, aucun montant, aucun nom de joueur.
#[derive(Clone, PartialEq, Debug)]
pub struct Presence {
    details: Option<String>,
    state: Option<String>,
    /// début de la session, en millisecondes Unix
    start: Option<i64>,
    /// (texte, adresse)
    buttons: Vec<(String, String)>,
}

impl Presence {
    fn activity(&self) -> Activity<'_> {
        let mut a = Activity::new().buttons(self.buttons.iter().map(|(label, url)| Button::new(label.as_str(), url.as_str())).collect());
        if let Some(t) = &self.details {
            a = a.details(t.as_str());
        }
        if let Some(t) = &self.state {
            a = a.state(t.as_str());
        }
        if let Some(ms) = self.start {
            a = a.timestamps(Timestamps::new().start(ms));
        }
        a
    }
}

/// Les textes possibles ; ce que l'export ne dit pas est absent.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Lines {
    pub activity: Option<String>,
    pub place: Option<String>,
    pub weather: Option<String>,
}

/// Longueur comptée comme Discord (JavaScript) : en unités UTF-16.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Un texte prêt à envoyer : sans retour à la ligne, 2 à 128 caractères.
fn line(text: &str) -> Option<String> {
    let mut out = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if length(&out) > TEXT_MAX {
        while length(&out) >= TEXT_MAX {
            out.pop();
        }
        out.truncate(out.trim_end().len());
        out.push('…');
    }
    (out.chars().count() >= 2).then_some(out)
}

/// Le mois d'une période du jeu : la première est mars.
fn month(lang: Lang, period: i64) -> Option<&'static str> {
    const MONTHS: [&str; 12] = [
        "discord.march", "discord.april", "discord.may", "discord.june", "discord.july", "discord.august", "discord.september", "discord.october", "discord.november",
        "discord.december", "discord.january", "discord.february",
    ];
    MONTHS.get(usize::try_from(period - 1).ok()?).map(|key| tr(lang, key))
}

fn driving(lang: Lang, machine: &str) -> Option<String> {
    if machine.trim().is_empty() {
        return None;
    }
    line(&trf(lang, "discord.driving", &[("vehicle", &machine.trim())]))
}

fn place(lang: Lang, map: &str, minutes: Option<f64>) -> Option<String> {
    let hours = minutes.map(|m| (m / 60.0).floor()).filter(|h| *h >= 1.0).map(|h| trf(lang, "discord.hours", &[("n", &fmt_int(lang, h))]));
    // un nom de carte très long ne doit pas pousser les heures hors de la ligne
    let map: String = map.trim().chars().take(60).collect();
    let parts: Vec<String> = [Some(map).filter(|m| !m.is_empty()), hours].into_iter().flatten().collect();
    line(&parts.join(" · "))
}

fn date_and_weather(lang: Lang, period: i64, day: i64, kind: &str, temperature: Option<f64>) -> Option<String> {
    let date = month(lang, period).map(|m| if day >= 1 { trf(lang, "discord.date", &[("month", &m), ("day", &day)]) } else { m.to_string() });
    let known = ["SUN", "PARTIALLY_CLOUDY", "CLOUDY", "RAIN", "SNOW", "HAIL", "FOG"].contains(&kind);
    let sky = known.then(|| crate::pages::farm::weather(lang, kind).0.to_lowercase());
    // « + 0.0 » : −0,3 s'écrit « 0 », pas « -0 »
    let degrees = temperature.map(|t| format!("{} °C", fmt_dec(lang, t.round() + 0.0, 0)));
    let weather: Vec<String> = [sky, degrees].into_iter().flatten().collect();
    let parts: Vec<String> = [date, Some(weather.join(", ")).filter(|w| !w.is_empty())].into_iter().flatten().collect();
    line(&parts.join(" · "))
}

/// La machine du joueur. `entered` vient de `getIsEntered`, vrai seulement pour le joueur de ce PC (`getIsControlled` le serait pour
/// tous). Au moindre doute (section absente, pas de ferme, plusieurs machines), rien plutôt que la machine d'un autre.
fn what_the_player_does(snap: &Snapshot, lang: Lang) -> Option<String> {
    let vehicles = snap.data("vehicles").as_array()?;
    let has_farm = snap.data("farm").get("mp").and_then(|mp| mp.get("hasFarm")).and_then(Value::as_bool).unwrap_or(true);
    if !has_farm {
        return None;
    }
    let mut mine = vehicles.iter().filter(|v| data::b(v, "entered"));
    match (mine.next(), mine.next()) {
        (None, _) => line(tr(lang, "discord.on_foot")),
        (Some(v), None) => match data::s(v, "fullName") {
            "" => driving(lang, &format!("{} {}", data::s(v, "brand"), data::s(v, "name"))),
            name => driving(lang, name),
        },
        _ => None,
    }
}

/// Les textes de la partie lue.
pub fn lines(snap: &Snapshot, lang: Lang) -> Lines {
    let farm = snap.data("farm");
    let number = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64);
    let played = snap.data("finances").pointer("/stats/statistics/playTime").and_then(|p| number(p, "total"));
    let time = snap.sections.get("farm").map(|s| &s.game_time).unwrap_or(&Value::Null);
    let weather = farm.get("weather").unwrap_or(&Value::Null);
    Lines {
        activity: what_the_player_does(snap, lang),
        place: place(lang, farm.get("savegame").map_or("", |sg| data::s(sg, "map")), played),
        weather: date_and_weather(lang, data::f(time, "period") as i64, data::f(time, "dayInPeriod") as i64, data::s(weather, "type"), number(weather, "temperature")),
    }
}

/// Un exemple pour l'aperçu, quand aucune partie n'est lue.
pub fn example(lang: Lang) -> Lines {
    Lines { activity: driving(lang, "Claas Lexion"), place: place(lang, "Riverbend Springs", Some(120.0 * 60.0)), weather: date_and_weather(lang, 8, 3, "RAIN", Some(11.0)) }
}

/// Une sauvegarde est chargée, d'où qu'elle vienne (dossier, zip, serveur).
pub fn save_loaded(snap: &Snapshot) -> bool {
    snap.save.is_some() && snap.sections.contains_key("farm")
}

/// L'affichage réduit d'une sauvegarde : la carte, puis les heures en alternance avec la date. Ni machine ni météo : elles datent de la
/// dernière sauvegarde du jeu.
fn reduced(lang: Lang, map: &str, minutes: Option<f64>, period: i64, day: i64) -> Lines {
    Lines { activity: line(map), place: place(lang, "", minutes), weather: date_and_weather(lang, period, day, "", None) }
}

/// Les textes de la sauvegarde lue.
pub fn save_lines(snap: &Snapshot, lang: Lang) -> Lines {
    let map = snap.data("farm").get("savegame").map_or("", |sg| data::s(sg, "map"));
    let played = snap.data("finances").pointer("/stats/statistics/playTime/total").and_then(Value::as_f64);
    let time = snap.sections.get("farm").map(|s| &s.game_time).unwrap_or(&Value::Null);
    reduced(lang, map, played, data::f(time, "period") as i64, data::f(time, "dayInPeriod") as i64)
}

/// L'exemple de l'aperçu quand la source est une sauvegarde qui n'est pas encore lue.
pub fn save_example(lang: Lang) -> Lines {
    reduced(lang, "Riverbend Springs", Some(120.0 * 60.0), 8, 3)
}

pub fn label_ok(label: &str) -> bool {
    (1..=LABEL_MAX).contains(&length(label.trim())) && !label.trim().chars().any(char::is_control)
}

pub fn url_ok(url: &str) -> bool {
    let url = url.trim();
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    length(url) <= URL_MAX && host.starts_with(char::is_alphanumeric) && host.contains('.') && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Les boutons (texte, adresse) : Almanach, puis celui du joueur s'il a rempli correctement les deux champs, sinon l'aide.
pub fn buttons(lang: Lang, cfg: &Discord) -> Vec<(String, String)> {
    let mut out = vec![(tr(lang, "discord.button_home").to_string(), HOME_URL.to_string())];
    if !cfg.hide_second {
        out.push(if label_ok(&cfg.label) && url_ok(&cfg.url) {
            (cfg.label.trim().to_string(), cfg.url.trim().to_string())
        } else {
            (tr(lang, "discord.button_help").to_string(), HELP_URL.to_string())
        });
    }
    out
}

/// L'affichage du mod est-il choisi ? (option active et source = mod)
fn mod_chosen(snap: &Snapshot, settings: &Settings) -> bool {
    settings.discord.enabled && settings.source == Source::Mod && snap.save.is_none()
}

/// Ce qu'il faut afficher avec le mod quand il écrit ; `None` = rien (option coupée, autre source, données figées).
/// `turn` : numéro du tour de l'alternance.
fn presence(snap: &Snapshot, settings: &Settings, start: Option<i64>, turn: u64) -> Option<Presence> {
    (mod_chosen(snap, settings) && snap.connected()).then(|| mod_presence(snap, settings, start, turn))
}

fn mod_presence(snap: &Snapshot, settings: &Settings, start: Option<i64>, turn: u64) -> Presence {
    let Lines { activity, place, weather } = lines(snap, settings.lang);
    let state = if turn % 2 == 0 { place.or(weather) } else { weather.or(place) };
    Presence { details: activity, state, start, buttons: buttons(settings.lang, &settings.discord) }
}

/// La même chose quand la source est une sauvegarde. `game` : depuis quand le jeu est vu sur ce PC (ms Unix) ; `None` = il ne tourne pas.
fn save_presence(snap: &Snapshot, settings: &Settings, game: Option<i64>, turn: u64) -> Option<Presence> {
    if !settings.discord.enabled || settings.source == Source::Mod || !save_loaded(snap) {
        return None;
    }
    let start = Some(game?);
    let Lines { activity, place, weather } = save_lines(snap, settings.lang);
    let state = if turn % 2 == 0 { place.or(weather) } else { weather.or(place) };
    Some(Presence { details: activity, state, start, buttons: buttons(settings.lang, &settings.discord) })
}

/// Secondes d'une date « AAAAMMJJhhmmss » (les séparateurs sont ignorés), sans fuseau : ne sert qu'à des différences.
fn seconds(date: &str) -> Option<i64> {
    let digits: Vec<i64> = date.chars().filter_map(|c| c.to_digit(10)).map(i64::from).collect();
    if digits.len() != 14 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| digits[r].iter().fold(0, |a, d| a * 10 + d);
    let (month, day) = (n(4..6), n(6..8));
    // jours depuis une origine fixe, l'année commençant en mars
    let year = n(0..4) - i64::from(month <= 2);
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * ((month + 9) % 12) + 2) / 5 + day;
    Some(days * 86_400 + n(8..10) * 3600 + n(10..12) * 60 + n(12..14))
}

/// Début de la session (ms Unix), pauses comprises : l'identifiant de session porte l'heure du chargement, à la même horloge que `wall`.
/// Mod plus ancien : l'horloge de la partie, qui s'arrête pendant les pauses.
fn session_start(farm: &Section) -> Option<i64> {
    let modified = farm.modified.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64;
    let loaded = farm.session.split('-').next().and_then(seconds);
    let since_load = seconds(&farm.wall).zip(loaded).map(|(now, then)| (now - then) * 1000).filter(|ms| (0..7 * 86_400_000).contains(ms));
    let elapsed = since_load.or_else(|| farm.data.get("sessionTimeMs").and_then(Value::as_f64).filter(|ms| *ms >= 0.0).map(|ms| ms as i64))?;
    Some(modified - elapsed)
}

// --- jeu --------------------------------------------------------------------------------------------------------------------

/// Le jeu tourne-t-il sur ce PC ? Regardé au plus toutes les `SPACING`, et seulement quand l'affichage réduit en a besoin.
struct GameWatch {
    running: Box<dyn FnMut() -> bool + Send>,
    checked: Option<Instant>,
    /// depuis quand il est vu (ms Unix)
    since: Option<i64>,
}

impl GameWatch {
    fn new(running: Box<dyn FnMut() -> bool + Send>) -> Self {
        Self { running, checked: None, since: None }
    }

    /// Depuis quand le jeu est vu. `now` et `unix` : la même heure, à deux horloges.
    fn since(&mut self, now: Instant, unix: i64) -> Option<i64> {
        if self.checked.map_or(true, |t| now.duration_since(t) >= SPACING) {
            self.checked = Some(now);
            self.since = if (self.running)() { self.since.or(Some(unix)) } else { None };
        }
        self.since
    }

    /// Plus besoin de le savoir : le jeu a pu être relancé entre-temps, le chronomètre repartira de zéro.
    fn forget(&mut self) {
        self.since = None;
    }

    /// Ce qu'il faut afficher avec une sauvegarde. Le jeu reste suivi pendant qu'on en change : le chronomètre continue.
    fn presence(&mut self, snap: &Snapshot, settings: &Settings, now: Instant, unix: i64, turn: u64) -> Option<Presence> {
        if !settings.discord.enabled || settings.source == Source::Mod {
            self.forget();
            return None;
        }
        let game = self.since(now, unix);
        save_presence(snap, settings, game, turn)
    }
}

/// En pause, le mod n'écrit plus : l'affichage reste tant que le jeu tourne, avec les dernières données reçues. Il faut les avoir
/// vues en direct depuis que le jeu tourne, sinon on montrerait une partie d'un autre jour.
struct Hold {
    game: GameWatch,
    live: bool,
}

impl Hold {
    fn new(running: Box<dyn FnMut() -> bool + Send>) -> Self {
        Self { game: GameWatch::new(running), live: false }
    }

    fn presence(&mut self, snap: &Snapshot, settings: &Settings, start: Option<i64>, now: Instant, unix: i64, turn: u64) -> Option<Presence> {
        if let Some(shown) = presence(snap, settings, start, turn) {
            // la prochaine pause regardera la liste des processus sans attendre
            (self.live, self.game.checked, self.game.since) = (true, None, None);
            return Some(shown);
        }
        self.live = self.live && mod_chosen(snap, settings) && self.game.since(now, unix).is_some();
        self.live.then(|| mod_presence(snap, settings, start, turn))
    }
}

#[cfg(windows)]
fn game_running() -> bool {
    use std::ffi::c_void;
    const GAME: &str = "FarmingSimulator2025Game.exe";
    const SNAP_PROCESS: u32 = 2;
    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        id: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        name: [u16; 260],
    }
    // la taille de PROCESSENTRY32W, que Windows vérifie
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<ProcessEntry>() == 568);
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
        fn Process32FirstW(list: *mut c_void, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(list: *mut c_void, entry: *mut ProcessEntry) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    let mut entry = ProcessEntry { size: std::mem::size_of::<ProcessEntry>() as u32, usage: 0, id: 0, heap: 0, module: 0, threads: 0, parent: 0, priority: 0, flags: 0, name: [0; 260] };
    // SAFETY: `entry` a la forme et la taille attendues ; la liste n'est lue que si elle est valide, puis fermée une seule fois.
    unsafe {
        let list = CreateToolhelp32Snapshot(SNAP_PROCESS, 0);
        if list as isize == -1 {
            return false;
        }
        let mut found = false;
        let mut more = Process32FirstW(list, &mut entry) != 0;
        while more && !found {
            let end = entry.name.iter().position(|c| *c == 0).unwrap_or(entry.name.len());
            found = String::from_utf16_lossy(&entry.name[..end]).eq_ignore_ascii_case(GAME);
            more = Process32NextW(list, &mut entry) != 0;
        }
        CloseHandle(list);
        found
    }
}

#[cfg(not(windows))]
fn game_running() -> bool {
    false
}

// --- rythme -----------------------------------------------------------------------------------------------------------------

/// Celui qui parle à Discord. Après un échec, il est déconnecté (Discord efface alors l'activité de lui-même).
trait Client {
    fn show(&mut self, p: &Presence) -> bool;
    fn clear(&mut self);
    /// La connexion tient-elle toujours ? Ne bloque pas.
    fn alive(&mut self) -> bool;
}

/// N'envoie que ce qui change, à `SPACING` d'écart au moins, et espace les essais quand Discord ne répond pas.
#[derive(Default)]
struct Pacer {
    shown: Option<Presence>,
    last: Option<Instant>,
    failures: u32,
}

impl Pacer {
    fn step(&mut self, clock: &dyn Fn() -> Instant, want: Option<Presence>, client: &mut dyn Client) {
        let Some(want) = want else {
            if self.shown.take().is_some() {
                client.clear();
            }
            return;
        };
        if self.shown.is_some() && !client.alive() {
            self.shown = None; // Discord a été fermé ou relancé
        }
        let wait = (SPACING * (1 << self.failures.saturating_sub(1).min(4))).min(RETRY_MAX);
        if self.shown.as_ref() == Some(&want) || self.last.is_some_and(|t| clock().duration_since(t) < wait) {
            return;
        }
        let sent = client.show(&want);
        // l'heure d'après : un Discord lent a pu prendre plusieurs secondes
        self.last = Some(clock());
        self.failures = if sent { 0 } else { self.failures.saturating_add(1) };
        self.shown = sent.then_some(want);
    }
}

/// Le fil de la présence. Il relit les données chaque seconde sans dépendre de l'affichage : une fenêtre réduite n'y change rien.
pub fn spawn(snap: Shared, settings: Arc<RwLock<Settings>>) {
    std::thread::spawn(move || {
        let (mut pacer, mut pipe) = (Pacer::default(), Pipe::new(Box::new(open_pipe), PATIENCE));
        let mut game = GameWatch::new(Box::new(game_running));
        let mut hold = Hold::new(Box::new(game_running));
        let begun = Instant::now();
        // le début de session est retenu : recalculé à chaque lecture, il bougerait d'une seconde et serait renvoyé pour rien
        let mut session: Option<(u64, Option<i64>)> = None;
        loop {
            let cfg = settings.read().unwrap().clone();
            let turn = begun.elapsed().as_secs() / TURN.as_secs();
            let unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
            let reduced = game.presence(&snap.read().unwrap().clone(), &cfg, Instant::now(), unix, turn);
            let want = if reduced.is_some() {
                reduced
            } else if cfg.discord.enabled {
                let snap = snap.read().unwrap().clone();
                if let Some(farm) = snap.sections.get("farm").filter(|_| session.map(|s| s.0) != Some(snap.epoch)) {
                    session = Some((snap.epoch, session_start(farm)));
                }
                hold.presence(&snap, &cfg, session.and_then(|s| s.1), Instant::now(), unix, turn)
            } else {
                None
            };
            pacer.step(&Instant::now, want, &mut pipe);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

// --- tuyau ------------------------------------------------------------------------------------------------------------------

#[cfg(windows)]
type Stream = std::fs::File;
/// Linux : seulement pour les tests, avec un faux Discord au bout.
#[cfg(not(windows))]
type Stream = std::os::unix::net::UnixStream;

#[cfg(windows)]
fn open_pipe() -> Option<Stream> {
    use std::os::windows::fs::OpenOptionsExt;
    // celui qui tient le tuyau peut savoir qui nous sommes, pas agir à notre place
    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
    (0..10).find_map(|i| std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok())
}

#[cfg(not(windows))]
fn open_pipe() -> Option<Stream> {
    None
}

/// Nombre d'octets prêts à lire, sans attendre ; une erreur si l'autre bout est fermé.
#[cfg(windows)]
fn waiting(stream: &Stream) -> std::io::Result<usize> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;
    #[link(name = "kernel32")]
    extern "system" {
        fn PeekNamedPipe(pipe: *mut c_void, buffer: *mut c_void, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
    }
    let mut available = 0u32;
    // SAFETY: le handle vit aussi longtemps que `stream` ; les pointeurs nuls sont permis, seul `available` est écrit.
    let ok = unsafe { PeekNamedPipe(stream.as_raw_handle().cast(), null_mut(), 0, null_mut(), &mut available, null_mut()) };
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(available as usize) }
}

#[cfg(not(windows))]
fn waiting(stream: &Stream) -> std::io::Result<usize> {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn recv(fd: i32, buffer: *mut std::ffi::c_void, size: usize, flags: i32) -> isize;
    }
    const PEEK_DONT_WAIT: i32 = 0x02 | 0x40;
    let mut buffer = [0u8; 4096];
    // SAFETY: la taille donnée est celle du tampon.
    match unsafe { recv(stream.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), PEEK_DONT_WAIT) } {
        0 => Err(ErrorKind::BrokenPipe.into()),
        n if n > 0 => Ok(n as usize),
        _ => match std::io::Error::last_os_error() {
            e if e.kind() == ErrorKind::WouldBlock => Ok(0),
            e => Err(e),
        },
    }
}

/// Le client de la bibliothèque attend une réponse sans limite : un Discord muet garderait ce fil pour toujours, et l'activité avec.
/// Celui-ci reprend ses messages, avec une lecture qui abandonne après `patience`.
struct Pipe {
    open: Box<dyn FnMut() -> Option<Stream> + Send>,
    stream: Option<Stream>,
    patience: Duration,
}

impl Pipe {
    fn new(open: Box<dyn FnMut() -> Option<Stream> + Send>, patience: Duration) -> Self {
        Self { open, stream: None, patience }
    }

    /// Attend la réponse à un message. Un refus de Discord en est une : renvoyer le même contenu n'y changerait rien.
    fn reply(&mut self) -> Result<(), Error> {
        for _ in 0..16 {
            match self.recv()? {
                (1, _) => return Ok(()),
                (2, _) => return Err(Error::NotConnected),
                (3, ping) => self.send(ping, 4)?,
                _ => {}
            }
        }
        Err(Error::NotConnected)
    }

    fn try_show(&mut self, p: &Presence) -> Result<(), Error> {
        if self.stream.is_none() {
            self.connect()?;
        }
        self.set_activity(p.activity())?;
        self.reply()
    }
}

impl Client for Pipe {
    fn show(&mut self, p: &Presence) -> bool {
        let sent = self.try_show(p).is_ok();
        if !sent {
            self.stream = None;
        }
        sent
    }

    fn clear(&mut self) {
        if self.stream.is_some() && self.clear_activity().is_ok() {
            let _ = self.reply();
        }
        // la fermeture efface aussi l'activité, si le message n'est pas passé
        let _ = self.close();
    }

    fn alive(&mut self) -> bool {
        self.stream.as_ref().is_some_and(|s| waiting(s).is_ok())
    }
}

impl DiscordIpc for Pipe {
    fn get_client_id(&self) -> &str {
        APP_ID
    }

    fn connect_ipc(&mut self) -> Result<(), Error> {
        self.stream = (self.open)();
        self.stream.as_ref().map(|_| ()).ok_or(Error::IPCConnectionFailed)
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.stream.as_mut().ok_or(Error::NotConnected)?.write_all(data).map_err(Error::WriteError)
    }

    fn read(&mut self, buffer: &mut [u8]) -> Result<(), Error> {
        let stream = self.stream.as_mut().ok_or(Error::NotConnected)?;
        let deadline = Instant::now() + self.patience;
        let mut got = 0;
        while got < buffer.len() {
            let ready = waiting(stream).map_err(Error::ReadError)?;
            if ready > 0 {
                let end = buffer.len().min(got + ready);
                match stream.read(&mut buffer[got..end]).map_err(Error::ReadError)? {
                    0 => return Err(Error::ReadError(ErrorKind::UnexpectedEof.into())),
                    n => got += n,
                }
            } else if Instant::now() >= deadline {
                return Err(Error::ReadError(ErrorKind::TimedOut.into()));
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Ok(())
    }

    /// Celle de la bibliothèque réserve la taille annoncée sans la vérifier.
    fn recv(&mut self) -> Result<(u32, Value), Error> {
        let mut head = [0u8; 8];
        self.read(&mut head)?;
        let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let size = word(4) as usize;
        if size > 1 << 20 {
            return Err(Error::DecodeHeader);
        }
        let mut body = vec![0u8; size];
        self.read(&mut body)?;
        Ok((word(0), serde_json::from_slice(&body).map_err(|_| Error::JsonParseResponse)?))
    }

    fn close(&mut self) -> Result<(), Error> {
        let _ = self.send(serde_json::json!({}), 2);
        self.stream = None;
        Ok(())
    }
}

#[cfg(test)]
#[path = "discord_test.rs"]
mod tests;
