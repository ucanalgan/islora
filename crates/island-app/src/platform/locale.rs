use island_core::settings::{Language, language_for_locale};
use windows::Win32::Globalization::{
    GetUserDefaultLocaleName, GetUserDefaultUILanguage, GetUserPreferredUILanguages,
    LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MUI_LANGUAGE_NAME,
};
use windows::Win32::System::SystemServices::LOCALE_NAME_MAX_LENGTH;
use windows::core::PWSTR;

pub(crate) fn system_language() -> Language {
    preferred_ui_language()
        .or_else(default_ui_language)
        .or_else(|| {
            let mut name = [0; LOCALE_NAME_MAX_LENGTH as usize];
            let written = unsafe { GetUserDefaultLocaleName(&mut name) };
            (written > 0).then(|| language_from_name(&name)).flatten()
        })
        .unwrap_or_default()
}

fn preferred_ui_language() -> Option<Language> {
    let mut count = 0;
    let mut length = 0;
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length) }
        .ok()?;
    if length == 0 {
        return None;
    }

    let mut names = vec![0; length as usize];
    unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(names.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()?;
    // Windows returns a list of NUL-terminated names in preference order.
    language_from_name(&names)
}

fn default_ui_language() -> Option<Language> {
    let mut name = [0; LOCALE_NAME_MAX_LENGTH as usize];
    let id = unsafe { GetUserDefaultUILanguage() };
    let written =
        unsafe { LCIDToLocaleName(u32::from(id), Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES) };
    (written > 0).then(|| language_from_name(&name)).flatten()
}

fn language_from_name(name: &[u16]) -> Option<Language> {
    let end = name.iter().position(|&unit| unit == 0)?;
    let name = String::from_utf16(&name[..end]).ok()?;
    (!name.is_empty()).then(|| language_for_locale(&name))
}
