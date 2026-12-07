use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerSavingPort {
    pub port_label: String,
    pub product: String,
    pub control: String,
}

pub fn scan_power_saving_from(sys_usb_root: &Path) -> Vec<PowerSavingPort> {
    let mut ports = Vec::new();
    let entries = match std::fs::read_dir(sys_usb_root) {
        Ok(entries) => entries,
        Err(_) => return ports,
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name = match file_name.to_str() {
            Some(s) => s,
            None => continue,
        };

        // Skip usb* root hubs and interface dirs (containing ':')
        if name.starts_with("usb") || name.contains(':') {
            continue;
        }

        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        // Read power/control
        let control_path = path.join("power").join("control");
        let control = match std::fs::read_to_string(&control_path) {
            Ok(s) => s.trim().to_string(),
            Err(_) => continue,
        };

        if control != "auto" {
            continue;
        }

        // Read product or default to "USB device"
        let product_path = path.join("product");
        let product = match std::fs::read_to_string(&product_path) {
            Ok(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    "USB device".to_string()
                } else {
                    trimmed.to_string()
                }
            }
            Err(_) => "USB device".to_string(),
        };

        ports.push(PowerSavingPort {
            port_label: name.to_string(),
            product,
            control,
        });
    }

    ports.sort_by(|a, b| a.port_label.cmp(&b.port_label));
    ports
}

pub fn scan_power_saving_ports() -> Vec<PowerSavingPort> {
    if cfg!(target_os = "linux") {
        scan_power_saving_from(Path::new("/sys/bus/usb/devices"))
    } else {
        Vec::new()
    }
}

pub fn port_hub_depth(port_label: &str) -> u8 {
    if let Some(pos) = port_label.find('-') {
        let rest = &port_label[pos + 1..];
        rest.chars().filter(|&c| c == '.').count() as u8
    } else {
        0
    }
}

pub fn port_parent_label(port_label: &str) -> Option<String> {
    port_label.rfind('.').map(|pos| port_label[..pos].to_string())
}

pub fn device_media_badge(name: &str, device_class: u8) -> Option<&'static str> {
    if device_class == 0x01 {
        return Some("Audio");
    }
    if device_class == 0x0E {
        return Some("Stream");
    }

    let lower = name.to_lowercase();
    let audio_keywords = ["audio", "dac", "headset", "mic", "sound", "speaker", "scarlett", "goxlr"];
    for kw in &audio_keywords {
        if lower.contains(kw) {
            return Some("Audio");
        }
    }

    let stream_keywords = ["webcam", "camera", "capture", "elgato", "cam link", "brio", "stream"];
    for kw in &stream_keywords {
        if lower.contains(kw) {
            return Some("Stream");
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-usb-pwr-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }

    #[test]
    fn test_scan_power_saving_missing_dir() {
        let root = fixture("missing");
        let missing = root.join("missing");
        let ports = scan_power_saving_from(&missing);
        assert!(ports.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_scan_power_saving_auto_vs_on() {
        let root = fixture("auto_on");

        let p1 = root.join("3-1");
        fs::create_dir_all(p1.join("power")).unwrap();
        fs::write(p1.join("power").join("control"), "auto\n").unwrap();
        fs::write(p1.join("product"), "Mouse").unwrap();

        let p2 = root.join("3-2");
        fs::create_dir_all(p2.join("power")).unwrap();
        fs::write(p2.join("power").join("control"), "on\n").unwrap();
        fs::write(p2.join("product"), "Keyboard").unwrap();

        let ports = scan_power_saving_from(&root);
        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].port_label, "3-1");
        assert_eq!(ports[0].product, "Mouse");
        assert_eq!(ports[0].control, "auto");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_port_hub_depth() {
        assert_eq!(port_hub_depth("3-1"), 0);
        assert_eq!(port_hub_depth("3-6.1"), 1);
        assert_eq!(port_hub_depth("3-6.1.2"), 2);
    }

    #[test]
    fn test_port_parent_label() {
        assert_eq!(port_parent_label("3-6.1"), Some("3-6".to_string()));
        assert_eq!(port_parent_label("3-1"), None);
    }

    #[test]
    fn test_device_media_badge() {
        assert_eq!(device_media_badge("USB DAC", 0x00), Some("Audio"));
        assert_eq!(device_media_badge("Generic Device", 0x01), Some("Audio"));
        assert_eq!(device_media_badge("Elgato Cam Link", 0x00), Some("Stream"));
        assert_eq!(device_media_badge("Generic Device", 0x0E), Some("Stream"));
        assert_eq!(device_media_badge("Plain Mouse", 0x03), None);
    }
}
