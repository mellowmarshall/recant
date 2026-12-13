//! The entry-point budgets (#390) and `recant cost`'s blame on real
//! programs: an entry point over its budget does not build, in any of the
//! classes a budget line names, however the program's path is spelled,
//! and with the budget file at the program's repository root; the R-NRG
//! notes name the statement and the budget file used.

use crate::energy_lock::{DOT, dot, root};
use crate::support::{Temp, recant_in};
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_lock::Entry;
use recant_cli::energy_notes::blame;
use recant_cli::exit::Exit;
use recant_mir::cost::Events;
use std::path::Path;

/// `recant build FILE --budgets` with the budget text `text`, in `dir`;
/// the exit, stderr and the budget file's path.
fn build(dir: &Path, file: &str, text: &str) -> (Exit, String, String) {
    let t = Temp::with("b.budgets", text);
    let path = t.path().to_str().expect("UTF-8").to_string();
    let r = recant_in(dir, &["build", file, "--budgets", &path]);
    (r.code, r.err, path)
}

#[test]
fn an_entry_point_over_its_budget_does_not_build() {
    let (code, err, path) = build(
        root(),
        DOT,
        &format!("# a budget\n{DOT} main data<=5 erased_bits<=0\n"),
    );
    assert_eq!(code, Exit::Diagnostics);
    let worst = "the worst case is data=7 erased_bits=0 fanouts=13 parks=0 memory=0 control=5 io=0";
    let want = format!(
        "{DOT}:20: R-NRG-003 over-budget: `main` is over its budget data<=5 ({path}:2): this statement takes data to 7; {worst}\n"
    );
    assert_eq!(err, want);
    // the second class of a line is checked too
    let (code, err, path) = build(root(), DOT, &format!("{DOT} main data<=7 control<=4\n"));
    assert_eq!(code, Exit::Diagnostics);
    let want = format!(
        "{DOT}:17: R-NRG-003 over-budget: `main` is over its budget control<=4 ({path}:1): this statement takes control to 5; {worst}\n"
    );
    assert_eq!(err, want);
    let r = recant_in(
        root(),
        &[
            "build",
            DOT,
            "--budgets",
            &Temp::with("w.budgets", &format!("{DOT} main data<=7\n"))
                .path()
                .to_string_lossy(),
        ],
    );
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(r.out.contains("HALT"), "{r:?}");
    // a bounded loop over the budget: the loop takes the count over
    let looped = "spec/lang/examples/sum_loop.rc";
    let (code, err, _) = build(root(), looped, &format!("{looped} main data<=100\n"));
    assert_eq!(code, Exit::Diagnostics);
    assert!(
        err.contains(&format!("{looped}:25: R-NRG-003 over-budget"))
            && err.contains("data to 8589934592"),
        "{err}"
    );
    // an entry point with a budget and no worst case
    let rec = "spec/lang/examples/fibonacci.rc";
    let (code, err, path) = build(root(), rec, &format!("{rec} main data<=100\n"));
    assert_eq!(code, Exit::Diagnostics);
    let want = format!(
        "R-NRG-002 unbounded: `main` has a budget ({path}:1) and no worst case: line 28: it calls `fib`, which has no worst case"
    );
    assert!(err.contains(&want), "{err}");
    // the repository's own file has no budget yet
    let own =
        std::fs::read_to_string(root().join("config/energy.budgets")).expect("the budget file");
    assert_eq!(
        budgets(&own, "config/energy.budgets").expect("it parses"),
        Vec::new()
    );
}

#[test]
fn a_program_has_one_id_however_its_path_is_spelled() {
    let text = format!("{DOT} main data<=5\n");
    let abs = std::fs::canonicalize(root().join(DOT)).expect("the example");
    let (code, err, _) = build(root(), abs.to_str().expect("UTF-8"), &text);
    assert_eq!(code, Exit::Diagnostics, "{err}");
    assert!(err.starts_with(&format!("{DOT}:20: R-NRG-003")), "{err}");
    let (code, err, _) = build(&root().join("spec/lang"), "examples/dot_product.rc", &text);
    assert_eq!(code, Exit::Diagnostics, "{err}");
    assert!(err.starts_with(&format!("{DOT}:20: R-NRG-003")), "{err}");
}

