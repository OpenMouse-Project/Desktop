//! Event-driven USB hotplug watcher (S-Class §4.1): tails `udevadm monitor
//! --kernel` lines for the `usb` subsystem, debounces bursts (150 ms quiet
//! window), and invokes the callback once per burst. Safe std-only subprocess
//! plumbing — no netlink/socket syscalls, no unsafe code. If `udevadm` is
//! unavailable the watcher simply never starts and callers fall back to
//! manual rescans.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Debounce window after the first hotplug line of a burst.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// Action word of a udev/kernel monitor line, when it is a USB or hidraw hotplug event.
pub fn hotplug_action(line: &str) -> Option<&'static str> {
    let mut action: Option<&'static str> = None;
    let mut is_target = false;
    for tok in line.split_whitespace() {
        match tok {
            "add" => action = Some("add"),
            "remove" => action = Some("remove"),
            "bind" => action = Some("bind"),
            "unbind" => action = Some("unbind"),
            _ => {}
        }
        if tok.contains("/usb") || tok == "(usb)" || tok.contains("/hidraw") || tok == "(hidraw)" {
            is_target = true;
        }
    }
    if is_target {
        action
    } else {
        None
    }
}

/// RAII handle owning the udevadm child process and background threads.
pub struct UsbWatcherHandle {
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    threads: Vec<JoinHandle<()>>,
}

impl UsbWatcherHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

impl Drop for UsbWatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawn the managed USB and hidraw watcher. Returns None when `udevadm` cannot be started.
pub fn spawn_usb_watcher_managed<F>(on_change: F) -> Option<UsbWatcherHandle>
where
    F: Fn() + Send + 'static,
{
    #[cfg(not(target_os = "linux"))]
    {
        let _ = on_change;
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(None));

        let mut cmd = Command::new("udevadm");
        cmd.args(["monitor", "--kernel", "--subsystem-match=usb", "--subsystem-match=hidraw"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped());

        let mut spawned = cmd.spawn().ok()?;
        let stdout = spawned.stdout.take()?;
        {
            let mut guard = child.lock().ok()?;
            *guard = Some(spawned);
        }

        let (tx, rx) = mpsc::channel::<String>();
        let stop_reader = Arc::clone(&stop);
        let reader_handle = std::thread::Builder::new()
            .name("usb-hotplug-reader".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    if stop_reader.load(Ordering::SeqCst) {
                        break;
                    }
                    match line {
                        Ok(l) => {
                            if tx.send(l).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            })
            .ok()?;

        let stop_dispatcher = Arc::clone(&stop);
        let dispatcher_handle = std::thread::Builder::new()
            .name("usb-hotplug".into())
            .spawn(move || loop {
                if stop_dispatcher.load(Ordering::SeqCst) {
                    break;
                }
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(first) => {
                        if hotplug_action(&first).is_none() {
                            continue;
                        }
                        // Trailing debounce: reset quiet window whenever more events arrive.
                        let mut start = Instant::now();
                        while start.elapsed() < DEBOUNCE {
                            if stop_dispatcher.load(Ordering::SeqCst) {
                                break;
                            }
                            let remaining = DEBOUNCE.saturating_sub(start.elapsed());
                            if remaining.is_zero() {
                                break;
                            }
                            match rx.recv_timeout(remaining) {
                                Ok(_) => start = Instant::now(),
                                Err(mpsc::RecvTimeoutError::Timeout) => break,
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        if stop_dispatcher.load(Ordering::SeqCst) {
                            break;
                        }
                        on_change();
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            })
            .ok()?;

        Some(UsbWatcherHandle {
            stop,
            child,
            threads: vec![reader_handle, dispatcher_handle],
        })
    }
}

/// Backward compatibility watcher returning a single JoinHandle.
pub fn spawn_usb_watcher<F>(on_change: F) -> Option<JoinHandle<()>>
where
    F: Fn() + Send + 'static,
{
    let mut handle = spawn_usb_watcher_managed(on_change)?;
    // Extract threads and return one joining thread or spawn a joiner wrapper.
    // To match legacy signature returning JoinHandle<()> that waits on child/threads:
    let child_arc = Arc::clone(&handle.child);
    let threads = std::mem::take(&mut handle.threads);
    // Disarm handle so Drop doesn't kill it prematurely while the returned thread runs
    handle.stop = Arc::new(AtomicBool::new(true));
    handle.child = Arc::new(Mutex::new(None));
    std::thread::Builder::new()
        .name("usb-watcher-joiner".into())
        .spawn(move || {
            for t in threads {
                let _ = t.join();
            }
            if let Ok(mut guard) = child_arc.lock() {
                if let Some(mut c) = guard.take() {
                    let _ = c.wait();
                }
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotplug_line_classification() {
        assert_eq!(
            hotplug_action("KERNEL[1717.123456] add      /devices/pci0000:00/0000:00:14.0/usb3/3-6 (usb)"),
            Some("add")
        );
        assert_eq!(
            hotplug_action("KERNEL[1717.123456] remove   /devices/pci0000:00/0000:00:14.0/usb3/3-6 (usb)"),
            Some("remove")
        );
        assert_eq!(
            hotplug_action("UDEV  [1717.123456] bind     /devices/pci0000:00/0000:00:14.0/usb3/3-6:1.0 (usb)"),
            Some("bind")
        );
        assert_eq!(
            hotplug_action("KERNEL[1717.123456] unbind   /devices/pci0000:00/0000:00:14.0/usb3/3-6:1.0 (usb)"),
            Some("unbind")
        );
        // Hidraw classifications
        assert_eq!(
            hotplug_action("KERNEL[1717.123456] add      /devices/pci0000:00/0000:00:14.0/usb3/3-6/3-6:1.0/0003:1532:0091.0001/hidraw/hidraw0 (hidraw)"),
            Some("add")
        );
        assert_eq!(
            hotplug_action("KERNEL[1717.123456] remove   .../hidraw0 (hidraw)"),
            Some("remove")
        );
        // Non-USB subsystems and non-action lines are ignored.
        assert_eq!(hotplug_action("KERNEL[1.0] add /devices/pci0000:00/0000:00:1f.6/net/eth0 (net)"), None);
        assert_eq!(hotplug_action("KERNEL[1.0] change /devices/pci0000:00/0000:00:14.0/usb3/3-6 (usb)"), None);
        assert_eq!(hotplug_action("random noise"), None);
        assert_eq!(hotplug_action(""), None);
    }

    #[test]
    fn usb_watcher_handle_drop_kills_child_cleanly() {
        if let Some(h) = spawn_usb_watcher_managed(|| {}) {
            drop(h);
        }
    }
}
