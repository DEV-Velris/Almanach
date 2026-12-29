//! Thème sombre vert (mêmes couleurs que les maquettes Figma) et petits composants réutilisables.
use eframe::egui::emath::GuiRounding;
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke};

/// Les couleurs de l'interface. Toutes les couleurs du thème se lisent par `pal()` : elles changent quand le joueur choisit un autre thème.
/// Six sont celles que le joueur règle (`bg`, `panel`, `text`, `muted`, `accent` et les quatre couleurs d'état) ; `panel2`, `hover`,
/// `border` et `faint` s'en déduisent (voir `derive`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    /// fond de page
    pub bg: Color32,
    /// fond des cartes et de la barre latérale
    pub panel: Color32,
    /// fond des boutons et des champs posés sur une carte
    pub panel2: Color32,
    pub border: Color32,
    /// fond d'un élément survolé
    pub hover: Color32,
    pub text: Color32,
    /// texte secondaire
    pub muted: Color32,
    /// texte discret, libellés de colonnes
    pub faint: Color32,
    pub accent: Color32,
    pub green: Color32,
    pub red: Color32,
    pub blue: Color32,
    pub orange: Color32,
}

impl Palette {
    /// Thème d'origine (vert forêt, jaune), tel que dans les maquettes.
    pub const fn forest() -> Self {
        Self {
            bg: Color32::from_rgb(0x0E, 0x14, 0x10),
            panel: Color32::from_rgb(0x16, 0x20, 0x1A),
            panel2: Color32::from_rgb(0x1D, 0x2A, 0x22),
            border: Color32::from_rgb(0x2A, 0x3B, 0x30),
            hover: Color32::from_rgb(0x23, 0x33, 0x28),
            text: Color32::from_rgb(0xE9, 0xF0, 0xEA),
            muted: Color32::from_rgb(0x8F, 0xA5, 0x97),
            faint: Color32::from_rgb(0x5E, 0x73, 0x66),
            accent: Color32::from_rgb(0xF0, 0xC4, 0x3C),
            green: Color32::from_rgb(0x4F, 0xBF, 0x73),
            red: Color32::from_rgb(0xE8, 0x60, 0x4C),
            blue: Color32::from_rgb(0x4B, 0xA3, 0xE3),
            orange: Color32::from_rgb(0xF0, 0x90, 0x3C),
        }
    }

    /// Texte posé sur un fond d'accent plein (bouton principal, coche) : le plus lisible entre un quasi-noir et un quasi-blanc.
    pub fn ink(&self) -> Color32 {
        let dark = mix(self.accent, Color32::BLACK, 0.9);
        let light = mix(self.accent, Color32::WHITE, 0.92);
        if contrast(dark, self.accent) >= contrast(light, self.accent) {
            dark
        } else {
            light
        }
    }

    /// Fond creusé : infobulles, menus.
    pub fn well(&self) -> Color32 {
        mix(self.bg, Color32::BLACK, 0.3)
    }

    /// Thème sombre (texte plus clair que le fond) : choisit la base d'egui et le sens « plus sombre / plus clair » des effets.
    pub fn is_dark(&self) -> bool {
        luminance(self.text) > luminance(self.bg)
    }
}

/// Couleurs que le joueur règle : clés stables, utilisées dans le fichier de réglages.
pub const BASE_KEYS: [&str; 9] = ["bg", "panel", "text", "muted", "accent", "green", "red", "orange", "blue"];
/// Couleurs déduites des précédentes (surcharge possible dans « Avancé »).
pub const DERIVED_KEYS: [&str; 4] = ["panel2", "hover", "border", "faint"];
/// Préréglages proposés, dans l'ordre d'affichage.
pub const PRESETS: [&str; 4] = ["forest", "night", "charcoal", "light"];

impl Palette {
    /// Valeur d'une couleur par sa clé (`BASE_KEYS` ou `DERIVED_KEYS`).
    pub fn get(&self, key: &str) -> Option<Color32> {
        Some(match key {
            "bg" => self.bg,
            "panel" => self.panel,
            "panel2" => self.panel2,
            "border" => self.border,
            "hover" => self.hover,
            "text" => self.text,
            "muted" => self.muted,
            "faint" => self.faint,
            "accent" => self.accent,
            "green" => self.green,
            "red" => self.red,
            "blue" => self.blue,
            "orange" => self.orange,
            _ => return None,
        })
    }

