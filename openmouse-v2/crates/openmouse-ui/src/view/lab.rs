#[path = "lab_calibrator.rs"]
pub mod calibrator;
#[path = "lab_polling.rs"]
pub mod polling;
#[path = "lab_switches.rs"]
pub mod switches;
#[path = "lab_usb.rs"]
pub mod usb;

use crate::state::AppState;
use crate::theme::META;
use crate::view::dot;
use rune::{El, col, row, text};
use rune_kit::{Kit, ScrollBar};

pub const TABS: [&str; 4] = ["Polling", "Switches", "Calibrator", "USB Radar"];

pub fn view(s: &AppState, kit: &Kit) -> El {
    let selected = s.lab_tab.min(3);
    let labels: Vec<String> = TABS.iter().map(|t| t.to_string()).collect();
    let actions: Vec<crate::view::TabAction> = (0..4)
        .map(|i| Box::new(move |st: &mut AppState| st.lab_tab = i) as crate::view::TabAction)
        .collect();
    let mut header_row = row()
        .key("om/lab/header")
        .w_full()
        .items_end()
        .gap(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(crate::view::underline_tabs(kit, &labels, selected, "om/lab/tabs", actions)),
        );
    let (mode_label, mode_color) = match crate::state::lab_mode() {
        "MOCK" => ("Mock Signal", kit.c.bg_accent),
        "EMBEDDED" => ("Embedded (simulated feed)", kit.c.warning.fg),
        _ => ("Live", kit.c.success.fg),
    };
    header_row = header_row.child(
        row()
            .key("om/lab/mock_badge")
            .h(30.0)
            .gap(8.0)
            .items_center()
            .pb(6.0)
            .child(dot(mode_color))
            .child(text(mode_label).font(META).color(kit.c.text_muted)),
    );
    let content = match selected {
        0 => polling::view(s, kit),
        1 => switches::view(s, kit),
        2 => calibrator::view(s, kit),
        _ => usb::view(s, kit),
    };
    col()
        .key("om/lab")
        .h_full()
        .min_h(0.0)
        .grow(1.0)
        .w_full()
        .gap(14.0)
        .child(header_row)
        .child(
            col()
                .key("om/lab/scroll_content")
                .min_h(0.0)
                .child(content)
                .key("om/lab/scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(crate::view::device::scroll_spec())
                .scroll_bar(kit),
        )
}