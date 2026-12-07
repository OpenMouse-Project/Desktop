// #![forbid(unsafe_code)] is enforced at workspace level

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub accent: [u8; 3],
    pub is_light: bool,
}

pub const THEME_PRESETS: &[ThemePreset] = &[
    ThemePreset {
        id: "default",
        name: "Signal Obsidian",
        bg: [0x14, 0x14, 0x1b],
        fg: [0xec, 0xec, 0xf1],
        accent: [0xf9, 0x73, 0x16],
        is_light: false,
    },
    ThemePreset {
        id: "emerald",
        name: "Emerald",
        bg: [0x0f, 0x17, 0x14],
        fg: [0xe2, 0xe8, 0xf0],
        accent: [0x10, 0xb9, 0x81],
        is_light: false,
    },
    ThemePreset {
        id: "matt",
        name: "Matt",
        bg: [0x1a, 0x18, 0x16],
        fg: [0xf5, 0xf5, 0xf4],
        accent: [0xe5, 0xa9, 0x3c],
        is_light: false,
    },
    ThemePreset {
        id: "violet",
        name: "Violet",
        bg: [0x16, 0x14, 0x1c],
        fg: [0xf3, 0xf4, 0xf6],
        accent: [0x8b, 0x5c, 0xf6],
        is_light: false,
    },
    ThemePreset {
        id: "ice",
        name: "Ice",
        bg: [0x0f, 0x17, 0x2a],
        fg: [0xf8, 0xfa, 0xfc],
        accent: [0x38, 0xbd, 0xf8],
        is_light: false,
    },
    ThemePreset {
        id: "ember",
        name: "Ember",
        bg: [0x1a, 0x14, 0x14],
        fg: [0xf8, 0xfa, 0xfc],
        accent: [0xef, 0x44, 0x44],
        is_light: false,
    },
    ThemePreset {
        id: "mono",
        name: "Mono",
        bg: [0x18, 0x18, 0x1b],
        fg: [0xf4, 0xf4, 0xf5],
        accent: [0xd4, 0xd4, 0xd8],
        is_light: false,
    },
    ThemePreset {
        id: "oled",
        name: "OLED",
        bg: [0x00, 0x00, 0x00],
        fg: [0xfa, 0xfa, 0xfa],
        accent: [0xf9, 0x73, 0x16],
        is_light: false,
    },
    ThemePreset {
        id: "miku",
        name: "Miku",
        bg: [0x0e, 0x17, 0x1a],
        fg: [0xe6, 0xf4, 0xf1],
        accent: [0x39, 0xc5, 0xbb],
        is_light: false,
    },
    ThemePreset {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        bg: [0x1e, 0x1e, 0x2e],
        fg: [0xcd, 0xd6, 0xf4],
        accent: [0xcb, 0xa6, 0xf7],
        is_light: false,
    },
    ThemePreset {
        id: "catppuccin-macchiato",
        name: "Catppuccin Macchiato",
        bg: [0x24, 0x27, 0x3a],
        fg: [0xca, 0xd3, 0xf5],
        accent: [0x8a, 0xad, 0xf4],
        is_light: false,
    },
    ThemePreset {
        id: "catppuccin-frappe",
        name: "Catppuccin Frappe",
        bg: [0x30, 0x34, 0x46],
        fg: [0xc6, 0xd0, 0xf5],
        accent: [0xef, 0x9f, 0x76],
        is_light: false,
    },
    ThemePreset {
        id: "nier",
        name: "NieR: Automata",
        bg: [0xda, 0xd4, 0xbb],
        fg: [0x3f, 0x3c, 0x34],
        accent: [0x8b, 0x45, 0x13],
        is_light: true,
    },
    ThemePreset {
        id: "light",
        name: "Light",
        bg: [0xf4, 0xf4, 0xf7],
        fg: [0x19, 0x19, 0x20],
        accent: [0xea, 0x58, 0x0c],
        is_light: true,
    },
];

pub fn find_theme(id: &str) -> &'static ThemePreset {
    THEME_PRESETS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&THEME_PRESETS[0])
}

pub fn theme_rgb(id: &str) -> ([u8; 3], [u8; 3], [u8; 3], bool) {
    let p = find_theme(id);
    (p.bg, p.fg, p.accent, p.is_light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_theme_count_and_uniqueness() {
        assert_eq!(THEME_PRESETS.len(), 14);
        let mut ids = Vec::new();
        for p in THEME_PRESETS {
            assert!(!ids.contains(&p.id));
            ids.push(p.id);
        }
    }

    #[test]
    fn test_specific_themes() {
        assert_eq!(find_theme("oled").bg, [0, 0, 0]);
        assert!(find_theme("nier").is_light);
        assert_eq!(find_theme("unknown").id, "default");
    }
}
