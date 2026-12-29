// Pas de fenêtre console sur Windows
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod alerts;
mod autonomy;
mod brand;
mod catalog;
mod chart;
mod data;
mod discord;
mod fleet;
mod geom;
mod fonts;
mod herd;
mod history;
mod icons;
mod layout;
mod notify;
mod i18n;
mod mapimg;
mod modinstall;
mod pages;
mod remote;
mod save;
mod search;
mod secret;
#[cfg(test)]
mod render_test;
#[cfg(test)]
mod responsive_test;
mod settings;
mod theme;
mod units;
mod update;
mod weather;
mod window;

use data::{Shared, Snapshot};
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke};
use i18n::{tr, trf};
use settings::{Lang, PriceMode, QtyMode, Settings, Source};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use theme::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Farm,
    Todo,
    Map,
    Vehicles,
    Fields,
    Storage,
    Productions,
    Animals,
    Market,
    Finances,
    Contracts,
    Alerts,
    Settings,
}

const NAV: &[(Page, &str, &str)] = &[
    (Page::Farm, "nav.farm", icons::DASHBOARD),
    (Page::Todo, "nav.todo", icons::LIST_CHECKS),
    (Page::Map, "nav.map", icons::MAP),
    (Page::Vehicles, "nav.vehicles", icons::TRUCK),
    (Page::Fields, "nav.fields", icons::SPROUT),
    (Page::Storage, "nav.storage", icons::PACKAGE),
    (Page::Productions, "nav.productions", icons::FACTORY),
    (Page::Animals, "nav.animals", icons::PAW),
    (Page::Market, "nav.market", icons::TREND),
    (Page::Finances, "nav.finances", icons::WALLET),
    (Page::Contracts, "nav.contracts", icons::FILE),
    (Page::Alerts, "nav.alerts", icons::BELL),
];

struct App {
    settings: Settings,
    page: Page,
    snap: Shared,
    dir: Arc<RwLock<PathBuf>>,
    dir_edit: String,
    /// chemin de la sauvegarde en cours de saisie
    save_edit: String,
    /// dossier du jeu en cours de saisie
    game_edit: String,
    /// serveur en cours de saisie, et ce qu'il faut demander à celui des réglages
    server_edit: pages::server::Edit,
    remote: remote::link::Remote,
    /// second bouton Discord en cours de saisie
    discord_edit: pages::discord::Edit,
    hist: history::SharedView,
    money_start: Option<f64>,
    /// partie à laquelle `money_start` et les états des écrans se rapportent (`Snapshot::epoch`)
    epoch: u64,
    contracts: pages::contracts::ContractsState,
    alerts_state: pages::alerts::AlertsState,
    fields: pages::fields::FieldsState,
    todo: pages::todo::TodoState,
    storage: pages::storage::StorageState,
    vehicles: pages::vehicles::VehiclesState,
    productions: pages::productions::ProductionsState,
    animals: pages::animals::AnimalsState,
    market: pages::market::MarketState,
    finances: pages::finances::FinancesState,
    map: pages::map::MapState,
    search: search::SearchState,
    /// depuis quand l'écran Carte n'est plus affiché (pour libérer son fond de carte au bout d'un moment)
    map_left: Option<std::time::Instant>,
    shared_settings: Arc<RwLock<Settings>>,
    /// réglages modifiés mais pas encore enregistrés (glissement en cours)
    settings_unsaved: bool,
    db: Option<history::History>,
    db_key: String,
    /// dernier essai d'ouverture de `db`
    db_tried: Option<std::time::Instant>,
    updater: update::Updater,
}

/// Bornes du zoom clavier (Ctrl + / Ctrl −) : egui permet 0,2 à 5, des tailles où les écrans ne tiennent plus.
const UI_ZOOM: std::ops::RangeInclusive<f32> = 0.5..=2.0;

/// État du jeu, en bas de la barre latérale. Rien ne doit l'élargir : la barre a une largeur fixe.
fn status_card(ui: &mut egui::Ui, lang: Lang, snap: &Snapshot) {
    theme::card().inner_margin(egui::Margin::same(12)).fill(pal().panel2).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        status_lines(ui, lang, snap);
    });
}

/// Couleur et texte court de l'état du jeu (données du mod).
fn game_state(lang: Lang, snap: &Snapshot) -> (egui::Color32, &'static str) {
    if snap.sections.is_empty() {
        (pal().faint, tr(lang, "status.no_data"))
    } else if snap.connected() {
        (pal().green, tr(lang, "status.connected"))
    } else {
        (pal().orange, tr(lang, "status.stale"))
    }
}

