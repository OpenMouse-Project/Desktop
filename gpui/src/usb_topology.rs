//! USB & PCIe topology scanner - builds a logical routing map of USB host
//! controllers, hubs, ports, and connected devices, and classifies each host
//! controller's routing (CPU-direct vs. Chipset vs. discrete add-in).

use std::collections::HashMap;
use serde::Serialize;

/// Complete USB/PCIe topology snapshot of the machine.
#[derive(Debug, Clone, Serialize)]
pub struct UsbTopology {
    pub platform: String,
    pub cpu_name: Option<String>,
    /// On Windows, whether the active AC power plan has USB Selective Suspend enabled.
    pub usb_selective_suspend: Option<bool>,
    pub controllers: Vec<HostController>,
}

/// A USB host controller (typically xHCI) and its PCIe ancestor chain.
#[derive(Debug, Clone, Serialize)]
pub struct HostController {
    pub id: String,
    pub name: String,
    pub vendor_id: Option<u16>,
    pub device_id: Option<u16>,
    pub pci_bus: Option<u32>,
    pub pci_device: Option<u32>,
    pub pci_function: Option<u32>,
    pub pci_location: Option<String>,
    /// Ancestor PCIe nodes from root complex down to this controller (excluding self).
    pub pcie_ancestors: Vec<PcieNode>,
    pub routing: RoutingSource,
    /// Human-readable explanation of why this routing classification was chosen.
    pub routing_reason: String,
    pub root_hub: Option<UsbHub>,
    /// Aggregated bandwidth/load/port stats for this controller.
    pub stats: ControllerStats,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ControllerStats {
    /// Logical root-hub port count (USB 2.0 + USB 3.x logical ports combined).
    pub logical_port_count: u32,
    /// Deduplicated physical port count (USB 2.0 + USB 3.x companion pairs counted once).
    pub physical_port_count: u32,
    /// Number of connected devices directly or indirectly under this controller (excluding hubs).
    pub connected_device_count: u32,
    /// Open user-connectable physical ports available on the root hub.
    pub open_user_ports: u32,
    /// Total bus power requested by devices on this controller (mA).
    pub total_power_ma: u32,
    /// Devices with active isochronous endpoints (audio/webcam/capture cards).
    pub isochronous_devices: Vec<String>,
    /// Devices polling at >= 2000 Hz.
    pub high_polling_devices: Vec<String>,
    pub load_level: ControllerLoad,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum ControllerLoad {
    #[default]
    Idle,
    Low,
    Moderate,
    Heavy,
}

impl ControllerLoad {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Low => "Low",
            Self::Moderate => "Moderate",
            Self::Heavy => "Heavy",
        }
    }
}

/// One PCIe device/bridge along the path from the root complex to a USB controller.
#[derive(Debug, Clone, Serialize)]
pub struct PcieNode {
    pub name: String,
    pub instance_id: String,
    pub vendor_id: Option<u16>,
    pub device_id: Option<u16>,
    pub bus: Option<u32>,
    pub device: Option<u32>,
    pub function: Option<u32>,
    pub location: Option<String>,
}

/// Where a USB host controller is routed in the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum RoutingSource {
    /// Integrated directly in the CPU (e.g. AMD Ryzen CPU xHCI, Intel CPU TB/USB4).
    Cpu,
    /// Integrated in the motherboard chipset / PCH (e.g. AMD Promontory, Intel PCH).
    Chipset,
    /// Third-party controller (e.g. ASMedia/Renesas/Intel TB) attached to CPU PCIe lanes.
    DiscreteOnCpu,
    /// Third-party controller attached behind the chipset PCIe switch.
    DiscreteOnChipset,
    /// Unified SoC (e.g. Apple Silicon) with no discrete CPU/chipset split.
    SoC,
    /// Could not be confidently classified.
    Unknown,
}

impl RoutingSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU Direct",
            Self::Chipset => "Chipset (PCH)",
            Self::DiscreteOnCpu => "Discrete Controller (CPU Lanes)",
            Self::DiscreteOnChipset => "Discrete Controller (Chipset Lanes)",
            Self::SoC => "SoC Integrated",
            Self::Unknown => "Unknown Routing",
        }
    }

    pub fn is_cpu_side(self) -> bool {
        matches!(self, Self::Cpu | Self::DiscreteOnCpu)
    }
}

/// A USB root hub or external/internal hub.
#[derive(Debug, Clone, Serialize)]
pub struct UsbHub {
    pub name: String,
    pub is_root: bool,
    pub port_count: u32,
    pub ports: Vec<UsbPort>,
}

/// Physical location of a USB port from ACPI `_PLD` (when reported by the motherboard).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PhysicalLocation {
    BackPanel,
    FrontPanel,
    TopPanel,
    BottomPanel,
    SidePanel,
    Internal,
}

impl PhysicalLocation {
    pub fn label(self) -> &'static str {
        match self {
            Self::BackPanel => "Rear I/O",
            Self::FrontPanel => "Front Panel",
            Self::TopPanel => "Top Panel",
            Self::BottomPanel => "Bottom Panel",
            Self::SidePanel => "Side Panel",
            Self::Internal => "Internal",
        }
    }
}

/// Parses an ACPI `_PLD` (Physical Location of Device, ACPI spec 6.1.8) buffer.
pub(crate) fn parse_acpi_pld(bytes: &[u8]) -> Option<PhysicalLocation> {
    if bytes.len() < 16 {
        return None;
    }
    let word1 = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let user_visible = (word1 & 0x01) != 0;
    if !user_visible {
        return Some(PhysicalLocation::Internal);
    }
    let panel = (word1 >> 3) & 0x07;
    match panel {
        0 => Some(PhysicalLocation::TopPanel),
        1 => Some(PhysicalLocation::BottomPanel),
        2 | 3 => Some(PhysicalLocation::SidePanel),
        4 => Some(PhysicalLocation::FrontPanel),
        5 => Some(PhysicalLocation::BackPanel),
        _ => None,
    }
}

/// One logical port on a USB hub.
#[derive(Debug, Clone, Serialize)]
pub struct UsbPort {
    pub port_number: u32,
    pub is_connected: bool,
    pub speed: Option<UsbSpeed>,
    /// Whether the port is externally/user accessible (false for internal headers like BT/RGB).
    pub user_connectable: Option<bool>,
    /// Physical panel location from ACPI `_PLD` (e.g. Rear I/O, Front Panel, Internal).
    pub physical_location: Option<PhysicalLocation>,
    /// On xHCI root hubs, the companion logical port number (pairs USB 2.0 & USB 3.x halves of one physical slot).
    pub companion_port: Option<u32>,
    /// Whether this logical port supports USB 3.x SuperSpeed.
    pub supported_usb3: Option<bool>,
    pub device: Option<UsbDevice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum UsbSpeed {
    Low,
    Full,
    High,
    Super,
    SuperPlus,
    Unknown,
}

impl UsbSpeed {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Low => "USB 1.0 (1.5 Mbps)",
            Self::Full => "USB 1.1 Full-Speed (12 Mbps)",
            Self::High => "USB 2.0 High-Speed (480 Mbps)",
            Self::Super => "USB 3.0 SuperSpeed (5 Gbps)",
            Self::SuperPlus => "USB 3.1+ SuperSpeed+ (10+ Gbps)",
            Self::Unknown => "Unknown Speed",
        }
    }
}

/// A USB device plugged into a port.
#[derive(Debug, Clone, Serialize)]
pub struct UsbDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: String,
    pub manufacturer: Option<String>,
    pub instance_id: Option<String>,
    pub is_hub: bool,
    pub is_mouse: bool,
    /// True when this device is primarily a mouse/mouse receiver (not a keyboard with mouse-key emulation).
    pub is_primary_mouse: bool,
    pub is_keyboard: bool,
    pub is_openmouse_supported: bool,
    pub openmouse_brand: Option<String>,
    /// USB specification version from device descriptor (e.g. "2.00", "1.10", "3.20").
    pub usb_version: Option<String>,
    /// Max bus power requested in the active configuration descriptor (mA).
    pub max_power_ma: Option<u32>,
    /// Highest negotiated interrupt IN endpoint polling rate (Hz), e.g. 8000, 4000, 1000.
    pub polling_rate_hz: Option<u32>,
    /// Shortest interrupt IN polling interval in microseconds (e.g. 125 for 8KHz, 1000 for 1KHz).
    pub polling_interval_us: Option<u32>,
    /// True if any open pipe uses Isochronous transfers (audio interfaces, webcams, capture cards).
    pub has_isochronous: bool,
    pub open_pipes: u32,
    pub hub: Option<Box<UsbHub>>,
}

// ---------------------------------------------------------------------------
// Placement analysis & port recommendations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum PlacementGrade {
    Optimal,
    Good,
    Suboptimal,
    Warning,
}

