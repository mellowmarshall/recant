//! The calibrated sets (issue #23) against their measured tables: each
//! committed set is what `recant-calibrate` writes now (no hand edit); each
//! pick's E_cell, D and η come from that pick's own rows, recomputed here
//! from the tables by the composition `crates/recant-energy/src/calibrate.rs`
//! states; and the class costs are the assumed set's, [I], exactly.

use recant_energy::calibrate::{Inputs, PICKS, REGISTERS, WORD_BITS, stage2};
use recant_energy::measured::Table;
use recant_energy::{ASSUMED, Params, Tag, assumed, parse};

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
}

fn data() -> Data {
    Data {
        datapath: table("data/lal2_datapath.tsv", "unit"),
        baseline: table("data/baseline_a.tsv", "workload"),
        bank: table("data/bank_eta.tsv", "kind"),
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
        let e_lo = WORD_BITS * slice + REGISTERS * WORD_BITS * rf.num("own_j").unwrap();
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
/// the assumed set's line, [I], unchanged.
#[test]
fn the_tags_say_what_is_measured() {
    let costs = assumed();
    assert!(costs.iter().all(|c| c.k.tag == Tag::I));
    for (_, _, file) in PICKS {
        let p = parse(&text(file)).expect(file);
        assert!(p.calibration.calibrated, "{file}");
        for v in [&p.e_cell, &p.d, &p.eta.1] {
            assert_eq!(v.tag, Tag::SimOnI, "{file}: {}", v.source);
        }
        assert_eq!(p.costs, costs, "{file}");
    }
}
