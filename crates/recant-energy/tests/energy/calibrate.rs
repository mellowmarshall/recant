//! The calibrated sets (issue #23) against their measured tables: each
//! committed set is what `recant-calibrate` writes now (no hand edit); each
//! pick's E_cell, D and η come from that pick's own rows, recomputed here
//! from the tables by the composition `crates/recant-energy/src/calibrate.rs`
//! states, and one 10 MHz row against literal values; the 10 MHz set is
//! CALIBRATED with the gate closed and the 1 MHz set UNCALIBRATED with the
//! gate open (each pick's own gate state); both state every composition
//! assumption,
//! and their class costs are the assumed set's, [I], exactly, but for the
//! 10 MHz `memory` class: the measured EXCH-RAM word (#996), [SIM on I],
//! with its own assumptions. The SS 125 °C (#2061) and FF −40 °C (#2063)
//! sets take E_cell and D from that corner's rows and the TT 25 °C values
//! of η, r, the memory class and E_CMOS, each [I], and are UNCALIBRATED
//! with the gate open.

use recant_energy::calibrate::{
    ASSUMPTIONS, CORNER_ASSUMPTIONS, CORNER_SETS, CORNER_SRAM_VT_TT, Corner, Inputs, PICKS,
    REGISTERS, SLICE_LEVELS, TYPICAL, WORD_LEVELS, gate_closed, pick, set_name, set_pick,
    sram_vt_from_tt, stage2,
};
use recant_energy::measured::Table;
use recant_energy::{ASSUMED, Base, Params, Tag, WORD_BITS, assumed, exch, parse};

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn text(file: &str) -> String {
    std::fs::read_to_string(format!("{DIR}/{file}")).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn table(file: &str, first: &str) -> Table {
    Table::parse(&text(file), first).unwrap_or_else(|e| panic!("{file}: {e}"))
}

struct Data {
    datapath: Table,
    baseline: Table,
    bank: Table,
    exch: Table,
}

fn data() -> Data {
    Data {
        datapath: table("data/lal2_datapath.tsv", "unit"),
        baseline: table("data/baseline_a.tsv", "workload"),
        bank: table("model/bank_eta.tsv", "kind"),
        exch: table("data/lal2_exch_hier.tsv", "point"),
    }
}

/// Equal to the set's 4 significant digits.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-4 * b.abs()
}

#[test]
fn every_set_is_fresh() {
    let d = data();
    let i = Inputs {
        datapath: &d.datapath,
        baseline: &d.baseline,
        bank: &d.bank,
        assumed: ASSUMED,
        exch: &d.exch,
    };
    for (hz, name, file) in PICKS {
        let want = stage2(&i, hz, TYPICAL, name).expect(name);
        assert_eq!(
            text(file),
            want,
            "{file} is stale: run scripts/generate/all.sh"
        );
    }
    for (hz, corner, file) in CORNER_SETS {
        let pick = PICKS.iter().find(|p| p.0 == hz).expect("a pick").1;
        let want = stage2(&i, hz, corner, &set_name(pick, corner)).expect(file);
        assert_eq!(
            text(file),
            want,
            "{file} is stale: run scripts/generate/all.sh"
        );
    }
}

/// The low end of E_cell/E_CMOS and the η points of each pick, from that
/// pick's rows alone.
#[test]
fn each_pick_takes_its_own_measurements() {
    let d = data();
    for (hz, name, file) in PICKS {
        let p: Params = parse(&text(file)).expect(file);
        assert_eq!(p.calibration.name, name);
        let h = format!("{hz}");
        let row = |unit: &str| {
            d.datapath
                .one(&[
                    ("unit", unit),
                    ("clock_hz", &h),
                    ("wire", "median"),
                    ("corner", "TT"),
                    ("temp_c", "25"),
                ])
                .expect(unit)
        };
        let (px, rf) = (row("prefix"), row("rf"));
        let slice = px.num("own_j").unwrap() + px.num("copies_j").unwrap();
        let w = WORD_BITS as f64;
        let e_lo =
            w * slice * WORD_LEVELS / SLICE_LEVELS + REGISTERS * w * rf.num("own_j").unwrap();
        let pj = d.baseline.select(&[]).unwrap();
        let worst = pj
            .iter()
            .map(|r| r.num("pj_per_instr").unwrap())
            .fold(0.0, f64::max);
        let want = e_lo / (worst * 1e-12);
        assert!(
            near(p.e_cell.lo, want),
            "{file}: {} against {want}",
            p.e_cell.lo
        );
        let main = d.bank.select(&[("pick_hz", &h), ("kind", "main")]).unwrap();
        let top = main
            .iter()
            .map(|r| r.num("eta_drive_hi").unwrap())
            .fold(0.0, f64::max);
        let last = *p.eta.0.last().expect("eta");
        assert!(
            (last - top).abs() < 5e-5,
            "{file}: eta {last} against {top}"
        );
    }
}

