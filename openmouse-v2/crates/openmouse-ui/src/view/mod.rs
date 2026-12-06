pub mod device;
pub mod dpi_curve;
pub mod icons;
pub mod lab;
pub mod mouse_map;
pub mod overlays;
pub mod profiles;
pub mod settings;
pub mod shell;

use crate::state::AppState;
use crate::theme::{META, MICRO, MONO_META, hex_color};
use openmouse_core::engine::EngineCmd;
use rune::{Color, El, col, el, row, text};
use openmouse_protocol::DeviceReadout;
use rune_kit::{Button, Kit};

/// One underline-tab action (see `underline_tabs`).
pub type TabAction = Box<dyn Fn(&mut AppState) + Send + Sync>;

/// Fixed left-rail width (pt). The staged dock offsets by this to center in the main canvas.
pub const RAIL_W: f32 = 248.0;

pub fn device_list_key(key: &str) -> String {
    key.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

/// 1pt horizontal hairline across the available width.
pub fn hairline(kit: &Kit) -> El {
    el().key("hairline").h(1.0).w_full().fill(kit.c.border_weak)
}

/// Uppercase section micro-header (10.5pt semibold, letter-spaced, muted).
pub fn micro(kit: &Kit, label: &str) -> El {
    text(label.to_uppercase())
        .font(MICRO)
        .color(kit.c.text_muted)
        .key(format!("om/micro/{label}"))
}

/// Small circular status dot (6pt default).
pub fn dot(color: Color) -> El {
    el().size(6.0, 6.0).radius(3.0).fill(color)
}

/// Apply the 1pt top-edge specular highlight (inset shadow) to a floating/recessed surface.
/// Solid destructive button: danger surface fill (ButtonVariant::Danger is
/// red ink on a neutral surface, which reads as a text button).
pub fn danger_button<F>(kit: &rune_kit::Kit, label: &str, key: &str, disabled: bool, action: F) -> El
where
    F: Fn(&mut AppState) + Send + Sync + 'static,
{
    let mut skin = rune_kit::ButtonSkin::for_variant(kit, rune_kit::ButtonVariant::Danger);
    skin.fill = kit.c.danger.bg;
    skin.ink = kit.c.text_base;
    skin.icon = kit.c.text_base;
    skin.ring = Some((1.0, kit.c.danger.border));
    let mut base = el()
        .h(28.0)
        .px(11.0)
        .radius(8.0)
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font(rune::TextStyle::new(13.0, 500.0).lh(16.0)).color(skin.ink));
    if !disabled {
        base = base.on_press(action);
    }
    let state = if disabled { rune_kit::State::Disabled } else { rune_kit::State::Rest };
    skin.paint(kit, base, state, !disabled).key(key.to_string())
}

pub fn with_specular(kit: &Kit, el: El) -> El {
    el.box_shadow(rune::Shadow {
        x: 0.0,
        y: 1.0,
        blur: 0.0,
        spread: 0.0,
        color: crate::theme::specular_top(kit),
        inset: true,
    })
}

/// Recessed plot surface color (DPI curve, lab scopes): near-black on dark, pale grey on light.
pub fn plot_bg(kit: &Kit) -> Color {
    if kit.dark {
        hex_color("#0d0d13")
    } else {
        hex_color("#e6e9ef")
    }
}

/// Underline tab bar sized to its labels (never truncates): label row + full-width hairline.
/// `actions[i]` runs when tab i is pressed; the active tab gets a 2pt accent underline.
pub fn underline_tabs(
    kit: &Kit,
    labels: &[String],
    selected: usize,
    key_prefix: &str,
    actions: Vec<TabAction>,
) -> El {
    let mut tabs = row().key(key_prefix.to_string()).gap(24.0).px(2.0);
    for (i, (label, action)) in labels.iter().zip(actions).enumerate() {
        let active = i == selected;
        let tab = col()
            .key(format!("{key_prefix}/tab_{i}"))
            .h(30.0)
            .justify_end()
            .gap(5.0)
            .child(
                text(label.clone())
                    .font(rune::TextStyle::new(13.0, if active { 500.0 } else { 400.0 }).lh(16.0))
                    .color(if active { kit.c.text_base } else { kit.c.text_muted })
                    // Text-only hover: brighten toward base on dark, darken toward base on
                    // light. No background fill is ever painted behind a tab label.
                    .hover_brightness(if kit.dark { 1.45 } else { 0.65 }),
            )
            .child(
                el().h(2.0)
                    .w_full()
                    .radius(1.0)
                    .fill(if active { kit.c.bg_accent } else { Color::TRANSPARENT }),
            )
            .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| (*action)(st));
        tabs = tabs.child(tab);
    }
    col().w_full().child(tabs).child(hairline(kit))
}

/// 2-column hardware specification strip for the Device tab (above the power rows).
fn spec_strip(kit: &Kit, ro: &DeviceReadout) -> El {
    let (vid, pid) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()).unwrap_or((0, 0));
    let conn = if ro.battery_pct.is_some() { "Wireless" } else { "Wired" };
    let ver = if ro.values_verified { "Verified" } else { "Write-only" };
    let items: [(&str, String); 5] = [
        ("Vendor / Product ID", format!("{vid:04x}:{pid:04x}")),
        ("Driver / Protocol", ro.driver.clone()),
        ("Connection", conn.to_string()),
        ("Verification", ver.to_string()),
        ("Firmware / Model", ro.name.clone()),
    ];
    let mut strip = col()
        .key("om/device/spec_strip")
        .w_full()
        .border_sides([1.0, 0.0, 1.0, 0.0], kit.c.border_weak);
    let chunks = items.chunks(2).len();
    for (ci, pair) in items.chunks(2).enumerate() {
        let mut r = row().w_full().h(48.0).items_center().gap(16.0).px(2.0);
        if ci + 1 < chunks {
            r = r.border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak);
        }
        for (label, value) in pair {
            r = r.child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(micro(kit, label))
                    .child(text(value.clone()).font(MONO_META).color(kit.c.text_base)),
            );
        }
        strip = strip.child(r);
    }
    strip
}

/// Centered empty state (no devices): mouse glyph, title, helper, one Rescan button.
pub fn empty_state(kit: &Kit) -> El {
    let glyph = col()
        .key("om/empty/glyph")
        .size(46.0, 70.0)
        .radius(23.0)
        .border(1.5, kit.c.text_faint)
        .items_center()
        .child(el().mt(10.0).size(3.0, 12.0).radius(1.5).fill(kit.c.text_faint));
    col()
        .key("om/empty")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(10.0)
        .child(glyph)
        .child(
            text("No supported devices detected")
                .font(rune::TextStyle::new(16.0, 600.0).lh(20.0))
                .color(kit.c.text_base),
        )
        .child(
            text("Plug in a mouse or check udev permissions")
                .font(META)
                .color(kit.c.text_muted)
                .wrap()
                .w(300.0),
        )
        .child(
            Button::new("Rescan Devices")
                .on_press(|st: &mut AppState| {
                    st.send(EngineCmd::Rescan);
                })
                .build(kit)
                .key("om/empty/rescan"),
        )
}