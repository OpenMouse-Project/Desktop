use crate::write_safety::is_rescue;
use openmouse_protocol::{DeviceReadout, ProtocolError};
use serde_json::Value;
use std::collections::VecDeque;

pub const SETTLE_MS: u64 = 800;
pub const MAX_QUEUE_LEN: usize = 32;
pub const BUSY_RETRY_COUNT: usize = 10;
pub const BUSY_RETRY_MS: u64 = 500;

#[derive(Debug, Clone, PartialEq)]
pub struct QueuedEdit {
    pub key: String,
    pub control_id: String,
    pub value: Value,
}

impl QueuedEdit {
    pub fn is_rescue(&self) -> bool { is_rescue(&self.control_id, &self.value) }
}

#[derive(Debug, Default)]
pub struct WriteQueue {
    pending: VecDeque<QueuedEdit>,
    inflight: Option<QueuedEdit>,
    selected_key: Option<String>,
}

impl WriteQueue {
    pub fn new() -> Self { Self::default() }
    pub fn set_selected(&mut self, key: Option<String>) { self.selected_key = key; }
    pub fn selected(&self) -> Option<&str> { self.selected_key.as_deref() }
    pub fn pending_len(&self) -> usize { self.pending.len() }
    pub fn inflight(&self) -> Option<&QueuedEdit> { self.inflight.as_ref() }
    pub fn is_writing(&self) -> bool { self.inflight.is_some() }
    pub fn peek_pending(&self) -> Vec<QueuedEdit> { self.pending.iter().cloned().collect() }

    pub fn push(&mut self, edit: QueuedEdit) -> bool {
        if self.selected_key.as_deref() != Some(edit.key.as_str()) && !edit.is_rescue() {
            return false;
        }
        self.pending.retain(|e| !(e.key == edit.key && e.control_id == edit.control_id));
        if !edit.is_rescue() && self.pending.len() >= MAX_QUEUE_LEN {
            return false;
        }
        self.pending.push_back(edit);
        true
    }

    pub fn begin_next(&mut self) -> Option<QueuedEdit> {
        if self.inflight.is_some() { return None; }
        self.inflight = self.pending.pop_front();
        self.inflight.clone()
    }

    pub fn finish(&mut self, ok: bool) -> Vec<QueuedEdit> {
        let Some(done) = self.inflight.take() else { return Vec::new() };
        if ok {
            Vec::new()
        } else {
            let mut dropped = Vec::new();
            let mut kept = VecDeque::new();
            while let Some(e) = self.pending.pop_front() {
                if e.is_rescue() {
                    kept.push_back(e);
                } else {
                    dropped.push(e);
                }
            }
            self.pending = kept;
            if done.is_rescue() {
                self.pending.push_front(done);
            }
            dropped
        }
    }

    pub fn clear_inflight(&mut self) { self.inflight = None; }
}

/// Skipped for unverified values, write-only controls, and Logitech polling_rate.
pub fn is_mismatch(readout: &DeviceReadout, control_id: &str, expected: &Value) -> bool {
    if !readout.values_verified { return false; }
    if control_id == "dpi_active" {
        let Some(spec) = readout.control("dpi") else { return false };
        let openmouse_protocol::ControlKind::DpiStages { active, .. } = &spec.kind else { return false };
        return expected.as_f64().map(|f| !f.is_finite() || f < 0.0 || f.round() as usize != *active).unwrap_or(true);
    }
    if let Some(idx_str) = control_id.strip_prefix("dpi_stage.") {
        let Ok(idx) = idx_str.parse::<usize>() else { return true };
        let Some(spec) = readout.control("dpi") else { return false };
        let openmouse_protocol::ControlKind::DpiStages { stages, .. } = &spec.kind else { return false };
        let Some(stage) = stages.get(idx) else { return true };
        return expected.as_f64().map(|f| !f.is_finite() || (f64::from(stage.dpi) - f).abs() >= 0.005).unwrap_or(true);
    }
    let Some(spec) = readout.control(control_id) else { return false };
    if spec.write_only { return false; }
    if readout.brand.eq_ignore_ascii_case("Logitech") && control_id == "polling_rate" { return false; }
    let Some(actual) = readout.value(control_id) else { return false };
    if let (Some(a), Some(e)) = (actual.as_f64(), expected.as_f64()) {
        (a - e).abs() >= 0.005
    } else {
        actual != expected
    }
}

