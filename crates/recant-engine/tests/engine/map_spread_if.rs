//! The automatic mapper (slice 6) on real programs with structured
//! `if`s and calls, forced onto clusters of `K = 2, 3, 4` PEs per lane
//! (`map_on`): the lifted `kernels::ops_branches` (nested `if`s, every
//! pair of nested arms), `suite::bits::{nlz, ntz, ilog2}` and
//! `suite::arith::fix16_mul` (an `if` and its mirror), `dot_product.rc`
//! (a call and an `uncall`), `linear_layer.rc` (two calls),
//! `call_swap.rc` (an `if` in a called procedure; at `K = 3` and `4` the
//! trailing sites home no variable) and `spill_call.rc` (30 variables, a
//! nested call and a swap across sites in a callee). Each is checked as
//! `map_spread.rs`'s `forced` does it: the one-PE outputs and sent
//! variables, every output word bit-exact against the native function
//! and the R-MIR interpreter, every unsent variable at 0, a full backward
//! run back to the initial state, no register garbage, words on the mesh
//! links and every link latch empty after the run. Each pins its
//! per-site registers, slots and link words.

use crate::map::{example, lifted, records};
use crate::map_if::{BRANCHES, FIX16, FIX16_MUL, X, swap_golden, swap_lanes};
use crate::map_spread::{Native, Regs, SUITE, forced, one_out};
use recant_engine::map::map_on;
use recant_lift::Lifted;
use recant_lift_kernels as k;
use recant_lift_suite::bits;
use recant_mir::ir::Module;
use recant_mir::wf::{self, Checked};
use recant_workloads::qgemm::Lcg;

/// One forced `K`: the per-site registers, slots and forward link words.
type Row = (usize, Regs, usize, u64);

/// Every forced `K` of a program.
type Rows = [Row];

/// Map `c` on each `K` of `rows` and check it against its one-PE mapping.
fn sweep(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Vec<u32>,
    rows: &Rows,
) {
    for (k, regs, slots, links) in rows.iter().cloned() {
        forced(name, c, recv, lanes, golden, k, (regs, slots, links));
    }
}

/// The records of the lifted kernel `l` for `args` (cut to the inputs'
/// widths), inputs received.
fn lanes_of(l: &Lifted, args: &[[&[u32]; 3]; 2]) -> Vec<Vec<Vec<u32>>> {
    let n = l.inputs.len();
    let rec = |a: &&[u32]| l.store(a)[..n].to_vec();
    args.iter()
        .map(|lane| lane.iter().map(rec).collect())
        .collect()
}

/// Sweep the one-output lifted kernel `l` on `args`.
fn lifted_sweep(name: &str, l: &Lifted, args: &[[&[u32]; 3]; 2], native: Native, rows: &Rows) {
    let c = l.checked().expect("well formed");
    let recv: Vec<usize> = (0..l.inputs.len()).collect();
    let lanes = lanes_of(l, args);
    sweep(name, &c, &recv, &lanes, &one_out(l, native), rows);
}

/// An example, and every variable received on 2 lanes of 3 random
/// records.
fn example_lanes(name: &str, seed: u32) -> (Module, Vec<usize>, Vec<Vec<Vec<u32>>>) {
    let (_, m) = example(name);
    let recv: Vec<usize> = (0..m.vars.len()).collect();
    let lanes = records(&mut Lcg(seed), &[], &recv, 2, 3);
    (m, recv, lanes)
}

#[test]
fn nested_ifs_map_on_clusters() {
    let l = lifted("kernels::ops_branches");
    let native: Native = |a| k::ops_branches(a[0], a[1], a[2]);
    let rows = [
        (2, vec![(7, 1, 3), (7, 3, 5)], 363, 492),
        (3, vec![(5, 0, 1), (5, 1, 5), (4, 3, 5)], 470, 996),
        (
            4,
            vec![(4, 0, 1), (4, 1, 4), (4, 1, 5), (2, 2, 4)],
            425,
            960,
        ),
    ];
    lifted_sweep("kernels::ops_branches", &l, &BRANCHES, native, &rows);
}

