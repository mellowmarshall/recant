//! The automatic mapper (slice 4) on real programs with structured `if`s:
//! the lifted `kernels::ops_branches` (nested `if`s in both arms),
//! `suite::bits::{nlz, ntz, ilog2}` and `suite::arith::fix16_mul` (an
//! `if` whose arms each run a straight-line block), and `call_swap.rc`
//! (an `if` inside a called procedure). Each runs on 2 lanes of 3
//! records whose inputs take both arms of every `if` (asserted), checked
//! as `map.rs`'s `check` does it: every output word bit-exact against the
//! native Rust function and the R-MIR interpreter, every unsent variable
//! at 0, a full backward run back to the initial state, and no register
//! garbage. Each pins its measured registers, sent variables and slots.

use crate::map::{check, example, lifted};
use recant_engine::map::Mapped;
use recant_lift::Lifted;
use recant_lift_kernels as k;
use recant_lift_suite::{arith, bits};
use recant_mir::wf;

/// The suite, compiled for a 32-bit target.
const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");

/// A native one-word function on the argument words.
type Native = fn(&[u32]) -> u32;

/// Map the one-output lifted kernel `l` with its inputs received on 2
/// lanes of 3 records (`args`, cut to the inputs' widths), checked
/// against `native`.
fn lifted_if(name: &str, l: &Lifted, args: &[[&[u32]; 3]; 2], native: Native) -> Mapped {
    let c = l.checked().expect("well formed");
    let n = l.inputs.len();
    let recv: Vec<usize> = (0..n).collect();
    let lanes: Vec<Vec<Vec<u32>>> = args
        .iter()
        .map(|lane| lane.iter().map(|a| l.store(a)[..n].to_vec()).collect())
        .collect();
    let out = l.out();
    let golden = |_: usize, _: usize, s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = native(&s[..n]);
        Some(w)
    };
    check(name, &c, &recv, &lanes, &golden).0
}

/// Both arms: `taken` holds for some records of `args` and not for others.
fn both_arms(args: &[[&[u32]; 3]; 2], taken: impl Fn(&[u32]) -> bool) {
    let all: Vec<bool> = args.iter().flatten().map(|a| taken(a)).collect();
    assert!(all.contains(&true) && all.contains(&false), "both arms");
}

/// Registers, sent variables and slots of a mapping.
fn shape(m: &Mapped) -> (usize, usize, usize, Vec<usize>, usize) {
    (m.vars, m.consts, m.temps, m.sent.clone(), m.iteration.len())
}

/// Records of `ops_branches` that take every pair of nested arms.
pub(crate) const BRANCHES: [[&[u32]; 3]; 2] = [
    [&[9, 3, 4], &[9, 3, 5], &[2, 5, 1]],
    [&[2, 5, 7], &[0x9e37_79b9, 7, 200], &[1, 1, u32::MAX]],
];

#[test]
fn nested_ifs_map() {
    let args = BRANCHES;
    // every pair of nested arms (a > b, then c even or odd; else b > c or
    // not), and both arms of `c > 100`
    let mut pairs: Vec<(bool, bool)> = args
        .iter()
        .flatten()
        .map(|a| match a[0] > a[1] {
            true => (true, a[2] & 1 == 0),
            false => (false, a[1] > a[2]),
        })
        .collect();
    pairs.sort();
    pairs.dedup();
    assert_eq!(pairs.len(), 4, "every nested arm");
    both_arms(&args, |a| a[2] > 100);
    let l = lifted("kernels::ops_branches");
    let m = lifted_if("kernels::ops_branches", &l, &args, |a| {
        k::ops_branches(a[0], a[1], a[2])
    });
    // 14 + 3 + 3 = 20 registers; 10 temporaries proved clean
    assert_eq!(shape(&m), (14, 3, 3, vec![0, 1, 2, 3], 210));
}