/// E_cell, D and η are simulation on assumed inputs; every class cost is
/// the assumed set's line, [I], unchanged, but the 10 MHz memory class.
#[test]
fn the_tags_say_what_is_measured() {
    let costs = assumed();
    assert!(costs.iter().all(|c| c.k.tag == Tag::I));
    for (hz, _, file) in PICKS {
        let p = parse(&text(file)).expect(file);
        let closed = hz == 10e6;
        assert_eq!(gate_closed(hz, TYPICAL), closed, "{file}");
        assert_eq!(
            (p.calibration.calibrated, p.calibration.gate_closed),
            (closed, closed),
            "{file}: CALIBRATED with the gate closed at 10 MHz only (#24)"
        );
        let why = match closed {
            true => [
                "CRITERION 3 PRIMARY PASS",
                "PR #952",
                "PR #303",
                "stays [I]",
            ]
            .as_slice(),
            false => ["criterion 3 is open", "10 MHz only"].as_slice(),
        };
        for w in why {
            assert!(p.calibration.source.contains(w), "{file}: {w}");
        }
        let names: Vec<&str> = p.assumptions.iter().map(|(n, _)| n.as_str()).collect();
        let memory = if closed { &exch::ASSUMPTIONS[..] } else { &[] };
        let want: Vec<&str> = ASSUMPTIONS.iter().chain(memory).map(|(n, _)| *n).collect();
        assert_eq!(names, want, "{file}");
        assert!(
            p.omitted
                .as_deref()
                .is_some_and(|o| o.contains("fetch and decode")),
            "{file}"
        );
        for v in [&p.e_cell, &p.d, &p.eta.1] {
            assert_eq!(v.tag, Tag::SimOnI, "{file}: {}", v.source);
        }
        for (got, want) in p.costs.iter().zip(&costs) {
            match (closed, got.class.as_str()) {
                (true, "memory") => {
                    assert_eq!(
                        (got.data, got.base, got.k.tag),
                        (false, Base::Cmos, Tag::SimOnI)
                    );
                    assert!(got.k.hi < want.k.lo, "{file}: {:?}", got.k);
                }
                _ => assert_eq!(got, want, "{file}"),
            }
        }
        assert_eq!(p.costs.len(), costs.len(), "{file}");
    }
}

