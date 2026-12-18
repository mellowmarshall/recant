//! `recant profile --energy` (src/profile_energy.rs, over crates/recant-energy)
//! on real programs: every example's run lines and lifted suite
//! algorithms, each figure against a hand calculation from the profile's
//! own counts and the set's own values; #142 stage 2's multiplier table
//! reproduced from data-only pricing; what pricing control and memory does
//! to a loop kernel; a changed parameter; the [SIM]-only mark; the
//! set's label (CALIBRATED for the default 10 MHz stage-2 set, UNCALIBRATED
//! for the 1 MHz set and #142's stage-1 inputs) with its [I] inputs and the tags in both outputs;
//! the SS 125 °C (#2061) and FF −40 °C (#2063) sets on chacha20_block
//! against the TT set; and the usage errors.

use crate::profile::{LIFT_BUDGET, opts, suite_ir};
use crate::support::{Temp, csv, examples, examples_dir, recant};
use recant_ast::runs::DEFAULT_FUEL;
use recant_cli::args::{EnergyOpts, LIFT_NEEDS_CMOS_OPS};
use recant_cli::exit::Exit;
use recant_cli::profile::{Class, Level, Profile, profile};
use recant_cli::profile_energy::{SCHEMA, figure, json, table};
use recant_energy::{
    ASSUMED, Base, DEFAULT as SET, DEFAULT_PATH, Estimate, Params, Reference, Value, default_set,
    parse,
};

/// #142's stage-1 inputs (comment 6620056161; η: the columns of #142
/// stage 2's table, comment 6694706208) with the assumed class costs: an
/// UNCALIBRATED set, the one #142's multiplier table was computed from.
fn stage1_142() -> Params {
    parse(&format!(
        "calibration UNCALIBRATED stage1-142 gate-open #142's stage-1 inputs
         E_cell/E_CMOS 0.01..0.03 [I] #142 comment 6620056161
         D/E_CMOS 6..10 [I] #142 comment 6620056161
         eta 0.975,0.985,0.99,0.995 [I] #142 comment 6694706208
{ASSUMED}"
    ))
    .expect("#142's set")
}

/// The default set with its line starting `name ` replaced by `to`.
fn with_line(name: &str, to: &str) -> String {
    let from = SET
        .lines()
        .find(|l| l.starts_with(&format!("{name} ")))
        .expect(name);
    SET.replacen(from, to, 1)
}

/// The default options: the default set, N_CMOS from the counts.
const DEFAULT: EnergyOpts = EnergyOpts {
    params: None,
    cmos_ops: None,
    cmos_rv32: None,
};

/// #142's model by hand (crates/recant-energy/src/lib.rs), from `l`'s own
/// counts and `p`'s own values, every input at its low or high end: E_sys
/// over every class, and over the data classes alone.
fn hand(l: &Level, p: &Params, eta: f64, hi: bool, n_cmos: f64) -> (f64, f64) {
    let at = |v: &Value| if hi { v.hi } else { v.lo };
    let e_rev = at(&p.e_cell) + (1.0 - eta) * at(&p.d);
    let cost = |name: &str| p.costs.iter().find(|c| c.class == name).expect(name);
    for (name, base) in [("burn", Base::Cmos), ("forward", Base::Rev)] {
        assert_eq!(cost(name).base, base, "{name}: the hand form's base");
    }
    // each class on its own base: K x E_rev (rev) or K x E_CMOS (cmos)
    let priced = |c: Class, name: &str| {
        let per = match cost(name).base {
            Base::Rev => e_rev,
            Base::Cmos => 1.0,
        };
        l.get(c) as f64 * at(&cost(name).k) * per
    };
    let data = priced(Class::Forward, "forward")
        + priced(Class::Uncompute, "uncompute")
        + priced(Class::Burn, "burn");
    let steps = priced(Class::Park, "park")
        + priced(Class::Memory, "memory")
        + priced(Class::Control, "control")
        + priced(Class::Io, "io");
    ((data + steps) / n_cmos, data / n_cmos)
}

/// Equal up to rounding.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * b.abs().max(1.0)
}

