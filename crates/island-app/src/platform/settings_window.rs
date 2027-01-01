//! The settings window: an ordinary window to move, minimize and close, unlike
//! the island. It exists only while open, so it costs nothing the rest of the time.
//! It paints on the CPU, as a few dozen shapes on demand never need a GPU.

use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use crate::settings_view::{
    Action, Control, DISABLED_OPACITY, Focus, Look, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, Page,
    Rect, SettingsState, View, WINDOW_HEIGHT, WINDOW_WIDTH, view_scrolled,
};
use island_core::layout::LiquidLook;
use island_core::presentation::MediaLayout;
use island_core::settings::{SettingsTheme, WindowBounds};
use island_core::{IslandStyle, Material, ProgressStyle, TaskLayout};
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::{
    COLORREF, D2DERR_RECREATE_TARGET, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1CreateFactory, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateRectRgn, CreateSolidBrush, DeleteObject, EndPaint,
    GetMonitorInfoW, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SetBkColor, SetTextColor,
    SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY,
    VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, HSTRING, Interface, PCWSTR, Result, w};

use crate::platform::accessibility::{self, HighContrastColors};
use crate::platform::uia::{self, A11yNode, A11yRole, UiaHost};
use crate::render::{
    Align, BarRun, Bounds, Font, OutlineRun, Painter, Painting, RingRun, ShapeRun, TextRun,
};

const CLASS: PCWSTR = w!("IsloraSettings");
/// Sent to a running island by a second start of the app.
pub const MSG_OPEN_SETTINGS: u32 = WM_APP + 17;
/// Posted to the island, as a closing window cannot touch the app that owns it.
pub const MSG_SETTINGS_CLOSED: u32 = WM_APP + 18;

/// Resource number from app.rc.
const APP_ICON: usize = 1;
const STYLE: WINDOW_STYLE = WINDOW_STYLE(
    WS_OVERLAPPED.0
        | WS_CAPTION.0
        | WS_SYSMENU.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0
        | WS_THICKFRAME.0,
);
const FIELD_INSET: f32 = 12.0;
const FIELD_TEXT_HEIGHT: f32 = 20.0;
const FIELD_FONT_SIZE: f32 = 14.0;
/// Further up than any field is high.
const OUT_OF_SIGHT: f32 = 1_000.0;

#[derive(Clone, Copy, PartialEq)]
struct ThemePalette {
    dark: bool,
    background: [f32; 4],
    sidebar: [f32; 4],
    surface: [f32; 4],
    surface_hover: [f32; 4],
    hairline: [f32; 4],
    accent: [f32; 4],
    switch_off: [f32; 4],
    knob: [f32; 4],
    focus_ring: [f32; 4],
    text_rgb: [f32; 3],
    wash_rgb: [f32; 3],
    field_bg: COLORREF,
    field_text: COLORREF,
}

impl ThemePalette {
    fn dark() -> Self {
        Self {
            dark: true,
            background: [0.078, 0.078, 0.094, 1.0],
            sidebar: [0.055, 0.055, 0.071, 1.0],
            surface: [0.122, 0.122, 0.149, 1.0],
            surface_hover: [0.157, 0.157, 0.192, 1.0],
            hairline: [1.0, 1.0, 1.0, 0.08],
            accent: [1.0, 0.624, 0.039, 1.0],
            switch_off: [0.267, 0.267, 0.306, 1.0],
            knob: [1.0, 1.0, 1.0, 1.0],
            focus_ring: [1.0, 1.0, 1.0, 1.0],
            text_rgb: [1.0, 1.0, 1.0],
            wash_rgb: [1.0, 1.0, 1.0],
            field_bg: COLORREF(0x0026_1F1F),
            field_text: COLORREF(0x00FF_FFFF),
        }
    }

    fn light() -> Self {
        Self {
            dark: false,
            background: [0.957, 0.961, 0.973, 1.0],
            sidebar: [0.918, 0.925, 0.941, 1.0],
            surface: [1.0, 1.0, 1.0, 1.0],
            surface_hover: [0.945, 0.949, 0.961, 1.0],
            hairline: [0.08, 0.08, 0.10, 0.12],
            accent: [0.878, 0.490, 0.0, 1.0],
            switch_off: [0.745, 0.757, 0.784, 1.0],
            knob: [1.0, 1.0, 1.0, 1.0],
            focus_ring: [0.10, 0.10, 0.12, 1.0],
            text_rgb: [0.09, 0.09, 0.11],
            wash_rgb: [0.08, 0.08, 0.10],
            field_bg: COLORREF(0x00FF_FFFF),
            field_text: COLORREF(0x001C_1818),
        }
    }

    fn high_contrast(hc: HighContrastColors) -> Self {
        Self {
            dark: hc.dark,
            background: hc.background,
            sidebar: hc.background,
            surface: hc.surface,
            surface_hover: hc.highlight,
            hairline: hc.border,
            accent: hc.highlight,
            switch_off: [
                hc.disabled_rgb[0],
                hc.disabled_rgb[1],
                hc.disabled_rgb[2],
                1.0,
            ],
            knob: hc.highlight_text,
            focus_ring: hc.border,
            text_rgb: hc.text_rgb,
            wash_rgb: [hc.border[0], hc.border[1], hc.border[2]],
            field_bg: hc.field_bg,
            field_text: hc.field_text,
        }
    }

    fn resolve(theme: SettingsTheme) -> Self {
        if let Some(hc) = accessibility::high_contrast_colors() {
            return Self::high_contrast(hc);
        }
        match theme {
            SettingsTheme::Dark => Self::dark(),
            SettingsTheme::Light => Self::light(),
            SettingsTheme::System => {
                if system_uses_dark_theme() {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }

    fn wash(&self, alpha: f32) -> [f32; 4] {
        [self.wash_rgb[0], self.wash_rgb[1], self.wash_rgb[2], alpha]
    }
}

fn system_uses_dark_theme() -> bool {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&raw mut size),
        )
    };
    if status.is_ok() { value == 0 } else { true }
}

const ICON_MUSIC: &str = "\u{E8D6}";
const ICON_VOLUME: &str = "\u{E767}";

static OWNER: AtomicIsize = AtomicIsize::new(0);
/// The address box, whose keys the message loop has to look at first.
static FIELD: AtomicIsize = AtomicIsize::new(0);
/// The sidebar search box, whose keys the message loop also routes first.
static SEARCH_FIELD: AtomicIsize = AtomicIsize::new(0);
/// Control ID for the calendar address box (`WM_COMMAND` / `EN_SETFOCUS`).
pub const ADDRESS_CONTROL_ID: usize = 1001;
/// Control ID for the sidebar search box (`WM_COMMAND` / `EN_CHANGE` / `EN_SETFOCUS`).
pub const SEARCH_CONTROL_ID: usize = 1002;

pub struct SettingsWindow {
    hwnd: HWND,
    target: ID2D1HwndRenderTarget,
    context: ID2D1DeviceContext,
    address: HWND,
    address_label: HWND,
    search: HWND,
    search_label: HWND,
    address_font: HFONT,
    address_font_scale: f32,
    /// The monitor's DPI, which sizes the title bar and borders.
    dpi: u32,
    field_brush: HBRUSH,
    scale: f32,
    text_scale: f32,
    client_width: f32,
    client_height: f32,
    palette: ThemePalette,
    state: SettingsState,
    view: View,
    hovered: Option<Action>,
    tracking_pointer: bool,
    focus: Option<Focus>,
    /// The focus is outlined only once the keyboard is in use, as in Windows.
    ring: bool,
    /// The preview's shapes for the choices in effect.
    shapes: Vec<Shape>,
    /// The shapes it is moving from, and since when, after a change.
    transition: Option<(Vec<Shape>, Instant)>,
    /// How far the page is scrolled.
    scroll: f32,
    /// Where the pointer took hold of the scroll bar, and the offset then.
    scroll_grab: Option<(f32, f32)>,
    uia: UiaHost,
}

