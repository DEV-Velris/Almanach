//! Chaque écran, fenêtre entière, de la plus petite largeur utile (fenêtre minimale à 200 % de zoom) au plein écran : des images à
//! regarder, et une vérification automatique (rien de coupé, rien qui sorte de sa carte, pas deux textes l'un sur l'autre).
use crate::data::{Shared, Snapshot};
use crate::history::{AlertRow, HistoryView, Snoozed};
use crate::pages::*;
use crate::settings::{Lang, Settings, Source};
use crate::{theme, Page};
use eframe::egui::{self, Rect, Shape};
use std::sync::{Arc, RwLock};

/// (nom, largeur, hauteur) en points : la fenêtre divisée par le zoom.
const SIZES: [(&str, f32, f32); 7] = [
    ("450", 450.0, 300.0),   // 900×600 à 200 %, la borne de `UI_ZOOM`
    ("600", 600.0, 400.0),   // 900×600 à 150 %
    ("720", 720.0, 480.0),   // 900×600 à 125 %
    ("900", 900.0, 600.0),   // fenêtre minimale
    ("1280", 1280.0, 800.0), // fenêtre par défaut
    ("1600", 1600.0, 900.0),
    ("1920", 1920.0, 1080.0),
];

const PAGES: [(Page, &str); 13] = [
    (Page::Farm, "ferme"),
    (Page::Todo, "a_faire"),
    (Page::Map, "carte"),
    (Page::Vehicles, "vehicules"),
    (Page::Fields, "champs"),
    (Page::Storage, "stockage"),
    (Page::Productions, "productions"),
    (Page::Animals, "animaux"),
    (Page::Market, "marche"),
    (Page::Finances, "finances"),
    (Page::Contracts, "contrats"),
    (Page::Alerts, "alertes"),
    (Page::Settings, "parametres"),
];

/// Les états des écrans, un élément choisi dans chacun (fiches de détail).
struct States {
    contracts: contracts::ContractsState,
    alerts: alerts::AlertsState,
    fields: fields::FieldsState,
    todo: todo::TodoState,
    storage: storage::StorageState,
    vehicles: vehicles::VehiclesState,
    productions: productions::ProductionsState,
    animals: animals::AnimalsState,
    market: market::MarketState,
    finances: finances::FinancesState,
    map: map::MapState,
    settings: Settings,
}

impl States {
    fn new(snap: &Snapshot, lang: Lang) -> Self {
        let list = |section: &str| crate::data::list(snap.data(section)).to_vec();
        let id = |v: Option<&serde_json::Value>| v.map(|v| crate::data::s(v, "id").to_string());
        let vehicles = list("vehicles");
        let machine = vehicles.iter().find(|v| crate::data::arr(v, "fuels").len() > 1).or(vehicles.first());
        let herds = list("husbandries");
        let herd = herds.iter().max_by_key(|h| crate::data::arr(h, "outputs").len() + crate::data::arr(h, "clusters").len());
        let mut out = Self {
            contracts: Default::default(),
            alerts: Default::default(),
            fields: Default::default(),
            todo: Default::default(),
            storage: Default::default(),
            vehicles: vehicles::VehiclesState { selected: id(machine), extra: true, ..Default::default() },
            productions: Default::default(),
            animals: animals::AnimalsState { selected: id(herd), ..Default::default() },
            market: Default::default(),
            finances: Default::default(),
            map: Default::default(),
            settings: Settings { lang, source: if snap.save.is_some() { Source::Save } else { Source::Mod }, save_path: "C:/jeu/savegame1".into(), ..Default::default() },
        };
        out.contracts.selected = id(list("contracts").first());
        let field = id(list("fields").iter().find(|f| f.get("pfStats").is_some()).or(list("fields").first()));
        out.map.selected = field.clone().map(|f| (map::Kind::Field, f));
        out.fields.selected = field;
        out.market.selected = Some("WHEAT".into());
        out
    }

