//! `cargo run --example usb_topology` — scans the machine's USB host
//! controllers, hubs, ports, and PCIe parent bridges, and prints a logical
//! CPU vs. Chipset routing map with mouse placement grading, recommended open
//! ports, and per-device USB endpoint/power stats.
//!
//! Flags:
//!   --all-ports   Include empty USB ports in the tree output
//!   --pcie        Show the full PCIe bridge ancestor chain for each controller
//!   --json        Dump the raw JSON topology + advice instead of the text tree

use std::collections::HashMap;
use openmouse_gpui::hid::HidService;
use openmouse_gpui::usb_topology::{
    self, HostController, RoutingSource, SupportedDeviceMap, UsbHub, UsbSpeed,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let show_all_ports = args.iter().any(|a| a == "--all-ports");
    let show_pcie = args.iter().any(|a| a == "--pcie");
    let as_json = args.iter().any(|a| a == "--json");

    // Grab OpenMouse's supported device list so we can badge supported mice/dongles.
    let mut supported: SupportedDeviceMap = HashMap::new();
    let service = HidService::start();
    if let Ok(Ok(candidates)) = futures::executor::block_on(service.list_candidates()) {
        for c in candidates {
            let brand = c
                .brands
                .into_iter()
                .next()
                .unwrap_or_else(|| "OpenMouse".to_string());
            supported.insert((c.info.vendor_id, c.info.product_id), brand);
        }
    }

    let started = std::time::Instant::now();
    let topo = usb_topology::scan(&supported);
    let advice = usb_topology::analyze(&topo);
    let elapsed = started.elapsed();

    if as_json {
        let payload = serde_json::json!({
            "topology": topo,
            "advice": advice,
        });
        println!("{}", serde_json::to_string_pretty(&payload).unwrap());
        return;
    }

    println!("============================================================");
    println!("  OpenMouse USB Logical Routing Map ({:?})", elapsed);
    if let Some(cpu) = &topo.cpu_name {
        println!("  CPU: {cpu}");
    }
    println!("  Controllers found: {}", topo.controllers.len());
    println!("============================================================");

    // 1. Mouse Placement & Grading
    println!("\n=== MOUSE PLACEMENT & HEALTH ===");
    if advice.mice.is_empty() {
        println!("  (no mice detected)");
    } else {
        for m in &advice.mice {
            let speed = m.speed.map(UsbSpeed::short_label).unwrap_or("Unknown");
            let poll = match (m.polling_rate_hz, m.polling_interval_us) {
                (Some(hz), Some(us)) => format!("{hz} Hz ({us} us)"),
                _ => "n/a".to_string(),
            };
            let power = m
                .max_power_ma
                .map(|ma| format!("{ma} mA"))
                .unwrap_or_else(|| "n/a".to_string());
            let brand_tag = m
                .openmouse_brand
                .as_deref()
                .map(|b| format!(" | OpenMouse: {b}"))
                .unwrap_or_default();

            println!(
                "\n  [{}] {} ({:04X}:{:04X}{brand_tag})",
                m.grade.label().to_uppercase(),
                m.device_name,
                m.vendor_id,
                m.product_id
            );
            println!(
                "    Location : {} -> {} ({})",
                m.routing.label(),
                m.port_path,
                m.controller_name
            );
            println!("    Link     : {speed} | Max Endpoint Poll: {poll} | Power: {power}");
            for issue in &m.issues {
                println!("    ! {issue}");
            }
            println!("    -> Advice: {}", m.recommendation);
        }
    }

    // 2. Best Open Ports
    println!("\n=== RECOMMENDED OPEN PORTS FOR MICE ===");
    if advice.recommended_ports.is_empty() {
        println!("  (no open user-connectable root ports detected)");
    } else {
        for (idx, p) in advice.recommended_ports.iter().take(6).enumerate() {
            println!(
                "  #{}: [{}] {} on {} (score {})",
                idx + 1,
                p.routing.label(),
                p.label,
                p.controller_name,
                p.score
            );
            println!("      {}", p.reasons.join(" | "));
        }
    }

    if !advice.general_tips.is_empty() {
        println!("\n=== SYSTEM TIPS ===");
        for tip in &advice.general_tips {
            println!("  * {tip}");
        }
    }

    // 3. Full Logical Routing Tree
    let groups: &[(&str, &[RoutingSource])] = &[
        ("CPU DIRECT", &[RoutingSource::Cpu, RoutingSource::DiscreteOnCpu]),
        ("CHIPSET (PCH)", &[RoutingSource::Chipset, RoutingSource::DiscreteOnChipset]),
        ("SOC / OTHER", &[RoutingSource::SoC, RoutingSource::Unknown]),
    ];

    for (heading, sources) in groups {
        let matching: Vec<&HostController> = topo
            .controllers
            .iter()
            .filter(|c| sources.contains(&c.routing))
            .collect();
        if matching.is_empty() {
            continue;
        }
        println!(
            "\n--- {heading} ({} controller{}) ---",
            matching.len(),
            if matching.len() == 1 { "" } else { "s" }
        );
        for ctrl in matching {
            print_controller(ctrl, show_all_ports, show_pcie);
        }
    }
}