fn status_lines(ui: &mut egui::Ui, lang: Lang, snap: &Snapshot) {
    if let Some(save) = &snap.save {
        pages::source::status(ui, lang, save);
        return;
    }
    let (dot, text) = game_state(lang, snap);
    ui.horizontal(|ui| {
        theme::dot(ui, dot);
        ui.add(egui::Label::new(RichText::new(text).size(12.0).strong()).wrap());
    });
    let farm = snap.data("farm");
    let sg = farm.get("savegame");
    if let Some(sg) = sg {
        ui.label(muted(trf(lang, "app.savegame", &[("map", &data::s(sg, "map")), ("n", &(data::f(sg, "index") as i64))])));
    }
    if let Some(age) = snap.age_secs() {
        ui.label(RichText::new(format!("{} {} s", tr(lang, "status.ago"), age)).size(11.0).color(pal().faint));
    }
}

/// La carte d'état quand la barre est réduite : sa pastille, et tout son contenu au survol.
fn status_dot(ui: &mut egui::Ui, lang: Lang, snap: &Snapshot) {
    let color = match &snap.save {
        Some(save) => pages::source::status_text(lang, save).0,
        None => game_state(lang, snap).0,
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), if resp.hovered() { pal().hover } else { pal().panel2 });
    ui.painter().circle_filled(rect.center(), 5.0, color);
    resp.on_hover_ui(|ui| {
        ui.set_max_width(260.0);
        status_lines(ui, lang, snap);
    });
}

/// Barre latérale. `update` = version proposée, s'il y en a une.
fn sidebar(ui: &mut egui::Ui, lang: Lang, current: &mut Page, snap: &Snapshot, alert_count: usize, update: Option<&str>) {
    let compact = layout::compact_sidebar(ui.ctx());
    // zoom fort : la hauteur va d'abord aux écrans, puis au logo
    if ui.available_height() > 330.0 {
        ui.add_space(8.0);
        brand::header(ui, !compact);
        ui.add_space(14.0);
    }
    // 12 entrées + carte d'état + Paramètres : sur une petite fenêtre on réduit la hauteur des lignes (26 à 34 px) plutôt que de les faire se chevaucher
    let reserved = if update.is_some() { 192.0 } else { 150.0 };
    let item_h = ((ui.available_height() - reserved) / (NAV.len() as f32 + 1.0) - ui.spacing().item_spacing.y).clamp(26.0, 34.0);
    // hauteur du bas de la barre : Paramètres, carte d'état, mise à jour
    let bottom = item_h + if compact { 50.0 } else { 104.0 } + if update.is_some() { 36.0 } else { 0.0 };
    let list_h = ui.available_height() - bottom;
    let mut list = |ui: &mut egui::Ui| {
        for (page, key, glyph) in NAV {
            let label = tr(lang, key);
            let badge = if *page == Page::Alerts && alert_count > 0 { Some(alert_count) } else { None };
            if nav_item(ui, glyph, label, *current == *page, badge, item_h, compact) {
                *current = *page;
            }
        }
    };
    if NAV.len() as f32 * (item_h + ui.spacing().item_spacing.y) > list_h {
        egui::ScrollArea::vertical().id_salt("nav").max_height(list_h.max(60.0)).show(ui, list);
    } else {
        list(ui);
    }
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        if !compact || ui.available_height() > 100.0 {
            ui.add_space(8.0);
        }
        if compact {
            status_dot(ui, lang, snap);
        } else {
            status_card(ui, lang, snap);
        }
        if nav_item(ui, icons::SETTINGS, tr(lang, "nav.settings"), *current == Page::Settings, None, item_h, compact) {
            *current = Page::Settings;
        }
        if let Some(v) = update {
            let text = trf(lang, "app.update_to", &[("version", &v)]);
            let centred = |ui: &mut egui::Ui| {
                ui.add_space((ui.available_width() - CTRL_H) / 2.0);
                theme::primary_icon_button(ui, icons::CHEV_UP)
            };
            let resp = if compact {
                ui.add_space(3.0);
                // hauteur donnée : dans une pile qui monte, une rangée plus haute que prévu mordrait sur l'icône du dessous
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), CTRL_H), Layout::left_to_right(Align::Center), centred).inner.on_hover_text(text)
            } else {
                theme::primary_button(ui, text)
            };
            if resp.clicked() {
                *current = Page::Settings;
            }
        }
    });
}