    fn draw(&mut self, ui: &mut egui::Ui, page: Page, snap: &Snapshot, hist: &HistoryView) {
        let lang = self.settings.lang;
        let settings = self.settings.clone();
        match page {
            Page::Farm => drop(farm::show(ui, snap, lang, &settings.rules, &hist.current, hist, Some(1000.0))),
            Page::Todo => drop(todo::show(ui, snap, lang, &settings, hist, &mut self.todo)),
            Page::Map => drop(map::show(ui, snap, lang, &settings, &[], &mut self.map)),
            Page::Vehicles => vehicles::show(ui, snap, lang, hist, &mut self.vehicles),
            Page::Fields => drop(fields::show(ui, snap, lang, &settings, hist, &mut self.fields)),
            Page::Storage => storage::show(ui, snap, lang, &settings, hist, &mut self.storage),
            Page::Productions => drop(productions::show(ui, snap, lang, &settings, hist, &mut self.productions)),
            Page::Animals => drop(animals::show(ui, snap, lang, &settings, hist, &mut self.animals)),
            Page::Market => market::show(ui, snap, lang, &settings, hist, &mut self.market),
            Page::Finances => finances::show(ui, snap, lang, hist, &mut self.finances),
            Page::Contracts => contracts::show(ui, snap, lang, &mut self.contracts),
            Page::Alerts => drop(alerts::show(ui, snap, hist, &mut self.settings, &mut self.alerts)),
            Page::Settings => {
                let state = crate::update::State::Available([1, 3, 9]);
                let _ = updates::show(ui, lang, "1.3.8", state, &mut true);
                ui.add_space(16.0);
                source::settings_card(ui, lang, &mut self.settings, &mut "C:/jeu/savegame1".into(), &mut String::new(), &mut Default::default(), snap.save.as_deref());
                ui.add_space(16.0);
                let dir = "C:/Users/x/Documents/My Games/FarmingSimulator2025/modSettings/FS25_Almanach";
                crate::general_card(ui, lang, &mut self.settings, &mut dir.to_string(), dir.into());
                ui.add_space(16.0);
                // les deux champs refusés : la carte est alors la plus haute, avec ses messages
                let mut edit = discord::Edit { label: "Mes vidéos de Farming Simulator 25".into(), url: "http://example.com".into() };
                discord::show(ui, lang, &mut self.settings.discord, &mut edit, snap);
                ui.add_space(16.0);
                let mut th =crate::settings::ThemeSettings::default();
                th.custom.insert("accent".into(), "#ff6f61".into());
                appearance::show(ui, lang, &mut th);
                ui.add_space(16.0);
                match &snap.save {
                    Some(save) => source::diagnostic(ui, snap, lang, save, "1.0.0"),
                    None => diagnostic::show(ui, snap, lang, "1.0.0"),
                }
            }
        }
    }
}

fn history(snap: &Snapshot, lang: Lang) -> HistoryView {
    let pts: Vec<(f64, f64)> = (0..12).map(|i| (4000.0 + 9.0 * i as f64, 1_100_000.0 + 7000.0 * (i % 5) as f64)).collect();
    let mut hist = HistoryView { money: pts.clone(), game_day: 167, unread: 12, ..Default::default() };
    for m in crate::data::arr(snap.data("market"), "fillTypes") {
        let best = crate::data::f(m, "bestPrice");
        let fill = crate::data::s(m, "fillType").to_string();
        hist.prices.insert(fill.clone(), pts.iter().map(|p| (p.0, best * p.1 / 1_100_000.0)).collect());
        hist.stock.insert(fill, pts.clone());
    }
    hist.current = crate::alerts::compute(snap, &Default::default(), &[], &Default::default());
    hist.save_key = "essai".into();
    hist.journal = hist
        .current
        .iter()
        .take(9)
        .enumerate()
        .map(|(i, a)| AlertRow { id: i as i64, kind: a.kind.clone(), obj_id: a.id.clone(), subject: a.subject.clone(), detail: a.detail.clone(), value: a.value, severity: a.severity as i64, day: 167 - i as i64 / 4, clock: "08:12".into(), resolved: false, read: i % 3 == 2 })
        .collect();
    hist.snoozed = vec![Snoozed { key: "prodin:x:BARREL".into(), kind: "prodin".into(), subject: "Production et conditionnement de jus de raisin · Tonneau".into(), value: 5.0, until_day: 177 }];
    let _ = lang;
    hist
}