#[test]
fn the_budget_file_is_read_at_the_programs_repository_root() {
    let top = Temp::new("budget-root");
    let t = top.path();
    std::fs::create_dir_all(t.join("config")).expect("config");
    std::fs::create_dir_all(t.join("sub")).expect("sub");
    std::fs::copy(root().join(DOT), t.join("dot.rc")).expect("the program");
    let file = t.join("config/energy.budgets");
    std::fs::write(&file, "dot.rc main data<=5\nno_such.rc main data<=1\n").expect("budgets");
    let r = recant_in(&t.join("sub"), &["build", "../dot.rc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let f = std::fs::canonicalize(&file).expect("the file");
    let f = f.to_string_lossy();
    assert!(
        r.err
            .contains(&format!("{f}:2: warning: no program `no_such.rc`")),
        "{}",
        r.err
    );
    assert!(
        r.err.contains(&format!(
            "dot.rc:20: R-NRG-003 over-budget: `main` is over its budget data<=5 ({f}:1)"
        )),
        "{}",
        r.err
    );
    std::fs::remove_dir_all(t).ok();
}

#[test]
fn cost_blames_each_statement_and_its_events_add_up() {
    let c = dot(|s| s);
    let notes = blame(&c);
    let main: Events = notes
        .iter()
        .filter(|n| n.proc == "main")
        .fold(Events::default(), |a, n| a.plus(n.events.expect("events")));
    assert_eq!(
        Ok(main),
        c.costs.main,
        "a path's statements add up to the worst case"
    );
    let over = budgets(&format!("{DOT} main control<=4\n"), "b").expect("a budget");
    let refused = check(&c, &over).expect("checked");
    assert_eq!(refused.len(), 1);
    // the call and the uncall take 2 each; main's own end, at its name, takes control to 5
    assert_eq!(
        (refused[0].line, refused[0].text.as_str()),
        (Some(17), "procedure main")
    );
    let b = Temp::with("cost.budgets", &format!("{DOT} main control<=4\n"));
    let r = recant_in(
        root(),
        &[
            "cost",
            DOT,
            "--json",
            "--budgets",
            b.path().to_str().expect("UTF-8"),
        ],
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out.contains(
            "\"label\":\"CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward"
        ),
        "{}",
        r.out
    );
    assert!(r.out.contains("{\"name\":\"main\",\"worst\":{\"data\":7,\"erased_bits\":0,\"fanouts\":13,\"parks\":0,\"memory\":0,\"control\":5,\"io\":0},\"unbounded\":null,\"aj\":{\"lo\":"), "{}", r.out);
    let first = "{\"code\":\"R-NRG-001\",\"name\":\"statement-events\",\"severity\":\"note\",\"program\":\"spec/lang/examples/dot_product.rc\",\"procedure\":\"main\",\"line\":18,\"site\":\"block 0 statement 0\",\"text\":\"call dot;\",\"message\":\"data=3 erased_bits=0 fanouts=6 parks=0 memory=0 control=2 io=0\",\"events\":{\"data\":3,\"erased_bits\":0,\"fanouts\":6,\"parks\":0,\"memory\":0,\"control\":2,\"io\":0}}";
    assert!(r.out.contains(first), "{}", r.out);
    assert!(
        r.out
            .contains("\"code\":\"R-NRG-003\",\"name\":\"over-budget\",\"severity\":\"error\""),
        "{}",
        r.out
    );
    assert_eq!(
        r.out.matches("R-NRG-001").count(),
        8,
        "one per statement and block end"
    );
    assert!(matches!(
        c.entries().values().next(),
        Some(Entry::Bounded(_))
    ));
}

#[test]
fn passing_and_failing_budgets_match_over_across_fixtures() {
    use recant_cli::energy_programs::native;
    use recant_mir::cost::{CLASSES, over, statements};

    let mut paths: Vec<String> = std::fs::read_dir(root().join("crates/recant-cli/tests/cost"))
        .expect("cost fixtures")
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension().and_then(|s| s.to_str()) == Some("rc")).then(|| {
                p.strip_prefix(root())
                    .expect("rel")
                    .to_string_lossy()
                    .replace('\\', "/")
            })
        })
        .collect();
    paths.sort();
    paths.extend(
        [
            "spec/lang/examples/dot_product.rc",
            "spec/lang/examples/sum_loop.rc",
            "spec/lang/examples/fibonacci.rc",
            "spec/lang/examples/rec_in_loop.rc",
            "spec/lang/examples/scoped/fft8_q15.rc",
            "spec/lang/examples/memory/burn.rc",
            "spec/lang/examples/memory/call_park.rc",
        ]
        .into_iter()
        .map(String::from),
    );

    for id in paths {
        let c = native(&id, &root().join(&id))
            .expect("read")
            .unwrap_or_else(|| panic!("{id} compiles"));
        for (p, name) in c.procs() {
            match c.costs.of(p) {
                Ok(worst) => {
                    for (k, class) in CLASSES.iter().enumerate() {
                        for lim in [worst.0[k], u64::MAX] {
                            let bs =
                                budgets(&format!("{id} {name} {class}<={lim}\n"), "b").expect("b");
                            assert!(check(&c, &bs).expect("check").is_empty(), "{id} {name}");
                            assert_eq!(over(&c.module, &c.costs, p, k, lim), None, "{id} {name}");
                        }
                        if worst.0[k] > 0 {
                            let lim = worst.0[k] - 1;
                            let bs =
                                budgets(&format!("{id} {name} {class}<={lim}\n"), "b").expect("b");
                            let notes = check(&c, &bs).expect("check");
                            let (site, at) =
                                over(&c.module, &c.costs, p, k, lim).expect("over site");
                            assert_eq!(notes.len(), 1, "{id} {name} {class}");
                            assert_eq!(notes[0].line, c.line(p, site), "{id} {name} {class}");
                            assert!(
                                notes[0].message.contains(&format!("takes {class} to {at}")),
                                "{}",
                                notes[0].message
                            );
                        }
                    }
                }
                Err(_) => {
                    let bs = budgets(
                        &format!("{id} {name} data<=10\n{id} {name} control<=10\n"),
                        "b",
                    )
                    .expect("b");
                    let notes = check(&c, &bs).expect("check");
                    assert_eq!(notes.len(), 1, "{id} {name}");
                    assert_eq!(notes[0].code, recant_ast::diag::Code::Unbounded);
                }
            }
            let _ = statements(&c.module, &c.costs, p);
        }
        let absent = budgets(&format!("{id} missing_proc data<=0\n"), "b").expect("b");
        assert!(check(&c, &absent).is_err(), "{id}");
    }

    let bh_id = "crates/recant-cli/tests/cost/rec_back_heavy.rc";
    let bh = native(bh_id, &root().join(bh_id))
        .expect("read")
        .expect("compiles");
    let r_id = bh.procs().find(|(_, n)| *n == "r").expect("r").0;
    assert_eq!(
        bh.costs.of(r_id).as_ref().expect("bounded").0[0],
        8_589_934_596
    );
    let pass = budgets(&format!("{bh_id} r data<=8589934596\n"), "b").expect("b");
    assert!(check(&bh, &pass).expect("check").is_empty());
    let fail = budgets(&format!("{bh_id} r data<=8589934595\n"), "b").expect("b");
    let notes = check(&bh, &fail).expect("check");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].line, Some(27));

    let unreach = Temp::with(
        "unreach_self.rc",
        "k a\n\nprocedure r\n  if 0 then\n    call r\n  else\n    a += 1\n  fi 0\n\nprocedure main\n  call r\n",
    );
    let u = native("unreach_self.rc", unreach.path())
        .expect("read")
        .expect("compiles");
    let ur = u.procs().find(|(_, n)| *n == "r").expect("r").0;
    assert!(!statements(&u.module, &u.costs, ur).is_empty());
}