/// One 10 MHz row against literal values, worked by hand from the tables:
/// E_cell = 32 x 7/4 x (154.86 + 94.88) aJ + 992 x 77.34 aJ = 90.7 fJ (median)
/// and 32 x 7/4 x (269.97 + 210.57) aJ + 1953 x 77.34 aJ = 177.9 fJ (p90);
/// D = r x E_dlv = 22.49 / 43.94 pJ; over E_CMOS 39.19 / 15.15 pJ.
#[test]
fn the_10mhz_row_by_literal_values() {
    let d = data();
    let i = Inputs {
        datapath: &d.datapath,
        baseline: &d.baseline,
        bank: &d.bank,
        assumed: ASSUMED,
        exch: &d.exch,
    };
    let p = pick(&i, 10e6, TYPICAL).expect("10 MHz");
    let close = |x: f64, want: f64| (x - want).abs() <= 5e-4 * want;
    assert!(
        close(p.e_cell.0, 90.7e-15) && close(p.e_cell.1, 177.9e-15),
        "E_cell {:?}",
        p.e_cell
    );
    assert!(
        close(p.d.0, 22.49e-12) && close(p.d.1, 43.99e-12),
        "D {:?}",
        p.d
    );
    let set = parse(&text("params/stage2_10mhz.params")).expect("set");
    assert!(
        close(set.d.lo, 0.57379) && close(set.d.hi, 2.9037),
        "D/E_CMOS {:?}",
        set.d
    );
    assert!(
        close(set.e_cell.lo, 2.3144e-3) && close(set.e_cell.hi, 1.1746e-2),
        "{:?}",
        set.e_cell
    );
    assert_eq!(set.eta.0, [0.9455, 0.977, 0.9836]);
    // the memory class (#996): the S4xN8 M8 slice's word EXCH, median wire
    // at η 0.9836 and r 3.4504 .. p90 at η 0.9455 and r 3.7311:
    // 32 x 5552.6 aJ + 1.662 fJ + 0.0164 x 3.4504 x (32 x 75151.6 aJ +
    // 131.44 fJ) = 0.3229 pJ; 32 x 6748.8 aJ + 3.315 fJ + 0.0545 x 3.7311 x
    // (32 x 83964.4 aJ + 172.92 fJ) = 0.8008 pJ; over 39.19 / 15.15 pJ
    let w = p.memory.as_ref().expect("a bank slice at 10 MHz");
    assert!(
        close(w.price.0, 0.3229e-12) && close(w.price.1, 0.8008e-12),
        "{:?}",
        w.price
    );
    let m = set
        .costs
        .iter()
        .find(|c| c.class == "memory")
        .expect("memory");
    assert!(
        close(m.k.lo, 8.2385e-3) && close(m.k.hi, 5.2858e-2),
        "{:?}",
        m.k
    );
    assert!(m.k.source.contains("PR #745") && m.k.source.contains("S4xN8/l4g8/M8"));
    // the standing hold, omitted: 104.3 aJ + 0.0164 x 3.4504 x 6596.8 aJ ..
    // 192.4 aJ + 0.0545 x 3.7311 x 8720.9 aJ per bit and cycle
    assert!(
        close(w.hold.0, 477.6e-18) && close(w.hold.1, 1965.7e-18),
        "{:?}",
        w.hold
    );
    assert!(
        set.omitted
            .as_deref()
            .is_some_and(|o| o.contains("standing hold (477.6..1965.7 aJ"))
    );
    // no bank slice at 1 MHz: the [I] class, exactly
    assert!(pick(&i, 1e6, TYPICAL).expect("1 MHz").memory.is_none());
}

