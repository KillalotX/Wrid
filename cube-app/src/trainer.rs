use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    facelets::Facelets,
    smart_timer::MovePacket,
    splits::{self, CrossColor},
};

mod alternatives;
#[path = "trainer/notation.rs"]
mod notation_parser;

// Rotation-free PLL algorithms: https://cubedojang.com/pdf/en/pll.pdf
const PLL: [(&str, &str); 21] = [
    ("Aa-perm", "R' F R' B2 R F' R' B2 R2"),
    ("Ab-perm", "R B' R F2 R' B R F2 R2"),
    ("E-perm", "R B' R' F R B R' F' R B R' F R B' R' F'"),
    ("F-perm", "R' U' F' R U R' U' R' F R2 U' R' U' R U R' U R"),
    ("Ga-perm", "R2 U R' U R' U' R U' R2 U' D R' U R D'"),
    ("Gb-perm", "R' U' R U D' R2 U R' U R U' R U' R2 D"),
    ("Gc-perm", "R2 U' R U' R U R' U R2 U D' R U' R' D"),
    ("Gd-perm", "R U R' U' D R2 U' R U' R' U R' U R2 D'"),
    ("H-perm", "M2 U M2 U2 M2 U M2"),
    ("Ja-perm", "R' U L' U2 R U' R' U2 R L"),
    ("Jb-perm", "R U R' F' R U R' U' R' F R2 U' R'"),
    (
        "Na-perm",
        "R U R' U R U R' F' R U R' U' R' F R2 U' R' U2 R U' R'",
    ),
    ("Nb-perm", "R' U R U' R' F' U' F R U R' F R' F' R U' R"),
    ("Ra-perm", "R U' R' U' R U R D R' U' R D' R' U2 R'"),
    ("Rb-perm", "R2 F R U R U' R' F' R U2 R' U2 R"),
    ("T-perm", "R U R' U' R' F R2 U' R' U' R U R' F'"),
    ("Ua-perm", "M2 U M U2 M' U M2"),
    ("Ub-perm", "M2 U' M U2 M' U' M2"),
    ("V-perm", "R' U R' U' R D' R' D R' U D' R2 U' R2 D R2"),
    ("Y-perm", "F R U' R' U' R U R' F' R U R' U' R' F R F'"),
    ("Z-perm", "M' U M2 U M2 U M' U2 M2 U'"),
];

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Learn,
    Random,
    Specific,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Learn => "learn",
            Self::Random => "random",
            Self::Specific => "specific",
        }
    }
}

#[derive(Deserialize)]
pub struct Options {
    pub mode: Mode,
    pub case_name: Option<String>,
    pub algorithm_id: Option<String>,
    pub m_pair_ms: u16,
}

pub const STANDARD_ALGORITHM: &str = "standard";
pub const PLL_CASE_COUNT: usize = PLL.len();

#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct Algorithm {
    pub id: String,
    pub name: String,
    pub notation: String,
}

#[derive(sqlx::FromRow)]
pub struct CustomAlgorithm {
    pub case_name: String,
    #[sqlx(flatten)]
    pub algorithm: Algorithm,
}

#[derive(Deserialize)]
pub struct NewAlgorithm {
    pub name: String,
    pub notation: String,
}

#[derive(Serialize)]
pub struct AlgorithmPreview {
    #[serde(flatten)]
    pub algorithm: Algorithm,
    pub setup: String,
    pub diagram: String,
    pub tracked: String,
    pub removable: bool,
}

#[derive(Serialize)]
pub struct Case {
    pub case_name: &'static str,
    pub known: bool,
    pub algorithm: &'static str,
    pub diagram: String,
    pub setup: String,
    pub algorithms: Vec<AlgorithmPreview>,
}

fn builtin(id: &str, name: &str, notation: &str) -> Algorithm {
    Algorithm {
        id: id.into(),
        name: name.into(),
        notation: notation.into(),
    }
}

fn builtins(case: &str) -> impl Iterator<Item = Algorithm> {
    PLL.iter()
        .find(|&&(name, _)| name == case)
        .map(|&(_, algorithm)| builtin(STANDARD_ALGORITHM, "Standard", algorithm))
        .into_iter()
        .chain(
            alternatives::ALTERNATIVES
                .iter()
                .filter(move |&&(name, _, _, _)| name == case)
                .map(|&(_, id, name, sequence)| builtin(id, name, sequence)),
        )
}

