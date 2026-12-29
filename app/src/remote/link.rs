//! Le suivi d'un serveur, dans son propre fil : connexion, liste des sauvegardes, puis la date de la sauvegarde choisie toutes les
//! minutes et ses fichiers quand elle change. Le lecteur (`save::Follower`) y prend ce qui est prêt, sans jamais attendre.
use super::{open, slot_of, Entry, Fault, Kind, Stop, Timing, Transport, Trouble};
use crate::save::{career_summary, Content, Status, CAREER, MAX_FILE, WANTED};
use crate::secret::{self, vault, Password};
use crate::settings::Server;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Total téléchargé pour une sauvegarde (une vraie fait quelques Mo).
const MAX_TOTAL: usize = 64 * 1024 * 1024;
/// Sauvegardes montrées, et celles dont le nom et la carte sont lus.
const MAX_SAVES: usize = 50;
const MAX_NAMED: usize = 10;
const MAX_CAREER: u64 = 2 * 1024 * 1024;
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
        let worker = Worker { server: server.clone(), desk: desk.clone(), stop: stop.clone(), timing: remote.timing, opener: remote.opener.clone(), kept: None, pending: None, seen: None, refused: None, named: HashMap::new(), failures: 0 };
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

/// La version de la sauvegarde déjà transmise.
struct Seen {
    choice: u64,
    stamp: Entry,
    listing: Vec<Entry>,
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
    refused: Option<Refusal>,
    /// noms et cartes déjà lus, avec la date de leur fichier
    named: HashMap<u32, (Entry, Found)>,
    /// échecs de suite : chacun éloigne l'essai suivant
    failures: u32,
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
            self.desk.lock().unwrap().refresh = false;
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
        let mut slots: Option<Vec<u32>> = None;
        loop {
            self.stop.allow(Some(self.timing.total));
            let (slot, choice) = {
                let mut desk = self.desk.lock().unwrap();
                if std::mem::take(&mut desk.refresh) {
                    slots = None;
                    self.refused = None;
                }
                (desk.slot, desk.choice)
            };
            let result = self.turn(transport, &mut slots, slot, choice);
            if self.stop.stopped() {
                return End::Again;
            }
            let pause = match result {
                Ok(()) => {
                    (worked, self.failures) = (true, 0);
                    self.show(|v| {
                        v.trouble = None;
                        v.checked = Some(SystemTime::now());
                        v.step = if slot == 0 { Step::ChooseSave } else { Step::Following };
                    });
                    (slot != 0).then_some(self.timing.poll)
                }
                // la connexion marche, c'est la sauvegarde qui ne va pas
                Err(trouble @ (Trouble::SaveGone | Trouble::Changing | Trouble::Save(_))) => {
                    let pause = if trouble == Trouble::Changing { self.timing.retry } else { self.timing.poll };
                    if trouble == Trouble::SaveGone {
                        slots = None;
                    }
                    self.show(|v| (v.trouble, v.step) = (Some(trouble), Step::Retrying));
                    Some(pause.min(self.timing.poll))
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
                    if desk.refresh || desk.choice != choice {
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
    fn turn(&mut self, transport: &mut dyn Transport, slots: &mut Option<Vec<u32>>, slot: u32, choice: u64) -> Result<(), Trouble> {
        if slots.is_none() {
            *slots = Some(match self.find(transport) {
                // la sauvegarde suivie peut revenir (serveur en cours de restauration) : on continue de regarder
                Err(Trouble::NoFolder | Trouble::NoSaves) if slot != 0 => return Err(Trouble::SaveGone),
                found => found?,
            });
        }
        if slot == 0 {
            return Ok(());
        }
        // seulement un vrai dossier vu dans la liste : un lien n'y est pas
        if !slots.iter().flatten().any(|s| *s == slot) {
            return Err(Trouble::SaveGone);
        }
        self.follow(transport, slot, choice)
    }

    /// Les `savegameN` du dossier de départ.
    fn find(&mut self, transport: &mut dyn Transport) -> Result<Vec<u32>, Trouble> {
        let entries = transport.list(&self.server.dir(None)).map_err(|f| if f == Fault::Gone { Trouble::NoFolder } else { f.into() })?;
        let mut slots: Vec<u32> = entries.iter().filter(|e| e.kind == Kind::Dir).filter_map(|e| slot_of(&e.name)).collect();
        slots.sort();
        slots.truncate(MAX_SAVES);
        let mut stamps = Vec::new();
        for slot in slots {
            if let Some(stamp) = transport.stamp(&self.server.dir(Some(slot)), CAREER)? {
                stamps.push((slot, stamp));
            }
        }
        if stamps.is_empty() {
            return Err(Trouble::NoSaves);
        }
        stamps.sort_by_key(|(slot, stamp)| (std::cmp::Reverse(stamp.modified), *slot));
        let mut saves = Vec::new();
        for (i, (slot, stamp)) in stamps.into_iter().enumerate() {
            let known = self.named.get(&slot).filter(|(seen, _)| *seen == stamp).map(|(_, found)| found.clone());
            let found = match known {
                Some(found) => found,
                None => {
                    let mut found = Found { slot, name: String::new(), map: String::new(), date: String::new(), modified: stamp.modified };
                    if i < MAX_NAMED {
                        // illisible (en cours d'écriture) : le numéro et la date suffisent pour choisir
                        let bytes = match transport.read(&self.server.dir(Some(slot)), &stamp, MAX_CAREER) {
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
        let slots = saves.iter().map(|s| s.slot).collect();
        self.show(|v| v.saves = saves);
        Ok(slots)
    }

    /// Regarde la date de la sauvegarde ; si elle a changé, attend que le jeu ait fini d'écrire, télécharge et transmet.
    fn follow(&mut self, transport: &mut dyn Transport, slot: u32, choice: u64) -> Result<(), Trouble> {
        let dir = self.server.dir(Some(slot));
        let stamp = transport.stamp(&dir, CAREER)?.ok_or(Trouble::SaveGone)?;
        if let Some(seen) = self.seen.as_mut().filter(|s| s.choice == choice && s.stamp == stamp) {
            // le jeu a pu écrire ses autres fichiers après la lecture : une vérification de plus, au tour suivant
            if seen.settled || transport.list(&dir)? == seen.listing {
                seen.settled = true;
                return Ok(());
            }
        }
        if let Some(refused) = self.refused.as_ref().filter(|r| r.choice == choice && r.stamp == stamp && Instant::now() < r.next) {
            return Err(refused.trouble.clone());
        }
        match self.download(transport, &dir, &stamp) {
            Ok((content, listing)) => {
                let mut desk = self.desk.lock().unwrap();
                if desk.choice == choice {
                    desk.ready = Some((choice, content));
                }
                drop(desk);
                self.refused = None;
                self.seen = Some(Seen { choice, stamp, listing, settled: false });
                Ok(())
            }
            Err(trouble @ Trouble::Save(_)) => {
                let failures = self.refused.as_ref().filter(|r| r.choice == choice && r.stamp == stamp).map_or(0, |r| r.failures + 1);
                let next = Instant::now() + self.delay(self.timing.poll, failures);
                self.refused = Some(Refusal { choice, stamp, trouble: trouble.clone(), failures, next });
                Err(trouble)
            }
            Err(trouble) => Err(trouble),
        }
    }

    /// Les fichiers de `WANTED`, seulement si rien n'a bougé dans le dossier avant, pendant et après.
    fn download(&self, transport: &mut dyn Transport, dir: &str, stamp: &Entry) -> Result<(Content, Vec<Entry>), Trouble> {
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
        if transport.list(dir)? != before || transport.stamp(dir, CAREER)?.as_ref() != Some(stamp) {
            return Err(Trouble::Changing);
        }
        Ok((Content::received(files, stamp.modified).map_err(Trouble::Save)?, before))
    }
}