    /// Change une couleur par sa clé ; faux si la clé est inconnue.
    pub fn set(&mut self, key: &str, c: Color32) -> bool {
        let slot = match key {
            "bg" => &mut self.bg,
            "panel" => &mut self.panel,
            "panel2" => &mut self.panel2,
            "border" => &mut self.border,
            "hover" => &mut self.hover,
            "text" => &mut self.text,
            "muted" => &mut self.muted,
            "faint" => &mut self.faint,
            "accent" => &mut self.accent,
            "green" => &mut self.green,
            "red" => &mut self.red,
            "blue" => &mut self.blue,
            "orange" => &mut self.orange,
            _ => return false,
        };
        *slot = c;
        true
    }

    /// Recalcule `panel2`, `hover`, `border` et `faint` à partir de `bg`, `panel`, `text` et `muted`.
    /// Les facteurs reproduisent, à quelques niveaux près, ceux du thème d'origine : les surfaces et filets sont le panneau
    /// tiré vers la couleur du texte, le texte discret est le texte atténué ramené vers le fond.
    pub fn derive(&mut self) {
        self.panel2 = mix(self.panel, self.text, 0.04);
        self.hover = mix(self.panel, self.text, 0.07);
        self.border = mix(self.panel, self.text, 0.11);
        self.faint = mix(self.bg, self.muted, 0.64);
    }

    /// Un préréglage par son identifiant ; un identifiant inconnu donne le thème d'origine.
    pub fn preset(id: &str) -> Self {
        let rgb = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
        let mut p = Self::forest();
        match id {
            "night" => {
                p.bg = rgb(0x0C111B);
                p.panel = rgb(0x141B2A);
                p.text = rgb(0xE6EAF4);
                p.muted = rgb(0x8D98B2);
                p.blue = rgb(0x5AA9F0);
            }
            "charcoal" => {
                p.bg = rgb(0x101010);
                p.panel = rgb(0x1A1A1A);
                p.text = rgb(0xECECEC);
                p.muted = rgb(0x9B9B9B);
            }
            "light" => {
                p.bg = rgb(0xF2F4F1);
                p.panel = rgb(0xFFFFFF);
                p.text = rgb(0x17211B);
                p.muted = rgb(0x56665C);
                p.accent = rgb(0xA97300);
                p.green = rgb(0x1B8A48);
                p.red = rgb(0xC8381F);
                p.orange = rgb(0xB85C00);
                p.blue = rgb(0x1F6FB2);
            }
            _ => return p,
        }
        p.derive();
        p
    }
}

/// « #RRGGBB » en minuscules.
pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// « #RRGGBB », « RRGGBB » ou « #RGB » (avec ou sans dièse, majuscules ou minuscules) ; `None` si le texte n'est pas une couleur.
pub fn from_hex(s: &str) -> Option<Color32> {
    let h = s.trim().trim_start_matches('#');
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)),
        3 => {
            let d = |n: u32| ((v >> n) & 0xF) as u8 * 17;
            Some(Color32::from_rgb(d(8), d(4), d(0)))
        }
        _ => None,
    }
}

thread_local! {
    /// Palette de l'interface, propre au fil d'affichage (les tests de rendu tournent en parallèle, chacun avec la sienne).
    static PALETTE: std::cell::Cell<Palette> = const { std::cell::Cell::new(Palette::forest()) };
}

/// La palette courante.
pub fn pal() -> Palette {
    PALETTE.with(|p| p.get())
}

/// Change la palette courante ; l'appelant doit ensuite refaire `apply` pour les styles d'egui.
pub fn set_palette(p: Palette) {
    PALETTE.with(|c| c.set(p));
}

/// Luminance relative (WCAG), de 0 (noir) à 1 (blanc).
pub fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// Rapport de contraste WCAG entre deux couleurs, de 1 à 21 (4,5 = texte courant lisible).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Rayon des coins des boutons, des champs et des segments.
pub const RADIUS: u8 = 10;
/// Hauteur des boutons et des champs ; `CTRL_H_SM` pour ceux qui vivent dans une ligne dense (tableau, liste de règles).
pub const CTRL_H: f32 = 30.0;
pub const CTRL_H_SM: f32 = 24.0;

