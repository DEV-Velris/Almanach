//! Recherche globale (Ctrl+K) : un champ, une machine, un bâtiment d'animaux, un contrat, une usine ou un écran, en tapant quelques lettres.
//! La logique (`hits`) est pure et testée ; `show` dessine la fenêtre et rend l'élément choisi.

use crate::data::{b, f, list, s, Snapshot};
use crate::i18n::{fmt_dec, tr, trf};
use crate::layout;
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, Align2, CornerRadius, Key, Modifiers};

#[derive(Default)]
pub struct SearchState {
    pub open: bool,
    pub query: String,
    pub sel: usize,
}

/// Un résultat. `cat` suit les catégories de navigation de l'application (`fields`, `machines`, `animals`, `contracts`,
/// `productions`) ou `page` (écran entier, `id` = clé de la barre latérale, ex. `nav.finances`).
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub cat: &'static str,
    pub id: String,
    pub title: String,
    pub sub: String,
    rank: u8,
}

/// Minuscules et sans accents, pour comparer « ble » à « Blé ».
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' | 'ä' => 'a',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            '\u{a0}' | '\u{202f}' => ' ',
            c => c,
        })
        .collect()
}

fn cat_label(lang: Lang, cat: &str) -> &'static str {
    match cat {
        "fields" => tr(lang, "search.cat_field"),
        "machines" => tr(lang, "search.cat_machine"),
        "animals" => tr(lang, "search.cat_animals"),
        "contracts" => tr(lang, "search.cat_contract"),
        "productions" => tr(lang, "search.cat_factory"),
        "page" => tr(lang, "search.cat_screen"),
        _ => "",
    }
}