/// Each figure of `f` (level `l`) is the hand calculation, at both ends
/// and every η.
fn is_hand(f: &Estimate, l: &Level, p: &Params, what: &str) {
    let n = f.n_cmos as f64;
    for a in &f.at {
        for (hi, all, data) in [
            (false, a.ratio.lo, a.data_only.lo),
            (true, a.ratio.hi, a.data_only.hi),
        ] {
            let (h_all, h_data) = hand(l, p, a.eta, hi, n);
            assert!(
                near(all, h_all),
                "{what} eta {}: {all} against {h_all}",
                a.eta
            );
            assert!(
                near(data, h_data),
                "{what} eta {}: {data} against {h_data}",
                a.eta
            );
        }
        let m = a.ratio.inverse().expect("a multiplier");
        assert!(
            near(m.lo, 1.0 / a.ratio.hi) && near(m.hi, 1.0 / a.ratio.lo),
            "{what}"
        );
    }
}

/// Every run line of every example and five lifted algorithms: at both
/// levels, N_CMOS is the forward count and each figure is the hand
/// calculation; a level that stopped has no figure. A spilled program's
/// memory steps and a loop's control steps are in the figure.
#[test]
fn every_figure_is_the_hand_calculation() {
    let p = default_set();
    let mut checked = Vec::new();
    let mut check = |pr: &Profile, what: &str| {
        for (name, l) in [("R-MIR", &pr.rmir), ("PISA-T", &pr.pisa)] {
            let what = format!("{what} {name}");
            match figure(l, &p, &DEFAULT) {
                Ok(f) => {
                    assert_eq!(f.reference, Reference::Forward, "{what}");
                    assert_eq!(f.n_cmos, l.get(Class::Forward), "{what}: N_CMOS");
                    is_hand(&f, l, &p, &what);
                    checked.push((l.get(Class::Memory), l.get(Class::Control)));
                }
                Err(why) => assert!(
                    l.stopped.is_some() && why.contains("stopped")
                        || l.get(Class::Forward) == 0 && why.contains("N_CMOS is 0"),
                    "{what}: {why}"
                ),
            }
        }
    };
    for ex in examples() {
        for r in &ex.runs {
            let file = ex.path.to_str().expect("UTF-8 path");
            let (pr, _) =
                profile(file, None, &opts(&r.start, r.fuel, r.budget), false).expect(&ex.file);
            check(&pr, &format!("{} {:?}", ex.file, r.start));
        }
    }
    let ir = Temp::with("energy.ll", suite_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    for (func, args) in [
        ("suite::bits::pop", &[0xdead_beef][..]),
        ("suite::hash::xorshift32", &[12345]),
        ("suite::checksum::crc32c_byte", &[0, 97]),
        ("suite::arith::isqrt", &[1_000_000]),
        ("suite::arith::gcd", &[12, 18]),
    ] {
        let o = opts(args, DEFAULT_FUEL, LIFT_BUDGET);
        let (pr, exit) = profile(file, Some(func), &o, false).expect(func);
        assert_eq!(exit, Exit::Ok, "{func}");
        check(&pr, func);
    }
    assert!(checked.len() >= 40, "{} figures", checked.len());
    assert!(
        checked.iter().any(|(m, _)| *m > 0),
        "a figure with memory steps"
    );
    assert!(
        checked.iter().any(|(_, c)| *c > 100),
        "a loop's control steps"
    );
}

/// The profile of an example's first run line.
fn first_line(name: &str) -> Profile {
    let ex = examples().into_iter().find(|e| e.file == name).expect(name);
    let r = &ex.runs[0];
    let file = ex.path.to_str().expect("UTF-8 path");
    profile(file, None, &opts(&r.start, r.fuel, r.budget), false)
        .expect(name)
        .0
}

/// #142 stage 2's table (comment 6694706208), "The multiplier depends
/// only on u": its rows for u = 0 (the in-place quarter round), 0.75
/// (dot_product.rc) and 0.9 (lifted kernels::qr_d), at η 0.975, 0.985,
/// 0.99, 0.995, as #142 printed them (one decimal). #142 took the 0.9 row
/// on lifted pcg_hash, the median lifted row; since #672 folds pcg_hash's
/// return-only ancilla (9 forward, 8 uncompute, u 0.889), lifted
/// kernels::qr_d has #142's exact shape (10 forward, 9 uncompute, 1
/// control, u 0.9): the multiplier depends only on u.
const TABLE_142: [(&str, [(f64, f64); 4]); 3] = [
    ("u 0", [(3.6, 6.2), (5.6, 10.0), (7.7, 14.3), (12.5, 25.0)]),
    ("u 0.75", [(2.0, 3.6), (3.2, 5.7), (4.4, 8.2), (7.1, 14.3)]),
    ("u 0.9", [(1.9, 3.3), (2.9, 5.3), (4.0, 7.5), (6.6, 13.2)]),
];

/// With #142's stage-1 inputs, data-only pricing at R-MIR (#142's model level)
/// gives #142's multipliers, to #142's rounding; pricing control and
/// memory too lowers them, by the control steps for a loop kernel.
#[test]
fn data_only_pricing_reproduces_142s_table() {
    let p = stage1_142();
    let ir = Temp::with(
        "energy142.ll",
        include_str!("../../../recant-lift-kernels/ir32/kernels.ll"),
    );
    let file = ir.path().to_str().expect("UTF-8 path");
    let o = opts(&[1, 2, 3, 4], DEFAULT_FUEL, LIFT_BUDGET);
    let qr_d = "kernels::qr_d";
    let (xs, _) = profile(file, Some(qr_d), &o, false).expect(qr_d);
    let runs = [
        first_line("chacha_quarter_round.rc"),
        first_line("dot_product.rc"),
        xs,
    ];
    for (pr, (row, want)) in runs.iter().zip(TABLE_142) {
        let f = figure(&pr.rmir, &p, &DEFAULT).expect(row);
        let u = pr.rmir.u().expect("u");
        assert_eq!(format!("u {}", (u * 1000.0).round() / 1000.0), row);
        assert_eq!(
            f.at.iter().map(|a| a.eta).collect::<Vec<_>>(),
            [0.975, 0.985, 0.99, 0.995]
        );
        for (a, (lo, hi)) in f.at.iter().zip(want) {
            let m = a.data_only.inverse().expect("multiplier");
            let ok = |x: f64, t: f64| (x - t).abs() <= 0.05 + 1e-9;
            assert!(
                ok(m.lo, lo) && ok(m.hi, hi),
                "{row} eta {}: {m:?} against {lo}-{hi}",
                a.eta
            );
            println!(
                "{row} eta {}: data only {:.2}-{:.2}, all classes {:?}",
                a.eta,
                m.lo,
                m.hi,
                a.ratio.inverse()
            );
        }
    }
    // the loop kernel: at PISA-T, 10 data operations and 79 control steps
    // (126 at #692; #770 defers the `until x0 == x2` return part)
    let sum = first_line("sum_loop.rc");
    let l = &sum.pisa;
    assert_eq!(
        (l.get(Class::Forward), l.get(Class::Control)),
        (10, 79),
        "#142 stage 2"
    );
    let f = figure(l, &p, &DEFAULT).expect("sum_loop");
    let control = p
        .costs
        .iter()
        .find(|c| c.class == "control")
        .expect("control");
    let n_ctl = l.get(Class::Control) as f64;
    // the control steps' part of E_sys/E_CMOS, on the class's own base
    let extra = |k: f64, data_only: f64| match control.base {
        Base::Rev => data_only * n_ctl * k / l.get(Class::Forward) as f64,
        Base::Cmos => n_ctl * k / f.n_cmos as f64,
    };
    for a in &f.at {
        assert!(
            near(
                a.ratio.lo - a.data_only.lo,
                extra(control.k.lo, a.data_only.lo)
            ),
            "eta {}",
            a.eta
        );
        assert!(
            near(
                a.ratio.hi - a.data_only.hi,
                extra(control.k.hi, a.data_only.hi)
            ),
            "eta {}",
            a.eta
        );
        println!(
            "sum_loop PISA-T eta {}: data only {:?}, all classes {:?}",
            a.eta,
            a.data_only.inverse(),
            a.ratio.inverse()
        );
    }
}

/// The default set with the line starting `name ` replaced by `to`.
fn changed(name: &str, to: &str) -> Params {
    parse(&with_line(name, to)).expect("parses")
}

/// A changed value changes the figure, as the hand calculation says: D
/// moves both figures; a control cost moves only the all-class figure.
#[test]
fn a_changed_parameter_changes_the_figure() {
    let base = default_set();
    let pr = first_line("sum_loop.rc");
    let l = &pr.pisa;
    let f0 = figure(l, &base, &DEFAULT).expect("stage 2");
    let d = changed("D/E_CMOS", "D/E_CMOS  12..20  [SIM]  test");
    let f1 = figure(l, &d, &DEFAULT).expect("D");
    is_hand(&f1, l, &d, "D 12..20");
    let ctl = changed("class control", "class control  step cmos 2..3  [I]  test");
    let f2 = figure(l, &ctl, &DEFAULT).expect("control");
    is_hand(&f2, l, &ctl, "control 2..3");
    for ((a0, a1), a2) in f0.at.iter().zip(&f1.at).zip(&f2.at) {
        assert!(a1.ratio.lo > a0.ratio.lo && a1.data_only.hi > a0.data_only.hi);
        assert!(a2.ratio.lo > a0.ratio.lo && a2.ratio.hi > a0.ratio.hi);
        assert_eq!(a2.data_only, a0.data_only, "control is not a data class");
    }
}

/// An input whose only source is our simulation marks every figure it
/// carries, in the estimate and both outputs; one that carries nothing
/// (a class with no steps) marks nothing; #142's set has no such input.
#[test]
fn a_sim_only_input_is_marked() {
    let pr = first_line("chacha_quarter_round.rc");
    let three = "E_cell/E_CMOS, D/E_CMOS, eta";
    let sim = changed("D/E_CMOS", "D/E_CMOS  6.2  [SIM]  test");
    let f = figure(&pr.rmir, &sim, &DEFAULT).expect("sim");
    assert_eq!(f.sim_only, ["E_cell/E_CMOS", "D/E_CMOS", "eta"]);
    let t = table(&pr, &sim, "sim.params", &DEFAULT);
    let mark = format!("  [SIM]-only in: {three}\n");
    assert_eq!(t.matches(&mark).count(), 2, "{t}");
    assert!(
        t.contains("D/E_CMOS [SIM]") && t.contains("eta [SIM on I]"),
        "{t}"
    );
    let j = json(&pr, &sim, "sim.params", &DEFAULT);
    let names = "\"sim_only\":[\"E_cell/E_CMOS\",\"D/E_CMOS\",\"eta\"]";
    assert_eq!(j.matches(names).count(), 2, "{j}");
    let park = changed("class park", "class park  step rev 1  [SIM]  test");
    assert_eq!(pr.rmir.get(Class::Park), 0);
    let f = figure(&pr.rmir, &park, &DEFAULT).expect("park");
    assert_eq!(f.sim_only, ["E_cell/E_CMOS", "D/E_CMOS", "eta"]);
    assert!(table(&pr, &park, "p", &DEFAULT).contains(&mark));
    let f = figure(&pr.rmir, &stage1_142(), &DEFAULT).expect("#142");
    assert!(f.sim_only.is_empty(), "{:?}", f.sim_only);
}

/// Every output of the default set is labelled CALIBRATED (stage2-10MHz,
/// sim inputs; gate closed), each η row and each figure, names the [I]
/// inputs that still carry it (class costs and composition assumptions),
/// states the set's omitted costs,
/// and lists exactly the inputs that carry it, each with its tag: a
/// spilled program's memory cost, a loop's control cost, never a class with
/// no steps. The 1 MHz set and #142's set are labelled UNCALIBRATED. The
/// binary prints the
/// library's outputs.
#[test]
fn every_output_is_labelled_and_tagged() {
    let p = default_set();
    let ex = examples()
        .into_iter()
        .find(|e| e.file == "spill_call.rc")
        .expect("spill_call");
    let r = &ex.runs[0];
    let file = ex.path.to_str().expect("UTF-8 path");
    let (pr, _) = profile(file, None, &opts(&r.start, r.fuel, r.budget), false).expect("spill");
    assert!(pr.pisa.get(Class::Memory) > 0 && pr.rmir.get(Class::Memory) == 0);
    let t = table(&pr, &p, DEFAULT_PATH, &DEFAULT);
    assert!(
        t.starts_with(&format!(
            "energy of {file}: CALIBRATED (stage2-10MHz; gate closed;"
        )),
        "{t}"
    );
    let rows = t
        .lines()
        .filter(|l| l.starts_with("  0."))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2 * p.eta.0.len(), "{t}");
    assert!(rows.iter().all(|l| l.ends_with(" CALIBRATED")), "{t}");
    let omitted = "\nomitted from every figure: instruction fetch and decode";
    assert!(t.contains(omitted), "{t}");
    // the 10 MHz set adds the measured memory class's assume lines (#996)
    let composition = recant_energy::calibrate::ASSUMPTIONS;
    let names: Vec<String> = composition
        .iter()
        .chain(&recant_energy::exch::ASSUMPTIONS)
        .map(|(n, _)| format!("assume {n}"))
        .collect();
    let assumes: String = names.iter().map(|n| format!(", {n}")).collect();
    let assumes_1: String = composition
        .iter()
        .map(|(n, _)| format!(", assume {n}"))
        .collect();
    let tagged: String = names.iter().map(|n| format!(", {n} [I]")).collect();
    let label = "  label: CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward";
    // the measured memory class is [SIM on I]: no row's label names it
    let label_10 = format!("{label}, class control{assumes}\n");
    assert_eq!(t.matches(&label_10).count(), 2, "{t}");
    assert!(!t.contains("class memory, class control"), "{t}");
    let one = parse(include_str!(
        "../../../recant-energy/params/stage2_1mhz.params"
    ))
    .expect("1 MHz");
    let m = table(&pr, &one, "stage2_1mhz.params", &DEFAULT);
    assert!(
        m.starts_with(&format!(
            "energy of {file}: UNCALIBRATED (stage2-1MHz; gate open;"
        )),
        "{m}"
    );
    let label_1 = "  label: UNCALIBRATED (stage2-1MHz, sim inputs; gate open); [I]: class forward";
    assert!(
        m.contains(&format!(
            "{label_1}, class memory, class control{assumes_1}\n"
        )),
        "{m}"
    );
    let u = table(&pr, &stage1_142(), "142.params", &DEFAULT);
    assert!(
        u.starts_with(&format!("energy of {file}: UNCALIBRATED (stage1-142;")),
        "{u}"
    );
    assert!(
        u.contains("  label: UNCALIBRATED (stage1-142, assumed inputs; gate open); [I]: E_cell/E_CMOS, D/E_CMOS, eta, class forward, class control\n"),
        "{u}"
    );
    let inputs = "E_cell/E_CMOS [SIM on I], D/E_CMOS [SIM on I], eta [SIM on I], class forward [I]";
    let want_r = format!("  carried by: {inputs}, class control [I]{tagged}\n");
    let want_p =
        format!("  carried by: {inputs}, class memory [SIM on I], class control [I]{tagged}\n");
    assert!(
        t.contains(&format!(
            "counts: forward 4, uncompute 0, burn 0, park 0, memory 0, control 5, io 0\n{}",
            ""
        )),
        "{t}"
    );
    assert_eq!(
        (t.matches(&want_r).count(), t.matches(&want_p).count()),
        (1, 1),
        "{t}"
    );
    // each class with steps has its part per eta, from the estimate
    let f = figure(&pr.pisa, &p, &DEFAULT).expect("PISA-T");
    let k = f
        .counts
        .iter()
        .position(|(c, _)| c == "memory")
        .expect("memory");
    let parts: Vec<String> =
        f.at.iter()
            .map(|a| format!("{:.3}-{:.3}", a.by_class[k].lo, a.by_class[k].hi))
            .collect();
    let line = format!(
        "    {:<10} {:>8} steps  {}\n",
        "memory",
        f.counts[k].1,
        parts.join("  ")
    );
    assert_eq!(t.matches(&line).count(), 1, "{line}{t}");
    assert_eq!(
        t.matches("    park ").count(),
        0,
        "no line for a class with no steps"
    );
    let j = json(&pr, &p, DEFAULT_PATH, &DEFAULT);
    assert!(
        j.starts_with(&format!(
            "{{\"schema\":\"{SCHEMA}\",\"calibration\":\"CALIBRATED\",\"set\":\"stage2-10MHz\",\"gate\":\"closed\",\"omitted\":\"instruction fetch"
        )),
        "{j}"
    );
    let fig = "\"figure\":{\"calibration\":\"CALIBRATED\",\"assumed\":[\"class forward\",";
    assert_eq!(j.matches(fig).count(), 2, "{j}");
    let tag = |n: &str| format!("{{\"name\":\"{n}\",\"tag\":\"I\"}}");
    let sim = |n: &str| format!("{{\"name\":\"{n}\",\"tag\":\"SIM on I\"}}");
    let carried = |extra: &str| {
        let names = ["E_cell/E_CMOS", "D/E_CMOS", "eta"].map(sim).join(",");
        let assumed: String = recant_energy::calibrate::ASSUMPTIONS
            .iter()
            .chain(&recant_energy::exch::ASSUMPTIONS)
            .map(|(n, _)| format!(",{}", tag(&format!("assume {n}"))))
            .collect();
        format!(
            "\"carried_by\":[{names},{}{extra},{}{assumed}]",
            tag("class forward"),
            tag("class control")
        )
    };
    assert!(j.contains(&carried("")), "{j}");
    assert!(
        j.contains(&carried(&format!(",{}", sim("class memory")))),
        "{j}"
    );
    let store = csv(&r.start);
    let args = ["profile", file, "--store", &store, "--energy"];
    let b = recant(&args);
    assert_eq!((b.code, b.out), (Exit::Ok, t));
    let b = recant(&[&args[..], &["--json"]].concat());
    assert_eq!((b.code, b.out), (Exit::Ok, j));
}