/// Les jeux de données : export réel du mod s'il est désigné, sauvegardes inventées, vraie sauvegarde si elle est désignée.
fn sets(lang: Lang) -> Vec<(&'static str, Snapshot)> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA").map(std::path::PathBuf::from) {
        let read = || {
            let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
            crate::data::poll_once(&dir, &snap);
            Arc::into_inner(snap).unwrap().into_inner().unwrap()
        };
        out.push(("mod", read()));
        out.push(("mod_charge", busy(read())));
    }
    match crate::save::tests::real_snapshot(lang, true, true) {
        Some(real) => out.push(("sauvegarde", real)),
        None => out.push(("sauvegarde", crate::save::tests::invented_herds(&format!("responsive_{lang:?}"), lang, true, crate::herd::tests::MAP))),
    }
    // usines et stockages sans fiche, de DLC, au contenu inconnu
    out.push(("sauvegarde_usines", crate::save::tests::invented_works(&format!("responsive_works_{lang:?}"), lang, true)));
    out.push(("sauvegarde_sans_jeu", crate::save::tests::invented_works(&format!("responsive_bare_{lang:?}"), lang, false)));
    // prix estimés, grande demande, contrat en cours
    out.push(("sauvegarde_marche", crate::save::tests::invented_trade(&format!("responsive_trade_{lang:?}"), lang, true)));
    // champs lus sans la carte ni la fiche des cultures
    out.push(("sauvegarde_champs", crate::save::tests::invented_fields(&format!("responsive_fields_{lang:?}"), lang, false)));
    out
}

/// L'export réel, avec ce qu'il n'a pas forcément : contrats acceptés, moteurs en marche, champs sans Precision Farming, grande demande.
fn busy(mut snap: Snapshot) -> Snapshot {
    let mut edit = |section: &str, change: &dyn Fn(&mut serde_json::Value)| {
        if let Some(sec) = snap.sections.get_mut(section).and_then(Arc::get_mut) {
            change(&mut sec.data);
        }
    };
    let each = |list: &mut serde_json::Value, n: usize, change: &dyn Fn(&mut serde_json::Value)| list.as_array_mut().into_iter().flatten().take(n).for_each(|v| change(v));
    edit("contracts", &|d| each(d, 4, &|c| {
        c["mine"] = true.into();
        c["finished"] = false.into();
        c["completion"] = 45.0.into();
    }));
    edit("vehicles", &|d| each(d, 400, &|v| {
        if v["motorized"] == true {
            v["motorOn"] = true.into();
        }
    }));
    edit("fields", &|d| each(d, 1000, &|f| {
        f.as_object_mut().unwrap().remove("pf");
        f.as_object_mut().unwrap().remove("pfStats");
    }));
    edit("market", &|d| each(&mut d["stations"], 3, &|s| s["fillTypes"][0]["trend"] = "GREAT_DEMAND".into()));
    snap
}

fn setup(ctx: &egui::Context) {
    theme::apply(ctx);
    crate::fonts::install(ctx);
}

fn window(ui: &mut egui::Ui, st: &mut States, page: Page, snap: &Snapshot, hist: &HistoryView) {
    let lang = st.settings.lang;
    crate::shell(ui, lang, &mut page.clone(), snap, hist.unread, Some("1.3.9"), |_| {}, |ui, page| st.draw(ui, page, snap, hist));
}

