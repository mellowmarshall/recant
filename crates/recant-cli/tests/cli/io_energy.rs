//! The `io` class (#483): each crossing of the I/O horizon, `in_exch` and
//! `out_commit`, through the real `recant` binary:
//! - `recant cost` counts `spec/lang/io/stream.rc`'s three crossings and
//!   `spec/lang/ed2027/pipeline.rc`'s two as `io`, none as `memory`, and
//!   prices them; the report's label names `class io` when any of its
//!   procedures crosses, whichever procedure comes last;
//! - `recant profile` counts them as `io` at both levels, and `--energy`
//!   prices each at the default set's `io` cost;
//! - `recant check --budgets` labels its budgets with `class io` when a
//!   budgeted procedure crosses, in either order of the budget lines;
//! - `#[budget(io <= N)]` passes at the worst case and is refused one
//!   below it, at the crossing that takes the count over, and the
//!   crossings no longer count against `memory`.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

fn spec(rel: &str) -> String {
    let lang = examples_dir().parent().expect("spec/lang").to_path_buf();
    lang.join(rel).display().to_string()
}

#[test]
fn io_cost_counts_each_crossing_of_the_horizon() {
    let stream = spec("io/stream.rc");
    let c = recant(&["cost", &stream]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    assert!(
        c.out.contains(
            "  main  data=1 erased_bits=0 fanouts=0 parks=0 memory=0 control=1 io=3  aJ "
        ),
        "{}",
        c.out
    );
    for line in [3, 5, 6] {
        let note = format!(
            "spec/lang/io/stream.rc:{line}: R-NRG-001 statement-events: data=0 erased_bits=0 fanouts=0 parks=0 memory=0 control=0 io=1"
        );
        assert!(c.out.contains(&note), "{}", c.out);
    }
    let j = recant(&["cost", &stream, "--json"]);
    assert!(
        j.out.contains(
            "\"worst\":{\"data\":1,\"erased_bits\":0,\"fanouts\":0,\"parks\":0,\"memory\":0,\"control\":1,\"io\":3}"
        ),
        "{}",
        j.out
    );
    let p = recant(&["cost", &spec("ed2027/pipeline.rc")]);
    assert_eq!(p.code, Exit::Ok, "{p:?}");
    assert!(
        p.out.contains(" memory=0 control=37 io=2  aJ "),
        "{}",
        p.out
    );
}

/// The label of `recant cost FILE --summary`'s report, in both forms.
fn labels(file: &str) -> (String, String) {
    let c = recant(&["cost", file, "--summary"]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    let head = c.out.lines().next().expect("the header").to_string();
    let j = recant(&["cost", file, "--summary", "--json"]);
    assert_eq!(j.code, Exit::Ok, "{j:?}");
    let label = j.out.split("\"label\":\"").nth(1).expect("a label");
    (head, label.split('"').next().expect("its end").to_string())
}

#[test]
fn io_cost_labels_every_class_any_figure_prices() {
    for (rel, io) in [("ed2027/pipeline.rc", 2), ("../bench/siphash.rc", 5)] {
        let f = spec(rel);
        let c = recant(&["cost", &f, "--summary"]);
        let rows: Vec<&str> = c.out.lines().filter(|l| l.contains("  aJ ")).collect();
        assert!(rows.len() > 1, "{rel}: more than one procedure: {}", c.out);
        assert!(
            rows.iter().any(|r| r.contains(&format!(" io={io}  aJ "))),
            "{rel}"
        );
        assert!(
            rows.last().expect("a row").contains(" io=0  aJ "),
            "{rel}: {}",
            c.out
        );
        let (head, json) = labels(&f);
        assert!(head.contains(", class io, "), "{rel}: {head}");
        assert!(json.contains(", class io, "), "{rel}: {json}");
    }
    let siphash = spec("../bench/siphash.rc");
    for (proc, io) in [("round", false), ("main", true)] {
        let c = recant(&["cost", &siphash, "--summary", "--proc", proc]);
        assert_eq!(c.code, Exit::Ok, "{c:?}");
        let head = c.out.lines().next().expect("the header");
        assert_eq!(head.contains("class io"), io, "--proc {proc}: {head}");
    }
    let (head, json) = labels(&examples_dir().join("dot_product.rc").display().to_string());
    assert!(
        !head.contains("class io") && !json.contains("class io"),
        "{head}"
    );
}

const BUMPED: &str =
    "x\nprocedure bump\n  x += 2\nprocedure main\n  in_exch x;\n  call bump;\n  out_commit x\n";

#[test]
fn io_check_budgets_labels_every_class_in_either_order() {
    let prog = Temp::with("io_bumped.rc", BUMPED);
    let f = prog.path().display().to_string();
    let id = recant_cli::energy_budget::locate(&f).0;
    let main = format!("{id} main io<=5\n");
    let bump = format!("{id} bump data<=5\n");
    for (tag, lines) in [
        ("main-first", [main.as_str(), bump.as_str()]),
        ("bump-first", [bump.as_str(), main.as_str()]),
    ] {
        let budgets = Temp::with(&format!("{tag}.budgets"), &lines.concat());
        let b = budgets.path().display().to_string();
        let t = recant(&["check", &f, "--budgets", &b]);
        assert_eq!(t.code, Exit::Ok, "{tag}: {t:?}");
        let head = format!("{f}: budgets: {b} (aJ CALIBRATED");
        let line = t
            .out
            .lines()
            .find(|l| l.starts_with(&head))
            .expect("the budgets line");
        assert!(line.contains(", class io, "), "{tag}: {}", t.out);
        let j = recant(&["check", &f, "--budgets", &b, "--json"]);
        assert_eq!(j.code, Exit::Ok, "{tag}: {j:?}");
        let label = j.out.split("\"label\":\"").nth(1).expect("a label");
        let label = label.split('"').next().expect("its end");
        assert!(label.contains(", class io, "), "{tag}: {}", j.out);
        let entry = "{\"procedure\":\"main\",\"limits\":{\"io\":5},\"worst\":{\"data\":1,\"erased_bits\":0,\"fanouts\":0,\"parks\":0,\"memory\":0,\"control\":3,\"io\":2},";
        assert!(j.out.contains(entry), "{tag}: {}", j.out);
    }
}

#[test]
fn io_profile_energy_prices_each_crossing() {
    let stream = spec("io/stream.rc");
    let p = recant(&["profile", &stream, "--input", "7,13", "--json"]);
    assert_eq!(p.code, Exit::Ok, "{p:?}");
    let classes = "\"classes\":{\"forward\":1,\"uncompute\":0,\"burn\":0,\"park\":0,\"memory\":0,\"control\":1,\"io\":3}";
    assert_eq!(p.out.matches(classes).count(), 2, "{}", p.out);
    assert!(p.out.contains("\"in_exch\":{\"io\":2}"), "{}", p.out);
    assert!(p.out.contains("\"IN_EXCH\":{\"io\":2}"), "{}", p.out);
    let set = recant_energy::default_set();
    let io = set.costs.iter().find(|c| c.class == "io").expect("io");
    assert!(io.k.lo > 0.0, "{io:?}");
    let e = recant(&["profile", &stream, "--input", "7,13", "--energy", "--json"]);
    assert_eq!(e.code, Exit::Ok, "{e:?}");
    let part = format!("\"io\":[{},{}]", 3.0 * io.k.lo, 3.0 * io.k.hi);
    let etas = set.eta.0.len();
    assert_eq!(e.out.matches(&part).count(), 2 * etas, "{part}: {}", e.out);
    let t = recant(&["profile", &stream, "--input", "7,13", "--energy"]);
    assert!(
        t.out
            .contains("counts: forward 1, uncompute 0, burn 0, park 0, memory 0, control 1, io 3"),
        "{}",
        t.out
    );
    assert!(t.out.contains("class io [I]"), "{}", t.out);
}

fn budgeted(name: &str, attr: &str) -> Temp {
    let src = std::fs::read_to_string(spec("io/stream.rc")).expect("stream.rc");
    let at = "x y\nprocedure main\n";
    assert!(src.starts_with(at), "{src}");
    Temp::with(
        name,
        &src.replacen(at, &format!("x y\n{attr}\nprocedure main\n"), 1),
    )
}

#[test]
fn io_budget_passes_at_the_worst_case_and_refuses_one_below() {
    let fit = budgeted("io_fit.rc", "#[budget(io <= 3, memory <= 0)]");
    let f = fit.path().display().to_string();
    for cmd in ["check", "cost", "build"] {
        let r = recant(&[cmd, &f]);
        assert_eq!(r.code, Exit::Ok, "{cmd}: {r:?}");
        assert!(
            !r.out.contains("R-NRG-003") && !r.err.contains("R-NRG-003"),
            "{cmd}: {r:?}"
        );
    }
    let tight = budgeted("io_tight.rc", "#[budget(io <= 2)]");
    let f = tight.path().display().to_string();
    let worst = "the worst case is data=1 erased_bits=0 fanouts=0 parks=0 memory=0 control=1 io=3";
    let msg = format!(
        "R-NRG-003 over-budget: `main` is over its budget io<=2 ({f}:2): this statement takes io to 3; {worst}"
    );
    let c = recant(&["check", &f]);
    assert_eq!(c.code, Exit::Diagnostics, "{c:?}");
    assert!(c.err.starts_with(&format!("{f}:7:3: {msg}")), "{}", c.err);
    let k = recant(&["cost", &f]);
    assert_eq!(k.code, Exit::Diagnostics, "{k:?}");
    assert!(k.out.contains("R-NRG-003 over-budget: `main`"), "{}", k.out);
    let b = recant(&["build", &f]);
    assert_eq!(b.code, Exit::Diagnostics, "{b:?}");
    assert!(b.err.contains(&format!("{f}:7: {msg}")), "{}", b.err);
    assert!(!b.out.contains("HALT"), "{b:?}");
}
