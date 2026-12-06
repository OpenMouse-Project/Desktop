#[path = "lab_calibrator.rs"]
pub mod calibrator;
#[path = "lab_polling.rs"]
pub mod polling;
#[path = "lab_switches.rs"]
pub mod switches;

use crate::state::AppState;
use crate::theme::META;
use crate::view::{dot, micro};
use rune::{El, col, row, text};
use rune_kit::{Kit, ScrollBar};

pub const TABS: [&str; 3] = ["Polling", "Switches", "Calibrator"];

fn grid_cell(kit: &Kit, key: &str, title: &str, help: &str, content: El) -> El {
    let mut title_el = micro(kit, title);
    if !help.is_empty() {
        title_el = title_el.help(help.to_string());
    }
    crate::view::surface_card(kit)
        .key(key.to_string())
        .grow(1.0)
        .min_w(0.0)
        .child(
            col()
                .key(format!("{key}/inner"))
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(title_el)
                .child(content),
        )
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let selected = s.lab_tab.min(2);
    let labels: Vec<String> = TABS.iter().map(|t| t.to_string()).collect();
    let actions: Vec<crate::view::TabAction> = (0..3)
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
    // 2-over-1 grid: oscilloscope + histogram on top, calibrator full-width below.
    // (USB topology moved to the dedicated USB Routing page, sidebar key 5.)
    let grid = col()
        .key("om/lab/grid")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            row()
                .key("om/lab/grid_top")
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .child(grid_cell(kit, "om/lab/cell_polling", "Polling oscilloscope", "Inter-packet interval in ms; Y-axis labelled in Hz. Dashed line = nominal interval.", polling::view(s, kit)))
                .child(grid_cell(kit, "om/lab/cell_switches", "Switch debounce histogram", "Click-interval histogram (4 ms buckets, 0-120+ ms); red zone (<15 ms) suggests mechanical double-click bounce.", switches::view(s, kit))),
        )
        .child(
            row()
                .key("om/lab/grid_bottom")
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .child(grid_cell(kit, "om/lab/cell_calibrator", "DPI calibrator", "", calibrator::view(s, kit))),
        );
    col()
        .key("om/lab")
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .grow(1.0)
        .w_full()
        .gap(14.0)
        .child(header_row)
        .child(
            col()
                .key("om/lab/scroll_content")
                .min_w(0.0)
                .min_h(0.0)
                .child(grid)
                .key("om/lab/scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(crate::view::device::scroll_spec())
                .scroll_bar(kit)
                .clip_fade(0.0, 12.0, 0.0, 12.0),
        )
}
