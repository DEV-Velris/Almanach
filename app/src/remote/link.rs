//! Le suivi d'un serveur, dans son propre fil : connexion, liste des sauvegardes, puis la date de la sauvegarde choisie toutes les
//! minutes et ses fichiers quand elle change. Le lecteur (`save::Follower`) y prend ce qui est prêt, sans jamais attendre.
//!
//! Chez certains hébergeurs, `savegameN` ne suit pas la partie alors que `savegameBackup` reçoit une copie à chaque enregistrement. La
//! copie la plus récente est lue si la date de son fichier est strictement plus récente que celle de `savegameN`, ou s'il est absent.
use super::{copy_of, open, slot_of, Entry, Fault, Kind, Stop, Timing, Transport, Trouble, COPIES};
use crate::save::{career_summary, Content, Problem, Status, CAREER, MAX_FILE, WANTED};
use crate::secret::{self, vault, Password};
use crate::settings::Server;
use crate::soil::{Layers, LAYERS, MAX_LAYER, MAX_LAYERS};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Total téléchargé pour une sauvegarde (une vraie fait quelques Mo).
const MAX_TOTAL: usize = 64 * 1024 * 1024;
/// Essais de lire les couches d'une version avant de la montrer sans elles. Ce qui est déjà reçu n'est pas redemandé.
const LAYER_TRIES: u32 = 4;
/// Sauvegardes montrées, et celles dont le nom et la carte sont lus.
const MAX_SAVES: usize = 50;
const MAX_NAMED: usize = 10;
const MAX_CAREER: u64 = 2 * 1024 * 1024;
/// Copies regardées par emplacement, de la plus récente à la plus ancienne : la dernière peut être en cours d'écriture ou abîmée.
const MAX_COPIES: usize = 3;
/// Échecs de suite en listant les copies avant de ne plus les demander, jusqu'à « Actualiser » : un serveur qui coupe la connexion à cet
/// endroit reste lisible comme avant.
const MAX_COPY_FAULTS: u32 = 2;
/// Pas des attentes : temps de réaction à une demande du joueur.
const STEP: Duration = Duration::from_millis(100);

/// Une sauvegarde trouvée sur le serveur.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub slot: u32,
    pub name: String,
    pub map: String,
    /// « AAAA-MM-JJ », écrite par le jeu
    pub date: String,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Step {
    /// adresse ou compte pas encore saisis
    #[default]
    NoAddress,
    NeedPassword,
    Connecting,
    /// l'empreinte est dans `trouble`
    AskKey,
    ChooseSave,
    Following,
    /// nouvel essai plus tard
    Retrying,
    /// rien ne se passera sans le joueur
    Stopped,
}

/// L'état de la connexion, pour l'interface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerView {
    pub step: Step,
    pub trouble: Option<Trouble>,
    /// la plus récente en premier
    pub saves: Vec<Found>,
    /// dernière fois que le serveur a répondu sans problème
    pub checked: Option<SystemTime>,
    /// le mot de passe n'a pas pu être confié à Windows
    pub not_kept: bool,
}

impl ServerView {
    /// Tant qu'aucune sauvegarde n'est affichée.
    pub fn status(&self) -> Status {
        match self.step {
            Step::AskKey => Status::NoPath,
            _ if self.trouble.is_some() => Status::Failed,
            Step::NoAddress | Step::NeedPassword | Step::ChooseSave => Status::NoPath,
            Step::Connecting | Step::Following => Status::Reading,
            Step::Retrying | Step::Stopped => Status::Failed,
        }
    }
}

/// Une demande du joueur. Un mot de passe porte le nom de son serveur : il ne peut pas partir vers un autre. Le retenir ou non se
/// décide à part (`secret::allow`, `secret::forget`) : le joueur peut changer d'avis avant que le serveur l'accepte.
#[derive(Debug)]
pub enum Order {
    Connect { target: String, password: Password },
    Refresh,
    /// serveur oublié ou remplacé : les demandes pas encore lues ne valent plus rien
    Forget,
}

type Opener = Arc<dyn Fn(&Server, &Password, Option<&str>, &Timing, &Arc<Stop>) -> Result<Box<dyn Transport>, Trouble> + Send + Sync>;

/// La boîte aux lettres entre l'interface et le suivi.
#[derive(Clone)]
pub struct Remote {
    orders: Arc<Mutex<Vec<Order>>>,
    timing: Timing,
    opener: Opener,
}

impl Default for Remote {
    fn default() -> Self {
        Self::with(Timing::default(), Arc::new(open))
    }
}

impl Remote {
    pub(super) fn with(timing: Timing, opener: Opener) -> Self {
        Self { orders: Arc::default(), timing, opener }
    }

    pub fn send(&self, order: Order) {
        let mut orders = self.orders.lock().unwrap();
        match order {
            Order::Forget => orders.clear(),
            order => orders.push(order),
        }
    }
}

