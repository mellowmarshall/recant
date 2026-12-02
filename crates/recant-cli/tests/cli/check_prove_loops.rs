//! `recant check --prove` on loops with `invariant` and `decreases`
//! clauses (#1102; spec/lang/README.md, Loop specifications): the five
//! procedures of `spec/lang/examples/scoped/loop_inductive.rc` are proved
//! with no fuel (`"fuel":null`), the example stripped of its `// run:`
//! lines, by live Z3 runs (a fresh certificate cache); only `xor_prefix`
//! and `band_count`, which reach the file's arrays, get a data memory
//! (#1104: `div_rem` was proved in QF_ABV only because the file has arrays).
//! A loop without its `decreases` clause is refused naming the clause when
//! there is no run line, and proved for the run line's fuel and budget when
//! there is one.

use crate::check_gate::{fresh_tools, proved};
use crate::support::{Temp, examples_dir, recant_tools};
use recant_cli::exit::Exit;

const PROCS: [&str; 5] = ["sum_to", "div_rem", "xor_prefix", "pairs", "band_count"];

fn source() -> String {
    let f = examples_dir().join("scoped/loop_inductive.rc");
    std::fs::read_to_string(f).expect("the example is readable")
}

/// `src` without its `// run:` lines.
fn no_runs(src: &str) -> String {
    (src.lines())
        .filter(|l| !l.starts_with("// run:"))
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on annotated loops, live"]
fn annotated_loops_are_proved_with_no_fuel_and_no_run_line() {
    let t = Temp::new("tools");
    let tools = fresh_tools(&t);
    let file = Temp::with("loop_inductive.rc", &no_runs(&source()));
    let f = file.path().display().to_string();
    let out = proved(&tools, &f, &PROCS);
    for p in PROCS {
        let at = out
            .find(&format!("\"procedure\":\"{p}\""))
            .expect("a verdict");
        assert!(out[at..].contains("\"fuel\":null,"), "{p}: {out}");
        // only a procedure that reaches the data memory gets it (#1104):
        // the others are proved in QF_BV
        let mem = match p {
            "xor_prefix" | "band_count" => "\"memory\":16,",
            _ => "\"memory\":null,",
        };
        let end = out[at..].find('}').expect("its end") + at;
        assert!(out[at..end].contains(mem), "{p}: {out}");
    }
    // without `decreases`, xor_prefix needs a fuel: none without a run line
    let cut = source().replacen("      decreases n - j\n", "", 1);
    let bare = Temp::with("loop_no_measure.rc", &no_runs(&cut));
    let b = bare.path().display().to_string();
    let r = recant_tools(&["check", &b, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let one = "{\"procedure\":\"xor_prefix\",\"outcome\":\"error\",\"detail\":\"xor_prefix: loop ";
    assert!(r.out.contains(one), "{}", r.out);
    assert!(r.out.contains("no `decreases` clause"), "{}", r.out);
    // and with one, the run line's fuel and budget for a callee: 11 and 11
    let runs = Temp::with("loop_no_measure_runs.rc", &cut);
    let w = runs.path().display().to_string();
    let r = recant_tools(&["check", &w, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let bounded =
        "{\"procedure\":\"xor_prefix\",\"outcome\":\"proved\",\"detail\":null,\"fuel\":[11,11],";
    assert!(r.out.contains(bounded), "{}", r.out);
}
