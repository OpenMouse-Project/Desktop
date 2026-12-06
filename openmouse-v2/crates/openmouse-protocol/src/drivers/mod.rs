pub mod generic;
pub mod keyboard;
pub mod logitech;
pub mod razer;
pub mod via;

pub use serde_json::json;

/// HID++ long packet (20 bytes): [0x11, dev_idx, sub_id, address, params...]
pub fn hidpp_long(dev_idx: u8, sub_id: u8, address: u8, params: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; 20];
    p[0] = 0x11; p[1] = dev_idx; p[2] = sub_id; p[3] = address;
    let n = params.len().min(16);
    p[4..4 + n].copy_from_slice(&params[..n]);
    p
}

/// HID++ short packet (7 bytes): [0x10, dev_idx, sub_id, address, p0, p1, p2]
pub fn hidpp_short(dev_idx: u8, sub_id: u8, address: u8, params: &[u8]) -> Vec<u8> {
    let mut p = vec![0x10, dev_idx, sub_id, address, 0, 0, 0];
    for (i, b) in params.iter().take(3).enumerate() { p[4 + i] = *b; }
    p
}

pub fn f64_of(v: &serde_json::Value) -> Option<f64> { v.as_f64() }
pub fn u64_of(v: &serde_json::Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_f64().map(|f| f as u64))
}
pub fn i64_of(v: &serde_json::Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
}