/// Ce que le fil du réseau et le lecteur se partagent.
#[derive(Default)]
struct Desk {
    slot: u32,
    /// change à chaque nouveau choix de sauvegarde, même pour revenir au précédent
    choice: u64,
    trusted: Option<String>,
    /// le lecteur sait se servir des couches du terrain (la carte est sur ce PC)
    layers: bool,
    /// mot de passe tout juste saisi
    typed: Option<Password>,
    refresh: bool,
    view: ServerView,
    ready: Option<(u64, Content)>,
}

/// Une connexion suivie. L'abandonner l'arrête, même au milieu d'un téléchargement.
pub struct Link {
    identity: String,
    target: String,
    desk: Arc<Mutex<Desk>>,
    stop: Arc<Stop>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Link {
    pub fn start(server: &Server, trusted: Option<&String>, remote: &Remote) -> Self {
        let view = ServerView { step: Step::Connecting, ..Default::default() };
        let desk = Arc::new(Mutex::new(Desk { slot: server.slot, trusted: trusted.cloned(), view, ..Default::default() }));
        let stop = Stop::new();
        let worker = Worker::new(server, &desk, &stop, remote);
        std::thread::spawn(move || worker.run());
        Self { identity: server.identity(), target: server.target(), desk, stop }
    }

    pub fn serves(&self, server: &Server) -> bool {
        self.identity == server.identity()
    }

    /// Transmet le choix de sauvegarde, la clé acceptée et les demandes du joueur.
    pub fn sync(&self, server: &Server, trusted: Option<&String>, remote: &Remote) {
        let mut desk = self.desk.lock().unwrap();
        if desk.slot != server.slot {
            (desk.slot, desk.choice, desk.ready) = (server.slot, desk.choice + 1, None);
        }
        if desk.trusted.as_ref() != trusted {
            desk.trusted = trusted.cloned();
        }
        let mut orders = remote.orders.lock().unwrap();
        for order in std::mem::take(&mut *orders) {
            match order {
                Order::Refresh => desk.refresh = true,
                Order::Connect { target, password } if target == self.target => desk.typed = Some(password),
                // pour le serveur que les réglages désigneront au tour suivant ; un plus ancien est oublié
                other => *orders = vec![other],
            }
        }
    }

    /// Faut-il aussi télécharger les couches du terrain ?
    pub fn want_layers(&self, wanted: bool) {
        self.desk.lock().unwrap().layers = wanted;
    }

    pub fn view(&self) -> ServerView {
        self.desk.lock().unwrap().view.clone()
    }

    /// La sauvegarde choisie, si une version complète vient d'arriver.
    pub fn take(&self) -> Option<Content> {
        let mut desk = self.desk.lock().unwrap();
        let ready = desk.ready.take();
        ready.filter(|(choice, _)| *choice == desk.choice).map(|(_, content)| content)
    }
}

/// Un dossier du serveur qui contient une sauvegarde.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    dir: String,
    copy: bool,
}

/// Ce que le dossier de départ contient : seulement de vrais dossiers, un lien n'y est pas.
struct Root {
    slots: Vec<u32>,
    /// `savegameBackup` y est
    copies: bool,
}

/// `a` est strictement plus récent que `b`, d'après la date des fichiers. Sans date sûre : non. `b` absent : oui.
pub(super) fn newer(a: &Entry, b: Option<&Entry>) -> bool {
    b.map_or(true, |b| matches!((a.modified, b.modified), (Some(a), Some(b)) if a > b))
}

/// La version de la sauvegarde déjà transmise.
struct Seen {
    choice: u64,
    place: Place,
    stamp: Entry,
    listing: Vec<Entry>,
    /// transmise avec ses couches, ou après avoir renoncé à les lire
    layers: bool,
    /// revue une fois après la lecture : le jeu n'a rien écrit de plus
    settled: bool,
}

/// Une version illisible : pas la peine de la télécharger encore avant `next`.
struct Refusal {
    choice: u64,
    stamp: Entry,
    trouble: Trouble,
    failures: u32,
    next: Instant,
}

/// Une couche du terrain déjà téléchargée, et d'où elle vient.
struct Kept {
    choice: u64,
    place: Place,
    entry: Entry,
    bytes: Arc<Vec<u8>>,
}

impl Kept {
    /// C'est le fichier que `place` contient : même dossier, même date et même taille. Une copie de secours change de dossier à chaque
    /// enregistrement : une autre copie convient aussi, si la date est sûre. Jamais entre `savegameN` et une copie : le serveur a pu
    /// dater la copie d'avant de la seconde où le jeu écrit la suivante.
    fn serves(&self, place: &Place, entry: &Entry) -> bool {
        self.entry == *entry && (self.place == *place || (self.place.copy && place.copy && entry.modified.is_some()))
    }
}

