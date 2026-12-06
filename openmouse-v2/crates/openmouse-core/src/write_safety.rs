//! Write-confirmation rules. Order is contractual; do not reorder.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PendingWarning {
    pub key: String,
    pub control_id: String,
    pub value: Value,
    pub message: String,
}

fn values_equal(a: &Value, b: &Value) -> bool {
    if a == b { return true; }
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 0.005,
        _ => false,
    }
}

pub fn is_left_button_restore(control_id: &str, value: &Value) -> bool {
    if control_id != "button.0" && control_id != "logi.remap.80" { return false; }
    value.as_str() == Some("Left click") || value.as_u64() == Some(80) || value.as_f64() == Some(80.0)
}

pub fn is_rescue(control_id: &str, value: &Value) -> bool { is_left_button_restore(control_id, value) }

pub fn warning(control_id: &str, new_value: &Value, current_value: &Value, brand: &str) -> Option<String> {
    if control_id == "button.reset" || control_id == "buttons.reset" || control_id == "button.reset_map" {
        return Some("This resets the entire button map to factory defaults.".into());
    }
    if brand.eq_ignore_ascii_case("MCHOSE") && control_id == "profile" && new_value.as_i64() == Some(-1) {
        return Some("Profile -1 is the empty/deleted slot; writing it clears the onboard profile.".into());
    }
    if control_id.contains("calibrate") {
        if let Some(v) = new_value.as_i64() {
            if v == 0 || v == 2 {
                return Some("This calibration mode can move the sensor; continue only if intended.".into());
            }
        }
    }
    if control_id.contains("reset") {
        return Some("This control resets device state.".into());
    }
    if control_id.contains("host") || control_id.contains("channel") {
        return Some("Switching host/channel disconnects the current connection.".into());
    }
    if control_id == "omni.pair" && new_value.as_i64() == Some(1) {
        return None;
    }
    if values_equal(new_value, current_value) {
        return None;
    }
    if control_id.starts_with("x.map.") {
        return Some("Remapping an extra button can break macros bound to it.".into());
    }
    if control_id == "primary_button" || control_id.contains("primary") {
        return Some("Changing the primary button swaps left/right click behavior.".into());
    }
    if control_id == "button.0" || control_id == "logi.remap.80" {
        if is_left_button_restore(control_id, new_value) { return None; }
        return Some("Remapping left click away from its default can strand the cursor; a restore edit stays available.".into());
    }
    None
}

pub fn problem(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("runtime") && lower.contains("stopped") {
        return "The device runtime stopped. Reconnect the device and try again.".into();
    }
    if lower.contains("timeout") || lower.contains("timed out") {
        return "The device did not respond in time. Try again.".into();
    }
    if lower.contains("busy") {
        return "This device is already busy with another request. Try again in a moment.".into();
    }
    if lower.contains("disconnect") || lower.contains("not open") || lower.contains("no such device") {
        return "The device disconnected. Reconnect it and try again.".into();
    }
    let trimmed: String = raw.chars().take(160).collect();
    if trimmed.is_empty() { "Something went wrong while writing.".into() } else { trimmed }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn safety_rule1_reset_button_map() {
        assert!(warning("button.reset", &json!(1), &json!(0), "Logitech").is_some());
    }
    #[test]
    fn safety_rule2_mchose_sentinel() {
        assert!(warning("profile", &json!(-1), &json!(0), "MCHOSE").is_some());
        assert!(warning("profile", &json!(1), &json!(0), "MCHOSE").is_none());
        assert!(warning("profile", &json!(-1), &json!(0), "Wuque").is_none());
    }
    #[test]
    fn safety_rule3_calibrate() {
        assert!(warning("sensor.calibrate", &json!(0), &json!(1), "X").is_some());
        assert!(warning("sensor.calibrate", &json!(2), &json!(1), "X").is_some());
        assert!(warning("sensor.calibrate", &json!(1), &json!(3), "X").is_none());
    }
    #[test]
    fn safety_rule4_any_reset_before_unchanged() {
        assert!(warning("factory_reset", &json!(1), &json!(1), "X").is_some());
    }
    #[test]
    fn safety_rule5_host_switch() {
        assert!(warning("host.channel", &json!(2), &json!(1), "X").is_some());
    }
    #[test]
    fn safety_rule6_omni_pair_early_none() {
        assert!(warning("omni.pair", &json!(1), &json!(0), "Logitech").is_none());
    }
    #[test]
    fn safety_rule7_unchanged_none() {
        assert!(warning("x.map.4", &json!("A"), &json!("A"), "X").is_none());
        assert!(warning("dpi", &json!(800.0), &json!(800.004), "X").is_none());
    }
    #[test]
    fn safety_rule8_xmap() {
        assert!(warning("x.map.4", &json!("B"), &json!("A"), "X").is_some());
    }
    #[test]
    fn safety_rule9_primary() {
        assert!(warning("primary_button", &json!("right"), &json!("left"), "X").is_some());
    }
    #[test]
    fn safety_rule10_left_button_and_restore() {
        assert!(warning("button.0", &json!("Right click"), &json!("Left click"), "Logitech").is_some());
        assert!(warning("button.0", &json!("Left click"), &json!("Right click"), "Logitech").is_none());
        assert!(warning("logi.remap.80", &json!(80), &json!(81), "Logitech").is_none());
        assert!(is_rescue("logi.remap.80", &json!(80)));
        assert!(!is_rescue("logi.remap.80", &json!(81)));
    }
    #[test]
    fn safety_rule11_default_none() {
        assert!(warning("dpi", &json!(1600), &json!(800), "Logitech").is_none());
    }
    #[test]
    fn problem_branches_in_order() {
        assert!(problem("runtime stopped unexpectedly").contains("runtime stopped"));
        assert!(problem("read timeout after 10s").contains("did not respond"));
        assert!(problem("DEVICE BUSY").contains("busy"));
        assert!(problem("device disconnected").contains("disconnected"));
        assert!(problem("not open").contains("disconnected"));
        let long = "x".repeat(300);
        assert_eq!(problem(&long).chars().count(), 160);
        assert_eq!(problem(""), "Something went wrong while writing.");
    }
}
