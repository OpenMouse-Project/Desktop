//! The judgements behind safe device writes: how to describe a failure, which
//! changes to ask about first, and whether a mouse kept what it was sent.
//! `app/safety.rs` acts on them.

use serde_json::Value;

/// A failed write or read, in words a person can act on. The driver's full
/// message goes to the log (see `hid.rs`).
pub fn problem(error: &str) -> String {
    // "No driver answered setX. Tried:\n  Name: why\n  Name: why": drivers that
    // simply lack the setting say nothing about the one that failed.
    let attempts: Vec<&str> = match error.split_once("Tried:") {
        Some((_, list)) => list
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| line.split_once(": ").map_or(line, |(_, why)| why))
            .collect(),
        None => vec![error.trim()],
    };
    let unsupported = |why: &str| {
        let why = why.to_ascii_lowercase();
        why.contains("not supported") || why.contains("doesn't support") || why.contains("is not a function")
    };
    let Some(why) = attempts.iter().copied().find(|why| !unsupported(why)) else {
        return "This mouse doesn't support that setting.".into();
    };
    let lower = why.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&["runtime stopped", "call dropped"]) {
        "The device service stopped. Restart OpenMouse and try again.".into()
    } else if has(&["timed out", "did not answer", "didn't answer"]) {
        "The mouse didn't respond. Check that it's awake and connected, then try again.".into()
    } else if has(&["busy"]) {
        "The mouse was busy. Try again in a moment.".into()
    } else if has(&["unknown interface", "not open", "disconnected", "no device"]) {
        "The mouse isn't connected. Reconnect it and try again.".into()
    } else {
        let first = why.lines().next().unwrap_or_default();
        let mut detail: String = first.chars().take(160).collect();
        if detail.len() < first.len() {
            detail.push('…');
        }
        crate::i18n::tf(
            "The mouse didn't accept the change: {detail}",
            &[("detail", &detail)],
        )
    }
}

/// The question to ask before a change that can leave someone unable to click,
/// or that disturbs the connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Warning {
    pub title: &'static str,
    pub detail: &'static str,
    pub proceed: &'static str,
}

