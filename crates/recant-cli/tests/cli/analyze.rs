//! `recant analyze` (src/analyze.rs states the rules) on real programs:
//! the ChaCha quarter round is Tier A; sum_loop.rc is control-dominated
//! at PISA-T with its loop lines as the top cost sites; per-procedure
//! attribution against counts derived independently (calls times the
//! callee's code) and summing to `recant profile`'s totals at both levels
//! for every example and lifted algorithms, a recursive procedure's steps
//! counted once; every step has a source line;
//! and the JSON schema.

use crate::profile::{LIFT_BUDGET, opts, suite_ir};
use crate::support::{Temp, examples, examples_dir, recant};
use recant_ast::runs::DEFAULT_FUEL;
use recant_cli::analyze::{Analysis, Counts, Tier, analyze, tier};
use recant_cli::analyze_json::{SCHEMA, json, procs};
use recant_cli::args::{EnergyOpts, RunOpts};
use recant_cli::exit::Exit;
use recant_cli::profile::{CLASS_COUNT, Class, profile};
use recant_energy::{DEFAULT_PATH, default_set};

/// The default options: the default set, N_CMOS from the counts.
const DEFAULT: EnergyOpts = EnergyOpts {
    params: None,
    cmos_ops: None,
    cmos_rv32: None,
};

/// The analysis of an example's first run line.
fn first_line(name: &str) -> (Analysis, String) {
    let ex = examples().into_iter().find(|e| e.file == name).expect(name);
    let r = &ex.runs[0];
    let file = ex.path.to_str().expect("UTF-8 path");
    let (a, exit) = analyze(file, None, false, &opts(&r.start, r.fuel, r.budget)).expect(name);
    assert_eq!(exit, Exit::Ok, "{name}");
    (a, ex.src)
}

/// The tier of procedure `name` at each level (R-MIR, PISA-T).
fn tiers(a: &Analysis, name: &str) -> Vec<Tier> {
    let p = default_set();
    [(&a.rmir, &a.profile.rmir), (&a.pisa, &a.profile.pisa)]
        .iter()
        .map(|(at, l)| {
            let pf = procs(a, at, l, &p, &DEFAULT);
            let pf = pf.into_iter().find(|f| f.name == name).expect(name);
            let f = pf.figure.expect("a figure");
            tier(&f).expect("a multiplier").0
        })
        .collect()
}

/// The 1-based line of `src` whose trimmed text starts with `text`.
fn line_of(src: &str, text: &str) -> u32 {
    let k = src.lines().position(|l| l.trim().starts_with(text));
    k.map(|k| k as u32 + 1).expect(text)
}

/// The steps of one class.
fn class(cs: &Counts, c: Class) -> u64 {
    cs[c as usize]
}

/// The ChaCha quarter round, in place, pays over the whole parameter
/// range at both levels: Tier A, with no cost site.
#[test]
fn chacha_quarter_round_is_tier_a() {
    let (a, _) = first_line("chacha_quarter_round.rc");
    assert_eq!(tiers(&a, "main"), [Tier::A, Tier::A]);
    let p = default_set();
    let pf = procs(&a, &a.pisa, &a.profile.pisa, &p, &DEFAULT);
    assert!(pf.iter().all(|f| f.sites.is_empty()), "Tier A has no sites");
}

