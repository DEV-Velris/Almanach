//! Pose et retrait du mod dans le dossier de mods du jeu, appelés par l'installeur en ligne de commande :
//! `almanach --install-mod <zip> <Documents>` et `almanach --remove-mod <Documents>`. Le dossier Documents vient de Windows
//! (il peut avoir été déplacé, OneDrive compris).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

const ZIP: &str = "FS25_Almanach.zip";

/// Codes de sortie lus par `installer/almanach.nsi`.
pub const OK: i32 = 0;
pub const NO_GAME: i32 = 3;
pub const IO_ERROR: i32 = 4;

/// Commande de l'installeur : `None` si les arguments n'en sont pas une (l'app s'ouvre alors normalement).
pub fn cli(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
    let command = args.next()?;
    let install = match command.to_str()? {
        "--install-mod" => Some(args.next().map(PathBuf::from)),
        "--remove-mod" => None,
        _ => return None,
    };
    let documents = args.next().map(PathBuf::from);
    let Some(game) = documents.and_then(|d| game_dir(&d)) else { return Some(NO_GAME) };
    let done = match install {
        Some(Some(zip)) => install_mod(&zip, &game),
        Some(None) => return Some(IO_ERROR),
        None => remove_mod(&game),
    };
    Some(if done.is_ok() { OK } else { IO_ERROR })
}

/// `<Documents>/My Games/FarmingSimulator2025`, s'il existe (le jeu a été lancé au moins une fois).
fn game_dir(documents: &Path) -> Option<PathBuf> {
    let p = documents.join("My Games").join("FarmingSimulator2025");
    p.is_dir().then_some(p)
}

/// Dossier de mods que le jeu lit : celui de `gameSettings.xml` (`modsDirectoryOverride` actif), sinon `mods`.
fn mods_dir(game: &Path) -> PathBuf {
    std::fs::read_to_string(game.join("gameSettings.xml")).ok().and_then(|xml| override_dir(&xml)).unwrap_or_else(|| game.join("mods"))
}

fn override_dir(xml: &str) -> Option<PathBuf> {
    let tag = &xml[xml.find("<modsDirectoryOverride")?..];
    let tag = &tag[..tag.find('>')?];
    let attr = |name: &str| {
        let from = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        tag[from..].split('"').next()
    };
    if attr("active")? != "true" {
        return None;
    }
    let dir = attr("directory")?.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    (!dir.trim().is_empty()).then(|| PathBuf::from(dir))
}

/// Le dossier de mods du jeu, plus les autres dossiers `mods…` (un par carte) qui contiennent déjà le mod : ils suivent la version.
fn targets(game: &Path) -> Vec<PathBuf> {
    let main = mods_dir(game);
    let mut out = vec![main.clone()];
    let mut others: Vec<PathBuf> = std::fs::read_dir(game)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("mods"))
        .map(|e| e.path())
        .filter(|p| *p != main && p.join(ZIP).is_file())
        .collect();
    others.sort();
    out.append(&mut others);
    out
}

/// Copie à côté puis renomme : un échec laisse l'ancien mod intact.
fn install_mod(zip: &Path, game: &Path) -> std::io::Result<()> {
    for dir in targets(game) {
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("{ZIP}.tmp"));
        let done = std::fs::copy(zip, &tmp).and_then(|_| std::fs::rename(&tmp, dir.join(ZIP)));
        if done.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        done?;
    }
    Ok(())
}

fn remove_mod(game: &Path) -> std::io::Result<()> {
    for dir in targets(game) {
        match std::fs::remove_file(dir.join(ZIP)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn documents(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("almanach_modinstall_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("Documents").join("My Games").join("FarmingSimulator2025");
        std::fs::create_dir_all(&game).unwrap();
        let zip = root.join(ZIP);
        std::fs::write(&zip, "new").unwrap();
        (root, game, zip)
    }

    fn run(command: &str, zip: Option<&Path>, root: &Path) -> Option<i32> {
        let mut args = vec![OsString::from(command)];
        args.extend(zip.map(|z| z.as_os_str().to_owned()));
        args.push(root.join("Documents").into_os_string());
        cli(args.into_iter())
    }

    /// `cmd.exe` cherche d'abord dans le dossier courant : l'installeur ne lance rien par son seul nom.
    #[test]
    fn the_installer_calls_windows_tools_by_full_path() {
        let script = include_str!("../../installer/almanach.nsi");
        let code: Vec<&str> = script.lines().filter(|l| !l.trim_start().starts_with(';')).collect();
        for tool in ["tasklist", "find", "cmd"] {
            let calls = code.iter().flat_map(|l| l.match_indices(tool).filter(|(i, _)| !l[i + tool.len()..].starts_with(|c: char| c.is_alphanumeric())).map(|(i, _)| &l[..i])).collect::<Vec<_>>();
            assert!(!calls.is_empty() && calls.iter().all(|before| before.ends_with("$SYSDIR\\")), "{tool} : {calls:?}");
        }
    }

    #[test]
    fn installs_in_the_default_folder_and_in_map_folders_that_already_have_the_mod() {
        let (root, game, zip) = documents("default");
        for set in ["mods Deutschland", "mods Vide"] {
            std::fs::create_dir_all(game.join(set)).unwrap();
        }
        std::fs::write(game.join("mods Deutschland").join(ZIP), "old").unwrap();
        std::fs::write(game.join("gameSettings.xml"), r#"<gameSettings><modsDirectoryOverride active="false" directory="C:/Temp"/></gameSettings>"#).unwrap();
        assert_eq!(run("--install-mod", Some(&zip), &root), Some(OK));
        for set in ["mods", "mods Deutschland"] {
            assert_eq!(std::fs::read_to_string(game.join(set).join(ZIP)).unwrap(), "new", "{set}");
            assert!(!game.join(set).join(format!("{ZIP}.tmp")).exists());
        }
        assert!(!game.join("mods Vide").join(ZIP).exists());
        assert_eq!(run("--remove-mod", None, &root), Some(OK));
        assert!(!game.join("mods").join(ZIP).exists() && !game.join("mods Deutschland").join(ZIP).exists());
        assert_eq!(run("--remove-mod", None, &root), Some(OK), "déjà retiré");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn follows_the_moved_mods_folder() {
        let (root, game, zip) = documents("override");
        let moved = root.join("Jeux & mods");
        let escaped = moved.display().to_string().replace('&', "&amp;");
        std::fs::write(game.join("gameSettings.xml"), format!(r#"<modsDirectoryOverride active="true" directory="{escaped}"/>"#)).unwrap();
        assert_eq!(run("--install-mod", Some(&zip), &root), Some(OK));
        assert!(moved.join(ZIP).is_file() && !game.join("mods").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn reports_a_missing_game_and_a_failed_copy() {
        let (root, game, zip) = documents("errors");
        assert_eq!(run("--install-mod", Some(&root.join("absent.zip")), &root), Some(IO_ERROR));
        assert!(!game.join("mods").join(ZIP).exists());
        std::fs::remove_dir_all(&game).unwrap();
        assert_eq!(run("--install-mod", Some(&zip), &root), Some(NO_GAME));
        assert_eq!(cli(std::iter::empty()), None);
        assert_eq!(cli([OsString::from("--autre")].into_iter()), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
