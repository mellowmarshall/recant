//! The generated cells on the real tools: DRC with the ORFS ASAP7 deck and
//! LVS with this crate's KLayout deck (both run by KLayout 0.30.13 from
//! scripts/layout/setup.sh), and the checks' own failure on broken cells.

use std::path::PathBuf;

use recant_layout::klayout::{self, Tools};
use recant_layout::rules::Rules;
use recant_layout::shapes::Rect;
use recant_layout::{Generated, generate};
use recant_spice::asap7::{self, Flavor};
use recant_spice::s2lal::Cell;

/// A fresh directory for one check.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("recant-layout-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

/// DRC cell violations and the LVS verdict of `g`.
fn check(tools: &Tools, r: &Rules, g: &Generated, name: &str) -> (usize, bool) {
    let d = dir(name);
    let gds = d.join("cell.gds");
    let sp = d.join("cell.sp");
    std::fs::write(&gds, g.gds(r)).expect("gds");
    std::fs::write(&sp, g.schematic.spice(r)).expect("sp");
    let drc = tools.drc(&gds, &d).expect("drc run");
    let lvs = tools.lvs(&gds, &sp, &d).expect("lvs run");
    let bad = klayout::cell_violations(&drc);
    eprintln!("{name}: DRC {drc:?}, LVS match {}", lvs.matched);
    std::fs::remove_dir_all(&d).expect("clean up");
    (bad.values().sum(), lvs.matched)
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn buffer_passes_drc_and_lvs() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let r = Rules::asap7();
    for flavor in [Flavor::Sram, Flavor::Lvt] {
        let g = generate(&r, Cell::Buffer, flavor).expect("buffer");
        let name = format!("buffer-{}", flavor.lib());
        assert_eq!(check(&tools, &r, &g, &name), (0, true), "{name}");
    }
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn inverter_and_and_pass_drc_and_lvs() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let r = Rules::asap7();
    for cell in [Cell::Inverter, Cell::And] {
        let g = generate(&r, cell, Flavor::Sram).expect("cell");
        assert_eq!(
            check(&tools, &r, &g, cell.name()),
            (0, true),
            "{}",
            cell.name()
        );
    }
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn checks_catch_broken_cells() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let r = Rules::asap7();
    let g = generate(&r, Cell::Buffer, Flavor::Sram).expect("buffer");
    // a gate stripe 1 nm closer to its neighbour than the pitch: DRC fails
    let mut close = g.clone();
    let k = close
        .layout
        .rects
        .iter()
        .position(|(l, _)| *l == r.layers.gate)
        .expect("a gate");
    let s = close.layout.rects[k + 1].1;
    close.layout.rects[k + 1].1 = Rect::new(s.x0 - r.du(1.0), s.y0, s.x1 - r.du(1.0), s.y1);
    let (bad, _) = check(&tools, &r, &close, "close-gates");
    assert!(bad > 0, "DRC passed a gate pitch below GATE.S.1");
    // one V1 gone: a device loses its connection, LVS fails
    let mut open = g.clone();
    let v1 = open
        .layout
        .rects
        .iter()
        .position(|(l, _)| *l == r.layers.v1)
        .expect("a V1");
    open.layout.rects.remove(v1);
    let (_, matched) = check(&tools, &r, &open, "missing-v1");
    assert!(!matched, "LVS matched a cell with a missing V1");
}
