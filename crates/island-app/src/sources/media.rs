//! Follows the media session Windows considers current.
//!
//! WinRT calls here can take a while, so they run on their own thread, which
//! blocks on a channel and costs nothing until something actually changes.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use island_core::media::{
    MEDIA_RETRY_MS, MediaAction, MediaCommand as Command, MediaReadPolicy, PendingMediaCommands,
    ReadOutcome, RepeatMode,
};
use island_core::media_kind::{self, ArtShape, Reported, Signals, art_shape, display_artist};
use island_core::{MediaButton, MediaSnapshot, Millis};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackInfo as PlaybackInfo,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::{MediaPlaybackAutoRepeatMode, MediaPlaybackType};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::Result;

use crate::platform::player;

pub const MSG_MEDIA: u32 = WM_APP + 4;

const TICKS_PER_MS: i64 = 10_000;
/// Seconds between the Windows epoch (1601) and the Unix epoch (1970).
const EPOCH_GAP_SECONDS: u64 = 11_644_473_600;
/// Refuses absurd thumbnails rather than holding them in memory.
const MAX_ARTWORK_BYTES: u64 = 8 * 1024 * 1024;
/// Browsers name a new track before they swap its picture, sometimes without
/// saying so, so the picture is read once more this long after a change.
const ARTWORK_SETTLE: Duration = Duration::from_millis(1_500);
/// The longest a state read waits for another one to finish. Neither should
/// take more than a few milliseconds; past this, the read goes ahead without
/// the lock, at the risk of its report coming out of order, rather than risk
/// a deadlock with locks inside Windows that this cannot see.
const READ_LOCK_WAIT: Duration = Duration::from_millis(200);

enum Signal {
    SessionChanged,
    MetadataChanged,
    /// The player's state changed. It says whether the session with this id
    /// was playing when the change was reported, and when that was read: a
    /// burst of changes is read once, at its end, which would miss a play and
    /// a pause that were both over by then.
    StateChanged {
        session: u64,
        playing: bool,
        at: Instant,
    },
    TimelineChanged,
    Press(MediaButton),
    /// Pausing and playing, on their own and not as a toggle, for what is not
    /// the user's own press. They name the session that they are for, and are
    /// dropped if another is followed by then: they must never reach an app
    /// that they were not meant for.
    Pause(u64),
    Play(u64),
    Seek(u64),
    ShowPlayer,
}

/// What the media thread tells the app, in order.
pub enum MediaEvent {
    /// How the followed player is. `session` says which one, and is `None`
    /// while none is followed. No snapshot is no media. `playing` is whether
    /// it plays, read with the snapshot, and `None` when that is not known,
    /// as while a track is being changed or when the read failed: the screen
    /// can show no media then, but the ear control must not take it as a stop.
    Snapshot {
        session: Option<u64>,
        snapshot: Option<MediaSnapshot>,
        playing: Option<bool>,
    },
    /// The player refused to pause, or could not be asked.
    PauseRefused(u64),
    /// Whether the player of this session played, as read when it reported a
    /// change. Every such read comes, in order, before the snapshot read after
    /// it, so that a stop, a play and a pause in quick succession are all
    /// seen.
    ///
    /// A read can still be late: the event does not carry the state, so a
    /// play and a pause that are both over before the read show as one pause.
    State { session: u64, playing: bool },
}

pub struct MediaSource {
    signals: Sender<Signal>,
    updates: Receiver<MediaEvent>,
}

impl MediaSource {
    /// `clock` is the app's time origin, so snapshots share its timeline.
    ///
    /// With `only_session`, only the session of that app is followed and every
    /// other one is ignored. Tests use it so they can never control the user's
    /// real player, which Windows may otherwise make current at any moment.
    pub fn start(hwnd: HWND, clock: Instant, only_session: Option<String>) -> Self {
        let (signals, inbox) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let worker_signals = signals.clone();
        let window = hwnd.0 as isize;
        let spawned = std::thread::Builder::new()
            .name("media".into())
            .spawn(move || {
                let worker = Worker {
                    signals: worker_signals,
                    inbox,
                    publish,
                    window,
                    clock,
                    only_session,
                    reads: Arc::new(Mutex::new(())),
                };
                if let Err(error) = worker.run() {
                    eprintln!("media source stopped: {error}");
                }
            });
        if let Err(error) = spawned {
            eprintln!("media thread failed to start: {error}");
        }
        Self { signals, updates }
    }

