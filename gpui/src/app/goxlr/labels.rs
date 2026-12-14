//! Names and value tables, as goxlr-utility's UI shows them.

use openmouse_goxlr::types::*;

pub(in crate::app) fn channel_label(channel: ChannelName) -> &'static str {
    match channel {
        ChannelName::Mic => "Mic",
        ChannelName::LineIn => "Line in",
        ChannelName::Console => "Console",
        ChannelName::System => "System",
        ChannelName::Game => "Game",
        ChannelName::Chat => "Chat",
        ChannelName::Sample => "Sample",
        ChannelName::Music => "Music",
        ChannelName::Headphones => "Headphones",
        ChannelName::MicMonitor => "Mic monitor",
        ChannelName::LineOut => "Line out",
    }
}

pub(in crate::app) fn submix_label(channel: SubMixChannelName) -> &'static str {
    channel_label(submix_channel(channel))
}

pub(in crate::app) fn submix_channel(channel: SubMixChannelName) -> ChannelName {
    match channel {
        SubMixChannelName::Mic => ChannelName::Mic,
        SubMixChannelName::LineIn => ChannelName::LineIn,
        SubMixChannelName::Console => ChannelName::Console,
        SubMixChannelName::System => ChannelName::System,
        SubMixChannelName::Game => ChannelName::Game,
        SubMixChannelName::Chat => ChannelName::Chat,
        SubMixChannelName::Sample => ChannelName::Sample,
        SubMixChannelName::Music => ChannelName::Music,
    }
}

pub(in crate::app) fn input_label(input: InputDevice) -> &'static str {
    match input {
        InputDevice::Microphone => "Mic",
        InputDevice::Chat => "Chat",
        InputDevice::Music => "Music",
        InputDevice::Game => "Game",
        InputDevice::Console => "Console",
        InputDevice::LineIn => "Line in",
        InputDevice::System => "System",
        InputDevice::Samples => "Sample",
    }
}

pub(in crate::app) fn output_label(output: OutputDevice) -> &'static str {
    match output {
        OutputDevice::Headphones => "Headphones",
        OutputDevice::BroadcastMix => "Stream mix",
        OutputDevice::StreamMix2 => "Stream mix 2",
        OutputDevice::ChatMic => "Chat mic",
        OutputDevice::Sampler => "Sampler",
        OutputDevice::LineOut => "Line out",
    }
}

pub(in crate::app) fn mute_label(value: MuteFunction) -> String {
    let target = match value {
        MuteFunction::All => return super::tr("Mute to all").into(),
        MuteFunction::ToStream => "Stream mix",
        MuteFunction::ToStream2 => "Stream mix 2",
        MuteFunction::ToStreams => "Stream mixes 1 and 2",
        MuteFunction::ToVoiceChat => "Chat mic",
        MuteFunction::ToPhones => "Headphones",
        MuteFunction::ToLineOut => "Line out",
    };
    super::trf("Mute to {}", &[super::tr(target)])
}

pub(in crate::app) fn mute_state_label(value: MuteState) -> &'static str {
    super::tr(match value {
        MuteState::Unmuted => "Unmuted",
        MuteState::MutedToX => "Muted to target",
        MuteState::MutedToAll => "Muted to all",
    })
}

pub(in crate::app) fn fader_number(fader: FaderName) -> usize {
    super::index_of(fader) + 1
}

pub(in crate::app) fn button_label(button: Button) -> String {
    let name = format!("{button}");
    if let Some(n) = name.strip_prefix("Fader").and_then(|rest| rest.chars().next()) {
        return super::trf("Fader {} mute", &[&n.to_string()]);
    }
    if let Some(n) = name.strip_prefix("EffectSelect") {
        return super::trf("Preset {}", &[n]);
    }
    if let Some(bank) = name.strip_prefix("SamplerSelect") {
        return super::trf("Bank {}", &[bank]);
    }
    super::tr(match button {
        Button::Bleep => "Bleep",
        Button::Cough => "Cough button",
        Button::EffectFx => "Effects",
        Button::EffectMegaphone => "Megaphone",
        Button::EffectRobot => "Robot",
        Button::EffectHardTune => "Hard tune",
        Button::SamplerClear => "Clear",
        Button::SamplerTopLeft => "Top left",
        Button::SamplerTopRight => "Top right",
        Button::SamplerBottomLeft => "Bottom left",
        _ => "Bottom right",
    })
    .into()
}

