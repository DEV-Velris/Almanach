//! Rendu logiciel d'un écran egui vers un PNG, pour les tests seulement : permet de VOIR l'interface sur le VPS (pas de GPU ni de fenêtre).
//! Le pipeline est celui d'egui : `Context::run_ui` -> formes -> `tessellate` -> triangles, que l'on rastérise ici (couleurs prémultipliées,
//! mélange en espace gamma comme egui_glow, texture de police et images via les deltas de textures, mipmaps pour les grandes images).
//! Sert à contrôler visuellement les écrans ; aucun code de production n'en dépend.
use eframe::egui::{self, epaint::Primitive, TextureId};
use std::collections::HashMap;

struct Tex {
    nearest: bool,
    /// niveaux de mipmap : (largeur, hauteur, pixels RGBA prémultipliés)
    mips: Vec<(usize, usize, Vec<[u8; 4]>)>,
}

pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

impl Frame {
    pub fn save(&self, path: &std::path::Path) {
        let file = std::fs::File::create(path).expect("png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        let mut data = Vec::with_capacity(self.w * self.h * 3);
        for p in &self.px {
            data.extend_from_slice(&p[..3]);
        }
        w.write_image_data(&data).expect("png data");
    }

    /// Recadrage (x, y, largeur, hauteur) pour zoomer sur une zone.
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Frame {
        let (w, h) = (w.min(self.w - x), h.min(self.h - y));
        let mut px = Vec::with_capacity(w * h);
        for j in 0..h {
            px.extend_from_slice(&self.px[(y + j) * self.w + x..(y + j) * self.w + x + w]);
        }
        Frame { w, h, px }
    }
}

fn build_mips(w: usize, h: usize, base: Vec<[u8; 4]>) -> Vec<(usize, usize, Vec<[u8; 4]>)> {
    let mut mips = vec![(w, h, base)];
    while mips.last().map(|m| m.0 > 8 && m.1 > 8).unwrap_or(false) {
        let (pw, ph, prev) = mips.last().unwrap();
        let (nw, nh) = (pw / 2, ph / 2);
        let mut out = vec![[0u8; 4]; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let p = prev[(2 * y + dy) * pw + 2 * x + dx];
                    for c in 0..4 {
                        acc[c] += p[c] as u32;
                    }
                }
                out[y * nw + x] = [(acc[0] / 4) as u8, (acc[1] / 4) as u8, (acc[2] / 4) as u8, (acc[3] / 4) as u8];
            }
        }
        mips.push((nw, nh, out));
    }
    mips
}

