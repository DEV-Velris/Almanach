//! Source « serveur » de la carte « Source des données » : adresse, mot de passe, clé à vérifier, choix de la sauvegarde.
use crate::i18n::{tr, trf};
use crate::layout;
use crate::pages::diagnostic::ago;
use crate::pages::source::{save_table, Row};
use crate::remote::link::{Order, ServerView, Step};
use crate::remote::{split_host, tidy_folder, Trouble};
use crate::save::show_date;
use crate::secret::{self, Password, MAX_PASSWORD};
use crate::settings::{Lang, Protocol, Server, Settings};
use crate::theme::*;
use eframe::egui::{self, RichText};

/// Saisie en cours : rien n'est tenté tant que le joueur n'a pas cliqué sur « Se connecter ».
#[derive(Default)]
pub struct Edit {
    pub server: Server,
    pub port: String,
    pub password: Password,
    /// clé du texte qui dit ce qui ne va pas dans la saisie
    pub mistake: Option<&'static str>,
    /// demandes à transmettre une fois les réglages appliqués
    pub orders: Vec<Order>,
}

impl Edit {
    pub fn of(server: &Server) -> Self {
        Self { server: server.clone(), port: if server.port == 0 { String::new() } else { server.port.to_string() }, ..Default::default() }
    }

    /// La saisie mise au propre, ou la clé du texte qui dit ce qui ne va pas.
    fn checked(&self) -> Result<Server, &'static str> {
        let (host, with_host) = split_host(&self.server.host);
        let port = match self.port.trim() {
            "" => with_host.unwrap_or(0),
            text => text.parse().ok().filter(|p| *p > 0).ok_or("server.bad_port")?,
        };
        let server = Server { host, port, user: self.server.user.trim().into(), folder: tidy_folder(&self.server.folder), slot: 0, ..self.server.clone() };
        server.mistake().map_or(Ok(server), Err)
    }

    /// « Se connecter ». Vrai si les réglages changent.
    pub fn connect(&mut self, settings: &mut Settings) -> bool {
        let mut server = match self.checked() {
            Ok(server) => server,
            Err(mistake) => {
                self.mistake = Some(mistake);
                return false;
            }
        };
        self.mistake = None;
        let old = &settings.server;
        if server.identity() == old.identity() {
            server.slot = old.slot;
        }
        if old.ready() && server.target() != old.target() {
            secret::forget(&old.target()); // un seul serveur à la fois : rien ne reste derrière
            self.orders.push(Order::Forget);
        }
        // un mot de passe déjà saisi peut encore attendre d'être accepté : la case vaut pour lui aussi
        match server.remember {
            true => secret::allow(&server.target()),
            false => secret::forget(&server.target()),
        }
        let password = std::mem::take(&mut self.password);
        self.orders.push(match password.is_empty() {
            true => Order::Refresh,
            false => Order::Connect { target: server.target(), password },
        });
        // l'adresse telle qu'elle a été comprise
        *self = Self { orders: std::mem::take(&mut self.orders), ..Self::of(&server) };
        settings.server = server;
        true
    }

    /// Mot de passe, clé acceptée, adresse : tout ce qu'Almanach sait du serveur. L'historique reste.
    pub fn forget(&mut self, settings: &mut Settings) {
        if settings.server.ready() {
            secret::forget(&settings.server.target());
            settings.server_keys.remove(&settings.server.key_id());
        }
        settings.server = Server::default();
        *self = Self { orders: vec![Order::Forget], ..Self::default() };
    }
}

/// « Retenir » décoché : ce qui était retenu disparaît tout de suite, et une connexion en cours n'écrira rien.
pub fn stop_remembering(settings: &mut Settings) {
    secret::forget(&settings.server.target());
    settings.server.remember = false;
}

fn wrapped(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).wrap());
}

fn note(ui: &mut egui::Ui, text: impl Into<String>, color: egui::Color32) {
    wrapped(ui, RichText::new(text).size(12.5).color(color));
}

fn field(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    ui.label(RichText::new(label).strong());
    add(ui)
}

/// Où en est la connexion, en une phrase.
pub fn headline(lang: Lang, view: &ServerView) -> String {
    match (&view.trouble, view.step) {
        (Some(trouble), _) => trouble.text(lang),
        (None, Step::NoAddress) => tr(lang, "server.step_address").into(),
        (None, Step::NeedPassword) => tr(lang, "server.step_password").into(),
        (None, Step::ChooseSave) => tr(lang, "server.step_choose").into(),
        (None, Step::Following) => tr(lang, "server.step_following").into(),
        (None, _) => tr(lang, "server.step_connecting").into(),
    }
}