pub fn cases(custom: Vec<CustomAlgorithm>) -> Result<Vec<Case>> {
    PLL.iter()
        .map(|&(name, algorithm)| {
            let algorithms = builtins(name)
                .chain(
                    custom
                        .iter()
                        .filter(|entry| entry.case_name == name)
                        .map(|entry| entry.algorithm.clone()),
                )
                .map(|algorithm| preview(name, algorithm))
                .collect::<Result<Vec<_>>>()?;
            Ok(Case {
                case_name: name,
                known: false,
                algorithm,
                diagram: algorithms[0].diagram.clone(),
                setup: algorithms[0].setup.clone(),
                algorithms,
            })
        })
        .collect()
}

pub fn is_case(name: &str) -> bool {
    PLL.iter().any(|&(case, _)| case == name)
}

pub fn preview(case: &str, algorithm: Algorithm) -> Result<AlgorithmPreview> {
    let name = PLL
        .iter()
        .find(|&&(name, _)| name == case)
        .map(|&(name, _)| name)
        .ok_or_else(|| anyhow::anyhow!("Unknown PLL case"))?;
    let plan = Plan::new(Mode::Learn, name, &algorithm.notation, 0, 80)?;
    Ok(AlgorithmPreview {
        removable: Uuid::parse_str(&algorithm.id).is_ok(),
        algorithm,
        setup: notation(&plan.setup),
        diagram: plan.diagram,
        tracked: notation(&plan.solution),
    })
}

fn validate_algorithm_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control),
        "Enter an algorithm name of up to 60 characters"
    );
    Ok(())
}

pub fn validate_library_algorithm(case: &str, name: &str, notation: &str) -> Result<()> {
    validate_algorithm_name(name)?;
    ensure!(
        notation_parser::parse(notation)?.original == notation,
        "Noncanonical algorithm notation"
    );
    let case = PLL
        .iter()
        .find(|&&(known, _)| known == case)
        .map(|&(known, _)| known)
        .ok_or_else(|| anyhow::anyhow!("Unknown PLL case"))?;
    Plan::new(Mode::Learn, case, notation, 0, 80)?;
    Ok(())
}

pub fn prepare_custom(case: &str, input: NewAlgorithm) -> Result<AlgorithmPreview> {
    let name = input.name.trim();
    validate_algorithm_name(name)?;
    let notation = notation_parser::parse(&input.notation)?.original;
    for existing in builtins(case) {
        let canonical = notation_parser::parse(&existing.notation)?.original;
        ensure!(
            canonical != notation,
            "This algorithm is already available as {}",
            existing.name
        );
    }
    preview(
        case,
        Algorithm {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            notation,
        },
    )
}

pub struct Plan {
    mode: Mode,
    case_name: &'static str,
    auf: u8,
    m_pair_ms: u16,
    target: Facelets,
    setup: Vec<Turn>,
    solution: Vec<Turn>,
    diagram: String,
    algorithm_id: String,
    algorithm_notation: String,
}

impl Plan {
    pub fn from_options(options: Options, custom: Option<Algorithm>) -> Result<Self> {
        ensure!(
            options.m_pair_ms <= splits::MAX_M_PAIR_MS,
            "Invalid M pairing threshold"
        );
        if options.mode == Mode::Random {
            let bytes = loop {
                let bytes = Uuid::new_v4().into_bytes();
                if usize::from(bytes[0]) < 256 / PLL.len() * PLL.len() {
                    break bytes;
                }
            };
            let (case, algorithm) = PLL[usize::from(bytes[0]) % PLL.len()];
            return Self::new(
                options.mode,
                case,
                algorithm,
                bytes[1] % 4,
                options.m_pair_ms,
            );
        }
        let name = options.case_name.as_deref().unwrap_or_default();
        let case = PLL
            .iter()
            .find(|&&(case, _)| case == name)
            .map(|&(case, _)| case)
            .ok_or_else(|| anyhow::anyhow!("Select a PLL case"))?;
        let id = options
            .algorithm_id
            .as_deref()
            .unwrap_or(STANDARD_ALGORITHM);
        let algorithm = builtins(case)
            .find(|algorithm| algorithm.id == id)
            .or_else(|| custom.filter(|algorithm| algorithm.id == id))
            .ok_or_else(|| anyhow::anyhow!("The selected algorithm is unavailable for {case}"))?;
        let mut plan = Self::new(
            options.mode,
            case,
            &algorithm.notation,
            0,
            options.m_pair_ms,
        )?;
        plan.algorithm_id = algorithm.id;
        Ok(plan)
    }

