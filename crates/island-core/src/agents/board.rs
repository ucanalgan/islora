//! Which agent sessions the island shows, and when to announce one
//! that is ready or waits for the user.

use std::collections::HashMap;

use super::{AgentApp, AgentLink, AgentRecord, AgentState};
use crate::Millis;

const ROW_LIMIT: usize = 4;
const READY_DURATION: Millis = 600_000;
const MIN_RUN_LENGTH: Millis = 10_000;
const NOTICE_DELAY: Millis = 2_000;
const MAX_NOTICE_AGE: Millis = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRow {
    pub app: AgentApp,
    pub id: String,
    pub state: AgentState,
    /// When the session entered this state, on the app's clock.
    pub since: i64,
    pub project: String,
    pub name: String,
    pub link: AgentLink,
}

impl AgentRow {
    pub fn elapsed(&self, now: Millis) -> Millis {
        if self.since < 0 {
            now.saturating_add(self.since.unsigned_abs())
        } else {
            now.saturating_sub(self.since as Millis)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentsView {
    pub waiting: usize,
    pub working: usize,
    pub rows: Vec<AgentRow>,
    pub more: usize,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentNotice {
    pub app: AgentApp,
    /// `Ready` or `Waiting`.
    pub state: AgentState,
    /// The project, or the session's name when it has no project.
    pub subject: String,
    pub link: AgentLink,
}

#[derive(Debug)]
struct Session {
    row: AgentRow,
    since_unix_ms: u64,
    /// When the turn began; a question to the user does not start a new one.
    run_started: u64,
    saw_working: bool,
    dismissed: bool,
    notice_at: Option<Millis>,
}

impl Session {
    fn ready_until(&self) -> Option<Millis> {
        if self.row.state == AgentState::Ready && self.saw_working && !self.dismissed {
            let end = i128::from(self.row.since) + i128::from(READY_DURATION);
            return Millis::try_from(end).ok();
        }
        None
    }
}

#[derive(Debug, Default)]
pub struct AgentBoard {
    sessions: HashMap<(AgentApp, String), Session>,
    windows_notices: HashMap<AgentApp, Millis>,
}

impl AgentBoard {
    /// Replace the current snapshot, keeping the state of sessions still present.
    pub fn update(&mut self, records: Vec<AgentRecord>, now: Millis, unix_now_ms: u64) {
        // A session that was opened again can still have its old record.
        let mut newest: HashMap<(AgentApp, String), AgentRecord> = HashMap::new();
        for record in records {
            let key = (record.app, record.id.clone());
            if newest
                .get(&key)
                .is_none_or(|kept| kept.since_unix_ms < record.since_unix_ms)
            {
                newest.insert(key, record);
            }
        }
        let mut previous = std::mem::take(&mut self.sessions);
        self.sessions.reserve(newest.len());
        for (key, record) in newest {
            let old = previous.remove(&key);
            let same_state = old.as_ref().filter(|session| {
                session.row.state == record.state && session.since_unix_ms == record.since_unix_ms
            });
            let active = record.state != AgentState::Ready;
            let run_started = old
                .as_ref()
                .filter(|session| {
                    active
                        && session.row.state != AgentState::Ready
                        && (session.row.state != record.state
                            || same_state.is_some()
                            || record.state == AgentState::Waiting)
                })
                .map_or(record.since_unix_ms, |session| session.run_started);
            let age = unix_now_ms.saturating_sub(record.since_unix_ms);
            let since = same_state.map_or_else(
                || {
                    // A running turn counts from its start, also after a question.
                    let shown = if record.state == AgentState::Working {
                        unix_now_ms.saturating_sub(run_started)
                    } else {
                        age
                    };
                    let since = i128::from(now).saturating_sub(i128::from(shown));
                    since.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
                },
                |session| session.row.since,
            );
            let mut session = Session {
                row: AgentRow {
                    app: record.app,
                    id: record.id,
                    state: record.state,
                    since,
                    project: one_line(&record.project),
                    name: one_line(&record.name),
                    link: record.link,
                },
                since_unix_ms: record.since_unix_ms,
                run_started,
                // A later time without a change of state is a run that was missed.
                saw_working: active
                    || old.as_ref().is_some_and(|session| {
                        session.saw_working || session.since_unix_ms < record.since_unix_ms
                    }),
                dismissed: false,
                // A question keeps its notice when only its time changes.
                notice_at: old
                    .as_ref()
                    .filter(|session| {
                        same_state.is_some()
                            || (record.state == AgentState::Waiting
                                && session.row.state == AgentState::Waiting)
                    })
                    .and_then(|session| session.notice_at),
            };
            if let Some(old) = old
                && record.state != AgentState::Working
            {
                // A newer Ready timestamp after Ready is a run we did not see.
                session.dismissed =
                    !active && old.dismissed && record.since_unix_ms <= old.since_unix_ms;
                let replaced_by_windows = self
                    .windows_notices
                    .get(&record.app)
                    .is_some_and(|&time| now <= time.saturating_add(NOTICE_DELAY));
                let news = if active {
                    old.row.state != AgentState::Waiting
                } else {
                    old.row.state != AgentState::Ready
                        && record.since_unix_ms.saturating_sub(old.run_started) >= MIN_RUN_LENGTH
                };
                if news && age <= MAX_NOTICE_AGE && !replaced_by_windows {
                    session.notice_at = Some(now.saturating_add(NOTICE_DELAY));
                }
            }
            self.sessions.insert(key, session);
        }
    }

    pub fn dismiss(&mut self, app: AgentApp, id: &str) {
        if let Some(session) = self.sessions.get_mut(&(app, id.to_owned()))
            && session.row.state == AgentState::Ready
        {
            session.dismissed = true;
            session.notice_at = None;
        }
    }

    pub fn windows_notice(&mut self, app: AgentApp, now: Millis) {
        self.windows_notices.insert(app, now);
        for session in self
            .sessions
            .values_mut()
            .filter(|session| session.row.app == app)
        {
            session.notice_at = None;
        }
    }

    pub fn due_notices(
        &mut self,
        now: Millis,
        foreground: Option<AgentApp>,
        private: bool,
    ) -> Vec<AgentNotice> {
        let mut notices = Vec::new();
        for session in self.sessions.values_mut() {
            if session.notice_at.is_some_and(|at| at <= now) {
                session.notice_at = None;
                if foreground != Some(session.row.app) {
                    let subject = if session.row.project.is_empty() {
                        &session.row.name
                    } else {
                        &session.row.project
                    };
                    notices.push(AgentNotice {
                        app: session.row.app,
                        state: session.row.state,
                        subject: visible_text(subject, private),
                        link: session.row.link.clone(),
                    });
                }
            }
        }
        notices
    }

    pub fn view(&self, now: Millis, private: bool) -> Option<AgentsView> {
        let mut listed: Vec<_> = self
            .sessions
            .values()
            .filter(|session| {
                session.row.state != AgentState::Ready
                    || session.ready_until().is_some_and(|until| now < until)
            })
            .map(|session| &session.row)
            .collect();
        if listed.is_empty() {
            return None;
        }
        listed.sort_unstable_by(|a, b| {
            rank(a.state)
                .cmp(&rank(b.state))
                .then_with(|| b.since.cmp(&a.since))
                .then_with(|| (a.app as u8).cmp(&(b.app as u8)))
                .then_with(|| a.id.cmp(&b.id))
        });
        let count = |state| listed.iter().filter(|row| row.state == state).count();
        let waiting = count(AgentState::Waiting);
        let working = count(AgentState::Working);
        let more = listed.len().saturating_sub(ROW_LIMIT);
        let rows = listed
            .into_iter()
            .take(ROW_LIMIT)
            .map(|row| AgentRow {
                app: row.app,
                id: row.id.clone(),
                state: row.state,
                since: row.since,
                project: visible_text(&row.project, private),
                name: visible_text(&row.name, private),
                link: row.link.clone(),
            })
            .collect();
        Some(AgentsView {
            waiting,
            working,
            rows,
            more,
            private,
        })
    }

    pub fn wake_at(&self, now: Millis) -> Option<Millis> {
        self.sessions
            .values()
            .flat_map(|session| {
                [
                    session.notice_at.map(|at| at.max(now)),
                    session.ready_until().filter(|&until| until > now),
                ]
                .into_iter()
                .flatten()
            })
            .min()
    }
}

/// The sessions that need the user come first.
fn rank(state: AgentState) -> u8 {
    match state {
        AgentState::Waiting => 0,
        AgentState::Working => 1,
        AgentState::Ready => 2,
    }
}

/// A project or a name is cut here, in characters.
const MAX_TEXT: usize = 200;

/// These reorder the text around them.
fn direction_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn one_line(text: &str) -> String {
    let text: String = text.chars().filter(|&ch| !direction_mark(ch)).collect();
    let mut line = String::with_capacity(text.len());
    for word in text.split(|ch: char| ch.is_whitespace() || ch.is_control()) {
        if !word.is_empty() {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    if let Some((end, _)) = line.char_indices().nth(MAX_TEXT) {
        line.truncate(end);
        line.truncate(line.trim_end().len());
    }
    line
}

fn visible_text(text: &str, private: bool) -> String {
    if private {
        String::new()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentApp::{Claude, Codex};
    use AgentState::{Ready, Waiting, Working};

    const START: u64 = 1_000_000;

    fn record(app: AgentApp, id: &str, state: AgentState, offset: Millis) -> AgentRecord {
        AgentRecord {
            app,
            id: id.into(),
            state,
            since_unix_ms: START + offset,
            project: "project".into(),
            name: "session".into(),
            link: match app {
                Claude => AgentLink::ClaudeSession(id.into()),
                Codex => AgentLink::CodexThread(id.into()),
            },
        }
    }

    fn update(board: &mut AgentBoard, now: Millis, records: Vec<AgentRecord>) {
        board.update(records, now, START + now);
    }

    fn finished_run(length: Millis) -> AgentBoard {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
        update(&mut board, length, vec![record(Claude, "a", Ready, length)]);
        board
    }

    #[test]
    fn an_idle_session_seen_first_is_not_listed() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Ready, 0)]);
        assert_eq!(board.view(0, false), None);
        assert_eq!(board.wake_at(0), None);
        assert!(board.due_notices(2_000, None, false).is_empty());
    }

    #[test]
    fn working_then_ready_stays_ten_minutes() {
        let mut board = finished_run(10_000);
        assert!(board.view(10_000 + 599_999, false).is_some());
        assert_eq!(board.view(10_000 + 600_000, false), None);
        board.dismiss(Claude, "a");
        assert_eq!(board.view(10_000, false), None);
        assert!(board.due_notices(12_000, None, false).is_empty());
    }

    #[test]
    fn a_waiting_session_comes_first_and_stays() {
        let mut board = AgentBoard::default();
        let records = vec![
            record(Claude, "asks", Waiting, 0),
            record(Codex, "runs", Working, 5),
        ];
        update(&mut board, 5, records);
        for now in [5, 10 * READY_DURATION] {
            let view = board.view(now, false).unwrap();
            assert_eq!((view.waiting, view.working), (1, 1));
            assert_eq!(view.rows[0].id, "asks");
            board.dismiss(Claude, "asks");
        }
    }

    #[test]
    fn a_question_is_announced_once_after_two_seconds() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
        update(&mut board, 1_000, vec![record(Claude, "a", Waiting, 1_000)]);
        assert_eq!(board.wake_at(1_000), Some(3_000));
        assert!(board.due_notices(2_999, None, false).is_empty());
        // The same question with a new time does not start over.
        update(&mut board, 2_999, vec![record(Claude, "a", Waiting, 2_000)]);
        let notices = board.due_notices(3_000, None, false);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].state, Waiting);
        update(&mut board, 9_000, vec![record(Claude, "a", Waiting, 9_000)]);
        assert!(board.due_notices(20_000, None, false).is_empty());
    }

