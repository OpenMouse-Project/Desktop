//! Event-driven USB hotplug watcher (S-Class §4.1): tails `udevadm monitor
//! --kernel` lines for the `usb` subsystem, debounces bursts (150 ms quiet
//! window), and invokes the callback once per burst. Safe std-only subprocess
//! plumbing — no netlink/socket syscalls, no unsafe code. If `udevadm` is
//! unavailable the watcher simply never starts and callers fall back to
//! manual rescans.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Debounce window after the first hotplug line of a burst.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// Action word of a udev/kernel monitor line, when it is a USB hotplug event.
/// Lines look like:
/// `KERNEL[1717.123456] add      /devices/pci0000:00/0000:00:14.0/usb3/3-6 (usb)`
/// `UDEV  [1717.123456] bind     /devices/pci0000:00/0000:00:14.0/usb3/3-6:1.0 (usb)`
pub fn hotplug_action(line: &str) -> Option<&'static str> {
    let mut action: Option<&'static str> = None;
    let mut is_usb = false;
    for tok in line.split_whitespace() {
        match tok {
            "add" => action = Some("add"),
            "remove" => action = Some("remove"),
            "bind" => action = Some("bind"),
            "unbind" => action = Some("unbind"),
            _ => {}
        }
        if tok.contains("/usb") || tok == "(usb)" {
            is_usb = true;
        }
    }
    if is_usb {
        action
    } else {
        None
    }
}

/// Spawn the watcher thread. Returns None when `udevadm` cannot be started.
pub fn spawn_usb_watcher<F>(on_change: F) -> Option<JoinHandle<()>>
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
        let mut child = Command::new("udevadm")
            .args(["monitor", "--kernel"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::Builder::new()
            .name("usb-hotplug-reader".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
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
        std::thread::Builder::new()
            .name("usb-hotplug".into())
            .spawn(move || loop {
                match rx.recv() {
                    Ok(first) => {
                        if hotplug_action(&first).is_none() {
                            continue;
                        }
                        // Debounce: drain the burst inside the quiet window.
                        while rx.recv_timeout(DEBOUNCE).is_ok() {}
                        on_change();
                    }
                    Err(_) => break,
                }
            })
            .ok()
    }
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
        // Non-USB subsystems and non-action lines are ignored.
        assert_eq!(hotplug_action("KERNEL[1.0] add /devices/pci0000:00/0000:00:1f.6/net/eth0 (net)"), None);
        assert_eq!(hotplug_action("KERNEL[1.0] change /devices/pci0000:00/0000:00:14.0/usb3/3-6 (usb)"), None);
        assert_eq!(hotplug_action("random noise"), None);
        assert_eq!(hotplug_action(""), None);
    }
}
