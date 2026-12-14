//! Declarative Rich UI schema for release-free native sidecar plugins.
//!
//! Sidecar plugins (such as hardware mixers, audio interfaces, lighting
//! controllers, or stream decks) send these typed UI descriptions over stdio
//! JSON-RPC, and OpenMouse Desktop renders them natively in GPUI matching the
//! active theme — with zero ABI coupling and zero Desktop app releases needed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A virtual device card registered by a plugin on the Overview page
/// (e.g. a GoXLR Mini, Stream Deck, DAC, or lighting controller).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginDevice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub brand: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    /// `"connected"` | `"waiting"` | `"error"`.
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub badge: Option<String>,
    /// Optional icon key (`"sliders"`, `"audio"`, `"gamepad"`, `"zap"`, `"globe"`, `"plug"`).
    #[serde(default)]
    pub icon: Option<String>,
}

fn default_status() -> String {
    "connected".to_string()
}

/// Complete declarative UI tree for either a plugin's Configure page
/// (`device_id: None`) or a plugin-registered Overview device page (`device_id: Some(id)`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginUiPage {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub tabs: Vec<PluginUiTab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginUiTab {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub sections: Vec<PluginUiSection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SectionLayout {
    #[default]
    Vertical,
    Row,
    Grid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginUiSection {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub layout: SectionLayout,
    #[serde(default)]
    pub controls: Vec<PluginUiNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiOption {
    pub id: String,
    pub label: String,
}

/// Rich native GPUI controls driven by sidecar plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum PluginUiNode {
    Text {
        text: String,
        #[serde(default)]
        muted: bool,
        #[serde(default)]
        emphasis: bool,
    },
    Badge {
        label: String,
        /// `"accent"` | `"muted"` | `"danger"` | `"warning"`.
        #[serde(default)]
        tone: Option<String>,
    },
    Toggle {
        id: String,
        label: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        value: bool,
    },
    /// Horizontal slider or vertical mixer fader (when `vertical: true`).
    Slider {
        id: String,
        label: String,
        min: f64,
        max: f64,
        #[serde(default = "default_step")]
        step: f64,
        value: f64,
        #[serde(default)]
        unit: Option<String>,
        #[serde(default)]
        vertical: bool,
    },
    Select {
        id: String,
        label: String,
        #[serde(default)]
        description: String,
        options: Vec<UiOption>,
        value: String,
    },
    Button {
        id: String,
        label: String,
        #[serde(default)]
        primary: bool,
        #[serde(default)]
        danger: bool,
        #[serde(default)]
        disabled: bool,
    },
    /// Live level meter (`0.0..=1.0`), updated cheaply via `{"type":"meters","values":{...}}`.
    Meter {
        id: String,
        label: String,
        #[serde(default)]
        value: f32,
        #[serde(default)]
        vertical: bool,
    },
    /// Interactive color swatch + optional preset palette.
    Color {
        id: String,
        label: String,
        hex: String,
        #[serde(default)]
        presets: Vec<String>,
    },
    /// Interactive boolean matrix (e.g. GoXLR Input -> Output audio routing table).
    Matrix {
        id: String,
        rows: Vec<String>,
        cols: Vec<String>,
        cells: Vec<Vec<bool>>,
    },
}

fn default_step() -> f64 {
    1.0
}

/// Snapshot of live high-frequency meter values (`meter_id -> 0.0..=1.0`).
pub type MeterMap = BTreeMap<String, f32>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_rich_mixer_ui_page_with_faders_meters_and_routing_matrix() {
        let json = r##"{
            "title": "GoXLR Mini",
            "tabs": [
                {
                    "id": "mixer",
                    "label": "Mixer",
                    "sections": [
                        {
                            "title": "Faders",
                            "layout": "row",
                            "controls": [
                                { "type": "slider", "id": "fader-mic", "label": "Mic", "min": 0, "max": 255, "value": 200, "vertical": true },
                                { "type": "meter", "id": "mic-level", "label": "Input", "value": 0.65, "vertical": true },
                                { "type": "toggle", "id": "mute-mic", "label": "Mute", "value": false }
                            ]
                        },
                        {
                            "title": "Routing",
                            "controls": [
                                {
                                    "type": "matrix",
                                    "id": "routing",
                                    "rows": ["Mic", "Chat"],
                                    "cols": ["Headphones", "Broadcast"],
                                    "cells": [[true, true], [true, false]]
                                }
                            ]
                        },
                        {
                            "title": "Lighting",
                            "controls": [
                                { "type": "color", "id": "accent-led", "label": "Global Colour", "hex": "#5dde89", "presets": ["#5dde89", "#38bdf8", "#f43f5e"] }
                            ]
                        }
                    ]
                }
            ]
        }"##;
        let page: PluginUiPage = serde_json::from_str(json).expect("valid UI page JSON");
        assert_eq!(page.tabs.len(), 1);
        assert_eq!(page.tabs[0].sections.len(), 3);
        assert_eq!(page.tabs[0].sections[0].layout, SectionLayout::Row);
        assert!(matches!(page.tabs[0].sections[0].controls[0], PluginUiNode::Slider { vertical: true, .. }));
        assert!(matches!(page.tabs[0].sections[1].controls[0], PluginUiNode::Matrix { .. }));
        assert!(matches!(page.tabs[0].sections[2].controls[0], PluginUiNode::Color { .. }));
    }
}
