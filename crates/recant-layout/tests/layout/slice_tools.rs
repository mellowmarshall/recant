//! The slices on the real tools: the 8-level buffer slices of issues
//! #1003 (1 bit row, 192 FETs) and #1009 (4 bit rows, 768 FETs), and the
//! one-gate kernels of `recant-netlist`, each from its chain's text form
//! `kernels/<name>.chain` (its bit 0 alone, one cell, first): the AND
//! kernel of #1013 (`d ^= a & b`, 4 AND stage cells, 184 FETs), and the
//! XOR and mux kernels of #1055 (`d ^= a ^ b` and `d ^= (s & a) | (~s &
//! b)`, 4 stage cells of 96 FETs each), and the two-level Toffoli kernel
//! of #1083 (`c ^= a & b`: an AND then a flipped XOR a row, 142 FETs a
//! row), and the kernels of #1086 whose bit rows share signals on M5
//! channels: the broadcast-select mux (`d ^= s_0 ? a : b`, 4 mux stage
//! cells on one select, 384 FETs, 4 trunks) and the rotated Toffoli (`c
//! ^= rotl4(a & b, 1)`: each row's AND into the next row's XOR, 568 FETs,
//! 8 trunks), and the reversible ripple-carry adders of #1089 placed whole
//! (`b += a`, its forward sum and Bennett reverse: buffers, ANDs, XORs
//! and at 4 bits muxes mixed in irregular levels): KLayout 0.30.13 DRC (the ORFS ASAP7
//! deck: no violation at all, the tap columns meeting `ACTIVE.LUP.1`) and
//! flat LVS on the power-clock grid, the grid's Elmore check, both mutants
//! (two phase taps swapped: LVS fails; the grid's R dropped: the Elmore
//! check fails on every grid net; on a slice with M5 channels, the
//! channels dropped: LVS fails), and the three 10 MHz ngspice runs
//! (bare, #17-wired, post-layout) at the `stage2-10MHz` pick.

use std::path::PathBuf;

use recant_layout::klayout::Tools;
use recant_layout::ladder;
use recant_layout::rules::Rules;
use recant_layout::slice::{self, LEVELS, Slice};
use recant_layout::slice_deck::grid_nets;
use recant_layout::{gds, grid, slice_report, slice_stage, template::Stack};
use recant_spice::asap7::{self, Flavor};
use recant_spice::lal2_chain::{Chain, Kind, Op, polarity};
use recant_spice::lal2_chain_text;

