//! Supported devices page: the mice and keyboards in the openmouse.app tables.

use super::*;
use gpui_kit::component::button::ButtonCustomVariant;
use gpui_kit::component::input::{Input, InputEvent};

/// (brand, model, confirmed on real hardware), grouped by brand.
type Entry = (&'static str, &'static str, bool);

/// Copied from `SUPPORTED_DEVICES` (status "supported") in OpenMouse-Project/openmouse
/// src/features/hardware-test/supported-devices-data.ts.
// shortcut: hand-copied snapshot, re-copy when that table changes or fetch it at runtime if it changes often.
const SUPPORTED_MICE: &[Entry] = &[
    ("Logitech", "G502 (all variants)", true),
    ("Logitech", "G203 LIGHTSYNC", true),
    ("Logitech", "G203 PRODIGY", true),
    ("Logitech", "G102 LIGHTSYNC", true),
    ("Logitech", "G402 Hyperion Fury", true),
    ("Logitech", "G303 Daedalus Apex", true),
    ("Logitech", "G303 Shroud Edition", true),
    ("Logitech", "G Pro (2017)", true),
    ("Logitech", "G502 HERO (wired)", true),
    ("Logitech", "G Pro Hero", true),
    ("Logitech", "MX518 (Legendary)", true),
    ("Logitech", "G903 Lightspeed", true),
    ("Logitech", "G403 HERO (wired)", true),
    ("Logitech", "G703 (wired)", true),
    ("Logitech", "G703 Lightspeed", true),
    ("Logitech", "G Pro X Superlight", true),
    ("Logitech", "PRO X SUPERLIGHT 2", true),
    ("Logitech", "PRO X SUPERLIGHT 2 SE", true),
    ("Logitech", "PRO X SUPERLIGHT 2 DEX", true),
    ("Logitech", "PRO X2 SUPERSTRIKE", true),
    ("Logitech", "PRO X3 SUPERSTRIKE", true),
    ("Logitech", "G305", true),
    ("Logitech", "MX Master 3S", true),
    ("Logitech", "G502 X (wired)", true),
    ("Logitech", "G502 X PLUS (wireless)", true),
    ("Logitech", "G502 X LIGHTSPEED", true),
    ("Logitech", "MX Master 4", true),
    ("Logitech", "G304", true),
    ("Logitech", "G Pro Wireless", true),
    ("Logitech", "G603 LIGHTSPEED", true),
    ("Logitech", "G604 LIGHTSPEED", true),
    ("Logitech", "G Pro 2 Lightspeed", true),
    ("Logitech", "G502 Lightspeed", true),
    ("Logitech", "MX Anywhere 3", true),
    ("Logitech", "MX Anywhere 3S", true),
    ("Logitech", "G309 Lightspeed", true),
    ("Logitech", "MX Ergo S", true),
    ("Redragon", "PREDATOR M612", true),
    ("Redragon", "M724 K1NG 1K", true),
    ("Redragon", "M719 Invader Pro", true),
    ("Ryunix", "KYU Pro MX1", true),
    ("Delux", "M800 Mini", true),
    ("Dareu", "A950 PRO Mg", true),
    ("Attack Shark", "R5 Ultra", true),
    ("Attack Shark", "R2", true),
    ("Lingbao", "M5 Pro", true),
    ("Razer", "DeathAdder V3 (wired)", true),
    ("Razer", "DeathAdder V2 (wired)", true),
    ("Razer", "DeathAdder V2 Pro", true),
    ("Razer", "Cobra", true),
    ("Razer", "Viper V3 Pro", true),
    ("Razer", "Viper V2 Pro", true),
    ("Razer", "DeathAdder Essential", true),
    ("Razer", "Viper Mini", true),
    ("Razer", "Viper V3 HyperSpeed", true),
    ("Razer", "Viper V4 Pro", true),
    ("Razer", "DeathAdder V3 Pro", true),
    ("Razer", "DeathAdder V4 Pro", true),
    ("Razer", "DeathAdder V4 Pro Carbon Fiber Edition", true),
    ("Razer", "Diamondback Chroma", true),
    ("SteelSeries", "Aerox 9 Wireless", true),
    ("SteelSeries", "Sensei Ten", true),
    ("SteelSeries", "Aerox 5", true),
    ("SteelSeries", "Rival 3 Wireless", true),
    ("SteelSeries", "Rival 3 (wired)", true),
    ("SteelSeries", "Rival 650 Wireless", true),
    ("SteelSeries", "Aerox 3", true),
    ("SteelSeries", "Aerox 3 Wireless", true),
    ("SteelSeries", "Aerox 3 Wireless Gen 2", true),
    ("SteelSeries", "Prime+", true),
    ("SteelSeries", "Rival 310", true),
    ("SteelSeries", "Prime Mini Wireless", true),
    ("Corsair", "NIGHTSWORD RGB", true),
    ("Glorious", "Model O 2 PRO", true),
    ("Glorious", "Model O", true),
    ("Glorious", "Model D Wireless", true),
    ("Glorious", "Model D", true),
    ("Glorious", "Model O Pro", true),
    ("Endgame Gear", "OP1", true),
    ("Endgame Gear", "OP1 RGB", true),
    ("Endgame Gear", "XM1r", true),
    ("Endgame Gear", "OP1 8K", true),
    ("Endgame Gear", "OP1 8K Purple Frost", true),
    ("Endgame Gear", "OP1 8K v2", true),
    ("Endgame Gear", "OP1w 4K", true),
    ("Endgame Gear", "OP1w 4K v2", true),
    ("Endgame Gear", "OP1we", true),
    ("Endgame Gear", "XM2 8K", true),
    ("Endgame Gear", "XM2 8K v2", true),
    ("Endgame Gear", "XM2w 4K", true),
    ("Endgame Gear", "XM2w 4K v2", true),
    ("Endgame Gear", "XM2we", true),
    ("ATK", "F1 V2 Ultra Max", true),
    ("ATK", "A9 Plus", true),
    ("ATK", "ZERO", true),
    ("VXE", "R1 Pro Max", true),
    ("VXE", "R1 SE+", true),
    ("VGN", "Dragonfly F2 Master+", true),
    ("WLMouse", "Beast X", true),
    ("WLMouse", "Beast Mini", true),
    ("WLMouse", "Beast X Pro", true),
    ("WLMouse", "Sword X", true),
    ("WLMouse", "Beast Max", true),
    ("Pulsar", "Tenz Signature", true),
    ("Pulsar", "X2h", true),
    ("Pulsar", "X2 V3 ES Mini", true),
    ("Pulsar", "X3 Medium", true),
    ("Pulsar", "X2F", true),
    ("VAXEE", "XE Wireless", true),
    ("VAXEE", "NP-01S Wireless", true),
    ("VAXEE", "AX Wireless", true),
    ("VAXEE", "NP-01 Wireless", true),
    ("VAXEE", "XE-S Wireless", true),
    ("VAXEE", "XE-S-L Wireless", true),
    ("VAXEE", "VAXEE x Ninjutso Sora", true),
    ("VAXEE", "E1 Wireless", true),
    ("VAXEE", "NP-01S V2 Wireless", true),
    ("VAXEE", "XE V2 Wireless", true),
    ("VAXEE", "NP-01S Ergo Wireless", true),
    ("VAXEE", "NP-01S V3 Wireless", true),
    ("VAXEE", "NP-01 Ergo Wireless", true),
    ("Lamzu", "Maya X", true),
    ("Lamzu", "Inca", true),
    ("CRDRAKO", "KO-ONE", true),
    ("LunaFury", "LUNA33", true),
    ("Ninjutso", "Sora V2", true),
    ("Ninjutso", "Sora V3", true),
    ("Ninjutso", "TEN", true),
    ("Teevolution", "Terra Pro", true),
    ("WALLHACK", "M-001", true),
    ("Finalmouse", "Starlight-12 / ULX", true),
    ("Zaunkoenig", "M3K", true),
    ("Zaunkoenig", "M2K", true),
    ("moddoMOUSE", "moddoMOUSE", true),
    ("Orbital", "Ghost / Pathfinder V2", true),
    ("Microsoft", "Pro Intellimouse", true),
    ("Microsoft", "Classic Intellimouse", true),
    ("Keychron", "Nape Pro", true),
    ("Keychron", "M6", true),
    ("Asus", "ROG Gladius II P502", true),
    ("Incott", "G23 V2 (SE / Pro)", true),
    ("RAWM", "Blade 1", true),
    ("RAWM", "ML01", true),
    ("RAWM", "MH01", true),
    ("RAWM", "SL01", true),
    ("RAWM", "SH01", true),
    ("RAWM", "SH01 Pro", true),
    ("RAWM", "MH01 Pro", true),
    ("RAWM", "ES21", true),
    ("RAWM", "ES21 Pro", true),
    ("RAWM", "ES21M", true),
    ("RAWM", "ER21 Pro", true),
    ("RAWM", "ER21M", true),
    ("K-snake", "X11", true),
    ("Noir Gear", "M2-NEX", true),
    ("Mchose", "A7 V2 Ultra+", true),
    ("Mchose", "MagDock (charging base)", true),
    ("Mchose", "A5 Pro Max", true),
    ("Scyrox", "V8S", true),
    ("Rapoo", "VT9 Pro", true),
    ("Redgear", "X13 Pro", true),
];

