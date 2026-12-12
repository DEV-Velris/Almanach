//! Thème sombre vert (mêmes couleurs que les maquettes Figma) et petits composants réutilisables.
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke};

pub const BG: Color32 = Color32::from_rgb(0x0E, 0x14, 0x10);
pub const PANEL: Color32 = Color32::from_rgb(0x16, 0x20, 0x1A);
pub const PANEL2: Color32 = Color32::from_rgb(0x1D, 0x2A, 0x22);
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x3B, 0x30);
pub const HOVER: Color32 = Color32::from_rgb(0x23, 0x33, 0x28);
pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xF0, 0xEA);
pub const MUTED: Color32 = Color32::from_rgb(0x8F, 0xA5, 0x97);
pub const FAINT: Color32 = Color32::from_rgb(0x5E, 0x73, 0x66);
pub const ACCENT: Color32 = Color32::from_rgb(0xF0, 0xC4, 0x3C);
pub const GREEN: Color32 = Color32::from_rgb(0x4F, 0xBF, 0x73);
pub const RED: Color32 = Color32::from_rgb(0xE8, 0x60, 0x4C);
pub const BLUE: Color32 = Color32::from_rgb(0x4B, 0xA3, 0xE3);
pub const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x90, 0x3C);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = PANEL2;
    v.faint_bg_color = PANEL;
    v.override_text_color = Some(TEXT);
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.inactive.weak_bg_fill = PANEL2;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.active.bg_fill = HOVER;
    v.selection.bg_fill = Color32::from_rgb(0x3D, 0x3E, 0x20);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    ctx.set_visuals(v);
}

pub fn card() -> Frame {
    Frame::new().fill(PANEL).stroke(Stroke::new(1.0, BORDER)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(16))
}

pub fn pill_text(text: &str, color: Color32) -> RichText {
    RichText::new(text).size(11.0).color(color).strong()
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(12.0).color(MUTED)
}

/// Carte KPI : libellé, grande valeur, sous-texte.
pub fn kpi(ui: &mut egui::Ui, label: &str, value: &str, sub: &str, sub_color: Color32, value_color: Color32) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(muted(label));
        ui.label(RichText::new(value).size(26.0).strong().color(value_color));
        ui.label(RichText::new(sub).size(12.0).color(sub_color));
    });
}

/// Barre de progression fine (0..1).
pub fn bar(ui: &mut egui::Ui, frac: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), BORDER);
    let mut fill = rect;
    fill.set_width((width * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { 2.0 } else { 0.0 }));
    ui.painter().rect_filled(fill, CornerRadius::same(3), color);
}

/// Pastille pleine (remplace le caractère « ● » absent de la police par défaut).
pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
}

/// Étiquette colorée arrondie (comme « Prêt », « Nourriture » dans les maquettes).
pub fn tag(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 38);
    Frame::new().fill(bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(8, 1)).show(ui, |ui| {
        ui.label(RichText::new(text).size(11.0).color(color).strong());
    });
}

/// Répartit des colonnes de largeurs proportionnelles (ratios) avec un espace fixe ; la hauteur de la rangée = la plus haute.
pub fn split(ui: &mut egui::Ui, ratios: &[f32], gap: f32, mut add: impl FnMut(usize, &mut egui::Ui)) {
    let total = ui.available_width();
    let usable = total - gap * (ratios.len() as f32 - 1.0);
    let sum: f32 = ratios.iter().sum();
    let start = ui.cursor().min;
    let mut x = start.x;
    let mut max_h = 0.0f32;
    for (i, r) in ratios.iter().enumerate() {
        let w = usable * r / sum;
        let rect = egui::Rect::from_min_size(egui::pos2(x, start.y), egui::vec2(w, ui.available_height().max(10.0)));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        add(i, &mut child);
        max_h = max_h.max(child.min_rect().height());
        x += w + gap;
    }
    ui.advance_cursor_after_rect(egui::Rect::from_min_size(start, egui::vec2(total, max_h)));
}

