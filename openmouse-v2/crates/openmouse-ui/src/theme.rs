use crate::state::AppState;
use rune::{Color, TextStyle};
use rune_kit::{DialogMetrics, Kit, PaletteSeed, PopupBackdrop};

// Fallback seeds (used when no Omarchy seed is loaded). Dark is deep obsidian, not Catppuccin
// Mocha's blue-grey — the canvas must read as a near-black instrument surface. Accents are
// Signal Orange (S-Class §2.2), not Catppuccin periwinkle; a synced Omarchy theme still
// supplies its own accent by design.
pub const CATPPUCCIN_MOCHA_SEED: ([u8; 3], [u8; 3], [u8; 3]) =
    ([0x14, 0x14, 0x1b], [0xec, 0xec, 0xf1], [0xf9, 0x73, 0x16]);
pub const CATPPUCCIN_LATTE_SEED: ([u8; 3], [u8; 3], [u8; 3]) =
    ([0xf4, 0xf4, 0xf7], [0x19, 0x19, 0x20], [0xea, 0x58, 0x0c]);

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
pub fn shade(c: Color, dl: f32) -> Color {
    let [l, a, b, al] = c.to_oklab();
    Color::from_oklab([(l + dl).clamp(0.0, 1.0), a, b, al])
}

// --- Type scale (Precision Hardware Instrument) -------------------------------------------

/// Hero telemetry numerals (DPI / Hz / %): 28pt monospace tabular (spec: 28–32pt mono).
pub const HERO: TextStyle = TextStyle::new(28.0, 600.0)
    .lh(32.0)
    .mono()
    .features("'tnum' 1");
/// Page / device title: 20pt semibold.
pub const TITLE: TextStyle = TextStyle::new(20.0, 600.0).lh(24.0);
/// Section micro-headers: 10.5pt semibold uppercase, letter-spaced (caller uppercases text).
pub const MICRO: TextStyle = TextStyle::new(10.5, 600.0).lh(14.0).tracking(0.9);
/// Secondary metadata: 11pt regular (spec meta tier).
pub const META: TextStyle = TextStyle::new(11.0, 400.0).lh(15.0);
/// Mono metadata (VID:PID, paths, values): 11pt monospace.
pub const MONO_META: TextStyle = TextStyle::new(11.0, 400.0).lh(15.0).mono();

/// Solid destructive fill (`danger.solid`): muted red, always paired with white text —
/// never red ink on a neutral surface.
pub const DANGER_SOLID_HEX: &str = "#c42b3b";
/// Destructive hover fill (darker step of `danger.solid`, S-Class §2.1).
pub const DANGER_HOVER_HEX: &str = "#a82230";

/// `bg.selected` fill: accent at 16% opacity.
pub fn selected_fill(k: &Kit) -> Color {
    k.c.bg_accent.alpha(0.16)
}

/// `bg.selected` border: 1px accent at 40% opacity (pair with a 2px solid accent edge
/// on list rows that need a stronger selection cue).
pub fn selected_border(k: &Kit) -> Color {
    k.c.bg_accent.alpha(0.40)
}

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

/// Map the persisted font-smoothing setting to Rune's rasterisation mode.
pub fn font_smoothing_mode(name: &str) -> rune::FontSmoothing {
    match name {
        "windfoil-chromium" => rune::FontSmoothing::WindfoilChromium,
        "windfoil-rgb" => rune::FontSmoothing::WindfoilRgb,
        _ => rune::FontSmoothing::Windfoil,
    }
}

pub fn seed_rgb(seed: &openmouse_core::engine::OmarchyThemeSeed) -> ([u8; 3], [u8; 3], [u8; 3]) {
    (seed.bg, seed.fg, seed.accent)
}