/// Mélange de deux couleurs (`t` = 0 -> `a`, 1 -> `b`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// La couleur avec une opacité de `a` (0..=255), sans multiplication des canaux.
pub fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Texte en graisse medium (boutons, filtres, valeurs).
pub fn medium(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text.into()).size(size).family(crate::fonts::medium())
}

/// Cale un rectangle sur la grille de pixels physiques : coin haut-gauche arrondi au pixel, taille en nombre entier de pixels.
/// Sans ça, des lignes de 30 pt qui tombent sur des demi-pixels (Windows à 125 % ou 150 %) donnent des composants de 33 ou 34 px
/// de haut et des bords plus ou moins nets d'une ligne à l'autre. À appliquer à tout composant dessiné à la main.
pub fn snap(ui: &egui::Ui, rect: egui::Rect) -> egui::Rect {
    let ppp = ui.pixels_per_point();
    let size = egui::vec2((rect.width() * ppp).round() / ppp, (rect.height() * ppp).round() / ppp);
    egui::Rect::from_min_size(rect.min.round_to_pixels(ppp), size)
}

/// Ordonnée d'un filet de 1 px calée au centre d'un pixel physique (un trait posé entre deux pixels serait étalé sur les deux).
pub fn snap_line_y(ui: &egui::Ui, y: f32) -> f32 {
    let ppp = ui.pixels_per_point();
    ((y * ppp).floor() + 0.5) / ppp
}

/// Anneau de focus : trait d'accent à l'intérieur et halo translucide autour.
pub fn focus_ring(painter: &egui::Painter, rect: egui::Rect, radius: u8) {
    painter.rect_stroke(rect, CornerRadius::same(radius + 2), Stroke::new(3.0, alpha(pal().accent, 56)), egui::StrokeKind::Outside);
    painter.rect_stroke(rect, CornerRadius::same(radius), Stroke::new(1.0, pal().accent), egui::StrokeKind::Inside);
}

pub fn apply(ctx: &egui::Context) {
    let mut v = if pal().is_dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
    let r = CornerRadius::same(RADIUS);
    let well = pal().well();
    v.panel_fill = pal().bg;
    // infobulles et menus : fond creusé, filet clair, ombre portée
    v.window_fill = well;
    v.window_stroke = Stroke::new(1.0, alpha(pal().text, 26));
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(12);
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(130) };
    v.window_shadow = v.popup_shadow;
    v.extreme_bg_color = pal().panel2;
    v.text_edit_bg_color = Some(pal().bg);
    v.faint_bg_color = pal().panel;
    v.override_text_color = Some(pal().text);
    v.widgets.noninteractive.bg_fill = pal().panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal().border);
    // widgets egui restants (barres de défilement, menus) : remplissages doux, aucun contour
    v.widgets.inactive.bg_fill = pal().panel2;
    v.widgets.inactive.weak_bg_fill = pal().panel2;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_fill = pal().hover;
    v.widgets.hovered.weak_bg_fill = pal().hover;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.bg_fill = mix(pal().hover, pal().accent, 0.15);
    v.widgets.active.weak_bg_fill = mix(pal().hover, pal().accent, 0.15);
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal().accent);
    v.widgets.open.weak_bg_fill = pal().hover;
    v.widgets.open.bg_stroke = Stroke::NONE;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
        w.expansion = 0.0;
    }
    v.selection.bg_fill = mix(pal().bg, pal().accent, 0.22);
    v.hyperlink_color = pal().blue;
    v.warn_fg_color = pal().orange;
    v.error_fg_color = pal().red;
    v.selection.stroke = Stroke::new(1.0, pal().accent);
    ctx.set_visuals(v);
    // Inter est plus large qu'Ubuntu Light à corps égal : tailles de base un cran plus petites
    ctx.global_style_mut(|s| {
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        s.text_styles.insert(TextStyle::Body, FontId::new(13.0, Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(12.5, Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(10.5, Proportional));
        s.text_styles.insert(TextStyle::Heading, FontId::new(18.0, Proportional));
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
    });
}

pub fn card() -> Frame {
    Frame::new().fill(pal().panel).stroke(Stroke::new(1.0, alpha(pal().text, 10))).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(16))
}

pub fn pill_text(text: &str, color: Color32) -> RichText {
    RichText::new(text).size(11.0).color(color).strong()
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(12.0).color(pal().muted)
}

