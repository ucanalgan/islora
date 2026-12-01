//! One-shot radio status reads and inline WinRT toggles for Quick Controls.

use island_core::quick_controls::RadioState as ShownState;
use std::sync::mpsc::{self, Receiver, Sender};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const MSG_QUICK_RADIOS: u32 = WM_APP + 26;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioTarget {
    Wifi,
    Bluetooth,
}

pub enum RadioUpdate {
    States(ShownState, ShownState),
    FallbackSettings(RadioTarget),
}

pub struct QuickRadios {
    window: isize,
    sender: Sender<RadioUpdate>,
    updates: Receiver<RadioUpdate>,
}

impl QuickRadios {
    pub fn new(hwnd: HWND) -> Self {
        let (sender, updates) = mpsc::channel();
        Self {
            window: hwnd.0 as isize,
            sender,
            updates,
        }
    }

    pub fn refresh(&self) {
        let sender = self.sender.clone();
        let window = self.window;
        if let Err(error) = std::thread::Builder::new()
            .name("quick-radios".into())
            .spawn(move || {
                // SAFETY: Standard WinRT MTA initialization for this worker thread.
                let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                let (wifi, bluetooth) = read_states();
                notify(window, &sender, RadioUpdate::States(wifi, bluetooth));
            })
        {
            eprintln!("radio status worker failed: {error}");
        }
    }

    /// Toggles the requested radio inline via WinRT. Falls back to opening
    /// Windows Settings if radio access is denied or no matching radio exists.
    pub fn toggle(&self, target: RadioTarget) {
        let sender = self.sender.clone();
        let window = self.window;
        if let Err(error) = std::thread::Builder::new()
            .name("quick-radios-toggle".into())
            .spawn(move || {
                // SAFETY: Standard WinRT MTA initialization for this worker thread.
                let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                if !toggle_radio(target) {
                    notify(window, &sender, RadioUpdate::FallbackSettings(target));
                    return;
                }
                let (wifi, bluetooth) = read_states();
                notify(window, &sender, RadioUpdate::States(wifi, bluetooth));
            })
        {
            eprintln!("radio toggle worker failed: {error}");
            notify(window, &self.sender, RadioUpdate::FallbackSettings(target));
        }
    }

    pub fn drain(&self) -> Vec<RadioUpdate> {
        self.updates.try_iter().collect()
    }
}

fn notify(window: isize, sender: &Sender<RadioUpdate>, update: RadioUpdate) {
    if sender.send(update).is_ok() {
        // SAFETY: `window` is the island HWND for the lifetime of `App`.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(window as _)),
                MSG_QUICK_RADIOS,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

fn read_states() -> (ShownState, ShownState) {
    let mut wifi = None;
    let mut bluetooth = None;
    match Radio::GetRadiosAsync().and_then(|op| op.join()) {
        Ok(radios) => {
            for radio in radios {
                let state = match radio.State() {
                    Ok(RadioState::On) => ShownState::On,
                    Ok(RadioState::Off | RadioState::Disabled) => ShownState::Off,
                    _ => ShownState::Unknown,
                };
                match radio.Kind() {
                    Ok(RadioKind::WiFi) => wifi = merge(wifi, state),
                    Ok(RadioKind::Bluetooth) => bluetooth = merge(bluetooth, state),
                    _ => {}
                }
            }
        }
        Err(error) => eprintln!("radio status unavailable: {error}"),
    }
    (wifi.unwrap_or_default(), bluetooth.unwrap_or_default())
}

fn toggle_radio(target: RadioTarget) -> bool {
    let access = match Radio::RequestAccessAsync().and_then(|op| op.join()) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("radio access request failed: {error}");
            return false;
        }
    };
    if access != RadioAccessStatus::Allowed {
        return false;
    }
    let radios = match Radio::GetRadiosAsync().and_then(|op| op.join()) {
        Ok(list) => list,
        Err(error) => {
            eprintln!("radio enumeration failed: {error}");
            return false;
        }
    };
    let wanted = match target {
        RadioTarget::Wifi => RadioKind::WiFi,
        RadioTarget::Bluetooth => RadioKind::Bluetooth,
    };
    let matching: Vec<Radio> = radios
        .into_iter()
        .filter(|radio| radio.Kind().ok() == Some(wanted))
        .collect();
    if matching.is_empty() {
        return false;
    }
    let any_on = matching
        .iter()
        .any(|radio| radio.State().ok() == Some(RadioState::On));
    let next_state = if any_on {
        RadioState::Off
    } else {
        RadioState::On
    };
    let mut changed = false;
    for radio in matching {
        match radio.SetStateAsync(next_state).and_then(|op| op.join()) {
            Ok(RadioAccessStatus::Allowed) => changed = true,
            Ok(_) => {}
            Err(error) => eprintln!("radio state change failed: {error}"),
        }
    }
    changed
}

fn merge(a: Option<ShownState>, b: ShownState) -> Option<ShownState> {
    Some(match (a, b) {
        (Some(ShownState::On), _) | (_, ShownState::On) => ShownState::On,
        (Some(ShownState::Unknown), _) | (_, ShownState::Unknown) => ShownState::Unknown,
        _ => ShownState::Off,
    })
}
