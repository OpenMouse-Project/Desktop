//! The USB Routing page: an animated CPU-vs-Chipset routing map, click-to-inspect
//! node details, unified mouse health & swap plan, and a concise routing guide.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::*;
use crate::usb_topology::{
    self, ControllerLoad, HostController, MousePlacementAdvice, PlacementGrade, RoutingGuideItem,
    RoutingSource, SupportedDeviceMap, TopologyAdvice, UsbSpeed, UsbTopology,
};

/// Translate a stored UI string when a translation exists (static text
/// built in `usb_topology` or the layout builder), else keep it as-is.
fn tr(text: &str) -> String {
    crate::i18n::lookup(text)
        .map(str::to_string)
        .unwrap_or_else(|| text.to_string())
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum SelectedNode {
    Cpu,
    Controller(String),
    Device {
        controller_id: String,
        port_key: String,
    },
}

#[derive(Default)]
pub(super) struct UsbMapState {
    pub topology: Option<UsbTopology>,
    pub advice: Option<TopologyAdvice>,
    pub scanning: bool,
    pub rescan_pending: bool,
    pub show_empty_ports: bool,
    pub selected: Option<SelectedNode>,
    pub scan_seq: u64,
    /// `(controller_id, port_key)` pairs (`p{root}` or `p{root}-h{child}`) whose
    /// connected device changed on the most recent rescan.
    pub recently_changed: HashSet<(String, String)>,
}

/// Snapshot of `(controller_id, port_key) -> Option<(vid, pid)>` across both
/// root-hub ports and nested external-hub ports for live hotplug diffing.
fn port_signature_map(topo: &UsbTopology) -> HashMap<(String, String), Option<(u16, u16)>> {
    let mut map = HashMap::new();
    for ctrl in &topo.controllers {
        let Some(root) = &ctrl.root_hub else { continue };
        for port in &root.ports {
            let root_key = format!("p{}", port.port_number);
            let sig = port.device.as_ref().map(|d| (d.vendor_id, d.product_id));
            map.insert((ctrl.id.clone(), root_key), sig);
            if let Some(sub_hub) = port.device.as_ref().and_then(|d| d.hub.as_deref()) {
                for cport in &sub_hub.ports {
                    let child_key = format!("p{}-h{}", port.port_number, cport.port_number);
                    let csig = cport.device.as_ref().map(|d| (d.vendor_id, d.product_id));
                    map.insert((ctrl.id.clone(), child_key), csig);
                }
            }
        }
    }
    map
}

// ---------------------------------------------------------------------------
// Visual map layout geometry
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Cols {
    cpu_left: f32,
    cpu_w: f32,
    cpu_right: f32,
    ctrl_left: f32,
    ctrl_w: f32,
    ctrl_right: f32,
    dev_left: f32,
    dev_w: f32,
    hub_child_left: f32,
    hub_child_w: f32,
}

impl Cols {
    fn new(squeeze: f32) -> Self {
        let f = squeeze.clamp(0.0, 1.0);
        let (cpu_left, cpu_w, ctrl_w, dev_w) = (0.01 * f, 0.17 * f, 0.23 * f, 0.43 * f);
        let gaps = 0.99 - cpu_left - cpu_w - ctrl_w - dev_w;
        let ctrl_left = cpu_left + cpu_w + gaps * 7.0 / 15.0;
        let ctrl_right = ctrl_left + ctrl_w;
        let dev_left = 0.99 - dev_w;
        let hub_child_left = dev_left + 0.05 * f;
        Self {
            cpu_left,
            cpu_w,
            cpu_right: cpu_left + cpu_w,
            ctrl_left,
            ctrl_w,
            ctrl_right,
            dev_left,
            dev_w,
            hub_child_left,
            hub_child_w: 0.99 - hub_child_left,
        }
    }
}

const ROW_H: f32 = 50.0;
const ROW_GAP: f32 = 10.0;
const CTRL_BLOCK_GAP: f32 = 28.0;
const CTRL_NODE_H: f32 = 76.0;
const CPU_NODE_H: f32 = 94.0;
const MAP_PAD_Y: f32 = 18.0;

#[derive(Clone)]
struct MapWire {
    x0_frac: f32,
    y0: f32,
    x1_frac: f32,
    y1: f32,
    color: Hsla,
    width: f32,
    pulses: u8,
    reverse_flow: bool,
    highlighted: bool,
    dashed_hint: bool,
}

#[derive(Clone)]
struct MapControllerNode {
    controller_id: String,
    name: String,
    routing: RoutingSource,
    load: ControllerLoad,
    vid_did: String,
    stats_line: String,
    y_center: f32,
    highlighted: bool,
}

#[derive(Clone)]
struct MapDeviceNode {
    controller_id: String,
    port_key: String,
    port_label: String,
    title: String,
    subtitle: String,
    badge: Option<(String, Hsla)>,
    is_hub_child: bool,
    is_empty: bool,
    is_updated: bool,
    is_mouse: bool,
    highlighted: bool,
    accent_color: Hsla,
    y_top: f32,
    openmouse_key: Option<String>,
    inspector_detail: String,
    inspector_explain: String,
}

struct MapLayout {
    cols: Cols,
    total_height: f32,
    cpu_y_center: f32,
    controllers: Vec<MapControllerNode>,
    devices: Vec<MapDeviceNode>,
    wires: Vec<MapWire>,
}

fn cubic_bezier(
    p0: Point<Pixels>,
    p1: Point<Pixels>,
    p2: Point<Pixels>,
    p3: Point<Pixels>,
    t: f32,
) -> Point<Pixels> {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = f32::from(p0.x) * uuu
        + 3.0 * f32::from(p1.x) * uu * t
        + 3.0 * f32::from(p2.x) * u * tt
        + f32::from(p3.x) * ttt;
    let y = f32::from(p0.y) * uuu
        + 3.0 * f32::from(p1.y) * uu * t
        + 3.0 * f32::from(p2.y) * u * tt
        + f32::from(p3.y) * ttt;
    point(px(x), px(y))
}

fn pulses_for_device(polling_hz: Option<u32>, is_isoch: bool, is_mouse: bool) -> u8 {
    if let Some(hz) = polling_hz {
        if hz >= 4000 {
            return 3;
        }
        if hz >= 1000 {
            return 2;
        }
    }
    if is_isoch || is_mouse {
        2
    } else {
        1
    }
}

impl AppView {
    /// Scans USB & PCIe topology off the UI thread and updates `self.usb_map`.
    pub(super) fn scan_usb_topology(&mut self, cx: &mut Context<Self>) {
        if self.usb_map.scanning {
            self.usb_map.rescan_pending = true;
            return;
        }
        self.usb_map.scanning = true;
        self.usb_map.rescan_pending = false;
        cx.notify();

        let mut supported: SupportedDeviceMap = HashMap::new();
        for tile in &self.devices.tiles {
            if let Some((v_hex, p_hex)) = tile.key.split_once(':') {
                if let (Ok(vid), Ok(pid)) = (
                    u16::from_str_radix(v_hex, 16),
                    u16::from_str_radix(p_hex, 16),
                ) {
                    let brand = if tile.display_brand.is_empty() {
                        tile.brand.clone()
                    } else {
                        tile.display_brand.clone()
                    };
                    supported.insert((vid, pid), brand);
                }
            }
        }

        let prev_sigs = self.usb_map.topology.as_ref().map(port_signature_map);
        // Advice text is baked in the language active when `analyze` runs.
        let scan_language = crate::i18n::language();

        cx.spawn(async move |view, cx| {
            let (topo, advice) = cx
                .background_executor()
                .spawn(async move {
                    let topo = usb_topology::scan(&supported);
                    let advice = usb_topology::analyze(&topo);
                    (topo, advice)
                })
                .await;

            let mut changed = HashSet::new();
            if let Some(prev) = prev_sigs {
                let next = port_signature_map(&topo);
                for (key, next_sig) in &next {
                    if prev.get(key) != Some(next_sig) {
                        changed.insert(key.clone());
                    }
                }
            }

            let _ = view.update(cx, |v: &mut Self, cx| {
                // The language may have switched while scanning; rebuild
                // the advice from the fresh topology instead of restoring
                // text baked in the previous language.
                let advice = if crate::i18n::language() == scan_language {
                    advice
                } else {
                    usb_topology::analyze(&topo)
                };
                v.usb_map.topology = Some(topo);
                v.usb_map.advice = Some(advice);
                v.usb_map.recently_changed = changed;
                v.usb_map.scan_seq = v.usb_map.scan_seq.wrapping_add(1);
                v.usb_map.scanning = false;
                if v.usb_map.rescan_pending {
                    v.scan_usb_topology(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Triggers an initial scan if no topology snapshot has been taken yet.
    pub(super) fn ensure_usb_topology(&mut self, cx: &mut Context<Self>) {
        if self.usb_map.topology.is_none() && !self.usb_map.scanning {
            self.scan_usb_topology(cx);
        }
    }

    fn build_map_layout(
        &self,
        topo: &UsbTopology,
        advice: &TopologyAdvice,
        accent: Hsla,
        muted: Hsla,
        squeeze: f32,
    ) -> MapLayout {
        let cols = Cols::new(squeeze);
        let green = hsla(142.0 / 360.0, 0.72, 0.45, 1.0);
        let amber = hsla(38.0 / 360.0, 0.92, 0.50, 1.0);
        let red = hsla(0.0, 0.80, 0.56, 1.0);
        let blue = hsla(212.0 / 360.0, 0.82, 0.58, 1.0);

        let mouse_grade_by_id: HashMap<(u16, u16), PlacementGrade> = advice
            .mice
            .iter()
            .map(|m| ((m.vendor_id, m.product_id), m.grade))
            .collect();

        let best_open_ports: HashSet<(String, u32)> = advice
            .recommended_ports
            .iter()
            .take(1)
            .map(|p| (p.controller_id.clone(), p.port_number))
            .collect();

        let mut controllers = Vec::new();
        let mut devices = Vec::new();
        let mut wires = Vec::new();
        let mut cursor_y = MAP_PAD_Y;

        for ctrl in &topo.controllers {
            let block_start_y = cursor_y;
            let ctrl_selected = matches!(&self.usb_map.selected, Some(SelectedNode::Cpu))
                || matches!(
                    &self.usb_map.selected,
                    Some(SelectedNode::Controller(id)) if id == &ctrl.id
                )
                || matches!(
                    &self.usb_map.selected,
                    Some(SelectedNode::Device { controller_id, .. }) if controller_id == &ctrl.id
                );

            let ctrl_color = if ctrl.routing.is_cpu_side() { green } else { blue };
            let mut ctrl_dev_indices: Vec<(usize, bool, Option<usize>)> = Vec::new();

            if let Some(root) = &ctrl.root_hub {
                for port in &root.ports {
                    let port_key = format!("p{}", port.port_number);
                    let is_updated = self
                        .usb_map
                        .recently_changed
                        .contains(&(ctrl.id.clone(), port_key.clone()));
                    let is_best_open = best_open_ports.contains(&(ctrl.id.clone(), port.port_number));
                    let panel_loc = port.physical_location.map(|l| l.label());

                    if !port.is_connected {
                        if !self.usb_map.show_empty_ports && !is_updated && !is_best_open {
                            continue;
                        }
                        let selected = matches!(
                            &self.usb_map.selected,
                            Some(SelectedNode::Device { controller_id, port_key: pk })
                                if controller_id == &ctrl.id && pk == &port_key
                        );
                        let is_internal = port.user_connectable == Some(false);
                        let port_label = match port.companion_port {
                            Some(c) => format!("P{}/{}", port.port_number, c),
                            None => format!("P{}", port.port_number),
                        };
                        let subtitle = if is_best_open {
                            crate::i18n::tf(
                                "Open {routing} port · 0 hub hops",
                                &[("routing", tr(ctrl.routing.label()).as_str())],
                            )
                        } else if is_internal {
                            crate::i18n::t("Internal header").to_string()
                        } else if port.supported_usb3 == Some(true) {
                            crate::i18n::t("Open USB 3.x port").to_string()
                        } else {
                            crate::i18n::t("Open USB 2.0 port").to_string()
                        };
                        let badge = if is_updated {
                            Some(("Updated".to_string(), green))
                        } else if is_best_open {
                            Some(("Best Open".to_string(), green))
                        } else {
                            None
                        };
                        let idx = devices.len();
                        devices.push(MapDeviceNode {
                            controller_id: ctrl.id.clone(),
                            port_key,
                            port_label,
                            title: if is_best_open {
                                crate::i18n::t("Open Port").to_string()
                            } else {
                                crate::i18n::t("Empty Port").to_string()
                            },
                            subtitle,
                            badge,
                            is_hub_child: false,
                            is_empty: true,
                            is_updated,
                            is_mouse: false,
                            highlighted: selected || is_updated || is_best_open,
                            accent_color: if is_best_open || is_updated { green } else { muted },
                            y_top: cursor_y,
                            openmouse_key: None,
                            inspector_detail: crate::i18n::tf(
                                "Port {port} on {controller} ({routing}) · open root-hub port",
                                &[
                                    ("port", &port.port_number.to_string()),
                                    ("controller", &ctrl.name),
                                    ("routing", tr(ctrl.routing.label()).as_str()),
                                ],
                            ),
                            inspector_explain: if is_best_open {
                                "Open direct motherboard port with zero hub hops. Great slot to plug your mouse or wireless receiver into.".to_string()
                            } else if is_internal {
                                "Internal motherboard USB header (front panel, RGB controller, or internal Bluetooth).".to_string()
                            } else {
                                "Empty USB port. Plug any device into a physical port on your PC to see which slot lights up here.".to_string()
                            },
                        });
                        ctrl_dev_indices.push((idx, false, None));
                        cursor_y += ROW_H + ROW_GAP;
                        continue;
                    }

                    let Some(dev) = &port.device else { continue };
                    let dev_selected = matches!(
                        &self.usb_map.selected,
                        Some(SelectedNode::Device { controller_id, port_key: pk })
                            if controller_id == &ctrl.id && pk == &port_key
                    );

                    // Keep badges minimal and plain-English so mice stand out immediately.
                    let (dev_color, badge) = if is_updated {
                        (green, Some(("Updated".to_string(), green)))
                    } else if dev.is_primary_mouse {
                        let grade = mouse_grade_by_id
                            .get(&(dev.vendor_id, dev.product_id))
                            .copied()
                            .unwrap_or(PlacementGrade::Good);
                        let c = match grade {
                            PlacementGrade::Optimal => green,
                            PlacementGrade::Good => accent,
                            PlacementGrade::Suboptimal => amber,
                            PlacementGrade::Warning => red,
                        };
                        (c, Some((crate::i18n::tf(
                            "Mouse · {grade}",
                            &[("grade", tr(grade.label()).as_str())],
                        ), c)))
                    } else if dev.is_hub {
                        (amber, Some(("Hub".to_string(), amber)))
                    } else if dev.has_isochronous {
                        (amber, Some(("Audio / Stream".to_string(), amber)))
                    } else {
                        (muted, None)
                    };

                    let mut sub_parts = Vec::new();
                    if let Some(loc) = panel_loc {
                        sub_parts.push(tr(loc));
                    }
                    if let Some(s) = port.speed {
                        sub_parts.push(
                            match s {
                                UsbSpeed::Low => "1.5 Mbps",
                                UsbSpeed::Full => "12 Mbps",
                                UsbSpeed::High => "480 Mbps",
                                UsbSpeed::Super => "5 Gbps",
                                UsbSpeed::SuperPlus => "10+ Gbps",
                                UsbSpeed::Unknown => "USB",
                            }
                            .to_string(),
                        );
                    }
                    if let Some(hz) = dev.polling_rate_hz {
                        sub_parts.push(format!("{hz} Hz"));
                    }
                    if let Some(ma) = dev.max_power_ma {
                        sub_parts.push(format!("{ma} mA"));
                    }

                    let loc_suffix = panel_loc
                        .map(|l| format!(" · {}", tr(l)))
                        .unwrap_or_default();
                    let inspector_detail = crate::i18n::tf(
                        "{name} ({vid_pid}) · Root Port {port}{loc} · {routing} · {speed}",
                        &[
                            ("name", &dev.name),
                            (
                                "vid_pid",
                                &format!("{:04X}:{:04X}", dev.vendor_id, dev.product_id),
                            ),
                            ("port", &port.port_number.to_string()),
                            ("loc", &loc_suffix),
                            ("routing", tr(ctrl.routing.label()).as_str()),
                            (
                                "speed",
                                tr(port
                                    .speed
                                    .map(UsbSpeed::short_label)
                                    .unwrap_or("Unknown speed"))
                                .as_str(),
                            ),
                        ],
                    );
                    let inspector_explain = if dev.has_isochronous {
                        "Audio / Stream (Isochronous): Reserves guaranteed timed USB bandwidth slices for real-time audio, mic, webcam, or Bluetooth voice. Keeping it on a Chipset port instead of your CPU controller helps prevent mouse polling jitter.".to_string()
                    } else if dev.is_primary_mouse && ctrl.routing.is_cpu_side() {
                        "CPU Direct Mouse (0 Chipset Hops): Mouse reports travel straight into the CPU's built-in USB controller with no hub or chipset hops, giving the lowest latency on your PC.".to_string()
                    } else if dev.is_primary_mouse {
                        "Chipset Direct Mouse: Plugged directly into the motherboard (no external hub), routed through the Chipset uplink. Fine for 1KHz; moving to a CPU Direct port is ideal for 4K/8KHz.".to_string()
                    } else if dev.is_hub {
                        "External USB Hub (+1 Hop): Devices plugged into this hub share one upstream cable and pass through an extra hub chip. Fine for keyboards and accessories, but avoid plugging 4K/8KHz mice here.".to_string()
                    } else {
                        "Standard USB device. Moving non-mouse accessories to Chipset ports frees up CPU Direct ports for your mice.".to_string()
                    };

                    let om_key = dev
                        .is_openmouse_supported
                        .then(|| format!("{:04x}:{:04x}", dev.vendor_id, dev.product_id));

                    let hub_node_idx = devices.len();
                    devices.push(MapDeviceNode {
                        controller_id: ctrl.id.clone(),
                        port_key,
                        port_label: format!("P{}", port.port_number),
                        title: dev.name.clone(),
                        subtitle: sub_parts.join(" · "),
                        badge,
                        is_hub_child: false,
                        is_empty: false,
                        is_updated,
                        is_mouse: dev.is_primary_mouse,
                        highlighted: dev_selected || is_updated,
                        accent_color: dev_color,
                        y_top: cursor_y,
                        openmouse_key: om_key,
                        inspector_detail,
                        inspector_explain,
                    });
                    ctrl_dev_indices.push((hub_node_idx, false, None));
                    cursor_y += ROW_H + ROW_GAP;

                    if let Some(sub_hub) = &dev.hub {
                        for child_port in &sub_hub.ports {
                            let Some(cdev) = &child_port.device else { continue };
                            let child_key =
                                format!("p{}-h{}", port.port_number, child_port.port_number);
                            let child_updated = self
                                .usb_map
                                .recently_changed
                                .contains(&(ctrl.id.clone(), child_key.clone()));
                            let child_selected = matches!(
                                &self.usb_map.selected,
                                Some(SelectedNode::Device { controller_id, port_key: pk })
                                    if controller_id == &ctrl.id && pk == &child_key
                            );
                            let (c_color, c_badge) = if child_updated {
                                (green, Some(("Updated".to_string(), green)))
                            } else if cdev.is_primary_mouse {
                                (red, Some(("Mouse · Hub Hop".to_string(), red)))
                            } else {
                                (muted, None)
                            };
                            let mut c_sub = Vec::new();
                            if let Some(hz) = cdev.polling_rate_hz {
                                c_sub.push(format!("{hz} Hz"));
                            }
                            if let Some(ma) = cdev.max_power_ma {
                                c_sub.push(format!("{ma} mA"));
                            }
                            c_sub.push(crate::i18n::t("External hub (+1 hop)").to_string());

                            let c_om_key = cdev
                                .is_openmouse_supported
                                .then(|| format!("{:04x}:{:04x}", cdev.vendor_id, cdev.product_id));

                            let child_idx = devices.len();
                            devices.push(MapDeviceNode {
                                controller_id: ctrl.id.clone(),
                                port_key: child_key,
                                port_label: format!("H{}", child_port.port_number),
                                title: cdev.name.clone(),
                                subtitle: c_sub.join(" · "),
                                badge: c_badge,
                                is_hub_child: true,
                                is_empty: false,
                                is_updated: child_updated,
                                is_mouse: cdev.is_primary_mouse,
                                highlighted: child_selected || child_updated,
                                accent_color: c_color,
                                y_top: cursor_y,
                                openmouse_key: c_om_key,
                                inspector_detail: crate::i18n::tf(
                                    "{name} ({vid_pid}) · Root Port {root_port} -> Hub Port {hub_port} · {routing}",
                                    &[
                                        ("name", &cdev.name),
                                        (
                                            "vid_pid",
                                            &format!(
                                                "{:04X}:{:04X}",
                                                cdev.vendor_id, cdev.product_id
                                            ),
                                        ),
                                        ("root_port", &port.port_number.to_string()),
                                        ("hub_port", &child_port.port_number.to_string()),
                                        ("routing", tr(ctrl.routing.label()).as_str()),
                                    ],
                                ),
                                inspector_explain: if cdev.is_primary_mouse {
                                    "Hub Hop Warning: This mouse/receiver is plugged into an external USB hub instead of directly into the motherboard. Plug it directly into a rear motherboard port for lowest latency and cleanest polling.".to_string()
                                } else {
                                    "Connected through an external USB hub (+1 hop). Totally fine for keyboards and general accessories.".to_string()
                                },
                            });
                            ctrl_dev_indices.push((child_idx, true, Some(hub_node_idx)));
                            cursor_y += ROW_H + ROW_GAP;
                        }
                    }
                }
            }

            let block_end_y = (cursor_y - ROW_GAP).max(block_start_y + CTRL_NODE_H);
            let ctrl_y_center = (block_start_y + block_end_y) * 0.5;
            cursor_y = block_end_y + CTRL_BLOCK_GAP;

            let vid_did = match (ctrl.vendor_id, ctrl.device_id) {
                (Some(v), Some(d)) => format!("{v:04X}:{d:04X}"),
                _ => "PCI".to_string(),
            };

            let short_name = if ctrl.routing.is_cpu_side() {
                crate::i18n::t("CPU Integrated xHCI").to_string()
            } else if ctrl.routing == RoutingSource::Chipset {
                crate::i18n::t("Chipset (PCH) xHCI").to_string()
            } else {
                tr(ctrl.routing.label())
            };

            controllers.push(MapControllerNode {
                controller_id: ctrl.id.clone(),
                name: short_name,
                routing: ctrl.routing,
                load: ctrl.stats.load_level,
                vid_did,
                stats_line: crate::i18n::tf(
                    "{devices} devices · {open} open · {ma} mA",
                    &[
                        ("devices", &ctrl.stats.connected_device_count.to_string()),
                        ("open", &ctrl.stats.open_user_ports.to_string()),
                        ("ma", &ctrl.stats.total_power_ma.to_string()),
                    ],
                ),
                y_center: ctrl_y_center,
                highlighted: ctrl_selected,
            });

            for (dev_idx, is_hub_child, parent_hub_idx) in ctrl_dev_indices {
                let dnode = &devices[dev_idx];
                let dev_y = dnode.y_top + ROW_H * 0.5;
                let any_highlight = ctrl_selected || dnode.highlighted;

                if is_hub_child {
                    if let Some(h_idx) = parent_hub_idx {
                        let hub_y = devices[h_idx].y_top + ROW_H * 0.5;
                        wires.push(MapWire {
                            x0_frac: cols.dev_left + (cols.hub_child_left - cols.dev_left) * 0.4,
                            y0: hub_y + ROW_H * 0.5,
                            x1_frac: cols.hub_child_left,
                            y1: dev_y,
                            color: dnode.accent_color,
                            width: if dnode.is_mouse { 2.2 } else { 1.4 },
                            pulses: if dnode.is_mouse { 3 } else { 1 },
                            reverse_flow: true,
                            highlighted: any_highlight || dnode.is_mouse,
                            dashed_hint: false,
                        });
                    }
                } else {
                    let wire_color = if dnode.is_empty || dnode.is_mouse {
                        dnode.accent_color
                    } else {
                        ctrl_color
                    };
                    let pulses = if dnode.is_empty {
                        0
                    } else {
                        let (hz, isoch) = find_root_port_stats(ctrl, &dnode.port_key);
                        pulses_for_device(hz, isoch, dnode.is_mouse)
                    };
                    wires.push(MapWire {
                        x0_frac: cols.ctrl_right,
                        y0: ctrl_y_center,
                        x1_frac: cols.dev_left,
                        y1: dev_y,
                        color: wire_color,
                        width: if dnode.is_mouse { 2.4 } else { 1.5 },
                        pulses,
                        reverse_flow: true,
                        highlighted: any_highlight || dnode.is_mouse,
                        dashed_hint: dnode.is_empty,
                    });
                }
            }
        }

        let total_height = (cursor_y - CTRL_BLOCK_GAP + MAP_PAD_Y).max(CPU_NODE_H + MAP_PAD_Y * 2.0);
        let cpu_y_center = total_height * 0.5;

        for cnode in &controllers {
            let is_cpu = cnode.routing.is_cpu_side();
            wires.push(MapWire {
                x0_frac: cols.cpu_right,
                y0: cpu_y_center,
                x1_frac: cols.ctrl_left,
                y1: cnode.y_center,
                color: if is_cpu { green } else { blue },
                width: if is_cpu { 2.8 } else { 2.2 },
                pulses: if is_cpu { 3 } else { 2 },
                reverse_flow: true,
                highlighted: cnode.highlighted || is_cpu,
                dashed_hint: !is_cpu,
            });
        }

        MapLayout {
            cols,
            total_height,
            cpu_y_center,
            controllers,
            devices,
            wires,
        }
    }

    pub(super) fn render_usb_map(&self, view_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let sidebar = self.sidebar_width();
        let squeeze = 1120.0 / (view_width - sidebar - 2.0 * PAGE_PAD).max(1.0);
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;

        let header = h_flex()
            .w_full()
            .justify_between()
            .items_end()
            .flex_wrap()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(crate::i18n::t("USB Routing")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(crate::i18n::t("Plug mice directly into CPU-wired ports for the lowest latency and cleanest 4K/8KHz polling.")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        segmented(cx).child(self.chip(
                            "usb-toggle-empty".to_string(),
                            if self.usb_map.show_empty_ports {
                                "All ports".to_string()
                            } else {
                                "Active ports".to_string()
                            },
                            self.usb_map.show_empty_ports,
                            cx,
                            |this, cx| {
                                this.usb_map.show_empty_ports = !this.usb_map.show_empty_ports;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        Button::new("usb-copy-report")
                            .compact()
                            .icon(IconName::Copy)
                            .label(crate::i18n::t("Copy report"))
                            .disabled(self.usb_map.topology.is_none() || self.usb_map.advice.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let (Some(topo), Some(advice)) =
                                    (&this.usb_map.topology, &this.usb_map.advice)
                                {
                                    let report = usb_topology::format_report(topo, advice);
                                    cx.write_to_clipboard(ClipboardItem::new_string(report));
                                    this.show_toast(
                                        "USB routing report copied to clipboard.",
                                        false,
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        Button::new("usb-rescan")
                            .compact()
                            .label(crate::i18n::t(if self.usb_map.scanning {
                                "Scanning…"
                            } else {
                                "Rescan"
                            }))
                            .disabled(self.usb_map.scanning)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scan_usb_topology(cx);
                            })),
                    ),
            );

        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .gap_5()
            .pb_8()
            .child(header);

        let (Some(topo), Some(advice)) = (&self.usb_map.topology, &self.usb_map.advice) else {
            body = body.child(
                panel(cx).py_8().items_center().child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(crate::i18n::t(if self.usb_map.scanning {
                            "Mapping USB controllers and PCIe routing…"
                        } else {
                            "Click Rescan to map your USB ports."
                        })),
                ),
            );
            return div()
                .id("usb-map-scroll")
                .size_full()
                .overflow_y_scrollbar()
                .p(px(PAGE_PAD))
                .child(body)
                .into_any_element();
        };

        // 1. Hero: Animated Interactive Routing Map
        body = body.child(self.render_visual_map_panel(topo, advice, squeeze, cx));

        // 2. Unified Summary: Mouse Health + Swap Plan + Power Saving check
        body = body.child(self.render_summary_panel(topo, advice, cx));

        // 3. Compact Quick Guide
        body = body.child(self.render_reasoning_section(&advice.reasoning, cx));

        div()
            .id("usb-map-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .p(px(PAGE_PAD))
            .child(body)
            .into_any_element()
    }

    fn render_visual_map_panel(
        &self,
        topo: &UsbTopology,
        advice: &TopologyAdvice,
        squeeze: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let card_bg = cx.theme().sidebar;
        let green = hsla(142.0 / 360.0, 0.72, 0.45, 1.0);
        let blue = hsla(212.0 / 360.0, 0.82, 0.58, 1.0);
        let red = hsla(0.0, 0.80, 0.56, 1.0);

        let layout = self.build_map_layout(topo, advice, accent, muted, squeeze);
        let cols = layout.cols;
        let map_h = layout.total_height;
        let wires = std::sync::Arc::new(layout.wires);
        let scan_seq = self.usb_map.scan_seq;
        let has_selection = self.usb_map.selected.is_some();
        let grid_dot_color = Hsla { a: 0.11, ..fg };

        let wire_layer = div()
            .absolute()
            .inset_0()
            .with_animation(
                format!("usb-map-flow-{scan_seq}"),
                Animation::new(Duration::from_millis(2200)).repeat(),
                move |el, delta| {
                    let wires = wires.clone();
                    el.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let ox = f32::from(bounds.origin.x);
                                let oy = f32::from(bounds.origin.y);
                                let w = f32::from(bounds.size.width);
                                let h = f32::from(bounds.size.height);

                                // Subtle schematic dot-grid
                                let step = 26.0_f32;
                                let mut gy = 13.0_f32;
                                while gy < h {
                                    let mut gx = 13.0_f32;
                                    while gx < w {
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(px(ox + gx), px(oy + gy)),
                                                size(px(1.5), px(1.5)),
                                            ),
                                            grid_dot_color,
                                        ));
                                        gx += step;
                                    }
                                    gy += step;
                                }

                                for wire in wires.iter() {
                                    let p0 = point(px(ox + w * wire.x0_frac), px(oy + wire.y0));
                                    let p3 = point(px(ox + w * wire.x1_frac), px(oy + wire.y1));
                                    let dx = (f32::from(p3.x) - f32::from(p0.x)).abs() * 0.48;
                                    let p1 = point(px(f32::from(p0.x) + dx), p0.y);
                                    let p2 = point(px(f32::from(p3.x) - dx), p3.y);
                                    let dimmed = has_selection && !wire.highlighted;

                                    if wire.highlighted && !dimmed {
                                        let mut glow = PathBuilder::stroke(px(wire.width + 5.5));
                                        glow.move_to(p0);
                                        for s in 1..=20 {
                                            let t = s as f32 / 20.0;
                                            glow.line_to(cubic_bezier(p0, p1, p2, p3, t));
                                        }
                                        if let Ok(path) = glow.build() {
                                            window.paint_path(
                                                path,
                                                Hsla { a: 0.14, ..wire.color },
                                            );
                                        }
                                    }

                                    let core_alpha = if dimmed {
                                        0.12
                                    } else if wire.dashed_hint {
                                        0.38
                                    } else if wire.highlighted {
                                        0.85
                                    } else {
                                        0.34
                                    };
                                    let mut path = PathBuilder::stroke(px(wire.width));
                                    path.move_to(p0);
                                    for s in 1..=20 {
                                        let t = s as f32 / 20.0;
                                        path.line_to(cubic_bezier(p0, p1, p2, p3, t));
                                    }
                                    if let Ok(path) = path.build() {
                                        window.paint_path(
                                            path,
                                            Hsla { a: core_alpha, ..wire.color },
                                        );
                                    }

                                    let pin_alpha = if dimmed { 0.16 } else { 0.72 };
                                    for pin in [p0, p3] {
                                        let r = px(4.5);
                                        window.paint_quad(
                                            fill(
                                                Bounds::new(
                                                    point(pin.x - r * 0.5, pin.y - r * 0.5),
                                                    size(r, r),
                                                ),
                                                Hsla { a: pin_alpha, ..wire.color },
                                            )
                                            .corner_radii(px(3.0)),
                                        );
                                    }

                                    if wire.pulses > 0 && !dimmed {
                                        let count = wire.pulses as usize;
                                        let tail_dir: f32 = if wire.reverse_flow { 1.0 } else { -1.0 };
                                        for i in 0..count {
                                            let phase = (delta + i as f32 / count as f32) % 1.0;
                                            let head_t = if wire.reverse_flow {
                                                1.0 - phase
                                            } else {
                                                phase
                                            };

                                            for tail_idx in (1..=4).rev() {
                                                let tt = head_t + tail_dir * (tail_idx as f32 * 0.022);
                                                if !(0.0..=1.0).contains(&tt) {
                                                    continue;
                                                }
                                                let pos = cubic_bezier(p0, p1, p2, p3, tt);
                                                let sz = px(4.4 - tail_idx as f32 * 0.7);
                                                let a = 0.50 - tail_idx as f32 * 0.10;
                                                window.paint_quad(
                                                    fill(
                                                        Bounds::new(
                                                            point(pos.x - sz * 0.5, pos.y - sz * 0.5),
                                                            size(sz, sz),
                                                        ),
                                                        Hsla { a, ..wire.color },
                                                    )
                                                    .corner_radii(px(3.0)),
                                                );
                                            }

                                            let pos = cubic_bezier(p0, p1, p2, p3, head_t);
                                            let halo = px(10.0);
                                            let dot = px(4.8);
                                            window.paint_quad(
                                                fill(
                                                    Bounds::new(
                                                        point(pos.x - halo * 0.5, pos.y - halo * 0.5),
                                                        size(halo, halo),
                                                    ),
                                                    Hsla { a: 0.26, ..wire.color },
                                                )
                                                .corner_radii(px(5.0)),
                                            );
                                            window.paint_quad(
                                                fill(
                                                    Bounds::new(
                                                        point(pos.x - dot * 0.5, pos.y - dot * 0.5),
                                                        size(dot, dot),
                                                    ),
                                                    Hsla { a: 0.98, ..wire.color },
                                                )
                                                .corner_radii(px(3.0)),
                                            );
                                        }
                                    }
                                }
                            },
                        )
                        .size_full(),
                    )
                },
            );

        let cpu_selected = matches!(self.usb_map.selected, Some(SelectedNode::Cpu));
        let cpu_label = topo
            .cpu_name
            .as_deref()
            .unwrap_or("System CPU")
            .replace(" 6-Core Processor", "")
            .replace(" 8-Core Processor", "")
            .replace(" 12-Core Processor", "")
            .replace(" 16-Core Processor", "");

        let cpu_node = div()
            .id("map-node-cpu")
            .cursor_pointer()
            .absolute()
            .left(relative(cols.cpu_left))
            .w(relative(cols.cpu_w))
            .top(px(layout.cpu_y_center - CPU_NODE_H * 0.5))
            .h(px(CPU_NODE_H))
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(if cpu_selected {
                green
            } else {
                Hsla { a: 0.60, ..green }
            })
            .bg(Hsla { a: 0.94, ..card_bg })
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .on_click(cx.listener(|this, _, _, cx| {
                this.usb_map.selected = if matches!(this.usb_map.selected, Some(SelectedNode::Cpu)) {
                    None
                } else {
                    Some(SelectedNode::Cpu)
                };
                cx.notify();
            }))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::Cpu).size(px(14.)).text_color(green))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(green)
                                    .child(crate::i18n::t("CPU")),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .whitespace_nowrap()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(Hsla { a: 0.80, ..green })
                            .with_animation(
                                format!("cpu-ascii-wave-{scan_seq}"),
                                Animation::new(Duration::from_millis(900)).repeat(),
                                |el, delta| {
                                    const FRAMES: [&str; 4] = ["[..<]", "[.<.]", "[<..]", "[<<.]"];
                                    let idx = ((delta * 4.0) as usize).min(3);
                                    el.child(FRAMES[idx])
                                },
                            ),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(tr(&cpu_label)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(crate::i18n::t("PCIe Root")),
            );

        let mut ctrl_nodes = Vec::new();
        for (i, cnode) in layout.controllers.iter().enumerate() {
            let cid = cnode.controller_id.clone();
            let c_color = if cnode.routing.is_cpu_side() { green } else { blue };
            let is_sel =
                matches!(&self.usb_map.selected, Some(SelectedNode::Controller(id)) if id == &cid);
            ctrl_nodes.push(
                div()
                    .id(SharedString::from(format!("map-ctrl-{i}")))
                    .cursor_pointer()
                    .absolute()
                    .left(relative(cols.ctrl_left))
                    .w(relative(cols.ctrl_w))
                    .top(px(cnode.y_center - CTRL_NODE_H * 0.5))
                    .h(px(CTRL_NODE_H))
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .border_1()
                    .border_color(if is_sel {
                        c_color
                    } else {
                        Hsla { a: 0.50, ..c_color }
                    })
                    .bg(Hsla { a: 0.94, ..card_bg })
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap_1()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.usb_map.selected = match &this.usb_map.selected {
                            Some(SelectedNode::Controller(cur)) if cur == &cid => None,
                            _ => Some(SelectedNode::Controller(cid.clone())),
                        };
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c_color)
                                    .child(tr(cnode.routing.label())),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_color(muted)
                                    .child(cnode.vid_did.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(cnode.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!(
                                        "{} · {}",
                                        cnode.stats_line,
                                        tr(cnode.load.label())
                                    )),
                    ),
            );
        }

        let mut dev_nodes = Vec::new();
        for (i, dnode) in layout.devices.iter().enumerate() {
            let cid = dnode.controller_id.clone();
            let pk = dnode.port_key.clone();
            let left_frac = if dnode.is_hub_child {
                cols.hub_child_left
            } else {
                cols.dev_left
            };
            let w_frac = if dnode.is_hub_child {
                cols.hub_child_w
            } else {
                cols.dev_w
            };
            let is_sel = matches!(
                &self.usb_map.selected,
                Some(SelectedNode::Device { controller_id, port_key })
                    if controller_id == &cid && port_key == &pk
            );

            let node_border = if is_sel || dnode.is_updated {
                dnode.accent_color
            } else if dnode.is_mouse {
                Hsla { a: 0.65, ..dnode.accent_color }
            } else {
                Hsla { a: 0.38, ..border }
            };

            dev_nodes.push(
                div()
                    .id(SharedString::from(format!("map-dev-{i}")))
                    .cursor_pointer()
                    .absolute()
                    .left(relative(left_frac))
                    .w(relative(w_frac))
                    .top(px(dnode.y_top))
                    .h(px(ROW_H))
                    .px_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(node_border)
                    .bg(if dnode.is_mouse || is_sel {
                        Hsla { a: 0.95, ..card_bg }
                    } else {
                        Hsla { a: 0.86, ..card_bg }
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.usb_map.selected = match &this.usb_map.selected {
                            Some(SelectedNode::Device { controller_id, port_key })
                                if controller_id == &cid && port_key == &pk =>
                            {
                                None
                            }
                            _ => Some(SelectedNode::Device {
                                controller_id: cid.clone(),
                                port_key: pk.clone(),
                            }),
                        };
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex_none()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(Hsla { a: 0.14, ..dnode.accent_color })
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(dnode.port_label.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(if dnode.is_mouse {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(if dnode.is_empty { muted } else { fg })
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(tr(&dnode.title)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(tr(&dnode.subtitle)),
                                    ),
                            ),
                    )
                    .children(
                        dnode
                            .badge
                            .as_ref()
                            .map(|(text, col)| accent_badge(text.clone(), *col, fg)),
                    ),
            );
        }

        let mut uplink_badges = Vec::new();
        let mid_x_frac = (cols.cpu_right + cols.ctrl_left) * 0.5;
        for cnode in &layout.controllers {
            if matches!(
                cnode.routing,
                RoutingSource::Chipset | RoutingSource::DiscreteOnChipset
            ) {
                let mid_y = (layout.cpu_y_center + cnode.y_center) * 0.5;
                uplink_badges.push(
                    div()
                        .absolute()
                        .left(relative(mid_x_frac - 0.028))
                        .top(px(mid_y - 11.0))
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .border_color(Hsla { a: 0.50, ..blue })
                        .bg(Hsla { a: 0.94, ..card_bg })
                        .text_xs()
                        .whitespace_nowrap()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(blue)
                        .child("PCH"),
                );
            }
        }

        let (inspector_text, inspector_explain, inspector_open_key): (
            Option<String>,
            Option<String>,
            Option<String>,
        ) = match &self.usb_map.selected {
            Some(SelectedNode::Cpu) => (
                Some(crate::i18n::tf(
                    "{cpu} · PCIe Root Complex",
                    &[(
                        "cpu",
                        topo.cpu_name
                            .as_deref()
                            .unwrap_or_else(|| crate::i18n::t("System CPU")),
                    )],
                )),
                Some(
                    "All USB input ends up here. CPU Direct ports connect straight in with 0 chipset hops; Chipset ports pass through the PCH uplink first.".to_string(),
                ),
                None,
            ),
            Some(SelectedNode::Controller(id)) => topo
                .controllers
                .iter()
                .find(|c| &c.id == id)
                .map(|c| {
                    let pcie_path = if c.pcie_ancestors.is_empty() {
                        crate::i18n::t("PCIe: Root Complex -> Direct").to_string()
                    } else {
                        let hops: Vec<String> = c
                            .pcie_ancestors
                            .iter()
                            .map(|n| match (n.vendor_id, n.device_id) {
                                (Some(v), Some(d)) => format!("{} [{v:04X}:{d:04X}]", n.name),
                                _ => n.name.clone(),
                            })
                            .collect();
                        crate::i18n::tf(
                            "PCIe: Root Complex -> {hops}",
                            &[("hops", &hops.join(" -> "))],
                        )
                    };
                    let role = crate::i18n::t(if c.routing.is_cpu_side() {
                        "Built into your CPU with zero chipset hops. Best controller for 4K/8KHz mice."
                    } else {
                        "Lives on the motherboard chipset. Best controller for keyboards, audio, webcams, and hubs."
                    });
                    (
                        Some(crate::i18n::tf(
                            "{name} [{routing}] · {devices} devices, {open} open physical ports, {ma} mA",
                            &[
                                ("name", &c.name),
                                ("routing", tr(c.routing.label()).as_str()),
                                ("devices", &c.stats.connected_device_count.to_string()),
                                ("open", &c.stats.open_user_ports.to_string()),
                                ("ma", &c.stats.total_power_ma.to_string()),
                            ],
                        )),
                        Some(format!("{role} ({pcie_path})")),
                        None,
                    )
                })
                .unwrap_or((None, None, None)),
            Some(SelectedNode::Device { controller_id, port_key }) => layout
                .devices
                .iter()
                .find(|d| &d.controller_id == controller_id && &d.port_key == port_key)
                .map(|d| {
                    (
                        Some(d.inspector_detail.clone()),
                        Some(d.inspector_explain.clone()),
                        d.openmouse_key.clone(),
                    )
                })
                .unwrap_or((None, None, None)),
            None => (None, None, None),
        };

        let legend = h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(crate::i18n::t("Live Port Map")),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(accent_badge("CPU Direct", green, fg))
                    .child(accent_badge("Chipset", blue, fg))
                    .child(accent_badge("Hub Hop", red, fg)),
            );

        let map_stage = div()
            .relative()
            .w_full()
            .h(px(map_h))
            .child(wire_layer)
            .children(uplink_badges)
            .child(cpu_node)
            .children(ctrl_nodes)
            .children(dev_nodes);

        let mut card = panel(cx).child(legend).child(map_stage);

        if let Some(info) = inspector_text {
            card = card.child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_start()
                    .gap_3()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..accent })
                    .bg(Hsla { a: 0.08, ..accent })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(info),
                            )
                            .children(inspector_explain.map(|exp| {
                                div().text_xs().text_color(muted).child(tr(&exp))
                            })),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap_2()
                            .children(inspector_open_key.map(|key| {
                                Button::new("usb-open-device")
                                    .compact()
                                    .label(crate::i18n::t("Open device"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.page = Page::Overview;
                                        this.open_device(&key, cx);
                                        cx.notify();
                                    }))
                            }))
                            .child(
                                Button::new("usb-clear-selection")
                                    .compact()
                                    .label(crate::i18n::t("Clear"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.usb_map.selected = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        } else {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(crate::i18n::t("Click any node to inspect its details · Pulse speed reflects polling rate · Plug or move a mouse to watch ports update live.")),
            );
        }

        card
    }

    /// Unified summary panel: detected mice, concrete swap plan (if needed),
    /// and Windows USB Selective Suspend check in one calm card.
    fn render_summary_panel(
        &self,
        topo: &UsbTopology,
        advice: &TopologyAdvice,
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let green = hsla(142.0 / 360.0, 0.72, 0.45, 1.0);
        let amber = hsla(38.0 / 360.0, 0.92, 0.50, 1.0);

        let mut card = panel(cx).child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(crate::i18n::t("Mouse Health & Recommendations")),
        );

        if advice.mice.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(crate::i18n::t("No USB mice or wireless mouse receivers detected.")),
            );
        } else {
            for m in &advice.mice {
                card = card.child(self.render_mouse_row(m, cx));
            }
        }

        if !advice.swap_plans.is_empty() {
            card = card.child(div().h(px(1.)).w_full().bg(Hsla { a: 0.35, ..border }));
            for plan in &advice.swap_plans {
                let mut block = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .bg(Hsla { a: 0.08, ..green })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(accent_badge("Swap Plan", green, fg))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(tr(&plan.title)),
                            ),
                    );
                for (idx, step) in plan.steps.iter().enumerate() {
                    block = block.child(
                        div()
                            .text_xs()
                            .text_color(fg)
                            .child(format!("{}. {step}", idx + 1)),
                    );
                }
                block = block.child(div().text_xs().text_color(muted).child(tr(&plan.why)));
                card = card.child(block);
            }
        }

        if topo.usb_selective_suspend == Some(true) {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .bg(Hsla { a: 0.08, ..amber })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(accent_badge("Power Saving", amber, fg))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(crate::i18n::t("Windows USB Selective Suspend is enabled")),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(crate::i18n::t("Idle USB ports can sleep and cause brief wake-up stutters on wireless receivers. Disable it in Edit Power Plan > Advanced > USB settings > USB selective suspend.")),
                    ),
            );
        }

        card
    }

    fn render_mouse_row(&self, m: &MousePlacementAdvice, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;

        let grade_color = match m.grade {
            PlacementGrade::Optimal => hsla(142.0 / 360.0, 0.72, 0.45, 1.0),
            PlacementGrade::Good => accent,
            PlacementGrade::Suboptimal => hsla(38.0 / 360.0, 0.92, 0.50, 1.0),
            PlacementGrade::Warning => hsla(0.0, 0.80, 0.56, 1.0),
        };

        let poll_str = match (m.polling_rate_hz, m.polling_interval_us) {
            (Some(hz), Some(us)) => format!("{hz} Hz ({us} µs)"),
            _ => "n/a".to_string(),
        };
        let power_str = m
            .max_power_ma
            .map(|ma| format!("{ma} mA"))
            .unwrap_or_else(|| "n/a".to_string());

        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(Hsla { a: 0.38, ..border })
            .bg(Hsla { a: 0.03, ..fg })
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Mouse).size(px(15.)).text_color(accent))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(m.device_name.clone()),
                            ),
                    )
                    .child(accent_badge(m.grade.label(), grade_color, fg)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!(
                        "{} · {} · {} · {}",
                        tr(m.routing.label()),
                        m.port_path,
                        poll_str,
                        power_str
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(fg)
                    .child(tr(&m.recommendation)),
            )
    }

    fn render_reasoning_section(
        &self,
        items: &[RoutingGuideItem],
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;
        let green = hsla(142.0 / 360.0, 0.72, 0.45, 1.0);
        let amber = hsla(38.0 / 360.0, 0.92, 0.50, 1.0);
        let red = hsla(0.0, 0.80, 0.56, 1.0);

        let mut grid = div().flex().flex_row().flex_wrap().gap_3();
        for item in items {
            let badge_col = match item.badge.as_str() {
                "Best" => green,
                "Good" => accent,
                "Avoid for mice" => red,
                _ => amber,
            };
            grid = grid.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w(px(220.))
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(Hsla { a: 0.35, ..border })
                    .bg(Hsla { a: 0.025, ..fg })
                    .child(
                        h_flex()
                            .justify_between()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(tr(&item.heading)),
                            )
                            .child(accent_badge(item.badge.clone(), badge_col, fg).flex_none().whitespace_nowrap()),
                    )
                    .child(div().text_xs().text_color(muted).child(tr(&item.summary))),
            );
        }

        panel(cx)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(crate::i18n::t("Quick Guide")),
            )
            .child(grid)
    }
}

fn find_root_port_stats(ctrl: &HostController, port_key: &str) -> (Option<u32>, bool) {
    let Some(num) = port_key.strip_prefix('p').and_then(|s| s.parse::<u32>().ok()) else {
        return (None, false);
    };
    let Some(root) = &ctrl.root_hub else { return (None, false) };
    root.ports
        .iter()
        .find(|p| p.port_number == num)
        .and_then(|p| p.device.as_ref())
        .map(|d| (d.polling_rate_hz, d.has_isochronous))
        .unwrap_or((None, false))
}
