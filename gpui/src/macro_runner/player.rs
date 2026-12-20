use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::inject::KeyEvent;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Once,
    Hold,
    Toggle,
    Sequence,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Step {
    pub key: String,
    pub down: bool,
    pub delay: u32,
}

const PASS_GAP: Duration = Duration::from_millis(10);

/// A step that only waits: the macro pauses for its delay without pressing anything.
pub const PAUSE: &str = "Wait";

type Part = Vec<(KeyEvent, u32)>;

pub struct Player {
    parts: [Part; 3],
    mode: Mode,
    looping: bool,
    pressed: bool,
    phase: usize,
    cursor: Option<usize>,
    next_at: Option<Instant>,
    last_event: Option<Instant>,
    pass: Option<Instant>,
    held: Vec<u16>,
}

impl Player {
    pub fn new(steps: Part, mode: Mode) -> Self {
        Player {
            parts: [steps, Vec::new(), Vec::new()],
            mode,
            looping: false,
            pressed: false,
            phase: 0,
            cursor: None,
            next_at: None,
            last_event: None,
            pass: None,
            held: Vec::new(),
        }
    }

    pub fn sequence(press: Part, hold: Part, release: Part) -> Self {
        Player { parts: [press, hold, release], ..Player::new(Vec::new(), Mode::Sequence) }
    }

    pub fn holding(usages: Vec<u16>) -> Self {
        Player { held: usages, ..Player::new(Vec::new(), Mode::Once) }
    }

    pub fn press(&mut self, now: Instant) {
        match self.mode {
            Mode::Once => {}
            Mode::Hold => self.looping = true,
            Mode::Toggle => {
                self.looping = !self.looping;
                if !self.looping {
                    return;
                }
            }
            Mode::Sequence => {
                if self.cursor.is_none() && self.phase == 0 {
                    self.pressed = true;
                    self.start(0, now, false);
                }
                return;
            }
        }
        if self.cursor.is_none() {
            self.start(0, now, false);
        }
    }

    pub fn release(&mut self, now: Instant) {
        match self.mode {
            Mode::Hold => self.looping = false,
            Mode::Sequence if self.pressed => {
                self.pressed = false;
                if self.cursor.is_none() && self.phase == 1 {
                    self.start(2, now, false);
                }
            }
            _ => {}
        }
    }

    pub fn due(&mut self, now: Instant) -> Vec<KeyEvent> {
        let mut out = Vec::new();
        while let (Some(cursor), Some(at)) = (self.cursor, self.next_at) {
            if at > now {
                break;
            }
            if let Some(&(event, after)) = self.parts[self.phase].get(cursor) {
                if event.usage != 0 {
                    self.held.retain(|usage| *usage != event.usage);
                    if event.down {
                        self.held.push(event.usage);
                    }
                    out.push(event);
                    self.last_event = Some(now);
                }
                self.cursor = Some(cursor + 1);
                self.next_at = Some(at + Duration::from_millis(u64::from(after)));
                continue;
            }
            let released = self.release_held();
            if !released.is_empty() {
                self.last_event = Some(now);
            }
            out.extend(released);
            self.cursor = None;
            self.next_at = None;
            self.finish(now.max(at));
        }
        out
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.next_at
    }

    pub fn stop(&mut self) -> Vec<KeyEvent> {
        self.looping = false;
        self.pressed = false;
        self.phase = 0;
        self.cursor = None;
        self.next_at = None;
        self.release_held()
    }

    fn finish(&mut self, at: Instant) {
        match (self.mode, self.phase) {
            (Mode::Sequence, 0) if self.pressed && !self.parts[1].is_empty() => self.start(1, at, true),
            (Mode::Sequence, 0) if self.pressed => self.phase = 1,
            (Mode::Sequence, 1) if self.pressed => self.start(1, at, true),
            (Mode::Sequence, 0 | 1) => self.start(2, at, false),
            (Mode::Sequence, _) => self.phase = 0,
            _ if self.looping => self.start(0, at, true),
            _ => {}
        }
    }

    fn start(&mut self, phase: usize, at: Instant, again: bool) {
        self.phase = phase;
        let Some(&(first, wait)) = self.parts[phase].first() else {
            if self.mode == Mode::Sequence && phase != 1 {
                self.finish(at);
            }
            return;
        };
        let lead = if first.usage == 0 { wait } else { 0 };
        let gap = PASS_GAP.saturating_sub(Duration::from_millis(u64::from(lead)));
        let last = self.last_event.max(self.pass).filter(|_| again);
        self.cursor = Some(0);
        self.next_at = Some(last.map_or(at, |last| at.max(last + gap)));
        self.pass = self.next_at;
    }

