//! The generated cells on the real tools: DRC with the ORFS ASAP7 deck and
//! LVS with this crate's KLayout deck (both run by KLayout 0.30.13 from
//! scripts/layout/setup.sh), the checks' own failure on broken cells, and
//! the extracted cells against their schematics on ngspice.

use std::path::PathBuf;

use std::collections::BTreeMap;

use recant_layout::extract::{self, Model};
use recant_layout::klayout::{self, Tools};
use recant_layout::resist::{self, Sheet};
use recant_layout::rules::Rules;
use recant_layout::shapes::{Label, Layout, Rect};
use recant_layout::{Generated, calibrate, gds, generate, generate_placed, postlayout};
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
    let lvs = tools
        .lvs(&gds, &sp, &g.must_connect(r), &d)
        .expect("lvs run");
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
    // each with its (rows, CPP): the CSWAP routes 3 rows tall in 70 columns
    for (cell, size) in [
        (Cell::Inverter, (2, 8)),
        (Cell::And, (2, 16)),
        (Cell::Or, (2, 16)),
        (Cell::Latch, (3, 20)),
        (Cell::Cswap, (3, 70)),
    ] {
        let g = generate(&r, cell, Flavor::Sram).expect("cell");
        let got = (g.rows, g.layout.width / r.cpp);
        eprintln!("{}: {} CPP x {} rows", cell.name(), got.1, got.0);
        assert_eq!(got, size, "{}", cell.name());
        assert_eq!(
            check(&tools, &r, &g, cell.name()),
            (0, true),
            "{}",
            cell.name()
        );
    }
}

/// DRC cell violations of the flat layout `l`.
fn drc_of(tools: &Tools, r: &Rules, l: &Layout, name: &str) -> usize {
    let d = dir(name);
    let path = d.join("row.gds");
    std::fs::write(&path, gds::write(l, r.dbu)).expect("gds");
    let drc = tools.drc(&path, &d).expect("drc run");
    eprintln!("{name}: DRC {drc:?}");
    std::fs::remove_dir_all(&d).expect("clean up");
    klayout::cell_violations(&drc).values().sum()
}

/// `l` and a second copy at `(dx, dy)`, mirrored in x (about its own
/// vertical centre line) and/or in y as asked, flat.
fn with_copy(l: &Layout, dx: i64, dy: i64, flip_x: bool, flip_y: bool) -> Layout {
    let mut out = l.clone();
    out.name = format!("{}_pair", l.name);
    for (layer, x) in &l.rects {
        let (x0, x1) = if flip_x {
            (l.width - x.x1, l.width - x.x0)
        } else {
            (x.x0, x.x1)
        };
        let (y0, y1) = if flip_y {
            (l.height - x.y1, l.height - x.y0)
        } else {
            (x.y0, x.y1)
        };
        out.rects
            .push((*layer, Rect::new(x0 + dx, y0 + dy, x1 + dx, y1 + dy)));
    }
    out.width = l.width.max(dx + l.width);
    out.height = l.height.max(dy + l.height);
    out
}