    fn new(
        mode: Mode,
        case_name: &'static str,
        algorithm: &str,
        auf: u8,
        m_pair_ms: u16,
    ) -> Result<Self> {
        let parsed = notation_parser::parse(algorithm)?;
        let mut solution = Vec::new();
        if auf > 0 {
            solution.push(Turn {
                face: b'U',
                amount: 4 - auf,
            });
        }
        solution.extend(parsed.tracked);
        let outer_solution = outer_turns(&solution);
        let setup = outer_solution
            .iter()
            .rev()
            .map(|turn| turn.inverse())
            .collect::<Vec<_>>();
        let mut target = Facelets::solved();
        for turn in &setup {
            ensure!(
                target.turn(&turn.flipped().notation()),
                "Invalid PLL setup move"
            );
        }
        let case = splits::pll_case(target, CrossColor::White)
            .ok_or_else(|| anyhow::anyhow!("This algorithm does not produce a PLL case"))?;
        ensure!(
            case.name == case_name,
            "This algorithm produces {}, expected {case_name}",
            case.name
        );
        if m_pair_ms == 0 {
            solution = outer_solution;
        }
        Ok(Self {
            mode,
            case_name,
            auf,
            m_pair_ms,
            target,
            setup,
            solution,
            diagram: case.diagram,
            algorithm_id: STANDARD_ALGORITHM.into(),
            algorithm_notation: parsed.original,
        })
    }
}

#[derive(Clone, Copy)]
struct Turn {
    face: u8,
    amount: u8,
}

impl Turn {
    fn parse(notation: &str) -> Option<Self> {
        let (&face, suffix) = notation.as_bytes().split_first()?;
        let amount = match suffix {
            b"" => 1,
            b"2" => 2,
            b"'" => 3,
            _ => return None,
        };
        b"FBUDLRM".contains(&face).then_some(Self { face, amount })
    }

    fn notation(self) -> String {
        format!(
            "{}{}",
            char::from(self.face),
            ["", "", "2", "'"][usize::from(self.amount)]
        )
    }

    fn inverse(self) -> Self {
        Self {
            amount: 4 - self.amount,
            ..self
        }
    }

    // The cube's fixed frame is white up, green front. The trainer uses white down, green front.
    fn flipped(self) -> Self {
        let face = match self.face {
            b'U' => b'D',
            b'D' => b'U',
            b'L' => b'R',
            b'R' => b'L',
            face => face,
        };
        Self { face, ..self }
    }

    fn outer(self) -> impl Iterator<Item = Self> {
        let moves = if self.face == b'M' {
            [
                Some(Self { face: b'L', ..self }),
                Some(Self {
                    face: b'R',
                    ..self.inverse()
                }),
            ]
        } else {
            [Some(self), None]
        };
        moves.into_iter().flatten()
    }

    fn around_m(self, amount: u8) -> Self {
        let sides = b"UFDB";
        let face = sides
            .iter()
            .position(|&face| face == self.face)
            .map_or(self.face, |index| sides[(index + usize::from(amount)) % 4]);
        Self { face, ..self }
    }
}

// A slice shifts the center reference for later turns. Setup instructions use only
// outer turns in the original frame, so the player can keep white down during setup.
fn outer_turns(turns: &[Turn]) -> Vec<Turn> {
    let mut frame = 0;
    let mut outer = Vec::new();
    for &turn in turns {
        outer.extend(turn.around_m(frame).outer());
        if turn.face == b'M' {
            frame = (frame + turn.amount) % 4;
        }
    }
    outer
}

#[derive(Clone, Serialize)]
pub struct GuideStep {
    notation: String,
    kind: &'static str,
    current: bool,
}