/// Copied from `CURATED` in OpenMouse-Project/openmouse-landing-page
/// src/data/supported-keyboards.ts: "supported" is confirmed, "likely" has a
/// driver not yet tried on hardware. The generated VIA list is left out; its
/// "Any VIA-enabled keyboard" row stands in for it.
// shortcut: hand-copied snapshot, same as SUPPORTED_MICE.
const SUPPORTED_KEYBOARDS: &[Entry] = &[
    ("Arbiter Studio", "Nimbus 65", false),
    ("Arbiter Studio", "Polar 65", false),
    ("Arbiter Studio", "Polar 65 PRO", false),
    ("Arbiter Studio", "Polar 65+", false),
    ("Arbiter Studio", "Polar 75 PRO", false),
    ("Keychron", "Antec WH1 ANSI", false),
    ("Keychron", "C0 HE 8K", false),
    ("Keychron", "C100 HE 8K ANSI", false),
    ("Keychron", "C100 HE 8K ISO", false),
    ("Keychron", "C3 HE 8K JIS", false),
    ("Keychron", "C3 HE ANSI", false),
    ("Keychron", "C3 Pro HE ANSI RGB", false),
    ("Keychron", "C4 HE 8K ANSI", false),
    ("Keychron", "C6 HE 8K ANSI", false),
    ("Keychron", "C65 HE 8K ANSI", false),
    ("Keychron", "C75 HE 1K ANSI WHITE", false),
    ("Keychron", "C75 HE ANSI WHITE", false),
    ("Keychron", "C75 TMR 8K JIS", false),
    ("Keychron", "Carbon 108 HE 8K ANSI", false),
    ("Keychron", "Carbon 60 HE 8K", false),
    ("Keychron", "Carbon 68 HE 8K", false),
    ("Keychron", "Carbon 75 HE 8K", false),
    ("Keychron", "Carbon 87 HE 8K ANSI", false),
    ("Keychron", "Carbon0 HE 8K", false),
    ("Keychron", "eX67 HE 8K ANSI", false),
    ("Keychron", "eX75 HE 8K ANSI", false),
    ("Keychron", "EX75 HE Lite ANSE Red", false),
    ("Keychron", "eX99 HE 8K ANSI", false),
    ("Keychron", "F4 HE 8K", false),
    ("Keychron", "F6 HE 8K", false),
    ("Keychron", "J12 HE ANSI", false),
    ("Keychron", "J14 HE ANSI", false),
    ("Keychron", "J15 HE ANSI", false),
    ("Keychron", "J2 HE 8K ANSI", false),
    ("Keychron", "J2 HE ANSI RGB", false),
    ("Keychron", "J2 TMR", false),
    ("Keychron", "J2 TMR ANSI KNOB", false),
    ("Keychron", "J3 HE ANSI", false),
    ("Keychron", "J3 HE ANSI Knob", false),
    ("Keychron", "J3 HE ANSI SILENT Knob", false),
    ("Keychron", "J3 TMR ANSI", false),
    ("Keychron", "J3 TMR ANSI Silent", false),
    ("Keychron", "J4 HE ANSI", false),
    ("Keychron", "J5 HE 8K", false),
    ("Keychron", "J5 HE 8K ISO", false),
    ("Keychron", "J5 HE ANSI KNOB", false),
    ("Keychron", "J5 TMR ANSI KNOB", false),
    ("Keychron", "J8 HE 8K ANSI", false),
    ("Keychron", "J8 HE 8K ISO", false),
    ("Keychron", "J8 HE 8K JIS", false),
    ("Keychron", "K004 ISO Knob", false),
    ("Keychron", "K10 HE ABNT2", false),
    ("Keychron", "K10 HE ANSI RGB", false),
    ("Keychron", "K10 HE ISO RGB", false),
    ("Keychron", "K10 HE JIS", false),
    ("Keychron", "K10 HE V2 ANSI RGB", false),
    ("Keychron", "K12 HE ANSI RGB", false),
    ("Keychron", "K18 HE ANSI Knob", false),
    ("Keychron", "K2 HE ANSI", false),
    ("Keychron", "K2 HE ANSI RGB", false),
    ("Keychron", "K2 HE BR RGB", false),
    ("Keychron", "K2 HE ISO RGB", false),
    ("Keychron", "K2 HE JIS RGB", false),
    ("Keychron", "K2 HE V2 ISO", false),
    ("Keychron", "K2 HE V3 ISO", false),
    ("Keychron", "K20 HE 8K", false),
    ("Keychron", "K3 HE ANSI", false),
    ("Keychron", "K3 HE ISO", false),
    ("Keychron", "K3 HE JIS RGB", false),
    ("Keychron", "K4 HE ABNT2", false),
    ("Keychron", "K4 HE ANSI", false),
    ("Keychron", "K4 HE ISO", false),
    ("Keychron", "K4 HE ISO V2", false),
    ("Keychron", "K4 HE JIS", false),
    ("Keychron", "K6 HE ANSI", false),
    ("Keychron", "K6 HE ISO", false),
    ("Keychron", "K8 HE", false),
    ("Keychron", "K8 HE ANSI", false),
    ("Keychron", "K8 HE ISO", false),
    ("Keychron", "K8 HE JIS", false),
    ("Keychron", "Lemokey L1 HE ISO", false),
    ("Keychron", "P1 HE DAYZ", false),
    ("Keychron", "Q0 HE Knob", false),
    ("Keychron", "Q0 HE V2 Knob", false),
    ("Keychron", "Q1 HE 8K ABNT2", false),
    ("Keychron", "Q1 HE 8K ANSI", false),
    ("Keychron", "Q1 HE 8K ISO", false),
    ("Keychron", "Q1 HE 8K JIS", false),
    ("Keychron", "Q1 HE ANSI Knob", false),
    ("Keychron", "Q1 HE DAYZ", false),
    ("Keychron", "Q1 HE ISO Knob", false),
    ("Keychron", "Q1 HE JIS Knob", false),
    ("Keychron", "Q1 HE Marble 8K ANSI", false),
    ("Keychron", "Q1 SE 8K ANSI", false),
    ("Keychron", "Q10 HE ANSI knob", false),
    ("Keychron", "Q11 HE ANSI Knob", false),
    ("Keychron", "Q12 HE ANSI Knob", false),
    ("Keychron", "Q12 HE ISO Knob", false),
    ("Keychron", "Q16 HE 8K ANSI", false),
    ("Keychron", "Q16 HE 8K ISO", false),
    ("Keychron", "Q17 HE ANSI Knob", false),
    ("Keychron", "Q17 HE Knob", false),
    ("Keychron", "Q18 HE 8K ANSI", false),
    ("Keychron", "Q19 HE 8K", false),
    ("Keychron", "Q2 HE 8K ANSI", false),
    ("Keychron", "Q2 HE 8K ANSI V2", false),
    ("Keychron", "Q2 HE ANSI Knob", false),
    ("Keychron", "Q20 HE 8K ANSI", false),
    ("Keychron", "Q3 HE 8K ANSI", false),
    ("Keychron", "Q3 HE 8K ISO", false),
    ("Keychron", "Q3 HE 8K JIS", false),
    ("Keychron", "Q3 HE ANSI Knob", false),
    ("Keychron", "Q3 HE ISO Knob", false),
    ("Keychron", "Q3 HE JIS Knob", false),
    ("Keychron", "Q4 HE ANSI", false),
    ("Keychron", "Q5 HE 8K ANSI", false),
    ("Keychron", "Q5 HE ANSI Knob", false),
    ("Keychron", "Q5 HE ISO Knob", false),
    ("Keychron", "Q5 HE JIS Knob", false),
    ("Keychron", "Q5 HE V2 ANSI Knob", false),
    ("Keychron", "Q6 HE 8K", false),
    ("Keychron", "Q6 HE 8K ANSI", false),
    ("Keychron", "Q6 HE 8K ISO", false),
    ("Keychron", "Q6 HE 8K JIS", false),
    ("Keychron", "Q6 HE ANSI Knob", false),
    ("Keychron", "Q6 HE ISO Knob", false),
    ("Keychron", "Q6 HE JIS Knob", false),
    ("Keychron", "Q6 HE Version 2 ANSI Knob", false),
    ("Keychron", "Q6 HE Version 3 ANSI Knob", false),
    ("Keychron", "Secret Gear × Keychron KX100 Magnetic", false),
    ("Keychron", "T2 HE", false),
    ("Keychron", "V1 8K", false),
    ("Keychron", "V1 HE 8K", false),
    ("Keychron", "V1 HE 8K SE ANSI", false),
    ("Keychron", "V1 HE ANSI Knob", false),
    ("Keychron", "V12 HE 8K", false),
    ("Keychron", "V15 HE 8K", false),
    ("Keychron", "V4 HE 8K", false),
    ("Keychron", "V6 HE ANSI KNOB", false),
    ("Keychron", "V6 ULTRA HE ANSI ENCODER", false),
    ("Keychron", "Z2-60 HE 8K", false),
    ("Kochi", "HB68", false),
    ("Logitech", "G316", false),
    ("Logitech", "G316 X", false),
    ("Logitech", "G515 LIGHTSPEED TKL", false),
    ("Logitech", "G515 RAPID TKL", false),
    ("Logitech", "G515 TKL", false),
    ("Logitech", "G517 LIGHTSPEED TKL", false),
    ("Logitech", "G713", false),
    ("Logitech", "G715", false),
    ("Logitech", "G915 X", false),
    ("Logitech", "G915 X LIGHTSPEED", false),
    ("Logitech", "G915 X LIGHTSPEED TKL", false),
    ("Logitech", "PRO X 60", false),
    ("Logitech", "PRO X TKL", false),
    ("Logitech", "PRO X TKL RAPID", false),
    ("Razer", "BlackWidow 2019", false),
    ("Razer", "BlackWidow Elite", false),
    ("Razer", "BlackWidow Essential", false),
    ("Razer", "BlackWidow Lite", false),
    ("Razer", "BlackWidow V3", false),
    ("Razer", "BlackWidow V3 Pro", false),
    ("Razer", "BlackWidow V3 TK", false),
    ("Razer", "BlackWidow V4", false),
    ("Razer", "BlackWidow V4 75%", false),
    ("Razer", "BlackWidow V4 Mini HyperSpeed", false),
    ("Razer", "BlackWidow V4 Pro", false),
    ("Razer", "BlackWidow V4 TKL HyperSpeed", false),
    ("Razer", "BlackWidow V4 X", false),
    ("Razer", "Cynosa Chroma", false),
    ("Razer", "Cynosa Lite", false),
    ("Razer", "Cynosa V2", false),
    ("Razer", "DeathStalker V2", false),
    ("Razer", "DeathStalker V2 Pro", false),
    ("Razer", "DeathStalker V2 Pro TKL", false),
    ("Razer", "Huntsman", false),
    ("Razer", "Huntsman Elite", false),
    ("Razer", "Huntsman Mini", false),
    ("Razer", "Huntsman Mini Analog", false),
    ("Razer", "Huntsman Tournament Edition", false),
    ("Razer", "Huntsman V2", false),
    ("Razer", "Huntsman V2 Analog", false),
    ("Razer", "Huntsman V2 Tenkeyless", false),
    ("Razer", "Huntsman V3 Pro", false),
    ("Razer", "Huntsman V3 Pro 8KHz", false),
    ("Razer", "Huntsman V3 Pro Mini", false),
    ("Razer", "Huntsman V3 Pro Tenkeyless", false),
    ("Razer", "Ornata V2", false),
    ("Razer", "Ornata V3", false),
    ("Razer", "Ornata V3 Tenkeyless", false),
    ("Razer", "Ornata V3 X", false),
    ("SteelSeries", "Apex Pro TKL (2023)", false),
    ("SteelSeries", "Apex Pro TKL Gen 3", false),
    ("SteelSeries", "Apex Pro TKL Wireless", false),
    ("SteelSeries", "Apex Pro TKL Wireless (2023)", false),
    ("Wooting", "Wooting 60HE", false),
    ("Wooting", "Wooting 60HE v2", false),
    ("Wooting", "Wooting 60HE+", false),
    ("Wooting", "Wooting 80HE", false),
    ("Wooting", "Wooting 80HE+", false),
    ("Wooting", "Wooting One", false),
    ("Wooting", "Wooting Two", false),
    ("Wooting", "Wooting Two HE", false),
    ("Wooting", "Wooting Two Lekker Edition", false),
    ("Wooting", "Wooting UwU", false),
    ("Wooting", "Wooting UwU RGB", false),
    ("Wuque Studio", "BABAO60 HE", true),
    ("Wuque Studio", "BABAO80 HE", false),
    ("Wuque Studio", "ZOOM TIGA HE", false),
    ("VIA / QMK", "Any VIA-enabled keyboard", true),
];

