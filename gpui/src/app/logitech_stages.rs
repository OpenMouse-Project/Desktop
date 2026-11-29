//! The DPI stages stored in a Logitech mouse's running profile: change the
//! values, how many there are and which one it starts on, then save.

use super::*;
use super::widgets::panel;
use crate::hid::OnboardProfile;
use serde_json::{json, Value};

const MOST: usize = 5;
const STEP: i64 = 50;

/// Edits to one profile's stages that are not saved yet.
#[derive(Clone, PartialEq)]
pub(super) struct StageDraft {
    sector: u32,
    /// The library's `DpiStage`s: `x`, `y` and `lod`.
    stages: Vec<Value>,
    default: usize,
}

impl StageDraft {
    /// The profile's used stages, if it has any.
    fn from_profile(p: &OnboardProfile) -> Option<Self> {
        let stages: Vec<Value> =
            p.dpi_stages.iter().filter(|s| s["x"].as_i64().is_some_and(|x| x > 0)).cloned().collect();
        let default = (p.default_dpi_index.unwrap_or(0) as usize).min(stages.len().saturating_sub(1));
        (!stages.is_empty()).then_some(Self { sector: p.sector, stages, default })
    }

    /// Moves one stage's DPI. A Y that differs from X is the mouse's own
    /// setting and stays.
    fn nudge(&mut self, index: usize, by: i64) {
        let Some(stage) = self.stages.get_mut(index) else { return };
        let (Some(x), Some(y)) = (stage["x"].as_i64(), stage["y"].as_i64()) else { return };
        let next = (x + by).clamp(100, 32_000);
        stage["x"] = json!(next);
        if y == x {
            stage["y"] = json!(next);
        }
    }

    fn add(&mut self) {
        if let Some(last) = self.stages.last().cloned().filter(|_| self.stages.len() < MOST) {
            self.stages.push(last);
        }
    }

    fn remove_last(&mut self) {
        if self.stages.len() > 1 {
            self.stages.pop();
            self.default = self.default.min(self.stages.len() - 1);
        }
    }
}

impl AppView {
    /// The editor for the profile the mouse is running.
    pub(super) fn render_logitech_stages(&self, profile: &OnboardProfile, cx: &mut Context<Self>) -> Option<Div> {
        let saved = StageDraft::from_profile(profile)?;
        let draft = self.devices.stage_draft.clone().filter(|d| d.sector == profile.sector).unwrap_or_else(|| saved.clone());
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let mut card = panel(cx)
            .child(super::device_overview::card_title("DPI stages of the running profile", cx));
        // Each button stores the draft with one change made to it.
        let edit = |id: String, label: String, chosen: bool, change: Box<dyn Fn(&mut StageDraft)>, cx: &mut Context<Self>| {
            let from = draft.clone();
            self.chip(id, label, chosen, cx, move |this, cx| {
                let mut next = from.clone();
                change(&mut next);
                this.devices.stage_draft = Some(next);
                cx.notify();
            })
        };
        for (i, stage) in draft.stages.iter().enumerate() {
            let x = stage["x"].as_i64().unwrap_or(0);
            let value = segmented(cx)
                .items_center()
                .child(edit(format!("lg-stage-down-{i}"), format!("−{STEP}"), false, Box::new(move |d| d.nudge(i, -STEP)), cx))
                .child(div().min_w(px(64.)).text_center().text_sm().text_color(fg).child(x.to_string()))
                .child(edit(format!("lg-stage-up-{i}"), format!("+{STEP}"), false, Box::new(move |d| d.nudge(i, STEP)), cx))
                .child(edit(format!("lg-stage-big-{i}"), "+400".into(), false, Box::new(move |d| d.nudge(i, 400)), cx))
                .child(edit(format!("lg-stage-less-{i}"), "−400".into(), false, Box::new(move |d| d.nudge(i, -400)), cx));
            let start = edit(format!("lg-stage-start-{i}"), "Starts here".into(), draft.default == i, Box::new(move |d| d.default = i), cx);
            card = card.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(div().text_sm().text_color(muted).child(format!("Stage {}", i + 1)))
                    .child(h_flex().gap_2().child(segmented(cx).child(start)).child(value)),
            );
        }
        let changed = draft != saved;
        let sent = json!({ "stages": draft.stages, "defaultIndex": draft.default });
        let count = h_flex()
            .gap_1()
            .child(edit("lg-stage-add".into(), "+ Stage".into(), false, Box::new(StageDraft::add), cx))
            .child(edit("lg-stage-remove".into(), "− Stage".into(), false, Box::new(StageDraft::remove_last), cx));
        Some(card.child(
            h_flex().justify_between().child(count).child(
                Button::new("lg-stages-save")
                    .compact()
                    .label("Save stages")
                    .disabled(!changed || self.devices.writing.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.devices.stage_draft = None;
                        this.onboard_action("stages", sent.clone(), cx);
                    })),
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::StageDraft;
    use crate::hid::OnboardProfile;
    use serde_json::json;

    #[test]
    fn edits_keep_what_a_stage_already_holds() {
        let profile: OnboardProfile = serde_json::from_value(json!({
            "sector": 1, "enabled": true, "isCurrent": true, "defaultDpiIndex": 1,
            "dpiStages": [{ "x": 400, "y": 400, "lod": 2 }, { "x": 800, "y": 900, "lod": 1 }, { "x": 0, "y": 0, "lod": 0 }],
        }))
        .unwrap();
        let mut draft = StageDraft::from_profile(&profile).unwrap();
        assert_eq!((draft.stages.len(), draft.default), (2, 1), "unused slots are left out");
        draft.nudge(0, 50);
        draft.nudge(1, 50);
        assert_eq!(draft.stages[0], json!({ "x": 450, "y": 450, "lod": 2 }));
        assert_eq!(draft.stages[1], json!({ "x": 850, "y": 900, "lod": 1 }));
        draft.remove_last();
        assert_eq!((draft.stages.len(), draft.default), (1, 0));
        draft.remove_last();
        assert_eq!(draft.stages.len(), 1, "a mouse keeps one stage");
    }
}
