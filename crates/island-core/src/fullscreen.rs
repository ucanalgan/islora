//! Whether something is full screen where the island is. Windows reports full
//! screen for the whole session: for an app on any screen, for the bare desktop
//! once nothing else is open, and for an invisible overlay that spans a screen.
//! So the island hides only when a window fills its own screen in front of it,
//! and either Windows reports full screen or that window is plainly a full
//! screen app, as Windows' word can be missing.

use std::ops::ControlFlow;

/// A window that fills the island's screen in front of the island.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cover {
    /// Tells one window from another.
    pub window: isize,
    /// It is an app without a title bar that has the focus, which is enough to
    /// call it full screen without Windows' word.
    pub focused_app: bool,
}

#[derive(Clone, Copy, Default)]
pub struct FullscreenWatch {
    reported: bool,
    cover: Option<Cover>,
    /// The last covering window seen as a focused app. It stays full screen
    /// while another screen has the focus.
    known_app: Option<isize>,
}

impl FullscreenWatch {
    /// Windows said something is, or no longer is, full screen.
    pub fn report(&mut self, on: bool, cover: Option<Cover>) {
        self.reported = on;
        self.see(cover);
    }

    /// Another window came to the front, which Windows may not report: it sees no
    /// change from the desktop, which it calls full screen, to an app that is.
    /// What Windows says now still counts, as a screen it does not notify about.
    pub fn front_changed(&mut self, reported: bool, cover: Option<Cover>) {
        self.reported |= reported;
        self.see(cover);
    }

    fn see(&mut self, cover: Option<Cover>) {
        self.known_app = cover
            .filter(|cover| cover.focused_app || self.known_app == Some(cover.window))
            .map(|cover| cover.window);
        self.cover = cover;
    }

    /// The full screen app that counts without Windows' word. Windows may not
    /// say when it leaves full screen either, so its window has to be watched.
    pub fn known_app(&self) -> Option<isize> {
        self.known_app
    }

    pub fn active(&self) -> bool {
        self.cover.is_some() && (self.reported || self.known_app.is_some())
    }
}

/// A rectangle in virtual screen pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub fn intersects(self, other: ScreenRect) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }

    pub fn contains(self, other: ScreenRect) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }
}

/// Whether the window in front of the island fills the island's screen in
/// fullscreen mode. Maximized windows can also fill it when the taskbar hides.
pub fn fills_screen(window: ScreenRect, screen: ScreenRect, maximized: bool) -> bool {
    !maximized && window.contains(screen)
}

/// Decides whether to continue past an intersecting window or stop with
/// its fullscreen coverage.
pub fn scan_step(window: ScreenRect, screen: ScreenRect, maximized: bool) -> ControlFlow<bool> {
    if fills_screen(window, screen, maximized) {
        ControlFlow::Break(true)
    } else if maximized {
        ControlFlow::Break(false)
    } else {
        ControlFlow::Continue(())
    }
}

/// Whether a window Windows calls maximized is still shown as a window, with a
/// title bar or a resize frame. A browser going full screen from a maximized
/// window drops both but stays maximized to Windows.
pub fn maximized_as_a_window(zoomed: bool, has_caption: bool, has_resize_frame: bool) -> bool {
    zoomed && (has_caption || has_resize_frame)
}

/// Start, search, Task View, the Alt+Tab switcher and the like. They take the
/// focus and can span the screen, but are gone again in a moment.
const SHELL_PANELS: [&str; 5] = [
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "TaskSwitcherWnd",
    "ForegroundStaging",
];

/// Whether a focused window over the whole screen can be trusted to be a full
/// screen app without Windows' word: no title bar, and not part of the shell.
pub fn may_be_app(class: &str, has_caption: bool) -> bool {
    !has_caption && !SHELL_PANELS.contains(&class)
}