#[derive(Default)]
struct Guide {
    turns: Vec<Turn>,
    index: usize,
    partial: u8,
    detours: Vec<Turn>,
    pending_slice: Option<Turn>,
    slice_frame: u8,
}

impl Guide {
    fn new(turns: Vec<Turn>) -> Self {
        Self {
            turns,
            ..Self::default()
        }
    }

    fn steps(&self) -> Vec<GuideStep> {
        let mut steps = Vec::new();
        for turn in &self.turns[..self.index] {
            steps.push(GuideStep {
                notation: turn.notation(),
                kind: "done",
                current: false,
            });
        }
        for (index, turn) in self.detours.iter().rev().enumerate() {
            steps.push(GuideStep {
                notation: turn.inverse().notation(),
                kind: "error",
                current: index == 0,
            });
        }
        if let Some(turn) = self.turns.get(self.index) {
            let partial = (turn.amount == 2 && self.partial != 0) || self.pending_slice.is_some();
            let remaining = Turn {
                amount: (turn.amount + 4 - self.partial) % 4,
                ..*turn
            };
            steps.push(GuideStep {
                notation: if partial {
                    turn.notation()
                } else {
                    remaining.notation()
                },
                kind: if partial { "partial" } else { "" },
                current: self.detours.is_empty(),
            });
        }
        for turn in self.turns.iter().skip(self.index + 1) {
            steps.push(GuideStep {
                notation: turn.notation(),
                kind: "",
                current: false,
            });
        }
        steps
    }

    fn consume_raw(&mut self, turn: Turn, interval_ms: u16, threshold: u16) {
        let turn = turn.around_m((4 - self.slice_frame) % 4);
        if let Some(first) = self.pending_slice.take() {
            if let Some(notation) =
                splits::m_slice(&first.notation(), &turn.notation(), interval_ms, threshold)
            {
                let slice = Turn::parse(notation).expect("M slice");
                self.slice_frame = (self.slice_frame + slice.amount) % 4;
                self.consume(slice);
                return;
            }
            self.consume(first);
        }
        if threshold > 0
            && self.detours.is_empty()
            && matches!(turn.face, b'L' | b'R')
            && self
                .turns
                .get(self.index)
                .is_some_and(|expected| expected.face == b'M')
        {
            self.pending_slice = Some(turn);
        } else {
            self.consume(turn);
        }
    }

