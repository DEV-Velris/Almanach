//! Géométrie 2D pour la carte : contours de champs (polygones simples, souvent concaves) découpés en triangles
//! par « ear clipping », test point-dans-polygone, aire. Coordonnées du jeu en mètres (x est, z sud).

pub type P = [f32; 2];

/// Aire signée (formule du lacet) : positive si les points tournent dans le sens x→z « mathématique ».
pub fn signed_area(poly: &[P]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    a / 2.0
}

pub fn area(poly: &[P]) -> f32 {
    signed_area(poly).abs()
}

pub fn point_in_polygon(pt: P, poly: &[P]) -> bool {
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > pt[1]) != (b[1] > pt[1]) && pt[0] < (b[0] - a[0]) * (pt[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Points sans doublons consécutifs ni point de fermeture répété.
pub fn clean(points: &[P]) -> Vec<P> {
    let mut out: Vec<P> = Vec::with_capacity(points.len());
    for p in points {
        if out.last().map(|l| (l[0] - p[0]).abs() < 1e-4 && (l[1] - p[1]).abs() < 1e-4).unwrap_or(false) {
            continue;
        }
        out.push(*p);
    }
    while out.len() > 1 && (out[0][0] - out[out.len() - 1][0]).abs() < 1e-4 && (out[0][1] - out[out.len() - 1][1]).abs() < 1e-4 {
        out.pop();
    }
    out
}

fn cross(o: P, a: P, b: P) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn in_triangle(p: P, a: P, b: P, c: P) -> bool {
    let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// Triangles (indices dans `poly`, qui doit être nettoyé avec `clean`) d'un polygone simple. Si le contour est dégénéré
/// (auto-intersection, points alignés) on termine en éventail plutôt que d'échouer : le dessin reste correct pour les cas courants.
pub fn triangulate(poly: &[P]) -> Vec<[u32; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area(poly) < 0.0 {
        idx.reverse(); // sens anti-horaire : les sommets convexes ont un produit vectoriel positif
    }
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for k in 0..m {
            let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            if cross(a, b, c) <= 1e-6 {
                continue; // sommet réflexe ou aligné
            }
            let blocked = idx.iter().any(|&j| j != ia && j != ib && j != ic && in_triangle(poly[j], a, b, c) && poly[j] != a && poly[j] != b && poly[j] != c);
            if blocked {
                continue;
            }
            tris.push([ia as u32, ib as u32, ic as u32]);
            idx.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if idx.len() >= 3 {
        for k in 1..idx.len() - 1 {
            tris.push([idx[0] as u32, idx[k] as u32, idx[k + 1] as u32]);
        }
    }
    tris
}

/// Centre de la boîte englobante (suffisant pour poser un numéro ; le centre de gravité peut tomber hors d'un champ concave).
pub fn bbox(poly: &[P]) -> ([f32; 2], [f32; 2]) {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in poly {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// Un morceau de champ : un contour extérieur et les trous (poteaux, arbres, pylônes…) qu'il entoure.
#[derive(Clone, Debug)]
pub struct Piece {
    pub outer: Vec<P>,
    pub holes: Vec<Vec<P>>,
}

fn key(p: P) -> (i64, i64) {
    ((p[0] * 20.0).round() as i64, (p[1] * 20.0).round() as i64)
}

/// Sépare un contour du jeu en anneaux simples. Le jeu relie chaque trou au bord par un « pont » (le contour va jusqu'au trou, en fait
/// le tour, puis revient par le même chemin) : un sommet qui revient ferme une boucle, que l'on extrait comme anneau à part.
/// Les ponts, parcourus dans les deux sens, deviennent des anneaux de moins de 3 points ou d'aire nulle et sont écartés.
pub fn split_rings(points: &[P]) -> Vec<Vec<P>> {
    let mut path: Vec<P> = Vec::with_capacity(points.len());
    let mut at: std::collections::HashMap<(i64, i64), usize> = std::collections::HashMap::new();
    let mut rings: Vec<Vec<P>> = Vec::new();
    for &p in points {
        let k = key(p);
        match at.get(&k).copied() {
            Some(i) => {
                // retour sur un sommet déjà vu : tout ce qui est après lui est une boucle fermée
                let ring: Vec<P> = path[i..].to_vec();
                for q in &path[i + 1..] {
                    at.remove(&key(*q));
                }
                path.truncate(i + 1);
                rings.push(ring);
            }
            None => {
                at.insert(k, path.len());
                path.push(p);
            }
        }
    }
    rings.push(path);
    rings.into_iter().map(|r| clean(&r)).filter(|r| r.len() >= 3 && area(r) > 0.5).collect()
}

/// Regroupe les anneaux : les plus grands sont des contours extérieurs, un anneau situé dans un autre est un trou de celui-ci.
pub fn pieces(points: &[P]) -> Vec<Piece> {
    group_rings(split_rings(points))
}

fn group_rings(mut rings: Vec<Vec<P>>) -> Vec<Piece> {
    rings.sort_by(|a, b| area(b).partial_cmp(&area(a)).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<Piece> = Vec::new();
    'ring: for r in rings {
        // un anneau est un trou s'il est entièrement dans un contour extérieur déjà vu (son premier point suffit pour des contours simples)
        for piece in out.iter_mut() {
            if point_in_polygon(r[0], &piece.outer) && !piece.holes.iter().any(|h| point_in_polygon(r[0], h)) {
                piece.holes.push(r);
                continue 'ring;
            }
        }
        out.push(Piece { outer: r, holes: Vec::new() });
    }
    out
}

/// Chaikin : chaque coin est remplacé par deux points au quart et aux trois quarts des côtés voisins (arrondit sans trop rétrécir).
pub fn chaikin(ring: &[P], rounds: usize) -> Vec<P> {
    let mut cur = ring.to_vec();
    for _ in 0..rounds {
        if cur.len() < 3 {
            break;
        }
        let n = cur.len();
        let mut next = Vec::with_capacity(n * 2);
        for i in 0..n {
            let (a, b) = (cur[i], cur[(i + 1) % n]);
            next.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
            next.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
        }
        cur = next;
    }
    cur
}

/// Contour lisse d'une plantation lue sur une grille de `step` mètres : `cells` = centres des cellules occupées.
/// Les cellules forment un champ 0/1, flouté d'une passe (1-2-1 dans chaque sens) pour effacer les marches d'escalier et les grains isolés ;
/// on trace l'isoligne à 0,4 (marching squares, interpolation linéaire entre les centres) puis on arrondit les angles (Chaikin).
/// Seuil à 0,4 et non 0,5 : une bande large d'une seule cellule (0,5 après flou) doit rester. Renvoie des morceaux avec trous ;
/// vide si rien ne dépasse le seuil (une cellule seule) : l'appelant retombe alors sur les carrés.
pub fn smooth_cells(cells: &[P], step: f32) -> Vec<Piece> {
    if cells.is_empty() || step <= 0.0 {
        return Vec::new();
    }
    let (lo, hi) = bbox(cells);
    let pad = 2usize;
    let w = ((hi[0] - lo[0]) / step).round() as usize + 1 + 2 * pad;
    let h = ((hi[1] - lo[1]) / step).round() as usize + 1 + 2 * pad;
    if w * h > 4_000_000 {
        return Vec::new();
    }
    let mut v = vec![0f32; w * h];
    for c in cells {
        let ix = ((c[0] - lo[0]) / step).round() as usize + pad;
        let iy = ((c[1] - lo[1]) / step).round() as usize + pad;
        v[iy * w + ix] = 1.0;
    }
    // un flou 1-2-1 horizontal puis vertical
    let mut t = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let l = if x > 0 { v[y * w + x - 1] } else { 0.0 };
            let r = if x + 1 < w { v[y * w + x + 1] } else { 0.0 };
            t[y * w + x] = 0.25 * l + 0.5 * v[y * w + x] + 0.25 * r;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let u = if y > 0 { t[(y - 1) * w + x] } else { 0.0 };
            let d = if y + 1 < h { t[(y + 1) * w + x] } else { 0.0 };
            v[y * w + x] = 0.25 * u + 0.5 * t[y * w + x] + 0.25 * d;
        }
    }
    const LEVEL: f32 = 0.4;
    // point d'une arête : (ix, iy, 0) = arête horizontale (ix,iy)-(ix+1,iy), (ix, iy, 1) = verticale (ix,iy)-(ix,iy+1)
    let at = |x: usize, y: usize| v[y * w + x];
    let world = |ix: f32, iy: f32| -> P { [lo[0] + (ix - pad as f32) * step, lo[1] + (iy - pad as f32) * step] };
    let edge_pt = |e: (usize, usize, u8)| -> P {
        let (x, y, k) = e;
        let (a, b) = if k == 0 { (at(x, y), at(x + 1, y)) } else { (at(x, y), at(x, y + 1)) };
        let t = if (b - a).abs() < 1e-6 { 0.5 } else { ((LEVEL - a) / (b - a)).clamp(0.0, 1.0) };
        if k == 0 {
            world(x as f32 + t, y as f32)
        } else {
            world(x as f32, y as f32 + t)
        }
    };
    type E = (usize, usize, u8);
    let mut segs: Vec<(E, E)> = Vec::new();
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let (a, b, c, d) = (at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1));
            let case = (a >= LEVEL) as u8 | (((b >= LEVEL) as u8) << 1) | (((c >= LEVEL) as u8) << 2) | (((d >= LEVEL) as u8) << 3);
            let top: E = (x, y, 0);
            let bottom: E = (x, y + 1, 0);
            let left: E = (x, y, 1);
            let right: E = (x + 1, y, 1);
            let center = (a + b + c + d) / 4.0 >= LEVEL;
            match case {
                1 | 14 => segs.push((left, top)),
                2 | 13 => segs.push((top, right)),
                3 | 12 => segs.push((left, right)),
                4 | 11 => segs.push((right, bottom)),
                6 | 9 => segs.push((top, bottom)),
                7 | 8 => segs.push((left, bottom)),
                5 => {
                    if center {
                        segs.push((top, right));
                        segs.push((bottom, left));
                    } else {
                        segs.push((left, top));
                        segs.push((right, bottom));
                    }
                }
                10 => {
                    if center {
                        segs.push((left, top));
                        segs.push((right, bottom));
                    } else {
                        segs.push((top, right));
                        segs.push((bottom, left));
                    }
                }
                _ => {}
            }
        }
    }
    // chaînage : chaque arête traversée est l'extrémité de deux segments exactement
    let mut adj: std::collections::HashMap<E, Vec<usize>> = std::collections::HashMap::new();
    for (i, (p, q)) in segs.iter().enumerate() {
        adj.entry(*p).or_default().push(i);
        adj.entry(*q).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut rings: Vec<Vec<P>> = Vec::new();
    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let first = segs[start].0;
        let mut cur = segs[start].1;
        let mut ring = vec![edge_pt(first)];
        let mut guard = 0;
        while cur != first && guard < 200_000 {
            guard += 1;
            ring.push(edge_pt(cur));
            let next = adj.get(&cur).and_then(|l| l.iter().copied().find(|i| !used[*i]));
            let Some(i) = next else { break };
            used[i] = true;
            cur = if segs[i].0 == cur { segs[i].1 } else { segs[i].0 };
        }
        if cur == first && ring.len() >= 3 {
            rings.push(ring);
        }
    }
    let rings: Vec<Vec<P>> = rings.into_iter().map(|r| chaikin(&r, 2)).filter(|r| r.len() >= 3 && area(r) > 1.0).collect();
    group_rings(rings)
}

/// Sommets de tous les morceaux (extérieur puis trous, morceau après morceau) et triangles (indices dans ces sommets) qui remplissent
/// la surface sans les trous.
pub fn triangulate_pieces(pieces: &[Piece]) -> (Vec<P>, Vec<[u32; 3]>) {
    let mut verts: Vec<P> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for piece in pieces {
        let base = verts.len();
        let mut flat: Vec<f64> = Vec::new();
        let mut holes_at: Vec<usize> = Vec::new();
        for p in &piece.outer {
            flat.extend([p[0] as f64, p[1] as f64]);
        }
        let mut count = piece.outer.len();
        for h in &piece.holes {
            holes_at.push(count);
            for p in h {
                flat.extend([p[0] as f64, p[1] as f64]);
            }
            count += h.len();
        }
        let idx = earcutr::earcut(&flat, &holes_at, 2).unwrap_or_default();
        for p in piece.outer.iter().chain(piece.holes.iter().flatten()) {
            verts.push(*p);
        }
        for t in idx.chunks_exact(3) {
            tris.push([(base + t[0]) as u32, (base + t[1]) as u32, (base + t[2]) as u32]);
        }
    }
    (verts, tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_area(poly: &[P], tris: &[[u32; 3]]) -> f32 {
        tris.iter().map(|t| area(&[poly[t[0] as usize], poly[t[1] as usize], poly[t[2] as usize]])).sum()
    }

    fn blob(w: i32, h: i32, f: impl Fn(i32, i32) -> bool) -> Vec<P> {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                if f(x, y) {
                    v.push([x as f32 * 16.0 + 8.0, y as f32 * 16.0 + 8.0]);
                }
            }
        }
        v
    }

    #[test]
    fn smooth_disc_keeps_area_and_has_no_stairs() {
        // disque de 20 cellules de diamètre (320 m) : aire vraie π·160² ≈ 80 425 m²
        let cells = blob(24, 24, |x, y| ((x - 11) * (x - 11) + (y - 11) * (y - 11)) as f32 <= 100.0);
        let pieces = smooth_cells(&cells, 16.0);
        assert_eq!(pieces.len(), 1);
        assert!(pieces[0].holes.is_empty());
        let a = area(&pieces[0].outer);
        let raster = cells.len() as f32 * 256.0;
        assert!((a - raster).abs() < raster * 0.06, "aire lissée {a} vs cellules {raster}");
        // lisse : les sommets du contour sont tous près d'un cercle (écart < 5 m), alors que les marches d'escalier de 16 m en feraient 8
        let c = pieces[0].outer.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0] / pieces[0].outer.len() as f32, s[1] + p[1] / pieces[0].outer.len() as f32]);
        let rs: Vec<f32> = pieces[0].outer.iter().map(|p| ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt()).collect();
        let (mn, mx) = (rs.iter().cloned().fold(f32::MAX, f32::min), rs.iter().cloned().fold(f32::MIN, f32::max));
        assert!(mx - mn < 11.0, "écart de rayon {mn}..{mx}");
    }

    #[test]
    fn smooth_keeps_thin_strips_fills_single_gaps_and_drops_lone_cells() {
        // bande large d'une cellule : elle doit rester
        let strip = blob(12, 5, |_, y| y == 2);
        assert_eq!(smooth_cells(&strip, 16.0).len(), 1);
        // une cellule manquante au milieu d'un bloc : pas de trou
        let block = blob(10, 10, |x, y| !(x == 5 && y == 5));
        let p = smooth_cells(&block, 16.0);
        assert_eq!(p.len(), 1);
        assert!(p[0].holes.is_empty(), "le trou d'une cellule est comblé par le flou");
        // une cellule seule disparaît (l'appelant retombe sur un carré)
        assert!(smooth_cells(&[[8.0, 8.0]], 16.0).is_empty());
        // un grand trou (3×3 cellules) reste un trou
        let ring = blob(14, 14, |x, y| !((5..8).contains(&x) && (5..8).contains(&y)));
        let p = smooth_cells(&ring, 16.0);
        assert_eq!((p.len(), p[0].holes.len()), (1, 1));
        // deux blocs séparés restent deux morceaux
        let two = blob(20, 6, |x, _| x < 6 || x >= 13);
        assert_eq!(smooth_cells(&two, 16.0).len(), 2);
    }

    #[test]
    fn square_gives_two_triangles() {
        let sq = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let t = triangulate(&sq);
        assert_eq!(t.len(), 2);
        assert!((tri_area(&sq, &t) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn concave_l_shape_keeps_its_area_in_both_orientations() {
        // L : barre 20×10 + montant 10×20 = 400 m²
        let l = [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0], [10.0, 30.0], [0.0, 30.0]];
        let t = triangulate(&l);
        assert_eq!(t.len(), 4);
        assert!((area(&l) - 400.0).abs() < 1e-3);
        assert!((tri_area(&l, &t) - area(&l)).abs() < 1e-3, "somme des triangles = aire du polygone");
        let mut r = l.to_vec();
        r.reverse();
        let t2 = triangulate(&r);
        assert!((tri_area(&r, &t2) - area(&r)).abs() < 1e-3);
    }

    #[test]
    fn comb_shape_never_covers_the_notches() {
        // peigne à 3 dents : le creux entre les dents ne doit pas être rempli
        let c = [[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [25.0, 20.0], [25.0, 5.0], [20.0, 5.0], [20.0, 20.0], [10.0, 20.0], [10.0, 5.0], [5.0, 5.0], [5.0, 20.0], [0.0, 20.0]];
        let t = triangulate(&c);
        assert!((tri_area(&c, &t) - area(&c)).abs() < 1e-2);
        for tr in &t {
            let g = [(c[tr[0] as usize][0] + c[tr[1] as usize][0] + c[tr[2] as usize][0]) / 3.0, (c[tr[0] as usize][1] + c[tr[1] as usize][1] + c[tr[2] as usize][1]) / 3.0];
            assert!(point_in_polygon(g, &c), "triangle hors du contour : {g:?}");
        }
    }

    #[test]
    fn point_in_polygon_and_clean() {
        let l = [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0], [10.0, 30.0], [0.0, 30.0]];
        assert!(point_in_polygon([5.0, 25.0], &l) && point_in_polygon([15.0, 5.0], &l));
        assert!(!point_in_polygon([15.0, 20.0], &l), "le creux du L est dehors");
        let dup = [[0.0, 0.0], [0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]];
        assert_eq!(clean(&dup).len(), 3);
        assert!(triangulate(&[[0.0, 0.0], [1.0, 1.0]]).is_empty());
    }

    #[test]
    fn keyhole_contour_gives_outer_ring_and_hole_without_bridge() {
        // carré 100×100 avec un poteau (carré 4×4) relié au coin par un pont, comme dans les données du jeu
        let v = [
            [0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0], [0.0, 0.0], // contour extérieur, refermé sur son départ
            [50.0, 50.0], [54.0, 50.0], [54.0, 54.0], [50.0, 54.0], [50.0, 50.0], // pont jusqu'au trou, tour du trou, retour au même sommet
        ];
        let ps = pieces(&v);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].holes.len(), 1);
        assert!((area(&ps[0].outer) - 10000.0).abs() < 1e-3 && (area(&ps[0].holes[0]) - 16.0).abs() < 1e-3);
        let (verts, tris) = triangulate_pieces(&ps);
        let a: f32 = tris.iter().map(|t| area(&[verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]])).sum();
        assert!((a - (10000.0 - 16.0)).abs() < 1.0, "aire remplie {a}");
        // aucun triangle ne recouvre le trou
        for t in &tris {
            let g = [(verts[t[0] as usize][0] + verts[t[1] as usize][0] + verts[t[2] as usize][0]) / 3.0, (verts[t[0] as usize][1] + verts[t[1] as usize][1] + verts[t[2] as usize][1]) / 3.0];
            assert!(!(g[0] > 50.0 && g[0] < 54.0 && g[1] > 50.0 && g[1] < 54.0), "triangle dans le trou : {g:?}");
        }
    }

    #[test]
    fn two_holes_chained_by_bridges() {
        // comme le champ 14 du Mechet : pont du bord vers le trou 1, pont du trou 1 vers le trou 2, retour par les mêmes sommets
        let v = [
            [0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0], [0.0, 10.0], // bord, dernier sommet = départ du pont
            [30.0, 30.0], [33.0, 30.0], [33.0, 33.0], [30.0, 33.0], [30.0, 30.0], // trou 1
            [60.0, 60.0], [63.0, 60.0], [63.0, 63.0], [60.0, 63.0], [60.0, 60.0], // trou 2
            [30.0, 30.0], [0.0, 10.0], // retour par les mêmes sommets
        ];
        let ps = pieces(&v);
        assert_eq!(ps.len(), 1, "un seul champ");
        assert_eq!(ps[0].holes.len(), 2, "deux trous");
        let (verts, tris) = triangulate_pieces(&ps);
        let a: f32 = tris.iter().map(|t| area(&[verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]])).sum();
        assert!((a - (area(&ps[0].outer) - 18.0)).abs() < 1.0, "aire remplie {a}");
    }
}