impl PlacementGrade {
    pub fn label(self) -> &'static str {
        match self {
            Self::Optimal => "Optimal",
            Self::Good => "Good",
            Self::Suboptimal => "Suboptimal",
            Self::Warning => "Warning",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MousePlacementAdvice {
    pub device_name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub openmouse_brand: Option<String>,
    pub controller_name: String,
    pub routing: RoutingSource,
    pub port_path: String,
    pub hub_depth: u32,
    pub speed: Option<UsbSpeed>,
    pub polling_rate_hz: Option<u32>,
    pub polling_interval_us: Option<u32>,
    pub max_power_ma: Option<u32>,
    pub grade: PlacementGrade,
    pub issues: Vec<String>,
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecommendedPort {
    pub controller_id: String,
    pub controller_name: String,
    pub routing: RoutingSource,
    pub port_number: u32,
    pub companion_port: Option<u32>,
    pub label: String,
    pub score: i32,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwapPlan {
    pub title: String,
    pub steps: Vec<String>,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutingGuideItem {
    pub heading: String,
    pub badge: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologyAdvice {
    pub mice: Vec<MousePlacementAdvice>,
    pub recommended_ports: Vec<RecommendedPort>,
    pub swap_plans: Vec<SwapPlan>,
    pub reasoning: Vec<RoutingGuideItem>,
    pub general_tips: Vec<String>,
}

/// Optional map of `(vendor_id, product_id) -> brand` from OpenMouse's HID
/// candidate list, so detected mice/dongles can be tagged as supported.
pub type SupportedDeviceMap = HashMap<(u16, u16), String>;

/// Scans the machine's USB and PCIe topology.
///
/// Pass `supported` to annotate devices that OpenMouse natively supports.
pub fn scan(supported: &SupportedDeviceMap) -> UsbTopology {
    let cpu_name = detect_cpu_name();

    #[cfg(windows)]
    let mut controllers = win::scan_controllers(supported);

    #[cfg(target_os = "linux")]
    let mut controllers = linux::scan_controllers(supported);

    #[cfg(not(any(windows, target_os = "linux")))]
    let mut controllers = {
        let _ = supported;
        Vec::<HostController>::new()
    };

    for ctrl in &mut controllers {
        ctrl.stats = compute_controller_stats(ctrl);
    }

    #[cfg(windows)]
    let usb_selective_suspend = win::detect_usb_selective_suspend();
    #[cfg(not(windows))]
    let usb_selective_suspend = None;

    UsbTopology {
        platform: std::env::consts::OS.to_string(),
        cpu_name,
        usb_selective_suspend,
        controllers,
    }
}

/// Formats a concise Markdown/Discord-friendly summary of the machine's USB
/// routing, mouse placement grades, and power settings for support sharing.
pub fn format_report(topo: &UsbTopology, advice: &TopologyAdvice) -> String {
    let mut lines = Vec::new();
    lines.push("**OpenMouse USB Routing Report**".to_string());
    if let Some(cpu) = &topo.cpu_name {
        lines.push(format!("- **CPU**: {cpu}"));
    }
    if let Some(suspend) = topo.usb_selective_suspend {
        lines.push(format!(
            "- **USB Selective Suspend (AC)**: {}",
            if suspend { "Enabled (consider disabling for 4K/8KHz mice)" } else { "Disabled" }
        ));
    }
    lines.push(format!("- **Controllers**: {}", topo.controllers.len()));

    if !advice.mice.is_empty() {
        lines.push(String::new());
        lines.push("**Detected Mice / Receivers:**".to_string());
        for m in &advice.mice {
            let speed = m.speed.map(UsbSpeed::short_label).unwrap_or("Unknown");
            let poll = m
                .polling_rate_hz
                .map(|hz| format!("{hz} Hz"))
                .unwrap_or_else(|| "n/a".to_string());
            let power = m
                .max_power_ma
                .map(|ma| format!("{ma} mA"))
                .unwrap_or_else(|| "n/a".to_string());
            lines.push(format!(
                "- `[{}]` **{}** (`{:04X}:{:04X}`) | {} | {} | {} | {} | {}",
                m.grade.label(),
                m.device_name,
                m.vendor_id,
                m.product_id,
                m.routing.label(),
                m.port_path,
                speed,
                poll,
                power
            ));
            for issue in &m.issues {
                lines.push(format!("  - Issue: {issue}"));
            }
        }
    }

    if !advice.swap_plans.is_empty() {
        lines.push(String::new());
        lines.push("**Recommended Swap Plan:**".to_string());
        for plan in &advice.swap_plans {
            lines.push(format!("- {}", plan.title));
            for (i, step) in plan.steps.iter().enumerate() {
                lines.push(format!("  {}. {step}", i + 1));
            }
        }
    }

    lines.push(String::new());
    lines.push("**USB Host Controllers:**".to_string());
    for ctrl in &topo.controllers {
        lines.push(format!(
            "- `[{}]` {} (`{:04X}:{:04X}`) | Load: {} | {} devices | {} open physical ports | {} mA",
            ctrl.routing.label(),
            ctrl.name,
            ctrl.vendor_id.unwrap_or(0),
            ctrl.device_id.unwrap_or(0),
            ctrl.stats.load_level.label(),
            ctrl.stats.connected_device_count,
            ctrl.stats.open_user_ports,
            ctrl.stats.total_power_ma,
        ));
    }

    lines.join("\n")
}

/// Evaluates every detected mouse's current port placement and ranks the best
/// open physical ports on the system for plugging in gaming mice / receivers.
pub fn analyze(topo: &UsbTopology) -> TopologyAdvice {
    let recommended_ports = rank_open_ports(topo);
    let has_open_cpu_port = recommended_ports.iter().any(|p| p.routing.is_cpu_side());
    let best_port = recommended_ports.first();

    let mut mice = Vec::new();
    for ctrl in &topo.controllers {
        if let Some(hub) = &ctrl.root_hub {
            collect_mouse_advice(
                ctrl,
                hub,
                &[],
                false,
                has_open_cpu_port,
                best_port,
                &mut mice,
            );
        }
    }

    let mut general_tips = Vec::new();
    let cpu_open_count = recommended_ports.iter().filter(|p| p.routing.is_cpu_side()).count();
    let chipset_open_count = recommended_ports.iter().filter(|p| !p.routing.is_cpu_side()).count();

    if cpu_open_count > 0 {
        general_tips.push(format!(
            "{cpu_open_count} open CPU-direct physical port{} available. Prefer these for 4K/8KHz mice and wireless receivers.",
            if cpu_open_count == 1 { "" } else { "s" }
        ));
    } else if topo.controllers.iter().any(|c| c.routing.is_cpu_side()) {
        general_tips.push(
            "All CPU-direct physical ports are currently occupied. Consider moving low-priority devices (audio, stream decks, hubs) to Chipset ports to free a direct CPU port for your mouse.".to_string()
        );
    } else if chipset_open_count > 0 {
        general_tips.push(
            "This system routes all standard USB ports through the Chipset (PCH). Plug mice directly into a rear root-hub port and avoid sharing a hub with webcams or audio interfaces.".to_string()
        );
    }

    // Check if any CPU-direct controller is hosting heavy audio/video devices alongside a mouse.
    for ctrl in &topo.controllers {
        if ctrl.routing.is_cpu_side() && !ctrl.stats.isochronous_devices.is_empty() {
            let has_mouse = mice.iter().any(|m| m.controller_name == ctrl.name && m.routing == ctrl.routing);
            if has_mouse {
                general_tips.push(format!(
                    "Your CPU-direct controller also hosts isochronous device(s): {}. Moving those to a Chipset port keeps the CPU controller dedicated to low-latency input.",
                    ctrl.stats.isochronous_devices.join(", ")
                ));
            }
        }
    }

    if topo.usb_selective_suspend == Some(true) {
        general_tips.push(
            "Windows USB Selective Suspend is enabled on your active power plan. Disabling it in Edit Power Plan > Advanced > USB settings can prevent wireless receiver wake-up micro-stutters.".to_string()
        );
    }

    let swap_plans = build_swap_plans(topo, &mice, &recommended_ports);
    let reasoning = build_routing_reasoning(topo, &mice);

    TopologyAdvice {
        mice,
        recommended_ports,
        swap_plans,
        reasoning,
        general_tips,
    }
}

/// Generates concrete 2-step swap plans when a mouse is behind a hub or on the
/// Chipset and CPU-direct ports are currently occupied by non-mouse devices.
fn build_swap_plans(
    topo: &UsbTopology,
    mice: &[MousePlacementAdvice],
    recommended_ports: &[RecommendedPort],
) -> Vec<SwapPlan> {
    let mut plans = Vec::new();
    let has_open_cpu = recommended_ports.iter().any(|p| p.routing.is_cpu_side());
    let open_chipset = recommended_ports.iter().find(|p| !p.routing.is_cpu_side());

    // Find non-mouse devices currently sitting on CPU-direct root ports that
    // could happily live on a Chipset port instead (prefer moving isochronous
    // audio/video devices first, then other non-mouse peripherals).
    let mut movable_on_cpu: Vec<(u8, String, u32, bool)> = Vec::new();
    for ctrl in &topo.controllers {
        if !ctrl.routing.is_cpu_side() {
            continue;
        }
        let Some(root) = &ctrl.root_hub else { continue };
        for port in &root.ports {
            let Some(dev) = &port.device else { continue };
            if dev.is_primary_mouse || dev.is_hub {
                continue;
            }
            let priority = if dev.has_isochronous { 0 } else { 1 };
            movable_on_cpu.push((priority, dev.name.clone(), port.port_number, dev.has_isochronous));
        }
    }
    movable_on_cpu.sort_by_key(|(prio, _, port, _)| (*prio, *port));

    // Plan 1: If a mouse needs a better port (behind a hub or on chipset) and
    // no CPU-direct port is free, suggest swapping a non-mouse CPU device to Chipset.
    let needy_mice: Vec<&MousePlacementAdvice> = mice
        .iter()
        .filter(|m| m.hub_depth > 0 || !m.routing.is_cpu_side())
        .collect();

    if !has_open_cpu {
        if let (Some(mouse), Some((_, move_name, cpu_port, is_isoch)), Some(chipset_port)) =
            (needy_mice.first(), movable_on_cpu.first(), open_chipset)
        {
            let kind_note = if *is_isoch {
                crate::i18n::t(" (audio/video isochronous device)")
            } else {
                ""
            };
            plans.push(SwapPlan {
                title: crate::i18n::tf(
                    "Best swap: give {mouse} a direct CPU port",
                    &[("mouse", &mouse.device_name)],
                ),
                steps: vec![
                    crate::i18n::tf(
                        "Move {name}{kind_note} from CPU Direct Root Port {cpu_port} → open Chipset {chipset_port}.",
                        &[
                            ("name", move_name),
                            ("kind_note", kind_note),
                            ("cpu_port", &cpu_port.to_string()),
                            ("chipset_port", &chipset_port.label),
                        ],
                    ),
                    crate::i18n::tf(
                        "Plug {mouse} directly into the freed CPU Direct Root Port {cpu_port}.",
                        &[
                            ("mouse", &mouse.device_name),
                            ("cpu_port", &cpu_port.to_string()),
                        ],
                    ),
                ],
                why: if mouse.hub_depth > 0 && *is_isoch {
                    "Eliminates the USB hub hop AND removes isochronous bandwidth reservation from your CPU mouse controller.".to_string()
                } else if mouse.hub_depth > 0 {
                    "Eliminates the USB hub hop so your mouse talks directly to the CPU's integrated xHCI controller.".to_string()
                } else {
                    "Bypasses the motherboard chipset uplink so mouse interrupts go straight to the CPU.".to_string()
                },
            });
        }
    }

    // Plan 2: Even if mice are already on CPU Direct, if an isochronous audio/video
    // device is sharing the CPU controller with an 8KHz/high-polling mouse, suggest moving it.
    if plans.is_empty() {
        let cpu_has_mouse = mice.iter().any(|m| m.routing.is_cpu_side());
        if cpu_has_mouse {
            if let (Some((_, move_name, cpu_port, true)), Some(chipset_port)) =
                (movable_on_cpu.first(), open_chipset)
            {
                plans.push(SwapPlan {
                    title: crate::i18n::t("Dedicate your CPU USB controller to mice")
                        .to_string(),
                    steps: vec![
                        crate::i18n::tf(
                            "Move {name} (isochronous audio/video) from CPU Direct Root Port {cpu_port} → open Chipset {chipset_port}.",
                            &[
                                ("name", move_name),
                                ("cpu_port", &cpu_port.to_string()),
                                ("chipset_port", &chipset_port.label),
                            ],
                        ),
                    ],
                    why: "Audio interfaces and webcams reserve periodic isochronous USB slots; moving them to the Chipset keeps the CPU controller clean for 4K/8KHz mouse polling.".to_string(),
                });
            }
        }
    }

    plans
}

fn build_routing_reasoning(
    topo: &UsbTopology,
    mice: &[MousePlacementAdvice],
) -> Vec<RoutingGuideItem> {
    let has_cpu_ctrl = topo.controllers.iter().any(|c| c.routing.is_cpu_side());
    let has_8k = mice.iter().any(|m| m.polling_rate_hz.is_some_and(|hz| hz >= 4000));

    let mut items = Vec::new();
    items.push(RoutingGuideItem {
        heading: "1. CPU Direct Root Port".to_string(),
        badge: "Best".to_string(),
        summary: if has_cpu_ctrl {
            "Wired straight into your CPU's integrated xHCI controller with zero chipset hops. Lowest interrupt latency and jitter, ideal for 4K/8KHz mice and wireless receivers.".to_string()
        } else {
            "On CPUs with integrated USB controllers, CPU-direct ports bypass the chipset uplink for lowest latency. Your platform routes standard ports through the Chipset (PCH).".to_string()
        },
    });
    items.push(RoutingGuideItem {
        heading: "2. Chipset (PCH) Root Port".to_string(),
        badge: "Good".to_string(),
        summary: "Goes through the motherboard chipset uplink (PCIe/DMI) shared with NVMe, LAN, and other chipset USB ports. Great for keyboards, audio, webcams, and 1KHz mice, and still cleaner than a USB hub.".to_string(),
    });
    items.push(RoutingGuideItem {
        heading: "3. USB Hubs (External or Onboard Motherboard)".to_string(),
        badge: "Avoid for mice".to_string(),
        summary: if has_8k {
            "Adds a hub packet-scheduling / Transaction Translator hop and splits upstream bandwidth. Avoid for 4K/8KHz mice and wireless dongles whenever a direct rear port is available.".to_string()
        } else {
            "Adds an extra USB hub hop and shares upstream bandwidth with everything else on the hub. Plug mice directly into a motherboard port when possible.".to_string()
        },
    });
    items.push(RoutingGuideItem {
        heading: "4. Audio & Webcam Contention".to_string(),
        badge: "Pro tip".to_string(),
        summary: "USB audio interfaces and webcams use isochronous transfers that reserve fixed bandwidth slices. Keeping them on the Chipset controller leaves your CPU controller dedicated to low-latency input.".to_string(),
    });
    items
}

fn compute_controller_stats(ctrl: &HostController) -> ControllerStats {
    let Some(root) = &ctrl.root_hub else {
        return ControllerStats::default();
    };

    let logical_port_count = root.port_count;
    let physical_groups = group_physical_ports(root);
    let physical_port_count = physical_groups.len() as u32;
    let open_user_ports = physical_groups
        .iter()
        .filter(|g| !g.any_connected && g.user_connectable != Some(false))
        .count() as u32;

    let mut connected_device_count = 0u32;
    let mut total_power_ma = 0u32;
    let mut isochronous_devices = Vec::new();
    let mut high_polling_devices = Vec::new();

    fn walk(
        hub: &UsbHub,
        connected_device_count: &mut u32,
        total_power_ma: &mut u32,
        isochronous_devices: &mut Vec<String>,
        high_polling_devices: &mut Vec<String>,
    ) {
        for port in &hub.ports {
            let Some(dev) = &port.device else { continue };
            if let Some(ma) = dev.max_power_ma {
                *total_power_ma += ma;
            }
            if !dev.is_hub {
                *connected_device_count += 1;
                if dev.has_isochronous {
                    isochronous_devices.push(dev.name.clone());
                }
                if dev.polling_rate_hz.is_some_and(|hz| hz >= 2000) {
                    high_polling_devices.push(format!(
                        "{} ({} Hz)",
                        dev.name,
                        dev.polling_rate_hz.unwrap_or(0)
                    ));
                }
            }
            if let Some(sub) = &dev.hub {
                walk(
                    sub,
                    connected_device_count,
                    total_power_ma,
                    isochronous_devices,
                    high_polling_devices,
                );
            }
        }
    }

    walk(
        root,
        &mut connected_device_count,
        &mut total_power_ma,
        &mut isochronous_devices,
        &mut high_polling_devices,
    );

    let load_score = connected_device_count
        + (isochronous_devices.len() as u32 * 2)
        + (high_polling_devices.len() as u32);
    let load_level = match load_score {
        0 => ControllerLoad::Idle,
        1..=3 => ControllerLoad::Low,
        4..=6 => ControllerLoad::Moderate,
        _ => ControllerLoad::Heavy,
    };

    ControllerStats {
        logical_port_count,
        physical_port_count,
        connected_device_count,
        open_user_ports,
        total_power_ma,
        isochronous_devices,
        high_polling_devices,
        load_level,
    }
}

struct PhysicalPortGroup {
    primary_port: u32,
    companion_port: Option<u32>,
    any_connected: bool,
    user_connectable: Option<bool>,
    supports_usb3: bool,
}

/// Deduplicates xHCI root-hub companion port pairs (where one physical USB 3.x
/// receptacle appears as both a USB 2.0 logical port and a USB 3.x logical port).
fn group_physical_ports(root: &UsbHub) -> Vec<PhysicalPortGroup> {
    let mut visited = std::collections::HashSet::new();
    let by_num: HashMap<u32, &UsbPort> = root.ports.iter().map(|p| (p.port_number, p)).collect();
    let mut groups = Vec::new();

    for port in &root.ports {
        if visited.contains(&port.port_number) {
            continue;
        }
        visited.insert(port.port_number);
        let companion = port
            .companion_port
            .filter(|&c| c != 0 && c != port.port_number && by_num.contains_key(&c));
        if let Some(c) = companion {
            visited.insert(c);
        }

        let comp_port = companion.and_then(|c| by_num.get(&c).copied());
        let any_connected = port.is_connected || comp_port.is_some_and(|p| p.is_connected);
        let user_connectable = match (port.user_connectable, comp_port.and_then(|p| p.user_connectable)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) | (Some(false), None) | (None, Some(false)) => Some(false),
            (None, None) => None,
        };
        let supports_usb3 = port.supported_usb3 == Some(true)
            || comp_port.is_some_and(|p| p.supported_usb3 == Some(true))
            || companion.is_some();

        groups.push(PhysicalPortGroup {
            primary_port: port.port_number,
            companion_port: companion,
            any_connected,
            user_connectable,
            supports_usb3,
        });
    }
    groups
}

fn rank_open_ports(topo: &UsbTopology) -> Vec<RecommendedPort> {
    let mut ranked = Vec::new();
    for ctrl in &topo.controllers {
        let Some(root) = &ctrl.root_hub else { continue };
        let groups = group_physical_ports(root);

        let base_score: i32 = match ctrl.routing {
            RoutingSource::Cpu => 100,
            RoutingSource::DiscreteOnCpu => 85,
            RoutingSource::SoC => 80,
            RoutingSource::Chipset => 60,
            RoutingSource::DiscreteOnChipset => 50,
            RoutingSource::Unknown => 40,
        };

        // Penalize busy controllers or controllers hosting isochronous audio/video devices.
        let iso_penalty = (ctrl.stats.isochronous_devices.len() as i32) * 8;
        let load_penalty = (ctrl.stats.connected_device_count as i32) * 3;

        for g in groups {
            if g.any_connected || g.user_connectable == Some(false) {
                continue;
            }
            let mut score = base_score - iso_penalty - load_penalty;
            let mut reasons = Vec::new();

            reasons.push(ctrl.routing.label().to_string());
            reasons.push("Direct root hub (0 hub hops)".to_string());
            if g.supports_usb3 {
                score += 5;
                reasons.push("USB 3.x / High-Speed capable".to_string());
            } else {
                reasons.push("USB 2.0 High-Speed".to_string());
            }
            if ctrl.stats.isochronous_devices.is_empty() {
                reasons.push("No audio/webcam contention on this controller".to_string());
            } else {
                reasons.push(format!(
                    "Shares controller with {}",
                    ctrl.stats.isochronous_devices.join(", ")
                ));
            }

            let label = match g.companion_port {
                Some(c) => crate::i18n::tf(
                    "Port {port} / {companion} (USB 3.x physical slot)",
                    &[
                        ("port", &g.primary_port.to_string()),
                        ("companion", &c.to_string()),
                    ],
                ),
                None => crate::i18n::tf(
                    "Port {port}",
                    &[("port", &g.primary_port.to_string())],
                ),
            };

            ranked.push(RecommendedPort {
                controller_id: ctrl.id.clone(),
                controller_name: ctrl.name.clone(),
                routing: ctrl.routing,
                port_number: g.primary_port,
                companion_port: g.companion_port,
                label,
                score,
                reasons,
            });
        }
    }

    ranked.sort_by(|a, b| b.score.cmp(&a.score).then(a.port_number.cmp(&b.port_number)));
    ranked
}

fn collect_mouse_advice(
    ctrl: &HostController,
    hub: &UsbHub,
    parent_ports: &[u32],
    onboard_hub: bool,
    has_open_cpu_port: bool,
    best_port: Option<&RecommendedPort>,
    out: &mut Vec<MousePlacementAdvice>,
) {
    let hub_depth = parent_ports.len() as u32;
    for port in &hub.ports {
        let Some(dev) = &port.device else { continue };
        let mut path_ports = parent_ports.to_vec();
        path_ports.push(port.port_number);

        if dev.is_primary_mouse {
            let mut issues = Vec::new();
            let mut grade = PlacementGrade::Optimal;

            if hub_depth > 0 {
                if hub_depth == 1 && onboard_hub {
                    issues.push(
                        "Connected through an onboard motherboard USB hub (adds hop latency & shares hub bandwidth with sibling ports)".to_string(),
                    );
                } else {
                    issues.push(format!(
                        "Connected through {} USB hub{} (external or onboard motherboard hub; adds hop latency & shares hub bandwidth)",
                        hub_depth,
                        if hub_depth == 1 { "" } else { "s" }
                    ));
                }
                grade = PlacementGrade::Warning;
            }

            if !ctrl.routing.is_cpu_side() && ctrl.routing != RoutingSource::SoC && has_open_cpu_port {
                issues.push(format!(
                    "Routed via {} instead of an available CPU-direct port",
                    ctrl.routing.label()
                ));
                if grade < PlacementGrade::Suboptimal {
                    grade = PlacementGrade::Suboptimal;
                }
            }

            if port.speed == Some(UsbSpeed::Full) && dev.polling_rate_hz.is_some_and(|hz| hz <= 1000) {
                // Full-speed is normal for 1KHz mice, only note if it's behind a hub or OpenMouse 8K device.
                if hub_depth > 0 {
                    issues.push("Operating at USB 1.1 Full-Speed (12 Mbps) behind a hub".to_string());
                }
            }

            if !ctrl.stats.isochronous_devices.is_empty() {
                issues.push(format!(
                    "Shares this host controller with isochronous device(s): {}",
                    ctrl.stats.isochronous_devices.join(", ")
                ));
                if grade == PlacementGrade::Optimal {
                    grade = PlacementGrade::Good;
                }
            }

            let sibling_high_poll: Vec<&String> = ctrl
                .stats
                .high_polling_devices
                .iter()
                .filter(|s| !s.starts_with(&dev.name))
                .collect();
            if !sibling_high_poll.is_empty() && dev.polling_rate_hz.is_some_and(|hz| hz >= 2000) {
                issues.push(format!(
                    "Shares controller with another high-polling device: {}",
                    sibling_high_poll
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if grade == PlacementGrade::Optimal {
                    grade = PlacementGrade::Good;
                }
            }

            let recommendation = match grade {
                PlacementGrade::Optimal => {
                    "Great placement: direct on a CPU host controller with no hub hops.".to_string()
                }
                PlacementGrade::Good => {
                    if !ctrl.stats.isochronous_devices.is_empty() {
                        crate::i18n::tf(
                            "Good placement (direct on {routing}). For lowest possible jitter, consider moving {devices} to a Chipset port.",
                            &[
                                (
                                    "routing",
                                    crate::i18n::lookup(ctrl.routing.label())
                                        .unwrap_or_else(|| ctrl.routing.label()),
                                ),
                                (
                                    "devices",
                                    &ctrl.stats.isochronous_devices.join(", "),
                                ),
                            ],
                        )
                    } else {
                        crate::i18n::tf(
                            "Good placement: direct on {routing}.",
                            &[(
                                "routing",
                                crate::i18n::lookup(ctrl.routing.label())
                                    .unwrap_or_else(|| ctrl.routing.label()),
                            )],
                        )
                    }
                }
                PlacementGrade::Suboptimal | PlacementGrade::Warning => {
                    if let Some(best) = best_port {
                        crate::i18n::tf(
                            "Move directly to {port} on [{routing}] ({controller}) to bypass {bypass}.",
                            &[
                                ("port", &best.label),
                                (
                                    "routing",
                                    crate::i18n::lookup(best.routing.label())
                                        .unwrap_or_else(|| best.routing.label()),
                                ),
                                ("controller", &best.controller_name),
                                (
                                    "bypass",
                                    crate::i18n::t(if hub_depth == 1 && onboard_hub {
                                        "the onboard motherboard USB hub"
                                    } else if hub_depth > 0 {
                                        "the USB hub"
                                    } else {
                                        "the chipset uplink"
                                    }),
                                ),
                            ],
                        )
                    } else if hub_depth > 0 {
                        "Try a different rear I/O port cluster wired directly to a root hub instead of an external or onboard motherboard hub.".to_string()
                    } else {
                        "Consider moving to a direct CPU USB port if one becomes free.".to_string()
                    }
                }
            };

            let port_path = if hub_depth == 0 {
                crate::i18n::tf(
                    "Root Port {port}",
                    &[("port", &port.port_number.to_string())],
                )
            } else {
                path_ports
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        if i == 0 {
                            crate::i18n::tf("Root Port {port}", &[("port", &p.to_string())])
                        } else {
                            crate::i18n::tf("Hub Port {port}", &[("port", &p.to_string())])
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" -> ")
            };

            out.push(MousePlacementAdvice {
                device_name: dev.name.clone(),
                vendor_id: dev.vendor_id,
                product_id: dev.product_id,
                openmouse_brand: dev.openmouse_brand.clone(),
                controller_name: ctrl.name.clone(),
                routing: ctrl.routing,
                port_path,
                hub_depth,
                speed: port.speed,
                polling_rate_hz: dev.polling_rate_hz,
                polling_interval_us: dev.polling_interval_us,
                max_power_ma: dev.max_power_ma,
                grade,
                issues,
                recommendation,
            });
        }

        if let Some(sub) = &dev.hub {
            let sub_onboard = onboard_hub || (parent_ports.is_empty() && port.user_connectable == Some(false));
            collect_mouse_advice(ctrl, sub, &path_ports, sub_onboard, has_open_cpu_port, best_port, out);
        }
    }
}

fn detect_cpu_name() -> Option<String> {
    let mut sys = sysinfo::System::new();
    sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
    sys.cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------------------
// Shared PCIe CPU vs Chipset classification
// ---------------------------------------------------------------------------

const PCI_VENDOR_AMD: u16 = 0x1022;
const PCI_VENDOR_INTEL: u16 = 0x8086;
const PCI_VENDOR_ASMEDIA: u16 = 0x1B21;
const PCI_VENDOR_RENESAS: u16 = 0x1912;
const PCI_VENDOR_VIA: u16 = 0x1106;
const PCI_VENDOR_FRESCO: u16 = 0x1B73;
const PCI_VENDOR_ETRON: u16 = 0x1B6F;
const PCI_VENDOR_TI: u16 = 0x104C;
const PCI_VENDOR_NVIDIA: u16 = 0x10DE;

/// Classifies a USB host controller as CPU-direct, Chipset, or Discrete based
/// on its PCI Vendor/Device ID, Bus/Device/Function, and PCIe ancestor chain.
pub(crate) fn classify_controller(
    vendor_id: Option<u16>,
    device_id: Option<u16>,
    pci_bus: Option<u32>,
    pci_device: Option<u32>,
    pci_function: Option<u32>,
    ancestors: &[PcieNode],
) -> (RoutingSource, String) {
    let vid = vendor_id.unwrap_or(0);
    let did = device_id.unwrap_or(0);
    let id_tag = format!("{vid:04X}:{did:04X}");

    // Helper: check if any ancestor is a known AMD chipset bridge/switch
    // (Promontory 300/400/500/600/800 series = 0x43xx, X570 Bixby switch = 0x57Ax).
    let has_amd_chipset_ancestor = ancestors.iter().any(|n| {
        n.vendor_id == Some(PCI_VENDOR_AMD)
            && matches!(n.device_id, Some(d) if (d & 0xFF00) == 0x4300 || (d & 0xFFF0) == 0x57A0)
    });

    // Helper: check if any ancestor is an Intel PCH PCIe root port (Bus 0, Dev 0x1B/0x1C/0x1D).
    let has_intel_pch_root_port = ancestors.iter().any(|n| {
        n.vendor_id == Some(PCI_VENDOR_INTEL)
            && n.bus == Some(0)
            && matches!(n.device, Some(0x1B | 0x1C | 0x1D))
    });

    // Helper: check if any ancestor is an Intel CPU PCIe root port (Bus 0, Dev 0x01/0x06/0x07).
    let has_intel_cpu_root_port = ancestors.iter().any(|n| {
        n.vendor_id == Some(PCI_VENDOR_INTEL)
            && n.bus == Some(0)
            && matches!(n.device, Some(0x01 | 0x06 | 0x07))
    });

    let pci_bridge_hops = ancestors.len();

    match vid {
        PCI_VENDOR_AMD => {
            // AMD Promontory / Promontory19 / Promontory21 chipset xHCI controllers
            // all live in the 0x43xx device ID range.
            if (did & 0xFF00) == 0x4300 {
                return (
                    RoutingSource::Chipset,
                    format!("AMD Promontory chipset xHCI ({id_tag})"),
                );
            }
            // X570 uses an AMD Matisse-derived I/O die as its chipset; its xHCI
            // shares CPU-like device IDs (e.g. 0x149C) but sits behind the X570
            // PCIe switch (0x57A3/0x57A4) or >= 2 PCIe bridges.
            if has_amd_chipset_ancestor {
                return (
                    RoutingSource::Chipset,
                    format!("AMD xHCI ({id_tag}) behind AMD chipset PCIe switch"),
                );
            }
            if pci_bridge_hops >= 2 {
                return (
                    RoutingSource::Chipset,
                    format!("AMD xHCI ({id_tag}) behind {pci_bridge_hops} PCIe bridges (chipset path)"),
                );
            }
            // Ryzen CPU integrated xHCI (1000-9000 series: 0x14xx, 0x15xx, 0x16xx)
            // sitting directly on the CPU root complex or 1 internal GPP bridge hop.
            if matches!(did & 0xFF00, 0x1400 | 0x1500 | 0x1600) {
                return (
                    RoutingSource::Cpu,
                    format!("AMD Ryzen CPU integrated xHCI ({id_tag}, {pci_bridge_hops} bridge hop)"),
                );
            }
            (
                RoutingSource::Cpu,
                format!("AMD xHCI ({id_tag}) on root complex ({pci_bridge_hops} bridge hop)"),
            )
        }

        PCI_VENDOR_INTEL => {
            // Classic Intel PCH (chipset) xHCI is Bus 0, Device 20 (0x14), Function 0.
            if pci_bus == Some(0) && pci_device == Some(0x14) {
                return (
                    RoutingSource::Chipset,
                    format!("Intel PCH chipset xHCI at 00:14.{fn_num} ({id_tag})", fn_num = pci_function.unwrap_or(0)),
                );
            }
            // Intel CPU-integrated Thunderbolt / USB4 xHCI is Bus 0, Device 13 (0x0D).
            if pci_bus == Some(0) && pci_device == Some(0x0D) {
                return (
                    RoutingSource::Cpu,
                    format!("Intel CPU integrated USB4/Thunderbolt xHCI at 00:0D.{fn_num} ({id_tag})", fn_num = pci_function.unwrap_or(0)),
                );
            }
            // Discrete Intel Thunderbolt / USB4 controller (Maple Ridge, Titan Ridge, Barlow Ridge, etc.)
            if has_amd_chipset_ancestor || has_intel_pch_root_port {
                return (
                    RoutingSource::DiscreteOnChipset,
                    format!("Intel discrete USB/TB controller ({id_tag}) behind chipset root port"),
                );
            }
            if has_intel_cpu_root_port || pci_bridge_hops == 1 {
                return (
                    RoutingSource::DiscreteOnCpu,
                    format!("Intel discrete USB/TB controller ({id_tag}) on CPU PCIe lanes"),
                );
            }
            (
                RoutingSource::Chipset,
                format!("Intel USB controller ({id_tag})"),
            )
        }

        PCI_VENDOR_ASMEDIA
        | PCI_VENDOR_RENESAS
        | PCI_VENDOR_VIA
        | PCI_VENDOR_FRESCO
        | PCI_VENDOR_ETRON
        | PCI_VENDOR_TI => {
            let vendor_name = pci_vendor_name(vid);
            if has_amd_chipset_ancestor || has_intel_pch_root_port || pci_bridge_hops >= 2 {
                (
                    RoutingSource::DiscreteOnChipset,
                    format!("{vendor_name} controller ({id_tag}) behind chipset ({pci_bridge_hops} bridge hops)"),
                )
            } else if has_intel_cpu_root_port || pci_bridge_hops == 1 {
                (
                    RoutingSource::DiscreteOnCpu,
                    format!("{vendor_name} controller ({id_tag}) on CPU PCIe lanes ({pci_bridge_hops} bridge hop)"),
                )
            } else {
                (
                    RoutingSource::Unknown,
                    format!("{vendor_name} controller ({id_tag}, {pci_bridge_hops} bridge hops)"),
                )
            }
        }

        PCI_VENDOR_NVIDIA => (
            RoutingSource::DiscreteOnCpu,
            format!("NVIDIA GPU USB-C xHCI ({id_tag}) on PCIe GPU lanes"),
        ),

        _ => {
            if has_amd_chipset_ancestor || has_intel_pch_root_port {
                (
                    RoutingSource::DiscreteOnChipset,
                    format!("Controller ({id_tag}) behind chipset bridge"),
                )
            } else if pci_bridge_hops <= 1 {
                (
                    RoutingSource::Unknown,
                    format!("Controller ({id_tag}) on root complex ({pci_bridge_hops} hops)"),
                )
            } else {
                (
                    RoutingSource::Unknown,
                    format!("Controller ({id_tag}) behind {pci_bridge_hops} PCIe bridges"),
                )
            }
        }
    }
}

fn pci_vendor_name(vid: u16) -> &'static str {
    match vid {
        PCI_VENDOR_AMD => "AMD",
        PCI_VENDOR_INTEL => "Intel",
        PCI_VENDOR_ASMEDIA => "ASMedia",
        PCI_VENDOR_RENESAS => "Renesas",
        PCI_VENDOR_VIA => "VIA",
        PCI_VENDOR_FRESCO => "Fresco Logic",
        PCI_VENDOR_ETRON => "Etron",
        PCI_VENDOR_TI => "Texas Instruments",
        PCI_VENDOR_NVIDIA => "NVIDIA",
        _ => "Third-party",
    }
}

/// Parses `VEN_xxxx&DEV_xxxx` from a Windows PnP Hardware ID or Instance ID.
pub(crate) fn parse_pci_vid_did(s: &str) -> (Option<u16>, Option<u16>) {
    let upper = s.to_ascii_uppercase();
    let vid = upper
        .find("VEN_")
        .and_then(|i| upper.get(i + 4..i + 8))
        .and_then(|hex| u16::from_str_radix(hex, 16).ok());
    let did = upper
        .find("DEV_")
        .and_then(|i| upper.get(i + 4..i + 8))
        .and_then(|hex| u16::from_str_radix(hex, 16).ok());
    (vid, did)
}

/// Parses `PCI bus N, device D, function F` if present in a Windows LocationInfo string.
pub(crate) fn parse_win_pci_location(loc: &str) -> (Option<u32>, Option<u32>, Option<u32>) {
    let lower = loc.to_ascii_lowercase();
    let extract = |key: &str| -> Option<u32> {
        let idx = lower.find(key)?;
        let rest = &lower[idx + key.len()..];
        let digits: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse().ok()
    };
    (extract("bus "), extract("device "), extract("function "))
}

// ---------------------------------------------------------------------------
// Windows implementation (CfgMgr32 + USB Hub IOCTLs)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Child, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Device_ID_ListW,
        CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_Size, CM_Get_Device_Interface_ListW,
        CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent,
        CM_Get_Sibling, CM_Locate_DevNodeW, CM_GETIDLIST_FILTER_ENUMERATOR,
        CM_GETIDLIST_FILTER_PRESENT, CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_Address, DEVPKEY_Device_BusNumber, DEVPKEY_Device_Class,
        DEVPKEY_Device_CompatibleIds, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_Driver,
        DEVPKEY_Device_FriendlyName, DEVPKEY_Device_HardwareIds, DEVPKEY_Device_InstanceId,
        DEVPKEY_Device_LocationInfo, DEVPKEY_Device_Manufacturer,
        DEVPKEY_Device_PhysicalDeviceLocation,
    };
    use windows_sys::Win32::Devices::Usb::{
        DeviceConnected, GUID_DEVINTERFACE_USB_HOST_CONTROLLER,
        IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
        IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2, IOCTL_USB_GET_NODE_CONNECTION_NAME,
        IOCTL_USB_GET_NODE_INFORMATION, IOCTL_USB_GET_PORT_CONNECTOR_PROPERTIES,
        IOCTL_USB_GET_ROOT_HUB_NAME, USB_CONFIGURATION_DESCRIPTOR_TYPE, USB_DESCRIPTOR_REQUEST,
        USB_NODE_CONNECTION_INFORMATION_EX, USB_NODE_CONNECTION_INFORMATION_EX_V2,
        USB_NODE_INFORMATION, USB_PIPE_INFO, USB_PORT_CONNECTOR_PROPERTIES,
        USB_STRING_DESCRIPTOR_TYPE,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, DEVPROPKEY, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    /// Checks whether Windows USB Selective Suspend is enabled on the active AC
    /// power scheme (read-only registry lookup, no admin required).
    pub fn detect_usb_selective_suspend() -> Option<bool> {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;

        const POWER_SCHEMES: &str =
            r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
        const USB_SUBGROUP: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
        const SELECTIVE_SUSPEND: &str = "48e6b7a6-50f5-4782-a5d4-53bb8f07e226";

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let schemes = hklm.open_subkey(POWER_SCHEMES).ok()?;
        let active_guid: String = schemes.get_value("ActivePowerScheme").ok()?;

        // Check active user override first, then fall back to default value for that scheme.
        let user_path = format!(r"{active_guid}\{USB_SUBGROUP}\{SELECTIVE_SUSPEND}");
        if let Ok(key) = schemes.open_subkey(&user_path) {
            if let Ok(val) = key.get_value::<u32, _>("ACSettingIndex") {
                return Some(val != 0);
            }
        }

        let default_path = format!(
            r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\{USB_SUBGROUP}\{SELECTIVE_SUSPEND}\DefaultPowerSchemeValues\{active_guid}"
        );
        if let Ok(key) = hklm.open_subkey(&default_path) {
            if let Ok(val) = key.get_value::<u32, _>("ACSettingIndex") {
                return Some(val != 0);
            }
        }

        None
    }

    pub fn scan_controllers(supported: &SupportedDeviceMap) -> Vec<HostController> {
        let driver_key_map = build_usb_driver_key_map();
        let interfaces = list_host_controller_interfaces();

        let mut controllers = Vec::new();
        for iface_path in interfaces {
            if let Some(ctrl) = inspect_host_controller(&iface_path, &driver_key_map, supported) {
                controllers.push(ctrl);
            }
        }

        // Sort: CPU first, then DiscreteOnCpu, then Chipset, then DiscreteOnChipset, then Unknown.
        controllers.sort_by_key(|c| {
            let rank = match c.routing {
                RoutingSource::Cpu => 0,
                RoutingSource::DiscreteOnCpu => 1,
                RoutingSource::SoC => 2,
                RoutingSource::Chipset => 3,
                RoutingSource::DiscreteOnChipset => 4,
                RoutingSource::Unknown => 5,
            };
            (rank, c.pci_bus.unwrap_or(999), c.pci_device.unwrap_or(999), c.pci_function.unwrap_or(999))
        });

        controllers
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide_nul_terminated(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
    }

    fn parse_multi_sz(buf: &[u16]) -> Vec<String> {
        let mut out = Vec::new();
        let mut start = 0;
        for (i, &c) in buf.iter().enumerate() {
            if c == 0 {
                if i == start {
                    break;
                }
                out.push(OsString::from_wide(&buf[start..i]).to_string_lossy().into_owned());
                start = i + 1;
            }
        }
        out
    }

    fn list_host_controller_interfaces() -> Vec<String> {
        let mut len: u32 = 0;
        let cr = unsafe {
            CM_Get_Device_Interface_List_SizeW(
                &mut len,
                &GUID_DEVINTERFACE_USB_HOST_CONTROLLER,
                null(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        if cr != CR_SUCCESS || len <= 1 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        let cr = unsafe {
            CM_Get_Device_Interface_ListW(
                &GUID_DEVINTERFACE_USB_HOST_CONTROLLER,
                null(),
                buf.as_mut_ptr(),
                len,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        if cr != CR_SUCCESS {
            return Vec::new();
        }
        parse_multi_sz(&buf)
    }

    fn get_interface_string_prop(iface: &str, key: &DEVPROPKEY) -> Option<String> {
        let wide = to_wide_null(iface);
        let mut prop_type: u32 = 0;
        let mut size: u32 = 0;
        unsafe {
            CM_Get_Device_Interface_PropertyW(
                wide.as_ptr(),
                key,
                &mut prop_type,
                null_mut(),
                &mut size,
                0,
            );
        }
        if size < 2 {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let cr = unsafe {
            CM_Get_Device_Interface_PropertyW(
                wide.as_ptr(),
                key,
                &mut prop_type,
                bytes.as_mut_ptr(),
                &mut size,
                0,
            )
        };
        if cr != CR_SUCCESS {
            return None;
        }
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = from_wide_nul_terminated(&u16s);
        if s.is_empty() { None } else { Some(s) }
    }

    fn locate_devnode(instance_id: &str) -> Option<u32> {
        let mut wide = to_wide_null(instance_id);
        let mut devinst: u32 = 0;
        let cr = unsafe { CM_Locate_DevNodeW(&mut devinst, wide.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
        if cr == CR_SUCCESS { Some(devinst) } else { None }
    }

    fn get_devnode_id(devinst: u32) -> Option<String> {
        let mut len: u32 = 0;
        let cr = unsafe { CM_Get_Device_ID_Size(&mut len, devinst, 0) };
        if cr != CR_SUCCESS || len == 0 {
            return None;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let cr = unsafe { CM_Get_Device_IDW(devinst, buf.as_mut_ptr(), len + 1, 0) };
        if cr != CR_SUCCESS {
            return None;
        }
        Some(from_wide_nul_terminated(&buf))
    }

    fn get_devnode_string_prop(devinst: u32, key: &DEVPROPKEY) -> Option<String> {
        let mut prop_type: u32 = 0;
        let mut size: u32 = 0;
        unsafe {
            CM_Get_DevNode_PropertyW(devinst, key, &mut prop_type, null_mut(), &mut size, 0);
        }
        if size < 2 {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                devinst,
                key,
                &mut prop_type,
                bytes.as_mut_ptr(),
                &mut size,
                0,
            )
        };
        if cr != CR_SUCCESS {
            return None;
        }
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = from_wide_nul_terminated(&u16s);
        if s.is_empty() { None } else { Some(s) }
    }

    fn get_devnode_string_list_prop(devinst: u32, key: &DEVPROPKEY) -> Vec<String> {
        let mut prop_type: u32 = 0;
        let mut size: u32 = 0;
        unsafe {
            CM_Get_DevNode_PropertyW(devinst, key, &mut prop_type, null_mut(), &mut size, 0);
        }
        if size < 2 {
            return Vec::new();
        }
        let mut bytes = vec![0u8; size as usize];
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                devinst,
                key,
                &mut prop_type,
                bytes.as_mut_ptr(),
                &mut size,
                0,
            )
        };
        if cr != CR_SUCCESS {
            return Vec::new();
        }
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        parse_multi_sz(&u16s)
    }

    fn get_devnode_bytes_prop(devinst: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
        let mut prop_type: u32 = 0;
        let mut size: u32 = 0;
        unsafe {
            CM_Get_DevNode_PropertyW(devinst, key, &mut prop_type, null_mut(), &mut size, 0);
        }
        if size == 0 {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                devinst,
                key,
                &mut prop_type,
                bytes.as_mut_ptr(),
                &mut size,
                0,
            )
        };
        if cr == CR_SUCCESS { Some(bytes) } else { None }
    }

    fn get_devnode_u32_prop(devinst: u32, key: &DEVPROPKEY) -> Option<u32> {
        let mut prop_type: u32 = 0;
        let mut val: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                devinst,
                key,
                &mut prop_type,
                (&mut val as *mut u32).cast::<u8>(),
                &mut size,
                0,
            )
        };
        if cr == CR_SUCCESS && size == 4 { Some(val) } else { None }
    }

    /// Maps lowercase `DEVPKEY_Device_Driver` (e.g. `{36fc9e60-...}\0012`) -> `DEVINST`
    /// for all currently present USB devices.
    fn build_usb_driver_key_map() -> HashMap<String, u32> {
        let mut map = HashMap::new();
        let enumerator = to_wide_null("USB");
        let mut len: u32 = 0;
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        let cr = unsafe { CM_Get_Device_ID_List_SizeW(&mut len, enumerator.as_ptr(), flags) };
        if cr != CR_SUCCESS || len <= 1 {
            return map;
        }
        let mut buf = vec![0u16; len as usize];
        let cr = unsafe {
            CM_Get_Device_ID_ListW(enumerator.as_ptr(), buf.as_mut_ptr(), len, flags)
        };
        if cr != CR_SUCCESS {
            return map;
        }
        for instance_id in parse_multi_sz(&buf) {
            if let Some(devinst) = locate_devnode(&instance_id) {
                if let Some(driver_key) = get_devnode_string_prop(devinst, &DEVPKEY_Device_Driver) {
                    map.insert(driver_key.to_ascii_lowercase(), devinst);
                }
            }
        }
        map
    }

    fn extract_pci_bdf(devinst: u32, loc_info: Option<&str>) -> (Option<u32>, Option<u32>, Option<u32>) {
        let bus = get_devnode_u32_prop(devinst, &DEVPKEY_Device_BusNumber);
        // For PCI devices, DEVPKEY_Device_Address packs (device << 16) | function.
        let addr = get_devnode_u32_prop(devinst, &DEVPKEY_Device_Address);
        let (dev_from_addr, fn_from_addr) = match addr {
            Some(a) => (Some((a >> 16) & 0xFFFF), Some(a & 0xFFFF)),
            None => (None, None),
        };
        if bus.is_some() && dev_from_addr.is_some() {
            return (bus, dev_from_addr, fn_from_addr);
        }
        if let Some(loc) = loc_info {
            let (b, d, f) = parse_win_pci_location(loc);
            return (bus.or(b), dev_from_addr.or(d), fn_from_addr.or(f));
        }
        (bus, dev_from_addr, fn_from_addr)
    }

    fn walk_pcie_ancestors(start_devinst: u32) -> Vec<PcieNode> {
        let mut chain = Vec::new();
        let mut cur = start_devinst;
        for _ in 0..16 {
            let mut parent: u32 = 0;
            let cr = unsafe { CM_Get_Parent(&mut parent, cur, 0) };
            if cr != CR_SUCCESS || parent == 0 || parent == cur {
                break;
            }
            cur = parent;
            let Some(inst_id) = get_devnode_id(cur) else {
                break;
            };
            // Stop once we leave the PCI bus (e.g. ACPI\PNP0A08\0 or HTREE\ROOT\0).
            if !inst_id.to_ascii_uppercase().starts_with("PCI\\") {
                break;
            }
            let name = get_devnode_string_prop(cur, &DEVPKEY_Device_FriendlyName)
                .or_else(|| get_devnode_string_prop(cur, &DEVPKEY_Device_DeviceDesc))
                .unwrap_or_else(|| inst_id.clone());
            let loc = get_devnode_string_prop(cur, &DEVPKEY_Device_LocationInfo);
            let (bus, device, function) = extract_pci_bdf(cur, loc.as_deref());
            let (vid, did) = parse_pci_vid_did(&inst_id);
            chain.push(PcieNode {
                name,
                instance_id: inst_id,
                vendor_id: vid,
                device_id: did,
                bus,
                device,
                function,
                location: loc,
            });
        }
        // Reverse so it reads from root complex -> downstream bridges.
        chain.reverse();
        chain
    }

    fn inspect_host_controller(
        iface_path: &str,
        driver_key_map: &HashMap<String, u32>,
        supported: &SupportedDeviceMap,
    ) -> Option<HostController> {
        let instance_id = get_interface_string_prop(iface_path, &DEVPKEY_Device_InstanceId)
            .unwrap_or_else(|| iface_path.to_string());
        let devinst = locate_devnode(&instance_id);

        let name = devinst
            .and_then(|d| {
                get_devnode_string_prop(d, &DEVPKEY_Device_FriendlyName)
                    .or_else(|| get_devnode_string_prop(d, &DEVPKEY_Device_DeviceDesc))
            })
            .unwrap_or_else(|| "USB Host Controller".to_string());

        let pci_location = devinst.and_then(|d| get_devnode_string_prop(d, &DEVPKEY_Device_LocationInfo));
        let (pci_bus, pci_device, pci_function) = devinst
            .map(|d| extract_pci_bdf(d, pci_location.as_deref()))
            .unwrap_or((None, None, None));
        let (vendor_id, device_id) = parse_pci_vid_did(&instance_id);
        let pcie_ancestors = devinst.map(walk_pcie_ancestors).unwrap_or_default();

        let (routing, routing_reason) = classify_controller(
            vendor_id,
            device_id,
            pci_bus,
            pci_device,
            pci_function,
            &pcie_ancestors,
        );

        let root_hub = open_device(iface_path).and_then(|handle| {
            let hub_name = get_root_hub_name(handle);
            unsafe { CloseHandle(handle) };
            hub_name.and_then(|hn| inspect_hub(&hn, true, driver_key_map, supported, 0))
        });

        Some(HostController {
            id: instance_id,
            name,
            vendor_id,
            device_id,
            pci_bus,
            pci_device,
            pci_function,
            pci_location,
            pcie_ancestors,
            routing,
            routing_reason,
            root_hub,
            stats: ControllerStats::default(),
        })
    }

    fn open_device(path: &str) -> Option<HANDLE> {
        let wide = to_wide_null(path);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            None
        } else {
            Some(handle)
        }
    }

    fn get_root_hub_name(hcd_handle: HANDLE) -> Option<String> {
        // USB_ROOT_HUB_NAME: u32 ActualLength, [u16; ...] RootHubName
        let mut buf = vec![0u8; 1024];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hcd_handle,
                IOCTL_USB_GET_ROOT_HUB_NAME,
                null(),
                0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 || returned < 6 {
            return None;
        }
        let u16s: Vec<u16> = buf[4..returned as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let name = from_wide_nul_terminated(&u16s);
        if name.is_empty() { None } else { Some(name) }
    }

    fn get_hub_connection_name(hub_handle: HANDLE, port: u32) -> Option<String> {
        // USB_NODE_CONNECTION_NAME: u32 ConnectionIndex, u32 ActualLength, [u16; ...] NodeName
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&port.to_le_bytes());
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hub_handle,
                IOCTL_USB_GET_NODE_CONNECTION_NAME,
                buf.as_ptr().cast(),
                buf.len() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 || returned < 10 {
            return None;
        }
        let u16s: Vec<u16> = buf[8..returned as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let name = from_wide_nul_terminated(&u16s);
        if name.is_empty() { None } else { Some(name) }
    }

    fn get_driver_key_name(hub_handle: HANDLE, port: u32) -> Option<String> {
        // USB_NODE_CONNECTION_DRIVERKEY_NAME: u32 ConnectionIndex, u32 ActualLength, [u16; ...] DriverKeyName
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&port.to_le_bytes());
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hub_handle,
                IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME,
                buf.as_ptr().cast(),
                buf.len() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 || returned < 10 {
            return None;
        }
        let u16s: Vec<u16> = buf[8..returned as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let name = from_wide_nul_terminated(&u16s);
        if name.is_empty() { None } else { Some(name) }
    }

    fn get_usb_string_descriptor(hub_handle: HANDLE, port: u32, index: u8) -> Option<String> {
        if index == 0 {
            return None;
        }
        // USB_DESCRIPTOR_REQUEST header (12 bytes) + USB_STRING_DESCRIPTOR payload (up to 256 bytes).
        const HEADER_SIZE: usize = std::mem::size_of::<USB_DESCRIPTOR_REQUEST>();
        let mut buf = vec![0u8; HEADER_SIZE + 256];
        unsafe {
            let req = &mut *(buf.as_mut_ptr() as *mut USB_DESCRIPTOR_REQUEST);
            req.ConnectionIndex = port;
            req.SetupPacket.bmRequest = 0x80; // Device-to-host, Standard, Device
            req.SetupPacket.bRequest = 0x06;  // GET_DESCRIPTOR
            req.SetupPacket.wValue = ((USB_STRING_DESCRIPTOR_TYPE as u16) << 8) | (index as u16);
            req.SetupPacket.wIndex = 0x0409;  // English (US)
            req.SetupPacket.wLength = 254;
        }
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hub_handle,
                IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
                buf.as_ptr().cast(),
                buf.len() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        let header_prefix = HEADER_SIZE - 1; // USB_DESCRIPTOR_REQUEST ends with Data: [u8; 1]
        if ok == 0 || (returned as usize) <= header_prefix + 2 {
            return None;
        }
        let desc = &buf[header_prefix..returned as usize];
        let b_length = desc[0] as usize;
        if b_length < 2 || b_length > desc.len() {
            return None;
        }
        let u16s: Vec<u16> = desc[2..b_length]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = from_wide_nul_terminated(&u16s).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    fn get_port_connector_properties(hub_handle: HANDLE, port: u32) -> (Option<bool>, Option<u32>) {
        // Allocate enough room for USB_PORT_CONNECTOR_PROPERTIES + trailing CompanionHubSymbolicLinkName.
        let mut buf = vec![0u8; std::mem::size_of::<USB_PORT_CONNECTOR_PROPERTIES>() + 512];
        unsafe {
            let props = &mut *(buf.as_mut_ptr() as *mut USB_PORT_CONNECTOR_PROPERTIES);
            props.ConnectionIndex = port;
        }
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hub_handle,
                IOCTL_USB_GET_PORT_CONNECTOR_PROPERTIES,
                buf.as_ptr().cast(),
                buf.len() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 || (returned as usize) < std::mem::size_of::<USB_PORT_CONNECTOR_PROPERTIES>() {
            return (None, None);
        }
        let props = unsafe { &*(buf.as_ptr() as *const USB_PORT_CONNECTOR_PROPERTIES) };
        let flags = unsafe { props.UsbPortProperties.ul };
        let user_connectable = Some((flags & 0x01) != 0);
        let companion = if props.CompanionPortNumber != 0 {
            Some(props.CompanionPortNumber as u32)
        } else {
            None
        };
        (user_connectable, companion)
    }

    fn get_device_max_power_ma(hub_handle: HANDLE, port: u32, speed: UsbSpeed) -> Option<u32> {
        const HEADER_SIZE: usize = std::mem::size_of::<USB_DESCRIPTOR_REQUEST>();
        let mut buf = vec![0u8; HEADER_SIZE + 64];
        unsafe {
            let req = &mut *(buf.as_mut_ptr() as *mut USB_DESCRIPTOR_REQUEST);
            req.ConnectionIndex = port;
            req.SetupPacket.bmRequest = 0x80;
            req.SetupPacket.bRequest = 0x06;
            req.SetupPacket.wValue = (USB_CONFIGURATION_DESCRIPTOR_TYPE as u16) << 8;
            req.SetupPacket.wIndex = 0;
            req.SetupPacket.wLength = 9; // Standard 9-byte configuration descriptor header
        }
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hub_handle,
                IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
                buf.as_ptr().cast(),
                buf.len() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        let header_prefix = HEADER_SIZE - 1;
        if ok == 0 || (returned as usize) < header_prefix + 9 {
            return None;
        }
        let desc = &buf[header_prefix..returned as usize];
        let raw_power = desc[8] as u32; // bMaxPower
        let multiplier = match speed {
            UsbSpeed::Super | UsbSpeed::SuperPlus => 8,
            _ => 2,
        };
        Some(raw_power * multiplier)
    }

    fn inspect_port_v2(hub_handle: HANDLE, port: u32, base_speed: Option<u8>) -> (Option<UsbSpeed>, Option<bool>) {
        let mut info_v2: USB_NODE_CONNECTION_INFORMATION_EX_V2 = unsafe { std::mem::zeroed() };
        info_v2.ConnectionIndex = port;
        info_v2.Length = std::mem::size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>() as u32;
        // Request all USB protocols (bitmask 0x07: USB 1.1 | 2.0 | 3.0)
        info_v2.SupportedUsbProtocols.ul = 0x07;

        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                hub_handle,
                IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2,
                (&info_v2 as *const USB_NODE_CONNECTION_INFORMATION_EX_V2).cast(),
                std::mem::size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>() as u32,
                (&mut info_v2 as *mut USB_NODE_CONNECTION_INFORMATION_EX_V2).cast(),
                std::mem::size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>() as u32,
                &mut returned,
                null_mut(),
            )
        };

        let mut supported_usb3 = None;
        if ok != 0 {
            let protos = unsafe { info_v2.SupportedUsbProtocols.ul };
            supported_usb3 = Some((protos & 0x04) != 0);
            if base_speed.is_some() {
                // Bit 0 = DeviceIsOperatingAtSuperSpeedOrHigher, Bit 2 = DeviceIsOperatingAtSuperSpeedPlusOrHigher
                let flags = unsafe { info_v2.Flags.ul };
                if (flags & 0x04) != 0 {
                    return (Some(UsbSpeed::SuperPlus), supported_usb3);
                }
                if (flags & 0x01) != 0 {
                    return (Some(UsbSpeed::Super), supported_usb3);
                }
            }
        }

        let speed = base_speed.map(|s| match s {
            0 => UsbSpeed::Low,
            1 => UsbSpeed::Full,
            2 => UsbSpeed::High,
            3 => UsbSpeed::Super,
            _ => UsbSpeed::Unknown,
        });
        (speed, supported_usb3)
    }

    fn analyze_pipes(
        buf: &[u8],
        open_pipes: u32,
        speed: UsbSpeed,
    ) -> (Option<u32>, Option<u32>, bool) {
        let base_size = std::mem::size_of::<USB_NODE_CONNECTION_INFORMATION_EX>();
        let pipe_size = std::mem::size_of::<USB_PIPE_INFO>();
        let pipes_offset = base_size - pipe_size; // PipeList: [USB_PIPE_INFO; 1] is at the end
        let max_fit = buf.len().saturating_sub(pipes_offset) / pipe_size;
        let count = (open_pipes as usize).min(max_fit);

        let mut best_interval_us: Option<u32> = None;
        let mut has_isochronous = false;

        for i in 0..count {
            let ptr = unsafe { buf.as_ptr().add(pipes_offset + i * pipe_size) as *const USB_PIPE_INFO };
            let ep = unsafe { &(*ptr).EndpointDescriptor };
            let transfer_type = ep.bmAttributes & 0x03;
            let is_in = (ep.bEndpointAddress & 0x80) != 0;

            if transfer_type == 1 {
                has_isochronous = true;
            } else if transfer_type == 3 && is_in && ep.bInterval > 0 {
                let interval_us = match speed {
                    UsbSpeed::High | UsbSpeed::Super | UsbSpeed::SuperPlus => {
                        let exp = (ep.bInterval.saturating_sub(1)).min(15) as u32;
                        125u32.saturating_mul(1u32 << exp)
                    }
                    _ => (ep.bInterval as u32).saturating_mul(1000),
                };
                if interval_us > 0 {
                    best_interval_us = Some(match best_interval_us {
                        Some(cur) => cur.min(interval_us),
                        None => interval_us,
                    });
                }
            }
        }

        let polling_rate_hz = best_interval_us.map(|us| 1_000_000 / us);
        (polling_rate_hz, best_interval_us, has_isochronous)
    }

    fn format_bcd_usb(bcd: u16) -> String {
        let major = (bcd >> 8) & 0xFF;
        let minor_hi = (bcd >> 4) & 0x0F;
        let minor_lo = bcd & 0x0F;
        format!("{major:X}.{minor_hi:X}{minor_lo:X}")
    }

    fn inspect_hub(
        hub_symlink: &str,
        is_root: bool,
        driver_key_map: &HashMap<String, u32>,
        supported: &SupportedDeviceMap,
        depth: u32,
    ) -> Option<UsbHub> {
        if depth > 6 {
            return None;
        }
        let path = if hub_symlink.starts_with(r"\\.\") || hub_symlink.starts_with(r"\\?\") {
            hub_symlink.to_string()
        } else {
            format!(r"\\.\{hub_symlink}")
        };

        let handle = open_device(&path)?;
        let mut node_info: USB_NODE_INFORMATION = unsafe { std::mem::zeroed() };
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_USB_GET_NODE_INFORMATION,
                (&node_info as *const USB_NODE_INFORMATION).cast(),
                std::mem::size_of::<USB_NODE_INFORMATION>() as u32,
                (&mut node_info as *mut USB_NODE_INFORMATION).cast(),
                std::mem::size_of::<USB_NODE_INFORMATION>() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            unsafe { CloseHandle(handle) };
            return None;
        }

        let port_count = unsafe { node_info.u.HubInformation.HubDescriptor.bNumberOfPorts } as u32;
        let mut ports = Vec::with_capacity(port_count as usize);

        let conn_buf_size = std::mem::size_of::<USB_NODE_CONNECTION_INFORMATION_EX>()
            + 32 * std::mem::size_of::<USB_PIPE_INFO>();

        for port_num in 1..=port_count {
            let (user_connectable, companion_port) = get_port_connector_properties(handle, port_num);

            let mut buf = vec![0u8; conn_buf_size];
            buf[0..4].copy_from_slice(&port_num.to_le_bytes());

            let mut ret: u32 = 0;
            let ok = unsafe {
                DeviceIoControl(
                    handle,
                    IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
                    buf.as_ptr().cast(),
                    buf.len() as u32,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut ret,
                    null_mut(),
                )
            };

            if ok == 0 {
                let (_, supported_usb3) = inspect_port_v2(handle, port_num, None);
                ports.push(UsbPort {
                    port_number: port_num,
                    is_connected: false,
                    speed: None,
                    user_connectable,
                    physical_location: (user_connectable == Some(false))
                        .then_some(PhysicalLocation::Internal),
                    companion_port,
                    supported_usb3,
                    device: None,
                });
                continue;
            }

            let info = unsafe { &*(buf.as_ptr() as *const USB_NODE_CONNECTION_INFORMATION_EX) };
            if info.ConnectionStatus != DeviceConnected {
                let (_, supported_usb3) = inspect_port_v2(handle, port_num, None);
                ports.push(UsbPort {
                    port_number: port_num,
                    is_connected: false,
                    speed: None,
                    user_connectable,
                    physical_location: (user_connectable == Some(false))
                        .then_some(PhysicalLocation::Internal),
                    companion_port,
                    supported_usb3,
                    device: None,
                });
                continue;
            }

            let vid = info.DeviceDescriptor.idVendor;
            let pid = info.DeviceDescriptor.idProduct;
            let bcd_usb = info.DeviceDescriptor.bcdUSB;
            let is_hub = info.DeviceIsHub;
            let open_pipes = info.NumberOfOpenPipes;
            let (speed_opt, supported_usb3) = inspect_port_v2(handle, port_num, Some(info.Speed));
            let speed = speed_opt.unwrap_or(UsbSpeed::Unknown);
            let usb_product = get_usb_string_descriptor(handle, port_num, info.DeviceDescriptor.iProduct);
            let usb_manufacturer =
                get_usb_string_descriptor(handle, port_num, info.DeviceDescriptor.iManufacturer);
            let max_power_ma = get_device_max_power_ma(handle, port_num, speed);
            let (polling_rate_hz, polling_interval_us, has_isochronous) =
                analyze_pipes(&buf, open_pipes, speed);

            let driver_key = get_driver_key_name(handle, port_num);
            let devinst = driver_key
                .as_ref()
                .and_then(|k| driver_key_map.get(&k.to_ascii_lowercase()).copied());

            let (pnp_name, pnp_manufacturer, instance_id, is_mouse, is_keyboard, mi00_is_mouse, mi00_is_kbd) =
                match devinst {
                    Some(d) => describe_usb_devnode(d, vid, pid, is_hub),
                    None => (
                        format!("USB Device ({vid:04X}:{pid:04X})"),
                        None,
                        None,
                        false,
                        false,
                        false,
                        false,
                    ),
                };

            let name = usb_product.unwrap_or(pnp_name);
            let manufacturer = usb_manufacturer.or(pnp_manufacturer);

            let openmouse_brand = supported.get(&(vid, pid)).cloned();
            let is_openmouse_supported = openmouse_brand.is_some();

            // Determine whether this device is primarily a mouse/mouse receiver
            // rather than a keyboard that happens to expose a mouse-key HID collection.
            let lower_name = name.to_ascii_lowercase();
            let name_says_mouse = lower_name.contains("mouse")
                || lower_name.contains("receiver")
                || lower_name.contains("dongle");
            let is_primary_mouse = !is_hub
                && (name_says_mouse
                    || (is_mouse && !is_keyboard)
                    || (is_mouse && mi00_is_mouse && !mi00_is_kbd));

            let nested_hub = if is_hub {
                get_hub_connection_name(handle, port_num).and_then(|sub_name| {
                    inspect_hub(&sub_name, false, driver_key_map, supported, depth + 1).map(Box::new)
                })
            } else {
                None
            };

            let physical_location = devinst
                .and_then(|d| get_devnode_bytes_prop(d, &DEVPKEY_Device_PhysicalDeviceLocation))
                .and_then(|b| parse_acpi_pld(&b))
                .or_else(|| {
                    (user_connectable == Some(false)).then_some(PhysicalLocation::Internal)
                });

            ports.push(UsbPort {
                port_number: port_num,
                is_connected: true,
                speed: Some(speed),
                user_connectable,
                physical_location,
                companion_port,
                supported_usb3,
                device: Some(UsbDevice {
                    vendor_id: vid,
                    product_id: pid,
                    name,
                    manufacturer,
                    instance_id,
                    is_hub,
                    is_mouse,
                    is_primary_mouse,
                    is_keyboard,
                    is_openmouse_supported,
                    openmouse_brand,
                    usb_version: Some(format_bcd_usb(bcd_usb)),
                    max_power_ma,
                    polling_rate_hz,
                    polling_interval_us,
                    has_isochronous,
                    open_pipes,
                    hub: nested_hub,
                }),
            });
        }

        unsafe { CloseHandle(handle) };

        Some(UsbHub {
            name: if is_root { "Root Hub".to_string() } else { "USB Hub".to_string() },
            is_root,
            port_count,
            ports,
        })
    }

    /// Reads device name, manufacturer, and walks child devnodes to detect
    /// whether this USB device exposes a mouse or keyboard interface (and whether
    /// interface 0 / `MI_00` is a mouse vs. keyboard).
    fn describe_usb_devnode(
        devinst: u32,
        vid: u16,
        pid: u16,
        is_hub: bool,
    ) -> (String, Option<String>, Option<String>, bool, bool, bool, bool) {
        let instance_id = get_devnode_id(devinst);
        let manufacturer = get_devnode_string_prop(devinst, &DEVPKEY_Device_Manufacturer)
            .filter(|m| !m.starts_with('('));
        let mut best_name = get_devnode_string_prop(devinst, &DEVPKEY_Device_FriendlyName)
            .or_else(|| get_devnode_string_prop(devinst, &DEVPKEY_Device_DeviceDesc))
            .unwrap_or_else(|| format!("USB Device ({vid:04X}:{pid:04X})"));

        let mut is_mouse = false;
        let mut is_keyboard = false;
        let mut mi00_is_mouse = false;
        let mut mi00_is_kbd = false;
        let mut better_child_name: Option<String> = None;

        // Do not recurse into a USB hub's children - those are downstream
        // devices plugged into the hub, not interfaces of the hub itself.
        if !is_hub {
            walk_children(devinst, 0, &mut |child| {
                let child_id = get_devnode_id(child).unwrap_or_default().to_ascii_uppercase();
                let on_mi00 = child_id.contains("&MI_00");
                let class = get_devnode_string_prop(child, &DEVPKEY_Device_Class)
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if class == "mouse" {
                    is_mouse = true;
                    if on_mi00 {
                        mi00_is_mouse = true;
                    }
                } else if class == "keyboard" {
                    is_keyboard = true;
                    if on_mi00 {
                        mi00_is_kbd = true;
                    }
                }

                for id in get_devnode_string_list_prop(child, &DEVPKEY_Device_HardwareIds)
                    .into_iter()
                    .chain(get_devnode_string_list_prop(child, &DEVPKEY_Device_CompatibleIds))
                {
                    let u = id.to_ascii_uppercase();
                    if u.contains("HID_DEVICE_SYSTEM_MOUSE") {
                        is_mouse = true;
                        if on_mi00 {
                            mi00_is_mouse = true;
                        }
                    }
                    if u.contains("HID_DEVICE_SYSTEM_KEYBOARD") {
                        is_keyboard = true;
                        if on_mi00 {
                            mi00_is_kbd = true;
                        }
                    }
                }

                // If the parent is generic ("USB Composite Device" / "USB Input Device"),
                // try to pick a more descriptive friendly name from a child interface.
                if better_child_name.is_none() {
                    if let Some(child_name) =
                        get_devnode_string_prop(child, &DEVPKEY_Device_FriendlyName)
                            .or_else(|| get_devnode_string_prop(child, &DEVPKEY_Device_DeviceDesc))
                    {
                        if !is_generic_usb_name(&child_name) {
                            better_child_name = Some(child_name);
                        }
                    }
                }
            });
        }

        if is_generic_usb_name(&best_name) {
            if let Some(better) = better_child_name {
                best_name = better;
            }
        }

        (
            best_name,
            manufacturer,
            instance_id,
            is_mouse,
            is_keyboard,
            mi00_is_mouse,
            mi00_is_kbd,
        )
    }

    fn is_generic_usb_name(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "usb composite device"
                | "usb input device"
                | "hid-compliant device"
                | "hid-compliant mouse"
                | "hid-compliant vendor-defined device"
                | "hid keyboard device"
                | "hid-compliant consumer control device"
                | "hid-compliant system controller"
        )
    }

    fn walk_children(devinst: u32, depth: u32, visit: &mut impl FnMut(u32)) {
        if depth > 4 {
            return;
        }
        let mut child: u32 = 0;
        let cr = unsafe { CM_Get_Child(&mut child, devinst, 0) };
        if cr != CR_SUCCESS || child == 0 {
            return;
        }
        loop {
            visit(child);
            walk_children(child, depth + 1, visit);
            let mut sibling: u32 = 0;
            let cr = unsafe { CM_Get_Sibling(&mut sibling, child, 0) };
            if cr != CR_SUCCESS || sibling == 0 {
                break;
            }
            child = sibling;
        }
    }
}

// ---------------------------------------------------------------------------
// Linux implementation (/sys/bus/usb + /sys/bus/pci)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    pub fn scan_controllers(supported: &SupportedDeviceMap) -> Vec<HostController> {
        let Ok(entries) = fs::read_dir("/sys/bus/usb/devices") else {
            return Vec::new();
        };

        let mut root_hubs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("usb"))
            })
            .collect();
        root_hubs.sort();

        // Group root hubs by their parent PCI host controller (a single xHCI
        // controller on Linux exposes both a USB 2.0 root hub and a USB 3.x root hub).
        let mut by_pci: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for rh in root_hubs {
            let Ok(real) = fs::canonicalize(&rh) else { continue };
            if let Some(pci_dir) = real.parent() {
                by_pci.entry(pci_dir.to_path_buf()).or_default().push(real);
            }
        }

        let mut controllers = Vec::new();
        for (pci_dir, hubs) in by_pci {
            let pci_addr = pci_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string();
            let vendor_id = read_hex_u16(&pci_dir.join("vendor"));
            let device_id = read_hex_u16(&pci_dir.join("device"));
            let (pci_bus, pci_device, pci_function) = parse_linux_pci_addr(&pci_addr);
            let pcie_ancestors = walk_linux_pcie_ancestors(&pci_dir);

            let (routing, routing_reason) = classify_controller(
                vendor_id,
                device_id,
                pci_bus,
                pci_device,
                pci_function,
                &pcie_ancestors,
            );

            // Merge ports across the controller's USB 2.0 + 3.x root hubs.
            let mut hubs = hubs;
            hubs.sort();
            let mut offsets: HashMap<String, u32> = HashMap::new();
            let mut next_offset = 0u32;
            for hub_dir in &hubs {
                let name = hub_dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                offsets.insert(name.to_string(), next_offset);
                next_offset += max_child(hub_dir);
            }
            let mut ports = Vec::new();
            for hub_dir in &hubs {
                let name = hub_dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                let offset = offsets.get(name).copied().unwrap_or(0);
                ports.extend(hub_ports(hub_dir, offset, &offsets, supported));
            }

            let name = format!(
                "{} USB Host Controller ({})",
                pci_vendor_name(vendor_id.unwrap_or(0)),
                pci_addr
            );

            controllers.push(HostController {
                id: pci_addr.clone(),
                name,
                vendor_id,
                device_id,
                pci_bus,
                pci_device,
                pci_function,
                pci_location: Some(pci_addr),
                pcie_ancestors,
                routing,
                routing_reason,
                root_hub: Some(UsbHub {
                    name: "Root Hub".to_string(),
                    is_root: true,
                    port_count: ports.len() as u32,
                    ports,
                }),
                stats: ControllerStats::default(),
            });
        }

        controllers
    }

    fn read_trimmed(path: &Path) -> Option<String> {
        fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    fn read_hex_u16(path: &Path) -> Option<u16> {
        let s = read_trimmed(path)?;
        u16::from_str_radix(s.trim_start_matches("0x"), 16).ok()
    }

    fn parse_linux_pci_addr(addr: &str) -> (Option<u32>, Option<u32>, Option<u32>) {
        // Format: DDDD:BB:DD.F
        let parts: Vec<&str> = addr.split(':').collect();
        if parts.len() < 3 {
            return (None, None, None);
        }
        let bus = u32::from_str_radix(parts[1], 16).ok();
        let mut df = parts[2].split('.');
        let dev = df.next().and_then(|s| u32::from_str_radix(s, 16).ok());
        let func = df.next().and_then(|s| u32::from_str_radix(s, 16).ok());
        (bus, dev, func)
    }

    fn walk_linux_pcie_ancestors(pci_dir: &Path) -> Vec<PcieNode> {
        let mut chain = Vec::new();
        let mut cur = pci_dir.parent();
        while let Some(dir) = cur {
            let Some(name) = dir.file_name().and_then(|n| n.to_str()) else { break };
            if !dir.join("vendor").exists() {
                break;
            }
            let (bus, device, function) = parse_linux_pci_addr(name);
            chain.push(PcieNode {
                name: format!("PCI Bridge {name}"),
                instance_id: name.to_string(),
                vendor_id: read_hex_u16(&dir.join("vendor")),
                device_id: read_hex_u16(&dir.join("device")),
                bus,
                device,
                function,
                location: Some(name.to_string()),
            });
            cur = dir.parent();
        }
        chain.reverse();
        chain
    }

    fn read_usb_speed(dev_dir: &Path) -> UsbSpeed {
        match read_trimmed(&dev_dir.join("speed")).as_deref() {
            Some("1.5") => UsbSpeed::Low,
            Some("12") => UsbSpeed::Full,
            Some("480") => UsbSpeed::High,
            Some("5000") => UsbSpeed::Super,
            Some("10000") | Some("20000") => UsbSpeed::SuperPlus,
            _ => UsbSpeed::Unknown,
        }
    }

    fn max_child(hub_dir: &Path) -> u32 {
        read_trimmed(&hub_dir.join("maxchild")).and_then(|s| s.parse().ok()).unwrap_or(0)
    }

    fn file_name(path: &Path) -> &str {
        path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
    }

    fn sub_dirs(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
            .unwrap_or_default()
    }

    fn port_number_of(dev_dir: &Path) -> Option<u32> {
        file_name(dev_dir).rsplit(['-', '.']).next()?.parse().ok()
    }

    fn port_dir(hub_dir: &Path, port: u32) -> Option<PathBuf> {
        let suffix = format!("-port{port}");
        sub_dirs(hub_dir)
            .into_iter()
            .filter(|i| file_name(i).contains(':'))
            .find_map(|i| sub_dirs(&i).into_iter().find(|p| file_name(p).ends_with(&suffix)))
    }

    fn hub_ports(
        hub_dir: &Path,
        offset: u32,
        root_offsets: &HashMap<String, u32>,
        supported: &SupportedDeviceMap,
    ) -> Vec<UsbPort> {
        let usb3 = matches!(read_usb_speed(hub_dir), UsbSpeed::Super | UsbSpeed::SuperPlus);
        let mut connected: HashMap<u32, (PathBuf, UsbDevice)> = collect_usb_children(hub_dir, supported)
            .into_iter()
            .filter_map(|child| Some((port_number_of(&child.0)?, child)))
            .collect();
        let count = max_child(hub_dir).max(connected.keys().copied().max().unwrap_or(0));
        (1..=count)
            .map(|n| {
                let dir = port_dir(hub_dir, n);
                let user_connectable = dir
                    .as_ref()
                    .and_then(|d| read_trimmed(&d.join("connect_type")))
                    .and_then(|t| match t.as_str() {
                        "hotplug" => Some(true),
                        "hardwired" | "not used" => Some(false),
                        _ => None,
                    });
                let companion_port = dir
                    .as_ref()
                    .and_then(|d| fs::read_link(d.join("peer")).ok())
                    .and_then(|peer| {
                        let (hub, port) = file_name(&peer).split_once("-port")?;
                        Some(root_offsets.get(hub)? + port.parse::<u32>().ok()?)
                    });
                let device = connected.remove(&n);
                UsbPort {
                    port_number: offset + n,
                    is_connected: device.is_some(),
                    speed: device.as_ref().map(|(p, _)| read_usb_speed(p)),
                    user_connectable,
                    physical_location: None,
                    companion_port,
                    supported_usb3: Some(usb3),
                    device: device.map(|(_, d)| d),
                }
            })
            .collect()
    }

    fn inspect_interfaces(dev_dir: &Path, speed: UsbSpeed) -> (bool, bool, bool, bool, Option<u32>) {
        let (mut is_mouse, mut is_keyboard, mut mi00_is_mouse, mut mi00_is_kbd) = (false, false, false, false);
        let mut best_interval_us: Option<u32> = None;
        let mut has_isochronous = false;
        for iface in sub_dirs(dev_dir).into_iter().filter(|i| file_name(i).contains(':')) {
            let class = read_hex_u16(&iface.join("bInterfaceClass"));
            let protocol = read_hex_u16(&iface.join("bInterfaceProtocol"));
            let on_mi00 = read_hex_u16(&iface.join("bInterfaceNumber")) == Some(0);
            if class == Some(0x03) && protocol == Some(0x02) {
                is_mouse = true;
                mi00_is_mouse |= on_mi00;
            }
            if class == Some(0x03) && protocol == Some(0x01) {
                is_keyboard = true;
                mi00_is_kbd |= on_mi00;
            }
            for ep in sub_dirs(&iface).into_iter().filter(|e| file_name(e).starts_with("ep_")) {
                let attributes = read_hex_u16(&ep.join("bmAttributes")).unwrap_or(0) & 0x03;
                let is_in = read_hex_u16(&ep.join("bEndpointAddress")).unwrap_or(0) & 0x80 != 0;
                let interval = read_hex_u16(&ep.join("bInterval")).unwrap_or(0) as u32;
                if attributes == 1 {
                    has_isochronous = true;
                } else if attributes == 3 && is_in && interval > 0 {
                    let us = match speed {
                        UsbSpeed::High | UsbSpeed::Super | UsbSpeed::SuperPlus => {
                            125u32.saturating_mul(1u32 << (interval - 1).min(15))
                        }
                        _ => interval.saturating_mul(1000),
                    };
                    best_interval_us = Some(best_interval_us.map_or(us, |cur| cur.min(us)));
                }
            }
        }
        let is_primary_mouse = (is_mouse && !is_keyboard) || (is_mouse && mi00_is_mouse && !mi00_is_kbd);
        (is_mouse, is_primary_mouse, is_keyboard, has_isochronous, best_interval_us)
    }

    fn collect_usb_children(
        parent_dir: &Path,
        supported: &SupportedDeviceMap,
    ) -> Vec<(PathBuf, UsbDevice)> {
        let Ok(entries) = fs::read_dir(parent_dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.join("idVendor").exists() {
                continue;
            }
            let vid = read_hex_u16(&p.join("idVendor")).unwrap_or(0);
            let pid = read_hex_u16(&p.join("idProduct")).unwrap_or(0);
            let name = read_trimmed(&p.join("product"))
                .unwrap_or_else(|| format!("USB Device ({vid:04X}:{pid:04X})"));
            let manufacturer = read_trimmed(&p.join("manufacturer"));
            let is_hub = read_trimmed(&p.join("bDeviceClass")).as_deref() == Some("09");
            let openmouse_brand = supported.get(&(vid, pid)).cloned();
            let (is_mouse, iface_primary_mouse, is_keyboard, has_isochronous, polling_interval_us) =
                inspect_interfaces(&p, read_usb_speed(&p));
            let lower_name = name.to_ascii_lowercase();
            let is_primary_mouse = !is_hub
                && (iface_primary_mouse
                    || lower_name.contains("mouse")
                    || lower_name.contains("receiver")
                    || lower_name.contains("dongle"));
            let nested = if is_hub {
                let ports = hub_ports(&p, 0, &HashMap::new(), supported);
                Some(Box::new(UsbHub {
                    name: name.clone(),
                    is_root: false,
                    port_count: ports.len() as u32,
                    ports,
                }))
            } else {
                None
            };
            out.push((
                p.clone(),
                UsbDevice {
                    vendor_id: vid,
                    product_id: pid,
                    name,
                    manufacturer,
                    instance_id: p.file_name().and_then(|n| n.to_str()).map(String::from),
                    is_hub,
                    is_mouse,
                    is_primary_mouse,
                    is_keyboard,
                    is_openmouse_supported: openmouse_brand.is_some(),
                    openmouse_brand,
                    usb_version: read_trimmed(&p.join("version")),
                    max_power_ma: read_trimmed(&p.join("bMaxPower"))
                        .and_then(|s| s.trim_end_matches("mA").parse().ok()),
                    polling_rate_hz: polling_interval_us.map(|us| 1_000_000 / us),
                    polling_interval_us,
                    has_isochronous,
                    open_pipes: 0,
                    hub: nested,
                },
            ));
        }
        out
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn bridge(vid: u16, did: u16, bus: u32, dev: u32) -> PcieNode {
        PcieNode {
            name: format!("PCI Bridge {vid:04X}:{did:04X}"),
            instance_id: format!("PCI\\VEN_{vid:04X}&DEV_{did:04X}"),
            vendor_id: Some(vid),
            device_id: Some(did),
            bus: Some(bus),
            device: Some(dev),
            function: Some(0),
            location: None,
        }
    }

    #[test]
    fn classifies_amd_ryzen_cpu_and_promontory_chipset() {
        // Ryzen 5000 CPU integrated xHCI behind 1 internal GPP bridge
        let (src, _) = classify_controller(
            Some(0x1022),
            Some(0x149C),
            Some(0x2D),
            Some(0),
            Some(3),
            &[bridge(0x1022, 0x1484, 0, 8)],
        );
        assert_eq!(src, RoutingSource::Cpu);

        // AMD B550 Promontory19 chipset xHCI
        let (src, _) = classify_controller(
            Some(0x1022),
            Some(0x43EE),
            Some(2),
            Some(0),
            Some(0),
            &[bridge(0x1022, 0x1483, 0, 1)],
        );
        assert_eq!(src, RoutingSource::Chipset);

        // AMD AM5 B650/X670/X870 Promontory21 chipset xHCI
        let (src, _) = classify_controller(
            Some(0x1022),
            Some(0x43F7),
            Some(6),
            Some(0),
            Some(0),
            &[bridge(0x1022, 0x14DB, 0, 2), bridge(0x1022, 0x43F4, 4, 0)],
        );
        assert_eq!(src, RoutingSource::Chipset);

        // AMD X570 chipset xHCI shares CPU-like DID (0x149C) but sits behind X570 Bixby switch (0x57A3/0x57A4)
        let (src, _) = classify_controller(
            Some(0x1022),
            Some(0x149C),
            Some(9),
            Some(0),
            Some(3),
            &[bridge(0x1022, 0x1483, 0, 1), bridge(0x1022, 0x57A4, 3, 8)],
        );
        assert_eq!(src, RoutingSource::Chipset);
    }

    #[test]
    fn classifies_intel_pch_and_cpu_usb4() {
        // Classic Intel Z690/Z790 PCH xHCI at 00:14.0
        let (src, _) = classify_controller(
            Some(0x8086),
            Some(0x7A60),
            Some(0),
            Some(0x14),
            Some(0),
            &[],
        );
        assert_eq!(src, RoutingSource::Chipset);

        // Intel CPU-integrated Thunderbolt / USB4 xHCI at 00:0D.0
        let (src, _) = classify_controller(
            Some(0x8086),
            Some(0xA71E),
            Some(0),
            Some(0x0D),
            Some(0),
            &[],
        );
        assert_eq!(src, RoutingSource::Cpu);
    }

    #[test]
    fn classifies_discrete_controllers_by_parent_bridge() {
        // ASMedia USB4 controller wired directly to an Intel CPU PCIe root port (00:01.0)
        let (src, _) = classify_controller(
            Some(0x1B21),
            Some(0x2426),
            Some(1),
            Some(0),
            Some(0),
            &[bridge(0x8086, 0xA70D, 0, 1)],
        );
        assert_eq!(src, RoutingSource::DiscreteOnCpu);

        // ASMedia controller wired behind an Intel PCH root port (00:1C.0)
        let (src, _) = classify_controller(
            Some(0x1B21),
            Some(0x3242),
            Some(5),
            Some(0),
            Some(0),
            &[bridge(0x8086, 0x7A38, 0, 0x1C)],
        );
        assert_eq!(src, RoutingSource::DiscreteOnChipset);
    }

    #[test]
    fn parses_acpi_pld_panel_locations() {
        let make_pld = |user_visible: bool, panel: u64| -> [u8; 16] {
            let mut buf = [0u8; 16];
            let word1 = (u64::from(user_visible)) | ((panel & 0x07) << 3);
            buf[8..16].copy_from_slice(&word1.to_le_bytes());
            buf
        };

        assert_eq!(parse_acpi_pld(&make_pld(true, 5)), Some(PhysicalLocation::BackPanel));
        assert_eq!(parse_acpi_pld(&make_pld(true, 4)), Some(PhysicalLocation::FrontPanel));
        assert_eq!(parse_acpi_pld(&make_pld(true, 0)), Some(PhysicalLocation::TopPanel));
        assert_eq!(parse_acpi_pld(&make_pld(false, 5)), Some(PhysicalLocation::Internal));
        assert_eq!(parse_acpi_pld(&[0u8; 8]), None);
    }
}
