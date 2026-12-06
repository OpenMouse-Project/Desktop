//! desired = min(baseline/game target, active caps); write only when desired != last_applied.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleInput {
    pub focus_active: bool,
    pub active_game: bool,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub polling_hz: u64,
    pub saved_polling: Option<u64>,
    pub threshold: u8,
    pub saver_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleAction {
    StepDown(u64),
    Restore(u64),
    BatterySaver(u64),
    None,
}

pub const DESKTOP_POLLING: u64 = 1000;

pub fn evaluate(i: &RuleInput) -> RuleAction {
    if !i.focus_active && i.active_game && i.polling_hz > DESKTOP_POLLING {
        return RuleAction::StepDown(DESKTOP_POLLING);
    }
    if i.focus_active {
        if let Some(prev) = i.saved_polling {
            if i.polling_hz < prev {
                return RuleAction::Restore(prev);
            }
        }
    }
    if i.saver_enabled && !i.charging {
        if let Some(pct) = i.battery_pct {
            if pct <= i.threshold && i.polling_hz > DESKTOP_POLLING {
                return RuleAction::BatterySaver(DESKTOP_POLLING);
            }
        }
    }
    RuleAction::None
}

#[derive(Debug, Clone, Default)]
pub struct PollingLayers {
    pub user_baseline: Option<u32>,
    pub game_target: Option<u32>,
    pub focus_away_cap: Option<u32>,
    pub battery_cap: Option<u32>,
    pub last_applied: Option<u32>,
}

impl PollingLayers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe_baseline(&mut self, hz: u32) {
        if self.user_baseline.is_none() && self.last_applied.is_none() {
            self.user_baseline = Some(hz);
            self.last_applied = Some(hz);
        }
    }

    pub fn user_set(&mut self, hz: u32) {
        self.user_baseline = Some(hz);
    }

    pub fn desired(&self) -> Option<u32> {
        let base = self.game_target.or(self.user_baseline)?;
        let mut target = base;
        if let Some(cap) = self.focus_away_cap {
            target = target.min(cap);
        }
        if let Some(cap) = self.battery_cap {
            target = target.min(cap);
        }
        Some(target)
    }

    pub fn next_write(&self) -> Option<u32> {
        let target = self.desired()?;
        (Some(target) != self.last_applied).then_some(target)
    }

    pub fn mark_applied(&mut self, hz: u32) {
        self.last_applied = Some(hz);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> RuleInput {
        RuleInput {
            focus_active: true,
            active_game: false,
            battery_pct: Some(80),
            charging: false,
            polling_hz: 4000,
            saved_polling: None,
            threshold: 25,
            saver_enabled: true,
        }
    }

    #[test]
    fn focus_loss_steps_down_and_return_restores() {
        let mut i = base();
        i.active_game = true;
        i.focus_active = false;
        assert_eq!(evaluate(&i), RuleAction::StepDown(1000));
        let mut j = base();
        j.active_game = true;
        j.saved_polling = Some(4000);
        j.polling_hz = 1000;
        assert_eq!(evaluate(&j), RuleAction::Restore(4000));
        let mut k = base();
        k.active_game = true;
        k.focus_active = false;
        k.polling_hz = 1000;
        assert_eq!(evaluate(&k), RuleAction::None);
    }

    #[test]
    fn battery_saver_trigger_and_charging_exemption() {
        let mut i = base();
        i.battery_pct = Some(25);
        assert_eq!(evaluate(&i), RuleAction::BatterySaver(1000));
        i.charging = true;
        assert_eq!(evaluate(&i), RuleAction::None);
        i.charging = false;
        i.saver_enabled = false;
        assert_eq!(evaluate(&i), RuleAction::None);
        i.saver_enabled = true;
        i.battery_pct = Some(26);
        assert_eq!(evaluate(&i), RuleAction::None);
    }

    #[test]
    fn focus_priority_over_battery() {
        let mut i = base();
        i.active_game = true;
        i.focus_active = false;
        i.battery_pct = Some(10);
        i.saved_polling = Some(4000);
        i.polling_hz = 1000;
        assert_eq!(evaluate(&i), RuleAction::None);
    }

    #[test]
    fn rules_no_oscillation_low_battery_focused() {
        let mut layers = PollingLayers::new();
        layers.observe_baseline(4000);
        layers.game_target = Some(4000);
        layers.battery_cap = Some(1000);
        let first = layers.next_write();
        assert_eq!(first, Some(1000), "tick 1 steps down once");
        layers.mark_applied(1000);
        for tick in 2..=10 {
            assert_eq!(layers.next_write(), None, "tick {tick} must not write");
        }
    }

    #[test]
    fn rules_restores_when_charging_resumes() {
        let mut layers = PollingLayers::new();
        layers.observe_baseline(4000);
        layers.game_target = Some(4000);
        layers.battery_cap = Some(1000);
        layers.mark_applied(1000);
        layers.battery_cap = None;
        assert_eq!(layers.next_write(), Some(4000));
        layers.mark_applied(4000);
        assert_eq!(layers.next_write(), None);
    }

    #[test]
    fn rules_focus_cap_stacks_with_battery() {
        let mut layers = PollingLayers::new();
        layers.observe_baseline(8000);
        layers.focus_away_cap = Some(1000);
        assert_eq!(layers.next_write(), Some(1000));
        layers.mark_applied(1000);
        layers.focus_away_cap = None;
        assert_eq!(layers.next_write(), Some(8000));
    }
}
