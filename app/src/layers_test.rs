//! Couches et cartes inventées, encodées ici, puis les mêmes abîmées ou piégées : jamais de panique, de mémoire ni de temps sans borne.
use super::*;
use std::time::{Duration, Instant};

/// Une couche `.grle` de `256 × w` sur `256 × h` points.
pub fn grle(w: usize, h: usize, value: impl Fn(usize, usize) -> u8) -> Vec<u8> {
    let mut out = b"GRLE".to_vec();
    out.extend([1, 0, w as u8, (w >> 8) as u8, 0, 0, h as u8, (h >> 8) as u8]);
    out.resize(21, 0);
    let pixels: Vec<u8> = (0..h * 256).flat_map(|y| (0..w * 256).map(move |x| (x, y))).map(|(x, y)| value(x, y)).collect();
    let mut i = 0;
    while i < pixels.len() {
        let n = pixels[i..].iter().take_while(|v| **v == pixels[i]).count();
        out.push(pixels[i]);
        if n > 1 {
            out.push(pixels[i]);
            out.extend(std::iter::repeat_n(255, (n - 2) / 255));
            out.push(((n - 2) % 255) as u8);
        }
        i += n;
    }
    out
}

/// Une couche `.gdm` de `32 << size` points de côté, en carrés de 8 points, en une tranche ou deux (`split` : bits de la première). Les
/// carrés d'une seule valeur, de peu de valeurs et les autres sont rangés comme le jeu les range.
pub fn gdm(size: u8, channels: u8, split: Option<u8>, value: impl Fn(usize, usize) -> u32) -> Vec<u8> {
    let side = 32usize << size;
    let mut out = b"\"MDF".to_vec();
    out.extend([0, 0, 0, 0, size, 3, 0, channels, 1 + split.is_some() as u8, 0, 0, 0]);
    out.extend(split);
    let ranges: Vec<(u32, u32)> = match split {
        Some(s) => vec![(0, s as u32), (s as u32, channels as u32)],
        None => vec![(0, channels as u32)],
    };
    for square in 0..(side / 8).pow(2) {
        let (x0, y0) = (square % (side / 8) * 8, square / (side / 8) * 8);
        for (from, to) in &ranges {
            let values: Vec<u32> = (0..64).map(|i| (value(x0 + i % 8, y0 + i / 8) >> from) & ((1 << (to - from)) - 1)).collect();
            let mut colours = values.clone();
            colours.sort();
            colours.dedup();
            let (bits, codes): (u32, Vec<u32>) = match colours.len() {
                1 => (0, Vec::new()),
                2..=16 => (4, values.iter().map(|v| colours.iter().position(|c| c == v).unwrap() as u32).collect()),
                _ => (to - from, std::mem::take(&mut colours).into_iter().take(0).chain(values).collect()),
            };
            out.extend([bits as u8, colours.len() as u8]);
            out.extend(colours.iter().flat_map(|c| (*c as u16).to_le_bytes()));
            let mut packed = vec![0u8; bits as usize * 8];
            for (i, code) in codes.iter().enumerate() {
                for b in (0..bits).filter(|b| code >> b & 1 == 1) {
                    let at = i * bits as usize + b as usize;
                    packed[at / 8] |= 1 << (at % 8);
                }
            }
            out.extend(packed);
        }
    }
    out
}

/// Une carte : contours (en mètres) dans des groupes décalés, types de la couche des cultures. `extra` va dans le groupe des champs.
pub fn i3d(outlines: &[Vec<[f64; 2]>], types: &[&str], type_bits: u32, extra: &str) -> String {
    let point = |p: &[f64; 2]| format!("<TransformGroup name=\"point\" translation=\"{} 7 {}\" nodeId=\"4\"/>", p[0] - 111.5, p[1] + 48.25);
    let field = |(i, o): (usize, &Vec<[f64; 2]>)| format!("<TransformGroup name=\"field{i}\" translation=\"1.5 0 -8.25\"><TransformGroup name=\"polygonPoints\">{}</TransformGroup><TransformGroup name=\"nameIndicator\"><Note text=\"a > b\"/></TransformGroup></TransformGroup>", o.iter().map(point).collect::<String>());
    format!(
        "<?xml version=\"1.0\"?><i3D name=\"carte\"><!-- <TransformGroup name=\"fields\"> --><Files><File fileId=\"7\" filename=\"data/infoLayer_farmlands.png\"/><File fileId=\"8\" filename=\"data/densityMap_fruits.gdm\"/></Files>\
         <Scene><TerrainTransformGroup name=\"terrain\"><Layers><InfoLayer name=\"farmlands\" fileId=\"7\" numChannels=\"8\"/><FoliageSystem><FoliageMultiLayer densityMapId=\"8\" numChannels=\"7\" numTypeIndexChannels=\"{type_bits}\">{}</FoliageMultiLayer></FoliageSystem></Layers></TerrainTransformGroup>\
         <TransformGroup name=\"gameplay\" translation=\"100 0 -50\"><TransformGroup name=\"fields\" translation=\"10 0 10\" rotation=\"0 -1e-06 0\">{extra}{}</TransformGroup></TransformGroup><TransformGroup name=\"après\"/></Scene></i3D>",
        types.iter().map(|t| format!("<FoliageType name=\"{t}\" foliageXmlId=\"1\"/>")).collect::<String>(),
        outlines.iter().enumerate().map(field).collect::<String>()
    )
}

