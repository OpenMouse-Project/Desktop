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
    /// sysfs `version` attribute (e.g. "2.00"), empty when unavailable.
    pub usb_version: String,
    /// `bMaxPower` in mA, 0 when unavailable.
    pub max_power_ma: u32,
    /// bInterval of the first interrupt/isochronous endpoint, when present.
    pub b_interval: Option<u32>,
    /// That endpoint's transfer type ("Interrupt" / "Isochronous" / ...), empty when none.
    pub endpoint_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbController {
    pub name: String,
    pub bus: u32,
    pub devices: Vec<UsbDeviceInfo>,
    pub contention: bool,
    /// PCI address of the host controller function (e.g. "0000:00:14.0"), "" when unknown.
    pub pci_address: String,
    /// Classified by `classify_cpu_direct` (Intel 0d.x, or directly under the
    /// CPU root complex host bridge on AMD; Intel PCH 14.0 is always chipset).
    pub is_cpu_direct: bool,
    /// Root-hub port count (`maxchild` on the root hub), 0 when unknown.
    pub root_port_count: u32,
}

/// Extract a PCI address (`dddd:hh:ff.f`) from a canonicalized sysfs path, if any component matches.
fn pci_from_canonical(path: &Path) -> String {
    for part in path.components() {
        let s = part.as_os_str().to_string_lossy();
        let hex = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_hexdigit());
        let mut it = s.rsplit(':');
        if let (Some(func), Some(mid), Some(dom)) = (it.next(), it.next(), it.next()) {
            if dom.len() == 4 && mid.len() == 2 && func.len() == 4
                && hex(&dom) && hex(&mid)
                && func.chars().nth(2) == Some('.') && hex(&func[..2]) && hex(&func[3..])
            {
                return s.into_owned();
            }
        }
    }
    String::new()
}

/// Parent PCI address of a canonicalized sysfs path: the PCI component above
/// the controller's own (e.g. a bridge `0000:00:03.1` above `0000:03:00.3`), "" if none.
fn pci_parent_from_canonical(path: &Path) -> String {
    let found: Vec<String> = path
        .components()
        .filter_map(|c| {
            let s = c.as_os_str().to_string_lossy().into_owned();
            (pci_from_canonical(Path::new(&format!("/{s}"))) == s).then_some(s)
        })
        .collect();
    if found.len() >= 2 {
        found[found.len() - 2].clone()
    } else {
        String::new()
    }
}

/// CPU-direct vs chipset classification (S-Class §4.2):
/// - Intel CPU-attached xHCI is PCI device `0d.x` (e.g. 0000:00:0d.0) -> CPU direct.
/// - Intel PCH xHCI is `14.0` -> chipset, even when it hangs off the host bridge.
/// - AMD: controllers directly under the CPU root complex (parent = host bridge
///   `0000:00:00.0`) are CPU-integrated; anything behind a Promontory/FCH bridge
///   (parent is a bridge device) is chipset.
pub fn classify_cpu_direct(pci: &str, parent_pci: &str) -> bool {
    let device = pci.rsplit(':').next().and_then(|bus_dev| bus_dev.split('.').next());
    match device {
        Some("0d") => true,
        Some("14") => false,
        _ => parent_pci == "0000:00:00.0",
    }
}

/// Parse the CPU model name from /proc/cpuinfo content ("model name" line).
pub fn parse_cpu_name(cpuinfo: &str) -> String {
    for line in cpuinfo.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim() == "model name" && !v.trim().is_empty() {
                return v.trim().to_string();
            }
        }
    }
    "CPU".to_string()
}

