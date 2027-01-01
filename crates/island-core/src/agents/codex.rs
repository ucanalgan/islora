//! A Codex session is one growing file of JSON lines. Only the first line's
//! description of the session and the turn events are kept; the other lines
//! carry the conversation and are dropped.

use super::{AgentApp, AgentLink, AgentRecord, AgentState, Parsed, last_folder};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;

/// A longer line is dropped, so that one line cannot grow the memory use.
const MAX_LINE: usize = 1024 * 1024;

/// Follows one session file as the caller reads it, in pieces of any size.
#[derive(Clone, Default)]
pub struct CodexLog {
    /// The start of a line whose end has not been read yet.
    partial: Vec<u8>,
    /// Bytes are dropped up to the next newline.
    skipping: bool,
    meta: Option<Meta>,
    turn: Option<(AgentState, u64)>,
}

#[derive(Clone, Debug)]
struct Meta {
    id: String,
    project: String,
    /// Started by a script or by another agent, not by the user.
    hidden: bool,
    /// Started in the desktop app, which is the one that can open a session.
    desktop: bool,
}

/// Without the unfinished line, which may be conversation text.
impl fmt::Debug for CodexLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexLog")
            .field("meta", &self.meta)
            .field("turn", &self.turn)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct MetaLine {
    payload: MetaPayload,
}

#[derive(Deserialize)]
struct MetaPayload {
    id: String,
    cwd: String,
    originator: Option<String>,
    /// A name, or an object for a subagent.
    source: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct EventLine {
    timestamp: String,
    payload: EventPayload,
}

#[derive(Deserialize)]
struct EventPayload {
    #[serde(rename = "type")]
    kind: String,
}

impl CodexLog {
    pub fn feed(&mut self, bytes: &[u8]) {
        for piece in bytes.split_inclusive(|&byte| byte == b'\n') {
            let ended = piece.ends_with(b"\n");
            if self.skipping {
                self.skipping = !ended;
            } else if self.partial.len() + piece.len() - usize::from(ended) > MAX_LINE {
                self.partial = Vec::new();
                self.skipping = !ended;
            } else if !ended {
                self.partial.extend_from_slice(piece);
            } else if self.partial.is_empty() {
                self.line(piece);
            } else {
                let mut line = std::mem::take(&mut self.partial);
                line.extend_from_slice(piece);
                self.line(&line);
            }
        }
    }

    /// Call when reading resumes in the middle of the file: the bytes up to
    /// the next newline are the end of a line and are dropped. What was
    /// learned from earlier lines is kept.
    pub fn skip_to_line_start(&mut self) {
        self.partial = Vec::new();
        self.skipping = true;
    }

    pub fn record(&self, names: &CodexNames) -> Parsed<AgentRecord> {
        let Some(meta) = &self.meta else {
            return Parsed::Unreadable;
        };
        let Some((state, since_unix_ms)) = self.turn.filter(|_| !meta.hidden) else {
            return Parsed::Ignored;
        };
        Parsed::Entry(AgentRecord {
            app: AgentApp::Codex,
            id: meta.id.clone(),
            state,
            since_unix_ms,
            project: meta.project.clone(),
            name: names.0.get(&meta.id).cloned().unwrap_or_default(),
            link: if meta.desktop {
                AgentLink::CodexThread(meta.id.clone())
            } else {
                AgentLink::None
            },
        })
    }

