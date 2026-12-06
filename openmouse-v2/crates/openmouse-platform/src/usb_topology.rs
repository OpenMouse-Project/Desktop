use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbDeviceInfo {
    pub port_label: String,
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub speed_mbps: u32,
    pub device_class: u8,
    pub is_mouse_like: bool,
    pub is_high_bandwidth: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbController {
    pub name: String,
    pub bus: u32,
    pub devices: Vec<UsbDeviceInfo>,
    pub contention: bool,
}

fn read_trim(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn parse_hex_u16(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim(), 16).ok()
}

fn is_mouse_like(name: &str, class: u8) -> bool {
    let n = name.to_lowercase();
    class == 0x03
        || n.contains("mouse")
        || n.contains("dongle")
        || n.contains("receiver")
        || n.contains("2.4g")
}

fn is_high_bandwidth(name: &str, class: u8) -> bool {
    let n = name.to_lowercase();
    class == 0x0E
        || class == 0x01
        || n.contains("webcam")
        || n.contains("camera")
        || n.contains("audio")
        || n.contains("capture")
}

pub fn scan_from(root: &Path) -> Vec<UsbController> {
    let mut by_bus: BTreeMap<u32, Vec<UsbDeviceInfo>> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(busnum) = read_trim(&path.join("busnum")).and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Some(vid) = read_trim(&path.join("idVendor")).and_then(|s| parse_hex_u16(&s)) else {
            continue;
        };
        let pid = read_trim(&path.join("idProduct")).and_then(|s| parse_hex_u16(&s)).unwrap_or(0);
        if vid == 0x1D6B {
            continue;
        }
        let name = read_trim(&path.join("product")).unwrap_or_else(|| "USB device".to_string());
        let class = read_trim(&path.join("bDeviceClass"))
            .and_then(|s| u8::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0);
        let speed = read_trim(&path.join("speed")).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let port_label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        by_bus.entry(busnum).or_default().push(UsbDeviceInfo {
            port_label,
            name: name.clone(),
            vid,
            pid,
            speed_mbps: speed,
            device_class: class,
            is_mouse_like: is_mouse_like(&name, class),
            is_high_bandwidth: is_high_bandwidth(&name, class),
        });
    }
    by_bus
        .into_iter()
        .map(|(bus, devices)| {
            let contention = devices.iter().any(|d| d.is_mouse_like)
                && devices.iter().any(|d| d.is_high_bandwidth);
            UsbController {
                name: format!("USB Host Controller {bus}"),
                bus,
                devices,
                contention,
            }
        })
        .collect()
}

pub fn scan() -> Vec<UsbController> {
    #[cfg(target_os = "linux")]
    {
        scan_from(Path::new("/sys/bus/usb/devices"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-usb-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }

    fn device(root: &Path, dirname: &str, spec: (u32, &str, &str, &str, &str, &str)) {
        let (bus, vid, pid, product, class, speed) = spec;
        let d = root.join(dirname);
        fs::create_dir_all(&d).expect("mkdir dev");
        fs::write(d.join("busnum"), bus.to_string()).expect("busnum");
        fs::write(d.join("idVendor"), vid).expect("vid");
        fs::write(d.join("idProduct"), pid).expect("pid");
        fs::write(d.join("product"), product).expect("product");
        fs::write(d.join("bDeviceClass"), class).expect("class");
        fs::write(d.join("speed"), speed).expect("speed");
    }

    #[test]
    fn usb_scan_groups_and_flags_contention() {
        let root = fixture("scan");
        device(&root, "2-1", (2, "1d57", "fa60", "2.4G Wireless Device", "0x00", "12"));
        device(&root, "2-2", (2, "046d", "0825", "HD Webcam", "0xef", "480"));
        device(&root, "1-1", (1, "1d6b", "0002", "xHCI Host Controller", "0x09", "480"));
        device(&root, "3-1", (3, "3434", "d030", "Keychron Link", "0x03", "480"));
        let controllers = scan_from(&root);
        assert_eq!(controllers.len(), 2, "root hub skipped, 2 buses: {controllers:?}");
        let bus2 = controllers.iter().find(|c| c.bus == 2).expect("bus2");
        assert!(bus2.contention, "mouse dongle + webcam on one bus must flag");
        let bus3 = controllers.iter().find(|c| c.bus == 3).expect("bus3");
        assert!(!bus3.contention);
        assert!(bus3.devices[0].is_mouse_like);
    }

    #[test]
    fn usb_scan_missing_root_empty() {
        assert!(scan_from(Path::new("/tmp/openmouse-usb-nope-xyz")).is_empty());
    }
}
