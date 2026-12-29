//! Transports FTPS (chiffrement demandé avant le compte, données chiffrées aussi) et FTP simple (suppaftp).
use super::{dial, set_delays, sorted, Entry, Fault, Kind, Reply, Stop, Timing, Transport, Trouble, MAX_ENTRIES, MAX_LISTING};
use crate::secret::Password;
use crate::settings::Server;
use rustls::{ClientConfig, RootCertStore};
use std::io::{ErrorKind, Read};
use std::net::TcpStream;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use suppaftp::types::FileType;
use suppaftp::{FtpError, Mode, RustlsConnector, RustlsFtpStream, Status};

const OPENED: [Status; 2] = [Status::AboutToSend, Status::AlreadyOpen];

/// Les autorités de certification reconnues par les navigateurs.
pub fn public_roots() -> RootCertStore {
    RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }
}

pub struct Ftp {
    ftp: RustlsFtpStream,
    stop: Arc<Stop>,
    /// dossier où la session commence
    home: String,
    /// dossier courant
    at: Option<String>,
    /// le serveur connaît MLSD et MLST, qui donnent des dates sûres et disent ce qui est un lien
    facts: bool,
}

fn fault(error: FtpError) -> Fault {
    match error {
        FtpError::ConnectionError(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => Fault::Timeout,
        FtpError::ConnectionError(_) | FtpError::SecureError(_) => Fault::Lost,
        FtpError::UnexpectedResponse(r) if matches!(r.status, Status::NotAvailable | Status::CannotOpenDataConnection | Status::TransferAborted) => Fault::Lost,
        FtpError::UnexpectedResponse(r) if (400..600).contains(&r.status.code()) => Fault::Gone,
        _ => Fault::Odd,
    }
}

/// Le serveur ne connaît pas cette commande.
fn unknown(error: &FtpError) -> bool {
    matches!(error, FtpError::UnexpectedResponse(r) if matches!(r.status, Status::BadCommand | Status::BadArguments | Status::NotImplemented | Status::NotImplementedParameter | Status::CommandNotImplemented))
}

fn tls_trouble(error: FtpError) -> Trouble {
    match error {
        FtpError::ConnectionError(e) => match e.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
            Some(rustls::Error::InvalidCertificate(_)) => Trouble::Certificate,
            Some(_) => Trouble::NoTls,
            None => fault(FtpError::ConnectionError(e)).into(),
        },
        FtpError::UnexpectedResponse(r) if r.status == Status::NotAvailable => Trouble::Lost, // trop de connexions
        // l'hôte n'est pas un nom qu'un certificat peut porter, ou le serveur refuse le chiffrement
        _ => Trouble::NoTls,
    }
}

/// « 20260131221500 » (les séparateurs sont ignorés), en temps universel.
fn utc(date: &str) -> Option<SystemTime> {
    let digits: Vec<i64> = date.chars().filter_map(|c| c.to_digit(10)).map(i64::from).take(14).collect();
    if digits.len() != 14 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| digits[r].iter().fold(0, |a, d| a * 10 + d);
    let (month, day) = (n(4..6), n(6..8));
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // l'année commence en mars : le 29 février est le dernier jour
    let year = n(0..4) - i64::from(month <= 2);
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * ((month + 9) % 12) + 2) / 5 + day - 1 - 719_468;
    let seconds = days * 86_400 + n(8..10) * 3600 + n(10..12) * 60 + n(12..14);
    Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).ok()?))
}

/// Une ligne de MLSD ou MLST : « type=file;size=12;modify=20260131221500; nom ». `None` pour le dossier lui-même et son parent.
fn facts_line(line: &str) -> Option<Entry> {
    let (facts, name) = line.split_once(' ')?;
    let fact = |key: &str| facts.split(';').filter_map(|f| f.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v);
    let kind = match fact("type")?.to_ascii_lowercase().as_str() {
        "file" => Kind::File,
        "dir" => Kind::Dir,
        "cdir" | "pdir" => return None,
        _ => Kind::Other, // « OS.unix=slink:… »
    };
    let raw = fact("modify").unwrap_or("").to_string();
    Some(Entry { name: name.into(), kind, size: fact("size").and_then(|s| s.parse().ok()), modified: utc(&raw), raw })
}

