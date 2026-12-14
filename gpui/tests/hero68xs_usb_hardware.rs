//! Read-only smoke test for the Linux desktop HID service with an attached HERO 68 XS.

use futures::executor::block_on;
use openmouse_gpui::hid::HidService;
use serde_json::json;

#[test]
#[ignore = "requires a HERO 68 XS in USB mode and a protocol release with USB support"]
fn hero68xs_usb_uses_the_native_aula_workspace() {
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
