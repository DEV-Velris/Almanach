//! Décodeurs des formats binaires du jeu lus dans une sauvegarde ou une carte : `.grle` et `.gdm` (une valeur par point du terrain), et
//! les parties utiles d'un `.i3d` (contours des champs, ordre des cultures). Formats d'après la documentation de Paint-a-Farm/grleconvert.
//!
//! Ces fichiers viennent d'un serveur ou d'un mod, donc non fiables. Une carte n'est jamais dépliée en entier : on n'en lit que les points
//! demandés, avec une mémoire proportionnelle au fichier reçu et un temps proportionnel à sa taille. Un fichier qui ne donne pas
//! exactement le nombre de points annoncé est refusé.
use std::collections::HashMap;
use std::io::BufRead;

/// Côté d'une carte en points : 4 096 en vrai sur un terrain de 2 km, 16 384 sur un terrain de 8 km.
const MAX_SIDE: usize = 16_384;

fn word(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?]) as usize)
}

/// Le point d'une carte de `side` points de côté où tombe la coordonnée `v` (en mètres, 0 au centre) d'un terrain de `terrain` mètres.
pub fn cell(v: f64, terrain: f64, side: usize) -> usize {
    (((v + terrain / 2.0) * side as f64 / terrain).floor().max(0.0) as usize).min(side - 1)
}

// --- GRLE ---------------------------------------------------------------------------------------------------------------------

/// Une valeur de 8 bits par point, en suites de points égaux.
pub struct Grle<'a> {
    pub width: usize,
    pub height: usize,
    body: &'a [u8],
}

impl<'a> Grle<'a> {
    pub fn open(d: &'a [u8]) -> Option<Self> {
        let (width, height) = (word(d, 6)? * 256, word(d, 10)? * 256);
        let fits = |n: usize| (1..=MAX_SIDE).contains(&n);
        (d.starts_with(b"GRLE") && fits(width) && fits(height)).then_some(())?;
        Some(Self { width, height, body: d.get(21..)? })
    }

    /// Chaque suite, dans l'ordre : (valeur, premier point, longueur). `None` si elles ne couvrent pas exactement la carte.
    pub fn runs(&self, mut each: impl FnMut(u8, usize, usize)) -> Option<()> {
        let (d, total) = (self.body, self.width * self.height);
        let (mut i, mut at) = (0, 0);
        while i < d.len() {
            let value = d[i];
            let mut len = 1;
            i += 1;
            if d.get(i) == Some(&value) {
                i += 1;
                len = 2;
                loop {
                    let more = *d.get(i)?;
                    i += 1;
                    len += more as usize;
                    if more != 255 {
                        break;
                    }
                }
            }
            if len > total - at {
                return None;
            }
            each(value, at, len);
            at += len;
        }
        (at == total).then_some(())
    }

    /// La valeur en chacun de ces points (x, z en mètres), lue en une passe.
    pub fn sample(&self, points: &[[f64; 2]], terrain: f64) -> Option<Vec<u8>> {
        let mut wanted: Vec<(usize, usize)> = points.iter().enumerate().map(|(i, p)| (cell(p[1], terrain, self.height) * self.width + cell(p[0], terrain, self.width), i)).collect();
        wanted.sort_unstable();
        let mut out = vec![0; points.len()];
        let mut next = 0;
        self.runs(|value, start, len| {
            while let Some((_, i)) = wanted.get(next).filter(|(pixel, _)| *pixel < start + len) {
                out[*i] = value;
                next += 1;
            }
        })?;
        Some(out)
    }
}

// --- GDM ----------------------------------------------------------------------------------------------------------------------

/// Jusqu'à 24 bits par point, en carrés compressés à part ; les bits sont répartis en tranches.
pub struct Gdm<'a> {
    pub side: usize,
    /// côté d'un carré
    chunk: usize,
    /// premier bit de chaque tranche
    shifts: Vec<u32>,
    /// où commence chaque tranche de chaque carré
    offsets: Vec<u32>,
    data: &'a [u8],
}