fn nav_item(ui: &mut egui::Ui, glyph: &str, label: &str, active: bool, badge: Option<usize>, height: f32, compact: bool) -> bool {
    let desired = egui::vec2(ui.available_width(), height);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if active || resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(8), if active { pal().hover } else { pal().panel2 });
    }
    if compact {
        // l'icône seule, son nom au survol ; le nombre d'alertes en coin
        icons::paint(ui, rect.center(), glyph, 18.0, if active { pal().accent } else { pal().muted });
        if let Some(n) = badge {
            let text = if n > 99 { "99+".to_string() } else { n.to_string() };
            let galley = ui.painter().layout_no_wrap(text, egui::FontId::proportional(9.5), pal().red);
            let size = egui::vec2((galley.size().x + 7.0).max(14.0), 13.0);
            let r = egui::Rect::from_min_size(egui::pos2(rect.right() - size.x - 1.0, rect.top()), size);
            ui.painter().rect_filled(r, CornerRadius::same(7), mix(pal().panel2, pal().red, 0.22));
            ui.painter().galley(r.center() - galley.size() / 2.0, galley, pal().red);
        }
        return resp.on_hover_text(label).clicked();
    }
    let color = if active { pal().text } else { pal().muted };
    let font = egui::FontId::proportional(13.0);
    icons::paint(ui, rect.left_center() + egui::vec2(24.0, 0.0), glyph, 17.0, if active { pal().accent } else { pal().muted });
    ui.painter().text(rect.left_center() + egui::vec2(44.0, 0.0), egui::Align2::LEFT_CENTER, label, font, if active { pal().text } else { color });
    if let Some(n) = badge {
        let r = egui::Rect::from_center_size(rect.right_center() - egui::vec2(20.0, 0.0), egui::vec2(24.0, 18.0));
        ui.painter().rect_filled(r, CornerRadius::same(9), mix(pal().panel2, pal().red, 0.22));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(11.0), pal().red);
    }
    resp.clicked()
}

fn page_name(lang: Lang, page: Page) -> &'static str {
    match page {
        Page::Settings => tr(lang, "nav.settings"),
        p => NAV.iter().find(|(pp, _, _)| *pp == p).map(|(_, k, _)| tr(lang, k)).unwrap_or(""),
    }
}

fn topbar(ui: &mut egui::Ui, lang: Lang, page: Page, snap: &Snapshot) {
    let farm = snap.data("farm");
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(page_name(lang, page)).size(22.0).strong());
            if page == Page::Farm && !layout::compact_sidebar(ui.ctx()) {
                ui.label(muted(tr(lang, "farm.title_sub")));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
            if screen_button(ui, lang, fullscreen).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
            }
            // les pastilles qui ne tiennent pas à côté du titre disparaissent : d'abord la recherche, puis la météo, puis le jour (ces deux
            // dernières sont sur l'écran Ferme) ; l'argent reste
            chip(ui, tr(lang, "top.money"), &pages::farm::money_text(lang, farm), true);
            let saved = snap.save.is_some();
            let clock = snap.sections.get("farm").map(|s| &s.game_time).map(|gt| {
                let day = data::f(gt, "monotonicDay") as i64;
                let (h, m) = (data::f(gt, "hour") as i64, data::f(gt, "minute") as i64);
                let speed = if saved && farm.get("timeScale").is_none() { String::new() } else { format!(" ×{}", data::f(farm, "timeScale") as i64) };
                (trf(lang, "app.day_season", &[("day", &day), ("season", &pages::farm::season_of(snap, lang))]), format!("{h:02}:{m:02}{speed}"))
            });
            let clock_w = clock.as_ref().map_or(0.0, |(a, b)| chip_width(ui, a, b));
            let weather = farm.get("weather").map(|w| (w, pages::farm::weather(lang, data::s(w, "type")).0));
            if let Some((w, label)) = weather.filter(|_| !saved) {
                let temperature = format!("{} °C", i18n::fmt_dec(lang, data::f(w, "temperature"), 0));
                if !layout::tight(ui) || chip_width(ui, &temperature, label) + clock_w <= ui.available_width() {
                    chip(ui, &temperature, label, false);
                }
            }
            if let Some((day, time)) = clock.filter(|_| !layout::tight(ui) || clock_w <= ui.available_width()) {
                chip(ui, &day, &time, false);
            }
            // une sauvegarde ne donne pas la température
            if let Some((_, label)) = weather.filter(|_| saved) {
                if chip_fits(ui, tr(lang, "weather.title"), label) {
                    chip(ui, tr(lang, "weather.title"), label, false);
                }
            }
            if !(saved || layout::tight(ui)) || chip_fits(ui, "Ctrl+K", tr(lang, "app.search")) {
                chip(ui, "Ctrl+K", tr(lang, "app.search"), false);
            }
        });
    });
}

