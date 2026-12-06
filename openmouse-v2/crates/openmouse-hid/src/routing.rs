use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const RAZER_DECLARING_ONLY: [(u16, u16); 3] = [(0x1532, 0x0091), (0x1532, 0x007d), (0x1532, 0x0099)];

pub fn is_declaring_only(vid: u16, pid: u16) -> bool { RAZER_DECLARING_ONLY.contains(&(vid, pid)) }

pub fn group_key(vid: u16, pid: u16) -> String { format!("{vid:04x}:{pid:04x}") }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitInfo {
    pub id: String,
    pub usage_page: u16,
    pub usage: u16,
    /// Declared feature reports as (report_id, buffer_len incl. id byte).
    pub feature_lens: Vec<(u8, usize)>,
    pub output_lens: Vec<(u8, usize)>,
    pub input_lens: Vec<(u8, usize)>,
    pub collections: Vec<(u16, u16)>,
}

impl SplitInfo {
    pub fn feature_len(&self, report_id: u8) -> Option<usize> {
        self.feature_lens.iter().find(|(id, _)| *id == report_id).map(|(_, len)| *len)
    }
    pub fn output_len(&self, report_id: u8) -> Option<usize> {
        self.output_lens.iter().find(|(id, _)| *id == report_id).map(|(_, len)| *len)
    }
    pub fn input_len(&self, report_id: u8) -> Option<usize> {
        self.input_lens.iter().find(|(id, _)| *id == report_id).map(|(_, len)| *len)
    }
}

pub fn rank_splits(splits: &[SplitInfo], preferred: Option<(u16, u16)>) -> Vec<SplitInfo> {
    let mut out = splits.to_vec();
    out.sort_by_key(|s| {
        let exact = preferred == Some((s.usage_page, s.usage));
        let vendor = s.usage_page >= 0xFF00;
        let consumer = s.usage_page == 0x000C;
        (std::cmp::Reverse(exact), std::cmp::Reverse(vendor), std::cmp::Reverse(consumer))
    });
    out
}

#[derive(Debug, Default)]
pub struct RouteState {
    cache: HashMap<(u8, usize), String>,
}

impl RouteState {
    pub fn is_silent(&self, _split: &str) -> bool { false }
    pub fn cached(&self, report_id: u8, expected_len: usize) -> Option<&String> {
        self.cache.get(&(report_id, expected_len))
    }
    pub fn order_attempts(&self, splits: &[SplitInfo], report_id: u8, expected_len: usize, hinted: Option<&str>) -> Vec<SplitInfo> {
        let mut v: Vec<&SplitInfo> = splits.iter().collect();
        v.sort_by_key(|s| {
            let exact_match = s.feature_lens.iter().any(|(id, len)| *id == report_id && *len == expected_len);
            let id_match = s.feature_lens.iter().any(|(id, _)| *id == report_id);
            let is_hinted = hinted == Some(s.id.as_str());
            let declaring = !s.feature_lens.is_empty();
            (!exact_match, !id_match, !is_hinted, !declaring)
        });
        v.into_iter().cloned().collect()
    }
    pub fn record_send(&mut self, split: &str, report_id: u8, len: usize) {
        self.cache.insert((report_id, len), split.to_string());
    }
    pub fn record_reply(&mut self, split: &str, report_id: u8, _sent: &[u8], reply: &[u8]) {
        self.cache.insert((report_id, reply.len()), split.to_string());
    }
}

/// 50 ms duplicate suppression: same bytes, report 0x10/0x11, different split, < 50 ms.
pub fn is_duplicate(
    last: &Option<(String, Vec<u8>, Instant)>,
    split: &str, bytes: &[u8], now: Instant,
) -> bool {
    if bytes.is_empty() || (bytes[0] != 0x10 && bytes[0] != 0x11) { return false; }
    match last {
        Some((prev_split, prev_bytes, at)) => {
            prev_split != split && prev_bytes.as_slice() == bytes && now.duration_since(*at) < Duration::from_millis(50)
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn split(id: &str, page: u16, usage: u16, lens: &[usize]) -> SplitInfo {
        SplitInfo {
            id: id.into(),
            usage_page: page,
            usage,
            feature_lens: lens.iter().map(|l| (0, *l)).collect(),
            output_lens: Vec::new(),
            input_lens: Vec::new(),
            collections: Vec::new(),
        }
    }
    #[test]
    fn ranking_prefers_exact_then_vendor_then_consumer() {
        let s = vec![split("a", 0x0001, 0x0002, &[]), split("b", 0x000C, 1, &[]), split("c", 0xFF00, 1, &[]), split("d", 0x0001, 0x0005, &[])];
        let r = rank_splits(&s, Some((0x0001, 0x0005)));
        assert_eq!(r[0].id, "d");
        assert_eq!(r[1].id, "c");
        assert_eq!(r[2].id, "b");
    }
    #[test]
    fn record_reply_caches() {
        let mut st = RouteState::default();
        st.record_reply("s1", 1, &[1, 2, 3], &[1, 2, 3]);
        assert_eq!(st.cached(1, 3).map(|s| s.as_str()), Some("s1"));
    }
    #[test]
    fn attempt_order_exact_report_id_and_len_first() {
        let st = RouteState::default();
        let s1 = SplitInfo {
            id: "s1".into(),
            usage_page: 1,
            usage: 1,
            feature_lens: vec![(1, 8)],
            output_lens: Vec::new(),
            input_lens: Vec::new(),
            collections: Vec::new(),
        };
        let s2 = SplitInfo {
            id: "s2".into(),
            usage_page: 1,
            usage: 1,
            feature_lens: vec![(2, 8)],
            output_lens: Vec::new(),
            input_lens: Vec::new(),
            collections: Vec::new(),
        };
        let o = st.order_attempts(&[s1.clone(), s2.clone()], 1, 8, None);
        assert_eq!(o[0].id, "s1");
    }
    #[test]
    fn duplicate_suppression_window() {
        let now = Instant::now();
        let last = Some(("splitA".to_string(), vec![0x10, 1, 2], now));
        assert!(is_duplicate(&last, "splitB", &[0x10, 1, 2], now + Duration::from_millis(49)));
        assert!(!is_duplicate(&last, "splitB", &[0x10, 1, 2], now + Duration::from_millis(51)));
        assert!(!is_duplicate(&last, "splitA", &[0x10, 1, 2], now));
        assert!(!is_duplicate(&last, "splitB", &[0x12, 1, 2], now));
    }
    #[test]
    fn razer_declaring_only_pids() {
        assert!(is_declaring_only(0x1532, 0x0091));
        assert!(is_declaring_only(0x1532, 0x0099));
        assert!(!is_declaring_only(0x1532, 0x0080));
        assert_eq!(group_key(0x046d, 0xc547), "046d:c547");
    }
}