struct Worker {
    server: Server,
    desk: Arc<Mutex<Desk>>,
    stop: Arc<Stop>,
    timing: Timing,
    opener: Opener,
    /// mot de passe pas (encore) confié à Windows
    kept: Option<Password>,
    /// mot de passe saisi que le serveur n'a pas encore accepté
    pending: Option<Password>,
    seen: Option<Seen>,
    /// par dossier : une copie abîmée n'empêche pas de lire la précédente
    refused: HashMap<String, Refusal>,
    /// échecs de suite en listant `savegameBackup`
    copy_faults: u32,
    /// noms et cartes déjà lus, avec la date de leur fichier
    named: HashMap<u32, (Entry, Found)>,
    /// couches déjà téléchargées pour ce choix de sauvegarde : seules celles dont la date ou la taille change le sont de nouveau
    kept_layers: HashMap<&'static str, Kept>,
    /// (choix, version, essais) : des couches trop longues à recevoir ne doivent pas empêcher de suivre la ferme
    layer_tries: Option<(u64, Entry, u32)>,
    /// échecs de suite : chacun éloigne l'essai suivant
    failures: u32,
    /// lectures de suite d'une sauvegarde qui change : pareil, pour ne pas la télécharger sans fin
    changing: u32,
}

/// Fin d'une session.
enum End {
    /// le joueur a changé quelque chose : tout de suite
    Again,
    /// une connexion qui marchait est tombée, ce qui est courant : une fois sans délai et sans le dire
    Dropped,
    Failed(Trouble),
}

impl Worker {
    fn new(server: &Server, desk: &Arc<Mutex<Desk>>, stop: &Arc<Stop>, remote: &Remote) -> Self {
        Self { server: server.clone(), desk: desk.clone(), stop: stop.clone(), timing: remote.timing, opener: remote.opener.clone(), kept: None, pending: None, seen: None, refused: HashMap::new(), copy_faults: 0, named: HashMap::new(), kept_layers: HashMap::new(), layer_tries: None, failures: 0, changing: 0 }
    }

    fn show(&self, change: impl FnOnce(&mut ServerView)) {
        change(&mut self.desk.lock().unwrap().view);
    }

    fn delay(&self, first: Duration, failures: u32) -> Duration {
        (first * 2u32.pow(failures.min(10))).min(self.timing.retry_max)
    }

    /// Attend `time` (sans fin si `None`), ou que `wake` soit vrai. Faux si tout est arrêté.
    fn wait(&self, time: Option<Duration>, wake: impl Fn(&Desk) -> bool) -> bool {
        let start = Instant::now();
        loop {
            if self.stop.stopped() {
                return false;
            }
            if time.is_some_and(|t| start.elapsed() >= t) || wake(&self.desk.lock().unwrap()) {
                return true;
            }
            std::thread::sleep(STEP.min(time.unwrap_or(STEP)));
        }
    }

    /// Le mot de passe à employer, et s'il vient d'être saisi.
    fn password(&mut self) -> Option<(Password, bool)> {
        let typed = self.desk.lock().unwrap().typed.take();
        if let Some(password) = typed.or_else(|| self.pending.take()) {
            return Some((password, true));
        }
        self.kept.clone().or_else(|| vault::read(&self.server.target())).map(|p| (p, false))
    }

    fn run(mut self) {
        while !self.stop.stopped() {
            let refresh = std::mem::take(&mut self.desk.lock().unwrap().refresh);
            if refresh {
                self.copy_faults = 0;
            }
            let Some((password, typed)) = self.password() else {
                self.show(|v| v.step = Step::NeedPassword);
                self.wait(None, |d| d.typed.is_some());
                continue;
            };
            let trusted = self.desk.lock().unwrap().trusted.clone();
            self.show(|v| {
                v.step = Step::Connecting;
                // le joueur vient d'agir : ce qui l'attendait n'est plus d'actualité
                v.trouble = v.trouble.take().filter(|t| !t.stops());
            });
            self.stop.allow(Some(self.timing.total));
            let opened = (self.opener)(&self.server, &password, trusted.as_deref(), &self.timing, &self.stop);
            let end = match opened {
                Ok(mut transport) => {
                    if typed {
                        self.keep(password);
                    }
                    let end = self.session(&mut *transport);
                    drop(transport);
                    end
                }
                Err(trouble) => {
                    // pas encore accepté par le serveur (clé à vérifier, coupure) : il attend ici, sans être écrit nulle part
                    self.pending = typed.then_some(password);
                    End::Failed(trouble)
                }
            };
            self.stop.allow(None);
            self.stop.release(true);
            self.stop.release(false);
            match end {
                End::Again => {}
                End::Dropped => {
                    self.wait(Some(self.timing.retry.min(Duration::from_secs(1))), |_| false);
                }
                End::Failed(trouble) => self.rest_after(trouble, trusted),
            }
        }
    }