/// En-tête de colonne triable : renvoie true au clic. `state` = None (non trié), Some(true) croissant, Some(false) décroissant.
pub fn sort_header(ui: &mut egui::Ui, name: &str, state: Option<bool>) -> bool {
    let inner = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let color = if state.is_some() { ACCENT } else { FAINT };
        ui.label(RichText::new(name).size(11.0).color(color).strong());
        let glyph = match state {
            Some(true) => crate::icons::CHEV_UP,
            Some(false) => crate::icons::CHEV_DOWN,
            None => crate::icons::SORT,
        };
        ui.label(RichText::new(glyph).family(crate::icons::family()).size(12.0).color(color));
    });
    let r = ui.interact(inner.response.rect, inner.response.id.with("sort"), egui::Sense::click());
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Nombre de lignes de `row_h` px qui tiennent entre la position courante et le bas de la fenêtre (`reserve` = pied de carte).
pub fn rows_that_fit(ui: &egui::Ui, row_h: f32, reserve: f32) -> usize {
    let bottom = ui.ctx().content_rect().bottom();
    (((bottom - ui.cursor().top() - reserve) / row_h).floor() as i64).max(5) as usize
}

/// Carré de case à cocher dessiné à la main (pas de glyphe : la coche est faite de deux segments).
pub fn paint_check_box(painter: &egui::Painter, rect: egui::Rect, on: bool, hovered: bool, enabled: bool) {
    let r = CornerRadius::same(5);
    if on {
        let fill = if enabled { ACCENT } else { Color32::from_rgb(0x6B, 0x5E, 0x2A) };
        painter.rect_filled(rect, r, fill);
        let (w, h, o) = (rect.width(), rect.height(), rect.min);
        let pts = vec![egui::pos2(o.x + w * 0.25, o.y + h * 0.52), egui::pos2(o.x + w * 0.43, o.y + h * 0.70), egui::pos2(o.x + w * 0.76, o.y + h * 0.31)];
        painter.add(egui::Shape::line(pts, egui::Stroke::new(2.2, BG)));
    } else {
        painter.rect_filled(rect, r, if hovered { HOVER } else { PANEL2 });
        painter.rect_stroke(rect, r, egui::Stroke::new(1.5, if hovered && enabled { MUTED } else { BORDER }), egui::StrokeKind::Inside);
    }
}

/// Case à cocher + libellé, toute la ligne est cliquable. Grisée si l'`ui` est désactivée (`add_enabled_ui`).
pub fn checkbox(ui: &mut egui::Ui, on: &mut bool, label: impl Into<String>) -> egui::Response {
    const BOX: f32 = 18.0;
    let enabled = ui.is_enabled();
    let galley = ui.painter().layout_no_wrap(label.into(), egui::FontId::proportional(13.0), if enabled { TEXT } else { FAINT });
    let size = egui::vec2(BOX + 9.0 + galley.size().x, BOX.max(galley.size().y) + 6.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let box_rect = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - BOX / 2.0), egui::vec2(BOX, BOX));
    paint_check_box(ui.painter(), box_rect, *on, resp.hovered(), enabled);
    ui.painter().galley(egui::pos2(box_rect.right() + 9.0, rect.center().y - galley.size().y / 2.0), galley, if enabled { TEXT } else { FAINT });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Puce de filtre (choix exclusif) : fond jaune translucide quand elle est active.
pub fn chip(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), if selected { ACCENT } else { MUTED });
    let (rect, resp) = ui.allocate_exact_size(galley.size() + egui::vec2(22.0, 10.0), egui::Sense::click());
    let r = CornerRadius::same(15);
    if selected {
        ui.painter().rect_filled(rect, r, Color32::from_rgba_unmultiplied(0xF0, 0xC4, 0x3C, 34));
        ui.painter().rect_stroke(rect, r, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xF0, 0xC4, 0x3C, 140)), egui::StrokeKind::Inside);
    } else {
        ui.painter().rect_filled(rect, r, if resp.hovered() { HOVER } else { PANEL2 });
        ui.painter().rect_stroke(rect, r, egui::Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, if selected { ACCENT } else if resp.hovered() { TEXT } else { MUTED });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Interrupteur on/off.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(32.0, 18.0), egui::Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
        resp.mark_changed();
    }
    ui.painter().rect_filled(rect, CornerRadius::same(9), if *on { GREEN } else { BORDER });
    let x = if *on { rect.right() - 9.0 } else { rect.left() + 9.0 };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 6.5, TEXT);
    changed
}

