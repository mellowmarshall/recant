//! The fixed-point helpers of `std/qgemm.rc` (#2199) as lane programs: each
//! run line calls `qgemm_srdhm`, `qgemm_rdbp`, `qgemm_mbqm` or
//! `qgemm_requantize` on 16 lanes of inputs, and the expected words come
//! from `recant_workloads::quant` at test time. The high multiply runs on
//! every pair of a boundary list (`i32::MIN`, `i32::MAX`, `+-1`, `+-2^30`,
//! exact half ties, negative products) and on random pairs, on both
//! engines, forward and backward, without and with `--opt`, and its R-MIR
//! has no division. The other helpers run in Tier 2
//! (`stdlib_qgemm::tier2_stdlib_qgemm_matches_recant_workloads_with_and_without_opt`),
//! `qgemm_mbqm` and `qgemm_requantize` also on both edges of the 32-bit
//! overflow test for every left shift from 0 to 31.

use crate::stdlib_fips::{Case, Program};
use crate::stdlib_qgemm::verify;
use crate::support::recant;
use recant_cli::exit::Exit;
use recant_workloads::qgemm::Lcg;
use recant_workloads::quant::{self, Activation, Requant};

/// The boundary words of the high multiply: the limits, `+-1`, `+-3`,
/// `+-2^30` and their neighbours, `+-2^15` (`2^15 2^15 = 2^30`, a half
/// tie) and `+-46341` (a square just past `2^31`).
const EDGES: [i32; 19] = [
    i32::MIN,
    i32::MIN + 1,
    -(1 << 30) - 1,
    -(1 << 30),
    -(1 << 30) + 1,
    -46_341,
    -32_768,
    -3,
    -1,
    0,
    1,
    3,
    32_768,
    46_341,
    (1 << 30) - 1,
    1 << 30,
    (1 << 30) + 1,
    i32::MAX - 1,
    i32::MAX,
];

/// The lanes of one lane program run line: 64 lanes of `qgemm_mbqm` pass
/// the one million PISA-T steps of `recant test`.
const LANES: usize = 16;

/// One lane: its input words and its expected output word.
pub type Lane = (Vec<i32>, i32);

/// A lane program: `main` calls `call` on lane `i` of the arrays `ins`
/// (`(name, words per lane)`) and the output `o`, for `i < LANES`.
fn lanes(ins: &[(&str, usize)], call: &str) -> Program {
    let mut arrays: Vec<(&str, &str, usize)> =
        ins.iter().map(|&(n, k)| (n, "i32", k * LANES)).collect();
    arrays.push(("o", "i32", LANES));
    let body = format!("  for i in 0..{LANES} {{\n{call}\n  }}");
    Program::new("qgemm.rc", &arrays, &body)
}

/// Run lines of `LANES` lanes each: every lane's input words and its
/// expected output; the last line is padded with lane 0.
pub fn lane_cases(lanes: &[Lane]) -> Vec<Case> {
    lanes
        .chunks(LANES)
        .map(|chunk| {
            let k = chunk[0].0.len();
            let (mut ins, mut outs) = (vec![Vec::new(); k], Vec::new());
            for l in 0..LANES {
                let (x, o) = chunk.get(l).unwrap_or(&lanes[0]);
                for (a, &w) in x.iter().enumerate() {
                    ins[a].push(w as u32);
                }
                outs.push(*o as u32);
            }
            let mut before = ins.clone();
            before.push(vec![0; LANES]);
            ins.push(outs);
            (before, ins)
        })
        .collect()
}

/// The high multiply's lanes: every pair of `EDGES`, the pairs of the
/// module's const asserts, then random pairs.
pub fn srdhm_lanes() -> Vec<Lane> {
    let mut pairs: Vec<(i32, i32)> = EDGES
        .iter()
        .flat_map(|&a| EDGES.iter().map(move |&b| (a, b)))
        .collect();
    pairs.extend([
        (1 << 30, 1),
        (-(1 << 30), 1),
        (-(1 << 30) - 1, 1),
        (i32::MAX, -1),
    ]);
    let mut g = Lcg(2199);
    pairs.extend((0..64).map(|_| (g.next_u32() as i32, g.next_u32() as i32)));
    pairs
        .into_iter()
        .map(|(a, b)| {
            (
                vec![a, b],
                quant::saturating_rounding_doubling_high_mul(a, b),
            )
        })
        .collect()
}

