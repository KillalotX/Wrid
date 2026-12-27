use aes::Aes128;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use anyhow::{Result, ensure};
use serde::Serialize;

pub const ADDRESS: [u8; 6] = [0xcf, 0x30, 0x16, 0x01, 0x71, 0x70];
pub const ADDRESS_TEXT: &str = "CF:30:16:01:71:70";
pub const NAME: &str = "WCU_MY32_7170";
pub const MODEL: &str = "WCU_MY32";
pub const VERSION: &str = "moyu32-v1";
const KEY: [u8; 16] = [
    21, 119, 58, 92, 103, 14, 45, 31, 23, 103, 42, 19, 155, 103, 82, 87,
];
const IV: [u8; 16] = [
    17, 35, 38, 37, 134, 42, 44, 59, 85, 6, 127, 49, 126, 103, 33, 87,
];
const MOVES: [&str; 12] = [
    "F", "F'", "B", "B'", "U", "U'", "D", "D'", "L", "L'", "R", "R'",
];
const FACES: [char; 6] = ['F', 'B', 'U', 'D', 'L', 'R'];

pub struct Codec {
    aes: Aes128,
    iv: [u8; 16],
}

impl Codec {
    fn new(address: [u8; 6]) -> Self {
        let derive = |mut root: [u8; 16]| {
            for (byte, salt) in root.iter_mut().zip(address.into_iter().rev()) {
                *byte = ((u16::from(*byte) + u16::from(salt)) % 255) as u8;
            }
            root
        };
        Self {
            aes: Aes128::new(&derive(KEY).into()),
            iv: derive(IV),
        }
    }

    fn encrypt(&self, mut packet: [u8; 20]) -> [u8; 20] {
        for offset in [0, 4] {
            let mut block = [0u8; 16];
            for ((output, input), iv) in block.iter_mut().zip(&packet[offset..]).zip(self.iv) {
                *output = *input ^ iv;
            }
            self.aes.encrypt_block((&mut block).into());
            packet[offset..offset + 16].copy_from_slice(&block);
        }
        packet
    }

    pub fn decrypt(&self, bytes: &[u8]) -> Result<[u8; 20]> {
        let mut packet: [u8; 20] = bytes.try_into()?;
        for offset in [4, 0] {
            let mut block: [u8; 16] = packet[offset..offset + 16].try_into()?;
            self.aes.decrypt_block((&mut block).into());
            for ((output, input), iv) in packet[offset..].iter_mut().zip(block).zip(self.iv) {
                *output = input ^ iv;
            }
        }
        Ok(packet)
    }

    pub fn verified() -> Result<Self> {
        let reference = Self::new([0xcf, 0x30, 0x16, 0x01, 0x8d, 0xd8]);
        // Captured move vector from aricneto/moyu_v10_rescue.
        let captured = hex::decode("0accdc5479f701b0546094b6976ade0071c87319")?;
        ensure!(
            hex::encode(reference.decrypt(&captured)?)
                == "a50129008e008c00640062000142504000000000",
            "captured packet check failed"
        );
        let codec = Self::new(ADDRESS);
        let captured = hex::decode("54d17bb2a391476d20d09fc2cf6dd12c4147f5da")?;
        ensure!(
            &codec.decrypt(&captured)?[0..13] == b"\xa1WCU_MY32\x02\x01\x02\x0a",
            "cube info capture check failed"
        );
        Ok(codec)
    }

    pub fn request(&self, kind: Request) -> Result<[u8; 20]> {
        // Independently calculated for ADDRESS with .NET AES-CBC.
        let (opcode, expected) = match kind {
            Request::Info => (0xa1, "213af8d395db9bf4ae64897aa37215b81d1b4051"),
            Request::State => (0xa3, "54cc39b398afcad08a32e9e4b7cd87f2d972b250"),
            Request::Battery => (0xa4, "cb10a6bd971bcce50087113a71d3e38d539ac05b"),
        };
        let mut plaintext = [0; 20];
        plaintext[0] = opcode;
        let packet = self.encrypt(plaintext);
        ensure!(
            hex::encode(packet) == expected,
            "outgoing packet verification failed"
        );
        Ok(packet)
    }
}

pub enum Request {
    Info,
    State,
    Battery,
}