    pub fn press(&self, button: MediaButton) {
        let _ = self.signals.send(Signal::Press(button));
    }

    /// Pauses the player of this session, if it is still the followed one. It
    /// does nothing to one that is paused.
    pub fn pause(&self, session: u64) {
        let _ = self.signals.send(Signal::Pause(session));
    }

    /// Plays the player of this session, if it is still the followed one. It
    /// does nothing to one that is playing.
    pub fn play(&self, session: u64) {
        let _ = self.signals.send(Signal::Play(session));
    }

    pub fn seek(&self, position_ms: u64) {
        let _ = self.signals.send(Signal::Seek(position_ms));
    }

    /// Brings the app that plays to the front.
    pub fn show_player(&self) {
        let _ = self.signals.send(Signal::ShowPlayer);
    }

    /// Everything that arrived since the last call, oldest first. Nothing is
    /// left out, as what the earbuds did to the music depends on every step.
    pub fn events(&self) -> Vec<MediaEvent> {
        self.updates.try_iter().collect()
    }
}

/// A session with our handlers attached, detached again on drop.
struct Tracked {
    session: Session,
    /// Counts the sessions that were followed, so that one can be told from
    /// another, and from itself at another time.
    id: u64,
    metadata_token: i64,
    playback_token: i64,
    timeline_token: i64,
}

impl Tracked {
    fn new(
        session: Session,
        id: u64,
        signals: &Sender<Signal>,
        reads: &Arc<Mutex<()>>,
    ) -> Result<Self> {
        let metadata = signals.clone();
        let metadata_token =
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = metadata.send(Signal::MetadataChanged);
                Ok(())
            }))?;
        let playback = signals.clone();
        let playback_reads = Arc::clone(reads);
        let playback_token = session.PlaybackInfoChanged(&TypedEventHandler::new(
            move |sender: windows::core::Ref<Session>, _| {
                // Read now, as the worker reads a burst only at its end. The
                // lock keeps the reports in the order of the reads.
                let _read = lock_for_read(&playback_reads);
                let at = Instant::now();
                // Not knowing is not passed on: taken as a stop, it could look
                // like a pause that happened.
                let Some(playing) = sender.as_ref().and_then(read_playing) else {
                    return Ok(());
                };
                let _ = playback.send(Signal::StateChanged {
                    session: id,
                    playing,
                    at,
                });
                Ok(())
            },
        ))?;
        let timeline = signals.clone();
        let timeline_token =
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = timeline.send(Signal::TimelineChanged);
                Ok(())
            }))?;
        Ok(Self {
            session,
            id,
            metadata_token,
            playback_token,
            timeline_token,
        })
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        let _ = self
            .session
            .RemoveMediaPropertiesChanged(self.metadata_token);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
        let _ = self
            .session
            .RemoveTimelinePropertiesChanged(self.timeline_token);
    }
}

struct Metadata {
    title: String,
    /// As the player gave it, which the decision about music needs.
    artist: String,
    album: bool,
    /// Fields only music apps fill in: a track number or count, a genre, an
    /// album artist.
    music_details: bool,
    /// What the player says it plays, if it says.
    reported: Option<MediaPlaybackType>,
    artwork: Option<Arc<[u8]>>,
    art: ArtShape,
}

impl Default for Metadata {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: false,
            music_details: false,
            reported: None,
            artwork: None,
            art: ArtShape::None,
        }
    }
}

