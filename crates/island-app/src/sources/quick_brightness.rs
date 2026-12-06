//! Slow monitor brightness calls run on a worker, only when the panel requests them.

use std::sync::mpsc::{self, Receiver, Sender};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

mod integrated;

pub const MSG_QUICK_BRIGHTNESS: u32 = WM_APP + 27;
#[derive(Clone)]
struct BrightnessTarget {
    // Carry the opaque HMONITOR across threads as a value, like the HWND below.
    monitor: isize,
    device_name: [u16; 32],
    device_id: Option<String>,
    rect: RECT,
}

impl BrightnessTarget {
    fn from_monitor(monitor: isize) -> Option<Self> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: The pointer addresses the full, sized MONITORINFOEXW.
        if !unsafe { GetMonitorInfoW(HMONITOR(monitor as _), (&raw mut info).cast()) }.as_bool()
            || info.szDevice[0] == 0
        {
            return None;
        }
        Some(Self {
            monitor,
            device_name: info.szDevice,
            device_id: integrated::monitor_id(&info.szDevice),
            rect: info.monitorInfo.rcMonitor,
        })
    }

    fn same_monitor(&self, other: &Self) -> bool {
        self.monitor == other.monitor
            && self.device_name == other.device_name
            && self.device_id == other.device_id
            && (self.device_id.is_some() || self.rect == other.rect)
    }

    fn is_connected(&self) -> bool {
        Self::from_monitor(self.monitor).is_some_and(|current| self.same_monitor(&current))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Request {
    Read(u64),
    Set(u8),
}

struct Command {
    target: BrightnessTarget,
    request: Request,
}

impl Command {
    fn run(
        &self,
        resolve: impl FnOnce(isize) -> Option<BrightnessTarget>,
        apply: impl FnOnce(&BrightnessTarget, Option<u8>) -> Option<u8>,
    ) -> Option<u8> {
        if !resolve(self.target.monitor).is_some_and(|current| self.target.same_monitor(&current)) {
            return None;
        }
        let requested = match self.request {
            Request::Read(_) => None,
            Request::Set(percent) => Some(percent),
        };
        apply(&self.target, requested)
    }
}

struct BrightnessScrub {
    target: BrightnessTarget,
    last_requested: Option<u8>,
}

struct BrightnessReading {
    target: BrightnessTarget,
    value: Option<u8>,
    pending_read: Option<u64>,
}

pub struct QuickBrightness {
    hwnd: HWND,
    commands: Sender<Command>,
    updates: Receiver<(Command, Option<u8>)>,
    scrub: Option<BrightnessScrub>,
    reading: Option<BrightnessReading>,
    next_read_id: u64,
}

impl QuickBrightness {
    pub fn start(hwnd: HWND) -> Self {
        let (commands, inbox) = mpsc::channel::<Command>();
        let (publish, updates) = mpsc::channel();
        let window = hwnd.0 as isize;
        if let Err(error) = std::thread::Builder::new()
            .name("quick-brightness".into())
            .spawn(move || {
                let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                while let Ok(command) = inbox.recv() {
                    let value = command.run(BrightnessTarget::from_monitor, |target, requested| {
                        brightness(target, requested).or_else(|| {
                            // Keep the WMI fallback limited to single-monitor systems.
                            if initialized && unsafe { GetSystemMetrics(SM_CMONITORS) } == 1 {
                                integrated::brightness(
                                    target.device_id.as_deref()?,
                                    requested,
                                    || target.is_connected(),
                                )
                            } else {
                                None
                            }
                        })
                    });
                    if publish.send((command, value)).is_err() {
                        break;
                    }
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(window as _)),
                            MSG_QUICK_BRIGHTNESS,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
                if initialized {
                    unsafe { CoUninitialize() };
                }
            })
        {
            eprintln!("brightness worker failed: {error}");
        }
        Self {
            hwnd,
            commands,
            updates,
            scrub: None,
            reading: None,
            next_read_id: 0,
        }
    }

    pub fn read(&mut self) {
        let target = self.current_target();
        if !self.follow_target(target.as_ref())
            && let Some(target) = target
        {
            self.queue_read(&target);
        }
    }

    pub fn set(&mut self, percent: u8) -> bool {
        self.current_target()
            .is_some_and(|target| self.set_for(&target, percent))
    }

    fn set_for(&mut self, target: &BrightnessTarget, percent: u8) -> bool {
        self.prepare_absolute_action(target)
            && self.send(target.clone(), Request::Set(percent.min(100)))
    }

    pub fn begin_scrub(&mut self) -> bool {
        self.scrub = self
            .current_target()
            .filter(|target| self.prepare_absolute_action(target))
            .map(|target| BrightnessScrub {
                target,
                last_requested: None,
            });
        self.scrub.is_some()
    }

    fn prepare_absolute_action(&mut self, target: &BrightnessTarget) -> bool {
        self.follow_target(Some(target));
        self.apply_updates();
        self.accepts_absolute_values()
    }

    pub fn accepts_absolute_values(&self) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|reading| reading.pending_read.is_some() || reading.value.is_some())
    }

    /// Queues a drag value and reports whether it belongs in the current panel.
    pub fn set_scrub(&mut self, percent: u8) -> bool {
        let Some(scrub) = self.scrub.as_mut() else {
            return false;
        };
        let percent = percent.min(100);
        if scrub.last_requested == Some(percent) {
            return false;
        }
        let target = scrub.target.clone();
        let current = self
            .current_target()
            .is_some_and(|current| target.same_monitor(&current));
        let sent = self.send(target.clone(), Request::Set(percent));
        if sent && let Some(scrub) = self.scrub.as_mut() {
            scrub.last_requested = Some(percent);
        }
        if sent
            && current
            && let Some(reading) = self.reading.as_mut()
            && reading.target.same_monitor(&target)
            && reading.pending_read.is_none()
        {
            reading.value = Some(percent);
            return true;
        }
        false
    }

    pub fn panel_value(&mut self, panel_open: bool) -> Option<u8> {
        if panel_open || self.reading.is_some() {
            let target = self.current_target();
            self.follow_target(target.as_ref());
        }
        self.apply_updates();
        self.reading.as_ref().and_then(|reading| reading.value)
    }

    pub fn step(&mut self, increase: bool) -> bool {
        let target = self.current_target();
        self.step_for(target.as_ref(), increase)
    }

    fn step_for(&mut self, target: Option<&BrightnessTarget>, increase: bool) -> bool {
        self.follow_target(target);
        self.apply_updates();
        let (Some(target), Some(value)) = (
            target,
            self.reading
                .as_ref()
                .filter(|reading| reading.pending_read.is_none())
                .and_then(|reading| reading.value),
        ) else {
            return false;
        };
        let next = if increase {
            value.saturating_add(5).min(100)
        } else {
            value.saturating_sub(5)
        };
        self.send(target.clone(), Request::Set(next))
    }

    fn follow_target(&mut self, target: Option<&BrightnessTarget>) -> bool {
        let unchanged = match (self.reading.as_ref(), target) {
            (Some(reading), Some(target)) => reading.target.same_monitor(target),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return false;
        }
        self.reading = target.map(|target| BrightnessReading {
            target: target.clone(),
            value: None,
            pending_read: None,
        });
        if let Some(target) = target {
            self.queue_read(target);
        }
        true
    }

    fn queue_read(&mut self, target: &BrightnessTarget) {
        if self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.pending_read.is_some())
        {
            return;
        }
        let id = self.next_read_id;
        self.next_read_id = self.next_read_id.wrapping_add(1);
        if self.send(target.clone(), Request::Read(id))
            && let Some(reading) = self.reading.as_mut()
        {
            reading.pending_read = Some(id);
        }
    }

    fn apply_updates(&mut self) {
        for (command, value) in self.updates.try_iter() {
            let Some(reading) = self.reading.as_mut() else {
                continue;
            };
            if !reading.target.same_monitor(&command.target) {
                continue;
            }
            match command.request {
                Request::Read(id) if reading.pending_read == Some(id) => {
                    reading.pending_read = None;
                }
                Request::Set(_) if reading.pending_read.is_none() => {}
                _ => continue,
            }
            reading.value = value;
        }
    }

    fn current_target(&self) -> Option<BrightnessTarget> {
        let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        BrightnessTarget::from_monitor(monitor.0 as isize)
    }

    fn send(&self, target: BrightnessTarget, request: Request) -> bool {
        if self.commands.send(Command { target, request }).is_err() {
            eprintln!("brightness worker is unavailable");
            return false;
        }
        true
    }
}

