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
//! with its own assumptions.

use recant_energy::calibrate::{
    ASSUMPTIONS, Inputs, PICKS, REGISTERS, SLICE_LEVELS, WORD_LEVELS, gate_closed, pick, stage2,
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
        let want = stage2(&i, hz, name).expect(name);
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
        assert_eq!(gate_closed(hz), closed, "{file}");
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
    let p = pick(&i, 10e6).expect("10 MHz");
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
    assert!(pick(&i, 1e6).expect("1 MHz").memory.is_none());
}