/// Carte KPI : libellé, grande valeur, sous-texte.
pub fn kpi(ui: &mut egui::Ui, label: &str, value: &str, sub: &str, sub_color: Color32, value_color: Color32) {
    if crate::layout::tight(ui) {
        return kpi_fit(ui, label, value, sub, sub_color, value_color);
    }
    kpi_sized(ui, label, value, 26.0, sub, sub_color, value_color);
}

/// Comme `kpi`, avec une valeur réduite pour tenir sur une ligne : un grand nombre n'est jamais coupé en deux.
pub fn kpi_fit(ui: &mut egui::Ui, label: &str, value: &str, sub: &str, sub_color: Color32, value_color: Color32) {
    let room = ui.available_width() - 34.0; // marges et filet de la carte
    let width = ui.painter().layout_no_wrap(value.to_string(), egui::FontId::proportional(26.0), value_color).size().x;
    kpi_sized(ui, label, value, (26.0 * room / width.max(1.0)).floor().clamp(14.0, 26.0), sub, sub_color, value_color);
}

fn kpi_sized(ui: &mut egui::Ui, label: &str, value: &str, size: f32, sub: &str, sub_color: Color32, value_color: Color32) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(muted(label));
        ui.label(RichText::new(value).size(size).strong().color(value_color));
        ui.label(RichText::new(sub).size(12.0).color(sub_color));
    });
}

/// Barre de progression fine (0..1).
pub fn bar(ui: &mut egui::Ui, frac: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    let rect = snap(ui, rect);
    ui.painter().rect_filled(rect, CornerRadius::same(3), pal().border);
    let mut fill = rect;
    fill.set_width((width * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { 2.0 } else { 0.0 }));
    ui.painter().rect_filled(fill, CornerRadius::same(3), color);
}

/// Pastille pleine (remplace le caractère « ● » absent de la police par défaut).
pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
}

/// Hauteur d'une étiquette (capsule) : fixe, pour qu'elle ne s'étire pas dans une ligne de tableau centrée.
const TAG_H: f32 = 20.0;

fn paint_tag(ui: &mut egui::Ui, text: &str, color: Color32, dot: bool) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::new(11.0, crate::fonts::medium()), color);
    let dot_w = if dot { 13.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(galley.size().x + 18.0 + dot_w, TAG_H), egui::Sense::hover());
    let rect = snap(ui, rect);
    ui.painter().rect_filled(rect, CornerRadius::same((TAG_H / 2.0) as u8), alpha(color, 38));
    let mut x = rect.left() + 9.0;
    if dot {
        let c = egui::pos2(x + 4.0, rect.center().y);
        ui.painter().circle_filled(c, 4.5, alpha(color, 50));
        ui.painter().circle_filled(c, 2.8, color);
        x += dot_w;
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0).round_to_pixels(ui.pixels_per_point()), galley, color);
}

/// Étiquette colorée en capsule (comme « Prêt », « Nourriture » dans les maquettes).
pub fn tag(ui: &mut egui::Ui, text: &str, color: Color32) {
    paint_tag(ui, text, color, false);
}

/// Étiquette d'état : comme `tag`, avec une pastille lumineuse devant le texte.
pub fn tag_dot(ui: &mut egui::Ui, text: &str, color: Color32) {
    paint_tag(ui, text, color, true);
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
        let color = if state.is_some() { pal().accent } else { pal().faint };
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
        let fill = if enabled { pal().accent } else { mix(pal().bg, pal().accent, 0.45) };
        painter.rect_filled(rect, r, fill);
        let (w, h, o) = (rect.width(), rect.height(), rect.min);
        let pts = vec![egui::pos2(o.x + w * 0.25, o.y + h * 0.52), egui::pos2(o.x + w * 0.43, o.y + h * 0.70), egui::pos2(o.x + w * 0.76, o.y + h * 0.31)];
        painter.add(egui::Shape::line(pts, egui::Stroke::new(2.2, pal().ink())));
    } else {
        painter.rect_stroke(rect, r, egui::Stroke::new(1.5, if hovered && enabled { pal().muted } else { pal().faint }), egui::StrokeKind::Inside);
    }
}