/// The rounding shift's lanes: boundary words by every exponent class,
/// the module's const assert inputs, then random ones.
pub fn rdbp_lanes() -> Vec<Lane> {
    let xs = [
        i32::MIN,
        i32::MIN + 1,
        -(1 << 30),
        -5,
        -4,
        -3,
        -2,
        -1,
        0,
        1,
        2,
        3,
        4,
        5,
        1 << 30,
        i32::MAX - 1,
        i32::MAX,
    ];
    let mut pairs = Vec::new();
    for e in [0, 1, 2, 3, 15, 16, 30, 31] {
        pairs.extend(xs.map(|x| (x, e)));
    }
    let mut g = Lcg(2200);
    pairs.extend((0..40).map(|_| (g.next_u32() as i32, (g.next_u32() % 32) as i32)));
    pairs
        .into_iter()
        .map(|(x, e)| (vec![x, e], quant::rounding_divide_by_pot(x, e)))
        .collect()
}

/// `x 2^max(shift, 0)` is an `i32` and the shift is in `-31..=31`.
fn in_contract(x: i32, shift: i32) -> bool {
    (-31..=31).contains(&shift) && i32::try_from(i64::from(x) << shift.max(0)).is_ok()
}

/// For each left shift `l` in `0..=31`, the largest `x` and the smallest
/// `x` whose `x 2^l` is an `i32` (`2^(31 - l) - 1` and `-2^(31 - l)`), as
/// `(x, l)`: the words one past them leave the contract.
#[cfg(feature = "opt-in")]
pub fn shift_edges() -> Vec<(i32, i32)> {
    let mut edges = Vec::new();
    for l in 0..=31 {
        let hi = i64::from(i32::MAX) >> l;
        let lo = i64::from(i32::MIN) >> l;
        for x in [hi, lo] {
            assert!(in_contract(x as i32, l), "{x} {l}");
            edges.push((x as i32, l));
        }
        if l > 0 {
            assert!(!in_contract((hi + 1) as i32, l) && !in_contract((lo - 1) as i32, l));
        }
    }
    edges
}

/// `multiply_by_quantized_multiplier` lanes on every edge of
/// [`shift_edges`].
#[cfg(feature = "opt-in")]
pub fn mbqm_edge_lanes() -> Vec<Lane> {
    shift_edges()
        .into_iter()
        .map(|(x, s)| {
            let m = 1_209_462_784;
            (
                vec![x, m, s],
                quant::multiply_by_quantized_multiplier(x, m, s),
            )
        })
        .collect()
}

/// `requantize` lanes on every edge of [`shift_edges`].
#[cfg(feature = "opt-in")]
pub fn requantize_edge_lanes() -> Vec<Lane> {
    shift_edges()
        .into_iter()
        .map(|(acc, shift)| {
            let rq = Requant {
                multiplier: i32::MAX,
                shift,
            };
            requantize_lane(acc, rq, 3, Activation::NONE)
        })
        .collect()
}

const XS: [i32; 9] = [i32::MIN, -65_536, -1000, -1, 0, 1, 1000, 65_535, i32::MAX];
const MULTS: [i32; 7] = [i32::MIN, -(1 << 30), 0, 1, 1 << 30, 1_209_462_784, i32::MAX];
const SHIFTS: [i32; 7] = [-31, -9, -1, 0, 1, 2, 31];

/// `multiply_by_quantized_multiplier` lanes inside its contract, then the
/// module's const assert inputs.
pub fn mbqm_lanes() -> Vec<Lane> {
    let mut args = Vec::new();
    for x in XS {
        for m in MULTS {
            args.extend(
                SHIFTS
                    .iter()
                    .filter(|&&s| in_contract(x, s))
                    .map(|&s| (x, m, s)),
            );
        }
    }
    args.extend([(1000, 1 << 30, 0), (1000, 1 << 30, -3), (3, 1 << 30, 2)]);
    args.into_iter()
        .map(|(x, m, s)| {
            (
                vec![x, m, s],
                quant::multiply_by_quantized_multiplier(x, m, s),
            )
        })
        .collect()
}