#[test]
fn the_suite_bit_scans_map_on_clusters() {
    let rows: [(&str, Native, [Row; 3]); 3] = [
        ("suite::bits::nlz", |a| bits::nlz(a[0]), {
            [
                (2, vec![(8, 4, 3), (8, 5, 5)], 434, 336),
                (3, vec![(6, 3, 3), (6, 4, 5), (4, 2, 5)], 506, 576),
                (
                    4,
                    vec![(4, 2, 2), (4, 3, 4), (4, 3, 5), (4, 2, 5)],
                    622,
                    936,
                ),
            ]
        }),
        ("suite::bits::ntz", |a| bits::ntz(a[0]), {
            [
                (2, vec![(8, 4, 3), (8, 6, 5)], 458, 336),
                (3, vec![(6, 3, 3), (6, 5, 5), (4, 3, 5)], 530, 576),
                (
                    4,
                    vec![(4, 2, 2), (4, 3, 4), (4, 4, 5), (4, 3, 5)],
                    646,
                    936,
                ),
            ]
        }),
        ("suite::bits::ilog2", |a| bits::ilog2(a[0]), {
            [
                (2, vec![(8, 4, 3), (8, 6, 5)], 444, 360),
                (3, vec![(6, 3, 3), (6, 4, 5), (4, 3, 5)], 524, 624),
                (
                    4,
                    vec![(4, 2, 2), (4, 3, 4), (4, 3, 5), (4, 3, 5)],
                    648,
                    1008,
                ),
            ]
        }),
    ];
    for (name, native, rows) in rows {
        let l = recant_lift::lift(SUITE, name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        lifted_sweep(name, &l, &X, native, &rows);
    }
}

#[test]
fn the_suite_fixed_point_multiply_maps_on_clusters() {
    let l = recant_lift::lift(SUITE, "suite::arith::fix16_mul").expect("lifts");
    let rows = [
        (2, vec![(8, 1, 2), (8, 3, 6)], 380, 156),
        (3, vec![(6, 1, 2), (6, 2, 5), (4, 3, 7)], 464, 408),
        (
            4,
            vec![(4, 0, 2), (4, 1, 3), (4, 1, 6), (4, 3, 7)],
            490,
            516,
        ),
    ];
    lifted_sweep("suite::arith::fix16_mul", &l, &FIX16, FIX16_MUL, &rows);
}

/// `dot_product.rc` on a store: `x7 ^= x6 + x0·x3 + x1·x4 + x2·x5`.
fn dot_golden(s: &[u32]) -> Vec<u32> {
    let mut w = s.to_vec();
    let dot = (0..3).fold(s[6], |a, i| a.wrapping_add(s[i].wrapping_mul(s[i + 3])));
    w[7] ^= dot;
    w
}

#[test]
fn an_uncall_maps_on_clusters() {
    let (m, recv, lanes) = example_lanes("dot_product", 4);
    let c = wf::check(&m).expect("well formed");
    // one PE: 8 + 0 + 0 registers, 33 slots; `uncall dot` inverts the
    // callee's events, its moves included
    let rows = [
        (2, vec![(4, 0, 0), (4, 0, 2)], 46, 96),
        (3, vec![(3, 0, 0), (3, 0, 1), (2, 0, 2)], 84, 216),
        (4, vec![(2, 0, 0), (2, 0, 1), (2, 0, 1), (2, 0, 2)], 96, 288),
    ];
    sweep("dot_product", &c, &recv, &lanes, &dot_golden, &rows);
}

/// `linear_layer.rc` on a store: Serpent's linear transformation, the
/// exclusive-or swap, then `x0 = rotl(x0 ^ x1 ^ 5, 7)`.
fn linear_golden(s: &[u32]) -> Vec<u32> {
    let [mut a, mut b, mut c, mut d] = [s[0], s[1], s[2], s[3]];
    a = a.rotate_left(13);
    c = c.rotate_left(3);
    b ^= a ^ c;
    d ^= c ^ (a << 3);
    b = b.rotate_left(1);
    d = d.rotate_left(7);
    a ^= b ^ d;
    c ^= d ^ (b << 7);
    a = a.rotate_left(5);
    c = c.rotate_left(22);
    std::mem::swap(&mut a, &mut b);
    vec![(a ^ b ^ 5).rotate_left(7), b, c, d]
}

#[test]
fn calls_map_on_clusters() {
    let (m, recv, lanes) = example_lanes("linear_layer", 5);
    let c = wf::check(&m).expect("well formed");
    // one PE: 4 + 1 + 0 registers, 28 slots; at K = 3 site 2 homes none
    let rows = [
        (2, vec![(2, 1, 1), (2, 0, 1)], 36, 48),
        (3, vec![(2, 1, 1), (2, 0, 1), (0, 0, 0)], 36, 48),
        (4, vec![(1, 1, 2), (1, 0, 2), (1, 0, 2), (1, 0, 2)], 65, 192),
    ];
    sweep("linear_layer", &c, &recv, &lanes, &linear_golden, &rows);
}

#[test]
fn an_if_in_a_callee_maps_on_clusters_with_empty_sites() {
    let (_, m) = example("call_swap");
    let c = wf::check(&m).expect("well formed");
    // one PE: 2 + 3 + 3 registers, 26 slots. With 2 variables, sites 2
    // and 3 home none: they run only `NOP`s, and the slots stay 38
    let rows = [
        (2, vec![(1, 2, 2), (1, 2, 3)], 38, 48),
        (3, vec![(1, 2, 2), (1, 2, 3), (0, 0, 0)], 38, 48),
        (4, vec![(1, 2, 2), (1, 2, 3), (0, 0, 0), (0, 0, 0)], 38, 48),
    ];
    sweep("call_swap", &c, &[0, 1], &swap_lanes(), &swap_golden, &rows);
}

/// `spill_call.rc` on a store: `v28 <=> v0; v29 += v28 ^ v27;
/// v27 += v1; v22 ^= v29 + v2`.
fn spill_golden(s: &[u32]) -> Vec<u32> {
    let mut w = s.to_vec();
    w.swap(28, 0);
    w[29] = w[29].wrapping_add(w[28] ^ w[27]);
    w[27] = w[27].wrapping_add(w[1]);
    w[22] ^= w[29].wrapping_add(w[2]);
    w
}

#[test]
fn a_nested_call_with_a_swap_across_sites_maps_on_clusters() {
    let (m, recv, lanes) = example_lanes("spill_call", 9);
    let c = wf::check(&m).expect("well formed");
    // one PE: 30 variables + 0 constants + 1 temporary = 31 registers, the
    // whole file; 30 RECVs and 30 SENDs on one port make 72 slots
    let one = map_on(&c, &recv, &lanes, 1).expect("fits one PE");
    assert_eq!(
        (one.regs.clone(), one.iteration.len()),
        (vec![(30, 0, 1)], 72)
    );
    // v28 (site 1 at K = 2) swaps with v0 (site 0) inside `step`; each site
    // streams its own variables, so a cluster is shorter than one PE
    let rows = [
        (2, vec![(15, 0, 0), (15, 0, 2)], 52, 36),
        (3, vec![(10, 0, 0), (10, 0, 1), (10, 0, 2)], 51, 72),
        (4, vec![(8, 0, 0), (8, 0, 1), (8, 0, 3), (6, 0, 1)], 55, 108),
    ];
    sweep("spill_call", &c, &recv, &lanes, &spill_golden, &rows);
}