/// Résultats pour `query` : tous les mots tapés doivent se retrouver dans le titre ou le détail (sans accent ni casse).
/// Un numéro exact de champ passe devant. Au plus `max` résultats, groupés par pertinence puis par type.
pub fn hits(snap: &Snapshot, lang: Lang, pages: &[(&'static str, &str)], query: &str, max: usize) -> Vec<Hit> {
    let q = fold(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut out: Vec<Hit> = Vec::new();
    let mut push = |cat: &'static str, id: String, title: String, sub: String, base: u8| {
        // l'identifiant ne compte que pour un champ (son numéro) : les autres sont des empreintes illisibles qui feraient des faux résultats
        let hay = fold(&if cat == "fields" { format!("{title} {sub} {id}") } else { format!("{title} {sub}") });
        if !words.iter().all(|w| hay.contains(w)) {
            return;
        }
        // numéro de champ exact, ou titre qui commence par le texte tapé : en tête
        let exact = (cat == "fields" && fold(&id) == q) || fold(&title).starts_with(&q);
        out.push(Hit { cat, id, title, sub, rank: if exact { 0 } else { base } });
    };

    for v in snap.fields() {
        let area = v.get("areaHa").and_then(serde_json::Value::as_f64).map(|ha| format!("{} ha", fmt_dec(lang, ha, 1)));
        let crop = Some(s(v, "cropTitle").to_string()).filter(|c| !c.is_empty());
        push(
            "fields",
            s(v, "id").to_string(),
            trf(lang, "search.field_title", &[("id", &s(v, "id"))]),
            crop.into_iter().chain(area).collect::<Vec<_>>().join(" · "),
            2,
        );
    }
    for v in list(snap.data("vehicles")) {
        let title = crate::pages::vehicles::title(lang, v);
        let name = if title.is_empty() { s(v, "name").to_string() } else { title };
        push("machines", s(v, "id").to_string(), name, crate::pages::vehicles::category_label(lang, s(v, "category")), 3);
    }
    for v in list(snap.data("husbandries")) {
        let kind = if snap.save.is_some() { crate::pages::animals::building_label(lang, v) } else { s(v, "animalType").to_string() };
        push("animals", s(v, "id").to_string(), s(v, "name").to_string(), kind, 3);
    }
    for v in list(snap.data("contracts")) {
        if !b(v, "finished") {
            let field = f(v, "field") as i64;
            push("contracts", s(v, "id").to_string(), s(v, "title").to_string(), if field > 0 { trf(lang, "search.contract_field", &[("n", &field)]) } else { String::new() }, 3);
        }
    }
    for v in list(snap.data("productions")) {
        push("productions", s(v, "id").to_string(), s(v, "name").to_string(), String::new(), 3);
    }
    for (key, label) in pages {
        push("page", key.to_string(), label.to_string(), String::new(), 4);
    }
    out.sort_by(|a, b| a.rank.cmp(&b.rank));
    out.truncate(max);
    out
}

/// Dessine la fenêtre de recherche (Ctrl+K pour l'ouvrir ou la fermer, Échap pour fermer, flèches + Entrée ou clic pour choisir).
/// Rend le résultat choisi, s'il y en a un.
pub fn show(ctx: &egui::Context, st: &mut SearchState, snap: &Snapshot, lang: Lang, pages: &[(&'static str, &str)]) -> Option<Hit> {
    if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
        st.open = !st.open;
        st.query.clear();
        st.sel = 0;
    }
    if !st.open {
        return None;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        st.open = false;
        return None;
    }
    let results = hits(snap, lang, pages, &st.query, 10);
    let n = results.len();
    let before = st.sel;
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) && n > 0 {
        st.sel = (st.sel + 1) % n;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) && n > 0 {
        st.sel = (st.sel + n - 1) % n;
    }
    st.sel = st.sel.min(n.saturating_sub(1));
    let mut chosen: Option<Hit> = None;
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        chosen = results.get(st.sel).cloned();
    }

    // petite fenêtre : la recherche s'y réduit, et ses résultats défilent
    let screen = ctx.content_rect();
    let width = 560.0f32.min(screen.width() - 52.0);
    let top = if screen.height() < 560.0 { 12.0 } else { 90.0 };
    let list_h = screen.height() - top - 110.0;
    let moved = before != st.sel;
    egui::Area::new(egui::Id::new("global_search")).order(egui::Order::Foreground).anchor(Align2::CENTER_TOP, [0.0, top]).show(ctx, |ui| {
        egui::Frame::new()
            .fill(pal().panel)
            .stroke(egui::Stroke::new(1.0, alpha(pal().text, 26)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(width);
                let resp = text_input(ui, &mut st.query, tr(lang, "search.placeholder"), f32::INFINITY);
                resp.request_focus();
                if resp.changed() {
                    st.sel = 0;
                }
                ui.add_space(6.0);
                if snap.save.is_some() {
                    // seuls les machines, les élevages et les écrans se trouvent : ne pas laisser croire que le champ n'existe pas
                    ui.label(muted(tr(lang, "source.search_note")));
                } else if st.query.trim().is_empty() {
                    ui.label(muted(tr(lang, "search.help")));
                } else if results.is_empty() {
                    ui.label(muted(tr(lang, "search.none")));
                }
                let mut list = |ui: &mut egui::Ui| for (i, h) in results.iter().enumerate() {
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
                    if i == st.sel && moved {
                        ui.scroll_to_rect(rect, None);
                    }
                    if i == st.sel {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), pal().accent.gamma_multiply(0.18));
                    } else if r.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), pal().hover);
                    }
                    let mid = rect.center().y;
                    ui.painter().text(egui::pos2(rect.min.x + 8.0, mid), Align2::LEFT_CENTER, cat_label(lang, h.cat), egui::FontId::proportional(11.0), pal().muted);
                    // le détail s'abrège d'abord (au tiers de la ligne au moins), puis le titre
                    let room = rect.width() - 86.0 - 8.0;
                    let title_w = layout::elided(ui, &h.title, 13.0, pal().text, f32::INFINITY).size().x;
                    let sub = layout::elided(ui, &h.sub, 11.5, pal().muted, (room - title_w - 12.0).max(room / 3.0));
                    let gap = if h.sub.is_empty() { 0.0 } else { 12.0 };
                    let title = layout::elided(ui, &h.title, 13.0, pal().text, room - sub.size().x - gap);
                    ui.painter().galley(egui::pos2(rect.min.x + 86.0, mid - title.size().y / 2.0), title, pal().text);
                    if !h.sub.is_empty() {
                        ui.painter().galley(egui::pos2(rect.max.x - 8.0 - sub.size().x, mid - sub.size().y / 2.0), sub, pal().muted);
                    }
                    if r.clicked() {
                        chosen = Some(h.clone());
                    }
                    if r.hovered() && ui.input(|i| i.pointer.delta().length() > 0.0) {
                        st.sel = i;
                    }
                };
                if n as f32 * 31.0 > list_h {
                    egui::ScrollArea::vertical().max_height(list_h.max(60.0)).show(ui, list);
                } else {
                    list(ui);
                }
            });
    });
    if chosen.is_some() {
        st.open = false;
        st.query.clear();
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn snap() -> Snapshot {
        let mut snap = Snapshot::default();
        for (name, data) in [
            ("fields", serde_json::json!([{"id": "39", "cropTitle": "Blé de printemps", "areaHa": 2.5}, {"id": "390", "cropTitle": "", "areaHa": 1.0}, {"id": "6", "cropTitle": "Herbe", "areaHa": 3.0}])),
            ("vehicles", serde_json::json!([{"id": "v1", "fullName": "Valtra S 416", "category": "TRACTORSL"}, {"id": "v2", "fullName": "Albutt Fourche à bois", "category": "FRONTLOADERTOOLS"}])),
            ("husbandries", serde_json::json!([{"id": "h1", "name": "Hangar avec parc à veaux", "animalType": "COW"}])),
            ("contracts", serde_json::json!([{"id": "c1", "title": "Moisson de blé", "field": 39, "finished": false}, {"id": "c2", "title": "Bois mort", "field": 5, "finished": true}])),
            ("productions", serde_json::json!([{"id": "p1", "name": "Le vieux moulin"}])),
        ] {
            let json = serde_json::json!({"seq": 1, "gameTime": {}, "data": data});
            snap.sections.insert(name.into(), Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        }
        snap
    }

    #[test]
    fn folding_ignores_case_and_accents() {
        assert_eq!(fold("Blé de printemps"), "ble de printemps");
        assert_eq!(fold("ÉPEAUTRE"), "epeautre");
    }

    #[test]
    fn exact_field_number_comes_first() {
        let pages = [("nav.finances", "Finances")];
        let h = hits(&snap(), Lang::Fr, &pages, "39", 10);
        assert_eq!((h[0].cat, h[0].id.as_str()), ("fields", "39"), "le champ 39 avant le champ 390 et les autres résultats");
        assert!(h.iter().any(|x| x.id == "390"));
        // le contrat du champ 39 est trouvé par « champ 39 » dans son détail
        assert!(h.iter().any(|x| x.cat == "contracts" && x.id == "c1"));
    }

    #[test]
    fn words_match_across_title_and_detail_without_accents() {
        let pages: [(&'static str, &str); 0] = [];
        let s = snap();
        assert_eq!(hits(&s, Lang::Fr, &pages, "ble", 10).iter().filter(|x| x.cat == "fields").count(), 1);
        assert_eq!(hits(&s, Lang::Fr, &pages, "valtra", 10)[0].cat, "machines");
        assert_eq!(hits(&s, Lang::Fr, &pages, "fourche bois", 10).len(), 1);
        assert_eq!(hits(&s, Lang::Fr, &pages, "moulin", 10)[0].cat, "productions");
        assert!(hits(&s, Lang::Fr, &pages, "zzz", 10).is_empty());
        assert!(hits(&s, Lang::Fr, &pages, "   ", 10).is_empty());
        // contrat terminé : exclu
        assert!(hits(&s, Lang::Fr, &pages, "bois mort", 10).is_empty());
    }

    #[test]
    fn screens_are_found_by_name() {
        let pages = [("nav.finances", "Finances"), ("nav.map", "Carte")];
        let h = hits(&snap(), Lang::Fr, &pages, "carte", 10);
        assert_eq!((h[0].cat, h[0].id.as_str()), ("page", "nav.map"));
    }
}