/// Whether writing `value` to the control `id` should be confirmed first.
/// `label` and `current` are the control's, where the page has them.
pub fn warning(id: &str, label: &str, current: &Value, value: &Value) -> Option<Warning> {
    if id.starts_with("x.reset.resetButton") {
        return Some(Warning {
            title: "Reset button assignments?",
            detail: "Every button goes back to what it did out of the box. This can't be undone.",
            proceed: "Reset",
        });
    }
    if id == "mchose.kb.resetprofile" {
        return (value.as_i64() != Some(-1)).then_some(Warning {
            title: "Reset this profile?",
            detail: "Its lighting, actuation and settings go back to the factory ones. The keyboard restarts. This can't be undone.",
            proceed: "Reset",
        });
    }
    if id == "mchose.kb.calibrate" {
        return matches!(value.as_i64(), Some(0) | Some(2)).then_some(Warning {
            title: "Calibrate the keys?",
            detail: "The keyboard forgets its key calibration and relearns it as you press every key twice.",
            proceed: "Start",
        });
    }
    if id == "keychron.kb.clear" {
        return (value.as_i64() == Some(1)).then_some(Warning {
            title: "Clear this profile?",
            detail: "The active profile's actuation, rapid trigger and other key settings go back to the defaults. This can't be undone.",
            proceed: "Clear",
        });
    }
    if id == "keychron.kb.calibrate" || id == "irok.kb.calibrate" {
        return (value.as_i64() == Some(0)).then_some(Warning {
            title: "Calibrate the keys?",
            detail: "The keyboard relearns how far each key travels. Press every key all the way down, then stop calibration.",
            proceed: "Start",
        });
    }
    if id == "irok.kb.fnReset" {
        return Some(Warning {
            title: "Restore the Fn keys?",
            detail: "Every key on the Fn layer goes back to what it did out of the box. This can't be undone.",
            proceed: "Restore",
        });
    }
    if id == "mchose.kb.loadprofile" {
        return (value.as_str().is_some_and(|name| !name.is_empty())).then_some(Warning {
            title: "Load this saved profile?",
            detail: "The active profile's settings, lighting, keys and actuation are replaced. This can't be undone.",
            proceed: "Load",
        });
    }
    if id == "mchose.kb.deleteprofile" {
        return (value.as_i64() != Some(-1)).then_some(Warning {
            title: "Delete this profile?",
            detail: "It is removed from the keyboard. This can't be undone.",
            proceed: "Delete",
        });
    }
    if id.to_ascii_lowercase().contains("reset") {
        return Some(Warning {
            title: "Reset this device?",
            detail: "Its saved settings will be replaced with the factory ones. This can't be undone.",
            proceed: "Reset",
        });
    }
    if id == "x.lg.host" && value != current {
        return Some(Warning {
            title: "Switch to another computer?",
            detail: "The mouse leaves this computer straight away. Press the button underneath it to bring it back.",
            proceed: "Switch",
        });
    }
    if id == "omni.pair" {
        return (value.as_i64() == Some(1)).then_some(Warning {
            title: "Start pairing?",
            detail: "The receiver will open for a new device. A mouse already using it may be interrupted.",
            proceed: "Start pairing",
        });
    }
    if value == current {
        return None;
    }
    // These mice take the whole map and cannot report it.
    if id.starts_with("x.map.") {
        return Some(if id == "x.map.button1" {
            Warning {
                title: "Remap the left button?",
                detail: "It will stop left-clicking unless the new action does. The rest of the map is sent as shown here.",
                proceed: "Remap",
            }
        } else {
            Warning {
                title: "Send the button map?",
                detail: "The mouse can't report its buttons, so every button is set to what is shown here.",
                proceed: "Send",
            }
        });
    }
    if id == "perf.primaryButton" || id == "x.egg.leftHanded" {
        return Some(Warning {
            title: "Change the primary button?",
            detail: "The other button will do the clicking. You'll need it to change this back.",
            proceed: "Change",
        });
    }
    let button = ["gen.button/", "razer.button.", "egg.button.", "logi.button.", "logi.remap.", "x.atkButton.", "keychron.button/"]
        .iter()
        .any(|prefix| id.starts_with(prefix));
    let label = label.to_ascii_lowercase();
    let left = id == "logi.button.primary.0" || matches!(label.as_str(), "left" | "left button" | "left click");
    // Giving the left button its click back is not a risk.
    let restores = value.as_str() == Some("Left click") || (id == "logi.remap.80" && value.as_u64() == Some(0x50));
    (button && left && !restores).then_some(Warning {
        title: "Remap the left button?",
        detail: "It will stop left-clicking unless the new action does. Make sure you have another way to click.",
        proceed: "Remap",
    })
}

