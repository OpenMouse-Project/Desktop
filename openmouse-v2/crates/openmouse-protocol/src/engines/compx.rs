//! 0xa0 handshake staging is mandatory: a bare GET returns stale buffer contents.
//! DPI 0x04: byte map repeats above 10000; mask bit = >12000 page, high flag = 10100..12000 or 20100..22000; checksum BE over bytes 3..49.
//! Polling 0x06: [09, 01, code, ~code]; 0x08/0x04/0x02/0x01 = 125/250/500/1000 Hz.
//! Power 0x05: checksum over bytes 3..11; debounce = byte10 * 2 ms; deep sleep split across high nibbles of bytes 4/5.
//! Battery: input 0x03 [03, model, 0x40, 01, value]; models 0x10/0x85 report tenths.

use crate::spec::DeviceSpec;
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, DpiStage, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub const QUERY_REPORT_ID: u8 = 0xA0;
pub const DPI_REPORT_ID: u8 = 0x04;
pub const POWER_REPORT_ID: u8 = 0x05;
pub const POLLING_REPORT_ID: u8 = 0x06;
pub const VERSION_REPORT_ID: u8 = 0x0B;
pub const DPI_STAGE_COUNT: usize = 6;
pub const DPI_MIN: u32 = 50;
pub const DPI_MAX: u32 = 22000;

/// Receiver pacing (measured upstream): writes closer than ~0.4-0.5 s apart
/// froze the 2.4 GHz link until replug; 1 s is the shortest safe gap.
pub const RECEIVER_MIN_WRITE_GAP: Duration = Duration::from_millis(1000);
/// Minimum gap between full settings scans on a receiver.
pub const RECEIVER_MIN_SCAN_GAP: Duration = Duration::from_millis(2000);

#[derive(Default)]
struct ReceiverPacing {
    last_write: Option<Instant>,
    last_scan: Option<Instant>,
}

fn receiver_pacing() -> &'static std::sync::Mutex<std::collections::HashMap<(u16, u16), ReceiverPacing>> {
    static PACING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(u16, u16), ReceiverPacing>>> = std::sync::OnceLock::new();
    PACING.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn remaining_gap(last: Option<Instant>, now: Instant, gap: Duration) -> Duration {
    match last {
        None => Duration::ZERO,
        Some(t) => gap.checked_sub(now.duration_since(t)).unwrap_or(Duration::ZERO),
    }
}

fn pace_receiver(vid: u16, pid: u16, gap: Duration, is_write: bool) {
    let remaining = {
        let map = receiver_pacing().lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.get(&(vid, pid));
        let last = entry.and_then(|p| if is_write { p.last_write } else { p.last_scan });
        remaining_gap(last, Instant::now(), gap)
    };
    // Never hold the registry lock across the sleep.
    if !cfg!(test) && !remaining.is_zero() {
        std::thread::sleep(remaining);
    }
    let mut map = receiver_pacing().lock().unwrap_or_else(|e| e.into_inner());
    let entry = map.entry((vid, pid)).or_default();
    if is_write {
        entry.last_write = Some(Instant::now());
    } else {
        entry.last_scan = Some(Instant::now());
    }
}

pub fn pace_receiver_write(vid: u16, pid: u16) {
    pace_receiver(vid, pid, RECEIVER_MIN_WRITE_GAP, true);
}

pub fn pace_receiver_scan(vid: u16, pid: u16) {
    pace_receiver(vid, pid, RECEIVER_MIN_SCAN_GAP, false);
}

const POLLING_CODES: [(u8, u32); 4] = [(0x08, 125), (0x04, 250), (0x02, 500), (0x01, 1000)];
const TENTHS_BATTERY_MODELS: [u8; 2] = [0x10, 0x85];
const KNOWN_RECEIVER_MODELS: [u8; 17] =
    [0x55, 0x10, 0x85, 0x4D, 0x4E, 0x01, 0x07, 0xBE, 0xB1, 0x02, 0x06, 0x08, 0x04, 0x0E, 0x24, 0xE5, 0xEA];