pub(in crate::app) fn sample_button_label(button: SampleButtons) -> &'static str {
    super::tr(match button {
        SampleButtons::TopLeft => "Top left",
        SampleButtons::TopRight => "Top right",
        SampleButtons::BottomLeft => "Bottom left",
        SampleButtons::BottomRight => "Bottom right",
    })
}

pub(in crate::app) fn playback_label(mode: SamplePlaybackMode) -> &'static str {
    super::tr(match mode {
        SamplePlaybackMode::PlayNext => "Play next",
        SamplePlaybackMode::PlayStop => "Play and stop",
        SamplePlaybackMode::PlayFade => "Play and fade out",
        SamplePlaybackMode::StopOnRelease => "Stop on release",
        SamplePlaybackMode::FadeOnRelease => "Fade out on release",
        SamplePlaybackMode::Loop => "Loop",
    })
}

pub(in crate::app) fn words(name: impl std::fmt::Display) -> String {
    let name = name.to_string();
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    super::tr(&out).to_string()
}

pub(in crate::app) fn hz(value: f32) -> String {
    if value >= 1000.0 {
        format!("{} kHz", (value / 100.0).round() / 10.0)
    } else {
        format!("{} Hz", (value * 10.0).round() / 10.0)
    }
}

pub(in crate::app) fn band_label(band: impl std::fmt::Display) -> String {
    let name = band.to_string();
    let digits = name.trim_start_matches("Equalizer").trim_end_matches("Hz");
    match digits.strip_suffix('K') {
        Some(k) => format!("{k} kHz"),
        None => format!("{digits} Hz"),
    }
}

pub(in crate::app) fn db(value: f32) -> String {
    format!("{} dB", value.round())
}

pub(in crate::app) fn pct(value: f32) -> String {
    format!("{}%", value.round())
}

pub(in crate::app) fn ms(value: f32) -> String {
    format!("{} ms", value.round())
}

pub(in crate::app) fn signed(value: f32) -> String {
    let value = value.round();
    if value > 0.0 {
        format!("+{value}")
    } else {
        format!("{value}")
    }
}

pub(in crate::app) fn volume(raw: f32) -> String {
    pct((raw / 255.0 * 100.0).round())
}

pub(in crate::app) const GATE_TIMES_MS: [u16; 46] = [
    10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200, 250, 300, 350, 400, 450, 500, 550, 600,
    650, 700, 750, 800, 850, 900, 950, 1000, 1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000,
];
pub(in crate::app) const COMPRESSOR_RATIOS: [f32; 15] = [1.0, 1.1, 1.2, 1.4, 1.6, 1.8, 2.0, 2.5, 3.2, 4.0, 5.6, 8.0, 16.0, 32.0, 64.0];
pub(in crate::app) const COMPRESSOR_ATTACK_MS: [u16; 20] = [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 16, 18, 20, 23, 26, 30, 35, 40];
pub(in crate::app) const COMPRESSOR_RELEASE_MS: [u16; 20] =
    [0, 15, 25, 35, 45, 55, 65, 75, 85, 100, 115, 140, 170, 230, 340, 680, 1000, 1500, 2000, 3000];
