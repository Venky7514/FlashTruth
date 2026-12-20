//! Bounds-checked SMBIOS structures. Serial numbers, UUIDs and asset tags are never read.
use crate::hardware::{Hardware, MemoryModule};
fn u16at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn string(strings: &[&[u8]], index: u8) -> Option<String> {
    if index == 0 {
        return None;
    }
    let s = String::from_utf8_lossy(strings.get(index as usize - 1)?)
        .trim()
        .to_string();
    (!s.is_empty()
        && !s.eq_ignore_ascii_case("unknown")
        && !s.eq_ignore_ascii_case("not specified"))
    .then_some(s)
}
pub fn apply(table: &[u8], hardware: &mut Hardware) {
    let mut offset = 0;
    let mut channels = 0;
    while let Some(header) = table.get(offset..offset + 4) {
        let kind = header[0];
        let length = header[1] as usize;
        if length < 4 || offset + length > table.len() {
            break;
        }
        let data = &table[offset..offset + length];
        let start = offset + length;
        let Some(end) = table[start..]
            .windows(2)
            .position(|w| w == [0, 0])
            .map(|n| start + n)
        else {
            break;
        };
        let strings: Vec<_> = table[start..end].split(|b| *b == 0).collect();
        match kind {
            0 => {
                if hardware.bios.is_none() {
                    hardware.bios = data.get(5).and_then(|&i| string(&strings, i));
                }
            }
            2 => {
                if hardware.motherboard.is_none() {
                    hardware.motherboard = data.get(5).and_then(|&i| string(&strings, i));
                }
            }
            17 => {
                let size = u16at(data, 12);
                if size != Some(0) {
                    let capacity = match size {
                        Some(0xffff) | None => None,
                        Some(0x7fff) => {
                            u32at(data, 28).map(|v| (v as u64 & 0x7fff_ffff) * 1024 * 1024)
                        }
                        Some(v) if v & 0x8000 != 0 => Some((v as u64 & 0x7fff) * 1024),
                        Some(v) => Some(v as u64 * 1024 * 1024),
                    };
                    let speed = u16at(data, 32)
                        .filter(|&v| v > 0 && v != 0xffff)
                        .map(u32::from)
                        .or_else(|| u32at(data, 88).filter(|&v| v > 0));
                    let kind = data.get(18).map(|v| {
                        match v {
                            0x12 => "DDR",
                            0x13 => "DDR2",
                            0x18 => "DDR3",
                            0x1a => "DDR4",
                            0x22 => "DDR5",
                            0x1b => "LPDDR",
                            0x1c => "LPDDR2",
                            0x1d => "LPDDR3",
                            0x1e => "LPDDR4",
                            0x23 => "LPDDR5",
                            _ => "Other / unspecified",
                        }
                        .to_owned()
                    });
                    hardware.memory_modules.push(MemoryModule {
                        locator: data.get(16).and_then(|&i| string(&strings, i)),
                        capacity_bytes: capacity,
                        memory_type: kind,
                        configured_mt_s: speed,
                        manufacturer: data.get(23).and_then(|&i| string(&strings, i)),
                    });
                }
            }
            37 if data.get(6).is_some_and(|&n| n > 0) => channels += 1,
            _ => {}
        }
        offset = end + 2;
        if kind == 127 {
            break;
        }
    }
    if channels > 0 {
        hardware.memory_channels = Some(channels)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_without_serials() {
        let mut b = vec![0u8; 40];
        b[0] = 17;
        b[1] = 40;
        b[12..14].copy_from_slice(&8192u16.to_le_bytes());
        b[16] = 1;
        b[18] = 0x1a;
        b[23] = 2;
        b[24] = 3;
        b[32..34].copy_from_slice(&3200u16.to_le_bytes());
        b.extend_from_slice(b"DIMM A\0Vendor\0PRIVATE-SERIAL\0\0");
        let mut h = Hardware::default();
        apply(&b, &mut h);
        let m = &h.memory_modules[0];
        assert_eq!(m.capacity_bytes, Some(8 * 1024 * 1024 * 1024));
        assert_eq!(m.configured_mt_s, Some(3200));
        assert!(!serde_json::to_string(&h).unwrap().contains("PRIVATE"));
    }
    #[test]
    fn truncated() {
        let mut h = Hardware::default();
        apply(&[17, 255, 0, 0], &mut h);
        assert!(h.memory_modules.is_empty());
    }
}
