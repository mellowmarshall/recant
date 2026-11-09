//! The `lift-trips` certificate (#440, `recant_smt::lift_trips`): with
//! Z3, every pass count the lifter states for an in-place loop of the
//! kernels crate and the suite (the lifted programs of energy.lock)
//! proves, and the same count one too small is refuted. The count is
//! proved on the kernels crate's `chacha20::rounds`, and `lift-sim`
//! certifies the arrays fixture's (`arrays.rs`, with its data memory):
//! the test checks that the two IR bodies are the same function.

use crate::support::{arrays_ir, demangled, ir, suite};
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_trips::{certificate, stated};
use recant_smt::llvm_ir::{self, Func};

/// Every lifted function of the kernels crate and the suite whose lifter
/// states a pass count: its path, its reading and its lift.
fn counted() -> Vec<(String, Func, Lifted)> {
    let mut out = Vec::new();
    for text in [ir::ir(), suite::ir()] {
        for sym in llvm_ir::defines(text) {
            let Ok(l) = recant_lift::lift(text, &sym) else {
                continue;
            };
            if stated(&l).is_empty() {
                continue;
            }
            let f = llvm_ir::read(text, &sym).expect("read");
            out.push((demangled(&sym), f, l));
        }
    }
    out
}

/// The parameters and the body of the function with Rust path `path` in
/// `text`: its `define` line from its symbol's `(` to `) unnamed_addr`,
/// and every line after it to its `}`. The symbol, the attribute group and
/// the `!guid` are left out: they name the crate, not the code.
fn body<'a>(text: &'a str, path: &str) -> (&'a str, Vec<&'a str>) {
    let sym = llvm_ir::defines(text)
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("{path} is defined"));
    let at = format!("@{sym}(");
    let mut lines = text
        .lines()
        .skip_while(|l| !(l.starts_with("define") && l.contains(&at)));
    let head = lines.next().expect("the define line");
    let params = &head[head.find(&at).expect("the symbol") + at.len()..];
    let params = &params[..params.find(") unnamed_addr").expect("the parameters' end")];
    let rest = lines.take_while(|l| *l != "}").collect();
    (params, rest)
}

/// The kernels crate's `chacha20::rounds` (whose count the certificate
/// proves) is the arrays fixture's (which `lift-sim` certifies, in
/// `arrays.rs`): the same parameters and the same body, line for line.
fn same_rounds() {
    let k = body(ir::ir(), "kernels::chacha20::rounds");
    let a = body(arrays_ir(), "arrays::chacha20::rounds");
    assert!(k.1.len() > 100, "the body: {} lines", k.1.len());
    assert_eq!(k, a, "the two fixtures' rounds");
}

/// With Z3: each stated count proves (unsat at its rlimit), and each
/// loop's count one less is refuted by a run that passes it once more.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_stated_count_proves_and_one_less_is_refuted() {
    same_rounds();
    let z3 = crate::support::z3();
    let all = counted();
    let names: Vec<&str> = all.iter().map(|(n, ..)| n.as_str()).collect();
    assert_eq!(names, ["kernels::chacha20::rounds"], "the counted loops");
    for (name, f, l) in &all {
        let counts = stated(l);
        let c = certificate(f, l, &counts, name).expect("built");
        let v = cert::prove(&z3, &c).expect("ran");
        eprintln!("{name} {counts:?}: {:?}, rlimit {}", v.outcome, v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{name} {counts:?}");
        for i in 0..counts.len() {
            let mut less = counts.clone();
            less[i].1 -= 1;
            let c = certificate(f, l, &less, name).expect("built");
            let v = cert::prove(&z3, &c).expect("ran");
            eprintln!("{name} {less:?}: refuted? rlimit {}", v.rlimit);
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{name} {less:?}: {:?}",
                v.outcome
            );
        }
    }
}