/// sum_loop.rc: 10 data operations and 126 PISA-T control steps (#692
/// branches `from x0 == 0` directly on `x0`, dropping `from` from 39 to 9
/// steps). With control steps priced as CMOS instructions
/// (params/assumed.params, the upper bound), `main` is Tier B at R-MIR
/// (21 control steps against N_CMOS 10) and not Tier A at PISA-T, and its
/// two most costly lines are `until` (loop control, 76 steps) and
/// `procedure add` (call overhead, 20 steps). At R-MIR every line has the
/// steps the lowering's map gives it.
#[test]
fn sum_loop_is_control_dominated_at_its_loop_lines() {
    let (a, src) = first_line("sum_loop.rc");
    let t = tiers(&a, "main");
    assert_eq!(t[0], Tier::B, "R-MIR: 10 data operations, 21 control");
    assert!(matches!(t[1], Tier::B | Tier::Depends), "PISA-T: {t:?}");
    let p = default_set();
    let pf = procs(&a, &a.pisa, &a.profile.pisa, &p, &DEFAULT);
    let main = pf.iter().find(|f| f.name == "main").expect("main");
    let top: Vec<(u32, &str)> = main
        .sites
        .iter()
        .take(2)
        .map(|s| (s.line, s.kind))
        .collect();
    let (proc_add, until) = (line_of(&src, "procedure add"), line_of(&src, "until x0"));
    assert_eq!(top, [(until, "loop control"), (proc_add, "call overhead")]);
    // R-MIR, main inclusive: the loop's entry jump and 4 returns at the
    // `from` line, 5 exit tests at `until`, 5 calls, add's 5 updates and
    // 5 ends at its name, main's end at its name
    let at = |text: &str| {
        let n = line_of(&src, text);
        a.rmir.lines.get(&(None, n)).copied().unwrap_or_default()
    };
    let control = |text: &str| class(&at(text), Class::Control);
    let forward = |text: &str| class(&at(text), Class::Forward);
    assert_eq!(control("from x0"), 5);
    assert_eq!(control("until x0"), 5);
    assert_eq!(control("call add"), 5);
    assert_eq!(control("procedure add"), 5);
    assert_eq!(control("procedure main"), 1);
    assert_eq!((forward("x0 += 1"), forward("x1 += x0")), (5, 5));
    // PISA-T, main inclusive, by hand from `recant build sum_loop.rc`:
    // `from`: direct `CBNZ r1` on each of 5 entries (5) and `BRA` on each
    // of 4 returns (4), with no condition compute/clear (#692): 9.
    // `until`: the return part is deferred, so the way out falls through
    // and the exit test is `x0 ^ x2` (#770): its tail code and BNZ (2 + 1)
    // 5 times, the return part's CBRA and head code (1 + 2) 4 times, the
    // way out's head code (2): 29 (76 before #770). `call add`: two ADDI
    // r31 and the SWAPBR, met twice, per call: 20. `procedure add`: its
    // entry and exit SWAPBR, ADDI r31 and NEG r31, per call: 20.
    // `procedure main`: HALT.
    let pisa = |text: &str| {
        let n = line_of(&src, text);
        let cs = a.pisa.lines.get(&(None, n)).copied().unwrap_or_default();
        class(&cs, Class::Control)
    };
    let lines = [
        "from x0",
        "until x0",
        "call add",
        "procedure add",
        "procedure main",
    ];
    assert_eq!(lines.map(pisa), [9, 29, 20, 20, 1]);
}

/// The procedure `add` of sum_loop.rc and `dot` of dot_product.rc (one
/// `call`, one `uncall`: its inverted code), from counts derived without
/// the analyzer: at R-MIR, each activation runs the body and its one
/// block end; at PISA-T, each runs the target's straight-line code, from
/// its entry to its exit label.
#[test]
fn a_callee_owns_its_activations_steps() {
    for (name, callee, calls, body) in [
        ("sum_loop.rc", "add", 5, 1),
        ("dot_product.rc", "dot", 2, 3),
    ] {
        let (a, src) = first_line(name);
        let i = a.names.iter().position(|(_, n)| n == callee).expect(callee);
        let id = a.names[i].0;
        let own = a.rmir.own[&id];
        assert_eq!(
            own.iter().sum::<u64>(),
            calls * (body + 1),
            "{name} R-MIR {own:?}"
        );
        assert_eq!(class(&own, Class::Control), calls, "{name}: the ends");
        let m =
            recant_mir::lower::lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
        let c = recant_mir::wf::check(&m).expect("checks");
        let b = recant_backend::compile(&c).expect("compiles");
        let k = id.expect("a procedure");
        let mut size = 0;
        for d in [recant_mir::ir::Dir::Forward, recant_mir::ir::Dir::Backward] {
            let t = recant_backend::Target::Proc(k, d);
            let (Some(e), Some(x)) = (
                b.program.labels.get(&t.entry()),
                b.program.labels.get(&t.exit()),
            ) else {
                continue;
            };
            size += u64::from(x - e + 1);
        }
        // sum_loop calls add 5 times forward; dot_product runs dot once
        // each way, so `size` is both targets' code
        let runs = if name == "sum_loop.rc" { calls } else { 1 };
        let pisa_own: u64 = a.pisa.own[&id].iter().sum();
        assert_eq!(pisa_own, runs * size, "{name} PISA-T");
        assert_eq!(a.pisa.inclusive[&id], a.pisa.own[&id], "{name}: a leaf");
    }
}