pub(in crate::app) const ROBOT_WIDTHS: [f32; 33] = [
    0.1, 0.11, 0.12, 0.14, 0.18, 0.22, 0.25, 0.28, 0.31, 0.35, 0.4, 0.46, 0.54, 0.63, 0.74, 0.87, 1.0, 1.18, 1.36, 1.56, 1.79, 2.04,
    2.34, 2.68, 3.09, 3.58, 4.16, 4.84, 5.64, 6.57, 7.61, 8.77, 10.0,
];
const ROBOT_LOW_HZ: [u16; 85] = [
    20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 44, 45, 46, 48, 49, 50, 52, 53, 55, 57,
    58, 60, 62, 63, 65, 67, 69, 71, 73, 76, 78, 80, 82, 85, 87, 90, 92, 95, 98, 101, 104, 107, 110, 113, 116, 120, 123, 127, 131, 135,
    138, 143, 147, 151, 155, 160, 165, 170, 174, 180, 185, 190, 196, 202, 207, 214, 220, 226, 233, 240, 247, 254,
];
const ROBOT_MID_HZ: [u16; 99] = [
    240, 247, 254, 261, 269, 277, 285, 293, 302, 311, 320, 329, 339, 349, 359, 370, 381, 392, 403, 415, 427, 440, 453, 466, 479, 494,
    508, 523, 538, 554, 570, 587, 604, 622, 640, 659, 678, 698, 718, 739, 761, 783, 806, 830, 854, 879, 905, 932, 959, 987, 1016, 1046,
    1076, 1108, 1140, 1174, 1208, 1244, 1280, 1318, 1356, 1396, 1437, 1479, 1522, 1567, 1613, 1660, 1709, 1759, 1810, 1863, 1918, 1974,
    2032, 2091, 2153, 2216, 2281, 2348, 2416, 2487, 2560, 2635, 2712, 2792, 2874, 2958, 3044, 3134, 3225, 3320, 3417, 3517, 3620, 3726,
    3836, 3948, 4064,
];
const ROBOT_HIGH_HZ: [u16; 59] = [
    3836, 3948, 4064, 4183, 4305, 4432, 4561, 4695, 4833, 4974, 5120, 5270, 5424, 5583, 5747, 5915, 6089, 6267, 6451, 6640, 6834, 7035,
    7241, 7453, 7617, 7896, 8127, 8366, 8611, 8863, 9123, 9390, 9665, 9948, 10240, 10540, 10849, 11167, 11494, 11831, 12177, 12534,
    12902, 13280, 13996, 14069, 14482, 14906, 15343, 15792, 16255, 16731, 17222, 17726, 18246, 18780, 19331, 19897, 20480,
];

pub(in crate::app) fn robot_freq(range: RobotRange) -> (f32, f32) {
    match range {
        RobotRange::Low => (0.0, 88.0),
        RobotRange::Medium => (86.0, 184.0),
        RobotRange::High => (182.0, 240.0),
    }
}

pub(in crate::app) fn robot_hz(range: RobotRange, raw: f32) -> String {
    let raw = raw.round() as usize;
    let hz = match range {
        RobotRange::Low => {
            let index = match raw {
                0 => 0,
                1 | 2 => 3,
                3 => 7,
                n => n + 4,
            };
            ROBOT_LOW_HZ.get(index.min(ROBOT_LOW_HZ.len() - 1)).copied()
        }
        RobotRange::Medium => raw.checked_sub(86).and_then(|i| ROBOT_MID_HZ.get(i).copied()),
        RobotRange::High => raw.checked_sub(182).and_then(|i| ROBOT_HIGH_HZ.get(i).copied()),
    };
    hz.map_or_else(|| raw.to_string(), |hz| self::hz(hz as f32))
}

/// Pitch knob range and the semitones a raw value means; with hard tune on,
/// the daemon only takes whole knob steps.
pub(in crate::app) fn pitch_range(style: PitchStyle, hard_tune: bool) -> ((f32, f32, f32), f32) {
    if hard_tune {
        let max = if style == PitchStyle::Narrow { 1.0 } else { 2.0 };
        return ((-max, max, 1.0), 12.0);
    }
    match style {
        PitchStyle::Narrow => ((-24.0, 24.0, 2.0), 0.5),
        PitchStyle::Wide => ((-24.0, 24.0, 1.0), 1.0),
    }
}

pub(in crate::app) fn gender_range(style: GenderStyle) -> f32 {
    match style {
        GenderStyle::Narrow => 12.0,
        GenderStyle::Medium => 25.0,
        GenderStyle::Wide => 50.0,
    }
}

