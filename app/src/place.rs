//! Puts the panel next to the tray icon without leaving the screen.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Size in physical pixels on a screen with this scaling, no taller than fits.
pub fn size(content: (f64, f64), scale: f64, area: Rect, gap: f64) -> (f64, f64) {
    ((content.0 * scale).round(), (content.1 * scale).ceil().min(area.h - 2.0 * gap).max(1.0))
}

/// Top left corner for a panel of `size`. The work area excludes the taskbar
/// and menu bar. Without an icon it goes to the corner where icons live.
pub fn beside(icon: Option<Rect>, size: (f64, f64), area: Rect, gap: f64, bar_on_top: bool) -> (f64, f64) {
    let (right, bottom) = (area.x + area.w, area.y + area.h);
    let (x, y) = match icon {
        Some(i) => {
            let above = i.y + i.h / 2.0 > area.y + area.h / 2.0;
            (i.x + i.w / 2.0 - size.0 / 2.0, if above { i.y - size.1 - gap } else { i.y + i.h + gap })
        }
        None => (right, if bar_on_top { area.y } else { bottom }),
    };
    let fit = |v: f64, low: f64, high: f64| v.min(high).max(low);
    (fit(x, area.x + gap, right - size.0 - gap), fit(y, area.y + gap, bottom - size.1 - gap))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (340.0, 400.0);

    #[test]
    fn size_follows_the_scaling_of_the_screen() {
        let area = Rect { x: 0.0, y: 0.0, w: 2560.0, h: 1392.0 };
        assert_eq!(size((380.0, 514.0), 1.0, area, 8.0), (380.0, 514.0));
        assert_eq!(size((380.0, 514.0), 1.25, area, 10.0), (475.0, 643.0));
        assert_eq!(size((380.0, 514.0), 1.5, area, 12.0), (570.0, 771.0));
        assert_eq!(size((380.0, 900.0), 2.0, area, 16.0), (760.0, 1360.0));
    }

    #[test]
    fn hangs_below_a_menu_bar() {
        let area = Rect { x: 0.0, y: 30.0, w: 1500.0, h: 900.0 };
        let icon = Rect { x: 900.0, y: 0.0, w: 30.0, h: 30.0 };
        assert_eq!(beside(Some(icon), SIZE, area, 8.0, true), (745.0, 38.0));
    }

    #[test]
    fn sits_above_a_taskbar_and_inside_the_right_edge() {
        let area = Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1032.0 };
        let icon = Rect { x: 1800.0, y: 1040.0, w: 24.0, h: 40.0 };
        assert_eq!(beside(Some(icon), SIZE, area, 8.0, false), (1572.0, 624.0));
    }

    #[test]
    fn works_on_a_screen_left_of_the_main_one() {
        let area = Rect { x: -1920.0, y: 0.0, w: 1920.0, h: 1032.0 };
        let icon = Rect { x: -20.0, y: 1040.0, w: 24.0, h: 40.0 };
        assert_eq!(beside(Some(icon), SIZE, area, 8.0, false).0, -348.0);
    }

    #[test]
    fn a_panel_taller_than_the_screen_keeps_its_top_visible() {
        let area = Rect { x: 0.0, y: 0.0, w: 800.0, h: 300.0 };
        assert_eq!(beside(None, SIZE, area, 8.0, false), (452.0, 8.0));
    }
}