fn square(x: f64, z: f64, side: f64) -> Vec<[f64; 2]> {
    vec![[x, z], [x + side, z], [x + side, z + side], [x, z + side]]
}

/// Suite de nombres toujours la même.
fn noise(seed: u32) -> impl FnMut() -> u32 {
    let mut n = seed;
    move || {
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        n
    }
}

#[test]
fn grle_gives_back_every_point() {
    let value = |x: usize, y: usize| if y < 2 { (x * 7 + y) as u8 } else { (y / 40 + x / 100) as u8 };
    let bytes = grle(2, 1, value);
    let layer = Grle::open(&bytes).unwrap();
    assert_eq!((layer.width, layer.height), (512, 256));
    let mut covered = 0;
    layer.runs(|v, start, len| {
        assert_eq!((start, v), (covered, value(start % 512, start / 512)));
        covered += len;
    }).unwrap();
    assert_eq!(covered, 512 * 256);
    // dans le désordre, avec des doublons et des points hors du terrain
    let mut next = noise(3);
    let points: Vec<[f64; 2]> = (0..500).map(|_| [(next() % 2200) as f64 / 10.0 - 110.0, (next() % 2200) as f64 / 10.0 - 110.0]).chain([[-1e9, 0.0], [1e9, 1e9], [0.0, 0.0], [0.0, 0.0]]).collect();
    let found = layer.sample(&points, 200.0).unwrap();
    for (p, v) in points.iter().zip(found) {
        assert_eq!(v, value(cell(p[0], 200.0, 512), cell(p[1], 200.0, 256)), "{p:?}");
    }
}

#[test]
fn gdm_gives_back_every_point() {
    // un coin uni, un coin de deux valeurs, un coin où tout change
    let value = |x: usize, y: usize| if x < 64 { 5 } else if y < 64 { (x % 2) as u32 * 0x1234 } else { (x * 131 + y * 17) as u32 & 0x3FFF };
    for split in [None, Some(7)] {
        let bytes = gdm(2, 14, split, value);
        let layer = Gdm::open(&bytes).unwrap();
        assert_eq!(layer.side, 128);
        for y in 0..128 {
            for x in 0..128 {
                assert_eq!(layer.at(x, y), Some(value(x, y)), "{x} {y} {split:?}");
            }
        }
        assert_eq!(layer.sample(&[[-64.0, -64.0], [63.9, 63.9]], 128.0).unwrap(), vec![5, value(127, 127)]);
    }
    // l'état le plus fréquent autour du point, à partir d'une valeur
    let bytes = gdm(0, 4, None, |x, _| match x { 0..=9 => 1, 10..=11 => 8, _ => 0 });
    let layer = Gdm::open(&bytes).unwrap();
    assert_eq!((layer.sample_near(&[[-7.0, 0.0], [10.0, 0.0]], 32.0, 3, 3), layer.sample_near(&[[-7.0, 0.0]], 32.0, 3, 1)), (Some(vec![8, 0]), Some(vec![1])));
}