impl SettingsWindow {
    /// `hidden_away` keeps it off every screen and out of focus, for tests.
    pub fn open(
        owner: HWND,
        wnd_proc: WNDPROC,
        state: SettingsState,
        address: &str,
        initial_bounds: Option<WindowBounds>,
        hidden_away: bool,
    ) -> Result<Self> {
        OWNER.store(owner.0 as isize, Ordering::Relaxed);
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: wnd_proc,
                hInstance: instance.into(),
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: LoadIconW(
                    Some(instance.into()),
                    PCWSTR(std::ptr::without_provenance(APP_ICON)),
                )?,
                ..Default::default()
            };
            // Fails only when the window was opened before, which leaves the class.
            RegisterClassW(&class);
            let title_text = crate::i18n::t("Islora Settings", "Islora Ayarlar\u{131}");
            let title = HSTRING::from(title_text);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                &title,
                STYLE,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            if let Ok(big) = LoadImageW(
                Some(instance.into()),
                PCWSTR(std::ptr::without_provenance(APP_ICON)),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            ) {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(big.0 as isize)),
                );
            }
            if let Ok(small) = LoadImageW(
                Some(instance.into()),
                PCWSTR(std::ptr::without_provenance(APP_ICON)),
                IMAGE_ICON,
                16,
                16,
                LR_SHARED,
            ) {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(small.0 as isize)),
                );
            }
            let palette = ThemePalette::resolve(state.settings_theme);
            let dark: i32 = i32::from(palette.dark);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of::<i32>() as u32,
            );
            let dpi = GetDpiForWindow(hwnd);
            // The point (0, 0) is on the primary monitor.
            let (at_x, at_y) = match initial_bounds {
                Some(saved) if !hidden_away => {
                    (saved.x + saved.width / 2, saved.y + saved.height / 2)
                }
                _ => (0, 0),
            };
            let work = work_area_for(at_x, at_y)?;
            let scale = scale_for(dpi, work)?;
            let (default_w, default_h) = client_size(WINDOW_WIDTH, WINDOW_HEIGHT, scale);
            let (frame_default_w, frame_default_h) = frame_size(default_w, default_h, dpi)?;
            let (min_w_px, min_h_px) = client_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, scale);
            let (min_frame_w, min_frame_h) = frame_size(min_w_px, min_h_px, dpi)?;
            let bounds = if hidden_away {
                WindowBounds {
                    x: -8000,
                    y: 100,
                    width: frame_default_w,
                    height: frame_default_h,
                }
            } else if let Some(saved) = initial_bounds {
                saved.clamp_to_work_area(work, min_frame_w, min_frame_h)
            } else {
                centered_in(work, frame_default_w, frame_default_h)
            };
            SetWindowPos(
                hwnd,
                None,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )?;

            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let width = (client.right - client.left).max(1) as u32;
            let height = (client.bottom - client.top).max(1) as u32;
            let client_width = (width as f32 / scale).max(MIN_WINDOW_WIDTH);
            let client_height = (height as f32 / scale).max(MIN_WINDOW_HEIGHT);

            let target = create_target(hwnd, width, height)?;
            let context = target.cast()?;
            let (address, address_label) = create_address_field(hwnd, instance.into(), address)?;
            FIELD.store(address.0 as isize, Ordering::Relaxed);
            let (search, search_label) = create_search_field(hwnd, instance.into())?;
            SEARCH_FIELD.store(search.0 as isize, Ordering::Relaxed);
            let field_brush = CreateSolidBrush(palette.field_bg);
            let view = view_scrolled(&state, client_width, client_height, 0.0);
            let shapes = preview_shapes(&state, view.preview.map_or(0.0, |r| r.width));
            let mut window = Self {
                hwnd,
                target,
                context,
                address,
                address_label,
                search,
                search_label,
                address_font: HFONT::default(),
                address_font_scale: 0.0,
                field_brush,
                dpi,
                scale,
                text_scale: accessibility::text_scale_factor(),
                client_width,
                client_height,
                palette,
                view,
                shapes,
                state,
                hovered: None,
                tracking_pointer: false,
                focus: None,
                ring: false,
                transition: None,
                scroll: 0.0,
                scroll_grab: None,
                uia: UiaHost::new(hwnd, title_text, "IsloraSettingsRoot"),
            };
            window.fit_address_field();
            window.show_address_on_its_page();
            window.show_search_field();
            window.sync_uia();
            let show = if hidden_away {
                SW_SHOWNOACTIVATE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(hwnd, show);
            if !hidden_away {
                // STARTUPINFO may override the first ShowWindow call (for
                // example when a background launcher starts us hidden).
                // Ensure the settings window is actually visible.
                if !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            Ok(window)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn window_bounds(&self) -> Option<WindowBounds> {
        unsafe {
            if !IsWindow(Some(self.hwnd)).as_bool() || IsIconic(self.hwnd).as_bool() {
                return None;
            }
            let mut rect = RECT::default();
            GetWindowRect(self.hwnd, &mut rect).ok()?;
            Some(WindowBounds {
                x: rect.left,
                y: rect.top,
                width: (rect.right - rect.left).max(1),
                height: (rect.bottom - rect.top).max(1),
            })
        }
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            } else if !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn state(&self) -> &SettingsState {
        &self.state
    }

    fn lay_out(&mut self) {
        self.view = view_scrolled(
            &self.state,
            self.client_width,
            self.client_height,
            self.scroll,
        );
        self.scroll = self.view.body.offset;
    }

    /// Moves the page, if it can go there. The pointer is then over something else.
    fn scroll_to(&mut self, offset: f32) {
        let before = self.scroll;
        self.scroll = offset;
        self.lay_out();
        if self.scroll == before {
            return;
        }
        self.fit_address_field();
        self.sync_uia();
        self.repaint();
    }

    /// Returns what the pointer is on now if that changed, as `on_pointer` does.
    pub fn on_wheel(&mut self, turned: i16) -> Option<Option<Action>> {
        let mut lines = 3u32;
        // SAFETY: Windows writes one u32, which `lines` has room for.
        let asked = unsafe {
            SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                Some((&raw mut lines).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        if asked.is_err() {
            lines = 3;
        }
        let page = self.view.body.area.height * 0.9;
        // The largest number stands for a whole page at a time.
        let notch = (lines as f32 * WHEEL_LINE).min(page);
        let turned = f32::from(turned) / WHEEL_DELTA as f32;
        self.scroll_to(self.scroll - turned * notch);
        let mut pointer = POINT::default();
        unsafe {
            GetCursorPos(&mut pointer).ok()?;
            ScreenToClient(self.hwnd, &mut pointer).ok().ok()?;
        }
        self.on_pointer(pointer.x, pointer.y)
    }

    /// Takes hold of the scroll bar if the pointer is on it.
    pub fn grab_scroll_bar(&mut self, x: i32, y: i32) {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        if self.view.body.grabs(x, y) {
            self.scroll_grab = Some((y, self.scroll));
            unsafe { SetCapture(self.hwnd) };
        }
    }

    /// Returns whether the scroll bar was being dragged, so that letting go of
    /// it does not count as a click.
    pub fn release_scroll_bar(&mut self) -> bool {
        let held = self.scroll_grab.take().is_some();
        if held {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        held
    }

    /// Something else took the mouse, which is not to be let go of here.
    pub fn lose_scroll_bar(&mut self) {
        self.scroll_grab = None;
    }

    /// One step of the preview's move to a new choice. The timer stops with it.
    pub fn on_timer(&mut self) {
        let done = self
            .transition
            .as_ref()
            .is_none_or(|(_, started)| started.elapsed() >= TRANSITION);
        if done {
            self.transition = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), PREVIEW_TIMER);
            }
        }
        self.repaint();
    }

    pub fn update(&mut self, state: SettingsState) {
        self.text_scale = accessibility::text_scale_factor();
        let palette = ThemePalette::resolve(state.settings_theme);
        if palette != self.palette {
            self.apply_palette(palette);
        }
        // Another page, and the results of a search, start at the top.
        let searching = |state: &SettingsState| !state.search_query.trim().is_empty();
        if state.page != self.state.page || searching(&state) != searching(&self.state) {
            self.scroll = 0.0;
        }
        self.view = view_scrolled(&state, self.client_width, self.client_height, self.scroll);
        self.scroll = self.view.body.offset;
        let shapes = preview_shapes(&state, self.view.preview.map_or(0.0, |r| r.width));
        // A new choice on the same page moves the preview there. Another page
        // simply shows its own.
        if !state.reduced_motion
            && state.page == self.state.page
            && shapes != self.shapes
            && !self.shapes.is_empty()
        {
            let from = std::mem::replace(&mut self.shapes, shapes);
            self.transition = Some((from, Instant::now()));
            unsafe { SetTimer(Some(self.hwnd), PREVIEW_TIMER, TRANSITION_TICK_MS, None) };
        } else {
            self.shapes = shapes;
            self.transition = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), PREVIEW_TIMER);
            }
        }
        self.state = state;
        // A page change can take away what the keyboard was on.
        if self
            .focus
            .is_some_and(|focus| !self.view.focus_order(self.state.page).contains(&focus))
        {
            self.focus = None;
        }
        self.fit_address_field();
        self.show_address_on_its_page();
        self.show_search_field();
        self.sync_uia();
        self.repaint();
    }

    fn apply_palette(&mut self, palette: ThemePalette) {
        self.palette = palette;
        unsafe {
            let dark: i32 = i32::from(palette.dark);
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of::<i32>() as u32,
            );
            let brush = CreateSolidBrush(palette.field_bg);
            if !brush.is_invalid() {
                let old = std::mem::replace(&mut self.field_brush, brush);
                if !old.is_invalid() {
                    let _ = DeleteObject(old.into());
                }
            }
            let _ = InvalidateRect(Some(self.address), None, true);
            let _ = InvalidateRect(Some(self.search), None, true);
        }
    }

    pub fn on_size(&mut self, width_px: u32, height_px: u32) {
        if width_px == 0 || height_px == 0 {
            return;
        }
        self.client_width = (width_px as f32 / self.scale).max(MIN_WINDOW_WIDTH);
        self.client_height = (height_px as f32 / self.scale).max(MIN_WINDOW_HEIGHT);
        unsafe {
            let _ = self.target.Resize(&D2D_SIZE_U {
                width: width_px,
                height: height_px,
            });
        }
        self.lay_out();
        self.shapes = preview_shapes(&self.state, self.view.preview.map_or(0.0, |r| r.width));
        self.transition = None;
        self.reconcile_focus();
        self.fit_address_field();
        self.show_search_field();
        self.sync_uia();
        self.repaint();
    }

    pub fn on_move(&self) {
        self.sync_uia();
    }

    pub fn on_edit_focus(&mut self, target: Focus) {
        self.focus = Some(target);
        self.ring = false;
        self.sync_uia();
        self.repaint();
    }

    fn reconcile_focus(&mut self) {
        if self
            .focus
            .is_some_and(|focus| !self.view.focus_order(self.state.page).contains(&focus))
        {
            let was_edit = matches!(self.focus, Some(Focus::Search | Focus::Address));
            self.focus = None;
            if was_edit {
                self.take_focus();
            }
        }
    }

    pub fn on_get_min_max_info(&self, info: &mut MINMAXINFO) {
        let (min_w, min_h) = client_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, self.scale);
        if let Ok((fw, fh)) = frame_size(min_w, min_h, self.dpi) {
            info.ptMinTrackSize.x = fw;
            info.ptMinTrackSize.y = fh;
        }
    }

    /// Tab and the arrows move the focus, and Enter or Space press what it is on.
    /// Returns the press for the app to carry out.
    pub fn on_key(&mut self, key: VIRTUAL_KEY, shift: bool) -> Option<Action> {
        match key {
            VK_TAB => self.move_focus(!shift),
            VK_DOWN | VK_RIGHT => self.move_focus(true),
            VK_UP | VK_LEFT => self.move_focus(false),
            VK_NEXT => self.scroll_to(self.scroll + self.view.body.area.height * 0.9),
            VK_PRIOR => self.scroll_to(self.scroll - self.view.body.area.height * 0.9),
            VK_END => self.scroll_to(f32::MAX),
            VK_HOME => self.scroll_to(0.0),
            VK_RETURN | VK_SPACE => {
                if self.search_has_focus() {
                    return if key == VK_RETURN {
                        self.view.controls.iter().find_map(|c| {
                            matches!(c.action, Action::SearchJump { .. }).then_some(c.action)
                        })
                    } else {
                        None
                    };
                }
                if self.address_has_focus() {
                    return (key == VK_RETURN).then_some(Action::SaveCalendar);
                }
                return match self.focus {
                    Some(Focus::Control(action)) => Some(action),
                    Some(Focus::Address) => Some(Action::SaveCalendar),
                    Some(Focus::Search) if key == VK_RETURN => {
                        self.view.controls.iter().find_map(|c| {
                            matches!(c.action, Action::SearchJump { .. }).then_some(c.action)
                        })
                    }
                    Some(Focus::Search) | None => None,
                };
            }
            _ => {}
        }
        None
    }

    fn move_focus(&mut self, forward: bool) {
        let current = if self.search_has_focus() {
            Some(Focus::Search)
        } else if self.address_has_focus() {
            Some(Focus::Address)
        } else {
            self.focus
        };
        self.focus = self.view.step_focus(self.state.page, current, forward);
        self.ring = true;
        if let Some(focus) = self.focus {
            self.scroll_to(self.view.offset_for(focus));
        }
        let target = match self.focus {
            Some(Focus::Address) => self.address,
            Some(Focus::Search) => self.search,
            _ => self.hwnd,
        };
        unsafe {
            let _ = SetFocus(Some(target));
        }
        self.sync_uia();
        self.uia.notify_focus_changed();
        self.repaint();
    }

    /// A click moves the focus too, without outlining it.
    pub fn focus_on(&mut self, action: Action) {
        self.focus = Some(Focus::Control(action));
        self.ring = false;
        self.sync_uia();
        self.uia.notify_focus_changed();
    }

    pub fn on_get_object(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        self.uia.on_get_object(wparam, lparam)
    }

    pub fn action_for_uia_id(&self, runtime_id: i32) -> Option<Action> {
        let index = usize::try_from(runtime_id.checked_sub(1)?).ok()?;
        let control = self.view.controls.get(index)?;
        control.enabled.then_some(control.action)
    }

    pub fn announce(&self, activity_id: &str, message: &str, assertive: bool) {
        self.uia.announce(activity_id, message, assertive);
    }

    pub fn sync_language(&self) {
        let title = crate::i18n::t("Islora Settings", "Islora Ayarlar\u{131}");
        let hint = HSTRING::from(crate::i18n::t("Search settings...", "Ayar ara..."));
        self.uia.set_name(title);
        let title = HSTRING::from(title);
        let address_name = address_field_name();
        let search_name = search_field_name();
        uia::set_hwnd_accessible_name(self.address, address_name);
        uia::set_hwnd_accessible_name(self.search, search_name);
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &title);
            let _ = SetWindowTextW(self.address_label, &HSTRING::from(address_name));
            let _ = SetWindowTextW(self.search_label, &HSTRING::from(search_name));
            SendMessageW(
                self.search,
                0x1501,
                Some(WPARAM(1)),
                Some(LPARAM(hint.as_ptr() as isize)),
            );
        }
    }

    fn sync_uia(&self) {
        let mut nodes = Vec::with_capacity(self.view.controls.len());
        for (index, control) in self.view.controls.iter().enumerate() {
            let (role, toggled) = match control.look {
                Look::Tab { selected, .. } => (A11yRole::TabItem, Some(selected)),
                Look::Switch { on } => (A11yRole::Switch, Some(on)),
                Look::Choice { selected } => (A11yRole::Button, Some(selected)),
                Look::Button | Look::Step => (A11yRole::Button, None),
            };
            let visible = self.view.visible(index);
            let bounds = visible.unwrap_or(control.bounds);
            let (left, top, width, height) = uia::dip_rect_to_screen(
                self.hwnd,
                self.scale,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
            );
            let name = control.spoken.as_ref().unwrap_or(&control.label).clone();
            nodes.push(A11yNode {
                runtime_id: index as i32 + 1,
                automation_id: format!("settings_ctrl_{}", index + 1),
                name,
                role,
                left,
                top,
                width,
                height,
                enabled: control.enabled,
                offscreen: visible.is_none(),
                focused: self.focus == Some(Focus::Control(control.action)),
                toggled,
                value_text: None,
            });
        }
        if let Some((ref banner, rect)) = self.view.status_banner {
            let visible = self.view.body.visible(rect);
            let rect = visible.unwrap_or(rect);
            let (left, top, width, height) = uia::dip_rect_to_screen(
                self.hwnd,
                self.scale,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
            );
            nodes.push(A11yNode {
                runtime_id: self.view.controls.len() as i32 + 1,
                automation_id: "settings_config_status".to_owned(),
                name: banner.clone(),
                role: A11yRole::Text,
                left,
                top,
                width,
                height,
                enabled: true,
                offscreen: visible.is_none(),
                focused: false,
                toggled: None,
                value_text: None,
            });
        }
        self.uia.update_nodes(nodes);
    }

    pub fn pointer_on_control(&self) -> bool {
        let mut pointer = POINT::default();
        unsafe {
            if GetCursorPos(&mut pointer).is_err()
                || !ScreenToClient(self.hwnd, &mut pointer).as_bool()
            {
                return false;
            }
        }
        self.action_at(pointer.x, pointer.y).is_some()
    }

    fn show_address_on_its_page(&self) {
        let shown = if self.view.address_field.is_some() {
            SW_SHOWNA
        } else {
            SW_HIDE
        };
        unsafe {
            let _ = ShowWindow(self.address, shown);
        }
    }

    fn show_search_field(&self) {
        let shown = if self.view.search_field.is_some() {
            SW_SHOWNA
        } else {
            SW_HIDE
        };
        unsafe {
            let _ = ShowWindow(self.search, shown);
        }
    }

    pub fn search_text(&self) -> String {
        unsafe {
            let length = GetWindowTextLengthW(self.search).max(0) as usize;
            let mut text = vec![0_u16; length + 1];
            let copied = GetWindowTextW(self.search, &mut text).max(0) as usize;
            String::from_utf16_lossy(&text[..copied]).trim().to_owned()
        }
    }

    pub fn clear_search(&mut self) {
        unsafe {
            let _ = SetWindowTextW(self.search, w!(""));
        }
    }

    pub fn search_has_focus(&self) -> bool {
        self.focus == Some(Focus::Search)
            || unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == self.search }
    }

    pub fn leave_search_focus(&mut self) {
        self.focus = None;
        self.take_focus();
        self.repaint();
    }

    /// Brings the setting a search found into view and puts the keyboard on it.
    pub fn show_setting(&mut self, key: &str) {
        let Some(focus) = self.view.focus_for_key(key) else {
            return;
        };
        self.scroll_to(self.view.offset_for(focus));
        if !self.view.focus_order(self.state.page).contains(&focus) {
            return;
        }
        self.focus = Some(focus);
        self.ring = true;
        if focus == Focus::Address {
            unsafe {
                let _ = SetFocus(Some(self.address));
            }
        }
        self.sync_uia();
        self.uia.notify_focus_changed();
        self.repaint();
    }

    pub fn address(&self) -> String {
        unsafe {
            let length = GetWindowTextLengthW(self.address).max(0) as usize;
            let mut text = vec![0_u16; length + 1];
            let copied = GetWindowTextW(self.address, &mut text).max(0) as usize;
            String::from_utf16_lossy(&text[..copied]).trim().to_owned()
        }
    }

    pub fn action_at(&self, x: i32, y: i32) -> Option<Action> {
        self.view
            .action_at(x as f32 / self.scale, y as f32 / self.scale)
    }

    pub fn on_pointer(&mut self, x: i32, y: i32) -> Option<Option<Action>> {
        if let Some((from, offset)) = self.scroll_grab {
            let by = y as f32 / self.scale - from;
            self.scroll_to(self.view.body.dragged(offset, by));
            return None;
        }
        if !self.tracking_pointer {
            let mut leave = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.tracking_pointer = unsafe { TrackMouseEvent(&mut leave) }.is_ok();
        }
        let next = self.action_at(x, y);
        self.set_hovered(next).then_some(next)
    }

    pub fn on_pointer_left(&mut self) -> bool {
        self.tracking_pointer = false;
        self.set_hovered(None)
    }

    fn set_hovered(&mut self, action: Option<Action>) -> bool {
        if action != self.hovered {
            self.hovered = action;
            self.repaint();
            true
        } else {
            false
        }
    }

    /// Takes the keyboard from the address box, so that a click outside it counts.
    pub fn take_focus(&self) {
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(self.hwnd));
        }
    }

    pub fn address_has_focus(&self) -> bool {
        self.focus == Some(Focus::Address)
            || unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == self.address }
    }

    pub fn leave_address_focus(&mut self) {
        self.focus = None;
        self.take_focus();
        self.repaint();
    }

    /// The colours of the address box, which Windows asks for on every paint of it.
    pub fn color_field(&self, dc: HDC) -> LRESULT {
        unsafe {
            SetTextColor(dc, self.palette.field_text);
            SetBkColor(dc, self.palette.field_bg);
        }
        LRESULT(self.field_brush.0 as isize)
    }

    pub fn on_dpi_changed(&mut self, dpi: u32, suggested: &RECT) {
        self.dpi = dpi;
        self.scale = dpi as f32 / 96.0;
        let mut bounds = WindowBounds {
            x: suggested.left,
            y: suggested.top,
            width: suggested.right - suggested.left,
            height: suggested.bottom - suggested.top,
        };
        // If Windows cannot say, the suggested rectangle is used as it is.
        if let Ok(work) = work_area_for(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2)
            && let Ok(scale) = scale_for(dpi, work)
        {
            self.scale = scale;
            let (min_w, min_h) = client_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, scale);
            if let Ok((min_w, min_h)) = frame_size(min_w, min_h, dpi) {
                bounds = bounds.clamp_to_work_area(work, min_w, min_h);
            }
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let mut client = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut client);
            let width = (client.right - client.left).max(1) as u32;
            let height = (client.bottom - client.top).max(1) as u32;
            self.client_width = (width as f32 / self.scale).max(MIN_WINDOW_WIDTH);
            self.client_height = (height as f32 / self.scale).max(MIN_WINDOW_HEIGHT);
            let _ = self.target.Resize(&D2D_SIZE_U { width, height });
        }
        self.lay_out();
        self.shapes = preview_shapes(&self.state, self.view.preview.map_or(0.0, |r| r.width));
        self.reconcile_focus();
        self.fit_address_field();
        self.show_search_field();
        self.sync_uia();
        self.repaint();
    }

    /// Sizes the address box to the window's scale, with a font to match.
    fn fit_address_field(&mut self) {
        let scale = self.scale;
        let scaled_font = accessibility::scale_font_size(
            FIELD_FONT_SIZE,
            self.text_scale,
            accessibility::SETTINGS_MAX_TEXT_SCALE,
        ) * scale;
        // SAFETY: `self.address` and `self.search` are valid child EDIT controls owned by `self.hwnd`.
        unsafe {
            if (self.address_font_scale - scaled_font).abs() > 0.001
                || self.address_font.is_invalid()
            {
                let font = CreateFontW(
                    -(scaled_font.round() as i32),
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    Default::default(),
                    Default::default(),
                    Default::default(),
                    Default::default(),
                    0,
                    w!("Segoe UI Variable Text"),
                );
                SendMessageW(
                    self.address,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
                SendMessageW(
                    self.search,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
                if !self.address_font.is_invalid() {
                    let _ = DeleteObject(self.address_font.into());
                }
                self.address_font = font;
                self.address_font_scale = scaled_font;
            }
            if let Some(field) = self.view.address_field {
                // The box is a window of its own and would show on top of the
                // title row. What reaches in there is cut off, and once all of
                // it does, the box goes outside the window, where it keeps the
                // keyboard and what was typed.
                let top = field.y + (field.height - FIELD_TEXT_HEIGHT) / 2.0;
                let hidden = (self.view.body.area.y - top).clamp(0.0, FIELD_TEXT_HEIGHT);
                let top = if hidden >= FIELD_TEXT_HEIGHT {
                    -OUT_OF_SIGHT
                } else {
                    top
                };
                let _ = SetWindowPos(
                    self.address,
                    None,
                    ((field.x + FIELD_INSET) * scale) as i32,
                    (top * scale) as i32,
                    ((field.width - FIELD_INSET * 2.0).max(40.0) * scale) as i32,
                    (FIELD_TEXT_HEIGHT * scale) as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let region = (hidden > 0.0).then(|| {
                    CreateRectRgn(
                        0,
                        (hidden * scale).ceil() as i32,
                        (field.width * scale) as i32,
                        (FIELD_TEXT_HEIGHT * scale) as i32,
                    )
                });
                // Windows owns the region from here on, unless it refuses it.
                if SetWindowRgn(self.address, region, true) == 0
                    && let Some(region) = region
                {
                    let _ = DeleteObject(region.into());
                }
            }
            if let Some(search) = self.view.search_field {
                let inset = 10.0;
                let _ = SetWindowPos(
                    self.search,
                    None,
                    ((search.x + inset) * scale) as i32,
                    ((search.y + (search.height - FIELD_TEXT_HEIGHT) / 2.0) * scale) as i32,
                    ((search.width - inset * 2.0).max(40.0) * scale) as i32,
                    (FIELD_TEXT_HEIGHT * scale) as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn repaint(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn paint(&mut self, painter: &Painter) {
        let prev_text_scale = painter.text_scale();
        painter.set_text_scale(
            self.text_scale
                .clamp(1.0, accessibility::SETTINGS_MAX_TEXT_SCALE),
        );
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: `self.hwnd` and `self.target` are valid UI-thread handles owned by `SettingsWindow`.
        unsafe {
            BeginPaint(self.hwnd, &mut paint);
            let [r, g, b, a] = self.palette.background;
            self.target.BeginDraw();
            self.target.Clear(Some(&D2D1_COLOR_F { r, g, b, a }));
            let area = self.view.body.area;
            let [fixed, body] = self.painting();
            let drawn = painter.draw_on(&self.context, &fixed).and_then(|()| {
                // What scrolls must not show on top of the title row.
                self.context.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: area.x * self.scale,
                        top: area.y * self.scale,
                        right: (area.x + area.width) * self.scale,
                        bottom: (area.y + area.height) * self.scale,
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                let drawn = painter.draw_on(&self.context, &body);
                self.context.PopAxisAlignedClip();
                drawn
            });
            if let Err(error) = drawn {
                eprintln!("settings paint failed: {error}");
            }
            let ended = self.target.EndDraw(None, None);
            let _ = EndPaint(self.hwnd, &paint);
            if ended.as_ref().err().map(Error::code) == Some(D2DERR_RECREATE_TARGET) {
                self.recreate_target();
            }
        }
        painter.set_text_scale(prev_text_scale);
    }

    fn recreate_target(&mut self) {
        let (width, height) = client_size(self.client_width, self.client_height, self.scale);
        let Ok(target) = create_target(self.hwnd, width, height) else {
            return;
        };
        let Ok(context) = target.cast() else { return };
        self.target = target;
        self.context = context;
        self.repaint();
    }

    fn canvas(&self) -> Canvas<'_> {
        Canvas {
            scale: self.scale,
            palette: &self.palette,
        }
    }

    /// What stays in place, and what scrolls.
    fn painting(&self) -> [Painting<'_>; 2] {
        let canvas = self.canvas();
        let progress = self.transition.as_ref().map(|(from, started)| {
            (
                from.as_slice(),
                ease(started.elapsed().as_secs_f32() / TRANSITION.as_secs_f32()),
            )
        });
        let scene = Scene {
            page: self.state.page,
            shapes: &self.shapes,
            progress,
        };
        let [mut fixed, mut body] =
            canvas.page(&self.view, self.client_height, &scene, self.hovered);
        let focused = match self.focus {
            Some(Focus::Control(action)) => self.view.bounds_of(action),
            Some(Focus::Address) => self.view.address_field,
            Some(Focus::Search) => self.view.search_field,
            None => None,
        };
        if let Some(rect) = focused.filter(|_| self.ring) {
            const GAP: f32 = 3.0;
            let around = Rect {
                x: rect.x - GAP,
                y: rect.y - GAP,
                width: rect.width + GAP * 2.0,
                height: rect.height + GAP * 2.0,
            };
            let scrolls = match self.focus {
                Some(Focus::Address) => true,
                Some(Focus::Control(action)) => self
                    .view
                    .controls
                    .iter()
                    .position(|control| control.action == action)
                    .is_some_and(|index| self.view.body.controls.contains(&index)),
                _ => false,
            };
            let painting = if scrolls { &mut body } else { &mut fixed };
            painting.shapes.push(ShapeRun {
                bounds: canvas.bounds(around),
                radius: 12.0 * self.scale,
                fill: [0.0; 4],
                border: Some((self.palette.focus_ring, 2.0 * self.scale)),
            });
        }
        [fixed, body]
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
            let _ = DeleteObject(self.address_font.into());
            let _ = DeleteObject(self.field_brush.into());
        }
    }
}

/// The keys that the address or search boxes would otherwise swallow or beep at.
pub fn is_dialog_key(message: &MSG) -> bool {
    let field = FIELD.load(Ordering::Relaxed);
    let search = SEARCH_FIELD.load(Ordering::Relaxed);
    let hwnd = message.hwnd.0 as isize;
    ((field != 0 && hwnd == field) || (search != 0 && hwnd == search))
        && message.message == WM_KEYDOWN
        // Home and End stay with the text, as in any other box.
        && [VK_TAB, VK_RETURN, VK_ESCAPE, VK_PRIOR, VK_NEXT]
            .iter()
            .any(|key| key.0 as usize == message.wParam.0)
}

/// Tells the app the window is gone. Called while it is being destroyed.
pub fn notify_closed() {
    FIELD.store(0, Ordering::Relaxed);
    SEARCH_FIELD.store(0, Ordering::Relaxed);
    let owner = HWND(OWNER.load(Ordering::Relaxed) as _);
    unsafe {
        let _ = PostMessageW(Some(owner), MSG_SETTINGS_CLOSED, WPARAM(0), LPARAM(0));
    }
}

fn client_size(width: f32, height: f32, scale: f32) -> (u32, u32) {
    (
        (width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    )
}

fn frame_size(client_width: u32, client_height: u32, dpi: u32) -> Result<(i32, i32)> {
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: client_width as i32,
        bottom: client_height as i32,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut frame, STYLE, false, WINDOW_EX_STYLE::default(), dpi)?;
    }
    Ok((frame.right - frame.left, frame.bottom - frame.top))
}

fn work_area_for(x: i32, y: i32) -> Result<WindowBounds> {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let nearest = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let handle = if nearest.is_invalid() {
            MonitorFromPoint(Default::default(), MONITOR_DEFAULTTOPRIMARY)
        } else {
            nearest
        };
        GetMonitorInfoW(handle, &mut monitor).ok()?;
    }
    let area = monitor.rcWork;
    Ok(WindowBounds {
        x: area.left,
        y: area.top,
        width: (area.right - area.left).max(1),
        height: (area.bottom - area.top).max(1),
    })
}

/// A window of this size in the middle of the work area, and no larger than it.
fn centered_in(work: WindowBounds, width: i32, height: i32) -> WindowBounds {
    let width = width.min(work.width);
    let height = height.min(work.height);
    WindowBounds {
        x: work.x + (work.width - width) / 2,
        y: work.y + (work.height - height) / 2,
        width,
        height,
    }
}

/// The scale to draw at: the monitor's own, or less where even the smallest
/// window would not fit the work area. The pages do not scroll, so drawing
/// smaller is what keeps all of them reachable.
fn fit_scale(monitor_scale: f32, room_width: i32, room_height: i32) -> f32 {
    let fit = (room_width as f32 / MIN_WINDOW_WIDTH).min(room_height as f32 / MIN_WINDOW_HEIGHT);
    monitor_scale.min(fit.max(0.5))
}

fn scale_for(dpi: u32, work: WindowBounds) -> Result<f32> {
    // An empty client area leaves just the title bar and borders.
    let (border_width, border_height) = frame_size(0, 0, dpi)?;
    Ok(fit_scale(
        dpi as f32 / 96.0,
        work.width - border_width,
        work.height - border_height,
    ))
}

fn create_target(hwnd: HWND, width: u32, height: u32) -> Result<ID2D1HwndRenderTarget> {
    let properties = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        // Everything is sized in real pixels already.
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd,
        pixelSize: D2D_SIZE_U { width, height },
        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
    };
    unsafe {
        let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        factory.CreateHwndRenderTarget(&properties, &window)
    }
}

fn address_field_name() -> &'static str {
    crate::i18n::t("Calendar address (ICS)", "Takvim adresi (ICS)")
}

fn search_field_name() -> &'static str {
    crate::i18n::t("Search settings", "Ayar ara")
}

