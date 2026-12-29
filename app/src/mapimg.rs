//! Fond de carte lu sur le PC de l'utilisateur, sans rien embarquer dans l'exe.
//!
//! Le mod Almanach (≥ 1.2) exporte dans `farm.json` (`map`) la taille du terrain et l'emplacement de l'image du PDA
//! (`imageFilename` du `map.xml`). Selon la carte :
//! - carte de base du jeu : `data/maps/mapXX/textures/ui/overview.dds`, fichier en clair ;
//! - carte de mod : une entrée `maps/…overview.dds` dans le zip du mod (lue seule, le zip n'est jamais extrait) ;
//! - DLC officiel : archive chiffrée que seul le jeu sait ouvrir → pas d'image (`Missing::Dlc`).
//!
//! Le jeu étale l'image sur DEUX fois le terrain : la carte est la moitié centrale (vérifié sur 5 cartes en comparant
//! le relief de `dem.png` à l'image). On décode donc seulement le centre, à 1 pixel par pixel du DDS (2 048² pour 4 096²).
//! Le résultat est gardé dans `%APPDATA%\Almanach\maps\<carte>.png` (relu tant que le fichier source n'a pas changé).
//! Une image posée à la main dans ce dossier sous le nom `<carte>.custom.png` (carré, déjà recadré sur le terrain)
//! prime sur tout : c'est la seule voie pour un DLC.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// Ce que l'app sait de la carte (lu dans `farm.json`).
#[derive(Clone, Debug, Default)]
pub struct Hints {
    pub map_id: String,
    /// côté du terrain en mètres (`map.terrainSize`)
    pub terrain: Option<f32>,
    /// chemin de l'image déclaré par le `map.xml`, `.png` ou `.dds`, éventuellement dans un zip (`…/X.zip/maps/overview.png`)
    pub image_path: Option<String>,
    /// zip du mod de la carte
    pub mod_file: Option<String>,
    /// dossier d'installation du jeu
    pub game_dir: Option<String>,
    /// `…/Documents/My Games/FarmingSimulator2025` : on y cherche `mods*/` quand le mod ne donne pas le zip
    pub docs_root: Option<PathBuf>,
    /// dossier du jeu saisi par le joueur dans les Paramètres ; vide = aucun
    pub typed_game: String,
    pub cache_dir: PathBuf,
    /// côté maximal d'une texture sur cette carte graphique ; une image plus grande est réduite
    pub max_side: Option<usize>,
}

