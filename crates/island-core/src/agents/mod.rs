//! Claude and Codex sessions on this computer, read from the records the two
//! apps keep. The caller reads the files; only the text is passed in here.

use crate::{Millis, i18n::t};

mod board;
mod claude;
mod codex;

pub use board::{AgentBoard, AgentNotice, AgentRow, AgentsView};
pub use claude::{ClaudeEntry, parse_claude};
pub use codex::{CodexLog, CodexNames};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentApp {
    Claude,
    Codex,
}

impl AgentApp {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// A turn is running.
    Working,
    /// A turn is held up until the user answers, for example a permission.
    Waiting,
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

const MINUTE: Millis = 60_000;
const HOUR: Millis = 60;
const DAY: Millis = 24 * HOUR;

fn ready() -> &'static str {
    t("ready", "yan\u{131}t haz\u{131}r")
}

pub fn state_text(row: &AgentRow, now: Millis) -> String {
    match row.state {
        AgentState::Ready => return ready().to_owned(),
        AgentState::Waiting => return t("needs you", "seni bekliyor").to_owned(),
        AgentState::Working => {}
    }
    let minutes = row.elapsed(now) / MINUTE;
    let min = t("min", "dk");
    let hour = t("h", "sa");
    let day = t("d", "g");
    let (text, rest, unit) = match minutes {
        0 => return t("now", "\u{15f}imdi").to_owned(),
        1..HOUR => return format!("{minutes} {min}"),
        HOUR..DAY => (format!("{} {hour}", minutes / HOUR), minutes % HOUR, min),
        _ => (
            format!("{} {day}", minutes / DAY),
            minutes % DAY / HOUR,
            hour,
        ),
    };
    if rest == 0 {
        text
    } else {
        format!("{text} {rest} {unit}")
    }
}

pub fn more_text(count: usize) -> String {
    let english = if count == 1 {
        "more session"
    } else {
        "more sessions"
    };
    format!("+{count} {}", t(english, "oturum daha"))
}

