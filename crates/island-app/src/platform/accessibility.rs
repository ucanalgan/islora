//! Windows accessibility integration: High Contrast detection and system palette,
//! Windows Text Scale Factor (`TextScaleFactor`), and live settings-change helpers.

use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SPI_SETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::{PCWSTR, w};

/// Maximum Windows text scale factor (`225%`).
pub const MAX_SYSTEM_TEXT_SCALE: f32 = 2.25;
/// Layout-safe text scale ceiling for the Settings window.
pub const SETTINGS_MAX_TEXT_SCALE: f32 = 1.5;
/// Layout-safe text scale ceiling for the compact Island pills.
pub const ISLAND_MAX_TEXT_SCALE: f32 = 1.35;

/// Resolved system colors when Windows High Contrast mode is active.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighContrastColors {
    pub dark: bool,
    pub background: [f32; 4],
    pub surface: [f32; 4],
    pub text_rgb: [f32; 3],
    pub highlight: [f32; 4],
    pub highlight_text: [f32; 4],
    pub border: [f32; 4],
    pub disabled_rgb: [f32; 3],
    pub field_bg: COLORREF,
    pub field_text: COLORREF,
}

/// Returns `true` when Windows High Contrast mode is currently enabled.
pub fn is_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: `hc.cbSize` is set to `size_of::<HIGHCONTRASTW>()` and `hc` is a valid out-pointer.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&raw mut hc).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && (hc.dwFlags & HCF_HIGHCONTRASTON) != Default::default()
}

/// Returns the active Windows High Contrast system colors, or `None` when High Contrast is off.
pub fn high_contrast_colors() -> Option<HighContrastColors> {
    if !is_high_contrast() {
        return None;
    }
    // SAFETY: `GetSysColor` is a pure read-only Win32 query with valid `SYS_COLOR_INDEX` constants.
    let (window_bg, window_text, btn_face, btn_text, highlight, highlight_text, gray_text) = unsafe {
        (
            COLORREF(GetSysColor(COLOR_WINDOW)),
            COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
            COLORREF(GetSysColor(COLOR_BTNFACE)),
            COLORREF(GetSysColor(COLOR_BTNTEXT)),
            COLORREF(GetSysColor(COLOR_HIGHLIGHT)),
            COLORREF(GetSysColor(COLOR_HIGHLIGHTTEXT)),
            COLORREF(GetSysColor(COLOR_GRAYTEXT)),
        )
    };
    let background = colorref_to_rgba(window_bg);
    let surface = colorref_to_rgba(btn_face);
    let text = colorref_to_rgba(window_text);
    let border = colorref_to_rgba(btn_text);
    let disabled = colorref_to_rgba(gray_text);
    Some(HighContrastColors {
        dark: is_dark_rgb([background[0], background[1], background[2]]),
        background,
        surface,
        text_rgb: [text[0], text[1], text[2]],
        highlight: colorref_to_rgba(highlight),
        highlight_text: colorref_to_rgba(highlight_text),
        border,
        disabled_rgb: [disabled[0], disabled[1], disabled[2]],
        field_bg: window_bg,
        field_text: window_text,
    })
}

/// Reads Windows' Ease of Access `TextScaleFactor` (`100`..=`225` -> `1.0`..=`2.25`).
pub fn text_scale_factor() -> f32 {
    let mut percent: u32 = 100;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: Reading a DWORD registry value into a stack `u32` with exact byte size.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Accessibility"),
            w!("TextScaleFactor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut percent).cast()),
            Some(&raw mut size),
        )
    };
    if status.is_ok() {
        clamp_text_scale(percent)
    } else {
        1.0
    }
}

/// Clamps a raw Windows `TextScaleFactor` percentage (`100` = 100%) to `[1.0, 2.25]`.
pub fn clamp_text_scale(percent: u32) -> f32 {
    if percent < 100 {
        return 1.0;
    }
    ((percent as f32) / 100.0).clamp(1.0, MAX_SYSTEM_TEXT_SCALE)
}

