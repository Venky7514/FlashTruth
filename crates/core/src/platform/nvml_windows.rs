//! Read-only temperature sampling through the optional NVIDIA display driver.
use crate::hardware::Sensor;
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::{ffi::c_void, ptr, sync::Mutex};

static QUERY: Mutex<()> = Mutex::new(());

pub fn sensors() -> Vec<Sensor> {
    query().unwrap_or_default()
}

fn query() -> Option<Vec<Sensor>> {
    let _guard = QUERY.lock().ok()?;
    // SAFETY: Restrict DLL and dependency lookup to System32. Resolve all NVML
    // C entry points before init, and use device handles only until shutdown.
    unsafe {
        let library = Library::load_with_flags("nvml.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let init = library
            .get::<unsafe extern "C" fn() -> u32>(b"nvmlInit_v2\0")
            .ok()?;
        let shutdown = library
            .get::<unsafe extern "C" fn() -> u32>(b"nvmlShutdown\0")
            .ok()?;
        let count = library
            .get::<unsafe extern "C" fn(*mut u32) -> u32>(b"nvmlDeviceGetCount_v2\0")
            .ok()?;
        let handle = library
            .get::<unsafe extern "C" fn(u32, *mut *mut c_void) -> u32>(
                b"nvmlDeviceGetHandleByIndex_v2\0",
            )
            .ok()?;
        let temperature = library
            .get::<unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32>(
                b"nvmlDeviceGetTemperature\0",
            )
            .ok()?;
        if init() != 0 {
            return None;
        }
        let mut devices = 0;
        let mut readings = Vec::new();
        if count(&mut devices) == 0 {
            for index in 0..devices {
                let mut device = ptr::null_mut();
                let mut value = 0;
                // NVML_TEMPERATURE_GPU = 0. Keep each successful device's original index.
                if handle(index, &mut device) == 0
                    && !device.is_null()
                    && temperature(device, 0, &mut value) == 0
                    && super::valid_nvml_temperature(value)
                {
                    readings.push(Sensor {
                        label: format!("NVIDIA GPU {index} (NVML)"),
                        celsius: Some(value as f32),
                        critical: None,
                    });
                }
            }
        }
        shutdown();
        Some(readings)
    }
}