/// Une ligne de LIST, Unix ou Windows. Sa date n'a ni fuseau ni secondes : elle ne sert qu'à voir un changement.
fn list_line(line: &str) -> Option<Entry> {
    let file = suppaftp::list::File::from_str(line).ok()?;
    let kind = if file.is_symlink() { Kind::Other } else if file.is_directory() { Kind::Dir } else { Kind::File };
    Some(Entry { name: file.name().into(), kind, size: (kind == Kind::File).then_some(file.size() as u64), modified: None, raw: line.into() })
}

impl Ftp {
    /// `roots` : autorités acceptées, en FTPS ; `None` = FTP simple, choisi par le joueur.
    pub fn open(server: &Server, password: &Password, roots: Option<RootCertStore>, timing: &Timing, stop: &Arc<Stop>) -> Result<Self, Trouble> {
        let socket = dial(server, timing, stop)?;
        let peer = socket.peer_addr().map_err(|_| Trouble::Lost)?;
        let (delays, watched) = (*timing, stop.clone());
        let mut ftp = RustlsFtpStream::connect_with_stream(socket).map_err(fault)?.passive_stream_builder(move |mut address| {
            // l'adresse annoncée par le serveur est ignorée : on ne se connecte qu'à la machine déjà jointe
            address.set_ip(peer.ip());
            let data = TcpStream::connect_timeout(&address, delays.connect).map_err(FtpError::ConnectionError)?;
            set_delays(&data, &delays).and_then(|_| watched.hold(false, &data)).map_err(FtpError::ConnectionError)?;
            Ok(data)
        });
        ftp.set_passive_nat_workaround(true);
        ftp.set_mode(if peer.is_ipv6() { Mode::ExtendedPassive } else { Mode::Passive });
        if let Some(roots) = roots {
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let config = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|_| Trouble::NoTls)?;
            let config = config.with_root_certificates(roots).with_no_client_auth();
            // demande le chiffrement, contrôle le certificat et le nom, puis exige des données chiffrées : un refus arrête tout
            ftp = ftp.into_secure(RustlsConnector::from(Arc::new(config)), &server.host).map_err(tls_trouble)?;
        }
        ftp.login(server.user.as_str(), password.expose()).map_err(|e| match e {
            // 421 : trop de connexions, ou trop d'échecs et bannissement. Dans le doute, le mot de passe ne repart pas tout seul
            FtpError::UnexpectedResponse(r) if r.status == Status::NotAvailable => Trouble::LoginCut,
            FtpError::UnexpectedResponse(_) => Trouble::Refused,
            _ => Trouble::LoginCut,
        })?;
        let odd = |e| if fault_is_gone(&e) { Trouble::Odd } else { fault(e).into() };
        ftp.transfer_type(FileType::Binary).map_err(odd)?;
        let home = ftp.pwd().map_err(odd)?;
        Ok(Self { ftp, stop: stop.clone(), home, at: None, facts: true })
    }

    fn enter(&mut self, dir: &str) -> Reply<()> {
        let path = match dir {
            "." => self.home.clone(),
            absolute if absolute.starts_with('/') => absolute.into(),
            inside => format!("{}/{inside}", self.home.trim_end_matches('/')),
        };
        if self.at.as_ref() != Some(&path) {
            self.at = None;
            self.ftp.cwd(&path).map_err(fault)?;
            self.at = Some(path);
        }
        Ok(())
    }

    /// Lit une connexion de données jusqu'au bout, ou jusqu'à `max + 1` octets. `size` : la taille attendue, si elle est connue.
    fn fetch(&mut self, command: String, max: u64, size: Option<u64>) -> Result<Vec<u8>, FtpError> {
        let opened = self.ftp.custom_data_command(command, &OPENED);
        let (_, mut stream) = opened.inspect_err(|_| self.stop.release(false))?;
        let mut out = Vec::new();
        let read = (&mut stream).take(max + 1).read_to_end(&mut out);
        self.stop.release(false);
        let finished = stream.finish();
        match read {
            Ok(_) => {}
            // fin de connexion sans l'adieu de TLS, fréquente : admise si rien ne manque
            Err(e) if e.kind() == ErrorKind::UnexpectedEof && size.map_or(true, |s| s == out.len() as u64) => {}
            Err(e) => return Err(FtpError::ConnectionError(e)),
        }
        // coupé par nous : le serveur a le droit de s'en plaindre
        if out.len() as u64 <= max {
            finished?;
        }
        Ok(out)
    }

    fn listing(&mut self, command: &str, line: fn(&str) -> Option<Entry>) -> Result<Reply<Vec<Entry>>, FtpError> {
        let bytes = self.fetch(command.into(), MAX_LISTING as u64, None)?;
        if bytes.len() > MAX_LISTING {
            return Ok(Err(Fault::TooMany));
        }
        let text = String::from_utf8_lossy(&bytes);
        let entries: Vec<Entry> = text.split('\n').map(|l| l.trim_end_matches('\r')).filter_map(line).take(MAX_ENTRIES + 1).collect();
        Ok(sorted(entries))
    }
}