/// La partie « serveur » de la carte. Renvoie true si un réglage change ; les demandes sont dans `edit.orders`.
pub fn show(ui: &mut egui::Ui, lang: Lang, settings: &mut Settings, edit: &mut Edit, view: Option<&ServerView>) -> bool {
    let mut changed = false;
    wrapped(ui, muted(tr(lang, "server.hint")));
    ui.add_space(10.0);
    ui.label(RichText::new(tr(lang, "server.protocol")).strong());
    segmented(ui, |ui| {
        for p in Protocol::ALL {
            let _ = choice(ui, &mut edit.server.protocol, p, p.name());
        }
    });
    match edit.server.protocol {
        Protocol::Sftp => wrapped(ui, muted(tr(lang, "server.sftp_hint"))),
        Protocol::Ftps => wrapped(ui, muted(tr(lang, "server.ftps_hint"))),
        Protocol::Ftp => note(ui, tr(lang, "server.ftp_warning"), pal().orange),
    }
    ui.add_space(8.0);
    let default_port = edit.server.protocol.default_port().to_string();
    layout::panes(ui, &[3.0, 1.0], 420.0, |i, ui, _| {
        match i {
            0 => field(ui, tr(lang, "server.host"), |ui| text_input(ui, &mut edit.server.host, tr(lang, "server.host_hint"), f32::INFINITY)),
            _ => field(ui, tr(lang, "server.port"), |ui| text_input(ui, &mut edit.port, &default_port, f32::INFINITY)),
        };
    });
    ui.add_space(6.0);
    let known = settings.server.ready() && edit.checked().is_ok_and(|s| s.target() == settings.server.target());
    let accepted = known && view.is_some_and(|v| v.checked.is_some());
    let mut entered = false;
    layout::panes(ui, &[1.0, 1.0], 420.0, |i, ui, _| {
        if i == 0 {
            field(ui, tr(lang, "server.user"), |ui| text_input(ui, &mut edit.server.user, "", f32::INFINITY));
            return;
        }
        let hint = if accepted { tr(lang, "server.password_known") } else { "" };
        // en octets, une lettre en prend quatre au plus
        let resp = field(ui, tr(lang, "server.password"), |ui| password_input(ui, edit.password.edit(), hint, MAX_PASSWORD / 4));
        entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // le champ garde les textes précédents pour « Annuler » : pas pour un mot de passe
        if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), resp.id) {
            state.clear_undoer();
            state.store(ui.ctx(), resp.id);
        }
    });
    ui.add_space(6.0);
    field(ui, tr(lang, "server.folder"), |ui| text_input(ui, &mut edit.server.folder, tr(lang, "server.folder_placeholder"), f32::INFINITY));
    wrapped(ui, muted(tr(lang, "server.folder_hint")));
    ui.add_space(6.0);
    if checkbox(ui, &mut edit.server.remember, tr(lang, "server.remember")).changed() && known && !edit.server.remember {
        stop_remembering(settings);
        changed = true;
    }
    wrapped(ui, muted(tr(lang, "server.remember_hint")));
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, tr(lang, "server.connect")).clicked() || entered {
            changed |= edit.connect(settings);
        }
        if settings.server.ready() {
            if view.is_some_and(|v| !matches!(v.step, Step::NoAddress | Step::NeedPassword | Step::AskKey)) && button(ui, tr(lang, "server.refresh")).clicked() {
                edit.orders.push(Order::Refresh);
            }
            if button(ui, tr(lang, "server.forget")).clicked() {
                edit.forget(settings);
                changed = true;
            }
        }
    });
    if let Some(mistake) = edit.mistake {
        note(ui, tr(lang, mistake), pal().red);
    }
    let Some(view) = view.filter(|v| v.step != Step::NoAddress) else { return changed };
    ui.add_space(10.0);
    changed |= state(ui, lang, settings, view);
    if !view.saves.is_empty() {
        ui.add_space(10.0);
        ui.label(RichText::new(tr(lang, "server.saves")).strong());
        let rows: Vec<Row> = view.saves.iter().map(|s| Row { key: s.slot.to_string(), index: s.slot, name: &s.name, map: &s.map, date: when(lang, s) }).collect();
        if let Some(slot) = save_table(ui, lang, &rows, &settings.server.slot.to_string()).and_then(|key| key.parse().ok()) {
            changed |= slot != settings.server.slot;
            settings.server.slot = slot;
        }
    }
    changed
}

/// De quand date une sauvegarde : l'heure du serveur, sinon la date écrite par le jeu.
fn when(lang: Lang, save: &crate::remote::link::Found) -> String {
    match save.modified.and_then(|m| m.elapsed().ok()) {
        Some(age) => trf(lang, "server.age", &[("age", &ago(lang, age.as_secs()))]),
        None => show_date(lang, &save.date),
    }
}