pub fn build_kit(state: &AppState, system_dark: bool) -> Kit {
    let manual_preset = crate::themes_catalog::find_theme(&state.settings.theme_preset);
    let has_manual_preset = state.settings.theme_preset != "default" && !state.settings.theme_preset.is_empty();
    // Effective darkness: an active Omarchy seed wins; else explicit manual preset;
    // else theme_force_dark override; else OS preference.
    let effective_dark = if state.settings.sync_omarchy_theme {
        match &state.omarchy_theme {
            Some(seed) => !seed.is_light,
            None if has_manual_preset => !manual_preset.is_light,
            None => state.settings.theme_force_dark.unwrap_or(system_dark),
        }
    } else if let Some(forced) = state.settings.theme_force_dark {
        if has_manual_preset && manual_preset.is_light == !forced {
            !manual_preset.is_light
        } else {
            forced
        }
    } else if has_manual_preset {
        !manual_preset.is_light
    } else {
        system_dark
    };
    let (bg8, fg8, accent8) = if state.settings.sync_omarchy_theme {
        match &state.omarchy_theme {
            Some(seed) => seed_rgb(seed),
            None if has_manual_preset => (manual_preset.bg, manual_preset.fg, manual_preset.accent),
            None if effective_dark => CATPPUCCIN_MOCHA_SEED,
            None => CATPPUCCIN_LATTE_SEED,
        }
    } else if has_manual_preset && (!effective_dark == manual_preset.is_light || state.settings.theme_force_dark.is_none()) {
        (manual_preset.bg, manual_preset.fg, manual_preset.accent)
    } else if effective_dark {
        CATPPUCCIN_MOCHA_SEED
    } else {
        CATPPUCCIN_LATTE_SEED
    };
    let bg = color(bg8);
    let fg = color(fg8);
    let accent = color(accent8);
    let mut kit = Kit::from_palette(PaletteSeed { bg, fg, accent });
    let dark = kit.dark;

    // Contrast law (spec §2/§6): muted and faint text must hold >= 4.5:1 even on the
    // lightest (light theme) / darkest (dark theme) surface they sit on — accent-selected
    // rows and the rail included. The kit solves muted/faint against the page only
    // (4.5:1 / 3:1 floors), which fails on those surfaces, so walk OKLab lightness
    // until the luminance clears the threshold for the theme direction.
    if dark {
        // vs page (L≈0.01) L >= ~0.21 would do, but faint also sits on layer_02
        // surfaces (L≈0.038, e.g. Empty pills): needs L >= ~0.38 for 4.5:1 there.
        let mut faint = kit.c.text_faint;
        for _ in 0..20 {
            if faint.luminance() >= 0.38 { break; }
            faint = shade(faint, 0.02);
        }
        kit.c.text_faint = faint;
    } else {
        // vs accent-selected surface (L≈0.66): text needs L <= ~0.105 for 4.5:1.
        let mut muted = kit.c.text_muted;
        for _ in 0..16 {
            if muted.luminance() <= 0.085 { break; }
            muted = shade(muted, -0.02);
        }
        kit.c.text_muted = muted;
        let mut faint = kit.c.text_faint;
        for _ in 0..16 {
            if faint.luminance() <= 0.105 { break; }
            faint = shade(faint, -0.02);
        }
        kit.c.text_faint = faint;
    }

    // Two-plane surfaces: canvas is the exact seed background; the rail (`bg_deep`, also the
    // fill our shell paints for the left rail) is that background darkened one step.
    kit.c.page = bg;
    kit.c.bg_base = bg;
    kit.c.bg_deep = shade(bg, if dark { -0.045 } else { -0.035 });

    // Hover must be visible at a glance (was near-invisible over the canvas).
    kit.c.hover = fg.alpha(if dark { 0.15 } else { 0.10 });

    // Hairline borders (`border.subtle`): white @8% on dark, black @8% on light.
    if dark {
        kit.c.border_muted = Color::WHITE.alpha(0.05);
        kit.c.border_base = Color::WHITE.alpha(0.08);
        kit.c.border_weak = Color::WHITE.alpha(0.08);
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
    // Ink on solid accent: whichever of dark-ink/white contrasts more (≥4.5:1 for
    // both hardware accents; a luminance threshold alone picks wrong on mid accents).
    kit.c.submit_fg = {
        let dark_ink = hex_color("#14141b");
        let ratio = |fg: Color| {
            let (a, b) = (fg.luminance(), accent.luminance());
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        if ratio(dark_ink) >= ratio(Color::WHITE) { dark_ink } else { Color::WHITE }
    };
    // Focus ring (`border.focus`): solid accent at 85% opacity (kit draws the 2px ring).
    kit.c.border_focus = accent.alpha(0.85);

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

    // Dialogs: 20pt padding, tighter title, 8pt card radius.
    kit.metrics.dialog = Some(DialogMetrics {
        radius: 8.0,
        padding: 20.0,
        title: Some(TextStyle::new(15.0, 600.0).lh(20.0)),
    });
    // Reduce Motion: kit springs snap to target instead of animating (the view-level
    // `cx.reduced_motion` covers Rune-native motion; this covers kit-internal springs).
    if state.settings.reduce_motion {
        let instant = rune::tok::motion::INSTANT;
        kit.motion.control = instant;
        kit.motion.overlay = instant;
        kit.motion.disclosure = instant;
    }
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

    #[test]
    fn font_smoothing_modes_map() {
        assert_eq!(font_smoothing_mode("windfoil"), rune::FontSmoothing::Windfoil);
        assert_eq!(font_smoothing_mode("windfoil-chromium"), rune::FontSmoothing::WindfoilChromium);
        assert_eq!(font_smoothing_mode("windfoil-rgb"), rune::FontSmoothing::WindfoilRgb);
        assert_eq!(font_smoothing_mode("bogus"), rune::FontSmoothing::Windfoil);
    }

    #[test]
    fn fallback_accent_ink_contrast() {
        fn ratio(a: Color, b: Color) -> f32 {
            let (x, y) = (a.luminance(), b.luminance());
            (x.max(y) + 0.05) / (x.min(y) + 0.05)
        }
        let mut state = AppState::new();
        state.omarchy_theme = None;
        state.settings.sync_omarchy_theme = false;
        for dark in [true, false] {
            let kit = build_kit(&state, dark);
            let r = ratio(kit.c.submit_fg, kit.c.bg_accent);
            assert!(r >= 4.5, "accent ink contrast {r} (dark={dark})");
            // Signal Orange, not periwinkle.
            assert!(kit.c.bg_accent.hex().contains("f97316") || kit.c.bg_accent.hex().contains("ea580c"), "accent {}", kit.c.bg_accent.hex());
        }
    }

    #[test]
    fn theme_force_dark_overrides_system_and_reduce_motion_snaps() {
        let mut state = AppState::new();
        state.omarchy_theme = None;
        state.settings.sync_omarchy_theme = false;
        state.settings.theme_force_dark = Some(false);
        let light = build_kit(&state, true);
        assert!(light.c.page.luminance() > 0.7, "forced light luminance {}", light.c.page.luminance());
        state.settings.theme_force_dark = Some(true);
        let dark = build_kit(&state, false);
        assert!(dark.c.page.luminance() < 0.2, "forced dark luminance {}", dark.c.page.luminance());
        state.settings.reduce_motion = true;
        let snapped = build_kit(&state, true);
        assert_eq!(snapped.motion.control, rune::tok::motion::INSTANT);
        assert_eq!(snapped.motion.overlay, rune::tok::motion::INSTANT);
    }
}