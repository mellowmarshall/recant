//! `energy.lock`'s ratchet and the entry-point budgets (#390) on real
//! programs: a raise of a locked count is refused without its declared
//! line and passes with it, a lowering passes with none; an entry point
//! over its budget does not build, and the R-NRG notes name the statement.

use crate::support::{Temp, recant_in};
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_lock::{Entry, Lock, judge, parse, raises, render};
use recant_cli::energy_notes::blame;
use recant_cli::energy_programs::{Costed, native};
use recant_cli::exit::Exit;
use recant_mir::cost::Events;
use std::path::Path;

const DOT: &str = "spec/lang/examples/dot_product.rc";

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// The committed lock.
fn committed() -> Lock {
    let text = std::fs::read_to_string(root().join("energy.lock")).expect("energy.lock");
    let lock = parse(&text).expect("it parses");
    assert_eq!(render(&lock), text, "the lock is in its own format");
    lock
}

/// dot_product.rc with `edit` applied, as the program of id [`DOT`].
fn dot(edit: impl Fn(String) -> String) -> Costed {
    let src = edit(std::fs::read_to_string(root().join(DOT)).expect("the example"));
    let t = Temp::with("dot.rc", &src);
    native(DOT, t.path()).expect("readable").expect("it checks")
}

/// The committed lock with the entries of `c` in place of its program's.
fn with(base: &Lock, c: &Costed) -> Lock {
    let mut head: Lock = base
        .iter()
        .filter(|((p, _), _)| *p != c.id)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    head.extend(c.entries());
    head
}

#[test]
fn a_raise_is_refused_without_its_declared_line() {
    let base = committed();
    let raised = with(
        &base,
        &dot(|s| s.replacen("  x7 ^= x6;", "  x7 ^= x6;\n  x7 += x0;", 1)),
    );
    let up = raises(&base, &raised);
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(
        (up[0].proc.as_str(), up[0].what.as_str()),
        ("main", "data 7 -> 8, fanouts 13 -> 14")
    );
    // no line, a line under the playbook's section, a line for another
    // procedure: refused
    for body in [
        "Closes #390.\n".to_string(),
        format!("## Contract Intent\n- RAISE energy {DOT} main (the copy adds x0)\n"),
        format!("## Energy Intent\n- RAISE energy {DOT} dot (the copy adds x0)\n"),
    ] {
        let refused = judge(&up, &body);
        assert!(
            refused
                .iter()
                .any(|r| r.contains(&format!("- RAISE energy {DOT} main (why)"))),
            "{body}: {refused:?}"
        );
    }
    let short = format!("## Energy Intent\n- RAISE energy {DOT} main (x0)\n");
    assert!(
        judge(&up, &short)
            .iter()
            .any(|r| r.contains("not a declared raise"))
    );
    for line in [
        format!("- RAISE energy {DOT} main (the copy adds x0)"),
        format!("- RAISE energy {DOT} * (the copy adds x0)"),
    ] {
        let body = format!("Closes #390.\n\n## Energy Intent\n{line}\n\n## Tests\n- ok\n");
        assert_eq!(judge(&up, &body), Vec::<String>::new(), "{line}");
    }
    // a declared line with no raise is refused too
    let none = raises(&base, &base);
    assert!(none.is_empty());
    let stale = format!("## Energy Intent\n- RAISE energy {DOT} main (the copy adds x0)\n");
    assert!(
        judge(&none, &stale)
            .iter()
            .any(|r| r.contains("raises nothing"))
    );
}