    fn consume(&mut self, turn: Turn) {
        let Some(expected) = self.turns.get(self.index) else {
            return;
        };
        if self.detours.is_empty() && turn.face == expected.face {
            self.partial = (self.partial + turn.amount) % 4;
            if self.partial == expected.amount {
                self.index += 1;
                self.partial = 0;
            }
        } else if let Some(last) = self
            .detours
            .last_mut()
            .filter(|last| last.face == turn.face)
        {
            last.amount = (last.amount + turn.amount) % 4;
            if last.amount == 0 {
                self.detours.pop();
            }
        } else {
            self.detours.push(turn);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    CheckingStart,
    Setup,
    CheckingSetup,
    Ready,
    Running,
    CheckingFinish,
    Done,
    Review,
}

impl Phase {
    pub fn active(self) -> bool {
        !matches!(self, Self::Idle | Self::Done | Self::Review)
    }

    fn checking(self) -> bool {
        matches!(
            self,
            Self::CheckingStart | Self::CheckingSetup | Self::CheckingFinish
        )
    }
}

#[derive(Clone, Default, Serialize)]
pub struct View {
    pub phase: Phase,
    mode: Option<Mode>,
    case_name: Option<&'static str>,
    diagram: Option<String>,
    algorithm: Option<String>,
    algorithm_id: Option<String>,
    guide: Vec<GuideStep>,
    message: &'static str,
    pub execution_ns: Option<i64>,
    recognition_ns: Option<i64>,
    move_count: usize,
    m_slices: usize,
    #[serde(skip)]
    started_ns: Option<i64>,
}

impl View {
    pub fn review(&mut self, message: &'static str) {
        self.phase = Phase::Review;
        self.message = message;
    }

    pub fn refresh_clock(&mut self, now_ns: i64) {
        if self.phase == Phase::Running && self.mode != Some(Mode::Learn) {
            self.execution_ns = self
                .started_ns
                .map(|start| now_ns.saturating_sub(start).max(0));
        }
    }
}

#[derive(Serialize)]
pub struct TrainerTurn {
    notation: String,
    interval_ms: u16,
    host_ns: i64,
}

pub struct Completed {
    pub mode: Mode,
    pub case_name: &'static str,
    pub auf: u8,
    pub m_pair_ms: u16,
    pub setup: String,
    pub algorithm_id: String,
    pub algorithm_notation: String,
    pub execution_ns: Option<i64>,
    pub recognition_ns: Option<i64>,
    pub moves: Vec<TrainerTurn>,
    pub m_slices: usize,
    pub finished_at: String,
}

#[derive(Default)]
pub struct Trainer {
    pub view: View,
    plan: Option<Plan>,
    guide: Guide,
    position: Option<Facelets>,
    counter: Option<u8>,
    previous_ns: i64,
    ready_ns: i64,
    moves: Vec<TrainerTurn>,
    slice_candidate: Option<String>,
    finished_at: String,
}

fn notation(turns: &[Turn]) -> String {
    turns
        .iter()
        .map(|turn| turn.notation())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Trainer {
    pub fn begin(&mut self, plan: Plan) {
        *self = Self::default();
        self.view.mode = Some(plan.mode);
        if plan.mode != Mode::Random {
            self.view.case_name = Some(plan.case_name);
            self.view.diagram = Some(plan.diagram.clone());
            self.view.algorithm_id = Some(plan.algorithm_id.clone());
        }
        if plan.mode == Mode::Learn {
            self.view.algorithm = Some(notation(&plan.solution));
        }
        self.guide = Guide::new(plan.setup.clone());
        self.view.guide = self.guide.steps();
        self.plan = Some(plan);
        self.status(Phase::CheckingStart, "Checking that the cube is solved…");
    }

    fn status(&mut self, phase: Phase, message: &'static str) {
        self.view.phase = phase;
        self.view.message = message;
    }

    pub fn saved(&mut self) {
        let plan = self.plan.as_ref().expect("active trainer plan");
        self.view.case_name = Some(plan.case_name);
        self.view.diagram = Some(plan.diagram.clone());
        self.view.algorithm = Some(notation(&plan.solution));
        self.view.algorithm_id = Some(plan.algorithm_id.clone());
        self.status(Phase::Done, "PLL complete. Attempt saved.");
    }

    pub fn snapshot(&mut self, facelets: &str, counter: u8, host_ns: i64) -> Option<Completed> {
        let state = Facelets::parse(facelets);
        let plan = self.plan.as_ref()?;
        match self.view.phase {
            Phase::CheckingStart => {
                if state != Some(Facelets::solved()) {
                    self.view.review("Solve the cube before starting a setup.");
                    return None;
                }
                self.position = state;
                self.counter = Some(counter);
                self.previous_ns = host_ns;
                self.status(
                    Phase::Setup,
                    "Follow the setup with white down and green in front.",
                );
            }
            Phase::CheckingSetup => {
                if state != Some(plan.target) || self.counter != Some(counter) {
                    self.view.review(
                        "The cube state disagreed with the setup. Solve the cube and try again.",
                    );
                    return None;
                }
                self.ready_ns = host_ns;
                self.previous_ns = host_ns;
                self.view.diagram = Some(plan.diagram.clone());
                self.guide = if plan.mode == Mode::Learn {
                    Guide::new(plan.solution.clone())
                } else {
                    Guide::default()
                };
                self.view.guide = self.guide.steps();
                self.status(Phase::Ready, "Setup verified. Start turning when ready.");
            }
            Phase::CheckingFinish => {
                if state != Some(Facelets::solved()) || self.counter != Some(counter) {
                    self.view.review(
                        "The final state could not be verified. Solve the cube and try again.",
                    );
                    return None;
                }
                if self.view.execution_ns == Some(0) {
                    self.view
                        .review("The cube did not report a measurable execution time.");
                    return None;
                }
                return Some(Completed {
                    mode: plan.mode,
                    case_name: plan.case_name,
                    auf: plan.auf,
                    m_pair_ms: plan.m_pair_ms,
                    setup: notation(&plan.setup),
                    algorithm_id: plan.algorithm_id.clone(),
                    algorithm_notation: plan.algorithm_notation.clone(),
                    execution_ns: self.view.execution_ns,
                    recognition_ns: self.view.recognition_ns,
                    moves: std::mem::take(&mut self.moves),
                    m_slices: self.view.m_slices,
                    finished_at: std::mem::take(&mut self.finished_at),
                });
            }
            _ => {}
        }
        None
    }

    /// Return true when the tracked position needs a fresh hardware snapshot.
    pub fn observe(&mut self, packet: MovePacket<'_>) -> bool {
        if self.view.phase == Phase::CheckingStart {
            return false;
        }
        if packet.missing > 0 || (self.view.phase.checking() && !packet.turns.is_empty()) {
            self.view.review("The move stream changed during a state check or missed a turn. Solve the cube and try again.");
            return false;
        }
        if packet.turns.is_empty() {
            return false;
        }
        let Some(plan) = &self.plan else {
            return false;
        };
        let mut position = self.position.expect("verified trainer start");
        for (turn, host_ns, counter) in packet.timed_turns(self.previous_ns) {
            if self.view.phase.checking() {
                self.view.review(
                    "An extra turn followed the matching state. Solve the cube and try again.",
                );
                return false;
            }
            let Some(turn_notation) = turn.notation.filter(|notation| position.turn(notation))
            else {
                self.view
                    .review("The cube reported an unknown turn. Solve the cube and try again.");
                return false;
            };
            let physical = Turn::parse(turn_notation)
                .expect("tracked outer turn")
                .flipped();
            self.position = Some(position);
            self.counter = Some(counter);
            self.previous_ns = host_ns;
            if self.view.phase == Phase::Setup {
                self.guide.consume(physical);
                if position == plan.target {
                    self.view.phase = Phase::CheckingSetup;
                    self.view.message = "Hold still while the cube confirms the setup.";
                }
                continue;
            }
            if self.view.phase == Phase::Ready {
                self.view.started_ns = Some(host_ns);
                self.view.recognition_ns =
                    (plan.mode == Mode::Random).then_some(host_ns - self.ready_ns);
                self.view.phase = Phase::Running;
                self.view.message = if plan.mode == Mode::Learn {
                    "Follow the algorithm."
                } else {
                    "Solve the PLL, including any final U turn."
                };
            }
            let notation = physical.notation();
            if self.slice_candidate.take().is_some_and(|first| {
                splits::m_slice(&first, &notation, turn.interval_ms, plan.m_pair_ms).is_some()
            }) {
                self.view.m_slices += 1;
            } else if matches!(physical.face, b'L' | b'R') {
                self.slice_candidate = Some(notation.clone());
            }
            if plan.mode == Mode::Learn {
                self.guide
                    .consume_raw(physical, turn.interval_ms, plan.m_pair_ms);
            }
            self.moves.push(TrainerTurn {
                notation,
                interval_ms: turn.interval_ms,
                host_ns,
            });
            self.view.move_count = self.moves.len();
            self.view.execution_ns =
                (plan.mode != Mode::Learn).then_some(host_ns - self.moves[0].host_ns);
            if position == Facelets::solved() {
                self.finished_at = packet.received_at.into();
                self.view.phase = Phase::CheckingFinish;
                self.view.message = "Hold still while the cube confirms the finish.";
            }
        }
        self.view.guide = self.guide.steps();
        self.view.phase.checking()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{protocol::MoveSlot, trainer_store};

    fn replay(trainer: &mut Trainer, turns: &[Turn], time_ns: &mut i64, counter: &mut u8) -> bool {
        const QUARTERS: [&str; 12] = [
            "F", "F'", "B", "B'", "U", "U'", "D", "D'", "L", "L'", "R", "R'",
        ];
        let mut check = false;
        for &turn in turns {
            let turn = turn.flipped();
            let notation = Turn {
                amount: if turn.amount == 2 { 1 } else { turn.amount },
                ..turn
            }
            .notation();
            let notation = QUARTERS
                .into_iter()
                .find(|&value| value == notation)
                .unwrap();
            for _ in 0..if turn.amount == 2 { 2 } else { 1 } {
                assert!(!check, "a snapshot was requested before the final turn");
                *time_ns += 60_000_000;
                *counter = counter.wrapping_add(1);
                check = trainer.observe(MovePacket {
                    counter: *counter,
                    turns: &[MoveSlot {
                        notation: Some(notation),
                        code: 0,
                        interval_ms: 60,
                    }],
                    missing: 0,
                    received_at: "2026-12-26T14:00:00.000Z",
                    received_ns: *time_ns,
                    packet_id: 0,
                });
            }
        }
        check
    }

    fn complete(plan: Plan) -> (Trainer, Completed) {
        let mode = plan.mode;
        let quarter_slices = plan
            .solution
            .iter()
            .flat_map(|&turn| {
                if turn.face == b'M' && turn.amount == 2 {
                    let quarter = Turn { amount: 1, ..turn };
                    [Some(quarter), Some(quarter)]
                } else {
                    [Some(turn), None]
                }
            })
            .flatten()
            .collect::<Vec<_>>();
        let solution = outer_turns(&quarter_slices);
        let setup = plan.setup.clone();
        let target = plan.target.to_string();
        let solved = Facelets::solved().to_string();
        let mut trainer = Trainer::default();
        let mut time_ns = 0;
        let mut counter = 250;
        trainer.begin(plan);
        assert_eq!(trainer.view.phase, Phase::CheckingStart);
        assert!(trainer.snapshot(&solved, counter, time_ns).is_none());
        assert_eq!(trainer.view.phase, Phase::Setup);
        assert!(replay(&mut trainer, &setup, &mut time_ns, &mut counter));
        assert_eq!(trainer.view.phase, Phase::CheckingSetup);
        time_ns += 120_000_000;
        trainer.snapshot(&target, counter, time_ns);
        assert_eq!(trainer.view.phase, Phase::Ready);
        time_ns += 300_000_000;
        assert!(replay(&mut trainer, &solution, &mut time_ns, &mut counter));
        assert_eq!(trainer.view.phase, Phase::CheckingFinish);
        let result = trainer
            .snapshot(&solved, counter, time_ns + 700_000_000)
            .unwrap();
        assert_eq!(
            result.recognition_ns,
            (mode == Mode::Random).then_some(360_000_000)
        );
        assert_eq!(
            result.execution_ns,
            (mode != Mode::Learn).then_some((result.moves.len() as i64 - 1) * 60_000_000)
        );
        if mode == Mode::Learn {
            assert_eq!(
                trainer.guide.index,
                trainer.guide.turns.len(),
                "{} guide",
                result.case_name
            );
        }
        if mode == Mode::Random {
            assert!(trainer.view.case_name.is_none() && trainer.view.algorithm.is_none());
        }
        trainer.saved();
        assert_eq!(trainer.view.case_name, Some(result.case_name));
        assert_eq!(trainer.view.phase, Phase::Done);
        (trainer, result)
    }

    #[test]
    fn every_pll_algorithm_produces_the_named_case_for_all_aufs() {
        let errors = PLL
            .iter()
            .flat_map(|&(name, algorithm)| {
                (0..4)
                    .filter_map(move |auf| Plan::new(Mode::Random, name, algorithm, auf, 80).err())
            })
            .collect::<Vec<_>>();
        assert!(errors.is_empty(), "{errors:#?}");
        for &(name, algorithm) in &PLL {
            for auf in 0..4 {
                complete(Plan::new(Mode::Random, name, algorithm, auf, 80).unwrap());
            }
            complete(Plan::new(Mode::Learn, name, algorithm, 0, 80).unwrap());
        }
    }

    #[test]
    fn alternate_algorithms_produce_the_named_case_and_replay() {
        let mut errors = Vec::new();
        for &(name, id, _, algorithm) in alternatives::ALTERNATIVES {
            match Plan::new(Mode::Learn, name, algorithm, 0, 80) {
                Ok(plan) => {
                    complete(plan);
                }
                Err(error) => errors.push(format!("{name}/{id}: {error}")),
            }
        }
        assert!(errors.is_empty(), "{errors:#?}");
    }

    #[test]
    fn guide_requires_both_slice_turns_within_the_threshold() {
        let mut guide = Guide::new([Turn::parse("M2").unwrap()].into());
        let l = Turn::parse("L").unwrap();
        let r = Turn::parse("R'").unwrap();
        guide.consume_raw(l, 0, 80);
        guide.consume_raw(r, 81, 80);
        assert_eq!(guide.index, 0);
        assert_eq!(guide.detours.len(), 2);

        let mut guide = Guide::new([Turn::parse("M2").unwrap()].into());
        for turn in [r, l, l, r] {
            guide.consume_raw(turn, 80, 80);
        }
        assert_eq!(guide.index, 1);
        assert!(guide.detours.is_empty());
    }

    #[tokio::test]
    async fn practice_saves_separately_and_histogram_includes_older_drills() -> Result<()> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!().run(&pool).await?;
        let (name, algorithm) = PLL[8];
        let (_, learned) = complete(Plan::new(Mode::Learn, name, algorithm, 0, 0)?);
        trainer_store::save(&pool, learned).await?;
        for index in 0..17 {
            let (_, mut attempt) = complete(Plan::new(Mode::Specific, name, algorithm, 0, 80)?);
            assert!(attempt.m_slices > 0);
            attempt.execution_ns = Some(1_000_000_000 + i64::from(index) * 100_000_000);
            trainer_store::save(&pool, attempt).await?;
        }
        let stats = serde_json::to_value(trainer_store::stats(&pool, name).await?)?;
        assert_eq!(stats["recent"].as_array().unwrap().len(), 15);
        let bins = stats["histogram"].as_array().unwrap();
        assert_eq!(
            bins.iter()
                .map(|bin| bin["count"].as_i64().unwrap())
                .sum::<i64>(),
            17
        );
        assert_eq!(stats["median_ns"], 1_800_000_000);
        assert_eq!(stats["learn_count"], 1);
        assert_eq!(stats["drill_count"], 17);
        let solve_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM solves")
            .fetch_one(&pool)
            .await?;
        assert_eq!(solve_count, 0);
        Ok(())
    }

    #[tokio::test]
    async fn custom_algorithm_is_validated_scoped_and_used_in_an_attempt() -> Result<()> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!().run(&pool).await?;
        let input = || NewAlgorithm {
            name: " Favourite ".into(),
            notation: "y (RUR’U′) R' F R2 U' R' U' R U R' F' y'".into(),
        };
        assert!(prepare_custom("Jb-perm", input()).is_err());
        let custom = prepare_custom("T-perm", input())?;
        assert_eq!(custom.algorithm.name, "Favourite");
        assert_ne!(
            custom.setup,
            cases(Vec::new())?
                .into_iter()
                .find(|case| case.case_name == "T-perm")
                .unwrap()
                .setup
        );
        let stored = trainer_store::save_algorithm(&pool, "T-perm", &custom.algorithm).await?;
        let repeated = trainer_store::save_algorithm(
            &pool,
            "T-perm",
            &prepare_custom("T-perm", input())?.algorithm,
        )
        .await?;
        assert_eq!(stored.id, repeated.id);
        assert!(
            trainer_store::algorithm(&pool, "Jb-perm", &stored.id)
                .await?
                .is_none()
        );
        let picked = trainer_store::algorithm(&pool, "T-perm", &stored.id).await?;
        let (_, attempt) = complete(Plan::from_options(
            Options {
                mode: Mode::Specific,
                case_name: Some("T-perm".into()),
                algorithm_id: Some(stored.id.clone()),
                m_pair_ms: 80,
            },
            picked,
        )?);
        assert_eq!(attempt.setup, custom.setup);
        trainer_store::save(&pool, attempt).await?;
        let (id, notation): (String, String) =
            sqlx::query_as("SELECT algorithm_id, algorithm_notation FROM trainer_attempts")
                .fetch_one(&pool)
                .await?;
        assert_eq!(id, stored.id);
        assert_eq!(notation, stored.notation);
        let catalog = cases(trainer_store::algorithms(&pool).await?)?;
        assert!(catalog.into_iter().any(|case| case.case_name == "T-perm"
            && case.algorithms.iter().any(|entry| entry.algorithm.id == id)));
        Ok(())
    }
}
