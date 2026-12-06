//! USB Routing data model: controller grouping, port enumeration, status pills,
//! pulse math, and clipboard report builders (pure helpers, unit-tested below).
//! The page itself lives in `usb_routing.rs`; this file stays under the 400-line guardrail.

use crate::state::AppState;
use crate::view::device_list_key;
use openmouse_platform::usb_topology::{UsbController, UsbDeviceInfo};
use rune::Color;
use rune_kit::Kit;

/// One xHCI host controller function (PCI address), grouping its USB2/USB3 buses.
#[derive(Clone)]
pub struct CtrlGroup {
    pub key: String,
    pub label: String,
    pub pci: String,
    pub cpu_direct: bool,
    pub buses: Vec<UsbController>,
}

impl CtrlGroup {
    pub fn active_count(&self) -> usize {
        self.buses.iter().map(|b| b.devices.len()).sum()
    }
    /// Physical root ports: companion USB2/USB3 buses share port numbers, so the
    /// count is the max across buses (and connected root ports), never the sum.
    pub fn port_count(&self) -> u32 {
        self.buses
            .iter()
            .map(|b| {
                b.root_port_count.max(
                    b.devices.iter().filter_map(|d| root_port_no(&d.port_label)).max().unwrap_or(0),
                )
            })
            .max()
            .unwrap_or(0)
    }
    pub fn power_ma(&self) -> u32 {
        self.buses.iter().flat_map(|b| b.devices.iter()).map(|d| d.max_power_ma).sum()
    }
    pub fn max_speed(&self) -> u32 {
        self.buses.iter().flat_map(|b| b.devices.iter()).map(|d| d.speed_mbps).max().unwrap_or(0)
    }
    pub fn contention(&self) -> bool {
        self.buses.iter().any(|b| b.contention)
    }
    pub fn has_nested_hub(&self) -> bool {
        self.buses.iter().flat_map(|b| b.devices.iter()).any(|d| d.port_label.contains('.'))
    }
}

/// Group buses by PCI address (unknown PCI stays per-bus). CPU-direct groups first.
pub fn group_controllers(controllers: &[UsbController]) -> Vec<CtrlGroup> {
    let mut groups: Vec<CtrlGroup> = Vec::new();
    for c in controllers {
        let key = if c.pci_address.is_empty() {
            format!("bus{}", c.bus)
        } else {
            device_list_key(&c.pci_address)
        };
        if let Some(g) = groups.iter_mut().find(|g| g.key == key) {
            g.buses.push(c.clone());
        } else {
            groups.push(CtrlGroup {
                key,
                label: if c.is_cpu_direct { "CPU Direct".into() } else { "Chipset (PCIe xHCI)".into() },
                pci: c.pci_address.clone(),
                cpu_direct: c.is_cpu_direct,
                buses: vec![c.clone()],
            });
        }
    }
    groups.sort_by(|a, b| {
        b.cpu_direct.cmp(&a.cpu_direct)
            .then(a.pci.cmp(&b.pci))
            .then(a.buses.first().map(|x| x.bus).cmp(&b.buses.first().map(|x| x.bus)))
    });
    groups
}

/// Root port number of a sysfs device label ("3-6" -> Some(6)); nested hub devices
/// ("3-6.1") and unparseable labels are not root ports.
pub fn root_port_no(label: &str) -> Option<u32> {
    if label.contains('.') {
        return None;
    }
    label.rsplit('-').next()?.parse().ok()
}

/// One card in the ports column: a connected device or an enumerated empty root port.
pub struct PortCard {
    pub key: String,
    pub title: String,
    pub device: Option<UsbDeviceInfo>,
    pub bus: u32,
    pub port_no: u32,
}

