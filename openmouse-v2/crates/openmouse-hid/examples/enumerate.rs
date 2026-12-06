fn main() {
    let devices = openmouse_hid::enumerate_devices();
    println!("{} HID device splits enumerated", devices.len());
    for d in &devices {
        println!(
            "  {:04x}:{:04x} {:<32} usage={:04x}:{:04x} path={}",
            d.vid, d.pid, d.product.as_deref().unwrap_or("(no product)"),
            d.usage_page, d.usage, d.path
        );
    }
    let Some(first) = devices.first() else {
        println!("no devices to smoke-test");
        return;
    };
    let (vid, pid) = (first.vid, first.pid);
    let key = openmouse_hid::routing::group_key(vid, pid);
    match openmouse_hid::hid_open(vid, pid) {
        Ok(g) => println!("hid_open {key}: {} split(s) {:?}", g.split_infos().len(), g.split_infos().iter().map(|s| &s.id).collect::<Vec<_>>()),
        Err(e) => {
            println!("hid_open {key} FAILED: {e}");
            println!("hint: check udev permissions on /dev/hidraw* (need uaccess tag or group hidraw)");
            std::process::exit(1);
        }
    }
    openmouse_hid::hid_close(&key);
    println!("hid_close {key}: registry_contains={}", openmouse_hid::registry_contains(&key));
    match openmouse_hid::hid_open(vid, pid) {
        Ok(g) => {
            println!("reopen {key} OK: {} split(s)", g.split_infos().len());
            openmouse_hid::hid_close(&key);
            println!("second hid_close {key}: registry_contains={}", openmouse_hid::registry_contains(&key));
        }
        Err(e) => {
            println!("reopen {key} FAILED: {e}");
            std::process::exit(1);
        }
    }
    println!("smoke OK");
}