/// L'état de la connexion, et la clé à vérifier la première fois. Vrai si le joueur vient de l'accepter.
fn state(ui: &mut egui::Ui, lang: Lang, settings: &mut Settings, view: &ServerView) -> bool {
    let mut accepted = false;
    let color = match (&view.trouble, view.step) {
        (Some(Trouble::NewKey(_)), _) => pal().orange,
        (Some(_), Step::Retrying | Step::Connecting) => pal().orange,
        (Some(_), _) => pal().red,
        (None, Step::Following) => pal().green,
        (None, Step::NeedPassword | Step::ChooseSave) => pal().orange,
        (None, _) => pal().muted,
    };
    note(ui, headline(lang, view), color);
    match &view.trouble {
        Some(Trouble::NewKey(print)) => {
            ui.add_space(4.0);
            wrapped(ui, RichText::new(print).size(12.5).monospace().color(pal().text));
            wrapped(ui, muted(tr(lang, "server.key_hint")));
            ui.add_space(4.0);
            if button(ui, tr(lang, "server.key_accept")).clicked() {
                settings.server_keys.insert(settings.server.key_id(), print.clone());
                accepted = true;
            }
        }
        Some(Trouble::ChangedKey(print)) => {
            wrapped(ui, muted(trf(lang, "server.key_received", &[("print", print)])));
        }
        Some(_) if view.step == Step::Retrying => wrapped(ui, muted(tr(lang, "server.will_retry"))),
        _ => {}
    }
    if view.not_kept {
        note(ui, tr(lang, "server.not_kept"), pal().orange);
    }
    if let Some(age) = view.checked.and_then(|c| c.elapsed().ok()) {
        wrapped(ui, muted(trf(lang, "server.checked", &[("age", &ago(lang, age.as_secs()))])));
    }
    accepted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::vault;

    fn typed(host: &str, port: &str, password: &str) -> Edit {
        Edit { server: Server { host: host.into(), user: " joueur ".into(), folder: "\\profil//jeu/".into(), ..Default::default() }, port: port.into(), password: password.into(), ..Default::default() }
    }

    #[test]
    fn typing_is_cleaned_and_mistakes_are_named() {
        let ok = typed("SFTP://Serveur.Exemple:8822/", "", "x").checked().unwrap();
        assert_eq!((ok.host.as_str(), ok.port(), ok.user.as_str(), ok.folder.as_str()), ("serveur.exemple", 8822, "joueur", "/profil/jeu"));
        assert_eq!(typed("a:8822", "2022", "").checked().unwrap().port(), 2022, "le champ « port » l'emporte");
        assert_eq!(typed("::1", "", "").checked().unwrap().host, "::1");
        assert_eq!(typed("a", "0", "").checked().err(), Some("server.bad_port"));
        for host in ["", "a b", "a/b", "moi@a", "a\r\nDELE x"] {
            assert_eq!(typed(host, "", "").checked().err(), Some("server.bad_host"), "{host:?}");
        }
        let folder = |f: &str| Edit { server: Server { host: "a".into(), user: "u".into(), folder: f.into(), ..Default::default() }, ..Default::default() }.checked().err();
        assert_eq!((folder("a/../b"), folder("a\r\nDELE x"), folder("a..b")), (Some("server.bad_folder"), Some("server.bad_folder"), None));
    }

    /// Le mot de passe ne va que dans la demande, attaché à son serveur ; changer d'hôte oublie l'ancien ; « Oublier » ne laisse rien.
    #[test]
    fn a_password_follows_one_server_only() {
        let mut settings = Settings::default();
        let mut edit = typed("un.exemple", "", "secret-inventé");
        assert!(edit.connect(&mut settings) && edit.password.is_empty());
        let target = settings.server.target();
        assert!(matches!(&edit.orders[..], [Order::Connect { target: t, password }] if *t == target && password.expose() == "secret-inventé"));
        assert!(!format!("{:?}", edit.orders).contains("secret"));
        assert!(!serde_json::to_string(&settings).unwrap().contains("secret"));
        settings.server.slot = 3;
        vault::write(&target, "joueur", &"secret-inventé".into());

        edit.orders.clear();
        assert!(edit.connect(&mut settings), "même serveur, sans retaper le mot de passe");
        assert!(matches!(edit.orders[..], [Order::Refresh]) && settings.server.slot == 3 && vault::read(&target).is_some());

        edit.server.host = "deux.exemple".into();
        edit.connect(&mut settings);
        assert_eq!((settings.server.slot, vault::read(&target).is_none()), (0, true));

        let target = settings.server.target();
        vault::write(&target, "joueur", &"autre".into());
        settings.server_keys.insert(settings.server.key_id(), "SHA256:x".into());
        edit.forget(&mut settings);
        assert!(vault::read(&target).is_none() && settings.server_keys.is_empty() && settings.server == Server::default() && edit.server.host.is_empty());
    }
}