/// A `requantize` lane: `[acc, m, shift, zout, act_min, act_max]`.
pub fn requantize_lane(acc: i32, rq: Requant, zout: i8, act: Activation) -> Lane {
    let v = quant::requantize(acc, rq, zout, act);
    let lane = vec![
        acc,
        rq.multiplier,
        rq.shift,
        zout.into(),
        act.min.into(),
        act.max.into(),
    ];
    (lane, v.into())
}

/// `requantize` lanes inside its contract: accumulators by multipliers
/// by output zero points and clamps.
pub fn requantize_lanes() -> Vec<Lane> {
    let accs = [
        i32::MIN,
        -1_000_000,
        -100_000,
        -1000,
        -1,
        0,
        1,
        1000,
        1_000_000,
        i32::MAX,
    ];
    let rqs = [
        (2_144_047_616, -9),
        (1_209_462_784, -8),
        (i32::MAX, 0),
        (1 << 30, 1),
        (1 << 30, -3),
        (i32::MIN, 0),
    ];
    let clamps = [
        (0, Activation::NONE),
        (-5, Activation::relu(-5)),
        (127, Activation::NONE),
        (-128, Activation { min: -20, max: 20 }),
        (10, Activation::relu(10)),
    ];
    let mut out = Vec::new();
    for acc in accs {
        for (multiplier, shift) in rqs {
            for (zout, act) in clamps {
                if in_contract(acc, shift) {
                    let rq = Requant { multiplier, shift };
                    out.push(requantize_lane(acc, rq, zout, act));
                }
            }
        }
    }
    out
}

fn srdhm_program() -> Program {
    lanes(
        &[("xa", 1), ("xb", 1)],
        "    cant lib::qgemm_srdhm(&xa[i], &xb[i], &mut o[i])",
    )
}

/// The lane program of `qgemm_rdbp`: inputs `xs` and `xe`.
#[cfg(feature = "opt-in")]
pub fn rdbp_program() -> Program {
    lanes(
        &[("xs", 1), ("xe", 1)],
        "    cant lib::qgemm_rdbp(&xs[i], &xe[i], &mut o[i])",
    )
}

/// The lane program of `qgemm_mbqm`: inputs `xs`, `xm` and `xh`.
#[cfg(feature = "opt-in")]
pub fn mbqm_program() -> Program {
    lanes(
        &[("xs", 1), ("xm", 1), ("xh", 1)],
        "    cant lib::qgemm_mbqm(&xs[i], &xm[i], &xh[i], &mut o[i])",
    )
}

/// The lane program of `qgemm_requantize`, its params record built from
/// `xz`, `xl` and `xu` in a `with` setup.
#[cfg(feature = "opt-in")]
pub fn requantize_program() -> Program {
    let call = "    with {\n      let p: lib::QgemmParams\n      p.zout ^= xz[i]\n      p.act_min ^= xl[i]\n      p.act_max ^= xu[i]\n    } do {\n      cant lib::qgemm_requantize(&xs[i], &xm[i], &xh[i], &p, &mut o[i])\n    }";
    let ins = ["xs", "xm", "xh", "xz", "xl", "xu"].map(|n| (n, 1));
    lanes(&ins, call)
}

#[test]
fn stdlib_qgemm_high_multiply_is_exact_on_the_boundary_with_no_division() {
    let lanes = srdhm_lanes();
    let ab = |l: &Lane| i64::from(l.0[0]) * i64::from(l.0[1]);
    let tie = |l: &Lane| ab(l) % (1 << 31);
    assert!(lanes.iter().any(|l| ab(l) < 0 && tie(l) == -(1 << 30)));
    assert!(lanes.iter().any(|l| ab(l) > 0 && tie(l) == 1 << 30));
    assert!(lanes.contains(&(vec![i32::MIN, i32::MIN], i32::MAX)));
    let program = srdhm_program();
    for opt in [None, Some("--opt")] {
        let mut args = vec!["mir", program.path()];
        args.extend(opt);
        let mir = recant(&args);
        assert_eq!(mir.code, Exit::Ok, "{mir:?}");
        assert!(mir.out.contains("lib::qgemm_srdhm"), "{}", mir.out);
        assert!(!mir.out.contains('/'), "{}", mir.out);
    }
    verify(program, &lane_cases(&lanes));
}
