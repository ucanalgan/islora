use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

use island_core::layout::LiquidLook;
use island_core::layout::{
    BUBBLE_GAP, NOTCH_SHOULDER, WINDOW_HEIGHT, WINDOW_WIDTH, WavePattern, WaveShape, WaveStyle,
};
use island_core::{Bubble, Frame, IslandStyle, Kind, Material, Millis, Pill, Presentation};
use windows::Foundation::TimeSpan;
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    AnimationIterationBehavior, CompositionBrush, CompositionClip, CompositionColorBrush,
    CompositionDrawingSurface, CompositionGeometricClip, CompositionLinearGradientBrush,
    CompositionPath, CompositionRoundedRectangleGeometry, CompositionSpriteShape,
    CompositionStretch, CompositionSurfaceBrush, Compositor, ContainerVisual, ICompositionSurface,
    SpriteVisual,
};
use windows::Win32::Foundation::{E_NOTIMPL, HWND};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_COMBINE_MODE_EXCLUDE, D2D1_DEFAULT_FLATTENING_TOLERANCE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Factory, ID2D1Factory1,
    ID2D1Geometry,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGeometrySource2DInterop, IGeometrySource2DInterop_Impl,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{Interface, Ref, Result, h, implement};
use windows_numerics::{Vector2, Vector3};

use super::glass;
use super::liquid::{Liquid, Rounded};
use super::scene::{ClockText, CompactFit, Scene, WAVE_RESERVED, bubble_painting};
use super::spring::{
    CALM, LIVELY, SOFT, Spring, fade, glass_grows, glass_shrinks, jump_scalar, spring_scalar,
    spring_vector2, spring_vector3, spring_vector3_from, trailing,
};
use super::text::Painter;
use crate::app::DropButton;

pub(super) const FADE_IN: Duration = Duration::from_millis(100);
pub(super) const FADE_OUT: Duration = Duration::from_millis(90);
pub(super) const FADE_IN_DELAY: Duration = Duration::from_millis(50);
const ACCENT_FADE: Duration = Duration::from_millis(250);
/// New content starts this much smaller and grows with the pill, from its top
/// edge, instead of waiting inside it to be revealed.
const CONTENT_START_SCALE: f32 = 0.92;
/// Old content sinks back as it fades, so the two do not sit on top of each other.
const CONTENT_END_SCALE: f32 = 0.97;
/// The island comes up out of nothing from a little smaller than it will be.
const EMERGE_SCALE: f32 = 0.86;
const EMERGE_FADE: Duration = Duration::from_millis(150);
const LEAVE_FADE: Duration = Duration::from_millis(170);
const LEAVE_DELAY: Duration = Duration::from_millis(30);
const LEAVE_SCALE: f32 = 0.92;
/// On liquid glass the content comes once the drop has spread, and is gone before
/// it draws together.
pub(super) const CONTENT_ON_GLASS_DELAY: Duration = Duration::from_millis(240);
pub(super) const CONTENT_ON_GLASS_FADE: Duration = Duration::from_millis(80);
pub(super) const CONTENT_OFF_GLASS_FADE: Duration = Duration::from_millis(40);
/// The dip the island gives under a click, as a pressed thing would.
const PRESS_SCALE: f32 = 0.97;
const PRESS_TIME: Duration = Duration::from_millis(280);
const BOUNCE_SCALE: f32 = 1.04;
const BOUNCE_TIME: Duration = Duration::from_millis(420);
const BUBBLE_START_SCALE: f32 = 0.6;
/// How small content gets as it goes into the bubble or comes out of it, when
/// the pill and the bubble trade what they show.
const TRADE_SCALE: f32 = 0.55;

/// Brings a layer to its full size from `start`, whatever it was doing before.
fn grow_to_full(compositor: &Compositor, visual: &SpriteVisual, start: f32) -> Result<()> {
    let from = Vector3 {
        X: start,
        Y: start,
        Z: 1.0,
    };
    spring_vector3_from(
        compositor,
        visual,
        h!("Scale"),
        Some(from),
        (1.0, 1.0, 1.0),
        LIVELY,
    )
}

/// Position the wave in the reserved strip, converting DIPs to pixels once.
fn wave_origin(shape: WaveShape, pill: Pill, origin: Vector2, scale: f32) -> Vector2 {
    let geom = shape.geometry();
    let total = geom.total_width();
    let left = (WAVE_RESERVED - total) / 2.0 - 6.0;
    Vector2 {
        X: origin.X + pill.width - (WAVE_RESERVED - left) * scale,
        Y: origin.Y + (pill.height / scale - geom.height) / 2.0 * scale,
    }
}

#[cfg(test)]
mod wave_geometry_tests {

    #[test]
    fn drop_press_paints_in_place_on_press_and_release() {
        let artwork = Arc::from([1, 2, 3].as_slice());
        let scene = music_scene(&artwork, 0, Presentation::Expanded);
        let mut paused = scene.clone();
        paused.media.as_mut().unwrap().playing = false;
        let press = Some(DropButton::Media(island_core::MediaButton::PlayPause));
        for (shown, previous, next, current, expected) in [
            (&scene, None, &scene, press, ContentUpdate::SnapRepaint),
            (&scene, press, &scene, press, ContentUpdate::Keep),
            (&scene, press, &paused, press, ContentUpdate::SnapRepaint),
            (&paused, press, &paused, None, ContentUpdate::SnapRepaint),
        ] {
            assert_eq!(
                pressed_content_update(Some((shown, previous)), (next, current), false, false),
                expected,
            );
        }
        assert_eq!(
            pressed_content_update(Some((&scene, None)), (&scene, press), true, false),
            ContentUpdate::SnapNew,
        );
        let mut another_view = scene.clone();
        another_view.media = None;
        assert_eq!(
            pressed_content_update(Some((&scene, press)), (&another_view, None), false, false),
            ContentUpdate::CrossFade,
        );
    }

    use super::*;

    fn music_scene(artwork: &Arc<[u8]>, now: Millis, presentation: Presentation) -> Scene {
        let frame = music_frame(music_media(artwork), presentation);
        let clock = ClockText {
            time: String::new(),
            date: String::new(),
        };
        Scene::new(&frame, &clock, now, None, true)
    }

    fn music_media(artwork: &Arc<[u8]>) -> island_core::MediaSnapshot {
        island_core::MediaSnapshot {
            new_position: true,
            shuffle: None,
            repeat: None,
            title: "Track".into(),
            artist: "Artist".into(),
            playing: true,
            position_ms: 1_000,
            duration_ms: 60_000,
            rate: 1.0,
            sampled_at: 0,
            can_seek: true,
            is_music: true,
            can_previous: true,
            can_next: true,
            artwork: Some(artwork.clone()),
        }
    }

    fn music_frame(media: island_core::MediaSnapshot, presentation: Presentation) -> Frame {
        Frame {
            presentation,
            activity: Some(media.into_activity(0)),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        }
    }

    #[test]
    fn wave_accent_transition_policy() {
        let a = Some([120, 60, 30]);
        let b = Some([30, 60, 120]);
        let c = Some([60, 120, 30]);
        let mut state = AccentState::default();
        for (target, instant, expected) in [
            (a, false, AccentAction::Animate),
            (b, false, AccentAction::Animate),
            (b, false, AccentAction::Keep),
            (b, true, AccentAction::Snap),
            (b, true, AccentAction::Keep),
            (None, false, AccentAction::Snap),
            (None, true, AccentAction::Keep),
            (a, false, AccentAction::Animate),
            (b, false, AccentAction::Animate),
            (c, false, AccentAction::Animate),
        ] {
            let (next, action) = state.transition(target, instant);
            assert_eq!(action, expected);
            assert_eq!(next.target, target);
            state = next;
        }
        assert_eq!(state.transition(c, false).1, AccentAction::Keep);
        assert_eq!(
            wave_color(None),
            Color {
                A: 220,
                R: 255,
                G: 255,
                B: 255
            }
        );
        assert_eq!(
            wave_color(c),
            Color {
                A: 220,
                R: 60,
                G: 120,
                B: 30
            }
        );
    }

    #[test]
    fn a_changed_liquid_look_repaints_an_open_view_in_place() {
        let art = Arc::<[u8]>::from([1]);
        let shown = music_scene(&art, 0, Presentation::Expanded);
        let mut changed = shown.clone();
        changed.liquid_look = liquid_look_in_effect(Material::Liquid, LiquidLook::Vivid);
        assert_eq!(
            content_update(Some(&shown), &changed, false, false),
            ContentUpdate::Repaint
        );
        assert_eq!(
            content_update(Some(&changed), &changed, false, false),
            ContentUpdate::Keep
        );
        for material in [Material::Black, Material::Glass] {
            changed.liquid_look = liquid_look_in_effect(material, LiquidLook::Vivid);
            assert_eq!(
                content_update(Some(&shown), &changed, false, false),
                ContentUpdate::Keep
            );
        }
    }

    #[test]
    fn accent_change_forces_update_when_scene_geometry_is_equal() {
        let artwork: Arc<[u8]> = Arc::from([1, 2, 3]);
        let before = music_scene(&artwork, 0, Presentation::Expanded);
        let mut after = before.clone();
        let a = [120, 60, 30];
        after.set_artwork_accent(&artwork, a);
        assert_eq!(after.artwork_accent(), Some(a));
        assert_eq!(
            content_update(Some(&before), &after, false, false),
            ContentUpdate::CrossFade
        );
        let mut tick = music_scene(&artwork, 1_000, Presentation::Expanded);
        tick.set_artwork_accent(&artwork, a);
        assert_eq!(
            content_update(Some(&after), &tick, false, false),
            ContentUpdate::Repaint
        );
    }

