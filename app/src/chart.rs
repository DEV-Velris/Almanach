//! Courbe simple (aire + ligne) pour les historiques : argent, stock d'un produit...
use crate::i18n::{tr, trf};
use crate::settings::Lang;
use crate::theme::*;
use eframe::egui::{self, Color32, Stroke};

/// Centre d'une étiquette de l'axe, gardé à 20 px des bords ; au milieu si le graphique est trop étroit pour ça (`clamp` paniquerait).
fn label_x(x: f32, left: f32, right: f32) -> f32 {
    if right - left < 40.0 {
        (left + right) / 2.0
    } else {
        x.clamp(left + 20.0, right - 20.0)
    }
}

/// `pts` = (heure de jeu absolue = jour*24+heure, valeur). `value_fmt` formate les valeurs des extrêmes (affichées en légende).
pub fn line_chart(ui: &mut egui::Ui, lang: Lang, pts: &[(f64, f64)], height: f32, color: Color32, value_fmt: &dyn Fn(f64) -> String) {
    line_chart_or(ui, lang, pts, height, color, value_fmt, tr(lang, "chart.empty"));
}

/// Comme `line_chart`, avec le texte à montrer tant qu'il n'y a pas deux points.
pub fn line_chart_or(ui: &mut egui::Ui, lang: Lang, pts: &[(f64, f64)], height: f32, color: Color32, value_fmt: &dyn Fn(f64) -> String, empty: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    if pts.len() < 2 {
        let galley = ui.painter().layout(empty.to_string(), egui::FontId::proportional(12.0), pal().muted, rect.width());
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, pal().muted);
        return;
    }
    let plot = egui::Rect::from_min_max(rect.min + egui::vec2(0.0, 6.0), rect.max - egui::vec2(0.0, 20.0));
    let (x0, x1) = (pts.first().unwrap().0, pts.last().unwrap().0.max(pts.first().unwrap().0 + 1.0));
    let (mut lo, mut hi) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    if (hi - lo).abs() < 1e-9 {
        lo -= 1.0;
        hi += 1.0;
    }
    let sx = |x: f64| plot.left() + ((x - x0) / (x1 - x0)) as f32 * plot.width();
    let sy = |y: f64| plot.bottom() - ((y - lo) / (hi - lo)) as f32 * plot.height();
    for k in 0..4 {
        let y = plot.top() + plot.height() * k as f32 / 3.0;
        ui.painter().line_segment([egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)], Stroke::new(1.0, pal().border));
    }
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34);
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        ui.painter().add(egui::Shape::convex_polygon(vec![egui::pos2(sx(a.0), plot.bottom()), egui::pos2(sx(a.0), sy(a.1)), egui::pos2(sx(b.0), sy(b.1)), egui::pos2(sx(b.0), plot.bottom())], fill, Stroke::NONE));
    }
    let line: Vec<egui::Pos2> = pts.iter().map(|p| egui::pos2(sx(p.0), sy(p.1))).collect();
    ui.painter().add(egui::Shape::line(line, Stroke::new(2.0, color)));
    ui.painter().text(egui::pos2(plot.left() + 2.0, plot.top() + 2.0), egui::Align2::LEFT_TOP, value_fmt(hi), egui::FontId::proportional(10.0), pal().faint);
    // cinq repères de jour, trois quand ils se toucheraient
    let widest = || crate::layout::width_of(ui, &egui::RichText::new(trf(lang, "chart.day", &[("n", &((x1 / 24.0) as i64))])).size(11.0));
    let step = if crate::layout::tight(ui) && plot.width() / 4.0 - 20.0 < widest() + 6.0 { 2 } else { 1 };
    for k in (0..5).step_by(step) {
        let x = x0 + (x1 - x0) * k as f64 / 4.0;
        let day = (x / 24.0).floor() as i64;
        ui.painter().text(egui::pos2(label_x(sx(x), plot.left(), plot.right()), rect.bottom() - 6.0), egui::Align2::CENTER_CENTER, trf(lang, "chart.day", &[("n", &day)]), egui::FontId::proportional(11.0), pal().faint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_never_panic_on_a_narrow_chart() {
        assert_eq!(label_x(0.0, 0.0, 100.0), 20.0);
        assert_eq!(label_x(99.0, 0.0, 100.0), 80.0);
        assert_eq!(label_x(50.0, 0.0, 100.0), 50.0);
        assert_eq!(label_x(5.0, 10.0, 30.0), 20.0);
    }
}
