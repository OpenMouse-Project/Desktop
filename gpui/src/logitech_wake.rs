use futures::channel::mpsc;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Watch {
    slot: u8,
    status: u8,
    last: Option<Instant>,
}

static WATCHED: Mutex<BTreeMap<String, Watch>> = Mutex::new(BTreeMap::new());
static SUBSCRIBERS: Mutex<Vec<mpsc::UnboundedSender<String>>> = Mutex::new(Vec::new());

pub fn watch(key: &str, slot: u8, status: u8) {
    if let Ok(mut watched) = WATCHED.lock() {
        let last = watched.get(key).and_then(|w| w.last);
        watched.insert(key.to_string(), Watch { slot, status, last });
    }
}

pub fn subscribe() -> mpsc::UnboundedReceiver<String> {
    let (tx, rx) = mpsc::unbounded();
    if let Ok(mut subs) = SUBSCRIBERS.lock() {
        subs.push(tx);
    }
    rx
}

pub fn note(key: &str, report_id: u8, data: &[u8]) {
    if !key.starts_with("046d:") || !matches!(report_id, 0x10 | 0x11) {
        return;
    }
    let Some(kind) = note_at(key, report_id, data, Instant::now()) else { return };
    crate::logging::log(&format!("[logitech] {key} woke ({kind})"));
    if let Ok(mut subs) = SUBSCRIBERS.lock() {
        subs.retain(|tx| tx.unbounded_send(key.to_string()).is_ok());
    }
}

fn note_at(key: &str, report_id: u8, data: &[u8], now: Instant) -> Option<&'static str> {
    let mut watched = WATCHED.lock().ok()?;
    let watch = watched.get_mut(key)?;
    let kind = is_wake(report_id, data, watch.slot, watch.status)?;
    if watch.last.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(2)) {
        return None;
    }
    watch.last = Some(now);
    Some(kind)
}

fn is_wake(report_id: u8, data: &[u8], slot: u8, status: u8) -> Option<&'static str> {
    match *data {
        [index, 0x41, _, flags, ..] if report_id == 0x10 && index == slot && flags & 0x40 == 0 => Some("0x41"),
        [index, feature, function, _, ..] if status != 0 && index == slot && feature == status && function & 0x0f == 0 => {
            Some("0x1D4B")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_link_up_and_wireless_status_events_only() {
        assert_eq!(is_wake(0x10, &[0x01, 0x41, 0x0c, 0x22, 0xbe, 0x40], 1, 0x17), Some("0x41"));
        assert_eq!(is_wake(0x10, &[0x01, 0x41, 0x0c, 0x62, 0xbe, 0x40], 1, 0x17), None);
        assert_eq!(is_wake(0x10, &[0x02, 0x41, 0x0c, 0x22, 0xbe, 0x40], 1, 0x17), None);
        assert_eq!(is_wake(0x11, &[0x01, 0x17, 0x00, 0x01, 0x01, 0x01], 1, 0x17), Some("0x1D4B"));
        assert_eq!(is_wake(0x11, &[0x01, 0x17, 0x05, 0x01, 0x01, 0x01], 1, 0x17), None);
        assert_eq!(is_wake(0x11, &[0x01, 0x00, 0x00, 0x01, 0x01, 0x01], 1, 0), None);
        assert_eq!(is_wake(0x10, &[0x01, 0x41, 0x0c], 1, 0x17), None);
    }

    #[test]
    fn coalesces_signals_per_key_within_two_seconds() {
        let up = [0x01, 0x41, 0x0c, 0x22, 0xbe, 0x40];
        let start = Instant::now();
        watch("046d:aaa1", 1, 0x17);
        assert!(note_at("046d:aaa1", 0x10, &up, start).is_some());
        assert!(note_at("046d:aaa1", 0x10, &up, start + Duration::from_millis(1500)).is_none());
        assert!(note_at("046d:aaa1", 0x10, &up, start + Duration::from_millis(2100)).is_some());
        assert!(note_at("046d:aaa2", 0x10, &up, start).is_none());
    }
}