/// Place que prend une pastille, écart avec la suivante compris.
fn chip_width(ui: &egui::Ui, a: &str, b: &str) -> f32 {
    let width = |t: &str| ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(12.0), pal().text).size().x;
    width(a) + width(b) + 24.0 + 2.0 + 2.0 * ui.spacing().item_spacing.x
}

fn chip_fits(ui: &egui::Ui, a: &str, b: &str) -> bool {
    chip_width(ui, a, b) <= ui.available_width()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        window::restore(cc, settings.window);
        theme::set_palette(settings.theme.palette());
        theme::apply(&cc.egui_ctx);
        fonts::install(&cc.egui_ctx);
        let dir = Arc::new(RwLock::new(settings.resolved_data_dir()));
        let snap: Shared = Arc::new(RwLock::new(Snapshot::default()));
        let hist = history::SharedView::default();
        let shared_settings = Arc::new(RwLock::new(settings.clone()));
        let remote = remote::link::Remote::default();
        data::spawn_loader(dir.clone(), snap.clone(), hist.clone(), shared_settings.clone(), remote.clone(), cc.egui_ctx.clone());
        discord::spawn(snap.clone(), shared_settings.clone());
        let dir_edit = settings.data_dir.clone();
        let save_edit = settings.save_path.clone();
        let game_edit = settings.game_dir.clone();
        let server_edit = pages::server::Edit::of(&settings.server);
        let discord_edit = pages::discord::Edit::of(&settings.discord);
        let updater = update::Updater::default();
        if settings.check_updates {
            updater.check(&cc.egui_ctx);
        }
        Self { settings, page: Page::Farm, snap, dir, dir_edit, save_edit, game_edit, server_edit, remote, discord_edit, hist, money_start: None, epoch: 0, contracts: Default::default(), alerts_state: Default::default(), fields: Default::default(), todo: Default::default(), storage: Default::default(), vehicles: Default::default(), productions: Default::default(), animals: Default::default(), market: Default::default(), finances: Default::default(), map: Default::default(), search: Default::default(), map_left: None, shared_settings, settings_unsaved: false, db: None, db_key: String::new(), db_tried: None, updater }
    }

    /// Sauvegarde lâchée sur la fenêtre. Seulement quand la source est « sauvegarde » : elle se choisit dans les Paramètres.
    fn accept_dropped_save(&mut self, ctx: &egui::Context) {
        if self.settings.source != Source::Save {
            return;
        }
        let (hovering, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.first().map(|f| f.path().to_path_buf())));
        if hovering {
            pages::source::drop_overlay(ctx, self.settings.lang);
        }
        if let Some(path) = dropped {
            self.settings.save_path = path.display().to_string();
            self.save_edit = self.settings.save_path.clone();
            self.commit_settings(ctx);
        }
    }

    /// Applique les réglages tout de suite ; le fichier est écrit quand le bouton de la souris est relâché (voir la fin de `ui`).
    fn commit_settings(&mut self, ctx: &egui::Context) {
        self.settings_unsaved = true;
        *self.shared_settings.write().unwrap() = self.settings.clone();
        // le thème change tout de suite, sans redémarrage
        let palette = self.settings.theme.palette();
        if palette != theme::pal() {
            theme::set_palette(palette);
            theme::apply(ctx);
            ctx.request_repaint();
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.settings.lang;
        let mut changed = false;
        if update::Updater::enabled() {
            let (toggled, action) = pages::updates::show(ui, lang, env!("CARGO_PKG_VERSION"), self.updater.state(), &mut self.settings.check_updates);
            changed |= toggled;
            match action {
                Some(pages::updates::Action::Check) => self.updater.check(ui.ctx()),
                Some(pages::updates::Action::Install(v)) => self.updater.install(ui.ctx(), v),
                None => {}
            }
            ui.add_space(16.0);
        }
        changed |= pages::source::settings_card(ui, lang, &mut self.settings, &mut self.save_edit, &mut self.game_edit, &mut self.server_edit, snap.save.as_deref());
        ui.add_space(16.0);
        let shown_dir = self.dir.read().unwrap().display().to_string();
        let (general, new_dir) = general_card(ui, lang, &mut self.settings, &mut self.dir_edit, shown_dir);
        changed |= general;
        if new_dir {
            *self.dir.write().unwrap() = self.settings.resolved_data_dir();
        }
        ui.add_space(16.0);
        changed |= pages::discord::show(ui, lang, &mut self.settings.discord, &mut self.discord_edit, snap);
        ui.add_space(16.0);
        changed |= pages::appearance::show(ui, lang, &mut self.settings.theme);
        ui.add_space(16.0);
        match &snap.save {
            Some(save) => pages::source::diagnostic(ui, snap, lang, save, env!("CARGO_PKG_VERSION")),
            None => pages::diagnostic::show(ui, snap, lang, env!("CARGO_PKG_VERSION")),
        }
        if changed {
            self.commit_settings(ui.ctx());
        }
        // après les réglages : une demande vise le serveur qu'ils désignent
        for order in self.server_edit.orders.drain(..) {
            self.remote.send(order);
        }
    }
}