#[test]
fn a_lowering_is_free_and_a_new_or_unbounded_procedure_is_a_raise() {
    let base = committed();
    let lowered = with(&base, &dot(|s| s.replacen("  x7 ^= x6;\n", "", 1)));
    assert_eq!(raises(&base, &lowered), Vec::new());
    assert_eq!(judge(&raises(&base, &lowered), ""), Vec::<String>::new());
    let added = with(
        &base,
        &dot(|s| {
            s.replacen(
                "procedure main",
                "procedure extra\n  skip\n\nprocedure main",
                1,
            )
        }),
    );
    let up = raises(&base, &added);
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(
        (up[0].proc.as_str(), up[0].what.as_str()),
        ("extra", "a procedure the base lock does not have")
    );
    let looped = dot(|s| {
        s.replacen(
            "  x7 ^= x6;",
            "  from x7 == 0 do\n    x7 += 1\n  loop\n    skip\n  until x7 == x0;\n  x7 ^= x6;",
            1,
        )
    });
    let up = raises(&base, &with(&base, &looped));
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(
        up[0]
            .what
            .starts_with("bounded before, now unbounded: line 19: a loop"),
        "{up:?}"
    );
    // and back: unbounded to bounded is a lowering
    assert_eq!(raises(&with(&base, &looped), &base), Vec::new());
}

#[test]
fn an_entry_point_over_its_budget_does_not_build() {
    let over = Temp::with(
        "over.budgets",
        &format!("# a budget\n{DOT} main data<=5 erased_bits<=0\n"),
    );
    let r = recant_in(
        root(),
        &[
            "build",
            DOT,
            "--budgets",
            over.path().to_str().expect("UTF-8"),
        ],
    );
    assert_eq!((r.code, r.out.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    let want = format!(
        "{DOT}:20: R-NRG-003 over-budget: `main` is over its budget data<=5 (config/energy.budgets:2): this statement takes data to 7; the worst case is data=7 erased_bits=0 fanouts=13 parks=0 memory=0 control=5\n"
    );
    assert_eq!(r.err, want);
    let within = Temp::with("within.budgets", &format!("{DOT} main data<=7\n"));
    let r = recant_in(
        root(),
        &[
            "build",
            DOT,
            "--budgets",
            within.path().to_str().expect("UTF-8"),
        ],
    );
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    assert!(r.out.contains("HALT"), "{r:?}");
    // an entry point with a budget and no worst case
    let looped = "spec/lang/examples/sum_loop.rc";
    let b = Temp::with("loop.budgets", &format!("{looped} main data<=100\n"));
    let r = recant_in(
        root(),
        &[
            "build",
            looped,
            "--budgets",
            b.path().to_str().expect("UTF-8"),
        ],
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-NRG-002 unbounded: `main` has a budget (config/energy.budgets:1) and no worst case: line 25: a loop with no proven bound"), "{r:?}");
    // the repository's own file has no budget yet, and the committed lock
    // is within every budget it will hold (scripts/generate/all.sh checks)
    let own =
        std::fs::read_to_string(root().join("config/energy.budgets")).expect("the budget file");
    assert_eq!(budgets(&own).expect("it parses"), Vec::new());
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
    let over = budgets(&format!("{DOT} main control<=4\n")).expect("a budget");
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
        r.out.contains("\"label\":\"UNCALIBRATED (stage2-10MHz"),
        "{}",
        r.out
    );
    assert!(r.out.contains("{\"name\":\"main\",\"worst\":{\"data\":7,\"erased_bits\":0,\"fanouts\":13,\"parks\":0,\"memory\":0,\"control\":5},\"unbounded\":null,\"aj\":{\"lo\":"), "{}", r.out);
    let first = "{\"code\":\"R-NRG-001\",\"name\":\"statement-events\",\"severity\":\"note\",\"program\":\"spec/lang/examples/dot_product.rc\",\"procedure\":\"main\",\"line\":18,\"site\":\"block 0 statement 0\",\"text\":\"call dot;\",\"message\":\"data=3 erased_bits=0 fanouts=6 parks=0 memory=0 control=2\",\"events\":{\"data\":3,\"erased_bits\":0,\"fanouts\":6,\"parks\":0,\"memory\":0,\"control\":2}}";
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