    unsafe extern "system" fn plain_window(
        hwnd: HWND,
        message: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::DefWindowProcW;
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn run_for(ms: u64) {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
        };
        let end = std::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            if std::time::Instant::now() >= end {
                return;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// What the screen shows there, one pixel after the other.
    fn screen_pixels(x: i32, y: i32, width: i32, height: i32) -> Vec<[u8; 4]> {
        use windows::Win32::Graphics::Gdi::*;
        let mut pixels = vec![[0u8; 4]; (width * height) as usize];
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(memory, bitmap.into());
            BitBlt(memory, 0, 0, width, height, Some(screen), x, y, SRCCOPY).unwrap();
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
        }
        pixels
    }

    struct Step {
        presentation: Presentation,
        title: &'static str,
        playing: bool,
        bubble: bool,
        /// How long it stays before the next step.
        ms: u64,
    }

    /// Goes through the steps in a new window and returns what the pill and the
    /// bubble look like at the end.
    fn shown_after(steps: &[Step]) -> Vec<[u8; 4]> {
        use windows::Win32::UI::WindowsAndMessaging::{
            DestroyWindow, HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos,
        };
        let hwnd = crate::platform::window::create_island(Some(plain_window)).unwrap();
        let (x, y, width) = (40, 420, 460);
        unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, 230, SWP_NOACTIVATE) }
            .unwrap();
        let mut renderer = Renderer::new(
            hwnd,
            1.0,
            width as f32,
            IslandStyle::Island,
            WaveConfig {
                motion: WaveMotion::Still,
                style: WaveStyle::Normal,
                shape: WaveShape::ClassicBars,
                pattern: WavePattern::Breathe,
            },
        )
        .unwrap();
        renderer.snap_to_hidden().unwrap();
        crate::platform::window::show(hwnd);
        let clock = ClockText {
            time: String::new(),
            date: String::new(),
        };
        for step in steps {
            let mut media = music_media(&Arc::from([1, 2, 3]));
            media.artwork = None;
            media.title = step.title.into();
            media.playing = step.playing;
            let mut frame = music_frame(media, step.presentation);
            frame.secondary = step.bubble.then(|| island_core::Activity {
                icon: Some(island_core::Icon::Camera),
                ..island_core::Activity::new(island_core::Kind::Notification)
            });
            renderer
                .present(&frame, &clock, 0, None, None, true)
                .unwrap();
            run_for(step.ms);
        }
        // Stay inside the shapes, as the desktop shows around them.
        let inset = 8.0;
        let pill = renderer.pill.unwrap();
        let top = y + (renderer.pill_origin(pill).Y + inset) as i32;
        let mut seen = screen_pixels(
            x + (renderer.pill_left(pill) + inset) as i32,
            top,
            (pill.width - 2.0 * inset) as i32,
            (pill.height - 2.0 * inset) as i32,
        );
        if renderer.has_bubble() {
            let size = (Pill::BUBBLE.width - 2.0 * inset) as i32;
            let left = x + (renderer.bubble_left(pill) + inset) as i32;
            seen.extend(screen_pixels(left, top, size, size));
        }
        unsafe { DestroyWindow(hwnd) }.unwrap();
        seen
    }

    /// Whatever was on show before, the island has to end up looking as if it
    /// had come straight there. Shows small windows on the screen, so it only
    /// runs when asked for: `cargo test -p island-app -- --ignored leaves_nothing`
    #[test]
    #[ignore]
    fn what_was_shown_before_leaves_nothing_out_of_place() {
        let _queue = create_dispatcher_queue().unwrap();
        let step = |presentation, title, playing, bubble, ms| Step {
            presentation,
            title,
            playing,
            bubble,
            ms,
        };
        let (compact, expanded) = (Presentation::Compact, Presentation::Expanded);
        const LONG: &str = "Another Quite Long One Here";
        const SETTLED: u64 = 900;
        let cases = [
            // A player that changes the track often reports a short stop.
            (
                "wave after a short stop",
                vec![
                    step(compact, "Short", true, false, 600),
                    step(compact, "A Longer Song Title", false, false, 60),
                    step(compact, LONG, true, false, SETTLED),
                ],
            ),
            (
                "wave after a long stop",
                vec![
                    step(compact, "Short", true, false, 600),
                    step(compact, "A Longer Song Title", false, false, 900),
                    step(compact, LONG, true, false, SETTLED),
                ],
            ),
            (
                "bubble that comes back",
                vec![
                    step(compact, "Short", true, true, 600),
                    step(compact, "A Longer Song Title", true, true, 600),
                    step(compact, LONG, true, false, 600),
                    step(compact, LONG, true, true, SETTLED),
                ],
            ),
            (
                "open view that changes its content",
                vec![
                    step(expanded, "Short", true, false, 600),
                    step(compact, "Short", true, false, 600),
                    step(expanded, "Short", true, false, 600),
                    step(expanded, LONG, true, false, SETTLED),
                ],
            ),
        ];
        let mut wrong = Vec::new();
        for (name, steps) in &cases {
            let last = steps.last().unwrap();
            let straight = shown_after(std::slice::from_ref(last));
            let after = shown_after(steps);
            assert_eq!(straight.len(), after.len(), "{name}");
            let differing = straight
                .iter()
                .zip(&after)
                .filter(|(a, b)| (0..3).any(|at| a[at].abs_diff(b[at]) > 60))
                .count();
            // Smoothed edges can differ a little; a misplaced wave or bubble makes
            // more than 100 pixels differ.
            if differing > 60 {
                wrong.push((*name, differing));
            }
        }
        assert!(wrong.is_empty(), "out of place: {wrong:?}");
    }

    #[test]
    fn compact_accent_updates_keep_the_content_surface() {
        let artwork: Arc<[u8]> = Arc::from([1, 2, 3]);
        let before = music_scene(&artwork, 0, Presentation::Compact);
        let mut colored = before.clone();
        colored.set_artwork_accent(&artwork, [120, 60, 30]);
        let mut recolored = colored.clone();
        recolored.set_artwork_accent(&artwork, [30, 60, 120]);
        for (shown, scene) in [
            (&before, &colored),
            (&colored, &recolored),
            (&recolored, &before),
        ] {
            for instant in [false, true] {
                let snap = snap_accent_surface(
                    shown.artwork_accent(),
                    scene.artwork_accent(),
                    instant,
                    false,
                    compact_to_compact(Some(shown), scene),
                );
                assert!(!snap);
                assert_eq!(
                    content_update(Some(shown), scene, false, snap),
                    ContentUpdate::Keep
                );
            }
        }
        assert_eq!(
            content_update(Some(&before), &colored, true, false),
            ContentUpdate::CrossFade
        );
        let mut changed = colored.clone();
        changed.leading = "Another track".into();
        assert_eq!(
            content_update(Some(&before), &changed, false, false),
            ContentUpdate::CrossFade
        );
        let other_artwork: Arc<[u8]> = Arc::from([4, 5, 6]);
        let mut changed = music_scene(&other_artwork, 0, Presentation::Compact);
        changed.set_artwork_accent(&other_artwork, [30, 60, 120]);
        assert_eq!(
            content_update(Some(&colored), &changed, false, false),
            ContentUpdate::CrossFade
        );
        let mut changed = colored.clone();
        changed.preferences.media_layout = island_core::presentation::MediaLayout::Informative;
        assert_eq!(
            content_update(Some(&before), &changed, false, false),
            ContentUpdate::CrossFade
        );
        let expanded = music_scene(&artwork, 0, Presentation::Expanded);
        assert_eq!(
            content_update(Some(&expanded), &colored, true, false),
            ContentUpdate::CrossFade
        );
    }

    /// Content that shrank into the bubble is used again at its full size.
    #[test]
    #[ignore = "shows a small window for a moment"]
    fn a_layer_that_shrank_comes_back_at_full_size() {
        use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
        use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;

        unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            let _queue = crate::render::create_dispatcher_queue().unwrap();
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let compositor = Compositor::new().unwrap();
            let interop: ICompositorDesktopInterop = compositor.cast().unwrap();
            let target = interop.CreateDesktopWindowTarget(window, true).unwrap();
            let visual = compositor.CreateSpriteVisual().unwrap();
            let green = windows::UI::Color {
                A: 255,
                R: 0,
                G: 255,
                B: 0,
            };
            visual
                .SetBrush(&compositor.CreateColorBrushWithColor(green).unwrap())
                .unwrap();
            visual.SetSize(Vector2 { X: 100.0, Y: 100.0 }).unwrap();
            target.SetRoot(&visual).unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let wait = |milliseconds| {
                let end = Instant::now() + Duration::from_millis(milliseconds);
                while Instant::now() < end {
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            // The far corner is green only while the visual has its full size.
            let full = || {
                let screen = GetDC(None);
                let color = GetPixel(screen, 90, 90).0;
                ReleaseDC(None, screen);
                color == 0x0000_ff00
            };
            wait(300);
            let before = full();
            let mut stuck = Vec::new();
            for pause in [0, 16, 50, 120, 300, 600, 1_000, 1_500, 2_500] {
                let small = (TRADE_SCALE, TRADE_SCALE, 1.0);
                spring_vector3(&compositor, &visual, h!("Scale"), small, SOFT).unwrap();
                wait(pause);
                grow_to_full(&compositor, &visual, 1.0).unwrap();
                wait(250);
                if !full() {
                    stuck.push(pause);
                }
            }
            let _ = DestroyWindow(window);
            assert!(before);
            assert!(stuck.is_empty(), "stayed small after {stuck:?} ms");
        }
    }

    #[test]
    fn accent_snap_replaces_outgoing_color_surface() {
        let artwork: Arc<[u8]> = Arc::from([1, 2, 3]);
        let mut a = music_scene(&artwork, 0, Presentation::Expanded);
        a.set_artwork_accent(&artwork, [120, 60, 30]);
        let mut b = a.clone();
        b.set_artwork_accent(&artwork, [30, 60, 120]);
        for (resized, expected) in [
            (false, ContentUpdate::SnapRepaint),
            (true, ContentUpdate::SnapNew),
        ] {
            assert_eq!(content_update(Some(&a), &b, resized, true), expected);
        }
        assert!(snap_accent_surface(
            b.artwork_accent(),
            b.artwork_accent(),
            true,
            true,
            false
        ));
        assert!(snap_accent_surface(
            b.artwork_accent(),
            b.artwork_accent(),
            true,
            true,
            true
        ));
        assert_eq!(
            content_update(Some(&b), &b, false, true),
            ContentUpdate::SnapRepaint
        );
        assert!(snap_accent_surface(
            b.artwork_accent(),
            None,
            false,
            false,
            false
        ));
        assert!(!snap_accent_surface(None, None, true, false, false));
        assert!(!snap_accent_surface(
            b.artwork_accent(),
            b.artwork_accent(),
            true,
            false,
            false
        ));
    }

    #[test]
    fn all_styles_stay_within_the_reserved_strip_at_each_scale() {
        for shape in WaveShape::ALL {
            let geom = shape.geometry();
            let wave_width = geom.total_width();
            assert!(geom.count >= 4);
            for scale in [1.0, 1.25, 1.5, 2.0] {
                for width in [84.0, 160.0, 260.0] {
                    let pill = Pill {
                        width,
                        ..Pill::COMPACT
                    }
                    .scaled(scale);
                    let origin = Vector2 {
                        X: 31.0 * scale,
                        Y: 8.0 * scale,
                    };
                    let wave = wave_origin(shape, pill, origin, scale);
                    assert!(wave.X >= origin.X + pill.width - WAVE_RESERVED * scale);
                    assert!(wave.X + wave_width * scale <= origin.X + pill.width);
                    assert!(wave.Y >= origin.Y);
                    assert!(wave.Y + geom.height * scale <= origin.Y + pill.height);
                }
            }
            for index in 0..geom.count {
                let rest = shape.rest_scale(index);
                assert!(rest > 0.0 && rest <= 1.0);
            }
        }
        for style in WaveStyle::ALL {
            assert!(style.low() >= 0.0 && style.low() <= style.high());
            assert!(style.high() <= 1.0);
            for pattern in WavePattern::ALL {
                for shape in WaveShape::ALL {
                    let count = shape.geometry().count;
                    for index in 0..count {
                        let (period, delay) = pattern.timing(style, index, count);
                        assert!(period > 0);
                        assert!(delay < period);
                    }
                }
            }
        }
    }
}
/// Where a notch's curve starts to turn solid, which softens its edge.
const SHOULDER_EDGE: f32 = 0.92;

/// Laid over the glass, whose brightness is already held: a light sheen at the
/// top, as light falling from above would leave, and a little more depth
/// towards the bottom, where the controls are.
const GLASS_SHEEN: Color = Color {
    A: 34,
    R: 255,
    G: 255,
    B: 255,
};
const GLASS_MIDDLE: Color = Color {
    A: 26,
    R: 0,
    G: 0,
    B: 0,
};
const GLASS_BOTTOM: Color = Color {
    A: 86,
    R: 0,
    G: 0,
    B: 0,
};
/// Where the sheen has faded into the darker glass.
const SHEEN_END: f32 = 0.42;
/// The top of a notch is off the screen, so its visible part starts lower in
/// the sheen. Its curves take this shade, to run on into it.
const NOTCH_TOP_SHADE: Color = Color {
    A: 18,
    R: 255,
    G: 255,
    B: 255,
};
/// Light caught by the edge of the glass: strongest at the upper corner, a
/// faint answer at the opposite one.
const RIM: [(f32, Color); 3] = [
    (
        0.0,
        Color {
            A: 160,
            R: 255,
            G: 255,
            B: 255,
        },
    ),
    (
        0.5,
        Color {
            A: 34,
            R: 255,
            G: 255,
            B: 255,
        },
    ),
    (
        1.0,
        Color {
            A: 80,
            R: 255,
            G: 255,
            B: 255,
        },
    ),
];
/// A notch has no upper edge of its own, so its rim starts unlit where it
/// meets the curves and only shows along the lower sides.
const RIM_NOTCH: [(f32, Color); 2] = [
    (
        0.0,
        Color {
            A: 0,
            R: 255,
            G: 255,
            B: 255,
        },
    ),
    (
        1.0,
        Color {
            A: 70,
            R: 255,
            G: 255,
            B: 255,
        },
    ),
];
const RIM_WIDTH: f32 = 1.2;

