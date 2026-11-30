//! The automatic mapper (slice 3) on every straight-line kernel the lifter
//! lifts from the operator fixtures of `recant-lift-kernels`: the
//! workload wrappers and `ops_*` of `kernels`, the `gaps` crate (the
//! `llvm.bitreverse` chains, divisions and guarded panics) and the
//! `outputs` crate (several result words). Each kernel runs on 2 lanes of
//! 3 records and is checked as `map.rs`'s `check` does it: each output
//! word bit-exact against the native Rust function, the interpreter on
//! the same store, every unsent variable at 0, a full backward run back
//! to the initial state, and no register garbage. Lane 0 starts with
//! `0x8000_0025` in every argument (above 32, so a rotation or shift
//! amount is cut by the kernel) and then all ones; the rest are random.
//! Each row also pins the measured length of one padded iteration.

use crate::map::check;
use recant_engine::map::Mapped;
use recant_lift_kernels as k;
use recant_workloads::qgemm::Lcg;

#[allow(dead_code)] // its loops are refused (`map_refuse.rs`), not run
#[path = "../../../recant-lift-kernels/src/gaps.rs"]
mod gaps;
#[path = "../../../recant-lift-kernels/src/outputs.rs"]
mod outputs;

/// The lifter's fixtures, compiled for a 32-bit target.
const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
const GAPS: &str = include_str!("../../../recant-lift-kernels/ir32/gaps.ll");
const OUTPUTS: &str = include_str!("../../../recant-lift-kernels/ir32/outputs.ll");

/// A native function on the argument words (each cut to its width): its
/// result words.
pub(crate) type Native = fn(&[u32]) -> Vec<u32>;