/// Image prête à être envoyée au GPU.
pub struct Loaded {
    pub size: [usize; 2],
    pub rgb: Vec<u8>,
    /// côté de la carte en mètres
    pub extent: f32,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Missing {
    /// DLC officiel : archive chiffrée
    Dlc,
    /// taille du terrain inconnue (mod trop ancien) : placer l'image au hasard serait pire que pas d'image
    NoTerrain,
    /// aucun fichier d'image trouvé
    NotFound,
    /// fichier trouvé mais illisible / format non géré
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    File(PathBuf),
    Zip { zip: PathBuf, entry: String },
}

impl Source {
    fn describe(&self) -> String {
        match self {
            Source::File(p) => p.display().to_string(),
            Source::Zip { zip, entry } => format!("{}/{}", zip.display(), entry),
        }
    }
    /// identifie la version du fichier source : chemin + taille + date de modification
    fn key(&self) -> String {
        let p = match self {
            Source::File(p) => p,
            Source::Zip { zip, .. } => zip,
        };
        let meta = std::fs::metadata(p).ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        format!("{}|{len}|{mtime}", self.describe())
    }
}

/// Terrain de 2 048 m pour les cartes dont on connaît la taille même avec un mod plus ancien (cartes de base, Le Mechet, Deutschland).
pub fn known_extent(map_id: &str) -> Option<f32> {
    let l = map_id.to_ascii_lowercase();
    if matches!(l.as_str(), "mapus" | "mapeu" | "mapas") || l == "fs25_the_mechet.fs25_le_mechet" || l == "fs25_deutschland.samplemodmap" {
        Some(2048.0)
    } else {
        None
    }
}

fn safe_name(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

// ---------------------------------------------------------------------------------------------------------------------------
// Où est l'image
// ---------------------------------------------------------------------------------------------------------------------------

/// `.png` → `.dds` : le `map.xml` désigne un `.png`, le jeu charge le `.dds` qui est livré.
fn variants(p: &str) -> Vec<String> {
    let mut v = Vec::new();
    let lower = p.to_ascii_lowercase();
    if lower.ends_with(".png") {
        v.push(format!("{}dds", &p[..p.len() - 3]));
    }
    v.push(p.to_string());
    v
}

fn find_in_zip(zip: &Path, wanted: &[String]) -> Option<String> {
    let f = std::fs::File::open(zip).ok()?;
    let mut a = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut names: Vec<(String, u64)> = Vec::new();
    for i in 0..a.len() {
        if let Ok(e) = a.by_index_raw(i) {
            if let Ok(n) = e.name() {
                names.push((n.to_string(), e.size()));
            }
        }
    }
    for w in wanted {
        if let Some((n, _)) = names.iter().find(|(n, _)| n.eq_ignore_ascii_case(w)) {
            return Some(n.clone());
        }
    }
    None
}

/// Entrée `*overview.dds` la plus grosse d'un zip (repli quand le chemin déclaré n'y est pas).
fn guess_in_zip(zip: &Path) -> Option<String> {
    let f = std::fs::File::open(zip).ok()?;
    let mut a = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut best: Option<(String, u64)> = None;
    for i in 0..a.len() {
        if let Ok(e) = a.by_index_raw(i) {
            let Ok(name) = e.name() else { continue };
            if name.to_ascii_lowercase().ends_with("overview.dds") && best.as_ref().map(|b| e.size() > b.1).unwrap_or(true) {
                best = Some((name.to_string(), e.size()));
            }
        }
    }
    best.map(|b| b.0)
}

/// Résout un chemin déclaré par le mod : fichier sur disque, ou entrée d'un zip (`…/X.zip/entrée`).
fn from_declared(p: &str) -> Option<Source> {
    let p = p.replace('\\', "/");
    let lower = p.to_ascii_lowercase();
    if let Some(i) = lower.find(".zip/") {
        let zip = PathBuf::from(&p[..i + 4]);
        if !zip.is_file() {
            return None;
        }
        let entry = &p[i + 5..];
        let entry = find_in_zip(&zip, &variants(entry)).or_else(|| guess_in_zip(&zip))?;
        return Some(Source::Zip { zip, entry });
    }
    variants(&p).into_iter().map(PathBuf::from).find(|f| f.is_file()).map(Source::File)
}

fn from_zip(zip: &Path) -> Option<Source> {
    if !zip.is_file() {
        return None;
    }
    guess_in_zip(zip).map(|entry| Source::Zip { zip: zip.to_path_buf(), entry })
}

/// Un chemin réseau de Windows (`//hôte/partage`, `\\?\…`). Le simple fait de tester son existence contacte l'hôte et peut lui
/// envoyer l'empreinte du mot de passe Windows.
fn is_network(path: &str) -> bool {
    let p = path.trim_start().replace('\\', "/");
    p.starts_with("//") || p.starts_with("/??/")
}

/// Un chemin écrit par le mod ou par la carte peut-il être ouvert ? Sur le réseau, seulement dans un dossier choisi par le joueur
/// (`own`). Compare des textes : rien n'est touché.
fn may_open(path: &str, own: &[PathBuf]) -> bool {
    let plain = |p: &str| p.trim().replace('\\', "/").trim_end_matches('/').to_lowercase();
    let path = plain(path);
    if !is_network(&path) {
        return true;
    }
    let inside = |dir: &PathBuf| {
        let dir = plain(&dir.to_string_lossy());
        is_network(&dir) && path.strip_prefix(&dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    !path.split('/').any(|step| step == "..") && own.iter().any(inside)
}

fn locate(h: &Hints) -> Result<Source, Missing> {
    let declared = [&h.image_path, &h.mod_file, &h.game_dir].map(|p| p.as_deref());
    // un partage choisi par le joueur (Documents, mods ou jeu sur un serveur) continue à marcher ; cherché seulement si besoin
    let own = if declared.iter().flatten().any(|p| is_network(p)) { crate::catalog::player_folders(h.docs_root.as_deref(), &h.typed_game) } else { Vec::new() };
    let [image_path, mod_file, game_dir] = declared.map(|p| p.filter(|p| may_open(p, &own)));
    if let Some(s) = image_path.and_then(from_declared) {
        return Ok(s);
    }
    if let Some(s) = mod_file.and_then(|z| from_zip(Path::new(z))) {
        return Ok(s);
    }
    let l = h.map_id.to_ascii_lowercase();
    // carte de base : fichier en clair dans l'installation du jeu
    if matches!(l.as_str(), "mapus" | "mapeu" | "mapas") {
        if let Some(g) = game_dir {
            // le dossier s'écrit mapUS / mapEU / mapAS
            let f = Path::new(g).join("data").join("maps").join(format!("map{}", l[3..].to_ascii_uppercase())).join("textures").join("ui").join("overview.dds");
            if f.is_file() {
                return Ok(Source::File(f));
            }
        }
    }
    // carte de mod : le préfixe de l'identifiant est le nom du mod (`FS25_Deutschland.SampleModMap`)
    if let Some((modname, _)) = h.map_id.split_once('.') {
        if modname.to_ascii_lowercase().starts_with("pdlc_") {
            return Err(Missing::Dlc);
        }
        // un nom, pas un chemin : `join` abandonnerait le dossier des mods pour un chemin absolu ou réseau
        if let Some(root) = h.docs_root.as_ref().filter(|_| !modname.contains(['/', '\\', ':'])) {
            if let Ok(rd) = std::fs::read_dir(root) {
                let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("mods")).unwrap_or(false)).collect();
                dirs.sort();
                for d in dirs {
                    if let Some(s) = from_zip(&d.join(format!("{modname}.zip"))) {
                        return Ok(s);
                    }
                }
            }
        }
    }
    // un chemin déclaré dans le dossier des DLC : archive chiffrée
    if h.image_path.as_deref().map(|p| p.to_ascii_lowercase().contains("/pdlc/")).unwrap_or(false) {
        return Err(Missing::Dlc);
    }
    Err(Missing::NotFound)
}

// ---------------------------------------------------------------------------------------------------------------------------
// DDS
// ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fmt {
    Bc1,
    Bc3,
    /// 32 bits par pixel, octets dans l'ordre (r, g, b, a) à ces positions
    Raw32 { r: usize, g: usize, b: usize },
    /// 24 bits par pixel BGR
    Bgr24,
}

fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u32;
    let g = ((c >> 5) & 63) as u32;
    let b = (c & 31) as u32;
    [((r * 255 + 15) / 31) as u8, ((g * 255 + 31) / 63) as u8, ((b * 255 + 15) / 31) as u8]
}

