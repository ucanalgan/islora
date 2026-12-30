//! Claude and Codex sessions on this computer, read from the records the two
//! apps keep. The caller reads the files; only the text is passed in here.

mod board;
mod claude;
mod codex;

pub use board::{AgentBoard, AgentRow, AgentsView, ReadyNotice};
pub use claude::{ClaudeEntry, parse_claude};
pub use codex::{CodexLog, CodexNames};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentApp {
    Claude,
    Codex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// A turn is running.
    Working,
    /// The turn is over and the session waits for its user.
    Ready,
}

/// How a session can be opened in the app that owns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentLink {
    CodexThread(String),
    ClaudeSession(String),
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRecord {
    pub app: AgentApp,
    pub id: String,
    pub state: AgentState,
    /// When the session entered `state`.
    pub since_unix_ms: u64,
    /// The last folder of the working directory.
    pub project: String,
    /// The session's own name, empty when it has none.
    pub name: String,
    pub link: AgentLink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parsed<T> {
    Entry(T),
    /// A record that was read and is not a session to show.
    Ignored,
    /// Not readable yet, for example half written. Keep what was known and
    /// read it again after the next change.
    Unreadable,
}

/// The last folder of a Windows or Unix path. A drive root stays as `C:`.
fn last_folder(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_owned()
}
