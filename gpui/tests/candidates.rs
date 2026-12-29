//! Candidate listing (`__api.listCandidates`) against a stubbed HID host.
//!
//! The stub serves one interface group per case, shaped like what the Rust
//! HID layer hands the JS side on Windows: every collection of a
//! (vendor, product) pair merged into one `collections` list. The ATK A9
//! Plus 2.0+ cases carry the `0xff05:0x0001` configuration collection with
//! *no* report ids listed - the shape produced when that interface's report
//! descriptor could not be read and only its hidapi `(usage_page, usage)`
//! was known (see `interface_collections` in crates/openmouse-hid). A
//! browser always lists report ids, so the web app never sees this shape.

use rquickjs::{Context, Runtime};

const BUNDLE: &str = include_str!("../js/dist/bundle.js");

const STUB: &str = r#"
globalThis.__host = {
  platform: "windows",
  log() {},
  sleep() { return new Promise(() => {}); },
  invoke(command, argsJson) {
    const args = JSON.parse(argsJson || "{}");
    if (command === "hid_list_interfaces") {
      const ids = args.vendorIds || [];
      return Promise.resolve(JSON.stringify(globalThis.__fakeInterfaces.filter(info => ids.includes(info.vendorId))));
    }
    if (command === "hid_vendors_with_usage") return Promise.resolve("[]");
    return Promise.resolve("");
  },
};
const collection = (usagePage, usage, outputReports = []) =>
  ({ usagePage, usage, inputReports: [], outputReports, featureReports: [], children: [] });
const iface = (key, productId, productString, collections) =>
  ({ key, vendorId: 0x373b, productId, productString, manufacturerString: "ATK", collections, connectionToken: key });
globalThis.__fakeInterfaces = [
  // ATK A9 Plus 2.0+, wired: ff05 collection present, report ids not listed.
  iface("373b:1263", 0x1263, "ATK A9 PLUS 2.0 NK", [collection(0x0001, 0x0002), collection(0xff05, 0x0001)]),
  // The same mouse behind its NearLink Nano receiver.
  iface("373b:1216", 0x1216, "NK mouse NANO dongle", [collection(0x0001, 0x0002), collection(0xff05, 0x0001)]),
  // An unknown ATK pid with an ff05 collection: no driver may claim it.
  iface("373b:9999", 0x9999, "Mystery ATK", [collection(0xff05, 0x0001)]),
  // Control: a BITMOUSE pid whose descriptor did list report 8 (the browser shape).
  iface("373b:1154", 0x1154, "ATK ZERO", [collection(0xff05, 0x0001, [{ reportId: 8, items: [{ reportSize: 8, reportCount: 63 }] }])]),
  // HID++ is shared by mice, keyboards and receivers. Dedicated keyboard IDs
  // should take the keyboard route while receivers remain eligible as mice.
  ...[[0xc33e, "G915"], [0xc356, "G915 X LIGHTSPEED"], [0xc08b, "G502 HERO"], [0xc541, "LIGHTSPEED receiver"]]
    .map(([pid, name]) => ({ key: "046d:" + pid.toString(16), vendorId: 0x046d,
      productId: pid, productString: name, manufacturerString: "Logitech",
      collections: [collection(0xff00, 1)], connectionToken: pid.toString(16) })),
  ...[
    [0x3151, 0x502d, "X68HE", [[1, 6], [0xffff, 2]]],
    [0x3151, 0x4015, "K85", [[1, 6], [0xffff, 2]]],
    [0x3151, 0x4026, "Fantech mouse", [[1, 2], [0xffff, 2]]],
    [0x3434, 0xd026, "Keychron mouse", [[1, 2], [0x8c, 1], [0xff60, 0x61]]],
  ].map(([vendorId, productId, productString, usages]) => {
    const key = [vendorId, productId].map((id) => id.toString(16).padStart(4, "0")).join(":");
    return { key, vendorId, productId, productString, manufacturerString: "",
      collections: usages.map(([page, usage]) => collection(page, usage)), connectionToken: key };
  }),
  ...[[0x006b, "KO-ONE receiver"], [0x001d, "Maya X receiver"]].map(([productId, productString]) => {
    const key = "373e:" + productId.toString(16).padStart(4, "0");
    return { key, vendorId: 0x373e, productId, productString, manufacturerString: "", connectionToken: key,
      collections: [{ ...collection(0xffff, 0), featureReports: [{ reportId: 0, items: [{ reportSize: 8, reportCount: 64 }] }] }] };
  }),
];
"#;

