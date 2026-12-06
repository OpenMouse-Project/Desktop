use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProtocolFamily {
    Compx,
    Hidpp,
    Razer,
    Telink,
    Holtek,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct DeviceSpec {
    pub name: String,
    pub brand: String,
    pub vid: u16,
    pub pids: Vec<u16>,
    pub family: ProtocolFamily,
    pub dpi_min: u32,
    pub dpi_max: u32,
    pub dpi_step: u32,
    pub max_stages: u8,
    pub polling_rates: Vec<u32>,
    pub has_battery: bool,
    #[serde(default)]
    pub write_verified: bool,
    #[serde(default)]
    pub quirks: Vec<String>,
}

impl DeviceSpec {
    pub fn matches(&self, vid: u16, pid: u16) -> bool {
        self.vid == vid && self.pids.contains(&pid)
    }
}

pub const BUNDLED_R1_TOML: &str = include_str!("../devices/attack_shark_r1.toml");

/// Every bundled device TOML (harvested from the legacy protocol registry;
/// only the R1 is `write_verified`, the rest are informational specs).
pub const BUNDLED_TOMLS: &[&str] = &[
    BUNDLED_R1_TOML,
    include_str!("../devices/a5_v3_pro_3837_4035.toml"),
    include_str!("../devices/a5_v3_ultra_3837_4026.toml"),
    include_str!("../devices/a5_v3_ultra_3955_3837_4034.toml"),
    include_str!("../devices/a7_ultra_3837_1011.toml"),
    include_str!("../devices/a7_v2_pro_3837_4018.toml"),
    include_str!("../devices/a7_v2_pro_3837_4023.toml"),
    include_str!("../devices/a7_v2_ultra_3837_4019.toml"),
    include_str!("../devices/a7_v2_ultra_3837_4021.toml"),
    include_str!("../devices/a7_v3_3837_4030.toml"),
    include_str!("../devices/a7_v3_pro_3837_4031.toml"),
    include_str!("../devices/a7_v3_pro_3837_4032.toml"),
    include_str!("../devices/a7_v3_ultra_3837_4033.toml"),
    include_str!("../devices/deathadder_1800_1532_0038.toml"),
    include_str!("../devices/deathadder_2000_1532_004f.toml"),
    include_str!("../devices/deathadder_2013_1532_0037.toml"),
    include_str!("../devices/deathadder_3500_1532_0054.toml"),
    include_str!("../devices/deathadder_chroma_1532_0043.toml"),
    include_str!("../devices/deathadder_elite_1532_005c.toml"),
    include_str!("../devices/deathadder_essential_1532_006e.toml"),
    include_str!("../devices/deathadder_essential_2021_1532_0098.toml"),
    include_str!("../devices/deathadder_essential_white_edition_1532_0071.toml"),
    include_str!("../devices/deathadder_v2_1532_0084.toml"),
    include_str!("../devices/deathadder_v2_lite_1532_00a1.toml"),
    include_str!("../devices/deathadder_v2_mini_1532_008c.toml"),
    include_str!("../devices/deathadder_v2_pro_1532_007d.toml"),
    include_str!("../devices/deathadder_v2_pro_wired_1532_007c.toml"),
    include_str!("../devices/deathadder_v2_x_hyperspeed_1532_009c.toml"),
    include_str!("../devices/deathadder_v3_hyperspeed_1532_00c5.toml"),
    include_str!("../devices/deathadder_v3_hyperspeed_wired_1532_00c4.toml"),
    include_str!("../devices/deathadder_v3_pro_1532_00b7.toml"),
    include_str!("../devices/deathadder_v3_pro_wired_1532_00b6.toml"),
    include_str!("../devices/deathadder_v4_pro_1532_00bf.toml"),
    include_str!("../devices/deathadder_v4_pro_carbon_fiber_edition_1532_00f0.toml"),
    include_str!("../devices/deathadder_v4_pro_carbon_fiber_edition_wired_1532_00ef.toml"),
    include_str!("../devices/deathadder_v4_pro_wired_1532_00be.toml"),
    include_str!("../devices/g3_v3_3837_4029.toml"),
    include_str!("../devices/g502_g502_proteus_core_046d_c07d.toml"),
    include_str!("../devices/g502_hero_046d_c08b.toml"),
    include_str!("../devices/g502_lightspeed_046d_c08d.toml"),
    include_str!("../devices/g502_proteus_spectrum_046d_c332.toml"),
    include_str!("../devices/g502_x_046d_c099.toml"),
    include_str!("../devices/g502_x_lightspeed_046d_c098.toml"),
    include_str!("../devices/g502_x_plus_046d_c095.toml"),
    include_str!("../devices/g703_046d_c087.toml"),
    include_str!("../devices/g703_hero_046d_c090.toml"),
    include_str!("../devices/g903_hero_046d_c091.toml"),
    include_str!("../devices/g903_lightspeed_046d_c086.toml"),
    include_str!("../devices/g_pro_046d_c085.toml"),
    include_str!("../devices/g_pro_hero_046d_c08c.toml"),
    include_str!("../devices/g_pro_wireless_046d_c088.toml"),
    include_str!("../devices/g_pro_x_superlight_046d_c094.toml"),
    include_str!("../devices/jamesdonkey_rsr7_ultra_3434_d085.toml"),
    include_str!("../devices/k5_pro_3837_4037.toml"),
    include_str!("../devices/k5_ultra_3837_4038.toml"),
    include_str!("../devices/k7_v2_pro_3837_4027.toml"),
    include_str!("../devices/k7_v2_ultra_3837_4028.toml"),
    include_str!("../devices/keychron_bm22_3434_d058.toml"),
    include_str!("../devices/keychron_bm24_3434_d061.toml"),
    include_str!("../devices/keychron_bm25_3434_d062.toml"),
    include_str!("../devices/keychron_bm26_3434_d063.toml"),
    include_str!("../devices/keychron_bm27_3434_d070.toml"),
    include_str!("../devices/keychron_bm28_3434_d079.toml"),
    include_str!("../devices/keychron_bm28_8k_3434_d082.toml"),
    include_str!("../devices/keychron_g10_he_3434_d08c.toml"),
    include_str!("../devices/keychron_g3_3434_d06e.toml"),
    include_str!("../devices/keychron_g3_he_3434_d074.toml"),
    include_str!("../devices/keychron_g3_he_3434_d083.toml"),
    include_str!("../devices/keychron_g4_3434_d06d.toml"),
    include_str!("../devices/keychron_g4_he_3434_d080.toml"),
    include_str!("../devices/keychron_g5_3434_d06f.toml"),
    include_str!("../devices/keychron_g5_he_3434_d087.toml"),
    include_str!("../devices/keychron_g6_he_8k_3434_d086.toml"),
    include_str!("../devices/keychron_g9_he_8k_3434_d092.toml"),
    include_str!("../devices/keychron_lm7_3434_d06b.toml"),
    include_str!("../devices/keychron_lm7_ultra_3434_d06c.toml"),
    include_str!("../devices/keychron_m1_3434_d035.toml"),
    include_str!("../devices/keychron_m1_8k_3434_d054.toml"),
    include_str!("../devices/keychron_m2_3434_d03b.toml"),
    include_str!("../devices/keychron_m2_8k_3434_d052.toml"),
    include_str!("../devices/keychron_m2_mini_3434_d03d.toml"),
    include_str!("../devices/keychron_m2_mini_8k_3434_d055.toml"),
    include_str!("../devices/keychron_m2_mini_combo_3434_d04d.toml"),
    include_str!("../devices/keychron_m3_3434_d033.toml"),
    include_str!("../devices/keychron_m3_8k_3434_d050.toml"),
    include_str!("../devices/keychron_m3_combo_3434_d04c.toml"),
    include_str!("../devices/keychron_m3_km_3434_d04a.toml"),
    include_str!("../devices/keychron_m3_mini_3434_d036.toml"),
    include_str!("../devices/keychron_m3_mini_3434_d04f.toml"),
    include_str!("../devices/keychron_m3_mini_8k_3434_d051.toml"),
    include_str!("../devices/keychron_m3_v2_3434_d076.toml"),
    include_str!("../devices/keychron_m4_3434_d043.toml"),
    include_str!("../devices/keychron_m4_8k_3434_d053.toml"),
    include_str!("../devices/keychron_m5_3434_d068.toml"),
    include_str!("../devices/keychron_m5_8k_3434_d048.toml"),
    include_str!("../devices/keychron_m5_se_3434_d073.toml"),
    include_str!("../devices/keychron_m6_3434_d03f.toml"),
    include_str!("../devices/keychron_m6_3434_d064.toml"),
    include_str!("../devices/keychron_m6_8k_3434_d049.toml"),
    include_str!("../devices/keychron_m6_he_8k_3434_d08a.toml"),
    include_str!("../devices/keychron_m6_se_3434_d067.toml"),
    include_str!("../devices/keychron_m7_3434_d044.toml"),
    include_str!("../devices/keychron_m7_3434_d069.toml"),
    include_str!("../devices/keychron_m7_8k_3434_d056.toml"),
    include_str!("../devices/keychron_m8_3434_d075.toml"),
    include_str!("../devices/keychron_m8_he_3434_d091.toml"),
    include_str!("../devices/keychron_t1_he_3434_d084.toml"),
    include_str!("../devices/l7_pro_3837_00b0.toml"),
    include_str!("../devices/l7_pro_3837_4015.toml"),
    include_str!("../devices/logitech_g_pro_x_superlight_receiver_046d_c547.toml"),
    include_str!("../devices/pulsar_pro_wireless_adapter_3710_5405.toml"),
    include_str!("../devices/pulsar_zywoo_the_chosen_x_3710_7401.toml"),
    include_str!("../devices/r7_ultra_3837_4036.toml"),
    include_str!("../devices/v7_3837_402a.toml"),
    include_str!("../devices/viper_8khz_1532_0091.toml"),
    include_str!("../devices/viper_mini_signature_edition_1532_009f.toml"),
    include_str!("../devices/viper_mini_signature_edition_wired_1532_009e.toml"),
    include_str!("../devices/viper_ultimate_1532_007b.toml"),
    include_str!("../devices/viper_ultimate_wired_1532_007a.toml"),
    include_str!("../devices/viper_v2_pro_1532_00a5.toml"),
    include_str!("../devices/viper_v3_hyperspeed_1532_00b8.toml"),
    include_str!("../devices/viper_v3_pro_1532_00c0.toml"),
];

pub fn bundled_specs() -> Vec<DeviceSpec> {
    BUNDLED_TOMLS
        .iter()
        .filter_map(|text| toml::from_str::<DeviceSpec>(text).ok())
        .collect()
}

pub fn load_specs_from_dir(dir: &Path) -> Vec<DeviceSpec> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.extension().map(|e| e != "toml").unwrap_or(true) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        if let Ok(spec) = toml::from_str::<DeviceSpec>(&text) {
            out.push(spec);
        }
    }
    out
}