fn sample(t: &Tex, level: usize, u: f32, v: f32) -> [f32; 4] {
    let (w, h, px) = &t.mips[level.min(t.mips.len() - 1)];
    let (fx, fy) = (u * *w as f32 - 0.5, v * *h as f32 - 0.5);
    let at = |x: i64, y: i64| -> [f32; 4] {
        let p = px[(y.clamp(0, *h as i64 - 1) as usize) * w + x.clamp(0, *w as i64 - 1) as usize];
        [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
    };
    if t.nearest {
        return at((fx + 0.5).floor() as i64, (fy + 0.5).floor() as i64);
    }
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (a, b, c, d) = (at(x0 as i64, y0 as i64), at(x0 as i64 + 1, y0 as i64), at(x0 as i64, y0 as i64 + 1), at(x0 as i64 + 1, y0 as i64 + 1));
    let mut out = [0.0; 4];
    for k in 0..4 {
        out[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
    }
    out
}

/// Rend `ui_fn` dans une fenêtre de `size` points (échelle 1). `passes` images sont calculées : les premières servent à la mise en page
/// d'egui et au chargement des polices ; la dernière est dessinée. `setup` configure le contexte (thème, polices).
pub fn render(size: (f32, f32), passes: usize, setup: impl Fn(&egui::Context), mut ui_fn: impl FnMut(&mut egui::Ui)) -> Frame {
    let ctx = egui::Context::default();
    setup(&ctx);
    let mut textures: HashMap<TextureId, Tex> = HashMap::new();
    let mut last: Option<(Vec<egui::ClippedPrimitive>, f32)> = None;
    for pass in 0..passes.max(1) {
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1)));
        input.time = Some(pass as f64 * 0.1);
        let out = ctx.run_ui(input, |ui| ui_fn(ui));
        for (id, deltas) in out.textures_delta.set.clone() {
            for d in deltas {
                let egui::ImageData::Color(img) = &d.image;
                let [iw, ih] = img.size();
                let px: Vec<[u8; 4]> = img.pixels().iter().map(|c| c.to_array()).collect();
                match d.pos {
                    None => {
                        let nearest = d.options.magnification == egui::TextureFilter::Nearest;
                        textures.insert(id, Tex { nearest, mips: build_mips(iw, ih, px) });
                    }
                    Some([px0, py0]) => {
                        if let Some(t) = textures.get_mut(&id) {
                            let base = &mut t.mips[0];
                            let bw = base.0;
                            for y in 0..ih {
                                for x in 0..iw {
                                    base.2[(py0 + y) * bw + px0 + x] = px[y * iw + x];
                                }
                            }
                            let (w, h, b) = (base.0, base.1, base.2.clone());
                            t.mips = build_mips(w, h, b);
                        }
                    }
                }
            }
        }
        let ppp = out.pixels_per_point;
        let prims = ctx.tessellate(out.shapes, ppp);
        last = Some((prims, ppp));
    }
    let (prims, ppp) = last.unwrap();
    let (w, h) = ((size.0 * ppp) as usize, (size.1 * ppp) as usize);
    let bg = crate::theme::pal().bg;
    let mut fb = vec![[bg.r(), bg.g(), bg.b(), 255u8]; w * h];
    for cp in &prims {
        let Primitive::Mesh(mesh) = &cp.primitive else { continue };
        let Some(tex) = textures.get(&mesh.texture_id) else { continue };
        let clip = (
            (cp.clip_rect.min.x * ppp).floor().max(0.0) as usize,
            (cp.clip_rect.min.y * ppp).floor().max(0.0) as usize,
            ((cp.clip_rect.max.x * ppp).ceil() as usize).min(w),
            ((cp.clip_rect.max.y * ppp).ceil() as usize).min(h),
        );
        for tri in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (mesh.vertices[tri[0] as usize], mesh.vertices[tri[1] as usize], mesh.vertices[tri[2] as usize]);
            let p = |v: &egui::epaint::Vertex| (v.pos.x * ppp, v.pos.y * ppp);
            let ((ax, ay), (bx, by), (cx, cy)) = (p(&a), p(&b), p(&c));
            let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
            if area.abs() < 1e-6 {
                continue;
            }
            // niveau de mipmap d'après le rapport texels / pixels du triangle
            let (tw, th) = (tex.mips[0].0 as f32, tex.mips[0].1 as f32);
            let uv_area = ((b.uv.x - a.uv.x) * (c.uv.y - a.uv.y) - (b.uv.y - a.uv.y) * (c.uv.x - a.uv.x)).abs() * tw * th;
            let ratio = (uv_area / area.abs()).max(1.0).sqrt();
            let level = ratio.log2().floor().max(0.0) as usize;
            let (minx, maxx) = (ax.min(bx).min(cx).floor().max(clip.0 as f32) as usize, (ax.max(bx).max(cx).ceil() as usize).min(clip.2));
            let (miny, maxy) = (ay.min(by).min(cy).floor().max(clip.1 as f32) as usize, (ay.max(by).max(cy).ceil() as usize).min(clip.3));
            let inv = 1.0 / area;
            for y in miny..maxy {
                for x in minx..maxx {
                    // Le point d'échantillonnage est décalé d'une fraction de pixel et le test est strict : un pixel dont le centre tombe
                    // exactement sur une arête commune à deux triangles n'appartient qu'à un seul (sans ça, il est mélangé deux fois, et un
                    // remplissage translucide montre un trait plus clair le long des bords calés sur la grille de pixels).
                    let (px, py) = (x as f64 + 0.5 + 1.0e-3, y as f64 + 0.5 + 7.0e-4);
                    let (axd, ayd, bxd, byd, cxd, cyd, invd) = (ax as f64, ay as f64, bx as f64, by as f64, cx as f64, cy as f64, inv as f64);
                    let w0 = ((bxd - px) * (cyd - py) - (byd - py) * (cxd - px)) * invd;
                    let w1 = ((cxd - px) * (ayd - py) - (cyd - py) * (axd - px)) * invd;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let (w0, w1, w2) = (w0 as f32, w1 as f32, w2 as f32);
                    let u = w0 * a.uv.x + w1 * b.uv.x + w2 * c.uv.x;
                    let v = w0 * a.uv.y + w1 * b.uv.y + w2 * c.uv.y;
                    let t = sample(tex, level, u, v);
                    let col = |k: usize| w0 * a.color.to_array()[k] as f32 + w1 * b.color.to_array()[k] as f32 + w2 * c.color.to_array()[k] as f32;
                    let src: [f32; 4] = [col(0) * t[0] / 255.0, col(1) * t[1] / 255.0, col(2) * t[2] / 255.0, col(3) * t[3] / 255.0];
                    let d = &mut fb[y * w + x];
                    let inv_a = 1.0 - src[3] / 255.0;
                    for k in 0..3 {
                        d[k] = (src[k] + d[k] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    Frame { w, h, px: fb }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Shared, Snapshot};
    use crate::pages::map::{self, MapState};
    use crate::settings::{Lang, Settings};
    use std::sync::{Arc, RwLock};

    fn snapshot() -> Option<Shared> {
        let dir = std::env::var_os("ALMANACH_TEST_DATA")?;
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
        Some(snap)
    }

    fn out_dir() -> std::path::PathBuf {
        let d = std::env::var_os("ALMANACH_RENDER_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("almanach_render"));
        std::fs::create_dir_all(&d).ok();
        d
    }

    /// Écran Carte tel que dans l'application (panneau central, marges) : une image par état demandé.
    fn map_frame(snap: &Shared, st: &mut MapState, size: (f32, f32), lang: Lang) -> Frame {
        let guard = snap.read().unwrap();
        let settings = Settings::default();
        render(
            size,
            4,
            |ctx| {
                crate::theme::apply(ctx);
                crate::fonts::install(ctx);
            },
            |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let _ = map::show(ui, &guard, lang, &settings, &[], st);
                    });
                });
            },
        )
    }

    #[test]
    fn render_map_pages() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let names = ["crops", "growth", "soil", "points", "lands", "todo", "pf_soil", "pf_ph", "pf_n", "pf_yield", "pf_seed"];
        for lang in Lang::ALL {
            for (n, name) in names.iter().enumerate() {
                let mut st = MapState::default();
                // pages : 0 cultures, 1 croissance, 2 sol, 3 points, 4 terres, 5 à faire, 6 PF (sous-pages 0 sol, 1 pH, 2 azote, 3 rendement, 4 taux de semis)
                st.page = n.min(6);
                st.pf_sub = if n >= 6 { n - 6 } else { 0 };
                if n == 4 {
                    st.selected = Some((crate::pages::map::Kind::Field, "14".into())); // un champ sélectionné pour la page Terres
                }
                // 2 images : la première laisse le panneau choisir le mode, la seconde le rend avec le bon mode
                let _ = map_frame(&snap, &mut st, (1500.0, 900.0), lang);
                st.release_texture(); // le fond appartient au contexte de la 1re image : le recharger dans le 2e
                let f = map_frame(&snap, &mut st, (1500.0, 900.0), lang);
                f.save(&dir.join(format!("map_{lang:?}_{n}_{name}.png")));
                f.crop(1010, 0, 490, 900).save(&dir.join(format!("map_{lang:?}_{n}_{name}_panel.png")));
                let distinct: std::collections::HashSet<[u8; 4]> = f.px.iter().step_by(37).copied().collect();
                assert!(distinct.len() > 150, "{name} : rendu quasi vide ({} couleurs)", distinct.len());
            }
        }
        println!("rendu : {}", dir.display());
    }

    #[test]
    fn render_brand_header() {
        // en-tête de la barre latérale (logo + nom) sur le fond de la barre, rendu en x1 puis agrandi par le script de contrôle
        let f = render(
            (240.0, 64.0),
            4,
            |ctx| {
                crate::theme::apply(ctx);
                crate::fonts::install(ctx);
            },
            |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(14, 14))).show(ui, |ui| {
                    crate::brand::header(ui, true);
                });
            },
        );
        f.save(&out_dir().join("brand_header.png"));
        // le logo est dessiné : le coin haut-gauche de l'image n'est pas le fond uni (pastille verte + A doré)
        let gold = f.px.iter().filter(|p| p[0] > 200 && p[1] > 150 && p[2] < 120).count();
        assert!(gold > 30, "A doré absent de l'en-tête ({gold} pixels dorés)");
    }

    #[test]
    fn render_todo_page() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let settings = Settings::default();
        let hist = crate::history::HistoryView::default();
        // petite fenêtre en anglais : la mise en page doit rester propre au minimum supporté (900 × 600)
        {
            let mut st = crate::pages::todo::TodoState::default();
            let _ = render((900.0, 600.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let _ = crate::pages::todo::show(ui, &guard, Lang::En, &settings, &hist, &mut st);
                    });
                });
            })
            .save(&dir.join("todo_en_small.png"));
        }
        for (n, name) in ["todo", "todo_harvest"].iter().enumerate() {
            let mut st = crate::pages::todo::TodoState::default();
            if n == 1 {
                st.filter = crate::pages::todo::Filter::Harvest;
            }
            let _ = render((1500.0, 900.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let _ = crate::pages::todo::show(ui, &guard, Lang::Fr, &settings, &hist, &mut st);
                    });
                });
            })
            .save(&dir.join(format!("{name}.png")));
        }
    }

    /// Fenêtre de recherche globale (Ctrl+K) : champ « 39 » et mot « blé ».
    #[test]
    fn render_search_window() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let pages: Vec<(&'static str, &str)> = vec![("nav.finances", "Finances"), ("nav.fields", "Champs")];
        for (name, q) in [("search_39", "39"), ("search_ble", "ble")] {
            let mut st = crate::search::SearchState { open: true, query: q.into(), sel: 1 };
            let f = render((1200.0, 700.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg)).show(ui, |_| {});
                let _ = crate::search::show(ui.ctx(), &mut st, &guard, Lang::Fr, &pages);
            });
            f.save(&dir.join(format!("{name}.png")));
        }
    }

    /// Écran Ferme : KPI d'entretien (chiffre réel du jeu) et ligne de pluie.
    #[test]
    fn render_farm_page() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let hist = crate::history::HistoryView::default();
        let _ = render((1500.0, 900.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let _ = crate::pages::farm::show(ui, &guard, Lang::Fr, &Default::default(), &[], &hist, None);
                });
            });
        })
        .save(&dir.join("farm.png"));
    }

    /// Écran Finances : avec le mod « Bank And Credit » (bank.json + rules.bank) et sans lui, FR grande fenêtre et EN petite fenêtre.
    #[test]
    fn render_finances_page() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let hist = crate::history::HistoryView::default();
        for (name, lang, size) in [("finances_fr", Lang::Fr, (1500.0, 1900.0)), ("finances_en_small", Lang::En, (900.0, 600.0))] {
            let mut st = crate::pages::finances::FinancesState::default();
            let _ = render(size, 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        crate::pages::finances::show(ui, &guard, lang, &hist, &mut st);
                    });
                });
            })
            .save(&dir.join(format!("{name}.png")));
        }
    }

    /// Carte « Diagnostic » de l'écran Paramètres, avec les JSON réels (mod 0.7.1.0 : des fonctions récentes manquent).
    #[test]
    fn render_diagnostic_card() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        for (name, lang, size) in [("diagnostic_fr", Lang::Fr, (1100.0, 1000.0)), ("diagnostic_en_small", Lang::En, (900.0, 700.0)), ("diagnostic_pl", Lang::Pl, (1100.0, 1000.0))] {
            let _ = render(size, 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        crate::pages::diagnostic::show(ui, &guard, lang, "0.20.0");
                    });
                });
            })
            .save(&dir.join(format!("{name}.png")));
        }
    }

    /// Carte d'état de la barre latérale (220 px, marges de 12) : une ligne de titre dans chaque langue, sans élargir la barre.
    #[test]
    fn status_card_fits_the_sidebar() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let mut sizes = Vec::new();
        for lang in Lang::ALL {
            let mut size = egui::Vec2::ZERO;
            let _ = render((220.0, 130.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
                    crate::status_card(ui, lang, &guard);
                    size = ui.min_rect().size();
                });
            })
            .save(&dir.join(format!("status_{lang:?}.png")));
            sizes.push((lang, size));
        }
        for (lang, size) in &sizes {
            assert!(size.x <= 196.5, "{lang:?} élargit la barre : {} px", size.x);
            assert!((size.y - sizes[0].1.y).abs() < 1.0, "{lang:?} passe à la ligne : {sizes:?}");
        }
    }

    /// Fenêtre entière (barre latérale, barre du haut, écran) comme dans `App::ui`.
    fn window_frame(size: (f32, f32), lang: Lang, page: crate::Page, snap: &Snapshot, mut content: impl FnMut(&mut egui::Ui)) -> Frame {
        render(size, 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            crate::shell(ui, lang, &mut page.clone(), snap, 0, None, |_| {}, |ui, _| content(ui));
        })
    }

    /// Une sauvegarde dans chaque situation que l'interface distingue.
    fn save_views() -> Vec<(&'static str, Snapshot)> {
        use crate::save::{Problem, SaveView};
        let ready = crate::save::tests::invented_snapshot(Some(true));
        let view = |change: &dyn Fn(&mut SaveView)| {
            let mut v = SaveView::clone(ready.save.as_ref().unwrap());
            v.info.as_mut().unwrap().date = "2026-08-28".into(); // des chiffres larges
            change(&mut v);
            Snapshot { sections: if v.farm.is_some() { ready.sections.clone() } else { Default::default() }, epoch: 1, save: Some(Arc::new(v)) }
        };
        vec![
            ("ready", view(&|_| {})),
            ("kept", view(&|v| v.problem = Some(Problem::Unreadable("farms.xml")))),
            ("none", view(&|v| *v = SaveView::default())),
            ("reading", view(&|v| *v = SaveView { chosen: true, ..Default::default() })),
            ("failed", view(&|v| *v = SaveView { chosen: true, problem: Some(Problem::NotASave), ..Default::default() })),
            ("farms", view(&|v| {
                v.farm = None;
                v.info.as_mut().unwrap().more_farms = true;
                v.info.as_mut().unwrap().farms = vec![(1, "Les Essarts".into()), (2, "La Ferme au nom vraiment très très long du bout du chemin".into()), (3, String::new()), (4, "Haut-Pré".into())];
            })),
        ]
    }

    /// La même sauvegarde, comme si toutes ses listes avaient été coupées.
    fn with_cuts(mut snap: Snapshot) -> Snapshot {
        let mut save = crate::save::SaveView::clone(snap.save.as_ref().unwrap());
        save.cut = crate::save::Cut::ALL.into();
        snap.save = Some(Arc::new(save));
        snap
    }

    /// Ferme et Finances d'après une sauvegarde (inventée, puis réelle si `ALMANACH_SAVE_TEST` la désigne), fenêtre entière.
    #[test]
    fn render_save_farm_and_finances() {
        use crate::pages::{farm, finances};
        let dir = out_dir();
        let mut sets = vec![("invented", crate::save::tests::invented_snapshot(None)), ("bank_unread", crate::save::tests::invented_snapshot(Some(false)))];
        sets.push(("fleet", crate::save::tests::invented_fleet("render_farm", Lang::Fr, true, "0.9.2.8")));
        sets.push(("herds", crate::save::tests::invented_herds("render_farm_herds", Lang::Fr, true, crate::herd::tests::MAP)));
        sets.push(("cut", with_cuts(crate::save::tests::invented_snapshot(Some(true)))));
        sets.extend(crate::save::tests::real_snapshot(Lang::Fr, true, true).map(|s| ("real", s)));
        for (name, snap) in &sets {
            let mut hist = crate::history::HistoryView::default();
            if *name == "real" {
                hist.money = (0..12).map(|i| (4000.0 + 9.0 * i as f64, 100_000.0 + 7000.0 * (i % 5) as f64)).collect();
            }
            for (tag, lang, size) in [("fr", Lang::Fr, (1280.0, 1000.0)), ("fr_small", Lang::Fr, (900.0, 600.0)), ("pl_small", Lang::Pl, (900.0, 1300.0)), ("en", Lang::En, (1280.0, 1000.0))] {
                window_frame(size, lang, crate::Page::Farm, snap, |ui| { let _ = farm::show(ui, snap, lang, &Default::default(), &[], &hist, Some(0.0)); }).save(&dir.join(format!("save_farm_{name}_{tag}.png")));
                let mut st = finances::FinancesState { cumulative: true, pick: None };
                window_frame((size.0, size.1.max(1000.0)), lang, crate::Page::Finances, snap, |ui| finances::show(ui, snap, lang, &hist, &mut st)).save(&dir.join(format!("save_finances_{name}_{tag}.png")));
            }
        }
    }

    fn vehicles_frame(size: (f32, f32), lang: Lang, snap: &Snapshot, selected: &str) -> Frame {
        use crate::pages::vehicles;
        let mut st = vehicles::VehiclesState { selected: Some(selected.into()), reveal: true, ..Default::default() };
        let hist = crate::history::HistoryView::default();
        window_frame(size, lang, crate::Page::Vehicles, snap, |ui| vehicles::show(ui, snap, lang, &hist, &mut st))
    }

    /// Véhicules d'une petite flotte inventée : chaque sorte de fiche, avec et sans le jeu, dans les trois langues.
    #[test]
    fn render_save_vehicles_invented() {
        let dir = out_dir();
        for lang in Lang::ALL {
            let full = crate::save::tests::invented_fleet(&format!("render_full_{lang:?}"), lang, true, "0.9.2.8");
            for id in ["tracteur", "dlc", "absent", "connue"] {
                vehicles_frame((900.0, 600.0), lang, &full, id).save(&dir.join(format!("save_vehicles_invented_{id}_{lang:?}.png")));
            }
            let bare = crate::save::tests::invented_fleet(&format!("render_bare_{lang:?}"), lang, false, "0.12.2.2");
            for id in ["tracteur", "connue"] {
                vehicles_frame((900.0, 600.0), lang, &bare, id).save(&dir.join(format!("save_vehicles_nogame_{id}_{lang:?}.png")));
            }
            vehicles_frame((900.0, 800.0), lang, &with_cuts(full), "tracteur").save(&dir.join(format!("save_vehicles_cut_{lang:?}.png")));
        }
        // vehicles.xml absent
        let none = crate::save::tests::invented_snapshot(None);
        vehicles_frame((900.0, 600.0), Lang::Fr, &none, "").save(&dir.join("save_vehicles_unread_Fr.png"));
    }

    /// La vraie flotte, si `ALMANACH_SAVE_TEST` la désigne : complète, sans les mods, sans le jeu.
    #[test]
    fn render_save_vehicles_real() {
        let dir = out_dir();
        for (name, game, mods) in [("full", true, true), ("nomods", true, false), ("nogame", false, false)] {
            for lang in Lang::ALL {
                let Some(snap) = crate::save::tests::real_snapshot(lang, game, mods) else { return };
                let of = |category: &str| crate::data::list(snap.data("vehicles")).iter().find(|v| crate::data::s(v, "category") == category || crate::data::s(v, "sheet") == category);
                let first = of(if game { "TRACTORSS" } else { "no_game" }).map(|v| crate::data::s(v, "id").to_string()).unwrap_or_default();
                vehicles_frame((900.0, 600.0), lang, &snap, &first).save(&dir.join(format!("save_vehicles_real_{name}_small_{lang:?}.png")));
                vehicles_frame((1280.0, 800.0), lang, &snap, &first).save(&dir.join(format!("save_vehicles_real_{name}_{lang:?}.png")));
            }
        }
    }

    fn animals_frame(size: (f32, f32), lang: Lang, snap: &Snapshot, selected: &str) -> Frame {
        use crate::pages::animals;
        let mut st = animals::AnimalsState { selected: Some(selected.into()), ..Default::default() };
        let (hist, settings) = (crate::history::HistoryView::default(), Settings { lang, ..Default::default() });
        window_frame(size, lang, crate::Page::Animals, snap, |ui| assert!(animals::show(ui, snap, lang, &settings, &hist, &mut st).mute.is_none()))
    }

    /// Animaux de petits élevages inventés : avec leurs fiches, sur une carte aux règles chiffrées, sans le jeu, fichier illisible.
    #[test]
    fn render_save_animals_invented() {
        let dir = out_dir();
        for lang in Lang::ALL {
            let make = |tag: &str, game: bool, map: &str| crate::save::tests::invented_herds(&format!("render_{tag}_{lang:?}"), lang, game, map);
            let full = make("herds_full", true, crate::herd::tests::MAP);
            for id in ["etable", "bergerie", "dlc", "absent"] {
                animals_frame((900.0, 1000.0), lang, &full, id).save(&dir.join(format!("save_animals_invented_{id}_{lang:?}.png")));
            }
            animals_frame((900.0, 600.0), lang, &full, "etable").save(&dir.join(format!("save_animals_invented_small_{lang:?}.png")));
            let mut cut = with_cuts(full);
            // un seul bâtiment, qui a plus de groupes que la fiche n'en montre
            let one = Arc::get_mut(cut.sections.get_mut("husbandries").unwrap()).unwrap().data.as_array_mut().unwrap();
            one.truncate(1);
            one[0]["moreGroups"] = 3.into();
            animals_frame((900.0, 1000.0), lang, &cut, "etable").save(&dir.join(format!("save_animals_cut_{lang:?}.png")));
            animals_frame((900.0, 1000.0), lang, &make("herds_locked", true, "MapEU"), "etable").save(&dir.join(format!("save_animals_locked_{lang:?}.png")));
            animals_frame((900.0, 1000.0), lang, &make("herds_bare", false, "MapEU"), "etable").save(&dir.join(format!("save_animals_nogame_{lang:?}.png")));
        }
        animals_frame((900.0, 600.0), Lang::Fr, &crate::save::tests::invented_snapshot(None), "").save(&dir.join("save_animals_unread_Fr.png"));
    }

    /// Les vrais élevages, si `ALMANACH_SAVE_TEST` les désigne : complets, puis sans le jeu ni les mods.
    #[test]
    fn render_save_animals_real() {
        let dir = out_dir();
        for (name, full) in [("full", true), ("nogame", false)] {
            for lang in Lang::ALL {
                let Some(snap) = crate::save::tests::real_snapshot(lang, full, full) else { return };
                // l'élevage au plus de sortes de stocks, et celui au plus de lots
                let most = |key: &str| crate::data::list(snap.data("husbandries")).iter().max_by_key(|h| crate::data::arr(h, key).len()).map(|h| crate::data::s(h, "id").to_string()).unwrap();
                animals_frame((900.0, 600.0), lang, &snap, &most("outputs")).save(&dir.join(format!("save_animals_real_{name}_small_{lang:?}.png")));
                animals_frame((1280.0, 1100.0), lang, &snap, &most("outputs")).save(&dir.join(format!("save_animals_real_{name}_{lang:?}.png")));
                animals_frame((1280.0, 1700.0), lang, &snap, &most("clusters")).save(&dir.join(format!("save_animals_real_{name}_lots_{lang:?}.png")));
            }
        }
    }

    /// Productions et Stockage d'après une sauvegarde, inventée puis réelle, avec et sans le jeu ; fichiers illisibles ; listes coupées.
    #[test]
    fn render_save_works() {
        use crate::pages::{productions, storage};
        let dir = out_dir();
        let shoot = |name: &str, lang: Lang, snap: &Snapshot, sizes: &[(f32, f32)]| {
            let (hist, settings) = (crate::history::HistoryView::default(), Settings { lang, ..Default::default() });
            for size in sizes {
                let mut st = productions::ProductionsState::default();
                window_frame(*size, lang, crate::Page::Productions, snap, |ui| {
                    let action = productions::show(ui, snap, lang, &settings, &hist, &mut st);
                    assert!(action.mute.is_none() && action.threshold.is_none());
                })
                .save(&dir.join(format!("save_productions_{name}_{}_{lang:?}.png", size.0)));
                let mut st = storage::StorageState::default();
                window_frame(*size, lang, crate::Page::Storage, snap, |ui| storage::show(ui, snap, lang, &settings, &hist, &mut st)).save(&dir.join(format!("save_storage_{name}_{}_{lang:?}.png", size.0)));
            }
        };
        std::thread::scope(|scope| {
            for lang in Lang::ALL {
                let shoot = &shoot;
                scope.spawn(move || {
                    let full = crate::save::tests::invented_works(&format!("render_works_{lang:?}"), lang, true);
                    shoot("invented", lang, &full, &[(1280.0, 1000.0), (600.0, 2600.0)]);
                    shoot("cut", lang, &with_cuts(full), &[(900.0, 1000.0)]);
                    shoot("nogame", lang, &crate::save::tests::invented_works(&format!("render_works_bare_{lang:?}"), lang, false), &[(900.0, 1400.0)]);
                    shoot("unread", lang, &crate::save::tests::invented_snapshot(None), &[(900.0, 600.0)]);
                    // vehicles.xml seul : les palettes, sans silos ni balles
                    shoot("partial", lang, &crate::save::tests::invented_fleet(&format!("render_works_fleet_{lang:?}"), lang, true, "0.9.2.8"), &[(900.0, 600.0)]);
                    if let Some(real) = crate::save::tests::real_snapshot(lang, true, true) {
                        shoot("real", lang, &real, &[(1280.0, 1400.0), (1920.0, 1080.0), (600.0, 2600.0)]);
                    }
                });
            }
        });
    }

    /// Marché et Contrats d'après une sauvegarde, inventée puis réelle, avec et sans le jeu ; fichiers illisibles ; listes coupées.
    #[test]
    fn render_save_trade() {
        use crate::pages::{contracts, market};
        let dir = out_dir();
        let shoot = |name: &str, lang: Lang, snap: &Snapshot, sizes: &[(f32, f32)]| {
            let (hist, settings) = (crate::history::HistoryView::default(), Settings { lang, ..Default::default() });
            for size in sizes {
                let mut st = market::MarketState { selected: Some("WHEAT".into()), ..Default::default() };
                window_frame(*size, lang, crate::Page::Market, snap, |ui| market::show(ui, snap, lang, &settings, &hist, &mut st)).save(&dir.join(format!("save_market_{name}_{}_{lang:?}.png", size.0)));
                let mut st = contracts::ContractsState::default();
                window_frame(*size, lang, crate::Page::Contracts, snap, |ui| contracts::show(ui, snap, lang, &mut st)).save(&dir.join(format!("save_contracts_{name}_{}_{lang:?}.png", size.0)));
            }
        };
        std::thread::scope(|scope| {
            for lang in Lang::ALL {
                let shoot = &shoot;
                scope.spawn(move || {
                    let full = crate::save::tests::invented_trade(&format!("render_trade_{lang:?}"), lang, true);
                    shoot("invented", lang, &full, &[(1280.0, 1000.0), (600.0, 2600.0)]);
                    shoot("cut", lang, &with_cuts(full), &[(900.0, 1000.0)]);
                    shoot("nogame", lang, &crate::save::tests::invented_trade(&format!("render_trade_bare_{lang:?}"), lang, false), &[(900.0, 1400.0)]);
                    shoot("unread", lang, &crate::save::tests::invented_snapshot(None), &[(900.0, 600.0)]);
                    if let Some(real) = crate::save::tests::real_snapshot(lang, true, true) {
                        shoot("real", lang, &real, &[(1280.0, 1000.0), (1920.0, 1080.0), (600.0, 2600.0)]);
                    }
                });
            }
        });
    }

    /// À faire, Alertes et Ferme d'après une sauvegarde, inventée puis réelle, avec et sans le jeu ; fichiers illisibles ; base fermée.
    #[test]
    fn render_save_alerts() {
        use crate::pages::{alerts, farm, todo};
        let dir = out_dir();
        let shoot = |name: &str, lang: Lang, snap: &Snapshot, sizes: &[(f32, f32)]| {
            let mut settings = Settings { lang, source: crate::settings::Source::Save, ..Default::default() };
            let current = crate::alerts::compute(snap, &settings.rules, &[], &Default::default());
            let row = |(i, a): (usize, &crate::alerts::Alert)| crate::history::AlertRow { id: i as i64, kind: a.kind.clone(), obj_id: a.id.clone(), subject: a.subject.clone(), detail: a.detail.clone(), value: a.value, severity: a.severity as i64, day: 10, clock: "10:00".into(), resolved: false, read: i > 2 };
            let journal = current.iter().enumerate().map(row).collect();
            let hist = crate::history::HistoryView { save_key: if name == "unread" { String::new() } else { "essai".into() }, unread: 3.min(current.len()), journal, current, game_day: 10, ..Default::default() };
            for size in sizes {
                let file = |page: &str| dir.join(format!("save_{page}_{name}_{}_{lang:?}.png", size.0));
                window_frame(*size, lang, crate::Page::Farm, snap, |ui| drop(farm::show(ui, snap, lang, &settings.rules, &hist.current, &hist, None))).save(&file("watch"));
                let mut st = todo::TodoState::default();
                window_frame(*size, lang, crate::Page::Todo, snap, |ui| drop(todo::show(ui, snap, lang, &settings, &hist, &mut st))).save(&file("todo"));
                let mut st = alerts::AlertsState::default();
                window_frame(*size, lang, crate::Page::Alerts, snap, |ui| {
                    let action = alerts::show(ui, snap, &hist, &mut settings, &mut st);
                    assert!(!action.settings_changed && action.snooze.is_none());
                })
                .save(&file("alerts"));
            }
        };
        std::thread::scope(|scope| {
            for lang in Lang::ALL {
                let shoot = &shoot;
                scope.spawn(move || {
                    shoot("trade", lang, &crate::save::tests::invented_trade(&format!("render_alerts_{lang:?}"), lang, true), &[(1280.0, 1300.0), (600.0, 2600.0)]);
                    shoot("herds", lang, &crate::save::tests::invented_herds(&format!("render_alerts_herds_{lang:?}"), lang, true, crate::herd::tests::MAP), &[(900.0, 1400.0)]);
                    shoot("nogame", lang, &with_cuts(crate::save::tests::invented_trade(&format!("render_alerts_bare_{lang:?}"), lang, false)), &[(900.0, 1400.0)]);
                    shoot("unread", lang, &crate::save::tests::invented_snapshot(None), &[(900.0, 1400.0)]);
                    if let Some(real) = crate::save::tests::real_snapshot(lang, true, true) {
                        shoot("real", lang, &real, &[(1280.0, 1300.0), (1920.0, 1080.0), (600.0, 2600.0)]);
                    }
                });
            }
        });
    }

    /// Champs et Carte d'après une sauvegarde, inventée puis réelle : avec la carte, sans elle, et fichiers illisibles.
    #[test]
    fn render_save_fields() {
        use crate::pages::{fields, map};
        let dir = out_dir();
        let shoot = |name: &str, lang: Lang, snap: &Snapshot, sizes: &[(f32, f32)]| {
            let settings = Settings { lang, source: crate::settings::Source::Save, ..Default::default() };
            let hist = crate::history::HistoryView::default();
            let first = crate::data::list(snap.data("fields")).first().map(|v| crate::data::s(v, "id").to_string());
            for size in sizes {
                let file = |page: &str| dir.join(format!("save_{page}_{name}_{}_{lang:?}.png", size.0));
                let mut st = fields::FieldsState { selected: first.clone(), ..Default::default() };
                window_frame(*size, lang, crate::Page::Fields, snap, |ui| drop(fields::show(ui, snap, lang, &settings, &hist, &mut st))).save(&file("fields"));
                for (page, tag) in [(0, "crops"), (1, "growth"), (3, "points"), (4, "lands"), (5, "todo"), (6, "pf")] {
                    let mut st = map::MapState::default();
                    (st.page, st.mode, st.selected) = (page, map::page_mode(map::pages(true)[page], 0), first.clone().map(|id| (map::Kind::Field, id)));
                    window_frame(*size, lang, crate::Page::Map, snap, |ui| drop(map::show(ui, snap, lang, &settings, &[], &mut st))).save(&file(&format!("map_{tag}")));
                }
            }
        };
        std::thread::scope(|scope| {
            for lang in Lang::ALL {
                let shoot = &shoot;
                scope.spawn(move || {
                    shoot("invented", lang, &crate::save::tests::invented_fields(&format!("render_fields_{lang:?}"), lang, true), &[(1280.0, 900.0), (600.0, 1800.0)]);
                    shoot("nomap", lang, &crate::save::tests::invented_fields(&format!("render_fields_bare_{lang:?}"), lang, false), &[(900.0, 900.0)]);
                    shoot("unread", lang, &crate::save::tests::invented_snapshot(None), &[(900.0, 600.0)]);
                    if let Some(real) = crate::save::tests::real_snapshot(lang, true, true) {
                        shoot("real", lang, &real, &[(1280.0, 900.0), (600.0, 1800.0)]);
                    }
                });
            }
        });
    }

    /// La recherche trouve les usines, avec le nom de leur fiche ou celui de leur fichier.
    #[test]
    fn search_finds_the_factories_of_a_save() {
        let snap = crate::save::tests::invented_works("search_works", Lang::Fr, true);
        let hits = |q: &str| crate::search::hits(&snap, Lang::Fr, &[], q, 10).into_iter().map(|h| (h.cat, h.id)).collect::<Vec<_>>();
        assert_eq!((hits("moulin"), hits("conserverie")), (vec![("productions", "moulin".to_string())], vec![("productions", "usine_dlc".to_string())]));
    }

    /// La recherche d'après une sauvegarde trouve les machines, même sans fiche, et les élevages.
    #[test]
    fn render_save_search() {
        let herds = crate::save::tests::invented_herds("search_herds", Lang::Fr, true, crate::herd::tests::MAP);
        let hits = |q: &str| crate::search::hits(&herds, Lang::Fr, &[], q, 10).into_iter().map(|h| (h.cat, h.id)).collect::<Vec<_>>();
        assert_eq!((hits("etable"), hits("chevres")), (vec![("animals", "etable".to_string())], vec![("animals", "bergerie".to_string())]));
        let dir = out_dir();
        let pages: Vec<(&'static str, &str)> = vec![("nav.finances", "Finances")];
        let snap = crate::save::tests::invented_fleet("render_search", Lang::Fr, true, "0.9.2.8");
        let found = |q: &str| crate::search::hits(&snap, Lang::Fr, &pages, q, 10).iter().map(|h| h.id.clone()).collect::<Vec<_>>();
        assert_eq!((found("m1240"), found("acme")), (vec!["dlc".to_string()], vec!["remorque".to_string()]));
        for lang in Lang::ALL {
            let mut st = crate::search::SearchState { open: true, query: "1".into(), sel: 0 };
            render((900.0, 600.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg)).show(ui, |_| {});
                let _ = crate::search::show(ui.ctx(), &mut st, &snap, lang, &pages);
            })
            .save(&dir.join(format!("save_search_{lang:?}.png")));
        }
    }

    /// Choix de la source, carte à la place d'un écran, diagnostic : chaque situation, sans élargir la barre latérale.
    #[test]
    fn render_save_states() {
        use crate::pages::source;
        use crate::settings::Source;
        let dir = out_dir();
        let found = |index: u32, name: &str| crate::save::Found { index, path: format!("/jeu/savegame{index}").into(), name: name.into(), map: "Val d'Essai".into(), date: "2026-01-31".into() };
        let mut heights: Vec<(&str, Lang, egui::Vec2)> = Vec::new();
        for (name, snap) in &save_views() {
            let mut save = crate::save::SaveView::clone(snap.save.as_ref().unwrap());
            save.found = vec![found(1, "Ma partie"), found(4, "Une partie dont le nom est vraiment beaucoup trop long pour la colonne")];
            save.game = (*name == "ready").then(|| "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Farming Simulator 25".into());
            save.wrong_game = *name == "kept";
            for lang in Lang::ALL {
                window_frame((900.0, 600.0), lang, crate::Page::Fields, snap, |ui| {
                    if save.status() == crate::save::Status::Ready {
                        source::ground_notes(ui, lang, snap, &save, true);
                    } else {
                        assert!(source::waiting(ui, lang, &save).is_none());
                    }
                })
                .save(&dir.join(format!("save_state_{name}_{lang:?}.png")));
                let mut settings = Settings { source: Source::Save, save_path: "/jeu/savegame1".into(), lang, ..Default::default() };
                let mut edit = settings.save_path.clone();
                let mut game_edit = String::new();
                window_frame((900.0, 1060.0), lang, crate::Page::Settings, snap, |ui| {
                    assert!(!source::settings_card(ui, lang, &mut settings, &mut edit, &mut game_edit, &mut Default::default(), Some(&save)));
                    ui.add_space(16.0);
                    source::diagnostic(ui, snap, lang, &save, "1.0.0");
                })
                .save(&dir.join(format!("save_settings_{name}_{lang:?}.png")));
                // la carte d'état tient dans la barre
                let mut size = egui::Vec2::ZERO;
                render((220.0, 130.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
                        crate::status_card(ui, lang, snap);
                        size = ui.min_rect().size();
                    });
                });
                heights.push((*name, lang, size));
            }
        }
        // une ligne par information : la même hauteur dans toutes les langues, celle de trois lignes au plus
        for (name, lang, size) in &heights {
            let same = heights.iter().filter(|h| h.0 == *name).all(|h| (h.2.y - size.y).abs() < 1.0);
            assert!(size.x <= 196.5 && same && size.y <= heights[0].2.y + 0.5, "{name} {lang:?} : carte d'état de {size:?}, {heights:?}");
        }
        let mut settings = Settings::default();
        window_frame((900.0, 600.0), Lang::Fr, crate::Page::Settings,&Snapshot::default(), |ui| {
            source::settings_card(ui, Lang::Fr, &mut settings, &mut String::new(), &mut String::new(), &mut Default::default(), None);
        })
        .save(&dir.join("save_settings_mod.png"));
    }

    /// La source « serveur » dans ses états principaux : la carte des Paramètres, et ce qui remplace un écran.
    #[test]
    fn render_server_states() {
        use crate::pages::{server::Edit, source};
        use crate::remote::link::{ServerView, Step};
        use crate::remote::{tests::view, tests::PRINT, Trouble};
        use crate::save::{SaveView, Status};
        use crate::settings::{Protocol, Server, Source};
        let dir = out_dir();
        let ready = crate::save::tests::invented_snapshot(Some(true));
        let states: [(&str, Protocol, ServerView); 10] = [
            ("copie", Protocol::Sftp, view(Step::Following, None, true)),
            ("vide", Protocol::Sftp, ServerView::default()),
            ("mot_de_passe", Protocol::Ftp, view(Step::NeedPassword, None, false)),
            ("connexion", Protocol::Ftps, view(Step::Connecting, None, false)),
            ("cle", Protocol::Sftp, view(Step::AskKey, Some(Trouble::NewKey(PRINT.into())), false)),
            ("cle_changee", Protocol::Sftp, view(Step::Stopped, Some(Trouble::ChangedKey(PRINT.into())), true)),
            ("refuse", Protocol::Sftp, view(Step::NeedPassword, Some(Trouble::Refused), false)),
            ("choix", Protocol::Sftp, view(Step::ChooseSave, None, true)),
            ("suivie", Protocol::Sftp, view(Step::Following, None, true)),
            ("coupee", Protocol::Sftp, view(Step::Retrying, Some(Trouble::Lost), true)),
        ];
        for (name, protocol, server) in states {
            // une ferme est affichée quand une sauvegarde a déjà été lue
            let shown = matches!(name, "suivie" | "coupee" | "cle_changee" | "copie");
            let mut save = if shown { SaveView::clone(ready.save.as_ref().unwrap()) } else { SaveView::default() };
            if name == "copie" {
                save.copy = true;
                save.modified = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600));
            }
            save.server = Some(server);
            let snap = Snapshot { sections: if shown { ready.sections.clone() } else { Default::default() }, epoch: 1, save: Some(Arc::new(save.clone())) };
            assert_eq!(save.status() == Status::Ready, shown);
            for lang in Lang::ALL {
                let chosen = if name == "vide" { Server::default() } else { Server { protocol, host: "jeu.exemple".into(), user: "joueur".into(), slot: if shown { 3 } else { 0 }, ..Default::default() } };
                let mut settings = Settings { source: Source::Server, server: chosen.clone(), lang, ..Default::default() };
                let mut edit = Edit::of(&chosen);
                window_frame((900.0, 1300.0), lang, crate::Page::Settings, &snap, |ui| {
                    assert!(!source::settings_card(ui, lang, &mut settings, &mut String::new(), &mut String::new(), &mut edit, Some(&save)));
                    ui.add_space(16.0);
                    source::diagnostic(ui, &snap, lang, &save, "1.0.0");
                })
                .save(&dir.join(format!("server_{name}_{lang:?}.png")));
                assert!(edit.orders.is_empty());
                if !shown {
                    window_frame((900.0, 600.0), lang, crate::Page::Farm, &snap, |ui| drop(source::waiting(ui, lang, &save))).save(&dir.join(format!("server_{name}_ferme_{lang:?}.png")));
                }
                // la carte d'état tient dans la barre latérale, sur une ligne de titre
                let mut width = 0.0f32;
                render((220.0, 130.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin::same(12))).show(ui, |ui| {
                        crate::status_card(ui, lang, &snap);
                        width = ui.min_rect().width();
                    });
                });
                assert!(width <= 196.5, "{name} {lang:?} : {width}");
            }
        }
    }

    /// Carte « Mises à jour » dans ses états visibles.
    #[test]
    fn render_update_card() {
        use crate::update::{Problem, State};
        let dir = out_dir();
        for (name, lang) in [("update_fr", Lang::Fr), ("update_en", Lang::En), ("update_pl", Lang::Pl)] {
            let _ = render((900.0, 900.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    for (i, state) in [State::Available([1, 3, 8]), State::UpToDate, State::Failed(Problem::Signature)].into_iter().enumerate() {
                        ui.push_id(i, |ui| {
                            let _ = crate::pages::updates::show(ui, lang, "1.3.7", state, &mut true);
                        });
                        ui.add_space(16.0);
                    }
                });
            })
            .save(&dir.join(format!("{name}.png")));
        }
    }

    /// Carte « Discord » : par défaut avec l'exemple, bouton du joueur, saisie refusée.
    #[test]
    fn render_discord_card() {
        use crate::pages::discord;
        let dir = out_dir();
        let snap = Snapshot::default();
        for (name, lang) in [("discord_fr", Lang::Fr), ("discord_en", Lang::En), ("discord_pl", Lang::Pl)] {
            let _ = render((900.0, 1500.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    for (i, (enabled, label, url)) in [(false, "", ""), (true, "Ma chaîne", "https://example.com"), (true, "Ma chaîne", "http://example.com")].into_iter().enumerate() {
                        let mut cfg = crate::settings::Discord { enabled, label: label.into(), url: url.into(), ..Default::default() };
                        let mut edit = discord::Edit::of(&cfg);
                        ui.push_id(i, |ui| assert!(!discord::show(ui, lang, &mut cfg, &mut edit, &snap)));
                        ui.add_space(16.0);
                    }
                });
            })
            .save(&dir.join(format!("{name}.png")));
        }
    }

    /// Carte « Discord » en mode sauvegarde : une partie chargée, puis aucune.
    #[test]
    fn render_discord_card_save() {
        use crate::pages::discord;
        let loaded = crate::save::tests::invented_snapshot(None);
        let waiting = Snapshot { save: Some(Arc::default()), ..Default::default() };
        for lang in Lang::ALL {
            render((900.0, 1100.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                    for (i, snap) in [&loaded, &waiting].into_iter().enumerate() {
                        let mut cfg = crate::settings::Discord { enabled: true, ..Default::default() };
                        let mut edit = discord::Edit::of(&cfg);
                        ui.push_id(i, |ui| assert!(!discord::show(ui, lang, &mut cfg, &mut edit, snap)));
                        ui.add_space(16.0);
                    }
                });
            })
            .save(&out_dir().join(format!("discord_save_{lang:?}.png")));
        }
    }

    /// Écran Productions avec un site marqué « non surveillé » (bouton + étiquette).
    #[test]
    fn render_productions_page() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let settings = Settings::default();
        let mut hist = crate::history::HistoryView::default();
        hist.ignored = vec!["prod:raisinEtape2".to_string()];
        // le silage du BGA baisse de 1 000 L par heure de jeu depuis 48 h : mesure = « tient ≈ 1 j » ; les autres matières : plein régime
        hist.levels.insert("in:BGA:SILAGE".to_string(), (0..=48).map(|h| (h as f64, 100000.0 - 1000.0 * h as f64)).collect());
        let mut st = crate::pages::productions::ProductionsState::default();
        let _ = render((1500.0, 1000.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let _ = crate::pages::productions::show(ui, &guard, Lang::Fr, &settings, &hist, &mut st);
                });
            });
        })
        .save(&dir.join("productions_fr.png"));
    }

    /// Section « Seuils d'alerte » d'une usine, ouverte : valeurs globales héritées, un seuil d'usine, un seuil de matière (JSON en ligne, sans données réelles).
    #[test]
    fn render_production_thresholds() {
        use crate::pages::productions::{threshold_key, Dir};
        let site = serde_json::json!({"id": "BGA", "name": "Usine", "inputs": [
            {"fillType": "SILAGE", "title": "Ensilage", "level": 18000.0, "capacity": 150000.0, "needed": true},
            {"fillType": "MANURE", "title": "Fumier", "level": 14400.0, "capacity": 24000.0, "needed": true},
            {"fillType": "UNUSED", "title": "Inutile", "level": 0.0, "capacity": 100.0, "needed": false}],
            "outputs": [{"fillType": "DIGESTATE", "title": "Digestat", "level": 720000.0, "capacity": 750000.0, "needed": true}]});
        let mut hist = crate::history::HistoryView::default();
        hist.prod_thr.insert(threshold_key("BGA", Dir::In, None), 8.0);
        hist.prod_thr.insert(threshold_key("BGA", Dir::In, Some("SILAGE")), 25.0);
        let rules = crate::settings::Rules::default();
        let dir = out_dir();
        for (lang, name) in [(Lang::Fr, "production_thresholds_fr.png"), (Lang::En, "production_thresholds_en.png")] {
            let _ = render((420.0, 330.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(crate::theme::card()).show(ui, |ui| {
                    assert!(crate::pages::productions::thresholds_ui(ui, lang, &site, &hist, &rules).is_none());
                });
            })
            .save(&dir.join(name));
        }
    }

    /// Planche de composants dans egui (polices et thème réels) : boutons, champs, segments, puces, étiquettes, interrupteurs, barres.
    /// Une planche de composants (boutons, champs, segments, puces, étiquettes, interrupteurs, barres) avec la palette courante.
    fn board_frame(size: (f32, f32)) -> Frame {
        use crate::theme::*;
        let mut text = String::from("…/modSettings/FS25_Almanach");
        let (mut a, mut b, mut c) = (15.0f64, 25.0f64, 6.3f64);
        let (mut seg, mut tog_on, mut tog_off, mut cb_on, mut cb_off) = (1usize, true, false, true, false);
        render(size, 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::same(20))).show(ui, |ui| {
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(medium("BOUTONS", 10.5).color(pal().faint));
                    ui.horizontal(|ui| {
                        primary_button(ui, "Ouvrir dans Champs");
                        button(ui, "Voir");
                        button_small(ui, "Réactiver");
                        button_ghost_small(ui, "Réinitialiser");
                        ui.add_enabled_ui(false, |ui| button(ui, "Désactivé"));
                        icon_button(ui, crate::icons::CHEV_LEFT, false);
                        icon_button(ui, crate::icons::CHEV_RIGHT, true);
                        icon_button(ui, crate::icons::ZOOM_IN, true);
                    });
                    ui.add_space(14.0);
                    ui.label(medium("CHAMPS", 10.5).color(pal().faint));
                    ui.horizontal(|ui| {
                        drag_value(ui, Lang::Fr, &mut a, 2.0..=80.0, 0.1, " %", false);
                        drag_value(ui, Lang::Fr, &mut b, 2.0..=80.0, 0.1, " %", true);
                        drag_value(ui, Lang::Fr, &mut c, 4.5..=8.0, 0.1, "", false);
                        text_input(ui, &mut text, "Dossier des données", 360.0);
                    });
                    ui.add_space(14.0);
                    ui.label(medium("FILTRES ET CHOIX", 10.5).color(pal().faint));
                    ui.horizontal(|ui| {
                        segmented(ui, |ui| {
                            for (i, l) in ["Tous", "En marche", "Bloqués", "À l'arrêt"].iter().enumerate() {
                                if segment(ui, seg == i, l).clicked() {
                                    seg = i;
                                }
                            }
                        });
                        ui.add_space(12.0);
                        chip(ui, true, "Blé");
                        chip(ui, false, "Orge");
                        chip(ui, false, "Colza");
                    });
                    ui.add_space(14.0);
                    ui.label(medium("ÉTATS, INTERRUPTEURS, CASES", 10.5).color(pal().faint));
                    ui.horizontal(|ui| {
                        tag_dot(ui, "En marche", pal().green);
                        tag_dot(ui, "Bloquée", pal().red);
                        tag_dot(ui, "Presque pleine", pal().orange);
                        tag(ui, "Garder", pal().muted);
                        ui.add_space(12.0);
                        toggle(ui, &mut tog_on);
                        toggle(ui, &mut tog_off);
                        ui.add_space(12.0);
                        checkbox(ui, &mut cb_on, "Champ prêt à récolter");
                        checkbox(ui, &mut cb_off, "Pâturage");
                    });
                    ui.add_space(14.0);
                    ui.label(medium("NIVEAUX", 10.5).color(pal().faint));
                    ui.label(egui::RichText::new("Ensilage").size(12.0));
                    bar(ui, 0.12, pal().orange, ui.available_width());
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Digestat").size(12.0));
                    bar(ui, 0.96, pal().green, ui.available_width());
                });
            });
        })
    }

    /// Planche de composants dans egui (polices et thème réels).
    #[test]
    fn render_components_board() {
        board_frame((960.0, 620.0)).save(&out_dir().join("components_board.png"));
    }

    /// Écran Productions avec deux sites en JSON (sans données réelles) : états à pastille, seuils personnalisés, bouton de surveillance.
    #[test]
    fn render_productions_cards_inline() {
        let site = |id: &str, name: &str, status: &str, lvl: f64| serde_json::json!({
            "id": id, "name": name, "sharedThroughput": false,
            "chains": [{"id": "c1", "name": "Ensilage", "status": status, "enabled": true, "active": status == "running", "cyclesPerHour": 6.0, "costsPerActiveHour": 3.0,
                        "inputs": [{"fillType": "SILAGE", "amountPerCycle": 2120.0}], "outputs": [{"fillType": "DIGESTATE", "amountPerCycle": 1910.0}]}],
            "inputs": [{"fillType": "SILAGE", "title": "Ensilage", "level": lvl, "capacity": 150000.0, "needed": true},
                       {"fillType": "MANURE", "title": "Fumier", "level": 14400.0, "capacity": 24000.0, "needed": true}],
            "outputs": [{"fillType": "DIGESTATE", "title": "Digestat", "level": 40000.0, "capacity": 750000.0, "needed": true, "mode": "sell"}]});
        let data = serde_json::json!([site("BGA", "Usine de biogaz 250 kW", "running", 18000.0), site("RAISIN", "Conditionnement de jus de raisin", "missing_inputs", 0.0)]);
        let json = serde_json::json!({"seq": 1, "gameTime": {}, "data": data});
        let mut snap = crate::data::Snapshot::default();
        snap.sections.insert("productions".into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        let mut hist = crate::history::HistoryView::default();
        hist.prod_thr.insert(crate::pages::productions::threshold_key("BGA", crate::pages::productions::Dir::In, None), 8.0);
        let settings = Settings::default();
        let mut st = crate::pages::productions::ProductionsState::default();
        let _ = render((1100.0, 640.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let _ = crate::pages::productions::show(ui, &snap, Lang::Fr, &settings, &hist, &mut st);
                });
            });
        })
        .save(&out_dir().join("productions_cards.png"));
    }

    /// Écran Alertes avec deux alertes en sourdine.
    #[test]
    fn render_alerts_snoozed() {
        let dir = out_dir();
        let mut settings = Settings::default();
        let mut hist = crate::history::HistoryView::default();
        hist.game_day = 167;
        hist.journal = vec![
            crate::history::AlertRow { id: 1, kind: "prodin".into(), obj_id: "BGA:SILAGE".into(), subject: "Usine de biogaz 250 kW · Ensilage".into(), detail: String::new(), value: 12.0, severity: 1, day: 167, clock: "08:20".into(), resolved: false, read: false },
            crate::history::AlertRow { id: 3, kind: "fooddays".into(), obj_id: "porcherie".into(), subject: "Legrand Porcherie".into(), detail: "220 / 286".into(), value: 0.67, severity: 1, day: 167, clock: "08:30".into(), resolved: false, read: false },
            crate::history::AlertRow { id: 4, kind: "waterdays".into(), obj_id: "PastureCow02".into(), subject: "Pâturage pour vaches".into(), detail: "102 / 102".into(), value: 0.3, severity: 2, day: 167, clock: "08:35".into(), resolved: false, read: false },
            crate::history::AlertRow { id: 2, kind: "production".into(), obj_id: "BGA:biogasManure".into(), subject: "Usine de biogaz 250 kW · Fumier".into(), detail: String::new(), value: 1.0, severity: 1, day: 167, clock: "08:10".into(), resolved: false, read: true },
        ];
        hist.snoozed = vec![
            crate::history::Snoozed { key: "prodin:raisinEtape2:BARREL".into(), kind: "prodin".into(), subject: "Production et conditionnement de jus de raisin · Tonneau".into(), value: 5.0, until_day: 177 },
            crate::history::Snoozed { key: "fuel:7".into(), kind: "fuel".into(), subject: "Tracteur".into(), value: 12.0, until_day: 168 },
        ];
        let mut st = crate::pages::alerts::AlertsState::default();
        let _ = render((1400.0, 800.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                let _ = crate::pages::alerts::show(ui, &Snapshot::default(), &hist, &mut settings, &mut st);
            });
        })
        .save(&dir.join("alerts_snoozed.png"));
    }

    /// Écran Marché avec une courbe de prix (30 jours de points synthétiques pour chaque produit).
    #[test]
    fn render_market_prices() {
        let Some(snap) = snapshot() else { return };
        let dir = out_dir();
        let guard = snap.read().unwrap();
        let settings = Settings::default();
        let mut hist = crate::history::HistoryView::default();
        for m in crate::data::arr(guard.data("market"), "fillTypes") {
            let best = crate::data::f(m, "bestPrice");
            let pts: Vec<(f64, f64)> = (0..=24 * 20).step_by(6).map(|h| (4000.0 + h as f64, best * (1.0 + 0.12 * (h as f64 / 60.0).sin()))).collect();
            hist.prices.insert(crate::data::s(m, "fillType").to_string(), pts);
        }
        let mut st = crate::pages::market::MarketState::default();
        let _ = render((1500.0, 1000.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 6))).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    crate::pages::market::show(ui, &guard, Lang::Fr, &settings, &hist, &mut st);
                });
            });
        })
        .save(&dir.join("market_prices.png"));
    }

    /// Les bords d'une étiquette doivent être pixel pour pixel identiques d'une ligne à l'autre, quelle que soit l'échelle d'affichage
    /// (Windows 125 %, 150 %…) : sinon des lignes de 30 pt qui tombent sur des demi-pixels donnent des contours de netteté différente.
    /// Compare la zone du bord gauche et des coins (sans texte) de sept étiquettes empilées comme dans un tableau.
    fn tag_patches(ppp: f32, draw: impl Fn(&mut egui::Ui) + Copy) -> Vec<Vec<[u8; 4]>> {
        use crate::theme::*;
        let frame = render((300.0, 330.0), 3, move |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); ctx.set_pixels_per_point(ppp); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::same(20))).show(ui, |ui| {
                for _ in 0..7 {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(200.0, 30.0), egui::Sense::hover());
                    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
                    draw(&mut c);
                }
            });
        });
        let g = |x: usize, y: usize| frame.px[y * frame.w + x][1];
        let probe = ((20.0 + 4.0) * ppp) as usize;
        let bg_g = pal().bg.g();
        // tranches verticales où le pixel de la colonne de sondage n'est plus le fond
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut start = None;
        for y in 0..frame.h {
            let on = g(probe, y) > bg_g + 2;
            match (on, start) {
                (true, None) => start = Some(y),
                (false, Some(s)) => { runs.push((s, y)); start = None; }
                _ => {}
            }
        }
        let x0 = (20.0 * ppp) as usize - 1;
        let x1 = x0 + (6.0 * ppp) as usize + 3;
        runs.iter().map(|&(s, e)| {
            let mut patch = vec![[e as u8 - s as u8, 0, 0, 0]];
            for y in (s - 1)..(e + 1) {
                for x in x0..x1 {
                    patch.push(frame.px[y * frame.w + x]);
                }
            }
            patch
        }).collect()
    }

    #[test]
    fn custom_widget_edges_are_identical_in_every_row() {
        use crate::theme::*;
        type Draw = fn(&mut egui::Ui);
        let widgets: [(&str, Draw); 8] = [
            ("étiquette", |ui| tag(ui, "Disponible", pal().green)),
            ("étiquette à pastille", |ui| tag_dot(ui, "En marche", pal().green)),
            ("étiquette sombre", |ui| tag(ui, "Terminé", pal().muted)),
            ("bouton", |ui| { button(ui, "Voir"); }),
            ("bouton compact", |ui| { button_small(ui, "Réactiver"); }),
            ("puce", |ui| { chip(ui, false, "Blé"); }),
            ("puce active", |ui| { chip(ui, true, "Blé"); }),
            ("interrupteur", |ui| { let mut on = true; toggle(ui, &mut on); }),
        ];
        for (name, draw) in widgets {
            for ppp in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
                let patches = tag_patches(ppp, draw);
                assert_eq!(patches.len(), 7, "{name} à {ppp} : sept composants attendus");
                for (i, p) in patches.iter().enumerate() {
                    let worst = p.iter().zip(&patches[0]).flat_map(|(a, b)| (0..3).map(move |k| (a[k] as i32 - b[k] as i32).abs())).max().unwrap_or(0);
                    println!("{name} à {ppp} : n° {} écart max {worst}", i + 1);
                    assert!(p.len() == patches[0].len() && p[0] == patches[0][0] && worst <= 2, "{name} à l'échelle {ppp} : le bord du n° {} diffère du premier (écart max {worst}, hauteur {} px contre {} px)", i + 1, p[0][0], patches[0][0][0]);
                }
            }
        }
    }

    /// Colonne d'étiquettes dans des lignes de tableau à 125 % d'échelle (le cas qui montrait des bords instables).
    #[test]
    fn render_tag_column_at_125() {
        use crate::theme::*;
        let frame = render((120.0, 330.0), 3, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); ctx.set_pixels_per_point(1.25); }, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(pal().panel).inner_margin(egui::Margin::same(14))).show(ui, |ui| {
                for i in 0..9 {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(100.0, 30.0), egui::Sense::hover());
                    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
                    match i % 3 {
                        0 => tag(&mut c, "Disponible", pal().green),
                        1 => tag(&mut c, "En cours", pal().accent),
                        _ => tag(&mut c, "Terminé", pal().muted),
                    }
                }
            });
        });
        frame.save(&out_dir().join("tags_125.png"));
    }

    /// Un PNG par écran (contenu de la zone centrale, sans barre latérale ni bandeau du haut), avec les données de `snap`
    /// et un élément sélectionné quand l'écran a une fiche de détail. Palette courante du fil d'exécution.
    fn every_page(snap: &Shared, dir: &std::path::Path, prefix: &str, lang: Lang) {
        use crate::pages::*;
        let g = snap.read().unwrap();
        let settings = Settings::default();
        let mut hist = crate::history::HistoryView::default();
        hist.game_day = 167;
        let row = |id: i64, kind: &str, obj: &str, subject: &str, value: f64, severity: i64, read: bool| crate::history::AlertRow { id, kind: kind.into(), obj_id: obj.into(), subject: subject.into(), detail: String::new(), value, severity, day: 167, clock: "08:12".into(), resolved: false, read };
        hist.journal = vec![
            row(1, "prodin", "BGA:SILAGE", "Usine de biogaz · Ensilage", 12.0, 1, false),
            row(2, "production", "BGA:silage", "Usine de biogaz · Ensilage", 1.0, 1, false),
            row(3, "prodout", "BGA:DIGESTATE", "Usine de biogaz · Digestat", 4.0, 2, true),
            row(4, "fuel", "7", "Tracteur", 12.0, 2, true),
        ];
        hist.unread = 2;
        let first = |section: &str, key: &str| crate::data::list(g.data(section)).first().map(|v| crate::data::s(v, key).to_string());
        let shot = |name: &str, ui_fn: &mut dyn FnMut(&mut egui::Ui)| {
            let _ = render((1400.0, 860.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::symmetric(28, 14))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| ui_fn(ui));
                });
            })
            .save(&dir.join(format!("{prefix}_{name}.png")));
        };
        shot("01_ferme", &mut |ui| { let _ = farm::show(ui, &g, lang, &settings.rules, &[], &hist, None); });
        let mut st = todo::TodoState::default();
        st.selected = Some((todo::Kind::Harvest, first("fields", "id").unwrap_or_else(|| "999".into())));
        shot("02_a_faire", &mut |ui| { let _ = todo::show(ui, &g, lang, &settings, &hist, &mut st); });
        let mut st = contracts::ContractsState::default();
        st.selected = first("contracts", "id");
        shot("03_contrats", &mut |ui| contracts::show(ui, &g, lang, &mut st));
        let mut set_a = settings.clone();
        set_a.lang = lang; // l'écran Alertes prend la langue des réglages
        let mut st = alerts::AlertsState::default();
        shot("04_alertes", &mut |ui| { let _ = alerts::show(ui, &g, &hist, &mut set_a, &mut st); });
        let mut st = fields::FieldsState::default();
        st.selected = first("fields", "id");
        shot("05_champs", &mut |ui| { let _ = fields::show(ui, &g, lang, &settings, &hist, &mut st); });
        let mut st = vehicles::VehiclesState::default();
        st.selected = first("vehicles", "id");
        shot("06_vehicules", &mut |ui| vehicles::show(ui, &g, lang, &hist, &mut st));
        let mut st = storage::StorageState::default();
        st.selected = first("storage", "id");
        shot("07_stockage", &mut |ui| storage::show(ui, &g, lang, &settings, &hist, &mut st));
        let mut st = productions::ProductionsState::default();
        shot("08_productions", &mut |ui| { let _ = productions::show(ui, &g, lang, &settings, &hist, &mut st); });
        let mut st = animals::AnimalsState::default();
        st.selected = first("husbandries", "id");
        shot("09_animaux", &mut |ui| { let _ = animals::show(ui, &g, lang, &settings, &hist, &mut st); });
        let mut st = market::MarketState::default();
        st.selected = Some("WHEAT".into());
        shot("10_marche", &mut |ui| market::show(ui, &g, lang, &settings, &hist, &mut st));
        let mut st = finances::FinancesState::default();
        shot("11_finances", &mut |ui| finances::show(ui, &g, lang, &hist, &mut st));
    }

    /// Un PNG par écran (thème d'origine), avec les données de `ALMANACH_TEST_DATA`. La carte a ses propres rendus (`render_map_pages`).
    #[test]
    fn render_every_page() {
        let Some(snap) = snapshot() else { return };
        for lang in Lang::ALL {
            every_page(&snap, &out_dir(), &format!("page_{lang:?}"), lang);
        }
    }

    /// Les mêmes écrans avec chacun des autres préréglages (`theme_<préréglage>_<écran>.png`).
    #[test]
    fn render_every_page_in_every_theme() {
        let Some(snap) = snapshot() else { return };
        for id in crate::theme::PRESETS.iter().filter(|id| **id != "forest") {
            crate::theme::set_palette(crate::theme::Palette::preset(id));
            every_page(&snap, &out_dir(), &format!("theme_{id}"), Lang::Fr);
        }
        crate::theme::set_palette(crate::theme::Palette::forest());
    }

    /// Planche de composants et carte « Apparence » pour chaque préréglage, puis avec des couleurs choisies à la main (sans données réelles).
    #[test]
    fn render_theme_cards_and_boards() {
        use crate::settings::{Lang, ThemeSettings};
        let dir = out_dir();
        for id in crate::theme::PRESETS {
            crate::theme::set_palette(crate::theme::Palette::preset(id));
            board_frame((960.0, 620.0)).save(&dir.join(format!("theme_{id}_board.png")));
        }
        // carte « Apparence » : thème d'origine, puis thème personnalisé avec un texte volontairement trop pâle (avertissement de contraste)
        let mut custom = ThemeSettings { preset: "night".into(), ..Default::default() };
        custom.custom.insert("accent".into(), "#ff6f61".into());
        custom.custom.insert("text".into(), "#55606f".into());
        for (name, lang, mut th) in [("default", Lang::Fr, ThemeSettings::default()), ("custom", Lang::Fr, custom.clone()), ("custom_pl", Lang::Pl, custom)] {
            crate::theme::set_palette(th.palette());
            let _ = render((1000.0, 330.0), 4, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::pal().bg).inner_margin(egui::Margin::same(20))).show(ui, |ui| {
                    let _ = crate::pages::appearance::show(ui, lang, &mut th);
                });
            })
            .save(&dir.join(format!("theme_card_{name}.png")));
        }
        crate::theme::set_palette(crate::theme::Palette::forest());
    }

    /// Écrans × données × langue × taille de fenêtre : aucun ne doit paniquer (le build release est en `panic = "abort"` : une panique
    /// fermerait l'application sans message). Pas d'image écrite, seulement l'exécution.
    #[test]
    fn smoke_all_pages() {
        use crate::pages::*;
        let empty: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let mut sets: Vec<(&str, Shared)> = vec![("vide", empty)];
        for var in ["ALMANACH_TEST_DATA", "ALMANACH_TEST_DATA2"] {
            if let Some(dir) = std::env::var_os(var) {
                let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
                crate::data::poll_once(&std::path::PathBuf::from(dir), &snap);
                sets.push((if var.ends_with('2') { "synthétique" } else { "réel" }, snap));
            }
        }
        sets.push(("sauvegarde", Arc::new(RwLock::new(crate::save::tests::invented_snapshot(Some(true))))));
        sets.push(("sauvegarde, flotte", Arc::new(RwLock::new(crate::save::tests::invented_fleet("smoke_full", Lang::Fr, true, "0.9.2.8")))));
        sets.push(("sauvegarde, sans jeu", Arc::new(RwLock::new(crate::save::tests::invented_fleet("smoke_bare", Lang::Fr, false, "0.12.2.2")))));
        sets.push(("sauvegarde, élevages", Arc::new(RwLock::new(crate::save::tests::invented_herds("smoke_herds", Lang::Fr, true, crate::herd::tests::MAP)))));
        sets.push(("sauvegarde, élevages sans jeu", Arc::new(RwLock::new(crate::save::tests::invented_herds("smoke_herds_bare", Lang::Fr, false, "MapEU")))));
        let settings = Settings::default();
        // des courbes à dessiner (argent, stock, prix) : sans points, le graphique s'arrête avant ses calculs
        let pts: Vec<(f64, f64)> = (0..48).map(|h| (4000.0 + h as f64, h as f64)).collect();
        let mut hist = crate::history::HistoryView { money: pts.clone(), ..Default::default() };
        for fill in ["WHEAT", "BARLEY", "SILAGE", "STRAW", "MILK"] {
            hist.stock.insert(fill.into(), pts.clone());
            hist.prices.insert(fill.into(), pts.clone());
        }
        // un fil par jeu de données : ils ne partagent rien
        let hist = &hist;
        let settings = &settings;
        let run = |snap: &Shared| {
            let mut runs = 0;
            let g = snap.read().unwrap();
            for lang in Lang::ALL {
                // les deux dernières : bornes du zoom clavier (fenêtre minimale à ×2, écran 4K à ×0,5)
                for size in [(900.0, 600.0), (1280.0, 800.0), (1920.0, 1080.0), (450.0, 300.0), (7680.0, 4320.0)] {
                    let mut st_c = contracts::ContractsState::default();
                    let mut st_f = fields::FieldsState::default();
                    let mut st_s = storage::StorageState::default();
                    let mut st_v = vehicles::VehiclesState::default();
                    let mut st_p = productions::ProductionsState::default();
                    let mut st_a = animals::AnimalsState::default();
                    let mut st_m = market::MarketState::default();
                    let mut st_fi = finances::FinancesState::default();
                    let mut st_t = todo::TodoState::default();
                    let mut st_map = MapState::default();
                    let mut alerts_state = alerts::AlertsState::default();
                    let mut set_a = settings.clone();
                    // un élément sélectionné par écran (fiches de détail) : premier élément des données, ou un identifiant absent
                    let first = |section: &str, key: &str| crate::data::list(g.data(section)).first().map(|v| crate::data::s(v, key).to_string());
                    st_f.selected = Some(first("fields", "id").unwrap_or_else(|| "999".into()));
                    st_v.selected = Some(first("vehicles", "id").unwrap_or_else(|| "999".into()));
                    st_a.selected = Some(first("husbandries", "id").unwrap_or_else(|| "999".into()));
                    st_c.selected = Some(first("contracts", "id").unwrap_or_else(|| "999".into()));
                    st_s.selected = Some(first("storage", "id").unwrap_or_else(|| "999".into()));
                    st_m.selected = Some("WHEAT".into());
                    st_t.selected = Some((todo::Kind::Harvest, first("fields", "id").unwrap_or_else(|| "999".into())));
                    st_map.selected = Some((map::Kind::Field, first("fields", "id").unwrap_or_else(|| "999".into())));
                    render(size, 3, |ctx| { crate::theme::apply(ctx); crate::fonts::install(ctx); }, |ui| {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let _ = farm::show(ui, &g, lang, &settings.rules, &[], &hist, None);
                            let _ = todo::show(ui, &g, lang, &settings, &hist, &mut st_t);
                            contracts::show(ui, &g, lang, &mut st_c);
                            let _ = fields::show(ui, &g, lang, &settings, &hist, &mut st_f);
                            vehicles::show(ui, &g, lang, &hist, &mut st_v);
                            let _ = productions::show(ui, &g, lang, &settings, &hist, &mut st_p);
                            let _ = animals::show(ui, &g, lang, &settings, &hist, &mut st_a);
                            market::show(ui, &g, lang, &settings, &hist, &mut st_m);
                            finances::show(ui, &g, lang, &hist, &mut st_fi);
                            storage::show(ui, &g, lang, &settings, &hist, &mut st_s);
                            let _ = alerts::show(ui, &g, &hist, &mut set_a, &mut alerts_state);
                            let _ = map::show(ui, &g, lang, &settings, &[], &mut st_map);
                        });
                    });
                    runs += 1;
                }
            }
            runs
        };
        let runs: i32 = std::thread::scope(|scope| {
            let jobs: Vec<_> = sets.iter().map(|(label, snap)| (label, scope.spawn(|| run(snap)))).collect();
            jobs.into_iter().map(|(label, job)| job.join().unwrap_or_else(|_| panic!("panique : {label}"))).sum()
        });
        println!("{runs} combinaisons sans panique");
    }
}