/// Case à cocher + libellé, toute la ligne est cliquable. Grisée si l'`ui` est désactivée (`add_enabled_ui`).
pub fn checkbox(ui: &mut egui::Ui, on: &mut bool, label: impl Into<String>) -> egui::Response {
    const BOX: f32 = 18.0;
    let enabled = ui.is_enabled();
    let (font, color) = (egui::FontId::proportional(13.0), if enabled { pal().text } else { pal().faint });
    // en fenêtre étroite, un libellé plus large que toute la carte passe à la ligne
    let wrap = if crate::layout::tight(ui) { (ui.max_rect().width() - BOX - 9.0).max(60.0) } else { f32::INFINITY };
    let galley = ui.painter().layout(label.into(), font, color, wrap);
    let size = egui::vec2(BOX + 9.0 + galley.size().x, BOX.max(galley.size().y) + 6.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let box_rect = snap(ui, egui::Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - BOX / 2.0), egui::vec2(BOX, BOX)));
    paint_check_box(ui.painter(), box_rect, *on, resp.hovered(), enabled);
    ui.painter().galley(egui::pos2(box_rect.right() + 9.0, rect.center().y - galley.size().y / 2.0), galley, if enabled { pal().text } else { pal().faint });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Puce de filtre : remplissage doux, jaune translucide avec filet d'accent quand elle est active.
pub fn chip(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let font = egui::FontId::new(12.0, crate::fonts::medium());
    let size = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text).size();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size.x + 22.0, 26.0), egui::Sense::click());
    let rect = snap(ui, rect);
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.12);
    let r = CornerRadius::same(13);
    if selected {
        ui.painter().rect_filled(rect, r, alpha(pal().accent, 34));
        ui.painter().rect_stroke(rect, r, Stroke::new(1.0, alpha(pal().accent, 102)), egui::StrokeKind::Inside);
    } else {
        ui.painter().rect_filled(rect, r, mix(pal().panel2, pal().hover, t));
    }
    let fg = if selected { pal().accent } else { mix(pal().muted, pal().text, t) };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, font, fg);
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, 13);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Groupe de choix exclusifs : un rail creusé qui porte des `segment`. À réserver aux groupes courts (2 à 5 choix) ;
/// les longues listes de filtres restent des puces.
pub fn segmented<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new().fill(pal().bg).stroke(Stroke::new(1.0, alpha(pal().text, 14))).corner_radius(CornerRadius::same(RADIUS + 3)).inner_margin(Margin::same(3)).show(ui, |ui| {
        // les segments déclarent leur largeur (voir `segment`) : s'ils ne tiennent pas sur une ligne, le rail en prend plusieurs
        // `unique_id` et non `scope_id`, que les cartes voisines partagent : chaque rail prendrait la largeur du dernier dessiné
        let id = ui.unique_id().with("rail");
        let natural = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        let wrap = crate::layout::tight(ui) && natural > ui.available_width();
        ui.data_mut(|d| d.insert_temp(rail_id(), 0.0f32));
        let row = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add(ui)
        };
        let inner = if wrap { ui.horizontal_wrapped(row).inner } else { ui.horizontal(row).inner };
        let measured = ui.data(|d| d.get_temp::<f32>(rail_id())).unwrap_or(0.0);
        if (measured - natural).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, measured));
            ui.ctx().request_repaint();
        }
        inner
    })
    .inner
}

/// Largeur cumulée des segments du rail en cours de dessin.
fn rail_id() -> egui::Id {
    egui::Id::NULL.with("segmented_rail")
}

/// Un choix dans un `segmented` : fond animé au survol, segment actif en remplissage plein.
pub fn segment(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let font = egui::FontId::new(12.5, crate::fonts::medium());
    let size = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text).size();
    ui.data_mut(|d| *d.get_temp_mut_or_default::<f32>(rail_id()) += size.x + 28.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size.x + 26.0, CTRL_H - 6.0), egui::Sense::click());
    let rect = snap(ui, rect);
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.12);
    let sel = ui.ctx().animate_bool_with_time(resp.id.with("sel"), selected, 0.14);
    let r = CornerRadius::same(RADIUS);
    ui.painter().rect_filled(rect, r, mix(pal().bg, pal().panel2, sel.max(t * 0.5)));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, font, mix(mix(pal().muted, pal().text, t), pal().text, sel));
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, RADIUS);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Choix exclusif parmi plusieurs valeurs : comme `ui.selectable_value`, dans un `segmented`.
pub fn choice<T: PartialEq>(ui: &mut egui::Ui, current: &mut T, value: T, label: &str) -> egui::Response {
    let mut resp = segment(ui, *current == value, label);
    if resp.clicked() && *current != value {
        *current = value;
        resp.mark_changed();
    }
    resp
}

