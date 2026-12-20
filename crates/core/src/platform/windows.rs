//! Read-only Windows firmware, health and power queries; no elevation.
use crate::hardware::Hardware;
use serde::Deserialize;
use std::{
    collections::HashMap,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{
        IO::DeviceIoControl,
        Ioctl::IOCTL_STORAGE_QUERY_PROPERTY,
        SystemInformation::{GetSystemFirmwareTable, RSMB},
    },
};
fn nvme(index: u32) -> std::io::Result<[u8; 512]> {
    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .open(format!(r"\\.\PhysicalDrive{index}"))?;
    // STORAGE_PROPERTY_QUERY followed by STORAGE_PROTOCOL_SPECIFIC_DATA,
    // aligned for either input or output descriptor. NVMe SMART log page 2.
    let mut aligned = [0u64; 70];
    let p = aligned.as_mut_ptr().cast::<u8>();
    let b = unsafe { std::slice::from_raw_parts_mut(p, 560) };
    for (offset, value) in [
        (0, 50u32),
        (4, 0),
        (8, 3),
        (12, 2),
        (16, 2),
        (24, 40),
        (28, 512),
    ] {
        b[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut returned = 0;
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            IOCTL_STORAGE_QUERY_PROPERTY,
            p.cast(),
            560,
            p.cast(),
            560,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let b = unsafe { std::slice::from_raw_parts(p, 560) };
    let word = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
    let offset = 8usize
        .checked_add(word(24))
        .ok_or_else(|| std::io::Error::other("invalid health offset"))?;
    if returned < 48
        || word(0) != 48
        || word(4) != 48
        || word(28) != 512
        || offset < 48
        || offset + 512 > returned as usize
        || offset + 512 > b.len()
    {
        return Err(std::io::Error::other("invalid health descriptor"));
    }
    Ok(b[offset..offset + 512].try_into().unwrap())
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SmartData {
    vendor_specific: Vec<u8>,
}
pub fn storage_details() -> Vec<(String, String)> {
    let mut fields = vec![];
    for index in 0..32 {
        if let Ok(enabled) = trim(index) {
            fields.push((format!("Drive {index} · TRIM enabled"), enabled.to_string()));
        }
        match nvme(index) {
            Ok(b) => {
                if let Some(data) = super::parse_nvme_health(&b) {
                    fields.extend(
                        data.into_iter()
                            .map(|(k, v)| (format!("Drive {index} · {k}"), v)),
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => fields.push((
                format!("Drive {index} NVMe health"),
                format!(
                    "Unavailable ({:?}); device protocol or permissions may not support this query",
                    e.kind()
                ),
            )),
        }
    }
    if let Ok(wmi) = wmi::WMIConnection::with_namespace_path("ROOT\\WMI")
        && let Ok(rows) = wmi
            .raw_query::<SmartData>("SELECT VendorSpecific FROM MSStorageDriver_FailurePredictData")
    {
        for (i, row) in rows.iter().enumerate() {
            if let Some(attrs) = super::smart::parse(&row.vendor_specific, None) {
                fields.extend(
                    super::smart::fields(&attrs)
                        .into_iter()
                        .map(|(k, v)| (format!("ATA provider {i} · {k}"), v)),
                );
            }
        }
    }
    fields
}
fn query(connection: &wmi::WMIConnection, query: &str) -> Vec<HashMap<String, wmi::Variant>> {
    connection.raw_query(query).unwrap_or_default()
}
fn display(v: &wmi::Variant) -> Option<String> {
    use wmi::Variant::*;
    match v {
        String(s) => Some(s.clone()),
        UI1(n) => Some(n.to_string()),
        UI2(n) => Some(n.to_string()),
        UI4(n) => Some(n.to_string()),
        UI8(n) => Some(n.to_string()),
        I4(n) => Some(n.to_string()),
        Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
pub fn enrich(h: &mut Hardware) {
    h.gpu_memory = gpu_memory();
    h.pcie_links = pcie_links();
    extended_details(h);
    let mut power = windows_sys::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    if unsafe { windows_sys::Win32::System::Power::GetSystemPowerStatus(&mut power) } != 0 {
        h.health.push((
            "Power source".into(),
            match power.ACLineStatus {
                0 => "Battery",
                1 => "External power",
                _ => "Unavailable",
            }
            .into(),
        ));
    }
    let length = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if (8..=16 * 1024 * 1024).contains(&length) {
        let mut b = vec![0u8; length as usize];
        let got = unsafe { GetSystemFirmwareTable(RSMB, 0, b.as_mut_ptr().cast(), length) };
        if got == length {
            let size = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
            if size <= b.len() - 8 {
                super::smbios::apply(&b[8..8 + size], h);
            }
        }
    }
    if let Ok(wmi) = wmi::WMIConnection::new() {
        for (sql, heading) in [
            (
                "SELECT Manufacturer,Product FROM Win32_BaseBoard",
                "Motherboard",
            ),
            ("SELECT SMBIOSBIOSVersion FROM Win32_BIOS", "BIOS"),
            (
                "SELECT EstimatedChargeRemaining,BatteryStatus,DesignCapacity,FullChargeCapacity FROM Win32_Battery",
                "Battery",
            ),
        ] {
            for row in query(&wmi, sql) {
                for (k, v) in row {
                    if let Some(value) = display(&v) {
                        if heading == "Motherboard" && k == "Product" {
                            h.motherboard = Some(value.clone());
                        }
                        if heading == "BIOS" {
                            h.bios = Some(value.clone());
                        }
                        h.health.push((format!("{heading} · {k}"), value));
                    }
                }
            }
        }
    }
    if let Ok(wmi) = wmi::WMIConnection::with_namespace_path("ROOT\\cimv2\\power") {
        for row in query(
            &wmi,
            "SELECT ElementName FROM Win32_PowerPlan WHERE IsActive = TRUE",
        ) {
            if let Some(v) = row.get("ElementName").and_then(display) {
                h.power_profile = Some(v);
            }
        }
    }
    if let Ok(wmi) = wmi::WMIConnection::with_namespace_path("ROOT\\WMI") {
        for (sql, label) in [
            (
                "SELECT DesignedCapacity FROM BatteryStaticData",
                "Battery design capacity (mWh)",
            ),
            (
                "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity",
                "Battery full capacity (mWh)",
            ),
            ("SELECT CycleCount FROM BatteryCycleCount", "Battery cycles"),
        ] {
            for row in query(&wmi, sql) {
                for value in row.values().filter_map(display) {
                    h.health.push((label.into(), value));
                }
            }
        }
    }
    let design: Vec<f64> = h
        .health
        .iter()
        .filter(|(k, _)| k == "Battery design capacity (mWh)")
        .filter_map(|(_, v)| v.parse().ok())
        .collect();
    let full: Vec<f64> = h
        .health
        .iter()
        .filter(|(k, _)| k == "Battery full capacity (mWh)")
        .filter_map(|(_, v)| v.parse().ok())
        .collect();
    if !design.is_empty() && design.len() == full.len() && design.iter().all(|v| *v > 0.) {
        h.health.push((
            "Aggregate battery capacity degradation (%)".into(),
            format!(
                "{:.1}",
                (1. - full.iter().sum::<f64>() / design.iter().sum::<f64>()) * 100.
            ),
        ));
    }
}

fn gpu_memory() -> Vec<crate::hardware::GpuMemory> {
    use windows::{Win32::Graphics::Dxgi::*, core::Interface};
    let mut result = vec![];
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return result;
    };
    for index in 0..32 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let mut budget = None;
        if let Ok(adapter) = adapter.cast::<IDXGIAdapter3>() {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if unsafe {
                adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
            }
            .is_ok()
            {
                budget = Some(info.Budget.saturating_sub(info.CurrentUsage));
            }
        }
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        result.push(crate::hardware::GpuMemory {
            vendor: desc.VendorId,
            device: desc.DeviceId,
            name: Some(String::from_utf16_lossy(&desc.Description[..end])),
            dedicated_bytes: Some(desc.DedicatedVideoMemory as u64),
            shared_bytes: Some(desc.SharedSystemMemory as u64),
            available_local_bytes: budget,
        });
    }
    result
}

fn extended_details(h: &mut Hardware) {
    if let Ok(connection) = wmi::WMIConnection::new() {
        for row in query(
            &connection,
            "SELECT Level,InstalledSize FROM Win32_CacheMemory",
        ) {
            let level = row
                .get("Level")
                .and_then(display)
                .and_then(|x| x.parse::<u32>().ok());
            let size = row
                .get("InstalledSize")
                .and_then(display)
                .and_then(|x| x.parse::<u64>().ok());
            if let (Some(level @ 3..=5), Some(size)) = (level, size)
                && size > 0
            {
                h.caches
                    .push(format!("L{} firmware-reported: {}K", level - 2, size));
            }
        }
        for (sql, label) in [
            (
                "SELECT ErrorInfo,CorrectableError FROM Win32_MemoryArray",
                "Firmware memory error",
            ),
            (
                "SELECT PercentPerformanceLimit,PerformanceLimitFlags FROM Win32_PerfFormattedData_Counters_ProcessorInformation WHERE Name = '_Total'",
                "CPU performance limit (not proof of thermal throttling)",
            ),
        ] {
            let rows = query(&connection, sql);
            if rows.is_empty() {
                h.health
                    .push((label.into(), "Unavailable from OS provider".into()));
            }
            for row in rows {
                for (key, value) in row {
                    if let Some(value) = display(&value) {
                        h.health.push((format!("{label} · {key}"), value));
                    }
                }
            }
        }
    }
    if let Ok(connection) =
        wmi::WMIConnection::with_namespace_path("ROOT\\Microsoft\\Windows\\Storage")
    {
        for (sql, label) in [
            (
                "SELECT Number,Model,FirmwareVersion,BusType,LogicalSectorSize,PhysicalSectorSize,Size FROM MSFT_Disk",
                "Storage device",
            ),
            (
                "SELECT Temperature,ReadErrorsUncorrected,WriteErrorsUncorrected,Wear,PowerOnHours FROM MSFT_StorageReliabilityCounter",
                "Storage reliability",
            ),
        ] {
            let rows = query(&connection, sql);
            if rows.is_empty() {
                h.health.push((
                    label.into(),
                    "Unavailable; provider or permissions may limit access".into(),
                ));
            }
            for (index, row) in rows.into_iter().enumerate() {
                for (key, value) in row {
                    if let Some(mut value) = display(&value) {
                        if key == "BusType" {
                            value = match value.as_str() {
                                "1" => "SCSI",
                                "3" => "ATA",
                                "7" => "USB",
                                "8" => "RAID",
                                "10" => "SAS",
                                "11" => "SATA",
                                "12" => "SD",
                                "13" => "MMC",
                                "14" => "Virtual",
                                "15" => "File-backed virtual",
                                "16" => "Storage Spaces",
                                "17" => "NVMe",
                                _ => &value,
                            }
                            .into();
                        }
                        h.health.push((format!("{label} {index} · {key}"), value));
                    }
                }
            }
        }
    }
}
fn trim(index: u32) -> std::io::Result<bool> {
    use windows_sys::Win32::System::Ioctl::{
        PropertyStandardQuery, STORAGE_PROPERTY_QUERY, StorageDeviceTrimProperty,
    };
    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .open(format!(r"\\.\PhysicalDrive{index}"))?;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTrimProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    // Use raw bytes, not a Rust bool, until the driver response is validated.
    let mut out = [0u8; 12];
    let mut returned = 0;
    // SAFETY: valid live handle, correctly sized input/output buffers, synchronous request.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&query as *const STORAGE_PROPERTY_QUERY).cast(),
            std::mem::size_of_val(&query) as u32,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    if returned < 9 || out[8] > 1 {
        return Err(std::io::Error::other("invalid TRIM descriptor"));
    }
    Ok(out[8] != 0)
}
fn pcie_links() -> Vec<crate::hardware::PcieLink> {
    use windows_sys::Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::DEVPROP_TYPE_UINT32},
        Foundation::{DEVPROPKEY, INVALID_HANDLE_VALUE},
        NetworkManagement::WiFi::*,
    };
    let mut links = vec![];
    // SAFETY: read-only enumeration, null class filter, no borrowed OS pointers escape.
    unsafe {
        let set = SetupDiGetClassDevsW(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        );
        if set == INVALID_HANDLE_VALUE as isize {
            return links;
        }
        for index in 0..4096 {
            let mut info = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(set, index, &mut info) == 0 {
                break;
            }
            let property = |key: &DEVPROPKEY| -> Option<u32> {
                let mut value = 0u32;
                let mut kind = 0;
                let mut required = 0;
                let ok = SetupDiGetDevicePropertyW(
                    set,
                    &info,
                    key,
                    &mut kind,
                    (&mut value as *mut u32).cast(),
                    4,
                    &mut required,
                    0,
                );
                (ok != 0 && kind == DEVPROP_TYPE_UINT32 && required == 4 && value > 0)
                    .then_some(value)
            };
            let speed = |v: Option<u32>| {
                v.and_then(|v| match v {
                    1 => Some(2.5),
                    2 => Some(5.),
                    3 => Some(8.),
                    4 => Some(16.),
                    5 => Some(32.),
                    6 => Some(64.),
                    _ => None,
                })
            };
            let current_lanes = property(&DEVPKEY_PciDevice_CurrentLinkWidth);
            let maximum_lanes = property(&DEVPKEY_PciDevice_MaxLinkWidth);
            let current_gt_s = speed(property(&DEVPKEY_PciDevice_CurrentLinkSpeed));
            let maximum_gt_s = speed(property(&DEVPKEY_PciDevice_MaxLinkSpeed));
            if current_lanes.is_some() || maximum_lanes.is_some() || current_gt_s.is_some() {
                links.push(crate::hardware::PcieLink {
                    device: format!("PCIe device {index}"),
                    current_gt_s,
                    maximum_gt_s,
                    current_lanes,
                    maximum_lanes,
                });
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    links
}