/// Hidden `STATIC` sibling placed immediately before a Win32 `EDIT` in Z-order
/// so Windows UIA/MSAA derives the edit control's accessible name reliably.
fn create_edit_label(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    name: &str,
) -> HWND {
    // SAFETY: Standard child `STATIC` creation; failure is non-fatal.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            &HSTRING::from(name),
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
        .unwrap_or_default()
    }
}

/// The address is a secret, so the box shows dots, which also stops it being copied.
fn create_address_field(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    address: &str,
) -> Result<(HWND, HWND)> {
    let name = address_field_name();
    let label = create_edit_label(parent, instance, name);
    let style = WS_CHILD.0 | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32;
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            &HSTRING::from(address),
            WINDOW_STYLE(style),
            0,
            0,
            1,
            1,
            Some(parent),
            Some(HMENU(std::ptr::without_provenance_mut(ADDRESS_CONTROL_ID))),
            Some(instance),
            None,
        )?;
        uia::set_hwnd_accessible_name(hwnd, name);
        Ok((hwnd, label))
    }
}

fn create_search_field(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
) -> Result<(HWND, HWND)> {
    let name = search_field_name();
    let label = create_edit_label(parent, instance, name);
    let style = WS_CHILD.0 | ES_AUTOHSCROLL as u32;
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WINDOW_STYLE(style),
            0,
            0,
            1,
            1,
            Some(parent),
            Some(HMENU(std::ptr::without_provenance_mut(SEARCH_CONTROL_ID))),
            Some(instance),
            None,
        )?;
        // EM_SETCUEBANNER (0x1501): placeholder hint when empty.
        let hint = HSTRING::from(crate::i18n::t("Search settings...", "Ayar ara..."));
        SendMessageW(
            hwnd,
            0x1501,
            Some(WPARAM(1)),
            Some(LPARAM(hint.as_ptr() as isize)),
        );
        uia::set_hwnd_accessible_name(hwnd, name);
        Ok((hwnd, label))
    }
}