/// Interrupteur on/off : le bouton glisse.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(34.0, 20.0), egui::Sense::click());
    let rect = snap(ui, rect);
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id.with("on"), *on, 0.16);
    ui.painter().rect_filled(rect, CornerRadius::same(10), mix(pal().border, pal().green, t));
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    let c = egui::pos2(x, rect.center().y);
    ui.painter().circle_filled(c + egui::vec2(0.0, 1.0), 8.0, Color32::from_black_alpha(60));
    ui.painter().circle_filled(c, 8.0, if pal().is_dark() { mix(pal().text, pal().bg, 0.06) } else { Color32::WHITE });
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, 10);
    }
    changed
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BtnKind {
    /// remplissage doux, sans contour
    Normal,
    /// jaune plein : l'action principale de l'écran, avec parcimonie
    Primary,
    /// sans fond au repos : actions secondaires dans une ligne dense
    Ghost,
}

/// Dessine un bouton (texte ou icône Lucide) : fond animé au survol, appui d'un pixel, anneau de focus clavier, grisé si désactivé.
fn paint_button(ui: &mut egui::Ui, label: &str, icon: bool, kind: BtnKind, h: f32) -> egui::Response {
    let enabled = ui.is_enabled();
    let small = h <= CTRL_H_SM;
    let font = if icon { egui::FontId::new(14.0, crate::icons::family()) } else { egui::FontId::new(if small { 12.0 } else { 12.5 }, crate::fonts::medium()) };
    let tw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text).size().x;
    let w = if icon { h } else { tw + if small { 20.0 } else { 28.0 } };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let rect = snap(ui, rect);
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered() && enabled, 0.12);
    let down = resp.is_pointer_button_down_on() && enabled;
    let (mut fill, mut fg) = match kind {
        BtnKind::Normal => (mix(pal().panel2, pal().hover, t), pal().text),
        BtnKind::Primary => (mix(pal().accent, if pal().is_dark() { Color32::WHITE } else { Color32::BLACK }, 0.18 * t), pal().ink()),
        BtnKind::Ghost => (alpha(pal().hover, (t * 255.0) as u8), mix(pal().muted, pal().text, t)),
    };
    if down {
        fill = mix(fill, Color32::BLACK, 0.12);
    }
    if !enabled {
        fill = fill.gamma_multiply(0.4);
        fg = fg.gamma_multiply(0.4);
    }
    ui.painter().rect_filled(rect, CornerRadius::same(if small { RADIUS - 2 } else { RADIUS }), fill);
    ui.painter().text(rect.center() + egui::vec2(0.0, if down { 1.0 } else { 0.0 }), egui::Align2::CENTER_CENTER, label, font, fg);
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, if small { RADIUS - 2 } else { RADIUS });
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Bouton courant. Hauteur `CTRL_H`.
pub fn button(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    paint_button(ui, &label.into(), false, BtnKind::Normal, CTRL_H)
}

/// Bouton compact pour une ligne dense (liste, tableau). Hauteur `CTRL_H_SM`.
pub fn button_small(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    paint_button(ui, &label.into(), false, BtnKind::Normal, CTRL_H_SM)
}

/// Bouton compact sans fond au repos (« Réinitialiser » à côté d'une valeur).
pub fn button_ghost_small(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    paint_button(ui, &label.into(), false, BtnKind::Ghost, CTRL_H_SM)
}

/// Bouton de l'action principale d'un écran : jaune plein, texte sombre. Un seul par écran.
pub fn primary_button(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    paint_button(ui, &label.into(), false, BtnKind::Primary, CTRL_H)
}

/// `primary_button` réduit à une icône (barre latérale réduite) : ajouter le texte au survol.
pub fn primary_icon_button(ui: &mut egui::Ui, glyph: &str) -> egui::Response {
    paint_button(ui, glyph, true, BtnKind::Primary, CTRL_H)
}

/// Bouton carré à icône Lucide (précédent / suivant, zoom…). Grisé quand `enabled` est faux.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, enabled: bool) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| paint_button(ui, glyph, true, BtnKind::Normal, CTRL_H)).inner
}