/// Les écrans qui ont quelque chose à montrer de ces données.
fn drawn(set: &str, page: Page) -> bool {
    // les parties inventées pour les usines, les stockages et le marché ne servent qu'à ces écrans, et aux alertes qu'elles donnent
    let works = match page {
        Page::Productions | Page::Storage | Page::Todo | Page::Alerts => true,
        Page::Market | Page::Contracts | Page::Farm => set == "sauvegarde_marche",
        // champs sans contour, sans surface ou sans état
        Page::Fields | Page::Map => set == "sauvegarde_champs",
        _ => false,
    };
    !set.starts_with("sauvegarde_") || works
}

/// Une image par écran, taille et langue : `resp_<données>_<écran>_<largeur>_<langue>.png`. Sous 1280, une seconde image de 2600 px de
/// haut (`…_long`) montre ce qui demande de défiler.
#[test]
fn render_responsive_pages() {
    let Some(dir) = std::env::var_os("ALMANACH_RENDER_DIR").map(std::path::PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).ok();
    let dir = &dir;
    std::thread::scope(|scope| {
        for lang in Lang::ALL {
            scope.spawn(move || {
                for (set, snap) in sets(lang) {
                    let hist = history(&snap, lang);
                    for (name, w, h) in SIZES.into_iter().filter(|s| set != "mod_charge" || s.1 == 900.0) {
                        for (page, page_name) in PAGES.into_iter().filter(|p| drawn(set, p.0)) {
                            let shot = |h: f32, tag: &str| {
                                let mut st = States::new(&snap, lang);
                                crate::render_test::render((w, h), 4, setup, |ui| window(ui, &mut st, page, &snap, &hist)).save(&dir.join(format!("resp_{set}_{page_name}_{name}_{lang:?}{tag}.png")));
                            };
                            shot(h, "");
                            if w < 1280.0 {
                                shot(2600.0, "_long");
                            }
                        }
                    }
                }
            });
        }
    });
}

struct Text {
    text: String,
    rect: Rect,
    /// une par ligne de texte
    rows: Vec<Rect>,
    clip: Rect,
    elided: bool,
}

#[derive(Default)]
struct Seen {
    texts: Vec<Text>,
    /// fond des cartes (`theme::card`)
    cards: Vec<Rect>,
    /// autres rectangles pleins : boutons, étiquettes, puces, champs
    boxes: Vec<(Rect, Rect)>,
}

fn collect(shape: &Shape, clip: Rect, seen: &mut Seen) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, seen)),
        Shape::Text(t) => {
            let text = t.galley.text().to_string();
            // les icônes sont dans la zone privée d'Unicode
            if t.angle == 0.0 && !text.trim().is_empty() && !text.chars().any(|c| ('\u{e000}'..='\u{f8ff}').contains(&c)) {
                let rows = t.galley.rows.iter().map(|r| r.visuals.mesh_bounds.translate(t.pos.to_vec2() + r.pos.to_vec2())).collect();
                seen.texts.push(Text { text, rect: t.visual_bounding_rect(), rows, clip, elided: t.galley.elided });
            }
        }
        Shape::Rect(r) if r.fill == theme::pal().panel && r.corner_radius == egui::CornerRadius::same(14) => seen.cards.push(r.rect),
        Shape::Rect(r) if r.rect.width() > 3.0 && r.fill.a() > 0 => seen.boxes.push((r.rect, clip)),
        _ => {}
    }
}