impl<'a> Gdm<'a> {
    pub fn open(d: &'a [u8]) -> Option<Self> {
        let (fields, body) = if d.starts_with(b"\"MDF") { (8, 16) } else if d.starts_with(b"!MDF") { (4, 9) } else { return None };
        let [size, chunk, _, channels, parts] = d.get(fields..fields + 5)?.try_into().ok()?;
        ((size as usize) < 10 && (3..=8).contains(&chunk) && (1..=24).contains(&channels) && (1..=8).contains(&parts)).then_some(())?;
        let (side, chunk) = (32usize << size, 1usize << chunk);
        let start = body + parts as usize - 1;
        let mut shifts = vec![0];
        shifts.extend(d.get(body..start)?.iter().map(|b| *b as u32));
        let ordered = shifts.windows(2).all(|w| w[0] < w[1]) && shifts.last() < Some(&(channels as u32));
        (side <= MAX_SIDE && chunk <= side && ordered && d.len() < u32::MAX as usize).then_some(())?;
        // une tranche prend au moins 4 octets : la table est toujours plus petite que le fichier
        let count = (side / chunk).pow(2) * parts as usize;
        (count <= d.len() / 4).then_some(())?;
        let mut offsets = Vec::with_capacity(count);
        let mut at = start;
        for _ in 0..count {
            let (bits, colours) = (*d.get(at)? as usize, *d.get(at + 1)? as usize);
            (bits <= 16 && bits + colours > 0).then_some(())?;
            offsets.push(at as u32);
            at += 2 + 2 * colours + bits * (chunk * chunk / 8);
        }
        (at == d.len()).then_some(Self { side, chunk, shifts, offsets, data: d })
    }

    pub fn at(&self, x: usize, y: usize) -> Option<u32> {
        let (d, per_row) = (self.data, self.side / self.chunk);
        let square = (y / self.chunk) * per_row + x / self.chunk;
        let i = (y % self.chunk) * self.chunk + x % self.chunk;
        let mut out = 0;
        for (part, shift) in self.shifts.iter().enumerate() {
            let at = *self.offsets.get(square * self.shifts.len() + part)? as usize;
            let (bits, colours) = (d[at] as usize, d[at + 1] as usize);
            let value = if bits == 0 {
                word(d, at + 2)?
            } else {
                let bit = i * bits;
                let from = at + 2 + 2 * colours + bit / 8;
                // le fichier peut finir juste après la valeur
                let raw = (0..3).fold(0usize, |raw, k| raw | (d.get(from + k).copied().unwrap_or(0) as usize) << (8 * k));
                let value = (raw >> (bit % 8)) & ((1 << bits) - 1);
                match colours {
                    0 => value,
                    n if value < n => word(d, at + 2 + 2 * value)?,
                    _ => return None,
                }
            };
            out |= (value as u32) << shift;
        }
        Some(out)
    }

    pub fn sample(&self, points: &[[f64; 2]], terrain: f64) -> Option<Vec<u32>> {
        points.iter().map(|p| self.at(cell(p[0], terrain, self.side), cell(p[1], terrain, self.side))).collect()
    }

    /// Valeur la plus fréquente à partir de `least`, à `radius` points autour ; 0 s'il n'y en a pas.
    pub fn sample_near(&self, points: &[[f64; 2]], terrain: f64, radius: usize, least: u32) -> Option<Vec<u32>> {
        let near = |p: &[f64; 2]| {
            let (x, y) = (cell(p[0], terrain, self.side), cell(p[1], terrain, self.side));
            let mut counts: HashMap<u32, usize> = HashMap::new();
            for y in y.saturating_sub(radius)..=(y + radius).min(self.side - 1) {
                for x in x.saturating_sub(radius)..=(x + radius).min(self.side - 1) {
                    *counts.entry(self.at(x, y)?).or_default() += 1;
                }
            }
            counts.retain(|value, _| *value >= least);
            Some(most(counts).unwrap_or(0))
        };
        points.iter().map(near).collect()
    }
}

/// La valeur la plus fréquente ; à égalité, la plus petite.
pub fn most<K: Ord>(counts: impl IntoIterator<Item = (K, usize)>) -> Option<K> {
    counts.into_iter().filter(|(_, n)| *n > 0).max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(k, _)| k)
}

// --- I3D ----------------------------------------------------------------------------------------------------------------------

