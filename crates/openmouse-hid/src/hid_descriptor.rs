//! HID report-descriptor parsing: which collections an interface exposes, and
//! which report ids it declares on each of them.
//!
//! Why this exists: `@openmouse/protocol`'s driver registry matches devices
//! with `Client.isSupported(device)`, and every one of those predicates reads
//! `device.collections` - the WebHID view of a device's collections and the
//! report ids each declares. A browser populates it; hidapi does not. Without
//! it the app cannot use the protocol library's own registry, which is why
//! `src/native-hid/brands.ts` grew a hand-maintained copy of the registry
//! (driver list, brand labels, and a guessed Razer control collection) instead.
//! Porting this parser is what lets the app delete that copy and read the
//! protocols from the library, exactly as OpenMouse-Bridge does.
//!
//! Ported from OpenMouse-Bridge's `src/hid.rs` (`parse_report_descriptor`,
//! `CollectionInfo`, `ReportLayout` and the `GlobalState`/`CollectionNode`
//! helpers), same project, same format, so both hosts describe a device to the
//! protocol drivers identically. Keep the two in sync.

use std::collections::HashMap;

use serde::Serialize;

/// One collection of a HID interface, in the shape WebHID's `HIDCollectionInfo`
/// uses (`collections`, `inputReports`, `outputReports`, `featureReports`) so a
/// driver's `isSupported()` can read it unchanged.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionInfo {
    pub usage_page: u16,
    pub usage: u16,
    pub input_reports: Vec<ReportInfo>,
    pub output_reports: Vec<ReportInfo>,
    pub feature_reports: Vec<ReportInfo>,
    pub children: Vec<CollectionInfo>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportInfo {
    pub report_id: u8,
    pub items: Vec<ReportItem>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportItem {
    pub report_size: u32,
    pub report_count: u32,
}

/// One button field of an input report: which Button-page usage it carries
/// and where it sits in the report payload (after the report id byte).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonField {
    pub usage: u16,
    pub bit: usize,
    pub size: u32,
}

/// Total bits declared per report id on one interface, per direction. Used to
/// size a feature-report read (the protocol drivers hand back no length) and to
/// tell which interface a report id belongs to.
#[derive(Clone, Debug, Default)]
pub struct ReportLayout {
    feature_bits: HashMap<u8, usize>,
    input_bits: HashMap<u8, usize>,
    output_bits: HashMap<u8, usize>,
    input_buttons: HashMap<u8, Vec<ButtonField>>,
}

impl ReportLayout {
    /// Buffer size for reading `report_id` on this interface, including the
    /// report-id byte, or `None` when the interface does not declare it - the
    /// distinction a caller needs to skip an interface that cannot answer.
    pub fn feature_buffer_len(&self, report_id: u8) -> Option<usize> {
        self.feature_bits.get(&report_id).map(|bits| {
            bits.div_ceil(8)
                .saturating_add(1)
                .clamp(2, MAX_REPORT_BYTES)
        })
    }

    /// True when this interface declares `report_id` as an output or feature
    /// report - i.e. a command for it could be sent here.
    pub fn declares(&self, report_id: u8, feature: bool) -> bool {
        if feature {
            self.feature_bits.contains_key(&report_id)
        } else {
            self.output_bits.contains_key(&report_id)
        }
    }

    /// True when the interface's input reports carry no report id. A descriptor
    /// numbers either all of its reports or none, so id 0 settles it.
    pub fn unnumbered_input(&self) -> bool {
        self.input_bits.contains_key(&0)
    }

    /// True when this interface declares `report_id` as an input report - i.e.
    /// an answer to it could arrive here. The direction a *response* uses is
    /// not always the direction the request used, so reads consult this
    /// separately from `declares`.
    pub fn declares_input(&self, report_id: u8) -> bool {
        self.input_bits.contains_key(&report_id)
    }