/// Fond creusé d'un champ (survolé : un cran plus sombre), puis anneau de focus. Renvoie le rectangle du champ.
fn field_frame(ui: &mut egui::Ui, width: f32) -> (egui::Rect, f32) {
    let w = if width.is_finite() { width } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, CTRL_H), egui::Sense::hover());
    let rect = snap(ui, rect);
    let hov = ui.rect_contains_pointer(rect);
    let t = ui.ctx().animate_bool_with_time(egui::Id::new(("field", rect.min.x as i32, rect.min.y as i32)), hov, 0.12);
    ui.painter().rect_filled(rect, CornerRadius::same(RADIUS), mix(pal().bg, Color32::BLACK, 0.3 * t));
    (rect, t)
}

/// Rend un `Ui` enfant sans aucun cadre natif : le champ dessiné par `field_frame` fait le décor.
fn bare_child(ui: &mut egui::Ui, rect: egui::Rect) -> egui::Ui {
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    c.spacing_mut().interact_size = egui::vec2(0.0, CTRL_H);
    c.spacing_mut().button_padding = egui::vec2(0.0, 0.0);
    let w = &mut c.visuals_mut().widgets;
    for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.bg_fill = Color32::TRANSPARENT;
        s.weak_bg_fill = Color32::TRANSPARENT;
        s.bg_stroke = Stroke::NONE;
        s.expansion = 0.0;
    }
    c
}

/// Champ texte sur une ligne : fond creusé, anneau de focus jaune. `width` = `f32::INFINITY` pour remplir la ligne.
pub fn text_input(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    line_input(ui, egui::TextEdit::singleline(text), hint, width)
}

/// Le même champ pour un mot de passe : des points à la place des lettres, `max` caractères au plus.
pub fn password_input(ui: &mut egui::Ui, text: &mut String, hint: &str, max: usize) -> egui::Response {
    line_input(ui, egui::TextEdit::singleline(text).password(true).char_limit(max), hint, f32::INFINITY)
}

fn line_input(ui: &mut egui::Ui, edit: egui::TextEdit<'_>, hint: &str, width: f32) -> egui::Response {
    let (rect, _) = field_frame(ui, width);
    let mut c = bare_child(ui, rect.shrink2(egui::vec2(10.0, 0.0)));
    let edit = edit.frame(Frame::NONE).hint_text(RichText::new(hint).color(pal().faint)).desired_width(f32::INFINITY).align(egui::Align2::LEFT_CENTER).min_size(egui::vec2(0.0, CTRL_H));
    let resp = c.add(edit);
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, RADIUS);
    }
    resp
}

/// Champ numérique à glisser, à saisir ou à ajuster avec les deux flèches : fond creusé, hauteur `CTRL_H`.
/// `accent` = valeur personnalisée (texte jaune).
pub fn drag_value(ui: &mut egui::Ui, lang: crate::settings::Lang, v: &mut f64, range: std::ops::RangeInclusive<f64>, speed: f64, suffix: &str, accent: bool) -> egui::Response {
    const ARROWS_W: f32 = 22.0;
    let (rect, _) = field_frame(ui, 104.0);
    let arrows = egui::Rect::from_min_max(egui::pos2(rect.right() - ARROWS_W - 3.0, rect.top() + 2.0), egui::pos2(rect.right() - 3.0, rect.bottom() - 2.0));
    let field = egui::Rect::from_min_max(egui::pos2(rect.left() + 11.0, rect.top()), egui::pos2(arrows.left() - 2.0, rect.bottom()));
    let mut c = bare_child(ui, field);
    if accent {
        c.visuals_mut().override_text_color = Some(pal().accent);
    }
    let (lo, hi) = (*range.start(), *range.end());
    let step = if hi - lo <= 10.0 { 0.1 } else { 1.0 };
    let decimal = crate::i18n::tr(lang, "fmt.decimal");
    let field_value = egui::DragValue::new(v)
        .range(range)
        .speed(speed)
        .suffix(suffix.to_string())
        .custom_formatter(move |n, decimals| egui::emath::format_with_decimals_in_range(n, decimals).replace('.', decimal))
        .custom_parser(|s| s.chars().filter(|c| !c.is_whitespace()).collect::<String>().replace(',', ".").replace('−', "-").parse().ok());
    let mut resp = c.add(field_value);
    // flèches haut / bas : un pas par clic
    let half = arrows.height() / 2.0;
    for (i, (glyph, dir)) in [(crate::icons::CHEV_UP, 1.0), (crate::icons::CHEV_DOWN, -1.0)].into_iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(arrows.left(), arrows.top() + half * i as f32), egui::vec2(arrows.width(), half));
        let hit = ui.interact(r, resp.id.with(("step", i)), egui::Sense::click());
        if hit.hovered() {
            ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(4), alpha(pal().text, 18));
        }
        crate::icons::paint(ui, r.center(), glyph, 10.5, if hit.hovered() { pal().text } else { pal().faint });
        if hit.clicked() {
            *v = ((*v + dir * step) * 100.0).round() / 100.0;
            *v = v.clamp(lo, hi);
            resp.mark_changed();
        }
        hit.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if resp.has_focus() || resp.dragged() {
        focus_ring(ui.painter(), rect, RADIUS);
    }
    resp
}

