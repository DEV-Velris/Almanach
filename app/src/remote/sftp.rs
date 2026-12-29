//! Transport SFTP (russh). La clé du serveur est contrôlée pendant l'échange de clés, donc avant l'envoi du compte et du mot de passe.
use super::{dial, safe_name, sorted, Entry, Fault, Kind, Reply, Stop, Timing, Transport, Trouble, MAX_ENTRIES, MAX_LISTING};
use crate::secret::Password;
use crate::settings::Server;
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse as Answer};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh::MethodKind;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{Config, RawSftpSession};
use russh_sftp::protocol::{FileAttributes, FileType, OpenFlags, StatusCode};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::task::JoinSet;

/// Lecture d'un fichier : morceaux de 32 Ko, huit demandés d'avance (sinon chaque morceau attend un aller-retour).
const CHUNK: u32 = 32 * 1024;
const AHEAD: usize = 8;

/// Compare la clé du serveur à celle acceptée par le joueur. Jamais vue ou différente : la connexion s'arrête là.
struct Checker {
    trusted: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl client::Handler for Checker {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let print = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let known = self.trusted.as_ref() == Some(&print);
        *self.seen.lock().unwrap() = Some(print);
        Ok(known)
    }
}

pub struct Sftp {
    // l'ordre compte : la session se ferme avant ce qui la fait vivre
    files: Arc<RawSftpSession>,
    _ssh: client::Handle<Checker>,
    runtime: Runtime,
    stop: Arc<Stop>,
    limit: Duration,
}

/// Attend `work` dans la limite de `limit`, et rend la main dès que tout est arrêté.
async fn guard<T>(stop: &Stop, limit: Duration, work: impl Future<Output = T>) -> Reply<T> {
    let watch = async {
        while !stop.stopped() && !stop.late() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::select! {
        done = work => Ok(done),
        _ = tokio::time::sleep(limit) => Err(Fault::Timeout),
        _ = watch => Err(Fault::Timeout),
    }
}

fn fault(error: SftpError) -> Fault {
    match error {
        SftpError::Status(status) => match status.status_code {
            StatusCode::NoConnection | StatusCode::ConnectionLost => Fault::Lost,
            _ => Fault::Gone,
        },
        SftpError::Timeout => Fault::Timeout,
        SftpError::Limited(_) | SftpError::UnexpectedPacket => Fault::Odd,
        SftpError::IO(_) | SftpError::UnexpectedBehavior(_) => Fault::Lost,
    }
}

fn is_end(error: &SftpError) -> bool {
    matches!(error, SftpError::Status(status) if status.status_code == StatusCode::Eof)
}

/// `long` : la ligne « ls -l » jointe à une liste, pour les serveurs qui ne donnent le type que là.
fn entry(name: String, attrs: &FileAttributes, long: &str) -> Entry {
    let kind = match (attrs.file_type(), long.as_bytes().first()) {
        (FileType::File, _) => Kind::File,
        (FileType::Dir, _) => Kind::Dir,
        (FileType::Other, Some(b'-')) if attrs.permissions.map_or(true, |p| p & 0o170000 == 0) => Kind::File,
        (FileType::Other, Some(b'd')) if attrs.permissions.map_or(true, |p| p & 0o170000 == 0) => Kind::Dir,
        _ => Kind::Other,
    };
    Entry { name, kind, size: attrs.size, modified: attrs.modified().ok(), raw: String::new() }
}

impl Sftp {
    pub fn open(server: &Server, password: &Password, trusted: Option<&str>, timing: &Timing, stop: &Arc<Stop>) -> Result<Self, Trouble> {
        let socket = dial(server, timing, stop)?;
        socket.set_nonblocking(true).map_err(|_| Trouble::Lost)?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| Trouble::Lost)?;
        let seen = Arc::new(Mutex::new(None));
        let checker = Checker { trusted: trusted.map(str::to_string), seen: seen.clone() };
        let (ssh, files) = runtime.block_on(async {
            let mut config = client::Config::default();
            config.keepalive_interval = Some(Duration::from_secs(30));
            let greeting = async {
                let stream = tokio::net::TcpStream::from_std(socket)?;
                client::connect_stream(Arc::new(config), stream, checker).await
            };
            let greeted = guard(stop, timing.idle, greeting).await;
            let mut ssh = match greeted {
                Ok(Ok(ssh)) => ssh,
                failed => {
                    let seen = seen.lock().unwrap().take();
                    return Err(match (seen, trusted) {
                        (Some(print), None) => Trouble::NewKey(print),
                        (Some(print), Some(known)) if print != known => Trouble::ChangedKey(print),
                        _ if failed.is_err() => Trouble::Timeout,
                        _ => Trouble::Lost,
                    });
                }
            };
            log_in(&mut ssh, server, password, timing, stop).await?;
            let subsystem = async {
                let channel = ssh.channel_open_session().await.ok()?;
                channel.request_subsystem(true, "sftp").await.ok()?;
                let config = Config { request_timeout_secs: timing.idle.as_secs().max(1), ..Default::default() };
                let files = RawSftpSession::new_with_config(channel.into_stream(), config);
                files.init().await.ok()?;
                Some(files)
            };
            match guard(stop, timing.idle, subsystem).await {
                Ok(Some(files)) => Ok((ssh, files)),
                Err(_) => Err(Trouble::Timeout),
                // une coupure à cet instant n'est pas un refus : on réessaiera
                Ok(None) if ssh.is_closed() => Err(Trouble::Lost),
                Ok(None) => Err(Trouble::NoSftp),
            }
        })?;
        Ok(Self { files: Arc::new(files), _ssh: ssh, runtime, stop: stop.clone(), limit: timing.total })
    }

    fn wait<T>(&self, work: impl Future<Output = Reply<T>>) -> Reply<T> {
        self.runtime.block_on(guard(&self.stop, self.limit, work))?
    }
}

