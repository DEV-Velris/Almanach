//! Mise à jour en un clic : lit la signature de la dernière release, télécharge l'installeur, vérifie sa signature minisign avec la clé
//! intégrée puis le lance (`/UPDATE`). Rien n'est exécuté sans signature valide, ni pour une version qui n'est pas plus récente.
//! La version est lue dans le commentaire signé de la signature : `almanach-setup version:X.Y.Z` (voir `tools/signing/`).

use minisign_verify::{PublicKey, Signature};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Deuxième ligne de `almanach.pub`. Vide : mises à jour désactivées (aucune requête, aucune carte dans les Paramètres).
pub const PUBLIC_KEY: &str = "RWQiiWw1Ding+6IPDvfhnUhbpYfe+54fO14s9TOVjO+moq9QYusKBLMI";

const BASE_URL: &str = "https://github.com/DEV-Velris/Almanach/releases/latest/download";
const SETUP: &str = "Almanach-Setup.exe";
const MAX_SETUP: u64 = 100 * 1024 * 1024;
const MAX_SIGNATURE: u64 = 4096;

pub type Version = [u32; 3];

pub fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.trim().split('.').map(|p| p.parse::<u32>().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

pub fn show_version(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Problem {
    Network,
    /// signature absente, illisible, fausse, ou d'une autre clé : rien n'est lancé
    Signature,
    Launch,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Version),
    Downloading(Version),
    /// l'installeur est lancé : l'application doit se fermer
    Launched,
    Failed(Problem),
}

/// `fetch(nom du fichier, taille max)` : `Ok(None)` si la dernière release n'a pas ce fichier.
type Fetched = Result<Option<Vec<u8>>, Problem>;

fn signature(fetch: &impl Fn(&str, u64) -> Fetched) -> Result<Option<(Signature, Version)>, Problem> {
    let Some(bytes) = fetch(&format!("{SETUP}.minisig"), MAX_SIGNATURE)? else { return Ok(None) };
    let text = String::from_utf8(bytes).map_err(|_| Problem::Signature)?;
    let sig = Signature::decode(&text).map_err(|_| Problem::Signature)?;
    let version = sig.trusted_comment().strip_prefix("almanach-setup version:").and_then(parse_version).ok_or(Problem::Signature)?;
    Ok(Some((sig, version)))
}

/// Version proposée, si plus récente. Sa signature n'est vérifiée qu'au téléchargement : ici elle ne sert qu'à annoncer.
fn check(fetch: &impl Fn(&str, u64) -> Fetched, current: Version) -> Result<Option<Version>, Problem> {
    Ok(signature(fetch)?.map(|(_, v)| v).filter(|v| *v > current))
}

/// L'installeur, seulement si sa signature (commentaire compris) est bonne et sa version plus récente.
fn download(fetch: &impl Fn(&str, u64) -> Fetched, current: Version, key: &str) -> Result<Vec<u8>, Problem> {
    let key = PublicKey::from_base64(key).map_err(|_| Problem::Signature)?;
    let (sig, version) = signature(fetch)?.ok_or(Problem::Network)?;
    let setup = fetch(SETUP, MAX_SETUP)?.ok_or(Problem::Network)?;
    key.verify(&setup, &sig, false).map_err(|_| Problem::Signature)?;
    if version <= current {
        return Err(Problem::Signature);
    }
    Ok(setup)
}

/// `ALMANACH_UPDATE_URL` : autre source, pour essayer une mise à jour sans publier (la signature reste obligatoire).
fn http(name: &str, limit: u64) -> Fetched {
    let base = std::env::var("ALMANACH_UPDATE_URL").unwrap_or_else(|_| BASE_URL.to_string());
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(300))).timeout_connect(Some(Duration::from_secs(10))).build().into();
    match agent.get(format!("{}/{name}", base.trim_end_matches('/'))).call() {
        Ok(mut response) => response.body_mut().with_config().limit(limit).read_to_vec().map(Some).map_err(|_| Problem::Network),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(_) => Err(Problem::Network),
    }
}

fn launch(setup: &[u8]) -> std::io::Result<()> {
    let dir: PathBuf = std::env::temp_dir().join("Almanach-update");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(SETUP);
    std::fs::write(&path, setup)?;
    std::process::Command::new(path).arg("/UPDATE").spawn().map(|_| ())
}

/// État partagé entre l'écran et le fil qui travaille.
#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
}

impl Default for Updater {
    fn default() -> Self {
        Self { state: Arc::new(Mutex::new(State::Idle)) }
    }
}

impl Updater {
    pub fn enabled() -> bool {
        !PUBLIC_KEY.is_empty()
    }

