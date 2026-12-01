//! Bluetooth devices connecting and disconnecting. A device watcher filtered on
//! "connected" reports a device as added or removed when that status changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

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

/// Where Windows keeps a device's battery level, for the devices that report one.
const BATTERY_PROPERTY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
/// A device tells its battery level a moment after connecting.
const BATTERY_DELAY: Duration = Duration::from_secs(3);
/// Cap concurrent delayed battery-probe threads so rapid reconnect storms stay bounded.
const MAX_BATTERY_PROBES: usize = 8;

type ShutdownSignal = Arc<(Mutex<bool>, Condvar)>;

pub struct BluetoothWatch {
    watchers: Vec<DeviceWatcher>,
    shutdown: ShutdownSignal,
}

impl BluetoothWatch {
    pub fn start(sink: IndicatorSink) -> Result<Self> {
        let connected = BluetoothConnectionStatus::Connected;
        let selectors = [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
        ];
        let shutdown: ShutdownSignal = Arc::new((Mutex::new(false), Condvar::new()));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let mut watchers = Vec::with_capacity(selectors.len());
        for selector in &selectors {
            watchers.push(watch(
                selector,
                sink.clone(),
                shutdown.clone(),
                in_flight.clone(),
            )?);
        }
        Ok(Self { watchers, shutdown })
    }
}

impl Drop for BluetoothWatch {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shutdown;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cvar.notify_all();
        for watcher in &self.watchers {
            let _ = watcher.Stop();
        }
    }
}

fn watch(
    selector: &HSTRING,
    sink: IndicatorSink,
    shutdown: ShutdownSignal,
    in_flight: Arc<AtomicUsize>,
) -> Result<DeviceWatcher> {
    let watcher = DeviceInformation::CreateWatcherAqsFilter(selector)?;
    // A removal only carries the id, so names are remembered from when added.
    let names: Arc<Mutex<HashMap<String, String>>> = Arc::default();
    // Everything already connected is listed first, which is not news.
    let enumerated = Arc::new(AtomicBool::new(false));

    let added_names = names.clone();
    let added_sink = sink.clone();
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
            let name = device.Name()?.to_string();
            let id = device.Id()?.to_string();
            added_names
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id.clone(), name.clone());
            if added_enumerated.load(Ordering::Relaxed) {
                added_sink.send(Indicator::BluetoothConnected { name: name.clone() });
                report_battery(
                    id,
                    name,
                    added_sink.clone(),
                    added_shutdown.clone(),
                    in_flight.clone(),
                );
            }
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
            if let Some(name) = names
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&device.Id()?.to_string())
            {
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
    *shutdown.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sleeps for `delay` unless `shutdown` is signaled first. Returns `true` if cancelled.
fn wait_or_cancel(shutdown: &ShutdownSignal, delay: Duration) -> bool {
    let (lock, cvar) = &**shutdown;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if *guard {
        return true;
    }
    let (guard, _) = cvar
        .wait_timeout_while(guard, delay, |stopped| !*stopped)
        .unwrap_or_else(|e| e.into_inner());
    *guard
}

struct ProbeSlot(Arc<AtomicUsize>);

impl Drop for ProbeSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn report_battery(
    id: String,
    name: String,
    sink: IndicatorSink,
    shutdown: ShutdownSignal,
    in_flight: Arc<AtomicUsize>,
) {
    if in_flight.fetch_add(1, Ordering::AcqRel) >= MAX_BATTERY_PROBES {
        in_flight.fetch_sub(1, Ordering::AcqRel);
        return;
    }
    let slot = ProbeSlot(in_flight);
    let _ = std::thread::Builder::new()
        .name("bt-battery".into())
        .spawn(move || {
            let _slot = slot;
            if wait_or_cancel(&shutdown, BATTERY_DELAY) {
                return;
            }
            // SAFETY: Initializing WinRT MTA on this dedicated worker thread has no preconditions.
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            if let Some(percent) =
                bluetooth_address(&id).and_then(|address| battery_level(&address))
                && !is_stopped(&shutdown)
            {
                sink.send(Indicator::BluetoothBattery { name, percent });
            }
        });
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

    #[test]
    fn battery_wait_cancels_immediately_on_shutdown() {
        let shutdown: ShutdownSignal = Arc::new((Mutex::new(false), Condvar::new()));
        let signal = shutdown.clone();
        let worker = std::thread::spawn(move || wait_or_cancel(&signal, Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(20));
        let started = Instant::now();
        {
            let (lock, cvar) = &*shutdown;
            *lock.lock().unwrap() = true;
            cvar.notify_all();
        }
        let cancelled = worker.join().unwrap();
        assert!(cancelled);
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
