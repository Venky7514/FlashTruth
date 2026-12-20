//! ATA SMART attribute records: vendor raw bytes are retained, never interpreted
//! as standardized NVMe counters. Threshold failure uses normalized values only.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attribute {
    pub id: u8,
    pub normalized: u8,
    pub worst: u8,
    pub raw_hex: String,
    pub raw_little_endian: u64,
    pub common_name: String,
    pub threshold: Option<u8>,
    pub threshold_failed: Option<bool>,
}
pub fn parse(data: &[u8], thresholds: Option<&[u8]>) -> Option<Vec<Attribute>> {
    if data.len() != 512
        || data.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0
        || data[..2] == [0, 0]
    {
        return None;
    }
    let thresholds =
        thresholds.filter(|t| t.len() == 512 && t.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0);
    let mut attrs = vec![];
    for entry in data[2..362].as_chunks::<12>().0.iter() {
        let id = entry[0];
        if id == 0 {
            continue;
        }
        let threshold = thresholds.and_then(|t| {
            t[2..362]
                .as_chunks::<12>()
                .0
                .iter()
                .find(|t| t[0] == id)
                .map(|t| t[1])
        });
        let raw = &entry[5..11];
        let mut value = [0; 8];
        value[..6].copy_from_slice(raw);
        attrs.push(Attribute {
            id,
            normalized: entry[3],
            worst: entry[4],
            raw_hex: raw.iter().rev().map(|v| format!("{v:02x}")).collect(),
            raw_little_endian: u64::from_le_bytes(value),
            common_name: match id {
                5 => "Commonly reallocated sectors",
                9 => "Commonly power-on time",
                12 => "Commonly power-cycle count",
                194 => "Commonly temperature",
                197 => "Commonly pending sectors",
                198 => "Commonly offline uncorrectable sectors",
                241 => "Vendor host-write counter",
                242 => "Vendor host-read counter",
                _ => "Vendor-specific attribute",
            }
            .into(),
            threshold,
            threshold_failed: threshold.filter(|&t| t > 0).map(|t| entry[3] <= t),
        });
    }
    Some(attrs)
}
pub fn fields(attributes: &[Attribute]) -> Vec<(String, String)> {
    attributes.iter().map(|a|(format!("ATA SMART {} · {}",a.id,a.common_name),format!("normalized {} / worst {}; vendor raw 0x{} (LE {}); threshold {}; {}; raw units require the manufacturer's definition",a.normalized,a.worst,a.raw_hex,a.raw_little_endian,a.threshold.map_or("Unavailable".into(),|t|t.to_string()),match a.threshold_failed{Some(true)=>"NORMALIZED THRESHOLD FAILED",Some(false)=>"normalized threshold not crossed",None=>"threshold unavailable"}))).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn checksum(b: &mut [u8; 512]) {
        b[511] = 0;
        b[511] = 0u8.wrapping_sub(b.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
    }
    #[test]
    fn normalized_threshold() {
        let mut d = [0; 512];
        d[0] = 1;
        d[2] = 197;
        d[5] = 10;
        d[6] = 8;
        d[7] = 3;
        checksum(&mut d);
        let mut t = [0; 512];
        t[0] = 1;
        t[2] = 197;
        t[3] = 15;
        checksum(&mut t);
        let a = parse(&d, Some(&t)).unwrap();
        assert_eq!(a[0].raw_little_endian, 3);
        assert_eq!(a[0].threshold_failed, Some(true));
        d[100] ^= 1;
        assert!(parse(&d, None).is_none());
    }
}