/// Whether a value read back from the mouse is the one that was written. Whole
/// and fractional forms of a number are the same value.
pub fn same_value(wrote: &Value, read: &Value) -> bool {
    match (wrote.as_f64(), read.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < 0.005,
        _ => wrote == read,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn failures_are_described_plainly() {
        let only_unsupported = "No driver answered setX. Tried:\n  A: setX not supported\n  B: setX not supported";
        assert_eq!(problem(only_unsupported), "This mouse doesn't support that setting.");
        let mixed = "No driver answered setDpi. Tried:\n  A: setDpi not supported\n  B: B.setDpi timed out after 15000ms";
        assert!(problem(mixed).starts_with("The mouse didn't respond"), "{}", problem(mixed));
        assert!(problem("This device is already busy with another request.").contains("busy"));
        assert!(problem("device runtime stopped").contains("Restart"));
        assert_eq!(
            problem("Sleep timeout must be 30 to 900 seconds."),
            "The mouse didn't accept the change: Sleep timeout must be 30 to 900 seconds."
        );
        assert!(problem(&"x".repeat(500)).chars().count() < 220);
    }

    #[test]
    fn risky_changes_ask_first_and_ordinary_ones_do_not() {
        let ask = |id, label, current: Value, value: Value| warning(id, label, &current, &value).is_some();
        assert!(ask("mchose.kb.deleteprofile", "Delete profile", json!(-1), json!(1)));
        assert!(!ask("mchose.kb.deleteprofile", "Delete profile", json!(-1), json!(-1)));
        assert!(ask("mchose.kb.resetprofile", "Reset profile", json!(-1), json!(2)));
        assert!(ask("mchose.kb.calibrate", "Calibrate keys", json!(-1), json!(0)));
        assert!(!ask("mchose.kb.calibrate", "Calibrate keys", json!(-1), json!(1)));
        assert!(ask("keychron.kb.clear", "Clear active profile", json!(-1), json!(1)));
        assert!(!ask("keychron.kb.clear", "Clear active profile", json!(-1), json!(-1)));
        assert!(ask("keychron.kb.calibrate", "Calibration", json!(-1), json!(0)));
        assert!(!ask("keychron.kb.calibrate", "Calibration", json!(-1), json!(2)));
        assert!(ask("irok.kb.calibrate", "Key travel calibration", json!(-1), json!(0)));
        assert!(!ask("irok.kb.calibrate", "Key travel calibration", json!(-1), json!(1)));
        assert!(!ask("irok.kb.calibrate", "Key travel calibration", json!(-1), json!(-1)));
        assert!(ask("mchose.kb.loadprofile", "Load saved profile", json!(""), json!("Racing")));
        assert!(!ask("mchose.kb.loadprofile", "Load saved profile", json!(""), json!("")));
        assert!(ask("omni.pair", "Pairing", Value::Null, json!(1)));
        assert!(!ask("omni.pair", "Pairing", Value::Null, json!(0)));
        assert!(ask("perf.primaryButton", "Primary button", json!("Left"), json!("Right")));
        assert!(!ask("perf.primaryButton", "Primary button", json!("Left"), json!("Left")));
        assert!(ask("gen.button/Left", "Left", json!("Left click"), json!("Back")));
        assert!(ask("logi.button.primary.0", "", Value::Null, json!("Back")));
        assert!(!ask("logi.button.primary.3", "", Value::Null, json!("Back")));
        assert!(ask("logi.remap.80", "Left click", Value::Null, json!(83)));
        assert!(!ask("logi.remap.80", "Left click", json!(83), json!(80)));
        assert!(ask("logi.button.primary.0", "", Value::Null, json!("Keyboard: Ctrl+C")));
        assert!(!ask("logi.button.primary.0", "", json!("Back"), json!("Left click")));
        assert!(!ask("gen.button/Forward", "Forward", json!("Forward"), json!("Back")));
        assert!(!ask("slx.modeL", "Left", json!(0), json!(1)));
        assert!(ask("brand.factoryReset", "Factory reset", Value::Null, json!(true)));
        assert!(ask("keychron.factoryReset", "Reset all mouse settings", Value::Null, json!("reset")));
        assert!(ask("x.egg.leftHanded", "Left-handed", json!(false), json!(true)));
        assert!(ask("x.atkButton.left", "Left button", json!("left-click"), json!("back")));
    }

    #[test]
    fn restoring_the_fn_keys_does_not_sound_like_a_full_reset() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::German);
        let fn_keys = warning("irok.kb.fnReset", "Restore Fn defaults", &Value::Null, &json!(1)).unwrap();
        assert_eq!(fn_keys.title, "Restore the Fn keys?");
        for text in [fn_keys.title, fn_keys.detail, fn_keys.proceed] {
            assert!(crate::i18n::lookup(text).is_some(), "{text}");
        }
        let everything = warning("irok.kb.factoryReset", "Factory reset", &Value::Null, &json!(1)).unwrap();
        assert_eq!(everything.title, "Reset this device?");
    }

    #[test]
    fn numbers_compare_by_value() {
        assert!(same_value(&json!(800), &json!(800.0)));
        assert!(!same_value(&json!(800), &json!(850)));
        assert!(same_value(&json!("High"), &json!("High")));
        assert!(!same_value(&json!(true), &json!(false)));
    }
}
