//! Serveurs SFTP et FTP factices sur 127.0.0.1, avec des comptes inventés, et tout ce que l'application enchaîne derrière.
use super::link::{Link, Order, Remote, ServerView, Step};
use super::*;
use crate::data::{Shared, Snapshot};
use crate::history::SharedView;
use crate::save::tests::{on_a_server, tmp};
use crate::save::{Follower, SaveView, Status, MAX_FILE, WANTED};
use crate::pages::server::{stop_remembering, Edit};
use crate::secret::{self, vault};
use crate::settings::{Settings, Source};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::RwLock;

const USER: &str = "joueur-invente";
const PASSWORD: &str = "motdepasse-invente";

// --- le disque du faux serveur --------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Disk {
    /// « savegame1/farms.xml » -> (contenu, date)
    files: BTreeMap<String, (Vec<u8>, u32)>,
    /// entrées de plus à la racine : (nom, est un lien)
    odd: Vec<(String, bool)>,
    /// entrées de plus dans `savegameBackup`
    odd_copies: Vec<(String, Kind)>,
    /// `savegameBackup` se voit mais ne s'ouvre pas
    no_copies: bool,
    /// faux transport : la connexion tombe quand on demande la liste des copies
    cut_copies: bool,
    /// tout ce que le client a demandé, sauf les mots de passe
    asked: Vec<String>,
    /// mots de passe reçus
    tries: usize,
    sockets: Vec<TcpStream>,
    /// coupe la connexion au milieu de la lecture de ce fichier
    cut: Option<String>,
    /// SFTP : des listes sans fin, un nom de cette longueur par page
    flood: Option<usize>,
    /// FTP : répond 421 et raccroche, à l'accueil (« 220 ») ou à cette commande
    busy: Option<&'static str>,
}

type Shelf = Arc<Mutex<Disk>>;

fn copy_dir(slot: u32, when: &str) -> String {
    format!("{COPIES}/savegame{slot}_backup{when}")
}

impl Disk {
    fn put(&mut self, slot: u32, name: &str, money: f64, date: u32) {
        for (file, bytes) in on_a_server(name, money) {
            self.files.insert(format!("savegame{slot}/{file}"), (bytes, date));
        }
    }

    /// Une copie de secours, avec les fichiers que le jeu écrit toujours.
    fn copy(&mut self, slot: u32, when: &str, name: &str, money: f64, date: u32) {
        let more = [("vehicles.xml", &b"<vehicles></vehicles>"[..]), ("placeables.xml", b"<placeables></placeables>")];
        for (file, bytes) in on_a_server(name, money).into_iter().chain(more.map(|(f, b)| (f, b.to_vec()))) {
            self.files.insert(format!("{}/{file}", copy_dir(slot, when)), (bytes, date));
        }
    }

    fn remove(&mut self, dir: &str) {
        self.files.retain(|path, _| !path.starts_with(&format!("{dir}/")));
    }

    /// (nom, type, taille, date)
    fn list(&self, dir: &str) -> Option<Vec<(String, Kind, u64, u32)>> {
        let dir = dir.trim_matches('/').trim_start_matches("./");
        if dir == COPIES {
            if self.no_copies {
                return None;
            }
            let mut dirs: Vec<&str> = self.files.keys().filter_map(|k| k.strip_prefix(COPIES)?.strip_prefix('/')?.split_once('/')).map(|(d, _)| d).collect();
            dirs.dedup();
            let dirs: Vec<_> = dirs.into_iter().map(|d| (d.to_string(), Kind::Dir, 0, 1)).chain(self.odd_copies.iter().map(|(n, kind)| (n.clone(), *kind, 0, 1))).collect();
            return (!dirs.is_empty()).then_some(dirs);
        }
        if dir.is_empty() || dir == "." {
            let mut dirs: Vec<&str> = self.files.keys().filter_map(|k| k.split_once('/')).map(|(d, _)| d).collect();
            dirs.dedup();
            let dirs = dirs.into_iter().map(|d| (d.to_string(), Kind::Dir, 0, 1));
            return Some(dirs.chain(self.odd.iter().map(|(n, link)| (n.clone(), if *link { Kind::Other } else { Kind::Dir }, 0, 1))).collect());
        }
        let found: Vec<_> = self.files.iter().filter_map(|(k, (bytes, date))| Some((k.strip_prefix(dir)?.strip_prefix('/')?.to_string(), Kind::File, bytes.len() as u64, *date))).collect();
        (!found.is_empty()).then_some(found)
    }

    fn get(&mut self, path: &str) -> Option<(Vec<u8>, u32)> {
        self.files.get(path.trim_matches('/').trim_start_matches("./")).cloned()
    }

    fn hang_up(&mut self) {
        self.sockets.drain(..).for_each(|s| drop(s.shutdown(Shutdown::Both)));
    }

    /// Fichiers téléchargés depuis le début.
    fn reads(&self) -> usize {
        self.asked.iter().filter(|a| a.starts_with("RETR")).count()
    }
}

fn listen(shelf: &Shelf, serve: impl Fn(TcpStream) + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let shelf = shelf.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            shelf.lock().unwrap().sockets.push(stream.try_clone().unwrap());
            serve(stream);
        }
    });
    port
}

// --- SFTP -----------------------------------------------------------------------------------------------------------------------

mod ssh {
    use super::*;
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::PrivateKey;
    use russh::server::{Auth, ChannelOpenHandle, Msg, Response, Session};
    use russh::{Channel, ChannelId, MethodKind, MethodSet};
    use russh_sftp::protocol::{Attrs, Data, File, FileAttributes, FileMode, Handle, Name, OpenFlags, SftpHandle, SftpString, Status, StatusCode};

    struct Ssh {
        shelf: Shelf,
        method: MethodKind,
        channels: HashMap<ChannelId, Channel<Msg>>,
    }

    /// Un refus propose de recommencer, comme OpenSSH.
    fn judge(shelf: &Shelf, method: MethodKind, user: &str, password: &[u8]) -> Auth {
        shelf.lock().unwrap().tries += 1;
        let again = Auth::Reject { proceed_with_methods: Some(MethodSet::from(&[method][..])), partial_success: false };
        if user == USER && password == PASSWORD.as_bytes() { Auth::Accept } else { again }
    }

    impl russh::server::Handler for Ssh {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(judge(&self.shelf, self.method, user, password.as_bytes()))
        }

        async fn auth_keyboard_interactive<'a>(&'a mut self, user: &str, _: &str, response: Option<Response<'a>>) -> Result<Auth, Self::Error> {
            Ok(match response {
                None => Auth::Partial { name: "".into(), instructions: "".into(), prompts: vec![("Password: ".into(), false)].into() },
                Some(mut answers) => judge(&self.shelf, self.method, user, &answers.next().unwrap_or_default()),
            })
        }

        async fn channel_open_session(&mut self, channel: Channel<Msg>, reply: ChannelOpenHandle, _: &mut Session) -> Result<(), Self::Error> {
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(&mut self, id: ChannelId, name: &str, session: &mut Session) -> Result<(), Self::Error> {
            assert_eq!(name, "sftp");
            let channel = self.channels.remove(&id).unwrap();
            session.channel_success(id)?;
            russh_sftp::server::run(channel.into_stream(), Files { shelf: self.shelf.clone(), listed: false }).await;
            Ok(())
        }
    }

    /// Les poignées sont les chemins.
    struct Files {
        shelf: Shelf,
        listed: bool,
    }

    fn attributes(kind: Kind, size: u64, date: u32) -> FileAttributes {
        let mut out = FileAttributes { size: Some(size), mtime: Some(date), atime: Some(date), permissions: Some(0o644), ..Default::default() };
        out.set_type(match kind {
            Kind::File => FileMode::REG,
            Kind::Dir => FileMode::DIR,
            Kind::Other => FileMode::LNK,
        });
        out
    }

    impl russh_sftp::server::Handler for Files {
        type Error = StatusCode;

        fn unimplemented(&self) -> StatusCode {
            panic!("le client a demandé autre chose qu'une lecture");
        }

        async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
            let mut disk = self.shelf.lock().unwrap();
            disk.asked.push(format!("LIST {path}"));
            disk.list(&path).ok_or(StatusCode::NoSuchFile)?;
            self.listed = false;
            Ok(Handle { id, handle: path.into() })
        }

        async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
            let mut disk = self.shelf.lock().unwrap();
            if let Some(length) = disk.flood {
                disk.asked.push("PAGE".into());
                return Ok(Name { id, files: vec![File::new("x".repeat(length), attributes(Kind::File, 1, 1))] });
            }
            drop(disk);
            if std::mem::replace(&mut self.listed, true) {
                return Err(StatusCode::Eof);
            }
            let dir = String::from_utf8(handle.into_bytes()).unwrap();
            let files = self.shelf.lock().unwrap().list(&dir).ok_or(StatusCode::Failure)?;
            Ok(Name { id, files: files.into_iter().map(|(name, kind, size, date)| File::new(name, attributes(kind, size, date))).collect() })
        }

        async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
            let mut disk = self.shelf.lock().unwrap();
            disk.asked.push(format!("STAT {path}"));
            let (bytes, date) = disk.get(&path).ok_or(StatusCode::NoSuchFile)?;
            Ok(Attrs { id, attrs: attributes(Kind::File, bytes.len() as u64, date) })
        }

        async fn open(&mut self, id: u32, path: SftpString, flags: OpenFlags, _: FileAttributes) -> Result<Handle, StatusCode> {
            assert!(flags.bits() == OpenFlags::READ.bits(), "ouvert pour autre chose que lire");
            let mut disk = self.shelf.lock().unwrap();
            disk.asked.push(format!("RETR {path}"));
            disk.get(&path).ok_or(StatusCode::NoSuchFile)?;
            Ok(Handle { id, handle: path.into() })
        }

        async fn read(&mut self, id: u32, handle: SftpHandle, offset: u64, len: u32) -> Result<Data, StatusCode> {
            let path = String::from_utf8(handle.into_bytes()).unwrap();
            let mut disk = self.shelf.lock().unwrap();
            if disk.cut.as_ref().is_some_and(|c| path.ends_with(c.as_str())) {
                disk.hang_up();
            }
            let (bytes, _) = disk.get(&path).ok_or(StatusCode::Failure)?;
            // moins que demandé, comme certains serveurs
            let end = bytes.len().min(offset as usize + len.min(20_000) as usize);
            match bytes.get(offset as usize..end) {
                Some(part) if !part.is_empty() => Ok(Data { id, data: part.to_vec() }),
                _ => Err(StatusCode::Eof),
            }
        }

        async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
            Ok(Status { id, status_code: StatusCode::Ok, error_message: "Ok".into(), language_tag: "fr".into() })
        }
    }

    /// `key` : graine de la clé du serveur.
    pub fn start(shelf: &Shelf, key: u8, method: MethodKind) -> u16 {
        let mut config = russh::server::Config::default();
        config.keys = vec![PrivateKey::from(Ed25519Keypair::from_seed(&[key; 32]))];
        config.methods = MethodSet::from(&[method][..]);
        config.auth_rejection_time = Duration::from_millis(20);
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        let config = Arc::new(config);
        let files = shelf.clone();
        listen(shelf, move |stream| {
            let (config, shelf) = (config.clone(), files.clone());
            std::thread::spawn(move || {
                stream.set_nonblocking(true).unwrap();
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
                runtime.block_on(async {
                    let stream = tokio::net::TcpStream::from_std(stream).unwrap();
                    if let Ok(session) = russh::server::run_stream(config, stream, Ssh { shelf, method, channels: HashMap::new() }).await {
                        let _ = session.await;
                    }
                });
            });
        })
    }
}

// --- FTP ------------------------------------------------------------------------------------------------------------------------

trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

#[derive(Clone, Default)]
struct FtpKind {
    /// connaît MLSD et MLST
    facts: bool,
    tls: Option<Arc<rustls::ServerConfig>>,
}

fn secure(stream: TcpStream, config: &Arc<rustls::ServerConfig>) -> Box<dyn Wire> {
    Box::new(rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), stream))
}

fn start_ftp(shelf: &Shelf, kind: FtpKind) -> u16 {
    let files = shelf.clone();
    listen(shelf, move |stream| {
        let (shelf, kind) = (files.clone(), kind.clone());
        std::thread::spawn(move || serve_ftp(stream, shelf, kind));
    })
}

