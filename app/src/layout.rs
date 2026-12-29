//! Mise en page selon la largeur : tous les seuils sont ici, en points (la fenêtre divisée par le zoom clavier). À partir de `WIDE`,
//! rien ne s'adapte : c'est la mise en page d'origine, au pixel près.
use crate::i18n::tr;
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, Align, Color32, Layout, RichText};

/// Largeur de fenêtre à partir de laquelle rien ne change.
pub const WIDE: f32 = 1600.0;
/// Sous cette largeur de fenêtre, la barre latérale se réduit aux icônes.
pub const SIDEBAR_FULL: f32 = 1240.0;
/// Sous cette largeur utile, les cartes côte à côte (tableau et fiche) s'empilent.
pub const SIDE_BY_SIDE: f32 = 940.0;
/// Largeur minimale d'une carte de chiffres dans une rangée de trois ou quatre ; en dessous, la rangée passe à deux colonnes.
const KPI_MIN: f32 = 215.0;
/// … et sous celle-ci, à une seule.
const KPI_MIN_PAIR: f32 = 150.0;
/// Espace entre deux cartes.
pub const GAP: f32 = 16.0;

fn tight_id() -> egui::Id {
    egui::Id::unique("layout_tight")
}

/// À appeler une fois par image, avant de dessiner : la fenêtre est-elle assez large pour la mise en page d'origine ?
pub fn begin(ctx: &egui::Context) {
    let tight = ctx.content_rect().width() < WIDE;
    ctx.data_mut(|d| d.insert_temp(tight_id(), tight));
}

/// Fenêtre plus étroite que `WIDE` : les textes passent à la ligne au lieu de déborder.
pub fn tight(ui: &egui::Ui) -> bool {
    // sans `begin` (un écran dessiné seul dans un test), la barre latérale manque à la largeur
    ui.ctx().data(|d| d.get_temp(tight_id())).unwrap_or_else(|| ui.ctx().content_rect().width() < WIDE - 276.0)
}

pub fn compact_sidebar(ctx: &egui::Context) -> bool {
    ctx.content_rect().width() < SIDEBAR_FULL
}

/// Marge à gauche et à droite de l'écran.
pub fn page_margin(ctx: &egui::Context) -> i8 {
    match ctx.content_rect().width() {
        w if w >= SIDEBAR_FULL => 28,
        w if w >= 700.0 => 20,
        _ => 14,
    }
}

/// Colonnes d'une rangée de `n` cartes de chiffres.
fn kpi_columns(width: f32, n: usize) -> usize {
    let fits = |cols: usize, min: f32| width >= cols as f32 * min + (cols as f32 - 1.0) * GAP;
    if fits(n, KPI_MIN) {
        n
    } else if fits(2, KPI_MIN_PAIR) {
        2
    } else {
        1
    }
}

/// Rangée de `n` cartes de chiffres : quatre en ligne, 2 × 2, puis une par ligne.
pub fn kpis(ui: &mut egui::Ui, n: usize, mut add: impl FnMut(usize, &mut egui::Ui)) {
    let cols = kpi_columns(ui.available_width(), n);
    for start in (0..n).step_by(cols) {
        if start > 0 {
            ui.add_space(GAP - ui.spacing().item_spacing.y);
        }
        // la dernière carte d'une rangée incomplète prend toute la largeur
        let row = cols.min(n - start);
        split(ui, &vec![1.0; row], GAP, |i, ui| add(start + i, ui));
    }
}

/// Cartes côte à côte (largeurs proportionnelles à `ratios`), empilées sous la largeur utile `min`. Le dernier argument de `add` dit si
/// elles sont empilées.
pub fn panes(ui: &mut egui::Ui, ratios: &[f32], min: f32, mut add: impl FnMut(usize, &mut egui::Ui, bool)) {
    if ui.available_width() >= min {
        return split(ui, ratios, GAP, |i, ui| add(i, ui, false));
    }
    for i in 0..ratios.len() {
        if i > 0 {
            ui.add_space(GAP - ui.spacing().item_spacing.y);
        }
        ui.push_id(i, |ui| add(i, ui, true));
    }
}

fn reveal_id() -> egui::Id {
    egui::Id::unique("layout_reveal")
}

/// Un élément vient d'être choisi : si sa fiche est sous le tableau, la page défile pour la montrer.
pub fn reveal_detail(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(reveal_id(), true));
    ctx.request_repaint();
}

