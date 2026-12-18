//! Tracks the active album artwork accent and filters stale worker results.

use std::sync::Arc;

use island_core::MediaSnapshot;

use crate::sources::imaging::AccentRequest;

/// UI-thread state for the active music track's artwork accent.
#[derive(Default)]
pub(crate) struct ArtworkAccentState {
    enabled: bool,
    session: Option<u64>,
    artwork: Option<Arc<[u8]>>,
    color: Option<[u8; 3]>,
    pending_generation: Option<u64>,
    next_generation: u64,
}

impl ArtworkAccentState {
    /// Reconciles the state against the current setting, media session, and snapshot.
    ///
    /// Returns a new extraction request only when the setting is enabled and the
    /// active music session has a new artwork identity.
    pub(crate) fn update(
        &mut self,
        enabled: bool,
        session: Option<u64>,
        media: Option<&MediaSnapshot>,
    ) -> Option<AccentRequest> {
        self.enabled = enabled;
        if !enabled {
            self.session = None;
            self.artwork = None;
            self.color = None;
            self.pending_generation = None;
            return None;
        }

        let Some(media) = media.filter(|snapshot| snapshot.is_music) else {
            self.session = None;
            self.artwork = None;
            self.color = None;
            self.pending_generation = None;
            return None;
        };

        let Some(artwork) = media.artwork.as_ref() else {
            self.session = session;
            self.artwork = None;
            self.color = None;
            self.pending_generation = None;
            return None;
        };

        if self.session == session
            && self
                .artwork
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, artwork))
        {
            return None;
        }

        // Keep the previous track's accent while a new cover from the same session
        // is still being sampled; a new session starts from white.
        let same_session = session.is_some() && self.session == session;
        if !same_session {
            self.color = None;
        }

        self.session = session;
        self.artwork = Some(Arc::clone(artwork));
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        let generation = self.next_generation;
        self.pending_generation = Some(generation);

        Some(AccentRequest {
            generation,
            artwork: Arc::clone(artwork),
        })
    }

    /// Applies a worker result if it still matches the active pending request.
    pub(crate) fn complete(&mut self, request: &AccentRequest, color: Option<[u8; 3]>) -> bool {
        if !self.enabled {
            return false;
        }
        if self.pending_generation != Some(request.generation) {
            return false;
        }
        if !self
            .artwork
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &request.artwork))
        {
            return false;
        }

        self.pending_generation = None;
        self.color = color;
        true
    }

    /// The active artwork identity and accent color, if one should be shown.
    pub(crate) fn current(&self) -> Option<(&Arc<[u8]>, [u8; 3])> {
        if !self.enabled {
            return None;
        }
        Some((self.artwork.as_ref()?, self.color?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn music_snapshot(artwork: Option<Arc<[u8]>>) -> MediaSnapshot {
        MediaSnapshot {
            new_position: false,
            shuffle: Some(false),
            repeat: None,
            title: "Track".into(),
            artist: "Artist".into(),
            playing: true,
            position_ms: 10_000,
            duration_ms: 180_000,
            rate: 1.0,
            sampled_at: 1_000,
            can_seek: true,
            is_music: true,
            can_previous: true,
            can_next: true,
            artwork,
        }
    }

    #[test]
    fn accent_state_deduplicates_success_and_failure() {
        let mut state = ArtworkAccentState::default();
        let art_a: Arc<[u8]> = Arc::from([1_u8, 2, 3, 4]);
        let mut snap = music_snapshot(Some(Arc::clone(&art_a)));

        let req_a = state
            .update(true, Some(1), Some(&snap))
            .expect("first music artwork should request accent");
        assert_eq!(state.current(), None);

        // Consecutive position ticks with the same Arc do not re-request.
        snap.position_ms = 25_000;
        assert!(state.update(true, Some(1), Some(&snap)).is_none());

        assert!(state.complete(&req_a, Some([220, 40, 40])));
        let (cur_art, cur_rgb) = state.current().expect("accent should be active");
        assert!(Arc::ptr_eq(cur_art, &art_a));
        assert_eq!(cur_rgb, [220, 40, 40]);

        snap.position_ms = 40_000;
        assert!(state.update(true, Some(1), Some(&snap)).is_none());

        // Neutral/failed result is also remembered for the same Arc.
        let art_b: Arc<[u8]> = Arc::from([5_u8, 6, 7, 8]);
        let snap_b = music_snapshot(Some(Arc::clone(&art_b)));
        let req_b = state
            .update(true, Some(1), Some(&snap_b))
            .expect("new Arc should create a new request");
        assert!(req_b.generation > req_a.generation);
        assert!(state.complete(&req_b, None));
        assert_eq!(state.current(), None);
        assert!(state.update(true, Some(1), Some(&snap_b)).is_none());
    }

    #[test]
    fn accent_state_does_not_reuse_identity_across_sessions() {
        let mut state = ArtworkAccentState::default();
        let shared_art: Arc<[u8]> = Arc::from([9_u8, 8, 7, 6]);
        let snap = music_snapshot(Some(Arc::clone(&shared_art)));

        let req1 = state.update(true, Some(10), Some(&snap)).unwrap();
        assert!(state.complete(&req1, Some([30, 180, 90])));
        assert!(state.current().is_some());

        // Switching to a different session with the same Arc starts from white and re-requests.
        let req2 = state
            .update(true, Some(20), Some(&snap))
            .expect("new session should not reuse previous session state");
        assert!(req2.generation > req1.generation);
        assert_eq!(state.current(), None);
        assert!(state.complete(&req2, Some([30, 180, 90])));
        assert!(state.current().is_some());

        // Video with the same artwork clears the accent and does not request.
        let mut video = snap.clone();
        video.is_music = false;
        assert!(state.update(true, Some(20), Some(&video)).is_none());
        assert_eq!(state.current(), None);
    }

    #[test]
    fn accent_state_ignores_late_results_after_replace_disable_and_reenable() {
        let mut state = ArtworkAccentState::default();
        let art_a: Arc<[u8]> = Arc::from([1_u8]);
        let art_b: Arc<[u8]> = Arc::from([2_u8]);
        let art_c: Arc<[u8]> = Arc::from([3_u8]);

        let req_a = state
            .update(
                true,
                Some(1),
                Some(&music_snapshot(Some(Arc::clone(&art_a)))),
            )
            .unwrap();
        let req_b = state
            .update(
                true,
                Some(1),
                Some(&music_snapshot(Some(Arc::clone(&art_b)))),
            )
            .unwrap();
        let req_c = state
            .update(
                true,
                Some(1),
                Some(&music_snapshot(Some(Arc::clone(&art_c)))),
            )
            .unwrap();

        assert!(!state.complete(&req_a, Some([255, 0, 0])));
        assert!(!state.complete(&req_b, Some([0, 255, 0])));
        assert!(state.complete(&req_c, Some([0, 120, 255])));
        assert_eq!(state.current().map(|(_, rgb)| rgb), Some([0, 120, 255]));

        // Disabling clears active accent immediately.
        assert!(
            state
                .update(
                    false,
                    Some(1),
                    Some(&music_snapshot(Some(Arc::clone(&art_c))))
                )
                .is_none()
        );
        assert_eq!(state.current(), None);
        assert!(!state.complete(&req_c, Some([0, 120, 255])));

        // Re-enabling starts a new generation; old C result is rejected.
        let req_c2 = state
            .update(
                true,
                Some(1),
                Some(&music_snapshot(Some(Arc::clone(&art_c)))),
            )
            .expect("re-enabling should request again");
        assert!(req_c2.generation > req_c.generation);
        assert!(!state.complete(&req_c, Some([0, 120, 255])));
        assert_eq!(state.current(), None);
        assert!(state.complete(&req_c2, Some([0, 120, 255])));
        assert_eq!(state.current().map(|(_, rgb)| rgb), Some([0, 120, 255]));
    }

    #[test]
    fn accent_state_falls_back_for_missing_art_and_worker_failure() {
        let mut state = ArtworkAccentState::default();
        let art_a: Arc<[u8]> = Arc::from([10_u8, 20]);
        let art_b: Arc<[u8]> = Arc::from([30_u8, 40]);

        let req_a = state
            .update(
                true,
                Some(7),
                Some(&music_snapshot(Some(Arc::clone(&art_a)))),
            )
            .unwrap();
        assert!(state.complete(&req_a, Some([240, 100, 40])));

        // While B is pending in the same session, A's color is carried as temporary target for B.
        let req_b = state
            .update(
                true,
                Some(7),
                Some(&music_snapshot(Some(Arc::clone(&art_b)))),
            )
            .unwrap();
        let (pending_art, pending_rgb) = state
            .current()
            .expect("same-session pending artwork should preserve previous color");
        assert!(Arc::ptr_eq(pending_art, &art_b));
        assert_eq!(pending_rgb, [240, 100, 40]);

        // Worker failure / neutral artwork clears the carried color to white.
        assert!(state.complete(&req_b, None));
        assert_eq!(state.current(), None);

        // Missing artwork clears active accent and emits no request.
        let req_c = state
            .update(
                true,
                Some(7),
                Some(&music_snapshot(Some(Arc::clone(&art_a)))),
            )
            .unwrap();
        assert!(state.complete(&req_c, Some([240, 100, 40])));
        assert!(
            state
                .update(true, Some(7), Some(&music_snapshot(None)))
                .is_none()
        );
        assert_eq!(state.current(), None);
    }
}
