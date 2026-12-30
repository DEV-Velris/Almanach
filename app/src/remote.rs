//! Sauvegarde d'un serveur, lue en SFTP, FTPS ou FTP. Lecture seule : rien ici n'envoie, ne supprime ni ne renomme quoi que ce soit.
//! Trois étages : l'adresse et l'interface de transport (ici), les transports (`sftp.rs`, `ftp.rs`), le suivi (`link.rs`).
//!
//! Le serveur n'est pas fiable : ses noms sont triés, ses tailles ne sont pas crues, ses messages ne sont jamais montrés.
mod ftp;
pub mod link;
mod sftp;

use crate::i18n::{tr, trf};
use crate::save::{fingerprint, Problem};
use crate::secret::Password;
use crate::settings::{Lang, Protocol, Server};
use std::net::{IpAddr, Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Entrées d'un dossier : un hébergeur en a quelques dizaines.
const MAX_ENTRIES: usize = 2000;
/// Taille d'une liste reçue, en octets : `MAX_ENTRIES` noms tiennent largement dedans.
const MAX_LISTING: usize = 1024 * 1024;

// --- adresse ------------------------------------------------------------------------------------------------------------------

impl Protocol {
    pub const ALL: [Protocol; 3] = [Protocol::Sftp, Protocol::Ftps, Protocol::Ftp];

    pub fn name(self) -> &'static str {
        match self {
            Protocol::Sftp => "SFTP",
            Protocol::Ftps => "FTPS",
            Protocol::Ftp => "FTP",
        }
    }

    pub fn default_port(self) -> u16 {
        if self == Protocol::Sftp { 22 } else { 21 }
    }
}

fn printable(text: &str, max: usize) -> bool {
    text.len() <= max && !text.chars().any(char::is_control)
}

impl Server {
    /// Hôte et compte sont saisis.
    pub fn ready(&self) -> bool {
        !self.host.is_empty() && !self.user.is_empty()
    }

    pub fn port(&self) -> u16 {
        if self.port == 0 { self.protocol.default_port() } else { self.port }
    }

    /// Ce à quoi le mot de passe est lié : protocole, compte, hôte et port.
    pub fn target(&self) -> String {
        format!("Almanach:{}://{}@{}:{}", self.protocol.name().to_lowercase(), self.user, self.host, self.port())
    }

    /// Ce qui demande une autre connexion quand il change.
    pub fn identity(&self) -> String {
        format!("{}\n{}", self.target(), self.folder)
    }

    /// Sous quel nom la clé acceptée de cette machine est retenue.
    pub fn key_id(&self) -> String {
        fingerprint(&["clé", &self.host, &self.port().to_string()])
    }

    /// Début du nom de la base d'historique : une par serveur et par emplacement, sans hôte ni compte lisibles.
    pub fn history_base(&self) -> String {
        format!("serveur-{}", fingerprint(&[&self.host, &self.port().to_string(), &self.user, &self.folder, &self.slot.to_string()]))
    }

    /// Clé du texte qui dit ce qui ne va pas dans la saisie. Refait à la connexion : `settings.json` a pu être modifié à la main.
    pub fn mistake(&self) -> Option<&'static str> {
        let named = self.host.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)) && self.host.len() <= 253;
        if self.host.is_empty() || !(named || self.host.parse::<IpAddr>().is_ok()) {
            Some("server.bad_host")
        } else if self.user.is_empty() || !printable(&self.user, 256) {
            Some("server.bad_user")
        } else if !printable(&self.folder, 512) || self.folder.split('/').any(|part| part == "..") {
            Some("server.bad_folder")
        } else {
            None
        }
    }

    /// Dossier de départ, ou un emplacement dedans.
    fn dir(&self, slot: Option<u32>) -> String {
        match (self.folder.trim_end_matches('/'), slot) {
            (_, Some(slot)) => self.inside(&slot_name(slot)),
            ("", None) if self.folder.is_empty() => ".".into(),
            ("", None) => "/".into(),
            (folder, None) => folder.into(),
        }
    }

    /// Un dossier du dossier de départ. `name` vient d'Almanach, ou d'un nom reçu au format exact (`slot_of`, `copy_of`).
    fn inside(&self, name: &str) -> String {
        if self.folder.is_empty() { name.into() } else { format!("{}/{name}", self.folder.trim_end_matches('/')) }
    }
}