/// Carte des réglages généraux : plein écran, langue, unités, dossier du mod. Renvoie (réglage modifié, dossier modifié).
fn general_card(ui: &mut egui::Ui, lang: Lang, settings: &mut Settings, dir_edit: &mut String, shown_dir: String) -> (bool, bool) {
    let (mut changed, mut new_dir) = (false, false);
    theme::card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let mut fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        if theme::checkbox(ui, &mut fullscreen, tr(lang, "app.fullscreen")).changed() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
        }
        ui.add_space(10.0);
        ui.label(RichText::new(tr(lang, "settings.language")).strong());
        theme::segmented(ui, |ui| {
            for l in Lang::ALL {
                changed |= choice(ui, &mut settings.lang, l, tr(l, "lang.name")).changed();
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(tr(lang, "settings.qty")).strong());
        theme::segmented(ui, |ui| {
            changed |= choice(ui, &mut settings.qty, QtyMode::Auto, tr(lang, "qty.auto")).changed();
            changed |= choice(ui, &mut settings.qty, QtyMode::Liters, tr(lang, "qty.liters")).changed();
            changed |= choice(ui, &mut settings.qty, QtyMode::Tonnes, tr(lang, "qty.tonnes")).changed();
        });
        ui.add_space(10.0);
        ui.label(RichText::new(tr(lang, "settings.price")).strong());
        theme::segmented(ui, |ui| {
            changed |= choice(ui, &mut settings.price, PriceMode::Auto, tr(lang, "qty.auto")).changed();
            changed |= choice(ui, &mut settings.price, PriceMode::Per1000L, tr(lang, "price.1000l")).changed();
            changed |= choice(ui, &mut settings.price, PriceMode::PerTonne, tr(lang, "price.tonne")).changed();
            changed |= choice(ui, &mut settings.price, PriceMode::Per100Kg, tr(lang, "price.100kg")).changed();
        });
        if settings.source != Source::Mod {
            return; // le dossier du mod ne sert pas
        }
        ui.add_space(10.0);
        ui.label(RichText::new(tr(lang, "settings.dir")).strong());
        let resp = theme::text_input(ui, dir_edit, "", f32::INFINITY);
        if resp.lost_focus() && *dir_edit != settings.data_dir {
            settings.data_dir = dir_edit.clone();
            changed = true;
            new_dir = true;
        }
        ui.label(muted(tr(lang, "settings.dir_hint")));
        ui.label(muted(shown_dir));
    });
    (changed, new_dir)
}

