//! Bluetooth devices connecting and disconnecting. A device watcher filtered on
//! "connected" reports a device as added or removed when that status changes.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use island_core::Indicator;
use island_core::indicator::bluetooth_address;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{HSTRING, IInspectable, Interface, Result};
use windows_collections::IIterable;

use super::IndicatorSink;
use super::airpods::{AirPods, find_airpods};

/// Where Windows keeps a device's battery level, for the devices that report one.
const BATTERY_PROPERTY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
/// A device tells its battery level a moment after connecting.
const BATTERY_DELAY: Duration = Duration::from_secs(3);
/// How long AirPods have to announce themselves before the generic notice is
/// given instead: scanning may be impossible, or what is advertised may not be
/// what Windows lists.
const AIRPODS_PATIENCE: Duration = Duration::from_secs(10);
/// Cap concurrent delayed battery/AirPods probe threads so rapid reconnect storms stay bounded.
const MAX_BATTERY_PROBES: usize = 8;

type ShutdownSignal = Arc<(Mutex<ProbeQueue<ProbeJob>>, Condvar)>;

/// What is remembered of a connected device from when it was added. A removal
/// only carries the id.
struct Known {
    name: String,
    /// Which time it was added. The same device can be removed and added again
    /// while a lookup for its earlier time is still running.
    generation: u64,
}

type Names = Arc<Mutex<HashMap<String, Known>>>;

/// Counts every addition of a device, of any selector.
static ADDITIONS: AtomicU64 = AtomicU64::new(0);

/// Whether the device is still connected as it was when this lookup started.
fn is_current(names: &HashMap<String, Known>, id: &str, generation: u64) -> bool {
    names
        .get(id)
        .is_some_and(|known| known.generation == generation)
}

pub struct BluetoothWatch {
    watchers: Vec<DeviceWatcher>,
    airpods: AirPods,
    shutdown: ShutdownSignal,
}

impl BluetoothWatch {
    pub fn start(sink: IndicatorSink) -> Result<Self> {
        let connected = BluetoothConnectionStatus::Connected;
        let selectors = [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
        ];
        let airpods = AirPods::new(sink.clone());
        let shutdown: ShutdownSignal = Arc::new((Mutex::new(ProbeQueue::new()), Condvar::new()));
        let mut watchers: Vec<DeviceWatcher> = Vec::with_capacity(selectors.len());
        for (watcher_id, selector) in selectors.iter().enumerate() {
            match watch(
                selector,
                watcher_id,
                sink.clone(),
                airpods.clone(),
                shutdown.clone(),
            ) {
                Ok(watcher) => watchers.push(watcher),
                Err(error) => {
                    // The watchers that did start would otherwise go on, with
                    // nothing left to stop them.
                    stop_probes(&shutdown);
                    for started in &watchers {
                        let _ = started.Stop();
                    }
                    airpods.shutdown();
                    return Err(error);
                }
            }
        }
        Ok(Self {
            watchers,
            airpods,
            shutdown,
        })
    }
}

impl Drop for BluetoothWatch {
    fn drop(&mut self) {
        stop_probes(&self.shutdown);
        for watcher in &self.watchers {
            let _ = watcher.Stop();
        }
        self.airpods.shutdown();
    }
}

