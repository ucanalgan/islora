//! Which changes of the clipboard the island tells about. A screenshot changes
//! the clipboard too, and its own notice already stands for that.

use crate::Millis;

/// Apps often write the clipboard several times for one copy.
const REPEAT_MS: Millis = 800;
/// A screenshot lands on the clipboard too, around when its file appears.
const SCREENSHOT_MS: Millis = 3_000;
/// How long after its shortcut a screen clip may land on the clipboard: the
/// user still has to choose what to clip.
const CLIP_WAIT_MS: Millis = 60_000;
/// Until when a change after that shortcut may still belong to a copy made
/// just before it.
const LATE_WRITE_MS: Millis = 400;
/// How late the file of a clip that was told about already may come.
const LATE_FILE_MS: Millis = 15_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyNotice {
    Show,
    /// A screen clip, whose file may still come with a notice of its own.
    AwaitClip,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyKind {
    Picture,
    Text,
    File,
}

#[derive(Default)]
pub struct Copies {
    /// Until when further changes belong to the last copy.
    repeat_until: Millis,
    /// Until when a picture belongs to the last screenshot.
    screenshot_until: Millis,
    /// Until when a picture counts as a screen clip.
    clip_until: Millis,
    last: Option<CopyKind>,
    /// A screenshot was saved after the last copy.
    screenshot_since: bool,
    /// The clip told about without its file: from when on its notice is gone,
    /// and until when the file may still come.
    told: Option<(Millis, Millis)>,
}

impl Copies {
    /// The shortcut for a screen clip was pressed.
    pub fn clip_started(&mut self, now: Millis) {
        self.clip_until = now + CLIP_WAIT_MS;
        self.told = None;
    }

    /// The file of a screenshot or a screen clip appeared.
    /// Returns whether to tell about it.
    pub fn screenshot_saved(&mut self, now: Millis) -> bool {
        self.screenshot_until = now + SCREENSHOT_MS;
        self.clip_until = 0;
        self.screenshot_since = true;
        // While that notice is on screen, the one of the file replaces it.
        !self
            .told
            .take()
            .is_some_and(|(gone, late)| (gone..late).contains(&now))
    }

    /// The island told about a clip, as no file came in time. That notice is
    /// on screen until `until`.
    pub fn clip_told(&mut self, now: Millis, until: Millis) {
        self.told = Some((until, now + LATE_FILE_MS));
    }

    /// The clipboard changed.
    pub fn copied(&mut self, kind: CopyKind, now: Millis) -> CopyNotice {
        let picture = kind == CopyKind::Picture;
        if picture && now < self.screenshot_until {
            return CopyNotice::Silent;
        }
        // A clip is no repeat of what was copied just before it.
        let clip = picture && now < self.clip_until;
        let another = self.screenshot_since && self.last != Some(kind);
        if now < self.repeat_until && !clip && !another {
            if !picture && now + CLIP_WAIT_MS >= self.clip_until + LATE_WRITE_MS {
                self.clip_until = 0;
            }
            return CopyNotice::Silent;
        }
        self.last = Some(kind);
        self.screenshot_since = false;
        self.repeat_until = now + REPEAT_MS;
        // Copying something else means that the clip was given up.
        self.clip_until = 0;
        if clip {
            CopyNotice::AwaitClip
        } else {
            CopyNotice::Show
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CopyKind::{File as FILE, Picture as PICTURE, Text as TEXT};
    use super::CopyNotice::*;
    use super::*;

    #[test]
    fn one_copy_written_several_times_shows_once() {
        let mut copies = Copies::default();
        assert_eq!(copies.copied(TEXT, 1_000), Show);
        assert_eq!(copies.copied(TEXT, 1_100), Silent);
        assert_eq!(copies.copied(PICTURE, 1_200), Silent);
        assert_eq!(copies.copied(TEXT, 1_800), Show);
    }

    #[test]
    fn a_screenshot_silences_its_own_picture() {
        let mut copies = Copies::default();
        copies.screenshot_saved(1_000);
        assert_eq!(copies.copied(PICTURE, 1_500), Silent);
        assert_eq!(copies.copied(PICTURE, 2_500), Silent);
        assert_eq!(copies.copied(PICTURE, 4_000), Show);
    }

    #[test]
    fn text_copied_right_after_a_screenshot_shows() {
        let mut copies = Copies::default();
        copies.screenshot_saved(1_000);
        assert_eq!(copies.copied(PICTURE, 1_100), Silent);
        assert_eq!(copies.copied(TEXT, 1_600), Show);
        assert_eq!(copies.copied(TEXT, 1_700), Silent);
    }

    #[test]
    fn a_clip_right_after_a_text_copy_is_still_a_clip() {
        let mut copies = Copies::default();
        assert_eq!(copies.copied(TEXT, 1_000), Show);
        copies.clip_started(1_100);
        assert_eq!(copies.copied(PICTURE, 1_600), AwaitClip);
        assert_eq!(copies.copied(PICTURE, 1_700), Silent);
    }

    #[test]
    fn a_clip_counts_once_and_only_for_a_while() {
        let mut copies = Copies::default();
        copies.clip_started(1_000);
        assert_eq!(copies.copied(PICTURE, 5_000), AwaitClip);
        assert_eq!(copies.copied(PICTURE, 10_000), Show);
        copies.clip_started(20_000);
        assert_eq!(copies.copied(PICTURE, 80_000), Show);
    }

    #[test]
    fn a_clip_is_over_once_its_file_was_saved() {
        let mut copies = Copies::default();
        copies.clip_started(1_000);
        copies.screenshot_saved(5_000);
        assert_eq!(copies.copied(PICTURE, 5_200), Silent);
        assert_eq!(copies.copied(PICTURE, 20_000), Show);
    }

    #[test]
    fn copying_text_means_the_clip_was_given_up() {
        let mut copies = Copies::default();
        copies.clip_started(1_000);
        assert_eq!(copies.copied(TEXT, 10_000), Show);
        assert_eq!(copies.copied(PICTURE, 20_000), Show);
    }

    #[test]
    fn a_late_file_of_a_clip_takes_its_notice_over_but_brings_no_second_one() {
        let clip = || {
            let mut copies = Copies::default();
            copies.clip_started(1_000);
            assert_eq!(copies.copied(PICTURE, 3_000), AwaitClip);
            copies.clip_told(4_200, 9_200);
            copies
        };
        // Still on screen: the file's notice replaces it.
        assert!(clip().screenshot_saved(6_000));
        // Gone: the clip was told already.
        assert!(!clip().screenshot_saved(9_500));
        // Much later, or after the shortcut again, it is another screenshot.
        assert!(clip().screenshot_saved(30_000));
        let mut copies = clip();
        copies.clip_started(9_300);
        assert!(copies.screenshot_saved(9_500));
        // One clip has one file.
        let mut copies = clip();
        assert!(!copies.screenshot_saved(9_500));
        assert!(copies.screenshot_saved(9_900));
    }

    #[test]
    fn another_copy_soon_after_the_shortcut_gives_up_the_clip() {
        let mut copies = Copies::default();
        assert_eq!(copies.copied(TEXT, 1_000), Show);
        copies.clip_started(1_100);
        assert_eq!(copies.copied(TEXT, 1_700), Silent);
        assert_eq!(copies.copied(PICTURE, 9_000), Show);
    }

    #[test]
    fn something_else_copied_after_a_screenshot_is_no_repeat() {
        let mut copies = Copies::default();
        assert_eq!(copies.copied(TEXT, 1_000), Show);
        assert!(copies.screenshot_saved(1_200));
        // The text written once more, then a file.
        assert_eq!(copies.copied(TEXT, 1_300), Silent);
        assert_eq!(copies.copied(FILE, 1_600), Show);
    }

    #[test]
    fn a_late_write_of_an_earlier_copy_does_not_give_up_the_clip() {
        let mut copies = Copies::default();
        assert_eq!(copies.copied(TEXT, 1_000), Show);
        copies.clip_started(1_100);
        assert_eq!(copies.copied(TEXT, 1_200), Silent);
        assert_eq!(copies.copied(PICTURE, 9_000), AwaitClip);
    }
}