/// Palette d'un bloc BC1 ; `force4` : BC3 utilise toujours les 4 couleurs.
fn bc1_palette(c0: u16, c1: u16, force4: bool) -> [[u8; 3]; 4] {
    let (a, b) = (rgb565(c0), rgb565(c1));
    let mix = |wa: u32, wb: u32| -> [u8; 3] { [0, 1, 2].map(|i| ((wa * a[i] as u32 + wb * b[i] as u32) / 3) as u8) };
    if c0 > c1 || force4 {
        [a, b, mix(2, 1), mix(1, 2)]
    } else {
        [a, b, [0, 1, 2].map(|i| ((a[i] as u32 + b[i] as u32) / 2) as u8), [0, 0, 0]]
    }
}

/// Décode le rectangle [x0, x1) × [y0, y1) du niveau principal d'un DDS en RVB.
fn decode_dds_region(d: &[u8], rect: Option<(usize, usize, usize, usize)>) -> Result<([usize; 2], Vec<u8>, [usize; 2]), String> {
    if d.len() < 128 || &d[0..4] != b"DDS " {
        return Err("mapimg.not_dds".into());
    }
    let h = u32le(d, 12).ok_or("mapimg.header")? as usize;
    let w = u32le(d, 16).ok_or("mapimg.header")? as usize;
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("{}|{w}×{h}", "mapimg.dimensions"));
    }
    let pf_flags = u32le(d, 80).ok_or("mapimg.header")?;
    let fourcc = &d[84..88];
    let bits = u32le(d, 88).unwrap_or(0);
    let (rm, gm, bm) = (u32le(d, 92).unwrap_or(0), u32le(d, 96).unwrap_or(0), u32le(d, 100).unwrap_or(0));
    let mut data_at = 128;
    let fmt = if pf_flags & 0x4 != 0 {
        match fourcc {
            b"DXT1" => Fmt::Bc1,
            b"DXT5" => Fmt::Bc3,
            b"DX10" => {
                data_at = 148;
                match u32le(d, 128).ok_or("mapimg.header_dx10")? {
                    71 | 72 => Fmt::Bc1,
                    77 | 78 => Fmt::Bc3,
                    28 | 29 => Fmt::Raw32 { r: 0, g: 1, b: 2 },
                    87 | 91 => Fmt::Raw32 { r: 2, g: 1, b: 0 },
                    n => return Err(format!("{}|{n}", "mapimg.dxgi_format")),
                }
            }
            other => return Err(format!("{}|{}", "mapimg.format", String::from_utf8_lossy(other))),
        }
    } else if pf_flags & 0x40 != 0 && bits == 32 {
        let pos = |m: u32| (m.trailing_zeros() / 8) as usize;
        Fmt::Raw32 { r: pos(rm), g: pos(gm), b: pos(bm) }
    } else if pf_flags & 0x40 != 0 && bits == 24 {
        Fmt::Bgr24
    } else {
        return Err("mapimg.pixel_format".into());
    };
    let (x0, y0, x1, y1) = rect.unwrap_or((0, 0, w, h));
    if x1 > w || y1 > h || x0 >= x1 || y0 >= y1 {
        return Err("mapimg.out_of_image".into());
    }
    let (ow, oh) = (x1 - x0, y1 - y0);
    let mut out = vec![0u8; ow * oh * 3];
    let body = &d[data_at.min(d.len())..];
    match fmt {
        Fmt::Bc1 | Fmt::Bc3 => {
            let bs = if fmt == Fmt::Bc1 { 8 } else { 16 };
            let bw = w.div_ceil(4);
            let bh = h.div_ceil(4);
            if body.len() < bw * bh * bs {
                return Err("mapimg.truncated".into());
            }
            for by in (y0 / 4)..=((y1 - 1) / 4) {
                for bx in (x0 / 4)..=((x1 - 1) / 4) {
                    let o = (by * bw + bx) * bs;
                    let c = &body[o + bs - 8..o + bs];
                    let pal = bc1_palette(u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]]), fmt == Fmt::Bc3);
                    let idx = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
                    for py in 0..4 {
                        for px in 0..4 {
                            let (x, y) = (bx * 4 + px, by * 4 + py);
                            if x < x0 || x >= x1 || y < y0 || y >= y1 {
                                continue;
                            }
                            let col = pal[((idx >> (2 * (py * 4 + px))) & 3) as usize];
                            let oo = ((y - y0) * ow + (x - x0)) * 3;
                            out[oo..oo + 3].copy_from_slice(&col);
                        }
                    }
                }
            }
        }
        Fmt::Raw32 { r, g, b } => {
            if body.len() < w * h * 4 {
                return Err("mapimg.truncated".into());
            }
            for y in y0..y1 {
                for x in x0..x1 {
                    let o = (y * w + x) * 4;
                    let oo = ((y - y0) * ow + (x - x0)) * 3;
                    out[oo] = body[o + r];
                    out[oo + 1] = body[o + g];
                    out[oo + 2] = body[o + b];
                }
            }
        }
        Fmt::Bgr24 => {
            if body.len() < w * h * 3 {
                return Err("mapimg.truncated".into());
            }
            for y in y0..y1 {
                for x in x0..x1 {
                    let o = (y * w + x) * 3;
                    let oo = ((y - y0) * ow + (x - x0)) * 3;
                    out[oo] = body[o + 2];
                    out[oo + 1] = body[o + 1];
                    out[oo + 2] = body[o];
                }
            }
        }
    }
    Ok(([ow, oh], out, [w, h]))
}