    fn release_held(&mut self) -> Vec<KeyEvent> {
        self.held.drain(..).rev().map(|usage| KeyEvent { usage, down: false }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u16 = 0x04;
    const B: u16 = 0x05;

    fn ev(usage: u16, down: bool) -> KeyEvent {
        KeyEvent { usage, down }
    }

    fn tap_a() -> Vec<(KeyEvent, u32)> {
        vec![(ev(A, true), 10), (ev(A, false), 0)]
    }

    fn ms(base: Instant, n: u64) -> Instant {
        base + Duration::from_millis(n)
    }

    fn run(player: &mut Player, base: Instant, until: u64) -> Vec<KeyEvent> {
        let mut out = Vec::new();
        for t in 0..=until {
            out.extend(player.due(ms(base, t)));
        }
        out
    }

    const C: u16 = 0x06;

    fn tap(usage: u16) -> Vec<(KeyEvent, u32)> {
        vec![(ev(usage, true), 10), (ev(usage, false), 0)]
    }

    #[test]
    fn a_wait_at_the_start_delays_every_pass_without_pressing_anything() {
        let base = Instant::now();
        let mut p = Player::new(vec![(ev(0, false), 50), (ev(A, true), 0), (ev(A, false), 0)], Mode::Hold);
        p.press(base);
        assert_eq!(run(&mut p, base, 49), Vec::<KeyEvent>::new());
        assert_eq!(p.due(ms(base, 50)), vec![ev(A, true), ev(A, false)]);
        assert_eq!(run(&mut p, base, 99), Vec::<KeyEvent>::new());
        assert_eq!(p.due(ms(base, 100)), vec![ev(A, true), ev(A, false)]);
    }

    #[test]
    fn a_short_wait_at_the_start_counts_toward_the_gap_between_passes() {
        let base = Instant::now();
        let mut p = Player::new(vec![(ev(0, false), 4), (ev(A, true), 0), (ev(A, false), 0)], Mode::Hold);
        p.press(base);
        assert_eq!(p.due(ms(base, 4)), vec![ev(A, true), ev(A, false)]);
        assert_eq!(run(&mut p, base, 13), Vec::<KeyEvent>::new());
        assert_eq!(p.due(ms(base, 14)), vec![ev(A, true), ev(A, false)]);
    }

    #[test]
    fn a_late_wakeup_or_a_key_left_down_still_gets_the_gap_between_passes() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Hold);
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        assert_eq!(p.due(ms(base, 25)), vec![ev(A, false)]);
        assert_eq!(p.next_deadline(), Some(ms(base, 35)));

        let mut p = Player::new(vec![(ev(A, true), 50)], Mode::Hold);
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        assert_eq!(p.due(ms(base, 50)), vec![ev(A, false)]);
        assert_eq!(p.next_deadline(), Some(ms(base, 60)));
    }

    #[test]
    fn a_loop_that_presses_nothing_still_waits_between_passes() {
        let base = Instant::now();
        let mut p = Player::new(vec![(ev(0, false), 0)], Mode::Hold);
        p.press(base);
        assert_eq!(p.due(base), Vec::<KeyEvent>::new());
        assert_eq!(p.next_deadline(), Some(ms(base, 10)));
    }

    #[test]
    fn each_delay_is_the_wait_after_its_key_and_the_last_one_spaces_the_passes() {
        let base = Instant::now();
        let mut p = Player::new(vec![(ev(A, true), 30), (ev(A, false), 100)], Mode::Hold);
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        assert_eq!(run(&mut p, base, 29), Vec::<KeyEvent>::new());
        assert_eq!(p.due(ms(base, 30)), vec![ev(A, false)]);
        assert_eq!(run(&mut p, base, 129), Vec::<KeyEvent>::new());
        assert_eq!(p.due(ms(base, 130)), vec![ev(A, true)]);
    }

    #[test]
    fn sequence_plays_the_press_part_then_the_release_part() {
        let base = Instant::now();
        let mut p = Player::sequence(tap(A), Vec::new(), tap(B));
        p.press(base);
        assert_eq!(run(&mut p, base, 100), vec![ev(A, true), ev(A, false)]);
        p.release(ms(base, 100));
        assert_eq!(run(&mut p, base, 300), vec![ev(B, true), ev(B, false)]);
        assert_eq!(p.next_deadline(), None);
    }

