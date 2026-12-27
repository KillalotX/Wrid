use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    facelets::Facelets,
    protocol::MoveSlot,
    splits::{Layout, SplitOptions},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    ReadingStart,
    Scrambling,
    CheckingScramble,
    Armed,
    Solving,
    CheckingFinish,
    Finished,
    Review,
}

#[derive(Clone, Serialize)]
pub struct View {
    pub phase: Phase,
    pub scramble: String,
    pub message: String,
    pub elapsed_ms: f64,
    pub cfop_completed: u8,
    pub saved_solve_id: Option<String>,
    #[serde(skip)]
    inspection_started_ns: Option<i64>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            scramble: String::new(),
            message: "Connect the cube and start with it solved.".into(),
            elapsed_ms: 0.0,
            cfop_completed: 0,
            saved_solve_id: None,
            inspection_started_ns: None,
        }
    }
}

impl View {
    pub fn inspection_remaining_ms(&self, now_ns: i64) -> Option<f64> {
        const LIMIT_NS: i64 = 15_000_000_000;
        if self.phase != Phase::Armed {
            return None;
        }
        let started = self.inspection_started_ns?;
        let elapsed = now_ns.saturating_sub(started).max(0);
        Some(LIMIT_NS.saturating_sub(elapsed).max(0) as f64 / 1_000_000.0)
    }
}

impl Phase {
    pub fn active(self) -> bool {
        !matches!(self, Self::Idle | Self::Finished | Self::Review)
    }
}

#[derive(Clone, Debug)]
pub struct RecordedMove {
    pub notation: &'static str,
    pub counter: u8,
    pub interval_ms: u16,
    pub host_ns: i64,
    pub received_at: String,
    pub packet_id: i64,
    pub recovered: bool,
    pub facelets_after: Facelets,
}

pub struct Completed {
    pub scramble: String,
    pub started: Facelets,
    pub ended: Facelets,
    pub duration_ns: i64,
    pub inspection_ns: Option<i64>,
    pub finished_at: String,
    pub moves: Vec<RecordedMove>,
    pub split_options: SplitOptions,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
pub struct AttemptOptions {
    #[serde(flatten)]
    pub splits: SplitOptions,
    pub track_inspection: bool,
}

pub struct MovePacket<'a> {
    pub counter: u8,
    pub turns: &'a [MoveSlot],
    pub missing: usize,
    pub received_at: &'a str,
    pub received_ns: i64,
    pub packet_id: i64,
}

impl MovePacket<'_> {
    pub fn timed_turns(&self, mut previous_ns: i64) -> impl Iterator<Item = (&MoveSlot, i64, u8)> {
        let interval = |turn: &MoveSlot| i64::from(turn.interval_ms) * 1_000_000;
        let mut later_ns = self.turns.iter().map(interval).sum::<i64>();
        self.turns.iter().enumerate().map(move |(index, turn)| {
            later_ns -= interval(turn);
            let host_ns = self
                .received_ns
                .saturating_sub(later_ns)
                .max(previous_ns)
                .min(self.received_ns);
            previous_ns = host_ns;
            let remaining = self.turns.len() - index - 1;
            (turn, host_ns, self.counter.wrapping_sub(remaining as u8))
        })
    }
}

#[derive(Default)]
pub struct Timer {
    pub view: View,
    target: Option<Facelets>,
    position: Option<Facelets>,
    counter: Option<u8>,
    previous_ns: i64,
    moves: Vec<RecordedMove>,
    split_options: SplitOptions,
    split_layout: Option<Layout>,
    track_inspection: bool,
}