/// Lu au plus dans une carte (26 Mo pour une grande) ; la lecture s'arrête dès que les contours sont lus.
pub const MAX_I3D: u64 = 160 * 1024 * 1024;
const MAX_TAG: usize = 16 * 1024;
const MAX_DEPTH: usize = 256;
const MAX_FILES: usize = 50_000;
const MAX_TYPES: usize = 1024;
/// Champs d'une carte (136 en vrai), sommets d'un champ (quelques centaines) et de tous.
pub const MAX_FIELDS: usize = 2000;
const MAX_POINTS: usize = 4000;
const MAX_ALL_POINTS: usize = 200_000;

/// Une couche de végétation : une valeur donne un type (ses premiers bits) et un stade.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foliage {
    /// nom de fichier de la couche, sans dossier ni extension
    pub layer: String,
    pub type_bits: u32,
    /// le type 1 est le premier
    pub types: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Scene {
    files: HashMap<String, String>,
    /// nom de la couche -> fichier
    layers: HashMap<String, String>,
    foliage: Vec<Foliage>,
    /// contours en mètres
    pub fields: Vec<Vec<[f64; 2]>>,
    /// contours inutilisables : tournés ou étirés (jamais vu), démesurés, ou trop nombreux
    pub skipped: usize,
}

impl Scene {
    pub fn layer(&self, name: &str) -> Option<&str> {
        self.files.get(self.layers.get(name)?).map(String::as_str)
    }

    pub fn foliage(&self, layer: &str) -> Option<&Foliage> {
        self.foliage.iter().find(|f| f.layer.eq_ignore_ascii_case(layer))
    }
}

/// Les balises d'un XML lu en flux : une balise démesurée est raccourcie, jamais gardée.
struct Tags<R> {
    source: R,
    tag: Vec<u8>,
}

impl<R: BufRead> Tags<R> {
    fn byte(&mut self) -> Option<u8> {
        let b = *self.source.fill_buf().ok()?.first()?;
        self.source.consume(1);
        Some(b)
    }

    fn skip_to(&mut self, end: &[u8]) -> Option<()> {
        let mut last = Vec::with_capacity(end.len() + 1);
        while last != end {
            last.push(self.byte()?);
            if last.len() > end.len() {
                last.remove(0);
            }
        }
        Some(())
    }

