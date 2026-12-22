//! Read-only platform health queries. No write/admin mutation commands are exposed.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod nvml;
#[cfg(windows)]
#[path = "platform/nvml_windows.rs"]
mod nvml;
pub mod smart;
pub mod smbios;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
use crate::hardware::read_value;

#[cfg(any(windows, target_os = "linux", test))]
fn valid_nvml_temperature(value: u32) -> bool {
    (1..200).contains(&value)
}

#[test]
fn nvml_temperature_boundaries() {
    for (value, valid) in [
        (0, false),
        (1, true),
        (199, true),
        (200, false),
        (u32::MAX, false),
    ] {
        assert_eq!(valid_nvml_temperature(value), valid, "{value}");
    }
}

/// Decode only standardized NVMe SMART/Health log fields. SATA attribute IDs are
/// vendor-specific and deliberately never passed through this decoder.
pub fn parse_nvme_health(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    if bytes.len() != 512 {
        return None;
    }
    let mut fields = vec![
        (
            "NVMe critical warnings".into(),
            format!("0x{:02x}", bytes[0]),
        ),
        ("NVMe available spare (%)".into(), bytes[3].to_string()),
        ("NVMe spare threshold (%)".into(), bytes[4].to_string()),
        ("NVMe percentage used".into(), bytes[5].to_string()),
    ];
    let kelvin = u16::from_le_bytes([bytes[1], bytes[2]]);
    if kelvin > 0 {
        fields.push((
            "NVMe temperature (°C)".into(),
            format!("{:.2}", kelvin as f64 - 273.15),
        ));
    }
    for (label, offset, scale) in [
        ("NVMe host reads (bytes)", 32, 512000u128),
        ("NVMe host writes (bytes)", 48, 512000),
        ("NVMe power cycles", 112, 1),
        ("NVMe power-on hours", 128, 1),
        ("NVMe unsafe shutdowns", 144, 1),
        ("NVMe media errors", 160, 1),
        ("NVMe error log entries", 176, 1),
    ] {
        let raw: u128 = u128::from_le_bytes(bytes[offset..offset + 16].try_into().ok()?);
        fields.push((
            label.into(),
            raw.checked_mul(scale)
                .map_or("Counter overflow".into(), |n| n.to_string()),
        ));
    }
    Some(fields)
}
#[cfg(target_os = "linux")]
#[repr(C)]
#[derive(Default)]
struct NvmeAdmin {
    opcode: u8,
    flags: u8,
    reserved: u16,
    nsid: u32,
    cdw2: u32,
    cdw3: u32,
    metadata: u64,
    address: u64,
    metadata_len: u32,
    data_len: u32,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
    timeout_ms: u32,
    result: u32,
}
#[cfg(target_os = "linux")]
fn nvme_log(path: &std::path::Path) -> std::io::Result<[u8; 512]> {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::open(path)?;
    let mut bytes = [0u8; 512];
    let mut command = NvmeAdmin {
        opcode: 0x02,
        nsid: u32::MAX,
        address: bytes.as_mut_ptr() as u64,
        data_len: 512,
        cdw10: (127 << 16) | 0x02,
        timeout_ms: 1000,
        ..Default::default()
    };
    // Linux UAPI NVME_IOCTL_ADMIN_CMD: _IOWR('N', 0x41, nvme_admin_cmd).
    // The kernel receives a valid 72-byte repr(C) struct and a live writable
    // 512-byte buffer. Opcode 0x02 only reads the SMART log; no disk writes.
    // The descriptor and both buffers remain live until the synchronous call returns.
    const _: () = assert!(std::mem::size_of::<NvmeAdmin>() == 72);
    let status =
        unsafe { libc::ioctl(file.as_raw_fd(), 0xc0484e41 as libc::c_ulong, &mut command) };
    if status < 0 {
        Err(std::io::Error::last_os_error())
    } else if status != 0 {
        Err(std::io::Error::other(format!("NVMe status {status:#x}")))
    } else {
        Ok(bytes)
    }
}
#[cfg(target_os = "linux")]
pub fn storage_details() -> Vec<(String, String)> {
    let mut fields = vec![];
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/nvme") {
            for e in entries.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with("nvme") || !name[4..].chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let path = std::path::Path::new("/dev").join(name.as_ref());
                match nvme_log(&path){Ok(b)=>if let Some(mut data)=parse_nvme_health(&b){fields.append(&mut data)},Err(e)=>fields.push(("NVMe health log".into(),format!("Unavailable ({:?}); OS access to controller health logs is restricted. No elevation requested.",e.kind())))}
            }
        }
        if let Ok(entries) = std::fs::read_dir("/sys/class/block") {
            for e in entries.flatten() {
                let p = e.path();
                if p.join("partition").exists() {
                    continue;
                }
                if !p.join("device").exists() {
                    continue;
                }
                let model =
                    read_value(p.join("device/model")).unwrap_or_else(|| "Storage device".into());
                for (key, label) in [
                    ("queue/logical_block_size", "logical sector bytes"),
                    ("queue/physical_block_size", "physical sector bytes"),
                    ("queue/discard_max_bytes", "maximum discard bytes"),
                    ("device/firmware_rev", "firmware"),
                    ("device/current_link_speed", "current PCIe speed"),
                    ("device/current_link_width", "current PCIe width"),
                ] {
                    if let Some(value) = read_value(p.join(key)) {
                        fields.push((format!("{model} · {label}"), value));
                    }
                }
            }
        }
    }
    fields
}
#[cfg(not(any(target_os = "linux", windows)))]
pub fn storage_details() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(windows)]
pub fn storage_details() -> Vec<(String, String)> {
    windows::storage_details()
}
pub fn enrich(h: &mut crate::hardware::Hardware) {
    #[cfg(target_os = "linux")]
    linux::enrich(h);
    #[cfg(windows)]
    windows::enrich(h);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = h;
    }
}

pub fn memory_filesystem(path: &std::path::Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::memory_filesystem(path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}
pub fn gpu_sensors() -> Vec<crate::hardware::Sensor> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        nvml::sensors()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nvme_standard_fields() {
        let mut b = [0; 512];
        b[0] = 4;
        b[1..3].copy_from_slice(&300u16.to_le_bytes());
        b[3] = 99;
        b[32..48].copy_from_slice(&123u128.to_le_bytes());
        let f = parse_nvme_health(&b).unwrap();
        assert!(f.contains(&("NVMe critical warnings".into(), "0x04".into())));
        assert!(f.contains(&("NVMe host reads (bytes)".into(), "62976000".into())));
        assert!(f.contains(&("NVMe temperature (°C)".into(), "26.85".into())));
        assert!(parse_nvme_health(&b[..511]).is_none());
    }
}