pub const DPI_STEP_MAP: &[(u32, u8)] = &[
    (50, 0x01), (100, 0x02), (150, 0x03), (200, 0x04), (250, 0x05), (300, 0x06),
    (350, 0x08), (400, 0x09), (450, 0x0a), (500, 0x0b), (550, 0x0c), (600, 0x0e),
    (650, 0x0f), (700, 0x10), (750, 0x11), (800, 0x12), (850, 0x13), (900, 0x15),
    (950, 0x16), (1000, 0x17), (1050, 0x18), (1100, 0x19), (1150, 0x1b), (1200, 0x1c),
    (1250, 0x1d), (1300, 0x1e), (1350, 0x1f), (1400, 0x20), (1450, 0x22), (1500, 0x23),
    (1550, 0x24), (1600, 0x25), (1650, 0x26), (1700, 0x27), (1750, 0x29), (1800, 0x2a),
    (1850, 0x2b), (1900, 0x2c), (1950, 0x2d), (2000, 0x2f), (2050, 0x30), (2100, 0x31),
    (2150, 0x32), (2200, 0x33), (2250, 0x34), (2300, 0x36), (2350, 0x37), (2400, 0x38),
    (2450, 0x39), (2500, 0x3a), (2550, 0x3b), (2600, 0x3d), (2650, 0x3e), (2700, 0x3f),
    (2750, 0x40), (2800, 0x41), (2850, 0x43), (2900, 0x44), (2950, 0x45), (3000, 0x46),
    (3050, 0x47), (3100, 0x48), (3150, 0x4a), (3200, 0x4b), (3250, 0x4c), (3300, 0x4d),
    (3350, 0x4e), (3400, 0x4f), (3450, 0x51), (3500, 0x52), (3550, 0x53), (3600, 0x54),
    (3650, 0x55), (3700, 0x57), (3750, 0x58), (3800, 0x59), (3850, 0x5a), (3900, 0x5b),
    (3950, 0x5c), (4000, 0x5e), (4050, 0x5f), (4100, 0x60), (4150, 0x61), (4200, 0x62),
    (4250, 0x63), (4300, 0x65), (4350, 0x66), (4400, 0x67), (4450, 0x68), (4500, 0x69),
    (4550, 0x6b), (4600, 0x6c), (4650, 0x6d), (4700, 0x6e), (4750, 0x6f), (4800, 0x70),
    (4850, 0x72), (4900, 0x73), (4950, 0x74), (5000, 0x75), (5050, 0x76), (5100, 0x77),
    (5150, 0x79), (5200, 0x7a), (5250, 0x7b), (5300, 0x7c), (5350, 0x7d), (5400, 0x7f),
    (5450, 0x80), (5500, 0x81), (5550, 0x82), (5600, 0x83), (5650, 0x84), (5700, 0x86),
    (5750, 0x87), (5800, 0x88), (5850, 0x89), (5900, 0x8a), (5950, 0x8b), (6000, 0x8d),
    (6050, 0x8e), (6100, 0x8f), (6150, 0x90), (6200, 0x91), (6250, 0x93), (6300, 0x94),
    (6350, 0x95), (6400, 0x96), (6450, 0x97), (6500, 0x98), (6550, 0x9a), (6600, 0x9b),
    (6650, 0x9c), (6700, 0x9d), (6750, 0x9e), (6800, 0x9f), (6850, 0xa1), (6900, 0xa2),
    (6950, 0xa3), (7000, 0xa4), (7050, 0xa5), (7100, 0xa7), (7150, 0xa8), (7200, 0xa9),
    (7250, 0xaa), (7300, 0xab), (7350, 0xac), (7400, 0xae), (7450, 0xaf), (7500, 0xb0),
    (7550, 0xb1), (7600, 0xb2), (7650, 0xb3), (7700, 0xb5), (7750, 0xb6), (7800, 0xb7),
    (7850, 0xb8), (7900, 0xb9), (7950, 0xbb), (8000, 0xbc), (8050, 0xbd), (8100, 0xbe),
    (8150, 0xbf), (8200, 0xc0), (8250, 0xc2), (8300, 0xc3), (8350, 0xc4), (8400, 0xc5),
    (8450, 0xc6), (8500, 0xc7), (8550, 0xc9), (8600, 0xca), (8650, 0xcb), (8700, 0xcc),
    (8750, 0xcd), (8800, 0xcf), (8850, 0xd0), (8900, 0xd1), (8950, 0xd2), (9000, 0xd3),
    (9050, 0xd4), (9100, 0xd6), (9150, 0xd7), (9200, 0xd8), (9250, 0xd9), (9300, 0xda),
    (9350, 0xdb), (9400, 0xdd), (9450, 0xde), (9500, 0xdf), (9550, 0xe0), (9600, 0xe1),
    (9650, 0xe3), (9700, 0xe4), (9750, 0xe5), (9800, 0xe6), (9850, 0xe7), (9900, 0xe8),
    (9950, 0xea), (10000, 0xeb), (10100, 0x76), (10200, 0x77), (10300, 0x79), (10400, 0x7a),
    (10500, 0x7b), (10600, 0x7c), (10700, 0x7d), (10800, 0x7f), (10900, 0x80), (11000, 0x81),
    (11100, 0x82), (11200, 0x83), (11300, 0x84), (11400, 0x86), (11500, 0x87), (11600, 0x88),
    (11700, 0x89), (11800, 0x8a), (11900, 0x8b), (12000, 0x8d), (12100, 0x8e), (12200, 0x8f),
    (12300, 0x90), (12400, 0x91), (12500, 0x93), (12600, 0x94), (12700, 0x95), (12800, 0x96),
    (12900, 0x97), (13000, 0x98), (13100, 0x9a), (13200, 0x9b), (13300, 0x9c), (13400, 0x9d),
    (13500, 0x9e), (13600, 0x9f), (13700, 0xa1), (13800, 0xa2), (13900, 0xa3), (14000, 0xa4),
    (14100, 0xa5), (14200, 0xa7), (14300, 0xa8), (14400, 0xa9), (14500, 0xaa), (14600, 0xab),
    (14700, 0xac), (14800, 0xae), (14900, 0xaf), (15000, 0xb0), (15100, 0xb1), (15200, 0xb2),
    (15300, 0xb3), (15400, 0xb5), (15500, 0xb6), (15600, 0xb7), (15700, 0xb8), (15800, 0xb9),
    (15900, 0xbb), (16000, 0xbc), (16100, 0xbd), (16200, 0xbe), (16300, 0xbf), (16400, 0xc0),
    (16500, 0xc2), (16600, 0xc3), (16700, 0xc4), (16800, 0xc5), (16900, 0xc6), (17000, 0xc7),
    (17100, 0xc9), (17200, 0xca), (17300, 0xcb), (17400, 0xcc), (17500, 0xcd), (17600, 0xcf),
    (17700, 0xd0), (17800, 0xd1), (17900, 0xd2), (18000, 0xd3), (18100, 0xd4), (18200, 0xd6),
    (18300, 0xd7), (18400, 0xd8), (18500, 0xd9), (18600, 0xda), (18700, 0xdb), (18800, 0xdd),
    (18900, 0xde), (19000, 0xdf), (19100, 0xe0), (19200, 0xe1), (19300, 0xe3), (19400, 0xe4),
    (19500, 0xe5), (19600, 0xe6), (19700, 0xe7), (19800, 0xe8), (19900, 0xea), (20000, 0xeb),
    (20100, 0xeb), (20200, 0x76), (20300, 0x76), (20400, 0x77), (20500, 0x77), (20600, 0x79),
    (20700, 0x79), (20800, 0x7a), (20900, 0x7a), (21000, 0x7b), (21100, 0x7b), (21200, 0x7c),
    (21300, 0x7c), (21400, 0x7d), (21500, 0x7d), (21600, 0x7f), (21700, 0x7f), (21800, 0x80),
    (21900, 0x80), (22000, 0x81),
];

pub fn report_len(report_id: u8) -> Option<usize> {
    match report_id {
        DPI_REPORT_ID => Some(0x38),
        POWER_REPORT_ID => Some(0x0F),
        POLLING_REPORT_ID => Some(0x09),
        0x08 => Some(0x3B),
        VERSION_REPORT_ID => Some(0x08),
        _ => None,
    }
}

/// Rounds up to the nearest table value: 50-step to 10000, 100-step above.
pub fn nearest_dpi(dpi: u32) -> u32 {
    let target = dpi.clamp(DPI_MIN, DPI_MAX);
    DPI_STEP_MAP
        .iter()
        .find(|&&(d, _)| d >= target)
        .map(|&(d, _)| d)
        .unwrap_or(DPI_MAX)
}

pub fn encode_dpi_byte(dpi: u32) -> u8 {
    let value = nearest_dpi(dpi);
    DPI_STEP_MAP
        .iter()
        .find(|&&(d, _)| d == value)
        .map(|&(_, b)| b)
        .unwrap_or(0x01)
}

fn lookup_dpi(byte: u8, lo: u32, hi: u32) -> Option<u32> {
    DPI_STEP_MAP
        .iter()
        .find(|&&(d, b)| b == byte && d >= lo && d <= hi)
        .map(|&(d, _)| d)
}

fn is_high_page(dpi: u32) -> bool {
    (10100..=12000).contains(&dpi) || (20100..=22000).contains(&dpi)
}

fn normalize_report(report_id: u8, data: &[u8]) -> Option<Vec<u8>> {
    let len = report_len(report_id)?;
    // Length byte is len + 2 on hidraw (id + length counted in); checksum is the gate.
    if data.len() >= 2 && data[0] == report_id && (data[1] as usize == len || data[1] as usize == len + 2) {
        Some(data.to_vec())
    } else if !data.is_empty() && (data[0] as usize == len || data[0] as usize == len + 2) {
        let mut full = vec![report_id];
        full.extend_from_slice(data);
        Some(full)
    } else {
        None
    }
}

pub fn build_query_request(report_id: u8, flag: u8) -> Option<Vec<u8>> {
    let len = report_len(report_id)?;
    Some(vec![QUERY_REPORT_ID, report_id, len as u8, 0x00, flag, 0x00, 0x00, 0x00])
}

