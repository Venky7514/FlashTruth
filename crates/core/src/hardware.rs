use serde::{Deserialize, Serialize};
use sysinfo::{Components, Disks, System};
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Volume {
    pub label: String,
    #[serde(skip)]
    pub mount: String,
    pub total: u64,
    pub available: u64,
    pub filesystem: String,
    pub kind: String,
    pub removable: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Adapter {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub features: String,
    pub memory_bytes: Option<u64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Hardware {
    #[serde(default)]
    pub memory_modules: Vec<MemoryModule>,
    #[serde(default)]
    pub memory_channels: Option<u32>,
    #[serde(default)]
    pub pcie_links: Vec<PcieLink>,
    #[serde(default)]
    pub gpu_memory: Vec<GpuMemory>,
    pub cpu: String,
    pub vendor: String,
    pub architecture: String,
    pub physical_cores: Option<usize>,
    pub logical_threads: usize,
    pub memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub motherboard: Option<String>,
    pub bios: Option<String>,
    pub power_profile: Option<String>,
    pub instruction_sets: Vec<String>,
    pub caches: Vec<String>,
    pub volumes: Vec<Volume>,
    pub adapters: Vec<Adapter>,
    pub health: Vec<(String, String)>,
    pub sensors: Vec<Sensor>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryModule {
    pub locator: Option<String>,
    pub capacity_bytes: Option<u64>,
    pub memory_type: Option<String>,
    pub configured_mt_s: Option<u32>,
    pub manufacturer: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PcieLink {
    pub device: String,
    pub current_gt_s: Option<f64>,
    pub maximum_gt_s: Option<f64>,
    pub current_lanes: Option<u32>,
    pub maximum_lanes: Option<u32>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuMemory {
    pub vendor: u32,
    pub device: u32,
    pub name: Option<String>,
    pub dedicated_bytes: Option<u64>,
    pub shared_bytes: Option<u64>,
    pub available_local_bytes: Option<u64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Sensor {
    pub label: String,
    pub celsius: Option<f32>,
    pub critical: Option<f32>,
}
pub fn read_value(path: impl AsRef<std::path::Path>) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
pub fn sensors() -> Vec<Sensor> {
    let mut sensors: Vec<Sensor> = Components::new_with_refreshed_list()
        .map(|v| {
            v.iter()
                .map(|c| Sensor {
                    label: c.label().into(),
                    celsius: c.temperature(),
                    critical: c.critical(),
                })
                .collect()
        })
        .unwrap_or_default();
    sensors.extend(crate::platform::gpu_sensors());
    sensors
}
pub fn discover() -> Hardware {
    let Ok(s) = System::new_all() else {
        return Hardware::default();
    };
    let cpus = s.cpus();
    let volumes = Disks::new_with_refreshed_list()
        .map(|disks| {
            disks
                .iter()
                .map(|d| Volume {
                    label: d.name().to_string_lossy().into(),
                    mount: d.mount_point().to_string_lossy().into(),
                    total: d.total_space(),
                    available: d.available_space(),
                    filesystem: d.file_system().to_string_lossy().into(),
                    kind: format!("{:?}", d.kind()),
                    removable: d.is_removable(),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut h = Hardware {
        cpu: cpus
            .first()
            .map(|c| c.brand().to_owned())
            .unwrap_or_else(|| "Unavailable".into()),
        vendor: cpus
            .first()
            .map(|c| c.vendor_id().into())
            .unwrap_or_default(),
        architecture: std::env::consts::ARCH.into(),
        physical_cores: System::physical_core_count().ok(),
        logical_threads: cpus.len(),
        memory_bytes: s.total_memory(),
        available_memory_bytes: s.available_memory(),
        os: System::long_os_version().ok(),
        kernel: System::kernel_version().ok(),
        volumes,
        sensors: sensors(),
        ..Default::default()
    };
    #[cfg(target_arch = "x86_64")]
    {
        for (name, enabled) in [
            ("SSE2", std::is_x86_feature_detected!("sse2")),
            ("AVX2", std::is_x86_feature_detected!("avx2")),
            ("AVX-512F", std::is_x86_feature_detected!("avx512f")),
            ("AES", std::is_x86_feature_detected!("aes")),
        ] {
            if enabled {
                h.instruction_sets.push(name.into());
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        h.motherboard = read_value("/sys/class/dmi/id/board_name");
        h.bios = read_value("/sys/class/dmi/id/bios_version");
        h.power_profile = read_value("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor");
        for i in 0..8 {
            let base = format!("/sys/devices/system/cpu/cpu0/cache/index{i}");
            if let (Some(level), Some(size), Some(kind)) = (
                read_value(format!("{base}/level")),
                read_value(format!("{base}/size")),
                read_value(format!("{base}/type")),
            ) {
                h.caches.push(format!("L{level} {kind}: {size}"));
            }
        }
        if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
            for e in entries.flatten() {
                let p = e.path();
                if read_value(p.join("type")).as_deref() == Some("Battery") {
                    for key in [
                        "status",
                        "capacity",
                        "cycle_count",
                        "energy_full",
                        "energy_full_design",
                        "charge_full",
                        "charge_full_design",
                    ] {
                        if let Some(v) = read_value(p.join(key)) {
                            h.health.push((format!("Battery {key}"), v));
                        }
                    }
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir("/sys/class/nvme") {
            for e in entries.flatten() {
                for key in ["model", "firmware_rev", "state"] {
                    if let Some(v) = read_value(e.path().join(key)) {
                        h.health.push((format!("NVMe {key}"), v));
                    }
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir("/sys/devices/system/edac/mc") {
            for e in entries.flatten() {
                for key in ["ce_count", "ue_count"] {
                    if let Some(v) = read_value(e.path().join(key)) {
                        h.health.push((format!("Memory controller {key}"), v));
                    }
                }
            }
        }
    }
    h.health.extend(crate::platform::storage_details());
    crate::platform::enrich(&mut h);
    h
}
pub fn available_memory() -> u64 {
    let Ok(mut s) = System::new() else { return 0 };
    s.refresh_memory();
    s.available_memory()
}
#[cfg(target_os = "linux")]
pub fn space_for(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // The path is NUL terminated and the kernel initializes the output on success.
    if unsafe { libc::statvfs(path.as_ptr(), info.as_mut_ptr()) } != 0 {
        return None;
    }
    let info = unsafe { info.assume_init() };
    info.f_bavail.checked_mul(info.f_frsize)
}
#[cfg(windows)]
pub fn space_for(path: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path = path.canonicalize().ok()?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0;
    // Canonical directory path and live output pointer; available bytes respects user quota.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}
#[cfg(not(any(target_os = "linux", windows)))]
pub fn space_for(path: &std::path::Path) -> Option<u64> {
    let target = path.canonicalize().ok()?;
    Disks::new_with_refreshed_list()
        .ok()?
        .iter()
        .filter(|d| {
            d.mount_point()
                .canonicalize()
                .is_ok_and(|mount| target.starts_with(mount))
        })
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_optional() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("value");
        assert_eq!(read_value(&p), None);
        std::fs::write(&p, "  42\n").unwrap();
        assert_eq!(read_value(&p), Some("42".into()));
    }
    #[test]
    fn discovers_real_memory() {
        let h = discover();
        assert!(h.memory_bytes > 0);
        assert!(h.logical_threads > 0);
    }
}
