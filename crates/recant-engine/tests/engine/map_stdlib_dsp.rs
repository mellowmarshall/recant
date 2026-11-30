//! The automatic mapper (slice 12, issue #956) on the native Stdlib v0
//! `.rc` kernels `scoped/{iir_biquad_q14,bitonic8,signed,chacha20_block,
//! q16_sat}.rc`, and on the `call P; S; uncall P` brackets they are built
//! from. Every kernel runs on 2 lanes of records that carry each of its
//! `// run:` lines (the rest are random), bit-exact against the stated
//! result and `recant_mir::interp`; every register is back at its
//! configured value with empty latches after each record, and a full
//! backward run gives back the initial state. Each kernel runs on one PE
//! and on `K = 2`; `iir_biquad_q14` (26 cells) and `chacha20_block` (29
//! variables) pass the 31 registers of one PE, so their one-PE mapping is
//! the pinned `Registers` refusal and `map_mem` takes `K = 2`.
//!
//! A bracket keeps its uncomputed cells clean only when `S` writes no cell
//! that `P` reads or writes and the `uncall` runs the same specialized
//! procedure: each near miss below (a write to a cell of `P` in `S`,
//! directly, by swap, inside an `if` arm or through a callee; an `uncall`
//! of another procedure or with other arguments; a second `call`) is
//! refused with `Assert`, and the interpreter stops it with `SAssert`.

use crate::map::example;
use crate::map_fft::check_each_record;
use crate::map_loop::parse_rc;
use crate::map_mem::{check_one_and_two_mem, verify_mem};
use recant_engine::counters::Activity;
use recant_engine::map::{MapError, Mapped, map_mem, map_mem_on};
use recant_mir::interp::{self, Stop};
use recant_mir::ir::Dir;
use recant_mir::wf::{self, Checked};
use recant_syntax::runs::{Outcome, runs};
use recant_workloads::qgemm::Lcg;

const FUEL: u32 = 64;
const BUDGET: u32 = 1 << 12;

/// A kernel: its example, promoted memory words and received flat cells.
struct Kernel {
    name: &'static str,
    msize: usize,
    recv: Vec<usize>,
}

/// `(per-site regs, slots, cycles, link words)` of a mapping.
type Shape = (Vec<(usize, usize, usize)>, usize, u64, u64);

fn shape(m: &Mapped, a: &Activity) -> Shape {
    (
        m.regs.clone(),
        m.iteration.len(),
        m.plan.config.cycles(),
        a.link_words,
    )
}

/// The `Ok` run lines of `src` as (start, end) flat stores.
fn ok_runs(src: &str) -> Vec<(Vec<u32>, Vec<u32>)> {
    runs(src)
        .expect("run lines")
        .into_iter()
        .filter_map(|r| match r.want {
            Outcome::Ok(end) => Some((r.start, end)),
            Outcome::Stop(_) => None,
        })
        .collect()
}

/// 2 lanes of `per` records: every `Ok` run line in order (each one's
/// cells outside `recv` start at 0), then records of `fill`.
fn lanes(
    table: &[(Vec<u32>, Vec<u32>)],
    recv: &[usize],
    per: usize,
    fill: &mut dyn FnMut() -> u32,
) -> Vec<Vec<Vec<u32>>> {
    let mut recs: Vec<Vec<u32>> = table
        .iter()
        .map(|(start, _)| {
            let out = start.iter().enumerate().filter(|(i, _)| !recv.contains(i));
            assert!(out.clone().all(|(_, &w)| w == 0), "a clean unreceived cell");
            recv.iter().map(|&i| start[i]).collect()
        })
        .collect();
    assert!(recs.len() <= 2 * per, "every run line fits");
    while recs.len() < 2 * per {
        recs.push(recv.iter().map(|_| fill()).collect());
    }
    recs.chunks(per).map(<[_]>::to_vec).collect()
}