/// Moitié centrale d'une image DDS carrée (la carte proprement dite, voir l'en-tête du module).
pub fn decode_center(d: &[u8]) -> Result<([usize; 2], Vec<u8>), String> {
    let w = u32le(d, 16).ok_or("mapimg.header")? as usize;
    let h = u32le(d, 12).ok_or("mapimg.header")? as usize;
    if w != h || w < 64 {
        return Err(format!("{}|{w}×{h}", "mapimg.not_square"));
    }
    let (size, rgb, _) = decode_dds_region(d, Some((w / 4, h / 4, w - w / 4, h - h / 4)))?;
    Ok((size, rgb))
}

// ---------------------------------------------------------------------------------------------------------------------------
// PNG de cache
// ---------------------------------------------------------------------------------------------------------------------------

/// Au-delà, l'image (posée à la main) est refusée sans être décodée : plus d'un gigaoctet en mémoire.
const PNG_MAX_SIDE: u32 = 16384;

/// Réduit l'image par un facteur entier (moyenne des pixels) pour que ses deux côtés tiennent dans `max`.
fn shrink(size: [usize; 2], rgb: Vec<u8>, max: usize) -> ([usize; 2], Vec<u8>) {
    let [w, h] = size;
    let k = w.max(h).div_ceil(max.max(1));
    if k <= 1 {
        return (size, rgb);
    }
    let (nw, nh) = (w.div_ceil(k), h.div_ceil(k));
    let mut out = Vec::with_capacity(nw * nh * 3);
    for y in 0..nh {
        for x in 0..nw {
            let (mut acc, mut n) = ([0u32; 3], 0u32);
            for sy in y * k..((y + 1) * k).min(h) {
                for sx in x * k..((x + 1) * k).min(w) {
                    let o = (sy * w + sx) * 3;
                    for c in 0..3 {
                        acc[c] += rgb[o + c] as u32;
                    }
                    n += 1;
                }
            }
            out.extend(acc.map(|a| (a / n) as u8));
        }
    }
    ([nw, nh], out)
}

fn read_png(path: &Path) -> Option<([usize; 2], Vec<u8>)> {
    let f = std::fs::File::open(path).ok()?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(f));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut r = dec.read_info().ok()?;
    if r.info().width.max(r.info().height) > PNG_MAX_SIDE {
        return None;
    }
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgba => buf[..info.buffer_size()].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        _ => return None,
    };
    if w == 0 || h == 0 || rgb.len() != w * h * 3 {
        return None;
    }
    Some(([w, h], rgb))
}

