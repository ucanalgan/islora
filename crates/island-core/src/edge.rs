//! The strip along the top edge that opens the island when the pointer rests
//! on it. It has to let clicks through, as the top row of pixels also belongs
//! to the tabs and buttons of a maximized window. A window that lets clicks
//! through hears nothing of the pointer, so once the pointer arrives the app
//! looks where it is every `EDGE_LOOK_MS`, only until it leaves, and seldom
//! while it stays put.

/// The wait between looks while the pointer is on the strip.
pub const EDGE_LOOK_MS: u32 = 60;
/// The wait between looks at a pointer that was left on the strip.
pub const EDGE_PARKED_MS: u32 = 500;
/// Looks without movement before the island opens, so that passing over the
/// strip to reach a browser tab does not open anything.
const REST_LOOKS: u32 = 2;
/// Looks without movement before looking less often, about five seconds.
const PARKED_LOOKS: u32 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeStep {
    /// Look again.
    Wait,
    /// Look again, but not soon.
    Park,
    /// Open the island, and look again.
    Open,
    /// Stop looking and let the strip hear the pointer again.
    Stop,
}

#[derive(Default)]
pub struct EdgeStrip {
    last: Option<(i32, i32)>,
    still: u32,
    /// The island was opened, or the click went to what is below.
    done: bool,
}

impl EdgeStrip {
    /// The strip heard the pointer. Returns whether to start looking, which is
    /// not so for what it heard just before it let the pointer through.
    pub fn heard(&mut self, at: (i32, i32)) -> bool {
        if self.last.is_some() {
            return false;
        }
        self.last = Some(at);
        true
    }

    /// One look at the pointer: where it is on the strip, or `None` once it has
    /// left, and whether a button is or was pressed since the last look.
    pub fn look(&mut self, at: Option<(i32, i32)>, pressed: bool) -> EdgeStep {
        if at.is_none() {
            *self = Self::default();
            return EdgeStep::Stop;
        }
        self.still = if at == self.last {
            self.still.saturating_add(1)
        } else {
            0
        };
        self.last = at;
        self.done |= pressed;
        if !self.done && self.still >= REST_LOOKS {
            self.done = true;
            return EdgeStep::Open;
        }
        if self.still >= PARKED_LOOKS {
            return EdgeStep::Park;
        }
        EdgeStep::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAB: Option<(i32, i32)> = Some((900, 0));

    fn arrived() -> EdgeStrip {
        let mut strip = EdgeStrip::default();
        assert!(strip.heard((900, 0)));
        strip
    }

    #[test]
    fn a_resting_pointer_opens_the_island_once() {
        let mut strip = arrived();
        assert_eq!(strip.look(TAB, false), EdgeStep::Wait);
        assert_eq!(strip.look(TAB, false), EdgeStep::Open);
        assert_eq!(strip.look(TAB, false), EdgeStep::Wait);
    }

    #[test]
    fn passing_along_the_edge_opens_nothing() {
        let mut strip = arrived();
        for x in 901..920 {
            assert_eq!(strip.look(Some((x, 0)), false), EdgeStep::Wait);
        }
        assert_eq!(strip.look(None, false), EdgeStep::Stop);
    }

    #[test]
    fn a_click_on_what_is_below_keeps_the_island_closed() {
        let mut strip = arrived();
        assert_eq!(strip.look(TAB, true), EdgeStep::Wait);
        for _ in 0..10 {
            assert_eq!(strip.look(TAB, false), EdgeStep::Wait);
        }
    }

    #[test]
    fn coming_back_after_leaving_starts_over() {
        let mut strip = arrived();
        strip.look(TAB, true);
        assert_eq!(strip.look(None, false), EdgeStep::Stop);
        assert!(strip.heard((900, 0)));
        strip.look(TAB, false);
        assert_eq!(strip.look(TAB, false), EdgeStep::Open);
    }

    #[test]
    fn a_parked_pointer_is_looked_at_less_often() {
        let mut strip = arrived();
        let looks = (0..1_000)
            .position(|_| strip.look(TAB, false) == EdgeStep::Park)
            .expect("parks");
        assert!(looks as u32 * EDGE_LOOK_MS <= 5_000);
        assert_eq!(strip.look(TAB, false), EdgeStep::Park);
        assert_eq!(strip.look(Some((901, 0)), false), EdgeStep::Wait);
    }

    #[test]
    fn a_click_counts_until_the_pointer_leaves_however_long_it_stays() {
        let mut strip = arrived();
        strip.look(TAB, true);
        for _ in 0..1_000 {
            assert_ne!(strip.look(TAB, false), EdgeStep::Open);
        }
        for _ in 0..10 {
            assert_eq!(strip.look(Some((901, 0)), false), EdgeStep::Wait);
        }
    }

    #[test]
    fn what_is_heard_while_looking_changes_nothing() {
        let mut strip = arrived();
        strip.look(TAB, true);
        assert!(!strip.heard((905, 0)));
        for _ in 0..10 {
            assert_eq!(strip.look(TAB, false), EdgeStep::Wait);
        }
    }
}
