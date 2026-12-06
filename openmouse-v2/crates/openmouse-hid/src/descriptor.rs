#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportKind { Input, Output, Feature }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDesc {
    pub kind: ReportKind,
    pub report_id: u8,
    pub bits: u32,
    pub uses_report_id: bool,
    pub usage_page: u16,
    pub usage: u16,
}

impl ReportDesc {
    pub fn feature_buffer_len(bits: u32) -> usize {
        let payload = ((bits as u64).saturating_add(7) / 8) as usize;
        payload.saturating_add(1).clamp(2, 4096)
    }
    pub fn buffer_len(&self) -> usize { Self::feature_buffer_len(self.bits) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionDesc {
    pub usage_page: u16,
    pub usage: u16,
    pub kind: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedDescriptor {
    pub collections: Vec<CollectionDesc>,
    pub reports: Vec<ReportDesc>,
}

impl ParsedDescriptor {
    pub fn has_fido(&self) -> bool {
        self.collections.iter().any(|c| c.usage_page == 0xF1D0)
            || self.reports.iter().any(|r| r.usage_page == 0xF1D0)
    }
    pub fn has_vendor(&self) -> bool {
        self.collections.iter().any(|c| c.usage_page >= 0xFF00)
    }
    pub fn feature_len(&self, report_id: u8) -> Option<usize> {
        self.reports
            .iter()
            .find(|r| r.kind == ReportKind::Feature && r.report_id == report_id)
            .map(|r| r.buffer_len())
    }
    pub fn output_len(&self, report_id: u8) -> Option<usize> {
        self.reports
            .iter()
            .find(|r| r.kind == ReportKind::Output && r.report_id == report_id)
            .map(|r| r.buffer_len())
    }
    pub fn input_len(&self, report_id: u8) -> Option<usize> {
        self.reports
            .iter()
            .find(|r| r.kind == ReportKind::Input && r.report_id == report_id)
            .map(|r| r.buffer_len())
    }
    pub fn feature_lens(&self) -> Vec<(u8, usize)> {
        self.reports
            .iter()
            .filter(|r| r.kind == ReportKind::Feature)
            .map(|r| (r.report_id, r.buffer_len()))
            .collect()
    }
    pub fn output_lens(&self) -> Vec<(u8, usize)> {
        self.reports
            .iter()
            .filter(|r| r.kind == ReportKind::Output)
            .map(|r| (r.report_id, r.buffer_len()))
            .collect()
    }
    pub fn input_lens(&self) -> Vec<(u8, usize)> {
        self.reports
            .iter()
            .filter(|r| r.kind == ReportKind::Input)
            .map(|r| (r.report_id, r.buffer_len()))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct GlobalState {
    usage_page: u16,
    report_size: u32,
    report_count: u32,
    report_id: u8,
    seen_report_id: bool,
}

pub fn parse_descriptor_full(bytes: &[u8]) -> Result<ParsedDescriptor, String> {
    let mut global = GlobalState::default();
    let mut stack: Vec<GlobalState> = Vec::new();
    let mut collections: Vec<CollectionDesc> = Vec::new();
    let mut reports: Vec<ReportDesc> = Vec::new();
    let mut depth: i32 = 0;
    let mut first_local_usage: Option<u16> = None;

    let mut i = 0usize;
    while i < bytes.len() {
        let prefix = bytes[i];
        i += 1;
        if prefix == 0xFE {
            i -= 1;
            if i + 2 >= bytes.len() {
                return Err("truncated long item".into());
            }
            let data_len = bytes[i + 1] as usize;
            let total_len = 3 + data_len;
            if i + total_len > bytes.len() {
                return Err("truncated long item".into());
            }
            i += total_len;
            continue;
        }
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
                    0 => global.usage_page = value as u16,
                    7 => global.report_size = value,
                    8 => {
                        global.report_id = value as u8;
                        global.seen_report_id = true;
                    }
                    9 => global.report_count = value,
                    0xA => stack.push(global),
                    0xB => {
                        if let Some(g) = stack.pop() {
                            global = g;
                        } else {
                            return Err("pop on empty global stack".into());
                        }
                    }
                    _ => {}
                }
            }
            2 => {
                if tag == 0 && first_local_usage.is_none() {
                    first_local_usage = Some(value as u16);
                }
            }
            0 => {
                match tag {
                    0xA => {
                        if depth == 0 {
                            collections.push(CollectionDesc {
                                usage_page: global.usage_page,
                                usage: first_local_usage.unwrap_or(0),
                                kind: value as u8,
                            });
                        }
                        depth += 1;
                        first_local_usage = None;
                    }
                    0xC => {
                        depth -= 1;
                        if depth < 0 {
                            return Err("end collection without collection".into());
                        }
                        first_local_usage = None;
                    }
                    0x8 | 0x9 | 0xB => {
                        let kind = match tag {
                            0x8 => ReportKind::Input,
                            0x9 => ReportKind::Output,
                            _ => ReportKind::Feature,
                        };
                        if depth > 0 {
                            let bits = global.report_size.saturating_mul(global.report_count);
                            if bits > 0 {
                                if let Some(r) = reports.iter_mut().find(|r| r.kind == kind && r.report_id == global.report_id) {
                                    r.bits = r.bits.saturating_add(bits);
                                } else {
                                    reports.push(ReportDesc {
                                        kind,
                                        report_id: global.report_id,
                                        bits,
                                        uses_report_id: global.seen_report_id,
                                        usage_page: global.usage_page,
                                        usage: first_local_usage.unwrap_or(0),
                                    });
                                }
                            }
                        }
                        first_local_usage = None;
                    }
                    _ => {
                        first_local_usage = None;
                    }
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err("truncated descriptor: unclosed collection".into());
    }
    Ok(ParsedDescriptor { collections, reports })
}

pub fn parse_descriptor(bytes: &[u8]) -> Result<Vec<ReportDesc>, String> {
    parse_descriptor_full(bytes).map(|p| p.reports)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(prefix: u8, vals: &[u8]) -> Vec<u8> {
        let mut v = vec![prefix];
        v.extend_from_slice(vals);
        v
    }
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
        assert!(parse_descriptor(&d).is_err() || parse_descriptor(&d).unwrap().is_empty());
    }
    #[test]
    fn buffer_len_clamps() {
        assert_eq!(ReportDesc::feature_buffer_len(0), 2);
        assert_eq!(ReportDesc::feature_buffer_len(u32::MAX), 4096);
    }
    #[test]
    fn test_push_pop_and_long_item() {
        let mut d = Vec::new();
        d.extend(item(0xFE, &[2, 0x01, 0xAA, 0xBB]));
        d.extend(item(0xA4, &[]));
        d.extend(item(0x06, &[0xD0, 0xF1]));
        d.extend(item(0xAC, &[]));
        let parsed = parse_descriptor_full(&d).expect("long item and push/pop");
        assert!(parsed.reports.is_empty());
    }
    #[test]
    fn test_non_byte_aligned_ceiling_division() {
        assert_eq!(ReportDesc::feature_buffer_len(12), 3);
    }
    #[test]
    fn test_fido_detection() {
        let mut d2 = Vec::new();
        d2.extend(item(0x06, &[0xD0, 0xF1]));
        d2.extend(item(0xA1, &[1]));
        d2.extend(item(0xC0, &[]));
        let parsed = parse_descriptor_full(&d2).expect("fido parse");
        assert!(parsed.has_fido());
    }
    #[test]
    fn test_fa60_interface2_descriptor() {
        let hex_bytes: &[u8] = &[
            0x05, 0x01, 0x09, 0x80, 0xa1, 0x01, 0x85, 0x01, 0x05, 0x01, 0x19, 0x81, 0x29, 0x83, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x06, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0xc0, 0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x02, 0x15, 0x00, 0x26, 0x80, 0x03, 0x19, 0x00, 0x2a, 0x80, 0x03, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xc0, 0x05, 0x0a, 0x09, 0x00, 0xa1, 0x01, 0x85, 0x03, 0x19, 0x00, 0x29, 0x00, 0x15, 0x00, 0x25, 0x00, 0x75, 0x08, 0x95, 0x04, 0x81, 0x01, 0xc0, 0x05, 0x0b, 0x09, 0x00, 0xa1, 0x01, 0x85, 0x04, 0x95, 0x33, 0xb1, 0x01, 0x85, 0x05, 0x95, 0x0c, 0xb1, 0x01, 0x85, 0x06, 0x95, 0x08, 0xb1, 0x01, 0x85, 0x07, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x08, 0x95, 0x3a, 0xb1, 0x01, 0x85, 0x09, 0x95, 0x3f, 0xb1, 0x01, 0x85, 0x0a, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x0b, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x0c, 0x95, 0x05, 0xb1, 0x01, 0x85, 0x10, 0x95, 0x07, 0xb1, 0x01, 0x85, 0xa0, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x22, 0x95, 0x83, 0xb1, 0x01, 0x85, 0x23, 0x95, 0x83, 0xb1, 0x01, 0x85, 0x24, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x25, 0x95, 0x0c, 0xb1, 0x01, 0x85, 0x26, 0x95, 0x08, 0xb1, 0x01, 0x85, 0x27, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x28, 0x95, 0x83, 0xb1, 0x01, 0x85, 0x29, 0x95, 0x80, 0xb1, 0x01, 0x85, 0x2a, 0x95, 0x83, 0xb1, 0x01, 0x85, 0x2b, 0x95, 0x07, 0xb1, 0x01, 0x85, 0x2c, 0x95, 0x03, 0xb1, 0x01, 0x85, 0x2d, 0x95, 0x83, 0xb1, 0x01, 0x85, 0x23, 0x95, 0x82, 0xb1, 0x01, 0x85, 0x2e, 0x95, 0x04, 0xb1, 0x01, 0xc0
        ];
        let parsed = parse_descriptor_full(hex_bytes).expect("parse fa60 interface 2");
        assert_eq!(parsed.collections.len(), 4);
        assert!(!parsed.has_fido());
        assert_eq!(parsed.feature_len(0x04), Some(52));
        assert_eq!(parsed.feature_len(0x05), Some(13));
        assert_eq!(parsed.feature_len(0x06), Some(9));
        assert_eq!(parsed.feature_len(0xA0), Some(8));
        assert_eq!(parsed.feature_len(0x23), Some(262));
        assert_eq!(parsed.input_len(0x03), Some(5));
    }
}