#[derive(Clone, Debug, Serialize)]
pub struct MoveSlot {
    pub notation: Option<&'static str>,
    pub code: u8,
    pub interval_ms: u16,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reading {
    Info {
        model: String,
        hardware: String,
        firmware: String,
    },
    Moves {
        counter: u8,
        history: Vec<MoveSlot>,
        turns: Vec<MoveSlot>,
        missing: usize,
        first: bool,
    },
    State {
        counter: u8,
        facelets: String,
        solved: bool,
    },
    Gyroscope {
        w: f64,
        x: f64,
        minus_z: f64,
        y: f64,
    },
    Battery {
        percent: u8,
    },
    Other {
        opcode: u8,
    },
}

pub fn decode(packet: &[u8; 20], last_counter: &mut Option<u8>) -> Result<Reading> {
    match packet[0] {
        0xa1 => Ok(Reading::Info {
            model: std::str::from_utf8(&packet[1..9])?.to_owned(),
            hardware: format!("{}.{}", packet[9], packet[10]),
            firmware: format!("{}.{}", packet[11], packet[12]),
        }),
        0xa3 => {
            let mut counts = [0u8; 6];
            let mut facelets = String::with_capacity(54);
            let mut solved = true;
            for (index, bytes) in packet[1..19].chunks_exact(3).enumerate() {
                let bits = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
                for slot in 0..8 {
                    if slot == 4 {
                        facelets.push(FACES[index]);
                    }
                    let color = ((bits >> (21 - 3 * slot)) & 7) as usize;
                    ensure!(color < FACES.len(), "invalid facelet color");
                    counts[color] += 1;
                    facelets.push(FACES[color]);
                    solved &= color == index;
                }
            }
            ensure!(counts == [8; 6], "invalid facelet color counts");
            Ok(Reading::State {
                counter: packet[19],
                facelets,
                solved,
            })
        }
        0xa5 => {
            let counter = packet[11];
            let previous = last_counter.replace(counter);
            let advance = previous.map_or(1, |old| usize::from(counter.wrapping_sub(old)));
            let bits = u32::from_be_bytes(packet[12..16].try_into()?);
            let history: Vec<_> = (0..5)
                .map(|i| {
                    let code = ((bits >> (27 - 5 * i)) & 31) as u8;
                    MoveSlot {
                        notation: MOVES.get(usize::from(code)).copied(),
                        code,
                        interval_ms: u16::from_be_bytes([packet[1 + 2 * i], packet[2 + 2 * i]]),
                    }
                })
                .collect();
            let turns = history[..advance.min(history.len())]
                .iter()
                .rev()
                .cloned()
                .collect();
            let missing = advance.saturating_sub(history.len());
            Ok(Reading::Moves {
                counter,
                history,
                turns,
                missing,
                first: previous.is_none(),
            })
        }
        0xab => {
            let q = |i| -> Result<f64> {
                Ok(f64::from(i32::from_le_bytes(packet[i..i + 4].try_into()?)) / 1_073_741_824.0)
            };
            Ok(Reading::Gyroscope {
                w: q(1)?,
                x: q(5)?,
                minus_z: q(9)?,
                y: q(13)?,
            })
        }
        0xa4 if packet[1] <= 100 => Ok(Reading::Battery { percent: packet[1] }),
        opcode => Ok(Reading::Other { opcode }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_battery_request_and_percentage() -> Result<()> {
        let codec = Codec::verified()?;
        let mut frame = [0; 20];
        frame[0] = 0xa4;
        assert_eq!(codec.decrypt(&codec.request(Request::Battery)?)?, frame);
        for expected in [0, 72, 100] {
            frame[1] = expected;
            assert!(matches!(
                decode(&frame, &mut None)?,
                Reading::Battery { percent } if percent == expected
            ));
        }
        Ok(())
    }

    #[test]
    fn verifies_requests_and_replays_physical_move_capture() -> Result<()> {
        let codec = Codec::verified()?;
        assert_eq!(codec.decrypt(&codec.request(Request::Info)?)?[0], 0xa1);
        assert_eq!(codec.decrypt(&codec.request(Request::State)?)?[0], 0xa3);
        assert!(codec.decrypt(&[0; 19]).is_err());
        let mut last = None;
        for (ciphertext, want_counter, want_move, want_interval, want_first) in [
            (
                "5cd0d86563f412be6acea8a8d661099a72be61f3",
                157,
                "R",
                558,
                true,
            ),
            (
                "017df8fb7847657f6a0baced6a1bde8a8075c2c3",
                158,
                "D'",
                504,
                false,
            ),
        ] {
            let packet = codec.decrypt(&hex::decode(ciphertext)?)?;
            let Reading::Moves {
                counter,
                turns,
                missing,
                first,
                ..
            } = decode(&packet, &mut last)?
            else {
                panic!("expected a move packet");
            };
            assert_eq!(
                (counter, turns.len(), missing, first),
                (want_counter, 1, 0, want_first)
            );
            assert_eq!(
                (turns[0].notation, turns[0].interval_ms),
                (Some(want_move), want_interval)
            );
        }
        let mut packet =
            codec.decrypt(&hex::decode("017df8fb7847657f6a0baced6a1bde8a8075c2c3")?)?;
        last = Some(255);
        packet[11] = 0;
        assert!(
            matches!(decode(&packet, &mut last)?, Reading::Moves { turns, .. } if turns.len() == 1)
        );
        assert!(
            matches!(decode(&packet, &mut last)?, Reading::Moves { turns, .. } if turns.is_empty())
        );
        packet[11] = 7;
        assert!(
            matches!(decode(&packet, &mut last)?, Reading::Moves { turns, missing: 2, .. } if turns.len() == 5)
        );
        Ok(())
    }

    #[test]
    fn decodes_solved_facelets_and_rejects_bad_color_counts() -> Result<()> {
        let mut packet = [0; 20];
        packet[0] = 0xa3;
        for (index, chunk) in packet[1..19].chunks_exact_mut(3).enumerate() {
            let bits = (0..8).fold(0u32, |acc, _| (acc << 3) | index as u32);
            chunk.copy_from_slice(&bits.to_be_bytes()[1..]);
        }
        assert!(
            matches!(decode(&packet, &mut None)?, Reading::State { facelets, solved: true, .. }
            if facelets == "FFFFFFFFFBBBBBBBBBUUUUUUUUUDDDDDDDDDLLLLLLLLLRRRRRRRRR")
        );
        packet[1] = 0x20;
        assert!(decode(&packet, &mut None).is_err());
        Ok(())
    }
}