fn watch(
    selector: &HSTRING,
    watcher_id: usize,
    sink: IndicatorSink,
    airpods: AirPods,
    shutdown: ShutdownSignal,
) -> Result<DeviceWatcher> {
    let watcher = DeviceInformation::CreateWatcherAqsFilter(selector)?;
    // A removal only carries the id, so names are remembered from when added.
    let names: Names = Arc::default();
    // Everything already connected is listed first, which is not news.
    let enumerated = Arc::new(AtomicBool::new(false));

    let added_names = names.clone();
    let added_sink = sink.clone();
    let added_airpods = airpods.clone();
    let added_enumerated = enumerated.clone();
    let added_shutdown = shutdown.clone();
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, device| {
            if is_stopped(&added_shutdown) {
                return Ok(());
            }
            let Some(device) = device.as_ref() else {
                return Ok(());
            };
            let connected_at = Instant::now();
            let name = device.Name()?.to_string();
            let id = device.Id()?.to_string();
            let generation = {
                let mut names = added_names.lock().unwrap_or_else(|e| e.into_inner());
                let generation = ADDITIONS.fetch_add(1, Ordering::Relaxed) + 1;
                names.insert(
                    id.clone(),
                    Known {
                        name: name.clone(),
                        generation,
                    },
                );
                generation
            };
            // Which device this is takes a lookup that blocks, so the rest is
            // done on a thread of its own. Devices already connected are only
            // looked at in case they are AirPods, to warn when they run low.
            let news = added_enumerated.load(Ordering::Relaxed);
            if news {
                added_sink.send(Indicator::BluetoothConnected { name: name.clone() });
            }
            submit_probe(
                &added_shutdown,
                Probe {
                    watcher: watcher_id,
                    device: Device {
                        id,
                        name,
                        generation,
                    },
                    work: ProbeJob {
                        connected_at,
                        news,
                        names: added_names.clone(),
                        airpods: added_airpods.clone(),
                        sink: added_sink.clone(),
                    },
                },
            );
            Ok(())
        },
    ))?;

    let removed_shutdown = shutdown;
    watcher.Removed(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, device| {
            if is_stopped(&removed_shutdown) {
                return Ok(());
            }
            let Some(device) = device.as_ref() else {
                return Ok(());
            };
            let id = device.Id()?.to_string();
            let name = {
                let mut names = names.lock().unwrap_or_else(|e| e.into_inner());
                let name = names.remove(&id).map(|known| known.name);
                removed_shutdown
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .cancel(watcher_id, &id);
                name
            };
            // After the name is gone, so that a lookup still running for this
            // device does not register it as connected.
            airpods.disconnected(&id);
            if let Some(name) = name {
                sink.send(Indicator::BluetoothDisconnected { name });
            }
            Ok(())
        }),
    )?;

    // The watcher only delivers removals when this handler exists too.
    watcher.Updated(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
    )?;

    watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(
        move |_, _| {
            enumerated.store(true, Ordering::Relaxed);
            Ok(())
        },
    ))?;

    watcher.Start()?;
    Ok(watcher)
}

fn is_stopped(shutdown: &ShutdownSignal) -> bool {
    shutdown.0.lock().unwrap_or_else(|e| e.into_inner()).stopped
}

fn stop_probes(shutdown: &ShutdownSignal) {
    let (lock, cvar) = &**shutdown;
    lock.lock().unwrap_or_else(|e| e.into_inner()).stop();
    cvar.notify_all();
}

/// Sleeps for `delay` unless `shutdown` is signaled first. Returns `true` if cancelled.
fn wait_or_cancel(shutdown: &ShutdownSignal, delay: Duration) -> bool {
    let (lock, cvar) = &**shutdown;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if guard.stopped {
        return true;
    }
    let (guard, _) = cvar
        .wait_timeout_while(guard, delay, |queue| !queue.stopped)
        .unwrap_or_else(|e| e.into_inner());
    guard.stopped
}

struct Probe<T> {
    watcher: usize,
    device: Device,
    work: T,
}

struct ProbeQueue<T> {
    running: usize,
    pending: VecDeque<Probe<T>>,
    stopped: bool,
}

impl<T> ProbeQueue<T> {
    fn new() -> Self {
        Self {
            running: 0,
            pending: VecDeque::new(),
            stopped: false,
        }
    }

    fn submit(&mut self, probe: Probe<T>) -> Option<Probe<T>> {
        if self.stopped {
            return None;
        }
        if self.running < MAX_BATTERY_PROBES {
            self.running += 1;
            return Some(probe);
        }
        if let Some(pending) = self.pending.iter_mut().find(|pending| {
            pending.watcher == probe.watcher && pending.device.id == probe.device.id
        }) {
            // A replacement keeps the device's place in the queue.
            if pending.device.generation < probe.device.generation {
                *pending = probe;
            }
        } else {
            self.pending.push_back(probe);
        }
        None
    }

    fn finished(&mut self) -> Option<Probe<T>> {
        let next = self.pending.pop_front();
        if next.is_none() {
            self.running -= 1;
        }
        next
    }

    fn cancel(&mut self, watcher: usize, id: &str) {
        self.pending
            .retain(|probe| probe.watcher != watcher || probe.device.id != id);
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.pending.clear();
    }
}

struct ProbeJob {
    connected_at: Instant,
    news: bool,
    names: Names,
    airpods: AirPods,
    sink: IndicatorSink,
}