/// Des en-têtes qui annoncent une carte énorme dans un fichier minuscule, des longueurs sans fin, des tables qui débordent.
#[test]
fn lying_layers_are_refused_at_once() {
    let start = Instant::now();
    let head = |w: u16, h: u16| {
        let mut d = b"GRLE\0\0".to_vec();
        d.extend(w.to_le_bytes());
        d.extend([0, 0]);
        d.extend(h.to_le_bytes());
        d.resize(21, 0);
        d
    };
    assert!(Grle::open(&head(0, 1)).is_none() && Grle::open(&head(65_535, 65_535)).is_none() && Grle::open(b"GRLE").is_none() && Grle::open(b"").is_none());
    // 16 384 points de côté dans 1 Mo : accepté, sans rien réserver
    let mut long = head(64, 64);
    long.extend([3, 3]);
    long.extend(vec![255; 1_060_000]);
    let never = |_: u8, _: usize, _: usize| panic!("plus longue que la carte, ou pas finie");
    assert!(Grle::open(&long).unwrap().runs(never).is_none());
    long.push(0);
    assert!(Grle::open(&long).unwrap().runs(never).is_none());
    // plus court ou plus long que la carte, d'un seul point
    let whole = grle(1, 1, |_, _| 9);
    let mut more = whole.clone();
    more.push(1);
    let mut less = whole.clone();
    *less.last_mut().unwrap() -= 1;
    for wrong in [more, less, whole[..whole.len() - 1].to_vec()] {
        assert!(Grle::open(&wrong).and_then(|g| g.sample(&[[0.0; 2]], 256.0)).is_none());
    }

    let gdm_head = |size: u8, chunk: u8, channels: u8, parts: u8| [b"\"MDF\0\0\0\0".to_vec(), vec![size, chunk, 0, channels, parts, 0, 0, 0]].concat();
    for (size, chunk, channels, parts) in [(9, 3, 16, 1), (255, 3, 16, 1), (0, 0, 16, 1), (0, 9, 16, 1), (0, 8, 16, 1), (0, 3, 0, 1), (0, 3, 40, 1), (0, 3, 16, 0), (0, 3, 16, 255)] {
        let mut d = gdm_head(size, chunk, channels, parts);
        d.resize(4096, 0);
        assert!(Gdm::open(&d).is_none(), "{size} {chunk} {channels} {parts}");
    }
    // tranches qui se chevauchent
    let mut crossed = gdm(0, 14, Some(7), |_, _| 1);
    for wrong in [0, 14, 200] {
        crossed[16] = wrong;
        assert!(Gdm::open(&crossed).is_none(), "{wrong}");
    }
    // un code qui désigne une couleur absente
    let mut dangling = gdm(0, 4, None, |x, _| x as u32 % 2);
    let codes = 16 + 2 + 2 * 2;
    dangling[codes] = 0xFF;
    assert_eq!(Gdm::open(&dangling).unwrap().at(0, 0), None);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}