/// The data through the chain, wave −1 first: both values, repeats and
/// changes.
const BITS: [bool; 7] = [true, false, true, true, false, false, true];

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("recant-slice-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

const AND4: &str = include_str!("../../../recant-netlist/kernels/and4.chain");
const XOR4: &str = include_str!("../../../recant-netlist/kernels/xor4.chain");
const MUX4: &str = include_str!("../../../recant-netlist/kernels/mux4.chain");
const TOFFOLI4: &str = include_str!("../../../recant-netlist/kernels/toffoli4.chain");
const BCAST_MUX4: &str = include_str!("../../../recant-netlist/kernels/bcast_mux4.chain");
const ROT_TOFFOLI4: &str = include_str!("../../../recant-netlist/kernels/rot_toffoli4.chain");
const ADDER2: &str = include_str!("../../../recant-netlist/kernels/adder2.chain");
const ADDER4: &str = include_str!("../../../recant-netlist/kernels/adder4.chain");
const BUTTERFLY4: &str = include_str!("../../../recant-netlist/kernels/butterfly4.chain");
const BUTTERFLY4_J: &str = include_str!("../../../recant-netlist/kernels/butterfly4_j.chain");

/// A kernel's chain (its text form `text`) with the stages of its first
/// `bits` bit rows and the drivers they read.
fn kernel(text: &str, bits: usize) -> Chain {
    let mut c = lal2_chain_text::parse(text).expect("chain");
    let rows = slice_stage::stages(&c).expect("rows");
    let stages: Vec<_> = (c.signals.iter())
        .filter(|s| rows.iter().any(|x| x.name == s.name && x.bit < bits))
        .cloned()
        .collect();
    let read = |n: &str| {
        stages.iter().any(|s| match &s.kind {
            Kind::Stage { fwd, rev, .. } => fwd.iter().chain(rev).any(|x| x == n),
            _ => false,
        })
    };
    c.signals
        .retain(|s| stages.contains(s) || (s.kind == Kind::Driven && read(&s.name)));
    assert_eq!(c.check(), Ok(()));
    c
}

/// The whole flow of the `bits`-row buffer slice, both mutants on its top
/// row.
fn slice_flow(bits: usize) {
    let chain = slice::chain(bits, &BITS);
    flow(
        &format!("flow{bits}"),
        &chain,
        (192 * bits, 16, 0),
        (bits - 1) * LEVELS,
    );
}

/// The whole flow of `chain` placed: `fets` FETs on `grid` grid nets and
/// `trunks` M5 channels, mutant 1 on cell `swap`.
fn flow(
    name: &str,
    chain: &Chain,
    (fets, grid, trunks): (usize, usize, usize),
    swap: usize,
) -> Slice {
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t).expect("tools");
    let r = Rules::asap7();
    let s = Slice::new(&r, chain, Flavor::Sram).expect("slice");
    assert_eq!(s.grid.trunks.len(), trunks, "{name}: M5 channels");
    for (op, cell) in &s.cols.cells {
        if matches!(op, Op::Xor | Op::Mux) {
            assert_eq!((cell.stack, cell.rows), (Stack::Dual, 4), "{op:?}");
            assert!(cell.layout.width <= 50 * r.cpp, "{op:?}: exceeds 50 CPP");
        }
    }
    let w: Vec<i64> = (s.cols.x.windows(2))
        .map(|x| (x[1] - x[0]) / r.cpp)
        .collect();
    let rows = s.cols.cells[0].1.rows;
    let layout = s.layout(&r);
    let lo = layout.rects.iter().map(|(_, x)| x.x0).min().unwrap();
    let hi = layout.rects.iter().map(|(_, x)| x.x1).max().unwrap();
    eprintln!(
        "{name}: {} cells in columns of {w:?} CPP, {} bit rows x {rows} site rows, {:.6} µm column width, {:.6} µm GDS width, {} trunks, {} ports",
        s.stages.len(),
        s.bits,
        r.dbu.nm(s.cols.width()) * 1e-3,
        r.dbu.nm(hi - lo) * 1e-3,
        s.grid.trunks.len(),
        s.schematic.ports.len()
    );
    let d = dir(name);
    let rep = slice_report::run(&tools, &t, chain, &s, &d).expect("flow");
    eprintln!("{}", rep.text());
    let grid_c = rep.grid.iter().map(|g| g.2).sum::<f64>() * 1e15;
    eprintln!("grid total: {grid_c:.9} fF");
    // DRC: the ORFS deck finds nothing, latch-up included
    assert!(rep.drc.is_empty(), "DRC {:?}", rep.drc);
    // LVS: every FET, and every grid net and stage wire by name
    assert!(
        rep.lvs && rep.fets == fets,
        "LVS {} with {} FETs, not {fets}",
        rep.lvs,
        rep.fets
    );
    assert_eq!(rep.missing, Vec::<String>::new());
    assert_eq!(rep.grid.len(), grid);
    assert!(rep.grid.iter().all(|g| g.3 > 0.0 && g.4 > g.3));
    assert_eq!(rep.verdict(), Ok(()));

    // mutant 1: the top row's first cell's φ0 and φ1 taps swapped: LVS
    // fails
    let mut m = s.clone();
    m.grid = s.grid.swapped(swap, "ph0", "ph1").expect("swap");
    let md = dir(&format!("swap-{name}"));
    let (g, sp) = (md.join("swap.gds"), md.join("swap.sp"));
    std::fs::write(&g, gds::write(&m.layout(&r), r.dbu)).expect("gds");
    std::fs::write(&sp, m.schematic.spice(&r)).expect("sp");
    let matched = tools.lvs_match(&g, &sp, &[], &md).expect("lvs run");
    assert!(!matched, "LVS matched a slice with two phase taps swapped");

    // mutant 3: the M5 channels dropped (each row's M4 alone, still
    // labelled): LVS fails
    if !s.grid.trunks.is_empty() {
        let mut m = s.clone();
        m.grid.trunks.clear();
        let (g, sp) = (md.join("open.gds"), md.join("open.sp"));
        std::fs::write(&g, gds::write(&m.layout(&r), r.dbu)).expect("gds");
        std::fs::write(&sp, m.schematic.spice(&r)).expect("sp");
        let matched = tools.lvs_match(&g, &sp, &[], &md).expect("lvs run");
        assert!(!matched, "LVS matched a slice without its M5 channels");
    }

    // mutant 2: the grid's netlist with its R dropped fails the Elmore
    // check on every grid net
    for net in grid_nets(&s).keys() {
        let l = ladder::ladder(&r, &s.grid, net).expect("ladder");
        assert_eq!(l.taps.len(), grid_nets(&s)[net].len(), "{net}");
        let text = l.netlist();
        assert!(l.check(&text).is_ok(), "{net}");
        let zero: String = (text.lines())
            .map(|x| {
                let w: Vec<&str> = x.split(' ').collect();
                match x.starts_with("Rgrid_") {
                    true => format!("{} {} {} 0\n", w[0], w[1], w[2]),
                    false => format!("{x}\n"),
                }
            })
            .collect();
        assert!(
            l.check(&zero).is_err(),
            "{net}: R = 0 passed the Elmore check"
        );
    }
    for p in [d, md] {
        std::fs::remove_dir_all(&p).expect("clean up");
    }
    s
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn slice_is_clean_and_matches_at_10_mhz() {
    slice_flow(1);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn four_bit_slice_is_clean_and_matches_at_10_mhz() {
    slice_flow(4);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn and_stage_cell_is_clean_and_matches_at_10_mhz() {
    flow("and1", &kernel(AND4, 1), (46, 6, 0), 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn and_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("and4", &kernel(AND4, 4), (4 * 46, 6, 0), 3);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn xor_stage_cell_is_clean_and_matches_at_10_mhz() {
    flow("xor1", &kernel(XOR4, 1), (96, 6, 0), 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn xor_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("xor4", &kernel(XOR4, 4), (4 * 96, 6, 0), 3);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn mux_stage_cell_is_clean_and_matches_at_10_mhz() {
    flow("mux1", &kernel(MUX4, 1), (96, 6, 0), 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn mux_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("mux4", &kernel(MUX4, 4), (4 * 96, 6, 0), 3);
}

/// The Toffoli kernel's first `bits` rows, each row's XOR `c ^ (a & b)`
/// in every wave and every bit seeing all 8 `(a, b, c)` over the run (the
/// waveform the runs track, `used` ≤ 1).
fn toffoli(bits: usize) -> Chain {
    let c = kernel(TOFFOLI4, bits);
    let v = |n: &str| c.get(n).expect("signal").values.clone();
    let rows = slice_stage::stages(&c).expect("rows");
    for st in rows.iter().filter(|s| s.level == 2) {
        let and = &rows[rows.iter().position(|x| x.name == st.name).expect("row") - 1];
        let (a, b) = (v(&and.fwd[0]), v(&and.fwd[1]));
        let cin = st.fwd.iter().find(|f| **f != and.name).expect("c");
        let (cv, out) = (v(cin), v(&st.name));
        let mut seen = Vec::new();
        for w in 0..out.len() {
            let [a, b, cv, out] = [a[w], b[w], cv[w], out[w]].map(|x| x.expect("value"));
            assert_eq!(out, cv ^ (a && b), "{} wave {w}", st.name);
            seen.push((a, b, cv));
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 8, "{}", st.name);
    }
    c
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn toffoli_row_is_clean_and_matches_at_10_mhz() {
    flow("toffoli1", &toffoli(1), (46 + 96, 10, 0), 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn toffoli_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("toffoli4", &toffoli(4), (4 * (46 + 96), 10, 0), 3 * 2);
}

/// The values of `c`'s signal `n`, every wave.
fn values(c: &Chain, n: &str) -> Vec<bool> {
    let v = &c.get(n).expect("signal").values;
    v.iter().map(|x| x.expect("value")).collect()
}

/// Every stage of level `level` of `c`'s rows, its output against
/// `want` of its forward inputs' values in every wave, and every row
/// seeing all 8 values of those inputs over the run.
fn every_row(c: &Chain, level: usize, want: &dyn Fn(&[bool]) -> bool) {
    let rows = slice_stage::stages(c).expect("rows");
    for st in rows.iter().filter(|s| s.level == level) {
        let ins: Vec<Vec<bool>> = st.fwd.iter().map(|f| values(c, f)).collect();
        let out = values(c, &st.name);
        let mut seen = Vec::new();
        for (w, o) in out.iter().enumerate() {
            let x: Vec<bool> = ins.iter().map(|i| i[w]).collect();
            assert_eq!(*o, want(&x), "{} wave {w}", st.name);
            seen.push(x);
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 8, "{}", st.name);
    }
}

/// The broadcast-select kernel: each row's mux `s_0 ? a_i : b_i`, all on
/// one select, every row seeing every `(s_0, a_i, b_i)`.
fn bcast() -> Chain {
    let c = kernel(BCAST_MUX4, 4);
    let rows = slice_stage::stages(&c).expect("rows");
    assert!(
        rows.iter()
            .all(|s| s.fwd[0] == "s_0_" && s.rev[0] == "s_0l2_")
    );
    every_row(&c, 1, &|x| if x[0] { x[1] } else { x[2] });
    c
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn bcast_mux_slice_is_clean_and_matches_at_10_mhz() {
    flow("bcast_mux4", &bcast(), (4 * 96, 6, 4), 3);
}

/// The rotated Toffoli kernel: row `i`'s XOR `c_i ^ g` of row `i − 1`'s
/// AND `g = a_{i−1} & b_{i−1}` (mod 4) in every wave, every row seeing
/// every `(a_{i−1}, b_{i−1}, c_i)`.
fn rot_toffoli() -> Chain {
    let c = kernel(ROT_TOFFOLI4, 4);
    let rows = slice_stage::stages(&c).expect("rows");
    let mut xors = Vec::new();
    for st in rows.iter().filter(|s| s.level == 2) {
        let and = (rows.iter())
            .find(|x| x.level == 1 && st.fwd.contains(&x.name))
            .expect("and");
        assert_eq!(and.bit, (st.bit + 3) % 4, "{}", st.name);
        let cin = st.fwd.iter().find(|f| **f != and.name).expect("c");
        let (a, b, cv) = (
            values(&c, &and.fwd[0]),
            values(&c, &and.fwd[1]),
            values(&c, cin),
        );
        let out = values(&c, &st.name);
        let mut seen: Vec<_> = (0..out.len()).map(|w| (a[w], b[w], cv[w])).collect();
        for (w, (a, b, cv)) in seen.iter().enumerate() {
            assert_eq!(out[w], cv ^ (a & b), "{} wave {w}", st.name);
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 8, "{}", st.name);
        xors.push(st.bit);
    }
    assert_eq!(xors, [0, 1, 2, 3]);
    c
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn rot_toffoli_slice_is_clean_and_matches_at_10_mhz() {
    flow(
        "rot_toffoli4",
        &rot_toffoli(),
        (4 * (46 + 96), 10, 8),
        3 * 2,
    );
}

/// The adder `b += a` of `text`, `n` bits a word, placed whole in `rows`
/// bit rows: in every wave its forward sum (`sum`, low bit first) is `(a
/// + b) mod 2ⁿ`, and its Bennett reverse half gives `b`'s bits back
/// (`back`: the stage of each bit), over `pairs` distinct inputs.
fn adder(
    text: &str,
    (n, rows): (usize, usize),
    sum: &[&str],
    back: &[(&str, usize)],
    pairs: usize,
) -> Chain {
    let c = lal2_chain_text::parse(text).expect("chain");
    assert_eq!(c.check(), Ok(()));
    let st = slice_stage::stages(&c).expect("rows");
    assert_eq!(st.iter().map(|s| s.bit + 1).max(), Some(rows));
    let word = |v: &str, w: usize| -> u32 {
        (0..n)
            .map(|i| u32::from(values(&c, &format!("{v}_{i}_"))[w]) << i)
            .sum()
    };
    let mut seen = Vec::new();
    for w in 0..c.waves() {
        let (a, b) = (word("a", w), word("b", w));
        let s: u32 = (sum.iter().enumerate())
            .map(|(i, x)| u32::from(values(&c, x)[w]) << i)
            .sum();
        assert_eq!(s, (a + b) % (1 << n), "wave {w}: {a} + {b}");
        for (x, i) in back {
            assert_eq!(
                values(&c, x)[w],
                b >> i & 1 == 1,
                "wave {w}: {x}, bit {i} of {b}"
            );
        }
        seen.push((a, b));
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), pairs);
    c
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn adder2_slice_is_clean_and_matches_at_10_mhz() {
    let c = adder(ADDER2, (2, 5), &["g4_", "g7_"], &[("g10_", 1)], 16);
    flow("adder2", &c, (7 * 24 + 2 * 46 + 5 * 96, 14, 36), 13);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn adder4_slice_is_clean_and_matches_at_10_mhz() {
    let sum = ["g8_", "g11_", "g14_", "g17_"];
    let c = adder(
        ADDER4,
        (4, 11),
        &sum,
        &[("g20_", 1), ("g23_", 2), ("g26_", 3)],
        4,
    );
    let fets = 30 * 24 + 2 * 46 + (13 + 4) * 96;
    flow("adder4", &c, (fets, 16, 134), 46);
}

fn wave_word(c: &Chain, wave: usize, bits: [&str; 4]) -> u32 {
    bits.into_iter()
        .enumerate()
        .filter(|(_, n)| !n.is_empty())
        .map(|(bit, n)| {
            let (n, inv) = polarity(n);
            let x = c.get(n).expect("signal").values[wave].expect("value");
            u32::from(x ^ inv) << bit
        })
        .sum()
}

fn butterfly() -> Chain {
    let c = lal2_chain_text::parse(BUTTERFLY4).expect("chain");
    c.check().expect("chain timing and values");
    let mut pairs = std::collections::BTreeSet::new();
    for w in 0..c.waves() {
        let word = |bits| wave_word(&c, w, bits);
        let a = word(["a_0_", "a_1_", "a_2_", "a_3_"]);
        let b = word(["b_0_", "b_1_", "b_2_", "b_3_"]);
        assert_eq!(word(["g18_", "g21_", "g24_", "g27_"]), (a + b) & 15);
        assert_eq!(
            word(["~g8_", "g11_", "g14_", "g17_"]),
            a.wrapping_sub(b) & 15
        );
        assert_eq!(word(["a_0_", "g30_", "g33_", "g36_"]), a);
        assert_eq!(word(["b_0l2_", "b_1l3_", "b_2l4_", "b_3l5_"]), b);
        assert_eq!(word(["", "~g46_", "g49_", "g52_"]), 0);
        pairs.insert((a, b));
    }
    assert_eq!(pairs, [(8, 8), (8, 7), (7, 8), (3, 2)].into());
    c
}

fn check_butterfly_opens(tag: &str, s: &Slice) {
    let r = Rules::asap7();
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t).expect("tools");
    let d = dir(&format!("{tag}-opens"));
    let sp = d.join("slice.sp");
    std::fs::write(&sp, s.schematic.spice(&r)).expect("schematic");
    let mut bridge_open = s.layout(&r);
    let stage = s.stages.iter().find(|s| s.op == Op::Xor).unwrap();
    let cell = s.cols.cell(stage.op);
    let bridge = cell
        .routing
        .bridges
        .iter()
        .filter(|(n, _)| n.starts_with("qf"))
        .flat_map(|(_, bs)| bs)
        .next()
        .expect("forward gate bridge");
    let rect = grid::place(
        &bridge.m3,
        s.cols.origin(stage),
        grid::flipped(stage.level),
        cell.layout.height,
    );
    let k = bridge_open
        .rects
        .iter()
        .position(|x| *x == (r.layers.m3, rect))
        .expect("bridge in layout");
    bridge_open.rects.remove(k);
    let mut clock_open = s.clone();
    let k = clock_open
        .grid
        .drops
        .iter()
        .position(|x| x.net == "ph0")
        .expect("phase 0 drop");
    clock_open.grid.drops.remove(k);
    for (name, layout) in [
        ("bridge-drop", bridge_open),
        ("clock-drop", clock_open.layout(&r)),
    ] {
        let g = d.join(format!("{name}.gds"));
        std::fs::write(&g, gds::write(&layout, r.dbu)).expect("mutant layout");
        let matched = tools.lvs_match(&g, &sp, &[], &d).expect("lvs run");
        assert!(!matched, "LVS matched {name}");
        eprintln!("{tag} {name}: LVS mismatch");
    }
    let mut shifted = s.layout(&r);
    let (_, v4) = shifted
        .rects
        .iter_mut()
        .find(|(l, _)| *l == r.layers.v4)
        .expect("v4 in layout");
    let shift = r.v4_w / 2;
    v4.x0 += shift;
    v4.x1 += shift;
    let g = d.join("via-shift.gds");
    std::fs::write(&g, gds::write(&shifted, r.dbu)).expect("mutant layout");
    let drc = tools.drc(&g, &d).expect("drc run");
    assert!(!drc.is_empty(), "DRC passed via-shift");
    eprintln!("{tag} via-shift: DRC {drc:?}");
    std::fs::remove_dir_all(&d).expect("clean up");
}

fn butterfly_j() -> Chain {
    let c = lal2_chain_text::parse(BUTTERFLY4_J).expect("chain");
    c.check().expect("chain timing and values");
    let mut quads = std::collections::BTreeSet::new();
    for w in 0..c.waves() {
        let word = |bits| wave_word(&c, w, bits);
        let ar = word(["ar_0_", "ar_1_", "ar_2_", "ar_3_"]);
        let ai = word(["ai_0_", "ai_1_", "ai_2_", "ai_3_"]);
        let br = word(["br_0_", "br_1_", "br_2_", "br_3_"]);
        let bi = word(["bi_0_", "bi_1_", "bi_2_", "bi_3_"]);
        assert_eq!(word(["g26_", "g29_", "g32_", "g35_"]), (ar + bi) & 15);
        assert_eq!(
            word(["~g16_", "g19_", "g22_", "g25_"]),
            ar.wrapping_sub(bi) & 15
        );
        assert_eq!(
            word(["~g46_", "g49_", "g52_", "g55_"]),
            ai.wrapping_sub(br) & 15
        );
        assert_eq!(word(["g36_", "g39_", "g42_", "g45_"]), (ai + br) & 15);
        assert_eq!(word(["ar_0_", "g83_", "g86_", "g89_"]), ar);
        assert_eq!(word(["ai_0_", "g58_", "g61_", "g64_"]), ai);
        assert_eq!(word(["br_0l2_", "br_1l3_", "br_2l4_", "br_3l5_"]), br);
        assert_eq!(word(["bi_0l2_", "bi_1l3_", "bi_2l4_", "bi_3l5_"]), bi);
        assert_eq!(word(["", "~g99_", "g102_", "g105_"]), 0);
        assert_eq!(word(["", "~g74_", "g77_", "g80_"]), 0);
        quads.insert((ar, ai, br, bi));
    }
    assert_eq!(
        quads,
        [(8, 8, 8, 8), (8, 7, 8, 7), (7, 8, 7, 8), (3, 1, 2, 1)].into()
    );
    c
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn butterfly4_slice_is_clean_and_matches_at_10_mhz() {
    let c = butterfly();
    let s = flow("butterfly4", &c, (5150, 16, 196), 0);
    assert_eq!(s.stages.len(), 90);
    check_butterfly_opens("butterfly4", &s);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn butterfly4_j_slice_is_clean_and_matches_at_10_mhz() {
    let c = butterfly_j();
    let s = flow("butterfly4_j", &c, (10_300, 16, 392), 0);
    assert_eq!(s.stages.len(), 180);
    check_butterfly_opens("butterfly4_j", &s);
}
