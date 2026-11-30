//! The 8-level slices of issues #1003 (1 bit row, 192 FETs) and #1009
//! (4 bit rows, 768 FETs) on the real tools: KLayout 0.30.13 DRC (the
//! ORFS ASAP7 deck: no violation at all, the tap columns meeting
//! `ACTIVE.LUP.1`) and flat LVS on the 16-net power-clock grid, the
//! grid's Elmore check, both mutants (two phase taps swapped: LVS fails;
//! the grid's R dropped: the Elmore check fails on every grid net), and
//! the three 10 MHz ngspice runs (bare, #17-wired, post-layout) at the
//! `stage2-10MHz` pick.

use std::path::PathBuf;

use recant_layout::klayout::Tools;
use recant_layout::ladder;
use recant_layout::rules::Rules;
use recant_layout::slice::{self, LEVELS, Slice};
use recant_layout::slice_deck::grid_nets;
use recant_layout::{gds, slice_report};
use recant_spice::asap7::{self, Flavor};

/// The data through the chain, wave −1 first: both values, repeats and
/// changes.
const BITS: [bool; 7] = [true, false, true, true, false, false, true];

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("recant-slice-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

/// The whole flow of the `bits`-row slice, both mutants on its top row.
fn slice_flow(bits: usize) {
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t).expect("tools");
    let r = Rules::asap7();
    let chain = slice::chain(bits, &BITS);
    let s = Slice::new(&r, &chain, Flavor::Sram).expect("slice");
    let d = dir(&format!("flow{bits}"));
    let rep = slice_report::run(&tools, &t, &chain, &s, &d).expect("flow");
    eprintln!("{}", rep.text());
    // DRC: the ORFS deck finds nothing, latch-up included
    assert!(rep.drc.is_empty(), "DRC {:?}", rep.drc);
    // LVS: every FET, and every grid net and stage wire by name
    let fets = 192 * bits;
    assert!(
        rep.lvs && rep.fets == fets,
        "LVS {} with {} FETs, not {fets}",
        rep.lvs,
        rep.fets
    );
    assert_eq!(rep.missing, Vec::<String>::new());
    assert_eq!(rep.grid.len(), 16);
    assert!(rep.grid.iter().all(|g| g.3 > 0.0 && g.4 > g.3));
    assert_eq!(rep.verdict(), Ok(()));

    // mutant 1: the top row's first cell's φ0 and φ1 taps swapped: LVS
    // fails
    let mut m = s.clone();
    m.grid = s
        .grid
        .swapped((bits - 1) * LEVELS, "ph0", "ph1")
        .expect("swap");
    let md = dir(&format!("swap{bits}"));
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