struct Worker {
    signals: Sender<Signal>,
    inbox: Receiver<Signal>,
    publish: Sender<MediaEvent>,
    window: isize,
    clock: Instant,
    only_session: Option<String>,
    /// Held across each read of the player's state, by the worker and by the
    /// handlers, so that a read and its report are never split by another
    /// read: reports come in the order of the reads.
    reads: Arc<Mutex<()>>,
}

impl Worker {
    fn run(self) -> Result<()> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let manager = Manager::RequestAsync()?.join()?;

        let current = self.signals.clone();
        manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = current.send(Signal::SessionChanged);
            Ok(())
        }))?;
        let sessions = self.signals.clone();
        manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = sessions.send(Signal::SessionChanged);
            Ok(())
        }))?;
        let _ = self.signals.send(Signal::SessionChanged);

        let mut tracked: Option<Tracked> = None;
        let mut sessions_followed = 0;
        let mut metadata = Metadata::default();
        let mut look_again: Option<Instant> = None;
        // When the state in the latest snapshot was read. A state read before
        // it is older news, and is not passed on.
        let mut snapshot_read = Instant::now();
        // Signals set aside while a snapshot was read, for the next burst.
        // They go before anything newer, in the order they came.
        let mut held: VecDeque<Signal> = VecDeque::new();
        let mut deferred = PendingMediaCommands::default();
        let mut retry_at: Option<Instant> = None;
        let mut pending_session_retry = false;
        let mut pending_metadata_retry = false;
        let mut policy = MediaReadPolicy::default();

        loop {
            let next_wake = match (look_again, retry_at) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            // Asleep until something happens, or until a retry or artwork settle is due.
            let first = if let Some(signal) = held.pop_front() {
                Some(signal)
            } else {
                match next_wake {
                    Some(at) => match self
                        .inbox
                        .recv_timeout(at.saturating_duration_since(Instant::now()))
                    {
                        Ok(signal) => Some(signal),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    },
                    None => match self.inbox.recv() {
                        Ok(signal) => Some(signal),
                        Err(_) => break,
                    },
                }
            };
            // Players send bursts of events; handle each burst once.
            let now_instant = Instant::now();
            let now_ms = now_instant
                .saturating_duration_since(self.clock)
                .as_millis() as Millis;
            let mut session_changed = false;
            let mut metadata_changed = pending_metadata_retry;
            if first.is_none() {
                if look_again.is_some_and(|at| at <= now_instant) {
                    look_again = None;
                    metadata_changed = true;
                }
                if retry_at.is_some_and(|at| at <= now_instant) {
                    retry_at = None;
                    metadata_changed = true;
                    if pending_session_retry || tracked.is_none() {
                        session_changed = true;
                    }
                }
            }
            let mut timeline_changed = false;
            let mut commands = Vec::new();
            let mut seek = None;
            // The states read during the burst, in order, if newer than the
            // last snapshot.
            let mut states = Vec::new();
            let earlier: Vec<Signal> = held.drain(..).collect();
            for signal in first
                .into_iter()
                .chain(earlier)
                .chain(self.inbox.try_iter())
            {
                match signal {
                    Signal::SessionChanged => session_changed = true,
                    Signal::MetadataChanged => metadata_changed = true,
                    Signal::StateChanged {
                        session,
                        playing,
                        at,
                    } => {
                        if at > snapshot_read {
                            states.push((session, playing));
                        }
                    }
                    Signal::TimelineChanged => timeline_changed = true,
                    Signal::Press(button) => commands.push(Command::Press(button)),
                    Signal::Pause(session) => commands.push(Command::Pause(session)),
                    Signal::Play(session) => commands.push(Command::Play(session)),
                    Signal::Seek(position_ms) => seek = Some(position_ms),
                    Signal::ShowPlayer => {
                        if let Some(id) = tracked
                            .as_ref()
                            .and_then(|tracked| tracked.session.SourceAppUserModelId().ok())
                        {
                            player::show(id.to_string(), metadata.title.clone());
                        }
                    }
                }
            }

            let mut transient_error = false;
            if session_changed {
                match self.followed_session(&manager) {
                    Ok(Some(followed)) => {
                        // The same session reported again keeps its id, which a new
                        // one would not: only what is the very same is still the one
                        // that was paused.
                        let id = match &tracked {
                            Some(tracked) if tracked.session == followed => tracked.id,
                            _ => {
                                sessions_followed += 1;
                                sessions_followed
                            }
                        };
                        match Tracked::new(followed, id, &self.signals, &self.reads) {
                            Ok(new_tracked) => {
                                tracked = Some(new_tracked);
                                metadata = Metadata::default();
                                pending_session_retry = false;
                                metadata_changed = true;
                            }
                            Err(_) => {
                                pending_session_retry = true;
                                transient_error = true;
                            }
                        }
                    }
                    Ok(None) => {
                        tracked = None;
                        metadata = Metadata::default();
                        pending_session_retry = false;
                        pending_metadata_retry = false;
                    }
                    Err(_) => {
                        pending_session_retry = true;
                        transient_error = true;
                    }
                }
            }

            if transient_error {
                match policy.apply(ReadOutcome::<MediaSnapshot>::TransientError) {
                    MediaAction::KeepAndRetry => {
                        for command in commands {
                            if let Some(Command::Pause(for_session)) =
                                deferred.push(command, now_ms)
                            {
                                self.refused(for_session);
                            }
                        }
                        retry_at = Some(Instant::now() + Duration::from_millis(MEDIA_RETRY_MS));
                    }
                    MediaAction::Clear => {
                        retry_at = None;
                        look_again = None;
                        pending_session_retry = false;
                        pending_metadata_retry = false;
                        tracked = None;
                        metadata = Metadata::default();
                        for command in deferred.drain().chain(commands) {
                            if let Command::Pause(for_session) = command {
                                self.refused(for_session);
                            }
                        }
                        self.send(None, None, Some(false));
                    }
                    MediaAction::Publish(_) => {}
                }
                continue;
            }

            let Some((session, id)) = tracked.as_ref().map(|t| (&t.session, t.id)) else {
                retry_at = None;
                look_again = None;
                pending_session_retry = false;
                pending_metadata_retry = false;
                policy.apply(ReadOutcome::<MediaSnapshot>::Ended);
                // Nothing to do these to, and a pause that did not happen is
                // said so.
                for command in deferred.drain().chain(commands) {
                    if let Command::Pause(for_session) = command {
                        self.refused(for_session);
                    }
                }
                self.send(None, None, Some(false));
                continue;
            };
            // Before anything else about this session, so that the snapshot
            // that follows is the later state. The states of a session that is
            // no longer followed are of no use to anyone. Within one burst, all
            // states go before all commands, whatever their order: a resume
            // and a pause by the user that cross that closely are not told
            // apart, and the resume wins.
            let mut states_sent = false;
            for (for_session, playing) in states {
                if for_session == id {
                    self.emit(MediaEvent::State {
                        session: id,
                        playing,
                    });
                    states_sent = true;
                }
            }
            let (fresh, expired) = deferred.drain_fresh(now_ms);
            for command in expired {
                if let Command::Pause(for_session) = command {
                    self.refused(for_session);
                }
            }
            for command in fresh.chain(commands) {
                match command {
                    Command::Press(button) => press(session, button),
                    Command::Pause(for_session) if for_session == id => {
                        if !set_playing(session, false) {
                            self.refused(id);
                        }
                    }
                    Command::Play(for_session) if for_session == id => {
                        set_playing(session, true);
                    }
                    Command::Pause(for_session) => self.refused(for_session),
                    Command::Play(_) => {}
                }
            }
            if metadata_changed {
                let before = metadata.title.clone();
                match read_metadata(session, &metadata) {
                    Ok(fresh) => {
                        pending_metadata_retry = false;
                        if fresh.title != before {
                            look_again = Some(Instant::now() + ARTWORK_SETTLE);
                        }
                        metadata = fresh;
                    }
                    Err(_) => {
                        pending_metadata_retry = true;
                        match policy.apply(ReadOutcome::<MediaSnapshot>::TransientError) {
                            MediaAction::KeepAndRetry => {
                                retry_at =
                                    Some(Instant::now() + Duration::from_millis(MEDIA_RETRY_MS));
                            }
                            MediaAction::Clear => {
                                retry_at = None;
                                look_again = None;
                                pending_session_retry = false;
                                pending_metadata_retry = false;
                                tracked = None;
                                metadata = Metadata::default();
                                self.send(None, None, Some(false));
                            }
                            MediaAction::Publish(_) => {}
                        }
                        continue;
                    }
                }
            }
            // Reading now would still return the old position. The player
            // reports the new one by itself, unless it refused. States that
            // were just sent still need the snapshot that ends them.
            if seek.is_some_and(|position_ms| seek_to(session, position_ms))
                && !metadata_changed
                && !states_sent
            {
                continue;
            }
            let new_position = timeline_changed || metadata_changed;
            // Under the lock, so that a handler's read is either before this
            // one or after it. Those before it that came in since the burst
            // was taken in are passed on first; those after are newer.
            let read = lock_for_read(&self.reads);
            for signal in self.inbox.try_iter() {
                match signal {
                    Signal::StateChanged {
                        session: for_session,
                        playing,
                        at,
                    } => {
                        if for_session == id && at > snapshot_read {
                            self.emit(MediaEvent::State {
                                session: id,
                                playing,
                            });
                        }
                    }
                    // For the next burst, in the order they came.
                    other => held.push_back(other),
                }
            }
            snapshot_read = Instant::now();
            let playing = read_playing(session);
            let outcome = match self.snapshot(session, &metadata, new_position) {
                Ok(Some(snapshot)) => ReadOutcome::Active(snapshot),
                Ok(None) => ReadOutcome::Ended,
                Err(_) => ReadOutcome::TransientError,
            };
            drop(read);
            let was_transient = matches!(outcome, ReadOutcome::TransientError);
            match policy.apply(outcome) {
                MediaAction::Publish(snapshot) => {
                    retry_at = None;
                    pending_session_retry = false;
                    pending_metadata_retry = false;
                    self.send(Some(id), Some(snapshot), playing);
                }
                MediaAction::KeepAndRetry => {
                    retry_at = Some(Instant::now() + Duration::from_millis(MEDIA_RETRY_MS));
                }
                MediaAction::Clear => {
                    retry_at = None;
                    look_again = None;
                    pending_session_retry = false;
                    pending_metadata_retry = false;
                    if was_transient {
                        tracked = None;
                        metadata = Metadata::default();
                    }
                    self.send(Some(id), None, playing);
                }
            }
        }
        Ok(())
    }

    fn followed_session(&self, manager: &Manager) -> Result<Option<Session>> {
        let Some(only) = &self.only_session else {
            return match manager.GetCurrentSession() {
                Ok(session) => Ok(Some(session)),
                Err(error) if error.code().is_ok() => Ok(None),
                Err(error) => Err(error),
            };
        };
        let sessions = manager.GetSessions()?;
        Ok(sessions.into_iter().find(|session| {
            session
                .SourceAppUserModelId()
                .is_ok_and(|id| id == only.as_str())
        }))
    }

    fn send(&self, session: Option<u64>, snapshot: Option<MediaSnapshot>, playing: Option<bool>) {
        self.emit(MediaEvent::Snapshot {
            session,
            snapshot,
            playing,
        });
    }

    fn refused(&self, session: u64) {
        self.emit(MediaEvent::PauseRefused(session));
    }

    fn emit(&self, event: MediaEvent) {
        if self.publish.send(event).is_ok() {
            let window = HWND(self.window as _);
            unsafe {
                let _ = PostMessageW(Some(window), MSG_MEDIA, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn snapshot(
        &self,
        session: &Session,
        metadata: &Metadata,
        new_position: bool,
    ) -> Result<Option<MediaSnapshot>> {
        let info = session.GetPlaybackInfo()?;
        let status = info.PlaybackStatus()?;
        if metadata.title.is_empty() || matches!(status, Status::Closed | Status::Stopped) {
            return Ok(None);
        }
        let playing = status == Status::Playing;
        let rate = info
            .PlaybackRate()
            .and_then(|rate| rate.Value())
            .unwrap_or(1.0) as f32;

        let timeline = session.GetTimelineProperties()?;
        let start = timeline.StartTime()?.Duration;
        let end = timeline.EndTime()?.Duration;
        let position = timeline.Position()?.Duration;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;

        let mut position_ms = (position - start).max(0) / TICKS_PER_MS;
        if playing && updated > 0 {
            // The reported position is as of `updated`, which may be seconds ago.
            let since_update = (windows_time_now() - updated).max(0) / TICKS_PER_MS;
            position_ms += (since_update as f32 * rate) as i64;
        }

        let controls = info.Controls()?;
        let kind = info
            .PlaybackType()
            .and_then(|kind| kind.Value())
            .ok()
            .or(metadata.reported);
        let reported = match kind {
            Some(MediaPlaybackType::Video) => Reported::Video,
            Some(MediaPlaybackType::Music) => Reported::Music,
            _ => Reported::Unknown,
        };
        let video = reported == Reported::Video;
        let shuffle = !video && controls.IsShuffleEnabled()?;
        let repeat = !video && controls.IsRepeatEnabled()?;
        let can_previous = controls.IsPreviousEnabled()?;
        let can_next = controls.IsNextEnabled()?;
        let can_seek = controls.IsPlaybackPositionEnabled()?;
        let duration_ms = ((end - start).max(0) / TICKS_PER_MS) as u64;
        let is_music = media_kind::is_music(&Signals {
            reported,
            title: &metadata.title,
            artist: &metadata.artist,
            album: metadata.album,
            music_details: metadata.music_details,
            shuffle_or_repeat: shuffle || repeat,
            channels: controls.IsChannelUpEnabled()? || controls.IsChannelDownEnabled()?,
            tracks: can_previous || can_next,
            live: duration_ms == 0 && !can_seek,
            duration_ms,
            art: metadata.art,
        });
        Ok(Some(MediaSnapshot {
            new_position,
            shuffle: shuffle.then(|| shuffle_of(&info)),
            repeat: repeat.then(|| repeat_of(&info)),
            is_music,
            can_previous,
            can_next,
            title: metadata.title.clone(),
            artist: display_artist(&metadata.artist).to_owned(),
            playing,
            position_ms: position_ms as u64,
            duration_ms,
            rate,
            sampled_at: self.clock.elapsed().as_millis() as Millis,
            can_seek,
            artwork: metadata.artwork.clone(),
        }))
    }
}

fn windows_time_now() -> i64 {
    let since_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (since_unix.as_secs() + EPOCH_GAP_SECONDS) as i64 * 10_000_000
        + since_unix.subsec_nanos() as i64 / 100
}

fn shuffle_of(info: &PlaybackInfo) -> bool {
    info.IsShuffleActive()
        .and_then(|active| active.Value())
        .unwrap_or(false)
}

fn repeat_of(info: &PlaybackInfo) -> RepeatMode {
    match info.AutoRepeatMode().and_then(|mode| mode.Value()) {
        Ok(MediaPlaybackAutoRepeatMode::List) => RepeatMode::All,
        Ok(MediaPlaybackAutoRepeatMode::Track) => RepeatMode::One,
        _ => RepeatMode::Off,
    }
}

fn press(session: &Session, button: MediaButton) {
    let operation = match button {
        MediaButton::Previous => session.TrySkipPreviousAsync(),
        MediaButton::PlayPause => session.TryTogglePlayPauseAsync(),
        MediaButton::Next => session.TrySkipNextAsync(),
        MediaButton::Shuffle => session
            .GetPlaybackInfo()
            .and_then(|info| session.TryChangeShuffleActiveAsync(!shuffle_of(&info))),
        MediaButton::Repeat => session.GetPlaybackInfo().and_then(|info| {
            session.TryChangeAutoRepeatModeAsync(match repeat_of(&info).next() {
                RepeatMode::Off => MediaPlaybackAutoRepeatMode::None,
                RepeatMode::All => MediaPlaybackAutoRepeatMode::List,
                RepeatMode::One => MediaPlaybackAutoRepeatMode::Track,
            })
        }),
    };
    if let Err(error) = operation.and_then(|operation| operation.join()) {
        eprintln!("media command failed: {error}");
    }
}

/// Takes the lock that orders state reads, waiting at most [`READ_LOCK_WAIT`].
/// `None` is going ahead without it.
fn lock_for_read(reads: &Mutex<()>) -> Option<MutexGuard<'_, ()>> {
    let deadline = Instant::now() + READ_LOCK_WAIT;
    loop {
        match reads.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(TryLockError::WouldBlock) => return None,
        }
    }
}

/// Whether the player plays: `None` when that cannot be read, or when it is
/// between two states, as while a track is being changed.
fn read_playing(session: &Session) -> Option<bool> {
    match session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? {
        Status::Playing => Some(true),
        Status::Paused | Status::Stopped | Status::Closed => Some(false),
        _ => None,
    }
}

/// Asks the player to play or to pause, which is not a toggle: it does nothing
/// to one that is already so. Returns whether the player accepted.
fn set_playing(session: &Session, play: bool) -> bool {
    let operation = if play {
        session.TryPlayAsync()
    } else {
        session.TryPauseAsync()
    };
    match operation.and_then(|operation| operation.join()) {
        Ok(accepted) => accepted,
        Err(error) => {
            eprintln!("media command failed: {error}");
            false
        }
    }
}

/// Returns whether the player accepted the jump.
fn seek_to(session: &Session, position_ms: u64) -> bool {
    let start = session.GetTimelineProperties().and_then(|t| t.StartTime());
    let ticks = start.map_or(0, |start| start.Duration) + position_ms as i64 * TICKS_PER_MS;
    match session
        .TryChangePlaybackPositionAsync(ticks)
        .and_then(|operation| operation.join())
    {
        Ok(accepted) => accepted,
        Err(error) => {
            eprintln!("seek failed: {error}");
            false
        }
    }
}

fn read_metadata(session: &Session, previous: &Metadata) -> Result<Metadata> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = properties.Title()?.to_string();
    let artist = properties.Artist()?.to_string();
    let album = properties.AlbumTitle().is_ok_and(|album| !album.is_empty());
    let music_details = properties.TrackNumber().unwrap_or(0) > 0
        || properties.AlbumTrackCount().unwrap_or(0) > 0
        || properties
            .AlbumArtist()
            .is_ok_and(|artist| !artist.is_empty())
        || properties
            .Genres()
            .and_then(|genres| genres.Size())
            .unwrap_or(0)
            > 0;
    let reported = properties.PlaybackType().and_then(|kind| kind.Value()).ok();

    // The picture is read every time, as players often send the new text
    // with the old picture and the new picture only afterwards. An unchanged
    // picture keeps its old copy, so nothing repaints for it.
    let same_track = title == previous.title && artist == previous.artist;
    let artwork = match (read_artwork(&properties), &previous.artwork) {
        (Some(fresh), Some(known)) if fresh == *known => Some(known.clone()),
        (Some(fresh), _) => Some(fresh),
        // A picture that is late for the same track keeps the one it had.
        (None, Some(known)) if same_track => Some(known.clone()),
        (None, _) => None,
    };
    let art = artwork.as_deref().map_or(ArtShape::None, art_shape);
    Ok(Metadata {
        title,
        artist,
        album,
        music_details,
        reported,
        artwork,
        art,
    })
}

fn read_artwork(properties: &Properties) -> Option<Arc<[u8]>> {
    let stream = properties
        .Thumbnail()
        .ok()?
        .OpenReadAsync()
        .ok()?
        .join()
        .ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_ARTWORK_BYTES {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes.into())
}