/// La fenêtre autour d'un écran : barre latérale, barre du haut, zone centrale défilante. `notes` = avertissements au-dessus du
/// contenu, hors du défilement. L'écran affiché est celui choisi dans la barre latérale (`page`).
fn shell(ui: &mut egui::Ui, lang: Lang, page: &mut Page, snap: &Snapshot, alert_count: usize, update: Option<&str>, notes: impl FnOnce(&mut egui::Ui), content: impl FnOnce(&mut egui::Ui, Page)) {
    layout::begin(ui.ctx());
    // deux identifiants : egui retient la largeur d'un panneau, et elle change ici d'un coup
    let (id, width, inset) = if layout::compact_sidebar(ui.ctx()) { ("sidebar_icons", 60.0, egui::Margin::symmetric(8, 12)) } else { ("sidebar", 220.0, egui::Margin::same(12)) };
    egui::Panel::left(id).exact_size(width).frame(egui::Frame::new().fill(pal().panel).inner_margin(inset)).show(ui, |ui| {
        sidebar(ui, lang, page, snap, alert_count, update);
    });
    let side = layout::page_margin(ui.ctx());
    let over = if ui.ctx().content_rect().height() < 450.0 { 8 } else { 16 };
    egui::Panel::top("topbar").frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::symmetric(side, over))).show(ui, |ui| {
        topbar(ui, lang, *page, snap);
    });
    egui::CentralPanel::default().frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::symmetric(side, 6))).show(ui, |ui| {
        notes(ui);
        // un défilement par écran : en changer ne laisse pas au milieu du suivant
        egui::ScrollArea::vertical().id_salt(*page as u8).auto_shrink([false, false]).show(ui, |ui| content(ui, *page));
    });
}

