//! The slices on the real tools: the 8-level buffer slices of issues
//! #1003 (1 bit row, 192 FETs) and #1009 (4 bit rows, 768 FETs), and the
//! one-gate kernels of `recant-netlist`, each from its chain's text form
//! `kernels/<name>.chain` (its bit 0 alone, one cell, first): the AND
//! kernel of #1013 (`d ^= a & b`, 4 AND stage cells, 184 FETs), and the
//! XOR and mux kernels of #1055 (`d ^= a ^ b` and `d ^= (s & a) | (~s &
//! b)`, 4 stage cells of 96 FETs each), and the two-level Toffoli kernel
//! of #1083 (`c ^= a & b`: an AND then a flipped XOR a row, 142 FETs a
//! row): KLayout 0.30.13 DRC (the ORFS ASAP7
//! deck: no violation at all, the tap columns meeting `ACTIVE.LUP.1`) and
//! flat LVS on the power-clock grid, the grid's Elmore check, both mutants
//! (two phase taps swapped: LVS fails; the grid's R dropped: the Elmore
//! check fails on every grid net), and the three 10 MHz ngspice runs
//! (bare, #17-wired, post-layout) at the `stage2-10MHz` pick.

use std::path::PathBuf;

use recant_layout::klayout::Tools;
use recant_layout::ladder;
use recant_layout::rules::Rules;
use recant_layout::slice::{self, LEVELS, Slice};
use recant_layout::slice_deck::grid_nets;
use recant_layout::{gds, slice_report, slice_stage};
use recant_spice::asap7::{self, Flavor};
use recant_spice::lal2_chain::{Chain, Kind};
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
        192 * bits,
        16,
        (bits - 1) * LEVELS,
    );
}

/// The whole flow of `chain` placed: `fets` FETs on `grid` grid nets,
/// mutant 1 on cell `swap`.
fn flow(name: &str, chain: &Chain, fets: usize, grid: usize, swap: usize) {
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t).expect("tools");
    let r = Rules::asap7();
    let s = Slice::new(&r, chain, Flavor::Sram).expect("slice");
    let w: Vec<i64> = (s.cols.x.windows(2))
        .map(|x| (x[1] - x[0]) / r.cpp)
        .collect();
    let rows = s.cols.cell(1).rows;
    eprintln!(
        "{name}: {} cells in columns of {w:?} CPP x {rows} rows",
        s.stages.len()
    );
    let d = dir(name);
    let rep = slice_report::run(&tools, &t, chain, &s, &d).expect("flow");
    eprintln!("{}", rep.text());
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
    let lvs = tools.lvs(&g, &sp, &[], &md).expect("lvs run");
    assert!(
        !lvs.matched,
        "LVS matched a slice with two phase taps swapped"
    );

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
    flow("and1", &kernel(AND4, 1), 46, 6, 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn and_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("and4", &kernel(AND4, 4), 4 * 46, 6, 3);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn xor_stage_cell_is_clean_and_matches_at_10_mhz() {
    flow("xor1", &kernel(XOR4, 1), 96, 6, 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn xor_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("xor4", &kernel(XOR4, 4), 4 * 96, 6, 3);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn mux_stage_cell_is_clean_and_matches_at_10_mhz() {
    flow("mux1", &kernel(MUX4, 1), 96, 6, 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn mux_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("mux4", &kernel(MUX4, 4), 4 * 96, 6, 3);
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
    flow("toffoli1", &toffoli(1), 46 + 96, 10, 0);
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn toffoli_kernel_slice_is_clean_and_matches_at_10_mhz() {
    flow("toffoli4", &toffoli(4), 4 * (46 + 96), 10, 3 * 2);
}