/// The placed (VSS-VDD-VSS...) cells: DRC clean and LVS matched alone, DRC
/// clean with a second copy abutted (as is and mirrored) and stacked above
/// (as is and flipped, sharing the VSS rail); an M1 pad at each side edge, clean alone,
/// fails once two copies abut.
#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn placed_cells_abut() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let r = Rules::asap7();
    // each with its (rows, CPP): the latch needs 4 rows (#320)
    for (cell, flavor, size) in [
        (Cell::Buffer, Flavor::Sram, (2, 8)),
        (Cell::Buffer, Flavor::Lvt, (2, 8)),
        (Cell::Inverter, Flavor::Sram, (2, 8)),
        (Cell::And, Flavor::Sram, (2, 16)),
        (Cell::Or, Flavor::Sram, (2, 16)),
        (Cell::Latch, Flavor::Sram, (4, 20)),
    ] {
        let g = generate_placed(&r, cell, flavor).expect("placed cell");
        let name = format!("placed-{}-{}", cell.name(), flavor.lib());
        eprintln!(
            "{name}: {} x {} nm ({} CPP x {} rows)",
            r.dbu.nm(g.layout.width),
            r.dbu.nm(g.layout.height),
            g.layout.width / r.cpp,
            g.rows
        );
        assert_eq!((g.rows, g.layout.width / r.cpp), size, "{name}");
        assert_eq!(g.layout.height, g.rows * r.row_height);
        // the router's spacing model on every routed layer; M2 clear of
        // the followpins
        assert_eq!(
            (g.clashes(&r), g.near_followpins(&r)),
            (vec![], vec![]),
            "{name}"
        );
        assert_eq!(check(&tools, &r, &g, &name), (0, true), "{name}");
        let (l, w, h) = (&g.layout, g.layout.width, g.layout.height);
        for (how, pair) in [
            ("abutted", l.row(2)),
            ("abutted, mirrored", with_copy(l, w, 0, true, false)),
            ("stacked", with_copy(l, 0, h, false, false)),
            ("stacked, flipped", with_copy(l, 0, h, false, true)),
        ] {
            let tag = format!("{name} {how}");
            assert_eq!(
                drc_of(&tools, &r, &pair, &tag.replace(' ', "-")),
                0,
                "{tag}"
            );
        }
    }
    // a 40 nm M1 pad 1 nm inside each side edge, in the upper row: clean
    // alone, 2 nm apart across the boundary once abutted (pads, not
    // strips: the ORFS deck drops an M1 space marker that touches an edge
    // of 36 nm or less)
    let g = generate_placed(&r, Cell::Buffer, Flavor::Sram).expect("buffer");
    let mut edged = g.clone();
    let (y0, y1) = (r.du(460.0), r.du(500.0));
    let (w, one, pad) = (g.layout.width, r.du(1.0), r.du(40.0));
    edged
        .layout
        .rects
        .push((r.layers.m1, Rect::new(one, y0, one + pad, y1)));
    edged
        .layout
        .rects
        .push((r.layers.m1, Rect::new(w - one - pad, y0, w - one, y1)));
    assert_eq!(check(&tools, &r, &edged, "edged").0, 0, "edge strips alone");
    assert!(
        drc_of(&tools, &r, &edged.layout.row(2), "edged-abutted") > 0,
        "DRC passed M1 pads 2 nm apart across the boundary"
    );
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
    // the clock and helper-clamp pin labels exchanged: same topology,
    // wrong names, LVS fails
    let mut swapped = g.clone();
    for l in &mut swapped.layout.labels {
        l.text = match l.text.as_str() {
            "ph1" => "cl1".to_string(),
            "cl1" => "ph1".to_string(),
            t => t.to_string(),
        };
    }
    let (bad, matched) = check(&tools, &r, &swapped, "swapped-labels");
    assert!(
        bad == 0 && !matched,
        "LVS matched a cell with ph1 and cl1 swapped"
    );
    // the VSS rail cut in two, both pieces labelled vss: a tall cell
    // allows one vss net, a placed cell exactly two; LVS fails both
    let placed = generate_placed(&r, Cell::Buffer, Flavor::Sram).expect("placed buffer");
    for (cell, name) in [(&g, "broken-rail-tall"), (&placed, "broken-rail-placed")] {
        let (_, matched) = check(&tools, &r, &cut_vss_rail(&r, cell), name);
        assert!(
            !matched,
            "{name}: LVS matched a cut VSS rail labelled twice"
        );
    }
}

/// `g` with its bottom VSS rail cut a quarter of the way along, and the
/// short piece labelled vss as well (the long piece keeps the label at the
/// middle).
fn cut_vss_rail(r: &Rules, g: &Generated) -> Generated {
    let mut out = g.clone();
    let w = g.layout.width;
    let rail = Rect::new(0, -r.rail_w / 2, w, r.rail_w / 2);
    let k = out
        .layout
        .rects
        .iter()
        .position(|(l, x)| *l == r.layers.m1 && *x == rail)
        .expect("the VSS rail");
    let gap = r.du(20.0);
    out.layout.rects[k].1 = Rect::new(0, rail.y0, w / 4 - gap, rail.y1);
    out.layout
        .rects
        .push((r.layers.m1, Rect::new(w / 4 + gap, rail.y0, w, rail.y1)));
    out.layout.labels.push(Label {
        layer: r.layers.m1_pin,
        x: w / 8,
        y: 0,
        text: "vss".to_string(),
    });
    out
}