/// What the preview shows, and how far it has got on the way from `progress`.
struct Scene<'a> {
    page: Page,
    shapes: &'a [Shape],
    progress: Option<(&'a [Shape], f32)>,
}

/// Turns a view into a painting. It needs no window, so the pictures for the
/// documentation show exactly what the window does.
struct Canvas<'a> {
    scale: f32,
    palette: &'a ThemePalette,
}

impl Canvas<'_> {
    /// The whole page but the outline of what the keyboard is on: what stays in
    /// place, and what scrolls.
    fn page<'v>(
        &self,
        view: &'v View,
        height: f32,
        scene: &Scene<'_>,
        hovered: Option<Action>,
    ) -> [Painting<'v>; 2] {
        let mut fixed = Painting::default();
        let mut body = Painting::default();
        fixed.shapes.push(ShapeRun {
            bounds: self.bounds(Rect {
                x: 0.0,
                y: 0.0,
                width: view.sidebar_width,
                height,
            }),
            radius: 0.0,
            fill: self.palette.sidebar,
            border: None,
        });
        if let Some(area) = view.preview {
            self.preview(&mut body, area, scene);
        }
        if let Some(search_rect) = view.search_field {
            fixed.shapes.push(ShapeRun {
                bounds: self.bounds(search_rect),
                radius: 8.0 * self.scale,
                fill: self.palette.surface,
                border: Some((self.palette.hairline, self.scale)),
            });
        }
        for card in &view.cards {
            body.shapes.push(ShapeRun {
                bounds: self.bounds(*card),
                radius: 10.0 * self.scale,
                fill: self.palette.surface,
                border: None,
            });
        }
        if let Some(address_rect) = view.address_field {
            body.shapes.push(ShapeRun {
                bounds: self.bounds(address_rect),
                radius: 10.0 * self.scale,
                fill: self.palette.surface,
                border: Some((self.palette.hairline, self.scale)),
            });
        }
        for (index, control) in view.controls.iter().enumerate() {
            let painting = if view.body.controls.contains(&index) {
                &mut body
            } else {
                &mut fixed
            };
            self.control(painting, control, hovered == Some(control.action));
        }
        for line in &view.lines {
            body.shapes.push(ShapeRun {
                bounds: self.bounds(*line),
                radius: 0.0,
                fill: self.palette.hairline,
                border: None,
            });
        }
        for (index, label) in view.labels.iter().enumerate() {
            let painting = if view.body.labels.contains(&index) {
                &mut body
            } else {
                &mut fixed
            };
            painting.colored.push((
                TextRun {
                    text: &label.text,
                    bounds: self.bounds(label.bounds),
                    size: label.size * self.scale,
                    bold: label.bold,
                    opacity: label.opacity,
                    align: if label.centered {
                        Align::Center
                    } else {
                        Align::Leading
                    },
                    font: Font::Text,
                    even_digits: false,
                },
                self.palette.text_rgb,
            ));
        }
        if let Some(thumb) = view.body.thumb() {
            body.shapes.push(ShapeRun {
                bounds: self.bounds(thumb),
                radius: thumb.width / 2.0 * self.scale,
                fill: self.palette.wash(0.35),
                border: None,
            });
        }
        [fixed, body]
    }

    fn bounds(&self, rect: Rect) -> Bounds {
        let scale = self.scale;
        Bounds {
            x: rect.x * scale,
            y: rect.y * scale,
            width: rect.width * scale,
            height: rect.height * scale,
        }
    }

    fn control<'a>(&self, painting: &mut Painting<'a>, control: &'a Control, hovered: bool) {
        let bounds = self.bounds(control.bounds);
        // A setting without effect stays readable, but steps back.
        let strength = if control.enabled {
            1.0
        } else {
            DISABLED_OPACITY
        };
        let radius = 10.0 * self.scale;
        let text_rgb = self.palette.text_rgb;
        let text = |bounds, size, bold, opacity, align| {
            (
                TextRun {
                    text: &control.label,
                    bounds,
                    size: size * self.scale,
                    bold,
                    opacity,
                    align,
                    font: Font::Text,
                    even_digits: false,
                },
                text_rgb,
            )
        };
        match control.look {
            Look::Tab {
                selected,
                compact,
                icon,
            } => {
                let wash = if selected {
                    0.11
                } else if hovered {
                    0.05
                } else {
                    0.0
                };
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius,
                    fill: self.palette.wash(wash),
                    border: None,
                });
                let opacity = if selected { 1.0 } else { 0.75 };
                if compact {
                    painting.colored.push((
                        TextRun {
                            text: icon,
                            bounds,
                            size: 16.0 * self.scale,
                            bold: false,
                            opacity,
                            align: Align::Center,
                            font: Font::Icons,
                            even_digits: false,
                        },
                        text_rgb,
                    ));
                } else {
                    let icon_bounds = Bounds {
                        x: bounds.x + 10.0 * self.scale,
                        width: 22.0 * self.scale,
                        ..bounds
                    };
                    painting.colored.push((
                        TextRun {
                            text: icon,
                            bounds: icon_bounds,
                            size: 14.0 * self.scale,
                            bold: false,
                            opacity,
                            align: Align::Center,
                            font: Font::Icons,
                            even_digits: false,
                        },
                        text_rgb,
                    ));
                    let inset = Bounds {
                        x: bounds.x + 36.0 * self.scale,
                        width: (bounds.width - 42.0 * self.scale).max(1.0),
                        ..bounds
                    };
                    painting
                        .colored
                        .push(text(inset, 13.5, selected, opacity, Align::Leading));
                }
            }
            Look::Choice { selected } => {
                let border = if selected {
                    let [r, g, b, a] = self.palette.accent;
                    ([r, g, b, a * strength], 2.0 * self.scale)
                } else {
                    (self.palette.hairline, self.scale)
                };
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius,
                    fill: self.surface(hovered),
                    border: Some(border),
                });
                painting
                    .colored
                    .push(text(bounds, 13.5, true, strength, Align::Center));
            }
            Look::Switch { on } => {
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius,
                    fill: self.surface(hovered),
                    border: None,
                });
                let inset = 12.0 * self.scale;
                let label = Bounds {
                    x: bounds.x + inset,
                    width: (bounds.width - inset * 2.0 - 42.0 * self.scale).max(1.0),
                    ..bounds
                };
                let Some(detail) = &control.detail else {
                    painting
                        .colored
                        .push(text(label, 13.5, false, strength, Align::Leading));
                    self.switch(painting, bounds, on, strength);
                    return;
                };
                let line = |top: f32, height: f32| Bounds {
                    y: bounds.y + top * self.scale,
                    height: height * self.scale,
                    ..label
                };
                let (title, detail_bounds) = if matches!(control.action, Action::AgentSessions(_)) {
                    (line(2.0, 26.0), line(28.0, 23.0))
                } else {
                    (line(4.0, 20.0), line(22.0, 17.0))
                };
                painting
                    .colored
                    .push(text(title, 13.5, false, strength, Align::Leading));
                let (mut below, rgb) = text(detail_bounds, 12.0, false, 0.65, Align::Leading);
                below.text = detail;
                painting.colored.push((below, rgb));
                self.switch(painting, bounds, on, strength);
            }
            Look::Button => {
                let wash = if hovered { 0.17 } else { 0.11 };
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius,
                    fill: self.palette.wash(wash),
                    border: None,
                });
                painting
                    .colored
                    .push(text(bounds, 13.5, false, 1.0, Align::Center));
            }
            Look::Step => {
                let wash = if hovered { 0.17 } else { 0.11 };
                painting.shapes.push(ShapeRun {
                    bounds,
                    radius: 8.0 * self.scale,
                    fill: self.palette.wash(wash),
                    border: None,
                });
                painting
                    .colored
                    .push(text(bounds, 17.0, false, 1.0, Align::Center));
            }
        }
    }

    fn surface(&self, hovered: bool) -> [f32; 4] {
        if hovered {
            self.palette.surface_hover
        } else {
            self.palette.surface
        }
    }

    fn switch(&self, painting: &mut Painting<'_>, row: Bounds, on: bool, strength: f32) {
        let faded = |[r, g, b, a]: [f32; 4]| [r, g, b, a * strength];
        let scale = self.scale;
        let (width, height, knob) = (36.0 * scale, 20.0 * scale, 14.0 * scale);
        let track = Bounds {
            x: row.x + row.width - width - 12.0 * scale,
            y: row.y + (row.height - height) / 2.0,
            width,
            height,
        };
        painting.shapes.push(ShapeRun {
            bounds: track,
            radius: height / 2.0,
            fill: faded(if on {
                self.palette.accent
            } else {
                self.palette.switch_off
            }),
            border: None,
        });
        let gap = (height - knob) / 2.0;
        let x = if on {
            track.x + width - knob - gap
        } else {
            track.x + gap
        };
        painting.shapes.push(ShapeRun {
            bounds: Bounds {
                x,
                y: track.y + gap,
                width: knob,
                height: knob,
            },
            radius: knob / 2.0,
            fill: faded(self.palette.knob),
            border: None,
        });
    }

    /// The small scene with the island on it, in the look chosen on the page.
    /// After a change its shapes move from where they were for a moment, and
    /// what they hold fades across.
    fn preview(&self, painting: &mut Painting<'_>, scene: Rect, shown: &Scene<'_>) {
        let scale = self.scale;
        let place = |x: f32, y: f32, width: f32, height: f32| {
            self.bounds(Rect {
                x: scene.x + x,
                y: scene.y + y,
                width,
                height,
            })
        };
        let plain = |bounds: Bounds, radius: f32, fill: [f32; 4]| ShapeRun {
            bounds,
            radius: radius * scale,
            fill,
            border: None,
        };
        painting.shapes.push(plain(
            place(0.0, 0.0, scene.width, scene.height),
            12.0,
            [0.204, 0.314, 0.486, 1.0],
        ));
        // Something behind the island, which glass lets through.
        if shown.page == Page::Appearance {
            painting.shapes.push(plain(
                place(40.0, 26.0, 60.0, 60.0),
                30.0,
                [0.91, 0.725, 0.227, 1.0],
            ));
            painting.shapes.push(plain(
                place(scene.width - 120.0, 10.0, 76.0, 76.0),
                38.0,
                [0.184, 0.659, 0.604, 1.0],
            ));
        }
        for part in Part::ALL {
            let to = shown.shapes.iter().find(|shape| shape.part == part);
            match shown.progress {
                Some((from, t)) => {
                    let from = from.iter().find(|shape| shape.part == part);
                    match (from, to) {
                        (Some(a), Some(b)) => {
                            let outline = a.outline().blend(&b.outline(), t);
                            if a.marks == b.marks {
                                self.draw_part(painting, scene, &outline, &b.marks, 1.0, 1.0);
                            } else {
                                self.draw_part(
                                    painting,
                                    scene,
                                    &outline,
                                    &a.marks,
                                    1.0,
                                    (1.0 - t * 1.6).max(0.0),
                                );
                                self.draw_part(
                                    painting,
                                    scene,
                                    &outline,
                                    &b.marks,
                                    0.0,
                                    ((t - 0.3) / 0.7).clamp(0.0, 1.0),
                                );
                            }
                        }
                        (Some(a), None) => self.draw_part(
                            painting,
                            scene,
                            &a.outline().scaled(1.0 - 0.4 * t),
                            &a.marks,
                            1.0 - t,
                            1.0 - t,
                        ),
                        (None, Some(b)) => self.draw_part(
                            painting,
                            scene,
                            &b.outline().scaled(0.6 + 0.4 * t),
                            &b.marks,
                            t,
                            t,
                        ),
                        (None, None) => {}
                    }
                }
                None => {
                    if let Some(shape) = to {
                        self.draw_part(painting, scene, &shape.outline(), &shape.marks, 1.0, 1.0);
                    }
                }
            }
        }
        // A notch starts above the scene, which is then painted over, so that
        // its top corners stay square against the edge.
        painting.shapes.push(plain(
            place(0.0, -NOTCH_REACH - 2.0, scene.width, NOTCH_REACH + 2.0),
            0.0,
            self.palette.background,
        ));
    }

    /// One shape at `body` opacity, and what it holds at `marks` opacity. Only
    /// the first drawing of a shape paints its body.
    fn draw_part(
        &self,
        painting: &mut Painting<'_>,
        scene: Rect,
        outline: &Outline,
        marks: &[Mark],
        body: f32,
        opacity: f32,
    ) {
        let scale = self.scale;
        let at = outline.at;
        let place = |x: f32, y: f32, width: f32, height: f32| {
            self.bounds(Rect {
                x: scene.x + at.x + x,
                y: scene.y + at.y + y,
                width,
                height,
            })
        };
        let shape_bounds = place(0.0, -outline.above, at.width, at.height + outline.above);
        let radius = outline.radius * scale;
        if body > 0.0 {
            let fade = |color: [f32; 4]| [color[0], color[1], color[2], color[3] * body];
            let border = (outline.border[3] > 0.0).then(|| (fade(outline.border), scale));
            let [red, green, blue, cover] = outline.fill;
            painting.shapes.push(ShapeRun {
                bounds: shape_bounds,
                radius,
                fill: fade([red, green, blue, cover * (1.0 - outline.liquid)]),
                border: None,
            });
            if outline.liquid > 0.0 {
                liquid_rows(painting, shape_bounds, radius, outline.liquid * body);
            }
            if border.is_some() {
                painting.shapes.push(ShapeRun {
                    bounds: shape_bounds,
                    radius,
                    fill: [0.0; 4],
                    border,
                });
            }
        }
        if opacity <= 0.0 {
            return;
        }
        let green = |alpha: f32| [GREEN[0], GREEN[1], GREEN[2], alpha * opacity];
        for mark in marks {
            match mark {
                Mark::Text {
                    text,
                    at: spot,
                    size,
                    bold,
                    opacity: own,
                    centered,
                    icon,
                    tinted,
                } => {
                    let run = TextRun {
                        text,
                        bounds: place(spot.x, spot.y, spot.width, spot.height),
                        size: size * scale,
                        bold: *bold,
                        opacity: own * opacity,
                        align: if *centered {
                            Align::Center
                        } else {
                            Align::Leading
                        },
                        font: if *icon { Font::Icons } else { Font::Text },
                        even_digits: false,
                    };
                    if *tinted {
                        painting.colored.push((run, GREEN));
                    } else {
                        painting.texts.push(run);
                    }
                }
                Mark::Panel {
                    at: spot,
                    radius,
                    fill: [r, g, b, a],
                } => {
                    painting.shapes.push(ShapeRun {
                        bounds: place(spot.x, spot.y, spot.width, spot.height),
                        radius: radius * scale,
                        fill: [*r, *g, *b, a * opacity],
                        border: None,
                    });
                }
                Mark::Bar {
                    at: spot,
                    opacity: own,
                    rgb,
                } => {
                    painting.bars.push(BarRun {
                        bounds: place(spot.x, spot.y, spot.width, spot.height),
                        opacity: own * opacity,
                        rgb: *rgb,
                    });
                }
                Mark::Ring {
                    x,
                    y,
                    radius: ring,
                    width,
                    fraction,
                } => {
                    let point = place(*x, *y, 0.0, 0.0);
                    painting.rings.push(RingRun {
                        center_x: point.x,
                        center_y: point.y,
                        radius: ring * scale,
                        width: width * scale,
                        fraction: *fraction,
                        opacity,
                        track_color: None,
                    });
                }
                Mark::Edge { fraction } => {
                    let whole = place(0.0, 0.0, at.width, at.height);
                    let open_top = outline.above > 0.0;
                    painting.outlines.push(OutlineRun {
                        bounds: whole,
                        radius,
                        width: 5.0 * scale,
                        color: green(0.25),
                        fraction: *fraction,
                        dash: None,
                        open_top,
                    });
                    painting.outlines.push(OutlineRun {
                        bounds: whole,
                        radius,
                        width: 2.0 * scale,
                        color: green(1.0),
                        fraction: *fraction,
                        dash: None,
                        open_top,
                    });
                }
                Mark::Fill { fraction } => {
                    let reach = at.width * fraction;
                    let filled = ShapeRun {
                        bounds: place(0.0, 0.0, reach, at.height),
                        radius: 0.0,
                        fill: green(0.26),
                        border: None,
                    };
                    let front = ShapeRun {
                        bounds: place(reach - 2.0, 0.0, 2.0, at.height),
                        radius: 0.0,
                        fill: green(0.8),
                        border: None,
                    };
                    painting.clipped.push((filled, shape_bounds, radius));
                    painting.clipped.push((front, shape_bounds, radius));
                }
            }
        }
    }
}