/// One kernel: its Rust path, its native function, and the measured
/// length of one padded iteration.
pub(crate) type Row = (&'static str, Native, usize);

/// The argument words of record `r` of lane `l` (before the cut).
fn args(g: &mut Lcg, n: usize, l: usize, r: usize) -> Vec<u32> {
    match (l, r) {
        (0, 0) => vec![0x8000_0025; n],
        (0, 1) => vec![u32::MAX; n],
        _ => (0..n).map(|_| g.next_u32()).collect(),
    }
}

/// The words of `width` bits.
fn mask(width: u32) -> u32 {
    if width >= 32 {
        u32::MAX
    } else {
        (1 << width) - 1
    }
}

/// Lift `row` from `ir`, map it on 2 lanes of 3 records (`fix` moves a
/// record's cut arguments off a native panic path), check every record
/// and the iteration length.
pub(crate) fn lifted_map(ir: &str, row: Row, fix: fn(&mut [u32])) -> Mapped {
    let (name, native, slots) = row;
    let l = recant_lift::lift(ir, name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let c = l.checked().expect("well formed");
    let n = l.inputs.len();
    let recv: Vec<usize> = (0..n).collect();
    let seed = name
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
    let mut g = Lcg(seed);
    let lanes: Vec<Vec<Vec<u32>>> = (0..2)
        .map(|li| {
            (0..3)
                .map(|r| {
                    let mut s = l.store(&args(&mut g, n, li, r));
                    s.truncate(n);
                    fix(&mut s);
                    s
                })
                .collect()
        })
        .collect();
    let golden = |_: usize, _: usize, s: &[u32]| {
        let mut w = s.to_vec();
        let out = native(&s[..n]);
        assert_eq!(out.len(), l.outputs.len(), "{name}: result words");
        for ((&i, &width), v) in l.outputs.iter().zip(&l.out_widths).zip(out) {
            w[i] = v & mask(width);
        }
        Some(w)
    };
    let (m, _) = check(name, &c, &recv, &lanes, &golden);
    assert_eq!(m.iteration.len(), slots, "{name}: iteration slots");
    m
}

/// [`lifted_map`] on every row, with no argument fix.
pub(crate) fn lifted_rows(ir: &str, rows: &[Row]) {
    for &row in rows {
        lifted_map(ir, row, |_| {});
    }
}

#[test]
fn the_lifted_kernels_map() {
    let rows: &[Row] = &[
        (
            "kernels::qr",
            |a| {
                let (w, x, y, z) = k::qr(a[0], a[1], a[2], a[3]);
                vec![w, x, y, z]
            },
            20,
        ),
        (
            "kernels::qr_a",
            |a| vec![k::qr_a(a[0], a[1], a[2], a[3])],
            24,
        ),
        (
            "kernels::qr_b",
            |a| vec![k::qr_b(a[0], a[1], a[2], a[3])],
            34,
        ),
        (
            "kernels::qr_c",
            |a| vec![k::qr_c(a[0], a[1], a[2], a[3])],
            30,
        ),
        (
            "kernels::qr_d",
            |a| vec![k::qr_d(a[0], a[1], a[2], a[3])],
            28,
        ),
        (
            "kernels::crc32_step",
            |a| vec![k::crc32_step(a[0], a[1] != 0)],
            30,
        ),
        (
            "kernels::crc32_byte",
            |a| vec![k::crc32_byte(a[0], a[1] as u8)],
            198,
        ),
        (
            "kernels::ops_sext",
            |a| vec![k::ops_sext(a[0] != 0, a[1] as u8 as i8, a[2] as i32) as u32],
            88,
        ),
        (
            "kernels::ops_minmax",
            |a| {
                vec![k::ops_minmax(
                    a[0] as u8 as i8,
                    a[1] as u8 as i8,
                    a[2] as u16,
                    a[3] as u16,
                )]
            },
            104,
        ),
        (
            "kernels::ops_compare",
            |a| vec![k::ops_compare(a[0], a[1], a[2] as i32, a[3] as i32)],
            104,
        ),
    ];
    lifted_rows(KERNELS, rows);
}

#[test]
fn the_variable_rotations_map() {
    // refused by slices 1 and 2 (a rotation by a value): five stages
    let rows: &[Row] = &[
        (
            "kernels::ops_inplace",
            |a| vec![k::ops_inplace(a[0], a[1])],
            238,
        ),
        (
            "kernels::ops_shift8",
            |a| vec![u32::from(k::ops_shift8(a[0] as u8, a[1] as u8))],
            535,
        ),
        (
            "kernels::ops_funnel",
            |a| vec![k::ops_funnel(a[0], a[1], a[2])],
            232,
        ),
        (
            "kernels::ops_signed",
            |a| vec![k::ops_signed(a[0] as i32, a[1] as i32, a[2]) as u32],
            739,
        ),
        (
            "kernels::ops_unsigned",
            |a| vec![k::ops_unsigned(a[0], a[1], a[2])],
            522,
        ),
        (
            "kernels::ops_narrow",
            |a| vec![k::ops_narrow(a[0] as u8, a[1] as u16 as i16, a[2]) as u16 as u32],
            468,
        ),
    ];
    lifted_rows(KERNELS, rows);
}

#[test]
fn the_gaps_kernels_map() {
    let rows: &[Row] = &[
        (
            "gaps::ops_abs",
            |a| vec![gaps::ops_abs(a[0] as i32, a[1] as u8 as i8) as u32],
            126,
        ),
        // three `llvm.bitreverse` chains of disjoint `|`s, split as `^`
        (
            "gaps::ops_rev",
            |a| vec![gaps::ops_rev(a[0], a[1] as u16, a[2] as u8)],
            796,
        ),
        (
            "gaps::ops_divide8",
            |a| vec![u32::from(gaps::ops_divide8(a[0] as u8, a[1] as u8))],
            764,
        ),
    ];
    lifted_rows(GAPS, rows);
}

#[test]
fn the_guarded_panics_map_off_the_panic_path() {
    // the stated precondition: `b ≠ 0`, and `b ≤ a`
    let div: Row = (
        "gaps::panic_divide",
        |a| vec![u32::from(gaps::panic_divide(a[0] as u8, a[1] as u8))],
        370,
    );
    lifted_map(GAPS, div, |s| s[1] = s[1].max(1));
    let guard: Row = (
        "gaps::panic_guard",
        |a| vec![u32::from(gaps::panic_guard(a[0] as u8, a[1] as u8))],
        10,
    );
    lifted_map(GAPS, guard, |s| {
        if s[1] > s[0] {
            s.swap(0, 1);
        }
    });
}

#[test]
fn the_several_word_kernels_map() {
    let rows: &[Row] = &[
        (
            "outputs::swap_add",
            |a| {
                let (x, y) = outputs::swap_add(a[0], a[1]);
                vec![x, y]
            },
            6,
        ),
        (
            "outputs::drop_bits",
            |a| {
                let (x, y) = outputs::drop_bits(a[0], a[1]);
                vec![x, y]
            },
            10,
        ),
        (
            "outputs::three_to_two",
            |a| {
                let (x, y) = outputs::three_to_two(a[0], a[1], a[2]);
                vec![x, y]
            },
            14,
        ),
        (
            "outputs::twice",
            |a| {
                let (x, y, z) = outputs::twice(a[0], a[1], a[2]);
                vec![x, y, z]
            },
            14,
        ),
    ];
    lifted_rows(OUTPUTS, rows);
}