pub fn user_devices_dir() -> std::path::PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "{}/.config",
                std::env::var("HOME").unwrap_or_default()
            )
        });
    std::path::PathBuf::from(base).join("openmouse/devices")
}

pub fn specs_with_overrides(dir: &Path) -> Vec<DeviceSpec> {
    let overrides = load_specs_from_dir(dir);
    let mut out: Vec<DeviceSpec> = bundled_specs()
        .into_iter()
        .filter(|b| !overrides.iter().any(|o| o.vid == b.vid && o.pids.iter().any(|p| b.pids.contains(p))))
        .collect();
    out.extend(overrides);
    out
}

pub fn default_specs() -> Vec<DeviceSpec> {
    specs_with_overrides(&user_devices_dir())
}

pub fn find_spec(specs: &[DeviceSpec], vid: u16, pid: u16) -> Option<&DeviceSpec> {
    specs.iter().find(|s| s.matches(vid, pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_r1_spec_parses() {
        let specs = bundled_specs();
        assert!(specs.iter().filter(|s| s.write_verified).count() == 1, "only R1 is write-verified");
        assert!(specs.len() > 40, "bundled registry imported");
        assert_eq!(find_spec(&specs, 0x1532, 0x00A5).map(|s| s.name.as_str()), Some("Viper V2 Pro"));
        assert_eq!(find_spec(&specs, 0x3434, 53328).map(|s| s.dpi_max), Some(30000));
        let s = &specs[0];
        assert_eq!(s.vid, 0x1D57);
        assert!(s.pids.contains(&0xFA60));
        assert_eq!(s.dpi_max, 22000);
        assert_eq!(s.max_stages, 6);
        assert_eq!(s.family, ProtocolFamily::Compx);
        assert!(find_spec(&specs, 0x1D57, 0xFA60).is_some());
        assert!(find_spec(&specs, 0x046D, 0xC547).is_some());
    }

    #[test]
    fn toml_override_from_temp_dir_wins() {
        let dir = std::env::temp_dir().join(format!("openmouse-specs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(
            dir.join("r1.toml"),
            "name = \"Attack Shark R1\"\nbrand = \"Attack Shark\"\nvid = 7511\npids = [64096]\nfamily = \"compx\"\ndpi_min = 50\ndpi_max = 26000\ndpi_step = 50\nmax_stages = 6\npolling_rates = [125, 250, 500, 1000]\nhas_battery = true\nquirks = []\n",
        )
        .expect("write override");
        let merged = specs_with_overrides(&dir);
        let r1 = find_spec(&merged, 0x1D57, 0xFA60).expect("r1 present");
        assert_eq!(r1.dpi_max, 26000, "override wins over bundled");
        assert_eq!(merged.len(), bundled_specs().len(), "bundled entry replaced, not duplicated");
    }
}