/// The corner set `file` (`name`, at 10 MHz and `corner`) against the TT
/// set: E_cell and D [SIM on I] from the corner's rows over the TT E_CMOS
/// and with the TT r; η, the memory class and every other class cost are
/// the TT set's, η and memory tagged [I] as TT values, with the corner's
/// assume lines; UNCALIBRATED with the gate open, as criterion 3 ran at TT
/// only; the `omitted` line names the corner. Gives the set and the E_cell
/// ratio over the TT set at the median and the p90 end.
fn corner_set(file: &str, name: &str, corner: Corner) -> (Params, (f64, f64)) {
    let tt = parse(&text("params/stage2_10mhz.params")).expect("TT");
    let set = parse(&text(file)).expect(file);
    let (c, t) = corner;
    assert_eq!(set.calibration.name, name);
    assert!(!gate_closed(10e6, corner));
    assert_eq!(
        (set.calibration.calibrated, set.calibration.gate_closed),
        (false, false)
    );
    for w in [
        "criterion 3 is open at this corner",
        "TT 25 °C only",
        "#586",
    ] {
        assert!(set.calibration.source.contains(w), "{w}");
    }
    assert!(
        set.e_cell.source.contains(&format!("{c} {t} °C"))
            && set.e_cell.source.contains("assume corner-cmos-tt")
    );
    assert!(set.d.source.contains("assume corner-r-tt"));
    let sram = "SRAM Vt shift fitted at TT 25 °C";
    let sram_tt = sram_vt_from_tt(corner);
    for source in [&set.e_cell.source, &set.d.source] {
        assert_eq!(source.contains(sram), sram_tt, "{source}");
        assert_eq!(
            source.contains("assume corner-sram-vt-tt"),
            sram_tt,
            "{source}"
        );
    }
    let found_vt = set
        .assumptions
        .iter()
        .find(|(n, _)| n == "corner-sram-vt-tt");
    if sram_tt {
        let (_, vt) = found_vt.expect("assume corner-sram-vt-tt");
        assert!(
            vt.contains(sram) && vt.contains("non-subthreshold NMOS-off floor"),
            "{vt}"
        );
    } else {
        assert!(
            found_vt.is_none(),
            "unexpected corner-sram-vt-tt: {found_vt:?}"
        );
    }
    assert_eq!((set.e_cell.tag, set.d.tag), (Tag::SimOnI, Tag::SimOnI));
    assert_eq!(set.eta.0, tt.eta.0);
    assert_eq!(set.eta.1.tag, Tag::I);
    assert!(
        set.eta
            .1
            .source
            .starts_with("TT value, no run at this corner")
    );
    for (got, want) in set.costs.iter().zip(&tt.costs) {
        match got.class.as_str() {
            "memory" => {
                assert_eq!(
                    (got.k.lo, got.k.hi, got.k.tag),
                    (want.k.lo, want.k.hi, Tag::I)
                );
                assert!(got.k.source.starts_with("TT value, no run at this corner"));
            }
            _ => assert_eq!(got, want),
        }
    }
    let names: Vec<&str> = set.assumptions.iter().map(|(n, _)| n.as_str()).collect();
    let mut want: Vec<&str> = ASSUMPTIONS
        .iter()
        .chain(&exch::ASSUMPTIONS)
        .chain(&CORNER_ASSUMPTIONS)
        .map(|(n, _)| *n)
        .collect();
    if sram_tt {
        want.push(CORNER_SRAM_VT_TT.0);
    }
    assert_eq!(names, want);
    let omitted = set.omitted.as_deref().expect("omitted");
    assert!(
        omitted.contains(&format!("every corner but {c} {t} °C"))
            && omitted.contains("SS -40 °C, SS 125 °C and FF -40 °C only")
            && omitted.contains("standing hold (TT value, no run at this corner: 477.6..1965.7 aJ"),
        "{omitted}"
    );
    assert_eq!(
        omitted.contains("the TT 25 °C fit in this corner's runs, [I], assume corner-sram-vt-tt"),
        sram_tt,
        "{omitted}"
    );
    if !sram_tt {
        assert!(!omitted.contains("corner-sram-vt-tt"), "{omitted}");
    }
    let tt_omitted = tt.omitted.as_deref().expect("omitted");
    assert!(
        tt_omitted
            .contains("5.58..5.95x; the corner sets stage2-10MHz-SS125 and stage2-10MHz-FFm40"),
        "{tt_omitted}"
    );
    let ratio = (set.e_cell.lo / tt.e_cell.lo, set.e_cell.hi / tt.e_cell.hi);
    (set, ratio)
}

/// The SS 125 °C set ([`corner_set`]): E_cell/E_CMOS is the TT set's times
/// the table's E_cell ratio (5.95 at the median end, 5.58 at the p90 end).
#[test]
fn the_ss125_set_takes_its_corner_runs_and_tags_its_tt_values() {
    assert!(!sram_vt_from_tt(("TT", "25")));
    assert!(!sram_vt_from_tt(("SS", "125")));
    assert!(sram_vt_from_tt(("FF", "-40")));
    assert!(sram_vt_from_tt(("SF", "25")));
    let d = data();
    let i = Inputs {
        datapath: &d.datapath,
        baseline: &d.baseline,
        bank: &d.bank,
        assumed: ASSUMED,
        exch: &d.exch,
    };
    let (ss, ratio) = corner_set(
        "params/stage2_10mhz_ss125.params",
        "stage2-10MHz-SS125",
        ("SS", "125"),
    );
    let close = |x: f64, want: f64| (x - want).abs() <= 5e-4 * want;
    let hot = pick(&i, 10e6, TYPICAL).expect("TT").hot;
    assert!(
        close(ratio.0, hot.1) && close(ratio.1, hot.0),
        "{ratio:?} against {hot:?}"
    );
    assert!((5.94..5.96).contains(&ratio.0) && (5.57..5.59).contains(&ratio.1));
    let corner = pick(&i, 10e6, ("SS", "125")).expect("SS 125");
    assert_eq!(corner.ratio, hot);
    assert!(
        close(corner.e_cell.0, 539.4e-15) && close(corner.e_cell.1, 992.6e-15),
        "{:?}",
        corner.e_cell
    );
    let omitted = ss.omitted.as_deref().expect("omitted");
    assert!(omitted.contains("at SS 125 °C E_cell is 5.58..5.95x TT 25 °C's"));
}

