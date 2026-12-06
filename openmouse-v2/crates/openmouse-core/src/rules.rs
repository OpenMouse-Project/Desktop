//! desired = min(baseline/game target, active caps); write only when desired != last_applied.

pub const DESKTOP_POLLING: u64 = 1000;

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

    pub fn clear_game(&mut self) { self.game_target = None; }
    pub fn reset_device(&mut self) { *self = Self::default(); }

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