/// What a screen reader says for a session in the open list.
pub fn spoken(row: &AgentRow, now: Millis) -> String {
    let state = match (row.state, row.elapsed(now) / MINUTE) {
        (AgentState::Ready, _) => ready().to_owned(),
        (AgentState::Waiting, _) => t("waiting for you", "seni bekliyor").to_owned(),
        (AgentState::Working, 0) => t("just started", "\u{15f}imdi ba\u{15f}lad\u{131}").to_owned(),
        (AgentState::Working, minutes) => spoken_working(minutes),
    };
    [row.app.name(), &row.project, &row.name, &state]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn spoken_working(minutes: Millis) -> String {
    let unit = |count, one, many, tr| t(if count == 1 { one } else { many }, tr);
    let days = minutes / DAY;
    let hours = minutes % DAY / HOUR;
    let minutes = minutes % HOUR;
    let mut parts = Vec::with_capacity(2);
    if days > 0 {
        parts.push((days, unit(days, "day", "days", "g\u{fc}n"), "d\u{fc}r"));
    }
    if hours > 0 {
        parts.push((hours, unit(hours, "hour", "hours", "saat"), "tir"));
    }
    if days == 0 && minutes > 0 {
        parts.push((
            minutes,
            unit(minutes, "minute", "minutes", "dakika"),
            "d\u{131}r",
        ));
    }
    let ending = parts.last().map_or("", |&(_, _, ending)| ending);
    let duration = parts
        .into_iter()
        .map(|(count, unit, _)| format!("{count} {unit}"))
        .collect::<Vec<_>>()
        .join(t(" and ", " "));
    format!(
        "{}{duration}{}{}",
        t("working for ", ""),
        t("", ending),
        t("", " \u{e7}al\u{131}\u{15f}\u{131}yor"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;
    use crate::settings::Language;

    fn row() -> AgentRow {
        AgentRow {
            app: AgentApp::Claude,
            id: "example".into(),
            state: AgentState::Working,
            since: 0,
            project: "garden".into(),
            name: "Seeds".into(),
            link: AgentLink::None,
        }
    }

    #[test]
    fn the_minutes_read_well() {
        let mut row = row();
        for (now, en, tr) in [
            (0, "now", "\u{15f}imdi"),
            (59_999, "now", "\u{15f}imdi"),
            (60_000, "1 min", "1 dk"),
            (3_599_999, "59 min", "59 dk"),
            (3_600_000, "1 h", "1 sa"),
            (3_900_000, "1 h 5 min", "1 sa 5 dk"),
            (86_400_000, "1 d", "1 g"),
            (93_600_000, "1 d 2 h", "1 g 2 sa"),
        ] {
            i18n::set(Language::English);
            assert_eq!(state_text(&row, now), en);
            i18n::set(Language::Turkish);
            assert_eq!(state_text(&row, now), tr);
        }
        row.since = -220_000;
        i18n::set(Language::English);
        assert_eq!(state_text(&row, 20_000), "4 min");
        i18n::set(Language::Turkish);
        assert_eq!(state_text(&row, 20_000), "4 dk");
    }

    #[test]
    fn the_row_reads_as_one_sentence() {
        for (lang, working, started, ready) in [
            (
                Language::English,
                "working for 4 minutes",
                "just started",
                "ready",
            ),
            (
                Language::Turkish,
                "4 dakikad\u{131}r \u{e7}al\u{131}\u{15f}\u{131}yor",
                "\u{15f}imdi ba\u{15f}lad\u{131}",
                "yan\u{131}t haz\u{131}r",
            ),
        ] {
            i18n::set(lang);
            let mut row = row();
            assert_eq!(
                spoken(&row, 240_000),
                format!("Claude, garden, Seeds, {working}")
            );
            assert_eq!(
                spoken(&row, 59_999),
                format!("Claude, garden, Seeds, {started}")
            );
            let (one, hours, days) = match lang {
                Language::English => (
                    "working for 1 minute",
                    "working for 1 hour and 5 minutes",
                    "working for 1 day and 2 hours",
                ),
                Language::Turkish => (
                    "1 dakikad\u{131}r \u{e7}al\u{131}\u{15f}\u{131}yor",
                    "1 saat 5 dakikad\u{131}r \u{e7}al\u{131}\u{15f}\u{131}yor",
                    "1 g\u{fc}n 2 saattir \u{e7}al\u{131}\u{15f}\u{131}yor",
                ),
            };
            for (now, state) in [(60_000, one), (3_900_000, hours), (93_600_000, days)] {
                assert_eq!(spoken(&row, now), format!("Claude, garden, Seeds, {state}"));
            }
            row.state = AgentState::Ready;
            assert_eq!(state_text(&row, 240_000), ready);
            row.name.clear();
            assert_eq!(spoken(&row, 240_000), format!("Claude, garden, {ready}"));
            row.project.clear();
            row.app = AgentApp::Codex;
            assert_eq!(spoken(&row, 240_000), format!("Codex, {ready}"));
        }
    }

    #[test]
    fn a_waiting_row_says_so_instead_of_a_time() {
        let mut row = row();
        row.state = AgentState::Waiting;
        for (lang, short, long) in [
            (Language::English, "needs you", "waiting for you"),
            (Language::Turkish, "seni bekliyor", "seni bekliyor"),
        ] {
            i18n::set(lang);
            assert_eq!(state_text(&row, 240_000), short);
            assert_eq!(
                spoken(&row, 240_000),
                format!("Claude, garden, Seeds, {long}")
            );
        }
    }

    #[test]
    fn the_extra_sessions_are_counted() {
        for (lang, one, two) in [
            (Language::English, "+1 more session", "+2 more sessions"),
            (Language::Turkish, "+1 oturum daha", "+2 oturum daha"),
        ] {
            i18n::set(lang);
            assert_eq!(more_text(1), one);
            assert_eq!(more_text(2), two);
        }
    }
}