/// After the liquid glass had to stop this often in a row, the plain glass stays
/// for a while.
const LIQUID_TRIES: u32 = 3;
const LIQUID_REST: Duration = Duration::from_secs(60);

fn after_liquid_stop(stops: u32, has_worked: bool, now: Instant) -> (u32, Option<Instant>) {
    // One that never got going would not do so a moment later either.
    if !has_worked || stops + 1 >= LIQUID_TRIES {
        (0, Some(now + LIQUID_REST))
    } else {
        (stops + 1, None)
    }
}

#[cfg(test)]
mod liquid_retry_tests {
    use super::*;

    #[test]
    fn a_shown_bubble_repaints_without_popping_when_its_material_changes() {
        let picture = Bubble::Symbol(island_core::Icon::Camera);
        let other = Bubble::Symbol(island_core::Icon::Music);
        for (before, after) in [
            (Material::Black, Material::Liquid),
            (Material::Liquid, Material::Black),
            (Material::Glass, Material::Liquid),
            (Material::Liquid, Material::Glass),
            (Material::Black, Material::Glass),
            (Material::Glass, Material::Black),
        ] {
            let shown = (picture.clone(), before);
            assert_eq!(
                bubble_update(Some(&shown), &picture, after, true),
                BubbleUpdate::Repaint { pop: false }
            );
            assert_eq!(
                bubble_update(Some(&shown), &picture, before, true),
                BubbleUpdate::Move
            );
            assert_eq!(
                bubble_update(Some(&shown), &other, after, true),
                BubbleUpdate::Repaint { pop: true }
            );
        }
        assert_eq!(
            bubble_update(None, &picture, Material::Liquid, false),
            BubbleUpdate::Arrive
        );
    }

    #[test]
    fn a_glass_that_never_worked_rests_at_once() {
        let now = Instant::now();
        assert_eq!(
            after_liquid_stop(0, false, now),
            (0, Some(now + LIQUID_REST))
        );
    }

    #[test]
    fn a_glass_that_worked_is_tried_again_then_rests() {
        let now = Instant::now();
        let mut stops = 0;
        for count in 1..LIQUID_TRIES {
            let (next, rest) = after_liquid_stop(stops, true, now);
            assert_eq!(next, count);
            assert_eq!(rest, None);
            stops = next;
        }
        assert_eq!(
            after_liquid_stop(stops, true, now),
            (0, Some(now + LIQUID_REST))
        );
    }
}

/// The compositor needs a dispatcher queue on the thread that creates it.
pub fn create_dispatcher_queue() -> Result<DispatcherQueueController> {
    let options = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_STA,
    };
    unsafe { CreateDispatcherQueueController(options) }
}

/// The curve joining a notch to the top of the screen: black, with a quarter
/// circle taken out around the lower corner at `center_x`, 0 for left or 1 for
/// right. It is a gradient that changes all at once, so nothing has to be painted.
fn shoulder(compositor: &Compositor, center_x: f32) -> Result<SpriteVisual> {
    let brush = compositor.CreateRadialGradientBrush()?;
    brush.SetEllipseCenter(Vector2 {
        X: center_x,
        Y: 1.0,
    })?;
    brush.SetEllipseRadius(Vector2 { X: 1.0, Y: 1.0 })?;
    let clear = Color {
        A: 0,
        R: 0,
        G: 0,
        B: 0,
    };
    let black = Color {
        A: 255,
        R: 0,
        G: 0,
        B: 0,
    };
    let stops = brush.ColorStops()?;
    stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(SHOULDER_EDGE, clear)?)?;
    stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(1.0, black)?)?;
    let visual = compositor.CreateSpriteVisual()?;
    visual.SetBrush(&brush)?;
    visual.SetOpacity(0.0)?;
    Ok(visual)
}

/// Colours from top to bottom, each at its offset from 0 to 1.
fn vertical_gradient(
    compositor: &Compositor,
    stops: &[(f32, Color)],
) -> Result<CompositionLinearGradientBrush> {
    let brush = compositor.CreateLinearGradientBrush()?;
    brush.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    brush.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
    let list = brush.ColorStops()?;
    for &(offset, color) in stops {
        list.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(offset, color)?)?;
    }
    Ok(brush)
}

/// Colours from the upper left corner to the lower right one.
fn diagonal_gradient(
    compositor: &Compositor,
    stops: &[(f32, Color)],
) -> Result<CompositionLinearGradientBrush> {
    let brush = vertical_gradient(compositor, stops)?;
    brush.SetEndPoint(Vector2 { X: 1.0, Y: 1.0 })?;
    Ok(brush)
}

/// Hands a Direct2D shape to the compositor, which accepts shapes only this way.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Outline(ID2D1Geometry);

impl IGeometrySource2D_Impl for Outline_Impl {}

impl IGeometrySource2DInterop_Impl for Outline_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }

    fn TryGetGeometryUsingFactory(&self, _factory: Ref<'_, ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(E_NOTIMPL.into())
    }
}

/// The curve of a notch as a real shape, for glass to be cut to: its square,
/// less the quarter circle at the lower corner on the side `center_x` names.
fn shoulder_clip(
    compositor: &Compositor,
    size: f32,
    center_x: f32,
) -> Result<CompositionGeometricClip> {
    unsafe {
        let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let square = factory.CreateRectangleGeometry(&D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: size,
            bottom: size,
        })?;
        let circle = factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
            point: Vector2 {
                X: center_x * size,
                Y: size,
            },
            radiusX: size,
            radiusY: size,
        })?;
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        square.CombineWithGeometry(
            &circle,
            D2D1_COMBINE_MODE_EXCLUDE,
            None,
            D2D1_DEFAULT_FLATTENING_TOLERANCE,
            &sink,
        )?;
        sink.Close()?;
        let source: IGeometrySource2D = Outline(path.cast()?).into();
        let geometry = compositor.CreatePathGeometryWithPath(&CompositionPath::Create(&source)?)?;
        compositor.CreateGeometricClipWithGeometry(&geometry)
    }
}

/// The blurred view of what is behind the window, cut to the shape it backs.
/// Shape visuals cannot be filled with this brush, so it has to be a sprite.
fn frost(
    compositor: &Compositor,
    brush: &CompositionBrush,
    shape: &CompositionRoundedRectangleGeometry,
) -> Result<SpriteVisual> {
    let visual = compositor.CreateSpriteVisual()?;
    visual.SetBrush(brush)?;
    visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    visual.SetClip(&compositor.CreateGeometricClipWithGeometry(shape)?)?;
    visual.SetIsVisible(false)?;
    Ok(visual)
}

/// A bubble before it comes out of the pill, and after it went back in.
fn nothing_at(left: f32, top: f32) -> Rounded {
    Rounded {
        left,
        top,
        ..Rounded::default()
    }
}

/// A sprite showing painted content. Two exist so a change can cross-fade.
struct Layer {
    visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    surface: Option<CompositionDrawingSurface>,
}

impl Layer {
    fn new(compositor: &Compositor) -> Result<Self> {
        let brush = compositor.CreateSurfaceBrush()?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetBrush(&brush)?;
        visual.SetOpacity(0.0)?;
        Ok(Self {
            visual,
            brush,
            surface: None,
        })
    }
}