/// Ce qui est abîmé dans une image : texte coupé par son cadre ou sorti de sa carte, montant abrégé, textes superposés.
fn faults(seen: &Seen) -> Vec<String> {
    let mut out = Vec::new();
    let card_of = |at: egui::Pos2| seen.cards.iter().filter(|c| c.contains(at)).min_by(|a, b| a.area().total_cmp(&b.area()));
    for t in &seen.texts {
        let seen_part = t.rect.intersect(t.clip);
        // un chemin dans un champ de saisie défile dans le champ
        if seen_part.width() <= 0.0 || seen_part.height() <= 0.0 || t.text.starts_with("C:/") {
            continue;
        }
        // 2 px : le lissage des lettres déborde d'un pixel
        if t.rect.right() > t.clip.right() + 2.0 || t.rect.left() < t.clip.left() - 2.0 {
            out.push(format!("coupé : « {} »", t.text));
        } else if let Some(card) = card_of(t.rect.left_center()).filter(|c| t.rect.right() > c.right() - 4.0 || t.rect.left() < c.left() + 4.0) {
            out.push(format!("sort de sa carte de {:.0} px : « {} »", t.rect.right() - card.right(), t.text));
        }
        let amount = |s: &str| s.trim_start().starts_with(|c: char| c.is_ascii_digit() || "+-−".contains(c)) || s.contains('€') || s.contains('%');
        // « 12 3… » : un nombre seul, dont la fin manque (« 29 % · Étable… » garde son nombre entier)
        let cut_number = t.text.ends_with('…') && !t.text.contains(' ') && t.text.trim_start_matches(['+', '-', '−']).starts_with(|c: char| c.is_ascii_digit());
        if t.elided && amount(&t.text) || cut_number {
            out.push(format!("montant abrégé : « {} »", t.text));
        }
    }
    for (r, clip) in &seen.boxes {
        let part = r.intersect(*clip);
        if part.width() > 0.0 && part.height() > 0.0 {
            if let Some(card) = card_of(r.left_center()).filter(|c| r.right() > c.right() + 1.0) {
                out.push(format!("cadre qui dépasse sa carte de {:.0} px (à {:.0}, {:.0})", r.right() - card.right(), r.left(), r.top()));
            }
        }
    }
    for (i, a) in seen.texts.iter().enumerate() {
        for b in &seen.texts[i + 1..] {
            if !a.rect.intersects(b.rect) {
                continue;
            }
            // ligne par ligne : un texte sur deux lignes ne remplit pas son rectangle
            let clash = a.rows.iter().flat_map(|x| b.rows.iter().map(move |y| (x, y))).any(|(x, y)| {
                let common = x.intersect(a.clip).intersect(y.intersect(b.clip));
                common.width() > 2.0 && common.height() > 5.0
            });
            if clash {
                out.push(format!("superposés : « {} » et « {} »", a.text, b.text));
            }
        }
    }
    out
}

fn look(size: (f32, f32), mut draw: impl FnMut(&mut egui::Ui)) -> Seen {
    let ctx = egui::Context::default();
    setup(&ctx);
    let mut seen = Seen::default();
    for pass in 0..4 {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1))), time: Some(pass as f64 * 0.1), ..Default::default() };
        let out = ctx.run_ui(input, |ui| draw(ui));
        seen = Seen::default();
        out.shapes.iter().for_each(|s| collect(&s.shape, s.clip_rect, &mut seen));
    }
    seen
}

/// Largeurs contrôlées : celles des images, et de part et d'autre de chaque seuil de `layout`.
const WIDTHS: [f32; 13] = [450.0, 520.0, 600.0, 720.0, 800.0, 900.0, 980.0, 1060.0, 1140.0, 1239.0, 1240.0, 1280.0, 1599.0];