/// Map `k` on one PE (or its pinned one-PE refusal) and on `K = 2`, check
/// both bit-exact with clean records and a full backward run, and return
/// their shapes (`None` for a refused one-PE mapping).
fn check_kernel(
    k: &Kernel,
    per: usize,
    fill: &mut dyn FnMut() -> u32,
    one_pe: Option<MapError>,
) -> (Option<Shape>, Shape) {
    let (src, m) = example(k.name);
    let c = wf::check(&m).expect("wf");
    let table = ok_runs(&src);
    let lanes = lanes(&table, &k.recv, per, fill);
    let mut hits = 0;
    let golden = |s: &[u32]| {
        let end = table.iter().find(|(start, _)| start == s).map(|(_, e)| e);
        end.cloned()
    };
    for start in lanes.iter().flatten().map(|rec| flat(&c, k, rec)) {
        hits += usize::from(golden(&start).is_some());
    }
    assert_eq!(hits, table.len(), "{}: every run line runs", k.name);
    let (one, two) = match one_pe {
        None => {
            let ((m1, a1), (m2, a2)) =
                check_one_and_two_mem(k.name, &c, k.msize, &k.recv, &lanes, &golden);
            check_each_record(k.name, &m1);
            check_each_record(k.name, &m2);
            (Some(shape(&m1, &a1)), shape(&m2, &a2))
        }
        Some(refusal) => {
            let one = map_mem_on(&c, k.msize, &k.recv, &lanes, 1).map(|m| m.sent);
            assert_eq!(one, Err(refusal), "{}: one PE", k.name);
            let auto = map_mem(&c, k.msize, &k.recv, &lanes).expect("map_mem");
            let m2 = map_mem_on(&c, k.msize, &k.recv, &lanes, 2).expect("K = 2");
            assert_eq!(
                auto.plan.config, m2.plan.config,
                "{}: map_mem == K = 2",
                k.name
            );
            let (m2, a2, _) = verify_mem(k.name, &c, k.msize, &k.recv, &lanes, &golden, m2);
            check_each_record(k.name, &m2);
            (None, shape(&m2, &a2))
        }
    };
    (one, two)
}

/// The flat start store of a record of `k`.
fn flat(c: &Checked, k: &Kernel, rec: &[u32]) -> Vec<u32> {
    let mut s = vec![0; c.module().vars.len() + k.msize];
    k.recv.iter().zip(rec).for_each(|(&i, &w)| s[i] = w);
    s
}

/// A sign-extended i16.
fn i16_word(g: &mut Lcg) -> u32 {
    i32::from(g.next_i16()) as u32
}

/// `scoped/iir_biquad_q14.rc`: the filter `c` (flat cells 0..5), `xs[0..6]`
/// and the section state `ys[0..2]` (cells 14..22) are received; the
/// outputs `ys[2..6]` (cells 22..26) start at 0 and the slots stay in the PE.
fn iir() -> Kernel {
    Kernel {
        name: "scoped/iir_biquad_q14",
        msize: 12,
        recv: (0..5).chain(14..22).collect(),
    }
}

#[test]
fn iir_biquad_q14_maps_bit_exact_on_two_pes() {
    let k = iir();
    let mut g = Lcg(956);
    let refusal = MapError::Registers {
        vars: 26,
        consts: 7,
        temps: 4,
    };
    let (_, two) = check_kernel(&k, 3, &mut || i16_word(&mut g), Some(refusal));
    assert_eq!(two, (vec![(13, 5, 3), (13, 2, 5)], 1604, 4812, 672));
}

#[test]
fn bitonic8_maps_bit_exact_on_one_and_two_pes() {
    let k = Kernel {
        name: "scoped/bitonic8",
        msize: 0,
        recv: (0..8).collect(),
    };
    let mut g = Lcg(8);
    let (one, two) = check_kernel(&k, 3, &mut || g.next_u32(), None);
    assert_eq!(one, Some((vec![(9, 2, 2)], 329, 987, 0)));
    assert_eq!(two, (vec![(5, 0, 2), (4, 2, 4)], 501, 1503, 660));
}

#[test]
fn signed_maps_bit_exact_on_one_and_two_pes() {
    let k = Kernel {
        name: "scoped/signed",
        msize: 0,
        recv: vec![0, 1],
    };
    let mut g = Lcg(938);
    let (one, two) = check_kernel(&k, 3, &mut || g.next_u32(), None);
    assert_eq!(one, Some((vec![(9, 4, 3)], 142, 426, 0)));
    assert_eq!(two, (vec![(5, 2, 3), (4, 4, 5)], 158, 474, 60));
}

#[test]
fn chacha20_block_maps_bit_exact_on_two_pes() {
    let k = Kernel {
        name: "scoped/chacha20_block",
        msize: 0,
        recv: (0..12).collect(),
    };
    let mut g = Lcg(8439);
    let refusal = MapError::Registers {
        vars: 29,
        consts: 6,
        temps: 0,
    };
    let (_, two) = check_kernel(&k, 3, &mut || g.next_u32(), Some(refusal));
    assert_eq!(two, (vec![(15, 3, 1), (14, 3, 1)], 512, 5880, 3168));
}