    /// Le serveur a accepté ce mot de passe : le confier à Windows si le joueur le veut toujours, ou le garder en mémoire le temps que
    /// l'application est ouverte.
    fn keep(&mut self, password: Password) {
        if self.stop.stopped() {
            return; // connexion abandonnée : une plus récente a pu prendre sa place
        }
        let stored = secret::keep(&self.server.target(), &self.server.user, &password);
        self.kept = (stored != Some(true)).then_some(password);
        self.show(|v| v.not_kept = stored == Some(false));
    }

    fn rest_after(&mut self, trouble: Trouble, trusted: Option<String>) {
        self.show(|v| {
            v.trouble = Some(trouble.clone());
            v.step = match trouble {
                Trouble::NewKey(_) => Step::AskKey,
                Trouble::Refused => Step::NeedPassword,
                _ if trouble.stops() => Step::Stopped,
                _ => Step::Retrying,
            };
        });
        if trouble == Trouble::Refused {
            // il ne resservira pas, même au prochain lancement : des refus répétés feraient bannir le joueur
            (self.kept, self.pending) = (None, None);
            vault::delete(&self.server.target());
            self.wait(None, |d| d.typed.is_some());
        } else if trouble.stops() {
            self.wait(None, |d| d.refresh || d.typed.is_some() || d.trusted != trusted);
        } else {
            let delay = self.delay(self.timing.retry, self.failures);
            self.failures += 1;
            self.wait(Some(delay), |d| d.refresh || d.typed.is_some());
        }
    }

    fn session(&mut self, transport: &mut dyn Transport) -> End {
        let mut worked = false;
        let mut root: Option<Root> = None;
        let mut followed = None;
        loop {
            self.stop.allow(Some(self.timing.total));
            let (slot, choice, layers) = {
                let mut desk = self.desk.lock().unwrap();
                if std::mem::take(&mut desk.refresh) {
                    root = None;
                    self.refused.clear();
                    (self.copy_faults, self.changing) = (0, 0);
                }
                (desk.slot, desk.choice, desk.layers)
            };
            if followed.replace(choice).is_some_and(|before| before != choice) {
                self.changing = 0;
            }
            let result = self.turn(transport, &mut root, slot, choice, layers);
            if self.stop.stopped() {
                return End::Again;
            }
            let pause = match result {
                Ok(()) => {
                    (worked, self.failures, self.changing) = (true, 0, 0);
                    self.show(|v| {
                        v.trouble = None;
                        v.checked = Some(SystemTime::now());
                        v.step = if slot == 0 { Step::ChooseSave } else { Step::Following };
                    });
                    (slot != 0).then_some(self.timing.poll)
                }
                // la connexion marche, c'est la sauvegarde qui ne va pas
                Err(trouble @ (Trouble::SaveGone | Trouble::Changing | Trouble::Copies | Trouble::Save(_))) => {
                    let pause = if trouble == Trouble::Changing {
                        self.changing += 1;
                        self.delay(self.timing.retry, self.changing - 1)
                    } else {
                        self.timing.poll
                    };
                    if trouble == Trouble::SaveGone {
                        root = None;
                    }
                    self.show(|v| (v.trouble, v.step) = (Some(trouble), Step::Retrying));
                    Some(pause)
                }
                Err(Trouble::Lost | Trouble::Timeout) if worked => return End::Dropped,
                Err(trouble) => return End::Failed(trouble),
            };
            self.stop.allow(None);
            let start = Instant::now();
            loop {
                {
                    let desk = self.desk.lock().unwrap();
                    if desk.typed.is_some() {
                        return End::Again;
                    }
                    if desk.refresh || desk.choice != choice || (desk.layers && !layers) {
                        break;
                    }
                }
                if self.stop.stopped() {
                    return End::Again;
                }
                if pause.is_some_and(|p| start.elapsed() >= p) {
                    break;
                }
                transport.idle(STEP.min(pause.unwrap_or(STEP)));
            }
        }
    }

    /// Un tour : la liste des sauvegardes si elle n'est pas à jour, puis celle que le joueur suit.
    fn turn(&mut self, transport: &mut dyn Transport, root: &mut Option<Root>, slot: u32, choice: u64, layers: bool) -> Result<(), Trouble> {
        // la sauvegarde suivie peut revenir (serveur en cours de restauration) : on continue de regarder
        let gone = |trouble| if slot != 0 && matches!(trouble, Trouble::NoFolder | Trouble::NoSaves) { Trouble::SaveGone } else { trouble };
        let now = match root.take() {
            None => self.find(transport).map_err(gone)?,
            // il manque un des deux dossiers à comparer : il a pu apparaître depuis
            Some(seen) if slot != 0 && !(seen.copies && seen.slots.contains(&slot)) => self.root(transport).map_err(gone)?,
            Some(seen) => seen,
        };
        let now = root.insert(now);
        if slot == 0 { Ok(()) } else { self.follow(transport, now, slot, choice, layers) }
    }