/// `--energy --lift` without `--cmos-ops` is refused (a lifted forward
/// count is not the CMOS count) and accepted with it, which gives N_CMOS
/// for both levels; `--params` reads a set from a file; a level that
/// stops has no figure, and says why.
#[test]
fn reference_count_params_file_and_stops() {
    let ir = Temp::with("energy_ref.ll", suite_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let lifted = [
        "profile",
        file,
        "--lift",
        "suite::hash::xorshift32",
        "--store",
        "7",
    ];
    // without the CMOS count, a lifted figure would rest on a known-wrong
    // reference count: refused, with nothing printed
    for json in [&[][..], &["--json"]] {
        let r = recant(&[&lifted[..], &["--energy"], json].concat());
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(
            r.out.is_empty() && r.err.contains(LIFT_NEEDS_CMOS_OPS),
            "{r:?}"
        );
    }
    let r = recant(&[&lifted[..], &["--energy", "--cmos-ops", "3", "--json"]].concat());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(
        r.out
            .matches("\"n_cmos\":3,\"n_cmos_from\":\"given\"")
            .count(),
        2,
        "{r:?}"
    );
    let ex = examples_dir().join("sum_loop.rc");
    let f = ex.to_str().expect("UTF-8 path");
    let set = Temp::with(
        "doubled.params",
        &with_line("D/E_CMOS", "D/E_CMOS  12..20  [SIM]  test"),
    );
    let s = set.path().to_str().expect("UTF-8 path");
    let r = recant(&[
        "profile", f, "--store", "0,0,5", "--budget", "8", "--energy", "--params", s,
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.contains(&format!("parameters: {s}\n")) && r.out.contains("12..20"),
        "{r:?}"
    );
    let r = recant(&[
        "profile", f, "--store", "0,0,5", "--budget", "3", "--energy",
    ]);
    assert_eq!(r.code, Exit::Stop, "{r:?}");
    assert!(
        r.out.contains("R-MIR: no figure: the run stopped (fuel)"),
        "{r:?}"
    );
    assert!(r.out.contains("PISA-T: N_CMOS = 10 "), "{r:?}");
}

/// `--params` and `--cmos-ops` need `--energy`; a set that leaves a class
/// unpriced, prices a class the profile does not count, or has a value
/// with no tag or no source is a usage error, before anything runs.
#[test]
fn energy_usage_errors() {
    let ex = examples_dir().join("chacha_quarter_round.rc");
    let f = ex.to_str().expect("UTF-8 path");
    for bad in [
        &["--params", "x"][..],
        &["--cmos-ops", "3"],
        &["--energy", "--cmos-ops", "x"],
        &["--energy", "--cmos-ops", "0"],
    ] {
        let r = recant(&[&["profile", f][..], bad].concat());
        assert_eq!(r.code, Exit::Usage, "{bad:?}: {r:?}");
    }
    let e = "E_cell/E_CMOS";
    let cases = [
        (with_line("class memory", ""), "class `memory` has no cost"),
        (
            format!("{SET}\nclass spill step rev 1 [I] x\n"),
            "class `spill` is priced but not counted",
        ),
        (with_line("eta", "eta  0.98  the bank"), "is not a tag"),
        (
            with_line("class memory", "class memory step rev 1.14..1.29 [I]"),
            "no source",
        ),
        (
            with_line(e, "E_cell/E_CMOS  0.03..0.01  [SIM]  x"),
            "the low end is above the high end",
        ),
        (
            with_line(e, "E_cell/E_CMOS  0.01...5  [SIM]  x"),
            "is not a finite number",
        ),
        (
            with_line(e, "E_cell/E_CMOS  0.01  [SIM] [I] x"),
            "a second tag `[I]`",
        ),
        (
            with_line("eta", "eta  0.985,0.985  [SIM]  x"),
            "eta `0.985` is given twice",
        ),
        (
            with_line(
                "calibration",
                "calibration  CALIBRATED  stage2-10MHz  gate-open  x",
            ),
            "a CALIBRATED set needs the simulation gate closed",
        ),
        (
            with_line(
                "calibration",
                "calibration  CALIBRATED  closed-test  gate-closed  x",
            )
            .replacen(
                SET.lines().find(|l| l.starts_with("D/E_CMOS ")).expect("D"),
                "D/E_CMOS  1  [I]  x",
                1,
            ),
            "`D/E_CMOS` is [I]: a CALIBRATED set takes",
        ),
        (with_line("calibration", ""), "no `calibration` line"),
    ];
    for (text, why) in cases {
        let t = Temp::with("bad.params", &text);
        let r = recant(&[
            "profile",
            f,
            "--energy",
            "--params",
            t.path().to_str().expect("UTF-8"),
        ]);
        assert_eq!(r.code, Exit::Usage, "{why}: {r:?}");
        assert!(r.err.contains(why) && r.out.is_empty(), "{why}: {r:?}");
    }
}

/// The number after the first `key` in `text` at or after `from`.
fn number_after(text: &str, from: usize, key: &str) -> f64 {
    let at = text[from..]
        .find(key)
        .unwrap_or_else(|| panic!("{key}: {text}"))
        + from
        + key.len();
    let n: String = text[at..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || "+-.e".contains(*c))
        .collect();
    n.parse()
        .unwrap_or_else(|_| panic!("{key} at {at}: {text}"))
}

/// A low and a high end.
type Ends = (f64, f64);

/// The E_cell/E_CMOS and D/E_CMOS ends of a `--json` figure's set, and each
/// η with its `forward` class range, both levels in order.
fn forward_by_eta(out: &str) -> (Ends, Ends, Vec<(f64, Ends)>) {
    let value = |name: &str| {
        let key = format!("{{\"name\":\"{name}\",\"low\":");
        let at = out.find(&key).unwrap_or_else(|| panic!("{name}: {out}"));
        (
            number_after(out, at, &key),
            number_after(out, at, "\"high\":"),
        )
    };
    let mut rows = Vec::new();
    let mut from = 0;
    while let Some(k) = out[from..].find("{\"eta\":") {
        let at = from + k;
        let fwd = out[at..].find("\"forward\":[").expect("forward") + at;
        rows.push((
            number_after(out, at, "{\"eta\":"),
            (
                number_after(out, fwd, "\"forward\":["),
                number_after(out, fwd, ","),
            ),
        ));
        from = fwd;
    }
    (value("E_cell/E_CMOS"), value("D/E_CMOS"), rows)
}

/// The forward ranges at each η of a corner set and of the TT set.
type ByEta = Vec<(f64, Ends, Ends)>;

/// The corner set `file` (`name`) on the real binary against the TT set:
/// chacha20_block's forward operations, less their clock loss (1 − η)·D at
/// each η, scale by one E_cell ratio at each end, the ratio of the sets'
/// E_cell/E_CMOS (given back); the figure is UNCALIBRATED with the gate
/// open, and its [I] TT values (η, r, E_CMOS) are reported in both outputs.
/// Gives the ratio and each η with its forward range at the corner and at
/// TT.
fn corner_set_energy(file: &str, name: &str, sram_vt_tt: bool) -> (Ends, ByEta) {
    let ex = examples_dir().join("scoped/chacha20_block.rc");
    let f = ex.to_str().expect("UTF-8 path");
    let src = std::fs::read_to_string(f).expect("the example");
    let run = recant_ast::runs::runs(&src)
        .expect("run lines")
        .swap_remove(0);
    let (store, budget) = (csv(&run.start), run.budget.to_string());
    let root = examples_dir().join("../../../crates/recant-energy/params");
    let set = |file: &str| root.join(file).to_str().expect("UTF-8 path").to_owned();
    let (tt_file, c_file) = (set("stage2_10mhz.params"), set(file));
    let energy = |params: &str, json: bool| {
        let mut args = vec![
            "profile", f, "--store", &store, "--budget", &budget, "--energy", "--params", params,
        ];
        if json {
            args.push("--json");
        }
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        r.out
    };
    let (tt, c) = (energy(&tt_file, true), energy(&c_file, true));
    let label = format!("\"calibration\":\"UNCALIBRATED\",\"set\":\"{name}\",\"gate\":\"open\"");
    assert!(c.contains(&label), "{c}");
    for i in [
        "\"assume corner-r-tt\"",
        "\"assume corner-cmos-tt\"",
        "{\"name\":\"eta\",\"tag\":\"I\"}",
    ] {
        assert!(c.contains(i), "{i}: {c}");
        assert!(!tt.contains(i), "{i}: {tt}");
    }
    assert_eq!(
        c.contains("\"assume corner-sram-vt-tt\""),
        sram_vt_tt,
        "{c}"
    );
    assert!(!tt.contains("\"assume corner-sram-vt-tt\""), "{tt}");
    let (e_tt, d_tt, rows_tt) = forward_by_eta(&tt);
    let (e_c, d_c, rows_c) = forward_by_eta(&c);
    let ratio = (e_c.0 / e_tt.0, e_c.1 / e_tt.1);
    assert_eq!(rows_tt.len(), 6, "{tt}");
    assert_eq!(rows_c.len(), rows_tt.len(), "{c}");
    let mut by_eta = Vec::new();
    for ((eta, ft), (eta_c, fc)) in rows_tt.iter().zip(&rows_c) {
        assert_eq!(eta, eta_c);
        let l = 1.0 - eta;
        let own = |f: f64, d: f64| f - l * d;
        let lo = own(fc.0, d_c.0) / own(ft.0, d_tt.0);
        let hi = own(fc.1, d_c.1) / own(ft.1, d_tt.1);
        assert!(
            (lo - ratio.0).abs() < 1e-9 && (hi - ratio.1).abs() < 1e-9,
            "eta {eta}: {lo} {hi} against {ratio:?}"
        );
        by_eta.push((*eta, *fc, *ft));
    }
    let text = energy(&c_file, false);
    let label = format!("label: UNCALIBRATED ({name}, assumed inputs; gate open); [I]: eta, ");
    assert!(text.contains(&label), "{text}");
    if sram_vt_tt {
        assert!(
            text.contains("assume corner-r-tt, assume corner-cmos-tt, assume corner-sram-vt-tt"),
            "{text}"
        );
    } else {
        assert!(
            text.contains("assume corner-r-tt, assume corner-cmos-tt")
                && !text.contains("assume corner-sram-vt-tt"),
            "{text}"
        );
    }
    (ratio, by_eta)
}

/// The SS 125 °C set (#2061, #2098): the E_cell ratio is the table's (5.95 at
/// the low end, 5.58 at the high end), and the forward figure rises at every
/// η.
#[test]
fn profile_energy_prices_chacha20_block_at_ss125_from_the_corner_runs() {
    let (ratio, by_eta) =
        corner_set_energy("stage2_10mhz_ss125.params", "stage2-10MHz-SS125", false);
    assert!(
        (5.94..5.96).contains(&ratio.0) && (5.57..5.59).contains(&ratio.1),
        "E_cell ratio {ratio:?}"
    );
    for (eta, fs, ft) in by_eta {
        assert!(fs.0 > ft.0 && fs.1 > ft.1, "eta {eta}: {fs:?} {ft:?}");
    }
}

/// The FF −40 °C set (#2063): the E_cell ratio is the table's at this
/// corner (1.080 at the low end, 1.066 at the high end), and with D up
/// too (1.06) the forward figure rises at every η.
#[test]
fn profile_energy_prices_chacha20_block_at_ff_m40_from_the_corner_runs() {
    let (ratio, by_eta) =
        corner_set_energy("stage2_10mhz_ff_m40.params", "stage2-10MHz-FFm40", true);
    assert!(
        (1.075..1.085).contains(&ratio.0) && (1.061..1.071).contains(&ratio.1),
        "E_cell ratio {ratio:?}"
    );
    for (eta, ff, ft) in by_eta {
        assert!(ff.0 > ft.0 && ff.1 > ft.1, "eta {eta}: {ff:?} {ft:?}");
    }
}
