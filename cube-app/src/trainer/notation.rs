use std::{iter::Peekable, str::Chars};

use anyhow::{Result, bail, ensure};

use super::Turn;

#[derive(Clone, Copy)]
enum Move {
    Turn(Turn),
    Wide(Turn),
    Rotate(Turn),
}

pub(super) struct Algorithm {
    pub original: String,
    pub tracked: Vec<Turn>,
}

pub(super) fn parse(text: &str) -> Result<Algorithm> {
    ensure!(text.len() <= 1024, "The algorithm is too long");
    let text = text.replace(['’', '′'], "'");
    let moves = sequence(&mut text.chars().peekable(), None, 0)?;
    ensure!(!moves.is_empty(), "Enter an algorithm");
    let original = moves
        .iter()
        .map(|movement| match movement {
            Move::Turn(turn) | Move::Rotate(turn) => turn.notation(),
            Move::Wide(turn) => Turn {
                face: turn.face.to_ascii_lowercase(),
                ..*turn
            }
            .notation(),
        })
        .collect::<Vec<_>>()
        .join(" ");
    let tracked = if moves
        .iter()
        .all(|movement| matches!(movement, Move::Turn(_)))
    {
        moves
            .into_iter()
            .filter_map(|movement| match movement {
                Move::Turn(turn) => Some(turn),
                _ => None,
            })
            .collect()
    } else {
        fixed_grip(moves)
    };
    ensure!(!tracked.is_empty(), "Enter an algorithm with cube turns");
    Ok(Algorithm { original, tracked })
}

fn sequence(
    input: &mut Peekable<Chars<'_>>,
    closing: Option<char>,
    depth: u8,
) -> Result<Vec<Move>> {
    ensure!(depth <= 8, "Algorithm groups are nested too deeply");
    let mut moves = Vec::new();
    while let Some(symbol) = input.next() {
        if symbol.is_whitespace() {
            continue;
        }
        if Some(symbol) == closing {
            return Ok(moves);
        }
        match symbol {
            '(' | '[' => {
                let end = if symbol == '(' { ')' } else { ']' };
                let group = sequence(input, Some(end), depth + 1)?;
                let repeat = if input.peek().is_some_and(|c| matches!(c, '2'..='9')) {
                    input.next().unwrap().to_digit(10).unwrap()
                } else {
                    1
                };
                for _ in 0..repeat {
                    moves.extend_from_slice(&group);
                }
            }
            'F' | 'B' | 'U' | 'D' | 'L' | 'R' | 'M' => {
                let wide = symbol != 'M' && input.next_if_eq(&'w').is_some();
                let turn = turn(input, symbol as u8);
                moves.push(if wide {
                    Move::Wide(turn)
                } else {
                    Move::Turn(turn)
                });
            }
            'f' | 'b' | 'u' | 'd' | 'l' | 'r' => {
                moves.push(Move::Wide(turn(input, symbol.to_ascii_uppercase() as u8)));
            }
            'x' | 'y' | 'z' => moves.push(Move::Rotate(turn(input, symbol as u8))),
            ')' | ']' => bail!("Unexpected closing bracket {symbol}"),
            _ => bail!(
                "Unsupported notation {symbol:?}. Use face turns, M, wide turns, or x/y/z rotations."
            ),
        }
        ensure!(
            moves.len() <= 120,
            "Use at most 120 moves after expanding groups"
        );
    }
    ensure!(
        closing.is_none(),
        "Close each algorithm group with a matching bracket"
    );
    Ok(moves)
}

fn turn(input: &mut Peekable<Chars<'_>>, face: u8) -> Turn {
    let half = input.next_if_eq(&'2').is_some();
    let prime = input.next_if_eq(&'\'').is_some();
    let amount = if half {
        2
    } else if prime {
        3
    } else {
        1
    };
    Turn { face, amount }
}

const FACES: [u8; 6] = *b"URFDLB";

struct Frame([u8; 6]);

impl Frame {
    fn index(face: u8) -> usize {
        FACES
            .iter()
            .position(|&entry| entry == face)
            .expect("outer face")
    }

    fn turn(&self, turn: Turn) -> Turn {
        Turn {
            face: self.0[Self::index(turn.face)],
            ..turn
        }
    }

    fn rotate(&mut self, axis: u8, amount: u8) {
        let cycle = match axis {
            b'x' => b"UFDB",
            b'y' => b"FRBL",
            b'z' => b"ULDR",
            _ => unreachable!("rotation axis"),
        };
        let old = self.0;
        for (index, &face) in cycle.iter().enumerate() {
            self.0[Self::index(face)] = old[Self::index(cycle[(index + usize::from(amount)) % 4])];
        }
    }
}

fn fixed_grip(moves: Vec<Move>) -> Vec<Turn> {
    let mut frame = Frame(FACES);
    let mut tracked = Vec::new();
    for movement in moves {
        match movement {
            Move::Rotate(rotation) => frame.rotate(rotation.face, rotation.amount),
            Move::Wide(turn) => {
                let (axis, opposite, reverse) = match turn.face {
                    b'R' => (b'x', b'L', false),
                    b'L' => (b'x', b'R', true),
                    b'U' => (b'y', b'D', false),
                    b'D' => (b'y', b'U', true),
                    b'F' => (b'z', b'B', false),
                    b'B' => (b'z', b'F', true),
                    _ => unreachable!("wide face"),
                };
                tracked.push(frame.turn(Turn {
                    face: opposite,
                    ..turn
                }));
                frame.rotate(
                    axis,
                    if reverse {
                        4 - turn.amount
                    } else {
                        turn.amount
                    },
                );
            }
            Move::Turn(turn) if turn.face == b'M' => {
                tracked.extend(turn.outer().map(|outer| frame.turn(outer)));
                frame.rotate(b'x', turn.amount);
            }
            Move::Turn(turn) => tracked.push(frame.turn(turn)),
        }
    }
    tracked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trainer::notation;

    #[test]
    fn normalizes_groups_primes_rotations_and_wide_turns() -> Result<()> {
        let grouped = parse("(R U R’ U′)2 [M2']")?;
        assert_eq!(grouped.original, "R U R' U' R U R' U' M2");
        assert_eq!(notation(&parse("x R' U x'")?.tracked), "R' F");
        assert_eq!(notation(&parse("Rw U x'")?.tracked), "L F");
        assert_eq!(notation(&parse("z U R z'")?.tracked), "L U");
        assert!(parse("(R U").is_err());
        assert!(parse("M S'").is_err());
        assert!(parse("((R)9)9 ((U)9)9").is_err());
        Ok(())
    }
}