/// The extraction model fitted to the official cells of `flavor`, with
/// the (median, max) per-net total error of the fit cells and of the
/// held-out cells, each run through [`Model::extract`].
/// Bounds on the per-net total capacitance error against PEX (median,
/// max), fit cells and held-out cells: the measured 3.4%/34.4% and
/// 6.4%/66.8% with a small margin.
const FIT_MEDIAN: f64 = 0.05;
const FIT_MAX: f64 = 0.40;
const CHECK_MEDIAN: f64 = 0.08;
const CHECK_MAX: f64 = 0.75;

/// Bounds on the per-net Elmore delay error of the R model against the
/// PEX networks (median of |error|, max), fit cells and held-out cells:
/// the measured 0.175/0.358 and 0.132/0.978 with a small margin: a
/// regression limit set from today's result, not an accuracy claim. The
/// signed median must also stay within the median bound. The only check
/// of R that does not use R's own numbers: the R+C read-back checks the
/// netlist writer, and the R+C match cannot see R (0.96 ps at most
/// against the 10 ns clock period).
const ELMORE_FIT: (f64, f64) = (0.20, 0.40);
const ELMORE_CHECK: (f64, f64) = (0.17, 1.00);

fn calibrated(tools: &Tools, r: &Rules, flavor: Flavor) -> (Model, (f64, f64), (f64, f64)) {
    let d = dir(&format!("cal-{}", flavor.lib()));
    let cases = |names: &[&str]| -> Vec<calibrate::Case> {
        names
            .iter()
            .map(|c| tools.official(c, flavor, &d).expect("official cell"))
            .collect()
    };
    let (fit, check) = (cases(&calibrate::FIT_CELLS), cases(&calibrate::CHECK_CELLS));
    let model = Model::new(r, calibrate::fit(&fit));
    let out = (
        model.clone(),
        calibrate::error_stats(&fit, &model),
        calibrate::error_stats(&check, &model),
    );
    std::fs::remove_dir_all(&d).expect("clean up");
    out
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
            fit.0,
            fit.1,
            check.0,
            check.1
        );
        assert!(
            fit.0 <= FIT_MEDIAN && fit.1 <= FIT_MAX,
            "fit errors {fit:?}"
        );
        assert!(
            check.0 <= CHECK_MEDIAN && check.1 <= CHECK_MAX,
            "held-out errors {check:?}"
        );
        // the tall cells, then the placed AND, OR and latch (#320)
        let placed = [Cell::And, Cell::Or, Cell::Latch].map(|c| (c, true));
        for (cell, is_placed) in Cell::ALL.map(|c| (c, false)).into_iter().chain(placed) {
            let g = if is_placed {
                generate_placed(&r, cell, pick.flavor).expect("placed cell")
            } else {
                generate(&r, cell, pick.flavor).expect("cell")
            };
            let label = format!("{}{}", if is_placed { "placed " } else { "" }, cell.name());
            let d = dir(&format!(
                "ext-{}-{}",
                label.replace(' ', "-"),
                pick.flavor.lib()
            ));
            let gds = d.join("cell.gds");
            let sp = d.join("cell.sp");
            std::fs::write(&gds, g.gds(&r)).expect("gds");
            std::fs::write(&sp, g.schematic.spice(&r)).expect("sp");
            let lvs = tools.lvs(&gds, &sp, &g.must_connect(&r), &d).expect("lvs");
            assert!(lvs.matched);
            let geo = g.named(&r, &lvs.geometry).expect("named nets");
            let para = model.extract(&geo);
            let c = postlayout::totals_ff(&para);
            eprintln!("{} {}: in-cell C {c:.4?} fF", label, pick.flavor.lib());
            // every schematic net of the cell has extracted capacitance
            for f in &g.schematic.fets {
                for n in [&f.d, &f.g, &f.s] {
                    assert!(n == "vss" || c.get(n).is_some_and(|x| *x > 0.0), "{n}");
                }
            }
            if cell != Cell::Inverter {
                let text = extract::netlist(&geo, &para, fin_um);
                let runs = postlayout::run(&t, cell, pick, text, &para).expect("runs");
                let m = postlayout::verdict(&runs);
                eprintln!("{} at {} Hz: {m:?}", label, pick.hz);
                assert!(m.is_ok(), "{}: {m:?}", label);
            }
            // at 100 MHz, again with R: the simulated netlist carries the
            // model's Elmore delay on every net, and still matches
            if pick.hz >= 1e8 && cell != Cell::Inverter {
                let sheet = Sheet::new(&r);
                let want = sheet.elmore(&geo, &para, &|n| g.schematic.is_port(n));
                let branch: BTreeMap<String, f64> =
                    want.iter().map(|(n, (b, _))| (n.clone(), *b)).collect();
                let text = resist::netlist(&geo, &para, &branch, fin_um);
                let back = resist::netlist_elmore(&text);
                for (n, (_, tau)) in &want {
                    let got = back.get(&extract::node(n)).copied().unwrap_or(0.0);
                    assert!(
                        *tau > 0.0 && (got / tau - 1.0).abs() < 1e-6,
                        "{} {n}: netlist Elmore {got:e} s, model {tau:e} s",
                        label
                    );
                }
                let worst = want.values().fold(0.0f64, |a, b| a.max(b.1));
                let runs = postlayout::run(&t, cell, pick, text, &para).expect("R+C runs");
                let m = postlayout::verdict(&runs);
                eprintln!(
                    "{} at {} Hz with R+C (largest Elmore {:.3} ps): {m:?}",
                    label,
                    pick.hz,
                    worst * 1e12
                );
                assert!(m.is_ok(), "{} R+C: {m:?}", label);
            }
            std::fs::remove_dir_all(&d).expect("clean up");
        }
    }
}