fn write_png(path: &Path, size: [usize; 2], rgb: &[u8]) -> bool {
    let tmp = path.with_extension("tmp");
    let ok = (|| -> Option<()> {
        let f = std::fs::File::create(&tmp).ok()?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), size[0] as u32, size[1] as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(rgb).ok()?;
        w.finish().ok()?;
        Some(())
    })()
    .is_some();
    if ok {
        std::fs::rename(&tmp, path).is_ok()
    } else {
        let _ = std::fs::remove_file(&tmp);
        false
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// Chargement
// ---------------------------------------------------------------------------------------------------------------------------

/// Octets lus au plus dans une image : 16 384² en BC3 avec ses réductions tient dedans. L'image principale est au début du fichier : une
/// image coupée ici se décode si elle y est entière, et sinon est annoncée tronquée.
const MAX_IMAGE: u64 = 400 * 1024 * 1024;

fn read_source(src: &Source, limit: u64) -> Result<Vec<u8>, String> {
    // la taille annoncée par un zip n'est pas crue : la mémoire est prise au fil de la lecture
    let read = |source: &mut dyn Read| {
        let mut v = Vec::new();
        source.take(limit).read_to_end(&mut v).map(|_| v).map_err(|e| e.to_string())
    };
    match src {
        Source::File(p) => read(&mut std::fs::File::open(p).map_err(|e| e.to_string())?),
        Source::Zip { zip, entry } => {
            let f = std::fs::File::open(zip).map_err(|e| e.to_string())?;
            let mut a = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
            let mut e = a.by_name(entry).map_err(|e| e.to_string())?;
            read(&mut e)
        }
    }
}

pub fn load(h: &Hints) -> Result<Loaded, Missing> {
    let mut l = load_full(h)?;
    if let Some(max) = h.max_side {
        (l.size, l.rgb) = shrink(l.size, l.rgb, max);
    }
    Ok(l)
}

fn load_full(h: &Hints) -> Result<Loaded, Missing> {
    let name = safe_name(&h.map_id);
    let extent = h.terrain.or_else(|| known_extent(&h.map_id));
    // image posée à la main (déjà recadrée sur le terrain)
    let custom = h.cache_dir.join(format!("{name}.custom.png"));
    if custom.is_file() {
        let e = extent.ok_or(Missing::NoTerrain)?;
        let (size, rgb) = read_png(&custom).ok_or_else(|| Missing::Unreadable(custom.display().to_string()))?;
        return Ok(Loaded { size, rgb, extent: e, source: custom.display().to_string() });
    }
    let png_path = h.cache_dir.join(format!("{name}.png"));
    let key_path = h.cache_dir.join(format!("{name}.key"));
    let cached = |want: Option<&str>| -> Option<Loaded> {
        let key = std::fs::read_to_string(&key_path).ok()?;
        let (e, rest) = key.split_once('\n')?;
        if want.map(|w| w != rest.trim_end()).unwrap_or(false) {
            return None;
        }
        let (size, rgb) = read_png(&png_path)?;
        Some(Loaded { size, rgb, extent: e.trim().parse().ok()?, source: rest.trim_end().to_string() })
    };
    let src = match locate(h) {
        Ok(s) => s,
        // le jeu n'est plus là mais on a déjà décodé cette carte : on garde l'image
        Err(m) => return cached(None).ok_or(m),
    };
    let extent = extent.ok_or(Missing::NoTerrain)?;
    let key = format!("{extent}\n{}", src.key());
    if let Some(l) = cached(Some(&src.key())) {
        if (l.extent - extent).abs() < 0.5 {
            return Ok(l);
        }
    }
    let bytes = read_source(&src, MAX_IMAGE).map_err(Missing::Unreadable)?;
    let (size, rgb) = decode_center(&bytes).map_err(Missing::Unreadable)?;
    let _ = std::fs::create_dir_all(&h.cache_dir);
    if write_png(&png_path, size, &rgb) {
        let _ = std::fs::write(&key_path, key);
    }
    Ok(Loaded { size, rgb, extent, source: src.describe() })
}

/// Lance le chargement dans un thread (décoder 4 096² prend ~0,3 s, relire le zip d'un mod davantage).
pub fn spawn(h: Hints) -> mpsc::Receiver<Result<Loaded, Missing>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(load(&h));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DDS BC1 synthétique : `w`×`h`, chaque bloc 4×4 d'une seule couleur (r, g, b grossiers = formule du test).
    fn synthetic_bc1(w: usize, h: usize, color_of: impl Fn(usize, usize) -> u16) -> Vec<u8> {
        let mut d = vec![0u8; 128];
        d[0..4].copy_from_slice(b"DDS ");
        d[4..8].copy_from_slice(&124u32.to_le_bytes());
        d[12..16].copy_from_slice(&(h as u32).to_le_bytes());
        d[16..20].copy_from_slice(&(w as u32).to_le_bytes());
        d[76..80].copy_from_slice(&32u32.to_le_bytes());
        d[80..84].copy_from_slice(&4u32.to_le_bytes());
        d[84..88].copy_from_slice(b"DXT1");
        for by in 0..h / 4 {
            for bx in 0..w / 4 {
                let c = color_of(bx, by);
                d.extend_from_slice(&c.to_le_bytes());
                d.extend_from_slice(&c.to_le_bytes());
                d.extend_from_slice(&[0, 0, 0, 0]); // tous les pixels = couleur 0
            }
        }
        d
    }

    #[test]
    fn bc1_center_crop_has_the_right_pixels() {
        // 64×64 : bloc (bx, by) rouge si bx ≥ 8 (moitié droite), sinon vert ; le centre = x 16..48
        let d = synthetic_bc1(64, 64, |bx, _| if bx >= 8 { 0xF800 } else { 0x07E0 });
        let (size, rgb) = decode_center(&d).unwrap();
        assert_eq!(size, [32, 32]);
        assert_eq!(&rgb[0..3], &[0, 255, 0], "pixel (0,0) du centre = x 16 de l'image = vert");
        let last = (31 * 32 + 31) * 3;
        assert_eq!(&rgb[last..last + 3], &[255, 0, 0], "dernier pixel = x 47 = rouge");
        // la frontière vert/rouge est à x = 32 de l'image, donc à 16 dans le recadrage
        assert_eq!(&rgb[15 * 3..15 * 3 + 3], &[0, 255, 0]);
        assert_eq!(&rgb[16 * 3..16 * 3 + 3], &[255, 0, 0]);
    }

    #[test]
    fn dds_errors_are_reported_not_panicking() {
        assert!(decode_center(b"hello").is_err());
        let mut d = synthetic_bc1(64, 64, |_, _| 0);
        d.truncate(200);
        assert_eq!(decode_center(&d).unwrap_err(), "mapimg.truncated");
        let mut d = synthetic_bc1(64, 32, |_, _| 0);
        assert!(decode_center(&d).unwrap_err().starts_with("mapimg.not_square|"));
        d[84..88].copy_from_slice(b"ATI2");
        assert!(decode_center(&d).is_err());
    }

    #[test]
    fn declared_png_resolves_to_dds_on_disk() {
        let dir = std::env::temp_dir().join(format!("almanach_mapimg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("textures/ui")).unwrap();
        std::fs::write(dir.join("textures/ui/overview.dds"), synthetic_bc1(64, 64, |_, _| 0x07E0)).unwrap();
        let h = Hints { map_id: "MapUS".into(), image_path: Some(format!("{}/textures/ui/overview.png", dir.display())), terrain: Some(2048.0), cache_dir: dir.join("cache"), ..Default::default() };
        let l = load(&h).unwrap();
        assert_eq!((l.size, l.extent), ([32, 32], 2048.0));
        // deuxième appel : relu depuis le cache PNG, même résultat
        let again = load(&h).unwrap();
        assert_eq!(again.rgb, l.rgb);
        assert!(dir.join("cache/MapUS.png").is_file() && dir.join("cache/MapUS.key").is_file());
        // sans taille de terrain (mod ancien) et carte inconnue : pas d'image plutôt qu'une image mal calée
        let h2 = Hints { map_id: "Autre.Carte".into(), terrain: None, ..h.clone() };
        assert_eq!(load(&h2).err(), Some(Missing::NoTerrain));
        // une image posée à la main prime
        std::fs::write(dir.join("cache/MapUS.custom.png"), b"pas un png").unwrap();
        assert!(matches!(load(&h), Err(Missing::Unreadable(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Image posée à la main plus grande que la limite du GPU : réduite ; démesurée : refusée sans décodage.
    #[test]
    fn custom_image_fits_the_gpu_limit() {
        let dir = std::env::temp_dir().join(format!("almanach_mapimg_big_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 100×100, moitié gauche blanche, moitié droite noire
        let rgb: Vec<u8> = (0..100 * 100).flat_map(|i| [if i % 100 < 50 { 255u8 } else { 0 }; 3]).collect();
        assert!(write_png(&dir.join("X.custom.png"), [100, 100], &rgb));
        let h = Hints { map_id: "X".into(), terrain: Some(2048.0), cache_dir: dir.clone(), max_side: Some(100), ..Default::default() };
        assert_eq!(load(&h).unwrap().size, [100, 100], "à la limite : intacte");
        let l = load(&Hints { max_side: Some(40), ..h.clone() }).unwrap();
        assert_eq!((l.size, l.rgb.len(), l.extent), ([34, 34], 34 * 34 * 3, 2048.0));
        assert_eq!((l.rgb[0], l.rgb[33 * 3]), (255, 0));
        assert!(write_png(&dir.join("X.custom.png"), [PNG_MAX_SIDE as usize + 1, 1], &vec![0u8; (PNG_MAX_SIDE as usize + 1) * 3]));
        assert!(matches!(load(&h), Err(Missing::Unreadable(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base_map_and_dlc_and_unknown_are_told_apart() {
        let dir = std::env::temp_dir().join(format!("almanach_mapimg2_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ui = dir.join("game/data/maps/mapEU/textures/ui");
        std::fs::create_dir_all(&ui).unwrap();
        std::fs::write(ui.join("overview.dds"), synthetic_bc1(64, 64, |_, _| 0)).unwrap();
        let base = Hints { map_id: "MapEU".into(), game_dir: Some(format!("{}/game/", dir.display())), terrain: Some(2048.0), cache_dir: dir.join("c"), ..Default::default() };
        assert!(matches!(locate(&base), Ok(Source::File(_))), "carte de base trouvée par son identifiant");
        let dlc = Hints { map_id: "pdlc_beansAndAlpacasPack.beansAndAlpacasMap".into(), terrain: Some(4096.0), cache_dir: dir.join("c"), ..Default::default() };
        assert_eq!(load(&dlc).err(), Some(Missing::Dlc));
        let dlc2 = Hints { map_id: "x".into(), image_path: Some("C:/Games/FS25/pdlc/pack/map/overview.png".into()), terrain: Some(4096.0), cache_dir: dir.join("c"), ..Default::default() };
        assert_eq!(load(&dlc2).err(), Some(Missing::Dlc));
        let unknown = Hints { map_id: "Rien".into(), cache_dir: dir.join("c"), ..Default::default() };
        assert_eq!(load(&unknown).err(), Some(Missing::NotFound));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un chemin réseau écrit par une carte n'est jamais ouvert, sauf dans un dossier du joueur. Sous Linux « //tmp/x » désigne
    /// « /tmp/x » : l'image existe donc bel et bien, et seul le refus l'écarte.
    #[test]
    fn network_paths_from_a_map_are_never_opened() {
        let dir = std::env::temp_dir().join(format!("almanach_mapimg_net_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ui = dir.join("share/data/maps/mapEU/textures/ui");
        std::fs::create_dir_all(&ui).unwrap();
        std::fs::write(ui.join("overview.dds"), synthetic_bc1(64, 64, |_, _| 0)).unwrap();
        let zip = dir.join("share/Carte.zip");
        crate::save::tests::write_zip(&zip, &[("maps/overview.dds".into(), synthetic_bc1(64, 64, |_, _| 0))]);
        let net = |p: &Path| format!("/{}", p.display());
        let base = Hints { map_id: "X.Carte".into(), cache_dir: dir.join("c"), ..Default::default() };
        let hostile = [
            Hints { image_path: Some(net(&ui.join("overview.png"))), ..base.clone() },
            Hints { image_path: Some(net(&ui.join("overview.png")).replacen("//", "\\\\", 1)), ..base.clone() },
            Hints { image_path: Some(format!("{}/maps/overview.png", net(&zip))), ..base.clone() },
            Hints { mod_file: Some(net(&zip)), ..base.clone() },
            Hints { map_id: "MapEU".into(), game_dir: Some(format!("{}/", net(&dir.join("share")))), ..base.clone() },
            // l'identifiant de la carte sert de nom de fichier
            Hints { map_id: format!("{}.Carte", net(&zip.with_extension(""))), docs_root: Some(dir.clone()), ..base.clone() },
        ];
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        for h in &hostile {
            assert_eq!(locate(h), Err(Missing::NotFound), "{h:?}");
        }
        // le même chemin dans le partage du joueur : son dossier FS25, ses mods déplacés, le jeu qu'il a saisi
        let shared = PathBuf::from(net(&dir.join("share")));
        for h in &hostile[..4] {
            assert!(locate(&Hints { docs_root: Some(shared.clone()), ..h.clone() }).is_ok(), "{h:?}");
        }
        let docs = dir.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("gameSettings.xml"), format!("<gameSettings><modsDirectoryOverride active=\"true\" directory=\"{}/\"/></gameSettings>", shared.display())).unwrap();
        assert!(locate(&Hints { docs_root: Some(docs), ..hostile[3].clone() }).is_ok());
        std::fs::create_dir_all(dir.join("share/data/vehicles")).unwrap();
        assert!(locate(&Hints { typed_game: shared.display().to_string(), ..hostile[4].clone() }).is_ok());

        let own = [PathBuf::from("\\\\NAS\\Jeux"), PathBuf::from("D:\\Jeux")];
        for (path, open) in [("//nas/jeux/mods/a.zip", true), ("\\\\nas\\Jeux", true), ("//nas/jeux2/a.zip", false), ("//nas/jeux/../autre/a.zip", false), ("//autre/x.png", false), ("/\\autre/x.png", false), ("\\\\?\\UNC\\autre\\x.png", false), ("/??/UNC/autre/x.png", false), (" //autre/x.png", false), ("C:/Jeux/a.zip", true)] {
            assert_eq!(may_open(path, &own), open, "{path}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un zip qui annonce une image de 4 Go, et une image plus longue que la limite.
    #[test]
    fn an_announced_size_is_not_trusted() {
        let dir = std::env::temp_dir().join(format!("almanach_mapimg_size_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (zip, entry) = (dir.join("a.zip"), "maps/overview.dds".to_string());
        let image = synthetic_bc1(64, 64, |_, _| 0x07E0);
        crate::save::tests::write_zip(&zip, &[(entry.clone(), image.clone())]);
        // la taille dépliée dans l'index du zip : 24 octets après le début de l'entrée
        let mut bytes = std::fs::read(&zip).unwrap();
        let index = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        bytes[index + 24..index + 28].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        std::fs::write(&zip, bytes).unwrap();
        let src = Source::Zip { zip, entry };
        let size = zip::ZipArchive::new(std::fs::File::open(dir.join("a.zip")).unwrap()).unwrap().by_name("maps/overview.dds").unwrap().size();
        assert_eq!(size, 0xFFFF_FFF0, "le zip ment bien");
        let read = read_source(&src, MAX_IMAGE).unwrap_or_default();
        assert!(read.capacity() < 1024 * 1024 && (read.is_empty() || read == image), "{} octets réservés", read.capacity());
        assert_eq!(read_source(&src, 200).unwrap().len(), 200, "jamais plus que la limite");
        std::fs::write(dir.join("b.dds"), &image).unwrap();
        assert_eq!(read_source(&Source::File(dir.join("b.dds")), 200).unwrap().len(), 200);
        assert_eq!(read_source(&Source::File(dir.join("b.dds")), MAX_IMAGE).unwrap(), image);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Vrais fichiers : `ALMANACH_TEST_DDS` = un overview.dds 4096², `ALMANACH_TEST_DDS_REF` = son centre recadré par Pillow (PNG),
    /// `ALMANACH_TEST_ZIP` = un zip qui le contient sous `maps/overview.dds`.
    #[test]
    fn real_dds_matches_pillow_and_zip_works() {
        let (Some(dds), Some(refp)) = (std::env::var_os("ALMANACH_TEST_DDS"), std::env::var_os("ALMANACH_TEST_DDS_REF")) else { return };
        let bytes = std::fs::read(&dds).unwrap();
        let t = std::time::Instant::now();
        let (size, rgb) = decode_center(&bytes).unwrap();
        println!("décodage du centre : {:?}", t.elapsed());
        let (rs, rr) = read_png(Path::new(&refp)).unwrap();
        assert_eq!(size, rs);
        let diff: u64 = rgb.iter().zip(&rr).map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as u64).sum();
        let mean = diff as f64 / rgb.len() as f64;
        println!("écart moyen avec Pillow : {mean:.4}/255");
        assert!(mean < 1.0, "écart {mean}");
        if let Some(zip) = std::env::var_os("ALMANACH_TEST_ZIP") {
            let dir = std::env::temp_dir().join(format!("almanach_zip_{}", std::process::id()));
            let h = Hints { map_id: "FS25_Test.Carte".into(), terrain: Some(2048.0), image_path: Some(format!("{}/maps/overview.png", Path::new(&zip).display())), cache_dir: dir.clone(), ..Default::default() };
            let l = load(&h).unwrap();
            assert_eq!(l.rgb, rgb, "lu dans le zip = lu sur disque");
            // sans chemin déclaré : le préfixe de l'identifiant retrouve le zip dans un dossier `mods*` de docs_root
            let docs = std::env::temp_dir().join(format!("almanach_docs_{}", std::process::id()));
            std::fs::create_dir_all(docs.join("mods Test")).unwrap();
            std::fs::copy(&zip, docs.join("mods Test/FS25_Test.zip")).unwrap();
            let h2 = Hints { image_path: None, docs_root: Some(docs.clone()), cache_dir: dir.join("b"), ..h.clone() };
            assert_eq!(load(&h2).unwrap().rgb, rgb);
            let _ = std::fs::remove_dir_all(&docs);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