/// `Always` moves for as long as the bars are on screen, which is the chosen
/// look. It costs nothing in this process, but dwm.exe has to run on every
/// display frame for it: at 144 Hz, about 40 to 70% of a core during playback,
/// against almost nothing for `Still`. It stops by itself whenever the bars
/// leave the screen, so a hidden or expanded island pays none of this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveMotion {
    Always,
    Still,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaveConfig {
    pub motion: WaveMotion,
    pub style: WaveStyle,
    pub shape: WaveShape,
    pub pattern: WavePattern,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccentAction {
    Keep,
    Animate,
    Snap,
}

#[derive(Clone, Copy, Default)]
struct AccentState {
    target: Option<[u8; 3]>,
    animated: bool,
}

impl AccentState {
    fn transition(self, target: Option<[u8; 3]>, instant: bool) -> (Self, AccentAction) {
        let action = if self.target == target {
            if instant && self.animated {
                AccentAction::Snap
            } else {
                return (self, AccentAction::Keep);
            }
        } else if instant || target.is_none() {
            AccentAction::Snap
        } else {
            AccentAction::Animate
        };
        (
            Self {
                target,
                animated: action == AccentAction::Animate,
            },
            action,
        )
    }
}

fn wave_color(rgb: Option<[u8; 3]>) -> Color {
    let [r, g, b] = rgb.unwrap_or([255; 3]);
    Color {
        A: 220,
        R: r,
        G: g,
        B: b,
    }
}

/// Decorative, state-driven visual showing that music is playing (not audio analysis).
struct Wave {
    container: ContainerVisual,
    brush: windows::UI::Composition::CompositionColorBrush,
    accent: AccentState,
    bars: Vec<SpriteVisual>,
    bar_clips: Vec<CompositionRoundedRectangleGeometry>,
    visible: bool,
    moving: bool,
    style: WaveStyle,
    shape: WaveShape,
    pattern: WavePattern,
    placement: Option<(f32, f32, f32)>,
    last_layout: Option<(Pill, Vector2, f32)>,
}

impl Wave {
    fn new(
        compositor: &Compositor,
        style: WaveStyle,
        shape: WaveShape,
        pattern: WavePattern,
    ) -> Result<Self> {
        let container = compositor.CreateContainerVisual()?;
        container.SetOpacity(0.0)?;
        container.SetClip(&compositor.CreateInsetClip()?)?;
        let brush = compositor.CreateColorBrushWithColor(wave_color(None))?;
        let mut wave = Self {
            container,
            brush,
            accent: AccentState::default(),
            bars: Vec::new(),
            bar_clips: Vec::new(),
            visible: false,
            moving: false,
            style,
            shape,
            pattern,
            placement: None,
            last_layout: None,
        };
        wave.rebuild_elements(compositor)?;
        Ok(wave)
    }

    fn set_accent(
        &mut self,
        compositor: &Compositor,
        rgb: Option<[u8; 3]>,
        instant: bool,
    ) -> Result<()> {
        let (next, action) = self.accent.transition(rgb, instant);
        match action {
            AccentAction::Keep => return Ok(()),
            AccentAction::Animate => {
                let animation = compositor.CreateColorKeyFrameAnimation()?;
                animation.InsertExpressionKeyFrame(0.0, h!("this.StartingValue"))?;
                animation.InsertKeyFrame(1.0, wave_color(rgb))?;
                animation.SetDuration(TimeSpan::from(ACCENT_FADE))?;
                self.brush.StartAnimation(h!("Color"), &animation)?;
            }
            AccentAction::Snap => {
                self.brush.StopAnimation(h!("Color"))?;
                self.brush.SetColor(wave_color(rgb))?;
            }
        }
        self.accent = next;
        Ok(())
    }

    fn rebuild_elements(&mut self, compositor: &Compositor) -> Result<()> {
        self.container.Children()?.RemoveAll()?;
        let count = self.shape.geometry().count;
        self.bars = Vec::with_capacity(count);
        self.bar_clips = Vec::with_capacity(count);
        for index in 0..count {
            let bar = compositor.CreateSpriteVisual()?;
            bar.SetBrush(&self.brush)?;
            bar.SetScale(rest_scale(self.shape, index))?;
            let geometry = compositor.CreateRoundedRectangleGeometry()?;
            bar.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;
            self.container.Children()?.InsertAtTop(&bar)?;
            self.bars.push(bar);
            self.bar_clips.push(geometry);
        }
        self.placement = None;
        Ok(())
    }

    /// The right edge of a pill moves with its spring, so elements already on
    /// show follow it rather than jump to where it will end up.
    fn place(
        &mut self,
        compositor: &Compositor,
        pill: Pill,
        origin: Vector2,
        scale: f32,
    ) -> Result<()> {
        self.last_layout = Some((pill, origin, scale));
        let point = wave_origin(self.shape, pill, origin, scale);
        let (x, y) = (point.X, point.Y);
        let placement = (x, y, scale);
        if self.placement == Some(placement) {
            return Ok(());
        }
        if self.visible {
            // Both ways: the pill's height and its distance from the top edge
            // change too, not only its width.
            spring_scalar(compositor, &self.container, h!("Offset.X"), x, LIVELY)?;
            spring_scalar(compositor, &self.container, h!("Offset.Y"), y, LIVELY)?;
        } else {
            // A spring may have moved the wave while it was last on show.
            jump_scalar(compositor, &self.container, h!("Offset.X"), x)?;
            jump_scalar(compositor, &self.container, h!("Offset.Y"), y)?;
        }
        let geom = self.shape.geometry();
        let wave_width = geom.total_width();
        self.container.SetSize(Vector2 {
            X: wave_width * scale,
            Y: geom.height * scale,
        })?;
        for (index, (bar, clip)) in self.bars.iter().zip(&self.bar_clips).enumerate() {
            let width = geom.element_width * scale;
            let height = geom.height * scale;
            bar.SetSize(Vector2 {
                X: width,
                Y: height,
            })?;
            clip.SetSize(Vector2 {
                X: width,
                Y: height,
            })?;
            let radius = width.min(height) / 2.0;
            clip.SetCornerRadius(Vector2 {
                X: radius,
                Y: radius,
            })?;
            bar.SetOffset(Vector3 {
                X: index as f32 * (geom.element_width + geom.gap) * scale,
                Y: 0.0,
                Z: 0.0,
            })?;
            bar.SetCenterPoint(Vector3 {
                X: if geom.uniform_scale { width / 2.0 } else { 0.0 },
                Y: height / 2.0,
                Z: 0.0,
            })?;
        }
        self.placement = Some(placement);
        Ok(())
    }

    /// Out of sight at once. The next placement then puts the elements where
    /// they belong and fades them in there, instead of sliding them over from a
    /// layout that is gone, such as the other style.
    fn hide_now(&mut self) -> Result<()> {
        for property in [h!("Opacity"), h!("Offset.X"), h!("Offset.Y")] {
            self.container.StopAnimation(property)?;
        }
        // A layout or DPI change can hide the pill without going through
        // update_wave. Stop the looping elements and any settling springs too.
        for (index, bar) in self.bars.iter().enumerate() {
            bar.StopAnimation(h!("Scale.X"))?;
            bar.StopAnimation(h!("Scale.Y"))?;
            bar.SetScale(rest_scale(self.shape, index))?;
        }
        self.container.SetOpacity(0.0)?;
        self.visible = false;
        self.moving = false;
        self.placement = None;
        Ok(())
    }

    fn set_visible(&mut self, compositor: &Compositor, visible: bool) -> Result<()> {
        if self.visible != visible {
            let (opacity, duration, delay) = match visible {
                true => (1.0, FADE_IN, FADE_IN_DELAY),
                false => (0.0, FADE_OUT, Duration::ZERO),
            };
            fade(compositor, &self.container, opacity, duration, delay)?;
            self.visible = visible;
        }
        Ok(())
    }

    fn set_moving(&mut self, compositor: &Compositor, moving: bool) -> Result<()> {
        if self.moving == moving {
            return Ok(());
        }
        let geom = self.shape.geometry();
        let count = self.bars.len();
        for (index, bar) in self.bars.iter().enumerate() {
            let rest = rest_scale(self.shape, index);
            if !moving {
                // Stopping keeps the element where it was, so it can settle from there.
                bar.StopAnimation(h!("Scale.X"))?;
                bar.StopAnimation(h!("Scale.Y"))?;
                if geom.uniform_scale {
                    spring_scalar(compositor, bar, h!("Scale.X"), rest.X, SOFT)?;
                }
                spring_scalar(compositor, bar, h!("Scale.Y"), rest.Y, SOFT)?;
                continue;
            }
            let (period_ms, delay_ms) = self.pattern.timing(self.style, index, count);
            let low = if geom.uniform_scale {
                self.style.low().max(0.45)
            } else {
                self.style.low()
            };
            let high = self.style.high();
            let animation = compositor.CreateScalarKeyFrameAnimation()?;
            animation.InsertKeyFrame(0.0, low)?;
            animation.InsertKeyFrame(0.5, high)?;
            animation.InsertKeyFrame(1.0, low)?;
            animation.SetDuration(TimeSpan::from(Duration::from_millis(period_ms)))?;
            if delay_ms > 0 {
                animation.SetDelayTime(TimeSpan::from(Duration::from_millis(delay_ms)))?;
            }
            animation.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            bar.StartAnimation(h!("Scale.Y"), &animation)?;
            if geom.uniform_scale {
                bar.StartAnimation(h!("Scale.X"), &animation)?;
            }
        }
        self.moving = moving;
        Ok(())
    }

    fn set_style(&mut self, compositor: &Compositor, style: WaveStyle) -> Result<()> {
        if self.style == style {
            return Ok(());
        }
        let moving = self.moving;
        self.set_moving(compositor, false)?;
        self.style = style;
        self.set_moving(compositor, moving)
    }

    fn set_shape(&mut self, compositor: &Compositor, shape: WaveShape) -> Result<()> {
        if self.shape == shape {
            return Ok(());
        }
        let moving = self.moving;
        self.set_moving(compositor, false)?;
        self.shape = shape;
        self.rebuild_elements(compositor)?;
        self.placement = None;
        if let Some((pill, origin, scale)) = self.last_layout {
            self.place(compositor, pill, origin, scale)?;
        }
        self.set_moving(compositor, moving)
    }

    fn set_pattern(&mut self, compositor: &Compositor, pattern: WavePattern) -> Result<()> {
        if self.pattern == pattern {
            return Ok(());
        }
        let moving = self.moving;
        self.set_moving(compositor, false)?;
        self.pattern = pattern;
        self.set_moving(compositor, moving)
    }
}

fn rest_scale(shape: WaveShape, index: usize) -> Vector3 {
    let value = shape.rest_scale(index);
    Vector3 {
        X: if shape.geometry().uniform_scale {
            value
        } else {
            1.0
        },
        Y: value,
        Z: 1.0,
    }
}

/// The bubble beside the pill. It starts at no size behind the pill's edge, so
/// black on black it looks as if it splits off rather than appears.
struct BubbleShape {
    geometry: CompositionRoundedRectangleGeometry,
    visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    shown: Option<(Bubble, Material)>,
    /// Its left and top edge in window pixels.
    spot: Option<(f32, f32)>,
}

#[derive(Debug, PartialEq, Eq)]
enum BubbleUpdate {
    Move,
    Repaint { pop: bool },
    Arrive,
}

fn bubble_update(
    shown: Option<&(Bubble, Material)>,
    wanted: &Bubble,
    material: Material,
    pop: bool,
) -> BubbleUpdate {
    match shown {
        None => BubbleUpdate::Arrive,
        Some((picture, _)) if picture != wanted => BubbleUpdate::Repaint { pop },
        Some((_, painted_for)) if *painted_for != material => BubbleUpdate::Repaint { pop: false },
        Some(_) => BubbleUpdate::Move,
    }
}

/// Whether the pill and the bubble trade what they show.
#[derive(Clone, Copy, Default)]
struct Trade {
    /// What the pill showed moves to the bubble.
    into_bubble: bool,
    /// What the bubble showed moves to the pill.
    out_of_bubble: bool,
}

/// What it takes to switch the pill, the bubble and a notch's curves between
/// materials.
struct Surfaces {
    shapes: [CompositionSpriteShape; 2],
    frost: [SpriteVisual; 2],
    glass: CompositionBrush,
    black: CompositionColorBrush,
    tint: CompositionLinearGradientBrush,
    rim: CompositionLinearGradientBrush,
    rim_notch: CompositionLinearGradientBrush,
    /// The painted black of each curve, and the tint laid over its glass.
    shoulder_black: [CompositionBrush; 2],
    shoulder_tint: [SpriteVisual; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContentUpdate {
    Keep,
    Repaint,
    CrossFade,
    SnapRepaint,
    SnapNew,
}

fn liquid_look_in_effect(material: Material, look: LiquidLook) -> LiquidLook {
    if material == Material::Liquid {
        look
    } else {
        LiquidLook::default()
    }
}

fn compact_to_compact(shown: Option<&Scene>, scene: &Scene) -> bool {
    scene.presentation == Presentation::Compact
        && shown.is_some_and(|shown| shown.presentation == Presentation::Compact)
}

fn snap_accent_surface(
    previous: Option<[u8; 3]>,
    target: Option<[u8; 3]>,
    instant: bool,
    accent_fade: bool,
    compact: bool,
) -> bool {
    (instant || target.is_none()) && (accent_fade || (!compact && previous != target))
}

fn content_update(
    shown: Option<&Scene>,
    scene: &Scene,
    resized: bool,
    snap: bool,
) -> ContentUpdate {
    if snap {
        if resized || shown.is_none() {
            ContentUpdate::SnapNew
        } else {
            ContentUpdate::SnapRepaint
        }
    } else if shown == Some(scene) {
        ContentUpdate::Keep
    } else if let Some(shown) = shown {
        // Compact artwork and text are uncolored; only the GPU wave uses the accent.
        let mut compact_scene;
        let scene = if !resized
            && compact_to_compact(Some(shown), scene)
            && shown.artwork_accent() != scene.artwork_accent()
        {
            compact_scene = scene.clone();
            if let Some(media) = &mut compact_scene.media {
                media.artwork_accent = shown.artwork_accent();
            }
            &compact_scene
        } else {
            scene
        };
        if shown == scene {
            ContentUpdate::Keep
        } else if shown.differs_only_in_value(scene) {
            ContentUpdate::Repaint
        } else {
            ContentUpdate::CrossFade
        }
    } else {
        ContentUpdate::CrossFade
    }
}

fn pressed_content_update(
    shown: Option<(&Scene, Option<DropButton>)>,
    (scene, pressed): (&Scene, Option<DropButton>),
    resized: bool,
    snap: bool,
) -> ContentUpdate {
    let snap_press = shown.map_or(pressed.is_some(), |(previous, previous_press)| {
        (previous_press != pressed || previous != scene)
            && (pressed.is_some()
                || previous_press.is_some_and(|button| scene.shows_drop_view(button)))
    });
    if snap_press {
        // A press should be visible at once, even if the surface was replaced.
        return if resized || shown.is_none() {
            ContentUpdate::SnapNew
        } else {
            ContentUpdate::SnapRepaint
        };
    }
    content_update(shown.map(|(scene, _)| scene), scene, resized, snap)
}

pub struct Renderer {
    preferences: island_core::presentation::PresentationPreferences,
    indicator_alert: bool,
    compositor: Compositor,
    _target: DesktopWindowTarget,
    hwnd: HWND,
    /// Holds everything, so the island can come and go as one.
    root: ContainerVisual,
    geometry: CompositionRoundedRectangleGeometry,
    surfaces: Surfaces,
    material: Material,
    material_dirty: bool,
    liquid_look: LiquidLook,
    /// Runs while the material is liquid and the screen can be read.
    liquid: Option<Liquid>,
    liquid_stops: u32,
    liquid_rest: Option<Instant>,
    /// Left and right curve of a notch.
    shoulders: [SpriteVisual; 2],
    /// What stands on the pill and in the bubble, each as a whole.
    contents: [ContainerVisual; 2],
    /// Carries everything drawn on the pill, so it can slide with it.
    moving: ContainerVisual,
    bubble: BubbleShape,
    layers: [Layer; 2],
    front: usize,
    /// The other layer is fading out with a different accent.
    accent_fade: bool,
    wave: Wave,
    wave_motion: WaveMotion,
    painter: Painter,
    scene: Option<Scene>,
    pressed_drop: Option<DropButton>,
    painted_drop: Option<DropButton>,
    pill: Option<Pill>,
    scale: f32,
    window_width: f32,
    style: IslandStyle,
    /// Width of the compact pill for what it shows now, in DIPs.
    compact_width: f32,
    /// The last fit worked out, with what it was worked out for.
    fitted: Option<(String, CompactFit)>,
    /// The open view has music along its bottom, which makes it taller.
    strip: bool,
    /// What the pill and the bubble showed last, to see when they trade.
    owner: Option<Kind>,
    aside: Option<Kind>,
}

impl Renderer {
    pub fn new(
        hwnd: HWND,
        scale: f32,
        window_width: f32,
        style: IslandStyle,
        wave: WaveConfig,
    ) -> Result<Self> {
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };

        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;

        let shape = compositor.CreateShapeVisual()?;
        shape.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        root.Children()?.InsertAtTop(&shape)?;

        let black = compositor.CreateColorBrushWithColor(Color {
            A: 255,
            R: 0,
            G: 0,
            B: 0,
        })?;

        // Added first so it sits under the pill and slides out from behind it.
        let bubble_geometry = compositor.CreateRoundedRectangleGeometry()?;
        let bubble_sprite = compositor.CreateSpriteShapeWithGeometry(&bubble_geometry)?;
        bubble_sprite.SetFillBrush(&black)?;
        shape.Shapes()?.Append(&bubble_sprite)?;

        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        let sprite = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
        sprite.SetFillBrush(&black)?;
        shape.Shapes()?.Append(&sprite)?;

        let backdrop = compositor.CreateHostBackdropBrush()?;
        // A plain blur is still glass, if Windows turns the effects down.
        let glass = glass::brush(&compositor, &backdrop).or_else(|error| {
            eprintln!("glass effects failed: {error}");
            backdrop.cast()
        })?;
        let frosted = [
            frost(&compositor, &glass, &geometry)?,
            frost(&compositor, &glass, &bubble_geometry)?,
        ];
        for visual in &frosted {
            root.Children()?.InsertAtBottom(visual)?;
        }

        let shoulders = [shoulder(&compositor, 0.0)?, shoulder(&compositor, 1.0)?];
        let sheen = compositor.CreateColorBrushWithColor(NOTCH_TOP_SHADE)?;
        let mut shoulder_tint = Vec::with_capacity(2);
        for visual in &shoulders {
            let tint = compositor.CreateSpriteVisual()?;
            tint.SetBrush(&sheen)?;
            tint.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            tint.SetIsVisible(false)?;
            visual.Children()?.InsertAtTop(&tint)?;
            root.Children()?.InsertAtTop(visual)?;
            shoulder_tint.push(tint);
        }
        let [left_tint, right_tint]: [SpriteVisual; 2] = shoulder_tint
            .try_into()
            .map_err(|_| windows::core::Error::empty())?;
        let surfaces = Surfaces {
            shapes: [sprite, bubble_sprite],
            frost: frosted,
            tint: vertical_gradient(
                &compositor,
                &[
                    (0.0, GLASS_SHEEN),
                    (SHEEN_END, GLASS_MIDDLE),
                    (1.0, GLASS_BOTTOM),
                ],
            )?,
            rim: diagonal_gradient(&compositor, &RIM)?,
            rim_notch: vertical_gradient(&compositor, &RIM_NOTCH)?,
            shoulder_black: [shoulders[0].Brush()?, shoulders[1].Brush()?],
            shoulder_tint: [left_tint, right_tint],
            glass,
            black,
        };

        let bubble_content = compositor.CreateContainerVisual()?;
        bubble_content.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        bubble_content.SetClip(&compositor.CreateGeometricClipWithGeometry(&bubble_geometry)?)?;
        root.Children()?.InsertAtTop(&bubble_content)?;
        let bubble_layer = Layer::new(&compositor)?;
        bubble_content
            .Children()?
            .InsertAtTop(&bubble_layer.visual)?;
        let bubble = BubbleShape {
            geometry: bubble_geometry,
            visual: bubble_layer.visual,
            brush: bubble_layer.brush,
            shown: None,
            spot: None,
        };

        // Content shares the pill's geometry as a clip, so it is revealed as
        // the pill grows and needs no animation of its own.
        let content = compositor.CreateContainerVisual()?;
        content.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        content.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;
        root.Children()?.InsertAtTop(&content)?;

        let moving = compositor.CreateContainerVisual()?;
        moving.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        content.Children()?.InsertAtTop(&moving)?;

        let layers = [Layer::new(&compositor)?, Layer::new(&compositor)?];
        for layer in &layers {
            moving.Children()?.InsertAtTop(&layer.visual)?;
        }
        let wave_motion = wave.motion;
        let wave = Wave::new(&compositor, wave.style, wave.shape, wave.pattern)?;
        moving.Children()?.InsertAtTop(&wave.container)?;

        let painter = Painter::new(&compositor)?;
        let mut renderer = Self {
            preferences: island_core::presentation::PresentationPreferences::default(),
            indicator_alert: false,
            compositor,
            _target: target,
            hwnd,
            root,
            geometry,
            surfaces,
            material: Material::Black,
            material_dirty: false,
            liquid_look: LiquidLook::default(),
            liquid: None,
            liquid_stops: 0,
            liquid_rest: None,
            shoulders,
            contents: [content, bubble_content],
            moving,
            bubble,
            layers,
            front: 0,
            accent_fade: false,
            wave,
            wave_motion,
            painter,
            scene: None,
            pressed_drop: None,
            painted_drop: None,
            pill: None,
            scale,
            window_width,
            style,
            compact_width: Pill::COMPACT.width,
            fitted: None,
            strip: false,
            owner: None,
            aside: None,
        };
        renderer.snap_to_hidden()?;
        Ok(renderer)
    }

    pub fn set_metrics(&mut self, scale: f32, window_width: f32) -> Result<()> {
        self.scale = scale;
        self.window_width = window_width;
        self.fitted = None;
        self.scene = None;
        // A new scale or another screen takes a new swap chain and device.
        self.liquid_stops = 0;
        self.liquid_rest = None;
        let had_liquid = self.liquid.is_some();
        self.ready_liquid(self.material, true);
        if had_liquid {
            self.restore_content_without_liquid()?;
        }
        self.set_host_backdrop(self.worn(self.material))?;
        self.dress_surfaces(self.worn(self.material))?;
        self.snap_to_hidden()
    }

    /// Windows only blurs behind a window that asks, and it costs the compositor
    /// work for as long as it does, so black leaves the request off.
    pub fn set_material(&mut self, material: Material) -> Result<()> {
        if material == self.material && !self.material_dirty {
            return Ok(());
        }
        let had_liquid = self.liquid.is_some();
        self.ready_liquid(material, false);
        let dressed = self
            .set_host_backdrop(self.worn(material))
            .and_then(|()| self.dress_surfaces(self.worn(material)))
            .and_then(|()| {
                if had_liquid || self.material == Material::Liquid || self.material_dirty {
                    self.restore_content_without_liquid()
                } else {
                    Ok(())
                }
            });
        if let Err(error) = dressed {
            self.ready_liquid(self.material, false);
            let backdrop = self.set_host_backdrop(self.worn(self.material));
            let surfaces = self.dress_surfaces(self.worn(self.material));
            let content = self.restore_content_without_liquid();
            let restored = backdrop.and(surfaces).and(content);
            self.material_dirty = restored.is_err();
            self.scene = None;
            if let Err(restore_error) = restored {
                eprintln!("material restore failed: {restore_error}");
            }
            return Err(error);
        }
        self.material = material;
        self.material_dirty = false;
        self.scene = None;
        Ok(())
    }

    /// What the island is dressed in: where the liquid glass cannot run, the
    /// plain one stands in for it.
    fn worn(&self, material: Material) -> Material {
        if material == Material::Liquid && self.liquid.is_none() {
            Material::Glass
        } else {
            material
        }
    }

    /// Starts or ends the liquid glass, as `material` asks. A failure is no error:
    /// it leaves the plain glass on, and is tried again later.
    fn ready_liquid(&mut self, material: Material, afresh: bool) {
        if afresh || material != Material::Liquid {
            self.liquid = None;
        }
        let resting = self.liquid_rest.is_some_and(|until| Instant::now() < until);
        if material != Material::Liquid || self.liquid.is_some() || resting {
            return;
        }
        let size = (
            (WINDOW_WIDTH * self.scale).round() as u32,
            (WINDOW_HEIGHT * self.scale).round() as u32,
        );
        let shoulder = match self.style {
            IslandStyle::Island => 0.0,
            IslandStyle::Notch => NOTCH_SHOULDER * self.scale,
        };
        match Liquid::start(self.hwnd, &self.compositor, size, self.scale, shoulder) {
            Ok(liquid) => {
                self.liquid = Some(liquid);
                self.tell_liquid();
            }
            Err(error) => {
                eprintln!("liquid glass did not start: {error}");
                self.liquid_rest = Some(Instant::now() + LIQUID_REST);
            }
        }
    }

    /// Puts a glass that has just started where the island is now.
    fn tell_liquid(&self) {
        let (Some(liquid), Some(pill)) = (&self.liquid, self.pill) else {
            return;
        };
        let shown = pill != self.pill_for(Presentation::Hidden);
        let accent = self
            .scene
            .as_ref()
            .and_then(|scene| scene.vivid_artwork_accent(self.liquid_look));
        liquid.set_rim(accent.filter(|_| shown), true);
        liquid.set_shown(shown, self.hwnd);
        liquid.move_pill(self.pill_shape(pill), None);
        if let Some((left, _)) = self.bubble.spot.filter(|_| self.has_bubble()) {
            liquid.move_bubble(self.bubble_shape(left, pill), None, None);
        }
    }

    /// Keeps the glass right under the island after its window was raised.
    pub fn raise_glass(&self) {
        if let Some(liquid) = &self.liquid {
            liquid.follow(self.hwnd);
        }
    }

    /// The liquid glass `id` has left the screen.
    pub fn liquid_rests(&self, id: usize) {
        if let Some(liquid) = self.liquid.as_ref().filter(|liquid| liquid.id == id)
            && self.pill == Some(self.pill_for(Presentation::Hidden))
        {
            liquid.put_away();
        }
    }

    /// The liquid glass `id` is on its way in, and the content comes after it.
    pub fn liquid_arrives(&self, id: usize) -> Result<()> {
        let ours = self.liquid.as_ref().is_some_and(|liquid| liquid.id == id);
        if ours && self.pill != Some(self.pill_for(Presentation::Hidden)) {
            self.fade_content(true)?;
        }
        Ok(())
    }

    /// With liquid glass the island is not faded in and out as one: the glass comes
    /// and goes by itself, and what stands on it waits for it to be there.
    fn fade_content(&self, shown: bool) -> Result<()> {
        let (opacity, time, delay) = if shown {
            (1.0, CONTENT_ON_GLASS_FADE, CONTENT_ON_GLASS_DELAY)
        } else {
            (0.0, CONTENT_OFF_GLASS_FADE, Duration::ZERO)
        };
        for visual in &self.contents {
            fade(&self.compositor, visual, opacity, time, delay)?;
        }
        Ok(())
    }

    /// The liquid glass `id` has stopped by itself. Returns whether that changed
    /// what the island looks like.
    pub fn liquid_stopped(&mut self, id: usize) -> Result<bool> {
        let Some(stopped) = self.liquid.as_ref().filter(|liquid| liquid.id == id) else {
            return Ok(false);
        };
        (self.liquid_stops, self.liquid_rest) =
            after_liquid_stop(self.liquid_stops, stopped.has_worked(), Instant::now());
        self.redress_liquid(true)?;
        Ok(true)
    }

    fn redress_liquid(&mut self, afresh: bool) -> Result<()> {
        self.ready_liquid(self.material, afresh);
        let content = self.restore_content_without_liquid();
        self.set_host_backdrop(self.worn(self.material))?;
        self.dress_surfaces(self.worn(self.material))?;
        self.scene = None;
        content
    }

    fn restore_content_without_liquid(&self) -> Result<()> {
        if self.liquid.is_none()
            && self
                .pill
                .is_some_and(|pill| pill != self.pill_for(Presentation::Hidden))
        {
            // Nobody else would bring the content back that waited for the glass.
            for visual in &self.contents {
                fade(&self.compositor, visual, 1.0, FADE_IN, Duration::ZERO)?;
            }
        }
        Ok(())
    }

    /// The pill as the glass is told of it: its place on the window.
    fn pill_shape(&self, pill: Pill) -> Rounded {
        let (offset, shape) = self.outline(pill);
        let slide = if self.has_bubble() {
            self.bubble_shift()
        } else {
            0.0
        };
        Rounded {
            left: offset.X - slide,
            top: offset.Y,
            width: shape.width,
            height: shape.height,
            radius: shape.radius,
        }
    }

    fn bubble_shape(&self, left: f32, pill: Pill) -> Rounded {
        let size = Pill::BUBBLE.scaled(self.scale);
        let (top, shape) = match self.style {
            IslandStyle::Island => (self.style.bubble_top(self.scale, pill, size), size),
            IslandStyle::Notch => size.as_notch(size.height),
        };
        Rounded {
            left,
            top,
            width: shape.width,
            height: shape.height,
            radius: shape.radius,
        }
    }

    fn set_host_backdrop(&self, material: Material) -> Result<()> {
        let glass = i32::from(material == Material::Glass);
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const glass).cast(),
                size_of::<i32>() as u32,
            )
        }
    }

    fn dress_surfaces(&self, material: Material) -> Result<()> {
        let glass = material == Material::Glass;
        // Liquid glass draws every shape itself.
        let liquid = material == Material::Liquid;
        let surfaces = &self.surfaces;
        for visual in &surfaces.frost {
            visual.SetIsVisible(glass)?;
        }
        let rim = match self.style {
            IslandStyle::Island => &surfaces.rim,
            IslandStyle::Notch => &surfaces.rim_notch,
        };
        for shape in &surfaces.shapes {
            if liquid {
                shape.SetFillBrush(None::<&CompositionBrush>)?;
            } else if glass {
                shape.SetFillBrush(&surfaces.tint)?;
            } else {
                shape.SetFillBrush(&surfaces.black)?;
            }
            shape.SetStrokeBrush(rim)?;
            shape.SetStrokeThickness(if glass { RIM_WIDTH * self.scale } else { 0.0 })?;
        }
        // Black curves are a painted gradient. Glass ones are the blur itself, cut
        // to the curve, so that they match the pill they lead into.
        let size = NOTCH_SHOULDER * self.scale;
        for (index, (visual, center_x)) in self.shoulders.iter().zip([0.0, 1.0]).enumerate() {
            surfaces.shoulder_tint[index].SetIsVisible(glass)?;
            visual.SetIsVisible(self.style == IslandStyle::Notch && !liquid)?;
            if glass {
                visual.SetBrush(&surfaces.glass)?;
                visual.SetClip(&shoulder_clip(&self.compositor, size, center_x)?)?;
            } else {
                visual.SetBrush(&surfaces.shoulder_black[index])?;
                visual.SetClip(None::<&CompositionClip>)?;
            }
        }
        Ok(())
    }

    fn shows_shoulders(&self) -> bool {
        self.style == IslandStyle::Notch && self.worn(self.material) != Material::Liquid
    }

    pub fn painter(&self) -> &Painter {
        &self.painter
    }

    pub fn set_wave_motion(&mut self, motion: WaveMotion) -> Result<()> {
        self.wave_motion = motion;
        match self.scene.take() {
            Some(scene) => {
                let updated = self.update_wave(&scene, false);
                self.scene = Some(scene);
                updated
            }
            None => Ok(()),
        }
    }

    pub fn material_in_effect(&self) -> Material {
        self.worn(self.material)
    }

    pub fn set_pressed_drop(&mut self, button: Option<DropButton>) {
        self.pressed_drop = button;
    }

    fn drop_to_paint(&self, scene: &Scene) -> Option<DropButton> {
        self.pressed_drop.filter(|&button| {
            self.material_in_effect() == Material::Liquid && scene.shows_drop_view(button)
        })
    }

    pub fn set_liquid_look(&mut self, look: LiquidLook) {
        self.liquid_look = look;
    }

    pub fn set_wave_style(&mut self, style: WaveStyle) -> Result<()> {
        self.wave.set_style(&self.compositor, style)
    }

    pub fn set_wave_shape(&mut self, shape: WaveShape) -> Result<()> {
        self.wave.set_shape(&self.compositor, shape)
    }

    pub fn set_wave_pattern(&mut self, pattern: WavePattern) -> Result<()> {
        self.wave.set_pattern(&self.compositor, pattern)
    }

    /// Drops cached compact-pill text measurements and forces the next `present`
    /// to re-measure and re-place the pill and wave (e.g. after a `TextScaleFactor` change).
    pub fn invalidate_layout(&mut self) {
        self.fitted = None;
        self.scene = None;
    }

    pub fn set_style(&mut self, style: IslandStyle) -> Result<()> {
        let changed = self.style != style;
        self.style = style;
        self.scene = None;
        let had_liquid = self.liquid.is_some();
        self.ready_liquid(self.material, changed);
        if had_liquid {
            self.restore_content_without_liquid()?;
        }
        self.dress_surfaces(self.worn(self.material))?;
        self.snap_to_hidden()
    }

    /// Where the black shape of a pill goes, and what it is.
    fn outline(&self, pill: Pill) -> (Vector2, Pill) {
        let origin = self.pill_origin(pill);
        if self.style == IslandStyle::Island {
            return (origin, pill);
        }
        // A hidden notch has gone back into the top of the screen.
        let hidden = pill == self.pill_for(Presentation::Hidden);
        let (top, notch) = pill.as_notch(if hidden { 0.0 } else { pill.height });
        (
            Vector2 {
                X: origin.X,
                Y: top,
            },
            notch,
        )
    }

    /// The curves of a notch follow its sides with the same spring as its shape.
    fn spring_shoulders(
        &self,
        left: f32,
        shape: Pill,
        showing: bool,
        spring: Spring,
    ) -> Result<()> {
        let size = NOTCH_SHOULDER * self.scale;
        let [start, end] = &self.shoulders;
        spring_scalar(&self.compositor, start, h!("Offset.X"), left - size, spring)?;
        spring_scalar(
            &self.compositor,
            end,
            h!("Offset.X"),
            left + shape.width,
            spring,
        )?;
        for visual in &self.shoulders {
            fade(
                &self.compositor,
                visual,
                if showing { 1.0 } else { 0.0 },
                FADE_OUT,
                Duration::ZERO,
            )?;
        }
        Ok(())
    }

    /// Jumps to the hidden sliver, ready to spring open.
    pub fn snap_to_hidden(&mut self) -> Result<()> {
        for property in [h!("Size"), h!("CornerRadius"), h!("Offset")] {
            self.bubble.geometry.StopAnimation(property)?;
        }
        for property in [
            h!("Size.X"),
            h!("Size.Y"),
            h!("CornerRadius"),
            h!("Offset.X"),
            h!("Offset.Y"),
        ] {
            self.geometry.StopAnimation(property)?;
        }
        self.root.StopAnimation(h!("Opacity"))?;
        self.root.StopAnimation(h!("Scale"))?;
        self.root.SetOpacity(0.0)?;
        self.root.SetCenterPoint(Vector3 {
            X: self.window_width / 2.0,
            Y: 0.0,
            Z: 0.0,
        })?;
        self.root.SetScale(Vector3 {
            X: EMERGE_SCALE,
            Y: EMERGE_SCALE,
            Z: 1.0,
        })?;
        self.moving.StopAnimation(h!("Offset.X"))?;
        self.moving.SetOffset(Vector3::default())?;
        self.wave.hide_now()?;
        self.bubble.geometry.SetSize(Vector2::default())?;
        self.bubble.shown = None;
        self.bubble.spot = None;

        let pill = Pill::HIDDEN.scaled(self.scale);
        let (offset, shape) = self.outline(pill);
        self.geometry.SetSize(Vector2 {
            X: shape.width,
            Y: shape.height,
        })?;
        self.geometry.SetCornerRadius(Vector2 {
            X: shape.radius,
            Y: shape.radius,
        })?;
        self.geometry.SetOffset(offset)?;
        self.pill = Some(pill);
        if let Some(liquid) = &self.liquid {
            liquid.move_pill(self.pill_shape(pill), None);
            liquid.move_bubble(Rounded::default(), None, None);
            liquid.set_rim(None, true);
            liquid.set_shown(false, self.hwnd);
        }

        let size = NOTCH_SHOULDER * self.scale;
        for (visual, x) in self
            .shoulders
            .iter()
            .zip([offset.X - size, offset.X + shape.width])
        {
            visual.StopAnimation(h!("Offset.X"))?;
            visual.StopAnimation(h!("Opacity"))?;
            visual.SetOpacity(0.0)?;
            visual.SetSize(Vector2 { X: size, Y: size })?;
            visual.SetOffset(Vector3 {
                X: x,
                Y: 0.0,
                Z: 0.0,
            })?;
            visual.SetIsVisible(self.shows_shoulders())?;
        }
        Ok(())
    }

    pub fn pill_for(&self, presentation: Presentation) -> Pill {
        let pill = match presentation {
            Presentation::Compact => Pill {
                width: self.compact_width,
                ..Pill::COMPACT
            },
            Presentation::Level => self.preferences.indicator_style.level_layout().pill,
            Presentation::Alert if self.indicator_alert => {
                self.preferences.indicator_style.level_layout().pill
            }
            Presentation::Expanded if self.strip => Pill::EXPANDED_WITH_STRIP,
            other => Pill::for_presentation(other),
        };
        pill.scaled(self.scale)
    }

    /// Left edge of the pill in window pixels, which a bubble pushes left.
    pub fn pill_left(&self, pill: Pill) -> f32 {
        let slide = if self.has_bubble() {
            self.bubble_shift()
        } else {
            0.0
        };
        (self.window_width - pill.width) / 2.0 - slide
    }

    /// Gives way a little under a click, which makes it feel like a real object.
    pub fn press(&self) -> Result<()> {
        if let Some(liquid) = &self.liquid {
            liquid.press();
        }
        if super::spring::reduced_motion() {
            return Ok(());
        }
        let rest = Vector3 {
            X: 1.0,
            Y: 1.0,
            Z: 1.0,
        };
        let animation = self.compositor.CreateVector3KeyFrameAnimation()?;
        animation.InsertKeyFrame(0.0, rest)?;
        animation.InsertKeyFrame(
            0.3,
            Vector3 {
                X: PRESS_SCALE,
                Y: PRESS_SCALE,
                Z: 1.0,
            },
        )?;
        animation.InsertKeyFrame(1.0, rest)?;
        animation.SetDuration(TimeSpan::from(PRESS_TIME))?;
        self.root.StartAnimation(h!("Scale"), &animation)
    }

    /// A small hop when something finished, such as files reaching a phone.
    pub fn bounce(&self) -> Result<()> {
        if let Some(liquid) = &self.liquid {
            liquid.cheer();
        }
        if super::spring::reduced_motion() {
            return Ok(());
        }
        let rest = Vector3 {
            X: 1.0,
            Y: 1.0,
            Z: 1.0,
        };
        let animation = self.compositor.CreateVector3KeyFrameAnimation()?;
        animation.InsertKeyFrame(0.0, rest)?;
        animation.InsertKeyFrame(
            0.35,
            Vector3 {
                X: BOUNCE_SCALE,
                Y: BOUNCE_SCALE,
                Z: 1.0,
            },
        )?;
        animation.InsertKeyFrame(
            0.7,
            Vector3 {
                X: 0.99,
                Y: 0.99,
                Z: 1.0,
            },
        )?;
        animation.InsertKeyFrame(1.0, rest)?;
        animation.SetDuration(TimeSpan::from(BOUNCE_TIME))?;
        self.root.StartAnimation(h!("Scale"), &animation)
    }

    /// Fits the compact pill to the scene. Only measures when its text changed.
    fn fit_compact(&mut self, scene: &mut Scene) {
        let key = scene.fit_key();
        let known = self
            .fitted
            .as_ref()
            .filter(|(fitted, _)| *fitted == key)
            .map(|(_, fit)| *fit);
        let fit = known.unwrap_or_else(|| {
            scene.fit(|text, size, bold| self.painter.measure(text, size, bold).unwrap_or(0.0))
        });
        scene.fit = fit;
        self.compact_width = fit.width;
        self.fitted = Some((key, fit));
    }

    /// How round the corners look, which what sits inside them follows.
    fn corner(&self, pill: Pill) -> f32 {
        self.outline(pill).1.radius / self.scale
    }

    /// How far the pill sits left of centre to make room for a bubble.
    fn bubble_shift(&self) -> f32 {
        let bubble = Pill::BUBBLE.scaled(self.scale);
        (bubble.width + BUBBLE_GAP * self.scale) / 2.0
    }

    pub fn has_bubble(&self) -> bool {
        self.bubble.shown.is_some()
    }

    /// Left edge of the bubble in window pixels, given the pill beside it.
    pub fn bubble_left(&self, pill: Pill) -> f32 {
        (self.window_width + pill.width) / 2.0 - self.bubble_shift() + BUBBLE_GAP * self.scale
    }

    pub fn on_bubble(&self, x: i32, y: i32, pill: Pill) -> bool {
        let size = Pill::BUBBLE.scaled(self.scale);
        let left = self.bubble_left(pill);
        let top = self.style.bubble_top(self.scale, pill, size);
        let (x, y) = (x as f32, y as f32);
        self.has_bubble()
            && x >= left
            && x <= left + size.width
            && y >= top
            && y <= top + size.height
    }

    /// Returns whether the pill changes size, which the window has to allow for.
    pub fn present(
        &mut self,
        frame: &Frame,
        clock: &ClockText,
        now: Millis,
        scrub: Option<f32>,
        accent: Option<(&Arc<[u8]>, [u8; 3])>,
        instant_accent: bool,
    ) -> Result<bool> {
        let hidden = frame.presentation == Presentation::Hidden;
        let mut scene = Scene::new(
            frame,
            clock,
            now,
            scrub,
            self.wave_motion != WaveMotion::Hidden,
        );
        if let Some((artwork, rgb)) = accent {
            scene.set_artwork_accent(artwork, rgb);
        }
        if frame.presentation == Presentation::Level || scene.indicator_alert {
            scene.preferences.indicator_style = self.preferences.indicator_style;
        }
        if scene.media.is_some() {
            scene.preferences.media_layout = self.preferences.media_layout;
        }
        self.indicator_alert = scene.indicator_alert;
        if frame.presentation == Presentation::Compact {
            self.fit_compact(&mut scene);
        }
        self.strip = scene.has_strip();
        let pill = self.pill_for(frame.presentation);
        let resized = self.pill != Some(pill);
        let previous_accent = self
            .scene
            .as_ref()
            .map_or(self.wave.accent.target, Scene::artwork_accent);
        let target_accent = scene.artwork_accent();
        let compact = compact_to_compact(self.scene.as_ref(), &scene);
        let snap_accent = snap_accent_surface(
            previous_accent,
            target_accent,
            instant_accent,
            self.accent_fade,
            compact,
        );
        let bubble = frame.secondary.as_ref().map(|activity| activity.bubble());
        let bubble_changed = self.bubble.shown.is_some() != bubble.is_some();

        // When the pill hands what it showed to the bubble, or takes it from
        // there, the content shrinks into the bubble or grows out of it.
        let owner = frame.activity.as_ref().map(|activity| activity.kind);
        let aside = frame.secondary.as_ref().map(|activity| activity.kind);
        let trade = Trade {
            into_bubble: self.owner.is_some() && self.owner != owner && self.owner == aside,
            out_of_bubble: owner.is_some() && owner != self.owner && owner == self.aside,
        };
        let new_aside = aside.is_some() && self.aside.is_some() && aside != self.aside;
        (self.owner, self.aside) = if hidden { (None, None) } else { (owner, aside) };

        let was_gone = self.pill == Some(self.pill_for(Presentation::Hidden));
        if !hidden && was_gone && self.material == Material::Liquid && self.liquid.is_none() {
            self.redress_liquid(false)?;
        }
        if let Some(liquid) = &self.liquid {
            liquid.set_rim(
                scene.vivid_artwork_accent(self.liquid_look),
                hidden || was_gone,
            );
        }
        if !hidden && was_gone {
            if let Some(liquid) = &self.liquid {
                liquid.set_shown(true, self.hwnd);
                for property in [h!("Opacity"), h!("Scale")] {
                    self.root.StopAnimation(property)?;
                }
                self.root.SetOpacity(1.0)?;
                self.root.SetScale(Vector3 {
                    X: 1.0,
                    Y: 1.0,
                    Z: 1.0,
                })?;
                for visual in &self.contents {
                    visual.StopAnimation(h!("Opacity"))?;
                    visual.SetOpacity(0.0)?;
                }
                // `liquid_arrives` brings the content once the glass is there.
            } else {
                for visual in &self.contents {
                    visual.StopAnimation(h!("Opacity"))?;
                    visual.SetOpacity(1.0)?;
                }
                fade(
                    &self.compositor,
                    &self.root,
                    1.0,
                    EMERGE_FADE,
                    Duration::ZERO,
                )?;
                spring_vector3(
                    &self.compositor,
                    &self.root,
                    h!("Scale"),
                    (1.0, 1.0, 1.0),
                    LIVELY,
                )?;
            }
        } else if hidden && !was_gone {
            if let Some(liquid) = &self.liquid {
                liquid.set_shown(false, self.hwnd);
                self.fade_content(false)?;
            } else {
                fade(&self.compositor, &self.root, 0.0, LEAVE_FADE, LEAVE_DELAY)?;
                spring_vector3(
                    &self.compositor,
                    &self.root,
                    h!("Scale"),
                    (LEAVE_SCALE, LEAVE_SCALE, 1.0),
                    CALM,
                )?;
            }
        }

        scene.liquid_look = liquid_look_in_effect(self.worn(self.material), self.liquid_look);
        // Restarting the glass above can invalidate the cached scene.
        let pressed = self.drop_to_paint(&scene);
        let content = pressed_content_update(
            self.scene.as_ref().map(|shown| (shown, self.painted_drop)),
            (&scene, pressed),
            resized,
            snap_accent,
        );
        if resized || bubble_changed {
            let shrinking = self
                .pill
                .is_some_and(|shown| pill.width * pill.height < shown.width * shown.height);
            let spring = match (hidden, shrinking) {
                (true, _) => CALM,
                (false, true) if self.liquid.is_some() => glass_shrinks(),
                (false, false) if self.liquid.is_some() => glass_grows(),
                (false, true) => SOFT,
                (false, false) => LIVELY,
            };
            self.update_bubble(bubble, pill, spring, new_aside)?;
            self.spring_pill(pill, spring)?;
            self.pill = Some(pill);
        } else {
            self.update_bubble(bubble, pill, LIVELY, new_aside)?;
        }

        if hidden {
            self.wave.set_moving(&self.compositor, false)?;
            self.wave.set_visible(&self.compositor, false)?;
            self.wave
                .set_accent(&self.compositor, None, instant_accent)?;
            if snap_accent {
                for layer in &self.layers {
                    layer.visual.StopAnimation(h!("Opacity"))?;
                    layer.visual.SetOpacity(0.0)?;
                }
                self.accent_fade = false;
            }
            fade(
                &self.compositor,
                &self.layers[self.front].visual,
                0.0,
                FADE_OUT,
                Duration::ZERO,
            )?;
            self.scene = None;
            return Ok(resized);
        }

        if content == ContentUpdate::Keep {
            if resized || bubble_changed {
                let origin = self.pill_origin(pill);
                self.wave
                    .place(&self.compositor, pill, origin, self.scale)?;
            }
            self.update_wave(&scene, instant_accent)?;
            self.scene = Some(scene);
            return Ok(resized);
        }
        // The companion occupies the wave's old space. Remove the old visual
        // before painting it, rather than letting both overlap during a fade.
        if scene.has_task_beside() && self.wave.visible {
            self.wave.hide_now()?;
        }
        match content {
            ContentUpdate::Repaint | ContentUpdate::SnapRepaint => {
                self.repaint_front(&scene, pill)?
            }
            ContentUpdate::CrossFade | ContentUpdate::SnapNew => {
                self.cross_fade(&scene, pill, resized, trade)?;
                self.accent_fade = !compact && previous_accent != target_accent;
            }
            ContentUpdate::Keep => unreachable!(),
        }
        if matches!(content, ContentUpdate::SnapRepaint | ContentUpdate::SnapNew) {
            self.snap_content_opacity()?;
            self.accent_fade = false;
        }

        let origin = self.pill_origin(pill);
        self.wave
            .place(&self.compositor, pill, origin, self.scale)?;
        self.update_wave(&scene, instant_accent)?;
        self.scene = Some(scene);
        self.painted_drop = pressed;
        Ok(resized)
    }

    pub fn set_preferences(
        &mut self,
        preferences: island_core::presentation::PresentationPreferences,
    ) {
        self.preferences = preferences;
    }

    fn update_wave(&mut self, scene: &Scene, instant_accent: bool) -> Result<()> {
        self.wave
            .set_accent(&self.compositor, scene.artwork_accent(), instant_accent)?;
        let shows = scene.shows_wave() && self.wave_motion != WaveMotion::Hidden;
        self.wave.set_visible(&self.compositor, shows)?;
        self.wave.set_moving(
            &self.compositor,
            shows && self.wave_motion == WaveMotion::Always,
        )
    }

    /// Frees painted surfaces while nothing is on screen.
    pub fn release_content(&mut self) -> Result<()> {
        for layer in &mut self.layers {
            layer.brush.SetSurface(None::<&ICompositionSurface>)?;
            layer.visual.SetOpacity(0.0)?;
            layer.surface = None;
        }
        self.painter.forget_images();
        self.scene = None;
        self.accent_fade = false;
        Ok(())
    }

    fn spring_pill(&self, pill: Pill, spring: Spring) -> Result<()> {
        let (offset, shape) = self.outline(pill);
        let compositor = &self.compositor;
        let geometry = &self.geometry;
        let slide = if self.has_bubble() {
            -self.bubble_shift()
        } else {
            0.0
        };
        let tall = trailing(spring);
        if let Some(liquid) = &self.liquid {
            liquid.move_pill(self.pill_shape(pill), Some((spring, tall)));
        }
        spring_scalar(compositor, geometry, h!("Size.X"), shape.width, spring)?;
        spring_scalar(
            compositor,
            geometry,
            h!("Offset.X"),
            offset.X + slide,
            spring,
        )?;
        spring_scalar(compositor, geometry, h!("Size.Y"), shape.height, tall)?;
        spring_scalar(compositor, geometry, h!("Offset.Y"), offset.Y, tall)?;
        spring_vector2(
            compositor,
            geometry,
            h!("CornerRadius"),
            (shape.radius, shape.radius),
            tall,
        )?;
        if self.style == IslandStyle::Notch {
            let showing = pill != self.pill_for(Presentation::Hidden);
            self.spring_shoulders(offset.X + slide, shape, showing, spring)?;
        }
        spring_scalar(compositor, &self.moving, h!("Offset.X"), slide, spring)
    }

    /// `pop` says the bubble now stands for something else, which it shows by
    /// growing again rather than just changing its picture.
    fn update_bubble(
        &mut self,
        wanted: Option<Bubble>,
        pill: Pill,
        spring: Spring,
        pop: bool,
    ) -> Result<()> {
        let size = Pill::BUBBLE.scaled(self.scale);
        let compositor = self.compositor.clone();
        let top = self.style.bubble_top(self.scale, pill, size);
        let geometry = &self.bubble.geometry;

        let Some(content) = wanted else {
            if self.bubble.shown.take().is_some() {
                let edge = (self.window_width + pill.width) / 2.0 - size.width / 2.0;
                if let Some(liquid) = &self.liquid {
                    liquid.move_bubble(nothing_at(edge, top + size.height / 2.0), Some(CALM), None);
                }
                spring_vector2(&compositor, geometry, h!("Size"), (0.0, 0.0), CALM)?;
                spring_vector2(
                    &compositor,
                    geometry,
                    h!("Offset"),
                    (edge, top + size.height / 2.0),
                    CALM,
                )?;
                fade(
                    &compositor,
                    &self.bubble.visual,
                    0.0,
                    FADE_OUT,
                    Duration::ZERO,
                )?;
            }
            return Ok(());
        };
        let material = self.worn(self.material);
        let update = bubble_update(self.bubble.shown.as_ref(), &content, material, pop);
        if update == BubbleUpdate::Move {
            return self.move_bubble(pill, spring);
        }

        let painting = bubble_painting(&content, size.width, self.scale, material);
        let surface = self.painter.create_surface(size.width, size.height)?;
        self.painter.draw(&surface, &painting)?;
        self.bubble.brush.SetSurface(&surface)?;

        self.bubble.visual.SetSize(Vector2 {
            X: size.width,
            Y: size.height,
        })?;
        // The left edge is only known once the bubble counts as shown.
        self.bubble.shown = Some((content, material));
        if let BubbleUpdate::Repaint { pop } = update {
            // A new picture in a bubble that is already there follows the pill,
            // shape and all, as the same picture would.
            if pop {
                let visual = &self.bubble.visual;
                visual.SetCenterPoint(Vector3 {
                    X: size.width / 2.0,
                    Y: size.height / 2.0,
                    Z: 0.0,
                })?;
                visual.SetScale(Vector3 {
                    X: BUBBLE_START_SCALE,
                    Y: BUBBLE_START_SCALE,
                    Z: 1.0,
                })?;
                spring_vector3(&compositor, visual, h!("Scale"), (1.0, 1.0, 1.0), LIVELY)?;
            }
            return self.move_bubble(pill, spring);
        }
        let left = self.bubble_left(pill);
        self.bubble.spot = Some((left, top));
        // An earlier bubble may have been moved by a spring.
        jump_scalar(&compositor, &self.bubble.visual, h!("Offset.X"), left)?;
        jump_scalar(&compositor, &self.bubble.visual, h!("Offset.Y"), top)?;

        {
            let geometry = &self.bubble.geometry;
            let edge = left - BUBBLE_GAP * self.scale - size.width / 2.0;
            if let Some(liquid) = &self.liquid {
                liquid.move_bubble(
                    self.bubble_shape(left, pill),
                    Some(spring),
                    Some(nothing_at(edge, top + size.height / 2.0)),
                );
            }
            let (shape_top, shape) = match self.style {
                IslandStyle::Island => (top, size),
                IslandStyle::Notch => size.as_notch(size.height),
            };
            geometry.SetSize(Vector2::default())?;
            geometry.SetOffset(Vector2 {
                X: edge,
                Y: top + size.height / 2.0,
            })?;
            spring_vector2(
                &compositor,
                geometry,
                h!("Size"),
                (shape.width, shape.height),
                spring,
            )?;
            spring_vector2(
                &compositor,
                geometry,
                h!("CornerRadius"),
                (shape.radius, shape.radius),
                spring,
            )?;
            spring_vector2(
                &compositor,
                geometry,
                h!("Offset"),
                (left, shape_top),
                spring,
            )?;
            let visual = &self.bubble.visual;
            visual.SetCenterPoint(Vector3 {
                X: size.width / 2.0,
                Y: size.height / 2.0,
                Z: 0.0,
            })?;
            visual.SetScale(Vector3 {
                X: BUBBLE_START_SCALE,
                Y: BUBBLE_START_SCALE,
                Z: 1.0,
            })?;
            spring_vector3(&compositor, visual, h!("Scale"), (1.0, 1.0, 1.0), spring)?;
            fade(&compositor, visual, 1.0, FADE_IN, FADE_IN_DELAY)?;
        }
        Ok(())
    }

    /// Keeps a bubble beside a pill that changed size.
    fn move_bubble(&mut self, pill: Pill, spring: Spring) -> Result<()> {
        let size = Pill::BUBBLE.scaled(self.scale);
        let spot = (
            self.bubble_left(pill),
            self.style.bubble_top(self.scale, pill, size),
        );
        if self.bubble.spot == Some(spot) {
            return Ok(());
        }
        self.bubble.spot = Some(spot);
        let (left, top) = spot;
        if let Some(liquid) = &self.liquid {
            liquid.move_bubble(self.bubble_shape(left, pill), Some(spring), None);
        }
        let shape_top = match self.style {
            IslandStyle::Island => top,
            IslandStyle::Notch => size.as_notch(size.height).0,
        };
        spring_vector2(
            &self.compositor,
            &self.bubble.geometry,
            h!("Offset"),
            (left, shape_top),
            spring,
        )?;
        spring_scalar(
            &self.compositor,
            &self.bubble.visual,
            h!("Offset.X"),
            left,
            spring,
        )?;
        spring_scalar(
            &self.compositor,
            &self.bubble.visual,
            h!("Offset.Y"),
            top,
            spring,
        )
    }

    fn pill_origin(&self, pill: Pill) -> Vector2 {
        Vector2 {
            X: (self.window_width - pill.width) / 2.0,
            Y: self.style.margin() * self.scale,
        }
    }

    /// Updates running time without any fade, which would flicker every second.
    fn repaint_front(&mut self, scene: &Scene, pill: Pill) -> Result<()> {
        let painting = scene.painting_with_press(
            pill,
            self.scale,
            self.corner(pill),
            self.style == IslandStyle::Notch,
            self.worn(self.material),
            self.drop_to_paint(scene),
        );
        match &self.layers[self.front].surface {
            Some(surface) => self.painter.draw(surface, &painting),
            None => self.cross_fade(scene, pill, false, Trade::default()),
        }
    }

    fn snap_content_opacity(&self) -> Result<()> {
        for (index, layer) in self.layers.iter().enumerate() {
            layer.visual.StopAnimation(h!("Opacity"))?;
            layer
                .visual
                .SetOpacity(if index == self.front { 1.0 } else { 0.0 })?;
        }
        Ok(())
    }

    fn cross_fade(&mut self, scene: &Scene, pill: Pill, resized: bool, trade: Trade) -> Result<()> {
        let painting = scene.painting_with_press(
            pill,
            self.scale,
            self.corner(pill),
            self.style == IslandStyle::Notch,
            self.worn(self.material),
            self.drop_to_paint(scene),
        );
        let surface = self.painter.create_surface(pill.width, pill.height)?;
        self.painter.draw(&surface, &painting)?;

        let origin = self.pill_origin(pill);
        let incoming = &mut self.layers[1 - self.front];
        incoming.brush.SetSurface(&surface)?;
        incoming.surface = Some(surface);
        incoming.visual.SetSize(Vector2 {
            X: pill.width,
            Y: pill.height,
        })?;
        incoming.visual.SetOffset(Vector3 {
            X: origin.X,
            Y: origin.Y,
            Z: 0.0,
        })?;
        // The bubble sits on the right, so content from it grows out of there.
        let (center, start) = match (trade.out_of_bubble, resized) {
            (true, _) => (
                Vector3 {
                    X: pill.width,
                    Y: pill.height / 2.0,
                    Z: 0.0,
                },
                TRADE_SCALE,
            ),
            (false, true) => (
                Vector3 {
                    X: pill.width / 2.0,
                    Y: 0.0,
                    Z: 0.0,
                },
                CONTENT_START_SCALE,
            ),
            (false, false) => (
                Vector3 {
                    X: pill.width / 2.0,
                    Y: 0.0,
                    Z: 0.0,
                },
                1.0,
            ),
        };
        incoming.visual.SetCenterPoint(center)?;
        grow_to_full(&self.compositor, &incoming.visual, start)?;
        fade(
            &self.compositor,
            &incoming.visual,
            1.0,
            FADE_IN,
            FADE_IN_DELAY,
        )?;

        let outgoing = &self.layers[self.front];
        fade(
            &self.compositor,
            &outgoing.visual,
            0.0,
            FADE_OUT,
            Duration::ZERO,
        )?;
        if trade.into_bubble {
            let size = outgoing.visual.Size()?;
            outgoing.visual.SetCenterPoint(Vector3 {
                X: size.X,
                Y: size.Y / 2.0,
                Z: 0.0,
            })?;
            spring_vector3(
                &self.compositor,
                &outgoing.visual,
                h!("Scale"),
                (TRADE_SCALE, TRADE_SCALE, 1.0),
                SOFT,
            )?;
        } else if resized {
            let end = (CONTENT_END_SCALE, CONTENT_END_SCALE, 1.0);
            spring_vector3(&self.compositor, &outgoing.visual, h!("Scale"), end, SOFT)?;
        }

        self.front = 1 - self.front;
        Ok(())
    }
}