    fn root(&self, transport: &mut dyn Transport) -> Result<Root, Trouble> {
        let entries = transport.list(&self.server.dir(None)).map_err(|f| if f == Fault::Gone { Trouble::NoFolder } else { f.into() })?;
        let dirs = || entries.iter().filter(|e| e.kind == Kind::Dir);
        Ok(Root { slots: dirs().filter_map(|e| slot_of(&e.name)).collect(), copies: dirs().any(|e| e.name == COPIES) })
    }

    /// Les dossiers des copies de chaque emplacement, la plus récente d'abord. `None` : elles ne se lisent pas, il y en a peut-être.
    /// `insist` : les demander même après trop d'échecs.
    fn copies(&mut self, transport: &mut dyn Transport, root: &Root, insist: bool) -> Result<Option<HashMap<u32, Vec<String>>>, Trouble> {
        let mut found: HashMap<u32, Vec<String>> = HashMap::new();
        if !root.copies {
            return Ok(Some(found));
        }
        if self.copy_faults >= MAX_COPY_FAULTS && !insist {
            return Ok(None);
        }
        let folder = self.server.inside(COPIES);
        match transport.list(&folder) {
            Ok(entries) => {
                self.copy_faults = 0;
                // une liste est triée par nom, donc par date
                for entry in entries.iter().rev().filter(|e| e.kind == Kind::Dir) {
                    let Some(slot) = copy_of(&entry.name) else { continue };
                    let dirs = found.entry(slot).or_default();
                    if dirs.len() < MAX_COPIES {
                        dirs.push(format!("{folder}/{}", entry.name));
                    }
                }
                Ok(Some(found))
            }
            Err(Fault::Gone) => Ok(None),
            Err(fault) => {
                self.copy_faults += 1;
                if matches!(fault, Fault::Lost | Fault::Timeout) { Err(fault.into()) } else { Ok(None) }
            }
        }
    }

    /// La date de la sauvegarde dans `savegameN`.
    fn own(&self, transport: &mut dyn Transport, root: &Root, slot: u32) -> Result<Option<Entry>, Trouble> {
        if !root.slots.contains(&slot) {
            return Ok(None);
        }
        Ok(transport.stamp(&self.server.dir(Some(slot)), CAREER)?)
    }

    /// La première de ces copies qui contient une sauvegarde, si elle est plus récente que `savegameN` : (rang, date).
    fn ahead(&self, transport: &mut dyn Transport, copies: &[String], own: Option<&Entry>) -> Result<Option<(usize, Entry)>, Trouble> {
        for (i, dir) in copies.iter().enumerate() {
            if let Some(stamp) = transport.stamp(dir, CAREER)? {
                return Ok(newer(&stamp, own).then_some((i, stamp)));
            }
        }
        Ok(None)
    }

    /// Les sauvegardes du serveur : dans un `savegameN` du dossier de départ, ou seulement dans les copies.
    fn find(&mut self, transport: &mut dyn Transport) -> Result<Root, Trouble> {
        let root = self.root(transport)?;
        // illisibles : le reste se choisit quand même
        let copies = self.copies(transport, &root, false)?.unwrap_or_default();
        let mut slots: Vec<u32> = root.slots.iter().chain(copies.keys()).copied().collect();
        slots.sort();
        slots.dedup();
        slots.truncate(MAX_SAVES);
        let mut stamps = Vec::new();
        for slot in slots {
            let own = self.own(transport, &root, slot)?;
            let copies = copies.get(&slot).map_or(&[][..], |c| c);
            if let Some((i, stamp)) = self.ahead(transport, copies, own.as_ref())? {
                stamps.push((slot, copies[i].clone(), stamp));
            } else if let Some(stamp) = own {
                stamps.push((slot, self.server.dir(Some(slot)), stamp));
            }
        }
        if stamps.is_empty() {
            return Err(Trouble::NoSaves);
        }
        stamps.sort_by_key(|(slot, _, stamp)| (std::cmp::Reverse(stamp.modified), *slot));
        let mut saves = Vec::new();
        for (i, (slot, dir, stamp)) in stamps.into_iter().enumerate() {
            let known = self.named.get(&slot).filter(|(seen, _)| *seen == stamp).map(|(_, found)| found.clone());
            let found = match known {
                Some(found) => found,
                None => {
                    let mut found = Found { slot, name: String::new(), map: String::new(), date: String::new(), modified: stamp.modified };
                    if i < MAX_NAMED {
                        // illisible (en cours d'écriture) : le numéro et la date suffisent pour choisir
                        let bytes = match transport.read(&dir, &stamp, MAX_CAREER) {
                            Err(Fault::Gone) => Vec::new(),
                            read => read?,
                        };
                        if let Some((name, map, date)) = career_summary(&bytes[..]) {
                            (found.name, found.map, found.date) = (name, map, date);
                            self.named.insert(slot, (stamp, found.clone()));
                        }
                    }
                    found
                }
            };
            saves.push(found);
        }
        self.show(|v| v.saves = saves);
        Ok(root)
    }