fn submit_probe(shutdown: &ShutdownSignal, probe: Probe<ProbeJob>) {
    // Keep the generation check and enqueue ordered with the removal handler.
    let names = probe.work.names.clone();
    let names = names.lock().unwrap_or_else(|e| e.into_inner());
    if !is_current(&names, &probe.device.id, probe.device.generation) {
        return;
    }
    let mut queue = shutdown.0.lock().unwrap_or_else(|e| e.into_inner());
    let next = queue.submit(probe);
    start_probe(shutdown, &mut queue, next);
}

struct ProbeSlot<'a> {
    shutdown: &'a ShutdownSignal,
}

impl Drop for ProbeSlot<'_> {
    fn drop(&mut self) {
        let mut queue = self.shutdown.0.lock().unwrap_or_else(|e| e.into_inner());
        let next = queue.finished();
        start_probe(self.shutdown, &mut queue, next);
    }
}

/// Starts the reserved job under the queue lock, so shutdown cannot overtake it.
fn start_probe(
    shutdown: &ShutdownSignal,
    queue: &mut ProbeQueue<ProbeJob>,
    mut next: Option<Probe<ProbeJob>>,
) {
    while let Some(Probe { device, work, .. }) = next {
        let shutdown = shutdown.clone();
        if std::thread::Builder::new()
            .name("bt-battery".into())
            .spawn(move || {
                let _slot = ProbeSlot {
                    shutdown: &shutdown,
                };
                identify(device, work, &shutdown);
            })
            .is_ok()
        {
            return;
        }
        // A failed spawn still has to release or hand off the reserved slot.
        next = queue.finished();
    }
}

struct Device {
    id: String,
    name: String,
    generation: u64,
}

impl Device {
    fn battery_indicator(self, names: &HashMap<String, Known>, percent: u8) -> Option<Indicator> {
        is_current(names, &self.id, self.generation).then_some(Indicator::BluetoothBattery {
            name: self.name,
            percent,
        })
    }
}

/// Finds out whether a connected device is AirPods. If it is, they are handed
/// to the AirPods source and the generic battery notice stays out of the way,
/// since that one tells a single level. If nothing comes of them within a
/// while, the generic notice is given after all: the user gets one of the two.
/// Otherwise a new connection gets the battery notice a moment after it
/// connects, as always.
fn identify(device: Device, work: ProbeJob, shutdown: &ShutdownSignal) {
    let ProbeJob {
        connected_at,
        news,
        names,
        airpods,
        sink,
    } = work;
    if !is_current(
        &names.lock().unwrap_or_else(|e| e.into_inner()),
        &device.id,
        device.generation,
    ) || is_stopped(shutdown)
    {
        return;
    }
    // SAFETY: Initializing WinRT MTA on this dedicated worker thread has no preconditions.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let address = bluetooth_address(&device.id);
    if let Some(found) = address.as_deref().and_then(find_airpods) {
        let model_id = found.model_id;
        // Under the lock, so that a removal, or one followed by another
        // addition, cannot slip in between the check and the registration.
        {
            let names = names.lock().unwrap_or_else(|e| e.into_inner());
            if !is_current(&names, &device.id, device.generation) {
                return;
            }
            airpods.connected(&device.id, &device.name, found, !news);
        }
        if !news {
            return;
        }
        if wait_or_cancel(
            shutdown,
            AIRPODS_PATIENCE.saturating_sub(connected_at.elapsed()),
        ) {
            return;
        }
        // Still under the lock, and only the one that is owed the notice
        // gives it, so it is never both and never neither.
        let owed = {
            let names = names.lock().unwrap_or_else(|e| e.into_inner());
            is_current(&names, &device.id, device.generation)
                && airpods.give_up_announcing(model_id)
        };
        if !owed {
            return;
        }
    } else if news {
        if wait_or_cancel(
            shutdown,
            BATTERY_DELAY.saturating_sub(connected_at.elapsed()),
        ) {
            return;
        }
    } else {
        return;
    }
    if let Some(percent) = address.and_then(|address| battery_level(&address)) {
        let names = names.lock().unwrap_or_else(|e| e.into_inner());
        if !is_stopped(shutdown)
            && let Some(indicator) = device.battery_indicator(&names, percent)
        {
            sink.send(indicator);
        }
    }
}