/// « sftp://hote:2022/ » ou « hote:2022 », comme les hébergeurs l'écrivent : (hôte, port écrit avec lui). Le protocole choisi reste.
pub fn split_host(text: &str) -> (String, Option<u16>) {
    let text = text.trim();
    let text = ["sftp://", "ftps://", "ftp://"].iter().find_map(|p| text.get(..p.len()).filter(|t| t.eq_ignore_ascii_case(p)).map(|_| &text[p.len()..])).unwrap_or(text);
    let text = text.trim_end_matches('/').to_lowercase();
    match text.rsplit_once(':') {
        // une adresse IPv6 a plusieurs « : »
        Some((host, port)) if !host.contains(':') => match port.parse() {
            Ok(port) => (host.into(), Some(port)),
            Err(_) => (text, None),
        },
        _ => (text, None),
    }
}

/// Dossier de départ : « / » partout, ni doublon ni « . ». Le « / » du début compte.
pub fn tidy_folder(text: &str) -> String {
    let text = text.trim().replace('\\', "/");
    let parts: Vec<&str> = text.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != ".").collect();
    format!("{}{}", if text.starts_with('/') { "/" } else { "" }, parts.join("/"))
}

pub fn slot_name(slot: u32) -> String {
    format!("savegame{slot}")
}

/// Le numéro d'un dossier `savegameN`, écrit exactement comme le jeu l'écrit : le nom reçu ne sert plus ensuite.
fn slot_of(name: &str) -> Option<u32> {
    name.strip_prefix("savegame")?.parse().ok().filter(|n| *n > 0 && slot_name(*n) == name)
}

/// Où le jeu copie la sauvegarde précédente à chaque enregistrement.
const COPIES: &str = "savegameBackup";

/// L'emplacement d'une copie « savegameN_backupAAAA-MM-JJ_HH-MM », format exact seulement : un tel nom ne contient rien de dangereux, et
/// l'ordre alphabétique est celui du temps.
fn copy_of(name: &str) -> Option<u32> {
    let (slot, date) = name.split_once("_backup")?;
    let shape = b"0000-00-00_00-00";
    let exact = date.len() == shape.len() && date.bytes().zip(shape).all(|(c, s)| if *s == b'0' { c.is_ascii_digit() } else { c == *s });
    let within = |at: std::ops::Range<usize>, low: u32, high: u32| date[at].parse().is_ok_and(|n: u32| (low..=high).contains(&n));
    slot_of(slot).filter(|_| exact && within(5..7, 1, 12) && within(8..10, 1, 31) && within(11..13, 0, 23) && within(14..16, 0, 59))
}

/// Un nom de fichier reçu du serveur, sans rien qui puisse changer de dossier ou glisser une commande FTP.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && name != "." && !name.contains("..") && !name.contains(['/', '\\', ':']) && printable(name, 255)
}

// --- interface de transport ---------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    File,
    Dir,
    /// lien symbolique, tuyau, ou type que le serveur ne dit pas : jamais suivi
    Other,
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: String,
    kind: Kind,
    size: Option<u64>,
    modified: Option<SystemTime>,
    /// la date telle que le serveur l'écrit, quand elle ne donne pas une heure sûre : ne sert qu'à voir un changement
    raw: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Lost,
    Timeout,
    /// absent, ou accès refusé
    Gone,
    TooMany,
    /// réponse incompréhensible
    Odd,
}

type Reply<T> = Result<T, Fault>;

