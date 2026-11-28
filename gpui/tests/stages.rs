//! The DPI stage editor, through the same embedded drivers the app uses, on the
//! made-up magnetic mouse. No hardware is listed or touched.

use futures::executor::block_on;
use openmouse_gpui::hid::{ControlSpec, HidService, Tabs};
use serde_json::{json, Value};

fn controls<'a>(tabs: &'a Tabs, title: &str) -> &'a [ControlSpec] {
    &tabs.performance.iter().find(|s| s.title == title).expect(title).controls
}

fn find<'a>(controls: &'a [ControlSpec], id: &str) -> &'a ControlSpec {
    controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no control {id}"))
}

#[test]
fn stages_can_be_read_and_changed() {
    // The trailing "!" hides real devices.
    std::env::set_var("OPENMOUSE_MOCK", "mag!");
    let service = HidService::start();
    let listed = block_on(service.list_candidates()).unwrap().unwrap();
    assert_eq!(listed.len(), 1, "only the made-up mouse");

    let device = block_on(service.connect("mock:mag")).unwrap().unwrap();
    let tabs = device.tabs.expect("tabs");
    assert_eq!(tabs.magnetic.as_ref().expect("magnetic panel").buttons.len(), 2);
    let stages = controls(&tabs, "DPI stages");
    let third = find(stages, "perf.stage.x.2");
    assert_eq!((third.kind.as_str(), &third.current), ("number", &json!(1600)));
    assert_eq!((third.min, third.max, third.step), (Some(50.0), Some(30000.0), Some(50.0)));
    assert_eq!(find(stages, "perf.stage.y.2").current, json!(1600));
    assert_eq!(find(stages, "perf.dpiStage").current, json!(2));
    assert_eq!(find(stages, "perf.stageColor.1").current, json!("#00ff00"));
    assert_eq!(find(stages, "perf.stageCount").options.len(), 6);

    let write = |id: &str, value: Value| {
        block_on(service.write("mock:mag", "Lamzu", &format!("control:{id}"), value)).unwrap().unwrap()
    };
    write("perf.stage.x.0", json!(450));
    write("perf.stageColor.0", json!("#ffffff"));
    // Changing the count reshapes the section, so the new layout comes back.
    let reply = write("perf.stageCount", json!(2));
    let tabs: Tabs = serde_json::from_value(reply["tabs"].clone()).expect("new layout");
    let stages = controls(&tabs, "DPI stages");
    assert_eq!(find(stages, "perf.stage.x.0").current, json!(450));
    assert_eq!(find(stages, "perf.stage.y.0").current, json!(400), "Y keeps its own value");
    assert_eq!(find(stages, "perf.stageColor.0").current, json!("#ffffff"));
    assert_eq!(find(stages, "perf.dpiStage").current, json!(1), "moved off a removed stage");
    assert!(stages.iter().all(|c| c.id != "perf.stage.x.2"));

    // The magnetic panel: one write reaches both buttons.
    let reply = write("mag.trigger.both", json!(7));
    let tabs: Tabs = serde_json::from_value(reply["tabs"].clone()).expect("new panel");
    let panel = tabs.magnetic.expect("magnetic panel");
    assert!(panel.buttons.iter().all(|b| b.trigger_point == Some(7)));
    let reply = write("mag.rtOn.1", json!(true));
    let tabs: Tabs = serde_json::from_value(reply["tabs"].clone()).expect("new panel");
    assert!(tabs.magnetic.expect("magnetic panel").buttons[1].rapid_trigger_enabled);
}
