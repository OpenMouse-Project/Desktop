use futures::executor::block_on;
use openmouse_gpui::hid::HidService;

#[test]
#[ignore = "requires a connected Pulsefire Haste 2 Wireless and writes no device settings"]
fn haste2_reads_through_the_desktop_runtime() {
    let service = HidService::start();
    let candidates = block_on(service.list_candidates()).unwrap().unwrap();
    let devices: Vec<_> = candidates
        .iter()
        .filter(|candidate| {
            candidate.info.vendor_id == 0x03f0
                && matches!(candidate.info.product_id, 0x0d97 | 0x0f98)
        })
        .collect();
    assert_eq!(
        devices.len(),
        1,
        "Connect the mouse by cable or receiver, with only one transport plugged in."
    );
    let info = &devices[0].info;
    let connected = block_on(service.connect(&info.key)).unwrap().unwrap();
    assert_eq!(connected.status["name"], "HyperX Pulsefire Haste 2 Wireless");
    assert_eq!(
        connected.status["connectionType"],
        if info.product_id == 0x0f98 { "Wireless" } else { "Wired" }
    );
    assert!(matches!(connected.status["pollingRateHz"].as_u64(), Some(125 | 250 | 500 | 1000)));
    let stages = connected.status["dpiStages"].as_array().unwrap();
    assert!((1..=5).contains(&stages.len()));
    assert!(connected.status["dpi"].as_u64().unwrap() > 0);
    let tabs = connected.tabs.unwrap();
    assert!(tabs.controls().any(|control| control.id == "x.onboard.save"));
    assert!(tabs.controls().any(|control| control.id == "x.lighting.brightness"));
}
