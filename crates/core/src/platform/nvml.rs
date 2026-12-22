//! Optional, read-only NVIDIA memory discovery. No driver is installed or required.
use std::{
    ffi::{CString, c_void},
    sync::Mutex,
};
static QUERY: Mutex<()> = Mutex::new(());
#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}
pub struct Reading {
    pub total: u64,
    pub free: u64,
    pub temperature: Option<f32>,
    pub clock_events: Option<u64>,
}
pub fn memory(bus: &str) -> Option<Reading> {
    let _guard = QUERY.lock().ok()?;
    let bus = CString::new(bus).ok()?;
    // SAFETY: signatures and repr(C) layout are NVML's documented v1 ABI.
    // Symbols never outlive the library, handles remain inside initialized NVML,
    // outputs are writable initialized values and all return codes are checked.
    unsafe {
        let lib = libloading::Library::new("libnvidia-ml.so.1").ok()?;
        let init = lib
            .get::<unsafe extern "C" fn() -> u32>(b"nvmlInit_v2\0")
            .ok()?;
        let shutdown = lib
            .get::<unsafe extern "C" fn() -> u32>(b"nvmlShutdown\0")
            .ok()?;
        let handle = lib
            .get::<unsafe extern "C" fn(*const i8, *mut *mut c_void) -> u32>(
                b"nvmlDeviceGetHandleByPciBusId_v2\0",
            )
            .ok()?;
        let query = lib
            .get::<unsafe extern "C" fn(*mut c_void, *mut Memory) -> u32>(
                b"nvmlDeviceGetMemoryInfo\0",
            )
            .ok()?;
        if init() != 0 {
            return None;
        }
        let mut device = std::ptr::null_mut();
        let mut mem = Memory::default();
        let valid = handle(bus.as_ptr(), &mut device) == 0
            && !device.is_null()
            && query(device, &mut mem) == 0
            && mem.total > 0
            && mem.free <= mem.total;
        let mut temperature = None;
        let mut clock_events = None;
        if valid {
            if let Ok(query) = lib.get::<unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32>(
                b"nvmlDeviceGetTemperature\0",
            ) {
                let mut value = 0;
                if query(device, 0, &mut value) == 0 && super::valid_nvml_temperature(value) {
                    temperature = Some(value as f32);
                }
            }
            if let Ok(query) = lib.get::<unsafe extern "C" fn(*mut c_void, *mut u64) -> u32>(
                b"nvmlDeviceGetCurrentClocksThrottleReasons\0",
            ) {
                let mut value = 0;
                if query(device, &mut value) == 0 {
                    clock_events = Some(value);
                }
            }
        }
        shutdown();
        valid.then_some(Reading {
            total: mem.total,
            free: mem.free,
            temperature,
            clock_events,
        })
    }
}
pub fn sensors() -> Vec<crate::hardware::Sensor> {
    let mut result = vec![];
    if let Ok(devices) = std::fs::read_dir("/sys/bus/pci/devices") {
        for device in devices.flatten() {
            if crate::hardware::read_value(device.path().join("vendor")).as_deref()
                != Some("0x10de")
            {
                continue;
            }
            if let Some(bus) = device.file_name().to_str()
                && let Some(reading) = memory(bus)
                && let Some(celsius) = reading.temperature
            {
                result.push(crate::hardware::Sensor {
                    label: format!("NVIDIA GPU {} (NVML)", result.len()),
                    celsius: Some(celsius),
                    critical: None,
                });
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_bus_is_unavailable() {
        assert!(super::memory("invalid\0bus").is_none());
    }
}