/// Un seul envoi du mot de passe, quoi que le serveur réponde.
async fn log_in(ssh: &mut client::Handle<Checker>, server: &Server, password: &Password, timing: &Timing, stop: &Stop) -> Result<(), Trouble> {
    // sans mot de passe d'abord, comme tout client SSH : le serveur répond par ce qu'il accepte
    let methods = match guard(stop, timing.idle, ssh.authenticate_none(server.user.as_str())).await {
        Ok(Ok(AuthResult::Success)) => return Ok(()),
        Ok(Ok(AuthResult::Failure { remaining_methods, .. })) if !remaining_methods.is_empty() => remaining_methods,
        // une session coupée ressemble à un refus sans autre méthode : seul l'état de la session les distingue
        Ok(Ok(_)) if !ssh.is_closed() => return Err(Trouble::NoPasswordLogin),
        Ok(_) => return Err(Trouble::Lost),
        Err(_) => return Err(Trouble::Timeout),
    };
    // après l'envoi, une coupure peut être un refus : on ne recommence pas tout seul
    if methods.contains(&MethodKind::Password) {
        return match guard(stop, timing.idle, ssh.authenticate_password(server.user.as_str(), password.expose())).await {
            Ok(Ok(AuthResult::Success)) => Ok(()),
            Ok(Ok(AuthResult::Failure { partial_success: true, .. })) => Err(Trouble::NoPasswordLogin),
            Ok(Ok(AuthResult::Failure { remaining_methods, .. })) if !remaining_methods.is_empty() || !ssh.is_closed() => Err(Trouble::Refused),
            _ => Err(Trouble::LoginCut),
        };
    }
    if !methods.contains(&MethodKind::KeyboardInteractive) {
        return Err(Trouble::NoPasswordLogin);
    }
    let mut sent = false;
    let mut answer = guard(stop, timing.idle, ssh.authenticate_keyboard_interactive_start(server.user.as_str(), None)).await;
    // quelques questions vides sont permises ; une seule peut demander le mot de passe
    for _ in 0..4 {
        let replies = match answer {
            Ok(Ok(Answer::Success)) => return Ok(()),
            Ok(Ok(Answer::Failure { partial_success: false, .. })) if sent => return Err(Trouble::Refused),
            Ok(Ok(Answer::Failure { .. })) => return Err(Trouble::NoPasswordLogin),
            Ok(Ok(Answer::InfoRequest { prompts, .. })) => match &prompts[..] {
                [] => Vec::new(),
                [only] if !only.echo && !sent => {
                    sent = true;
                    vec![password.expose().to_string()]
                }
                // le mot de passe redemandé, c'est un refus ; autre chose, un second facteur
                [only] if !only.echo => return Err(Trouble::Refused),
                _ => return Err(Trouble::NoPasswordLogin),
            },
            _ if sent => return Err(Trouble::LoginCut),
            _ => return Err(Trouble::Lost),
        };
        answer = guard(stop, timing.idle, ssh.authenticate_keyboard_interactive_respond(replies)).await;
    }
    Err(Trouble::NoPasswordLogin)
}