/// Tableau (0) et fiche de l'élément choisi (1).
pub fn master_detail(ui: &mut egui::Ui, mut add: impl FnMut(usize, &mut egui::Ui, bool)) {
    panes(ui, &[2.1, 1.0], SIDE_BY_SIDE, |i, ui, stacked| {
        let top = ui.cursor().min;
        add(i, ui, stacked);
        if i == 1 && ui.ctx().data_mut(|d| d.remove_temp::<bool>(reveal_id())).is_some() && stacked {
            // le haut de la fiche seulement : le tableau reste en vue pour choisir une autre ligne
            let h = (ui.cursor().top() - top.y).min(ui.ctx().content_rect().height() * 0.5);
            ui.scroll_to_rect(egui::Rect::from_min_size(top, egui::vec2(10.0, h.max(1.0))), None);
        }
    });
}

/// Lignes d'un tableau par page. Empilé, le tableau ne remplit plus la fenêtre : sa fiche vient dessous, et sa hauteur ne doit pas
/// dépendre du défilement.
pub fn page_rows(ui: &egui::Ui, row_h: f32, reserve: f32, stacked: bool) -> usize {
    if stacked {
        ((ui.ctx().content_rect().height() * 0.45 / row_h) as usize).clamp(5, 15)
    } else {
        rows_that_fit(ui, row_h, reserve)
    }
}

// --- textes ---------------------------------------------------------------------------------------------------------------

/// Largeur d'un texte sur une ligne, avec sa taille et sa police.
pub fn width_of(ui: &egui::Ui, text: &RichText) -> f32 {
    egui::WidgetText::from(text.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x
}

/// Largeur de la plus longue de ces valeurs (corps 12,5, celui des tableaux). En fenêtre large, rien n'est mesuré : `columns` n'en a
/// pas besoin.
pub fn widest(ui: &egui::Ui, values: impl IntoIterator<Item = String>) -> f32 {
    if !tight(ui) {
        return 0.0;
    }
    let values: Vec<String> = values.into_iter().collect();
    let longest = values.iter().map(|v| v.chars().count()).max().unwrap_or(0);
    // les chiffres n'ont pas tous la même largeur : les textes les plus longs, à un caractère près
    let long: std::collections::BTreeSet<&String> = values.iter().filter(|v| v.chars().count() + 1 >= longest).collect();
    long.into_iter().map(|v| width_of(ui, &RichText::new(v).size(12.5))).fold(0.0, f32::max) + 1.0
}

/// Largeur de la plus longue de ces étiquettes (`theme::tag`).
pub fn widest_tag<'a>(ui: &egui::Ui, labels: impl IntoIterator<Item = &'a str>) -> f32 {
    if !tight(ui) {
        return 0.0;
    }
    labels.into_iter().map(|l| width_of(ui, &medium(l, 11.0)) + 19.0).fold(0.0, f32::max)
}

/// Texte d'une ligne, abrégé par « … » s'il dépasse `width`.
pub fn elided(ui: &egui::Ui, text: &str, size: f32, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), egui::FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// Libellé à gauche, valeur à droite ; s'ils ne tiennent pas côte à côte, la valeur passe sous le libellé.
pub fn pair(ui: &mut egui::Ui, k: RichText, v: RichText) {
    if tight(ui) && width_of(ui, &k) + width_of(ui, &v) + 12.0 > ui.available_width() {
        ui.add(egui::Label::new(k).wrap());
        ui.with_layout(Layout::top_down(Align::Max), |ui| ui.add(egui::Label::new(v).wrap()));
        return;
    }
    ui.horizontal(|ui| {
        ui.label(k);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(v));
    });
}

/// `pair` en style courant : libellé atténué, valeur en gras de la couleur donnée.
pub fn kv(ui: &mut egui::Ui, k: &str, v: impl Into<String>, color: Color32) {
    pair(ui, muted(k), RichText::new(v.into()).size(12.0).strong().color(color));
}

/// Éléments posés de droite à gauche, centrés entre eux sur une ligne de hauteur `h` ; ne prend que la largeur utilisée.
pub fn centred_right(ui: &mut egui::Ui, h: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), Layout::right_to_left(Align::Center), add);
}

/// Une ligne : pastille (facultative) et texte à gauche, le reste à droite. En fenêtre étroite, ou dès que le texte approche du bord
/// (nom long dans une carte étroite d'un grand écran), `right` est posé d'abord et le texte passe à la ligne dans la place qui
/// reste. `right` dessine de droite à gauche.
pub fn lead(ui: &mut egui::Ui, mark: Option<Color32>, text: RichText, right: impl FnOnce(&mut egui::Ui)) {
    /// place laissée à la pastille et à ce qui est à droite
    const BESIDE: f32 = 130.0;
    if tight(ui) || width_of(ui, &text) > ui.available_width() - BESIDE {
        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            centred_right(ui, 20.0, right);
            let room = ui.available_width() - if mark.is_some() { 10.0 + ui.spacing().item_spacing.x } else { 0.0 };
            // une seule ligne : centrée sur ce qui est à droite ; plusieurs : alignées en haut
            let align = if width_of(ui, &text) <= room { Align::Center } else { Align::TOP };
            let size = egui::vec2(ui.available_width(), ui.min_rect().height().max(18.0));
            ui.allocate_ui_with_layout(size, Layout::left_to_right(align), |ui| {
                if let Some(color) = mark {
                    dot(ui, color);
                }
                ui.add(egui::Label::new(text).wrap());
            });
        });
        return;
    }
    ui.horizontal(|ui| {
        if let Some(color) = mark {
            dot(ui, color);
        }
        ui.label(text);
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
}

/// Ligne de petits éléments : passe à la ligne en fenêtre étroite.
pub fn flow<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if tight(ui) {
        ui.horizontal_wrapped(add).inner
    } else {
        ui.horizontal(add).inner
    }
}

