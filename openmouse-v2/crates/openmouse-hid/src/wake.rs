use std::collections::{BTreeSet, HashMap};
use std::ffi::CString;
use std::sync::Arc;
use parking_lot::{Mutex, Condvar};
use std::time::{Duration, Instant};

pub struct WakeMonitor {
    state: Arc<(Mutex<WatchState>, Condvar)>,
    thread_handle: Option<std::thread::JoinHandle<()>>,
}

struct WatchState {
    keys: BTreeSet<String>,
    stop: bool,
    generation: u64,
}

impl WakeMonitor {
    pub fn spawn<F>(on_wake: F) -> Self
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        let state = Arc::new((
            Mutex::new(WatchState {
                keys: BTreeSet::new(),
                stop: false,
                generation: 0,
            }),
            Condvar::new(),
        ));

        let state_clone = state.clone();
        let thread_handle = Some(std::thread::spawn(move || {
            let (mtx, cvar) = &*state_clone;
            let mut open_handles: HashMap<String, Vec<hidapi::HidDevice>> = HashMap::new();
            let mut last_fired: HashMap<String, Instant> = HashMap::new();

            loop {
                let (keys_to_watch, stop) = {
                    let mut guard = mtx.lock();
                    loop {
                        if guard.stop {
                            return;
                        }
                        if !guard.keys.is_empty() {
                            break (guard.keys.clone(), guard.stop);
                        }
                        // When keys is empty and !stop, drop open_handles completely and wait on Condvar.
                        open_handles.clear();
                        cvar.wait(&mut guard);
                        if guard.stop {
                            return;
                        }
                        if !guard.keys.is_empty() {
                            break (guard.keys.clone(), guard.stop);
                        }
                    }
                };

                if stop {
                    open_handles.clear();
                    return;
                }

                // Remove handles for keys no longer in keys.
                open_handles.retain(|k, _| keys_to_watch.contains(k));
                last_fired.retain(|k, _| keys_to_watch.contains(k));

                // For any key in keys without open handles (and past 500ms cooldown), look up paths and open.
                let now = Instant::now();
                let mut opened_any = false;

                for key in &keys_to_watch {
                    if open_handles.contains_key(key) {
                        continue;
                    }
                    if let Some(last) = last_fired.get(key) {
                        if now.duration_since(*last) < Duration::from_millis(500) {
                            continue;
                        }
                    }

                    if let Some((vid, pid)) = parse_vid_pid(key) {
                        let paths = find_mouse_input_paths(vid, pid);
                        if !paths.is_empty() {
                            if let Ok(api) = hidapi::HidApi::new() {
                                #[cfg(target_os = "macos")]
                                api.set_open_exclusive(false);

                                let mut devs = Vec::new();
                                for path in paths {
                                    if let Ok(c_path) = CString::new(path) {
                                        if let Ok(dev) = api.open_path(&c_path) {
                                            // Drain any stale buffered kernel hidraw packets before arming wake watch.
                                            let mut drain = [0u8; 64];
                                            for _ in 0..8 {
                                                match dev.read_timeout(&mut drain, 0) {
                                                    Ok(n) if n > 0 => continue,
                                                    _ => break,
                                                }
                                            }
                                            devs.push(dev);
                                        }
                                    }
                                }
                                if !devs.is_empty() {
                                    open_handles.insert(key.clone(), devs);
                                    opened_any = true;
                                }
                            }
                        }
                    }
                }

                if open_handles.is_empty() {
                    let mut guard = mtx.lock();
                    if guard.stop {
                        return;
                    }
                    let _ = cvar.wait_for(&mut guard, Duration::from_millis(250));
                    continue;
                }

                let total_devs: usize = open_handles.values().map(|d| d.len()).sum();
                let per_dev_timeout_ms = (120 / total_devs.max(1)).clamp(15, 120) as i32;

                let mut awakened_keys = Vec::new();
                let mut dead_keys = Vec::new();

                for (key, devs) in open_handles.iter_mut() {
                    {
                        let guard = mtx.lock();
                        if guard.stop {
                            return;
                        }
                    }

                    let mut fired = false;
                    for dev in devs.iter() {
                        let mut buf = [0u8; 64];
                        match dev.read_timeout(&mut buf, per_dev_timeout_ms) {
                            Ok(n) if n > 0 => {
                                fired = true;
                                break;
                            }
                            Err(_) => {
                                dead_keys.push(key.clone());
                            }
                            _ => {}
                        }
                    }

                    if fired {
                        last_fired.insert(key.clone(), Instant::now());
                        awakened_keys.push(key.clone());
                    }
                }

                for dk in dead_keys {
                    open_handles.remove(&dk);
                }

                if !awakened_keys.is_empty() {
                    {
                        let mut guard = mtx.lock();
                        for ak in &awakened_keys {
                            guard.keys.remove(ak);
                        }
                    }
                    for ak in awakened_keys {
                        open_handles.remove(&ak);
                        on_wake(ak);
                    }
                }

                if !opened_any && open_handles.is_empty() {
                    let mut guard = mtx.lock();
                    if guard.stop {
                        return;
                    }
                    let _ = cvar.wait_for(&mut guard, Duration::from_millis(50));
                }
            }
        }));

