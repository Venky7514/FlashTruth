use crate::hardware::{GpuMemory, Hardware, PcieLink, read_value};
use std::{fs::File, os::fd::AsRawFd, path::Path};
#[repr(C)]
struct SgIo {
    interface_id: i32,
    direction: i32,
    cmd_len: u8,
    sense_len: u8,
    iovec_count: u16,
    data_len: u32,
    data: *mut std::ffi::c_void,
    command: *mut u8,
    sense: *mut u8,
    timeout: u32,
    flags: u32,
    pack_id: i32,
    usr: *mut std::ffi::c_void,
    status: u8,
    masked_status: u8,
    msg_status: u8,
    sense_written: u8,
    host_status: u16,
    driver_status: u16,
    residual: i32,
    duration: u32,
    info: u32,
}
fn ata_log(path: &Path, feature: u8) -> std::io::Result<[u8; 512]> {
    let file = File::open(path)?;
    let mut data = [0u8; 512];
    let mut sense = [0u8; 64];
    let mut command = [0u8; 16];
    command[0] = 0x85;
    command[1] = 4 << 1;
    command[2] = 0x2e;
    command[4] = feature;
    command[6] = 1;
    command[10] = 0x4f;
    command[12] = 0xc2;
    command[14] = 0xb0;
    let mut request = SgIo {
        interface_id: b'S' as i32,
        direction: -3,
        cmd_len: 16,
        sense_len: 64,
        iovec_count: 0,
        data_len: 512,
        data: data.as_mut_ptr().cast(),
        command: command.as_mut_ptr(),
        sense: sense.as_mut_ptr(),
        timeout: 1000,
        flags: 0,
        pack_id: 0,
        usr: std::ptr::null_mut(),
        status: 0,
        masked_status: 0,
        msg_status: 0,
        sense_written: 0,
        host_status: 0,
        driver_status: 0,
        residual: 0,
        duration: 0,
        info: 0,
    };
    // SG_IO, ATA PASS THROUGH (16), PIO data-in. Only SMART READ DATA (D0)
    // and READ THRESHOLDS (D1) are accepted; buffers remain live synchronously.
    if !matches!(feature, 0xd0 | 0xd1) {
        return Err(std::io::Error::other("non-read SMART operation rejected"));
    }
    if unsafe { libc::ioctl(file.as_raw_fd(), 0x2285, &mut request) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if request.host_status != 0 || request.residual != 0 {
        return Err(std::io::Error::other("incomplete ATA health transfer"));
    }
    if request.status != 0 {
        let mut good = false;
        if matches!(sense[0] & 0x7f, 0x72 | 0x73) {
            let mut i = 8usize;
            while i + 2 <= request.sense_written as usize {
                let len = sense[i + 1] as usize + 2;
                if i + len > request.sense_written as usize {
                    break;
                }
                if sense[i] == 9 && len >= 14 {
                    good = sense[i + 13] & 0x21 == 0;
                }
                i += len;
            }
        }
        if !good {
            return Err(std::io::Error::other("ATA health command rejected"));
        }
    }
    Ok(data)
}
fn number(path: impl AsRef<Path>) -> Option<u64> {
    read_value(path)?.parse().ok()
}
fn hex(path: impl AsRef<Path>) -> Option<u32> {
    u32::from_str_radix(read_value(path)?.trim_start_matches("0x"), 16).ok()
}
fn speed(path: impl AsRef<Path>) -> Option<f64> {
    read_value(path)?.split_whitespace().next()?.parse().ok()
}
pub fn enrich(h: &mut Hardware) {
    if let Ok(table) = std::fs::read("/sys/firmware/dmi/tables/DMI") {
        super::smbios::apply(&table, h)
    } else {
        h.health.push((
            "SMBIOS memory modules".into(),
            "Unavailable: firmware-table access is restricted; no elevation requested".into(),
        ));
    }
    if let Ok(devices) = std::fs::read_dir("/sys/bus/pci/devices") {
        for entry in devices.flatten() {
            let p = entry.path();
            let class = hex(p.join("class")).unwrap_or(0);
            if class >> 16 != 3 && class >> 16 != 1 {
                continue;
            }
            let vendor = hex(p.join("vendor")).unwrap_or(0);
            let device = hex(p.join("device")).unwrap_or(0);
            h.pcie_links.push(PcieLink {
                device: format!("PCI {:04x}:{:04x} class {:06x}", vendor, device, class),
                current_gt_s: speed(p.join("current_link_speed")),
                maximum_gt_s: speed(p.join("max_link_speed")),
                current_lanes: number(p.join("current_link_width")).map(|v| v as u32),
                maximum_lanes: number(p.join("max_link_width")).map(|v| v as u32),
            });
        }
    }
    if let Ok(devices) = std::fs::read_dir("/sys/class/drm") {
        for entry in devices.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("card") || !name[4..].chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let p = entry.path().join("device");
            if let (Some(vendor), Some(device)) = (hex(p.join("vendor")), hex(p.join("device"))) {
                let mut total = number(p.join("mem_info_vram_total"));
                let mut used = number(p.join("mem_info_vram_used"));
                if vendor == 0x10de
                    && let Ok(device_path) = p.canonicalize()
                    && let Some(bus) = device_path.file_name().and_then(|v| v.to_str())
                    && let Some(reading) = super::nvml::memory(bus)
                {
                    total = Some(reading.total);
                    used = Some(reading.total.saturating_sub(reading.free));
                    if let Some(flags) = reading.clock_events {
                        h.health.push(("NVIDIA clock-event reasons (NVML mask; includes idle/power/thermal causes)".into(), format!("0x{flags:x}")));
                    }
                }
                h.gpu_memory.push(GpuMemory {
                    vendor,
                    device,
                    name: None,
                    dedicated_bytes: total,
                    shared_bytes: number(p.join("mem_info_gtt_total")),
                    available_local_bytes: total.zip(used).map(|(a, b)| a.saturating_sub(b)),
                });
            }
        }
    }
    if let Ok(devices) = std::fs::read_dir("/sys/class/block") {
        for entry in devices.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("sd") || entry.path().join("partition").exists() {
                continue;
            }
            let path = Path::new("/dev").join(name.as_ref());
            match ata_log(&path,0xd0){Ok(data)=>{let thresholds=ata_log(&path,0xd1).ok();if let Some(attrs)=super::smart::parse(&data,thresholds.as_ref().map(|b|b.as_slice())){h.health.extend(super::smart::fields(&attrs));}else{h.health.push(("ATA SMART".into(),"Unavailable: invalid checksum or unsupported response".into()));}},Err(e)=>h.health.push(("ATA SMART".into(),format!("Unavailable ({:?}); controller support or access permissions may restrict read-only health queries",e.kind()))),}
        }
    }
    if let Ok(supplies) = std::fs::read_dir("/sys/class/power_supply") {
        for e in supplies.flatten() {
            let p = e.path();
            if read_value(p.join("type")).as_deref() == Some("Battery") {
                let design = number(p.join("energy_full_design"))
                    .or_else(|| number(p.join("charge_full_design")));
                let full = number(p.join("energy_full")).or_else(|| number(p.join("charge_full")));
                if let (Some(design), Some(full)) = (design, full)
                    && design > 0
                {
                    h.health.push((
                        "Battery capacity retention (%)".into(),
                        format!("{:.1}", full as f64 / design as f64 * 100.),
                    ));
                    h.health.push((
                        "Battery capacity degradation (%)".into(),
                        format!("{:.1}", (1. - full as f64 / design as f64) * 100.),
                    ));
                }
            } else if let Some(online) = number(p.join("online")) {
                h.health
                    .push(("External power connected".into(), (online != 0).to_string()));
            }
        }
    }
}

/// Identify volatile filesystems even when the disk enumeration omits them.
pub fn memory_filesystem(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // The kernel writes the output only on success; the CString remains live.
    if unsafe { libc::statfs(path.as_ptr(), info.as_mut_ptr()) } != 0 {
        return false;
    }
    let info = unsafe { info.assume_init() };
    matches!(info.f_type, 0x01021994 | 0x858458f6 | 0x958458f6)
}