/// Records with `x = 0` and `x ≠ 0` (the `if` of `nlz`, `ntz` and
/// `ilog2`), and every arm of their selects.
pub(crate) const X: [[&[u32]; 3]; 2] = [
    [&[0], &[1], &[0x8000_0000]],
    [&[0x0001_2345], &[u32::MAX], &[0x0000_0f00]],
];

#[test]
fn the_suite_bit_scans_map() {
    both_arms(&X, |a| a[0] == 0);
    let rows: [(&str, Native, usize, usize); 3] = [
        ("suite::bits::nlz", |a| bits::nlz(a[0]), 9, 324),
        ("suite::bits::ntz", |a| bits::ntz(a[0]), 9, 348),
        ("suite::bits::ilog2", |a| bits::ilog2(a[0]), 10, 326),
    ];
    for (name, native, consts, slots) in rows {
        let l = recant_lift::lift(SUITE, name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let m = lifted_if(name, &l, &X, native);
        // the `if` and its mirror: 14 temporaries proved clean
        assert_eq!(shape(&m), (16, consts, 3, vec![0, 1], slots), "{name}");
    }
}

/// Records of `fix16_mul` that take both arms (`0xffff_0000` is
/// `-0x0001_0000`).
pub(crate) const FIX16: [[&[u32]; 3]; 2] = [
    [
        &[0x0001_8000, 0x0002_0000],
        &[0x7fff_0000, 0x7fff_0000],
        &[0xffff_0000, 0x0003_0000],
    ],
    [
        &[0x8000_0000, 0x8000_0000],
        &[0x0000_1234, 0x0000_5678],
        &[u32::MAX, 1],
    ],
];

/// `fix16_mul` on its argument words.
pub(crate) const FIX16_MUL: Native = |a| arith::fix16_mul(a[0] as i32, a[1] as i32) as u32;

#[test]
fn the_suite_fixed_point_multiply_maps() {
    let (args, native) = (FIX16, FIX16_MUL);
    // the overflow arm gives `FIX16_OVERFLOW` (i32::MIN), the other a product
    both_arms(&args, |a| native(a) == 0x8000_0000);
    let l = recant_lift::lift(SUITE, "suite::arith::fix16_mul").expect("lifts");
    let m = lifted_if("suite::arith::fix16_mul", &l, &args, native);
    assert_eq!(shape(&m), (16, 4, 4, vec![0, 1, 2], 331));
}

/// Records of `call_swap.rc` that take both arms of `p`'s `if`.
pub(crate) fn swap_lanes() -> Vec<Vec<Vec<u32>>> {
    vec![
        vec![vec![5, 7], vec![1, 2], vec![0, 12]],
        vec![vec![12, 0], vec![u32::MAX, 13], vec![3, 3]],
    ]
}

/// `call_swap.rc` on a store.
pub(crate) fn swap_golden(s: &[u32]) -> Vec<u32> {
    let x0 = s[0].wrapping_add(s[1]);
    let x1 = if x0 == 12 {
        s[1].wrapping_add(1)
    } else {
        s[1] ^ 2
    };
    vec![x1, x0]
}

#[test]
fn an_if_inside_a_called_procedure_maps() {
    // p: x0 += x1; if x0 == 12 then x1 += 1 else x1 ^= 2 fi x0 == 12
    let (_, m) = example("call_swap");
    let c = wf::check(&m).expect("well formed");
    let lanes = swap_lanes();
    let twelve: Vec<bool> = lanes
        .iter()
        .flatten()
        .map(|r| r[0].wrapping_add(r[1]) == 12)
        .collect();
    assert!(
        twelve.contains(&true) && twelve.contains(&false),
        "both arms"
    );
    let golden = |_: usize, _: usize, s: &[u32]| Some(swap_golden(s));
    let (m, _) = check("call_swap", &c, &[0, 1], &lanes, &golden);
    // the literals 12, 1 and 2; the condition `x0 == 12` in a temporary
    assert_eq!(shape(&m), (2, 3, 3, vec![0, 1], 26));
}