    fn line(&mut self, line: &[u8]) {
        let Ok(head) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        match head.kind.as_str() {
            // Only the first one describes this file; a later one can be
            // copied from the session it was started from.
            "session_meta" if self.meta.is_none() => {
                let Ok(MetaLine { payload }) = serde_json::from_slice(line) else {
                    return;
                };
                self.meta = Some(Meta {
                    hidden: payload.originator.as_deref() == Some("codex_exec")
                        || payload.source.is_some_and(|source| source.is_object()),
                    desktop: payload.originator.as_deref() == Some("Codex Desktop"),
                    project: project(&payload.cwd),
                    id: payload.id,
                });
            }
            "event_msg" => {
                let Ok(event) = serde_json::from_slice::<EventLine>(line) else {
                    return;
                };
                let state = match event.payload.kind.as_str() {
                    "task_started" => AgentState::Working,
                    "task_complete" | "turn_aborted" => AgentState::Ready,
                    _ => return,
                };
                if let Some(at) = unix_ms(&event.timestamp) {
                    self.turn = Some((state, at));
                }
            }
            _ => {}
        }
    }
}

/// A session without a project gets a folder of its own, named after the first
/// message: `Codex\2026-12-31\some-words`. That is not a project's name.
fn project(cwd: &str) -> String {
    let mut parts = cwd.trim_end_matches(['\\', '/']).rsplit(['\\', '/']);
    let own_folder = parts.next().is_some()
        && parts
            .next()
            .is_some_and(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok())
        && parts.next() == Some("Codex");
    if own_folder {
        String::new()
    } else {
        last_folder(cwd)
    }
}

fn unix_ms(timestamp: &str) -> Option<u64> {
    let parsed = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
    u64::try_from(parsed.timestamp_millis()).ok()
}

/// The names the user sees for Codex sessions, by session id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodexNames(HashMap<String, String>);

#[derive(Deserialize)]
struct NameLine {
    id: String,
    thread_name: String,
}

impl CodexNames {
    /// The last line for an id wins; a line that cannot be read is skipped.
    pub fn parse(text: &str) -> Self {
        Self(
            text.lines()
                .filter_map(|line| serde_json::from_str::<NameLine>(line).ok())
                .map(|line| (line.id, line.thread_name))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{AgentApp, AgentLink, AgentRecord, AgentState, Parsed};

    const STARTED_AT: u64 = 1_798_655_334_487;

    #[test]
    fn a_session_without_a_project_has_no_project_name() {
        for (cwd, expected) in [
            (r"C:\Users\x\Documents\Codex\2026-12-31\some-words", ""),
            ("/home/x/Codex/2026-12-31/some-words/", ""),
            (r"C:\work\2026-12-31\some-words", "some-words"),
            (r"C:\work\Codex\notes\some-words", "some-words"),
            (r"C:\work\Codex\2026-12-31", "2026-12-31"),
            (r"C:\work\demo", "demo"),
        ] {
            assert_eq!(project(cwd), expected, "{cwd}");
        }
    }

    fn meta(originator: &str, source: &str) -> String {
        format!(
            "{{\"timestamp\":\"2026-12-30T18:28:00.000Z\",\"type\":\"session_meta\",\
             \"payload\":{{\"id\":\"thread-1\",\"cwd\":\"C:\\\\work\\\\demo\",\
             \"originator\":\"{originator}\",\"source\":{source},\
             \"base_instructions\":{{\"text\":\"long\"}}}}}}\n"
        )
    }

    fn event(kind: &str, second: u32) -> String {
        format!(
            "{{\"timestamp\":\"2026-12-30T18:28:{second:02}.487Z\",\"type\":\"event_msg\",\
             \"payload\":{{\"type\":\"{kind}\",\"last_agent_message\":\"secret words\"}}}}\n"
        )
    }

    fn desktop() -> CodexLog {
        let mut log = CodexLog::default();
        log.feed(meta("Codex Desktop", "\"vscode\"").as_bytes());
        log
    }

    fn entry(log: &CodexLog) -> AgentRecord {
        match log.record(&CodexNames::default()) {
            Parsed::Entry(record) => record,
            other => panic!("expected a record, got {other:?}"),
        }
    }

    #[test]
    fn codex_started_then_complete() {
        let mut log = desktop();
        assert_eq!(log.record(&CodexNames::default()), Parsed::Ignored);

        log.feed(event("task_started", 54).as_bytes());
        let working = entry(&log);
        assert_eq!(working.app, AgentApp::Codex);
        assert_eq!(working.id, "thread-1");
        assert_eq!(working.project, "demo");
        assert_eq!(working.state, AgentState::Working);
        assert_eq!(working.since_unix_ms, STARTED_AT);
        assert_eq!(working.link, AgentLink::CodexThread("thread-1".into()));

        for kind in ["task_complete", "turn_aborted"] {
            log.feed(event("task_started", 54).as_bytes());
            log.feed(event(kind, 55).as_bytes());
            let ready = entry(&log);
            assert_eq!(ready.state, AgentState::Ready);
            assert_eq!(ready.since_unix_ms, STARTED_AT + 1_000);
        }
    }

    #[test]
    fn only_a_desktop_session_gets_a_link() {
        let none =
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"thread-1\",\"cwd\":\"demo\"}}\n";
        for (line, link) in [
            (
                meta("Codex Desktop", "\"vscode\""),
                AgentLink::CodexThread("thread-1".into()),
            ),
            (meta("codex_cli_rs", "\"cli\""), AgentLink::None),
            (meta("codex desktop", "\"cli\""), AgentLink::None),
            (none.to_owned(), AgentLink::None),
        ] {
            let mut log = CodexLog::default();
            log.feed(line.as_bytes());
            log.feed(event("task_started", 54).as_bytes());
            assert_eq!(entry(&log).link, link);
        }
    }

    #[test]
    fn codex_without_meta_is_unreadable() {
        let mut log = CodexLog::default();
        log.feed(event("task_started", 54).as_bytes());
        assert_eq!(log.record(&CodexNames::default()), Parsed::Unreadable);
    }

    #[test]
    fn codex_exec_and_subagents_are_ignored() {
        for (originator, source) in [
            ("codex_exec", "\"exec\""),
            ("Codex Desktop", "{\"subagent\":{}}"),
        ] {
            let mut log = CodexLog::default();
            log.feed(meta(originator, source).as_bytes());
            log.feed(event("task_started", 54).as_bytes());
            assert_eq!(log.record(&CodexNames::default()), Parsed::Ignored);
        }
    }

    #[test]
    fn codex_first_meta_wins() {
        let mut log = desktop();
        log.feed(meta("codex_exec", "\"exec\"").as_bytes());
        log.feed(event("task_started", 54).as_bytes());
        assert_eq!(entry(&log).state, AgentState::Working);
    }

    #[test]
    fn codex_other_lines_are_skipped() {
        let mut log = desktop();
        log.feed(event("task_started", 54).as_bytes());
        log.feed(b"{\"type\":\"response_item\",\"payload\":[\"text\"]}\n");
        log.feed(b"{\"type\":\"event_msg\",\"payload\":\"text\"}\n");
        log.feed(b"{\"type\":\"compacted\",\"payload\":null}\n");
        log.feed(b"not json\n\n\xff\xfe\n");
        assert_eq!(entry(&log).state, AgentState::Working);
    }

    #[test]
    fn codex_split_line_is_joined() {
        let line = event("task_started", 54);
        let (first, second) = line.as_bytes().split_at(line.len() / 2);
        let mut log = desktop();
        log.feed(first);
        assert_eq!(log.record(&CodexNames::default()), Parsed::Ignored);
        log.feed(second);
        assert_eq!(entry(&log).since_unix_ms, STARTED_AT);
    }

    #[test]
    fn codex_long_line_is_dropped() {
        let mut log = desktop();
        log.feed(event("task_started", 54).as_bytes());
        for _ in 0..3 {
            log.feed(&vec![b'x'; MAX_LINE / 2 + 1]);
        }
        assert!(log.partial.is_empty());
        assert!(log.partial.capacity() <= MAX_LINE);
        log.feed(b"tail\n");
        log.feed(event("task_complete", 55).as_bytes());
        assert_eq!(entry(&log).state, AgentState::Ready);
    }

    #[test]
    fn codex_long_line_in_one_read_is_dropped() {
        let mut line = event("task_complete", 55).into_bytes();
        line.splice(0..0, vec![b' '; MAX_LINE]);
        let mut log = desktop();
        log.feed(event("task_started", 54).as_bytes());
        log.feed(&line);
        assert_eq!(entry(&log).state, AgentState::Working);
    }

    #[test]
    fn codex_resume_skips_the_half_line() {
        let mut log = desktop();
        log.feed(b"{\"type\":\"event_");
        log.skip_to_line_start();
        log.feed(&event("task_complete", 55).as_bytes()[10..]);
        assert_eq!(log.record(&CodexNames::default()), Parsed::Ignored);
        log.feed(event("task_started", 54).as_bytes());
        assert_eq!(entry(&log).state, AgentState::Working);
    }

    #[test]
    fn codex_debug_hides_the_unfinished_line() {
        let mut log = desktop();
        log.feed(b"secret words");
        assert!(!format!("{log:?}").contains("115, 101, 99"));
    }

    #[test]
    fn codex_name_falls_back_to_empty() {
        let mut log = desktop();
        log.feed(event("task_started", 54).as_bytes());
        assert_eq!(entry(&log).name, "");

        let names = CodexNames::parse(concat!(
            "{\"id\":\"thread-1\",\"thread_name\":\"Old\",\"updated_at\":\"x\"}\r\n",
            "broken\n",
            "{\"id\":\"thread-1\",\"thread_name\":\"New\",\"updated_at\":\"y\"}\n",
            "{\"id\":\"thread-1\",\"thread_na",
        ));
        match log.record(&names) {
            Parsed::Entry(record) => assert_eq!(record.name, "New"),
            other => panic!("expected a record, got {other:?}"),
        }
    }
}