/// En-tête repliable : chevron Lucide qui pivote à l'ouverture (à la place du triangle d'egui). Le contenu n'est dessiné que déplié.
pub fn collapsing<R>(ui: &mut egui::Ui, id_salt: impl std::hash::Hash + std::fmt::Debug, title: RichText, body: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    egui::CollapsingHeader::new(title)
        .id_salt(id_salt)
        .icon(|ui, openness, resp| {
            let color = if resp.hovered() { pal().text } else { pal().muted };
            let galley = ui.painter().layout_no_wrap(crate::icons::CHEV_RIGHT.to_string(), egui::FontId::new(13.0, crate::icons::family()), color);
            // `TextShape` attend le coin haut-gauche du texte ; la rotation se fait autour du centre
            let top_left = resp.rect.center() - galley.size() / 2.0;
            let shape = egui::epaint::TextShape::new(top_left, galley, color).with_angle_and_anchor(openness * std::f32::consts::FRAC_PI_2, egui::Align2::CENTER_CENTER);
            ui.painter().add(shape);
        })
        .show(ui, body)
        .body_returned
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

/// Le texte abrégé après un mot entier, jamais au milieu d'un nombre : « 12 3… » se lirait comme un autre montant. Un mot plus long que
/// la cellule reste coupé par `truncate`, s'il ne contient pas de chiffre.
fn cut_at_word(ui: &egui::Ui, text: RichText) -> egui::WidgetText {
    let full = text.text().to_string();
    let whole = egui::WidgetText::from(text);
    if !full.contains(|c: char| c.is_ascii_digit()) {
        return whole;
    }
    // la mise en forme du texte entier, appliquée à son début
    let job = whole.clone().into_layout_job(ui.style(), egui::FontSelection::Default, egui::Align::Center);
    let format = job.sections[0].format.clone();
    let mut end = full.len();
    while let Some(at) = full[..end].rfind(' ') {
        end = at;
        let short = egui::text::LayoutJob::single_section(format!("{}…", full[..end].trim_end_matches([' ', '·', ':', ',', '—'])), format.clone());
        if ui.painter().layout_job(short.clone()).size().x <= ui.available_width() {
            return short.into();
        }
    }
    whole
}

/// Texte d'une cellule : tronqué avec « … » plutôt que renvoyé à la ligne.
pub fn cell_text(ui: &mut egui::Ui, text: RichText) {
    if crate::layout::tight(ui) && crate::layout::width_of(ui, &text) > ui.available_width() {
        ui.add(egui::Label::new(cut_at_word(ui, text)).truncate());
        return;
    }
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
    let rect = snap(ui, rect);
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(6), alpha(pal().accent, 38));
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 5.0), egui::vec2(3.0, h - 10.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), pal().accent);
    } else if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal().panel2);
    }
    let line_y = snap_line_y(ui, rect.bottom());
    ui.painter().line_segment([egui::pos2(rect.left() + 6.0, line_y), egui::pos2(rect.right() - 6.0, line_y)], Stroke::new(1.0, alpha(pal().border, 110)));
    lay_cells(ui, rect, widths, cell);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Pastille « ? » : au survol, une bulle d'aide qui explique le mot ou le chiffre à côté.
pub fn help(ui: &mut egui::Ui, tip: &str) {
    let inner = Frame::new()
        .stroke(Stroke::new(1.0, pal().faint))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new("?").size(10.0).color(pal().muted).strong()).selectable(false));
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
