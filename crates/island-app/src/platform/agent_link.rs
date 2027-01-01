//! Open the desktop app that owns an agent session.

use island_core::agents::{AgentApp, AgentLink};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, SW_SHOWNORMAL,
};
use windows::core::{HSTRING, w};

use super::browser;

const CLAUDE_PACKAGE: &str = "Claude_pzs8sxrjxfjjc";
const CODEX_PACKAGE: &str = "OpenAI.Codex_2p2nqsd0c76g0";

pub fn address(link: &AgentLink) -> Option<String> {
    let (prefix, id) = match link {
        AgentLink::CodexThread(id) => ("codex://threads/", id),
        AgentLink::ClaudeSession(id) if id.starts_with("local_") => {
            ("claude://claude.ai/epitaxy/", id)
        }
        _ => return None,
    };
    if !(1..=128).contains(&id.len())
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    Some(format!("{prefix}{id}"))
}

pub fn open(app: AgentApp, link: &AgentLink) {
    if *link == AgentLink::None {
        return;
    }
    let address = address(link);
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if !address.as_deref().is_some_and(open_address) {
            // The scheme lets Windows find the installed app without an app id.
            open_address(match app {
                AgentApp::Claude => "claude://",
                AgentApp::Codex => "codex://",
            });
        }
        if com.is_ok() {
            CoUninitialize();
        }
    });
}

fn open_address(address: &str) -> bool {
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(address),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

pub fn app_of_notice(app_id: &str) -> Option<AgentApp> {
    let (package, _) = app_id.split_once('!')?;
    match package {
        CLAUDE_PACKAGE => Some(AgentApp::Claude),
        CODEX_PACKAGE => Some(AgentApp::Codex),
        _ => None,
    }
}

pub fn foreground() -> Option<AgentApp> {
    let path = browser::program_of(unsafe { GetForegroundWindow() })?;
    app_of_program(&path)
}

fn in_package(path: &str, family: &str) -> bool {
    let Some((name, publisher)) = family.split_once('_') else {
        return false;
    };
    let mut folders = path.rsplit('\\');
    folders.next();
    folders.any(|folder| {
        let Some((package, rest)) = folder.split_once('_') else {
            return false;
        };
        package.eq_ignore_ascii_case(name)
            && rest
                .rsplit_once('_')
                .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(publisher))
    })
}

fn app_of_program(path: &str) -> Option<AgentApp> {
    if browser::is_program(path, "claude.exe") && in_package(path, CLAUDE_PACKAGE) {
        Some(AgentApp::Claude)
    } else if (browser::is_program(path, "ChatGPT.exe") || browser::is_program(path, "Codex.exe"))
        && in_package(path, CODEX_PACKAGE)
    {
        Some(AgentApp::Codex)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentApp::{Claude, Codex};

    #[test]
    fn a_link_takes_only_plain_ids() {
        for id in [
            "",
            "with space",
            "a/b",
            "a?b",
            "a#b",
            "a%b",
            "a\\b",
            "\u{e9}",
            "a\n",
        ] {
            assert_eq!(address(&AgentLink::CodexThread(id.into())), None);
        }
        assert!(address(&AgentLink::CodexThread("x".into())).is_some());
        assert!(address(&AgentLink::CodexThread("x".repeat(128))).is_some());
        assert_eq!(address(&AgentLink::CodexThread("x".repeat(129))), None);
        assert_eq!(
            address(&AgentLink::ClaudeSession("remote_abc".into())),
            None
        );
        assert_eq!(address(&AgentLink::None), None);
    }

    #[test]
    fn the_addresses_are_the_measured_ones() {
        assert_eq!(
            address(&AgentLink::CodexThread("a-Z_09".into())).as_deref(),
            Some("codex://threads/a-Z_09")
        );
        assert_eq!(
            address(&AgentLink::ClaudeSession("local_A-09".into())).as_deref(),
            Some("claude://claude.ai/epitaxy/local_A-09")
        );
    }

    #[test]
    fn a_notice_belongs_to_its_app() {
        assert_eq!(app_of_notice("Claude_pzs8sxrjxfjjc!App"), Some(Claude));
        assert_eq!(
            app_of_notice("OpenAI.Codex_2p2nqsd0c76g0!Other"),
            Some(Codex)
        );
        assert_eq!(app_of_notice("Claude_pzs8sxrjxfjjc"), None);
        assert_eq!(app_of_notice("other.OpenAI.Codex_2p2nqsd0c76g0!App"), None);
    }

    #[test]
    fn the_foreground_app_is_known_by_its_package() {
        assert_eq!(
            app_of_program(r"C:\WindowsApps\Claude_1.0.0.0_x64__pzs8sxrjxfjjc\app\Claude.exe"),
            Some(Claude)
        );
        for name in ["ChatGPT.exe", "Codex.exe"] {
            assert_eq!(
                app_of_program(&format!(
                    r"C:\WindowsApps\OpenAI.Codex_1.0.0.0_x64__2p2nqsd0c76g0\{name}"
                )),
                Some(Codex)
            );
        }
        assert_eq!(app_of_program(r"C:\tools\Claude.exe"), None);
        assert_eq!(
            app_of_program(r"C:\WindowsApps\Claude_1.0.0.0_x64__wrong\Claude.exe"),
            None
        );
    }
}