pub fn query_ready(reply: &[u8]) -> bool {
    let ready = if reply.first() == Some(&QUERY_REPORT_ID) {
        reply.get(1)
    } else {
        reply.first()
    };
    ready == Some(&0x01)
}

#[derive(Debug, Clone, PartialEq)]
pub struct DpiConf {
    pub stages: [u32; DPI_STAGE_COUNT],
    pub active_hw: usize,
    pub angle_snap: bool,
    pub ripple: bool,
    pub enabled_mask: u8,
    pub base: Vec<u8>,
}

impl DpiConf {
    pub fn factory() -> Self {
        Self {
            stages: [800, 1600, 2400, 3200, 5000, 22000],
            active_hw: 2,
            angle_snap: false,
            ripple: true,
            enabled_mask: 0x3F,
            base: Vec::new(),
        }
    }
    pub fn enabled_stages(&self) -> Vec<usize> {
        if self.enabled_mask == 0 {
            (0..DPI_STAGE_COUNT).collect()
        } else {
            (0..DPI_STAGE_COUNT).filter(|&i| self.enabled_mask & (1u8 << i) != 0).collect()
        }
    }
}

fn dpi_checksum(buf: &[u8]) -> u32 {
    buf[3..50].iter().map(|&b| u32::from(b)).sum::<u32>() & 0xFFFF
}

pub fn build_dpi_report(conf: &DpiConf, wired_short: bool) -> Vec<u8> {
    let mut buf = vec![0u8; 56];
    let has_base = conf.base.len() >= 52 && conf.base[0] == DPI_REPORT_ID && conf.base[1] == 0x38;
    if has_base {
        let n = conf.base.len().min(56);
        buf[..n].copy_from_slice(&conf.base[..n]);
    } else {
        for &i in &[25usize, 29, 33, 34, 35, 38, 39, 40, 42, 43, 46, 47, 48] {
            buf[i] = 0xFF;
        }
        buf[44] = 0x40;
        buf[49] = 0x02;
    }
    buf[0] = DPI_REPORT_ID;
    buf[1] = 0x38;
    buf[2] = 0x01;
    buf[3] = (buf[3] & 0xF0) | u8::from(conf.angle_snap);
    buf[4] = (buf[4] & 0xF0) | u8::from(conf.ripple);
    buf[5] = conf.enabled_mask;
    let mut mask = buf[6];
    let mut mirrored = buf[7];
    for i in 0..DPI_STAGE_COUNT {
        let dpi = conf.stages[i];
        if dpi == 0 && has_base {
            continue;
        }
        let bit = 1u8 << i;
        if dpi > 12000 {
            mask |= bit;
            mirrored |= bit;
        } else {
            mask &= !bit;
            mirrored &= !bit;
        }
        buf[8 + i] = encode_dpi_byte(dpi);
        buf[16 + i] = u8::from(is_high_page(dpi));
    }
    buf[6] = mask;
    buf[7] = mirrored;
    buf[24] = (conf.active_hw + 1) as u8;
    let sum = dpi_checksum(&buf);
    buf[50] = (sum >> 8) as u8;
    buf[51] = (sum & 0xFF) as u8;
    if wired_short {
        buf.truncate(52);
    }
    buf
}

pub fn decode_dpi_report(data: &[u8]) -> Option<DpiConf> {
    let buf = normalize_report(DPI_REPORT_ID, data)?;
    if buf.len() < 52 || buf[2] != 0x01 {
        return None;
    }
    let expected = ((u32::from(buf[50])) << 8) | u32::from(buf[51]);
    if dpi_checksum(&buf) != expected {
        return None;
    }
    let mut stages = [0u32; DPI_STAGE_COUNT];
    for i in 0..DPI_STAGE_COUNT {
        let byte = buf[8 + i];
        let mask_set = buf[6] & (1u8 << i) != 0;
        let high_set = buf[16 + i] == 0x01;
        let (lo, hi) = match (mask_set, high_set) {
            (true, true) => (20100, 22000),
            (true, false) => (12100, 20000),
            (false, true) => (10100, 12000),
            (false, false) => (DPI_MIN, 10000),
        };
        let dpi = lookup_dpi(byte, lo, hi).or_else(|| lookup_dpi(byte, DPI_MIN, 10000));
        match dpi {
            Some(d) => stages[i] = d,
            None => {
                if buf[5] & (1u8 << i) != 0 {
                    return None;
                }
                stages[i] = 0;
            }
        }
    }
    let active_hw = (buf[24].clamp(1, 6) - 1) as usize;
    Some(DpiConf {
        stages,
        active_hw,
        angle_snap: buf[3] & 0x0F == 0x01,
        ripple: buf[4] & 0x0F == 0x01,
        enabled_mask: buf[5],
        base: buf[..buf.len().min(56)].to_vec(),
    })
}

pub fn build_polling_report(hz: u32) -> Option<Vec<u8>> {
    let code = POLLING_CODES.iter().find(|&&(_, h)| h == hz).map(|&(c, _)| c)?;
    Some(vec![POLLING_REPORT_ID, 0x09, 0x01, code, 0xFF - code, 0, 0, 0, 0])
}

pub fn decode_polling_report(data: &[u8]) -> Option<u32> {
    let buf = normalize_report(POLLING_REPORT_ID, data)?;
    if buf.len() < 5 {
        return None;
    }
    let code = buf[3];
    if code ^ buf[4] != 0xFF {
        return None;
    }
    POLLING_CODES.iter().find(|&&(c, _)| c == code).map(|&(_, h)| h)
}

#[derive(Debug, Clone, PartialEq)]
pub struct PowerConf {
    pub debounce_ms: u32,
    pub deep_sleep_min: u32,
    pub sleep_seconds: u32,
    pub base: Vec<u8>,
}

fn power_checksum(buf: &[u8]) -> u32 {
    buf[3..11].iter().map(|&b| u32::from(b)).sum()
}

pub fn decode_power_report(data: &[u8]) -> Option<PowerConf> {
    let buf = normalize_report(POWER_REPORT_ID, data)?;
    if buf.len() < 13 || buf[2] != 0x01 {
        return None;
    }
    let expected = ((u32::from(buf[11])) << 8) | u32::from(buf[12]);
    if power_checksum(&buf) != expected {
        return None;
    }
    let sleep_seconds = u32::from(buf[9]) * 30;
    let debounce_ms = u32::from(buf[10]) * 2;
    if !(30..=1800).contains(&sleep_seconds) || sleep_seconds % 30 != 0 {
        return None;
    }
    if !(4..=50).contains(&debounce_ms) || debounce_ms % 2 != 0 {
        return None;
    }
    let deep_sleep_min = u32::from(buf[4] & 0xF0) | u32::from(buf[5] >> 4);
    Some(PowerConf {
        debounce_ms,
        deep_sleep_min,
        sleep_seconds,
        base: buf[..buf.len().min(15)].to_vec(),
    })
}