pub fn is_busy_retryable(err: &ProtocolError) -> bool {
    matches!(err, ProtocolError::Busy(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmouse_protocol::{ControlSpec, DeviceKey};
    use serde_json::json;
    fn edit(key: &str, control: &str, v: Value) -> QueuedEdit {
        QueuedEdit { key: key.into(), control_id: control.into(), value: v }
    }
    fn readout(brand: &str, verified: bool, dpi: f64, write_only: bool) -> DeviceReadout {
        let mut r = DeviceReadout::new(DeviceKey("046d:c547".into()), "Dev", brand, "drv", false);
        r.values_verified = verified;
        let mut c = ControlSpec::number("dpi", "DPI", "Sensor", dpi, 50.0, 25600.0, 50.0);
        c.write_only = write_only;
        r.controls = vec![c, ControlSpec::choice("polling_rate", "Rate", "Sensor", json!(1000), vec![(json!(1000), "1000".into())])];
        r.finish()
    }
    #[test]
    fn queue_one_inflight_and_dedup_newest_back() {
        let mut q = WriteQueue::new();
        q.set_selected(Some("046d:c547".into()));
        assert!(q.push(edit("046d:c547", "dpi", json!(800))));
        assert!(q.push(edit("046d:c547", "polling_rate", json!(500))));
        assert!(q.push(edit("046d:c547", "dpi", json!(1600))));
        let first = q.begin_next().expect("first");
        assert_eq!(first.control_id, "polling_rate");
        assert!(q.begin_next().is_none());
        q.finish(true);
        let second = q.begin_next().expect("second");
        assert_eq!(second.control_id, "dpi");
        assert_eq!(second.value, json!(1600));
    }
    #[test]
    fn queue_drops_nonrescue_for_unselected_keeps_rescue() {
        let mut q = WriteQueue::new();
        q.set_selected(Some("046d:c547".into()));
        assert!(!q.push(edit("1532:0091", "dpi", json!(800))));
        assert!(q.push(edit("1532:0091", "button.0", json!("Left click"))));
        assert_eq!(q.pending_len(), 1);
    }
    #[test]
    fn rescue_retained_on_write_failed() {
        let mut q = WriteQueue::new();
        q.set_selected(Some("046d:c547".into()));
        q.push(edit("046d:c547", "dpi", json!(800)));
        q.push(edit("1532:0091", "button.0", json!("Left click")));
        let _ = q.begin_next();
        q.finish(false);
        assert_eq!(q.pending_len(), 1);
        let rescue = q.begin_next().expect("rescue retained");
        assert!(rescue.is_rescue());
        q.finish(false);
        assert_eq!(q.pending_len(), 1);
        assert_eq!(q.begin_next().expect("rescue again").control_id, "button.0");
    }
    #[test]
    fn write_queue_failure_retains_only_rescue() {
        let mut q = WriteQueue::new();
        q.set_selected(Some("046d:c547".into()));
        q.push(edit("046d:c547", "dpi", json!(800)));
        q.push(edit("046d:c547", "polling_rate", json!(500)));
        q.push(edit("1532:0091", "button.0", json!("Left click")));
        let _ = q.begin_next();
        let dropped = q.finish(false);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].control_id, "polling_rate");
        let remaining = q.peek_pending();
        assert_eq!(remaining.len(), 1, "only rescue survives failure: {remaining:?}");
        assert!(remaining[0].is_rescue());
    }

    #[test]
    fn is_mismatch_verifies_dpi_active_and_dpi_stage_n() {
        let mut r = DeviceReadout::new(DeviceKey("046d:c547".into()), "Dev", "Logitech", "drv", false);
        r.values_verified = true;
        r.controls = vec![ControlSpec::dpi_stages(
            vec![
                openmouse_protocol::DpiStage { dpi: 400, x: None, y: None, lod: None },
                openmouse_protocol::DpiStage { dpi: 800, x: None, y: None, lod: None },
            ],
            1,
            50,
            22000,
            50,
        )];
        r = r.finish();

        assert!(!is_mismatch(&r, "dpi_active", &json!(1)));
        assert!(is_mismatch(&r, "dpi_active", &json!(0)));

        assert!(!is_mismatch(&r, "dpi_stage.1", &json!(800.0)));
        assert!(is_mismatch(&r, "dpi_stage.1", &json!(400.0)));
    }

    #[test]
    fn finish_false_returns_dropped_non_rescue_edits() {
        let mut q = WriteQueue::new();
        q.set_selected(Some("046d:c547".into()));
        q.push(edit("046d:c547", "dpi", json!(800)));
        q.push(edit("046d:c547", "polling_rate", json!(500)));
        let _ = q.begin_next();
        let dropped = q.finish(false);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].control_id, "polling_rate");
    }

    #[test]
    fn queue_respects_max_cap_for_non_rescue() {
        let mut q = WriteQueue::new();
        q.set_selected(Some("046d:c547".into()));
        for i in 0..35 {
            let _ = q.push(edit("046d:c547", &format!("ctrl.{}", i), json!(i)));
        }
        assert!(q.pending_len() <= MAX_QUEUE_LEN);
    }
    #[test]
    fn mismatch_skip_rules_and_tolerance() {
        let r = readout("Logitech", true, 800.0, false);
        assert!(!is_mismatch(&r, "dpi", &json!(800.004)));
        assert!(is_mismatch(&r, "dpi", &json!(1600)));
        assert!(!is_mismatch(&r, "polling_rate", &json!(500)));
        let unverified = readout("Logitech", false, 800.0, false);
        assert!(!is_mismatch(&unverified, "dpi", &json!(1600)));
        let wo = readout("Logitech", true, 800.0, true);
        assert!(!is_mismatch(&wo, "dpi", &json!(1600)));
        let razer = readout("Razer", true, 800.0, false);
        assert!(!is_mismatch(&razer, "polling_rate", &json!(1000)));
        assert!(is_mismatch(&razer, "polling_rate", &json!(500)));
    }
}