impl Transport for Sftp {
    fn list(&mut self, dir: &str) -> Reply<Vec<Entry>> {
        let files = self.files.clone();
        let found = self.wait(async move {
            let handle = files.opendir(dir).await.map_err(fault)?.handle;
            let mut out = Vec::new();
            // tout ce qui arrive compte, même ce qui n'est pas gardé
            let (mut received, mut bytes) = (0, 0);
            // un serveur peut répondre sans fin par des paquets vides
            for _ in 0..MAX_ENTRIES {
                match files.readdir(handle.clone()).await {
                    Ok(page) => {
                        for f in page.files {
                            received += 1;
                            bytes += f.filename.len() + f.longname.len();
                            let found = entry(f.filename, &f.attrs, &f.longname);
                            if safe_name(&found.name) {
                                out.push(found);
                            }
                        }
                    }
                    Err(e) if is_end(&e) => {
                        files.close(handle).await.map_err(fault)?;
                        return Ok(out);
                    }
                    Err(e) => return Err(fault(e)),
                }
                if received > MAX_ENTRIES || bytes > MAX_LISTING {
                    break;
                }
            }
            Err(Fault::TooMany)
        })?;
        sorted(found)
    }

    fn stamp(&mut self, dir: &str, name: &str) -> Reply<Option<Entry>> {
        let files = self.files.clone();
        // « lstat » : un lien est vu comme un lien, pas comme ce qu'il désigne
        let found = self.wait(async move { files.lstat(format!("{dir}/{name}")).await.map_err(fault) });
        match found {
            Ok(found) => Ok(Some(entry(name.into(), &found.attrs, "")).filter(|e| e.kind == Kind::File)),
            Err(Fault::Gone) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read(&mut self, dir: &str, file: &Entry, max: u64) -> Reply<Vec<u8>> {
        let files = self.files.clone();
        let path = format!("{dir}/{}", file.name);
        self.wait(async move {
            let handle = files.open(path, OpenFlags::READ, FileAttributes::empty()).await.map_err(fault)?.handle;
            let mut out: Vec<u8> = Vec::new();
            let mut size = CHUNK;
            'rounds: while out.len() as u64 <= max {
                let start = out.len() as u64;
                let mut asked = JoinSet::new();
                for i in 0..AHEAD {
                    let (files, handle) = (files.clone(), handle.clone());
                    asked.spawn(async move { (i, files.read(handle, start + i as u64 * size as u64, size).await) });
                }
                let mut parts: Vec<_> = (0..AHEAD).map(|_| None).collect();
                while let Some(part) = asked.join_next().await {
                    let (i, part) = part.map_err(|_| Fault::Lost)?;
                    parts[i] = Some(part);
                }
                for part in parts.into_iter().flatten() {
                    match part {
                        Ok(part) if part.data.is_empty() || part.data.len() > size as usize => return Err(Fault::Odd),
                        Ok(part) => {
                            out.extend_from_slice(&part.data);
                            if part.data.len() < size as usize {
                                // fin du fichier, ou serveur qui donne moins que demandé : la suite repart d'ici
                                size = (part.data.len() as u32).max(512);
                                continue 'rounds;
                            }
                        }
                        Err(e) if is_end(&e) => break 'rounds,
                        Err(e) => return Err(fault(e)),
                    }
                }
            }
            files.close(handle).await.map_err(fault)?;
            out.truncate(max as usize + 1);
            Ok(out)
        })
    }

    /// La session doit pouvoir répondre au serveur pendant l'attente.
    fn idle(&mut self, time: Duration) {
        // créée dedans : une minuterie hors du « runtime » panique, ce qui fermerait l'application
        self.runtime.block_on(async { tokio::time::sleep(time).await });
    }
}
