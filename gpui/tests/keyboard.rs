//! A made-up keyboard, from the list to its page and a polling-rate change.

use futures::executor::block_on;
use openmouse_gpui::hid::HidService;
use serde_json::json;
use std::sync::Mutex;

/// The mock devices are chosen by an environment variable, which every test
/// here sets for itself, so they take turns.
static MOCK_ENV: Mutex<()> = Mutex::new(());

#[test]
fn a_keyboard_is_listed_read_and_changed() {
    let _turn = MOCK_ENV.lock().unwrap_or_else(|e| e.into_inner());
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

#[test]
fn an_mchose_keyboard_offers_lighting_actuation_settings_and_keys() {
    let _turn = MOCK_ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("OPENMOUSE_MOCK", "mchose!");
    let service = HidService::start();
    let listed = block_on(service.list_candidates()).unwrap().unwrap();
    assert_eq!(listed.len(), 1, "only the made-up keyboard");
    assert_eq!(listed[0].brands, ["MCHOSE"]);

    let device = block_on(service.connect("mock:mchose")).unwrap().unwrap();
    assert_eq!(device.brand, "MCHOSE");
    let features = &device.status["keyboardFeatures"];
    assert_eq!(features["lighting"], json!(true));
    assert_eq!(features["actuation"], json!(true));
    assert_eq!(features["remap"], json!(true));

    // The effects it lists and a change to one of them, kept for the next read.
    let ask = |op: &str, args| block_on(service.keyboard("mock:mchose", op, args)).unwrap().unwrap();
    let lights = ask("lighting", json!({}));
    assert!(lights["effects"].as_array().unwrap().iter().any(|e| e["name"] == json!("Horiz Wave")));
    let wanted = json!({ "on": true, "effect": 7, "brightness": 60, "speed": 3, "direction": 1, "rainbow": true, "rgb": [1, 2, 3] });
    let done = ask("setLighting", wanted);
    assert_eq!((&done["effect"], &done["brightness"], &done["rgb"]), (&json!(7), &json!(60), &json!([1, 2, 3])));
    assert_eq!(ask("lighting", json!({}))["direction"], json!(1));

    // Colouring keys one by one: the keys come with their colours, and painting
    // returns the new colours and the effect that shows them.
    let board = ask("keyColours", json!({}));
    assert_eq!(board["keys"].as_array().unwrap().len(), 6);
    let painted = ask("setKeyColours", json!({ "keys": [26, 4], "rgb": [0, 255, 0] }));
    assert_eq!(painted["keys"], json!([{ "col": 26, "colour": [0, 255, 0] }, { "col": 4, "colour": [0, 255, 0] }]));
    assert_eq!(painted["lights"]["effect"], json!(0), "the Custom effect shows them");
    let board = ask("keyColours", json!({}));
    let esc = board["keys"].as_array().unwrap().iter().find(|k| k["label"] == json!("Esc")).unwrap();
    assert_eq!(esc["colour"], json!([0, 255, 0]));

    // Actuation: the board's own fields and ranges, and a change that is kept.
    let keys = ask("keys", json!({ "layer": 0 }));
    assert_eq!(keys["stored"], json!(true), "nothing to save");
    assert_eq!(keys["fields"][0]["max"], json!(3.4));
    assert_eq!(keys["modes"].as_array().unwrap().len(), 3, "off, quick trigger, quick and rapid");
    let done = ask("setActuation", json!({ "keys": [[0, 26]], "patch": { "mode": 1 } }));
    assert_eq!(done[0]["actuation"]["mode"], json!(1));
    let done = ask("setActuation", json!({ "keys": [[0, 26]], "patch": { "travel": 1.2 } }));
    assert_eq!(done[0]["actuation"]["travel"], json!(1.2));
    let keys = ask("keys", json!({ "layer": 0 }));
    let esc = keys["keys"].as_array().unwrap().iter().find(|k| k["label"] == json!("Esc")).unwrap();
    assert_eq!(esc["actuation"]["travel"], json!(1.2));

    // Settings come as controls on the Advanced tab.
    let advanced: Vec<_> = device.tabs.expect("tabs").advanced.iter().flat_map(|s| &s.controls).map(|c| c.id.clone()).collect();
    assert!(advanced.contains(&"mchose.kb.macro.0".to_string()) && advanced.contains(&"mchose.kb.pair.wasd-ad".to_string()));
    assert!(advanced.contains(&"mchose.kb.deleteprofile".to_string()) && advanced.contains(&"mchose.kb.resetprofile".to_string()));
    assert!(advanced.contains(&"mchose.kb.polling".to_string()) && advanced.contains(&"mchose.kb.lockwin".to_string()));

    // Key assignments: four named layers, and a key set on one layer only.
    let layer1 = ask("keys", json!({ "layer": 1 }));
    assert_eq!(layer1["layerNames"][1], json!("Windows Fn"));
    let assigned = ask("setKey", json!({ "layer": 1, "row": 0, "col": 26, "code": 0x100068 }));
    assert_eq!(assigned["label"], json!("F13"));
    let key = |board: &serde_json::Value| board["keys"].as_array().unwrap().iter().find(|k| k["col"] == json!(26)).unwrap()["label"].clone();
    assert_eq!(key(&ask("keys", json!({ "layer": 1 }))), json!("F13"));
    assert_eq!(key(&ask("keys", json!({ "layer": 0 }))), json!("Esc"), "the other layer keeps its key");
}

#[test]
#[ignore = "requires a HERO 68 XS in USB mode and a protocol release with USB support"]
fn hero68xs_usb_uses_the_native_aula_workspace() {
    let _turn = MOCK_ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::remove_var("OPENMOUSE_MOCK");
    let service = HidService::start();
    let candidates = block_on(service.list_candidates()).unwrap().unwrap();
    let candidates: Vec<_> = candidates
        .iter()
        .filter(|candidate| {
            candidate.info.vendor_id == 0x372e && candidate.info.product_id == 0x103e
        })
        .collect();
    assert_eq!(candidates.len(), 1);
    let keyboard = candidates[0];
    assert_eq!(keyboard.kind, "keyboard");
    assert_eq!(keyboard.brands, ["AULA"]);

    let key = &keyboard.info.key;
    let device = block_on(service.connect(key)).unwrap().unwrap();
    assert_eq!(device.status["name"], json!("AULA HERO 68 XS"));
    assert_eq!(device.status["connectionType"], json!("Wired"));
    assert_eq!(device.status["connectionDetail"], json!("USB"));
    assert_eq!(device.status["aula"]["modelId"], json!("120000000010"));
    for feature in ["actuation", "remap", "lighting"] {
        assert_eq!(device.status["keyboardFeatures"][feature], json!(true));
    }

    let keys = block_on(service.keyboard(key, "keys", json!({ "layer": 0 })))
        .unwrap()
        .unwrap();
    assert_eq!(keys["keys"].as_array().unwrap().len(), 68);
    let colours = block_on(service.keyboard(key, "keyColours", json!({})))
        .unwrap()
        .unwrap();
    assert_eq!(colours["keys"].as_array().unwrap().len(), 68);
}