/// Pousse la suite vers le bas pour que le pied de carte (pagination) reste au même endroit d'une page à l'autre,
/// même quand la dernière page est presque vide. `footer_h` = hauteur du pied (à surestimer plutôt que sous-estimer).
pub fn pin_footer(ui: &mut egui::Ui, footer_h: f32) {
    let target = ui.ctx().content_rect().bottom() - 24.0 - footer_h;
    let gap = target - ui.cursor().top();
    if gap > 0.0 {
        ui.add_space(gap);
    }
}

// --- tableaux à lignes cliquables ------------------------------------------------------------------------------------
// Les lignes sont dessinées à la main (hauteur fixe) : toute la ligne est cliquable et surlignée si elle est sélectionnée.
pub const ROW_PAD: f32 = 10.0;
pub const ROW_GAP: f32 = 14.0;

/// Largeurs des colonnes (proportionnelles aux `ratios`) pour la largeur disponible.
pub fn col_widths(total: f32, ratios: &[f32]) -> Vec<f32> {
    let usable = (total - 2.0 * ROW_PAD - ROW_GAP * (ratios.len() as f32 - 1.0)).max(ratios.len() as f32 * 30.0);
    let sum: f32 = ratios.iter().sum();
    ratios.iter().map(|r| usable * r / sum).collect()
}

fn lay_cells(ui: &mut egui::Ui, rect: egui::Rect, widths: &[f32], mut cell: impl FnMut(usize, &mut egui::Ui)) {
    let mut x = rect.left() + ROW_PAD;
    for (i, w) in widths.iter().enumerate() {
        let cr = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(*w, rect.height()));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(cr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        c.set_clip_rect(cr.intersect(ui.clip_rect()));
        c.style_mut().interaction.selectable_labels = false;
        cell(i, &mut c);
        x += w + ROW_GAP;
    }
}

/// Texte d'une cellule : tronqué avec « … » plutôt que renvoyé à la ligne.
pub fn cell_text(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).truncate());
}

pub fn table_header(ui: &mut egui::Ui, widths: &[f32], cell: impl FnMut(usize, &mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::hover());
    lay_cells(ui, rect, widths, cell);
}

/// Une ligne de tableau : un clic n'importe où sur la ligne la sélectionne ; la ligne sélectionnée est surlignée en entier.
pub fn table_row(ui: &mut egui::Ui, widths: &[f32], h: f32, selected: bool, cell: impl FnMut(usize, &mut egui::Ui)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_rgba_unmultiplied(0xF0, 0xC4, 0x3C, 38));
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 5.0), egui::vec2(3.0, h - 10.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT);
    } else if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(6), PANEL2);
    }
    ui.painter().line_segment([rect.left_bottom() + egui::vec2(6.0, 0.0), rect.right_bottom() - egui::vec2(6.0, 0.0)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x2A, 0x3B, 0x30, 110)));
    lay_cells(ui, rect, widths, cell);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Pastille « ? » : au survol, une bulle d'aide qui explique le mot ou le chiffre à côté.
pub fn help(ui: &mut egui::Ui, tip: &str) {
    let inner = Frame::new()
        .stroke(Stroke::new(1.0, FAINT))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new("?").size(10.0).color(MUTED).strong()).selectable(false));
        });
    let r = ui.interact(inner.response.rect, inner.response.id.with("help"), egui::Sense::hover());
    r.on_hover_cursor(egui::CursorIcon::Help).on_hover_ui(|ui| {
        ui.set_max_width(340.0);
        ui.label(tip);
    });
}

/// Texte de cellule de tableau (tronqué) avec une bulle d'aide au survol.
pub fn cell_tip(ui: &mut egui::Ui, text: RichText, tip: &str) {
    ui.add(egui::Label::new(text).truncate().sense(egui::Sense::hover())).on_hover_ui(|ui| {
        ui.set_max_width(340.0);
        ui.label(tip);
    });
}