/// Evaluates one `__api` promise expression in the bundle against the stub
/// host and returns its JSON string result.
fn evaluate(expression: &str) -> String {
    let runtime = Runtime::new().expect("runtime");
    let context = Context::full(&runtime).expect("context");
    let json = context
        .with(|ctx| -> rquickjs::Result<String> {
            ctx.eval::<(), _>(STUB)?;
            ctx.eval::<(), _>(BUNDLE)?;
            ctx.eval::<(), _>(format!(
                "{expression}.then(s => {{ globalThis.__done = s; }}, \
                 e => {{ globalThis.__error = String((e && e.stack) || e); }})"
            ))?;
            // Pump promise continuations until the call settles: the stub
            // host answers every invoke immediately, so this terminates.
            for _ in 0..100_000 {
                if ctx.globals().contains_key("__done")? || ctx.globals().contains_key("__error")? {
                    break;
                }
                if !ctx.execute_pending_job() {
                    break;
                }
            }
            if let Some(error) = ctx.globals().get::<_, Option<String>>("__error")? {
                return Ok(format!("__error__{error}"));
            }
            Ok(ctx.globals().get::<_, Option<String>>("__done")?.unwrap_or_default())
        })
        .expect("bundle runs");
    assert!(!json.is_empty() && !json.starts_with("__error__"), "{expression} settles: {json}");
    json
}

/// Runs `listCandidates` in the bundle against the stub host and returns the
/// parsed candidate array.
fn list_candidates() -> serde_json::Value {
    let json = evaluate("__api.listCandidates()");
    serde_json::from_str(&json).expect("candidate list parses")
}

#[test]
fn atk_a9_plus_2_0_is_listed_without_report_ids_on_its_config_collection() {
    let candidates = list_candidates();
    let listed: Vec<&str> = candidates
        .as_array()
        .expect("candidate array")
        .iter()
        .filter_map(|c| c["info"]["key"].as_str())
        .collect();

    // Control first: the pid with report ids listed was always claimed.
    assert!(listed.contains(&"373b:1154"), "ATK ZERO (1154) listed, got {listed:?}");
    // The A9 Plus 2.0+ on both transports, descriptor reports or not.
    assert!(listed.contains(&"373b:1263"), "ATK A9 Plus 2.0+ wired (1263) listed, got {listed:?}");
    assert!(listed.contains(&"373b:1216"), "ATK A9 Plus 2.0+ receiver (1216) listed, got {listed:?}");
    // An ff05 collection alone never claims an unknown pid.
    assert!(!listed.contains(&"373b:9999"), "unknown pid (9999) not listed, got {listed:?}");
}