/// Applies the system text scale to a DIP font size, bounded by `max_scale`.
pub fn scale_font_size(base_dip: f32, text_scale: f32, max_scale: f32) -> f32 {
    let factor = text_scale.clamp(1.0, max_scale.max(1.0));
    base_dip * factor
}

/// Converts a Win32 `COLORREF` (`0x00BBGGRR`) to normalized linear-sRGB `[r, g, b, 1.0]`.
pub fn colorref_to_rgba(color: COLORREF) -> [f32; 4] {
    let r = (color.0 & 0xFF) as f32 / 255.0;
    let g = ((color.0 >> 8) & 0xFF) as f32 / 255.0;
    let b = ((color.0 >> 16) & 0xFF) as f32 / 255.0;
    [r, g, b, 1.0]
}

/// Returns `true` when an sRGB color has dark relative luminance (< 0.5).
pub fn is_dark_rgb(rgb: [f32; 3]) -> bool {
    let luminance = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    luminance < 0.5
}

/// Returns `true` when a `WM_SETTINGCHANGE` message indicates High Contrast,
/// system theme, or Windows text-scaling changes.
pub fn is_accessibility_change(wparam: WPARAM, lparam: LPARAM) -> bool {
    if wparam.0 == SPI_SETHIGHCONTRAST.0 as usize {
        return true;
    }
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: For `WM_SETTINGCHANGE`, a non-null `lparam` points to a NUL-terminated UTF-16 string.
    let section = unsafe { PCWSTR(lparam.0 as *const u16).to_string() }.unwrap_or_default();
    section.eq_ignore_ascii_case("ImmersiveColorSet")
        || section.eq_ignore_ascii_case("Accessibility")
        || section.eq_ignore_ascii_case("TextScaleFactor")
        || section.eq_ignore_ascii_case("WindowsThemeElement")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_scale_clamps_to_windows_range() {
        assert_eq!(clamp_text_scale(0), 1.0);
        assert_eq!(clamp_text_scale(75), 1.0);
        assert_eq!(clamp_text_scale(100), 1.0);
        assert!((clamp_text_scale(150) - 1.5).abs() < 0.001);
        assert!((clamp_text_scale(225) - 2.25).abs() < 0.001);
        assert!((clamp_text_scale(500) - 2.25).abs() < 0.001);
    }

    #[test]
    fn scale_font_size_respects_surface_ceiling() {
        assert!((scale_font_size(14.0, 1.0, SETTINGS_MAX_TEXT_SCALE) - 14.0).abs() < 0.001);
        assert!((scale_font_size(14.0, 1.25, SETTINGS_MAX_TEXT_SCALE) - 17.5).abs() < 0.001);
        assert!((scale_font_size(14.0, 2.25, SETTINGS_MAX_TEXT_SCALE) - 21.0).abs() < 0.001);
        assert!((scale_font_size(12.0, 2.0, ISLAND_MAX_TEXT_SCALE) - 16.2).abs() < 0.001);
    }

    #[test]
    fn colorref_decodes_bgr_and_luminance() {
        // Pure red in COLORREF is 0x0000_00FF; pure blue is 0x00FF_0000.
        let red = colorref_to_rgba(COLORREF(0x0000_00FF));
        assert!((red[0] - 1.0).abs() < 0.001 && red[1] == 0.0 && red[2] == 0.0);
        let blue = colorref_to_rgba(COLORREF(0x00FF_0000));
        assert!(blue[0] == 0.0 && blue[1] == 0.0 && (blue[2] - 1.0).abs() < 0.001);
        assert!(is_dark_rgb([0.0, 0.0, 0.0]));
        assert!(!is_dark_rgb([1.0, 1.0, 1.0]));
    }

    #[test]
    fn accessibility_change_detects_high_contrast_wparam() {
        assert!(is_accessibility_change(
            WPARAM(SPI_SETHIGHCONTRAST.0 as usize),
            LPARAM(0)
        ));
        assert!(!is_accessibility_change(WPARAM(0), LPARAM(0)));
    }
}