/// The (median, max) of `v`.
fn median_max(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    let med = v.get(v.len() / 2).copied().unwrap_or(f64::INFINITY);
    (med, v.last().copied().unwrap_or(f64::INFINITY))
}

/// The R model ([`Sheet`]: the rule file's PEX-fitted R per layer, the
/// fitted C) against the PEX's own RC networks of the official cells, by
/// each net's Elmore delay: the fit cells and the held-out cells.
#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn elmore_matches_the_pex() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let r = Rules::asap7();
    let flavor = Flavor::Sram;
    let d = dir("elmore");
    let cases = |names: &[&str]| -> Vec<calibrate::Case> {
        names
            .iter()
            .map(|c| tools.official(c, flavor, &d).expect("official cell"))
            .collect()
    };
    let (fit, check) = (cases(&calibrate::FIT_CELLS), cases(&calibrate::CHECK_CELLS));
    let model = Model::new(&r, calibrate::fit(&fit));
    let text = tools.official_pex(flavor).expect("pex");
    let sheet = Sheet::new(&r);
    for (set, cases, bound) in [
        ("fit", &fit, ELMORE_FIT),
        ("held out", &check, ELMORE_CHECK),
    ] {
        let mut errs = Vec::new();
        for c in cases {
            let pex = resist::pex_elmore(&text, &c.name).expect("pex networks");
            let ports = calibrate::ports(&text, &c.name).expect("ports");
            let is_port = |n: &str| ports.iter().any(|p| p == n);
            let ours = sheet.elmore(&c.geometry, &model.extract(&c.geometry), &is_port);
            for (n, t) in &pex {
                // a net with no wire (a diffusion node between series
                // devices) has no model R: left out
                if let (Some(&(b, m)), true) = (ours.get(n), *t > 0.0)
                    && b > 0.0
                {
                    eprintln!(
                        "{} {n}: model {:.4} ps, PEX {:.4} ps",
                        c.name,
                        m * 1e12,
                        t * 1e12
                    );
                    errs.push(m / t - 1.0);
                }
            }
        }
        assert!(!errs.is_empty(), "{set}: no net with a model R");
        let bias = median_max(errs.clone()).0;
        let (med, max) = median_max(errs.iter().map(|e| e.abs()).collect());
        eprintln!(
            "Elmore {set}: {} nets, error median {med:.3} max {max:.3}, signed median {bias:.3}",
            errs.len()
        );
        assert!(
            med <= bound.0 && max <= bound.1 && bias.abs() <= bound.0,
            "{set}: Elmore error median {med:.3} max {max:.3} signed median {bias:.3}, bound {bound:?}"
        );
    }
    std::fs::remove_dir_all(&d).expect("clean up");
}