const SUPPORTED_URL: &str = "https://openmouse.app/supported";

/// True when every one of `words` (already lowercase) appears in the brand or
/// model, so "logi superlight" and "superlight 2" both work.
fn matches(brand: &str, model: &str, words: &[&str]) -> bool {
    words.is_empty() || {
        let haystack = format!("{brand} {model}").to_lowercase();
        words.iter().all(|word| haystack.contains(word))
    }
}

/// A filter button: a real `Button` so it takes keyboard focus, styled like the
/// model chips (round, small medium-weight text, accent tint when picked).
fn filter_button(id: String, label: String, selected: bool, cx: &App) -> Button {
    let fg = cx.theme().foreground;
    let accent = cx.theme().primary;
    let (text, fill, hover, edge) = if selected {
        (accent, Hsla { a: 0.16, ..accent }, Hsla { a: 0.22, ..accent }, accent)
    } else {
        (fg, Hsla { a: 0.04, ..fg }, Hsla { a: 0.10, ..fg }, Hsla { a: 0.45, ..cx.theme().border })
    };
    Button::new(SharedString::from(id))
        .small()
        .custom(ButtonCustomVariant::new(cx).color(fill).foreground(text).hover(hover).active(hover))
        .rounded(px(999.))
        // Set directly: the custom variant fades `color` toward transparent, which hides a faint fill.
        .bg(fill)
        .h_7()
        .px_3()
        .border_1()
        .border_color(edge)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .label(label)
}

