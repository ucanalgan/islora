//! Maps the startup migration report and config mode to what the user sees (2C-4).

use crate::i18n::tf;
use crate::platform::config_migrate::{FallbackReason, MigrationReport};
use island_core::config_state::RuntimeMode;
use island_core::settings::{HealthState, Language};
use island_core::update::Version;
use island_core::{Activity, Icon, Kind, Millis};

pub(crate) const STARTUP_NOTICE_MS: Millis = 6_000;
const UPDATE_NOTICE_MS: Millis = 6_000;

pub(crate) fn startup_activity(notice: StartupNotice, now: Millis) -> Activity {
    let (title, detail) = notice.text(crate::i18n::current());
    Activity {
        title: title.to_owned(),
        detail: detail.to_owned(),
        icon: Some(Icon::Warning),
        expires_at: Some(now + STARTUP_NOTICE_MS),
        ..Activity::new(Kind::Notification)
    }
}

/// Announces a newer release; a click on it leads to the update button.
pub(crate) fn update_activity(language: Language, version: Version, now: Millis) -> Activity {
    Activity {
        title: tf(
            language,
            "A new version is ready",
            "Yeni s\u{fc}r\u{fc}m haz\u{131}r",
        )
        .to_owned(),
        detail: version.to_string(),
        icon: Some(Icon::Check),
        opens_update: true,
        expires_at: Some(now + UPDATE_NOTICE_MS),
        ..Activity::new(Kind::Notification)
    }
}

/// Says that this copy replaced an older one, which left without a word.
pub(crate) fn updated_activity(language: Language, version: &str, now: Millis) -> Activity {
    Activity {
        title: tf(language, "Islora was updated", "Islora g\u{fc}ncellendi").to_owned(),
        detail: version.to_owned(),
        icon: Some(Icon::Check),
        expires_at: Some(now + UPDATE_NOTICE_MS),
        ..Activity::new(Kind::Notification)
    }
}

/// What a start shows on its own. The island hides when idle, so without this
/// nothing would tell that the app is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartView {
    /// The settings, as on a first run.
    Settings,
    /// The settings where the update was started, and a notice.
    Updated,
    Nothing,
}