impl Drop for Ftp {
    fn drop(&mut self) {
        self.stop.release(true);
        self.stop.release(false);
    }
}

impl Transport for Ftp {
    fn list(&mut self, dir: &str) -> Reply<Vec<Entry>> {
        self.enter(dir)?;
        if self.facts {
            match self.listing("MLSD", facts_line) {
                Err(e) if unknown(&e) => self.facts = false,
                found => return found.map_err(fault)?,
            }
        }
        self.listing("LIST", list_line).map_err(fault)?
    }

    fn stamp(&mut self, dir: &str, name: &str) -> Reply<Option<Entry>> {
        if let Err(e) = self.enter(dir) {
            return if e == Fault::Gone { Ok(None) } else { Err(e) };
        }
        if self.facts {
            match self.ftp.mlst(Some(name)) {
                Ok(line) => {
                    // le nom rendu est souvent le chemin entier : celui demandé fait foi
                    let entry = facts_line(&line).map(|e| Entry { name: name.into(), ..e });
                    return Ok(entry.filter(|e| e.kind == Kind::File));
                }
                Err(e) if unknown(&e) => self.facts = false,
                Err(e) => return if fault_is_gone(&e) { Ok(None) } else { Err(fault(e)) },
            }
        }
        let Some(mut entry) = self.list(dir)?.into_iter().find(|e| e.name == name && e.kind == Kind::File) else { return Ok(None) };
        match self.ftp.mdtm(name) {
            Ok(date) => entry.modified = utc(&date.to_string()),
            Err(e @ FtpError::ConnectionError(_)) => return Err(fault(e)),
            Err(_) => {}
        }
        Ok(Some(entry))
    }

    fn read(&mut self, dir: &str, file: &Entry, max: u64) -> Reply<Vec<u8>> {
        self.enter(dir)?;
        // taille inconnue : une fin sans adieu ne peut pas être vérifiée, donc pas admise
        self.fetch(format!("RETR {}", file.name), max, file.size.or(Some(u64::MAX))).map_err(fault)
    }
}

fn fault_is_gone(error: &FtpError) -> bool {
    matches!(error, FtpError::UnexpectedResponse(r) if (450..600).contains(&r.status.code()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_are_understood_and_links_are_seen() {
        let at = |s| Some(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!((utc("19700101000000"), utc("2000-02-29T12:00:01"), utc("20260131221500.123")), (at(0), at(951_825_601), at(1_769_897_700)));
        assert_eq!((utc("2026"), utc("20261301000000"), utc("19600101000000")), (None, None, None));
        let e = facts_line("Type=file;Size=12;Modify=20260131221500;UNIX.mode=0644; a b.xml").unwrap();
        assert_eq!((e.name.as_str(), e.kind, e.size, e.modified), ("a b.xml", Kind::File, Some(12), at(1_769_897_700)));
        assert_eq!(facts_line("type=OS.unix=slink:/etc;size=1; savegame1").unwrap().kind, Kind::Other);
        assert!(facts_line("type=cdir;modify=20260131221500; .").is_none() && facts_line("bavardage").is_none());
        let kind = |line| list_line(line).map(|e| (e.name, e.kind));
        assert_eq!(kind("drwxr-xr-x 2 u g 4096 Nov 5 2018 savegame1"), Some(("savegame1".into(), Kind::Dir)));
        assert_eq!(kind("-rw-r--r-- 1 u g 8192 Nov 5 2018 farms.xml"), Some(("farms.xml".into(), Kind::File)));
        assert_eq!(kind("lrwxrwxrwx 1 u g 5 Nov 5 2018 savegame2 -> /etc").map(|k| k.1), Some(Kind::Other));
        assert_eq!(kind("04-08-14  03:09PM  <DIR>  savegame3"), Some(("savegame3".into(), Kind::Dir)));
        // l'en-tête d'une liste n'est pris ni pour un dossier, ni pour un fichier voulu
        assert!(kind("total 12").map_or(true, |k| k.1 != Kind::Dir && !crate::save::WANTED.contains(&k.0.as_str())));
    }
}