#[test]
fn atk_a9_plus_2_0_artwork_resolves_by_key_and_by_driver_name() {
    let art = |args: &str| -> serde_json::Value {
        let json = evaluate(&format!("__api.deviceImage({args})"));
        serde_json::from_str(&json).expect("artwork result parses")
    };

    // By USB key (wired and receiver). Like the web app as merged in
    // openmouse#2066, the render is CDN-resident, not committed to the repo:
    // the mapping resolves to img.openmouse.app, and the bounds below apply
    // as soon as the upload lands there.
    for key in ["373b:1263", "373b:1216"] {
        let result = art(&format!(r#"JSON.stringify(["{key}", "ATK A9 Plus 2.0+"])"#));
        assert_eq!(result["filename"], "atk-a9-plus-2-0.png", "{key} artwork");
        assert_eq!(result["url"], "https://img.openmouse.app/atk-a9-plus-2-0.png", "{key} artwork url");
        assert!(result["art"].is_object(), "{key} artwork has placement bounds");
    }
    // By driver-reported product string, as a shared receiver is named.
    let by_name = art(r#"JSON.stringify([null, "ATK A9 PLUS 2.0 NK"])"#);
    assert_eq!(by_name["filename"], "atk-a9-plus-2-0.png");
    // The plain A9 Plus is a different revision and keeps the placeholder path.
    let plain = art(r#"JSON.stringify([null, "ATK A9 Plus"])"#);
    assert_ne!(plain["filename"], "atk-a9-plus-2-0.png");
}

#[test]
fn logitech_keyboards_are_listed_as_keyboards() {
    let candidates = list_candidates();
    let candidate = |key: &str| {
        candidates
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["info"]["key"] == key)
            .unwrap()
    };
    for key in ["046d:c33e", "046d:c356"] {
        assert_eq!(candidate(key)["kind"], "keyboard", "{key} must use the keyboard driver");
    }
    for key in ["046d:c08b", "046d:c541"] {
        assert_ne!(candidate(key)["kind"], "keyboard", "{key} must remain a mouse candidate");
    }
}

#[test]
fn keyboards_go_to_their_driver_and_mice_stay_mice() {
    let candidates = list_candidates();
    let kind = |key: &str| {
        let found = candidates.as_array().unwrap().iter().find(|c| c["info"]["key"] == key);
        found.unwrap_or_else(|| panic!("{key} is not listed"))["kind"].clone()
    };
    for key in ["3151:502d", "3151:4015"] {
        assert_eq!(kind(key), "keyboard", "{key} has a keyboard driver");
    }
    for key in ["3151:4026", "3434:d026"] {
        assert_ne!(kind(key), "keyboard", "{key} must remain a mouse candidate");
    }
}

#[test]
fn a_listed_mouse_shows_its_own_brand_not_the_one_of_its_driver() {
    let candidates = list_candidates();
    for (key, driver, shown) in [("373e:006b", "Lamzu", "CRDRAKO"), ("373e:001d", "Lamzu", "Lamzu"), ("046d:c08b", "Logitech", "Logitech")] {
        let found = candidates.as_array().unwrap().iter().find(|c| c["info"]["key"] == key);
        let found = found.unwrap_or_else(|| panic!("{key} is not listed"));
        assert_eq!(found["brands"][0], driver, "{key} driver brand");
        assert_eq!(found["displayBrand"], shown, "{key} shown brand");
    }
}

// The stub answers only identity reads on a synthetic paired keyboard and
// rejects mouse sensor feature lookups. No real device is opened.
const C541_DISCOVERY: &str = r#"
(async () => {
  const originalInvoke = __host.invoke;
  let requests = 0;
  let opens = 0;
  let modelIds = [0xb3, 0x54, 0x40, 0x7c, 0xc3, 0x3e];
  __host.invoke = (command, argsJson) => {
    const args = JSON.parse(argsJson || "{}");
    if (command === "hid_open") { opens++; return Promise.resolve(""); }
    if (command === "hid_close") return Promise.resolve("");
    if (command !== "hid_send_report") return originalInvoke(command, argsJson);
    requests++;
    const [slot, feature, fn, hi, lo] = args.data;
    const method = fn >> 4;
    let reply;
    if (slot !== 1) reply = [slot, 0x8f, feature, fn, 2, 0];
    else if (feature === 0 && method === 0) {
      const index = hi === 0 && lo === 3 ? 1 : hi === 0x80 && lo === 0x40 ? 2 : 0;
      reply = [slot, feature, fn, index, 0, 0];
    } else if (feature === 1 && method === 0) {
      reply = [slot, feature, fn, 0, 0, 0, 0, 0, 0, 4, ...modelIds, 0, 0, 0];
    } else if (feature === 1 && method === 1) {
      reply = [slot, feature, fn, 0, 0, 0, 0, 0, 0];
    } else if (feature === 2 && method === 0) {
      reply = [slot, feature, fn, 0, 100, 10, 0, 0, 0, 0];
    } else if (feature === 2 && method === 1) {
      reply = [slot, feature, fn, 0, 45, 0];
    } else throw new Error("Unexpected synthetic write or request");
    while (reply.length < 19) reply.push(0);
    __dispatch("hid-input-report", JSON.stringify({
      key: "046d:" + args.productId.toString(16), reportId: args.reportId, data: reply,
    }));
    return Promise.resolve("");
  };
  const receiver = (pid, token) => ({
    key: "046d:" + pid.toString(16), vendorId: 0x046d, productId: pid,
    productString: "USB Receiver", manufacturerString: "Logitech",
    collections: [collection(0xff00, 1), collection(0xff00, 2)], connectionToken: token,
  });
  const list = async () => JSON.parse(await __api.listCandidates());
  const keyboard = (rows, key) => rows.find(c => c.info.key === key + "/keyboard");
  const connect = async () => {
    try { await __api.connect("046d:c541"); return ""; }
    catch (error) { return String(error); }
  };
  globalThis.__fakeInterfaces = [receiver(0xc541, "first")];
  const initial = await list();
  const initialRequests = requests;
  const error = await connect();
  const found = keyboard(await list(), "046d:c541");
  const afterConnectRequests = requests;
  const cached = keyboard(await list(), "046d:c541");
  const cachedRequests = requests;
  const repeatedError = await connect();
  const readout = JSON.parse(await __api.connect("046d:c541/keyboard"));
  const beforeWrite = { requests, opens };
  let writeError = "";
  try {
    await __api.writeOnce(JSON.stringify({
      key: "046d:c541/keyboard", brand: "Logitech", action: "control:kb.shared.brightness", value: 50,
    }));
  } catch (error) { writeError = String(error); }
  const afterWrite = { requests, opens };
  // A new physical connection with the same USB ID must not inherit the card.
  globalThis.__fakeInterfaces = [receiver(0xc541, "second")];
  const replaced = keyboard(await list(), "046d:c541");
  globalThis.__fakeInterfaces = [];
  await list();
  globalThis.__fakeInterfaces = [receiver(0xc541, "first")];
  const reconnected = keyboard(await list(), "046d:c541");
  modelIds = [0x12, 0x34, 0, 0, 0, 0];
  const unknownError = await connect();
  const unknown = keyboard(await list(), "046d:c541");
  // C547's existing shared-keyboard path still works without a prior rejection.
  modelIds = [0x40, 0xb6, 0, 0, 0, 0];
  globalThis.__fakeInterfaces = [receiver(0xc547, "shared")];
  const shared = keyboard(await list(), "046d:c547");
  return JSON.stringify({
    initial, initialRequests, error, found, cached, afterConnectRequests,
    cachedRequests, repeatedError, readout, beforeWrite, afterWrite, writeError,
    replaced: !!replaced, reconnected: !!reconnected, unknownError, unknown: !!unknown, shared,
  });
})()
"#;

#[test]
fn c541_g915_is_discovered_only_after_the_mouse_driver_rejects_it() {
    let result: serde_json::Value = serde_json::from_str(&evaluate(C541_DISCOVERY)).unwrap();
    assert_eq!(result["initial"].as_array().unwrap().len(), 1);
    assert_eq!(result["initialRequests"], 0);
    let error = result["error"].as_str().unwrap();
    assert!(error.contains("is not a mouse"));
    assert!(error.contains("Keyboard discovered; rescan needed."));
    assert_eq!(result["found"]["kind"], "keyboard");
    assert_eq!(result["found"]["info"]["productString"], "G915");
    assert_eq!(result["found"]["info"]["receiverKey"], "046d:c541");
    assert_eq!(result["cached"], result["found"]);
    assert_eq!(result["cachedRequests"], result["afterConnectRequests"]);
    assert!(!result["repeatedError"].as_str().unwrap().contains("Keyboard discovered; rescan needed."));
    assert_eq!(result["readout"]["status"]["name"], "G915");
    assert_eq!(result["readout"]["status"]["brightness"]["value"], 45);
    assert_eq!(result["readout"]["status"]["ui"]["settingsReady"], false);
    assert!(result["readout"]["tabs"]["advanced"].as_array().unwrap().iter().all(|section| {
        section["controls"].as_array().unwrap().iter().all(|control| control["kind"] == "info")
    }));
    assert!(result["writeError"].as_str().unwrap().contains("read-only"));
    assert_eq!(result["afterWrite"], result["beforeWrite"]);
    assert_eq!(result["replaced"], false);
    assert_eq!(result["reconnected"], false);
    let unknown_error = result["unknownError"].as_str().unwrap();
    assert!(unknown_error.contains("is not a mouse"));
    assert!(!unknown_error.contains("Keyboard discovered; rescan needed."));
    assert_eq!(result["unknown"], false);
    assert_eq!(result["shared"]["kind"], "keyboard");
    assert_eq!(result["shared"]["info"]["receiverKey"], "046d:c547");
}
