//! 0xa0 handshake staging is mandatory: a bare GET returns stale buffer contents.
//! DPI 0x04: byte map repeats above 10000; mask bit = >12000 page, high flag = 10100..12000 or 20100..22000; checksum BE over bytes 3..49.
//! Polling 0x06: [09, 01, code, ~code]; 0x08/0x04/0x02/0x01 = 125/250/500/1000 Hz.
//! Power 0x05: checksum over bytes 3..11; debounce = byte10 * 2 ms; deep sleep split across high nibbles of bytes 4/5.
//! Battery: input 0x03 [03, model, 0x40, 01, value]; models 0x10/0x85 report tenths.

use crate::spec::DeviceSpec;
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, DpiStage, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::{Value, json};
use std::time::{Duration, Instant, UNIX_EPOCH, SystemTime};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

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

const POLLING_CODES: [(u8, u32); 4] = [(0x08, 125), (0x04, 250), (0x02, 500), (0x01, 1000)];
const TENTHS_BATTERY_MODELS: [u8; 2] = [0x10, 0x85];
const KNOWN_RECEIVER_MODELS: [u8; 18] =
    [0x55, 0x10, 0x85, 0x4D, 0x4E, 0x01, 0x07, 0xBE, 0xB1, 0x02, 0x06, 0x08, 0x04, 0x0E, 0x24, 0xE5, 0xEA, 0x20];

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
    let has_base = conf.base.len() >= 52 && conf.base[0] == DPI_REPORT_ID && (conf.base[1] == 0x38 || conf.base[1] == 0x3A);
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
        base: {
            let mut base = buf[..buf.len().min(56)].to_vec();
            if base.len() >= 2 {
                base[1] = 0x38;
            }
            base
        },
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

const CACHE_FRESH_TTL: Duration = Duration::from_secs(120);

#[derive(Debug, Clone)]
pub struct CompxEngine {
    pub specs: Vec<DeviceSpec>,
    pub active_spec: Option<DeviceSpec>,
    pub query_wait_ms: u64,
    pub settle_ms: u64,
    pub battery_wait_ms: u64,
    active_pid: u16,
    dpi_cache: Option<DpiConf>,
    dpi_cache_at: Option<Instant>,
    power_cache: Option<PowerConf>,
    power_cache_at: Option<Instant>,
    polling_cache: Option<u32>,
    firmware_cache: Option<u16>,
    #[allow(dead_code)]
    enrich_stage: u8,
    readback_works: bool,
    receiver_model: Option<u8>,
    battery_cache: Option<(u8, Instant, u64)>,
}