        Self { state, thread_handle }
    }

    pub fn set_watching(&self, keys: Vec<String>) {
        let (mtx, cvar) = &*self.state;
        let mut guard = mtx.lock();
        guard.keys = keys.into_iter().collect();
        guard.generation = guard.generation.wrapping_add(1);
        cvar.notify_all();
    }

    pub fn watching_count(&self) -> usize {
        let (mtx, _) = &*self.state;
        let guard = mtx.lock();
        guard.keys.len()
    }

    pub fn stop(&mut self) {
        let (mtx, cvar) = &*self.state;
        {
            let mut guard = mtx.lock();
            guard.stop = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WakeMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn parse_vid_pid(key: &str) -> Option<(u16, u16)> {
    let base = key.split('#').next()?;
    let mut parts = base.split(':');
    let v_str = parts.next()?;
    let p_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let vid = u16::from_str_radix(v_str, 16).ok()?;
    let pid = u16::from_str_radix(p_str, 16).ok()?;
    Some((vid, pid))
}

pub fn find_mouse_input_paths(vid: u16, pid: u16) -> Vec<String> {
    crate::enumerate_devices()
        .into_iter()
        .filter(|d| d.vid == vid && d.pid == pid && d.usage_page == 0x01 && d.usage == 0x02)
        .map(|d| d.path)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_vid_pid_handles_plain_and_suffixed() {
        assert_eq!(parse_vid_pid("1d57:fa60"), Some((0x1d57, 0xfa60)));
        assert_eq!(parse_vid_pid("1D57:FA60#extra"), Some((0x1d57, 0xfa60)));
        assert_eq!(parse_vid_pid("invalid"), None);
        assert_eq!(parse_vid_pid("1d57:fa60:extra"), None);
    }

    #[test]
    fn wake_monitor_empty_watch_and_clean_drop() {
        let start = Instant::now();
        let mut monitor = WakeMonitor::spawn(|_| {});
        monitor.set_watching(vec![]);
        monitor.stop();
        assert!(start.elapsed() < Duration::from_millis(300));
    }

    #[test]
    fn wake_monitor_set_and_clear_watching() {
        let mut monitor = WakeMonitor::spawn(|_| {});
        monitor.set_watching(vec!["dead:beef".to_string()]);
        assert_eq!(monitor.watching_count(), 1);
        monitor.set_watching(vec![]);
        assert_eq!(monitor.watching_count(), 0);
        let start = Instant::now();
        monitor.stop();
        assert!(start.elapsed() < Duration::from_millis(400));
    }
}