pub fn group_ports(group: &CtrlGroup) -> Vec<PortCard> {
    // Companion USB2/USB3 root hubs of one xHCI function expose the same physical
    // ports under different bus numbers: dedupe by physical port number so a
    // controller never shows two identical `P1 Empty` cards (S-Class Task 2).
    let first_bus = group.buses.first().map(|b| b.bus).unwrap_or(0);
    let mut by_no: std::collections::BTreeMap<u32, Option<UsbDeviceInfo>> = std::collections::BTreeMap::new();
    for ctrl in &group.buses {
        let root_max = ctrl
            .devices
            .iter()
            .filter_map(|d| root_port_no(&d.port_label))
            .max()
            .unwrap_or(0)
            .max(ctrl.root_port_count);
        for n in 1..=root_max {
            let entry = by_no.entry(n).or_insert(None);
            if entry.is_none() {
                *entry = ctrl.devices.iter().find(|d| root_port_no(&d.port_label) == Some(n)).cloned();
            }
        }
    }
    let mut out: Vec<PortCard> = by_no
        .into_iter()
        .map(|(n, device)| PortCard {
            key: format!("{first_bus}-{n}"),
            title: format!("P{n}"),
            device,
            bus: first_bus,
            port_no: n,
        })
        .collect();
    // Nested (hub-attached) devices ride along after the root ports.
    for ctrl in &group.buses {
        for d in ctrl.devices.iter().filter(|d| root_port_no(&d.port_label).is_none()) {
            out.push(PortCard {
                key: d.port_label.clone(),
                title: d.port_label.clone(),
                device: Some(d.clone()),
                bus: ctrl.bus,
                port_no: 0,
            });
        }
    }
    out
}