impl Timer {
    pub fn begin(&mut self, scramble: &[String], options: AttemptOptions) {
        *self = Self::default();
        self.split_options = options.splits;
        self.split_layout = Some(Layout::new(options.splits.cross_color));
        self.track_inspection = options.track_inspection;
        let mut target = Facelets::solved();
        for turn in scramble {
            assert!(target.turn(turn));
        }
        self.target = Some(target);
        self.view.scramble = scramble.join(" ");
        self.status(
            Phase::ReadingStart,
            "Checking that the physical cube is solved…",
        );
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    fn status(&mut self, phase: Phase, message: &str) {
        self.view.phase = phase;
        self.view.message = message.into();
    }

    pub fn review(&mut self, reason: &str) {
        self.status(Phase::Review, reason);
    }

    pub fn saved(&mut self, id: String) {
        self.view.saved_solve_id = Some(id);
        self.view.cfop_completed = 7;
        self.status(Phase::Finished, "Solved state confirmed. Time saved.");
    }

    fn update_cfop(&mut self, position: Facelets) {
        if let Some(layout) = &self.split_layout {
            self.view.cfop_completed = self
                .view
                .cfop_completed
                .max(layout.completed_stages(position));
        }
    }

    pub fn snapshot(&mut self, facelets: &str, counter: u8, host_ns: i64) -> Option<Completed> {
        match self.view.phase {
            Phase::ReadingStart => {
                if Facelets::parse(facelets) != Some(Facelets::solved()) {
                    self.review("The cube reports an unsolved state. Solve it and choose New scramble again.");
                    return None;
                }
                self.position = Some(Facelets::solved());
                self.counter = Some(counter);
                self.previous_ns = host_ns;
                self.status(
                    Phase::Scrambling,
                    "Apply the practice scramble in the displayed order.",
                );
            }
            Phase::CheckingScramble => {
                if self.counter == Some(counter)
                    && let Some(target) = self.target
                    && Facelets::parse(facelets) == Some(target)
                {
                    self.update_cfop(target);
                    self.view.inspection_started_ns = self.track_inspection.then_some(host_ns);
                    self.status(
                        Phase::Armed,
                        "Scramble verified. Your first solve turn starts the timer.",
                    );
                } else {
                    self.review("The scramble snapshot disagreed with the move stream. Solve the cube and start a new scramble.");
                }
            }
            Phase::CheckingFinish => {
                if self.counter != Some(counter)
                    || Facelets::parse(facelets) != Some(Facelets::solved())
                {
                    self.review(
                        "The final snapshot did not confirm the solve. The time was not saved.",
                    );
                    return None;
                }
                let first = self.moves.first()?;
                let last = self.moves.last()?;
                let duration_ns = last.host_ns - first.host_ns;
                if duration_ns <= 0 {
                    self.review("The move stream did not provide a measurable solve duration.");
                    return None;
                }
                return Some(Completed {
                    scramble: self.view.scramble.clone(),
                    started: self.target?,
                    ended: Facelets::solved(),
                    duration_ns,
                    inspection_ns: self
                        .view
                        .inspection_started_ns
                        .and_then(|start| first.host_ns.checked_sub(start))
                        .filter(|&duration| duration >= 0),
                    finished_at: last.received_at.clone(),
                    moves: std::mem::take(&mut self.moves),
                    split_options: self.split_options,
                });
            }
            _ => {}
        }
        None
    }

    /// Return true when matching a state requires a fresh physical snapshot.
    pub fn observe(&mut self, packet: MovePacket<'_>) -> bool {
        let before = self.view.phase;
        if !matches!(
            before,
            Phase::Scrambling
                | Phase::CheckingScramble
                | Phase::Armed
                | Phase::Solving
                | Phase::CheckingFinish
        ) || packet.turns.is_empty()
        {
            return false;
        }
        if matches!(before, Phase::CheckingScramble | Phase::CheckingFinish) {
            self.review("The cube moved before the state check finished. Start a new attempt.");
            return false;
        }
        if packet.missing > 0 {
            self.review(
                "The move stream has a gap. This attempt needs review and will not be saved.",
            );
            return false;
        }

        let mut position = self.position.expect("snapshot before tracking moves");
        for (index, (turn, host_ns, counter)) in packet.timed_turns(self.previous_ns).enumerate() {
            if matches!(
                self.view.phase,
                Phase::CheckingScramble | Phase::CheckingFinish
            ) {
                self.review("An extra turn followed the matching state in the same packet. Start a new attempt.");
                return false;
            }
            let Some(notation) = turn.notation.filter(|notation| position.turn(notation)) else {
                self.review("The cube reported an unknown turn. This attempt needs review.");
                return false;
            };
            self.previous_ns = host_ns;
            self.position = Some(position);
            let remaining = packet.turns.len() - index - 1;
            self.counter = Some(counter);

            if self.view.phase == Phase::Scrambling {
                if Some(position) == self.target {
                    self.status(
                        Phase::CheckingScramble,
                        "Scramble matches. Hold still while the cube confirms it.",
                    );
                }
                continue;
            }
            if self.view.phase == Phase::Armed {
                self.status(Phase::Solving, "Solve in progress");
            }
            self.update_cfop(position);
            self.moves.push(RecordedMove {
                notation,
                counter,
                interval_ms: turn.interval_ms,
                host_ns,
                received_at: packet.received_at.into(),
                packet_id: packet.packet_id,
                recovered: remaining > 0,
                facelets_after: position,
            });
            self.view.elapsed_ms = (host_ns - self.moves[0].host_ns) as f64 / 1_000_000.0;
            if position == Facelets::solved() {
                self.status(
                    Phase::CheckingFinish,
                    "Timer stopped. Hold still while the cube confirms the solve.",
                );
            }
        }
        matches!(
            self.view.phase,
            Phase::CheckingScramble | Phase::CheckingFinish
        )
    }
}

pub fn practice_scramble() -> Vec<String> {
    const FACES: [char; 6] = ['F', 'B', 'U', 'D', 'L', 'R'];
    const SUFFIXES: [&str; 3] = ["", "'", "2"];
    let mut scramble = Vec::with_capacity(20);
    let mut last_face = None;
    while scramble.len() < 20 {
        let random = Uuid::new_v4().into_bytes();
        // Skip the UUID version and variant bytes, which are partly fixed.
        for index in [0, 1, 2, 3, 4, 5, 7, 9, 10, 11, 12, 13, 14, 15] {
            let byte = usize::from(random[index]);
            if byte >= 252 {
                continue;
            }
            let face = byte % 6;
            if last_face == Some(face) {
                continue;
            }
            scramble.push(format!("{}{}", FACES[face], SUFFIXES[byte / 6 % 3]));
            last_face = Some(face);
            if scramble.len() == 20 {
                break;
            }
        }
    }
    scramble
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: &str = "2026-12-15T13:00:00.00123Z";

    #[test]
    fn attempt_options_keep_existing_scramble_settings() {
        let options: AttemptOptions = serde_json::from_str(
            r#"{"cross_color":"yellow","m_pair_ms":120,"track_inspection":true}"#,
        )
        .unwrap();
        assert!(options.track_inspection);
        assert_eq!(
            options.splits.cross_color,
            crate::splits::CrossColor::Yellow
        );
        assert_eq!(options.splits.m_pair_ms, 120);
        let defaults: AttemptOptions = serde_json::from_str("{}").unwrap();
        assert!(!defaults.track_inspection);
        assert_eq!(defaults.splits, SplitOptions::default());
    }

    fn apply(
        timer: &mut Timer,
        turns: &[&'static str],
        counter: u8,
        ms: i64,
        missing: usize,
    ) -> bool {
        let turns: Vec<_> = turns
            .iter()
            .map(|notation| MoveSlot {
                notation: Some(*notation),
                code: 0,
                interval_ms: 100,
            })
            .collect();
        timer.observe(MovePacket {
            counter,
            turns: &turns,
            missing,
            received_at: UTC,
            received_ns: ms * 1_000_000,
            packet_id: 1,
        })
    }

    fn armed(track_inspection: bool) -> Timer {
        let mut timer = Timer::default();
        timer.begin(
            &["R".into(), "U".into()],
            AttemptOptions {
                track_inspection,
                ..Default::default()
            },
        );
        assert!(
            timer
                .snapshot(&Facelets::solved().to_string(), 253, 0)
                .is_none()
        );
        assert_eq!(timer.view.phase, Phase::Scrambling);
        assert!(!apply(&mut timer, &["R"], 254, 1_000, 0));
        assert!(apply(&mut timer, &["U"], 255, 2_000, 0));
        assert_eq!(timer.view.phase, Phase::CheckingScramble);
        let mut physical = Facelets::solved();
        physical.turn("R");
        physical.turn("U");
        assert!(
            timer
                .snapshot(&physical.to_string(), 255, 2_500_000_000)
                .is_none()
        );
        assert_eq!(timer.view.phase, Phase::Armed);
        timer
    }

    #[test]
    fn times_first_to_final_turn_even_with_delayed_snapshot() {
        let mut timer = armed(true);
        assert_eq!(
            timer.view.inspection_remaining_ms(2_500_000_000),
            Some(15_000.0)
        );
        assert_eq!(
            timer.view.inspection_remaining_ms(8_000_000_000),
            Some(9_500.0)
        );
        assert_eq!(
            timer.view.inspection_remaining_ms(18_000_000_000),
            Some(0.0)
        );
        assert_eq!(
            armed(false).view.inspection_remaining_ms(2_500_000_000),
            None
        );
        assert!(!apply(&mut timer, &["U'"], 0, 10_000, 0));
        assert_eq!(timer.view.phase, Phase::Solving);
        assert_eq!(timer.view.inspection_remaining_ms(10_000_000_000), None);
        assert_eq!(timer.view.elapsed_ms, 0.0);
        assert!(apply(&mut timer, &["R'"], 1, 11_250, 0));
        assert_eq!(timer.view.phase, Phase::CheckingFinish);
        let solve = timer
            .snapshot(&Facelets::solved().to_string(), 1, 19_000_000_000)
            .expect("confirmed solve");
        assert_eq!(solve.duration_ns, 1_250_000_000);
        assert_eq!(solve.inspection_ns, Some(7_500_000_000));
        assert_eq!(
            solve.moves.iter().map(|m| m.counter).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(
            solve.moves.last().unwrap().facelets_after,
            Facelets::solved()
        );
        timer.saved("test-solve".into());
        assert_eq!(timer.view.phase, Phase::Finished);
        assert_eq!(timer.view.cfop_completed, 7);
    }

    #[test]
    fn updates_cfop_during_turns_and_waits_for_confirmed_pll() {
        let mut timer = Timer::default();
        timer.begin(&["D2".into(), "R".into()], AttemptOptions::default());
        timer.snapshot(&Facelets::solved().to_string(), 0, 0);
        assert!(apply(&mut timer, &["D2", "R"], 2, 1_000, 0));
        let mut scramble = Facelets::solved();
        scramble.turn("D2");
        scramble.turn("R");
        timer.snapshot(&scramble.to_string(), 2, 1_100_000_000);
        assert_eq!(timer.view.cfop_completed, 0);
        assert!(!apply(&mut timer, &["R'"], 3, 2_000, 0));
        assert_eq!(timer.view.phase, Phase::Solving);
        assert_eq!(timer.view.cfop_completed, 6);
        assert!(apply(&mut timer, &["D2"], 4, 3_000, 0));
        assert_eq!(timer.view.phase, Phase::CheckingFinish);
        assert_eq!(timer.view.cfop_completed, 6);
        let solve = timer
            .snapshot(&Facelets::solved().to_string(), 4, 3_500_000_000)
            .expect("confirmed solve");
        assert_eq!(solve.inspection_ns, None);
        timer.saved("test-solve".into());
        assert_eq!(timer.view.cfop_completed, 7);
        timer.cancel();
        assert_eq!(timer.view.cfop_completed, 0);
    }

    #[test]
    fn rejects_gaps_mismatched_confirmation_and_extra_turn_at_scramble() {
        let mut timer = armed(false);
        assert!(!apply(&mut timer, &["U'"], 6, 10_000, 1));
        assert_eq!(timer.view.phase, Phase::Review);

        let mut timer = armed(false);
        assert!(apply(&mut timer, &["U'", "R'"], 1, 10_000, 0));
        assert_eq!(timer.view.elapsed_ms, 100.0);
        assert!(
            timer
                .snapshot(&Facelets::solved().to_string(), 2, 11_000_000_000)
                .is_none()
        );
        assert_eq!(timer.view.phase, Phase::Review);

        timer.begin(&["R".into(), "U".into()], AttemptOptions::default());
        timer.snapshot(&Facelets::solved().to_string(), 0, 0);
        assert!(!apply(&mut timer, &["R", "U", "U'"], 3, 10_000, 0));
        assert_eq!(timer.view.phase, Phase::Review);
    }
}