/// How far the page moves for one of the lines Windows says a wheel turns.
const WHEEL_LINE: f32 = 18.0;

/// How long the preview takes to move to a new choice.
const TRANSITION: Duration = Duration::from_millis(260);
/// How often it repaints meanwhile, which is all the time it costs.
const TRANSITION_TICK_MS: u32 = 15;
const PREVIEW_TIMER: usize = 1;
/// How far a notch reaches up past the top of the scene.
const NOTCH_REACH: f32 = 16.0;
const GREEN: [f32; 3] = [0.25, 0.82, 0.48];
/// How far the send in the picture has got.
const SENT: f32 = 0.64;
fn sent_percent(state: &SettingsState) -> &'static str {
    crate::i18n::tf(state.language, "64%", "%64")
}

const PILL_WIDTH: f32 = 176.0;
const PILL_HEIGHT: f32 = 36.0;
/// The middle of the wave in the pill.
const WAVE_MIDDLE: f32 = 147.0;
const BUBBLE_SIZE: f32 = 36.0;
const BUBBLE_GAP: f32 = 8.0;
const CARD_WIDTH: f32 = 184.0;
const CARD_HEIGHT: f32 = 64.0;
const GROUP_GAP: f32 = 22.0;

/// Starts quickly and settles, as the island's own springs do.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_color(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
        lerp(a[3], b[3], t),
    ]
}

