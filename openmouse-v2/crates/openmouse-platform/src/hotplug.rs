use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub const POLL_ACTIVE: Duration = Duration::from_secs(3);
pub const POLL_INACTIVE: Duration = Duration::from_secs(15);
#[cfg(windows)]
pub const WINDOWS_DEBOUNCE: Duration = Duration::from_millis(700);
pub const DEBOUNCE: Duration = Duration::from_millis(700);

pub fn poll_interval(active: bool) -> Duration {
    if active { POLL_ACTIVE } else { POLL_INACTIVE }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotplugEvent {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub current: BTreeSet<String>,
}

pub fn device_signature() -> BTreeSet<String> {
    openmouse_hid::enumerate_devices()
        .iter()
        .map(|d| format!("{}@{}", openmouse_hid::routing::group_key(d.vid, d.pid), d.path))
        .collect()
}

#[derive(Debug)]
pub struct HotplugMonitor {
    current: BTreeSet<String>,
    pending: BTreeSet<String>,
    pending_since: Option<Instant>,
}

impl Default for HotplugMonitor {
    fn default() -> Self { Self::new() }
}

impl HotplugMonitor {
    pub fn new() -> Self {
        Self { current: BTreeSet::new(), pending: BTreeSet::new(), pending_since: None }
    }
    pub fn with_devices(devices: BTreeSet<String>) -> Self {
        Self { current: devices, pending: BTreeSet::new(), pending_since: None }
    }
    pub fn current(&self) -> &BTreeSet<String> { &self.current }

    pub fn observe(&mut self, observed: BTreeSet<String>, now: Instant) -> Option<HotplugEvent> {
        if observed == self.current {
            self.pending = observed;
            self.pending_since = None;
            return None;
        }
        match self.pending_since {
            None => {
                self.pending = observed;
                self.pending_since = Some(now);
                None
            }
            Some(since) => {
                if observed != self.pending {
                    self.pending = observed;
                    self.pending_since = Some(now);
                    return None;
                }
                if now.duration_since(since) < DEBOUNCE { return None; }
                let added: Vec<String> = self.pending.difference(&self.current).cloned().collect();
                let removed: Vec<String> = self.current.difference(&self.pending).cloned().collect();
                self.current = self.pending.clone();
                self.pending_since = None;
                if added.is_empty() && removed.is_empty() { None }
                else { Some(HotplugEvent { added, removed, current: self.current.clone() }) }
            }
        }
    }

    pub fn poll(&mut self) -> Option<HotplugEvent> {
        self.observe(device_signature(), Instant::now())
    }
}

#[cfg(windows)]
pub const WINDOWS_NOTIFICATION_API: &str = "CM_Register_Notification";

#[cfg(test)]
mod tests {
    use super::*;
    fn set(items: &[&str]) -> BTreeSet<String> { items.iter().map(|s| s.to_string()).collect() }
    #[test]
    fn hotplug_poll_intervals() {
        assert_eq!(poll_interval(true), Duration::from_secs(3));
        assert_eq!(poll_interval(false), Duration::from_secs(15));
    }
    #[test]
    fn hotplug_debounce_collapses_flap() {
        let mut m = HotplugMonitor::with_devices(set(&["046d:c547"]));
        let t0 = Instant::now();
        assert!(m.observe(set(&["046d:c547", "1532:0091"]), t0).is_none());
        assert!(m.observe(set(&["046d:c547"]), t0 + Duration::from_millis(300)).is_none());
        assert!(m.observe(set(&["046d:c547", "1532:0091"]), t0 + Duration::from_millis(400)).is_none());
        assert!(m.observe(set(&["046d:c547", "1532:0091"]), t0 + Duration::from_millis(900)).is_none());
        let ev = m.observe(set(&["046d:c547", "1532:0091"]), t0 + Duration::from_millis(1200)).expect("event");
        assert_eq!(ev.added, vec!["1532:0091".to_string()]);
        assert!(ev.removed.is_empty());
    }
    #[test]
    fn hotplug_removal_event() {
        let mut m = HotplugMonitor::with_devices(set(&["046d:c547", "1532:0091"]));
        let t0 = Instant::now();
        assert!(m.observe(set(&["046d:c547"]), t0).is_none());
        let ev = m.observe(set(&["046d:c547"]), t0 + Duration::from_millis(800)).expect("event");
        assert_eq!(ev.removed, vec!["1532:0091".to_string()]);
        assert!(ev.added.is_empty());
    }
    #[test]
    fn hotplug_no_change_no_event() {
        let mut m = HotplugMonitor::with_devices(set(&["046d:c547"]));
        assert!(m.observe(set(&["046d:c547"]), Instant::now()).is_none());
    }
}