fn print_controller(ctrl: &HostController, show_all_ports: bool, show_pcie: bool) {
    let vid_did = match (ctrl.vendor_id, ctrl.device_id) {
        (Some(v), Some(d)) => format!("{v:04X}:{d:04X}"),
        _ => "????:????".to_string(),
    };
    let bdf = match (ctrl.pci_bus, ctrl.pci_device, ctrl.pci_function) {
        (Some(b), Some(d), Some(f)) => format!("{b:02X}:{d:02X}.{f}"),
        _ => ctrl.pci_location.clone().unwrap_or_else(|| "PCI ?".to_string()),
    };

    println!("\n[{}] {} ({vid_did} @ {bdf})", ctrl.routing.label(), ctrl.name);
    println!("  Routing : {}", ctrl.routing_reason);
    println!(
        "  Stats   : Load={} | {} devices | {} physical ports ({} open user ports) | {} mA total power",
        ctrl.stats.load_level.label(),
        ctrl.stats.connected_device_count,
        ctrl.stats.physical_port_count,
        ctrl.stats.open_user_ports,
        ctrl.stats.total_power_ma,
    );
    if !ctrl.stats.isochronous_devices.is_empty() {
        println!(
            "  Isoch   : {} (reserves audio/video bandwidth)",
            ctrl.stats.isochronous_devices.join(", ")
        );
    }
    if !ctrl.stats.high_polling_devices.is_empty() {
        println!("  HighHz  : {}", ctrl.stats.high_polling_devices.join(", "));
    }

    if show_pcie {
        if ctrl.pcie_ancestors.is_empty() {
            println!("  PCIe    : Root Complex -> (direct)");
        } else {
            let path: Vec<String> = ctrl
                .pcie_ancestors
                .iter()
                .map(|n| {
                    let id = match (n.vendor_id, n.device_id) {
                        (Some(v), Some(d)) => format!("{v:04X}:{d:04X}"),
                        _ => n.instance_id.clone(),
                    };
                    format!("{} [{id}]", n.name)
                })
                .collect();
            println!("  PCIe    : Root Complex -> {}", path.join(" -> "));
        }
    }

    match &ctrl.root_hub {
        Some(hub) => {
            print_hub_ports(hub, "    ", show_all_ports);
        }
        None => println!("  Root Hub: (unavailable)"),
    }
}

fn print_hub_ports(hub: &UsbHub, indent: &str, show_all_ports: bool) {
    for port in &hub.ports {
        if !port.is_connected {
            if show_all_ports {
                let mut meta = Vec::new();
                if port.user_connectable == Some(false) {
                    meta.push("internal".to_string());
                } else if port.user_connectable == Some(true) {
                    meta.push("external/open".to_string());
                }
                if let Some(c) = port.companion_port {
                    meta.push(format!("companion Port {c}"));
                }
                if port.supported_usb3 == Some(true) {
                    meta.push("USB 3.x".to_string());
                }
                let meta_str = if meta.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", meta.join(", "))
                };
                println!("{indent}Port {:>2}: (empty){meta_str}", port.port_number);
            }
            continue;
        }
        let Some(dev) = &port.device else { continue };
        let speed = port.speed.map(UsbSpeed::short_label).unwrap_or("?");

        let mut stats = Vec::new();
        stats.push(speed.to_string());
        if let Some(hz) = dev.polling_rate_hz {
            stats.push(format!("{hz} Hz"));
        }
        if let Some(ma) = dev.max_power_ma {
            stats.push(format!("{ma} mA"));
        }
        if dev.has_isochronous {
            stats.push("ISOCH".to_string());
        }
        if port.user_connectable == Some(false) {
            stats.push("internal".to_string());
        }

        let mut badges = Vec::new();
        if dev.is_openmouse_supported {
            if let Some(brand) = &dev.openmouse_brand {
                badges.push(format!("OPENMOUSE:{brand}"));
            } else {
                badges.push("OPENMOUSE".to_string());
            }
        }
        if dev.is_primary_mouse {
            badges.push("MOUSE".to_string());
        } else if dev.is_keyboard {
            badges.push("KEYBOARD".to_string());
        }
        if dev.is_hub {
            badges.push("HUB".to_string());
        }
        let badge_str = if badges.is_empty() {
            String::new()
        } else {
            format!(" <{}>", badges.join(", "))
        };
        println!(
            "{indent}Port {:>2}: {} ({:04X}:{:04X}) [{}]{badge_str}",
            port.port_number,
            dev.name,
            dev.vendor_id,
            dev.product_id,
            stats.join(" | ")
        );
        if let Some(sub_hub) = &dev.hub {
            let sub_indent = format!("{indent}  ");
            print_hub_ports(sub_hub, &sub_indent, show_all_ports);
        }
    }
}