/// Aucun défaut sous 1600 px : chaque écran, à chaque largeur, dans une fenêtre basse puis très haute (tout le contenu est alors dessiné).
fn check(lang: Lang) {
    let mut found: Vec<String> = Vec::new();
    let mut note = |what: String, seen: &Seen| {
        let bad: std::collections::BTreeSet<String> = faults(seen).into_iter().collect();
        found.extend(bad.into_iter().map(|b| format!("{what} {lang:?} : {b}")));
    };
    for (set, snap) in &sets(lang) {
        let mut hist = history(snap, lang);
        if *set == "mod_charge" {
            hist.ignored = crate::data::list(snap.data("productions")).iter().take(3).map(|p| productions::mute_key(crate::data::s(p, "id"))).collect();
        }
        for w in WIDTHS {
            for (page, name) in PAGES.into_iter().filter(|p| drawn(set, p.0)) {
                // la carte a onze pages : une par largeur suffit, dans les deux jeux de données
                let map_pages = if page == Page::Map && matches!(*set, "mod" | "sauvegarde") { 0..11usize } else { 0..1 };
                for n in map_pages {
                    for h in [(w * 0.64).max(300.0), 2600.0] {
                        let mut st = States::new(snap, lang);
                        (st.map.page, st.map.pf_sub) = (n.min(6), n.saturating_sub(6));
                        let mut seen = look((w, h), |ui| window(ui, &mut st, page, snap, &hist));
                        if page == Page::Map {
                            // numéros des champs et noms posés sur la carte : ils se recouvrent comme dans le jeu
                            seen.texts.retain(|t| seen.cards.iter().any(|c| c.contains(t.rect.center())));
                        }
                        note(format!("{set} {name} {n} {w}×{h:.0}"), &seen);
                    }
                }
            }
            // la recherche, posée sur un fond vide
            let mut search = crate::search::SearchState { open: true, query: "a".into(), sel: 0 };
            let seen = look((w, (w * 0.64).max(300.0)), |ui| {
                crate::layout::begin(ui.ctx());
                let _ = crate::search::show(ui.ctx(), &mut search, snap, lang, &[]);
            });
            note(format!("{set} recherche {w}"), &seen);
        }
        // la source « serveur », avec ses états les plus longs, dans les Paramètres et à la place d'un écran
        if *set == "sauvegarde" {
            use crate::remote::{link::Step, tests::view, tests::PRINT, Trouble};
            use crate::settings::{Protocol, Server};
            let states = [
                (Protocol::Sftp, view(Step::AskKey, Some(Trouble::NewKey(PRINT.into())), false)),
                (Protocol::Ftps, view(Step::Stopped, Some(Trouble::ChangedKey(PRINT.into())), true)),
                (Protocol::Ftp, crate::remote::link::ServerView { not_kept: true, ..view(Step::Retrying, Some(Trouble::Lost), true) }),
                (Protocol::Sftp, view(Step::NeedPassword, Some(Trouble::Refused), false)),
                (Protocol::Sftp, view(Step::Following, None, true)),
            ];
            for (i, (protocol, server)) in states.into_iter().enumerate() {
                let mut save = crate::save::SaveView { server: Some(server), ..Default::default() };
                if i == 4 {
                    // lue dans une vieille copie de secours : les phrases les plus longues
                    let modified = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600));
                    save = crate::save::SaveView { server: save.server, copy: true, modified, ..crate::save::SaveView::clone(snap.save.as_ref().unwrap()) };
                }
                let snap = Snapshot { save: Some(Arc::new(save.clone())), ..Default::default() };
                let chosen = Server { protocol, host: "jeu.exemple".into(), user: "joueur".into(), slot: 3, ..Default::default() };
                for w in WIDTHS {
                    let mut settings = Settings { lang, source: Source::Server, server: chosen.clone(), ..Default::default() };
                    let mut edit = server::Edit::of(&chosen);
                    edit.mistake = Some("server.bad_folder");
                    let seen = look((w, 2600.0), |ui| {
                        crate::shell(ui, lang, &mut Page::Settings.clone(), &snap, 0, None, |_| {}, |ui, _| {
                            source::settings_card(ui, lang, &mut settings, &mut String::new(), &mut String::new(), &mut edit, Some(&save));
                            ui.add_space(16.0);
                            source::diagnostic(ui, &snap, lang, &save, "1.0.0");
                        });
                    });
                    note(format!("serveur {i} {w}"), &seen);
                    let seen = look((w, (w * 0.64).max(300.0)), |ui| crate::shell(ui, lang, &mut Page::Farm.clone(), &snap, 0, None, |_| {}, |ui, _| drop(source::waiting(ui, lang, &save))));
                    note(format!("serveur {i} ferme {w}"), &seen);
                }
            }
        }
        // les seuils d'alerte d'une usine sont repliés : ouverts ici
        for w in [366.0, 400.0, 480.0] {
            for site in crate::data::list(snap.data("productions")) {
                let seen = look((w, 1400.0), |ui| {
                    theme::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        assert!(productions::thresholds_ui(ui, lang, site, &hist, &Default::default()).is_none());
                    });
                });
                note(format!("{set} seuils {w}"), &seen);
            }
        }
    }
    if let Some(dir) = std::env::var_os("ALMANACH_RENDER_DIR") {
        std::fs::write(std::path::PathBuf::from(dir).join(format!("defauts_{lang:?}.txt")), found.join("\n")).ok();
    }
    assert!(found.is_empty(), "{} défauts :\n{}", found.len(), found.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn nothing_is_cut_in_small_windows_fr() {
    check(Lang::Fr);
}

#[test]
fn nothing_is_cut_in_small_windows_en() {
    check(Lang::En);
}

#[test]
fn nothing_is_cut_in_small_windows_pl() {
    check(Lang::Pl);
}

/// En fenêtre étroite, un clic sur une ligne fait défiler jusqu'à la fiche, et une colonne masquée reste triable. Un clic sur une icône de
/// la barre réduite change d'écran.
#[test]
fn clicks_work_in_a_small_window() {
    let snap = crate::save::tests::invented_fleet("responsive_clicks", Lang::Fr, true, "0.9.2.8");
    let hist = HistoryView::default();
    let ctx = egui::Context::default();
    setup(&ctx);
    let mut st = States::new(&snap, Lang::Fr);
    st.vehicles.selected = None;
    let (mut page, mut time) = (Page::Vehicles, 0.0);
    let mut frame = |st: &mut States, page: &mut Page, events: Vec<egui::Event>| {
        time += 0.05;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(450.0, 480.0))), time: Some(time), events, ..Default::default() };
        let out = ctx.run_ui(input, |ui| crate::shell(ui, Lang::Fr, page, &snap, 3, None, |_| {}, |ui, page| st.draw(ui, page, &snap, &hist)));
        let mut seen = Seen::default();
        out.shapes.iter().for_each(|s| collect(&s.shape, s.clip_rect, &mut seen));
        seen
    };
    let mut click = |st: &mut States, page: &mut Page, pos: egui::Pos2| {
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(st, page, vec![egui::Event::PointerMoved(pos)]);
        frame(st, page, vec![button(true)]);
        frame(st, page, vec![button(false)]);
        (0..40).map(|_| frame(st, page, vec![])).last().unwrap()
    };
    let nowhere = egui::pos2(445.0, 5.0);
    let at = |seen: &Seen, text: &str| seen.texts.iter().find(|t| t.text == text && t.clip.contains(t.rect.center())).map(|t| t.rect.center());
    let before = click(&mut st, &mut page, nowhere);
    let hours = at(&before, "Heures").expect("la colonne masquée est proposée au tri");
    click(&mut st, &mut page, hours);
    assert!(st.vehicles.sort == vehicles::Col::Hours);
    let head = at(&click(&mut st, &mut page, nowhere), "Véhicule").expect("en-tête du tableau");
    // la première ligne est juste sous l'en-tête
    let after = click(&mut st, &mut page, head + egui::vec2(0.0, 32.0));
    let chosen = st.vehicles.selected.clone().expect("une machine choisie");
    let machine = crate::data::list(snap.data("vehicles")).iter().find(|v| crate::data::s(v, "id") == chosen).unwrap();
    let title = vehicles::title(Lang::Fr, machine);
    // le tableau, puis la fiche dont le titre et au moins 200 px sont visibles
    let sheet = after.cards.iter().max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    let titled = after.texts.iter().any(|t| t.text == title && sheet.contains(t.rect.center()) && t.clip.contains(t.rect.center()));
    assert!(titled && sheet.top() < 280.0, "la fiche de « {title} » commence à {}", sheet.top());
    // première icône, sous le logo
    click(&mut st, &mut page, egui::pos2(30.0, 82.0));
    assert!(page == Page::Farm);
}