    #[test]
    fn sequence_repeats_the_hold_part_while_held() {
        let base = Instant::now();
        let mut p = Player::sequence(tap(A), tap(B), tap(C));
        p.press(base);
        let held = run(&mut p, base, 100);
        assert_eq!(&held[..2], &[ev(A, true), ev(A, false)]);
        assert!(held[2..].iter().filter(|e| **e == ev(B, true)).count() >= 2, "hold part repeated: {held:?}");
        p.release(ms(base, 100));
        let rest = run(&mut p, base, 400);
        assert_eq!(&rest[rest.len() - 2..], &[ev(C, true), ev(C, false)]);
        assert!(!rest[..rest.len() - 2].contains(&ev(C, true)));
        assert_eq!(p.next_deadline(), None);
    }

    #[test]
    fn sequence_released_early_skips_the_hold_part() {
        let base = Instant::now();
        let mut p = Player::sequence(tap(A), tap(B), tap(C));
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        p.release(ms(base, 1));
        assert_eq!(run(&mut p, base, 300), vec![ev(A, false), ev(C, true), ev(C, false)]);
    }

    #[test]
    fn once_plays_one_pass() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Once);
        p.press(base);
        assert_eq!(run(&mut p, base, 200), vec![ev(A, true), ev(A, false)]);
        assert_eq!(p.next_deadline(), None);
    }

    #[test]
    fn once_ignores_release() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Once);
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        p.release(ms(base, 1));
        assert_eq!(run(&mut p, base, 200), vec![ev(A, false)]);
    }

    #[test]
    fn hold_repeats_until_release() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Hold);
        p.press(base);
        let played = run(&mut p, base, 100);
        assert!(played.len() >= 6, "repeated: {played:?}");
        p.release(ms(base, 100));
        let rest = run(&mut p, base, 400);
        let total = played.len() + rest.len();
        assert_eq!(total % 2, 0, "ends on a whole pass");
        assert!(rest.len() <= 2);
        assert_eq!(p.next_deadline(), None);
    }

    #[test]
    fn hold_release_mid_pass_finishes_pass() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Hold);
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        p.release(ms(base, 2));
        assert_eq!(run(&mut p, base, 300), vec![ev(A, false)]);
        assert_eq!(p.next_deadline(), None);
    }

    #[test]
    fn toggle_starts_and_stops_on_presses() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Toggle);
        p.press(base);
        p.release(ms(base, 1));
        let played = run(&mut p, base, 100);
        assert!(played.len() >= 6, "kept looping after release: {played:?}");
        p.press(ms(base, 100));
        let rest = run(&mut p, base, 400);
        assert_eq!((played.len() + rest.len()) % 2, 0);
        assert_eq!(p.next_deadline(), None);
    }

    #[test]
    fn toggle_ignores_release() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Toggle);
        p.press(base);
        p.release(ms(base, 0));
        run(&mut p, base, 50);
        assert!(p.next_deadline().is_some());
    }

    #[test]
    fn press_during_once_pass_queues_nothing_extra() {
        let base = Instant::now();
        let mut p = Player::new(tap_a(), Mode::Once);
        p.press(base);
        assert_eq!(p.due(base), vec![ev(A, true)]);
        p.press(ms(base, 5));
        assert_eq!(run(&mut p, base, 300), vec![ev(A, false)]);
    }

    #[test]
    fn disconnect_releases_held_keys() {
        let base = Instant::now();
        let steps = vec![(ev(A, true), 5), (ev(B, true), 50), (ev(B, false), 50), (ev(A, false), 0)];
        let mut p = Player::new(steps, Mode::Hold);
        p.press(base);
        run(&mut p, base, 10);
        let mut ups = p.stop();
        ups.sort_by_key(|e| e.usage);
        assert_eq!(ups, vec![ev(A, false), ev(B, false)]);
        assert_eq!(p.next_deadline(), None);
        assert!(run(&mut p, base, 300).is_empty());
    }

    #[test]
    fn a_pass_never_leaves_a_key_down() {
        let base = Instant::now();
        let mut p = Player::new(vec![(ev(A, true), 0)], Mode::Once);
        p.press(base);
        assert_eq!(run(&mut p, base, 50), vec![ev(A, true), ev(A, false)]);
    }

    #[test]
    fn loops_without_delays_do_not_spin() {
        let base = Instant::now();
        let mut p = Player::new(vec![(ev(A, true), 0), (ev(A, false), 0)], Mode::Hold);
        p.press(base);
        assert_eq!(p.due(base).len(), 2);
        assert!(p.next_deadline().unwrap() > base);
    }
}