    /// Lit la copie la plus récente si elle est en avance sur `savegameN`, sinon `savegameN`.
    fn follow(&mut self, transport: &mut dyn Transport, root: &mut Root, slot: u32, choice: u64, layers: bool) -> Result<(), Trouble> {
        let own = self.own(transport, root, slot)?;
        if own.is_none() {
            // s'il revient, le dossier de départ dira si c'est un vrai dossier
            root.slots.retain(|s| *s != slot);
        }
        // une copie plus récente que `savegameN` est affichée : ni une liste illisible, ni des copies abîmées n'y font revenir
        let ahead = self.seen.as_ref().is_some_and(|s| s.choice == choice && s.place.copy && newer(&s.stamp, own.as_ref()));
        let listed = self.copies(transport, root, ahead)?;
        if listed.is_none() && ahead {
            *root = self.root(transport).map_err(|t| if t == Trouble::NoFolder { Trouble::SaveGone } else { t })?;
            // sinon `savegameBackup` a été supprimé : il n'y a vraiment plus de copie
            if root.copies {
                return Err(Trouble::Copies);
            }
        }
        let copies = listed.unwrap_or_default().remove(&slot).unwrap_or_default();
        let dir = self.server.dir(Some(slot));
        self.refused.retain(|refused, _| *refused == dir || copies.contains(refused));
        let (mut left, mut damaged) = (&copies[..], None);
        while let Some((i, stamp)) = self.ahead(transport, left, own.as_ref())? {
            match self.version(transport, Place { dir: left[i].clone(), copy: true }, stamp, choice, layers) {
                Err(trouble @ Trouble::Save(_)) => damaged = damaged.or(Some(trouble)),
                Err(Trouble::TooMany) => damaged = damaged.or(Some(Trouble::Save(Problem::NotASave))),
                // supprimée pendant la lecture : le jeu ne garde que les dernières
                Err(Trouble::SaveGone) => return Err(Trouble::Changing),
                done => return done,
            }
            left = &left[i + 1..];
        }
        match (own, damaged) {
            (Some(_), Some(trouble)) if ahead => Err(trouble),
            (Some(stamp), _) => self.version(transport, Place { dir, copy: false }, stamp, choice, layers),
            (None, damaged) => Err(damaged.unwrap_or(Trouble::SaveGone)),
        }
    }

    /// Si cette version n'est pas celle déjà transmise, attend que le jeu ait fini d'écrire, télécharge et transmet.
    /// `layers` : avec ses couches du terrain. La première lecture arrive sans elles, pour montrer la ferme tout de suite ; tout est alors
    /// relu dans un seul dossier, jamais les couches seules.
    fn version(&mut self, transport: &mut dyn Transport, place: Place, stamp: Entry, choice: u64, layers: bool) -> Result<(), Trouble> {
        // une copie de plus de la même sauvegarde n'apprend rien
        let same = |s: &Seen| s.place == place || (s.place.copy && place.copy && s.settled);
        if let Some(seen) = self.seen.as_mut().filter(|s| s.choice == choice && s.stamp == stamp && same(s) && (s.layers || !layers)) {
            // le jeu a pu écrire ses autres fichiers après la lecture : une vérification de plus, au tour suivant
            if seen.settled || transport.list(&place.dir)? == seen.listing {
                seen.settled = true;
                return Ok(());
            }
        }
        if let Some(refused) = self.refused.get(&place.dir).filter(|r| r.choice == choice && r.stamp == stamp && Instant::now() < r.next) {
            return Err(refused.trouble.clone());
        }
        self.kept_layers.retain(|_, kept| layers && kept.choice == choice);
        match self.download(transport, &place, &stamp, layers.then_some(choice)) {
            Ok((content, listing, layers)) => {
                if layers {
                    self.layer_tries = None;
                }
                let mut desk = self.desk.lock().unwrap();
                if desk.choice == choice {
                    desk.ready = Some((choice, content));
                }
                drop(desk);
                self.refused.remove(&place.dir);
                self.seen = Some(Seen { choice, place, stamp, listing, layers, settled: false });
                Ok(())
            }
            Err(trouble @ Trouble::Save(_)) => {
                let failures = self.refused.get(&place.dir).filter(|r| r.choice == choice && r.stamp == stamp).map_or(0, |r| r.failures + 1);
                let next = Instant::now() + self.delay(self.timing.poll, failures);
                self.refused.insert(place.dir, Refusal { choice, stamp, trouble: trouble.clone(), failures, next });
                Err(trouble)
            }
            Err(trouble) => Err(trouble),
        }
    }