/// La plus grosse couche acceptée, faite pour coûter le plus cher : le temps suit la taille du fichier, pas ce qu'il prétend contenir.
#[test]
fn the_largest_layer_is_read_in_bounded_time() {
    let max = crate::soil::MAX_LAYER as usize;
    let mut long = b"GRLE".to_vec();
    long.extend([1, 0, 64, 0, 0, 0, 64, 0]);
    long.resize(21, 0);
    long.extend((0..max - 21).map(|i| (i % 2) as u8));
    let points: Vec<[f64; 2]> = (0..200_000).map(|i| [(i % 4096) as f64 - 2048.0, (i / 49) as f64 - 2048.0]).collect();
    let start = Instant::now();
    assert!(Grle::open(&long).unwrap().sample(&points, 4096.0).is_none(), "ne couvre pas la carte annoncée");
    println!("GRLE de {} Mo : {:?}", max >> 20, start.elapsed());
    drop(long);
    // 16 384 points de côté, un carré de 8 par 16 octets
    let mut wide = b"\"MDF\0\0\0\0".to_vec();
    wide.extend([9, 3, 0, 16, 1, 0, 0, 0]);
    wide.extend((0..(16_384usize / 8).pow(2)).flat_map(|i| [0, 1, i as u8, (i >> 8) as u8]));
    let start = Instant::now();
    let layer = Gdm::open(&wide).unwrap();
    assert!(layer.sample_near(&points[..40_000], 4096.0, 6, 3).is_some());
    println!("GDM de 16 384 points de côté : {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// Coupées partout, puis des milliers de copies abîmées au hasard : une réponse ou un refus, jamais de panique.
#[test]
fn damaged_layers_never_panic() {
    let start = Instant::now();
    let points: Vec<[f64; 2]> = (0..64).map(|i| [i as f64 * 4.0 - 128.0, 100.0 - i as f64 * 3.0]).collect();
    let good = [grle(1, 1, |x, y| (x / 9 * y / 30) as u8), gdm(1, 14, Some(7), |x, y| (x * y) as u32 & 0x3FFF), gdm(1, 4, None, |x, y| (x / 5 + y / 7) as u32 & 15)];
    let read = |d: &[u8]| (Grle::open(d).and_then(|g| g.sample(&points, 256.0)).is_some(), Gdm::open(d).is_some_and(|g| g.sample_near(&points, 256.0, 2, 1).is_some()));
    let mut next = noise(77);
    for d in &good {
        assert!(read(d).0 || read(d).1);
        for cut in (0..d.len()).step_by(1 + d.len() / 400) {
            assert_eq!(read(&d[..cut]), (false, false), "coupé à {cut}");
        }
        for _ in 0..1500 {
            let mut bad = d.clone();
            for _ in 0..1 + next() % 4 {
                // l'en-tête une fois sur deux
                let at = if next() % 2 == 0 { next() as usize % 24 } else { next() as usize % bad.len() };
                bad[at] = next() as u8;
            }
            read(&bad);
        }
    }
    println!("copies abîmées lues en {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn a_map_gives_its_outlines_and_its_crops() {
    let outlines = [square(-50.0, 20.0, 30.0), square(0.0, 0.0, 10.5)];
    let turned = "<TransformGroup name=\"tourné\" rotation=\"0 30 0\"><TransformGroup name=\"polygonPoints\"><TransformGroup translation=\"0 0 0\"/><TransformGroup translation=\"5 0 0\"/><TransformGroup translation=\"5 0 5\"/></TransformGroup></TransformGroup>";
    let text = i3d(&outlines, &["decoFoliage", "wheat", "sugarBeet"], 7, turned);
    let scene = scan_i3d(text.as_bytes());
    assert_eq!((scene.fields.len(), scene.skipped), (2, 1), "un contour tourné est écarté, pas deviné");
    for (found, expected) in scene.fields.iter().zip(&outlines) {
        assert!(found.iter().zip(expected).all(|(a, b)| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9), "{found:?}");
    }
    assert_eq!(scene.layer("farmlands"), Some("data/infoLayer_farmlands.png"));
    assert_eq!(scene.foliage("densityMap_fruits"), Some(&Foliage { layer: "densityMap_fruits".into(), type_bits: 7, types: vec!["DECOFOLIAGE".into(), "WHEAT".into(), "SUGARBEET".into()] }));
    assert_eq!((attribute("a b='x=\"y' c=\"z\"", "c"), attribute("a b=\"1\"", "x"), attribute("a", "b"), attribute("a b=1", "b")), (Some("z"), None, None, None));
}

#[test]
fn hostile_maps_stay_bounded() {
    let start = Instant::now();
    let group = |inside: &str| format!("<i3D><Scene><TransformGroup name=\"fields\">{inside}</TransformGroup></Scene></i3D>");
    let outline = |points: usize| format!("<TransformGroup name=\"f\"><TransformGroup name=\"polygonPoints\">{}</TransformGroup></TransformGroup>", "<TransformGroup translation=\"1 2 3\"/>".repeat(points));
    let look = |text: &str| {
        let s = scan_i3d(text.as_bytes());
        (s.fields.len(), s.skipped)
    };
    assert_eq!(look(&group(&(outline(MAX_POINTS) + &outline(MAX_POINTS + 1) + &outline(2)))), (1, 2), "trop de sommets, trop peu");
    assert_eq!(look(&group(&outline(3).repeat(MAX_FIELDS + 10))), (MAX_FIELDS, 10));
    let many = look(&group(&outline(MAX_POINTS).repeat(80)));
    assert!(many.0 * MAX_POINTS <= MAX_ALL_POINTS && many.0 + many.1 == 80, "{many:?}");
    // imbrication sans fin, balise démesurée, sommets illisibles, fichier coupé n'importe où
    assert_eq!(look(&"<TransformGroup>".repeat(200_000)), (0, 0));
    assert_eq!(look(&format!("<a b=\"{}\"/>{}", "x".repeat(3_000_000), group(&outline(4)))), (1, 0));
    assert_eq!(look(&group(&outline(3).replace("1 2 3", "1 nan 3"))), (0, 1));
    assert_eq!(look(&group(&outline(3).replace("1 2 3", "1 2"))), (0, 1));
    let whole = i3d(&[square(0.0, 0.0, 9.0)], &["wheat"], 7, "");
    for cut in 0..whole.len() {
        if whole.is_char_boundary(cut) {
            scan_i3d(whole[..cut].as_bytes());
        }
    }
    let mut next = noise(9);
    for _ in 0..3000 {
        let mut bad = whole.clone().into_bytes();
        for _ in 0..3 {
            let at = next() as usize % bad.len();
            bad[at] = b"<>\"'/= 0"[next() as usize % 8];
        }
        scan_i3d(&bad[..]);
    }
    println!("cartes piégées lues en {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(20));
}
