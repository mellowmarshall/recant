//! The generated cells on the real tools: DRC with the ORFS ASAP7 deck and
//! LVS with this crate's KLayout deck (both run by KLayout 0.30.13 from
//! scripts/layout/setup.sh), the checks' own failure on broken cells, and
//! the extracted cells against their schematics on ngspice.

use std::path::PathBuf;

use recant_layout::extract::Model;
use recant_layout::klayout::{self, Tools};
use recant_layout::rules::Rules;
use recant_layout::shapes::Rect;
use recant_layout::{Generated, calibrate, generate, postlayout};
use recant_spice::asap7::{self, Flavor};
use recant_spice::lal2_prefix::PICKS;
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
fn other_cells_pass_drc_and_lvs() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let r = Rules::asap7();
    for cell in [Cell::Inverter, Cell::And, Cell::Or, Cell::Latch] {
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

/// The extraction model fitted to the official cells of `flavor`, with the
/// per-net total errors of the fit cells and of the held-out cells.
fn calibrated(tools: &Tools, r: &Rules, flavor: Flavor) -> (Model, Vec<f64>, Vec<f64>) {
    let d = dir(&format!("cal-{}", flavor.lib()));
    let cases = |names: &[&str]| -> Vec<calibrate::Case> {
        names
            .iter()
            .map(|c| tools.official(c, flavor, &d).expect("official cell"))
            .collect()
    };
    let (fit, check) = (cases(&calibrate::FIT_CELLS), cases(&calibrate::CHECK_CELLS));
    let theta = calibrate::fit(&fit);
    let errs = |cs: &[calibrate::Case]| -> Vec<f64> {
        let mut v: Vec<f64> = cs
            .iter()
            .flat_map(|c| calibrate::errors(c, &theta))
            .map(|(_, pex, model)| (model / pex - 1.0).abs())
            .collect();
        v.sort_by(f64::total_cmp);
        v
    };
    let out = (Model::new(r, theta.clone()), errs(&fit), errs(&check));
    std::fs::remove_dir_all(&d).expect("clean up");
    out
}

fn median(v: &[f64]) -> f64 {
    v[v.len() / 2]
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh) and the ASAP7 SPICE tools"]
fn extracted_cells_match_their_schematics() {
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t).expect("tools");
    let r = Rules::asap7();
    let fin_um = r.dbu.nm(r.fin_w_per_fin) * 1e-3;
    // 1 MHz SRAM 0.60 V and 100 MHz LVT 0.65 V
    for pick in [&PICKS[1], &PICKS[2]] {
        let (model, fit, check) = calibrated(&tools, &r, pick.flavor);
        eprintln!(
            "{}: calibration median {:.3} max {:.3}; held out median {:.3} max {:.3}",
            pick.flavor.lib(),
            median(&fit),
            fit[fit.len() - 1],
            median(&check),
            check[check.len() - 1]
        );
        assert!(median(&fit) < 0.10 && median(&check) < 0.15);
        for cell in [
            Cell::Buffer,
            Cell::Inverter,
            Cell::And,
            Cell::Or,
            Cell::Latch,
        ] {
            let g = generate(&r, cell, pick.flavor).expect("cell");
            let d = dir(&format!("ext-{}-{}", cell.name(), pick.flavor.lib()));
            let gds = d.join("cell.gds");
            let sp = d.join("cell.sp");
            std::fs::write(&gds, g.gds(&r)).expect("gds");
            std::fs::write(&sp, g.schematic.spice(&r)).expect("sp");
            let lvs = tools.lvs(&gds, &sp, &d).expect("lvs");
            assert!(lvs.matched);
            let geo = g.named(&r, &lvs.geometry).expect("named nets");
            let para = model.extract(&geo);
            let c = postlayout::totals_ff(&para);
            eprintln!(
                "{} {}: in-cell C {c:.4?} fF",
                cell.name(),
                pick.flavor.lib()
            );
            // every schematic net of the cell has extracted capacitance
            for f in &g.schematic.fets {
                for n in [&f.d, &f.g, &f.s] {
                    assert!(n == "vss" || c.get(n).is_some_and(|x| *x > 0.0), "{n}");
                }
            }
            if cell != Cell::Inverter {
                let runs = postlayout::run(&t, cell, pick, &geo, &para, fin_um).expect("runs");
                let m = postlayout::verdict(&runs);
                eprintln!("{} at {} Hz: {m:?}", cell.name(), pick.hz);
                assert!(m.is_ok(), "{}: {m:?}", cell.name());
            }
            std::fs::remove_dir_all(&d).expect("clean up");
        }
    }
}