    /// La balise suivante, sans ses chevrons ; commentaires, textes bruts et en-têtes sont passés.
    fn next(&mut self) -> Option<String> {
        loop {
            loop {
                let buffer = self.source.fill_buf().ok()?;
                (!buffer.is_empty()).then_some(())?;
                let found = buffer.iter().position(|b| *b == b'<');
                let used = found.map_or(buffer.len(), |i| i + 1);
                self.source.consume(used);
                if found.is_some() {
                    break;
                }
            }
            self.tag.clear();
            let (mut quote, mut last) = (None, 0);
            loop {
                let b = self.byte()?;
                match quote {
                    Some(q) if q == b => quote = None,
                    Some(_) => {}
                    None if b == b'>' => break,
                    None if b == b'"' || b == b'\'' => quote = Some(b),
                    None => {}
                }
                if self.tag.len() < MAX_TAG {
                    self.tag.push(b);
                }
                last = b;
                if self.tag == b"!--" {
                    self.skip_to(b"-->")?;
                    break;
                }
                if self.tag == b"![CDATA[" {
                    self.skip_to(b"]]>")?;
                    break;
                }
            }
            if self.tag.first().is_some_and(|b| *b != b'!' && *b != b'?') {
                // une balise raccourcie garde sa fin : « / » dit si elle a un contenu
                if last == b'/' && self.tag.last() != Some(&b'/') {
                    self.tag.push(b'/');
                }
                return Some(String::from_utf8_lossy(&self.tag).into_owned());
            }
        }
    }
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag.split_once(|c: char| c.is_ascii_whitespace())?.1;
    loop {
        let (key, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let (value, next) = after[1..].split_once(quote)?;
        if key.trim() == name {
            return Some(value);
        }
        rest = next;
    }
}

/// Trois nombres « x y z » ; absents, `default` partout.
fn vector(tag: &str, name: &str, default: f64) -> Option<[f64; 3]> {
    let Some(text) = attribute(tag, name) else { return Some([default; 3]) };
    let numbers: Vec<f64> = text.split_ascii_whitespace().map(|n| n.parse().ok().filter(|v: &f64| v.is_finite())).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Other,
    /// le groupe « fields » : un groupe par champ, dont l'enfant « polygonPoints » contient les sommets
    Fields,
    Field,
    Outline,
    Foliage,
}

struct Level {
    role: Role,
    /// position dans le monde ; `None` : un des groupes au-dessus est tourné ou étiré
    at: Option<[f64; 2]>,
}

/// Ce que la carte dit de ses champs et de ses cultures. S'arrête à la fin du groupe des champs.
pub fn scan_i3d(source: impl BufRead) -> Scene {
    let mut tags = Tags { source: source.take(MAX_I3D), tag: Vec::new() };
    let mut scene = Scene::default();
    let mut stack: Vec<Level> = Vec::new();
    let mut outline: Option<Vec<[f64; 2]>> = None;
    let mut total = 0;
    while let Some(tag) = tags.next() {
        if tag.starts_with('/') {
            match stack.pop().map(|l| l.role) {
                Some(Role::Field) => match outline.take() {
                    Some(points) if (3..=MAX_POINTS).contains(&points.len()) && scene.fields.len() < MAX_FIELDS => scene.fields.push(points),
                    Some(_) => scene.skipped += 1,
                    None => {}
                },
                Some(Role::Fields) if !scene.fields.is_empty() || scene.skipped > 0 => break,
                _ => {}
            }
            continue;
        }
        let name = tag.split(|c: char| c.is_ascii_whitespace() || c == '/').next().unwrap_or("");
        let parent = stack.last();
        let mut role = Role::Other;
        match (name, parent.map_or(Role::Other, |l| l.role)) {
            ("File", _) if scene.files.len() < MAX_FILES => {
                if let Some((id, file)) = attribute(&tag, "fileId").zip(attribute(&tag, "filename")) {
                    scene.files.insert(id.into(), file.into());
                }
            }
            ("InfoLayer", _) if scene.layers.len() < MAX_TYPES => {
                if let Some((layer, id)) = attribute(&tag, "name").zip(attribute(&tag, "fileId")) {
                    scene.layers.insert(layer.into(), id.into());
                }
            }
            ("FoliageMultiLayer", _) if scene.foliage.len() < MAX_TYPES => {
                let layer = attribute(&tag, "densityMapId").and_then(|id| scene.files.get(id)).map(|f| stem(f).to_string()).unwrap_or_default();
                let type_bits = attribute(&tag, "numTypeIndexChannels").and_then(|n| n.parse().ok()).filter(|n| *n <= 16).unwrap_or(0);
                scene.foliage.push(Foliage { layer, type_bits, types: Vec::new() });
                role = Role::Foliage;
            }
            ("FoliageType", Role::Foliage) => {
                if let Some(types) = scene.foliage.last_mut().map(|f| &mut f.types).filter(|t| t.len() < MAX_TYPES) {
                    types.push(attribute(&tag, "name").unwrap_or("").to_uppercase());
                }
            }
            ("TransformGroup", Role::Fields) => role = Role::Field,
            ("TransformGroup", Role::Field) if attribute(&tag, "name") == Some("polygonPoints") => {
                outline = Some(Vec::new());
                role = Role::Outline;
            }
            ("TransformGroup", _) if attribute(&tag, "name").is_some_and(|n| n.eq_ignore_ascii_case("fields")) => role = Role::Fields,
            _ => {}
        }
        let above = parent.map_or(Some([0.0; 2]), |l| l.at);
        let own = vector(&tag, "translation", 0.0);
        let near = |name: &str, value: f64, slack: f64| vector(&tag, name, value).is_some_and(|v| v.iter().all(|x| (x - value).abs() <= slack));
        let here = above.zip(own).map(|(a, t)| [a[0] + t[0], a[1] + t[2]]);
        if let (Some(Level { role: Role::Outline, .. }), Some(points)) = (parent, &mut outline) {
            match here.filter(|_| points.len() <= MAX_POINTS && total < MAX_ALL_POINTS) {
                Some(p) => {
                    points.push(p);
                    total += 1;
                }
                // un sommet inutilisable : tout le contour l'est
                None => points.resize(MAX_POINTS + 1, [0.0; 2]),
            }
        }
        if !tag.ends_with('/') {
            if stack.len() >= MAX_DEPTH {
                break;
            }
            stack.push(Level { role, at: here.filter(|_| near("rotation", 0.0, 0.01) && near("scale", 1.0, 1e-4)) });
        }
    }
    scene
}

#[cfg(test)]
#[path = "layers_test.rs"]
pub mod tests;
