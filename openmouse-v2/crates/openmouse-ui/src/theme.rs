use crate::state::AppState;
use rune::{Color, TextStyle};
use rune_kit::{DialogMetrics, Kit, PaletteSeed, PopupBackdrop};

// Fallback seeds (used when no Omarchy seed is loaded). Dark is deep obsidian, not Catppuccin
// Mocha's blue-grey — the canvas must read as a near-black instrument surface.
pub const CATPPUCCIN_MOCHA_SEED: ([u8; 3], [u8; 3], [u8; 3]) =
    ([0x14, 0x14, 0x1b], [0xec, 0xec, 0xf1], [0x89, 0xb4, 0xfa]);
pub const CATPPUCCIN_LATTE_SEED: ([u8; 3], [u8; 3], [u8; 3]) =
    ([0xf4, 0xf4, 0xf7], [0x19, 0x19, 0x20], [0x2f, 0x6f, 0xed]);

/// sRGB bytes -> linear-light `Color`. This MUST go through `rune::color::hex`, which applies
/// the sRGB transfer curve. Feeding raw `byte/255.0` channels (the old code) treated sRGB
/// values as linear and gamma-lifted every color at render (dark canvas became muddy grey).
fn color(c: [u8; 3]) -> Color {
    rune::color::hex(&format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
        .unwrap_or(Color::WHITE)
}

/// Hex literal -> `Color` (correct sRGB conversion), for plane constants.
pub fn hex_color(s: &str) -> Color {
    rune::color::hex(s).unwrap_or(Color::WHITE)
}

/// Shift a color along OKLab lightness (negative darkens), keeping hue/chroma/alpha.
fn shade(c: Color, dl: f32) -> Color {
    let [l, a, b, al] = c.to_oklab();
    Color::from_oklab([(l + dl).clamp(0.0, 1.0), a, b, al])
}

// --- Type scale (Precision Hardware Instrument) -------------------------------------------

/// Hero telemetry numerals (DPI / Hz / %): 26pt semibold tabular.
pub const HERO: TextStyle = TextStyle::new(26.0, 600.0)
    .lh(30.0)
    .features("'tnum' 1");
/// Page / device title: 20pt semibold.
pub const TITLE: TextStyle = TextStyle::new(20.0, 600.0).lh(24.0);
/// Section micro-headers: 10.5pt semibold uppercase, letter-spaced (caller uppercases text).
pub const MICRO: TextStyle = TextStyle::new(10.5, 600.0).lh(14.0).tracking(0.9);
/// Secondary metadata: 11.5pt regular.
pub const META: TextStyle = TextStyle::new(11.5, 400.0).lh(16.0);
/// Mono metadata (VID:PID, paths, values): 11.5pt monospace.
pub const MONO_META: TextStyle = TextStyle::new(11.5, 400.0).lh(16.0).mono();

/// 1pt top-edge specular highlight for floating/recessed surfaces:
/// white @6% on dark, white @65% on light (over pale fills it reads as a sheen line).
pub fn specular_top(k: &Kit) -> Color {
    if k.dark {
        Color::WHITE.alpha(0.06)
    } else {
        Color::WHITE.alpha(0.65)
    }
}

/// Translucent accent wash under chart traces (DPI curve, lab scopes): accent @10%.
pub fn chart_area_fill(k: &Kit) -> Color {
    k.c.bg_accent.alpha(0.10)
}

/// Subtle chart gridline color: foreground @6%.
pub fn chart_grid(k: &Kit) -> Color {
    k.c.text_base.alpha(0.06)
}

pub fn seed_rgb(seed: &openmouse_core::engine::OmarchyThemeSeed) -> ([u8; 3], [u8; 3], [u8; 3]) {
    (seed.bg, seed.fg, seed.accent)
}

pub fn build_kit(state: &AppState, system_dark: bool) -> Kit {
    let (bg8, fg8, accent8) = if state.settings.sync_omarchy_theme {
        match &state.omarchy_theme {
            Some(seed) => seed_rgb(seed),
            None if system_dark => CATPPUCCIN_MOCHA_SEED,
            None => CATPPUCCIN_LATTE_SEED,
        }
    } else if system_dark {
        CATPPUCCIN_MOCHA_SEED
    } else {
        CATPPUCCIN_LATTE_SEED
    };
    let bg = color(bg8);
    let fg = color(fg8);
    let accent = color(accent8);
    let mut kit = Kit::from_palette(PaletteSeed { bg, fg, accent });
    let dark = kit.dark;

    // Two-plane surfaces: canvas is the exact seed background; the rail (`bg_deep`, also the
    // fill our shell paints for the left rail) is that background darkened one step.
    kit.c.page = bg;
    kit.c.bg_base = bg;
    kit.c.bg_deep = shade(bg, if dark { -0.045 } else { -0.035 });

    // Hover must be visible at a glance (was near-invisible over the canvas).
    kit.c.hover = fg.alpha(if dark { 0.15 } else { 0.10 });

    // Hairline borders: white @7% on dark, black @8% on light.
    if dark {
        kit.c.border_muted = Color::WHITE.alpha(0.05);
        kit.c.border_base = Color::WHITE.alpha(0.07);
        kit.c.border_weak = Color::WHITE.alpha(0.07);
        kit.c.border_strong = Color::WHITE.alpha(0.14);
        kit.c.std_border = Color::WHITE.alpha(0.10);
    } else {
        kit.c.border_muted = Color::BLACK.alpha(0.05);
        kit.c.border_base = Color::BLACK.alpha(0.08);
        kit.c.border_weak = Color::BLACK.alpha(0.08);
        kit.c.border_strong = Color::BLACK.alpha(0.16);
        kit.c.std_border = Color::BLACK.alpha(0.12);
    }

    // Dialogs sit on a deep dim, not the old 30% wash.
    kit.c.scrim = Color::BLACK.alpha(0.55);

    // Accent is spent on the primary (Submit) button and the focus ring only.
    kit.c.bg_icon_button_contrast = accent;
    kit.c.submit_fg = if accent.luminance() > 0.28 {
        hex_color("#14141b")
    } else {
        Color::WHITE
    };
    kit.c.border_focus = accent;

    // Type scale: kit components inherit these; our views use the constants above directly.
    kit.ty.ui = TextStyle::new(13.0, 400.0).lh(18.0);
    kit.ty.ui_medium = TextStyle::new(13.0, 500.0).lh(18.0);
    kit.ty.ui_compact = TextStyle::new(13.0, 400.0).lh(16.0);
    kit.ty.small = META;
    kit.ty.small_medium = TextStyle::new(11.5, 500.0).lh(16.0);
    kit.ty.body = TextStyle::new(13.0, 400.0).lh(20.0);
    kit.ty.body_medium = TextStyle::new(13.0, 600.0).lh(20.0);
    kit.ty.text_small = TextStyle::new(13.0, 400.0).lh(19.5);
    kit.ty.text_small_medium = TextStyle::new(13.0, 500.0).lh(19.5);
    kit.ty.text_xsmall = TextStyle::new(12.0, 400.0).lh(18.0);
    kit.ty.text_xsmall_medium = TextStyle::new(12.0, 500.0).lh(18.0);
    kit.ty.mono = TextStyle::new(12.0, 400.0).mono().lh(18.0);

    // Dialogs: 20pt padding, tighter title.
    kit.metrics.dialog = Some(DialogMetrics {
        radius: 10.0,
        padding: 20.0,
        title: Some(TextStyle::new(15.0, 600.0).lh(20.0)),
    });
    if state.settings.blur > 0 {
        let sigma = (state.settings.blur as f32).clamp(8.0, 48.0);
        kit.metrics.popup_backdrop = Some(PopupBackdrop::frosted(sigma, 0.82));
    }
    if state.settings.compact_density {
        kit.metrics.disclosure_header_height = Some(26.0);
    }
    kit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_luminance_flips_with_light_seed() {
        let mut state = AppState::new();
        state.settings.sync_omarchy_theme = true;
        state.omarchy_theme = None;
        let dark = build_kit(&state, true);
        assert!(dark.c.page.luminance() < 0.2, "fallback page luminance {}", dark.c.page.luminance());
        // sRGB bytes must survive the round trip: page hex renders back as the authored seed.
        assert_eq!(dark.c.page.hex(), "#14141bff", "dark page hex {}", dark.c.page.hex());
        state.omarchy_theme = Some(openmouse_core::engine::OmarchyThemeSeed {
            theme_name: "catppuccin-latte".into(),
            bg: CATPPUCCIN_LATTE_SEED.0,
            fg: CATPPUCCIN_LATTE_SEED.1,
            accent: CATPPUCCIN_LATTE_SEED.2,
            is_light: true,
        });
        let light = build_kit(&state, true);
        assert!(light.c.page.luminance() > 0.7, "latte page luminance {}", light.c.page.luminance());
        assert_eq!(light.c.page.hex(), "#f4f4f7ff", "light page hex {}", light.c.page.hex());
    }
}