fn serve_ftp(stream: TcpStream, shelf: Shelf, kind: FtpKind) -> Option<()> {
    let mut wire: Box<dyn Wire> = Box::new(stream.try_clone().unwrap());
    let (mut at, mut passive, mut user, mut private): (String, Option<TcpListener>, String, bool) = ("/".into(), None, String::new(), false);
    let busy = shelf.lock().unwrap().busy;
    if busy == Some("220") {
        wire.write_all(b"421 trop de monde\r\n").ok()?;
        let _ = stream.shutdown(Shutdown::Both);
        return None;
    }
    wire.write_all(b"220-\x1b[31mBienvenue\r\n220 pret\r\n").ok()?;
    loop {
        let mut line = Vec::new();
        while !line.ends_with(b"\n") {
            let mut byte = [0];
            if wire.read(&mut byte).ok()? == 0 {
                return None;
            }
            line.push(byte[0]);
        }
        let line = String::from_utf8(line).unwrap().trim_end().to_string();
        let (verb, arg) = line.split_once(' ').unwrap_or((&line, ""));
        shelf.lock().unwrap().asked.push(if verb == "PASS" { "PASS".into() } else { line.clone() });
        let path = |name: &str| format!("{}/{name}", at.trim_matches('/'));
        let mut data: Option<Vec<u8>> = None;
        let reply: String = match verb {
            "AUTH" => match &kind.tls {
                Some(config) => {
                    wire.write_all(b"234 ok\r\n").ok()?;
                    wire = secure(stream.try_clone().unwrap(), config);
                    continue;
                }
                None => "502 non".into(),
            },
            "PBSZ" => "200 ok".into(),
            "PROT" => {
                private = arg == "P";
                "200 ok".into()
            }
            "USER" => {
                user = arg.into();
                "331 mot de passe".into()
            }
            "PASS" => {
                shelf.lock().unwrap().tries += 1;
                if busy == Some(verb) {
                    wire.write_all(b"421 trop d'echecs\r\n").ok()?;
                    let _ = stream.shutdown(Shutdown::Both);
                    return None;
                }
                if user == USER && arg == PASSWORD { "230 ok".into() } else { "530 non".into() }
            }
            "TYPE" => "200 ok".into(),
            "PWD" => "257 \"/\" ici".into(),
            "CWD" if arg == "/" || shelf.lock().unwrap().list(arg).is_some() => {
                at = arg.into();
                "250 ok".into()
            }
            "PASV" => {
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let port = listener.local_addr().unwrap().port();
                passive = Some(listener);
                // une autre machine : le client ne doit pas y aller
                format!("227 Entering Passive Mode (10,99,98,97,{},{})", port / 256, port % 256)
            }
            "MLSD" | "MLST" if !kind.facts => "500 inconnu".into(),
            "MLST" => match shelf.lock().unwrap().get(&path(arg)) {
                Some((bytes, date)) => format!("250-voila\r\n type=file;size={};modify={}; /ailleurs/{arg}\r\n250 fin", bytes.len(), 20260101000000u64 + date as u64),
                None => "550 absent".into(),
            },
            "MDTM" => match shelf.lock().unwrap().get(&path(arg)) {
                Some((_, date)) => format!("213 {}", 20260101000000u64 + date as u64),
                None => "550 absent".into(),
            },
            "MLSD" | "LIST" => {
                let mut out = String::new();
                for (name, k, size, date) in shelf.lock().unwrap().list(&at).unwrap_or_default() {
                    out += &match (verb, k) {
                        ("MLSD", Kind::Other) => format!("type=OS.unix=slink:/etc; {name}\r\n"),
                        ("MLSD", _) => format!("type={};size={size};modify={}; {name}\r\n", if k == Kind::Dir { "dir" } else { "file" }, 20260101000000u64 + date as u64),
                        (_, Kind::Other) => format!("lrwxrwxrwx 1 u g 4 Jan 5 2025 {name} -> /etc\r\n"),
                        _ => format!("{}rw-r--r-- 1 u g {size} Jan 5 2025 {name}\r\n", if k == Kind::Dir { "d" } else { "-" }),
                    };
                }
                data = Some(out.into_bytes());
                String::new()
            }
            "RETR" => match shelf.lock().unwrap().get(&path(arg)) {
                Some((bytes, _)) => {
                    data = Some(bytes);
                    String::new()
                }
                None => "550 absent".into(),
            },
            _ => "550 non".into(),
        };
        if let Some(bytes) = data {
            let socket = passive.take()?.accept().ok()?.0;
            wire.write_all(b"150 voila\r\n").ok()?;
            let mut out: Box<dyn Wire> = match &kind.tls {
                Some(config) => {
                    assert!(private, "données demandées sans chiffrement");
                    secure(socket.try_clone().unwrap(), config)
                }
                None => Box::new(socket.try_clone().unwrap()),
            };
            if shelf.lock().unwrap().cut.as_deref() == Some(arg) {
                // la moitié, puis plus rien
                let _ = out.write_all(&bytes[..bytes.len() / 2]);
                let _ = out.flush();
                let _ = socket.shutdown(Shutdown::Both);
                shelf.lock().unwrap().hang_up();
                return None;
            }
            let sent = out.write_all(&bytes).and_then(|_| out.flush()).is_ok();
            drop(out);
            // sans l'adieu de TLS, comme beaucoup de serveurs
            let _ = socket.shutdown(Shutdown::Both);
            wire.write_all(if sent { b"226 fini\r\n" } else { b"426 coupe\r\n" }).ok()?;
            continue;
        }
        wire.write_all(format!("{reply}\r\n").as_bytes()).ok()?;
    }
}

/// Un certificat auto-signé pour « localhost », écrit à la main : aucune clé dans le dépôt.
fn certificate() -> (Arc<rustls::ServerConfig>, rustls::RootCertStore) {
    fn tlv(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        let mut out = vec![tag];
        match body.len() {
            n if n < 128 => out.push(n as u8),
            n if n < 256 => out.extend([0x81, n as u8]),
            n => out.extend([0x82, (n >> 8) as u8, n as u8]),
        }
        out.extend(body);
        out
    }
    let seed = [7u8; 32];
    let public = russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed).public.0;
    let key = PrivatePkcs8KeyDer::from([&[0x30, 0x2e, 2, 1, 0, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 4, 0x22, 4, 0x20][..], &seed].concat());
    let algorithm = tlv(0x30, &[&[6, 3, 0x2b, 0x65, 0x70]]);
    let name = tlv(0x30, &[&tlv(0x31, &[&tlv(0x30, &[&[6, 3, 0x55, 4, 3], &tlv(0x0c, &[b"faux"])])])]);
    let validity = tlv(0x30, &[&tlv(0x17, &[b"200101000000Z"]), &tlv(0x17, &[b"491231235959Z"])]);
    let public = tlv(0x30, &[&algorithm, &tlv(3, &[&[0], &public])]);
    let host = tlv(0x30, &[&[6, 3, 0x55, 0x1d, 0x11], &tlv(4, &[&tlv(0x30, &[&tlv(0x82, &[b"localhost"])])])]);
    let body = tlv(0x30, &[&[0xa0, 3, 2, 1, 2, 2, 1, 1], &algorithm, &name, &validity, &name, &public, &tlv(0xa3, &[&tlv(0x30, &[&host])])]);
    let signer = rustls::crypto::aws_lc_rs::sign::any_eddsa_type(&key).unwrap().choose_scheme(&[rustls::SignatureScheme::ED25519]).unwrap();
    let signature = signer.sign(&body).unwrap();
    let der = CertificateDer::from(tlv(0x30, &[&body, &algorithm, &tlv(3, &[&[0], &signature])]));
    let mut roots = rustls::RootCertStore::empty();
    roots.add(der.clone()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap();
    let config = config.with_no_client_auth().with_single_cert(vec![der], PrivateKeyDer::Pkcs8(key)).unwrap();
    (Arc::new(config), roots)
}

// --- le joueur ------------------------------------------------------------------------------------------------------------------

fn quick() -> Timing {
    let ms = Duration::from_millis;
    Timing { connect: ms(3000), idle: ms(3000), total: ms(20_000), layers: ms(60_000), poll: ms(120), quiet: ms(20), retry: ms(60), retry_max: ms(300) }
}

/// Un joueur et son application : réglages, suivi, affichage.
struct Player {
    follower: Option<Follower>,
    cfg: Settings,
    remote: Remote,
    snap: Shared,
    hist: SharedView,
}

impl Player {
    fn new(protocol: Protocol, host: &str, port: u16) -> Self {
        Self::with(protocol, host, port, Remote::with(quick(), Arc::new(open)))
    }

    fn with(protocol: Protocol, host: &str, port: u16, remote: Remote) -> Self {
        let server = Server { protocol, host: host.into(), port, user: USER.into(), ..Default::default() };
        let cfg = Settings { source: Source::Server, server, ..Default::default() };
        let mut p = Self { follower: None, cfg, remote, snap: Arc::new(RwLock::new(Snapshot::default())), hist: SharedView::default() };
        p.open();
        p
    }

    /// Lance l'application (ou la relance).
    fn open(&mut self) {
        self.follower = Some(Follower::new(Duration::ZERO, self.remote.clone()));
    }

    fn step(&mut self) {
        self.follower.as_mut().unwrap().step(&self.cfg, &self.snap, &self.hist);
    }

    fn save(&self) -> Arc<SaveView> {
        self.snap.read().unwrap().save.clone().unwrap()
    }

    fn view(&self) -> ServerView {
        self.save().server.clone().unwrap()
    }

    fn money(&self) -> Option<f64> {
        self.snap.read().unwrap().data("farm").get("money").and_then(serde_json::Value::as_f64)
    }