/// The windows of the desktop and the taskbar, which Windows wrongly counts as
/// full screen. They are looked past for the window in front of the island.
pub fn is_desktop_class(name: &str) -> bool {
    matches!(
        name,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_going_full_screen_while_maximized_counts_as_full_screen() {
        // Measured with Chrome playing a full screen video: Windows still
        // calls it maximized, but it has neither a title bar nor a frame.
        let maximized = maximized_as_a_window(true, false, false);
        assert_eq!(
            scan_step(PRIMARY, PRIMARY, maximized),
            ControlFlow::Break(true)
        );
    }

    #[test]
    fn a_maximized_window_keeps_a_title_bar_or_a_frame() {
        // An app drawing its own title bar still has the resize frame.
        assert!(maximized_as_a_window(true, false, true));
        assert!(maximized_as_a_window(true, true, true));
        assert!(maximized_as_a_window(true, true, false));
        assert!(!maximized_as_a_window(false, true, true));
    }

    const PRIMARY: ScreenRect = ScreenRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    const ABOVE: ScreenRect = ScreenRect {
        left: 4,
        top: -1080,
        right: 1924,
        bottom: 0,
    };

    const BACKGROUND: Option<Cover> = Some(Cover {
        window: 1,
        focused_app: false,
    });
    const FOCUSED: Option<Cover> = Some(Cover {
        window: 1,
        focused_app: true,
    });
    const OTHER: Option<Cover> = Some(Cover {
        window: 2,
        focused_app: false,
    });

    #[test]
    fn a_focused_app_over_the_screen_counts_without_windows_saying_so() {
        let mut watch = FullscreenWatch::default();
        watch.front_changed(false, FOCUSED);
        assert!(watch.active());
        watch.report(false, FOCUSED);
        assert!(watch.active());
    }

    #[test]
    fn a_full_screen_app_still_counts_while_another_screen_has_the_focus() {
        let mut watch = FullscreenWatch::default();
        watch.front_changed(false, FOCUSED);
        watch.front_changed(false, BACKGROUND);
        assert!(watch.active());
        assert_eq!(watch.known_app(), Some(1));
    }

    #[test]
    fn an_app_that_left_full_screen_is_not_remembered() {
        let mut watch = FullscreenWatch::default();
        watch.front_changed(false, FOCUSED);
        watch.front_changed(false, None);
        assert!(!watch.active());
        assert_eq!(watch.known_app(), None);
        watch.front_changed(false, BACKGROUND);
        assert!(!watch.active());
    }

    #[test]
    fn an_unknown_window_in_front_needs_windows_word() {
        let mut watch = FullscreenWatch::default();
        watch.front_changed(false, BACKGROUND);
        assert!(!watch.active());
        watch.front_changed(false, FOCUSED);
        watch.front_changed(false, OTHER);
        assert!(!watch.active());
    }

    #[test]
    fn shell_panels_are_not_full_screen_apps() {
        for class in SHELL_PANELS {
            assert!(!may_be_app(class, false), "{class}");
        }
        assert!(may_be_app("Chrome_WidgetWin_1", false));
        assert!(may_be_app("UnityWndClass", false));
        assert!(!may_be_app("Chrome_WidgetWin_1", true));
    }

    #[test]
    fn what_windows_reports_counts_with_the_island_covered() {
        let mut watch = FullscreenWatch::default();
        watch.report(true, BACKGROUND);
        assert!(watch.active());
        watch.report(false, BACKGROUND);
        assert!(!watch.active());
    }

    #[test]
    fn the_bare_desktop_is_not_full_screen_whatever_windows_says() {
        let mut watch = FullscreenWatch::default();
        watch.report(true, None);
        assert!(!watch.active());
    }

    #[test]
    fn full_screen_on_another_screen_leaves_the_island_alone() {
        let mut watch = FullscreenWatch::default();
        watch.report(true, None);
        watch.front_changed(true, None);
        assert!(!watch.active());
    }

    #[test]
    fn an_app_going_full_screen_from_the_desktop_counts_without_a_new_report() {
        let mut watch = FullscreenWatch::default();
        watch.report(true, None);
        watch.front_changed(false, BACKGROUND);
        assert!(watch.active());
    }

    #[test]
    fn a_screen_windows_does_not_notify_about_counts_by_what_it_says_now() {
        let mut watch = FullscreenWatch::default();
        watch.front_changed(true, BACKGROUND);
        assert!(watch.active());
    }

    #[test]
    fn leaving_a_full_screen_app_brings_the_island_back() {
        let mut watch = FullscreenWatch::default();
        watch.report(true, BACKGROUND);
        watch.front_changed(true, None);
        assert!(!watch.active());
    }

    #[test]
    fn only_a_window_over_the_whole_screen_fills_it() {
        assert!(fills_screen(PRIMARY, PRIMARY, false));
        let game_above = ABOVE;
        assert!(fills_screen(game_above, ABOVE, false));
        assert!(!fills_screen(PRIMARY, ABOVE, false));
        let browser = ScreenRect {
            left: -4,
            top: -1088,
            right: 1932,
            bottom: -40,
        };
        assert!(!fills_screen(browser, ABOVE, false));
    }

    #[test]
    fn a_maximized_window_over_a_hiding_taskbar_is_no_full_screen_app() {
        let maximized = ScreenRect {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1088,
        };
        assert!(!fills_screen(maximized, PRIMARY, true));
    }

    #[test]
    fn scan_step_follows_window_order() {
        let partial = (
            ScreenRect {
                left: 800,
                top: 0,
                right: 1100,
                bottom: 400,
            },
            false,
        );
        let fullscreen = (PRIMARY, false);
        let maximized = (
            ScreenRect {
                bottom: PRIMARY.bottom - 40,
                ..PRIMARY
            },
            true,
        );
        let scan = |windows: &[(ScreenRect, bool)]| {
            windows
                .iter()
                .try_for_each(|&(rect, maximized)| scan_step(rect, PRIMARY, maximized))
        };

        assert_eq!(scan(&[partial, fullscreen]), ControlFlow::Break(true));
        assert_eq!(scan(&[partial, partial]), ControlFlow::Continue(()));
        assert_eq!(scan(&[maximized, fullscreen]), ControlFlow::Break(false));
        assert_eq!(scan(&[]), ControlFlow::Continue(()));
    }

    #[test]
    fn scan_step_handles_captionless_maximized_and_fullscreen_windows() {
        let maximized_no_caption = (PRIMARY, true);
        let partial = (
            ScreenRect {
                right: PRIMARY.right / 2,
                ..PRIMARY
            },
            false,
        );
        let fullscreen = (PRIMARY, false);
        let scan = |windows: &[(ScreenRect, bool)]| {
            windows
                .iter()
                .try_for_each(|&(rect, maximized)| scan_step(rect, PRIMARY, maximized))
        };

        assert_eq!(scan(&[maximized_no_caption]), ControlFlow::Break(false));
        assert_eq!(
            scan(&[partial, maximized_no_caption]),
            ControlFlow::Break(false)
        );
        assert_eq!(scan(&[fullscreen]), ControlFlow::Break(true));
    }

    #[test]
    fn screens_side_by_side_do_not_intersect() {
        assert!(!PRIMARY.intersects(ABOVE));
        let island = ScreenRect {
            left: 734,
            top: -1080,
            right: 1194,
            bottom: -860,
        };
        assert!(island.intersects(ABOVE));
        assert!(!island.intersects(PRIMARY));
    }

    #[test]
    fn only_the_desktop_and_taskbar_count_as_the_desktop() {
        assert!(is_desktop_class("Progman"));
        assert!(is_desktop_class("WorkerW"));
        assert!(is_desktop_class("Shell_TrayWnd"));
        assert!(is_desktop_class("Shell_SecondaryTrayWnd"));
        assert!(!is_desktop_class("Chrome_WidgetWin_1"));
        assert!(!is_desktop_class("ApplicationFrameWindow"));
        assert!(!is_desktop_class(""));
    }
}
