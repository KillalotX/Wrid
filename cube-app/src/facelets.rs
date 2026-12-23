use std::fmt;

const FACES: [u8; 6] = *b"FBUDLR";
pub type Vector = [i8; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StickerGeometry {
    pub position: Vector,
    pub normal: Vector,
}

// For each face viewed from outside, the outward normal, screen right and screen down.
const AXES: [(Vector, Vector, Vector); 6] = [
    ([0, 0, 1], [1, 0, 0], [0, -1, 0]),
    ([0, 0, -1], [-1, 0, 0], [0, -1, 0]),
    ([0, 1, 0], [1, 0, 0], [0, 0, 1]),
    ([0, -1, 0], [1, 0, 0], [0, 0, -1]),
    ([-1, 0, 0], [0, 0, 1], [0, -1, 0]),
    ([1, 0, 0], [0, 0, -1], [0, -1, 0]),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Facelets([u8; 54]);

impl Facelets {
    pub fn solved() -> Self {
        Self(std::array::from_fn(|index| FACES[index / 9]))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let bytes: [u8; 54] = text.as_bytes().try_into().ok()?;
        FACES
            .iter()
            .enumerate()
            .all(|(i, color)| {
                bytes[i * 9 + 4] == *color
                    && bytes.iter().filter(|value| *value == color).count() == 9
            })
            .then_some(Self(bytes))
    }

    pub fn turn(&mut self, notation: &str) -> bool {
        let Some((&face, suffix)) = notation.as_bytes().split_first() else {
            return false;
        };
        let Some(axis) = FACES.iter().position(|color| *color == face) else {
            return false;
        };
        let turns = match suffix {
            b"" => 1,
            b"2" => 2,
            b"'" => 3,
            _ => return false,
        };
        let normal = AXES[axis].0;
        let mut next = self.0;
        for (index, color) in self.0.iter().enumerate() {
            let (mut direction, right, down) = AXES[index / 9];
            let col = (index % 3) as i8 - 1;
            let row = ((index % 9) / 3) as i8 - 1;
            let mut position =
                std::array::from_fn(|i| direction[i] + col * right[i] + row * down[i]);
            if dot(position, normal) != 1 {
                continue;
            }
            for _ in 0..turns {
                position = clockwise(position, normal);
                direction = clockwise(direction, normal);
            }
            let destination = AXES
                .iter()
                .position(|axis| axis.0 == direction)
                .expect("rotated face");
            let (_, right, down) = AXES[destination];
            let offset = ((dot(position, down) + 1) * 3 + dot(position, right) + 1) as usize;
            next[destination * 9 + offset] = *color;
        }
        self.0 = next;
        true
    }

    pub fn color_at(&self, index: usize) -> Option<char> {
        self.0.get(index).copied().map(char::from)
    }

    pub fn geometry(index: usize) -> Option<StickerGeometry> {
        if index >= 54 {
            return None;
        }
        let (normal, right, down) = AXES[index / 9];
        let col = (index % 3) as i8 - 1;
        let row = ((index % 9) / 3) as i8 - 1;
        Some(StickerGeometry {
            position: std::array::from_fn(|i| normal[i] + col * right[i] + row * down[i]),
            normal,
        })
    }
}

impl fmt::Display for Facelets {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(std::str::from_utf8(&self.0).expect("ASCII facelets"))
    }
}

pub fn dot(a: Vector, b: Vector) -> i8 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn clockwise(v: Vector, axis: Vector) -> Vector {
    let cross = [
        v[1] * axis[2] - v[2] * axis[1],
        v[2] * axis[0] - v[0] * axis[2],
        v[0] * axis[1] - v[1] * axis[0],
    ];
    std::array::from_fn(|i| cross[i] + dot(v, axis) * axis[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_physical_capture_and_independent_reference_turns() {
        let mut state = Facelets::solved();
        for turn in ["L'", "L", "L'", "L", "L'", "L", "L'"] {
            assert!(state.turn(turn));
        }
        assert_eq!(
            state.to_string(),
            "DFFDFFDFFBBUBBUBBUFUUFUUFUUBDDBDDBDDLLLLLLLLLRRRRRRRRR"
        );
        state.turn("L");
        assert_eq!(state, Facelets::solved());

        // Expected R and F results from Kociemba's FaceletMove, reordered to FBUDLR.
        for (turn, expected) in [
            (
                "R",
                "FFDFFDFFDUBBUBBUBBUUFUUFUUFDDBDDBDDBLLLLLLLLLRRRRRRRRR",
            ),
            (
                "F",
                "FFFFFFFFFBBBBBBBBBUUUUUULLLRRRDDDDDDLLDLLDLLDURRURRURR",
            ),
        ] {
            let mut state = Facelets::solved();
            assert!(state.turn(turn));
            assert_eq!(state.to_string(), expected);
            assert_eq!(Facelets::parse(expected), Some(state));
        }
    }

    #[test]
    fn all_face_turns_are_invertible() {
        let mut original = Facelets::solved();
        for turn in ["F", "R", "D2", "B'", "L", "U2"] {
            assert!(original.turn(turn));
        }
        for face in ["F", "B", "U", "D", "L", "R"] {
            let mut state = original;
            assert!(state.turn(face));
            assert_ne!(state, original);
            assert!(state.turn(&format!("{face}'")));
            assert_eq!(state, original);
            for _ in 0..2 {
                assert!(state.turn(&format!("{face}2")));
            }
            assert_eq!(state, original);
        }
    }
}
