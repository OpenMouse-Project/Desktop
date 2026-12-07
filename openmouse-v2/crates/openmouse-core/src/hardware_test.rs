//! Driver Verification Suite State Machine and Polling Metrics (Doc 08).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PollingMetrics {
    pub sample_count: usize,
    pub avg_hz: f64,
    pub median_ms: f64,
    pub stability_pct: f64,
    pub jitter_ms: f64,
    pub dropouts: usize,
}

pub fn compute_polling_metrics(intervals_ms: &[f64]) -> PollingMetrics {
    let mut f: Vec<f64> = intervals_ms
        .iter()
        .copied()
        .filter(|&v| v.is_finite() && (0.05..=1000.0).contains(&v))
        .collect();
    if f.is_empty() { return PollingMetrics::default(); }
    f.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let sample_count = f.len();
    let sum: f64 = f.iter().sum();
    let avg_hz = if sum > 0.0 { (sample_count as f64 * 1000.0) / sum } else { 0.0 };
    let median_ms = if sample_count % 2 == 1 { f[sample_count / 2] } else { (f[sample_count / 2 - 1] + f[sample_count / 2]) / 2.0 };
    let jitter_ms = f.iter().map(|&v| (v - median_ms).abs()).sum::<f64>() / sample_count as f64;
    let lb = median_ms * 0.5;
    let ub = median_ms * 1.5;
    let stable = f.iter().filter(|&&v| v >= lb && v <= ub).count();
    let stability_pct = (stable as f64 * 100.0) / sample_count as f64;
    let dropouts = f.iter().filter(|&&v| v > median_ms * 2.5).count();
    PollingMetrics { sample_count, avg_hz, median_ms, stability_pct, jitter_ms, dropouts }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestStageId { ReadBack, BrandChecks, PollingSample, WriteVerifyRestore, SupportedCrossCheck }

impl TestStageId {
    pub const ALL: [TestStageId; 5] = [
        TestStageId::ReadBack, TestStageId::BrandChecks, TestStageId::PollingSample,
        TestStageId::WriteVerifyRestore, TestStageId::SupportedCrossCheck,
    ];
    pub fn title(self) -> &'static str {
        match self {
            TestStageId::ReadBack => "Device Read-Back & Descriptor Validation",
            TestStageId::BrandChecks => "Brand & Firmware Quirks Verification",
            TestStageId::PollingSample => "High-Frequency Polling & Jitter Sample",
            TestStageId::WriteVerifyRestore => "Feature Write-Verify-Restore Round-Trip",
            TestStageId::SupportedCrossCheck => "Supported Devices List Cross-Check",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StageOutcome { Pending, Running, Pass, Fail, Skipped }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict { Pass, Fail, Incomplete }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageRecord { pub stage: TestStageId, pub outcome: StageOutcome, pub detail: String, pub elapsed_ms: u64 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareTestReport {
    pub device_key: String, pub device_name: String, pub brand: String, pub driver: String,
    pub verdict: Verdict, pub duration_ms: u64, pub polling: PollingMetrics,
    pub results: Vec<StageRecord>, pub supported_listed: bool, pub build_version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HardwareTestPhase {
    Idle,
    Ready { device_key: String, device_name: String },
    Running {
        device_key: String, device_name: String, brand: String, driver: String,
        stage_idx: usize, progress: f32, baseline_dpi: Option<u32>, baseline_polling: Option<u32>,
        polling: PollingMetrics, results: Vec<StageRecord>, started_tick: u64,
    },
    Completed(HardwareTestReport),
}

pub struct HardwareTestMachine { pub phase: HardwareTestPhase }

impl Default for HardwareTestMachine { fn default() -> Self { Self::new() } }

impl HardwareTestMachine {
    pub fn new() -> Self { Self { phase: HardwareTestPhase::Idle } }

    pub fn sync_device(&mut self, device: Option<(&str, &str)>) {
        match &self.phase {
            HardwareTestPhase::Running { device_key, device_name, brand, driver, .. } => {
                if device.is_none() {
                    let (k, n, b, d) = (device_key.clone(), device_name.clone(), brand.clone(), driver.clone());
                    self.abort_impl(&k, &n, &b, &d, "Device disconnected during test", "unknown", 0);
                }
            }
            HardwareTestPhase::Completed(_) => {}
            _ => {
                self.phase = if let Some((k, n)) = device {
                    HardwareTestPhase::Ready { device_key: k.into(), device_name: n.into() }
                } else {
                    HardwareTestPhase::Idle
                };
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(&mut self, device_key: &str, device_name: &str, brand: &str, driver: &str, baseline_dpi: Option<u32>, baseline_polling: Option<u32>, tick: u64) -> bool {
        match &self.phase {
            HardwareTestPhase::Ready { .. } | HardwareTestPhase::Idle => {
                let results = TestStageId::ALL.iter().enumerate().map(|(i, &stage)| StageRecord {
                    stage,
                    outcome: if i == 0 { StageOutcome::Running } else { StageOutcome::Pending },
                    detail: if i == 0 { "Starting stage...".into() } else { "".into() },
                    elapsed_ms: 0,
                }).collect();
                self.phase = HardwareTestPhase::Running {
                    device_key: device_key.into(), device_name: device_name.into(),
                    brand: brand.into(), driver: driver.into(), stage_idx: 0, progress: 0.0,
                    baseline_dpi, baseline_polling, polling: PollingMetrics::default(), results, started_tick: tick,
                };
                true
            }
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn advance_stage(&mut self, outcome: StageOutcome, detail: String, elapsed_ms: u64, polling: Option<PollingMetrics>, supported_listed: bool, build_version: &str, now_tick: u64) {
        let (dk, dn, b, dr, sidx, st, mut cur_polling, mut res) = match &self.phase {
            HardwareTestPhase::Running { device_key, device_name, brand, driver, stage_idx, started_tick, polling: p, results, .. } =>
                (device_key.clone(), device_name.clone(), brand.clone(), driver.clone(), *stage_idx, *started_tick, p.clone(), results.clone()),
            _ => return,
        };
        if let Some(p) = polling {
            cur_polling = p;
        }
        if sidx < res.len() { res[sidx] = StageRecord { stage: TestStageId::ALL[sidx], outcome, detail, elapsed_ms }; }
        let failed = outcome == StageOutcome::Fail;
        let next = sidx + 1;
        if failed || next >= TestStageId::ALL.len() {
            for r in res.iter_mut().skip(sidx + 1) { r.outcome = StageOutcome::Skipped; }
            let verdict = if failed || res.iter().any(|r| r.outcome == StageOutcome::Fail) { Verdict::Fail }
                          else if res.iter().any(|r| matches!(r.outcome, StageOutcome::Pending | StageOutcome::Running)) { Verdict::Incomplete }
                          else { Verdict::Pass };
            self.phase = HardwareTestPhase::Completed(HardwareTestReport {
                device_key: dk, device_name: dn, brand: b, driver: dr, verdict,
                duration_ms: now_tick.saturating_sub(st), polling: cur_polling,
                results: res, supported_listed, build_version: build_version.into(),
            });
        } else {
            res[next].outcome = StageOutcome::Running;
            res[next].detail = "Running stage...".into();
            let progress = next as f32 / TestStageId::ALL.len() as f32;
            if let HardwareTestPhase::Running { stage_idx, progress: p, polling: pol, results: r, .. } = &mut self.phase {
                *stage_idx = next; *p = progress; *pol = cur_polling; *r = res;
            }
        }
    }

    pub fn abort(&mut self, reason: &str, build_version: &str, now_tick: u64) {
        let (dk, dn, b, dr) = match &self.phase {
            HardwareTestPhase::Running { device_key, device_name, brand, driver, .. } =>
                (device_key.clone(), device_name.clone(), brand.clone(), driver.clone()),
            _ => return,
        };
        self.abort_impl(&dk, &dn, &b, &dr, reason, build_version, now_tick);
    }

    #[allow(clippy::too_many_arguments)]
    fn abort_impl(&mut self, dk: &str, dn: &str, b: &str, dr: &str, reason: &str, build_version: &str, now_tick: u64) {
        if let HardwareTestPhase::Running { started_tick, results, stage_idx, .. } = &self.phase {
            let mut res = results.clone();
            if *stage_idx < res.len() { res[*stage_idx].outcome = StageOutcome::Fail; res[*stage_idx].detail = reason.into(); }
            for r in res.iter_mut().skip(stage_idx + 1) { r.outcome = StageOutcome::Skipped; }
            self.phase = HardwareTestPhase::Completed(HardwareTestReport {
                device_key: dk.into(), device_name: dn.into(), brand: b.into(), driver: dr.into(),
                verdict: Verdict::Incomplete, duration_ms: now_tick.saturating_sub(*started_tick),
                polling: PollingMetrics::default(), results: res, supported_listed: false, build_version: build_version.into(),
            });
        }
    }

    pub fn reset(&mut self, device: Option<(&str, &str)>) {
        self.phase = if let Some((k, n)) = device {
            HardwareTestPhase::Ready { device_key: k.into(), device_name: n.into() }
        } else {
            HardwareTestPhase::Idle
        };
    }

    pub fn export_json(&self) -> Option<String> {
        match &self.phase { HardwareTestPhase::Completed(r) => serde_json::to_string_pretty(r).ok(), _ => None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_polling_metrics() {
        assert_eq!(compute_polling_metrics(&[]).sample_count, 0);
        assert_eq!(compute_polling_metrics(&[f64::NAN, f64::INFINITY, -1.0]).sample_count, 0);
        let m = compute_polling_metrics(&[1.0, 1.0, 1.0, 1.1, 0.9, 3.0]);
        assert_eq!(m.sample_count, 6);
        assert!(m.avg_hz > 0.0);
        assert_eq!(m.dropouts, 1);
    }

    #[test]
    fn test_machine_lifecycle() {
        let mut m = HardwareTestMachine::new();
        assert_eq!(m.phase, HardwareTestPhase::Idle);
        m.sync_device(Some(("dev-1", "Mouse")));
        assert!(m.start("dev-1", "Mouse", "Logitech", "G", Some(800), Some(1000), 10));
        for i in 0..5 {
            let pol = if i == 2 { Some(PollingMetrics { sample_count: 5, avg_hz: 1000.0, median_ms: 1.0, stability_pct: 100.0, jitter_ms: 0.0, dropouts: 0 }) } else { None };
            m.advance_stage(StageOutcome::Pass, "OK".into(), 10, pol, true, "1.0", 20 + i * 10);
        }
        match &m.phase {
            HardwareTestPhase::Completed(rep) => {
                assert_eq!(rep.verdict, Verdict::Pass);
                assert!(rep.supported_listed);
                assert!(m.export_json().is_some());
            }
            _ => panic!("Expected completed"),
        }
    }

    #[test]
    fn test_machine_fail_and_disconnect() {
        let mut m = HardwareTestMachine::new();
        m.sync_device(Some(("dev-1", "Mouse")));
        m.start("dev-1", "Mouse", "Razer", "Synapse", None, None, 0);
        m.advance_stage(StageOutcome::Fail, "Bad".into(), 5, None, false, "1.0", 10);
        match &m.phase {
            HardwareTestPhase::Completed(rep) => assert_eq!(rep.verdict, Verdict::Fail),
            _ => panic!("Expected fail verdict"),
        }

        let mut m2 = HardwareTestMachine::new();
        m2.sync_device(Some(("dev-1", "Mouse")));
        m2.start("dev-1", "Mouse", "Razer", "Synapse", None, None, 0);
        m2.sync_device(None);
        match &m2.phase {
            HardwareTestPhase::Completed(rep) => assert_eq!(rep.verdict, Verdict::Incomplete),
            _ => panic!("Expected incomplete on disconnect"),
        }

        let mut m3 = HardwareTestMachine::new();
        m3.sync_device(Some(("dev-1", "Mouse")));
        m3.start("dev-1", "Mouse", "Razer", "Synapse", None, None, 0);
        m3.abort("Cancelled", "1.0", 15);
        match &m3.phase {
            HardwareTestPhase::Completed(rep) => assert_eq!(rep.verdict, Verdict::Incomplete),
            _ => panic!("Expected incomplete on abort"),
        }
    }
}
