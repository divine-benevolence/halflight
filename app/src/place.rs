//! Puts the panel next to the tray icon without leaving the screen.
//!
//! Each system has one unit that means the same on all screens, and everything
//! here is in that unit: pixels on Windows, points on a Mac. Tauri reports
//! "physical" positions on both, but on a Mac those are points multiplied by
//! the scaling of whichever screen they came from, so two of them can't be
//! compared before that is undone.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn divided(&self, by: f64) -> Rect {
        Rect { x: self.x / by, y: self.y / by, w: self.w / by, h: self.h / by }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub bounds: Rect,
    /// Without the taskbar, menu bar and Dock.
    pub area: Rect,
    pub scale: f64,
}

/// The screen with the icon on it. `None` if there is no icon yet, or its
/// screen has been unplugged.
pub fn screen_of(icon: Option<Rect>, screens: &[Screen]) -> Option<Screen> {
    let at = icon?.center();
    screens.iter().find(|s| s.bounds.contains(at)).copied()
}

/// On a Mac: the clicked icon in points. `reported` is multiplied by the
/// scaling of its screen, and the pointer tells which screen that is. Without
/// that clue the same numbers can fit two screens.
pub fn icon_in_points(reported: Rect, pointer: Option<(f64, f64)>, screens: &[Screen]) -> Option<Rect> {
    let fits = |s: &&Screen| s.bounds.contains(reported.divided(s.scale).center());
    let under_pointer = screens.iter().filter(|s| pointer.is_some_and(|p| s.bounds.contains(p))).find(fits);
    under_pointer.or_else(|| screens.iter().find(fits)).map(|s| reported.divided(s.scale))
}

/// Size on a screen with this scaling, no taller than fits.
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

    /// A Retina laptop with two ordinary monitors to its right.
    fn mac_desk() -> [Screen; 3] {
        let screen = |x, w, h, scale| Screen {
            bounds: Rect { x, y: 0.0, w, h },
            area: Rect { x, y: 30.0, w, h: h - 30.0 },
            scale,
        };
        [screen(0.0, 1512.0, 982.0, 2.0), screen(1512.0, 2560.0, 1440.0, 1.0), screen(4072.0, 2560.0, 1440.0, 1.0)]
    }

    #[test]
    fn mac_icon_is_found_on_the_screen_that_was_clicked() {
        let desk = mac_desk();
        // At 1200 points on the laptop. Reported as 2400, which would also be
        // a perfectly good place on the second screen.
        let on_laptop = Rect { x: 2400.0, y: 0.0, w: 60.0, h: 60.0 };
        let icon = icon_in_points(on_laptop, Some((1210.0, 12.0)), &desk).unwrap();
        assert_eq!(icon, Rect { x: 1200.0, y: 0.0, w: 30.0, h: 30.0 });
        assert_eq!(screen_of(Some(icon), &desk), Some(desk[0]));

        // The same numbers, but clicked in the menu bar of the second screen.
        let on_second = Rect { x: 2400.0, y: 0.0, w: 30.0, h: 30.0 };
        let icon = icon_in_points(on_second, Some((2410.0, 12.0)), &desk).unwrap();
        assert_eq!(icon, on_second);
        assert_eq!(screen_of(Some(icon), &desk), Some(desk[1]));

        // Opened from the keyboard, with the pointer somewhere else.
        let on_third = Rect { x: 6000.0, y: 0.0, w: 30.0, h: 30.0 };
        assert_eq!(icon_in_points(on_third, Some((10.0, 500.0)), &desk), Some(on_third));
    }

    #[test]
    fn mac_panel_is_as_large_on_every_screen() {
        let desk = mac_desk();
        for (screen, x) in [(desk[0], 1200.0), (desk[1], 3000.0), (desk[2], 6000.0)] {
            let icon = Some(Rect { x, y: 0.0, w: 30.0, h: 30.0 });
            assert_eq!(screen_of(icon, &desk), Some(screen));
            let s = size((380.0, 514.0), 1.0, screen.area, 8.0);
            assert_eq!(s, (380.0, 514.0));
            let (px, py) = beside(icon, s, screen.area, 8.0, true);
            assert_eq!((px, py), (x + 15.0 - 190.0, 38.0));
        }
    }

    #[test]
    fn an_unplugged_screen_is_not_used() {
        let icon = Some(Rect { x: 6000.0, y: 0.0, w: 30.0, h: 30.0 });
        assert_eq!(screen_of(icon, &mac_desk()[..2]), None);
        assert_eq!(screen_of(None, &mac_desk()), None);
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
