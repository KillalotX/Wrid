use crate::facelets::{Facelets, dot};

use super::{CaseReference, CrossColor, Layout, solve_frame};

// Canonical 5×5 last-layer sticker masks indexed by the CubeSkills OLL number.
// Index 0 is an OLL skip. The other masks were derived from the reference algorithms.
// https://cubeskills.com/uploads/pdf/tutorials/oll-algorithms.pdf
const PATTERNS: [u32; 58] = [
    0x00739c0, 0x048d624, 0x048d40e, 0x044d606, 0x049542c, 0x006b606, 0x00b582c, 0x006da06,
    0x00b342c, 0x02a344c, 0x044da82, 0x044b682, 0x026582c, 0x006d682, 0x00b54a8, 0x044ba06,
    0x02654a8, 0x044d44c, 0x044d524, 0x0455624, 0x0455544, 0x00abaa0, 0x00ab88a, 0x006b9a0,
    0x0073aa0, 0x006b8c8, 0x00b38a8, 0x006ba82, 0x0073544, 0x00ad944, 0x00ab544, 0x0073624,
    0x0075a24, 0x00756a0, 0x0265582, 0x0263644, 0x00b3506, 0x006b44c, 0x006d84c, 0x006d4c8,
    0x00b5582, 0x006d924, 0x00b3644, 0x007340e, 0x006b524, 0x007548a, 0x006d5a0, 0x048d88a,
    0x02a3606, 0x00ab40e, 0x00ad80e, 0x00ad48a, 0x02a5682, 0x00ab624, 0x00ada24, 0x00ad6a0,
    0x048ba24, 0x00755c0,
];
pub const OLL_CASE_COUNT: usize = PATTERNS.len();

pub struct OllCase {
    pub number: u8,
    /// Last-layer color followed by the 25 cells of the top view and surrounding stickers.
    pub diagram: String,
}

pub fn oll_case_references() -> impl Iterator<Item = CaseReference> {
    PATTERNS.into_iter().map(|mask| {
        let mut positions = 1;
        let mut rotated = rotate(mask);
        while rotated != mask {
            positions += 1;
            rotated = rotate(rotated);
        }
        CaseReference {
            diagram: diagram('D', mask),
            // 3³ legal corner orientations × 2³ legal edge orientations.
            expected_probability: f64::from(positions) / 216.0,
        }
    })
}

pub fn oll_case(state: Facelets, color: CrossColor) -> Option<OllCase> {
    let (_, slots, _) = Layout::new(color).milestones(state);
    if !slots.into_iter().all(|solved| solved) {
        return None;
    }

    let (up, front, right) = solve_frame(color);
    let last_layer = color.last_layer();
    let mut mask = 0;
    for index in 0..54 {
        let sticker = Facelets::geometry(index)?;
        if dot(sticker.position, up) == 1 && state.color_at(index)? == last_layer {
            let row = 2 + dot(sticker.position, front) + dot(sticker.normal, front);
            let column = 2 + dot(sticker.position, right) + dot(sticker.normal, right);
            mask |= 1 << (row * 5 + column);
        }
    }

    let mut canonical = mask;
    let mut rotated = mask;
    for _ in 0..3 {
        rotated = rotate(rotated);
        canonical = canonical.min(rotated);
    }
    let number = PATTERNS.iter().position(|&pattern| pattern == canonical)? as u8;
    Some(OllCase {
        number,
        diagram: diagram(last_layer, mask),
    })
}

fn diagram(color: char, mask: u32) -> String {
    std::iter::once(color)
        .chain((0..25).map(|index| if mask & (1 << index) != 0 { '1' } else { '0' }))
        .collect()
}

