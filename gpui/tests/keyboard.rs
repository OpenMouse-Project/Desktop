//! A made-up keyboard, from the list to its page and a polling-rate change.

use futures::executor::block_on;
use openmouse_gpui::hid::HidService;
use serde_json::json;

#[test]
fn a_keyboard_is_listed_read_and_changed() {
    // The trailing "!" hides real devices.
    std::env::set_var("OPENMOUSE_MOCK", "kb!");
    let service = HidService::start();
    let listed = block_on(service.list_candidates()).unwrap().unwrap();
    assert_eq!(listed.len(), 1, "only the made-up keyboard");
    assert_eq!(listed[0].kind, "keyboard");

    let device = block_on(service.connect("mock:kb")).unwrap().unwrap();
    assert_eq!(device.status["firmware"], json!(["1.0.0.0"]));
    assert_eq!(device.status["pollingRateHz"], json!(1000));
    assert!(device.controls.is_none(), "no DPI controls");
    let tabs = device.tabs.expect("tabs");
    assert!(tabs.magnetic.is_none() && tabs.lighting.is_none());
    let facts: Vec<_> = tabs.advanced.iter().flat_map(|s| &s.controls).map(|c| c.label.as_str()).collect();
    assert_eq!(facts, ["Serial number", "Active profile"]);

    // The key pages' data, and a change to it.
    assert_eq!(device.status["keyboardFeatures"]["actuation"], json!(true));
    let ask = |op: &str, args| block_on(service.keyboard("mock:kb", op, args)).unwrap().unwrap();
    assert_eq!(ask("keys", json!({ "layer": 0 }))["keys"].as_array().unwrap().len(), 4);
    let done = ask("setActuation", json!({ "keys": [[0, 1]], "patch": { "travel": 0.8 } }));
    assert_eq!(done[0]["actuation"]["travel"], json!(0.8));
    assert_eq!(ask("lighting", json!({}))["brightness"], json!(80));

    let applied = block_on(service.write("mock:kb", &device.brand, "pollingRate", json!(8000))).unwrap().unwrap();
    assert_eq!(applied, json!(8000));
}