/// The FF −40 °C set ([`corner_set`], #2063): E_cell/E_CMOS is the TT
/// set's times the table's E_cell ratio at this corner (1.080 at the median
/// end, 1.066 at the p90 end), which its `omitted` line states, and
/// D/E_CMOS the TT set's times the D ratio (1.058, 1.056).
#[test]
fn the_ff_m40_set_takes_its_corner_runs_and_tags_its_tt_values() {
    let d = data();
    let i = Inputs {
        datapath: &d.datapath,
        baseline: &d.baseline,
        bank: &d.bank,
        assumed: ASSUMED,
        exch: &d.exch,
    };
    let (ff, ratio) = corner_set(
        "params/stage2_10mhz_ff_m40.params",
        "stage2-10MHz-FFm40",
        ("FF", "-40"),
    );
    let close = |x: f64, want: f64| (x - want).abs() <= 5e-4 * want;
    let corner = pick(&i, 10e6, ("FF", "-40")).expect("FF -40");
    let tt = pick(&i, 10e6, TYPICAL).expect("TT");
    let want = (corner.e_cell.0 / tt.e_cell.0, corner.e_cell.1 / tt.e_cell.1);
    assert!(
        close(ratio.0, want.0) && close(ratio.1, want.1),
        "{ratio:?} against {want:?}"
    );
    assert!(
        (1.075..1.085).contains(&ratio.0) && (1.061..1.071).contains(&ratio.1),
        "{ratio:?}"
    );
    assert_eq!(corner.ratio, (want.1, want.0));
    assert!(
        close(corner.e_cell.0, 97.97e-15) && close(corner.e_cell.1, 189.72e-15),
        "{:?}",
        corner.e_cell
    );
    let tt_set = parse(&text("params/stage2_10mhz.params")).expect("TT");
    let d_ratio = (ff.d.lo / tt_set.d.lo, ff.d.hi / tt_set.d.hi);
    assert!(
        close(d_ratio.0, corner.d.0 / tt.d.0) && close(d_ratio.1, corner.d.1 / tt.d.1),
        "{d_ratio:?}"
    );
    assert!((1.05..1.07).contains(&d_ratio.0) && (1.05..1.07).contains(&d_ratio.1));
    let omitted = ff.omitted.as_deref().expect("omitted");
    assert!(
        omitted.contains("at FF -40 °C E_cell is 1.07..1.08x TT 25 °C's"),
        "{omitted}"
    );
}

/// A set's name gives its pick and corner, and back.
#[test]
fn a_set_name_states_its_pick_and_corner() {
    let corner = |c: &str, t: &str| (c.to_string(), t.to_string());
    assert_eq!(
        set_pick("stage2-10MHz-SS125"),
        Some((10e6, "stage2-10MHz", corner("SS", "125")))
    );
    assert_eq!(
        set_pick("stage2-1MHz"),
        Some((1e6, "stage2-1MHz", corner("TT", "25")))
    );
    assert_eq!(
        set_pick("stage2-10MHz-SSm40"),
        Some((10e6, "stage2-10MHz", corner("SS", "-40")))
    );
    assert_eq!(
        set_pick("stage2-10MHz-FFm40"),
        Some((10e6, "stage2-10MHz", corner("FF", "-40")))
    );
    assert_eq!(
        set_name("stage2-10MHz", ("FF", "-40")),
        "stage2-10MHz-FFm40"
    );
    assert_eq!(
        set_name("stage2-10MHz", ("SS", "-40")),
        "stage2-10MHz-SSm40"
    );
    for bad in [
        "stage2-20MHz",
        "stage2-10MHz-",
        "stage2-10MHzSS125",
        "stage2-10MHz-TT25",
        "stage2-10MHz-125",
    ] {
        assert_eq!(set_pick(bad), None, "{bad}");
    }
}