/// The shapes of the preview, which keep who they are across a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Pill,
    Bubble,
    Card,
}

impl Part {
    const ALL: [Part; 3] = [Part::Pill, Part::Bubble, Part::Card];
}

/// Something drawn inside a shape, placed from its top left, in DIPs.
#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Text {
        text: &'static str,
        at: Rect,
        size: f32,
        bold: bool,
        opacity: f32,
        centered: bool,
        icon: bool,
        tinted: bool,
    },
    Bar {
        at: Rect,
        opacity: f32,
        rgb: Option<[u8; 3]>,
    },
    Ring {
        x: f32,
        y: f32,
        radius: f32,
        width: f32,
        fraction: f32,
    },
    /// A part of the shape in a colour of its own.
    Panel {
        at: Rect,
        radius: f32,
        fill: [f32; 4],
    },
    /// Light along the edge of the shape, as far as the send got.
    Edge { fraction: f32 },
    /// The shape filled from the left, as far as the send got.
    Fill { fraction: f32 },
}

impl Mark {
    fn text(text: &'static str, at: Rect, size: f32, bold: bool) -> Mark {
        Mark::Text {
            text,
            at,
            size,
            bold,
            opacity: 1.0,
            centered: false,
            icon: false,
            tinted: false,
        }
    }

    fn icon(glyph: &'static str, at: Rect, size: f32) -> Mark {
        Mark::Text {
            text: glyph,
            at,
            size,
            bold: false,
            opacity: 1.0,
            centered: true,
            icon: true,
            tinted: false,
        }
    }
}

/// Where a shape is and how it looks, which a change blends.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Outline {
    /// Within the scene: the part on screen, without what a notch hides above.
    at: Rect,
    above: f32,
    radius: f32,
    fill: [f32; 4],
    border: [f32; 4],
    /// How much it is liquid glass: black at the top, clearing towards the bottom.
    liquid: f32,
}

impl Outline {
    fn blend(&self, other: &Outline, t: f32) -> Outline {
        Outline {
            at: Rect {
                x: lerp(self.at.x, other.at.x, t),
                y: lerp(self.at.y, other.at.y, t),
                width: lerp(self.at.width, other.at.width, t),
                height: lerp(self.at.height, other.at.height, t),
            },
            above: lerp(self.above, other.above, t),
            radius: lerp(self.radius, other.radius, t),
            fill: lerp_color(self.fill, other.fill, t),
            border: lerp_color(self.border, other.border, t),
            liquid: lerp(self.liquid, other.liquid, t),
        }
    }

