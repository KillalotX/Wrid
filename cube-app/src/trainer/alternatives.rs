// These variants use the notation published by the three references below.
// Each variant is verified against Wrid's PLL detector in the trainer tests.
// https://cubedojang.com/cheat-sheets/pll/
// https://speedcubing.org/pages/full-pll
// https://www.speedsolving.com/wiki/index.php?title=PLL
pub(super) const ALTERNATIVES: &[(&str, &str, &str, &str)] = &[
    (
        "Aa-perm",
        "rud",
        "R/U/D grip",
        "F U2 R' D' R U' R' D R U' F'",
    ),
    (
        "Ab-perm",
        "rud",
        "R/U/D grip",
        "R F U' R D R' U R D' R' F' R'",
    ),
    (
        "E-perm",
        "short",
        "14-turn variant",
        "F R B R' F' R L F L' B' L F' R' L'",
    ),
    (
        "F-perm",
        "left",
        "Left-hand variant",
        "U2 L U F L' U' L U L F' L2 U L U L' U' L U' L' U2",
    ),
    (
        "Ga-perm",
        "left",
        "Left-hand variant",
        "U2 L2 U L' U L' U' L U' L2 U' D L' U L D' U2",
    ),
    (
        "Gb-perm",
        "left",
        "Left-hand variant",
        "U2 L' U' L U D' L2 U L' U L U' L U' L2 D U2",
    ),
    (
        "Gc-perm",
        "left",
        "Left-hand variant",
        "U2 L2 U' L U' L U L' U L2 U D' L U' L' D U2",
    ),
    (
        "Gd-perm",
        "left",
        "Left-hand variant",
        "U2 L U L' U' D L2 U' L U' L' U L' U L2 D' U2",
    ),
    (
        "H-perm",
        "ru",
        "R/U variant",
        "R2 U2 R U2 R2 U2 R2 U2 R U2 R2",
    ),
    (
        "H-perm",
        "m-uprime",
        "M slices with U'",
        "M2 U' M2 U2 M2 U' M2",
    ),
    (
        "Ja-perm",
        "left",
        "Left-hand variant",
        "L' U' L F L' U' L U L F' L2 U L",
    ),
    (
        "Ja-perm",
        "wide",
        "Wide-turn variant",
        "x R2 F R F' R U2 r' U r U2 x'",
    ),
    (
        "Jb-perm",
        "rlu",
        "R/L/U variant",
        "R U2 R' U' R U2 L' U R' U' L",
    ),
    (
        "Na-perm",
        "rlu",
        "R/L/U variant",
        "L U' R U2 L' U R' L U' R U2 L' U R'",
    ),
    (
        "Nb-perm",
        "rlu",
        "R/L/U variant",
        "R' U L' U2 R U' L R' U L' U2 R U' L",
    ),
    (
        "Ra-perm",
        "ruf",
        "R/U/F variant",
        "R U R' F' R U2 R' U2 R' F R U R U2 R'",
    ),
    (
        "Rb-perm",
        "rud",
        "R/U/D variant",
        "R' U2 R' D' R U' R' D R U R U' R' U' R",
    ),
    (
        "T-perm",
        "f-start",
        "F-start variant",
        "F R U' R' U R U R2 F' R U R U' R'",
    ),
    (
        "T-perm",
        "left",
        "Left-hand variant",
        "y2 L' U' L U L F' L2 U L U L' U' L F",
    ),
    ("Ua-perm", "ru", "R/U variant", "R U' R U R U R U' R' U' R2"),
    (
        "Ub-perm",
        "ru",
        "R/U variant",
        "R2 U R U R' U' R' U' R' U R'",
    ),
    (
        "V-perm",
        "wide-f",
        "Wide F variant",
        "R' f' R U R' U R U2 R' U f R U R' U' R",
    ),
    (
        "Y-perm",
        "left",
        "Left-hand variant",
        "U F' L' U L U L' U' L F L' U' L U L F' L' F U'",
    ),
    (
        "Z-perm",
        "ru",
        "R/U variant",
        "R' U' R U' R U R U' R' U R U R2 U' R'",
    ),
];
