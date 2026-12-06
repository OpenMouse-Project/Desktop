#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportKind { Input, Output, Feature }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDesc {
    pub kind: ReportKind,
    pub report_id: u8,
    pub bits: u32,
}

impl ReportDesc {
    pub fn feature_buffer_len(bits: u32) -> usize {
        (bits.saturating_div(8).saturating_add(1)).clamp(2, 4096) as usize
    }
    pub fn buffer_len(&self) -> usize { Self::feature_buffer_len(self.bits) }
}

pub fn parse_descriptor(bytes: &[u8]) -> Result<Vec<ReportDesc>, String> {
    let mut reports: Vec<ReportDesc> = Vec::new();
    let mut depth: i32 = 0;
    let mut report_size: u32 = 0;
    let mut report_count: u32 = 0;
    let mut report_id: u8 = 0;
    let mut i = 0usize;
    while i < bytes.len() {
        let prefix = bytes[i];
        i += 1;
        if prefix == 0xFE { return Err("long-item descriptors unsupported".into()); }
        let size_code = prefix & 0x03;
        let item_len = match size_code { 3 => 4u16, _ => size_code as u16 } as usize;
        let ty = (prefix >> 2) & 0x03;
        let tag = (prefix >> 4) & 0x0F;
        if i + item_len > bytes.len() {
            return Err(format!("truncated descriptor item at offset {}", i - 1));
        }
        let mut value: u32 = 0;
        for (n, b) in bytes[i..i + item_len].iter().enumerate() {
            value |= (*b as u32) << (8 * n);
        }
        i += item_len;
        match ty {
            1 => {
                match tag {
                    7 => report_size = value,
                    9 => report_count = value,
                    8 => report_id = value as u8,
                    _ => {}
                }
            }
            0 => {
                match tag {
                    0xA => depth += 1,
                    0xC => {
                        depth -= 1;
                        if depth < 0 { return Err("end collection without collection".into()); }
                    }
                    0x8 | 0x9 | 0xB => {
                        let kind = match tag { 0x8 => ReportKind::Input, 0x9 => ReportKind::Output, _ => ReportKind::Feature };
                        if depth > 0 {
                            let bits = report_size.saturating_mul(report_count);
                            if bits > 0 {
                                if let Some(r) = reports.iter_mut().find(|r| r.kind == kind && r.report_id == report_id) {
                                    r.bits = r.bits.saturating_add(bits);
                                } else {
                                    reports.push(ReportDesc { kind, report_id, bits });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if depth != 0 { return Err("truncated descriptor: unclosed collection".into()); }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(prefix: u8, vals: &[u8]) -> Vec<u8> { let mut v = vec![prefix]; v.extend_from_slice(vals); v }
    #[test]
    fn parses_feature_report_and_buffer_len() {
        let mut d = Vec::new();
        d.extend(item(0x06, &[0x00, 0xFF]));
        d.extend(item(0x75, &[8]));
        d.extend(item(0x95, &[8]));
        d.extend(item(0x85, &[1]));
        d.extend(item(0xA1, &[1]));
        d.extend(item(0xB1, &[2]));
        d.extend(item(0xC0, &[]));
        let r = parse_descriptor(&d).expect("parse");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].kind, ReportKind::Feature);
        assert_eq!(r[0].bits, 64);
        assert_eq!(r[0].buffer_len(), 9);
    }
    #[test]
    fn truncated_item_is_error() {
        assert!(parse_descriptor(&[0x06, 0x00]).is_err());
    }
    #[test]
    fn unclosed_collection_is_error() {
        let mut d = item(0xA1, &[1]);
        d.extend(item(0x75, &[8]));
        assert!(parse_descriptor(&d).is_err());
    }
    #[test]
    fn outside_collection_dropped_without_error() {
        let mut d = item(0x75, &[8]);
        d.extend(item(0x95, &[8]));
        d.extend(item(0x81, &[2]));
        let r = parse_descriptor(&d).expect("no error");
        assert!(r.is_empty());
    }
    #[test]
    fn buffer_len_clamps() {
        assert_eq!(ReportDesc::feature_buffer_len(0), 2);
        assert_eq!(ReportDesc::feature_buffer_len(u32::MAX), 4096);
    }
}