// --- colonnes d'un tableau ------------------------------------------------------------------------------------------------

/// Une colonne : sa part de la largeur, la largeur sous laquelle son contenu serait coupé, et son rang (0 = toujours montrée ; sinon
/// la colonne de plus grand rang disparaît la première).
#[derive(Clone, Copy, Debug)]
pub struct Column {
    pub ratio: f32,
    pub min: f32,
    pub rank: u8,
}

/// Colonne triable : jamais plus étroite que son en-tête (libellé et flèches).
pub fn column(ui: &egui::Ui, head: &str, ratio: f32, rank: u8, content: f32) -> Column {
    Column { ratio, min: if tight(ui) { content.max(head_width(ui, head)) } else { 0.0 }, rank }
}

fn head_width(ui: &egui::Ui, head: &str) -> f32 {
    width_of(ui, &RichText::new(head).size(11.0)) + 4.0 + 12.0 + 1.0
}

/// Les colonnes montrées (indices dans l'ordre) et leurs largeurs.
#[derive(Debug, PartialEq)]
pub struct Columns {
    pub show: Vec<usize>,
    pub widths: Vec<f32>,
}

impl Columns {
    pub fn hides(&self, i: usize) -> bool {
        !self.show.contains(&i)
    }
}

/// Colonnes à montrer dans la largeur disponible.
pub fn columns(ui: &egui::Ui, cols: &[Column]) -> Columns {
    let total = ui.available_width();
    if tight(ui) {
        return fit_columns(total, cols);
    }
    Columns { show: (0..cols.len()).collect(), widths: col_widths(total, &cols.iter().map(|c| c.ratio).collect::<Vec<_>>()) }
}

fn fit_columns(total: f32, cols: &[Column]) -> Columns {
    let mut show: Vec<usize> = (0..cols.len()).collect();
    let usable = |n: usize| total - 2.0 * ROW_PAD - ROW_GAP * (n as f32 - 1.0);
    let need = |show: &[usize]| show.iter().map(|&i| cols[i].min).sum::<f32>();
    while need(&show) > usable(show.len()) {
        // à rang égal, la plus à droite
        let Some(at) = (0..show.len()).filter(|&k| cols[show[k]].rank > 0).max_by_key(|&k| (cols[show[k]].rank, k)) else { break };
        show.remove(at);
    }
    let room = usable(show.len()).max(1.0);
    let missing = need(&show) - room;
    if missing > 0.0 {
        // plus rien à retirer : la première colonne (un nom, qui s'abrège) cède la place aux valeurs
        let widths = show.iter().enumerate().map(|(k, &i)| if k == 0 { (cols[i].min - missing).max(30.0) } else { cols[i].min }).collect();
        return Columns { show, widths };
    }
    // parts proportionnelles, sans descendre sous le minimum de chacune
    let mut widths = vec![0.0; show.len()];
    let mut free: Vec<usize> = (0..show.len()).collect();
    let mut left = room;
    loop {
        let parts: f32 = free.iter().map(|&k| cols[show[k]].ratio).sum();
        let share = |k: usize| left * cols[show[k]].ratio / parts;
        let (short, rest): (Vec<usize>, Vec<usize>) = free.iter().partition(|&&k| share(k) < cols[show[k]].min);
        if short.is_empty() {
            rest.iter().for_each(|&k| widths[k] = share(k));
            break;
        }
        for &k in &short {
            widths[k] = cols[show[k]].min;
        }
        left -= short.iter().map(|&k| widths[k]).sum::<f32>();
        free = rest;
        if free.is_empty() {
            break;
        }
    }
    Columns { show, widths }
}