    /// Les couches du terrain de cette version. Celles déjà là et inchangées ne sont pas redemandées ; une couche absente, démesurée ou
    /// refusée par le serveur manque, sans plus. `None` : interrompu entre deux couches, parce que c'est trop long ou que le joueur a
    /// demandé autre chose ; la ferme se montre sans elles et la suite vient au tour suivant.
    fn download_layers(&mut self, transport: &mut dyn Transport, place: &Place, stamp: &Entry, listing: &[Entry], choice: u64) -> Result<Option<Layers>, Trouble> {
        let tries = self.layer_tries.take().filter(|(of, version, _)| *of == choice && version == stamp).map_or(0, |t| t.2);
        self.layer_tries = Some((choice, stamp.clone(), tries + 1));
        // celles qui ne servent plus sont oubliées, les autres comptent dans la limite : jamais plus de `MAX_LAYERS` en mémoire
        self.kept_layers.retain(|name, kept| listing.iter().any(|e| e.name == *name && kept.serves(place, e)));
        let mut left = MAX_LAYERS.saturating_sub(self.kept_layers.values().map(|kept| kept.bytes.len() as u64).sum());
        let (start, mut progress, mut whole) = (Instant::now(), false, true);
        for name in LAYERS {
            let max = MAX_LAYER.min(left);
            if self.kept_layers.contains_key(name) || tries >= LAYER_TRIES || max == 0 {
                continue;
            }
            let Some(entry) = listing.iter().find(|e| e.name == name && e.kind == Kind::File && e.size.is_none_or(|s| s <= max)) else { continue };
            let asked = {
                let desk = self.desk.lock().unwrap();
                desk.choice != choice || desk.refresh
            };
            if asked || start.elapsed() >= self.timing.layers {
                // une ligne lente qui avance finira : cet essai ne compte pas
                if asked || progress {
                    self.layer_tries = Some((choice, stamp.clone(), tries));
                }
                whole = false;
                break;
            }
            // le délai est celui d'un fichier : les cultures font 11 Mo ou plus
            self.stop.allow(Some(self.timing.total));
            let max = entry.size.unwrap_or(max);
            let bytes = match transport.read(&place.dir, entry, max) {
                Err(Fault::Gone) => {
                    // le serveur a pu en envoyer une partie avant de refuser
                    left = left.saturating_sub(max);
                    continue;
                }
                read => read?,
            };
            // tout ce qui est reçu compte, même jeté
            left = left.saturating_sub(bytes.len() as u64);
            if entry.size.is_some_and(|s| s != bytes.len() as u64) {
                return Err(Trouble::Changing);
            }
            if bytes.len() as u64 <= max {
                self.kept_layers.insert(name, Kept { choice, place: place.clone(), entry: entry.clone(), bytes: Arc::new(bytes) });
                progress = true;
            }
        }
        self.stop.allow(Some(self.timing.total));
        Ok(whole.then(|| self.kept_layers.iter().map(|(name, kept)| (*name, kept.bytes.clone())).collect()))
    }

    /// Les fichiers de `WANTED`, et les couches si `layers` donne le choix en cours, seulement si rien n'a bougé dans le dossier avant,
    /// pendant et après. Vrai si les couches sont là, ou s'il n'y a plus à les attendre.
    fn download(&mut self, transport: &mut dyn Transport, place: &Place, stamp: &Entry, layers: Option<u64>) -> Result<(Content, Vec<Entry>, bool), Trouble> {
        let dir = place.dir.as_str();
        let mut before = transport.list(dir)?;
        for tries in 0.. {
            transport.idle(self.timing.quiet);
            let now = transport.list(dir)?;
            if now == before {
                break;
            }
            if tries == 5 || self.stop.stopped() {
                return Err(Trouble::Changing);
            }
            before = now;
        }
        let mut files = Vec::new();
        let mut left = MAX_TOTAL;
        for name in WANTED {
            let Some(entry) = before.iter().find(|e| e.name == name && e.kind == Kind::File) else { continue };
            let bytes = transport.read(dir, entry, MAX_FILE).map_err(|f| if f == Fault::Gone { Trouble::Changing } else { f.into() })?;
            // un fichier trop gros s'arrête à la limite : c'est le lecteur qui le refuse
            if bytes.len() as u64 <= MAX_FILE && entry.size.is_some_and(|s| s != bytes.len() as u64) {
                return Err(Trouble::Changing);
            }
            left = left.checked_sub(bytes.len()).ok_or(Trouble::Save(crate::save::Problem::Unreadable(name)))?;
            files.push((name, bytes));
        }
        // refusée avant de demander les couches, bien plus lourdes
        let content = if place.copy { Content::received_copy(files, stamp.modified) } else { Content::received(files, stamp.modified) };
        let content = content.map_err(Trouble::Save)?;
        let layers = layers.map(|choice| self.download_layers(transport, place, stamp, &before, choice)).transpose()?.flatten();
        if transport.list(dir)? != before || transport.stamp(dir, CAREER)?.as_ref() != Some(stamp) {
            return Err(Trouble::Changing);
        }
        let whole = layers.is_some();
        Ok((content.with_layers(layers), before, whole))
    }
}

