use serde::{Deserialize, Serialize};

mod oll;
pub use oll::{OLL_CASE_COUNT, oll_case, oll_case_references};

use crate::{
    facelets::{Facelets, Vector, dot},
    smart_timer::RecordedMove,
};

pub const VERSION: u32 = 1;
pub const MAX_M_PAIR_MS: u16 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossColor {
    #[default]
    White,
    Yellow,
    Green,
    Blue,
    Orange,
    Red,
}

impl CrossColor {
    // The cube's fixed face labels use the white-up, green-front reference.
    fn normal(self) -> Vector {
        match self {
            Self::White => [0, 1, 0],
            Self::Yellow => [0, -1, 0],
            Self::Green => [0, 0, 1],
            Self::Blue => [0, 0, -1],
            Self::Orange => [-1, 0, 0],
            Self::Red => [1, 0, 0],
        }
    }

    fn last_layer(self) -> char {
        match self {
            Self::White => 'D',
            Self::Yellow => 'U',
            Self::Green => 'B',
            Self::Blue => 'F',
            Self::Orange => 'R',
            Self::Red => 'L',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SplitOptions {
    pub cross_color: CrossColor,
    pub m_pair_ms: u16,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            cross_color: CrossColor::White,
            m_pair_ms: 80,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Cross,
    F2l1,
    F2l2,
    F2l3,
    F2l4,
    Oll,
    Pll,
    AufRecognition,
    Auf,
}

const PAIR_STAGES: [Stage; 4] = [Stage::F2l1, Stage::F2l2, Stage::F2l3, Stage::F2l4];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    /// Index into the raw move list. None means the scramble already met the condition.
    pub move_index: Option<usize>,
    pub cumulative_ns: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageSplit {
    pub stage: Stage,
    #[serde(flatten)]
    pub reached: Milestone,
    pub duration_ns: i64,
    pub move_count: usize,
    pub skipped: bool,
    /// Gap before the first turn of this stage, already included in its duration.
    pub transition_ns: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlicePair {
    pub first_move_index: usize,
    pub notation: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitReport {
    pub split_definition_version: u32,
    #[serde(flatten)]
    pub options: SplitOptions,
    pub stages: Vec<StageSplit>,
    /// Front-right, front-left, back-left, back-right with the cross facing down.
    pub f2l_slots: [Milestone; 4],
    pub slice_pairs: Vec<SlicePair>,
}

pub struct TurnCounts {
    pub total: i64,
    pub stages: Option<[i64; 7]>,
}

pub fn turn_counts<'a>(
    moves: impl IntoIterator<Item = Option<&'a str>>,
    report: Option<&'a SplitReport>,
) -> Option<TurnCounts> {
    let slices: std::collections::HashMap<_, _> = report
        .into_iter()
        .flat_map(|report| &report.slice_pairs)
        .map(|pair| (pair.first_move_index, pair.notation.as_str()))
        .collect();
    let boundaries = report.map(|report| {
        [
            Stage::Cross,
            Stage::F2l1,
            Stage::F2l2,
            Stage::F2l3,
            Stage::F2l4,
            Stage::Oll,
        ]
        .map(|id| {
            report
                .stages
                .iter()
                .find(|split| split.stage == id)
                .and_then(|split| split.reached.move_index)
                .map_or(0, |index| index + 1)
        })
    });

    let mut raw = moves.into_iter().enumerate();
    let mut logical = std::iter::from_fn(|| {
        let (index, notation) = raw.next()?;
        if let Some(&slice) = slices.get(&index)
            && let Some((last, _)) = raw.next()
        {
            return Some((last, Some(slice)));
        }
        Some((index, notation))
    })
    .peekable();

    let quarter_turn = |notation: &str| {
        matches!(
            notation.strip_suffix('\'').unwrap_or(notation),
            "F" | "B" | "U" | "D" | "L" | "R" | "M"
        )
    };
    let mut total = 0;
    let mut stage_counts = [0; 7];
    while let Some((mut last, notation)) = logical.next() {
        if notation.is_some_and(quarter_turn)
            && let Some((end, _)) = logical.next_if(|(_, next)| *next == notation)
        {
            last = end;
        }
        total += 1;
        if let Some(boundaries) = &boundaries {
            // Count a combined turn in the stage in which the turn completes.
            let stage = boundaries.iter().position(|&end| last < end).unwrap_or(6);
            stage_counts[stage] += 1;
        }
    }
    (total > 0).then_some(TurnCounts {
        total,
        stages: boundaries.map(|_| stage_counts),
    })
}

impl SplitReport {
    pub fn valid(&self, duration_ns: i64, move_count: usize) -> bool {
        let expected = [
            Stage::Cross,
            Stage::F2l1,
            Stage::F2l2,
            Stage::F2l3,
            Stage::F2l4,
            Stage::Oll,
            Stage::Pll,
            Stage::AufRecognition,
            Stage::Auf,
        ];
        let valid_milestone = |at: &Milestone| {
            (0..=duration_ns).contains(&at.cumulative_ns)
                && at
                    .move_index
                    .map_or(at.cumulative_ns == 0, |index| index < move_count)
        };
        let mut previous = 0;
        let mut counted = 0usize;
        self.split_definition_version == VERSION
            && self.options.m_pair_ms <= MAX_M_PAIR_MS
            && self.stages.len() == expected.len()
            && self.stages.iter().zip(expected).all(|(split, stage)| {
                if split.stage != stage
                    || !valid_milestone(&split.reached)
                    || split.duration_ns < 0
                    || split.duration_ns != split.reached.cumulative_ns - previous
                    || split.move_count > move_count
                    || split
                        .transition_ns
                        .is_some_and(|gap| !(0..=split.duration_ns).contains(&gap))
                {
                    return false;
                }
                previous = split.reached.cumulative_ns;
                counted = counted.saturating_add(split.move_count);
                true
            })
            && previous == duration_ns
            && counted == move_count
            && move_count.checked_sub(1)
                == self
                    .stages
                    .last()
                    .and_then(|split| split.reached.move_index)
            && self.f2l_slots.iter().all(valid_milestone)
            && self.slice_pairs.len() <= move_count / 2
            && self.slice_pairs.iter().all(|pair| {
                pair.first_move_index < move_count.saturating_sub(1)
                    && matches!(pair.notation.as_str(), "M" | "M'")
            })
    }
}

pub(crate) struct Layout {
    cross: Vec<usize>,
    slots: [Vec<usize>; 4],
    last_layer: Vec<usize>,
    aligned_states: [Facelets; 4],
}

impl Layout {
    pub(crate) fn new(color: CrossColor) -> Self {
        let solved = Facelets::solved();
        let cross = color.normal();
        let (up, front, right) = solve_frame(color);
        let mut layout = Self {
            cross: Vec::new(),
            slots: Default::default(),
            last_layer: Vec::new(),
            aligned_states: std::array::from_fn(|turns| {
                let mut state = solved;
                for _ in 0..turns {
                    state.turn(&color.last_layer().to_string());
                }
                state
            }),
        };
        for index in 0..54 {
            let sticker = Facelets::geometry(index).expect("facelet index");
            let layer = dot(sticker.position, cross);
            let side = (dot(sticker.position, front), dot(sticker.position, right));
            if layer == 1 && side.0.abs() + side.1.abs() == 1 {
                layout.cross.push(index);
            }
            if layer >= 0 {
                let slot = match side {
                    (1, 1) => Some(0),
                    (1, -1) => Some(1),
                    (-1, -1) => Some(2),
                    (-1, 1) => Some(3),
                    _ => None,
                };
                if let Some(slot) = slot {
                    layout.slots[slot].push(index);
                }
            }
            if sticker.normal == up {
                layout.last_layer.push(index);
            }
        }
        layout
    }

    fn milestones(&self, state: Facelets) -> (bool, [bool; 4], bool) {
        let solved = Facelets::solved();
        let matches = |stickers: &[usize]| {
            stickers
                .iter()
                .all(|&i| state.color_at(i) == solved.color_at(i))
        };
        if !matches(&self.cross) {
            return (false, [false; 4], false);
        }
        let slots = std::array::from_fn(|i| matches(&self.slots[i]));
        let oll = slots.iter().all(|&slot| slot) && matches(&self.last_layer);
        (true, slots, oll)
    }

    pub(crate) fn completed_stages(&self, state: Facelets) -> u8 {
        let (cross, slots, oll) = self.milestones(state);
        u8::from(cross) + slots.iter().filter(|&&slot| slot).count() as u8 + u8::from(oll)
    }
}

fn solve_frame(color: CrossColor) -> (Vector, Vector, Vector) {
    let cross = color.normal();
    let up = cross.map(|v| -v);
    // Use green front when possible, and white front for a green or blue cross.
    let front = if cross[2] == 0 { [0, 0, 1] } else { [0, 1, 0] };
    (up, front, cross_product(up, front))
}

fn cross_product(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub struct PllCase {
    pub name: &'static str,
    /// Top color followed by four groups of three side stickers (F, R, B, L).
    pub diagram: String,
}

#[derive(Serialize)]
pub struct CaseReference {
    pub diagram: String,
    pub expected_probability: f64,
}

// Side stickers around the last layer, normalized to four cyclic colors.
// Named reference cases: https://www.cubeskills.com/tutorials/pll-algorithms
const PLL_PATTERNS: [(&str, &str); 22] = [
    ("000111222333", "Skip"),
    ("002310121233", "Aa-perm"),
    ("001212320133", "Ab-perm"),
    ("012321230103", "E-perm"),
    ("000132321213", "F-perm"),
    ("011230102323", "Ga-perm"),
    ("020132311203", "Gb-perm"),
    ("001232310123", "Gc-perm"),
    ("002320131213", "Gd-perm"),
    ("020131202313", "H-perm"),
    ("000112331223", "Ja-perm"),
    ("000122311233", "Jb-perm"),
    ("022311200133", "Na-perm"),
    ("002331220113", "Nb-perm"),
    ("001210132323", "Ra-perm"),
    ("010102321233", "Rb-perm"),
    ("001230122313", "T-perm"),
    ("000121232313", "Ua-perm"),
    ("000131212323", "Ub-perm"),
    ("002321210133", "V-perm"),
    ("002311230123", "Y-perm"),
    ("010101232323", "Z-perm"),
];

pub fn pll_case_references() -> impl Iterator<Item = (&'static str, CaseReference)> {
    // Yellow up and green in front, with side stickers in F, R, B, L view order.
    let colors = ['F', 'L', 'B', 'R'];
    PLL_PATTERNS.iter().map(move |&(pattern, name)| {
        let digits: [u8; 12] = pattern
            .as_bytes()
            .try_into()
            .expect("PLL reference pattern");
        let ring = digits.map(|digit| digit - b'0');
        let positions = pll_variants(ring).collect::<std::collections::BTreeSet<_>>();
        let diagram = std::iter::once('D')
            .chain(ring.map(|digit| colors[usize::from(digit)]))
            .collect();
        (
            name,
            CaseReference {
                diagram,
                // There are 4! × 4! / 2 legal last-layer permutations.
                expected_probability: positions.len() as f64 / 288.0,
            },
        )
    })
}

fn pll_variants(ring: [u8; 12]) -> impl Iterator<Item = [u8; 12]> {
    (0..4).flat_map(move |shift| {
        (0..4).map(move |color_shift| {
            std::array::from_fn(|i| b'0' + (ring[(i + 3 * shift) % 12] + color_shift) % 4)
        })
    })
}

/// Identify the permutation visible after OLL, independent of AUF and front face.
pub fn pll_case(state: Facelets, color: CrossColor) -> Option<PllCase> {
    if !Layout::new(color).milestones(state).2 {
        return None;
    }

    let (up, front, right) = solve_frame(color);
    let sides = [front, right, front.map(|v| -v), right.map(|v| -v)];
    let solved = Facelets::solved();
    let mut stickers = ['?'; 12];
    let mut colors = ['?'; 4];
    for index in 0..54 {
        let sticker = Facelets::geometry(index)?;
        if dot(sticker.position, up) != 1 {
            continue;
        }
        if let Some(side) = sides.iter().position(|&normal| normal == sticker.normal) {
            let column = dot(sticker.position, cross_product(up, sticker.normal)) + 1;
            stickers[side * 3 + column as usize] = state.color_at(index)?;
            colors[side] = solved.color_at(index)?;
        }
    }
    let mut ring = [0; 12];
    for (number, sticker) in ring.iter_mut().zip(stickers) {
        *number = colors.iter().position(|&color| color == sticker)? as u8;
    }
    // Rotating the last layer shifts the position indices. Choosing another
    // front face also cycles the color labels, which we normalize independently.
    let canonical = pll_variants(ring).min()?;
    let name = PLL_PATTERNS
        .iter()
        .find_map(|&(pattern, name)| (pattern.as_bytes() == canonical).then_some(name))?;
    let diagram = std::iter::once(color.last_layer())
        .chain(stickers)
        .collect();
    Some(PllCase { name, diagram })
}

pub fn analyze(
    initial: Facelets,
    moves: &[RecordedMove],
    options: SplitOptions,
) -> Option<SplitReport> {
    let solved = Facelets::solved();
    let start = moves.first()?.host_ns;
    let finish = moves.last()?;
    if finish.facelets_after != solved
        || moves
            .windows(2)
            .any(|pair| pair[0].host_ns > pair[1].host_ns)
    {
        return None;
    }
    let layout = Layout::new(options.cross_color);
    let last_face = options.cross_color.last_layer();
    // Only the final run of last-layer turns can be AUF. An earlier temporary
    // alignment followed by more algorithm turns is part of PLL execution.
    let auf_suffix = moves
        .iter()
        .rposition(|turn| !turn.notation.starts_with(last_face))
        .map_or(0, |index| index + 1);
    let at = |turns: usize| match turns.checked_sub(1) {
        Some(index) => Milestone {
            move_index: Some(index),
            cumulative_ns: moves[index].host_ns - start,
        },
        None => Milestone::default(),
    };
    let mut cross = None;
    let mut slots = [None; 4];
    let mut pairs = [None; 4];
    let mut oll = None;
    let mut pll = None;
    for (count, state) in std::iter::once(initial)
        .chain(moves.iter().map(|turn| turn.facelets_after))
        .enumerate()
    {
        let (cross_solved, solved_slots, oll_solved) = layout.milestones(state);
        if !cross_solved {
            continue;
        }
        cross.get_or_insert(count);
        let mut pair_count = 0;
        for (solved, reached) in solved_slots.into_iter().zip(&mut slots) {
            if solved {
                reached.get_or_insert(count);
                pair_count += 1;
            }
        }
        for reached in &mut pairs[..pair_count] {
            reached.get_or_insert(count);
        }
        if oll_solved {
            oll.get_or_insert(count);
            if count >= auf_suffix && layout.aligned_states.contains(&state) {
                pll.get_or_insert(count);
                break;
            }
        }
    }

    let pll = pll?;
    let mut stages = Vec::with_capacity(9);
    let mut previous = 0;
    let mut push = |stage, end, move_count| {
        let reached = at(end);
        let transition_ns = (previous > 0 && move_count > 0 && stage != Stage::Auf)
            .then(|| at(previous + 1).cumulative_ns - at(previous).cumulative_ns);
        stages.push(StageSplit {
            stage,
            reached,
            duration_ns: reached.cumulative_ns - at(previous).cumulative_ns,
            move_count,
            skipped: end == previous && move_count == 0,
            transition_ns,
        });
        previous = end;
    };
    let cross = cross?;
    push(Stage::Cross, cross, cross);
    let mut count = cross;
    for (stage, reached) in PAIR_STAGES.into_iter().zip(pairs) {
        let reached = reached?;
        push(stage, reached, reached - count);
        count = reached;
    }
    let oll = oll?;
    push(Stage::Oll, oll, oll - count);
    push(Stage::Pll, pll, pll - oll);
    let auf_start = if pll < moves.len() { pll + 1 } else { pll };
    push(Stage::AufRecognition, auf_start, 0);
    push(Stage::Auf, moves.len(), moves.len() - pll);

    Some(SplitReport {
        split_definition_version: VERSION,
        options,
        stages,
        f2l_slots: slots.map(|slot| at(slot.expect("all slots solved at PLL"))),
        slice_pairs: classify_m(moves, options.m_pair_ms),
    })
}

fn classify_m(moves: &[RecordedMove], threshold_ms: u16) -> Vec<SlicePair> {
    let mut pairs = Vec::new();
    if threshold_ms == 0 {
        return pairs;
    }
    let mut index = 0;
    while let Some(second) = moves.get(index + 1) {
        if let Some(notation) = m_slice(
            moves[index].notation,
            second.notation,
            second.interval_ms,
            threshold_ms,
        ) {
            pairs.push(SlicePair {
                first_move_index: index,
                notation: notation.into(),
            });
            index += 2;
        } else {
            index += 1;
        }
    }
    pairs
}

pub(crate) fn m_slice(
    first: &str,
    second: &str,
    interval_ms: u16,
    threshold_ms: u16,
) -> Option<&'static str> {
    if threshold_ms == 0 || interval_ms > threshold_ms {
        return None;
    }
    match (first, second) {
        ("L", "R'") | ("R'", "L") => Some("M"),
        ("L'", "R") | ("R", "L'") => Some("M'"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn last_layer_state(color: CrossColor, edges: [usize; 4], corners: [usize; 4]) -> Facelets {
        let (up, front, right) = solve_frame(color);
        let sides = [front, right, front.map(|v| -v), right.map(|v| -v)];
        let mut facelets: Vec<u8> = Facelets::solved().to_string().bytes().collect();
        let colors: [u8; 4] = sides.map(|side| {
            let center = (0..54)
                .find(|&index| {
                    let sticker = Facelets::geometry(index).unwrap();
                    sticker.normal == side && sticker.position == side
                })
                .unwrap();
            facelets[center]
        });
        for (index, sticker_color) in facelets.iter_mut().enumerate() {
            let sticker = Facelets::geometry(index).unwrap();
            if dot(sticker.position, up) != 1 {
                continue;
            }
            if let Some(side) = sides.iter().position(|&normal| normal == sticker.normal) {
                let source = match dot(sticker.position, cross_product(up, sticker.normal)) {
                    -1 => (corners[(side + 3) % 4] + 1) % 4,
                    0 => edges[side],
                    1 => corners[side],
                    _ => unreachable!(),
                };
                *sticker_color = colors[source];
            }
        }
        Facelets::parse(std::str::from_utf8(&facelets).unwrap()).unwrap()
    }

    #[test]
    fn recognizes_h_and_skip_for_every_cross_color_and_alignment() {
        let identity = [0, 1, 2, 3];
        for color in [
            CrossColor::White,
            CrossColor::Yellow,
            CrossColor::Red,
            CrossColor::Orange,
            CrossColor::Green,
            CrossColor::Blue,
        ] {
            let last_layer = color.last_layer().to_string();
            let mut h = last_layer_state(color, [2, 3, 0, 1], identity);
            let mut skip = Facelets::solved();
            for _ in 0..4 {
                assert_eq!(pll_case(h, color).unwrap().name, "H-perm");
                assert_eq!(pll_case(skip, color).unwrap().name, "Skip");
                h.turn(&last_layer);
                skip.turn(&last_layer);
            }
        }
        let mut unsolved = Facelets::solved();
        unsolved.turn("R");
        assert!(pll_case(unsolved, CrossColor::White).is_none());
    }

    #[test]
    fn covers_every_legal_oriented_last_layer_permutation() {
        let mut permutations = Vec::new();
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    if a != b && a != c && b != c {
                        permutations.push([a, b, c, 6 - a - b - c]);
                    }
                }
            }
        }
        let parity = |pieces: [usize; 4]| {
            (0..4)
                .map(|i| {
                    pieces[i + 1..]
                        .iter()
                        .filter(|&&other| other < pieces[i])
                        .count()
                })
                .sum::<usize>()
                % 2
        };
        let mut cases = BTreeSet::new();
        for &edges in &permutations {
            for &corners in &permutations {
                if parity(edges) != parity(corners) {
                    continue;
                }
                let state = last_layer_state(CrossColor::Yellow, edges, corners);
                cases.insert(
                    pll_case(state, CrossColor::Yellow)
                        .expect("known PLL case")
                        .name,
                );
            }
        }
        assert_eq!(cases.len(), 22);
    }

    fn replay(
        mut state: Facelets,
        samples: impl IntoIterator<Item = (&'static str, i64, u16)>,
    ) -> Vec<RecordedMove> {
        samples
            .into_iter()
            .enumerate()
            .map(|(index, (notation, ms, interval_ms))| {
                assert!(state.turn(notation));
                RecordedMove {
                    notation,
                    counter: index as u8,
                    interval_ms,
                    host_ns: ms * 1_000_000,
                    received_at: String::new(),
                    packet_id: index as i64,
                    recovered: false,
                    facelets_after: state,
                }
            })
            .collect()
    }

    #[test]
    fn replays_recorded_white_cross_solve() {
        // Physical solve capture, with host timestamps rounded to milliseconds.
        // Checkpoints were checked against the recorded sticker states.
        let initial =
            Facelets::parse("DLFBFBLULDRDLBDFURFFBUUFLFUBRFUDLBLDRFBRLDUBURDRRRDUBL").unwrap();
        let samples = "U':0:7190 D':179:133 B':899:735 D:959:65 B':1140:186 L:1199:85 F':1679:433 R:1740:91 F:1920:156 F:2880:965
            D':2940:69 F':2999:70 B':3239:241 D':3300:81 B:3420:122 F':4558:1100 D:4619:74 F:4740:112 D':4920:165 F':5039:115
            D':5100:97 F:5161:72 B:6658:1466 D:6779:129 B':6898:99 F:7258:373 D':7319:76 F':7379:73 D:7919:496 B:8038:123
            D':8159:111 D':8399:275 B':8519:114 D:8579:59 L':8699:149 D':8819:121 L:8999:138 D:9479:488 D:9539:62 L:9779:261
            B:9898:80 D:10018:124 B':10019:43 D':10079:53 L':10199:126 D:10499:281 R':10739:237 D':10979:251 B':11099:79 D:11159:77
            B:11340:188 R:11459:119 D:12179:715 L:12419:237 B:12479:80 D':12539:43 B':12600:88 D':12719:126 B:12838:97 D:12959:117
            B':13019:47 L':13079:53 B:13139:100 D:13260:90 B':13260:32 D':13379:92 B':13500:139 L:13559:36 B:13619:73 L':13740:127";
        let moves = replay(
            initial,
            samples.split_whitespace().map(|sample| {
                let mut fields = sample.split(':');
                (
                    fields.next().unwrap(),
                    fields.next().unwrap().parse().unwrap(),
                    fields.next().unwrap().parse().unwrap(),
                )
            }),
        );
        let report = analyze(initial, &moves, SplitOptions::default()).unwrap();
        let checkpoints = report
            .stages
            .iter()
            .map(|stage| stage.reached.move_index.map(|index| index + 1).unwrap_or(0))
            .collect::<Vec<_>>();
        assert_eq!(checkpoints, [9, 15, 22, 28, 37, 52, 70, 70, 70]);
        assert_eq!(
            report.f2l_slots.map(|slot| slot.move_index),
            [Some(21), Some(27), Some(14), Some(36)]
        );
        assert!(report.valid(13_740_000_000, 70));
        assert!(analyze(initial, &moves[..69], SplitOptions::default()).is_none());
    }

    #[test]
    fn separates_pll_skip_recognition_and_two_turn_auf() {
        let mut initial = Facelets::solved();
        initial.turn("D2");
        initial.turn("R");
        let moves = replay(initial, [("R'", 100, 50), ("D", 350, 250), ("D", 460, 110)]);
        let report = analyze(initial, &moves, SplitOptions::default()).unwrap();
        assert!(report.stages[1..7].iter().all(|stage| stage.skipped));
        assert_eq!(report.stages[6].reached.move_index, Some(0));
        assert_eq!(report.stages[7].duration_ns, 250_000_000);
        assert_eq!(report.stages[7].move_count, 0);
        assert_eq!(report.stages[8].duration_ns, 110_000_000);
        assert_eq!(report.stages[8].move_count, 2);
        assert!(report.valid(360_000_000, 3));
    }

    #[test]
    fn separates_pll_execution_and_final_alignment_for_yellow_cross() {
        let execution = [
            "R", "U", "R'", "U'", "R'", "F", "R2", "U'", "R'", "U'", "R", "U", "R'", "F'",
        ];
        let mut initial = Facelets::solved();
        initial.turn("U'");
        for &turn in execution.iter().rev() {
            let mut inverse = turn.to_owned();
            if turn.ends_with('\'') {
                inverse.pop();
            } else if !turn.ends_with('2') {
                inverse.push('\'');
            }
            assert!(initial.turn(&inverse));
        }
        let case = pll_case(initial, CrossColor::Yellow).unwrap();
        assert_eq!(case.name, "T-perm");
        assert_eq!(case.diagram.len(), 13);
        assert!(case.diagram.starts_with('U'));
        let moves = replay(
            initial,
            execution
                .into_iter()
                .enumerate()
                .map(|(index, turn)| (turn, 100 * index as i64, 100))
                .chain([("U", 1_600, 300)]),
        );
        let report = analyze(
            initial,
            &moves,
            SplitOptions {
                cross_color: CrossColor::Yellow,
                ..SplitOptions::default()
            },
        )
        .unwrap();
        assert!(report.stages[..6].iter().all(|stage| stage.skipped));
        assert_eq!(report.stages[6].duration_ns, 1_300_000_000);
        assert_eq!(report.stages[7].duration_ns, 300_000_000);
        assert_eq!(report.stages[8].duration_ns, 0);
        assert_eq!(report.stages[8].move_count, 1);
        assert!(!report.stages[8].skipped);
        assert!(report.valid(1_600_000_000, 15));
    }

    #[test]
    fn counts_half_turns_and_timed_slices_in_the_stage_where_they_finish() {
        let notation = [
            "D", "D", "L", "R'", "R'", "L", "R", "L'", "L'", "R", "U", "U'", "B2", "L", "R'",
        ];
        let moves = replay(
            Facelets::solved(),
            notation
                .iter()
                .enumerate()
                .map(|(index, &turn)| (turn, index as i64 * 100, if index < 10 { 80 } else { 81 })),
        );
        let report = SplitReport {
            split_definition_version: VERSION,
            options: SplitOptions::default(),
            stages: vec![
                StageSplit {
                    stage: Stage::Cross,
                    reached: Milestone {
                        move_index: Some(3),
                        cumulative_ns: 300_000_000,
                    },
                    duration_ns: 300_000_000,
                    move_count: 4,
                    skipped: false,
                    transition_ns: None,
                },
                StageSplit {
                    stage: Stage::F2l1,
                    reached: Milestone {
                        move_index: Some(12),
                        cumulative_ns: 1_200_000_000,
                    },
                    duration_ns: 900_000_000,
                    move_count: 9,
                    skipped: false,
                    transition_ns: None,
                },
            ],
            f2l_slots: [Milestone::default(); 4],
            slice_pairs: classify_m(&moves, 80),
        };
        assert_eq!(report.slice_pairs.len(), 4);
        let counts = turn_counts(notation.map(Some), Some(&report)).unwrap();
        assert_eq!(counts.total, 8);
        assert_eq!(counts.stages, Some([1, 5, 0, 0, 0, 0, 2]));
        assert_eq!(turn_counts(notation.map(Some), None).unwrap().total, 12);
        assert!(turn_counts([], None).is_none());
    }

    #[test]
    fn pairs_m_turns_at_the_selected_threshold_without_reusing_turns() {
        let moves = replay(
            Facelets::solved(),
            [
                ("R'", 0, 0),
                ("L", 70, 70),
                ("R'", 80, 10),
                ("F", 150, 70),
                ("L'", 250, 100),
                ("R", 330, 80),
            ],
        );
        assert!(classify_m(&moves, 0).is_empty());
        assert_eq!(
            classify_m(&moves, 80),
            [
                SlicePair {
                    first_move_index: 0,
                    notation: "M".into()
                },
                SlicePair {
                    first_move_index: 4,
                    notation: "M'".into()
                },
            ]
        );
        assert_eq!(classify_m(&moves, 70).len(), 1);
    }
}