fn battery_level(address: &str) -> Option<u8> {
    let filter = HSTRING::from(format!(
        "System.Devices.DeviceInstanceId:~~\"DEV_{address}\""
    ));
    let property = HSTRING::from(BATTERY_PROPERTY);
    let wanted = IIterable::<HSTRING>::from(vec![property.clone()]);
    let devices = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &filter,
        &wanted,
        DeviceInformationKind::Device,
    )
    .ok()?
    .join()
    .ok()?;
    devices.into_iter().find_map(|device| {
        let value = device
            .Properties()
            .ok()?
            .Lookup(&property)
            .ok()?
            .cast::<IPropertyValue>()
            .ok()?;
        value.GetUInt8().ok().filter(|&percent| percent <= 100)
    })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn probe(watcher: usize, id: &str, generation: u64) -> Probe<()> {
        Probe {
            watcher,
            device: Device {
                id: id.into(),
                name: id.into(),
                generation,
            },
            work: (),
        }
    }

    fn full_probe_queue() -> ProbeQueue<()> {
        let mut queue = ProbeQueue::new();
        for generation in 1..=8 {
            assert!(queue.submit(probe(0, "running", generation)).is_some());
        }
        queue
    }

    #[test]
    fn battery_probe_starts_ninth_job_when_a_slot_frees() {
        let mut queue = full_probe_queue();
        assert!(queue.submit(probe(1, "ninth", 9)).is_none());
        assert!(queue.submit(probe(0, "tenth", 10)).is_none());

        assert_eq!(queue.finished().unwrap().device.id, "ninth");
        assert!(queue.submit(probe(1, "eleventh", 11)).is_none());
        assert_eq!(queue.finished().unwrap().device.id, "tenth");
        assert_eq!(queue.finished().unwrap().device.id, "eleventh");
        assert!(queue.finished().is_none());
        assert!(queue.submit(probe(0, "twelfth", 12)).is_some());
    }

    #[test]
    fn battery_probe_keeps_newest_pending_generation() {
        let mut queue = full_probe_queue();
        assert!(queue.submit(probe(0, "shared", 9)).is_none());
        assert!(queue.submit(probe(1, "shared", 10)).is_none());
        assert!(queue.submit(probe(0, "shared", 12)).is_none());
        assert!(queue.submit(probe(0, "shared", 11)).is_none());

        let updated = queue.finished().unwrap();
        assert_eq!((updated.watcher, updated.device.generation), (0, 12));
        let other = queue.finished().unwrap();
        assert_eq!((other.watcher, other.device.generation), (1, 10));
        assert!(queue.finished().is_none());
    }

    #[test]
    fn battery_probe_cancels_only_the_removed_watchers_pending_job() {
        let mut queue = full_probe_queue();
        assert!(queue.submit(probe(0, "shared", 9)).is_none());
        assert!(queue.submit(probe(1, "shared", 10)).is_none());

        queue.cancel(0, "shared");

        assert_eq!(queue.finished().unwrap().watcher, 1);
        assert!(queue.finished().is_none());
    }

    #[test]
    fn battery_probe_shutdown_discards_pending_work() {
        let mut queue = full_probe_queue();
        assert!(queue.submit(probe(0, "pending", 9)).is_none());

        queue.stop();

        assert!(queue.pending.is_empty());
        assert!(queue.finished().is_none());
        assert!(queue.submit(probe(1, "after shutdown", 10)).is_none());
        assert!(queue.pending.is_empty());
    }

    #[test]
    fn battery_probe_does_not_publish_a_stale_generation() {
        let mut names = HashMap::new();
        let id = "reconnected";
        let old = probe(0, id, 1).device;
        let current = probe(0, id, 2).device;

        assert!(
            probe(0, id, 1)
                .device
                .battery_indicator(&names, 42)
                .is_none()
        );
        names.insert(
            id.into(),
            Known {
                name: id.into(),
                generation: 2,
            },
        );

        assert!(old.battery_indicator(&names, 42).is_none());
        assert!(matches!(
            current.battery_indicator(&names, 75),
            Some(Indicator::BluetoothBattery { name, percent: 75 }) if name == id
        ));
    }

    #[test]
    fn battery_wait_cancels_immediately_on_shutdown() {
        let shutdown: ShutdownSignal = Arc::new((Mutex::new(ProbeQueue::new()), Condvar::new()));
        let signal = shutdown.clone();
        let worker = std::thread::spawn(move || wait_or_cancel(&signal, Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(20));
        let started = Instant::now();
        stop_probes(&shutdown);
        let cancelled = worker.join().unwrap();
        assert!(cancelled);
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