#[test]
fn q16_sat_maps_bit_exact_on_one_and_two_pes() {
    let k = Kernel {
        name: "scoped/q16_sat",
        msize: 0,
        recv: vec![0, 1],
    };
    let mut g = Lcg(16);
    let (one, two) = check_kernel(&k, 4, &mut || g.next_u32(), None);
    assert_eq!(one, Some((vec![(11, 5, 5)], 894, 3576, 0)));
    assert_eq!(two, (vec![(6, 1, 4), (5, 5, 7)], 973, 3892, 352));
}

/// The bracket of `biquad_q14` in `scoped/iir_biquad_q14.rc`: `S` (the
/// saturating `if`) reads the accumulator that `call accumulate` leaves and
/// writes only `y`; `accumulate` itself nests five `acc_mac` brackets.
const IIR_S: &str = "      fi (hi == 0) & (lo < IN_RANGE);\n";
const IIR_UNCALL: &str = "      uncall accumulate(f, x0, x1, x2, y1, y2, lo, hi)\n";

/// Map `src` (a mutation of `kernel`'s source) on one PE and on `K = 2`,
/// expecting `Assert` in `proc` on both, and run it in the interpreter
/// from `kernel`'s first run line, expecting `SAssert`.
fn refused(kernel: &Kernel, what: &str, src: &str, proc: &str) {
    let (orig, _) = example(kernel.name);
    assert_ne!(src, orig, "{what}: the mutation applies");
    let m = parse_rc(src);
    let c = wf::check(&m).expect("wf");
    let start = &ok_runs(&orig)[0].0;
    let rec: Vec<u32> = kernel.recv.iter().map(|&i| start[i]).collect();
    let lanes = [vec![rec]];
    let want = Err(MapError::Assert { proc: proc.into() });
    for k in [1, 2] {
        let got = map_mem_on(&c, kernel.msize, &kernel.recv, &lanes, k).map(|m| m.sent);
        assert_eq!(got, want, "{what}: K = {k}");
    }
    let ran = interp::run(&c, Dir::Forward, FUEL, BUDGET, start);
    assert_eq!(ran, Err(Stop::Assert), "{what}: the interpreter stops");
}

/// The specialized name of `biquad_q14` in `main`.
const BIQUAD: &str = "biquad_q14__c_xn_xn1_xn2_yn1_yn2_yn";

#[test]
fn a_bracket_whose_middle_writes_a_cell_of_the_callee_is_refused() {
    let k = iir();
    let (src, _) = example(k.name);
    let insert = |line: &str| src.replace(IIR_S, &format!("{IIR_S}      {line};\n"));
    refused(&k, "lo written", &insert("lo += 1"), BIQUAD);
    refused(&k, "hi written", &insert("hi ^= 1"), BIQUAD);
    refused(&k, "read cell x0 written", &insert("x0 += 1"), BIQUAD);
    refused(&k, "hi swapped with y", &insert("hi <=> y"), BIQUAD);
    refused(
        &k,
        "lo written by a callee",
        &insert("call acc_mac(lo, hi, f.b0, x0)"),
        BIQUAD,
    );
    let arm = "        y += (lo >> Q14) - Q15_MID\n";
    refused(
        &k,
        "read cell x0 written in an arm",
        &src.replace(arm, &format!("{}; x0 += 1\n", arm.trim_end())),
        BIQUAD,
    );
}

#[test]
fn a_bracket_closed_by_another_procedure_or_arguments_is_refused() {
    let k = iir();
    let (src, _) = example(k.name);
    let close = |line: &str| src.replace(IIR_UNCALL, &format!("      {line}\n"));
    refused(
        &k,
        "uncall of another procedure",
        &close("uncall acc_mac(lo, hi, f.b0, x0)"),
        BIQUAD,
    );
    refused(
        &k,
        "uncall with other arguments",
        &close("uncall accumulate(f, x1, x0, x2, y1, y2, lo, hi)"),
        BIQUAD,
    );
    refused(
        &k,
        "a second call",
        &close("call accumulate(f, x0, x1, x2, y1, y2, lo, hi)"),
        BIQUAD,
    );
}

#[test]
fn q16_mul_bracket_whose_middle_writes_hi_is_refused() {
    let k = Kernel {
        name: "scoped/q16_sat",
        msize: 0,
        recv: vec![0, 1],
    };
    let (src, _) = example(k.name);
    let s = "      fi r.ovf;\n      uncall mulhi_s(a, b, hi)\n";
    let mutated = src.replace(
        s,
        "      fi r.ovf;\n      hi += 1;\n      uncall mulhi_s(a, b, hi)\n",
    );
    refused(&k, "hi written", &mutated, "q16_mul__x_y_prod");
}
