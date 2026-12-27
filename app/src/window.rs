//! Position, taille, écran et état (agrandie, plein écran) de la fenêtre, retrouvés au lancement suivant.
//! La mémorisation d'eframe garde la dernière position « normale » : une fenêtre déplacée puis agrandie sur un autre écran
//! rouvrirait sur l'ancien. Ici la position suit toujours l'écran où se trouve la fenêtre.

use serde::{Deserialize, Serialize};

/// `[gauche, haut, droite, bas]` en pixels.
pub type Bounds = [i32; 4];

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
pub struct Place {
    /// taille et position de la fenêtre ni agrandie ni en plein écran
    pub normal: Bounds,
    pub maximized: bool,
    pub fullscreen: bool,
}

/// Une position dont le centre n'est pas sur `screen` est recentrée dessus (même taille, au plus celle de l'écran).
fn moved_onto(normal: Bounds, screen: Bounds) -> Bounds {
    let [l, t, r, b] = normal;
    let (cx, cy) = ((l + r) / 2, (t + b) / 2);
    if cx >= screen[0] && cx < screen[2] && cy >= screen[1] && cy < screen[3] {
        return normal;
    }
    let (w, h) = ((r - l).min(screen[2] - screen[0]), (b - t).min(screen[3] - screen[1]));
    let (x, y) = ((screen[0] + screen[2] - w) / 2, (screen[1] + screen[3] - h) / 2);
    [x, y, x + w, y + h]
}

/// Ce qu'il faut retenir d'après ce que Windows rapporte. En plein écran, `rect` couvre l'écran et ne dit rien de la fenêtre
/// normale : on garde la précédente (taille et « agrandie »).
fn remember(previous: Option<Place>, rect: Bounds, maximized: bool, fullscreen: bool, screen: Bounds) -> Place {
    let (normal, maximized) = match previous {
        Some(p) if fullscreen => (p.normal, p.maximized),
        _ => (rect, maximized),
    };
    let normal = if maximized || fullscreen { moved_onto(normal, screen) } else { normal };
    Place { normal, maximized, fullscreen }
}

#[cfg(windows)]
mod win {
    use super::{Bounds, Place};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const SW_HIDE: u32 = 0;
    const SW_SHOWMINIMIZED: u32 = 2;
    const SW_SHOWMAXIMIZED: u32 = 3;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    #[repr(C)]
    #[derive(Default)]
    struct WindowPlacement {
        length: u32,
        flags: u32,
        show_cmd: u32,
        min_position: [i32; 2],
        max_position: [i32; 2],
        normal_position: Bounds,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        monitor: Bounds,
        work: Bounds,
        flags: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetWindowPlacement(window: isize, placement: *mut WindowPlacement) -> i32;
        fn SetWindowPlacement(window: isize, placement: *const WindowPlacement) -> i32;
        fn MonitorFromWindow(window: isize, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    }

    fn hwnd(window: &impl HasWindowHandle) -> Option<isize> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    fn placement(window: isize) -> Option<WindowPlacement> {
        let mut p = WindowPlacement { length: std::mem::size_of::<WindowPlacement>() as u32, ..Default::default() };
        // SAFETY: `window` est la fenêtre de l'application, `p` a la taille annoncée.
        (unsafe { GetWindowPlacement(window, &mut p) } != 0).then_some(p)
    }

    /// `None` : fenêtre réduite dans la barre des tâches, on garde ce qu'on savait.
    pub fn capture(window: &impl HasWindowHandle, fullscreen: bool, previous: Option<Place>) -> Option<Place> {
        let window = hwnd(window)?;
        let p = placement(window)?;
        if p.show_cmd == SW_SHOWMINIMIZED {
            return None;
        }
        let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
        // SAFETY: même fenêtre ; `info` a la taille annoncée.
        if unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info) } == 0 {
            return None;
        }
        Some(super::remember(previous, p.normal_position, p.show_cmd == SW_SHOWMAXIMIZED, fullscreen, info.work))
    }

    /// Place la fenêtre encore cachée. Windows la ramène à l'écran si son moniteur a disparu.
    pub fn place(window: &impl HasWindowHandle, place: &Place) {
        let Some(window) = hwnd(window) else { return };
        let Some(mut p) = placement(window) else { return };
        p.show_cmd = SW_HIDE;
        p.normal_position = place.normal;
        // deux fois : en changeant d'écran, Windows peut remettre la taille à l'échelle du nouvel écran au premier passage
        for _ in 0..2 {
            // SAFETY: structure lue par `GetWindowPlacement`, seuls l'affichage et la position sont modifiés.
            unsafe { SetWindowPlacement(window, &p) };
        }
    }
}

/// À la création : position d'abord, puis agrandie / plein écran sur cet écran-là (par eframe, qui en garde l'état).
pub fn restore(cc: &eframe::CreationContext<'_>, place: Option<Place>) {
    use eframe::egui::ViewportCommand;
    let Some(place) = place else { return };
    #[cfg(windows)]
    win::place(cc, &place);
    if place.maximized {
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
    }
    if place.fullscreen {
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
    }
}

/// L'état actuel à retenir, ou `None` s'il n'y a rien à changer.
pub fn capture(frame: &eframe::Frame, fullscreen: bool, previous: Option<Place>) -> Option<Place> {
    #[cfg(windows)]
    return win::capture(frame, fullscreen, previous);
    #[cfg(not(windows))]
    {
        let _ = (frame, fullscreen, previous);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Bounds = [0, 0, 1920, 1040];
    const RIGHT: Bounds = [1920, 0, 4480, 1400];

    #[test]
    fn a_maximized_window_reopens_on_its_current_screen() {
        let normal = [100, 100, 1380, 900];
        // agrandie sur l'écran de droite alors que la dernière position normale était à gauche
        let p = remember(None, normal, true, false, RIGHT);
        assert_eq!(p, Place { normal: [2560, 300, 3840, 1100], maximized: true, fullscreen: false });
        // déjà sur le bon écran : rien ne bouge
        assert_eq!(remember(Some(p), normal, true, false, LEFT).normal, normal);
        // fenêtre normale à cheval : telle quelle
        assert_eq!(remember(None, [1000, 0, 2280, 800], false, false, RIGHT).normal, [1000, 0, 2280, 800]);
    }

    #[test]
    fn full_screen_keeps_the_normal_window_and_follows_the_screen() {
        let before = Place { normal: [100, 100, 1380, 900], maximized: true, fullscreen: false };
        let full = remember(Some(before), RIGHT, false, true, RIGHT);
        assert_eq!(full, Place { normal: [2560, 300, 3840, 1100], maximized: true, fullscreen: true });
        assert_eq!(remember(Some(full), RIGHT, false, true, RIGHT), full);
    }

    #[test]
    fn a_window_larger_than_the_new_screen_is_shrunk() {
        assert_eq!(moved_onto([2000, 0, 4400, 1300], LEFT), LEFT);
    }
}