    /// The Button-page fields of an input report, in descriptor order.
    pub fn input_buttons(&self, report_id: u8) -> &[ButtonField] {
        self.input_buttons.get(&report_id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The Button-page usages held in one input report payload (the report id
    /// already stripped), as a bitmask: bit `usage - 1`, for usages 1..=32.
    /// Usages above 32 are dropped - no mouse has that many buttons.
    pub fn held_buttons(&self, report_id: u8, data: &[u8]) -> u32 {
        let mut held = 0u32;
        for field in self.input_buttons(report_id) {
            if !(1..=32).contains(&field.usage) {
                continue;
            }
            if field_value(data, field.bit, field.size) != 0 {
                held |= 1 << (field.usage - 1);
            }
        }
        held
    }
}

/// The value of a bit field, little-endian, as HID packs it.
fn field_value(data: &[u8], bit: usize, size: u32) -> u64 {
    let mut value = 0u64;
    for i in 0..size.min(64) as usize {
        let at = bit + i;
        if data.get(at / 8).is_some_and(|byte| byte & (1 << (at % 8)) != 0) {
            value |= 1 << i;
        }
    }
    value
}

/// hidapi's own descriptor ceiling; larger reports are rejected as malformed
/// rather than truncated, matching the Bridge's bound.
const MAX_REPORT_BYTES: usize = 4096;

#[derive(Clone, Default)]
struct GlobalState {
    usage_page: u16,
    report_size: u32,
    report_count: u32,
    report_id: u8,
}

struct CollectionNode {
    info: CollectionInfo,
    parent: Option<usize>,
}

fn build_collection(index: usize, nodes: &[CollectionNode]) -> CollectionInfo {
    let mut info = nodes[index].info.clone();
    for (child_index, node) in nodes.iter().enumerate() {
        if node.parent == Some(index) {
            info.children.push(build_collection(child_index, nodes));
        }
    }
    info
}

fn append_report(reports: &mut Vec<ReportInfo>, report_id: u8, item: ReportItem) {
    if let Some(existing) = reports.iter_mut().find(|report| report.report_id == report_id) {
        existing.items.push(item);
        return;
    }
    reports.push(ReportInfo {
        report_id,
        items: vec![item],
    });
}

fn item_value(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .enumerate()
        .fold(0u32, |value, (shift, byte)| {
            value | (u32::from(*byte) << (shift * 8))
        })
}

/// Parses a HID report descriptor into its top-level collections and the report
/// ids they declare.
pub fn parse_report_descriptor(bytes: &[u8]) -> Result<(Vec<CollectionInfo>, ReportLayout), String> {
    let mut globals = GlobalState::default();
    let mut global_stack = Vec::new();
    let mut usages = Vec::<u32>::new();
    let mut usage_min: Option<u32> = None;
    let mut usage_max: Option<u32> = None;
    let mut nodes = Vec::<CollectionNode>::new();
    let mut collections = Vec::<usize>::new();
    // The (usage page, usage) of each open collection, innermost last: a
    // button only counts inside the standard mouse collection, never in a
    // vendor report where the same bits mean something else.
    let mut collection_usages = Vec::<(u16, u16)>::new();
    let mut roots = Vec::<usize>::new();
    let mut layout = ReportLayout::default();
    let mut offset = 0;

    while offset < bytes.len() {
        let prefix = bytes[offset];
        offset += 1;
        if prefix == 0xfe {
            // Long item: 0xfe, size, tag, then that many payload bytes.
            if offset + 2 > bytes.len() {
                return Err("truncated long HID item".into());
            }
            let size = bytes[offset] as usize;
            offset += 2;
            if offset + size > bytes.len() {
                return Err("truncated long HID item payload".into());
            }
            offset += size;
            continue;
        }

        let size = match prefix & 0x03 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        if offset + size > bytes.len() {
            return Err("truncated HID item payload".into());
        }
        let data = &bytes[offset..offset + size];
        offset += size;
        let value = item_value(data);
        let item_type = (prefix >> 2) & 0x03;
        let tag = prefix >> 4;

        match (item_type, tag) {
            (1, 0) => globals.usage_page = value as u16, // Usage Page
            (1, 7) => globals.report_size = value,       // Report Size
            (1, 8) => globals.report_id = value as u8,   // Report ID
            (1, 9) => globals.report_count = value,      // Report Count
            (1, 10) => global_stack.push(globals.clone()), // Push
            (1, 11) => {
                globals = global_stack
                    .pop()
                    .ok_or_else(|| "HID descriptor popped an empty global stack".to_owned())?;
            }
            (2, 0) => usages.push(if size == 4 && value > u16::MAX as u32 {
                value
            } else {
                (u32::from(globals.usage_page) << 16) | (value & 0xffff)
            }),
            (2, 1) => usage_min = Some(if size == 4 && value > u16::MAX as u32 {
                value
            } else {
                (u32::from(globals.usage_page) << 16) | (value & 0xffff)
            }),
            (2, 2) => usage_max = Some(if size == 4 && value > u16::MAX as u32 {
                value
            } else {
                (u32::from(globals.usage_page) << 16) | (value & 0xffff)
            }),
            (0, 10) => {
                // Collection start.
                // If the descriptor set Usage Minimum/Maximum instead of Usage
                // before Collection, `usages` is empty - keep the active global
                // usage page rather than zeroing it out.
                let (usage_page, usage) = match usages.first().copied() {
                    Some(full) => ((full >> 16) as u16, full as u16),
                    None => (globals.usage_page, 0),
                };
                let index = nodes.len();
                let parent = collections.last().copied();
                nodes.push(CollectionNode {
                    info: CollectionInfo {
                        usage_page,
                        usage,
                        ..CollectionInfo::default()
                    },
                    parent,
                });
                if parent.is_none() {
                    roots.push(index);
                }
                collection_usages.push((usage_page, usage));
                collections.push(index);
                usages.clear();
                usage_min = None;
                usage_max = None;
            }
            (0, 12) => {
                // Collection end.
                collections
                    .pop()
                    .ok_or_else(|| "HID descriptor closed an unopened collection".to_owned())?;
                collection_usages.pop();
                usages.clear();
                usage_min = None;
                usage_max = None;
            }
            (0, 8 | 9 | 11) => {
                // Input (8), Output (9), Feature (11).
                if let Some(collection) = collections.last().copied() {
                    let item = ReportItem {
                        report_size: globals.report_size,
                        report_count: globals.report_count,
                    };
                    let reports = match tag {
                        8 => &mut nodes[collection].info.input_reports,
                        9 => &mut nodes[collection].info.output_reports,
                        _ => &mut nodes[collection].info.feature_reports,
                    };
                    append_report(reports, globals.report_id, item);
                    // Buttons are the one field the app decodes from raw
                    // reports itself: remember where each Button-page usage
                    // sits (in bits, after the report id byte) so held-button
                    // feedback does not need per-brand report parsing. Only
                    // inside the standard mouse collection - vendor reports
                    // use the Button page for their own data.
                    let mouse = collection_usages.iter().any(|&(page, usage)| page == 0x0001 && usage == 0x0002);
                    if tag == 8 && mouse {
                        let offset = layout.input_bits.get(&globals.report_id).copied().unwrap_or(0);
                        let size = globals.report_size;
                        let fields = layout.input_buttons.entry(globals.report_id).or_default();
                        for i in 0..globals.report_count as usize {
                            let usage = match (usage_min, usage_max) {
                                (Some(min), Some(max)) => min.saturating_add(i as u32).min(max),
                                (Some(min), None) => min.saturating_add(i as u32),
                                _ => match usages.get(i) {
                                    Some(usage) => *usage,
                                    None => continue,
                                },
                            };
                            if usage >> 16 != 0x09 {
                                continue;
                            }
                            fields.push(ButtonField {
                                usage: usage as u16,
                                bit: offset + i.saturating_mul(size as usize),
                                size,
                            });
                        }
                    }
                    let bits = usize::try_from(globals.report_size)
                        .unwrap_or(usize::MAX)
                        .saturating_mul(usize::try_from(globals.report_count).unwrap_or(usize::MAX));
                    let totals = match tag {
                        8 => &mut layout.input_bits,
                        9 => &mut layout.output_bits,
                        _ => &mut layout.feature_bits,
                    };
                    let total = totals.entry(globals.report_id).or_default();
                    *total = total.saturating_add(bits);
                }
                usages.clear();
                usage_min = None;
                usage_max = None;
            }
            (0, _) => {
                usages.clear();
                usage_min = None;
                usage_max = None;
            }
            _ => {}
        }
    }

    if !collections.is_empty() {
        return Err("HID descriptor ended inside a collection".into());
    }
    Ok((
        roots
            .into_iter()
            .map(|index| build_collection(index, &nodes))
            .collect(),
        layout,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from OpenMouse-Bridge's own test of the same descriptor.
    #[test]
    fn descriptor_becomes_collections_and_report_lengths() {
        let descriptor = [
            0x05, 0x01, // Usage Page (Generic Desktop)
            0x09, 0x02, // Usage (Mouse)
            0xa1, 0x01, // Collection (Application)
            0x85, 0x08, // Report ID (8)
            0x09, 0x01, // Usage (Pointer)
            0xa1, 0x00, // Collection (Physical)
            0x95, 0x10, // Report Count (16)
            0x75, 0x01, // Report Size (1)
            0x81, 0x02, // Input (Data,Var,Abs)
            0xc0, // End Collection (Physical)
            0x95, 0x01, // Report Count (1)
            0x75, 0x08, // Report Size (8)
            0x91, 0x02, // Output (Data,Var,Abs)
            0x85, 0x05, // Report ID (5)
            0x95, 0x40, // Report Count (64)
            0x75, 0x08, // Report Size (8)
            0xb1, 0x02, // Feature (Data,Var,Abs)
            0xc0, // End Collection (Application)
        ];
        let (collections, layout) = parse_report_descriptor(&descriptor).unwrap();
        assert_eq!(collections.len(), 1);
        assert_eq!(collections[0].usage_page, 0x0001);
        assert_eq!(collections[0].usage, 0x0002);
        assert_eq!(collections[0].children.len(), 1);
        // The input report is declared inside the nested physical collection,
        // the output and feature reports on the application collection itself.
        assert_eq!(collections[0].children[0].input_reports[0].report_id, 8);
        assert_eq!(
            collections[0].children[0].input_reports[0].items[0].report_count,
            16
        );
        assert_eq!(collections[0].output_reports[0].report_id, 8);
        assert_eq!(collections[0].feature_reports[0].report_id, 5);
        // 64 bytes of payload plus the report-id byte.
        assert_eq!(layout.feature_buffer_len(5), Some(65));
        assert!(layout.declares(5, true));
        assert!(layout.declares(8, false));
        // The distinction this parser exists for: an interface that does not
        // declare a report id must be recognisable as unable to answer it.
        assert_eq!(layout.feature_buffer_len(9), None);
        assert!(!layout.declares(9, true));
    }

    // A plain five-button mouse with a report id: buttons first, then padding,
    // then X/Y/wheel - the shape almost every mouse interface uses.
    fn mouse_descriptor() -> Vec<u8> {
        vec![
            0x05, 0x01, // Usage Page (Generic Desktop)
            0x09, 0x02, // Usage (Mouse)
            0xa1, 0x01, // Collection (Application)
            0x85, 0x01, // Report ID (1)
            0x09, 0x01, // Usage (Pointer)
            0xa1, 0x00, // Collection (Physical)
            0x05, 0x09, // Usage Page (Button)
            0x19, 0x01, // Usage Minimum (1)
            0x29, 0x05, // Usage Maximum (5)
            0x15, 0x00, // Logical Minimum (0)
            0x25, 0x01, // Logical Maximum (1)
            0x95, 0x05, // Report Count (5)
            0x75, 0x01, // Report Size (1)
            0x81, 0x02, // Input (Data,Var,Abs)
            0x95, 0x01, // Report Count (1)
            0x75, 0x03, // Report Size (3)
            0x81, 0x01, // Input (Const)
            0x05, 0x01, // Usage Page (Generic Desktop)
            0x09, 0x30, // Usage (X)
            0x09, 0x31, // Usage (Y)
            0x09, 0x38, // Usage (Wheel)
            0x15, 0x81, // Logical Minimum (-127)
            0x25, 0x7f, // Logical Maximum (127)
            0x75, 0x08, // Report Size (8)
            0x95, 0x03, // Report Count (3)
            0x81, 0x06, // Input (Data,Var,Rel)
            0xc0, 0xc0,
        ]
    }

    #[test]
    fn button_fields_are_located_in_the_report() {
        let (_, layout) = parse_report_descriptor(&mouse_descriptor()).unwrap();
        let fields = layout.input_buttons(1);
        assert_eq!(fields.len(), 5);
        assert_eq!((fields[0].usage, fields[0].bit, fields[0].size), (1, 0, 1));
        assert_eq!((fields[4].usage, fields[4].bit), (5, 4));
        // The X/Y/wheel bytes after the padding are not buttons.
        assert_eq!(layout.held_buttons(1, &[0, 0, 0, 0]), 0);
        assert_eq!(layout.held_buttons(1, &[0b1_0101, 0, 0, 0]), 0b1_0101);
        assert_eq!(layout.held_buttons(1, &[0b1_0000, 0, 0, 0]), 0b1_0000);
        // A report id the descriptor does not declare has no buttons.
        assert_eq!(layout.held_buttons(9, &[0xff]), 0);
    }

    #[test]
    fn buttons_declared_one_usage_at_a_time_still_land() {
        let descriptor = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, // Mouse application
            0x05, 0x09, // Usage Page (Button)
            0x09, 0x01, 0x09, 0x02, // Usage (1), Usage (2)
            0x95, 0x02, 0x75, 0x01, // Count 2, Size 1
            0x81, 0x02, // Input (Data,Var,Abs)
            0xc0,
        ];
        let (_, layout) = parse_report_descriptor(&descriptor).unwrap();
        let fields = layout.input_buttons(0);
        assert_eq!((fields[0].usage, fields[0].bit), (1, 0));
        assert_eq!((fields[1].usage, fields[1].bit), (2, 1));
        assert_eq!(layout.held_buttons(0, &[0b10]), 0b10);
    }

    #[test]
    fn truncated_descriptors_are_rejected_not_guessed() {
        assert!(parse_report_descriptor(&[0x05, 0x01, 0x09]).is_err());
        assert!(parse_report_descriptor(&[0x05, 0x01, 0x09, 0x02, 0xa1, 0x01]).is_err());
    }

    #[test]
    fn collection_without_local_usage_keeps_global_usage_page() {
        let descriptor = [
            0x06, 0x43, 0xff, // Usage Page (0xFF43, Logitech vendor page)
            0x19, 0x01, // Usage Minimum (1)
            0x29, 0x02, // Usage Maximum (2)
            0xa1, 0x01, // Collection (Application)
            0x85, 0x11, // Report ID (0x11)
            0x75, 0x08, // Report Size (8)
            0x95, 0x13, // Report Count (19)
            0x81, 0x00, // Input
            0xc0, // End Collection
        ];
        let (collections, _) = parse_report_descriptor(&descriptor).unwrap();
        assert_eq!(collections.len(), 1);
        assert_eq!(collections[0].usage_page, 0xff43);
        assert_eq!(collections[0].usage, 0);
    }
}