/// Tableau sans fiche de détail : s'il manque de place pour toutes les colonnes, chaque ligne devient une petite fiche, pour ne rien
/// perdre. `cell` = contenu de la ligne et de la colonne données.
pub fn records(ui: &mut egui::Ui, heads: &[&str], ratios: &[f32], rows: usize, row_h: f32, cell: impl Fn(usize, usize) -> RichText) {
    let widest = |i: usize| match tight(ui) {
        true => (0..rows).map(|r| cell(r, i)).chain([RichText::new(heads[i]).size(10.5)]).map(|t| width_of(ui, &t)).fold(0.0, f32::max) + 1.0,
        false => 0.0,
    };
    let spec: Vec<Column> = ratios.iter().enumerate().map(|(i, ratio)| Column { ratio: *ratio, min: widest(i), rank: 1 }).collect();
    let cols = columns(ui, &spec);
    if cols.show.len() == heads.len() {
        table_header(ui, &cols.widths, |i, ui| {
            ui.label(RichText::new(heads[i]).size(10.5).color(pal().faint).strong());
        });
        for r in 0..rows {
            table_row(ui, &cols.widths, row_h, false, |i, ui| cell_text(ui, cell(r, i)));
        }
        return;
    }
    for r in 0..rows {
        if r > 0 {
            ui.separator();
        }
        pair(ui, muted(heads[0]), cell(r, 0).strong());
        for i in 1..heads.len() {
            pair(ui, muted(heads[i]), cell(r, i));
        }
    }
}

/// Tri par les colonnes qui n'ont pas la place d'être montrées. `heads` = libellé et état du tri de chaque colonne (`None` = colonne
/// sans tri). Renvoie la colonne cliquée.
pub fn hidden_sorts(ui: &mut egui::Ui, lang: Lang, cols: &Columns, heads: &[(&str, Option<Option<bool>>)]) -> Option<usize> {
    let hidden: Vec<(usize, &str, Option<bool>)> = heads.iter().enumerate().filter(|(i, _)| cols.hides(*i)).filter_map(|(i, (name, sort))| sort.map(|s| (i, *name, s))).collect();
    if hidden.is_empty() {
        return None;
    }
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        let title = RichText::new(tr(lang, "table.sort_by")).size(11.0).color(pal().faint);
        ui.allocate_ui_with_layout(egui::vec2(width_of(ui, &title) + 1.0, 18.0), Layout::left_to_right(Align::Center), |ui| ui.label(title));
        for (i, name, state) in hidden {
            ui.allocate_ui_with_layout(egui::vec2(head_width(ui, name), 18.0), Layout::left_to_right(Align::Center), |ui| {
                if sort_header(ui, name, state) {
                    clicked = Some(i);
                }
            });
            ui.add_space(4.0);
        }
    });
    ui.add_space(2.0);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_cards_go_from_one_row_to_two_by_two() {
        assert_eq!([1324.0, 908.0, 907.0, 320.0, 300.0].map(|w| kpi_columns(w, 4)), [4, 4, 2, 2, 1]);
        assert_eq!([700.0, 500.0].map(|w| kpi_columns(w, 3)), [3, 2]);
    }

    fn col(ratio: f32, min: f32, rank: u8) -> Column {
        Column { ratio, min, rank }
    }

    #[test]
    fn columns_are_dropped_by_rank_and_never_squeezed() {
        let cols = [col(3.0, 100.0, 0), col(1.0, 60.0, 2), col(1.0, 80.0, 1), col(1.0, 70.0, 2)];
        let sum = |c: &Columns| c.widths.iter().sum::<f32>() + 2.0 * ROW_PAD + ROW_GAP * (c.widths.len() as f32 - 1.0);
        // assez de place : les mêmes parts que la mise en page d'origine
        let all = fit_columns(1000.0, &cols);
        let ratios: Vec<f32> = cols.iter().map(|c| c.ratio).collect();
        assert!(all.show.len() == 4 && all.widths.iter().zip(col_widths(1000.0, &ratios)).all(|(a, b)| (a - b).abs() < 0.01));
        // un peu serré : chacune garde son minimum, la première rend le reste
        let some = fit_columns(400.0, &cols);
        assert_eq!(some.show, vec![0, 1, 2, 3]);
        assert!(some.widths.iter().zip(&cols).all(|(w, c)| *w >= c.min - 0.01) && (sum(&some) - 400.0).abs() < 0.1, "{some:?}");
        // trop serré : le plus grand rang part d'abord, de droite à gauche
        assert_eq!(fit_columns(330.0, &cols).show, vec![0, 1, 2]);
        assert_eq!(fit_columns(250.0, &cols).show, vec![0, 2]);
        assert_eq!(fit_columns(150.0, &cols).show, vec![0]);
        // deux colonnes à garder et pas la place : le nom cède, pas le montant
        let kept = fit_columns(180.0, &[col(1.0, 100.0, 0), col(1.0, 90.0, 0)]);
        assert_eq!(kept.widths, vec![56.0, 90.0]);
    }
}
