//! USB drives coming and going. Windows tells every top-level window by itself,
//! so nothing runs here until one does.

use std::collections::{HashMap, HashSet};

use island_core::Indicator;
use island_core::indicator::drive_letters;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::UI::WindowsAndMessaging::{
    DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_VOLUME, DBTF_NET, DEV_BROADCAST_HDR,
    DEV_BROADCAST_VOLUME,
};
use windows::core::HSTRING;

const DRIVE_REMOVABLE: u32 = 2;
/// External disks count as fixed, but only new ones ever arrive.
const DRIVE_FIXED: u32 = 3;
const DRIVE_CDROM: u32 = 5;

/// A removed drive can no longer be asked its name, so it is kept from before.
#[derive(Default)]
pub struct Drives {
    names: HashMap<char, String>,
    /// Discs and the like, which say nothing when they come, nor when they go.
    others: HashSet<char>,
}

impl Drives {
    pub fn new() -> Self {
        let letters = drive_letters(unsafe { GetLogicalDrives() });
        Self {
            others: letters
                .into_iter()
                .filter(|&letter| !is_told(drive_kind(letter)))
                .collect(),
            ..Self::default()
        }
    }

    /// Decodes `WM_DEVICECHANGE`, which Windows also sends for much else.
    pub fn changed(&mut self, wparam: WPARAM, lparam: LPARAM) -> Vec<Indicator> {
        let event = wparam.0 as u32;
        let arrived = event == DBT_DEVICEARRIVAL;
        if !arrived && event != DBT_DEVICEREMOVECOMPLETE {
            return Vec::new();
        }
        let is_volume = unsafe { (lparam.0 as *const DEV_BROADCAST_HDR).as_ref() }
            .is_some_and(|header| header.dbch_devicetype == DBT_DEVTYP_VOLUME);
        if !is_volume {
            return Vec::new();
        }
        let volume = unsafe { &*(lparam.0 as *const DEV_BROADCAST_VOLUME) };
        if volume.dbcv_flags.0 & DBTF_NET.0 != 0 {
            return Vec::new();
        }
        let letters = drive_letters(volume.dbcv_unitmask);
        letters
            .into_iter()
            .filter_map(|letter| self.drive_changed(letter, arrived, drive_kind(letter)))
            .collect()
    }

    fn drive_changed(&mut self, letter: char, arrived: bool, kind: u32) -> Option<Indicator> {
        if !arrived {
            if self.others.remove(&letter) {
                // A disc drive stays, and has the next disc to tell of.
                if kind == DRIVE_CDROM {
                    self.others.insert(letter);
                }
                return None;
            }
            let name = self
                .names
                .remove(&letter)
                .unwrap_or_else(|| format!("{letter}:"));
            return Some(Indicator::Usb { added: false, name });
        }
        if !is_told(kind) {
            self.others.insert(letter);
            return None;
        }
        self.others.remove(&letter);
        let name = drive_name(&root(letter), letter);
        self.names.insert(letter, name.clone());
        Some(Indicator::Usb { added: true, name })
    }
}

fn root(letter: char) -> HSTRING {
    HSTRING::from(format!("{letter}:\\"))
}

fn drive_kind(letter: char) -> u32 {
    unsafe { GetDriveTypeW(&root(letter)) }
}

fn is_told(kind: u32) -> bool {
    matches!(kind, DRIVE_REMOVABLE | DRIVE_FIXED)
}

fn drive_name(root: &HSTRING, letter: char) -> String {
    let mut label = [0_u16; 64];
    let read = unsafe { GetVolumeInformationW(root, Some(&mut label), None, None, None, None) };
    let length = label
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(label.len());
    if read.is_err() || length == 0 {
        return format!("{letter}:");
    }
    format!("{} ({letter}:)", String::from_utf16_lossy(&label[..length]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `GetDriveTypeW` says of a letter that is gone.
    const DRIVE_GONE: u32 = 1;

    #[test]
    fn only_drives_that_were_told_of_are_told_gone() {
        let gone = |name: &str| {
            Some(Indicator::Usb {
                added: false,
                name: name.into(),
            })
        };
        let mut drives = Drives::default();
        // A mounted disc image, and a disc in a drive that stays.
        for after in [DRIVE_GONE, DRIVE_CDROM] {
            assert_eq!(drives.drive_changed('Q', true, DRIVE_CDROM), None);
            assert_eq!(drives.drive_changed('Q', false, after), None);
        }
        // A stick that was there before the app has no name, but is told of.
        assert_eq!(drives.drive_changed('E', false, DRIVE_GONE), gone("E:"));
        drives.names.insert('E', "SANDISK (E:)".into());
        assert_eq!(
            drives.drive_changed('E', false, DRIVE_GONE),
            gone("SANDISK (E:)")
        );
    }
}