/// CPU model name from /proc/cpuinfo (Linux), falling back to "CPU".
pub fn cpu_name() -> String {
    #[cfg(target_os = "linux")]
    {
        parse_cpu_name(&fs::read_to_string("/proc/cpuinfo").unwrap_or_default())
    }
    #[cfg(not(target_os = "linux"))]
    {
        "CPU".to_string()
    }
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

/// First interrupt/isochronous endpoint under a device's interface dirs: (bInterval, type).
fn read_endpoint(dir: &Path) -> (Option<u32>, String) {
    let Ok(ifaces) = fs::read_dir(dir) else { return (None, String::new()) };
    let mut fallback: (Option<u32>, String) = (None, String::new());
    for iface in ifaces.flatten() {
        let iname = iface.file_name().to_string_lossy().into_owned();
        if !iname.contains(':') {
            continue;
        }
        let Ok(eps) = fs::read_dir(iface.path()) else { continue };
        for ep in eps.flatten() {
            let ename = ep.file_name().to_string_lossy().into_owned();
            if !ename.starts_with("ep_") {
                continue;
            }
            let ty = read_trim(&ep.path().join("type")).unwrap_or_default();
            let interval = read_trim(&ep.path().join("bInterval"))
                .and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok());
            if fallback.1.is_empty() {
                fallback = (interval, ty.clone());
            }
            if ty == "Interrupt" || ty == "Isochronous" {
                return (interval, ty);
            }
        }
    }
    fallback
}

