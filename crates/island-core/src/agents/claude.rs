//! One Claude session is one JSON file.

use super::{AgentApp, AgentLink, AgentRecord, AgentState, Parsed, last_folder};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeEntry {
    pub record: AgentRecord,
    /// The process that wrote the record, and when it started as a Windows
    /// `FILETIME`. Together they tell whether that process is still running.
    pub pid: u32,
    pub started_filetime: u64,
}

/// Only the fields that are used; everything else is skipped unread.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    pid: u32,
    session_id: String,
    cwd: String,
    proc_start: String,
    status: Option<String>,
    status_updated_at: Option<u64>,
    entrypoint: Option<String>,
    host_session_id: Option<String>,
    name: Option<String>,
}

pub fn parse_claude(text: &str) -> Parsed<ClaudeEntry> {
    let Ok(record) = serde_json::from_str::<Record>(text) else {
        return Parsed::Unreadable;
    };
    let state = match record.status.as_deref() {
        Some("busy") => AgentState::Working,
        Some("waiting") => AgentState::Waiting,
        Some("idle") => AgentState::Ready,
        _ => return Parsed::Ignored,
    };
    let (Some(since_unix_ms), Ok(started_filetime)) =
        (record.status_updated_at, record.proc_start.parse())
    else {
        return Parsed::Unreadable;
    };
    // Only the desktop app can be asked to open one of its sessions.
    let link = match record.host_session_id {
        Some(host) if record.entrypoint.as_deref() == Some("claude-desktop") => {
            AgentLink::ClaudeSession(host)
        }
        _ => AgentLink::None,
    };
    Parsed::Entry(ClaudeEntry {
        record: AgentRecord {
            app: AgentApp::Claude,
            id: record.session_id,
            state,
            since_unix_ms,
            project: last_folder(&record.cwd),
            name: record.name.unwrap_or_default(),
            link,
        },
        pid: record.pid,
        started_filetime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{AgentApp, AgentLink, AgentState, Parsed};

    fn text(status: &str, entrypoint: &str, cwd: &str) -> String {
        format!(
            r#"{{"pid":4242,"sessionId":"sess-1","cwd":"{cwd}","startedAt":1798000000000,
            "procStart":"134000000000000000","kind":"interactive","entrypoint":"{entrypoint}",
            "hostSessionId":"host-9","name":"Sample task","status":"{status}",
            "statusUpdatedAt":1798000005000,"extra":{{"ignored":true}}}}"#
        )
    }

    fn entry(text: &str) -> ClaudeEntry {
        match parse_claude(text) {
            Parsed::Entry(entry) => entry,
            other => panic!("expected an entry, got {other:?}"),
        }
    }

    #[test]
    fn claude_busy_is_working_and_idle_is_ready() {
        let busy = entry(&text("busy", "claude-desktop", r"C:\\work\\demo"));
        assert_eq!(busy.pid, 4242);
        assert_eq!(busy.started_filetime, 134_000_000_000_000_000);
        assert_eq!(busy.record.app, AgentApp::Claude);
        assert_eq!(busy.record.id, "sess-1");
        assert_eq!(busy.record.state, AgentState::Working);
        assert_eq!(busy.record.since_unix_ms, 1_798_000_005_000);
        assert_eq!(busy.record.project, "demo");
        assert_eq!(busy.record.name, "Sample task");

        let idle = entry(&text("idle", "claude-desktop", "/home/x/demo/"));
        assert_eq!(idle.record.state, AgentState::Ready);
        assert_eq!(idle.record.project, "demo");
    }

    #[test]
    fn claude_waiting_needs_the_user() {
        let waiting = text("waiting", "claude-desktop", "/w")
            .replace(r#""extra":"#, r#""waitingFor":"a permission","extra":"#);
        assert_eq!(entry(&waiting).record.state, AgentState::Waiting);
    }

    #[test]
    fn claude_missing_name_is_empty() {
        let found = entry(
            r#"{"pid":1,"sessionId":"s","cwd":"D:\\","procStart":"5","status":"idle",
            "statusUpdatedAt":7}"#,
        );
        assert_eq!(found.record.name, "");
        assert_eq!(found.record.project, "D:");
        assert_eq!(found.record.link, AgentLink::None);
    }

    #[test]
    fn claude_unknown_status_is_ignored() {
        let other = text("other", "claude-desktop", "/w");
        assert_eq!(parse_claude(&other), Parsed::Ignored);
        let without = r#"{"pid":1,"sessionId":"s","cwd":"/w","procStart":"5"}"#;
        assert_eq!(parse_claude(without), Parsed::Ignored);
    }

    #[test]
    fn claude_half_written_is_unreadable() {
        let whole = text("busy", "claude-desktop", "/w");
        assert_eq!(parse_claude(&whole[..whole.len() / 2]), Parsed::Unreadable);
        assert_eq!(parse_claude(""), Parsed::Unreadable);
    }

    #[test]
    fn claude_link_needs_the_desktop_app() {
        let desktop = entry(&text("busy", "claude-desktop", "/w"));
        assert_eq!(
            desktop.record.link,
            AgentLink::ClaudeSession("host-9".into())
        );
        let terminal = entry(&text("busy", "cli", "/w"));
        assert_eq!(terminal.record.link, AgentLink::None);
    }
}