/// First empty root port on a CPU-direct controller (the "Best Open" recommendation target).
pub fn best_open(groups: &[CtrlGroup]) -> Option<String> {
    for g in groups.iter().filter(|g| g.cpu_direct) {
        for p in group_ports(g) {
            if p.device.is_none() {
                return Some(p.key);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortPill {
    Optimal,
    Suboptimal,
    Audio,
    BestOpen,
    Empty,
    Connected,
}

pub fn port_pill(dev: Option<&UsbDeviceInfo>, cpu_direct: bool, is_best: bool) -> (String, PortPill) {
    if is_best {
        return ("Best Open".into(), PortPill::BestOpen);
    }
    match dev {
        None => ("Empty".into(), PortPill::Empty),
        Some(d) if d.is_mouse_like && cpu_direct => ("Mouse \u{00B7} Optimal".into(), PortPill::Optimal),
        Some(d) if d.is_mouse_like => ("Mouse \u{00B7} Suboptimal".into(), PortPill::Suboptimal),
        Some(d) if d.is_high_bandwidth => ("Audio / Stream".into(), PortPill::Audio),
        Some(_) => ("Connected".into(), PortPill::Connected),
    }
}

pub fn pill_color(kit: &Kit, pill: PortPill) -> Color {
    match pill {
        PortPill::Optimal | PortPill::BestOpen => kit.c.success.fg,
        PortPill::Suboptimal | PortPill::Audio => kit.c.warning.fg,
        PortPill::Empty => kit.c.text_faint,
        PortPill::Connected => kit.c.text_muted,
    }
}

/// Cubic Bézier point at t (p0, c1, c2, p3).
pub fn cubic_bezier(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    [
        u * u * u * p0[0] + 3.0 * u * u * t * c1[0] + 3.0 * u * t * t * c2[0] + t * t * t * p3[0],
        u * u * u * p0[1] + 3.0 * u * u * t * c1[1] + 3.0 * u * t * t * c2[1] + t * t * t * p3[1],
    ]
}

/// Pulse cycles/second for a polling rate (log-ish clamp so 8K does not strobe).
pub fn pulse_speed(hz: f64) -> f32 {
    (hz / 1000.0).clamp(0.25, 2.0) as f32
}

pub fn polling_for(s: &AppState, dev: &UsbDeviceInfo) -> Option<f64> {
    for (_, tile) in &s.tiles {
        let Some(ro) = tile.readout() else { continue };
        if let Some((vid, pid)) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()) {
            if vid == dev.vid && pid == dev.pid {
                return ro.value("polling_rate").and_then(|v| v.as_f64());
            }
        }
    }
    None
}

/// Structured Markdown diagnostics for the clipboard (Copy report).
pub fn build_report(s: &AppState) -> String {
    let groups = group_controllers(&s.usb_controllers);
    let best = best_open(&groups);
    let mut out = format!("# USB Routing Report\nCPU: {}\n", s.usb_cpu_name);
    for g in &groups {
        out.push_str(&format!("\n## {} ({})", g.label, if g.pci.is_empty() { "PCI unknown".to_string() } else { g.pci.clone() }));
        for p in group_ports(g) {
            let (label, _) = port_pill(p.device.as_ref(), g.cpu_direct, best.as_deref() == Some(p.key.as_str()));
            match &p.device {
                Some(d) => {
                    let poll = polling_for(s, d).map(|hz| format!(" · {hz:.0} Hz")).unwrap_or_default();
                    out.push_str(&format!(
                        "\n- {}: {} ({:04x}:{:04x}) · {} Mb/s · {} mA{} · {}",
                        p.title, d.name, d.vid, d.pid, d.speed_mbps, d.max_power_ma, poll, label
                    ));
                }
                None => out.push_str(&format!("\n- {}: Empty · {}", p.title, label)),
            }
        }
    }
    out
}

/// Per-port diagnostics text (right-click copy).
pub fn port_diagnostics(dev: &UsbDeviceInfo, ctrl_label: &str) -> String {
    format!(
        "Port {} on {}\n{} ({:04x}:{:04x})\nsysfs: {}\nUSB version: {}\nSpeed: {} Mb/s\nbInterval: {}\nEndpoint: {}\nPower draw: {} mA",
        dev.port_label,
        ctrl_label,
        dev.name,
        dev.vid,
        dev.pid,
        dev.port_label,
        if dev.usb_version.is_empty() { "-" } else { &dev.usb_version },
        dev.speed_mbps,
        dev.b_interval.map(|b| b.to_string()).unwrap_or_else(|| "-".into()),
        if dev.endpoint_type.is_empty() { "-" } else { &dev.endpoint_type },
        dev.max_power_ma
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmouse_platform::usb_topology::{UsbController, UsbDeviceInfo};

    fn dev(label: &str, mouse: bool) -> UsbDeviceInfo {
        UsbDeviceInfo {
            port_label: label.into(),
            name: if mouse { "2.4G Wireless Device".into() } else { "Hub".into() },
            vid: 0x1d57, pid: 0xfa60, speed_mbps: 12, device_class: 0,
            is_mouse_like: mouse, is_high_bandwidth: false,
            usb_version: "2.00".into(), max_power_ma: 100, b_interval: Some(1),
            endpoint_type: "Interrupt".into(),
        }
    }

    fn ctrl(bus: u32, pci: &str, cpu: bool, ports: u32, devs: Vec<UsbDeviceInfo>) -> UsbController {
        UsbController {
            name: format!("USB Host Controller {bus}"), bus, devices: devs, contention: false,
            pci_address: pci.into(), is_cpu_direct: cpu, root_port_count: ports,
        }
    }

    #[test]
    fn grouping_best_open_and_pills() {
        let groups = group_controllers(&[
            ctrl(3, "0000:00:14.0", false, 4, vec![dev("3-1", true)]),
            ctrl(1, "0000:00:0d.0", true, 2, vec![]),
            ctrl(2, "0000:00:0d.0", true, 2, vec![dev("2-1", false)]),
        ]);
        assert_eq!(groups.len(), 2, "usb1+usb2 merge into one CPU-direct group");
        assert!(groups[0].cpu_direct, "CPU-direct sorts first");
        // Companion USB2/USB3 buses dedupe by physical port: P1 is the bus-2 device, P2 is Best Open.
        assert_eq!(best_open(&groups).as_deref(), Some("1-2"));
        let ports = group_ports(&groups[0]);
        assert_eq!(ports.len(), 2, "deduped physical ports 1-1,1-2: {:?}", ports.iter().map(|p| p.key.clone()).collect::<Vec<_>>());
        assert!(ports[0].device.is_some(), "P1 carries the bus-2 device");
        assert_eq!(groups[0].port_count(), 2);
        assert_eq!(root_port_no("3-6"), Some(6));
        assert_eq!(root_port_no("3-6.1"), None);
        let (label, pill) = port_pill(Some(&dev("3-1", true)), false, false);
        assert_eq!((label.as_str(), pill), ("Mouse \u{00B7} Suboptimal", PortPill::Suboptimal));
        let (_, pill) = port_pill(Some(&dev("1-1", true)), true, false);
        assert_eq!(pill, PortPill::Optimal);
    }

    #[test]
    fn bezier_endpoints_and_report_units() {
        let p = cubic_bezier([0.0, 0.0], [50.0, 0.0], [50.0, 100.0], [100.0, 100.0], 0.0);
        assert_eq!(p, [0.0, 0.0]);
        let p = cubic_bezier([0.0, 0.0], [50.0, 0.0], [50.0, 100.0], [100.0, 100.0], 1.0);
        assert_eq!(p, [100.0, 100.0]);
        let p = cubic_bezier([0.0, 0.0], [50.0, 0.0], [50.0, 100.0], [100.0, 100.0], 0.5);
        assert!((p[0] - 50.0).abs() < 0.01 && (p[1] - 50.0).abs() < 0.01, "{p:?}");
        assert_eq!(pulse_speed(8000.0), 2.0);
        assert_eq!(pulse_speed(125.0), 0.25);
    }
}
