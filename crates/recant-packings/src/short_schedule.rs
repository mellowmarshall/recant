//! PLinOpt `4x4x4_48_201` straight-line schedule (`197` additions + `4` binary-point halvings).

use crate::linear::{Linear, Tap, Tile};

/// Upstream PLinOpt schedule identifier (attributed in `crates/recant-packings/NOTICE`).
pub const PLINOPT_SCHEDULE: &str = "4x4x4_48_201";

const L_PAIRS: &str = "\
4,-8 10,-14 1,-2 3,-11 3,4 5,-6 7,-6 10,-11 12,-9 13,-16
15,16 8,23 10,-18 27,-14 20,-15 20,-7 18,-22 18,-11 18,27 17,-25
17,-21 5,33 28,17 19,29 35,37 36,-9 1,-40 34,-41 32,38 41,-39
46,-38 46,43 45,-43 45,41 44,-31 44,42 13,51 50,42 50,51 33,53
36,-56 40,-56 18,-57 58,-53 58,51 57,38 26,60 60,-57 64,29 64,43
64,56 17,-67 67,42
";

const L_OUTPUT: &str = " 24 26 28 67 47 66 54 5 35 3 62 40 21 68 39 1 58 65 64 59 25 33 52 27 46 11 61 34 30 69 13 57 48 36 45 22 31 44 55 53 19 9 23 37 49 32 63 50 ";

const R_PAIRS: &str = "\
2,-4 9,11 1,5 1,13 2,6 3,7 4,8 4,16 10,-14 15,-11
15,16 7,17 9,-18 10,21 12,23 15,-18 20,-18 20,-9 24,17 25,-2
27,-14 27,-13 18,-10 31,-29 37,-39 36,17 28,-22 39,-21 33,-35 23,-40
41,45 42,45 32,-45 38,-49 39,48 41,46 43,-49 47,-43 48,-46 19,-50
47,-50 56,-40 44,58 58,-28 56,59 60,-46 60,29 59,50 61,-60 61,-5
65,-58 65,-39 65,18 67,-43 67,17
";

const R_OUTPUT: &str = " 62 57 37 35 30 19 51 70 65 26 64 28 15 16 41 22 42 5 56 66 38 67 20 69 44 63 36 60 68 24 54 59 21 49 40 71 34 33 55 47 7 53 52 32 23 31 25 48 ";

const P_PAIRS: &str = "\
4,14 10,-13 22,8 22,36 29,-24 30,14 44,13 28,49 50,41 49,55
52,-3 12,-57 16,-57 56,26 15,-60 38,60 50,-62 60,32 11,-66 66,20
7,-68 68,65 9,-70 52,-70 55,-72 62,72 71,-24 17,75 18,74 37,-74
73,-48 27,-76 47,-76 77,-19 21,-82 82,-1 82,81 34,83 83,-42 84,-26
85,-2 53,85 35,86 88,-54 75,-86 90,80 91,-46 91,-45 93,73 65,97
67,95 63,97 58,98 64,98 100,81 25,101 40,101 102,-23 103,-43 59,103
78,-102 5,104 31,-105 33,104 80,-109 90,-108 89,105 107,88 107,95 106,54
39,-113 115,-77 115,109 99,115 51,-110 108,-110 112,81 111,113 96,116 87,118
69,114 120,6 122,-110 123,-95 125,114 119,116 129,118 134,79 135,79
";

const P_OUTPUT: &str = " 130 133 61 127 131 124 132 117 106 137 128 92 121 94 126 136 ";

/// Parse a straight-line schedule specification into a `Linear` plane.
#[must_use]
pub fn schedule(inputs: usize, pairs: &str, output: &str, halves: usize) -> Linear {
    let scale: u128 = if halves > 0 { 2 } else { 1 };
    let mut p = Linear::new(inputs, scale);
    let mut wires: Vec<Tap> = (0..inputs).map(|i| Tap::new(i, scale as i128)).collect();
    for (step, token) in pairs.split_whitespace().enumerate() {
        let (left_s, right_s) = token.split_once(',').expect("pair a,b");
        let a: usize = left_s.parse().expect("positive 1-based wire index");
        let b: i64 = right_s.parse().expect("signed 1-based wire index");
        let b_idx = b.unsigned_abs() as usize - 1;
        let (x, y) = if step < halves {
            (Tap::unit(a - 1), Tap::unit(b_idx))
        } else {
            (wires[a - 1], wires[b_idx])
        };
        let wire = p.combine(x, if b > 0 { y } else { y.times(-1) });
        wires.push(wire);
    }
    let out_taps: Vec<Tap> = output
        .split_whitespace()
        .map(|tok| {
            let idx: usize = tok.parse().expect("1-based output wire index");
            wires[idx - 1]
        })
        .collect();
    p.finish(out_taps);
    p
}

/// Construct the PLinOpt `4x4x4_48_201` tile (`rank = 48`, `197` additions).
#[must_use]
pub fn short_schedule() -> Tile {
    Tile {
        n: 4,
        u: schedule(16, L_PAIRS, L_OUTPUT, 2),
        v: schedule(16, R_PAIRS, R_OUTPUT, 2),
        w: schedule(48, P_PAIRS, P_OUTPUT, 0),
    }
}