/// One edit of an official cell's reference netlist that LVS must refuse.
fn negatives(reference: &str, pins: (&str, &str)) -> Vec<(&'static str, String)> {
    let lines: Vec<&str> = reference.lines().collect();
    let first = lines
        .iter()
        .position(|l| l.starts_with('M'))
        .expect("a device");
    let edit = |f: &dyn Fn(&str) -> String| -> String {
        let mut v: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        v[first] = f(lines[first]);
        v.join("\n") + "\n"
    };
    let swap = |l: &str| {
        // swap the two pins on the device lines (the ports keep their order)
        if !l.starts_with('M') {
            return l.to_string();
        }
        l.split(' ')
            .map(|w| match w {
                x if x == pins.0 => pins.1.to_string(),
                x if x == pins.1 => pins.0.to_string(),
                x => x.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let flip = |l: &str| {
        if l.contains("nmos_") {
            l.replace("nmos_", "pmos_")
        } else {
            l.replace("pmos_", "nmos_")
        }
    };
    vec![
        ("wrong flavor", reference.replace("_sram ", "_lvt ")),
        (
            "wrong W",
            edit(&|l| {
                l.split(' ')
                    .map(
                        |w| match w.strip_prefix("W=").and_then(|v| v.parse::<f64>().ok()) {
                            Some(v) => format!("W={:e}", 2.0 * v),
                            None => w.to_string(),
                        },
                    )
                    .collect::<Vec<_>>()
                    .join(" ")
            }),
        ),
        ("wrong L", edit(&|l| l.replace("L=2e-08", "L=2.2e-08"))),
        ("missing device", {
            let mut v: Vec<&str> = lines.clone();
            v.remove(first);
            v.join("\n") + "\n"
        }),
        ("P and N swapped", edit(&|l| flip(l))),
        (
            "pins swapped",
            lines.iter().map(|l| swap(l)).collect::<Vec<_>>().join("\n") + "\n",
        ),
    ]
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn lvs_deck_on_official_cells() {
    let tools = Tools::locate(&asap7::tools_dir()).expect("tools");
    let flavor = Flavor::Sram;
    let text = tools.official_pex(flavor).expect("pex");
    let gds = tools.official_gds(flavor);
    for (base, pins) in [("INVx1", ("A", "Y")), ("NAND2xp5", ("A", "B"))] {
        let cell = format!("{base}_ASAP7_75t_{}", flavor.suffix());
        let reference = calibrate::reference(&text, &cell).expect("reference");
        let lvs = |name: &str, netlist: &str| -> bool {
            let d = dir(&format!("off-{base}-{}", name.replace(' ', "-")));
            let sp = d.join("ref.sp");
            std::fs::write(&sp, netlist).expect("sp");
            let out = tools
                .lvs_in(&gds, Some(&cell), &sp, &[], &d)
                .expect("lvs run");
            std::fs::remove_dir_all(&d).expect("clean up");
            out.matched
        };
        assert!(
            lvs("reference", &reference),
            "{cell} against its PEX devices"
        );
        for (name, bad) in negatives(&reference, pins) {
            assert_ne!(bad, reference, "{name} edits nothing");
            assert!(!lvs(name, &bad), "{cell}: LVS matched with {name}");
        }
    }
}