fn rotate(mask: u32) -> u32 {
    let mut rotated = 0;
    for index in 0..25 {
        if mask & (1 << index) != 0 {
            rotated |= 1 << (5 * (index % 5) + 4 - index / 5);
        }
    }
    rotated
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn covers_all_legal_last_layer_orientations() {
        let four_rotations = |start| {
            std::array::from_fn::<_, 4, _>(|index| (0..index).fold(start, |mask, _| rotate(mask)))
        };
        let corners = four_rotations(1 << 6);
        let corner_side_a = four_rotations(1 << 1);
        let corner_side_b = four_rotations(1 << 5);
        let edges = four_rotations(1 << 7);
        let edge_sides = four_rotations(1 << 2);
        let mut cases = BTreeSet::new();
        for twists in 0..27 {
            let first = twists % 3;
            let second = twists / 3 % 3;
            let third = twists / 9;
            let fourth = (9 - first - second - third) % 3;
            for flips in 0_u32..16 {
                if flips.count_ones() % 2 != 0 {
                    continue;
                }
                let mut mask = 1 << 12;
                for (index, twist) in [first, second, third, fourth].into_iter().enumerate() {
                    mask |= [corners[index], corner_side_a[index], corner_side_b[index]][twist];
                    mask |= if flips & (1 << index) == 0 {
                        edges[index]
                    } else {
                        edge_sides[index]
                    };
                }
                cases.insert(four_rotations(mask).into_iter().min().unwrap());
            }
        }
        assert_eq!(cases.len(), OLL_CASE_COUNT);
        assert_eq!(cases, PATTERNS.into_iter().collect());
        let references = oll_case_references().collect::<Vec<_>>();
        assert_eq!(references[0].expected_probability, 1.0 / 216.0);
        assert_eq!(references[21].expected_probability, 1.0 / 108.0);
        assert_eq!(references[27].expected_probability, 1.0 / 54.0);
        assert!(references.iter().all(|case| case.diagram.len() == 26));
        assert!(
            (references
                .iter()
                .map(|case| case.expected_probability)
                .sum::<f64>()
                - 1.0)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn recognizes_reference_cases_at_each_last_layer_rotation() {
        for (number, stickers) in [
            (20, "LULFFFFFFRURBBBBBBULUFUBURUDDDDDDDDDBUBLLLLLLFUFRRRRRR"),
            (26, "UFLFFFFFFFRRBBBBBBFUUUUURUBDDDDDDDDDUBBLLLLLLULLRRRRRR"),
            (27, "BFUFFFFFFLLUBBBBBBRUFUUUUULDDDDDDDDDFRRLLLLLLBBURRRRRR"),
            (44, "FLLFFFFFFLUBBBBBBBRFUBUURUUDDDDDDDDDUUULLLLLLFRBRRRRRR"),
            (45, "FULFFFFFFLUBBBBBBBRFUUUURRUDDDDDDDDDULULLLLLLFBBRRRRRR"),
            (57, "FUFFFFFFFBUBBBBBBBUFUUUUURUDDDDDDDDDLLLLLLLLLRBRRRRRRR"),
        ] {
            let mut state = Facelets::parse(stickers).unwrap();
            for _ in 0..4 {
                let case = oll_case(state, CrossColor::Yellow).unwrap();
                assert_eq!(case.number, number);
                assert_eq!(
                    case.diagram.chars().filter(|&value| value == '1').count(),
                    9
                );
                assert!(state.turn("U"));
            }
        }
        let mut state = Facelets::solved();
        assert!(state.turn("D"));
        let skip = oll_case(state, CrossColor::White).unwrap();
        assert_eq!(skip.number, 0);
        assert!(skip.diagram.starts_with('D'));
        assert!(state.turn("F"));
        assert!(oll_case(state, CrossColor::White).is_none());
        let mut white_cross = Facelets::solved();
        for turn in ["L", "D2", "L'", "D'", "L", "D'", "L'"] {
            assert!(white_cross.turn(turn));
        }
        assert_eq!(oll_case(white_cross, CrossColor::White).unwrap().number, 27);
    }
}