/// Tout ce qu'Almanach sait demander à un serveur.
trait Transport: Send {
    /// Le contenu d'un dossier : `MAX_ENTRIES` au plus, seulement des noms sûrs.
    fn list(&mut self, dir: &str) -> Reply<Vec<Entry>>;
    /// Date et taille d'un fichier ordinaire ; `None` s'il est absent ou si c'est autre chose.
    fn stamp(&mut self, dir: &str, name: &str) -> Reply<Option<Entry>>;
    /// Contenu d'un fichier vu par `list`. S'arrête à `max + 1` octets, quelle que soit la taille annoncée.
    fn read(&mut self, dir: &str, file: &Entry, max: u64) -> Reply<Vec<u8>>;
    /// Laisse passer un peu de temps sans perdre la connexion.
    fn idle(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// Garde les entrées sûres d'une liste. Un nom douteux est ignoré : le reste du dossier se lit quand même.
fn sorted(mut entries: Vec<Entry>) -> Reply<Vec<Entry>> {
    if entries.len() > MAX_ENTRIES {
        return Err(Fault::TooMany);
    }
    entries.retain(|e| safe_name(&e.name));
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

// --- problèmes ----------------------------------------------------------------------------------------------------------------

/// Ce qui empêche de lire le serveur. Rien de ce que le serveur écrit n'y entre, ni l'hôte, ni le compte : ces textes vont dans le
/// diagnostic. (Les empreintes viennent d'un calcul d'Almanach.)
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    BadAddress,
    NoHost,
    Unreachable,
    Timeout,
    Lost,
    Odd,
    /// clé jamais vue : (empreinte)
    NewKey(String),
    /// ce n'est pas la clé acceptée : (empreinte reçue)
    ChangedKey(String),
    Refused,
    /// coupé pendant l'envoi du mot de passe : peut-être refusé
    LoginCut,
    /// ni mot de passe ni question simple : clé SSH, second facteur…
    NoPasswordLogin,
    NoSftp,
    NoTls,
    Certificate,
    NoFolder,
    NoSaves,
    TooMany,
    SaveGone,
    Changing,
    /// une copie est affichée, et `savegameBackup` ne se lit plus
    Copies,
    Save(Problem),
}

impl From<Fault> for Trouble {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Lost => Trouble::Lost,
            Fault::Timeout => Trouble::Timeout,
            Fault::Gone => Trouble::SaveGone,
            Fault::TooMany => Trouble::TooMany,
            Fault::Odd => Trouble::Odd,
        }
    }
}

impl Trouble {
    pub fn text(&self, lang: Lang) -> String {
        let key = match self {
            Trouble::BadAddress => "server.trouble_address",
            Trouble::NoHost => "server.trouble_no_host",
            Trouble::Unreachable => "server.trouble_unreachable",
            Trouble::Timeout => "server.trouble_timeout",
            Trouble::Lost => "server.trouble_lost",
            Trouble::Odd => "server.trouble_odd",
            Trouble::NewKey(_) => "server.trouble_new_key",
            Trouble::ChangedKey(_) => "server.trouble_changed_key",
            Trouble::Refused => "server.trouble_refused",
            Trouble::LoginCut => "server.trouble_login_cut",
            Trouble::NoPasswordLogin => "server.trouble_no_password_login",
            Trouble::NoSftp => "server.trouble_no_sftp",
            Trouble::NoTls => "server.trouble_no_tls",
            Trouble::Certificate => "server.trouble_certificate",
            Trouble::NoFolder => "server.trouble_no_folder",
            Trouble::NoSaves => "server.trouble_no_saves",
            Trouble::TooMany => return trf(lang, "server.trouble_too_many", &[("n", &MAX_ENTRIES)]),
            Trouble::SaveGone => "server.trouble_save_gone",
            Trouble::Changing => "server.trouble_changing",
            Trouble::Copies => "server.trouble_copies",
            Trouble::Save(problem) => return problem.text(lang),
        };
        tr(lang, key).into()
    }

    /// Recommencer tout seul ne servirait à rien, ou ferait bannir le joueur : on attend qu'il agisse.
    fn stops(&self) -> bool {
        !matches!(self, Trouble::NoHost | Trouble::Unreachable | Trouble::Timeout | Trouble::Lost | Trouble::Odd | Trouble::SaveGone | Trouble::Changing | Trouble::Copies | Trouble::Save(_))
    }
}

// --- délais et arrêt ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// pour joindre le serveur
    pub connect: Duration,
    /// sans un octet reçu
    pub idle: Duration,
    /// pour une connexion ou une lecture entière
    pub total: Duration,
    /// pour toutes les couches du terrain d'un tour, regardé entre deux couches : la suite attend le tour suivant
    pub layers: Duration,
    /// entre deux regards sur la date de la sauvegarde
    pub poll: Duration,
    /// le jeu écrit ses fichiers un par un : temps sans changement avant de lire
    pub quiet: Duration,
    /// premier nouvel essai après une coupure ; doublé à chaque échec, jusqu'à `retry_max`
    pub retry: Duration,
    pub retry_max: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        let s = Duration::from_secs;
        Self { connect: s(15), idle: s(20), total: s(180), layers: s(600), poll: s(60), quiet: s(5), retry: s(15), retry_max: s(600) }
    }
}

/// De quoi interrompre un travail réseau depuis un autre fil : en fermant ses connexions, même au milieu d'une lecture bloquante.
struct Stop {
    off: AtomicBool,
    until: Mutex<Option<Instant>>,
    control: Mutex<Option<TcpStream>>,
    data: Mutex<Option<TcpStream>>,
}