    pub fn state(&self) -> State {
        *self.state.lock().unwrap()
    }

    #[cfg(test)]
    pub fn set(&self, state: State) {
        *self.state.lock().unwrap() = state;
    }

    fn current() -> Version {
        parse_version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
    }

    /// Passe à `busy` puis fait `work` dans un fil ; sans effet si un travail est déjà en cours.
    fn run(&self, ctx: &eframe::egui::Context, busy: State, work: impl FnOnce() -> State + Send + 'static) {
        {
            let mut state = self.state.lock().unwrap();
            if matches!(*state, State::Checking | State::Downloading(_) | State::Launched) {
                return;
            }
            *state = busy;
        }
        let (state, ctx) = (self.state.clone(), ctx.clone());
        std::thread::spawn(move || {
            let done = work();
            *state.lock().unwrap() = done;
            ctx.request_repaint();
        });
    }

    pub fn check(&self, ctx: &eframe::egui::Context) {
        if !Self::enabled() {
            return;
        }
        self.run(ctx, State::Checking, || match check(&http, Self::current()) {
            Ok(Some(v)) => State::Available(v),
            Ok(None) => State::UpToDate,
            Err(p) => State::Failed(p),
        });
    }

    pub fn install(&self, ctx: &eframe::egui::Context, version: Version) {
        self.run(ctx, State::Downloading(version), || match download(&http, Self::current(), PUBLIC_KEY) {
            Ok(setup) => match launch(&setup) {
                Ok(()) => State::Launched,
                Err(_) => State::Failed(Problem::Launch),
            },
            Err(p) => State::Failed(p),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fichiers produits par le vrai outil `minisign` avec une clé d'essai jetée ensuite (version signée : 9.1.0).
    const KEY: &str = include_str!("../assets/test/update/test.pub");
    const SIG: &[u8] = include_bytes!("../assets/test/update/setup.minisig");
    const BIN: &[u8] = include_bytes!("../assets/test/update/setup.bin");

    fn key() -> &'static str {
        KEY.lines().nth(1).unwrap().trim()
    }

    fn release(setup: Vec<u8>, sig: Vec<u8>) -> impl Fn(&str, u64) -> Fetched {
        move |name, _| Ok(Some(if name.ends_with(".minisig") { sig.clone() } else { setup.clone() }))
    }

    #[test]
    fn offers_only_a_newer_version() {
        let fetch = release(BIN.to_vec(), SIG.to_vec());
        assert_eq!(check(&fetch, [1, 3, 7]), Ok(Some([9, 1, 0])));
        assert_eq!(check(&fetch, [9, 1, 0]), Ok(None));
        assert_eq!(check(&|_, _| Ok(None), [1, 3, 7]), Ok(None), "release sans installeur (1.3.6 et avant)");
        assert_eq!(check(&|_, _| Err(Problem::Network), [1, 3, 7]), Err(Problem::Network));
        assert_eq!(check(&release(BIN.to_vec(), b"<html>".to_vec()), [1, 3, 7]), Err(Problem::Signature));
    }

    #[test]
    fn downloads_only_what_the_key_signed() {
        assert_eq!(download(&release(BIN.to_vec(), SIG.to_vec()), [1, 3, 7], key()).as_deref(), Ok(BIN));
        let mut altered = BIN.to_vec();
        altered[0] ^= 1;
        assert_eq!(download(&release(altered, SIG.to_vec()), [1, 3, 7], key()), Err(Problem::Signature), "fichier modifié");
        // version gonflée pour faire réinstaller un ancien installeur : le commentaire est signé lui aussi
        let forged = String::from_utf8(SIG.to_vec()).unwrap().replace("version:9.1.0", "version:9.9.9").into_bytes();
        assert_eq!(download(&release(BIN.to_vec(), forged), [1, 3, 7], key()), Err(Problem::Signature));
        assert_eq!(download(&release(BIN.to_vec(), SIG.to_vec()), [9, 1, 0], key()), Err(Problem::Signature), "pas plus récent");
        // une autre clé (celle des publications de minisign)
        assert_eq!(download(&release(BIN.to_vec(), SIG.to_vec()), [1, 3, 7], "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"), Err(Problem::Signature));
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("1.3.10"), Some([1, 3, 10]));
        assert_eq!(parse_version("1.3.7.0"), Some([1, 3, 7]));
        assert_eq!(parse_version("1.3"), None);
        assert!(parse_version("1.3.10") > parse_version("1.3.9"));
        assert!(parse_version(env!("CARGO_PKG_VERSION")).is_some());
    }
}