/// `args` are those after the exe's own name.
pub(crate) fn start_view(first_run: bool, args: &[String]) -> StartView {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if has("--settings-offscreen") || (first_run && args.is_empty()) {
        StartView::Settings
    } else if has("--after-update") {
        StartView::Updated
    } else {
        StartView::Nothing
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartupNotice {
    MigrationFailed,
    Recovery,
    ReadOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigStatus {
    MigrationFailed,
    Legacy,
    Recovery,
    ReadOnly,
    RestartNeeded,
}

pub(crate) fn startup_notice(
    report: Option<&MigrationReport>,
    mode: &RuntimeMode,
) -> Option<StartupNotice> {
    match (mode, report) {
        (RuntimeMode::ReadOnly, _) => Some(StartupNotice::ReadOnly),
        (RuntimeMode::Recovery, _) => Some(StartupNotice::Recovery),
        (
            RuntimeMode::Normal | RuntimeMode::LegacyCompatible,
            Some(MigrationReport::Fallback(FallbackReason::Failed(_))),
        ) => Some(StartupNotice::MigrationFailed),
        (
            RuntimeMode::Normal | RuntimeMode::LegacyCompatible,
            None
            | Some(MigrationReport::NotNeeded | MigrationReport::Migrated { .. })
            | Some(MigrationReport::Fallback(
                FallbackReason::Busy
                | FallbackReason::Unprepared
                | FallbackReason::Io(_)
                | FallbackReason::SourceChanged
                | FallbackReason::Suppressed
                | FallbackReason::Unpreparable,
            )),
        ) => None,
    }
}

pub(crate) fn status(
    report: Option<&MigrationReport>,
    mode: &RuntimeMode,
    writes_allowed: bool,
) -> Option<ConfigStatus> {
    match (mode, report, writes_allowed) {
        (RuntimeMode::Recovery, _, _) => Some(ConfigStatus::Recovery),
        (RuntimeMode::ReadOnly, _, _) => Some(ConfigStatus::ReadOnly),
        (
            RuntimeMode::LegacyCompatible,
            Some(MigrationReport::Fallback(FallbackReason::Failed(_) | FallbackReason::Suppressed)),
            _,
        ) => Some(ConfigStatus::MigrationFailed),
        (RuntimeMode::LegacyCompatible, _, _) => Some(ConfigStatus::Legacy),
        (RuntimeMode::Normal, _, false) => Some(ConfigStatus::RestartNeeded),
        (RuntimeMode::Normal, _, true) => None,
    }
}

/// What Settings > Güncelleme ve Yedek shows next to "Durum". A store that cannot write
/// right now (`RestartNeeded`) is not read-only: Reload can fix it.
pub(crate) fn health(status: Option<ConfigStatus>, writes_allowed: bool) -> HealthState {
    match status {
        Some(ConfigStatus::Recovery | ConfigStatus::MigrationFailed) => {
            HealthState::RecoveryRequired
        }
        Some(ConfigStatus::ReadOnly) => HealthState::ReadOnly,
        Some(ConfigStatus::RestartNeeded) => HealthState::NotReady,
        Some(ConfigStatus::Legacy) => HealthState::Limited,
        None if writes_allowed => HealthState::Healthy,
        None => HealthState::NotReady,
    }
}

impl StartupNotice {
    pub(crate) fn text(self, language: Language) -> (&'static str, &'static str) {
        match self {
            Self::MigrationFailed => (
                tf(
                    language,
                    "Settings couldn't be moved",
                    "Ayarlar ta\u{15f}\u{131}namad\u{131}",
                ),
                tf(
                    language,
                    "The old settings are used",
                    "Eski ayarlarla devam ediliyor",
                ),
            ),
            Self::Recovery => (
                tf(
                    language,
                    "The settings file needs repair",
                    "Ayar dosyas\u{131} onar\u{131}m bekliyor",
                ),
                tf(
                    language,
                    "Changes are not saved",
                    "De\u{11f}i\u{15f}iklikler kaydedilmiyor",
                ),
            ),
            Self::ReadOnly => (
                tf(language, "Settings are read-only", "Ayarlar salt okunur"),
                tf(
                    language,
                    "The file belongs to a newer version of Islora",
                    "Dosya daha yeni bir Islora s\u{fc}r\u{fc}m\u{fc}ne ait",
                ),
            ),
        }
    }
}
impl ConfigStatus {
    pub(crate) fn lines(self, language: Language) -> (&'static str, &'static str) {
        match self {
            Self::MigrationFailed => (
                tf(
                    language,
                    "Settings couldn't be moved to the new format; your file is unchanged.",
                    "Ayarlar yeni bi\u{e7}ime ta\u{15f}\u{131}namad\u{131}; dosyan\u{131}z de\u{11f}i\u{15f}medi.",
                ),
                tf(
                    language,
                    "Your old settings are in use. If the file changes, the next launch tries again.",
                    "Eski ayarlarla \u{e7}al\u{131}\u{15f}\u{131}l\u{131}yor. Dosya de\u{11f}i\u{15f}irse sonraki a\u{e7}\u{131}l\u{131}\u{15f}ta yeniden denenir.",
                ),
            ),
            Self::Legacy => (
                tf(
                    language,
                    "The settings file is old or faulty; it is used in compatibility mode.",
                    "Ayar dosyas\u{131} eski ya da hatal\u{131}; uyumluluk modunda \u{e7}al\u{131}\u{15f}\u{131}l\u{131}yor.",
                ),
                tf(
                    language,
                    "You can check it with the \"Settings file\" row below.",
                    "Dosyay\u{131} a\u{15f}a\u{11f}\u{131}daki \"Ayar dosyas\u{131}\" sat\u{131}r\u{131}ndan a\u{e7}\u{131}p denetleyebilirsiniz.",
                ),
            ),
            Self::Recovery => (
                tf(
                    language,
                    "The settings file needs repair; changes are not saved.",
                    "Ayar dosyas\u{131} onar\u{131}m bekliyor; de\u{11f}i\u{15f}iklikler kaydedilmiyor.",
                ),
                tf(
                    language,
                    "Correct the file, then try again with 'Reload calendar & settings'.",
                    "Dosyay\u{131} d\u{fc}zeltip 'Takvimi ve ayarlar\u{131} yenile' ile yeniden deneyin.",
                ),
            ),
            Self::ReadOnly => (
                tf(
                    language,
                    "The settings file belongs to a newer version of Islora; it is read-only.",
                    "Ayar dosyas\u{131} daha yeni bir Islora s\u{fc}r\u{fc}m\u{fc}ne ait; salt okunur.",
                ),
                tf(
                    language,
                    "Update Islora to make changes.",
                    "De\u{11f}i\u{15f}iklik yapmak i\u{e7}in Islora'y\u{131} g\u{fc}ncelleyin.",
                ),
            ),
            Self::RestartNeeded => (
                tf(
                    language,
                    "Settings can't be saved right now.",
                    "Ayarlar \u{15f}u anda kaydedilemiyor.",
                ),
                tf(
                    language,
                    "Try again with 'Reload calendar & settings'.",
                    "'Takvimi ve ayarlar\u{131} yenile' ile yeniden deneyin.",
                ),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::config_migrate::FallbackReason;
    use island_core::config_state::{ChangeFingerprint, FailureStage, ProtectedBackupName};
    use std::io::ErrorKind;

    #[test]
    fn startup_activity_is_a_short_warning_notification() {
        for notice in [
            StartupNotice::MigrationFailed,
            StartupNotice::Recovery,
            StartupNotice::ReadOnly,
        ] {
            let (title, detail) = notice.text(crate::i18n::current());
            let activity = startup_activity(notice, 1_000);
            assert_eq!(activity.kind, island_core::Kind::Notification);
            assert_eq!(activity.icon, Some(island_core::Icon::Warning));
            assert_eq!(activity.title, title);
            assert_eq!(activity.detail, detail);
            assert_eq!(activity.expires_at, Some(7_000));
        }
    }

    #[test]
    fn the_update_notice_names_the_version_and_opens_the_update_page() {
        let version = Version::parse("1.2.0").unwrap();
        for (language, title) in [
            (Language::English, "A new version is ready"),
            (Language::Turkish, "Yeni s\u{fc}r\u{fc}m haz\u{131}r"),
        ] {
            let activity = update_activity(language, version, 1_000);
            assert_eq!(activity.title, title);
            assert_eq!(activity.detail, "1.2.0");
            assert_eq!(activity.kind, Kind::Notification);
            assert_eq!(activity.expires_at, Some(7_000));
            assert!(activity.opens_update);
        }
    }

    #[test]
    fn a_start_after_an_update_shows_itself() {
        let args = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        let updated = args(&["--after-update", "4242"]);
        assert_eq!(start_view(false, &updated), StartView::Updated);
        assert_eq!(start_view(true, &updated), StartView::Updated);
        assert_eq!(start_view(false, &[]), StartView::Nothing);
        assert_eq!(start_view(true, &[]), StartView::Settings);
        assert_eq!(start_view(true, &args(&["--demo"])), StartView::Nothing);
        let hidden = args(&["--settings-offscreen", "--after-update", "4242"]);
        assert_eq!(start_view(false, &hidden), StartView::Settings);
    }

    #[test]
    fn the_updated_notice_names_the_new_version() {
        for (language, title) in [
            (Language::English, "Islora was updated"),
            (Language::Turkish, "Islora g\u{fc}ncellendi"),
        ] {
            let activity = updated_activity(language, "1.2.1", 1_000);
            assert_eq!(activity.title, title);
            assert_eq!(activity.detail, "1.2.1");
            assert_eq!(activity.expires_at, Some(7_000));
            assert!(!activity.opens_update);
        }
    }

    #[test]
    fn startup_notice_ms_is_six_seconds() {
        assert_eq!(STARTUP_NOTICE_MS, 6_000);
    }

    fn reports() -> Vec<Option<MigrationReport>> {
        use FallbackReason::*;
        vec![
            None,
            Some(MigrationReport::NotNeeded),
            Some(MigrationReport::Migrated {
                backup: ProtectedBackupName::new(1, 3, ChangeFingerprint::from_value(1)).unwrap(),
            }),
            Some(MigrationReport::Fallback(Busy)),
            Some(MigrationReport::Fallback(Unprepared)),
            Some(MigrationReport::Fallback(Io(ErrorKind::NotFound))),
            Some(MigrationReport::Fallback(SourceChanged)),
            Some(MigrationReport::Fallback(Suppressed)),
            Some(MigrationReport::Fallback(Unpreparable)),
            Some(MigrationReport::Fallback(Failed(FailureStage::Backup))),
            Some(MigrationReport::Fallback(Failed(FailureStage::Commit))),
            Some(MigrationReport::Fallback(Failed(FailureStage::Verify))),
        ]
    }

    fn modes() -> [RuntimeMode; 4] {
        [
            RuntimeMode::Normal,
            RuntimeMode::ReadOnly,
            RuntimeMode::LegacyCompatible,
            RuntimeMode::Recovery,
        ]
    }

    #[test]
    fn startup_notice_table() {
        let none = None;
        let not_needed = Some(MigrationReport::NotNeeded);
        let migrated = Some(MigrationReport::Migrated {
            backup: ProtectedBackupName::new(1, 3, ChangeFingerprint::from_value(1)).unwrap(),
        });
        let busy = Some(MigrationReport::Fallback(FallbackReason::Busy));
        let unprepared = Some(MigrationReport::Fallback(FallbackReason::Unprepared));
        let io = Some(MigrationReport::Fallback(FallbackReason::Io(
            ErrorKind::NotFound,
        )));
        let source_changed = Some(MigrationReport::Fallback(FallbackReason::SourceChanged));
        let suppressed = Some(MigrationReport::Fallback(FallbackReason::Suppressed));
        let unpreparable = Some(MigrationReport::Fallback(FallbackReason::Unpreparable));
        let failed_backup = Some(MigrationReport::Fallback(FallbackReason::Failed(
            FailureStage::Backup,
        )));
        let failed_commit = Some(MigrationReport::Fallback(FallbackReason::Failed(
            FailureStage::Commit,
        )));
        let failed_verify = Some(MigrationReport::Fallback(FallbackReason::Failed(
            FailureStage::Verify,
        )));
        #[rustfmt::skip]
        let table = [
            (RuntimeMode::Normal, &none, None),
            (RuntimeMode::Normal, &not_needed, None),
            (RuntimeMode::Normal, &migrated, None),
            (RuntimeMode::Normal, &busy, None),
            (RuntimeMode::Normal, &unprepared, None),
            (RuntimeMode::Normal, &io, None),
            (RuntimeMode::Normal, &source_changed, None),
            (RuntimeMode::Normal, &suppressed, None),
            (RuntimeMode::Normal, &unpreparable, None),
            (RuntimeMode::Normal, &failed_backup, Some(StartupNotice::MigrationFailed)),
            (RuntimeMode::Normal, &failed_commit, Some(StartupNotice::MigrationFailed)),
            (RuntimeMode::Normal, &failed_verify, Some(StartupNotice::MigrationFailed)),
            (RuntimeMode::ReadOnly, &none, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &not_needed, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &migrated, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &busy, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &unprepared, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &io, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &source_changed, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &suppressed, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &unpreparable, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_backup, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_commit, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_verify, Some(StartupNotice::ReadOnly)),
            (RuntimeMode::LegacyCompatible, &none, None),
            (RuntimeMode::LegacyCompatible, &not_needed, None),
            (RuntimeMode::LegacyCompatible, &migrated, None),
            (RuntimeMode::LegacyCompatible, &busy, None),
            (RuntimeMode::LegacyCompatible, &unprepared, None),
            (RuntimeMode::LegacyCompatible, &io, None),
            (RuntimeMode::LegacyCompatible, &source_changed, None),
            (RuntimeMode::LegacyCompatible, &suppressed, None),
            (RuntimeMode::LegacyCompatible, &unpreparable, None),
            (RuntimeMode::LegacyCompatible, &failed_backup, Some(StartupNotice::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_commit, Some(StartupNotice::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_verify, Some(StartupNotice::MigrationFailed)),
            (RuntimeMode::Recovery, &none, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &not_needed, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &migrated, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &busy, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &unprepared, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &io, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &source_changed, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &suppressed, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &unpreparable, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &failed_backup, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &failed_commit, Some(StartupNotice::Recovery)),
            (RuntimeMode::Recovery, &failed_verify, Some(StartupNotice::Recovery)),
        ];
        assert_eq!(table.len(), modes().len() * reports().len());
        for mode in modes() {
            for report in reports() {
                assert_eq!(
                    table
                        .iter()
                        .filter(|(m, r, _)| m == &mode && *r == &report)
                        .count(),
                    1
                );
            }
        }
        for (mode, report, expected) in table {
            assert_eq!(
                startup_notice(report.as_ref(), &mode),
                expected,
                "{mode:?} {report:?}"
            );
        }
    }

    #[test]
    fn health_table() {
        let table = [
            (None, true, HealthState::Healthy),
            (None, false, HealthState::NotReady),
            (Some(ConfigStatus::Legacy), true, HealthState::Limited),
            (Some(ConfigStatus::ReadOnly), false, HealthState::ReadOnly),
            (
                Some(ConfigStatus::RestartNeeded),
                false,
                HealthState::NotReady,
            ),
            (
                Some(ConfigStatus::Recovery),
                false,
                HealthState::RecoveryRequired,
            ),
            (
                Some(ConfigStatus::MigrationFailed),
                true,
                HealthState::RecoveryRequired,
            ),
        ];
        for (status, writes, expected) in table {
            assert_eq!(health(status, writes), expected, "{status:?} {writes}");
        }
    }

    #[test]
    fn status_table() {
        let none = None;
        let not_needed = Some(MigrationReport::NotNeeded);
        let migrated = Some(MigrationReport::Migrated {
            backup: ProtectedBackupName::new(1, 3, ChangeFingerprint::from_value(1)).unwrap(),
        });
        let busy = Some(MigrationReport::Fallback(FallbackReason::Busy));
        let unprepared = Some(MigrationReport::Fallback(FallbackReason::Unprepared));
        let io = Some(MigrationReport::Fallback(FallbackReason::Io(
            ErrorKind::NotFound,
        )));
        let source_changed = Some(MigrationReport::Fallback(FallbackReason::SourceChanged));
        let suppressed = Some(MigrationReport::Fallback(FallbackReason::Suppressed));
        let unpreparable = Some(MigrationReport::Fallback(FallbackReason::Unpreparable));
        let failed_backup = Some(MigrationReport::Fallback(FallbackReason::Failed(
            FailureStage::Backup,
        )));
        let failed_commit = Some(MigrationReport::Fallback(FallbackReason::Failed(
            FailureStage::Commit,
        )));
        let failed_verify = Some(MigrationReport::Fallback(FallbackReason::Failed(
            FailureStage::Verify,
        )));
        #[rustfmt::skip]
        let table = [
            (RuntimeMode::Normal, &none, true, None),
            (RuntimeMode::Normal, &none, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &not_needed, true, None),
            (RuntimeMode::Normal, &not_needed, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &migrated, true, None),
            (RuntimeMode::Normal, &migrated, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &busy, true, None),
            (RuntimeMode::Normal, &busy, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &unprepared, true, None),
            (RuntimeMode::Normal, &unprepared, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &io, true, None),
            (RuntimeMode::Normal, &io, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &source_changed, true, None),
            (RuntimeMode::Normal, &source_changed, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &suppressed, true, None),
            (RuntimeMode::Normal, &suppressed, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &unpreparable, true, None),
            (RuntimeMode::Normal, &unpreparable, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &failed_backup, true, None),
            (RuntimeMode::Normal, &failed_backup, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &failed_commit, true, None),
            (RuntimeMode::Normal, &failed_commit, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::Normal, &failed_verify, true, None),
            (RuntimeMode::Normal, &failed_verify, false, Some(ConfigStatus::RestartNeeded)),
            (RuntimeMode::ReadOnly, &none, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &none, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &not_needed, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &not_needed, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &migrated, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &migrated, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &busy, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &busy, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &unprepared, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &unprepared, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &io, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &io, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &source_changed, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &source_changed, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &suppressed, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &suppressed, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &unpreparable, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &unpreparable, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_backup, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_backup, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_commit, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_commit, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_verify, true, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::ReadOnly, &failed_verify, false, Some(ConfigStatus::ReadOnly)),
            (RuntimeMode::LegacyCompatible, &none, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &none, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &not_needed, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &not_needed, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &migrated, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &migrated, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &busy, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &busy, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &unprepared, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &unprepared, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &io, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &io, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &source_changed, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &source_changed, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &suppressed, true, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &suppressed, false, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &unpreparable, true, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &unpreparable, false, Some(ConfigStatus::Legacy)),
            (RuntimeMode::LegacyCompatible, &failed_backup, true, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_backup, false, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_commit, true, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_commit, false, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_verify, true, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::LegacyCompatible, &failed_verify, false, Some(ConfigStatus::MigrationFailed)),
            (RuntimeMode::Recovery, &none, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &none, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &not_needed, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &not_needed, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &migrated, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &migrated, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &busy, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &busy, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &unprepared, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &unprepared, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &io, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &io, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &source_changed, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &source_changed, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &suppressed, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &suppressed, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &unpreparable, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &unpreparable, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &failed_backup, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &failed_backup, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &failed_commit, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &failed_commit, false, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &failed_verify, true, Some(ConfigStatus::Recovery)),
            (RuntimeMode::Recovery, &failed_verify, false, Some(ConfigStatus::Recovery)),
        ];
        assert_eq!(table.len(), modes().len() * reports().len() * 2);
        for mode in modes() {
            for report in reports() {
                for writes in [true, false] {
                    assert_eq!(
                        table
                            .iter()
                            .filter(|(m, r, w, _)| m == &mode && *r == &report && *w == writes)
                            .count(),
                        1
                    );
                }
            }
        }
        for (mode, report, writes, expected) in table {
            assert_eq!(
                status(report.as_ref(), &mode, writes),
                expected,
                "{mode:?} {report:?} {writes}"
            );
        }
    }

    #[test]
    fn success_and_transient_fallbacks_never_notify() {
        let reports = [
            Some(MigrationReport::Migrated {
                backup: ProtectedBackupName::new(1, 3, ChangeFingerprint::from_value(1)).unwrap(),
            }),
            Some(MigrationReport::Fallback(FallbackReason::Suppressed)),
            Some(MigrationReport::Fallback(FallbackReason::Busy)),
            Some(MigrationReport::Fallback(FallbackReason::SourceChanged)),
            Some(MigrationReport::Fallback(FallbackReason::Io(
                ErrorKind::NotFound,
            ))),
        ];
        for mode in [RuntimeMode::Normal, RuntimeMode::LegacyCompatible] {
            for report in &reports {
                assert_eq!(startup_notice(report.as_ref(), &mode), None);
            }
        }
    }

    #[test]
    fn texts_are_short_and_value_free() {
        let notices = [
            StartupNotice::MigrationFailed,
            StartupNotice::Recovery,
            StartupNotice::ReadOnly,
        ];
        let statuses = [
            ConfigStatus::MigrationFailed,
            ConfigStatus::Legacy,
            ConfigStatus::Recovery,
            ConfigStatus::ReadOnly,
            ConfigStatus::RestartNeeded,
        ];
        let texts = [Language::English, Language::Turkish]
            .into_iter()
            .flat_map(|language| {
                let notices = notices.iter().map(move |notice| notice.text(language));
                notices.chain(statuses.iter().map(move |status| status.lines(language)))
            });
        for (a, b) in texts {
            for line in [a, b] {
                assert!(!line.is_empty());
                assert!(
                    line.chars().count() <= 80,
                    "{}: {line}",
                    line.chars().count()
                );
                assert!(!line.chars().any(|c| c.is_ascii_digit()));
                assert!(
                    !line.contains("config.toml")
                        && !line.contains('\\')
                        && !line.contains(".toml")
                        && !line.contains(".bak")
                );
            }
        }
    }

    #[test]
    fn reload_texts_name_the_reload_action() {
        for status in [ConfigStatus::Recovery, ConfigStatus::RestartNeeded] {
            let english = status.lines(Language::English).1;
            assert!(english.contains("'Reload calendar & settings'"));
            let line = status.lines(Language::Turkish).1;
            assert!(line.contains("'Takvimi ve ayarlar\u{131} yenile'"));
            assert!(!line.contains("yeniden ba\u{15f}lat"));
        }
    }

    #[test]
    fn texts_decode_exactly() {
        assert_eq!(
            StartupNotice::MigrationFailed.text(Language::Turkish),
            (
                "Ayarlar ta\u{15f}\u{131}namad\u{131}",
                "Eski ayarlarla devam ediliyor"
            )
        );
        assert_eq!(
            StartupNotice::Recovery.text(Language::Turkish),
            (
                "Ayar dosyas\u{131} onar\u{131}m bekliyor",
                "De\u{11f}i\u{15f}iklikler kaydedilmiyor"
            )
        );
        assert_eq!(
            StartupNotice::ReadOnly.text(Language::Turkish),
            (
                "Ayarlar salt okunur",
                "Dosya daha yeni bir Islora s\u{fc}r\u{fc}m\u{fc}ne ait"
            )
        );
        assert_eq!(
            ConfigStatus::MigrationFailed.lines(Language::Turkish),
            (
                "Ayarlar yeni bi\u{e7}ime ta\u{15f}\u{131}namad\u{131}; dosyan\u{131}z de\u{11f}i\u{15f}medi.",
                "Eski ayarlarla \u{e7}al\u{131}\u{15f}\u{131}l\u{131}yor. Dosya de\u{11f}i\u{15f}irse sonraki a\u{e7}\u{131}l\u{131}\u{15f}ta yeniden denenir."
            )
        );
        assert_eq!(
            ConfigStatus::Legacy.lines(Language::Turkish),
            (
                "Ayar dosyas\u{131} eski ya da hatal\u{131}; uyumluluk modunda \u{e7}al\u{131}\u{15f}\u{131}l\u{131}yor.",
                "Dosyay\u{131} a\u{15f}a\u{11f}\u{131}daki \"Ayar dosyas\u{131}\" sat\u{131}r\u{131}ndan a\u{e7}\u{131}p denetleyebilirsiniz."
            )
        );
        assert_eq!(
            ConfigStatus::Recovery.lines(Language::Turkish),
            (
                "Ayar dosyas\u{131} onar\u{131}m bekliyor; de\u{11f}i\u{15f}iklikler kaydedilmiyor.",
                "Dosyay\u{131} d\u{fc}zeltip 'Takvimi ve ayarlar\u{131} yenile' ile yeniden deneyin."
            )
        );
        assert_eq!(
            ConfigStatus::ReadOnly.lines(Language::Turkish),
            (
                "Ayar dosyas\u{131} daha yeni bir Islora s\u{fc}r\u{fc}m\u{fc}ne ait; salt okunur.",
                "De\u{11f}i\u{15f}iklik yapmak i\u{e7}in Islora'y\u{131} g\u{fc}ncelleyin."
            )
        );
        assert_eq!(
            ConfigStatus::RestartNeeded.lines(Language::Turkish),
            (
                "Ayarlar \u{15f}u anda kaydedilemiyor.",
                "'Takvimi ve ayarlar\u{131} yenile' ile yeniden deneyin."
            )
        );
    }
}