impl Default for CompxEngine {
    fn default() -> Self {
        Self {
            specs: crate::spec::default_specs(),
            active_spec: None,
            query_wait_ms: 100,
            settle_ms: 150,
            battery_wait_ms: 25,
            active_pid: 0,
            dpi_cache: None,
            dpi_cache_at: None,
            power_cache: None,
            power_cache_at: None,
            polling_cache: None,
            firmware_cache: None,
            enrich_stage: 0,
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

    fn supports_readback(&self, _t: &dyn HidTransport) -> bool {
        // Delux M600 Pro (model 0x20) does not support 0xA0 read-back.
        // Attack Shark R1 (0x10, 52B 0x04) and X11 (0x55, 56B 0x04) both
        // support full 0xA0 read-back.
        self.receiver_model != Some(0x20)
    }

    fn set_feature_with_retry(&self, t: &mut dyn HidTransport, report: &[u8]) -> ProtocolResult<()> {
        let max_attempts = if self.wireless() { 3 } else { 1 };
        let mut last_err = None;
        for _ in 0..max_attempts {
            match t.set_feature(report) {
                Ok(()) => return Ok(()),
                Err(e @ (ProtocolError::Transport(_) | ProtocolError::Timeout(_))) => {
                    // Wireless 2.4 GHz receivers occasionally return transient USB EPIPE
                    // (STALL) when a radio slot misses; GroupTransport enforces >= 1000 ms
                    // post-transfer pacing before the next retry.
                    last_err = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or_else(|| ProtocolError::Transport("set_feature failed".into())))
    }

    fn note_receiver_model(&mut self, model: u8) {
        if let Some(prev) = self.receiver_model {
            if prev != model {
                self.dpi_cache = None;
                self.dpi_cache_at = None;
                self.power_cache = None;
                self.power_cache_at = None;
                self.polling_cache = None;
                self.firmware_cache = None;
                self.readback_works = false;
            }
        }
        self.receiver_model = Some(model);
    }

    fn apply_receiver_identity(&self, r: &mut DeviceReadout) {
        r.is_wireless = self.wireless();
        match self.receiver_model {
            Some(0x20) => {
                r.brand = "Delux".to_string();
                r.name = "Delux M600 Pro".to_string();
            }
            Some(0x55) => {
                r.brand = "Attack Shark".to_string();
                r.name = "Attack Shark X11".to_string();
            }
            Some(0x10) => {
                r.brand = "Attack Shark".to_string();
                r.name = "Attack Shark R1".to_string();
            }
            _ => {}
        }
        if let Some((pct, at, epoch_ms)) = self.battery_cache {
            if at.elapsed() < Duration::from_secs(24 * 3600) {
                r.battery_pct = Some(pct);
                r.battery_at_ms = Some(epoch_ms);
                r.battery_stale = at.elapsed() >= Duration::from_secs(12 * 60);
            }
        }
    }

    /// Drain already-buffered 0x03 receiver packets without stalling.
    /// Returns true if receiver model or battery changed.
    fn drain_inputs_quick(&mut self, t: &mut dyn HidTransport, budget_ms: u64) -> bool {
        if !self.wireless() {
            return false;
        }
        let mut changed = false;
        let deadline = Instant::now() + Duration::from_millis(budget_ms);
        let max_packets = 8;
        for _ in 0..max_packets {
            let rem = deadline.saturating_duration_since(Instant::now());
            let timeout = (rem.as_millis() as u32).clamp(1, 20);
            match t.input(timeout) {
                Ok(Some(pkt)) => {
                    if let Some((model, pct)) = parse_receiver_battery(&pkt) {
                        if self.receiver_model != Some(model) {
                            changed = true;
                        }
                        self.note_receiver_model(model);
                        if let Some(p) = pct {
                            let prev_pct = self.battery_cache.map(|(b, _, _)| b);
                            if prev_pct != Some(p) {
                                changed = true;
                            }
                            self.battery_cache = Some((p, Instant::now(), now_ms()));
                        }
                    }
                }
                _ => break,
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        changed
    }

    fn drain_write_ack(&mut self, t: &mut dyn HidTransport) {
        if !self.wireless() || self.battery_wait_ms == 0 {
            return;
        }
        let _ = self.drain_inputs_quick(t, 20);
    }

    fn configure_transport_pacing(&self, t: &mut dyn HidTransport) {
        if self.wireless() {
            t.set_pacing_policy(crate::PacingPolicy::compx_wireless());
        }
    }

    fn short_dpi_report(&self, t: &dyn HidTransport) -> bool {
        match t.declared_feature_len(DPI_REPORT_ID) {
            Some(52) => true,
            Some(56) => false,
            _ => self.short_report(),
        }
    }

    fn short_power_report(&self, t: &dyn HidTransport) -> bool {
        match t.declared_feature_len(POWER_REPORT_ID) {
            Some(13) => true,
            Some(15) => false,
            _ => self.short_report(),
        }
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
        if !self.wireless() {
            self.wait(self.settle_ms);
        }
    }

    fn query_deadline_ms(&self) -> u64 {
        if self.query_wait_ms == 0 {
            0
        } else if self.wireless() {
            360
        } else {
            160
        }
    }

    fn query_report(&self, t: &mut dyn HidTransport, report_id: u8, flag: u8, attempts: usize) -> ProtocolResult<Option<Vec<u8>>> {
        if t.declared_feature_len(QUERY_REPORT_ID).is_some() && t.declared_feature_len(report_id).is_none() {
            return Ok(None);
        }
        let len = t
            .declared_feature_len(report_id)
            .or_else(|| report_len(report_id))
            .ok_or_else(|| ProtocolError::Protocol(format!("compx unknown report id {report_id}")))?;
        let request = build_query_request(report_id, flag).ok_or_else(|| ProtocolError::Protocol(format!("compx query request failed for {report_id}")))?;
        let budget_ms = self.query_deadline_ms();
        for _ in 0..attempts.max(1) {
            // Fast 1-shot EP0 STALL recovery: Beken/CompX 1d57:fa60 deterministically
            // returns an instant (<50ms) USB EP0 EPIPE on the first SET_FEATURE 0xA0
            // after a GET_FEATURE; GroupTransport enforces an 80ms cooldown before retry.
            let mut staged = false;
            for stage_try in 0..2 {
                match t.set_feature(&request) {
                    Ok(()) => {
                        staged = true;
                        break;
                    }
                    Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
                    Err(ProtocolError::Transport(ref msg))
                        if stage_try == 0 && (msg.contains("Broken pipe") || msg.contains("EPIPE")) =>
                    {
                        continue;
                    }
                    Err(ProtocolError::Transport(_) | ProtocolError::Timeout(_)) => break,
                    Err(_) => return Ok(None),
                }
            }
            if !staged {
                continue;
            }

            // Poll GET_FEATURE 0xA0 every 15 ms instead of blindly sleeping 520 ms.
            // Live hardware sets ready=0x01 in 30-45 ms when awake.
            if budget_ms == 0 {
                match t.get_feature(QUERY_REPORT_ID, 8) {
                    Ok(ready) if query_ready(&ready) => match t.get_feature(report_id, len) {
                        Ok(reply) => return Ok(Some(reply)),
                        Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
                        Err(_) => continue,
                    },
                    Ok(_) => continue,
                    Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
                    Err(_) => continue,
                }
            } else {
                let deadline = Instant::now() + Duration::from_millis(budget_ms);
                let mut is_ready = false;
                while Instant::now() < deadline {
                    if crate::is_pacing_cancelled() {
                        return Err(ProtocolError::Timeout("cancelled".into()));
                    }
                    self.wait(15);
                    match t.get_feature(QUERY_REPORT_ID, 8) {
                        Ok(ready) if query_ready(&ready) => {
                            is_ready = true;
                            break;
                        }
                        Ok(_) => continue,
                        Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
                        Err(_) => break,
                    }
                }
                if is_ready {
                    match t.get_feature(report_id, len) {
                        Ok(reply) => return Ok(Some(reply)),
                        Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
                        Err(_) => continue,
                    }
                }
            }
        }
        Ok(None)
    }

    fn read_dpi(&mut self, t: &mut dyn HidTransport, attempts: usize) -> ProtocolResult<Option<DpiConf>> {
        let raw = match self.query_report(t, DPI_REPORT_ID, 0x01, attempts)? {
            Some(r) => r,
            None => return Ok(None),
        };
        let conf = match decode_dpi_report(&raw) {
            Some(c) => c,
            None => return Ok(None),
        };
        self.readback_works = true;
        self.dpi_cache = Some(conf.clone());
        self.dpi_cache_at = Some(Instant::now());
        let _ = self.drain_inputs_quick(t, 10);
        Ok(Some(conf))
    }

    fn read_polling(&mut self, t: &mut dyn HidTransport, attempts: usize) -> ProtocolResult<Option<u32>> {
        let raw = match self.query_report(t, POLLING_REPORT_ID, 0x01, attempts)? {
            Some(r) => r,
            None => return Ok(None),
        };
        let _ = self.drain_inputs_quick(t, 10);
        Ok(decode_polling_report(&raw))
    }

    fn read_power(&mut self, t: &mut dyn HidTransport, attempts: usize) -> ProtocolResult<Option<PowerConf>> {
        let raw = match self.query_report(t, POWER_REPORT_ID, 0x01, attempts)? {
            Some(r) => r,
            None => return Ok(None),
        };
        let conf = match decode_power_report(&raw) {
            Some(c) => c,
            None => return Ok(None),
        };
        self.power_cache = Some(conf.clone());
        self.power_cache_at = Some(Instant::now());
        let _ = self.drain_inputs_quick(t, 10);
        Ok(Some(conf))
    }

    fn read_version(&mut self, t: &mut dyn HidTransport, attempts: usize) -> ProtocolResult<Option<u16>> {
        let raw = match self.query_report(t, VERSION_REPORT_ID, 0x00, attempts)? {
            Some(r) => r,
            None => return Ok(None),
        };
        let _ = self.drain_inputs_quick(t, 10);
        Ok(decode_firmware_version(&raw))
    }

    fn drain_battery(&mut self, t: &mut dyn HidTransport, r: &mut DeviceReadout) {
        r.is_wireless = self.wireless();
        r.read_at_ms = Some(now_ms());
        if let Some((_, at, _)) = self.battery_cache {
            if at.elapsed() >= Duration::from_secs(24 * 3600) {
                self.battery_cache = None;
            }
        }
        if let Some((pct, at, epoch_ms)) = self.battery_cache {
            if at.elapsed() < Duration::from_secs(30) {
                r.battery_pct = Some(pct);
                r.battery_at_ms = Some(epoch_ms);
                r.battery_stale = false;
                return;
            }
        }
        if self.battery_wait_ms > 0 {
            let _ = self.drain_inputs_quick(t, self.battery_wait_ms.min(50));
        }
        self.apply_receiver_identity(r);
    }

    fn dpi_for_edit(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<DpiConf> {
        if !self.supports_readback(t) {
            return Ok(self.dpi_cache.clone().unwrap_or_else(DpiConf::factory));
        }
        // Use warm verified dpi_cache directly instead of burning a 1-2s pre-read on every DPI click!
        if let (Some(conf), Some(at)) = (&self.dpi_cache, self.dpi_cache_at) {
            if conf.base.len() >= 52 && at.elapsed() < CACHE_FRESH_TTL {
                return Ok(conf.clone());
            }
        }
        let edit_attempts = if self.wireless() { 3 } else { 2 };
        match self.read_dpi(t, edit_attempts)? {
            Some(conf) => Ok(conf),
            None => {
                if self.readback_works {
                    return Err(ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into()));
                }
                self.dpi_cache.clone().ok_or_else(|| {
                    ProtocolError::Protocol("compx DPI table unreadable".into())
                })
            }
        }
    }

    fn power_for_edit(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<PowerConf> {
        if !self.supports_readback(t) {
            return self.power_cache.clone().ok_or_else(|| {
                ProtocolError::Unsupported("compx power controls require read-back support".into())
            });
        }
        if let (Some(conf), Some(at)) = (&self.power_cache, self.power_cache_at) {
            if conf.base.len() >= 13 && at.elapsed() < CACHE_FRESH_TTL {
                return Ok(conf.clone());
            }
        }
        let edit_attempts = if self.wireless() { 3 } else { 2 };
        match self.read_power(t, edit_attempts)? {
            Some(conf) => Ok(conf),
            None => {
                if self.readback_works {
                    return Err(ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into()));
                }
                self.power_cache.clone().ok_or_else(|| {
                    ProtocolError::Protocol("compx power report unreadable".into())
                })
            }
        }
    }

    fn write_dpi(&mut self, t: &mut dyn HidTransport, conf: &DpiConf) -> ProtocolResult<()> {
        let report = build_dpi_report(conf, self.short_dpi_report(t));
        self.set_feature_with_retry(t, &report)?;
        let mut updated = conf.clone();
        updated.base = report;
        self.dpi_cache = Some(updated);
        self.dpi_cache_at = Some(Instant::now());
        self.drain_write_ack(t);
        self.settle();
        Ok(())
    }

    fn write_power(&mut self, t: &mut dyn HidTransport, debounce_ms: Option<u32>, deep_sleep_min: Option<u32>, sleep_seconds: Option<u32>) -> ProtocolResult<()> {
        let conf = self.power_for_edit(t)?;
        let report = build_power_report(&conf, debounce_ms, deep_sleep_min, sleep_seconds, self.short_power_report(t))?;
        self.set_feature_with_retry(t, &report)?;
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
        self.power_cache_at = Some(Instant::now());
        self.drain_write_ack(t);
        self.settle();
        Ok(())
    }

    #[allow(clippy::too_many_arguments, dead_code)]
    fn build_readout_from_parts(
        &self,
        info: &openmouse_hid::DeviceInfo,
        spec: &DeviceSpec,
        dpi: &DpiConf,
        polling: Option<u32>,
        power: Option<&PowerConf>,
        version: Option<u16>,
        verified: bool,
    ) -> DeviceReadout {
        let mut r = DeviceReadout::new(
            DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| spec.name.clone()),
            &spec.brand,
            "compx",
            false,
        );
        r.read_at_ms = Some(now_ms());
        self.apply_receiver_identity(&mut r);
        let enabled = dpi.enabled_stages();
        let listed: Vec<DpiStage> = enabled
            .iter()
            .map(|&hw| DpiStage { dpi: dpi.stages[hw], x: None, y: None, lod: None })
            .collect();
        let active_listed = enabled.iter().position(|&hw| hw == dpi.active_hw).unwrap_or(0);
        r.values_verified = verified;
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
        if verified {
            r.controls.push(ControlSpec::toggle("angle_snap", "Angle snapping", "Sensor", dpi.angle_snap));
            r.controls.push(ControlSpec::toggle("ripple_control", "Ripple control", "Sensor", dpi.ripple));
        }
        if let Some(p) = power {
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
        r.finish()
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
        self.configure_transport_pacing(t);

        let mut r = DeviceReadout::new(
            DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| spec.name.clone()),
            &spec.brand,
            "compx",
            false,
        );
        // Listen to the passive 0x03 receiver input stream FIRST (zero SET_FEATURE
        // traffic) so we identify the paired mouse (e.g. 0x20 Delux M600 Pro vs
        // 0x55 Attack Shark X11) and capture live battery before deciding whether
        // the 0xA0 read-back handshake is supported.
        self.drain_battery(t, &mut r);

        match self.receiver_model {
            Some(0x20) => {
                r.brand = "Delux".to_string();
                r.name = "Delux M600 Pro".to_string();
            }
            Some(0x55) => {
                r.brand = "Attack Shark".to_string();
                r.name = "Attack Shark X11".to_string();
            }
            Some(0x10) => {
                r.brand = "Attack Shark".to_string();
                r.name = "Attack Shark R1".to_string();
            }
            _ => {}
        }

        if !self.supports_readback(t) {
            // Write-only CompX firmware (e.g. Delux M600 Pro on 1d57:fa60):
            // 0xA0 read-back stalls the USB control pipe with EPIPE, so expose
            // verified writable controls honestly with values_verified = false.
            let dpi = self.dpi_cache.clone().unwrap_or_else(DpiConf::factory);
            let polling = self.polling_cache.unwrap_or(1000);
            let enabled = dpi.enabled_stages();
            let listed: Vec<DpiStage> = enabled
                .iter()
                .map(|&hw| DpiStage { dpi: dpi.stages[hw], x: None, y: None, lod: None })
                .collect();
            let active_listed = enabled.iter().position(|&hw| hw == dpi.active_hw).unwrap_or(0);
            r.values_verified = false;
            r.controls.push(ControlSpec::dpi_stages(
                listed,
                active_listed,
                spec.dpi_min,
                spec.dpi_max,
                spec.dpi_step,
            ));
            r.controls.push(ControlSpec::choice(
                "polling_rate",
                "Polling rate",
                "Sensor",
                json!(polling),
                spec.polling_rates.iter().map(|v| (json!(v), format!("{v} Hz"))).collect(),
            ));
            return Ok(r.finish());
        }

        t.pace_scan()?;
        let scan_attempts = 2;
        let dpi = self.read_dpi(t, scan_attempts)?.ok_or_else(|| {
            ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into())
        })?;
        let polling = self.read_polling(t, scan_attempts)?;
        if let Some(hz) = polling {
            self.polling_cache = Some(hz);
        }
        let power = if polling.is_some() {
            self.read_power(t, scan_attempts)?
        } else {
            None
        };
        let version = if power.is_some() {
            if let Some(cached) = self.firmware_cache {
                Some(cached)
            } else {
                let v = self.read_version(t, scan_attempts)?;
                self.firmware_cache = v;
                v
            }
        } else {
            None
        };
        self.enrich_stage = 0;
        Ok(self.build_readout_from_parts(
            info,
            &spec,
            &dpi,
            polling,
            power.as_ref(),
            version,
            true,
        ))
    }

    fn connect_fast(
        &mut self,
        t: &mut dyn HidTransport,
        info: &openmouse_hid::DeviceInfo,
    ) -> Result<(DeviceReadout, bool), ProtocolError> {
        let spec = self
            .spec_for(info.vid, info.pid)
            .cloned()
            .ok_or_else(|| ProtocolError::Unsupported("no compx spec for device".into()))?;
        self.active_spec = Some(spec.clone());
        self.active_pid = info.pid;
        self.configure_transport_pacing(t);

        if self.battery_wait_ms > 0 {
            let _ = self.drain_inputs_quick(t, self.battery_wait_ms.min(25));
        }

        if !self.supports_readback(t) {
            let dpi = self.dpi_cache.clone().unwrap_or_else(DpiConf::factory);
            let polling = self.polling_cache.or(Some(1000));
            self.enrich_stage = 0;
            return Ok((
                self.build_readout_from_parts(info, &spec, &dpi, polling, None, None, false),
                false,
            ));
        }

        let scan_attempts = 2;
        let dpi = self.read_dpi(t, scan_attempts)?.ok_or_else(|| {
            ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into())
        })?;
        self.enrich_stage = 1;
        let readout = self.build_readout_from_parts(
            info,
            &spec,
            &dpi,
            self.polling_cache,
            self.power_cache.as_ref(),
            self.firmware_cache,
            true,
        );
        Ok((readout, true))
    }

    fn enrich_step(
        &mut self,
        t: &mut dyn HidTransport,
        base: &DeviceReadout,
    ) -> Result<(DeviceReadout, bool), ProtocolError> {
        if self.enrich_stage == 0 || !self.supports_readback(t) {
            self.enrich_stage = 0;
            return Ok((base.clone(), false));
        }
        let Some(spec) = self.active_spec.clone() else {
            self.enrich_stage = 0;
            return Ok((base.clone(), false));
        };
        let mut out = base.clone();
        out.read_at_ms = Some(now_ms());
        let attempts = 2;
        match self.enrich_stage {
            1 => {
                if let Some(hz) = self.read_polling(t, attempts)? {
                    self.polling_cache = Some(hz);
                    if let Some(c) = out.controls.iter_mut().find(|c| c.id == "polling_rate") {
                        c.current = json!(hz);
                    } else {
                        out.controls.push(ControlSpec::choice(
                            "polling_rate",
                            "Polling rate",
                            "Sensor",
                            json!(hz),
                            spec.polling_rates.iter().map(|v| (json!(v), format!("{v} Hz"))).collect(),
                        ));
                    }
                    out.values.insert("polling_rate".into(), json!(hz));
                    self.enrich_stage = 2;
                } else {
                    self.enrich_stage = 0;
                }
            }
            2 => {
                if let Some(p) = self.read_power(t, attempts)? {
                    let upsert_num = |r: &mut DeviceReadout, id: &str, label: &str, tab: &str, val: f64, lo: f64, hi: f64, step: f64, unit: &str| {
                        if let Some(c) = r.controls.iter_mut().find(|c| c.id == id) {
                            c.current = json!(val);
                        } else {
                            r.controls.push(ControlSpec::number(id, label, tab, val, lo, hi, step).with_unit(unit));
                        }
                        r.values.insert(id.into(), json!(val));
                    };
                    upsert_num(&mut out, "debounce", "Debounce", "Buttons", f64::from(p.debounce_ms), 4.0, 50.0, 2.0, "ms");
                    upsert_num(&mut out, "sleep_seconds", "Sleep timeout", "Advanced", f64::from(p.sleep_seconds), 30.0, 1800.0, 30.0, "s");
                    upsert_num(&mut out, "x.shark.deep_sleep", "Deep sleep", "Advanced", f64::from(p.deep_sleep_min), 1.0, 60.0, 1.0, "min");
                    self.enrich_stage = if self.firmware_cache.is_some() { 0 } else { 3 };
                } else {
                    self.enrich_stage = 0;
                }
            }
            3 => {
                if let Some(v) = self.read_version(t, attempts)? {
                    self.firmware_cache = Some(v);
                    let formatted = json!(format!("{}.{low:02x}", v >> 8, low = v & 0xFF));
                    if let Some(c) = out.controls.iter_mut().find(|c| c.id == "firmware") {
                        c.current = formatted.clone();
                    } else {
                        out.controls.push(ControlSpec::info("firmware", "Firmware", "Sensor", formatted.clone()));
                    }
                    out.values.insert("firmware".into(), formatted);
                }
                self.enrich_stage = 0;
            }
            _ => {
                self.enrich_stage = 0;
            }
        }
        self.apply_receiver_identity(&mut out);
        Ok((out.finish(), self.enrich_stage > 0))
    }

    fn poll_passive(
        &mut self,
        t: &mut dyn HidTransport,
        base: &DeviceReadout,
    ) -> Result<Option<DeviceReadout>, ProtocolError> {
        if !self.wireless() {
            return Ok(None);
        }
        let changed = self.drain_inputs_quick(t, 12);
        let mut out = base.clone();
        self.apply_receiver_identity(&mut out);
        let needs_update = changed
            || out.battery_pct != base.battery_pct
            || out.battery_stale != base.battery_stale
            || out.name != base.name
            || out.brand != base.brand;
        if needs_update {
            Ok(Some(out.finish()))
        } else {
            Ok(None)
        }
    }

    fn invalidate_cache(&mut self) {
        self.dpi_cache_at = None;
        self.power_cache_at = None;
        self.enrich_stage = 0;
    }

    fn post_write_settle_ms(&self) -> u64 {
        // Wireless CompX transport enforces >= 1000 ms write pacing before readback's 0xA0,
        // so an additional engine sleep would be pure dead latency.
        if self.wireless() { 0 } else { 80 }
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
        self.configure_transport_pacing(t);
        let mut out = base.clone();
        out.is_wireless = self.wireless();
        out.read_at_ms = Some(now_ms());
        let set_val = |r: &mut DeviceReadout, id: &str, v: Value| {
            if let Some(c) = r.controls.iter_mut().find(|c| c.id == id) {
                c.current = v.clone();
            }
            r.values.insert(id.to_string(), v);
        };

        if !self.supports_readback(t) {
            // Write-only firmware (e.g. Delux M600 Pro): project cached state
            // honestly with values_verified = false without sending 0xA0.
            match control_id {
                "polling_rate" => {
                    if let Some(hz) = self.polling_cache {
                        set_val(&mut out, "polling_rate", json!(hz));
                    }
                }
                _ if control_id == "dpi" || control_id == "dpi_active" || control_id == "angle_snap" || control_id == "ripple_control" || control_id.starts_with("dpi_stage.") => {
                    if let (Some(spec), Some(conf)) = (self.active_spec.clone(), self.dpi_cache.clone()) {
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
                    }
                }
                _ => {}
            }
            out.values_verified = false;
            return Ok(out.finish());
        }

        let edit_attempts = if self.wireless() { 6 } else { 3 };
        match control_id {
            "polling_rate" => {
                let hz = self.read_polling(t, edit_attempts)?.ok_or_else(|| {
                    ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into())
                })?;
                self.polling_cache = Some(hz);
                set_val(&mut out, "polling_rate", json!(hz));
            }
            "debounce" | "sleep_seconds" | "x.shark.deep_sleep" => {
                let p = self.read_power(t, edit_attempts)?.ok_or_else(|| {
                    ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into())
                })?;
                set_val(&mut out, "debounce", json!(f64::from(p.debounce_ms)));
                set_val(&mut out, "sleep_seconds", json!(f64::from(p.sleep_seconds)));
                set_val(&mut out, "x.shark.deep_sleep", json!(f64::from(p.deep_sleep_min)));
            }
            _ if control_id == "dpi" || control_id == "dpi_active" || control_id == "angle_snap" || control_id == "ripple_control" || control_id.starts_with("dpi_stage.") => {
                let Some(spec) = self.active_spec.clone() else {
                    return self.connect_and_read(t, &fallback_info(base, vid, pid));
                };
                let conf = self.read_dpi(t, edit_attempts)?.ok_or_else(|| {
                    ProtocolError::Asleep("compx mouse asleep or out of range (move mouse to wake)".into())
                })?;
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
        self.apply_receiver_identity(&mut out);
        Ok(out.finish())
    }

    fn read_controls_back(
        &mut self,
        t: &mut dyn HidTransport,
        control_ids: &[String],
        base: &DeviceReadout,
    ) -> Result<DeviceReadout, ProtocolError> {
        let mut need_dpi = false;
        let mut need_polling = false;
        let mut need_power = false;
        let mut others = Vec::new();
        for cid in control_ids {
            match cid.as_str() {
                "polling_rate" => need_polling = true,
                "debounce" | "sleep_seconds" | "x.shark.deep_sleep" => need_power = true,
                c if c == "dpi" || c == "dpi_active" || c == "angle_snap" || c == "ripple_control" || c.starts_with("dpi_stage.") => {
                    need_dpi = true;
                }
                other => others.push(other.to_string()),
            }
        }
        let mut cur = base.clone();
        if need_dpi {
            cur = self.read_control_back(t, "dpi", &cur)?;
        }
        if need_polling {
            cur = self.read_control_back(t, "polling_rate", &cur)?;
        }
        if need_power {
            cur = self.read_control_back(t, "debounce", &cur)?;
        }
        for other in others {
            cur = self.read_control_back(t, &other, &cur)?;
        }
        Ok(cur)
    }

    fn write_batch(
        &mut self,
        t: &mut dyn HidTransport,
        edits: &[(String, Value)],
    ) -> ProtocolResult<()> {
        if edits.is_empty() {
            return Ok(());
        }
        if edits.len() == 1 {
            return self.write_control(t, &edits[0].0, &edits[0].1);
        }
        let verified = self.active_spec.as_ref().map(|s| s.write_verified).unwrap_or(false);
        if !verified && std::env::var("OPENMOUSE_ALLOW_PROVISIONAL").as_deref() != Ok("1") {
            return Err(ProtocolError::Unsupported("Provisional protocol: writes disabled until verified with `omctl sniff` (override with OPENMOUSE_ALLOW_PROVISIONAL=1)".into()));
        }
        if self.active_pid == 0 {
            self.active_pid = self.active_spec.as_ref().and_then(|s| s.pids.first().copied()).ok_or_else(|| {
                ProtocolError::Protocol("compx active PID unknown".into())
            })?;
        }
        self.configure_transport_pacing(t);

        let num_u32 = |v: &Value| -> ProtocolResult<u32> {
            let f = v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))?;
            if f.is_nan() || f.is_infinite() || f < 0.0 || f > u32::MAX as f64 {
                return Err(ProtocolError::Protocol(format!("compx value out of range: {f}")));
            }
            Ok(f as u32)
        };
        let num_usize = |v: &Value| -> ProtocolResult<usize> {
            let f = v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))?;
            if f.is_nan() || f.is_infinite() || f < 0.0 || f > usize::MAX as f64 {
                return Err(ProtocolError::Protocol(format!("compx value out of range: {f}")));
            }
            Ok(f as usize)
        };
        let flag = |v: &Value| -> ProtocolResult<bool> {
            match v {
                Value::Bool(b) => Ok(*b),
                _ => {
                    let f = v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))?;
                    if f.is_nan() || f.is_infinite() {
                        return Err(ProtocolError::Protocol("compx boolean value invalid".into()));
                    }
                    Ok(f != 0.0)
                }
            }
        };

        let mut dpi_edits: Vec<(&str, &Value)> = Vec::new();
        let mut debounce_ms: Option<u32> = None;
        let mut deep_sleep_min: Option<u32> = None;
        let mut sleep_seconds: Option<u32> = None;
        let mut polling_hz: Option<u32> = None;

        for (cid, val) in edits {
            match cid.as_str() {
                "dpi" | "dpi_active" | "angle_snap" | "ripple_control" => dpi_edits.push((cid.as_str(), val)),
                other if other.starts_with("dpi_stage.") => dpi_edits.push((other, val)),
                "debounce" => debounce_ms = Some(num_u32(val)?),
                "x.shark.deep_sleep" => deep_sleep_min = Some(num_u32(val)?),
                "sleep_seconds" => sleep_seconds = Some(num_u32(val)?),
                "polling_rate" => polling_hz = Some(num_u32(val)?),
                other => return Err(ProtocolError::Unsupported(format!("compx cannot write {other}"))),
            }
        }

        if !dpi_edits.is_empty() {
            let mut conf = self.dpi_for_edit(t)?;
            let enabled = conf.enabled_stages();
            for (cid, val) in dpi_edits {
                match cid {
                    "dpi" => {
                        let v = nearest_dpi(num_u32(val)?);
                        conf.stages[conf.active_hw] = v;
                    }
                    "dpi_active" => {
                        let listed = num_usize(val)?;
                        let hw = *enabled.get(listed).ok_or_else(|| {
                            ProtocolError::Protocol(format!("compx has no listed DPI stage {listed}"))
                        })?;
                        conf.active_hw = hw;
                    }
                    "angle_snap" => conf.angle_snap = flag(val)?,
                    "ripple_control" => conf.ripple = flag(val)?,
                    other if other.starts_with("dpi_stage.") => {
                        let listed: usize = other
                            .strip_prefix("dpi_stage.")
                            .and_then(|s| s.parse().ok())
                            .ok_or_else(|| ProtocolError::Protocol("bad stage id".into()))?;
                        let v = nearest_dpi(num_u32(val)?);
                        let hw = *enabled.get(listed).ok_or_else(|| {
                            ProtocolError::Protocol(format!("compx has no listed DPI stage {listed}"))
                        })?;
                        conf.stages[hw] = v;
                    }
                    _ => {}
                }
            }
            self.write_dpi(t, &conf)?;
        }

        if debounce_ms.is_some() || deep_sleep_min.is_some() || sleep_seconds.is_some() {
            self.write_power(t, debounce_ms, deep_sleep_min, sleep_seconds)?;
        }

        if let Some(hz) = polling_hz {
            let report = build_polling_report(hz).ok_or_else(|| {
                ProtocolError::Unsupported(format!("compx polling {hz} Hz unsupported"))
            })?;
            self.set_feature_with_retry(t, &report)?;
            self.polling_cache = Some(hz);
            self.drain_write_ack(t);
            self.settle();
        }

        Ok(())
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
        if self.active_pid == 0 {
            self.active_pid = self.active_spec.as_ref().and_then(|s| s.pids.first().copied()).ok_or_else(|| {
                ProtocolError::Protocol("compx active PID unknown".into())
            })?;
        }
        self.configure_transport_pacing(t);

        let num_u32 = |v: &Value| -> ProtocolResult<u32> {
            let f = v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))?;
            if f.is_nan() || f.is_infinite() || f < 0.0 || f > u32::MAX as f64 {
                return Err(ProtocolError::Protocol(format!("compx value out of range: {f}")));
            }
            Ok(f as u32)
        };

        let num_usize = |v: &Value| -> ProtocolResult<usize> {
            let f = v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))?;
            if f.is_nan() || f.is_infinite() || f < 0.0 || f > usize::MAX as f64 {
                return Err(ProtocolError::Protocol(format!("compx value out of range: {f}")));
            }
            Ok(f as usize)
        };

        let flag = |v: &Value| -> ProtocolResult<bool> {
            match v {
                Value::Bool(b) => Ok(*b),
                _ => {
                    let f = v.as_f64().ok_or_else(|| ProtocolError::Protocol("compx value not numeric".into()))?;
                    if f.is_nan() || f.is_infinite() {
                        return Err(ProtocolError::Protocol("compx boolean value invalid".into()));
                    }
                    Ok(f != 0.0)
                }
            }
        };

        match control_id {
            "polling_rate" => {
                let hz = num_u32(value)?;
                let report = build_polling_report(hz).ok_or_else(|| {
                    ProtocolError::Unsupported(format!("compx polling {hz} Hz unsupported"))
                })?;
                self.set_feature_with_retry(t, &report)?;
                self.polling_cache = Some(hz);
                self.drain_write_ack(t);
                self.settle();
                Ok(())
            }
            "dpi" => {
                let v = nearest_dpi(num_u32(value)?);
                let mut conf = self.dpi_for_edit(t)?;
                conf.stages[conf.active_hw] = v;
                self.write_dpi(t, &conf)
            }
            "dpi_active" => {
                let listed = num_usize(value)?;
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
            "debounce" => self.write_power(t, Some(num_u32(value)?), None, None),
            "x.shark.deep_sleep" => self.write_power(t, None, Some(num_u32(value)?), None),
            "sleep_seconds" => self.write_power(t, None, None, Some(num_u32(value)?)),
            other if other.starts_with("dpi_stage.") => {
                let listed: usize = other
                    .strip_prefix("dpi_stage.")
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| ProtocolError::Protocol("bad stage id".into()))?;
                let v = nearest_dpi(num_u32(value)?);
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
    fn dpi_report_preserves_hidraw_0x3a_base_bytes() {
        let mut conf = DpiConf::factory();
        let mut base = build_dpi_report(&conf, false);
        base[1] = 0x3A;
        for byte in base.iter_mut().take(50).skip(25) {
            *byte = 0x42;
        }
        conf.base = base;
        conf.stages[0] = 1600;
        let built = build_dpi_report(&conf, false);
        for (i, &byte) in built.iter().enumerate().take(50).skip(25) {
            assert_eq!(byte, 0x42, "byte {i} preserved");
        }
    }

    #[test]
    fn compx_uses_descriptor_52b_dpi_and_13b_power() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("OPENMOUSE_ALLOW_PROVISIONAL", "1");
        let responders = script_query(POWER_REPORT_ID, power_bytes());
        let mut t = ScriptedTransport::new(responders);
        t.declared_feature_lens.insert(0x04, 52);
        t.declared_feature_lens.insert(0x05, 13);
        let mut d = fast_engine();
        d.active_pid = 0xFA55;
        let conf = DpiConf::factory();
        d.write_dpi(&mut t, &conf).expect("write dpi");
        let dpi_sent = t.features.last().expect("dpi report");
        assert_eq!(dpi_sent.len(), 52);

        d.write_power(&mut t, Some(16), None, None).expect("write power");
        let power_sent = t.features.last().expect("power report");
        assert_eq!(power_sent.len(), 13);
        std::env::remove_var("OPENMOUSE_ALLOW_PROVISIONAL");
    }

    #[test]
    fn compx_delux_m600_pro_skips_a0_and_writes_52b_dpi() {
        let mut t = ScriptedTransport::new(vec![]);
        t.declared_feature_lens.insert(0x04, 52);
        t.declared_feature_lens.insert(0x05, 13);
        t.declared_feature_lens.insert(0x06, 9);
        t.declared_feature_lens.insert(0xA0, 8);
        t.inputs.push_back(vec![0x03, 0x20, 0x40, 0x01, 0x55]); // model 0x20, 85%
        let mut d = fast_engine();
        d.battery_wait_ms = 50;
        let r = d.connect_and_read(&mut t, &info()).expect("connect delux");
        assert_eq!(r.brand, "Delux");
        assert_eq!(r.name, "Delux M600 Pro");
        assert_eq!(r.battery_pct, Some(85));
        assert!(!r.values_verified, "write-only firmware must honestly report values_verified=false");
        assert!(t.features.is_empty(), "must never send 0xA0 on Delux M600 Pro");

        d.write_control(&mut t, "polling_rate", &json!(500)).expect("write polling");
        let after_poll = d.read_control_back(&mut t, "polling_rate", &r).expect("readback polling");
        assert_eq!(after_poll.value("polling_rate"), Some(&json!(500)));

        d.write_control(&mut t, "dpi", &json!(1600)).expect("write dpi");
        let dpi_pkt = t.features.last().expect("dpi packet");
        assert_eq!(dpi_pkt[0], DPI_REPORT_ID);
        assert_eq!(dpi_pkt.len(), 52);
        let after_dpi = d.read_control_back(&mut t, "dpi", &after_poll).expect("readback dpi");
        assert_eq!(after_dpi.value("dpi"), Some(&json!(1600)));
        assert!(
            t.features.iter().all(|f| f.first() != Some(&QUERY_REPORT_ID)),
            "0xA0 must never be sent to Delux M600 Pro"
        );
    }

    #[test]
    fn compx_query_retries_not_ready_and_returns_asleep() {
        // Attempt 1: not ready [0xA0, 0x00, ...]
        // Attempt 2: ready [0xA0, 0x01, ...] followed by reply
        let not_ready = vec![QUERY_REPORT_ID, 0x00, 0, 0, 0, 0, 0, 0];
        let ready = vec![QUERY_REPORT_ID, 0x01, 0, 0, 0, 0, 0, 0];
        let reply = build_polling_report(1000).expect("report");
        let responders = vec![
            (vec![QUERY_REPORT_ID, POLLING_REPORT_ID], vec![0u8; 8]),
            (vec![QUERY_REPORT_ID], not_ready.clone()),
            (vec![QUERY_REPORT_ID, POLLING_REPORT_ID], vec![0u8; 8]),
            (vec![QUERY_REPORT_ID], ready.clone()),
            (vec![POLLING_REPORT_ID], reply.clone()),
        ];
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        let res = d.read_polling(&mut t, 2).expect("query succeeds on retry");
        assert_eq!(res, Some(1000));

        // All attempts not ready -> returns None (or Asleep)
        let responders_sleep = vec![
            (vec![QUERY_REPORT_ID, POLLING_REPORT_ID], vec![0u8; 8]),
            (vec![QUERY_REPORT_ID], not_ready.clone()),
            (vec![QUERY_REPORT_ID, POLLING_REPORT_ID], vec![0u8; 8]),
            (vec![QUERY_REPORT_ID], not_ready.clone()),
        ];
        let mut t2 = ScriptedTransport::new(responders_sleep);
        let res2 = d.read_polling(&mut t2, 2).expect("returns Ok(None)");
        assert_eq!(res2, None);
    }

    #[test]
    fn compx_rejects_negative_and_nan_inputs() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("OPENMOUSE_ALLOW_PROVISIONAL", "1");
        let mut t = ScriptedTransport::new(vec![]);
        let mut d = fast_engine();
        d.active_pid = 0xFA60;
        assert!(matches!(d.write_control(&mut t, "dpi", &json!(-100)), Err(ProtocolError::Protocol(_))));
        assert!(matches!(d.write_control(&mut t, "dpi_active", &json!(-1)), Err(ProtocolError::Protocol(_))));
        assert!(matches!(d.write_control(&mut t, "dpi", &json!(f64::NAN)), Err(ProtocolError::Protocol(_))));
        std::env::remove_var("OPENMOUSE_ALLOW_PROVISIONAL");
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

    #[test]
    fn compx_live_r1_captured_vectors_roundtrip() {
        // Exact live packets captured from Attack Shark R1 (model 0x10, 1d57:fa60 bcdDevice 0114)
        let raw_dpi: [u8; 52] = [
            0x04, 0x3a, 0x01, 0x00, 0x01, 0x3f, 0x20, 0x20, 0x12, 0x25, 0x38, 0x4b, 0x75, 0x81,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x05, 0xff, 0x00, 0x00,
            0x00, 0xff, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0x00, 0x00, 0xff, 0xff, 0xff, 0x00,
            0xff, 0xff, 0x40, 0x00, 0xff, 0xff, 0xff, 0x02, 0x0f, 0x6b,
        ];
        let conf = decode_dpi_report(&raw_dpi).expect("decode live R1 0x04");
        assert_eq!(conf.stages, [800, 1600, 2400, 3200, 5000, 22000]);
        assert_eq!(conf.active_hw, 4); // stage 5 (1-based 0x05) = 5000 DPI
        assert!(!conf.angle_snap);
        assert!(conf.ripple);
        let rebuilt = build_dpi_report(&conf, true);
        assert_eq!(rebuilt.len(), 52);
        assert_eq!(&rebuilt[25..50], &raw_dpi[25..50]);

        let raw_power: [u8; 13] = [0x05, 0x11, 0x01, 0x00, 0x03, 0xa8, 0x00, 0x00, 0xff, 0x01, 0x02, 0x01, 0xad];
        let p = decode_power_report(&raw_power).expect("decode live R1 0x05");
        assert_eq!(p.debounce_ms, 4);
        assert_eq!(p.sleep_seconds, 30);
        assert_eq!(p.deep_sleep_min, 10);
        let rebuilt_p = build_power_report(&p, None, None, None, true).expect("rebuild 0x05");
        assert_eq!(rebuilt_p.len(), 13);

        let raw_poll: [u8; 9] = [0x06, 0x0b, 0x01, 0x01, 0xfe, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(decode_polling_report(&raw_poll), Some(1000));

        let raw_batt: [u8; 5] = [0x03, 0x10, 0x40, 0x01, 0x0a];
        assert_eq!(parse_receiver_battery(&raw_batt), Some((0x10, Some(100))));
    }

    #[test]
    fn compx_warm_cache_skips_redundant_preread_and_batches_0x04_0x05() {
        let mut responders = Vec::new();
        responders.extend(script_query(DPI_REPORT_ID, build_dpi_report(&DpiConf::factory(), false)));
        responders.extend(script_query(POLLING_REPORT_ID, build_polling_report(1000).expect("report")));
        responders.extend(script_query(POWER_REPORT_ID, power_bytes()));
        responders.extend(script_query(VERSION_REPORT_ID, vec![0x0B, 0x08, 0x01, 0x07]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();
        let _ro = d.connect_and_read(&mut t, &info()).expect("connect");

        // Now write 4 DPI controls + 2 power controls in one batch on a fresh transport
        // that has ZERO 0xA0 responders — proves warm cache avoids pre-read AND batches into 2 writes!
        let mut t2 = ScriptedTransport::new(vec![
            (vec![DPI_REPORT_ID], vec![DPI_REPORT_ID, 0x38]),
            (vec![POWER_REPORT_ID], vec![POWER_REPORT_ID, 0x0F]),
        ]);
        d.write_batch(
            &mut t2,
            &[
                ("dpi_stage.0".into(), json!(400)),
                ("dpi_stage.1".into(), json!(1200)),
                ("dpi_active".into(), json!(1)),
                ("angle_snap".into(), json!(true)),
                ("debounce".into(), json!(8)),
                ("sleep_seconds".into(), json!(120)),
            ],
        )
        .expect("batched write succeeds without 0xA0 pre-read");

        assert_eq!(t2.features.len(), 2, "6 edits must collapse into exactly 2 wire writes (1x 0x04 + 1x 0x05)");
        assert_eq!(t2.features[0][0], DPI_REPORT_ID);
        assert_eq!(t2.features[1][0], POWER_REPORT_ID);
        let decoded_dpi = decode_dpi_report(&t2.features[0]).expect("decode batched dpi");
        assert_eq!(decoded_dpi.stages[0], 400);
        assert_eq!(decoded_dpi.stages[1], 1200);
        assert_eq!(decoded_dpi.active_hw, 1);
        assert!(decoded_dpi.angle_snap);
        let decoded_power = decode_power_report(&t2.features[1]).expect("decode batched power");
        assert_eq!(decoded_power.debounce_ms, 8);
        assert_eq!(decoded_power.sleep_seconds, 120);
    }

    #[test]
    fn compx_connect_fast_enrich_and_passive_battery() {
        let mut responders = script_query(DPI_REPORT_ID, build_dpi_report(&DpiConf::factory(), false));
        responders.extend(script_query(POLLING_REPORT_ID, build_polling_report(1000).expect("report")));
        responders.extend(script_query(POWER_REPORT_ID, power_bytes()));
        responders.extend(script_query(VERSION_REPORT_ID, vec![0x0B, 0x08, 0x01, 0x07]));
        let mut t = ScriptedTransport::new(responders);
        let mut d = fast_engine();

        // Phase 1: fast connect reads ONLY 0x04 (DPI) immediately.
        let (r1, more1) = d.connect_fast(&mut t, &info()).expect("connect_fast");
        assert!(more1, "enrichment pending after connect_fast");
        assert_eq!(r1.value("dpi"), Some(&json!(2400)));
        assert!(r1.value("polling_rate").is_none());

        // Phase 2: incremental enrichment steps load polling -> power -> firmware.
        let (r2, more2) = d.enrich_step(&mut t, &r1).expect("enrich polling");
        assert!(more2);
        assert_eq!(r2.value("polling_rate"), Some(&json!(1000)));

        let (r3, more3) = d.enrich_step(&mut t, &r2).expect("enrich power");
        assert!(more3);
        assert_eq!(r3.value("debounce"), Some(&json!(16.0)));

        let (r4, more4) = d.enrich_step(&mut t, &r3).expect("enrich firmware");
        assert!(!more4, "enrichment finished");
        assert_eq!(r4.value("firmware"), Some(&json!("1.07")));

        // Passive 0x03 battery update with zero SET_FEATURE traffic!
        t.inputs.push_back(vec![0x03, 0x10, 0x40, 0x01, 9]);
        let updated = d.poll_passive(&mut t, &r4).expect("poll_passive").expect("battery changed");
        assert_eq!(updated.battery_pct, Some(90));
        assert_eq!(updated.name, "Attack Shark R1");
    }
}