    /// Grown or shrunk about its middle, for a shape that comes or goes.
    fn scaled(&self, factor: f32) -> Outline {
        let width = self.at.width * factor;
        let height = self.at.height * factor;
        Outline {
            at: Rect {
                x: self.at.x + (self.at.width - width) / 2.0,
                y: self.at.y + (self.at.height - height) / 2.0,
                width,
                height,
            },
            radius: self.radius * factor,
            ..*self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Shape {
    part: Part,
    outline: Outline,
    marks: Vec<Mark>,
}

impl Shape {
    fn outline(&self) -> Outline {
        self.outline
    }
}

/// Liquid glass as a picture of it: rows of ink that thin towards the bottom, where
/// light gathers.
fn liquid_rows(painting: &mut Painting<'_>, shape: Bounds, radius: f32, opacity: f32) {
    let radius = radius.min(shape.height / 2.0);
    let rows = shape.height.floor().max(1.0) as usize;
    for row in 0..rows {
        let y = row as f32 + 0.5;
        // How far the round corners reach in at this height.
        let up = (radius - y.min(shape.height - y)).max(0.0);
        let inset = radius - (radius * radius - up * up).max(0.0).sqrt();
        let deep = y / shape.height;
        let clear = ((deep - 0.1) / 0.8).clamp(0.0, 1.0);
        let ink = lerp(0.98, 0.12, clear * clear * (3.0 - 2.0 * clear));
        let light = ((deep - 0.8) / 0.2).clamp(0.0, 1.0).powi(2);
        for (tone, cover) in [(0.035, ink), (1.0, 0.3 * light)] {
            if cover > 0.0 {
                painting.shapes.push(ShapeRun {
                    bounds: Bounds {
                        x: shape.x + inset,
                        y: shape.y + row as f32,
                        width: shape.width - 2.0 * inset,
                        height: 1.0,
                    },
                    radius: 0.0,
                    fill: [tone, tone, tone, cover * opacity],
                    border: None,
                });
            }
        }
    }
}

/// What the chosen look makes of every shape.
struct Dress {
    top: f32,
    above: f32,
    notch: bool,
    fill: [f32; 4],
    border: [f32; 4],
    liquid: f32,
}

impl Dress {
    fn new(state: &SettingsState) -> Self {
        let notch = state.style == IslandStyle::Notch;
        let material = state.preview_material.unwrap_or(state.material);
        let glass = material != Material::Black;
        Self {
            top: if notch { 0.0 } else { 12.0 },
            above: if notch { NOTCH_REACH } else { 0.0 },
            notch,
            fill: if glass {
                [0.05, 0.05, 0.09, 0.62]
            } else {
                [0.0, 0.0, 0.0, 1.0]
            },
            border: match material {
                Material::Black => [1.0, 1.0, 1.0, 0.0],
                Material::Glass => [1.0, 1.0, 1.0, 0.3],
                // A sample colour stands in until a cover brings its own.
                Material::Liquid
                    if state.liquid_look == LiquidLook::Vivid && state.album_artwork_color =>
                {
                    let [red, green, blue] = state
                        .artwork_accent
                        .unwrap_or([255, 159, 10])
                        .map(|channel| f32::from(channel) / 255.0);
                    [red, green, blue, 0.9]
                }
                Material::Liquid => [1.0, 1.0, 1.0, 0.6],
            },
            liquid: if material == Material::Liquid {
                1.0
            } else {
                0.0
            },
        }
    }

    /// `round` is its corner as a floating island, then as a notch.
    fn shape(
        &self,
        part: Part,
        x: f32,
        (width, height): (f32, f32),
        round: (f32, f32),
        marks: Vec<Mark>,
    ) -> Shape {
        let (round, notch_round) = round;
        let radius = if self.notch { notch_round } else { round };
        let outline = Outline {
            at: Rect {
                x,
                y: self.top,
                width,
                height,
            },
            above: self.above,
            radius,
            fill: self.fill,
            border: self.border,
            liquid: self.liquid,
        };
        Shape {
            part,
            outline,
            marks,
        }
    }
}

/// What the music pill shows, with the task on its right when they share it.
fn music_marks(state: &SettingsState, task_beside: bool) -> Vec<Mark> {
    let middle = PILL_HEIGHT / 2.0;
    let artist = state.preferences.media_layout != MediaLayout::Compact;
    let mut marks = vec![
        Mark::icon(
            ICON_MUSIC,
            Rect {
                x: 16.0,
                y: middle - 12.0,
                width: 22.0,
                height: 24.0,
            },
            15.0,
        ),
        Mark::text(
            crate::i18n::tf(state.language, "Short Track", "Kısa Şarkı"),
            Rect {
                x: 46.0,
                y: if artist { middle - 16.0 } else { middle - 12.0 },
                width: 84.0,
                height: if artist { 18.0 } else { 24.0 },
            },
            if artist { 12.5 } else { 13.0 },
            true,
        ),
    ];
    if artist {
        let mut line = Mark::text(
            crate::i18n::tf(state.language, "Artist", "Sanatçı"),
            Rect {
                x: 46.0,
                y: middle + 1.0,
                width: 84.0,
                height: 14.0,
            },
            10.0,
            false,
        );
        if let Mark::Text { opacity, .. } = &mut line {
            *opacity = 0.65;
        }
        marks.push(line);
    }
    if task_beside {
        marks.push(Mark::Ring {
            x: PILL_WIDTH - 24.0,
            y: middle,
            radius: 8.0,
            width: 2.2,
            fraction: SENT,
        });
        return marks;
    }
    if !state.sound_wave || state.battery_saver {
        return marks;
    }
    let shape = state.wave_shape.geometry();
    let left = WAVE_MIDDLE - shape.total_width() / 2.0;
    let reach = state.wave_style.high();
    for index in 0..shape.count {
        let part = state.wave_shape.rest_scale(index) * reach;
        let width = shape.element_width * if shape.uniform_scale { part } else { 1.0 };
        let height = shape.height * part;
        let at = Rect {
            x: left
                + index as f32 * (shape.element_width + shape.gap)
                + (shape.element_width - width) / 2.0,
            y: middle - height / 2.0,
            width,
            height,
        };
        marks.push(Mark::Bar {
            at,
            opacity: 1.0,
            rgb: state.artwork_accent,
        });
    }
    marks
}

/// The send itself in the pill, as when it comes to the front.
fn send_marks(state: &SettingsState) -> Vec<Mark> {
    let middle = PILL_HEIGHT / 2.0;
    vec![
        Mark::Ring {
            x: 24.0,
            y: middle,
            radius: 7.0,
            width: 2.2,
            fraction: SENT,
        },
        Mark::text(
            "Kapadokya.jpg",
            Rect {
                x: 42.0,
                y: middle - 12.0,
                width: 88.0,
                height: 24.0,
            },
            12.0,
            true,
        ),
        Mark::Text {
            text: sent_percent(state),
            at: Rect {
                x: PILL_WIDTH - 44.0,
                y: middle - 12.0,
                width: 32.0,
                height: 24.0,
            },
            size: 12.0,
            bold: false,
            opacity: 0.75,
            centered: false,
            icon: false,
            tinted: false,
        },
    ]
}

/// The open view of a send, as the chosen style shows it.
fn card_marks(state: &SettingsState) -> Vec<Mark> {
    let center = CARD_HEIGHT / 2.0;
    let percent = |large: bool| Mark::Text {
        text: sent_percent(state),
        at: if large {
            Rect {
                x: 4.0,
                y: center - 13.0,
                width: 60.0,
                height: 26.0,
            }
        } else {
            Rect {
                x: 10.0,
                y: center - 10.0,
                width: 48.0,
                height: 20.0,
            }
        },
        size: if large { 15.0 } else { 10.5 },
        bold: true,
        opacity: 1.0,
        centered: true,
        icon: false,
        tinted: false,
    };
    let mut marks = match state.progress {
        ProgressStyle::Ring => vec![
            Mark::Ring {
                x: 34.0,
                y: center,
                radius: 19.0,
                width: 3.5,
                fraction: SENT,
            },
            percent(false),
        ],
        ProgressStyle::Edge => vec![Mark::Edge { fraction: SENT }, percent(true)],
        ProgressStyle::Fill => vec![Mark::Fill { fraction: SENT }, percent(true)],
    };
    let words = CARD_WIDTH - 76.0;
    marks.push(Mark::text(
        crate::i18n::tf(state.language, "Sending", "G\u{f6}nderiliyor"),
        Rect {
            x: 66.0,
            y: center - 17.0,
            width: words,
            height: 17.0,
        },
        11.5,
        true,
    ));
    marks.push(Mark::Text {
        text: "Kapadokya.jpg",
        at: Rect {
            x: 66.0,
            y: center + 1.0,
            width: words,
            height: 16.0,
        },
        size: 10.5,
        bold: false,
        opacity: 0.6,
        centered: false,
        icon: false,
        tinted: false,
    });
    marks
}

/// How far the volume of the sample indicator is up.
const SAMPLE_LEVEL: f32 = 0.64;

/// A volume indicator in the chosen style, laid out as on the island.
fn indicator_marks(state: &SettingsState) -> Vec<Mark> {
    use crate::render::tokens::{INDICATOR_TRACK, PRIMARY, SURFACE};
    let style = state.preferences.indicator_style;
    let layout = style.level_layout();
    let panel = |at: Rect, radius: f32, [r, g, b]: [f32; 3]| Mark::Panel {
        at,
        radius,
        fill: [r, g, b, 1.0],
    };
    let mut value = Mark::text(sent_percent(state), layout.value, 15.0, true);
    if let Mark::Text { centered, .. } = &mut value {
        *centered = true;
    }
    let bar = layout.progress;
    let mut marks = Vec::new();
    if style == island_core::presentation::IndicatorStyle::Ring {
        marks.push(Mark::Ring {
            x: bar.x + bar.width / 2.0,
            y: bar.y + bar.height / 2.0,
            radius: 9.0,
            width: 3.0,
            fraction: SAMPLE_LEVEL,
        });
    } else {
        marks.push(panel(layout.icon, 11.0, SURFACE));
        marks.push(panel(bar, bar.height / 2.0, INDICATOR_TRACK));
        let filled = Rect {
            width: bar.width * SAMPLE_LEVEL,
            ..bar
        };
        marks.push(panel(filled, bar.height / 2.0, PRIMARY));
        let lang = state.language;
        marks.push(Mark::text(
            crate::i18n::tf(lang, "Volume", "Ses"),
            layout.title,
            14.0,
            true,
        ));
        let mut detail = Mark::text(
            crate::i18n::tf(lang, "Speakers", "Hoparlör"),
            layout.detail,
            11.0,
            false,
        );
        if let Mark::Text { opacity, .. } = &mut detail {
            *opacity = 0.65;
        }
        marks.push(detail);
    }
    marks.push(Mark::icon(ICON_VOLUME, layout.icon, 18.0));
    marks.push(value);
    marks
}

/// The shapes of the preview on a page, for the choices in `state`.
fn preview_shapes(state: &SettingsState, scene_width: f32) -> Vec<Shape> {
    if scene_width <= 0.0 {
        return Vec::new();
    }
    let dress = Dress::new(state);
    let pill = |x: f32, marks| {
        dress.shape(
            Part::Pill,
            x,
            (PILL_WIDTH, PILL_HEIGHT),
            (PILL_HEIGHT / 2.0, 14.0),
            marks,
        )
    };
    match state.page {
        // The look on its own: music playing in the pill.
        Page::SystemIndicators => {
            let pill = state.preferences.indicator_style.level_layout().pill;
            vec![dress.shape(
                Part::Pill,
                (scene_width - pill.width) / 2.0,
                (pill.width, pill.height),
                (pill.radius, 16.0),
                indicator_marks(state),
            )]
        }
        Page::Appearance | Page::MusicPlayer => vec![pill(
            (scene_width - PILL_WIDTH) / 2.0,
            music_marks(state, false),
        )],
        // Music and a send: the closed island in the chosen layout, and beside it
        // the open view in the chosen progress style.
        Page::Activities => {
            let group = PILL_WIDTH + BUBBLE_GAP + BUBBLE_SIZE;
            let left = ((scene_width - group - GROUP_GAP - CARD_WIDTH) / 2.0).max(8.0);
            let bubble = |marks| {
                dress.shape(
                    Part::Bubble,
                    left + PILL_WIDTH + BUBBLE_GAP,
                    (BUBBLE_SIZE, BUBBLE_SIZE),
                    (BUBBLE_SIZE / 2.0, 12.0),
                    marks,
                )
            };
            let ring = vec![
                Mark::Ring {
                    x: BUBBLE_SIZE / 2.0,
                    y: BUBBLE_SIZE / 2.0,
                    radius: 15.0,
                    width: 2.0,
                    fraction: SENT,
                },
                Mark::Text {
                    text: "64",
                    at: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: BUBBLE_SIZE,
                        height: BUBBLE_SIZE,
                    },
                    size: 11.0,
                    bold: true,
                    opacity: 1.0,
                    centered: true,
                    icon: false,
                    tinted: false,
                },
            ];
            let note = vec![Mark::icon(
                ICON_MUSIC,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: BUBBLE_SIZE,
                    height: BUBBLE_SIZE,
                },
                14.0,
            )];
            let card = dress.shape(
                Part::Card,
                left + group + GROUP_GAP,
                (CARD_WIDTH, CARD_HEIGHT),
                (22.0, 16.0),
                card_marks(state),
            );
            match state.layout {
                TaskLayout::Bubble => {
                    vec![pill(left, music_marks(state, false)), bubble(ring), card]
                }
                // Without a bubble the pill sits in the middle of where the two were.
                TaskLayout::Shared => vec![
                    pill(left + (group - PILL_WIDTH) / 2.0, music_marks(state, true)),
                    card,
                ],
                TaskLayout::Front => vec![pill(left, send_marks(state)), bubble(note), card],
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod screenshot_tests {
    use super::*;
    use crate::settings_view::{OverrideBadges, SettingsState};
    use island_core::layout::{StartMode, WavePattern, WaveShape, WaveStyle};
    use island_core::presentation::PresentationPreferences;

    /// The search box's hint (`EM_SETCUEBANNER`) needs common controls 6, which
    /// only the exe's manifest can ask for. DPI awareness stays with the code.
    #[test]
    fn manifest_asks_for_common_controls_6_and_leaves_dpi_to_the_code() {
        let manifest = include_str!("../../islora.manifest");
        assert!(manifest.contains(r#"name="Microsoft.Windows.Common-Controls""#));
        assert!(manifest.contains(r#"version="6.0.0.0""#));
        assert!(!manifest.contains("dpiAware"));
        let rc = include_str!("../../app.rc");
        assert!(rc.contains(r#"1 24 "islora.manifest""#));
    }
    use island_core::settings::HealthState;

    #[test]
    fn scale_shrinks_only_when_the_smallest_window_would_not_fit() {
        // 1920 x 1080 at 150%: there is room, so the monitor's scale stays.
        assert_eq!(fit_scale(1.5, 1904, 949), 1.5);
        // The same screen at 200% has room for less than 540 units of height.
        let scale = fit_scale(2.0, 1888, 906);
        assert!(scale < 2.0);
        assert!(MIN_WINDOW_HEIGHT * scale <= 906.5);
        // A narrow work area limits the width the same way.
        assert!(MIN_WINDOW_WIDTH * fit_scale(2.0, 700, 2000) <= 700.5);
        // A nonsense work area never gives a zero or negative scale.
        assert_eq!(fit_scale(1.0, -10, -10), 0.5);
    }

    #[test]
    fn centered_window_stays_inside_the_work_area() {
        let work = WindowBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 984,
        };
        let placed = centered_in(work, 1696, 1278);
        assert_eq!((placed.x, placed.y), (112, 0));
        assert_eq!((placed.width, placed.height), (1696, 984));
    }

    /// Run it alone, as it changes the language of the whole process.
    #[test]
    #[ignore = "writes pictures"]
    fn render_readme_settings_screenshot() {
        use island_core::settings::Language;
        for (language, folder) in [(Language::English, ""), (Language::Turkish, "tr/")] {
            crate::i18n::set(language);
            render_page_png(Page::Appearance, language, &format!("{folder}settings.png"));
        }
        crate::i18n::set(Language::English);
        render_page_png(Page::MusicPlayer, Language::English, "settings_music.png");
    }

    fn render_page_png(page: Page, language: island_core::settings::Language, filename: &str) {
        let state = SettingsState {
            page,
            settings_theme: SettingsTheme::Dark,
            material: Material::Liquid,
            preview_material: None,
            liquid_look: LiquidLook::Clear,
            preferences: PresentationPreferences::default(),
            style: IslandStyle::Island,
            layout: TaskLayout::Bubble,
            progress: ProgressStyle::Edge,
            presets: [5, 10, 15, 25],
            mode: StartMode::Focus,
            notices_off: Vec::new(),
            windows_notifications: true,
            suppress_native_toast: false,
            notification_note: None,
            focus_hides_notifications: true,
            muted_app_count: 0,
            sound_wave: true,
            album_artwork_color: false,
            artwork_accent: None,
            wave_style: WaveStyle::Normal,
            wave_shape: WaveShape::FluidWave,
            wave_pattern: WavePattern::Drift,
            airpods_ear_pause: true,
            agent_sessions: (false, false),
            agent_health: (
                crate::sources::agents::SourceHealth::Off,
                crate::sources::agents::SourceHealth::Off,
            ),
            reduced_motion: false,
            visible_idle: false,
            quick_timeout: 8,
            autostart: true,
            language,
            battery_saver: false,
            monitor_label: crate::i18n::tf(language, "Primary Display", "Ana ekran").into(),
            suppress_native_osd: false,
            native_osd_status: None,
            fullscreen_levels: true,
            demo_running: false,
            calendar_note: None,
            config_status: None,
            update_check: true,
            update: island_core::update::UpdateStatus::Idle,
            search_query: String::new(),
            overrides: OverrideBadges::default(),
            confirm_action: None,
            health: HealthState::Healthy,
            backup_note: None,
            import_preview: None,
        };
        let scale = 1.25_f32;
        let (client_width, client_height) = (WINDOW_WIDTH, WINDOW_HEIGHT);
        let view = view_scrolled(&state, client_width, client_height, 0.0);
        let shapes = preview_shapes(&state, view.preview.map_or(0.0, |r| r.width));
        let palette = ThemePalette::dark();

        let canvas = Canvas {
            scale,
            palette: &palette,
        };
        let scene = Scene {
            page,
            shapes: &shapes,
            progress: None,
        };
        let [mut painting, body] = canvas.page(&view, client_height, &scene, None);
        // The search box is a control of Windows, so its hint is added here.
        if let Some(search) = view.search_field {
            painting.colored.push((
                TextRun {
                    text: crate::i18n::tf(state.language, "Search settings...", "Ayar ara..."),
                    bounds: canvas.bounds(Rect {
                        x: search.x + 12.0,
                        width: search.width - 24.0,
                        ..search
                    }),
                    size: 13.0 * scale,
                    bold: false,
                    opacity: 0.45,
                    align: Align::Leading,
                    font: Font::Text,
                    even_digits: false,
                },
                palette.text_rgb,
            ));
        }

        let out = format!(
            "{}/../../assets/screenshots/{filename}",
            env!("CARGO_MANIFEST_DIR")
        );
        Painter::render_layers_to_png(
            (client_width * scale).round() as u32,
            (client_height * scale).round() as u32,
            palette.background,
            // Nothing clips here, so the title goes on top of the page.
            &[(&body, 0.0, 0.0), (&painting, 0.0, 0.0)],
            &out,
        )
        .expect("render settings screenshot");
    }

    fn music_state() -> SettingsState {
        SettingsState {
            page: Page::MusicPlayer,
            settings_theme: SettingsTheme::Dark,
            material: Material::Black,
            preview_material: None,
            liquid_look: LiquidLook::Clear,
            preferences: PresentationPreferences::default(),
            style: IslandStyle::Island,
            layout: TaskLayout::Bubble,
            progress: ProgressStyle::Ring,
            monitor_label: "Ana ekran".into(),
            sound_wave: true,
            album_artwork_color: false,
            artwork_accent: None,
            wave_style: WaveStyle::Normal,
            wave_shape: WaveShape::FluidWave,
            wave_pattern: WavePattern::Drift,
            airpods_ear_pause: true,
            agent_sessions: (false, false),
            agent_health: (
                crate::sources::agents::SourceHealth::Off,
                crate::sources::agents::SourceHealth::Off,
            ),
            reduced_motion: false,
            visible_idle: false,
            suppress_native_osd: false,
            native_osd_status: None,
            fullscreen_levels: true,
            quick_timeout: 5,
            battery_saver: false,
            notices_off: Vec::new(),
            windows_notifications: false,
            suppress_native_toast: false,
            focus_hides_notifications: false,
            muted_app_count: 0,
            presets: [5, 10, 15, 25],
            mode: StartMode::Focus,
            autostart: false,
            language: island_core::settings::Language::Turkish,
            demo_running: false,
            calendar_note: None,
            notification_note: None,
            confirm_action: None,
            overrides: OverrideBadges::default(),
            search_query: String::new(),
            health: HealthState::Healthy,
            backup_note: None,
            import_preview: None,
            config_status: None,
            update_check: true,
            update: island_core::update::UpdateStatus::Idle,
        }
    }

    #[test]
    fn agent_rows_fit_the_largest_settings_text_when_scrolled() {
        use crate::sources::agents::SourceHealth;
        use island_core::settings::Language;

        let mut state = music_state();
        state.page = Page::Activities;
        state.agent_sessions = (true, true);
        state.agent_health = (SourceHealth::Unreadable, SourceHealth::Unreadable);
        let palette = ThemePalette::dark();
        let canvas = Canvas {
            scale: 1.0,
            palette: &palette,
        };
        let max_scale = accessibility::SETTINGS_MAX_TEXT_SCALE;
        for language in [Language::English, Language::Turkish] {
            state.language = language;
            let view = view_scrolled(&state, MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, f32::MAX);
            let mut switches = 0;
            for row in view
                .controls
                .iter()
                .filter(|row| matches!(row.action, Action::AgentSessions(_)))
            {
                switches += 1;
                assert!(row.bounds.y >= view.body.area.y);
                assert!(
                    row.bounds.y + row.bounds.height <= view.body.area.y + view.body.area.height
                );
                let mut body = Painting::default();
                canvas.control(&mut body, row, false);
                let [(title, _), (detail, _)] = body.colored.as_slice() else {
                    panic!("expected a title and a state line");
                };
                assert!(title.size * max_scale <= title.bounds.height);
                assert!(detail.size * max_scale <= detail.bounds.height);
                assert!(title.bounds.y + title.bounds.height <= detail.bounds.y);
                assert!(detail.bounds.y + detail.bounds.height <= row.bounds.y + row.bounds.height);
            }
            assert_eq!(switches, 2);
            let hint = view
                .labels
                .iter()
                .find(|label| label.text.contains('\n'))
                .unwrap();
            assert!(hint.text.lines().count() as f32 * hint.size * max_scale <= hint.bounds.height);
            assert!(hint.bounds.y + hint.bounds.height <= view.body.area.y + view.body.area.height);
        }
    }

    #[test]
    fn music_preview_uses_effective_accent_or_white() {
        let mut state = music_state();

        let white_bars: Vec<_> = music_marks(&state, false)
            .into_iter()
            .filter_map(|mark| match mark {
                Mark::Bar { rgb, .. } => Some(rgb),
                _ => None,
            })
            .collect();
        assert_eq!(
            white_bars,
            vec![None; WaveShape::FluidWave.geometry().count]
        );

        state.album_artwork_color = true;
        state.artwork_accent = Some([220, 60, 40]);
        let accented_bars: Vec<_> = music_marks(&state, false)
            .into_iter()
            .filter_map(|mark| match mark {
                Mark::Bar { rgb, .. } => Some(rgb),
                _ => None,
            })
            .collect();
        assert_eq!(
            accented_bars,
            vec![Some([220, 60, 40]); WaveShape::FluidWave.geometry().count]
        );
    }

    #[test]
    fn the_preview_shows_the_vivid_rim_only_where_the_island_has_one() {
        let mut state = music_state();
        let white = [1.0, 1.0, 1.0, 0.6];
        state.material = Material::Liquid;
        state.album_artwork_color = true;
        assert_eq!(Dress::new(&state).border, white);
        state.liquid_look = LiquidLook::Vivid;
        assert_ne!(Dress::new(&state).border, white);
        state.artwork_accent = Some([255, 0, 51]);
        assert_eq!(Dress::new(&state).border, [1.0, 0.0, 0.2, 0.9]);
        state.album_artwork_color = false;
        assert_eq!(Dress::new(&state).border, white);
        state.album_artwork_color = true;
        for material in [Material::Black, Material::Glass] {
            state.material = material;
            let vivid = Dress::new(&state).border;
            state.liquid_look = LiquidLook::Clear;
            assert_eq!(Dress::new(&state).border, vivid);
            state.liquid_look = LiquidLook::Vivid;
        }
    }
}