    fn until(&mut self, what: &str, done: impl Fn(&Player) -> bool) {
        let start = Instant::now();
        loop {
            self.step();
            if done(self) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{what} : {:?}", self.view());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Laisse passer du temps, l'application ouverte.
    fn spend(&mut self, ms: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.step();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn connect(&mut self, password: &str) {
        secret::allow(&self.cfg.server.target());
        self.remote.send(Order::Connect { target: self.cfg.server.target(), password: password.into() });
    }

    /// Ce que fait la fenêtre après un clic.
    fn click(&mut self, action: impl FnOnce(&mut Edit, &mut Settings)) {
        let mut edit = Edit::of(&self.cfg.server);
        action(&mut edit, &mut self.cfg);
        edit.orders.drain(..).for_each(|order| self.remote.send(order));
    }

    fn accept_key(&mut self) {
        self.until("clé à vérifier", |p| p.view().step == Step::AskKey);
        let Some(Trouble::NewKey(print)) = self.view().trouble else { panic!("{:?}", self.view()) };
        assert!(print.starts_with("SHA256:"), "{print}");
        self.cfg.server_keys.insert(self.cfg.server.key_id(), print);
    }
}

/// Dossier de l'application à part, et pas deux tests à la fois : les bases d'historique y sont écrites.
fn home(tag: &str) -> (std::sync::MutexGuard<'static, ()>, std::path::PathBuf) {
    let lock = crate::data::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp(tag);
    std::env::set_var("APPDATA", dir.join("appdata"));
    (lock, dir)
}

fn shelf() -> Shelf {
    let mut disk = Disk::default();
    disk.put(1, "Ancienne", 100.0, 1000);
    disk.put(2, "Récente", 200.0, 2000);
    Arc::new(Mutex::new(disk))
}

#[test]
fn sftp_from_the_first_connection_to_a_changed_key() {
    let (_lock, dir) = home("sftp");
    let shelf = shelf();
    let port = ssh::start(&shelf, 1, russh::MethodKind::Password);
    let mut p = Player::new(Protocol::Sftp, "127.0.0.1", port);
    p.until("mot de passe à saisir", |p| p.view().step == Step::NeedPassword);
    p.connect(PASSWORD);
    p.until("clé à vérifier", |p| p.view().step == Step::AskKey);
    p.spend(300);
    assert_eq!(shelf.lock().unwrap().tries, 0, "le mot de passe attend que la clé soit acceptée");
    assert!(vault::read(&p.cfg.server.target()).is_none());
    p.accept_key();
    p.until("choix", |p| p.view().step == Step::ChooseSave);
    assert_eq!(p.save().status(), Status::NoPath);
    let saves: Vec<_> = p.view().saves.iter().map(|s| (s.slot, s.name.clone(), s.map.clone())).collect();
    assert_eq!(saves, vec![(2, "Récente".into(), "Val d'Essai".into()), (1, "Ancienne".into(), "Val d'Essai".into())], "la plus récente d'abord");
    p.cfg.server.slot = 2;
    p.until("sauvegarde lue", |p| p.money() == Some(200.0));
    assert_eq!((p.save().status(), p.save().modified), (Status::Ready, Some(SystemTime::UNIX_EPOCH + Duration::from_secs(2000))));
    assert!(crate::discord::save_loaded(&p.snap.read().unwrap()), "la présence Discord la voit comme une autre sauvegarde");
    assert_eq!(vault::read(&p.cfg.server.target()).unwrap().expose(), PASSWORD);

    // rien ne change : rien n'est téléchargé
    let reads = shelf.lock().unwrap().reads();
    p.spend(700);
    assert_eq!(shelf.lock().unwrap().reads(), reads, "la date n'a pas changé");
    shelf.lock().unwrap().put(2, "Récente", 250.0, 2060);
    p.until("nouvelle version", |p| p.money() == Some(250.0));

    // une autre sauvegarde du même serveur : même connexion, un autre historique
    p.cfg.server.slot = 1;
    p.step();
    assert_eq!(p.money(), None, "l'ancienne disparaît tout de suite");
    p.until("autre sauvegarde", |p| p.money() == Some(100.0));
    assert_eq!(shelf.lock().unwrap().tries, 1, "une seule identification");
    p.step();
    let bases: Vec<String> = std::fs::read_dir(crate::history::base_dir()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".sqlite")).collect();
    assert!(bases.len() == 2 && bases.iter().all(|b| b.starts_with("serveur-") && !b.contains(USER) && !b.contains("127")), "{bases:?}");

    // relancée : mot de passe et clé retenus
    p.open();
    p.until("relancée", |p| p.money() == Some(100.0));
    assert_eq!(shelf.lock().unwrap().tries, 2);

    // un autre serveur à la même adresse : bloqué avant le mot de passe, et rien ne débloque sauf l'oublier
    let other = Arc::new(Mutex::new(Disk::default()));
    let wrong = ssh::start(&other, 2, russh::MethodKind::Password);
    let known = p.cfg.server_keys.values().next().unwrap().clone();
    p.cfg.server.port = wrong;
    p.cfg.server_keys = [(p.cfg.server.key_id(), known.clone())].into();
    p.connect(PASSWORD);
    p.until("clé changée", |p| matches!(p.view().trouble, Some(Trouble::ChangedKey(_))));
    p.spend(500);
    p.remote.send(Order::Refresh);
    p.connect(PASSWORD);
    p.spend(500);
    assert_eq!((p.view().step, other.lock().unwrap().tries, p.cfg.server_keys.values().next()), (Step::Stopped, 0, Some(&known)));
    let _ = std::fs::remove_dir_all(dir);
}

/// Refusé une fois : plus aucun essai tant que le joueur n'a pas saisi autre chose, même après avoir relancé l'application.
#[test]
fn a_refused_password_is_sent_only_once() {
    let (_lock, dir) = home("refused");
    let (plain, tls) = (shelf(), shelf());
    let (config, roots) = certificate();
    let ports = [
        (Protocol::Sftp, plain.clone(), ssh::start(&plain, 1, russh::MethodKind::Password)),
        (Protocol::Sftp, tls.clone(), ssh::start(&tls, 1, russh::MethodKind::KeyboardInteractive)),
        (Protocol::Ftp, plain.clone(), start_ftp(&plain, FtpKind::default())),
        (Protocol::Ftps, tls.clone(), start_ftp(&tls, FtpKind { facts: true, tls: Some(config) })),
    ];
    for (protocol, shelf, port) in ports {
        let mut p = Player::with(protocol, "localhost", port, trusting(roots.clone()));
        shelf.lock().unwrap().tries = 0;
        // un mot de passe retenu, que le serveur n'accepte plus
        vault::write(&p.cfg.server.target(), USER, &"ancien".into());
        if protocol == Protocol::Sftp {
            p.accept_key();
        }
        p.until("refusé", |p| p.view().trouble == Some(Trouble::Refused));
        p.remote.send(Order::Refresh);
        p.spend(500);
        p.open();
        p.until("relancée", |p| p.view().step == Step::NeedPassword);
        p.spend(300);
        assert_eq!((shelf.lock().unwrap().tries, vault::read(&p.cfg.server.target()).is_none()), (1, true), "{protocol:?}");
        p.connect(PASSWORD);
        p.until("accepté", |p| p.view().step == Step::ChooseSave);
        assert_eq!(shelf.lock().unwrap().tries, 2, "{protocol:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// L'application, avec d'autres autorités de certification que les vraies.
fn trusting(roots: rustls::RootCertStore) -> Remote {
    Remote::with(quick(), Arc::new(move |server, password, trusted, timing, stop| match server.protocol {
        Protocol::Ftps => Ok(Box::new(ftp::Ftp::open(server, password, Some(roots.clone()), timing, stop)?)),
        _ => open(server, password, trusted, timing, stop),
    }))
}

#[test]
fn ftp_and_ftps_follow_a_save() {
    let (_lock, dir) = home("ftp");
    let (config, roots) = certificate();
    for (protocol, kind) in [(Protocol::Ftp, FtpKind { facts: true, tls: None }), (Protocol::Ftp, FtpKind::default()), (Protocol::Ftps, FtpKind { facts: true, tls: Some(config.clone()) }), (Protocol::Ftps, FtpKind { facts: false, tls: Some(config.clone()) })] {
        let shelf = shelf();
        let port = start_ftp(&shelf, kind.clone());
        let mut p = Player::with(protocol, "localhost", port, trusting(roots.clone()));
        p.connect(PASSWORD);
        p.until("choix", |p| p.view().step == Step::ChooseSave);
        assert_eq!(p.view().saves.iter().map(|s| s.slot).collect::<Vec<_>>(), vec![2, 1], "{protocol:?}");
        p.cfg.server.slot = 1;
        p.until("lue", |p| p.money() == Some(100.0));
        p.spend(300);
        let reads = shelf.lock().unwrap().reads();
        p.spend(400);
        assert_eq!(shelf.lock().unwrap().reads(), reads, "{protocol:?} : la date n'a pas changé");
        shelf.lock().unwrap().put(1, "Ancienne", 111.0, 1030);
        p.until("nouvelle version", |p| p.money() == Some(111.0));
        // seulement des lectures, et seulement la liste fixe
        let disk = shelf.lock().unwrap();
        let verbs: std::collections::BTreeSet<&str> = disk.asked.iter().map(|a| a.split(' ').next().unwrap()).collect();
        assert!(verbs.iter().all(|v| ["AUTH", "PBSZ", "PROT", "USER", "PASS", "TYPE", "PWD", "CWD", "PASV", "MLSD", "MLST", "MDTM", "LIST", "RETR"].contains(v)), "{verbs:?}");
        assert!(disk.asked.iter().filter_map(|a| a.strip_prefix("RETR ")).all(|f| crate::save::WANTED.contains(&f)));
        let first = |verb: &str| disk.asked.iter().position(|a| a.starts_with(verb));
        assert!(protocol == Protocol::Ftp || first("AUTH TLS") < first("USER"), "chiffré avant de donner le compte");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Les couches du terrain : après la ferme, seulement si la carte est sur ce PC, seulement celles qui ont changé ; impossibles à recevoir,
/// elles n'empêchent pas de suivre la ferme.
#[test]
fn ground_layers_are_fetched_after_the_farm_and_only_when_they_change() {
    use crate::soil::{Detail, LAYERS};
    let (_lock, dir) = home("layers");
    let (docs, game) = crate::soil::tests::world("remote_layers", &["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"]);
    let shelf: Shelf = Arc::default();
    let put = |money: f64, date: u32, layers: &dyn Fn(&str) -> bool| {
        let mut disk = shelf.lock().unwrap();
        for (name, bytes) in crate::save::tests::fields_on_a_server(money) {
            if !LAYERS.contains(&name) || layers(name) {
                disk.files.insert(format!("savegame1/{name}"), (bytes, date));
            }
        }
    };
    let asked = |name: &str| shelf.lock().unwrap().asked.iter().filter(|a| a.starts_with("RETR") && a.ends_with(name)).count();
    let detail = |p: &Player| p.save().ground.detail;
    for (protocol, port) in [(Protocol::Sftp, ssh::start(&shelf, 1, russh::MethodKind::Password)), (Protocol::Ftp, start_ftp(&shelf, FtpKind { facts: true, tls: None }))] {
        put(100.0, 1000, &|_| true);
        shelf.lock().unwrap().asked.clear();
        let open = |map: bool| {
            let mut p = Player::new(protocol, "127.0.0.1", port);
            p.cfg.server.slot = 1;
            if map {
                p.cfg.game_dir = game.display().to_string();
                crate::save::tests::give_mods(p.follower.as_mut().unwrap(), &p.cfg, &docs);
            }
            p.connect(PASSWORD);
            if protocol == Protocol::Sftp {
                p.accept_key();
            }
            p.until("ferme", |p| p.money() == Some(100.0));
            p
        };
        // la carte n'est pas sur ce PC : elles ne serviraient à rien
        let mut p = open(false);
        p.spend(500);
        assert!(p.save().ground.no_map.is_some() && LAYERS.iter().all(|l| asked(l) == 0), "{protocol:?}");
        drop(p);

        let mut p = open(true);
        assert_eq!(detail(&p), Detail::Pending, "la ferme n'attend pas les couches");
        p.until("couches", |p| detail(p) == Detail::Full);
        assert!(LAYERS.iter().all(|l| asked(l) == 1));
        p.spend(400);
        assert!(LAYERS.iter().all(|l| asked(l) == 1), "rien n'a changé");

        // le jeu réécrit la sauvegarde, mais une seule couche
        let lime = "infoLayer_limeLevel.grle";
        put(111.0, 1060, &|name| name == lime);
        p.until("nouvelle version", |p| p.money() == Some(111.0));
        assert_eq!(detail(&p), Detail::Full, "elle arrive avec ses couches, sans passer par un seul point");
        assert!(LAYERS.iter().all(|l| asked(l) == 1 + (*l == lime) as usize), "{protocol:?}");

        // une couche que la connexion ne finit jamais de recevoir
        shelf.lock().unwrap().cut = Some("densityMap_fruits.gdm".into());
        put(122.0, 1120, &|_| true);
        p.until("sans elle", |p| p.money() == Some(122.0));
        assert_eq!(detail(&p), Detail::Single);
        assert!(asked("densityMap_fruits.gdm") <= 1 + 4 && asked(lime) == 3, "celles déjà reçues ne sont pas redemandées");
        shelf.lock().unwrap().cut = None;
        put(133.0, 1180, &|_| true);
        p.until("revenue", |p| p.money() == Some(133.0) && detail(p) == Detail::Full);
    }
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Notifications Windows d'une sauvegarde de serveur : rien à la première lecture, puis les alertes nouvelles d'une version plus avancée ;
/// rien pour une version plus ancienne, ni en changeant de sauvegarde sur le serveur.
#[test]
fn new_alerts_of_a_served_save_notify() {
    thread_local!(static SENT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) });
    let (_lock, dir) = home("ftp_notify");
    let shelf = shelf();
    let put = |slot: u32, name: &str, money: f64, date: u32, minutes: i64, ids: &[&str]| {
        let one = |id: &&str| format!("<plowMission uniqueId=\"{id}\" status=\"RUNNING\" farmId=\"1\"><endDate endDay=\"10\" endDayTime=\"{}\"/></plowMission>", (minutes + 300) * 60_000);
        let mut disk = shelf.lock().unwrap();
        disk.put(slot, name, money, date);
        disk.files.insert(format!("savegame{slot}/environment.xml"), (crate::save::tests::environment(minutes as f64).into_bytes(), date));
        disk.files.insert(format!("savegame{slot}/missions.xml"), (format!("<missions>{}</missions>", ids.iter().map(one).collect::<String>()).into_bytes(), date));
    };
    put(1, "Ancienne", 1.0, 3000, 600, &["a"]);
    put(2, "Récente", 50.0, 3000, 900, &["z"]);
    let port = start_ftp(&shelf, FtpKind::default());
    let mut p = Player::new(Protocol::Ftp, "localhost", port);
    p.follower.as_mut().unwrap().toast = |title, _| SENT.with(|s| s.borrow_mut().push(title.into()));
    let sent = || SENT.with(|s| s.take());
    p.connect(PASSWORD);
    p.until("choix", |p| p.view().step == Step::ChooseSave);
    p.cfg.server.slot = 1;
    let shown = |money: f64, alerts: usize| move |p: &Player| p.money() == Some(money) && p.hist.read().unwrap().current.len() == alerts;
    p.until("première lecture", shown(1.0, 1));
    assert!(sent().is_empty());
    put(1, "Ancienne", 2.0, 3060, 620, &["a", "b"]);
    p.until("plus avancée", shown(2.0, 2));
    assert_eq!(sent().len(), 1);
    put(1, "Ancienne", 3.0, 3120, 605, &["a", "b", "c"]);
    p.until("plus ancienne", shown(3.0, 3));
    assert!(sent().is_empty());
    p.cfg.server.slot = 2;
    p.until("autre partie du serveur", shown(50.0, 1));
    assert!(sent().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ftps_never_falls_back_and_checks_the_certificate() {
    let (config, roots) = certificate();
    let shelf = shelf();
    let bare = start_ftp(&shelf, FtpKind::default());
    let signed = start_ftp(&shelf, FtpKind { facts: true, tls: Some(config) });
    let attempt = |host: &str, port, roots| {
        let server = Server { protocol: Protocol::Ftps, host: host.into(), port, user: USER.into(), ..Default::default() };
        ftp::Ftp::open(&server, &PASSWORD.into(), Some(roots), &quick(), &Stop::new()).err()
    };
    assert_eq!(attempt("localhost", bare, roots.clone()), Some(Trouble::NoTls), "pas de chiffrement : pas de connexion");
    assert_eq!(attempt("localhost", signed, ftp::public_roots()), Some(Trouble::Certificate), "auto-signé");
    assert_eq!(attempt("127.0.0.1", signed, roots.clone()), Some(Trouble::Certificate), "certificat d'un autre nom");
    let disk = shelf.lock().unwrap();
    assert!(disk.tries == 0 && !disk.asked.iter().any(|a| a.starts_with("USER")), "ni compte ni mot de passe : {:?}", disk.asked);
    drop(disk);
    assert_eq!(attempt("localhost", signed, roots), None);
}

/// Noms piégés, liens, dossier démesuré, fichiers trop gros.
#[test]
fn a_hostile_server_gets_nothing() {
    let (_lock, dir) = home("hostile");
    let shelf = shelf();
    let traps = ["..", "../savegame3", "savegame4/..", "savegame5\\x", "C:savegame6", "savegame7\r\nDELE x", "savegame07", "savegame+7", "savegame0", "savegameBackup", "mods", "\u{1b}[31m"];
    shelf.lock().unwrap().odd = traps.iter().map(|t| (t.to_string(), false)).chain([("savegame9".to_string(), true)]).collect();
    for (protocol, port) in [(Protocol::Sftp, ssh::start(&shelf, 1, russh::MethodKind::Password)), (Protocol::Ftp, start_ftp(&shelf, FtpKind { facts: true, tls: None })), (Protocol::Ftp, start_ftp(&shelf, FtpKind::default()))] {
        let mut p = Player::new(protocol, "127.0.0.1", port);
        p.connect(PASSWORD);
        if protocol == Protocol::Sftp {
            p.accept_key();
        }
        p.until("choix", |p| p.view().step == Step::ChooseSave);
        assert_eq!(p.view().saves.iter().map(|s| s.slot).collect::<Vec<_>>(), vec![2, 1], "{protocol:?}");
        assert!(!shelf.lock().unwrap().asked.iter().any(|a| a.contains("..") || a.contains("DELE") || a.contains("savegame9") || a.contains('\\')));
        // un lien choisi quand même (réglages modifiés à la main)
        p.cfg.server.slot = 9;
        p.until("lien refusé", |p| p.view().trouble == Some(Trouble::SaveGone));

        // un fichier facultatif trop gros : le reste se lit ; un fichier indispensable : refusé
        let big = vec![b' '; MAX_FILE as usize + 5];
        let small = shelf.lock().unwrap().files["savegame1/farms.xml"].clone();
        shelf.lock().unwrap().files.insert("savegame1/vehicles.xml".into(), (big.clone(), 1000));
        p.cfg.server.slot = 1;
        p.until("lue sans les véhicules", |p| p.money() == Some(100.0));
        assert!(p.save().no_vehicles);
        shelf.lock().unwrap().files.insert("savegame1/farms.xml".into(), (big, 1000));
        p.cfg.server.slot = 2;
        p.until("autre", |p| p.money() == Some(200.0));
        p.cfg.server.slot = 1;
        p.until("trop gros", |p| p.view().trouble == Some(Trouble::Save(Problem::Unreadable("farms.xml"))));
        let mut disk = shelf.lock().unwrap();
        disk.files.remove("savegame1/vehicles.xml");
        disk.files.insert("savegame1/farms.xml".into(), small);
    }
    shelf.lock().unwrap().odd = (0..MAX_ENTRIES + 1).map(|i| (format!("d{i}"), false)).collect();
    let mut p = Player::new(Protocol::Ftp, "127.0.0.1", start_ftp(&shelf, FtpKind { facts: true, tls: None }));
    p.connect(PASSWORD);
    p.until("dossier démesuré", |p| p.view().trouble == Some(Trouble::TooMany));
    let _ = std::fs::remove_dir_all(dir);
}

/// Coupure au milieu d'un fichier : rien d'incomplet n'est montré, la dernière version reste avec sa date, puis tout reprend.
#[test]
fn a_cut_connection_keeps_the_last_version() {
    let (_lock, dir) = home("cut");
    let shelf = shelf();
    for (protocol, port) in [(Protocol::Sftp, ssh::start(&shelf, 1, russh::MethodKind::Password)), (Protocol::Ftp, start_ftp(&shelf, FtpKind { facts: true, tls: None }))] {
        shelf.lock().unwrap().put(1, "Ancienne", 100.0, 1000);
        let mut p = Player::new(protocol, "127.0.0.1", port);
        p.cfg.server.slot = 1;
        p.connect(PASSWORD);
        if protocol == Protocol::Sftp {
            p.accept_key();
        }
        p.until("lue", |p| p.money() == Some(100.0));
        let date = p.save().modified;
        assert!(date.is_some());
        // une connexion inactive coupée : reprise sans rien dire
        p.spend(200);
        shelf.lock().unwrap().hang_up();
        p.spend(200);
        assert!(p.save().status() == Status::Ready);
        shelf.lock().unwrap().cut = Some("farms.xml".into());
        shelf.lock().unwrap().put(1, "Ancienne", 150.0, 1040);
        p.until("coupée", |p| matches!(p.view().trouble, Some(Trouble::Lost | Trouble::Timeout)));
        assert_eq!((p.money(), p.save().status(), p.view().step), (Some(100.0), Status::Ready, Step::Retrying), "{protocol:?}");
        assert_eq!(p.save().modified, date, "la date montrée est celle de ce qui est affiché");
        assert!(crate::pages::source::kept_text(Lang::Fr, &p.save()).is_some());
        shelf.lock().unwrap().cut = None;
        p.until("reprise", |p| p.money() == Some(150.0) && p.view().trouble.is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

// --- faux transport ----------------------------------------------------------------------------------------------------------------

type Script = Box<dyn FnMut(&mut Disk, &str) + Send>;

/// Le disque lu directement ; `before` agit avant chaque demande, comme un jeu qui enregistre pendant la lecture.
struct Fake {
    shelf: Shelf,
    before: Arc<Mutex<Script>>,
}

impl Fake {
    fn ask(&self, what: String) -> std::sync::MutexGuard<'_, Disk> {
        let mut disk = self.shelf.lock().unwrap();
        (self.before.lock().unwrap())(&mut disk, &what);
        disk.asked.push(what);
        disk
    }
}

fn found((name, kind, size, date): (String, Kind, u64, u32)) -> Entry {
    Entry { name, kind, size: Some(size), modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(date.into())), raw: String::new() }
}

impl Transport for Fake {
    fn list(&mut self, dir: &str) -> Reply<Vec<Entry>> {
        let disk = self.ask(format!("LIST {dir}"));
        if dir == COPIES && disk.cut_copies {
            return Err(Fault::Lost);
        }
        let list = disk.list(dir).ok_or(Fault::Gone)?;
        drop(disk);
        sorted(list.into_iter().map(found).collect())
    }
    fn stamp(&mut self, dir: &str, name: &str) -> Reply<Option<Entry>> {
        Ok(self.ask(format!("STAT {dir}")).get(&format!("{dir}/{name}")).map(|(bytes, date)| found((name.into(), Kind::File, bytes.len() as u64, date))))
    }
    fn read(&mut self, dir: &str, file: &Entry, max: u64) -> Reply<Vec<u8>> {
        let (mut bytes, _) = self.ask(format!("RETR {dir}/{}", file.name)).get(&format!("{dir}/{}", file.name)).ok_or(Fault::Gone)?;
        bytes.truncate(max as usize + 1);
        Ok(bytes)
    }
}

fn fake(shelf: &Shelf, before: Script) -> Remote {
    let (shelf, before) = (shelf.clone(), Arc::new(Mutex::new(before)));
    Remote::with(quick(), Arc::new(move |_, _, _, _, _| Ok(Box::new(Fake { shelf: shelf.clone(), before: before.clone() }))))
}

#[test]
fn a_save_being_written_is_never_shown() {
    let (_lock, dir) = home("writing");
    let shelf = shelf();
    // pendant les trois premières lectures de farms.xml, le jeu réécrit la sauvegarde : l'argent change après avoir lu la carrière
    let mut left = 3;
    let writing = move |disk: &mut Disk, what: &str| {
        if left > 0 && what == "RETR savegame1/farms.xml" {
            left -= 1;
            disk.put(1, "Ancienne", 1000.0 + left as f64, 3000 - left);
        }
    };
    let mut p = Player::with(Protocol::Sftp, "exemple", 1, fake(&shelf, Box::new(writing)));
    p.cfg.server.slot = 1;
    p.connect(PASSWORD);
    let start = Instant::now();
    while p.money().is_none() {
        p.step();
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", p.view());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(p.money(), Some(1000.0), "la première montrée est la dernière écrite, une fois le calme revenu");

    // un fichier écrit après la lecture, sans que la date de la carrière bouge : vu à la vérification suivante
    let farms = on_a_server("Ancienne", 1234.0).remove(1).1;
    shelf.lock().unwrap().files.insert("savegame1/farms.xml".into(), (farms, 3001));
    p.until("retardataire", |p| p.money() == Some(1234.0));

    // fichier coupé : refusé, l'ancien état reste, et il n'est pas téléchargé en boucle
    p.spend(300);
    shelf.lock().unwrap().put(1, "Ancienne", 5.0, 4000);
    let half = |disk: &mut Disk| disk.files.get_mut("savegame1/farms.xml").map(|f| f.0.truncate(60));
    half(&mut shelf.lock().unwrap());
    p.until("coupé", |p| p.view().trouble == Some(Trouble::Save(Problem::Unreadable("farms.xml"))));
    assert_eq!(p.money(), Some(1234.0));
    shelf.lock().unwrap().put(1, "Ancienne", 6.0, 4001);
    p.until("complet", |p| p.money() == Some(6.0) && p.view().trouble.is_none());
    // la sauvegarde disparaît, puis revient
    let kept = std::mem::take(&mut shelf.lock().unwrap().files);
    p.until("disparue", |p| p.view().trouble == Some(Trouble::SaveGone));
    shelf.lock().unwrap().files = kept;
    p.until("revenue", |p| p.view().trouble.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

fn at(seconds: u64) -> Option<SystemTime> {
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
}

/// Un joueur qui suit déjà l'emplacement `slot` d'un disque lu directement.
fn following(shelf: &Shelf, slot: u32, before: Script) -> Player {
    let mut p = Player::with(Protocol::Sftp, "exemple", 1, fake(shelf, before));
    p.cfg.server.slot = slot;
    p.connect(PASSWORD);
    p
}

const T1: &str = "2026-12-30_09-50";
const T2: &str = "2026-12-30_10-00";
const T3: &str = "2026-12-30_10-10";

/// Par les vrais protocoles : emplacement en retard, emplacement qui n'existe que dans les copies, puis `savegameN` qui rattrape.
#[test]
fn copies_are_read_when_the_savegame_is_late_or_missing() {
    let (_lock, dir) = home("copies");
    let (config, roots) = certificate();
    let kinds = [(Protocol::Sftp, FtpKind::default()), (Protocol::Ftp, FtpKind { facts: true, tls: None }), (Protocol::Ftp, FtpKind::default()), (Protocol::Ftps, FtpKind { facts: true, tls: Some(config) })];
    for (protocol, kind) in kinds {
        let shelf = shelf();
        {
            let mut disk = shelf.lock().unwrap();
            disk.copy(1, T1, "Ancienne", 140.0, 2010);
            disk.copy(1, T2, "Ancienne", 150.0, 2020);
            disk.copy(7, T2, "Neuve", 700.0, 3000);
        }
        let port = if protocol == Protocol::Sftp { ssh::start(&shelf, 1, russh::MethodKind::Password) } else { start_ftp(&shelf, kind) };
        let mut p = Player::with(protocol, "localhost", port, trusting(roots.clone()));
        p.connect(PASSWORD);
        if protocol == Protocol::Sftp {
            p.accept_key();
        }
        p.until("choix", |p| p.view().step == Step::ChooseSave);
        let saves: Vec<_> = p.view().saves.iter().map(|s| (s.slot, s.name.clone())).collect();
        assert_eq!(saves, vec![(7, "Neuve".into()), (1, "Ancienne".into()), (2, "Récente".into())], "{protocol:?}");

        p.cfg.server.slot = 7;
        p.until("seulement dans les copies", |p| p.money() == Some(700.0));
        assert!(p.save().copy && p.view().trouble.is_none(), "{protocol:?}");
        p.cfg.server.slot = 2;
        p.until("dossier normal", |p| p.money() == Some(200.0));
        assert!(!p.save().copy, "{protocol:?}");
        p.cfg.server.slot = 1;
        p.until("la copie la plus récente", |p| p.money() == Some(150.0));
        assert!(p.save().copy, "{protocol:?}");
        for lang in Lang::ALL {
            let text = crate::pages::source::origin_text(lang, &p.save()).unwrap();
            assert!(text.contains(tr(lang, "source.nothing_newer")) && !text.contains(['{', '?']), "{text}");
        }

        // rien ne change : rien n'est téléchargé
        p.spend(300);
        let reads = shelf.lock().unwrap().reads();
        p.spend(400);
        assert_eq!(shelf.lock().unwrap().reads(), reads, "{protocol:?}");

        // une copie de plus, puis le dossier rattrape la même date : à égalité, c'est lui
        shelf.lock().unwrap().copy(1, T3, "Ancienne", 160.0, 2030);
        p.until("nouvelle copie", |p| p.money() == Some(160.0) && p.save().copy);
        shelf.lock().unwrap().put(1, "Ancienne", 161.0, 2030);
        p.until("égalité", |p| p.money() == Some(161.0) && !p.save().copy);
        let bases = std::fs::read_dir(crate::history::base_dir()).unwrap().flatten().filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(&p.cfg.server.history_base()) && name.ends_with(".sqlite")
        });
        assert_eq!(bases.count(), 1, "une copie garde l'historique de son emplacement");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Le nom d'une copie ne décide de rien, et un serveur sain ne la télécharge jamais.
#[test]
fn only_the_date_of_the_file_makes_a_copy_win() {
    let (_lock, dir) = home("copy_dates");
    let shelf = shelf();
    // la copie nommée à l'heure T contient la sauvegarde d'avant
    shelf.lock().unwrap().copy(1, "2099-01-01_00-00", "Ancienne", 90.0, 990);
    let mut p = following(&shelf, 1, Box::new(|_, _| {}));
    p.until("serveur sain", |p| p.money() == Some(100.0));
    let start = shelf.lock().unwrap().asked.len();
    p.spend(600);
    {
        let disk = shelf.lock().unwrap();
        assert!(!disk.asked.iter().any(|a| a.starts_with("RETR savegameBackup")), "{:?}", disk.asked);
        // un tour : la date du dossier, la liste des copies, la date de la dernière (et une seule vérification après la lecture)
        let later = &disk.asked[start..];
        let looks = later.iter().filter(|a| *a == "STAT savegame1").count();
        assert!(looks >= 2 && later.len() <= 3 * (looks + 1) + 1, "{later:?}");
    }
    assert!(!p.save().copy);

    // le dossier prend du retard, puis une sauvegarde plus ancienne y est restaurée avec une date plus récente
    shelf.lock().unwrap().copy(1, "2099-01-01_00-10", "Ancienne", 300.0, 1500);
    p.until("copie en avance", |p| p.money() == Some(300.0));
    assert_eq!((p.save().copy, p.save().modified), (true, at(1500)));
    shelf.lock().unwrap().put(1, "Ancienne", 50.0, 1600);
    p.until("restaurée", |p| p.money() == Some(50.0));
    assert_eq!((p.save().copy, p.save().modified), (false, at(1600)));

    // le dossier disparaît : la copie ; il revient : lui, même s'il n'était plus dans la liste
    let mut kept = shelf.lock().unwrap().files.clone();
    kept.retain(|path, _| path.starts_with("savegame1/"));
    shelf.lock().unwrap().remove("savegame1");
    p.until("dossier absent", |p| p.money() == Some(300.0) && p.save().copy);
    shelf.lock().unwrap().files.append(&mut kept);
    p.until("dossier revenu", |p| p.money() == Some(50.0) && !p.save().copy);

    // sans date sûre, on ne sait pas dire laquelle est la plus récente
    let entry = |modified| Entry { name: "x".into(), kind: Kind::File, size: None, modified, raw: String::new() };
    let newer = |a, b| link::newer(&entry(a), Some(&entry(b)));
    assert!(newer(at(2), at(1)) && !newer(at(1), at(1)) && !newer(at(1), at(2)) && !newer(None, at(1)) && !newer(at(1), None));
    let _ = std::fs::remove_dir_all(dir);
}

/// `savegameBackup` absent, fermé, ou qui fait couper la connexion : la partie se lit comme avant.
#[test]
fn unreadable_copies_change_nothing() {
    let (_lock, dir) = home("no_copies");
    for case in ["absent", "fermé", "coupe"] {
        let shelf = shelf();
        if case != "absent" {
            shelf.lock().unwrap().copy(1, T1, "Ancienne", 500.0, 5000);
        }
        shelf.lock().unwrap().no_copies = case == "fermé";
        let files = shelf.clone();
        let remote = Remote::with(quick(), Arc::new(move |_, _, _, _, _| {
            let disk = Fake { shelf: files.clone(), before: Arc::new(Mutex::new(Box::new(|_, _| {}))) };
            Ok(if case == "coupe" { Box::new(Cutter(disk)) as Box<dyn Transport> } else { Box::new(disk) })
        }));
        let mut p = Player::with(Protocol::Sftp, "exemple", 1, remote);
        p.cfg.server.slot = 1;
        p.connect(PASSWORD);
        p.until(case, |p| p.money() == Some(100.0) && p.view().trouble.is_none());
        p.spend(400);
        assert!(!p.save().copy && p.view().step == Step::Following, "{case} : {:?}", p.view());
        shelf.lock().unwrap().put(1, "Ancienne", 101.0, 1100);
        p.until(case, |p| p.money() == Some(101.0));
        let asked = shelf.lock().unwrap().asked.iter().filter(|a| *a == "LIST savegameBackup").count();
        assert!(case != "absent" || asked == 0);
        assert!(case != "coupe" || asked == 2, "{asked} demandes");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Une copie en avance est affichée, puis `savegameBackup` se ferme, déborde ou fait couper la connexion : elle reste, l'écran le dit, rien
/// n'est retéléchargé, et tout reprend sans le joueur. Seule une partie plus récente, ou un dossier vraiment supprimé, la remplace.
#[test]
fn a_shown_copy_stays_when_the_copies_cannot_be_listed() {
    let (_lock, dir) = home("copies_lost");
    for (case, protocol) in [("fermé", Protocol::Sftp), ("fermé", Protocol::Ftp), ("déborde", Protocol::Ftp), ("coupe", Protocol::Ftps)] {
        let shelf = shelf();
        shelf.lock().unwrap().copy(1, T1, "Ancienne", 150.0, 2000);
        // « coupe » : par le faux transport
        let mut p = match protocol {
            Protocol::Sftp => Player::new(protocol, "127.0.0.1", ssh::start(&shelf, 1, russh::MethodKind::Password)),
            Protocol::Ftp => Player::new(protocol, "127.0.0.1", start_ftp(&shelf, FtpKind { facts: true, tls: None })),
            Protocol::Ftps => Player::with(protocol, "exemple", 1, fake(&shelf, Box::new(|_, _| {}))),
        };
        p.cfg.server.slot = 1;
        p.connect(PASSWORD);
        if protocol == Protocol::Sftp {
            p.accept_key();
        }
        let break_it = |on: bool| {
            let mut disk = shelf.lock().unwrap();
            match case {
                "fermé" => disk.no_copies = on,
                "coupe" => disk.cut_copies = on,
                _ => disk.odd_copies = (0..if on { MAX_ENTRIES + 1 } else { 0 }).map(|i| (format!("d{i}"), Kind::Dir)).collect(),
            }
        };
        let fetched = || shelf.lock().unwrap().asked.iter().filter(|a| a.starts_with("RETR") && a.ends_with("farms.xml")).count();
        p.until(case, |p| p.money() == Some(150.0) && p.save().copy);
        p.spend(300);
        let (before, date) = (fetched(), p.save().modified);
        for _ in 0..2 {
            break_it(true);
            p.until(case, |p| p.view().trouble == Some(if case == "coupe" { Trouble::Lost } else { Trouble::Copies }));
            // bien plus que les deux échecs après lesquels une copie jamais lue n'est plus demandée
            p.spend(900);
            assert_eq!((p.money(), p.save().copy, p.save().modified, p.view().step == Step::Stopped), (Some(150.0), true, date, false), "{case} {protocol:?}");
            break_it(false);
            p.until(case, |p| p.view().trouble.is_none() && p.view().step == Step::Following);
        }
        assert_eq!((p.money(), fetched()), (Some(150.0), before), "{case} {protocol:?} : rien n'est retéléchargé");

        // une copie de plus est suivie ; puis la partie rattrape son retard pendant que les copies ne se lisent pas
        shelf.lock().unwrap().copy(1, T2, "Ancienne", 160.0, 2060);
        p.until(case, |p| p.money() == Some(160.0));
        break_it(true);
        p.spend(300);
        shelf.lock().unwrap().put(1, "Ancienne", 170.0, 2120);
        p.until(case, |p| p.money() == Some(170.0) && !p.save().copy);
        break_it(false);

        // `savegameBackup` supprimé : il n'y a plus que la partie, même plus ancienne
        shelf.lock().unwrap().copy(1, T3, "Ancienne", 180.0, 2180);
        p.remote.send(Order::Refresh);
        p.until(case, |p| p.money() == Some(180.0) && p.save().copy);
        shelf.lock().unwrap().remove(COPIES);
        p.until(case, |p| p.money() == Some(170.0) && !p.save().copy && p.view().trouble.is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Des couches lentes à venir : la ferme est mise à jour sans les attendre toutes, elles finissent par arriver sans être redemandées, et
/// une demande du joueur passe entre deux couches.
#[test]
fn slow_layers_do_not_hold_the_farm_or_the_player() {
    use crate::soil::{Detail, LAYERS};
    let (_lock, dir) = home("slow_layers");
    let (docs, game) = crate::soil::tests::world("remote_slow_layers", &["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"]);
    let shelf = shelf();
    let put = |money: f64, date: u32| {
        let mut disk = shelf.lock().unwrap();
        for (name, bytes) in crate::save::tests::fields_on_a_server(money) {
            disk.files.insert(format!("savegame1/{name}"), (bytes, date));
        }
    };
    let asked = || -> Vec<usize> {
        let disk = shelf.lock().unwrap();
        LAYERS.iter().map(|l| disk.asked.iter().filter(|a| **a == format!("RETR savegame1/{l}")).count()).collect()
    };
    let open = |layers: u64| {
        let files = shelf.clone();
        let timing = Timing { layers: Duration::from_millis(layers), ..quick() };
        let remote = Remote::with(timing, Arc::new(move |_, _, _, _, _| Ok(Box::new(Slow(Fake { shelf: files.clone(), before: Arc::new(Mutex::new(Box::new(|_, _| {}))) })))));
        let mut p = Player::with(Protocol::Sftp, "exemple", 1, remote);
        p.cfg.game_dir = game.display().to_string();
        crate::save::tests::give_mods(p.follower.as_mut().unwrap(), &p.cfg, &docs);
        p.cfg.server.slot = 1;
        p.connect(PASSWORD);
        p
    };
    let detail = |p: &Player| p.save().ground.detail;

    // trois couches par tour
    put(100.0, 1000);
    let mut p = open(400);
    p.until("toutes les couches", |p| p.money() == Some(100.0) && detail(p) == Detail::Full);
    assert_eq!(asked(), vec![1; LAYERS.len()]);
    put(110.0, 1060);
    p.until("la ferme d'abord", |p| p.money() == Some(110.0));
    assert_eq!(detail(&p), Detail::Pending);
    p.until("puis ses couches", |p| detail(p) == Detail::Full);
    assert_eq!((asked(), p.money()), (vec![2; LAYERS.len()], Some(110.0)));
    drop(p);

    // sans délai qui compte : c'est le joueur qui interrompt
    shelf.lock().unwrap().asked.clear();
    let mut p = open(60_000);
    let total = || asked().iter().sum::<usize>();
    p.until("première couche", |_| total() > 0);
    let root = || shelf.lock().unwrap().asked.iter().filter(|a| *a == "LIST .").count();
    let before = root();
    p.remote.send(Order::Refresh);
    p.until("actualisée", |_| root() > before);
    assert!(total() < LAYERS.len() / 2, "{} couches avant d'obéir", total());
    p.cfg.server.slot = 2;
    p.until("autre sauvegarde", |p| p.money() == Some(200.0));
    assert!(total() < LAYERS.len(), "{} couches avant d'obéir", total());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Un serveur qui met 150 ms à envoyer chaque couche du terrain.
struct Slow(Fake);

impl Transport for Slow {
    fn list(&mut self, dir: &str) -> Reply<Vec<Entry>> {
        self.0.list(dir)
    }
    fn stamp(&mut self, dir: &str, name: &str) -> Reply<Option<Entry>> {
        self.0.stamp(dir, name)
    }
    fn read(&mut self, dir: &str, file: &Entry, max: u64) -> Reply<Vec<u8>> {
        let read = self.0.read(dir, file, max);
        if crate::soil::LAYERS.contains(&file.name.as_str()) {
            std::thread::sleep(Duration::from_millis(150));
        }
        read
    }
}

/// Un serveur qui raccroche quand on lui demande la liste des copies.
struct Cutter(Fake);

impl Transport for Cutter {
    fn list(&mut self, dir: &str) -> Reply<Vec<Entry>> {
        let found = self.0.list(dir);
        if dir == COPIES { Err(Fault::Lost) } else { found }
    }
    fn stamp(&mut self, dir: &str, name: &str) -> Reply<Option<Entry>> {
        self.0.stamp(dir, name)
    }
    fn read(&mut self, dir: &str, file: &Entry, max: u64) -> Reply<Vec<u8>> {
        self.0.read(dir, file, max)
    }
}

/// Une copie incomplète, coupée ou supprimée pendant la lecture n'est jamais montrée ; la précédente, ou ce qui est affiché, reste.
#[test]
fn a_copy_being_written_or_deleted_is_never_shown() {
    let (_lock, dir) = home("copy_writing");
    let shelf = shelf();
    shelf.lock().unwrap().copy(1, T1, "Ancienne", 110.0, 1100);
    shelf.lock().unwrap().copy(1, T2, "Ancienne", 120.0, 1200);
    // la copie T2 disparaît au milieu de sa lecture
    let gone = copy_dir(1, T2);
    let deleting = move |disk: &mut Disk, what: &str| {
        if what == format!("RETR {gone}/farms.xml") {
            disk.remove(&gone);
        }
    };
    let mut p = following(&shelf, 1, Box::new(deleting));
    p.until("la copie d'avant", |p| p.money().is_some());
    assert_eq!((p.money(), p.save().copy), (Some(110.0), true));

    // la suivante arrive fichier par fichier : rien n'en est montré avant la fin
    let mut whole = Disk::default();
    whole.copy(1, T3, "Ancienne", 130.0, 1300);
    let path = |file: &str| format!("{}/{file}", copy_dir(1, T3));
    let cut = |bytes: &[u8]| bytes[..bytes.len() / 2].to_vec();
    let order = ["careerSavegame.xml", "environment.xml", "farmland.xml", "farms.xml", "fields.xml", "placeables.xml", "vehicles.xml"];
    for file in order {
        let (bytes, date) = whole.files[&path(file)].clone();
        for part in [Vec::new(), cut(&bytes), bytes] {
            assert_eq!(p.money(), Some(110.0), "avant {file}");
            shelf.lock().unwrap().files.insert(path(file), (part, date));
            p.spend(150);
        }
    }
    p.until("copie complète", |p| p.money() == Some(130.0) && p.view().trouble.is_none());

    // toutes les copies s'abîment : pas de retour au vieux dossier, et pas de téléchargements en boucle
    {
        let mut disk = shelf.lock().unwrap();
        disk.remove(&copy_dir(1, T1));
        disk.files.insert(path("farms.xml"), (b"<farms>".to_vec(), 1301));
        disk.files.get_mut(&path("careerSavegame.xml")).unwrap().1 = 1301;
    }
    p.until("abîmée", |p| matches!(p.view().trouble, Some(Trouble::Save(_))));
    let reads = shelf.lock().unwrap().reads();
    p.spend(500);
    assert_eq!((p.money(), p.save().modified), (Some(130.0), at(1300)));
    let more = shelf.lock().unwrap().reads() - reads;
    assert!(more <= 3 * WANTED.len(), "{more} lectures");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn names_of_copies_are_exact() {
    assert_eq!(copy_of("savegame3_backup2026-12-30_10-00"), Some(3));
    let traps = [
        "savegame3_backupLatest.txt", "savegame3_backup", "savegame03_backup2026-12-30_10-00", "savegame0_backup2026-12-30_10-00", "savegame3_backup2026-12-30_10-00/..",
        "savegame3_backup2026-12-30_10-00 ", "savegame3_backup2026-13-30_10-00", "savegame3_backup2026-12-30_24-00", "savegame3_backup2026-12-30_10:00", "savegame3_backup+026-12-30_10-00",
        "savegame3_backup２026-12-30_10", "../savegame3_backup2026-12-30_10-00", "savegame3_backup2026-12-30_10-00_backup2026-12-30_10-00", "Savegame3_backup2026-12-30_10-00",
    ];
    assert!(traps.iter().all(|t| copy_of(t).is_none()), "{:?}", traps.iter().find(|t| copy_of(t).is_some()));
    let server = |folder: &str| Server { folder: folder.into(), ..Default::default() };
    assert_eq!((server("").inside(COPIES), server("/").inside(COPIES), server("/p").inside(COPIES)), ("savegameBackup".into(), "/savegameBackup".into(), "/p/savegameBackup".into()));

    // un lien, un fichier ou un nom piégé n'est jamais suivi ; `savegameBackup` lui-même peut être un lien
    let (_lock, dir) = home("copy_names");
    let shelf = shelf();
    shelf.lock().unwrap().copy(4, T1, "Vraie", 400.0, 4000);
    shelf.lock().unwrap().odd_copies = traps.iter().map(|t| (t.to_string(), Kind::Dir)).chain([(format!("savegame5_backup{T1}"), Kind::Other), (format!("savegame6_backup{T1}"), Kind::File)]).collect();
    let ports = [(Protocol::Sftp, ssh::start(&shelf, 1, russh::MethodKind::Password)), (Protocol::Ftp, start_ftp(&shelf, FtpKind { facts: true, tls: None }))];
    for (protocol, port) in ports {
        let mut p = Player::new(protocol, "127.0.0.1", port);
        p.connect(PASSWORD);
        if protocol == Protocol::Sftp {
            p.accept_key();
        }
        p.until("choix", |p| p.view().step == Step::ChooseSave);
        assert_eq!(p.view().saves.iter().map(|s| s.slot).collect::<Vec<_>>(), vec![4, 2, 1], "{protocol:?}");
        let disk = shelf.lock().unwrap();
        assert!(!disk.asked.iter().any(|a| a.contains("..") || a.contains("savegame3") || a.contains("savegame5") || a.contains("savegame6")), "{:?}", disk.asked);
    }
    let linked = self::shelf();
    linked.lock().unwrap().odd = vec![(COPIES.into(), true)];
    let mut p = following(&linked, 1, Box::new(|_, _| {}));
    p.until("lien", |p| p.money() == Some(100.0));
    assert!(!linked.lock().unwrap().asked.iter().any(|a| a.contains(COPIES)));
    let _ = std::fs::remove_dir_all(dir);
}

/// Les couches viennent du même dossier que le reste, partie ou copie. D'une copie à la suivante, seules celles qui ont changé sont
/// redemandées ; entre une copie et la partie, toutes le sont, même à date et taille égales.
#[test]
fn ground_layers_come_from_the_folder_that_is_read() {
    use crate::soil::{Detail, LAYERS};
    let (_lock, dir) = home("copy_layers");
    let (docs, game) = crate::soil::tests::world("remote_copy_layers", &["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"]);
    let shelf: Shelf = Arc::default();
    let lime = "infoLayer_limeLevel.grle";
    // `lime_date` : les autres couches gardent la date 1000, comme un hébergeur qui recopie sans changer les dates
    let put = |to: &str, money: f64, date: u32, lime_date: u32| {
        let mut disk = shelf.lock().unwrap();
        for (name, bytes) in crate::save::tests::fields_on_a_server(money) {
            let date = if name == lime { lime_date } else if LAYERS.contains(&name) { 1000 } else { date };
            disk.files.insert(format!("{to}/{name}"), (bytes, date));
        }
        for (name, bytes) in [("vehicles.xml", "<vehicles></vehicles>"), ("placeables.xml", "<placeables></placeables>")] {
            disk.files.entry(format!("{to}/{name}")).or_insert((bytes.into(), date));
        }
    };
    // ce qui a été téléchargé depuis le dernier appel
    let fetched = || -> Vec<String> { shelf.lock().unwrap().asked.drain(..).filter_map(|a| a.strip_prefix("RETR ").map(String::from)).collect() };
    let layers = |fetched: &[String], from: &str| LAYERS.iter().filter(|l| fetched.contains(&format!("{from}/{l}"))).count();
    let only = |fetched: &[String], from: &str| fetched.iter().all(|f| f.starts_with(&format!("{from}/")));
    let (c1, c2, c3) = (copy_dir(1, T1), copy_dir(1, T2), copy_dir(1, T3));

    put(&c1, 100.0, 1000, 1000);
    let mut p = Player::with(Protocol::Sftp, "exemple", 1, fake(&shelf, Box::new(|_, _| {})));
    p.cfg.game_dir = game.display().to_string();
    crate::save::tests::give_mods(p.follower.as_mut().unwrap(), &p.cfg, &docs);
    p.cfg.server.slot = 1;
    p.connect(PASSWORD);
    let ready = |money: f64, copy: bool| move |p: &Player| p.money() == Some(money) && p.save().copy == copy && p.save().ground.detail == Detail::Full;
    p.until("copie avec ses couches", ready(100.0, true));
    p.spend(300);
    let first = fetched();
    assert!(only(&first, &c1) && layers(&first, &c1) == LAYERS.len(), "{first:?}");
    assert_eq!(first.iter().filter(|f| f.ends_with(lime)).count(), 1);

    // le dossier de copie change à chaque enregistrement : une seule couche a changé
    for (to, money, date) in [(&c2, 110.0, 1100), (&c3, 120.0, 1200)] {
        put(to, money, date, date);
        p.until("copie suivante", ready(money, true));
        p.spend(300);
        let next = fetched();
        assert!(only(&next, to) && layers(&next, to) == 1 && next.contains(&format!("{to}/{lime}")), "{next:?}");
    }

    // la partie revient, avec des couches de même date et de même taille : aucune de celles des copies ne sert
    put("savegame1", 130.0, 1300, 1200);
    p.until("la partie", ready(130.0, false));
    p.spend(300);
    let own = fetched();
    assert!(only(&own, "savegame1") && layers(&own, "savegame1") == LAYERS.len(), "{own:?}");

    // et l'inverse ; une couche qui manque dans la copie manque à l'écran, sans être prise dans la partie
    let last = copy_dir(1, "2026-12-30_10-20");
    put(&last, 140.0, 1400, 1200);
    shelf.lock().unwrap().files.remove(&format!("{last}/densityMap_fruits.gdm"));
    p.until("copie sans une couche", |p| p.money() == Some(140.0) && p.save().copy);
    p.spend(300);
    let back = fetched();
    assert!(only(&back, &last) && layers(&back, &last) == LAYERS.len() - 1, "{back:?}");
    assert_eq!(p.save().ground.detail, Detail::Single);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Sans date sûre (liste FTP ancienne), une couche d'une autre copie est redemandée ; dans le même dossier, non. Et une couche que la
/// connexion ne finit jamais de recevoir n'empêche pas de suivre les copies, avec un nombre d'essais borné à chacune.
#[test]
fn layers_of_copies_stay_bounded_and_need_a_sure_date() {
    use crate::soil::{Detail, LAYERS};
    let (_lock, dir) = home("copy_layers_ftp");
    let (docs, game) = crate::soil::tests::world("remote_copy_layers_ftp", &["decoFoliage", "wheat", "mystery", "grape", "grass", "meadow"]);
    let shelf: Shelf = Arc::default();
    let put = |to: &str, money: f64, date: u32| {
        let mut disk = shelf.lock().unwrap();
        for (name, bytes) in crate::save::tests::fields_on_a_server(money).into_iter().chain([("vehicles.xml", b"<vehicles></vehicles>".to_vec()), ("placeables.xml", b"<placeables></placeables>".to_vec())]) {
            disk.files.insert(format!("{to}/{name}"), (bytes, if LAYERS.contains(&name) { 1000 } else { date }));
        }
    };
    let asked = |name: &str| shelf.lock().unwrap().asked.iter().filter(|a| **a == format!("RETR {name}")).count();
    put(&copy_dir(1, T1), 100.0, 1000);
    let mut p = Player::new(Protocol::Ftp, "127.0.0.1", start_ftp(&shelf, FtpKind::default()));
    p.cfg.game_dir = game.display().to_string();
    crate::save::tests::give_mods(p.follower.as_mut().unwrap(), &p.cfg, &docs);
    p.cfg.server.slot = 1;
    p.connect(PASSWORD);
    p.until("première copie", |p| p.money() == Some(100.0) && p.save().ground.detail == Detail::Full);
    p.spend(400);
    assert!(LAYERS.iter().all(|l| asked(l) == 1), "rien n'a changé");
    put(&copy_dir(1, T2), 110.0, 1100);
    p.until("copie suivante", |p| p.money() == Some(110.0) && p.save().ground.detail == Detail::Full);
    assert!(LAYERS.iter().all(|l| asked(l) == 2), "la date ne dit pas si elles ont changé");

    let fruits = "densityMap_fruits.gdm";
    shelf.lock().unwrap().cut = Some(fruits.into());
    for (i, when) in [T3, "2026-12-30_10-20"].into_iter().enumerate() {
        let (money, before) = (120.0 + i as f64, asked(fruits));
        put(&copy_dir(1, when), money, 1200 + i as u32);
        p.until("sans elle", |p| p.money() == Some(money));
        assert_eq!((p.save().ground.detail, p.save().copy), (Detail::Single, true));
        assert!(asked(fruits) - before <= 4, "{} essais", asked(fruits) - before);
    }
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(docs.parent().unwrap());
}

/// Balles, prix ou contrats illisibles dans une copie : le reste se lit, et le fichier qui arrive ensuite est vu.
#[test]
fn a_copy_without_its_spare_files_is_still_read() {
    let (_lock, dir) = home("copy_spare");
    let shelf = shelf();
    let path = |file: &str| format!("{}/{file}", copy_dir(1, T1));
    {
        let mut disk = shelf.lock().unwrap();
        disk.copy(1, T1, "Ancienne", 150.0, 2000);
        disk.files.insert(path("items.xml"), (Vec::new(), 2000));
        disk.files.insert(path("missions.xml"), (b"<missions><plow".to_vec(), 2000));
    }
    let mut p = following(&shelf, 1, Box::new(|_, _| {}));
    p.until("copie lue", |p| p.money() == Some(150.0) && p.save().copy);
    assert!(p.save().no_items && p.save().no_contracts && p.save().no_economy);
    p.spend(300);
    let mut disk = shelf.lock().unwrap();
    disk.copy(1, T2, "Ancienne", 160.0, 2100);
    disk.files.insert(format!("{}/items.xml", copy_dir(1, T2)), (b"<items></items>".to_vec(), 2100));
    disk.files.insert(format!("{}/missions.xml", copy_dir(1, T2)), (b"<missions></missions>".to_vec(), 2100));
    drop(disk);
    p.until("copie entière", |p| p.money() == Some(160.0));
    assert!(!p.save().no_items && !p.save().no_contracts);
    let _ = std::fs::remove_dir_all(dir);
}

/// Passer de la partie à une copie, ou l'inverse, avec des données plus anciennes ne notifie rien, et ce qui a déjà été notifié ne l'est
/// pas une deuxième fois au retour. Une partie vraiment restaurée notifie de nouveau dès la sauvegarde suivante.
#[test]
fn changing_folder_never_notifies_old_news() {
    thread_local!(static SENT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) });
    let (_lock, dir) = home("copy_notify");
    let shelf: Shelf = Arc::default();
    let put = |to: &str, money: f64, date: u32, minutes: i64, ids: &[&str]| {
        let one = |id: &&str| format!("<plowMission uniqueId=\"{id}\" status=\"RUNNING\" farmId=\"1\"><endDate endDay=\"10\" endDayTime=\"{}\"/></plowMission>", (minutes + 300) * 60_000);
        let mut made = Disk::default();
        made.copy(1, T1, "Ancienne", money, date);
        let more = [("environment.xml", crate::save::tests::environment(minutes as f64)), ("missions.xml", format!("<missions>{}</missions>", ids.iter().map(one).collect::<String>()))];
        let mut disk = shelf.lock().unwrap();
        for (path, file) in made.files.into_iter().map(|(path, (bytes, _))| (path.rsplit('/').next().unwrap().to_string(), bytes)).chain(more.map(|(f, t)| (f.to_string(), t.into_bytes()))) {
            disk.files.insert(format!("{to}/{path}"), (file, date));
        }
    };
    let copy = |when: &str| copy_dir(1, when);
    put("savegame1", 1.0, 3000, 600, &["a"]);
    put(&copy(T1), 2.0, 2900, 590, &["a", "old"]);
    let mut p = following(&shelf, 1, Box::new(|_, _| {}));
    p.follower.as_mut().unwrap().toast = |title, _| SENT.with(|s| s.borrow_mut().push(title.into()));
    let sent = || SENT.with(|s| s.take().len());
    let shown = |money: f64, copy: bool, alerts: usize| move |p: &Player| p.money() == Some(money) && p.save().copy == copy && p.hist.read().unwrap().current.len() == alerts;
    p.until("première lecture", shown(1.0, false, 1));
    put("savegame1", 3.0, 3060, 620, &["a", "b"]);
    p.until("plus avancée", shown(3.0, false, 2));
    assert_eq!(sent(), 1);

    // le dossier disparaît : la copie est plus ancienne, avec une alerte que la partie n'avait pas ; puis une autre copie, encore en retard
    shelf.lock().unwrap().remove("savegame1");
    p.until("copie plus ancienne", shown(2.0, true, 2));
    put(&copy(T2), 4.0, 2950, 610, &["a", "old", "older"]);
    p.until("copie encore en retard", shown(4.0, true, 3));
    assert_eq!(sent(), 0);
    // il revient tel quel : « b » a déjà été notifiée
    put("savegame1", 3.0, 3060, 620, &["a", "b"]);
    p.until("partie revenue", shown(3.0, false, 2));
    assert_eq!(sent(), 0);
    put("savegame1", 5.0, 3120, 640, &["a", "b", "c"]);
    p.until("suite", shown(5.0, false, 3));
    assert_eq!(sent(), 1);

    // une copie en avance notifie, la partie restaurée derrière elle non, puis la partie reprend
    put(&copy(T3), 6.0, 3200, 660, &["a", "b", "c", "d"]);
    p.until("copie en avance", shown(6.0, true, 4));
    assert_eq!(sent(), 1);
    put("savegame1", 7.0, 3300, 500, &["a", "e"]);
    p.until("restaurée", shown(7.0, false, 2));
    assert_eq!(sent(), 0);
    put("savegame1", 8.0, 3400, 510, &["a", "e", "f"]);
    p.until("la partie reprend", shown(8.0, false, 3));
    assert_eq!(sent(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Un serveur qui envoie toujours plus que la taille annoncée : les essais s'espacent, au-delà même du regard régulier sur la date ; une
/// demande du joueur passe tout de suite, et une lecture réussie remet le délai à zéro.
#[test]
fn a_save_that_never_stops_changing_is_downloaded_less_and_less() {
    let (_lock, dir) = home("changing");
    let shelf = shelf();
    let lying = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (on, honest) = (lying.clone(), shelf.lock().unwrap().files["savegame1/farms.xml"].clone());
    // la liste annonce la vraie taille, l'envoi a un octet de plus
    let lie = move |disk: &mut Disk, what: &str| {
        let mut file = honest.clone();
        if on.load(std::sync::atomic::Ordering::SeqCst) && what == "RETR savegame1/farms.xml" {
            file.0.push(b' ');
        }
        disk.files.insert("savegame1/farms.xml".into(), file);
    };
    let script: Script = Box::new(lie);
    let (files, before) = (shelf.clone(), Arc::new(Mutex::new(script)));
    let timing = Timing { poll: Duration::from_millis(50), retry: Duration::from_millis(50), retry_max: Duration::from_secs(60), ..quick() };
    let remote = Remote::with(timing, Arc::new(move |_, _, _, _, _| Ok(Box::new(Fake { shelf: files.clone(), before: before.clone() }))));
    let mut p = Player::with(Protocol::Sftp, "exemple", 1, remote);
    p.cfg.server.slot = 1;
    p.connect(PASSWORD);
    let tries = || shelf.lock().unwrap().asked.iter().filter(|a| *a == "RETR savegame1/farms.xml").count();
    p.until("change sans fin", |p| p.view().trouble == Some(Trouble::Changing));
    p.spend(3000);
    // 50, 100, 200, 400, 800, 1 600 ms : six ou sept essais, contre une trentaine sans délai croissant
    let before = tries();
    assert!((4..=8).contains(&before), "{before} téléchargements en 3 s");
    assert_eq!((p.view().trouble, p.money()), (Some(Trouble::Changing), None), "et l'écran le dit");

    lying.store(false, std::sync::atomic::Ordering::SeqCst);
    let start = Instant::now();
    p.remote.send(Order::Refresh);
    p.until("à la demande du joueur", |p| p.money() == Some(100.0) && p.view().trouble.is_none());
    assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
    let _ = std::fs::remove_dir_all(dir);
}

/// Un mot de passe saisi pour un serveur n'est jamais remis à un autre, même si les réglages changent au même instant.
#[test]
fn a_password_waits_for_its_own_server() {
    let shelf = shelf();
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let (log, files) = (seen.clone(), shelf.clone());
    let remote = Remote::with(quick(), Arc::new(move |server, password, _, _, _| {
        log.lock().unwrap().push((server.host.clone(), password.expose().into()));
        Ok(Box::new(Fake { shelf: files.clone(), before: Arc::new(Mutex::new(Box::new(|_, _| {}))) }))
    }));
    let server = |host: &str| Server { host: host.into(), user: USER.into(), ..Default::default() };
    let (a, b) = (server("a.exemple"), server("b.exemple"));
    let link = Link::start(&a, None, &remote);
    remote.send(Order::Connect { target: b.target(), password: "pour-b".into() });
    link.sync(&a, None, &remote);
    std::thread::sleep(Duration::from_millis(300));
    assert!(seen.lock().unwrap().is_empty() && link.view().step == Step::NeedPassword);
    let link = Link::start(&b, None, &remote);
    link.sync(&b, None, &remote);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(*seen.lock().unwrap(), vec![("b.exemple".to_string(), "pour-b".to_string())]);
    assert!(vault::read(&b.target()).is_none(), "« Retenir » décoché");
}

/// « Retenir » décoché pendant que l'empreinte attend : le mot de passe sert, mais n'est écrit nulle part. Recoché : il l'est.
#[test]
fn unticking_remember_while_the_key_waits_is_obeyed() {
    let (_lock, dir) = home("untick");
    let shelf = shelf();
    let port = ssh::start(&shelf, 1, russh::MethodKind::Password);
    for ticked_again in [false, true] {
        let mut p = Player::new(Protocol::Sftp, "127.0.0.1", port);
        let target = p.cfg.server.target();
        p.connect(PASSWORD);
        p.until("clé à vérifier", |p| p.view().step == Step::AskKey);
        stop_remembering(&mut p.cfg);
        if ticked_again {
            p.click(|edit, cfg| {
                edit.server.remember = true;
                assert!(edit.connect(cfg), "sans retaper le mot de passe");
            });
        }
        p.accept_key();
        p.until("choix", |p| p.view().step == Step::ChooseSave);
        assert_eq!((vault::read(&target).is_some(), p.cfg.server.remember, p.view().not_kept), (ticked_again, ticked_again, false));
        secret::forget(&target);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// « Oublier » ou changer de serveur pendant l'identification : le serveur accepte juste après, rien n'est remis dans Windows.
#[test]
fn a_forgotten_server_stays_forgotten() {
    let (_lock, dir) = home("forgotten");
    let shelf = shelf();
    let (asked, open_door) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (entered, door, files) = (asked.clone(), open_door.clone(), shelf.clone());
    let remote = Remote::with(quick(), Arc::new(move |_, _, _, _, _| {
        entered.store(true, Ordering::SeqCst);
        while !door.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(Box::new(Fake { shelf: files.clone(), before: Arc::new(Mutex::new(Box::new(|_, _| {}))) }))
    }));
    for replaced in [false, true] {
        asked.store(false, Ordering::SeqCst);
        open_door.store(false, Ordering::SeqCst);
        shelf.lock().unwrap().asked.clear();
        let mut p = Player::with(Protocol::Sftp, "oublie.exemple", 1, remote.clone());
        let target = p.cfg.server.target();
        p.connect(PASSWORD);
        p.until("identification", |_| asked.load(Ordering::SeqCst));
        p.click(|edit, cfg| {
            if replaced {
                edit.server.host = "autre.exemple".into();
                edit.connect(cfg);
            } else {
                edit.forget(cfg);
            }
        });
        // le lecteur n'a pas encore fait son tour : la connexion ne sait rien, et le serveur accepte
        open_door.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while shelf.lock().unwrap().asked.is_empty() {
            assert!(start.elapsed() < Duration::from_secs(20), "la connexion n'a pas continué");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(vault::read(&target).is_none(), "remplacé : {replaced}");
    }

    // une demande pas encore lue est oubliée aussi, même si le joueur revient à ce serveur
    let mut p = Player::with(Protocol::Sftp, "oublie.exemple", 1, remote);
    let server = p.cfg.server.clone();
    asked.store(false, Ordering::SeqCst);
    p.connect(PASSWORD);
    p.click(|edit, cfg| edit.forget(cfg));
    p.cfg.server = server;
    p.spend(400);
    assert_eq!((p.view().step, asked.load(Ordering::SeqCst)), (Step::NeedPassword, false));
    let _ = std::fs::remove_dir_all(dir);
}

/// Des pages SFTP sans fin, d'un seul nom énorme : arrêtées à `MAX_LISTING` octets, pas à `MAX_ENTRIES` pages.
#[test]
fn an_endless_sftp_listing_is_cut_by_its_size() {
    let shelf: Shelf = Arc::new(Mutex::new(Disk { flood: Some(60_000), ..Default::default() }));
    let port = ssh::start(&shelf, 1, russh::MethodKind::Password);
    let server = Server { protocol: Protocol::Sftp, host: "127.0.0.1".into(), port, user: USER.into(), ..Default::default() };
    let attempt = |trusted: Option<&str>| open(&server, &PASSWORD.into(), trusted, &quick(), &Stop::new());
    let Some(Trouble::NewKey(print)) = attempt(None).err() else { panic!("la clé devait être inconnue") };
    let mut transport = attempt(Some(&print)).ok().unwrap();
    assert_eq!(transport.list("."), Err(Fault::TooMany));
    let pages = shelf.lock().unwrap().asked.iter().filter(|a| *a == "PAGE").count();
    assert!(pages <= MAX_LISTING / 60_000 + 1, "{pages} pages lues");
}

/// 421 après le mot de passe (trop d'échecs, bannissement) : il ne repart pas tout seul. À l'accueil, rien n'est parti : on réessaie.
#[test]
fn a_busy_ftp_server_gets_the_password_only_once() {
    let (_lock, dir) = home("busy");
    let shelf = shelf();
    let port = start_ftp(&shelf, FtpKind { facts: true, tls: None });
    let mut p = Player::new(Protocol::Ftp, "127.0.0.1", port);
    shelf.lock().unwrap().busy = Some("PASS");
    p.connect(PASSWORD);
    p.until("coupé", |p| p.view().trouble == Some(Trouble::LoginCut));
    p.spend(700);
    assert_eq!((p.view().step, shelf.lock().unwrap().tries), (Step::Stopped, 1));

    shelf.lock().unwrap().busy = Some("220");
    p.remote.send(Order::Refresh);
    p.until("occupé", |p| p.view().trouble == Some(Trouble::Lost));
    assert_eq!((p.view().step, shelf.lock().unwrap().tries), (Step::Retrying, 1));
    shelf.lock().unwrap().busy = None;
    p.until("choix", |p| p.view().step == Step::ChooseSave);
    assert_eq!(shelf.lock().unwrap().tries, 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// Un serveur qui change de partie à chaque lecture ne remplit pas le disque ; les parties déjà connues continuent.
#[test]
fn a_server_cannot_create_endless_histories() {
    use crate::history::{base_dir, Problem as Trouble, MAX_SERVER_BASES};
    let (_lock, dir) = home("bases");
    let shelf = shelf();
    let mut p = Player::with(Protocol::Sftp, "exemple", 1, fake(&shelf, Box::new(|_, _| {})));
    p.cfg.server.slot = 1;
    let prefix = format!("{}-", p.cfg.server.history_base());
    std::fs::create_dir_all(base_dir()).unwrap();
    for i in 1..MAX_SERVER_BASES {
        std::fs::write(base_dir().join(format!("{prefix}{i}-f1.sqlite")), "").unwrap();
    }
    // celles d'un autre serveur ne comptent pas
    std::fs::write(base_dir().join("serveur-autre-1-f1.sqlite"), "").unwrap();
    let count = || std::fs::read_dir(base_dir()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with(&prefix) && n.ends_with(".sqlite")).count();
    let last = |p: &Player| p.hist.read().unwrap().money.last().map(|m| m.1);
    let problem = |p: &Player| p.hist.read().unwrap().problem.clone();
    p.connect(PASSWORD);
    p.until("la dernière place", |p| p.money() == Some(100.0) && last(p) == Some(100.0));
    assert_eq!((count(), problem(&p)), (MAX_SERVER_BASES, None));
    for i in 1..4 {
        shelf.lock().unwrap().put(1, &format!("Autre {i}"), 1000.0 + i as f64, 2000 + i);
        p.until("autre partie affichée", |p| p.money() == Some(1000.0 + i as f64));
        assert_eq!((count(), problem(&p), last(&p)), (MAX_SERVER_BASES, Some(Trouble::TooMany), None));
    }
    for lang in Lang::ALL {
        let text = Trouble::TooMany.text(lang);
        assert!(text.contains(&MAX_SERVER_BASES.to_string()) && !text.contains('{'), "{text}");
    }
    shelf.lock().unwrap().put(1, "Ancienne", 120.0, 3000);
    p.until("partie connue", |p| p.money() == Some(120.0) && last(p) == Some(120.0));
    assert_eq!((count(), problem(&p)), (MAX_SERVER_BASES, None));
    let _ = std::fs::remove_dir_all(dir);
}

/// Un serveur muet : le délai est tenu, et l'abandonner arrête tout de suite son fil.
#[test]
fn a_silent_server_does_not_hold_anything() {
    let shelf: Shelf = Arc::default();
    let port = listen(&shelf, |stream| std::mem::forget(stream));
    for protocol in Protocol::ALL {
        let server = Server { protocol, host: "127.0.0.1".into(), port, user: USER.into(), ..Default::default() };
        let timing = Timing { idle: Duration::from_millis(400), ..quick() };
        let start = Instant::now();
        assert_eq!(open(&server, &PASSWORD.into(), None, &timing, &Stop::new()).err(), Some(Trouble::Timeout), "{protocol:?}");
        assert!(start.elapsed() < Duration::from_secs(3));

        // délai d'inactivité long : c'est l'arrêt qui libère le fil
        let (timing, stop) = (Timing { idle: Duration::from_secs(60), ..quick() }, Stop::new());
        let (held, start) = (stop.clone(), Instant::now());
        let work = std::thread::spawn(move || open(&server, &PASSWORD.into(), None, &timing, &held).err());
        std::thread::sleep(Duration::from_millis(200));
        stop.cancel();
        assert!(work.join().unwrap().is_some() && start.elapsed() < Duration::from_secs(3), "{protocol:?} : annulé");

        // et le délai total vaut pour un serveur qui fait traîner
        let server = Server { protocol, host: "127.0.0.1".into(), port, user: USER.into(), ..Default::default() };
        let (stop, start) = (Stop::new(), Instant::now());
        stop.allow(Some(Duration::from_millis(300)));
        assert!(open(&server, &PASSWORD.into(), None, &timing, &stop).is_err() && start.elapsed() < Duration::from_secs(3), "{protocol:?} : délai total");
    }
}

#[test]
fn addresses_paths_and_names() {
    let server = |folder: &str| Server { host: "a".into(), user: "u".into(), folder: folder.into(), ..Default::default() };
    assert_eq!((server("").dir(None), server("").dir(Some(3))), (".".into(), "savegame3".into()));
    assert_eq!((server("/").dir(None), server("/").dir(Some(3))), ("/".into(), "/savegame3".into()));
    assert_eq!((server("/p/jeu").dir(None), server("p").dir(Some(3))), ("/p/jeu".into(), "p/savegame3".into()));
    assert!(["farms.xml", "a b", "é"].iter().all(|n| safe_name(n)));
    assert!(["", ".", "..", "a..b", "a/b", "a\\b", "C:x", "a\nb", "a\rb", "a\0b"].iter().all(|n| !safe_name(n)));
    assert_eq!(["savegame1", "savegame20", "savegame01", "savegame+1", "savegame0", "savegame", "Savegame1", "savegame99999999999"].map(slot_of), [Some(1), Some(20), None, None, None, None, None, None]);
    // réglages modifiés à la main : refusés avant toute connexion
    for bad in [Server { host: "a\r\nb".into(), ..server("") }, Server { user: "u\nDELE x".into(), ..server("") }, server("../x"), server("a\r\nb")] {
        assert_eq!(open(&bad, &PASSWORD.into(), None, &quick(), &Stop::new()).err(), Some(Trouble::BadAddress), "{bad:?}");
    }
    assert_eq!(open(&server(""), &"a\r\nDELE x".into(), None, &quick(), &Stop::new()).err(), Some(Trouble::BadAddress));

    // le mot de passe dépend de tout ; l'historique ne montre ni l'hôte ni le compte
    let base = Server { host: "jeu.exemple".into(), user: USER.into(), slot: 1, ..Default::default() };
    let others = [Server { host: "autre".into(), ..base.clone() }, Server { port: 2022, ..base.clone() }, Server { user: "x".into(), ..base.clone() }, Server { protocol: Protocol::Ftp, ..base.clone() }];
    assert!(others.iter().all(|o| o.target() != base.target() && o.history_base() != base.history_base()));
    assert_ne!(Server { slot: 2, ..base.clone() }.history_base(), base.history_base());
    assert!(!base.history_base().contains("jeu") && !base.history_base().contains(USER) && !base.key_id().contains("jeu"));
}

/// Ni l'hôte, ni le compte, ni une empreinte dans ce qui se copie ; un texte pour chaque problème, dans chaque langue.
#[test]
fn troubles_are_told_without_naming_the_server() {
    use Trouble::*;
    let all = [BadAddress, NoHost, Unreachable, Timeout, Lost, Odd, NewKey("SHA256:abc".into()), ChangedKey("SHA256:abc".into()), Refused, LoginCut, NoPasswordLogin, NoSftp, NoTls, Certificate, NoFolder, NoSaves, TooMany, SaveGone, Changing, Copies, Save(Problem::NoFarm)];
    for lang in Lang::ALL {
        for trouble in &all {
            let text = trouble.text(lang);
            assert!(text.len() > 15 && !text.contains(['{', '?']) && !text.contains("SHA256"), "{lang:?} {trouble:?} : {text}");
        }
    }
    // les seuls essais automatiques sont ceux d'un réseau ou d'une sauvegarde qui peuvent revenir
    assert!(all.iter().filter(|t| !t.stops()).all(|t| matches!(t, NoHost | Unreachable | Timeout | Lost | Odd | SaveGone | Changing | Copies | Save(_))));
}

/// Une vue inventée pour les rendus.
pub fn view(step: Step, trouble: Option<Trouble>, saves: bool) -> ServerView {
    let save = |slot, name: &str, hours: u64| link::Found { slot, name: name.into(), map: "Val d'Essai".into(), date: "2026-01-31".into(), modified: Some(SystemTime::now() - Duration::from_secs(hours * 3600 + 60)) };
    let saves = if saves { vec![save(3, "Serveur du vendredi", 2), save(1, "Une partie dont le nom est vraiment beaucoup trop long pour la colonne", 75)] } else { Vec::new() };
    let checked = (!saves.is_empty()).then(|| SystemTime::now() - Duration::from_secs(40));
    ServerView { step, trouble, saves, checked, not_kept: false }
}

pub const PRINT: &str = "SHA256:k3J9vQ0mZt5yWb8cXr2LhNfPaS7dGuEoTi4KxMq1RwY";
