use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ImportedDevice {
    pub name: String,
    pub brand: String,
    pub vid: u16,
    pub pid: u16,
}

fn as_u16(v: &Value) -> Option<u16> {
    if let Some(n) = v.as_u64() {
        return u16::try_from(n).ok();
    }
    let s = v.as_str()?;
    u16::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

fn as_string(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| obj.get(*k).and_then(|v| v.as_str()).map(|s| s.to_string()))
}

pub fn harvest(value: &Value, out: &mut Vec<ImportedDevice>) {
    match value {
        Value::Object(map) => {
            let vid = ["vid", "vendorId", "vendor_id", "idVendor"]
                .iter().find_map(|k| map.get(*k)).and_then(as_u16);
            let pids = ["pid", "productId", "product_id", "idProduct"]
                .iter().find_map(|k| map.get(*k));
            let pid_list: Vec<u16> = match pids {
                Some(Value::Array(a)) => a.iter().filter_map(as_u16).collect(),
                Some(other) => as_u16(other).into_iter().collect(),
                None => Vec::new(),
            };
            if let (Some(vid), false) = (vid, pid_list.is_empty()) {
                let brand = as_string(map, &["brand", "vendor", "manufacturer"])
                    .unwrap_or_else(|| "Unknown".to_string());
                let name = as_string(map, &["name", "product", "displayName", "model"])
                    .unwrap_or_else(|| format!("Device {vid:04x}"));
                for pid in pid_list {
                    out.push(ImportedDevice { name: name.clone(), brand: brand.clone(), vid, pid });
                }
            }
            for child in map.values() {
                harvest(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                harvest(child, out);
            }
        }
        _ => {}
    }
}

pub fn family_for_brand(brand: &str) -> &'static str {
    let b = brand.to_lowercase();
    if b.contains("logitech") {
        "hidpp"
    } else if b.contains("razer") {
        "razer"
    } else if b.contains("attack shark") || b.contains("darmoshark") || b.contains("compx") {
        "compx"
    } else if b.contains("holtek") {
        "holtek"
    } else {
        "telink"
    }
}

pub fn emit_toml(devices: &[ImportedDevice]) -> BTreeMap<String, String> {
    let mut by_vid: BTreeMap<u16, Vec<&ImportedDevice>> = BTreeMap::new();
    for d in devices {
        by_vid.entry(d.vid).or_default().push(d);
    }
    let mut files = BTreeMap::new();
    for (vid, group) in by_vid {
        let first = group[0];
        let slug: String = first
            .name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        let filename = format!("{slug}_{vid:04x}.toml");
        let pids: Vec<String> = group.iter().map(|d| d.pid.to_string()).collect();
        let content = format!(
            "name = \"{}\"\nbrand = \"{}\"\nvid = {}\npids = [{}]\nfamily = \"{}\"\ndpi_min = 50\ndpi_max = 22000\ndpi_step = 50\nmax_stages = 6\npolling_rates = [125, 250, 500, 1000]\nhas_battery = true\nquirks = []\n",
            first.name.replace('"', "'"),
            first.brand.replace('"', "'"),
            vid,
            pids.join(", "),
            family_for_brand(&first.brand)
        );
        files.insert(filename, content);
    }
    files
}

fn collect_json_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_json_files(&path, out);
        } else if path.extension().map(|e| e == "json").unwrap_or(false) {
            out.push(path);
        }
    }
}

fn default_protocol_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(p) = std::env::var("OPENMOUSE_PROTOCOL_DIR") {
        if !p.is_empty() {
            dirs.push(PathBuf::from(p));
        }
    }
    for base in ["node_modules/@openmouse/protocol", "../node_modules/@openmouse/protocol"] {
        dirs.push(PathBuf::from(base));
    }
    dirs
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut protocol_dir: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from("crates/openmouse-protocol/devices");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--protocol-dir" => {
                i += 1;
                protocol_dir = args.get(i).map(PathBuf::from);
            }
            "--out" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    out_dir = PathBuf::from(p);
                }
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let candidates: Vec<PathBuf> = protocol_dir.into_iter().collect::<Vec<_>>().into_iter().chain(default_protocol_dirs()).collect();
    let Some(dir) = candidates.iter().find(|d| d.is_dir()).cloned() else {
        eprintln!("import-protocols: no @openmouse/protocol directory found; searched:");
        for c in &candidates {
            eprintln!("  {}", c.display());
        }
        eprintln!("hint: npm install @openmouse/protocol in the legacy repo, or pass --protocol-dir");
        std::process::exit(2);
    };
    let mut files = Vec::new();
    collect_json_files(&dir, &mut files);
    let mut devices = Vec::new();
    for f in &files {
        if let Ok(text) = std::fs::read_to_string(f) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                harvest(&value, &mut devices);
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    devices.retain(|d| seen.insert((d.vid, d.pid)));
    if devices.is_empty() {
        eprintln!("import-protocols: no device tables found under {}", dir.display());
        std::process::exit(1);
    }
    std::fs::create_dir_all(&out_dir).expect("create out dir");
    let emitted = emit_toml(&devices);
    for (filename, content) in &emitted {
        std::fs::write(out_dir.join(filename), content).expect("write toml");
        println!("wrote {}", out_dir.join(filename).display());
    }
    println!("imported {} devices into {} files", devices.len(), emitted.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn harvests_device_objects() {
        let v = json!({
            "devices": [
                {"name": "Attack Shark R1", "brand": "Attack Shark", "vid": 7511, "pid": 64096},
                {"name": "Superlight", "brand": "Logitech", "vendorId": "0x046d", "productId": [19879, 19880]},
                {"name": "NoIds"}
            ]
        });
        let mut out = Vec::new();
        harvest(&v, &mut out);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].brand, "Attack Shark");
        let files = emit_toml(&out);
        assert_eq!(files.len(), 2);
        let r1 = files.values().find(|c| c.contains("Attack Shark R1")).expect("r1 toml");
        assert!(r1.contains("family = \"compx\""), "{r1}");
        assert!(r1.contains("vid = 7511"), "{r1}");
    }
}