/// Fine-tune frequency limits the daemon enforces per EQ band.
pub(in crate::app) fn eq_freq_range_mini(band: MiniEqFrequencies) -> (f32, f32, f32) {
    match band {
        MiniEqFrequencies::Equalizer90Hz => (30.0, 90.0, 1.0),
        MiniEqFrequencies::Equalizer250Hz => (100.0, 300.0, 1.0),
        MiniEqFrequencies::Equalizer500Hz => (310.0, 800.0, 10.0),
        MiniEqFrequencies::Equalizer1KHz => (800.0, 2500.0, 10.0),
        MiniEqFrequencies::Equalizer3KHz => (2600.0, 5000.0, 100.0),
        MiniEqFrequencies::Equalizer8KHz => (5100.0, 18000.0, 100.0),
    }
}

pub(in crate::app) fn eq_freq_range_full(index: usize, below: Option<f32>, above: Option<f32>) -> (f32, f32, f32) {
    let (min, max, step) = match index {
        0..=3 => (30.0, 300.0, 0.5),
        4..=6 => (300.0, 2000.0, 100.0),
        _ => (2000.0, 18000.0, 100.0),
    };
    let low = below.map_or(min, |f| f.clamp(min, max));
    (low, above.map_or(max, |f| f.clamp(low, max)), step)
}

pub(in crate::app) fn compressor_amount_values(amount: f32) -> (i8, i8) {
    let threshold = -((amount / 100.0) * 40.0).round();
    let makeup = if amount == 0.0 { 0.0 } else { (-6.0 + (threshold * -3.0) / 4.0).round() };
    (threshold as i8, makeup as i8)
}

pub(in crate::app) fn compressor_amount(threshold: i8) -> f32 {
    100.0 - (((threshold as f32 + 40.0) / 40.0) * 100.0).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_as_words() {
        assert_eq!(words(ReverbStyle::DarkBloom), "Dark bloom");
        assert_eq!(band_label(EqFrequencies::Equalizer1KHz), "1 kHz");
        assert_eq!(band_label(MiniEqFrequencies::Equalizer90Hz), "90 Hz");
        assert_eq!(button_label(Button::Fader3Mute), "Fader 3 mute");
        assert_eq!(button_label(Button::EffectSelect2), "Preset 2");
        assert_eq!(button_label(Button::SamplerSelectB), "Bank B");
        assert_eq!(hz(1500.0), "1.5 kHz");
        assert_eq!(super::super::trf("{} · Profile {} · Mic profile {}", &["GoXLR", "a{}b", "c"]), "GoXLR · Profile a{}b · Mic profile c");
    }

    #[test]
    fn compressor_amount_matches_the_reference_ui() {
        assert_eq!(compressor_amount_values(0.0), (0, 0));
        assert_eq!(compressor_amount_values(50.0), (-20, 9));
        assert_eq!(compressor_amount(-20), 50.0);
    }

    #[test]
    fn robot_frequencies_follow_the_device_tables() {
        assert_eq!(robot_hz(RobotRange::Low, 0.0), "20 Hz");
        assert_eq!(robot_hz(RobotRange::Medium, 86.0), "240 Hz");
        assert_eq!(robot_hz(RobotRange::High, 240.0), "20.5 kHz");
    }

    #[test]
    fn eq_frequencies_stay_between_their_neighbours() {
        assert_eq!(eq_freq_range_full(0, None, Some(63.0)), (30.0, 63.0, 0.5));
        assert_eq!(eq_freq_range_full(1, Some(31.5), Some(125.0)), (31.5, 125.0, 0.5));
        assert_eq!(eq_freq_range_full(3, Some(125.0), Some(500.0)), (125.0, 300.0, 0.5));
        assert_eq!(eq_freq_range_full(9, Some(8000.0), None), (8000.0, 18000.0, 100.0));
        assert_eq!(eq_freq_range_full(2, Some(200.0), Some(100.0)), (200.0, 200.0, 0.5));
    }
}