/// "100mA" -> 100; anything unparseable -> 0.
fn parse_power_ma(s: &str) -> u32 {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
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
    // Root hubs (vid 1d6b) carry the bus's PCI address + port count; they are not devices.
    let mut hub_info: BTreeMap<u32, (String, String, u32)> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let entries: Vec<_> = entries.flatten().collect();
    for entry in &entries {
        let path = entry.path();
        let Some(busnum) = read_trim(&path.join("busnum")).and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Some(vid) = read_trim(&path.join("idVendor")).and_then(|s| parse_hex_u16(&s)) else {
            continue;
        };
        let is_root_hub = vid == 0x1D6B
            && entry.file_name().to_string_lossy().starts_with("usb");
        if is_root_hub {
            let canon = fs::canonicalize(&path).ok();
            let pci = canon.as_ref().map(|p| pci_from_canonical(p)).unwrap_or_default();
            let parent_pci = canon.as_ref().map(|p| pci_parent_from_canonical(p)).unwrap_or_default();
            let ports = read_trim(&path.join("maxchild")).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            hub_info.insert(busnum, (pci, parent_pci, ports));
            continue;
        }
        let pid = read_trim(&path.join("idProduct")).and_then(|s| parse_hex_u16(&s)).unwrap_or(0);
        let name = read_trim(&path.join("product")).unwrap_or_else(|| "USB device".to_string());
        let class = read_trim(&path.join("bDeviceClass"))
            .and_then(|s| u8::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0);
        let speed = read_trim(&path.join("speed")).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let port_label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (b_interval, endpoint_type) = read_endpoint(&path);
        by_bus.entry(busnum).or_default().push(UsbDeviceInfo {
            port_label,
            name: name.clone(),
            vid,
            pid,
            speed_mbps: speed,
            device_class: class,
            is_mouse_like: is_mouse_like(&name, class),
            is_high_bandwidth: is_high_bandwidth(&name, class),
            usb_version: read_trim(&path.join("version")).unwrap_or_default(),
            max_power_ma: read_trim(&path.join("bMaxPower")).map(|s| parse_power_ma(&s)).unwrap_or(0),
            b_interval,
            endpoint_type,
        });
    }
    for bus in hub_info.keys() {
        by_bus.entry(*bus).or_default();
    }
    by_bus
        .into_iter()
        .map(|(bus, devices)| {
            let contention = devices.iter().any(|d| d.is_mouse_like)
                && devices.iter().any(|d| d.is_high_bandwidth);
            let (pci_address, parent_pci, root_port_count) = hub_info.get(&bus).cloned().unwrap_or_default();
            let is_cpu_direct = classify_cpu_direct(&pci_address, &parent_pci);
            UsbController {
                name: format!("USB Host Controller {bus}"),
                bus,
                devices,
                contention,
                pci_address,
                is_cpu_direct,
                root_port_count,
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
        device(&root, "usb1", (1, "1d6b", "0002", "xHCI Host Controller", "0x09", "480"));
        device(&root, "3-1", (3, "3434", "d030", "Keychron Link", "0x03", "480"));
        let controllers = scan_from(&root);
        assert_eq!(controllers.len(), 3, "root hub skipped as device; its empty bus still listed: {controllers:?}");
        assert!(controllers.iter().find(|c| c.bus == 1).expect("bus1").devices.is_empty());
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

    #[test]
    fn pci_and_cpu_name_parsing() {
        assert_eq!(pci_from_canonical(Path::new("/sys/devices/pci0000:00/0000:00:14.0/usb3")), "0000:00:14.0");
        assert_eq!(pci_from_canonical(Path::new("/sys/devices/pci0000:00/0000:00:0d.0/usb1")), "0000:00:0d.0");
        assert_eq!(pci_from_canonical(Path::new("/tmp/fixtures/usb3")), "");
        assert_eq!(parse_power_ma("100mA"), 100);
        assert_eq!(parse_power_ma(""), 0);
        assert_eq!(parse_cpu_name("model name\t: Intel(R) Core(TM) Ultra 9 285H\n"), "Intel(R) Core(TM) Ultra 9 285H");
        assert_eq!(parse_cpu_name("nothing here\n"), "CPU");
    }

    #[test]
    fn classify_cpu_direct_intel_and_amd() {
        // Intel: CPU-attached xHCI is device 0d.x; PCH xHCI is 14.0 (chipset) even on the host bridge.
        assert!(classify_cpu_direct("0000:00:0d.0", "0000:00:00.0"));
        assert!(classify_cpu_direct("0000:00:0d.0", ""));
        assert!(!classify_cpu_direct("0000:00:14.0", "0000:00:00.0"));
        assert!(!classify_cpu_direct("0000:00:14.0", ""));
        // AMD: CPU-integrated xHCI hangs directly off the host bridge (root complex).
        assert!(classify_cpu_direct("0000:0c:00.3", "0000:00:00.0"));
        assert!(classify_cpu_direct("0000:00:08.3", "0000:00:00.0"));
        // AMD Promontory/FCH: behind a chipset bridge, never CPU-direct.
        assert!(!classify_cpu_direct("0000:03:00.3", "0000:00:03.1"));
        assert!(!classify_cpu_direct("0000:04:00.0", "0000:00:03.1"));
        assert!(!classify_cpu_direct("", ""));
        // Parent extraction from a canonical sysfs path.
        assert_eq!(
            pci_parent_from_canonical(Path::new("/sys/devices/pci0000:00/0000:00:03.1/0000:03:00.3/usb3")),
            "0000:00:03.1"
        );
        assert_eq!(pci_parent_from_canonical(Path::new("/sys/devices/pci0000:00/0000:00:14.0/usb3")), "");
    }

    #[cfg(unix)]
    #[test]
    fn usb_scan_reads_hub_pci_and_ports_via_symlink() {
        let root = fixture("hubpci");
        // Real root-hub dir under a PCI-looking parent, symlinked into the scan root.
        let pci_dir = root.join("pci0000:00/0000:00:0d.0/usb1");
        fs::create_dir_all(&pci_dir).expect("mkdir pci");
        fs::write(pci_dir.join("busnum"), "1").expect("busnum");
        fs::write(pci_dir.join("idVendor"), "1d6b").expect("vid");
        fs::write(pci_dir.join("maxchild"), "2").expect("maxchild");
        std::os::unix::fs::symlink(&pci_dir, root.join("usb1")).expect("symlink hub");
        device(&root, "1-1", (1, "046d", "c547", "USB Receiver", "0x03", "12"));
        // endpoint + power files for the device
        let ep = root.join("1-1/1-1:1.0/ep_81");
        fs::create_dir_all(&ep).expect("mkdir ep");
        fs::write(ep.join("type"), "Interrupt").expect("ep type");
        fs::write(ep.join("bInterval"), "01").expect("ep interval");
        fs::write(root.join("1-1/bMaxPower"), "98mA").expect("power");
        fs::write(root.join("1-1/version"), "2.00").expect("version");
        let controllers = scan_from(&root);
        let c1 = controllers.iter().find(|c| c.bus == 1).expect("bus1");
        assert_eq!(c1.pci_address, "0000:00:0d.0", "{c1:?}");
        assert!(c1.is_cpu_direct, "{c1:?}");
        assert_eq!(c1.root_port_count, 2);
        let d = &c1.devices[0];
        assert_eq!(d.max_power_ma, 98);
        assert_eq!(d.usb_version, "2.00");
        assert_eq!(d.b_interval, Some(1));
        assert_eq!(d.endpoint_type, "Interrupt");
    }
}
