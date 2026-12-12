//! Embarque l'icône et les informations de version dans almanach.exe (Windows seulement).
//! Utilise `windres` de MinGW (déjà utilisé pour la liaison) : aucune dépendance Cargo en plus.
//! Sur Linux (tests sur le VPS) ou si `windres` est absent : le build continue sans icône.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon/almanach.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/icon/almanach.ico");
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let nums: Vec<u32> = ver.split('.').map(|p| p.parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(4).collect();
    let (a, b, c, d) = (nums[0], nums[1], nums[2], nums[3]);
    // windres veut des « / » dans les chemins
    let ico_s = ico.to_string_lossy().replace('\\', "/");
    let rc = format!(
        r#"1 ICON "{ico_s}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040C04B0"
    BEGIN
      VALUE "ProductName", "Almanach"
      VALUE "FileDescription", "Almanach - tableau de bord pour Farming Simulator 25"
      VALUE "FileVersion", "{ver}"
      VALUE "ProductVersion", "{ver}"
      VALUE "InternalName", "almanach"
      VALUE "OriginalFilename", "almanach.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x040C, 1200
  END
END
"#
    );
    let rc_path = out.join("almanach.rc");
    std::fs::write(&rc_path, rc).expect("écriture du .rc");
    let obj = out.join("almanach_res.o");
    let tool = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    // windres prétraite le .rc avec « x86_64-w64-mingw32-gcc » : selon l'installation (VPS : variante « -posix » seulement) on lui
    // donne le compilateur déjà configuré pour la cible.
    let cc = std::env::var("CC_x86_64_pc_windows_gnu").unwrap_or_else(|_| "x86_64-w64-mingw32-gcc".into());
    let mut cmd = Command::new(&tool);
    cmd.arg("--preprocessor").arg(&cc);
    for a in ["-E", "-xc-header", "-DRC_INVOKED"] {
        cmd.arg("--preprocessor-arg").arg(a);
    }
    match cmd.arg("-i").arg(&rc_path).arg("-o").arg(&obj).arg("-O").arg("coff").status() {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", obj.display()),
        other => println!("cargo:warning=windres indisponible ou en échec ({other:?}) : exe sans icône"),
    }
}