/// Bouton « plein écran » de la barre du haut, à la hauteur des pastilles voisines ; en plein écran il sert à en sortir.
fn screen_button(ui: &mut egui::Ui, lang: Lang, fullscreen: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 30.0), egui::Sense::click());
    let hovered = resp.hovered();
    ui.painter().rect(rect, CornerRadius::same(8), if hovered { pal().hover } else { pal().panel }, Stroke::new(1.0, pal().border), egui::StrokeKind::Inside);
    icons::paint(ui, rect.center(), if fullscreen { icons::MINIMIZE } else { icons::MONITOR }, 16.0, if hovered { pal().accent } else { pal().text });
    let tip = tr(lang, if fullscreen { "app.fullscreen_exit" } else { "app.fullscreen_enter" });
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn chip(ui: &mut egui::Ui, a: &str, b: &str, accent: bool) {
    egui::Frame::new()
        .fill(pal().panel)
        .stroke(Stroke::new(1.0, pal().border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(muted(a));
                ui.label(RichText::new(b).size(12.0).strong().color(if accent { pal().accent } else { pal().text }));
            });
        });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // le fond de la carte pèse ~30 Mo : on le libère 30 s après avoir quitté l'écran Carte (relu en revenant)
        if self.page == Page::Map {
            self.map_left = None;
        } else if self.map_left.get_or_insert_with(std::time::Instant::now).elapsed() > std::time::Duration::from_secs(30) {
            self.map.release_texture();
        }
        let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        if ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F11)) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
        // pas aux premières images : la position et l'état retrouvés ne sont pas encore appliqués
        if ui.ctx().cumulative_frame_nr() > 3 {
            if let Some(place) = window::capture(_frame, fullscreen, self.settings.window) {
                self.settings.window = Some(place);
            }
        }
        self.accept_dropped_save(&ui.ctx().clone());
        // l'installeur de la mise à jour est lancé : il attend que l'application soit fermée
        if self.updater.state() == update::State::Launched {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let snap: Snapshot = self.snap.read().unwrap().clone();
        let lang = self.settings.lang;
        let zoom = ui.ctx().zoom_factor();
        if !UI_ZOOM.contains(&zoom) {
            ui.ctx().set_zoom_factor(zoom.clamp(*UI_ZOOM.start(), *UI_ZOOM.end()));
        }
        // un `Arc` : l'historique n'est pas recopié à chaque image
        let hist: Arc<history::HistoryView> = self.hist.read().unwrap().clone();
        // une autre sauvegarde (ou la même rechargée) a pris la place : l'argent de départ, les sélections et les filtres de la précédente n'ont plus de sens
        if snap.epoch != self.epoch {
            self.epoch = snap.epoch;
            self.money_start = None;
            self.contracts = Default::default();
            self.alerts_state = Default::default();
            self.fields = Default::default();
            self.todo = Default::default();
            self.storage = Default::default();
            self.vehicles = Default::default();
            self.productions = Default::default();
            self.animals = Default::default();
            self.market = Default::default();
            self.finances = Default::default();
        }
        if self.money_start.is_none() {
            // absent pour un joueur sans ferme (multijoueur) : on attend d'avoir un vrai montant
            self.money_start = snap.data("farm").get("money").and_then(serde_json::Value::as_f64);
        }
        // connexion à la base de la sauvegarde en cours (pour « marquer comme lu ») ; retenue seulement si elle s'ouvre
        if hist.save_key != self.db_key {
            self.db = None;
            self.db_key.clear();
            if !hist.save_key.is_empty() && self.db_tried.map_or(true, |t| t.elapsed() > std::time::Duration::from_secs(5)) {
                match history::History::open(&hist.save_key) {
                    Ok(db) => {
                        self.db = Some(db);
                        self.db_key = hist.save_key.clone();
                        self.db_tried = None;
                    }
                    Err(_) => self.db_tried = Some(std::time::Instant::now()),
                }
            }
        }

        let update = match self.updater.state() {
            update::State::Available(v) => Some(update::show_version(v)),
            _ => None,
        };
        let mut page = self.page;
        let mut action = pages::alerts::AlertsAction::default();
        let mut fields_action = pages::fields::FieldsAction::default();
        let mut animals_action = pages::animals::AnimalsAction::default();
        let mut productions_action = pages::productions::ProductionsAction::default();
        let mut map_action = pages::map::MapAction::default();
        let mut farm_go: Option<(&'static str, String)> = None;
        let mut todo_go: Option<(&'static str, String)> = None;
        let mut source_go: Option<pages::source::Go> = None;
        let notes = |ui: &mut egui::Ui| {
            if let Some(p) = &hist.problem {
                ui.add(egui::Label::new(RichText::new(p.text(lang)).size(12.5).strong().color(pal().red)).wrap());
                ui.add_space(6.0);
            }
            if let Some(text) = snap.save.as_ref().and_then(|save| pages::source::kept_text(lang, save)) {
                ui.add(egui::Label::new(RichText::new(text).size(12.5).color(pal().orange)).wrap());
                ui.add_space(6.0);
            }
        };
        shell(ui, lang, &mut page, &snap, hist.unread, update.as_deref(), notes, |ui, page| {
            match page {
                page if page != Page::Settings && snap.save.as_ref().is_some_and(|save| save.status() != save::Status::Ready) => {
                    source_go = pages::source::waiting(ui, lang, snap.save.as_ref().unwrap());
                }
                page if snap.save.is_some() && !matches!(page, Page::Farm | Page::Finances | Page::Vehicles | Page::Animals | Page::Settings) => pages::source::not_read(ui, lang, page_name(lang, page)),
                Page::Farm => farm_go = pages::farm::show(ui, &snap, lang, &self.settings.rules, &hist.current, &hist, self.money_start),
                Page::Todo => todo_go = pages::todo::show(ui, &snap, lang, &self.settings, &hist, &mut self.todo),
                Page::Contracts => pages::contracts::show(ui, &snap, lang, &mut self.contracts),
                Page::Fields => fields_action = pages::fields::show(ui, &snap, lang, &self.settings, &hist, &mut self.fields),
                Page::Vehicles => pages::vehicles::show(ui, &snap, lang, &hist, &mut self.vehicles),
                Page::Productions => productions_action = pages::productions::show(ui, &snap, lang, &self.settings, &hist, &mut self.productions),
                Page::Animals => animals_action = pages::animals::show(ui, &snap, lang, &self.settings, &hist, &mut self.animals),
                Page::Map => map_action = pages::map::show(ui, &snap, lang, &self.settings, &hist.ignored, &mut self.map),
                Page::Market => pages::market::show(ui, &snap, lang, &self.settings, &hist, &mut self.market),
                Page::Finances => pages::finances::show(ui, &snap, lang, &hist, &mut self.finances),
                Page::Storage => pages::storage::show(ui, &snap, lang, &self.settings, &hist, &mut self.storage),
                Page::Alerts => action = pages::alerts::show(ui, &hist, &mut self.settings, &mut self.alerts_state),
                Page::Settings => self.settings_page(ui, &snap),
                _ => {
                    ui.label(muted(tr(lang, "coming")));
                }
            }
        });
        self.page = page;

        // recherche globale (Ctrl+K)
        let search_pages: Vec<(&'static str, &str)> = NAV.iter().map(|(_, key, _)| (*key, tr(lang, key))).chain(std::iter::once(("nav.settings", tr(lang, "nav.settings")))).collect();
        let search_go: Option<(&'static str, String)> = match search::show(ui.ctx(), &mut self.search, &snap, lang, &search_pages) {
            Some(h) if h.cat == "page" => {
                let page = NAV.iter().find(|(_, key, _)| *key == h.id).map(|(p, _, _)| *p).or(if h.id == "nav.settings" { Some(Page::Settings) } else { None });
                if let Some(p) = page {
                    self.page = p;
                }
                None
            }
            Some(h) => Some((h.cat, h.id)),
            None => None,
        };

        match (source_go, snap.save.as_ref().and_then(|save| save.info.as_ref())) {
            (Some(pages::source::Go::Settings), _) => self.page = Page::Settings,
            (Some(pages::source::Go::Farm(id)), Some(info)) => {
                self.settings.save_farms.insert(info.id.clone(), id);
                self.commit_settings(ui.ctx());
            }
            _ => {}
        }
        drop(hist); // les demandes ci-dessous modifient la vue : sans ça, elle serait recopiée
        if action.test_toast {
            notify::toast(tr(lang, "app.test_toast_title"), tr(lang, "app.test_toast_body"));
        }
        if action.settings_changed {
            self.commit_settings(ui.ctx());
        }
        if action.mark_all || !action.mark_read.is_empty() {
            if let Some(db) = &self.db {
                if action.mark_all {
                    let _ = db.mark_all_read();
                }
                for id in &action.mark_read {
                    let _ = db.mark_read(*id);
                }
            }
            history::edit(&self.hist, |h| h.dirty = true);
        }
        if action.snooze.is_some() || action.unsnooze.is_some() {
            if let Some(db) = &self.db {
                if let Some((key, kind, subject, value, days)) = &action.snooze {
                    let today = self.hist.read().unwrap().game_day;
                    let _ = db.snooze(key, kind, subject, *value, today + days);
                }
                if let Some(key) = &action.unsnooze {
                    let _ = db.unsnooze(key);
                }
            }
            history::edit(&self.hist, |h| h.dirty = true);
        }
        if let Some((key, on)) = animals_action.mute {
            if let Some(db) = &self.db {
                let _ = db.set_ignored(&key, on);
            }
            history::edit(&self.hist, |h| h.dirty = true);
        }
        if let Some((key, on)) = productions_action.mute {
            if let Some(db) = &self.db {
                let _ = db.set_ignored(&key, on);
            }
            history::edit(&self.hist, |h| h.dirty = true);
        }
        if let Some((key, pct)) = productions_action.threshold {
            if let Some(db) = &self.db {
                let _ = db.set_prod_threshold(&key, pct);
            }
            // la valeur affichée vient de cette copie : on la met à jour tout de suite (le thread de données ne la relit que sous ~1 s), sinon un glissement « recolle » à l'ancienne valeur
            history::edit(&self.hist, |h| {
                match pct {
                    Some(p) => h.prod_thr.insert(key, p),
                    None => h.prod_thr.remove(&key),
                };
                h.dirty = true;
            });
        }
        if let Some((field, on)) = fields_action.set_pasture {
            if let Some(db) = &self.db {
                let _ = db.set_ignored(&field, on);
            }
            history::edit(&self.hist, |h| h.dirty = true);
        }
        let go = action.go.or(map_action.go).or(todo_go).or(search_go).or(farm_go);
        if let Some((cat, obj)) = go {
            if matches!(cat, "fields" | "animals" | "contracts" | "machines") {
                layout::reveal_detail(ui.ctx());
            }
            match cat {
                "fields" => {
                    self.fields.selected = Some(obj);
                    self.fields.filter = pages::fields::Filter::All;
                }
                "animals" => self.animals.selected = Some(obj),
                "contracts" => self.contracts.selected = Some(obj),
                "machines" => {
                    self.vehicles.selected = Some(obj);
                    self.vehicles.reveal = true;
                }
                _ => {}
            }
            self.page = match cat {
                "fields" => Page::Fields,
                "animals" => Page::Animals,
                "machines" => Page::Vehicles,
                "contracts" => Page::Contracts,
                "storage" => Page::Storage,
                "finances" => Page::Finances,
                "productions" => Page::Productions,
                "market" => Page::Market,
                _ => self.page,
            };
        }
        // réglages : une seule écriture à la fin d'un glissement, pas une par cran
        if self.settings_unsaved && !ui.ctx().input(|i| i.pointer.any_down()) {
            self.settings_unsaved = false;
            self.settings.save();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // toujours : la place de la fenêtre n'est écrite qu'ici, pas à chaque pixel d'un déplacement
        self.settings.save();
    }
}

fn main() -> eframe::Result {
    // appels de l'installeur (langue choisie, pose ou retrait du mod), sans ouvrir de fenêtre
    if let Some(code) = settings::cli(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    if let Some(code) = modinstall::cli(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]).with_min_inner_size([900.0, 600.0]).with_title("Almanach");
    if let Some(icon) = brand::window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("Almanach", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
