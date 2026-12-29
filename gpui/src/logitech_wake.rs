use futures::channel::mpsc;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Watch {
    slot: u8,
    status: u8,
    battery: Option<(u16, u8)>,
    last: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Charge {
    pub key: String,
    pub charging: bool,
    pub full: bool,
}

static WATCHED: Mutex<BTreeMap<String, Watch>> = Mutex::new(BTreeMap::new());
static SUBSCRIBERS: Mutex<Vec<mpsc::UnboundedSender<String>>> = Mutex::new(Vec::new());
static CHARGE_SUBSCRIBERS: Mutex<Vec<mpsc::UnboundedSender<Charge>>> = Mutex::new(Vec::new());

pub fn watch(key: &str, slot: u8, status: u8, battery: Option<(u16, u8)>) {
    if let Ok(mut watched) = WATCHED.lock() {
        let last = watched.get(key).and_then(|w| w.last);
        watched.insert(key.to_string(), Watch { slot, status, battery, last });
    }
}

pub fn subscribe() -> mpsc::UnboundedReceiver<String> {
    add_subscriber(&SUBSCRIBERS)
}

pub fn subscribe_charge() -> mpsc::UnboundedReceiver<Charge> {
    add_subscriber(&CHARGE_SUBSCRIBERS)
}

fn add_subscriber<T>(subscribers: &Mutex<Vec<mpsc::UnboundedSender<T>>>) -> mpsc::UnboundedReceiver<T> {
    let (tx, rx) = mpsc::unbounded();
    if let Ok(mut subs) = subscribers.lock() {
        subs.push(tx);
    }
    rx
}

pub fn note(key: &str, report_id: u8, data: &[u8]) {
    if !key.starts_with("046d:") || !matches!(report_id, 0x10 | 0x11) {
        return;
    }
    if let Some(charge) = charge_at(key, data) {
        if let Ok(mut subs) = CHARGE_SUBSCRIBERS.lock() {
            subs.retain(|tx| tx.unbounded_send(charge.clone()).is_ok());
        }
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

fn charge_at(key: &str, data: &[u8]) -> Option<Charge> {
    let watched = WATCHED.lock().ok()?;
    let watch = watched.get(key)?;
    let (feature, index) = watch.battery?;
    let [slot, from, 0x00, _, _, state, ..] = *data else { return None };
    if slot != watch.slot || from != index {
        return None;
    }
    let (charging, full) = charge_state(feature, state);
    Some(Charge { key: key.to_string(), charging, full })
}

fn charge_state(feature: u16, state: u8) -> (bool, bool) {
    match (feature, state) {
        (0x1001, flags) if flags & 0x80 != 0 && flags & 0x07 != 0 => (false, flags & 0x07 == 1),
        (0x1001, flags) => (flags & 0x90 != 0, false),
        (0x1004, 1 | 2) | (0x1000, 1 | 2 | 4) => (true, false),
        (0x1004 | 0x1000, 3) => (false, true),
        _ => (false, false),
    }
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
        watch("046d:aaa1", 1, 0x17, None);
        assert!(note_at("046d:aaa1", 0x10, &up, start).is_some());
        assert!(note_at("046d:aaa1", 0x10, &up, start + Duration::from_millis(1500)).is_none());
        assert!(note_at("046d:aaa1", 0x10, &up, start + Duration::from_millis(2100)).is_some());
        assert!(note_at("046d:aaa2", 0x10, &up, start).is_none());
    }

    #[test]
    fn a_battery_message_says_whether_the_mouse_charges() {
        let states = |feature, codes: &[u8]| codes.iter().map(|code| charge_state(feature, *code)).collect::<Vec<_>>();
        let (off, on, full) = ((false, false), (true, false), (false, true));
        assert_eq!(states(0x1004, &[0, 1, 2, 3, 4]), [off, on, on, full, off]);
        assert_eq!(states(0x1000, &[0, 1, 2, 3, 4, 5]), [off, on, on, full, on, off]);
        assert_eq!(states(0x1001, &[0x00, 0x20, 0x80, 0x88, 0x10, 0x90, 0x81, 0x91, 0x82]), [off, off, on, on, on, on, full, full, off]);
    }

    #[test]
    fn only_the_watched_mouses_own_battery_messages_are_passed_on() {
        let key = "046d:aaa3";
        let mut charges = subscribe_charge();
        let mut next = || std::iter::from_fn(|| charges.try_recv().ok()).filter(|c| c.key == key).collect::<Vec<_>>();
        let docked = [0x01, 0x08, 0x00, 0x46, 0x04, 0x01, 0x02];
        note(key, 0x11, &docked);
        watch(key, 1, 0x17, None);
        note(key, 0x11, &docked);
        assert_eq!(next(), []);
        watch(key, 1, 0x17, Some((0x1004, 0x08)));
        note(key, 0x11, &[0x01, 0x08, 0x1d, 0x46, 0x04, 0x01, 0x02]);
        note(key, 0x11, &[0x02, 0x08, 0x00, 0x46, 0x04, 0x01, 0x02]);
        note(key, 0x11, &[0x01, 0x09, 0x00, 0x46, 0x04, 0x01, 0x02]);
        note(key, 0x11, &[0x01, 0x08, 0x00, 0x46, 0x04]);
        note(key, 0x02, &docked);
        assert_eq!(next(), []);
        note(key, 0x11, &docked);
        note(key, 0x11, &[0x01, 0x08, 0x00, 0x46, 0x04, 0x00, 0x00]);
        let seen = next().into_iter().map(|c| (c.charging, c.full)).collect::<Vec<_>>();
        assert_eq!(seen, [(true, false), (false, false)]);
    }
}