/// Les limites des couches, avec un faux serveur qui en envoie de vraiment grosses.
#[cfg(test)]
mod tests {
    use super::super::Reply;
    use super::*;

    /// Envoie des zéros, `length` par couche, en `slow` ; refuse à la fin si `gone`.
    struct Zeros {
        length: u64,
        slow: Duration,
        gone: bool,
        sent: u64,
        reads: usize,
    }

    impl Transport for Zeros {
        fn list(&mut self, _: &str) -> Reply<Vec<Entry>> {
            unreachable!()
        }
        fn stamp(&mut self, _: &str, _: &str) -> Reply<Option<Entry>> {
            unreachable!()
        }
        fn read(&mut self, _: &str, _: &Entry, max: u64) -> Reply<Vec<u8>> {
            std::thread::sleep(self.slow);
            let length = self.length.min(max + 1);
            self.sent += length;
            self.reads += 1;
            if self.gone { Err(Fault::Gone) } else { Ok(vec![0; length as usize]) }
        }
    }

    fn zeros(length: u64) -> Zeros {
        Zeros { length, slow: Duration::ZERO, gone: false, sent: 0, reads: 0 }
    }

    fn entry(name: &str, size: Option<u64>) -> Entry {
        Entry { name: name.into(), kind: Kind::File, size, modified: Some(SystemTime::UNIX_EPOCH), raw: String::new() }
    }

    fn worker(layers: Duration) -> Worker {
        let remote = Remote::with(Timing { layers, ..Default::default() }, Arc::new(|_, _, _, _, _| Err(Trouble::Lost)));
        Worker::new(&Server::default(), &Arc::default(), &Stop::new(), &remote)
    }

    fn place() -> Place {
        Place { dir: "savegame1".into(), copy: false }
    }

    #[test]
    fn layers_in_memory_stay_under_the_limit_from_one_version_to_the_next() {
        // `all` : les couches des versions d'avant restent dans la liste ; sinon elles en disparaissent
        for all in [false, true] {
            let (mut worker, mut server) = (worker(Duration::from_secs(60)), zeros(MAX_LAYER));
            for version in 0..LAYERS.len() / 2 {
                // en remontant : les nouvelles passent avant celles déjà gardées
                let first = LAYERS.len() - 2 * (version + 1);
                let last = if all { LAYERS.len() } else { first + 2 };
                let listing: Vec<Entry> = LAYERS[first..last].iter().map(|l| entry(l, Some(MAX_LAYER))).collect();
                let got = worker.download_layers(&mut server, &place(), &entry(&version.to_string(), None), &listing, 0).unwrap().unwrap();
                let held: u64 = worker.kept_layers.values().map(|k| k.bytes.len() as u64).sum();
                assert!(held <= MAX_LAYERS, "version {version} : {held} octets gardés");
                assert_eq!(got.len(), 2);
                assert!(all || LAYERS[first..last].iter().all(|l| got.contains_key(l)), "version {version}");
            }
        }
    }

    #[test]
    fn everything_received_counts_even_what_is_thrown_away() {
        // (taille annoncée, refus après l'envoi)
        for (size, gone) in [(None, false), (None, true), (Some(MAX_LAYER), true), (Some(10), false)] {
            let (mut worker, mut server) = (worker(Duration::from_secs(60)), Zeros { gone, ..zeros(u64::MAX) });
            let listing: Vec<Entry> = LAYERS.iter().map(|l| entry(l, size)).collect();
            let got = worker.download_layers(&mut server, &place(), &entry(CAREER, None), &listing, 0);
            assert!(server.sent <= MAX_LAYERS + LAYERS.len() as u64, "{size:?} {gone} : {} octets", server.sent);
            assert!(if size == Some(10) { got == Err(Trouble::Changing) && server.sent == 11 } else { got.unwrap().unwrap().is_empty() });
        }
    }

    #[test]
    fn a_slow_line_gets_every_layer_and_a_stuck_one_gives_up() {
        let listing: Vec<Entry> = LAYERS.iter().map(|l| entry(l, Some(10))).collect();
        let slow = Duration::from_millis(20);
        let turns = |gone: bool| {
            let (mut worker, mut server) = (worker(Duration::from_millis(50)), Zeros { slow, gone, ..zeros(10) });
            for turn in 1.. {
                if let Some(got) = worker.download_layers(&mut server, &place(), &entry(CAREER, None), &listing, 0).unwrap() {
                    return (turn, got.len(), server.reads);
                }
                assert!(turn < 50, "sans fin");
            }
            unreachable!()
        };
        let (turn, got, reads) = turns(false);
        // plus de tours que d'essais permis, et rien n'est redemandé
        assert!(turn > LAYER_TRIES + 1 && got == LAYERS.len() && reads == LAYERS.len(), "{turn} {got} {reads}");
        let (turn, got, _) = turns(true);
        assert_eq!((turn, got), (LAYER_TRIES + 1, 0), "rien n'arrive : elle renonce");
    }
}