fn brightness(target: &BrightnessTarget, requested: Option<u8>) -> Option<u8> {
    unsafe {
        let monitor = HMONITOR(target.monitor as _);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).ok()?;
        if count == 0 || count > 16 {
            return None;
        }
        let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical).ok()?;
        let value = physical.iter().find_map(|monitor| {
            let (mut min, mut current, mut max) = (0u32, 0u32, 0u32);
            if GetMonitorBrightness(monitor.hPhysicalMonitor, &mut min, &mut current, &mut max) == 0
                || max <= min
            {
                return None;
            }
            if let Some(percent) = requested {
                if !target.is_connected() {
                    return None;
                }
                let level = min + ((max - min) as u64 * u64::from(percent) / 100) as u32;
                if SetMonitorBrightness(monitor.hPhysicalMonitor, level) == 0 {
                    eprintln!("monitor brightness change failed");
                    return None;
                }
                if GetMonitorBrightness(monitor.hPhysicalMonitor, &mut min, &mut current, &mut max)
                    == 0
                    || max <= min
                {
                    return None;
                }
            }
            Some(((current.saturating_sub(min) as u64 * 100) / u64::from(max - min)).min(100) as u8)
        });
        if let Err(error) = DestroyPhysicalMonitors(&physical) {
            eprintln!("monitor handle cleanup failed: {error}");
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::{BrightnessReading, BrightnessTarget, Command, QuickBrightness, Request};
    use std::sync::mpsc;
    use windows::Win32::Foundation::{HWND, RECT};

    fn target(monitor: isize, device_id: &str) -> BrightnessTarget {
        BrightnessTarget {
            monitor,
            device_name: [0; 32],
            device_id: Some(device_id.into()),
            rect: RECT::default(),
        }
    }

    #[test]
    fn captured_write_stays_on_a_after_island_moves_to_b() {
        let a = target(1, "A");
        let b = target(2, "B");
        let mut island = &a;
        let queued = Command {
            target: island.clone(),
            request: Request::Set(60),
        };
        island = &b;

        let resolve = |monitor| {
            [&a, island]
                .into_iter()
                .find(|t| t.monitor == monitor)
                .cloned()
        };
        let result = queued.run(resolve, |target, requested| {
            assert!(target.same_monitor(&a));
            requested
        });
        assert_eq!(result, Some(60));
    }

    #[test]
    fn captured_write_drops_missing_or_replaced_a() {
        let a = target(1, "A");
        let b = target(2, "B");
        let replacement = target(1, "C");
        let queued = Command {
            target: a,
            request: Request::Set(60),
        };

        for displays in [[Some(&b), None], [Some(&b), Some(&replacement)]] {
            let resolve = |monitor| {
                displays
                    .into_iter()
                    .flatten()
                    .find(|t| t.monitor == monitor)
                    .cloned()
            };
            let result = queued.run(resolve, |_, _| panic!("stale monitor write"));
            assert_eq!(result, None);
        }
    }

    #[test]
    fn captured_write_drops_unidentified_monitor_with_changed_rect() {
        let a = BrightnessTarget {
            device_id: None,
            ..target(1, "A")
        };
        let moved = BrightnessTarget {
            rect: RECT {
                right: 1920,
                bottom: 1080,
                ..a.rect
            },
            ..a.clone()
        };
        let queued = Command {
            target: a,
            request: Request::Set(60),
        };
        assert_eq!(
            queued.run(|_| Some(moved), |_, _| panic!("stale monitor write")),
            None
        );
    }

    #[test]
    fn captured_write_applies_to_unidentified_monitor_with_same_rect() {
        let a = BrightnessTarget {
            device_id: None,
            rect: RECT {
                right: 1920,
                bottom: 1080,
                ..RECT::default()
            },
            ..target(1, "A")
        };
        let queued = Command {
            target: a.clone(),
            request: Request::Set(60),
        };
        assert_eq!(
            queued.run(|_| Some(a.clone()), |_, requested| requested),
            Some(60)
        );
    }

    #[test]
    fn captured_brightness_cache_waits_for_b_before_stepping() {
        let (commands, inbox) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let a = target(1, "A");
        let b = target(2, "B");
        let mut brightness = QuickBrightness {
            hwnd: HWND::default(),
            commands,
            updates,
            scrub: None,
            reading: Some(BrightnessReading {
                target: a.clone(),
                value: Some(25),
                pending_read: None,
            }),
            next_read_id: 1,
        };

        assert!(!brightness.step_for(Some(&b), true));
        let read = inbox.try_recv().unwrap();
        assert!(read.target.same_monitor(&b));
        assert_eq!(read.request, Request::Read(1));
        assert_eq!(brightness.reading.as_ref().unwrap().value, None);

        let stale = Command {
            target: a,
            request: Request::Read(0),
        };
        publish.send((stale, Some(30))).unwrap();
        brightness.apply_updates();
        assert!(!brightness.step_for(Some(&b), true));
        assert!(inbox.try_recv().is_err());

        publish.send((read, Some(70))).unwrap();
        brightness.apply_updates();
        assert!(brightness.step_for(Some(&b), true));
        let write = inbox.try_recv().unwrap();
        assert!(write.target.same_monitor(&b));
        assert_eq!(write.request, Request::Set(75));
    }

    #[test]
    fn captured_pending_read_accepts_an_absolute_press_until_unsupported() {
        let (commands, inbox) = mpsc::channel();
        let (publish, updates) = mpsc::channel();
        let target = target(1, "A");
        let mut brightness = QuickBrightness {
            hwnd: HWND::default(),
            commands,
            updates,
            scrub: None,
            reading: None,
            next_read_id: 1,
        };

        assert!(brightness.set_for(&target, 60));
        let read = inbox.try_recv().unwrap();
        assert_eq!(read.request, Request::Read(1));
        let press = inbox.try_recv().unwrap();
        assert_eq!(press.request, Request::Set(60));
        assert!(press.target.same_monitor(&target));

        publish
            .send((
                Command {
                    target: target.clone(),
                    request: Request::Read(0),
                },
                None,
            ))
            .unwrap();
        brightness.apply_updates();
        assert!(brightness.accepts_absolute_values());
        assert!(!brightness.step_for(Some(&target), true));

        publish.send((read, None)).unwrap();
        brightness.apply_updates();
        assert!(!brightness.set_for(&target, 80));
        assert!(inbox.try_recv().is_err());
    }
}