pub fn build_power_report(conf: &PowerConf, debounce_ms: Option<u32>, deep_sleep_min: Option<u32>, sleep_seconds: Option<u32>, wired_short: bool) -> ProtocolResult<Vec<u8>> {
    if conf.base.len() < 13 {
        return Err(ProtocolError::Protocol("compx power base missing".into()));
    }
    let mut buf = vec![0u8; 15];
    let n = conf.base.len().min(15);
    buf[..n].copy_from_slice(&conf.base[..n]);
    if let Some(ms) = debounce_ms {
        if !(4..=50).contains(&ms) || ms % 2 != 0 {
            return Err(ProtocolError::Protocol(format!("compx debounce must be even 4..50 ms, got {ms}")));
        }
        buf[10] = (ms / 2) as u8;
    }
    if let Some(min) = deep_sleep_min {
        if !(1..=60).contains(&min) {
            return Err(ProtocolError::Protocol(format!("compx deep sleep must be 1..60 min, got {min}")));
        }
        buf[4] = ((min & 0xF0) as u8) | (buf[4] & 0x0F);
        buf[5] = (((min & 0x0F) << 4) as u8) | (buf[5] & 0x0F);
    }
    if let Some(sec) = sleep_seconds {
        if !(30..=1800).contains(&sec) || sec % 30 != 0 {
            return Err(ProtocolError::Protocol(format!("compx sleep must be 30..1800 s in 30 s steps, got {sec}")));
        }
        buf[9] = (sec / 30) as u8;
    }
    let sum = power_checksum(&buf);
    buf[11] = (sum >> 8) as u8;
    buf[12] = (sum & 0xFF) as u8;
    if wired_short {
        buf.truncate(13);
    }
    Ok(buf)
}

pub fn decode_firmware_version(data: &[u8]) -> Option<u16> {
    let buf = normalize_report(VERSION_REPORT_ID, data)?;
    if buf.len() < 4 {
        return None;
    }
    Some(((u16::from(buf[2])) << 8) | u16::from(buf[3]))
}

pub fn parse_receiver_battery(pkt: &[u8]) -> Option<(u8, Option<u8>)> {
    if pkt.len() < 5 || pkt[0] != 0x03 || !KNOWN_RECEIVER_MODELS.contains(&pkt[1]) {
        return None;
    }
    let model = pkt[1];
    if pkt[2] != 0x40 || pkt[3] != 0x01 {
        return Some((model, None));
    }
    let value = pkt[4];
    let pct = if TENTHS_BATTERY_MODELS.contains(&model) {
        (value <= 10).then(|| value * 10)
    } else {
        (value <= 100).then_some(value)
    };
    Some((model, pct))
}

#[derive(Debug, Clone)]
pub struct CompxEngine {
    pub specs: Vec<DeviceSpec>,
    pub active_spec: Option<DeviceSpec>,
    pub query_wait_ms: u64,
    pub settle_ms: u64,
    pub battery_wait_ms: u64,
    active_pid: u16,
    dpi_cache: Option<DpiConf>,
    power_cache: Option<PowerConf>,
    readback_works: bool,
    receiver_model: Option<u8>,
    battery_cache: Option<(u8, Instant)>,
}

impl Default for CompxEngine {
    fn default() -> Self {
        Self {
            specs: crate::spec::default_specs(),
            active_spec: None,
            query_wait_ms: 100,
            settle_ms: 300,
            battery_wait_ms: 1200,
            active_pid: 0,
            dpi_cache: None,
            power_cache: None,
            readback_works: false,
            receiver_model: None,
            battery_cache: None,
        }
    }
}

impl CompxEngine {
    pub fn from_spec(spec: DeviceSpec) -> Self {
        Self { specs: vec![spec.clone()], active_spec: Some(spec), ..Self::default() }
    }

    pub fn receiver_model(&self) -> Option<u8> {
        self.receiver_model
    }

    fn spec_for(&self, vid: u16, pid: u16) -> Option<&DeviceSpec> {
        // Only compx-family specs may claim a device for this engine; bundled
        // informational specs for other families must never hijack scoring.
        crate::spec::find_spec(&self.specs, vid, pid).filter(|s| s.family == crate::spec::ProtocolFamily::Compx)
    }

    fn wireless(&self) -> bool {
        self.active_pid == 0xFA60
    }

    fn short_report(&self) -> bool {
        matches!(self.active_pid, 0xFA55 | 0xFA61)
    }

    fn wait(&self, ms: u64) {
        if ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
    }

    fn settle(&self) {
        self.wait(self.settle_ms);
    }

    fn pace_write(&self) {
        if self.wireless() {
            let vid = self.active_spec.as_ref().map(|s| s.vid).unwrap_or(0x1D57);
            pace_receiver_write(vid, self.active_pid);
        }
    }

    fn query_wait(&self) -> u64 {
        if self.query_wait_ms == 0 {
            0
        } else if self.wireless() {
            520
        } else {
            100
        }
    }

    fn query_report(&self, t: &mut dyn HidTransport, report_id: u8, flag: u8) -> Option<Vec<u8>> {
        let len = report_len(report_id)?;
        let request = build_query_request(report_id, flag)?;
        // 8 attempts: staging answers only once movement wakes the mouse.
        let attempts = if self.wireless() { 8 } else { 3 };
        for _ in 0..attempts {
            self.pace_write();
            t.set_feature(&request).ok()?;
            self.wait(self.query_wait());
            let ready = t.get_feature(QUERY_REPORT_ID, 8).ok()?;
            if !query_ready(&ready) {
                continue;
            }
            if let Ok(reply) = t.get_feature(report_id, len) {
                return Some(reply);
            }
        }
        None
    }

    fn read_dpi(&mut self, t: &mut dyn HidTransport) -> Option<DpiConf> {
        let raw = self.query_report(t, DPI_REPORT_ID, 0x01)?;
        let conf = decode_dpi_report(&raw)?;
        self.readback_works = true;
        self.dpi_cache = Some(conf.clone());
        Some(conf)
    }

    fn read_polling(&self, t: &mut dyn HidTransport) -> Option<u32> {
        let raw = self.query_report(t, POLLING_REPORT_ID, 0x01)?;
        decode_polling_report(&raw)
    }

    fn read_power(&mut self, t: &mut dyn HidTransport) -> Option<PowerConf> {
        let raw = self.query_report(t, POWER_REPORT_ID, 0x01)?;
        let conf = decode_power_report(&raw)?;
        self.power_cache = Some(conf.clone());
        Some(conf)
    }

    fn read_version(&self, t: &mut dyn HidTransport) -> Option<u16> {
        let raw = self.query_report(t, VERSION_REPORT_ID, 0x00)?;
        decode_firmware_version(&raw)
    }