impl Stop {
    fn new() -> Arc<Self> {
        let stop = Arc::new(Self { off: AtomicBool::new(false), until: Mutex::default(), control: Mutex::default(), data: Mutex::default() });
        let watched = Arc::downgrade(&stop);
        // un serveur qui envoie un octet de temps en temps n'atteint jamais le délai d'inactivité : le délai total est tenu d'ici
        std::thread::spawn(move || {
            while let Some(stop) = watched.upgrade() {
                if stop.stopped() || stop.late() {
                    stop.hang_up();
                }
                if stop.stopped() {
                    return;
                }
                drop(stop);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        stop
    }

    fn cancel(&self) {
        self.off.store(true, Ordering::SeqCst);
        self.hang_up();
    }

    fn stopped(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }

    /// Donne `time` au travail qui commence ; `None` : plus rien en cours.
    fn allow(&self, time: Option<Duration>) {
        *self.until.lock().unwrap() = time.map(|t| Instant::now() + t);
    }

    fn late(&self) -> bool {
        self.until.lock().unwrap().is_some_and(|t| Instant::now() >= t)
    }

    fn hang_up(&self) {
        for socket in [&self.control, &self.data] {
            if let Some(s) = socket.lock().unwrap().take() {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
    }

    /// Retient une copie de la connexion, qui la garde ouverte : `release` avant de la fermer normalement.
    fn hold(&self, control: bool, stream: &TcpStream) -> std::io::Result<()> {
        let copy = stream.try_clone()?;
        *if control { &self.control } else { &self.data }.lock().unwrap() = Some(copy);
        if self.stopped() {
            self.hang_up(); // arrêté entre-temps
        }
        Ok(())
    }

    fn release(&self, control: bool) {
        *if control { &self.control } else { &self.data }.lock().unwrap() = None;
    }
}

/// Joint le serveur, délais posés. La recherche du nom se fait dans un autre fil : Windows ne permet pas d'en borner la durée.
fn dial(server: &Server, timing: &Timing, stop: &Stop) -> Result<TcpStream, Trouble> {
    let deadline = Instant::now() + timing.connect;
    let (tx, rx) = mpsc::channel();
    let address = (server.host.clone(), server.port());
    std::thread::spawn(move || tx.send(address.to_socket_addrs().map(|found| found.take(4).collect::<Vec<_>>()).unwrap_or_default()));
    let found = rx.recv_timeout(timing.connect).map_err(|_| Trouble::Timeout)?;
    let mut trouble = Trouble::NoHost;
    for (i, address) in found.iter().enumerate() {
        let left = deadline.saturating_duration_since(Instant::now()) / (found.len() - i) as u32;
        if stop.stopped() || left.is_zero() {
            return Err(Trouble::Timeout);
        }
        match TcpStream::connect_timeout(address, left) {
            Ok(stream) => {
                let ready = set_delays(&stream, timing).and_then(|_| stop.hold(true, &stream));
                return ready.map(|_| stream).map_err(|_| Trouble::Lost);
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => trouble = Trouble::Timeout,
            Err(_) => trouble = Trouble::Unreachable,
        }
    }
    Err(trouble)
}

fn set_delays(stream: &TcpStream, timing: &Timing) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(timing.idle))?;
    stream.set_write_timeout(Some(timing.idle))
}

/// Ouvre une connexion. Le protocole est celui choisi par le joueur : jamais un autre à sa place.
/// `trusted` : l'empreinte acceptée pour ce serveur (SFTP).
fn open(server: &Server, password: &Password, trusted: Option<&str>, timing: &Timing, stop: &Arc<Stop>) -> Result<Box<dyn Transport>, Trouble> {
    if server.mistake().is_some() || !printable(password.expose(), crate::secret::MAX_PASSWORD) {
        return Err(Trouble::BadAddress);
    }
    match server.protocol {
        Protocol::Sftp => Ok(Box::new(sftp::Sftp::open(server, password, trusted, timing, stop)?)),
        Protocol::Ftps => Ok(Box::new(ftp::Ftp::open(server, password, Some(ftp::public_roots()), timing, stop)?)),
        Protocol::Ftp => Ok(Box::new(ftp::Ftp::open(server, password, None, timing, stop)?)),
    }
}

#[cfg(test)]
#[path = "remote_test.rs"]
pub mod tests;