    #[test]
    fn a_quick_answer_or_an_app_in_front_keeps_a_question_quiet() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
        update(&mut board, 1_000, vec![record(Claude, "a", Waiting, 1_000)]);
        update(&mut board, 2_500, vec![record(Claude, "a", Working, 2_500)]);
        assert!(board.due_notices(5_000, None, false).is_empty());
        update(&mut board, 6_000, vec![record(Claude, "a", Waiting, 6_000)]);
        assert!(board.due_notices(8_000, Some(Claude), false).is_empty());
        update(&mut board, 9_000, vec![record(Claude, "a", Working, 9_000)]);
        update(
            &mut board,
            10_000,
            vec![record(Claude, "a", Waiting, 10_000)],
        );
        board.windows_notice(Claude, 11_000);
        assert!(board.due_notices(12_000, None, false).is_empty());
    }

    #[test]
    fn a_question_found_at_the_start_is_listed_without_a_notice() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Waiting, 0)]);
        assert_eq!(board.view(0, false).unwrap().waiting, 1);
        assert!(board.due_notices(5_000, None, false).is_empty());
    }

    #[test]
    fn a_question_does_not_start_the_run_over() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
        update(&mut board, 9_000, vec![record(Claude, "a", Waiting, 9_000)]);
        update(&mut board, 9_500, vec![record(Claude, "a", Waiting, 9_500)]);
        update(
            &mut board,
            12_000,
            vec![record(Claude, "a", Working, 12_000)],
        );
        let row = &board.view(12_000, false).unwrap().rows[0];
        assert_eq!(row.elapsed(12_000), 12_000);
        update(&mut board, 13_000, vec![record(Claude, "a", Ready, 13_000)]);
        let notices = board.due_notices(15_000, None, false);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].state, Ready);
    }

    #[test]
    fn a_notice_without_a_project_has_the_name() {
        for (private, subject) in [(false, "session"), (true, "")] {
            let mut board = AgentBoard::default();
            for (state, at) in [(Working, 0), (Ready, 10_000)] {
                let mut record = record(Codex, "a", state, at);
                record.project.clear();
                update(&mut board, at, vec![record]);
            }
            let notices = board.due_notices(12_000, None, private);
            assert_eq!(notices[0].subject, subject);
        }
    }

    #[test]
    fn working_rows_come_first_then_newest() {
        let mut board = AgentBoard::default();
        update(
            &mut board,
            0,
            vec![
                record(Claude, "new-ready", Working, 0),
                record(Claude, "old-ready", Working, 0),
            ],
        );
        update(
            &mut board,
            5,
            vec![
                record(Claude, "new-ready", Ready, 5),
                record(Claude, "old-ready", Ready, 4),
                record(Codex, "new-codex", Working, 2),
                record(Claude, "old-working", Working, 1),
            ],
        );
        let view = board.view(5, false).unwrap();
        let ids: Vec<_> = view.rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["new-codex", "old-working", "new-ready", "old-ready"]);
        assert_eq!(view.working, 2);
    }

    #[test]
    fn six_sessions_show_four_and_two_more() {
        let mut board = AgentBoard::default();
        let records = vec![
            record(Codex, "a", Working, 0),
            record(Claude, "c", Working, 0),
            record(Claude, "b", Working, 0),
            record(Codex, "b", Working, 0),
            record(Claude, "a", Working, 0),
            record(Codex, "c", Working, 0),
        ];
        update(&mut board, 0, records.clone());
        let view = board.view(0, false).unwrap();
        assert_eq!(view.rows.len(), 4);
        assert_eq!(view.more, 2);
        assert_eq!(view.working, 6);
        let keys: Vec<_> = view
            .rows
            .iter()
            .map(|row| (row.app, row.id.as_str()))
            .collect();
        assert_eq!(
            keys,
            [(Claude, "a"), (Claude, "b"), (Claude, "c"), (Codex, "a")]
        );
        update(&mut board, 1, records.into_iter().rev().collect());
        assert_eq!(board.view(1, false), Some(view));
    }

    #[test]
    fn a_short_run_gives_no_notice() {
        assert!(
            finished_run(9_999)
                .due_notices(11_999, None, false)
                .is_empty()
        );
        assert_eq!(
            finished_run(10_000).due_notices(12_000, None, false).len(),
            1
        );
    }

    #[test]
    fn the_notice_waits_two_seconds() {
        let mut board = finished_run(10_000);
        assert!(board.due_notices(11_999, None, false).is_empty());
        assert_eq!(board.due_notices(12_000, None, false).len(), 1);
        assert!(board.due_notices(12_000, None, false).is_empty());
    }

    #[test]
    fn a_windows_notice_within_two_seconds_replaces_it() {
        let mut before = AgentBoard::default();
        update(&mut before, 0, vec![record(Claude, "a", Working, 0)]);
        before.windows_notice(Claude, 8_000);
        update(
            &mut before,
            10_000,
            vec![record(Claude, "a", Ready, 10_000)],
        );
        assert!(before.due_notices(12_000, None, false).is_empty());

        let mut after = finished_run(10_000);
        after.windows_notice(Claude, 12_000);
        assert!(after.due_notices(12_000, None, false).is_empty());

        let mut too_early = AgentBoard::default();
        update(&mut too_early, 0, vec![record(Claude, "a", Working, 0)]);
        too_early.windows_notice(Claude, 7_999);
        update(
            &mut too_early,
            10_000,
            vec![record(Claude, "a", Ready, 10_000)],
        );
        too_early.windows_notice(Codex, 11_000);
        assert_eq!(too_early.due_notices(12_000, None, false).len(), 1);
    }

    #[test]
    fn no_notice_while_that_app_is_in_front() {
        let mut board = finished_run(10_000);
        assert!(board.due_notices(12_000, Some(Claude), false).is_empty());
        assert!(board.due_notices(12_001, None, false).is_empty());

        let mut board = AgentBoard::default();
        let apps = [(Claude, "a"), (Codex, "a"), (Codex, "b")];
        update(
            &mut board,
            0,
            apps.map(|(app, id)| record(app, id, Working, 0)).into(),
        );
        update(
            &mut board,
            10_000,
            apps.map(|(app, id)| record(app, id, Ready, 10_000)).into(),
        );
        let notices = board.due_notices(12_000, Some(Claude), false);
        assert_eq!(notices.len(), 2);
        assert!(notices.iter().all(|notice| notice.app == Codex));
        assert!(board.due_notices(12_001, None, false).is_empty());
    }

    #[test]
    fn a_vanished_session_gives_no_notice() {
        let mut board = finished_run(10_000);
        update(&mut board, 11_000, vec![]);
        assert_eq!(board.view(11_000, false), None);
        update(&mut board, 12_000, vec![record(Claude, "a", Ready, 10_000)]);
        assert_eq!(board.view(12_000, false), None);
        assert!(board.due_notices(12_000, None, false).is_empty());
    }

    #[test]
    fn private_rows_have_no_project_or_name() {
        let mut board = finished_run(10_000);
        let view = board.view(12_000, true).unwrap();
        assert!(view.private);
        assert!(view.rows[0].project.is_empty());
        assert!(view.rows[0].name.is_empty());
        let link = AgentLink::ClaudeSession("a".into());
        assert_eq!(view.rows[0].link, link);
        let public = board.view(12_000, false).unwrap();
        assert!(!public.private);
        assert_eq!(public.rows[0].project, "project");
        assert_eq!(public.rows[0].name, "session");
        assert_eq!(
            board.due_notices(12_000, None, true),
            [AgentNotice {
                app: Claude,
                state: Ready,
                subject: String::new(),
                link
            }]
        );
    }

    #[test]
    fn a_name_is_one_line() {
        let mut entry = record(Claude, "a", Working, 0);
        entry.name = "\u{0} first\r\n\t\u{7} part \u{85} ".into();
        entry.project = " \u{2003} one \u{7} \r two \t".into();
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![entry]);
        let view = board.view(0, false).unwrap();
        assert_eq!(view.rows[0].name, "first part");
        assert_eq!(view.rows[0].project, "one two");
    }

    #[test]
    fn a_long_name_is_cut_and_direction_marks_are_dropped() {
        let long = "\u{15f}".repeat(250);
        assert_eq!(one_line(&long), "\u{15f}".repeat(200));
        assert_eq!(one_line(&format!("{} b", "a".repeat(199))), "a".repeat(199));
        let marks = [
            '\u{61c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}',
            '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
        ];
        for mark in marks {
            assert_eq!(one_line(&format!("a{mark}b {mark} c{mark}")), "ab c");
        }
    }

    #[test]
    fn a_clock_set_back_never_gives_negative_time() {
        let mut board = AgentBoard::default();
        update(&mut board, 1_000, vec![record(Claude, "a", Working, 2_000)]);
        let view = board.view(1_000, false).unwrap();
        assert_eq!(view.rows[0].since, 1_000);
        assert_eq!(view.rows[0].elapsed(999), 0);
        assert_eq!(view.rows[0].elapsed(1_000), 0);
    }

    #[test]
    fn sessions_that_ended_during_sleep_give_no_notice() {
        for (age, expected) in [(60_000, 1), (60_001, 0)] {
            let mut board = AgentBoard::default();
            update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
            let now = 10_000 + age;
            update(&mut board, now, vec![record(Claude, "a", Ready, 10_000)]);
            assert!(board.view(now, false).is_some());
            assert_eq!(board.due_notices(now + 2_000, None, false).len(), expected);
        }
    }

    #[test]
    fn a_session_older_than_the_app_keeps_its_time() {
        let mut board = AgentBoard::default();
        board.update(
            vec![record(Claude, "a", Working, 0)],
            1_000,
            START + 240_000,
        );
        let view = board.view(1_000, false).unwrap();
        assert_eq!(view.rows[0].since, -239_000);
        assert_eq!(view.rows[0].elapsed(1_000), 240_000);
    }

    #[test]
    fn a_changed_clock_does_not_move_a_running_session() {
        let mut board = AgentBoard::default();
        let mut entry = record(Claude, "a", Working, 0);
        update(&mut board, 1_000, vec![entry.clone()]);
        entry.name = "updated".into();
        board.update(vec![entry], 2_000, START + 500_000);
        let view = board.view(2_000, false).unwrap();
        assert_eq!(view.rows[0].since, 0);
        assert_eq!(view.rows[0].elapsed(2_000), 2_000);
        assert_eq!(view.rows[0].name, "updated");

        board.update(
            vec![record(Claude, "a", Working, 500_500)],
            3_000,
            START + 501_000,
        );
        let view = board.view(3_000, false).unwrap();
        assert_eq!(view.rows[0].since, 2_500);
    }

    #[test]
    fn a_missed_run_is_listed_without_a_notice() {
        let mut board = finished_run(10_000);
        update(&mut board, 11_000, vec![record(Claude, "a", Ready, 11_000)]);
        assert!(board.due_notices(13_000, None, false).is_empty());
        board.dismiss(Claude, "a");
        update(&mut board, 21_000, vec![record(Claude, "a", Ready, 20_000)]);
        let view = board.view(21_000, false).unwrap();
        assert_eq!(view.rows[0].state, Ready);
        assert_eq!(view.rows[0].since, 20_000);
        assert!(board.due_notices(23_000, None, false).is_empty());
    }

    #[test]
    fn a_missed_first_run_is_listed_without_a_notice() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Ready, 0)]);
        assert_eq!(board.view(0, false), None);
        update(&mut board, 20_000, vec![record(Claude, "a", Ready, 20_000)]);
        assert_eq!(board.view(20_000, false).unwrap().rows.len(), 1);
        assert!(board.due_notices(22_000, None, false).is_empty());
    }

    #[test]
    fn the_newest_of_two_records_for_a_session_counts() {
        for newest_first in [false, true] {
            let mut board = finished_run(10_000);
            let mut records = vec![
                record(Claude, "a", Ready, 5_000),
                record(Claude, "a", Ready, 10_000),
            ];
            if newest_first {
                records.reverse();
            }
            update(&mut board, 11_000, records);
            assert_eq!(board.view(11_000, false).unwrap().rows[0].since, 10_000);
            assert_eq!(board.due_notices(12_000, None, false).len(), 1);
        }
    }

    #[test]
    fn a_run_is_as_long_as_its_records_say() {
        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
        // Read late: the record's own time is what counts.
        update(&mut board, 11_000, vec![record(Claude, "a", Ready, 9_999)]);
        assert!(board.due_notices(13_000, None, false).is_empty());
    }

    #[test]
    fn the_same_id_in_both_apps_is_two_sessions() {
        let mut board = AgentBoard::default();
        update(
            &mut board,
            0,
            vec![
                record(Claude, "a", Working, 0),
                record(Codex, "a", Working, 0),
            ],
        );
        assert_eq!(board.view(0, false).unwrap().working, 2);
        update(
            &mut board,
            10_000,
            vec![
                record(Claude, "a", Ready, 10_000),
                record(Codex, "a", Ready, 10_000),
            ],
        );
        board.dismiss(Claude, "a");
        let view = board.view(12_000, false).unwrap();
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].app, Codex);
        let notices = board.due_notices(12_000, None, false);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].app, Codex);
    }

    #[test]
    fn a_dismissed_session_returns_when_it_works_again() {
        let mut board = finished_run(10_000);
        board.dismiss(Claude, "a");
        update(&mut board, 11_000, vec![record(Claude, "a", Ready, 10_000)]);
        assert_eq!(board.view(11_000, false), None);
        update(
            &mut board,
            12_000,
            vec![record(Claude, "a", Working, 12_000)],
        );
        assert_eq!(board.view(12_000, false).unwrap().working, 1);
        assert!(board.due_notices(12_000, None, false).is_empty());
        update(&mut board, 22_000, vec![record(Claude, "a", Ready, 22_000)]);
        assert_eq!(board.due_notices(24_000, None, false).len(), 1);

        let mut board = finished_run(10_000);
        update(
            &mut board,
            11_000,
            vec![record(Claude, "a", Working, 11_000)],
        );
        assert!(board.due_notices(12_000, None, false).is_empty());
    }

    #[test]
    fn the_wake_time_covers_notices_and_leaving_rows() {
        let mut board = finished_run(10_000);
        assert_eq!(board.wake_at(10_000), Some(12_000));
        assert_eq!(board.wake_at(12_001), Some(12_001));
        assert_eq!(board.due_notices(12_001, None, false).len(), 1);
        assert_eq!(board.wake_at(12_001), Some(610_000));
        assert_eq!(board.wake_at(609_999), Some(610_000));
        assert_eq!(board.wake_at(610_000), None);

        let mut board = AgentBoard::default();
        update(&mut board, 0, vec![record(Claude, "a", Working, 0)]);
        assert_eq!(board.wake_at(0), None);
        board.update(
            vec![record(Claude, "a", Ready, 5_000)],
            1_000,
            START + 245_000,
        );
        assert_eq!(board.wake_at(1_000), Some(361_000));
        board.dismiss(Claude, "a");
        assert_eq!(board.wake_at(1_000), None);
    }
}