    fn drain_battery(&mut self, t: &mut dyn HidTransport) -> Option<u8> {
        if let Some((pct, at)) = self.battery_cache {
            if at.elapsed() < Duration::from_secs(30) {
                return Some(pct);
            }
        }
        if self.battery_wait_ms == 0 {
            return self.battery_cache.map(|(p, _)| p);
        }
        let deadline = Instant::now() + Duration::from_millis(self.battery_wait_ms);
        while Instant::now() < deadline {
            if let Ok(Some(pkt)) = t.input(50) {
                if let Some((model, pct)) = parse_receiver_battery(&pkt) {
                    self.receiver_model = Some(model);
                    if let Some(p) = pct {
                        self.battery_cache = Some((p, Instant::now()));
                        return Some(p);
                    }
                }
            }
        }
        self.battery_cache.map(|(p, _)| p)
    }
    fn dpi_for_edit(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<DpiConf> {
        if let Some(conf) = self.read_dpi(t) {
            return Ok(conf);
        }
        if self.readback_works {
            return Err(ProtocolError::Protocol(
                "compx did not answer the DPI read; wake the mouse and try again".into(),
            ));
        }
        self.dpi_cache.clone().ok_or_else(|| {
            ProtocolError::Protocol("compx DPI table unreadable".into())
        })
    }

    fn power_for_edit(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<PowerConf> {
        if let Some(conf) = self.read_power(t) {
            return Ok(conf);
        }
        self.power_cache.clone().ok_or_else(|| {
            ProtocolError::Protocol("compx power report unreadable".into())
        })
    }

    fn write_dpi(&mut self, t: &mut dyn HidTransport, conf: &DpiConf) -> ProtocolResult<()> {
        let report = build_dpi_report(conf, self.short_report());
        self.pace_write();
        t.set_feature(&report)?;
        self.dpi_cache = Some(conf.clone());
        self.settle();
        Ok(())
    }

    fn write_power(&mut self, t: &mut dyn HidTransport, debounce_ms: Option<u32>, deep_sleep_min: Option<u32>, sleep_seconds: Option<u32>) -> ProtocolResult<()> {
        let conf = self.power_for_edit(t)?;
        let report = build_power_report(&conf, debounce_ms, deep_sleep_min, sleep_seconds, self.short_report())?;
        self.pace_write();
        t.set_feature(&report)?;
        let mut updated = conf.clone();
        if let Some(ms) = debounce_ms {
            updated.debounce_ms = ms;
        }
        if let Some(min) = deep_sleep_min {
            updated.deep_sleep_min = min;
        }
        if let Some(sec) = sleep_seconds {
            updated.sleep_seconds = sec;
        }
        updated.base = {
            let mut b = report.clone();
            b.resize(15, 0);
            b
        };
        self.power_cache = Some(updated);
        self.settle();
        Ok(())
    }
}

impl DeviceDriver for CompxEngine {
    fn name(&self) -> &str { "compx" }
    fn brand(&self) -> &str { "Attack Shark" }
    fn score(&self, vid: u16, pid: u16, _product: &str) -> Option<u32> {
        self.spec_for(vid, pid).map(|_| 85)
    }
    fn connect_and_read(
        &mut self,
        t: &mut dyn HidTransport,
        info: &openmouse_hid::DeviceInfo,
    ) -> ProtocolResult<DeviceReadout> {
        let spec = self
            .spec_for(info.vid, info.pid)
            .cloned()
            .ok_or_else(|| ProtocolError::Unsupported("no compx spec for device".into()))?;
        self.active_spec = Some(spec.clone());
        self.active_pid = info.pid;
        if self.wireless() {
            pace_receiver_scan(info.vid, info.pid);
        }
        let dpi = self.read_dpi(t).ok_or_else(|| {
            ProtocolError::Protocol("compx DPI report unreadable (mouse asleep or out of range)".into())
        })?;
        let polling = self.read_polling(t).or_else(|| self.read_polling(t));
        let power = self.read_power(t);
        let version = self.read_version(t).or_else(|| self.read_version(t));
        let battery = self.drain_battery(t);

        let enabled = dpi.enabled_stages();
        let listed: Vec<DpiStage> = enabled
            .iter()
            .map(|&hw| DpiStage { dpi: dpi.stages[hw], x: None, y: None, lod: None })
            .collect();
        let active_listed = enabled.iter().position(|&hw| hw == dpi.active_hw).unwrap_or(0);
        let product = match self.receiver_model {
            Some(0x55) => "Attack Shark X11".to_string(),
            Some(0x10) => "Attack Shark R1".to_string(),
            _ => info.product.clone().unwrap_or_else(|| spec.name.clone()),
        };
        let mut r = DeviceReadout::new(
            DeviceKey::from_vid_pid(info.vid, info.pid),
            product,
            &spec.brand,
            "compx",
            false,
        );
        r.battery_pct = battery;
        r.values_verified = true;
        r.controls.push(ControlSpec::dpi_stages(
            listed,
            active_listed,
            spec.dpi_min,
            spec.dpi_max,
            spec.dpi_step,
        ));
        if let Some(hz) = polling {
            r.controls.push(ControlSpec::choice(
                "polling_rate",
                "Polling rate",
                "Sensor",
                json!(hz),
                spec.polling_rates.iter().map(|v| (json!(v), format!("{v} Hz"))).collect(),
            ));
        }
        r.controls.push(ControlSpec::toggle("angle_snap", "Angle snapping", "Sensor", dpi.angle_snap));
        r.controls.push(ControlSpec::toggle("ripple_control", "Ripple control", "Sensor", dpi.ripple));
        if let Some(p) = &power {
            r.controls.push(
                ControlSpec::number("debounce", "Debounce", "Buttons", f64::from(p.debounce_ms), 4.0, 50.0, 2.0)
                    .with_unit("ms"),
            );
            r.controls.push(
                ControlSpec::number("sleep_seconds", "Sleep timeout", "Advanced", f64::from(p.sleep_seconds), 30.0, 1800.0, 30.0)
                    .with_unit("s"),
            );
            r.controls.push(
                ControlSpec::number(
                    "x.shark.deep_sleep",
                    "Deep sleep",
                    "Advanced",
                    f64::from(p.deep_sleep_min),
                    1.0,
                    60.0,
                    1.0,
                )
                .with_unit("min"),
            );
        }
        if let Some(v) = version {
            r.controls.push(ControlSpec::info(
                "firmware",
                "Firmware",
                "Sensor",
                json!(format!("{}.{low:02x}", v >> 8, low = v & 0xFF)),
            ));
        }
        Ok(r.finish())
    }
    fn read_control_back(
        &mut self,
        t: &mut dyn HidTransport,
        control_id: &str,
        base: &DeviceReadout,
    ) -> Result<DeviceReadout, ProtocolError> {
        fn fallback_info(base: &DeviceReadout, vid: u16, pid: u16) -> openmouse_hid::DeviceInfo {
            openmouse_hid::DeviceInfo { vid, pid, product: Some(base.name.clone()), path: String::new(), usage_page: 1, usage: 2 }
        }
        let (vid, pid) = DeviceKey::parse(base.key.as_str()).unwrap_or((0, 0));
        if self.active_pid == 0 {
            self.active_pid = pid;
            if let Some(spec) = self.spec_for(vid, pid).cloned() {
                self.active_spec = Some(spec);
            }
        }
        if !self.wireless() {
            return self.connect_and_read(t, &fallback_info(base, vid, pid));
        }
        let mut out = base.clone();
        let set_val = |r: &mut DeviceReadout, id: &str, v: Value| {
            if let Some(c) = r.controls.iter_mut().find(|c| c.id == id) {
                c.current = v.clone();
            }
            r.values.insert(id.to_string(), v);
        };
        match control_id {
            "polling_rate" => {
                let hz = self.read_polling(t).ok_or_else(|| ProtocolError::Protocol("compx polling readback unreadable".into()))?;
                set_val(&mut out, "polling_rate", json!(hz));
            }
            "debounce" | "sleep_seconds" | "x.shark.deep_sleep" => {
                let p = self.read_power(t).ok_or_else(|| ProtocolError::Protocol("compx power readback unreadable".into()))?;
                set_val(&mut out, "debounce", json!(f64::from(p.debounce_ms)));
                set_val(&mut out, "sleep_seconds", json!(f64::from(p.sleep_seconds)));
                set_val(&mut out, "x.shark.deep_sleep", json!(f64::from(p.deep_sleep_min)));
            }
            _ if control_id == "dpi" || control_id == "dpi_active" || control_id == "angle_snap" || control_id == "ripple_control" || control_id.starts_with("dpi_stage.") => {
                let Some(spec) = self.active_spec.clone() else {
                    return self.connect_and_read(t, &fallback_info(base, vid, pid));
                };
                let conf = self.read_dpi(t).ok_or_else(|| ProtocolError::Protocol("compx DPI readback unreadable".into()))?;
                let enabled = conf.enabled_stages();
                let listed: Vec<DpiStage> = enabled
                    .iter()
                    .map(|&hw| DpiStage { dpi: conf.stages[hw], x: None, y: None, lod: None })
                    .collect();
                let active_listed = enabled.iter().position(|&hw| hw == conf.active_hw).unwrap_or(0);
                let active_dpi = listed.get(active_listed).map(|s| s.dpi).unwrap_or(0);
                if let Some(slot) = out.controls.iter_mut().find(|c| c.id == "dpi") {
                    *slot = ControlSpec::dpi_stages(listed, active_listed, spec.dpi_min, spec.dpi_max, spec.dpi_step);
                }
                set_val(&mut out, "dpi", json!(active_dpi));
                set_val(&mut out, "angle_snap", json!(conf.angle_snap));
                set_val(&mut out, "ripple_control", json!(conf.ripple));
            }
            _ => return self.connect_and_read(t, &fallback_info(base, vid, pid)),
        }
        out.values_verified = true;
        Ok(out.finish())
    }
    fn write_control(
        &mut self,
        t: &mut dyn HidTransport,
        control_id: &str,
        value: &Value,
    ) -> ProtocolResult<()> {
        let verified = self.active_spec.as_ref().map(|s| s.write_verified).unwrap_or(false);
        if !verified && std::env::var("OPENMOUSE_ALLOW_PROVISIONAL").as_deref() != Ok("1") {
            return Err(ProtocolError::Unsupported("Provisional protocol: writes disabled until verified with `omctl sniff` (override with OPENMOUSE_ALLOW_PROVISIONAL=1)".into()));
        }
        let num = |v: &Value| -> ProtocolResult<f64> {
            v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))
        };
        let flag = |v: &Value| -> ProtocolResult<bool> {
            match v {
                Value::Bool(b) => Ok(*b),
                _ => Ok(num(v)? != 0.0),
            }
        };
        match control_id {
            "polling_rate" => {
                let hz = num(value)? as u32;
                let report = build_polling_report(hz).ok_or_else(|| {
                    ProtocolError::Unsupported(format!("compx polling {hz} Hz unsupported"))
                })?;
                self.pace_write();
                t.set_feature(&report)?;
                self.settle();
                Ok(())
            }
            "dpi" => {
                let v = nearest_dpi(num(value)? as u32);
                let mut conf = self.dpi_for_edit(t)?;
                conf.stages[conf.active_hw] = v;
                self.write_dpi(t, &conf)
            }
            "dpi_active" => {
                let listed = num(value)? as usize;
                let mut conf = self.dpi_for_edit(t)?;
                let enabled = conf.enabled_stages();
                let hw = *enabled.get(listed).ok_or_else(|| {
                    ProtocolError::Protocol(format!("compx has no listed DPI stage {listed}"))
                })?;
                conf.active_hw = hw;
                self.write_dpi(t, &conf)
            }
            "angle_snap" => {
                let mut conf = self.dpi_for_edit(t)?;
                conf.angle_snap = flag(value)?;
                self.write_dpi(t, &conf)
            }
            "ripple_control" => {
                let mut conf = self.dpi_for_edit(t)?;
                conf.ripple = flag(value)?;
                self.write_dpi(t, &conf)
            }
            "debounce" => self.write_power(t, Some(num(value)? as u32), None, None),
            "x.shark.deep_sleep" => self.write_power(t, None, Some(num(value)? as u32), None),
            "sleep_seconds" => self.write_power(t, None, None, Some(num(value)? as u32)),
            other if other.starts_with("dpi_stage.") => {
                let listed: usize = other
                    .strip_prefix("dpi_stage.")
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| ProtocolError::Protocol("bad stage id".into()))?;
                let v = nearest_dpi(num(value)? as u32);
                let mut conf = self.dpi_for_edit(t)?;
                let enabled = conf.enabled_stages();
                let hw = *enabled.get(listed).ok_or_else(|| {
                    ProtocolError::Protocol(format!("compx has no listed DPI stage {listed}"))
                })?;
                conf.stages[hw] = v;
                self.write_dpi(t, &conf)
            }
            other => Err(ProtocolError::Unsupported(format!("compx cannot write {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::ScriptedTransport;
    use crate::types::ControlKind;

    fn info() -> openmouse_hid::DeviceInfo {
        openmouse_hid::DeviceInfo {
            vid: 0x1D57,
            pid: 0xFA60,
            product: Some("2.4G Wireless Device".into()),
            path: "/dev/hidraw2".into(),
            usage_page: 1,
            usage: 2,
        }
    }

    fn ready_reply() -> Vec<u8> {
        vec![QUERY_REPORT_ID, 0x01, 0, 0, 0, 0, 0, 0]
    }

    fn power_bytes() -> Vec<u8> {
        let mut b = vec![0u8; 15];
        b[0] = POWER_REPORT_ID;
        b[1] = 0x0F;
        b[2] = 0x01;
        b[4] = 0x13;
        b[5] = 0x04;
        b[9] = 20;
        b[10] = 8;
        let sum = power_checksum(&b);
        b[11] = (sum >> 8) as u8;
        b[12] = (sum & 0xFF) as u8;
        b
    }

    fn script_query(report_id: u8, reply: Vec<u8>) -> Vec<(Vec<u8>, Vec<u8>)> {
        vec![
            (vec![QUERY_REPORT_ID, report_id], vec![0u8; 8]),
            (vec![QUERY_REPORT_ID], ready_reply()),
            (vec![report_id], reply),
        ]
    }

    // Serializes tests that toggle OPENMOUSE_ALLOW_PROVISIONAL (process-wide env).
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn fast_engine() -> CompxEngine {
        CompxEngine { query_wait_ms: 0, settle_ms: 0, battery_wait_ms: 0, ..CompxEngine::default() }
    }

    #[test]
    fn dpi_byte_map_matches_v1_vectors() {
        assert_eq!(encode_dpi_byte(50), 0x01);
        assert_eq!(encode_dpi_byte(800), 0x12);
        assert_eq!(encode_dpi_byte(1000), 0x17);
        assert_eq!(encode_dpi_byte(1600), 0x25);
        assert_eq!(encode_dpi_byte(5000), 0x75);
        assert_eq!(encode_dpi_byte(10000), 0xEB);
        assert_eq!(encode_dpi_byte(10100), 0x76);
        assert_eq!(encode_dpi_byte(12000), 0x8D);
        assert_eq!(encode_dpi_byte(22000), 0x81);
        assert_eq!(nearest_dpi(10025), 10100);
        assert_eq!(nearest_dpi(49), 50);
        assert_eq!(nearest_dpi(99999), 22000);
    }

    #[test]
    fn dpi_report_build_decode_roundtrip() {
        let report = build_dpi_report(&DpiConf::factory(), false);
        assert_eq!(report.len(), 56);
        assert_eq!(&report[0..3], &[0x04, 0x38, 0x01]);
        assert_eq!(report[24], 3, "active stage 3 (1-based)");
        assert_eq!(report[5], 0x3F);
        assert_eq!(report[8], 0x12, "800 dpi byte");
        assert_eq!(report[13], 0x81, "22000 dpi byte");
        assert_eq!(report[21], 0x01, "22000 is high-page");
        assert_eq!(report[6] & 0x20, 0x20, "22000 sets the >12000 mask bit");
        assert_eq!(report[6] & 0x1F, 0);
        let decoded = decode_dpi_report(&report).expect("decodes");
        assert_eq!(decoded.stages, [800, 1600, 2400, 3200, 5000, 22000]);
        assert_eq!(decoded.active_hw, 2);
        assert!(decoded.ripple);
        assert!(!decoded.angle_snap);
        let stripped = decode_dpi_report(&report[1..]).expect("stripped decodes");
        assert_eq!(stripped.stages, decoded.stages);
        let short = build_dpi_report(&DpiConf::factory(), true);
        assert_eq!(short.len(), 52);
        assert_eq!(decode_dpi_report(&short).expect("short decodes").stages, decoded.stages);
    }

    #[test]
    fn dpi_report_accepts_len_plus_two_length_byte() {
        let mut report = build_dpi_report(&DpiConf::factory(), false);
        report[1] = 0x3A;
        let decoded = decode_dpi_report(&report).expect("len+2 form decodes");
        assert_eq!(decoded.stages, [800, 1600, 2400, 3200, 5000, 22000]);
    }
    #[test]
    fn dpi_report_rejects_bad_checksum() {
        let mut report = build_dpi_report(&DpiConf::factory(), false);
        report[8] ^= 0xFF;
        assert!(decode_dpi_report(&report).is_none());
    }

    #[test]
    fn polling_report_vectors() {
        assert_eq!(build_polling_report(500), Some(vec![6, 9, 1, 0x02, 0xFD, 0, 0, 0, 0]));
        assert_eq!(build_polling_report(125), Some(vec![6, 9, 1, 0x08, 0xF7, 0, 0, 0, 0]));
        assert_eq!(build_polling_report(1000).map(|r| decode_polling_report(&r)), Some(Some(1000)));
        let mut bad = build_polling_report(1000).expect("1000 supported");
        bad[4] = 0x00;
        assert_eq!(decode_polling_report(&bad), None);
        assert_eq!(build_polling_report(300), None);
    }

    #[test]
    fn power_report_roundtrip() {
        let decoded = decode_power_report(&power_bytes()).expect("power decodes");
        assert_eq!(decoded.debounce_ms, 16);
        assert_eq!(decoded.deep_sleep_min, 16);
        assert_eq!(decoded.sleep_seconds, 600);
        let changed = build_power_report(&decoded, Some(20), Some(30), None, false).expect("build");
        let again = decode_power_report(&changed).expect("changed decodes");
        assert_eq!(again.debounce_ms, 20);
        assert_eq!(again.deep_sleep_min, 30);
        assert_eq!(again.sleep_seconds, 600, "untouched fields preserved");
        assert!(build_power_report(&decoded, Some(15), None, None, false).is_err(), "odd debounce rejected");
    }

    #[test]
    fn receiver_battery_parsing() {
        assert_eq!(parse_receiver_battery(&[0x03, 0x10, 0x40, 0x01, 8]), Some((0x10, Some(80))));
        assert_eq!(parse_receiver_battery(&[0x03, 0x55, 0x40, 0x01, 73]), Some((0x55, Some(73))));
        assert_eq!(parse_receiver_battery(&[0x03, 0x55, 0x40, 0x01, 200]), Some((0x55, None)));
        assert_eq!(parse_receiver_battery(&[0x02, 0x55, 0x40, 0x01, 73]), None);
        assert_eq!(parse_receiver_battery(&[0x03, 0x99, 0x40, 0x01, 73]), None);
    }

    #[test]
    fn compx_read_via_query_handshake() {
        let dpi_report = build_dpi_report(&DpiConf::factory(), false);
        let mut responders = Vec::new();
        responders.extend(script_query(DPI_REPORT_ID, dpi_report));
        responders.extend(script_query(POLLING_REPORT_ID, build_polling_report(1000).expect("report")));
        responders.extend(script_query(POWER_REPORT_ID, power_bytes()));
        responders.extend(script_query(VERSION_REPORT_ID, vec![0x0B, 0x08, 0x01, 0x07]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        let r = d.connect_and_read(&mut t, &info()).expect("readout");
        assert_eq!(r.value("polling_rate"), Some(&json!(1000)));
        assert_eq!(r.value("debounce"), Some(&json!(16.0)));
        assert_eq!(r.value("x.shark.deep_sleep"), Some(&json!(16.0)));
        assert_eq!(r.value("firmware"), Some(&json!("1.07")));
        let dpi = r.control("dpi").expect("dpi control");
        assert_eq!(dpi.current, json!(2400));
        match &dpi.kind {
            ControlKind::DpiStages { stages, active, min, max, .. } => {
                assert_eq!(stages.len(), 6);
                assert_eq!(*active, 2);
                assert_eq!(stages[5].dpi, 22000);
                assert_eq!(*min, 50);
                assert_eq!(*max, 22000);
            }
            other => panic!("expected DpiStages kind, got {other:?}"),
        }
        assert_eq!(t.features[0][0], QUERY_REPORT_ID);
        assert_eq!(t.features[0][1], DPI_REPORT_ID);
        assert_eq!(t.features[0][2], 0x38);
    }

    #[test]
    fn receiver_pacing_gap_calculation() {
        let now = Instant::now();
        let gap = Duration::from_millis(1000);
        assert_eq!(remaining_gap(None, now, gap), Duration::ZERO);
        assert_eq!(remaining_gap(Some(now), now, gap), gap);
        assert_eq!(remaining_gap(Some(now - Duration::from_millis(400)), now, gap), Duration::from_millis(600));
        assert_eq!(remaining_gap(Some(now - Duration::from_secs(2)), now, gap), Duration::ZERO);
    }

    #[test]
    fn pace_receiver_write_does_not_sleep_in_tests() {
        let start = Instant::now();
        pace_receiver_write(0x1D57, 0xFA60);
        pace_receiver_write(0x1D57, 0xFA60);
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn read_control_back_polling_only_queries_polling() {
        let mut responders = Vec::new();
        responders.extend(script_query(DPI_REPORT_ID, build_dpi_report(&DpiConf::factory(), false)));
        responders.extend(script_query(POLLING_REPORT_ID, build_polling_report(1000).expect("report")));
        responders.extend(script_query(POWER_REPORT_ID, power_bytes()));
        responders.extend(script_query(VERSION_REPORT_ID, vec![0x0B, 0x08, 0x01, 0x07]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        let base = d.connect_and_read(&mut t, &info()).expect("base readout");
        assert_eq!(base.value("polling_rate"), Some(&json!(1000)));
        let mut t2 = ScriptedTransport::new(script_query(POLLING_REPORT_ID, build_polling_report(500).expect("report")));
        let out = d.read_control_back(&mut t2, "polling_rate", &base).expect("targeted readback");
        assert_eq!(out.value("polling_rate"), Some(&json!(500)));
        assert!(out.values_verified);
        assert_eq!(out.value("debounce"), base.value("debounce"));
    }

    #[test]
    fn compx_write_stage_dpi_resends_full_table() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("OPENMOUSE_ALLOW_PROVISIONAL", "1");
        let mut responders = script_query(DPI_REPORT_ID, build_dpi_report(&DpiConf::factory(), false));
        responders.push((vec![DPI_REPORT_ID], vec![DPI_REPORT_ID, 0x38]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        d.active_pid = 0xFA60;
        d.write_control(&mut t, "dpi_stage.1", &json!(3200)).expect("write stage");
        let sent = t.features.last().expect("wire write");
        assert_eq!(sent[0], DPI_REPORT_ID);
        let decoded = decode_dpi_report(sent).expect("sent report decodes");
        assert_eq!(decoded.stages, [800, 3200, 2400, 3200, 5000, 22000], "only stage 1 changed");
        std::env::remove_var("OPENMOUSE_ALLOW_PROVISIONAL");
    }

    #[test]
    fn compx_write_polling_and_active_stage() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("OPENMOUSE_ALLOW_PROVISIONAL", "1");
        let mut responders = vec![(vec![POLLING_REPORT_ID], build_polling_report(500).expect("report"))];
        responders.extend(script_query(DPI_REPORT_ID, build_dpi_report(&DpiConf::factory(), false)));
        responders.push((vec![DPI_REPORT_ID], vec![DPI_REPORT_ID, 0x38]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        d.active_pid = 0xFA60;
        d.write_control(&mut t, "polling_rate", &json!(500)).expect("write polling");
        assert_eq!(t.features[0], build_polling_report(500).expect("report"));
        d.write_control(&mut t, "dpi_active", &json!(4)).expect("write active");
        let sent = t.features.last().expect("wire write");
        assert_eq!(sent[24], 5, "listed stage 4 -> hardware stage 5 (1-based)");
        std::env::remove_var("OPENMOUSE_ALLOW_PROVISIONAL");
    }

    #[test]
    fn compx_battery_drain_uses_receiver_packet() {
        let mut responders = Vec::new();
        responders.extend(script_query(DPI_REPORT_ID, build_dpi_report(&DpiConf::factory(), false)));
        responders.extend(script_query(POLLING_REPORT_ID, build_polling_report(1000).expect("report")));
        responders.extend(script_query(POWER_REPORT_ID, power_bytes()));
        responders.extend(script_query(VERSION_REPORT_ID, vec![0x0B, 0x08, 0x01, 0x07]));
        let mut t = ScriptedTransport::new(responders);
        t.inputs.push_back(vec![0x03, 0x10, 0x40, 0x01, 8]);
        let mut d = fast_engine();
        d.battery_wait_ms = 50;
        let r = d.connect_and_read(&mut t, &info()).expect("readout");
        assert_eq!(r.battery_pct, Some(80), "R1 tenths battery");
        assert_eq!(r.name, "Attack Shark R1");
        assert_eq!(d.receiver_model(), Some(0x10));
    }
    #[test]
    fn compx_disabled_stage_is_not_listed_or_addressable() {
        let mut conf = DpiConf::factory();
        conf.enabled_mask = 0x37;
        conf.active_hw = 4;
        let mut responders = script_query(DPI_REPORT_ID, build_dpi_report(&conf, false));
        responders.extend(script_query(POLLING_REPORT_ID, build_polling_report(1000).expect("report")));
        responders.extend(script_query(POWER_REPORT_ID, power_bytes()));
        responders.extend(script_query(VERSION_REPORT_ID, vec![0x0B, 0x08, 0x01, 0x07]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        let r = d.connect_and_read(&mut t, &info()).expect("readout");
        match &r.control("dpi").expect("dpi").kind {
            ControlKind::DpiStages { stages, active, .. } => {
                assert_eq!(stages.len(), 5);
                assert_eq!(*active, 3, "hardware stage 4 is listed index 3");
            }
            other => panic!("expected DpiStages kind, got {other:?}"),
        }
    }

    #[test]
    fn compx_score_matches_r1_only() {
        let d = CompxEngine::default();
        assert_eq!(d.score(0x1D57, 0xFA60, ""), Some(85));
        assert_eq!(d.score(0x1D57, 0xFA55, ""), Some(85));
        assert_eq!(d.score(0x046D, 0xC547, ""), None);
    }

    #[test]
    fn compx_blocks_unverified_write_by_default() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::remove_var("OPENMOUSE_ALLOW_PROVISIONAL");
        let mut t = ScriptedTransport::new(vec![]);
        let mut spec = crate::spec::bundled_specs().remove(0);
        spec.write_verified = false;
        let mut d = CompxEngine::from_spec(spec);
        d.query_wait_ms = 0;
        d.settle_ms = 0;
        d.battery_wait_ms = 0;
        match d.write_control(&mut t, "dpi", &json!(1600)) {
            Err(ProtocolError::Unsupported(msg)) => {
                assert!(msg.contains("Provisional"), "{msg}");
            }
            other => panic!("expected provisional block, got {other:?}"),
        }
        assert!(t.features.is_empty(), "nothing reached the transport");
    }

    #[test]
    fn compx_allows_write_when_verified_flag_true() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::remove_var("OPENMOUSE_ALLOW_PROVISIONAL");
        let mut spec = crate::spec::bundled_specs().remove(0);
        spec.write_verified = true;
        let mut d = CompxEngine::from_spec(spec);
        d.query_wait_ms = 0;
        d.settle_ms = 0;
        let mut t = ScriptedTransport::new(vec![(
            vec![POLLING_REPORT_ID],
            build_polling_report(1000).expect("report"),
        )]);
        d.write_control(&mut t, "polling_rate", &json!(1000)).expect("verified write passes");
        assert_eq!(t.features.len(), 1);
    }
}