impl AppView {
    /// Creating an `InputState` needs `&mut self` and a `Window`; `render_page`
    /// only has `&self`, so `Render::render` calls this first.
    pub(super) fn ensure_supported_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Supported || self.supported_search.is_some() {
            return;
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder("Search brand or model"));
        let changed = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.supported_search = Some((state, changed));
    }

    /// Switches between the mouse and keyboard lists; a picked brand belongs to one list only.
    fn show_supported_keyboards(&mut self, keyboards: bool, cx: &mut Context<Self>) {
        self.supported_keyboards = keyboards;
        self.supported_brand = None;
        cx.notify();
    }

    pub(super) fn render_supported(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let query = self.supported_search.as_ref().map(|(state, _)| state.read(cx).value().to_lowercase()).unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();
        let keyboards = self.supported_keyboards;
        let (list, noun) = if keyboards { (SUPPORTED_KEYBOARDS, "keyboards") } else { (SUPPORTED_MICE, "mice") };
        let picked = self.supported_brand;
        // Search hits across all brands drive the brand counts; `shown` adds the brand filter.
        let hits: Vec<Entry> = list.iter().copied().filter(|(brand, model, _)| matches(brand, model, &words)).collect();
        let shown: Vec<Entry> = hits.iter().copied().filter(|(brand, _, _)| picked.is_none_or(|p| p == *brand)).collect();
        let filtering = picked.is_some() || !words.is_empty();

        let brands = list.chunk_by(|a, b| a.0 == b.0).count();
        let summary = if keyboards {
            let confirmed = list.iter().filter(|e| e.2).count();
            format!(
                "{} keyboards from {brands} brands. {confirmed} are confirmed on real hardware; the rest have a driver that still needs a hardware test.",
                list.len()
            )
        } else {
            format!("{} mice from {brands} brands work with OpenMouse. Plug one in and it shows up on Overview.", list.len())
        };
        let header = h_flex()
            .justify_between()
            .items_start()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Supported devices"))
                    .child(div().text_sm().text_color(muted).child(summary)),
            )
            .child(
                Button::new("supported-site")
                    .ghost()
                    .small()
                    .icon(IconName::Globe)
                    .label("Full list & progress")
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(SUPPORTED_URL))),
            );

        // Same segmented switch as the Marketplace's Plugins / Themes tabs.
        let kinds = h_flex()
            .flex_none()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(Hsla { a: 0.08, ..fg })
            .child(self.chip("supported-kind-mice".into(), "Mice".into(), !keyboards, cx, |this, cx| {
                this.show_supported_keyboards(false, cx)
            }))
            .child(self.chip("supported-kind-keyboards".into(), "Keyboards".into(), keyboards, cx, |this, cx| {
                this.show_supported_keyboards(true, cx)
            }));
        let search_row = h_flex()
            .gap_2()
            .items_center()
            .children(self.supported_search.as_ref().map(|(state, _)| {
                div().flex_1().min_w_0().child(
                    Input::new(state).cleanable(true).prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted)),
                )
            }))
            .child(kinds);

        let mut brand_row = h_flex().flex_wrap().gap_2().child(
            filter_button("brand-all".into(), format!("All {}", hits.len()), picked.is_none(), cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.supported_brand = None;
                    cx.notify();
                },
            )),
        );
        for group in hits.chunk_by(|a, b| a.0 == b.0) {
            let brand = group[0].0;
            brand_row = brand_row.child(
                filter_button(format!("brand-{brand}"), format!("{brand} {}", group.len()), picked == Some(brand), cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Clicking the picked brand again goes back to all.
                        this.supported_brand = if this.supported_brand == Some(brand) { None } else { Some(brand) };
                        cx.notify();
                    })),
            );
        }
        // A picked brand with no search hits keeps its button, so it can still be unpicked.
        if let Some(brand) = picked.filter(|p| !hits.iter().any(|(b, _, _)| b == p)) {
            brand_row = brand_row.child(filter_button(format!("brand-{brand}"), format!("{brand} 0"), true, cx).on_click(
                cx.listener(|this, _, _, cx| {
                    this.supported_brand = None;
                    cx.notify();
                }),
            ));
        }

        let clear = |cx: &mut Context<Self>| {
            Button::new("supported-clear").ghost().small().label("Clear filters").on_click(cx.listener(
                |this, _, window, cx| {
                    this.supported_brand = None;
                    if let Some((state, _)) = &this.supported_search {
                        state.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    cx.notify();
                },
            ))
        };

        let mut results = div().flex().flex_col().gap_4();
        if shown.is_empty() {
            results = results.child(
                panel(cx)
                    .items_center()
                    .gap_2()
                    .py_8()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("No supported {noun} match")))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("It may still be in progress. Check the full list, or ask on Discord."),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(clear(cx))
                            .child(
                                Button::new("supported-empty-site")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Globe)
                                    .label("openmouse.app/supported")
                                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(SUPPORTED_URL))),
                            ),
                    ),
            );
        } else {
            if filtering {
                results = results.child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(muted).child(format!("Showing {} of {}", shown.len(), list.len())))
                        .child(clear(cx)),
                );
            }
            let chips = |models: Vec<&'static str>, color: Hsla| {
                h_flex().flex_wrap().gap_2().children(models.into_iter().map(move |model| {
                    div()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .border_color(Hsla { a: 0.45, ..border })
                        .bg(Hsla { a: 0.04, ..fg })
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .child(model)
                }))
            };
            for group in shown.chunk_by(|a, b| a.0 == b.0) {
                let (confirmed, untested): (Vec<Entry>, Vec<Entry>) = group.iter().partition(|e| e.2);
                let mut card = panel(cx).gap_3().child(
                    h_flex()
                        .gap_2()
                        .items_baseline()
                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(group[0].0))
                        .child(div().text_xs().text_color(muted).child(group.len().to_string())),
                );
                if !confirmed.is_empty() {
                    card = card.child(chips(confirmed.iter().map(|e| e.1).collect(), fg));
                }
                if !untested.is_empty() {
                    card = card
                        .child(div().text_xs().text_color(muted).child("Driver ready, not yet confirmed on hardware"))
                        .child(chips(untested.iter().map(|e| e.1).collect(), muted));
                }
                results = results.child(card);
            }
        }

        div()
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w_full()
                    .max_w(px(860.))
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(header)
                    .child(search_row)
                    .child(brand_row)
                    .child(results),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{matches, SUPPORTED_KEYBOARDS, SUPPORTED_MICE};

    #[test]
    fn each_brand_is_one_group() {
        for list in [SUPPORTED_MICE, SUPPORTED_KEYBOARDS] {
            let mut seen = Vec::new();
            for group in list.chunk_by(|a, b| a.0 == b.0) {
                assert!(!seen.contains(&group[0].0), "{} appears in two groups", group[0].0);
                seen.push(group[0].0);
            }
        }
    }

    #[test]
    fn search_matches_every_word_in_any_order() {
        let mouse = ("Logitech", "PRO X SUPERLIGHT 2");
        assert!(matches(mouse.0, mouse.1, &["superlight", "2"]));
        assert!(matches(mouse.0, mouse.1, &["logi", "superlight"]));
        assert!(matches(mouse.0, mouse.1, &[]));
        assert!(!matches(mouse.0, mouse.1, &["razer", "superlight"]));
    }
}