/// fibonacci.rc with n = 4: `fib` recurses 5 deep, and each of its steps
/// counts to it once (src/analyze.rs, Attribution). By hand from the
/// source: a recursive activation runs its first block's end, the else
/// arm's 4 statements (the call among them), the arm's end and the
/// join's end (7 steps, 3 of them data operations); the last activation
/// runs the end, the then arm's 2 updates, its end and the join's end (5,
/// 2 data). So `fib`'s inclusive R-MIR steps are 4 × 7 + 5 = 33: forward
/// 14, control 19. At both levels they are the run's totals less
/// `main`'s own steps.
#[test]
fn a_recursive_procedure_counts_each_step_once() {
    let (a, _) = first_line("fibonacci.rc");
    let fib = a.names.iter().find(|(_, n)| n == "fib").expect("fib").0;
    assert_eq!(a.rmir.inclusive[&fib], [14, 0, 0, 0, 0, 19, 0]);
    for (at, l) in [(&a.rmir, &a.profile.rmir), (&a.pisa, &a.profile.pisa)] {
        let main = at.own[&None];
        let rest: Vec<u64> = l.classes.iter().zip(&main).map(|(t, m)| t - m).collect();
        assert_eq!(at.inclusive[&fib].to_vec(), rest);
    }
}

/// Every run line of every example and five lifted algorithms: at each
/// finished or stopped level, the procedures' own steps add up to
/// `recant profile`'s totals, `main`'s inclusive steps are those totals,
/// a procedure's inclusive steps are at least its own, and every step
/// has a source line.
#[test]
fn attribution_adds_up_to_the_profile() {
    let mut checked = 0;
    let mut check = |a: &Analysis, file: &str, lift: Option<&str>, o: &RunOpts, what: &str| {
        let (p, _) = profile(file, lift, o, false).expect(what);
        for (name, at, l) in [("R-MIR", &a.rmir, &p.rmir), ("PISA-T", &a.pisa, &p.pisa)] {
            let what = format!("{what} {name}");
            assert_eq!(
                &a.profile.rmir.classes, &p.rmir.classes,
                "{what}: the same run"
            );
            let sum = at.own.values().fold([0; CLASS_COUNT], |mut s, c| {
                s.iter_mut().zip(c).for_each(|(x, y)| *x += y);
                s
            });
            assert_eq!(sum, l.classes, "{what}: own steps add up");
            assert_eq!(
                at.inclusive.get(&None).copied().unwrap_or_default(),
                l.classes,
                "{what}: main"
            );
            let all = at.inclusive.get(&None).copied().unwrap_or_default();
            for (q, own) in &at.own {
                let inc = at.inclusive[q];
                assert!(own.iter().zip(&inc).all(|(o, i)| o <= i), "{what}: {q:?}");
                // a step counts once per distinct procedure on the stack
                assert!(
                    inc.iter().zip(&all).all(|(i, m)| i <= m),
                    "{what}: {q:?} past main"
                );
            }
            let lines = at.lines.iter().filter(|((q, _), _)| q.is_none());
            let by_line = lines.fold([0; CLASS_COUNT], |mut s, (_, c)| {
                s.iter_mut().zip(c).for_each(|(x, y)| *x += y);
                s
            });
            assert_eq!(by_line, l.classes, "{what}: main's lines add up");
            assert!(
                at.lines.keys().all(|(_, n)| *n > 0),
                "{what}: a step with no line"
            );
            checked += 1;
        }
    };
    for ex in examples() {
        for r in &ex.runs {
            let file = ex.path.to_str().expect("UTF-8 path");
            let o = opts(&r.start, r.fuel, r.budget);
            let what = format!("{} {:?}", ex.file, r.start);
            let (a, _) = analyze(file, None, false, &o).expect(&what);
            check(&a, file, None, &o, &what);
        }
    }
    let ir = Temp::with("analyze.ll", suite_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    for (func, args) in [
        ("suite::bits::pop", &[0xdead_beef][..]),
        ("suite::hash::xorshift32", &[12345]),
        ("suite::checksum::crc32c_byte", &[0, 97]),
        ("suite::arith::gcd", &[12, 18]),
    ] {
        let o = opts(args, DEFAULT_FUEL, LIFT_BUDGET);
        let (a, exit) = analyze(file, Some(func), false, &o).expect(func);
        assert_eq!(exit, Exit::Ok, "{func}");
        assert!(a.lines_of.contains(func), "{func}: {}", a.lines_of);
        check(&a, file, Some(func), &o, func);
    }
    assert!(checked >= 60, "{checked} levels");
}

/// The JSON schema (src/analyze_json.rs) of sum_loop.rc: the binary
/// prints the library's analysis; the keys come in the schema's order;
/// every figure says CALIBRATED with the default set's name and the
/// gate's state (closed at 10 MHz), with its [I] inputs; and `--lift` without `--cmos-ops` is
/// a usage error.
#[test]
fn json_schema() {
    let file = examples_dir().join("sum_loop.rc");
    let f = file.to_str().expect("UTF-8 path");
    let r = recant(&["analyze", f, "--store", "0,0,5", "--budget", "8", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let (a, _) = first_line("sum_loop.rc");
    let ps = default_set();
    assert_eq!(r.out, json(&a, &ps, DEFAULT_PATH, &DEFAULT));
    let first_eta = *ps.eta.0.first().expect("default param set has eta points");
    let first_cost = format!("\"cost\":[{{\"eta\":{first_eta},\"ratio\":[");
    let keys = [
        "{\"schema\":",
        SCHEMA,
        "\"calibration\":\"CALIBRATED\",\"set\":\"stage2-10MHz\",\"gate\":\"closed\",\"omitted\":\"instruction fetch",
        "\"file\":",
        "\"lift\":null",
        "\"params\":",
        "\"lines_of\":",
        "\"erasure_sites\":[],",
        "\"levels\":{",
        "\"rmir\":{\"totals\":{\"forward\":10,",
        "\"stopped\":null,\"procs\":[",
        "{\"name\":\"main\",\"own\":{",
        "\"inclusive\":{",
        "\"figure\":{\"calibration\":\"CALIBRATED\",\"assumed\":[\"class forward\",\"class control\",\"assume levels-7/4\",",
        "\"n_cmos\":10,",
        "\"why_none\":null,\"tier\":\"B\",\"m_low\":",
        "\"m_high\":",
        "\"eta_breakeven\":",
        "\"sites\":[{\"line\":",
        "{\"name\":\"unused\"",
        "\"figure\":null,\"why_none\":\"N_CMOS is 0",
        "\"tier\":null",
        // control 126 before #770 defers the `until x0 == x2` return part
        "\"pisa\":{\"totals\":{\"forward\":10,\"uncompute\":0,\"burn\":0,\"park\":0,\"memory\":0,\"control\":79,\"io\":0}",
        "\"tier\":\"B\"",
        "\"sites\":[{\"line\":",
        "\"text\":\"until x0 == x2\",\"rust\":null,\"kind\":\"loop control\",\"counts\":{",
        first_cost.as_str(),
        "\"share\":",
    ];
    let mut at = 0;
    for k in keys {
        let found = r.out[at..]
            .find(k)
            .unwrap_or_else(|| panic!("`{k}` after {at}:\n{}", r.out));
        at += found + k.len();
    }
    let ir = Temp::with("analyze-usage.ll", "");
    let p = ir.path().to_str().expect("UTF-8 path");
    let u = recant(&["analyze", "--lift", "f", p]);
    assert_eq!(u.code, Exit::Usage, "{u:?}");
    assert!(u.err.contains("--cmos-ops"), "{u:?}");
}

/// Erasure-site reporting (`recant analyze` and `erasure_sites`):
/// 0-burn runs report an empty `erasure_sites` array; non-zero-burn runs
/// report the exact source line, text, and R-MIR/PISA-T burn counts, both
/// in `main` (`spec/lang/examples/memory/burn.rc`) and inside a callee.
#[test]
fn erasure_sites_report_exact_burn_lines_and_zero_when_clean() {
    let burn_path = examples_dir().join("memory/burn.rc");
    let burn_f = burn_path.to_str().expect("UTF-8 path");
    let burn_src = std::fs::read_to_string(&burn_path).expect("burn.rc");
    let burn_line = line_of(&burn_src, "burn a");

    // Non-zero burn: [3, 0]
    let (a_burn, exit) =
        analyze(burn_f, None, false, &opts(&[3, 0], DEFAULT_FUEL, 0)).expect("burn");
    assert_eq!(exit, Exit::Ok);
    let sites_burn = recant_cli::analyze::erasure_sites(&a_burn);
    assert_eq!(
        sites_burn,
        vec![recant_cli::analyze::ErasureSite {
            line: burn_line,
            rmir: 1,
            pisa: 2,
        }]
    );
    let j = recant(&["analyze", burn_f, "--store", "3,0", "--json"]);
    assert_eq!(j.code, Exit::Ok, "{j:?}");
    let want_erasure = format!(
        "\"erasure_sites\":[{{\"line\":{burn_line},\"text\":\"burn a\",\"rust\":null,\"rmir\":1,\"pisa\":2}}]"
    );
    assert!(
        j.out.contains(&want_erasure),
        "missing {want_erasure} in:\n{}",
        j.out
    );
    assert!(j.out.contains("\"kind\":\"erasure\""), "{}", j.out);
    let tbl = recant(&["analyze", burn_f, "--store", "3,0"]);
    assert_eq!(tbl.code, Exit::Ok, "{tbl:?}");
    assert!(
        tbl.out
            .contains(&format!("line {burn_line} `burn a`: rmir 1, pisa 2")),
        "{}",
        tbl.out
    );

    // Zero burn (cleanly reversible branch): [0, 0]
    let (a_clean, exit) =
        analyze(burn_f, None, false, &opts(&[0, 0], DEFAULT_FUEL, 0)).expect("clean");
    assert_eq!(exit, Exit::Ok);
    assert!(recant_cli::analyze::erasure_sites(&a_clean).is_empty());
    let j_clean = recant(&["analyze", burn_f, "--store", "0,0", "--json"]);
    assert_eq!(j_clean.code, Exit::Ok, "{j_clean:?}");
    assert!(
        j_clean.out.contains("\"erasure_sites\":[]"),
        "{}",
        j_clean.out
    );
    let tbl_clean = recant(&["analyze", burn_f, "--store", "0,0"]);
    assert_eq!(tbl_clean.code, Exit::Ok, "{tbl_clean:?}");
    assert!(
        tbl_clean.out.contains("erasure sites: none (0 burn steps)"),
        "{}",
        tbl_clean.out
    );

    // Callee burn: helper burns twice via two calls
    let callee_src = "a b c\n\nprocedure wipe\n  b += a;\n  burn a\n\nprocedure main\n  call wipe;\n  a ^= c;\n  call wipe\n";
    let t = Temp::with("callee_burn.rc", callee_src);
    let tf = t.path().to_str().expect("UTF-8 path");
    let (a_callee, exit) =
        analyze(tf, None, false, &opts(&[5, 0, 7], DEFAULT_FUEL, 0)).expect("callee");
    assert_eq!(exit, Exit::Ok);
    let wipe_line = line_of(callee_src, "burn a");
    assert_eq!(
        recant_cli::analyze::erasure_sites(&a_callee),
        vec![recant_cli::analyze::ErasureSite {
            line: wipe_line,
            rmir: 2,
            pisa: 4,
        }]
    );
}
