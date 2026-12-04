//! `recant harness` (#980) on real programs, and spec/lang/AGENT_GUIDE.md
//! against the real compiler: every ` ```recant ` block of the guide checks
//! clean and its run lines pass the harness's vector gate; the Stdlib v0
//! kernels pass every gate with task-owned vectors and budgets, with the
//! same bytes on two runs; each kind of refusal (diagnostics, a wrong
//! vector, a tight budget, a budget that names no entry point of the
//! candidate, no solver) is `ok: false` and exit 1, as strict JSON; and the
//! usage and input errors exit 2 or 7. With the solver, on a fresh
//! certificate cache: the guide's contracts and a Stdlib kernel's are
//! proved, a candidate with no contract is refused, and a broken contract
//! is refuted with a counterexample.

use crate::check_gate::fresh_tools;
use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn guide() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/AGENT_GUIDE.md");
    std::fs::read_to_string(p).expect("spec/lang/AGENT_GUIDE.md")
}

/// Every ` ```recant ` block of the guide, in order.
fn guide_blocks() -> Vec<String> {
    let mut out = Vec::new();
    let mut block: Option<String> = None;
    for line in guide().lines() {
        match (&mut block, line.trim_end()) {
            (None, "```recant") => block = Some(String::new()),
            (Some(b), "```") => {
                out.push(std::mem::take(b));
                block = None;
            }
            (Some(b), l) => {
                b.push_str(l);
                b.push('\n');
            }
            (None, _) => {}
        }
    }
    assert!(block.is_none(), "an open ```recant block");
    out
}

fn scoped(name: &str) -> String {
    examples_dir()
        .join("scoped")
        .join(name)
        .display()
        .to_string()
}

fn path(t: &Temp) -> String {
    t.path().display().to_string()
}

/// The task-owned vectors of `src`: its run lines that end with a store.
fn vectors_of(tag: &str, src: &str) -> Temp {
    let lines: Vec<&str> = (src.lines())
        .filter(|l| l.starts_with("// run:") && !l.contains("-> stop"))
        .collect();
    assert!(!lines.is_empty(), "{tag}: no vector");
    Temp::with(tag, &format!("{}\n", lines.join("\n")))
}

/// A budget file naming the program `file` by the id `recant cost` gives
/// it (`energy_budget::locate`: repo-relative inside a git checkout, else
/// its canonical path).
fn budget_for(tag: &str, file: &Path, limits: &str) -> Temp {
    let (id, _) = recant_cli::energy_budget::locate(&file.display().to_string());
    Temp::with(tag, &format!("{id} main {limits}\n"))
}

/// `text` is one strict JSON value (`python3 -I -m json.tool`).
fn strict_json(text: &str) {
    let mut c = Command::new("python3")
        .args(["-I", "-m", "json.tool"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3 runs");
    c.stdin
        .take()
        .expect("stdin")
        .write_all(text.as_bytes())
        .expect("write");
    let o = c.wait_with_output().expect("json.tool ends");
    assert!(o.status.success(), "not strict JSON: {text}: {o:?}");
}

/// `recant harness` with `args` after the candidate, `--json`, given the
/// tools directory `tools`: the verdict, checked strict JSON on one line.
fn harness(tools: &Path, candidate: &str, args: &[&str]) -> Ran {
    let all = [&["harness", candidate][..], args, &["--json"]].concat();
    let r = recant_tools(&all, tools);
    assert_eq!(r.out.lines().count(), 1, "{all:?}: one line: {r:?}");
    strict_json(&r.out);
    r
}

fn rejected(r: &Ran, gate: &str) {
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let g = format!("{{\"gate\":\"{gate}\",\"reason\":");
    assert!(r.out.contains(&g), "{gate}: {}", r.out);
}

#[test]
fn every_guide_block_checks_clean_and_passes_its_vectors() {
    let blocks = guide_blocks();
    assert!(blocks.len() >= 6, "{} ```recant blocks", blocks.len());
    let mut with_vectors = 0;
    for (i, src) in blocks.iter().enumerate() {
        let t = Temp::with(&format!("guide-{i}.rc"), src);
        let f = path(&t);
        let r = recant(&["check", &f, "--json"]);
        assert_eq!(
            (r.code, r.out.trim()),
            (Exit::Ok, "[]"),
            "block {i}:\n{src}"
        );
        let n = src.lines().filter(|l| l.starts_with("// run:")).count();
        if n == 0 {
            continue;
        }
        let io = recant_syntax::runs::runs_with_io(src).expect("guide run lines");
        if io
            .iter()
            .any(|v| !v.input.is_empty() || !v.output.is_empty())
        {
            let v = recant(&["test", &f, "--engine", "both", "--json"]);
            assert_eq!(v.code, Exit::Ok, "block {i}: {v:?}");
            strict_json(&v.out);
            let want = format!("\"vectors_total\":{n},\"vectors_passed\":{n},\"vectors_failed\":0");
            assert!(v.out.contains(&want), "block {i}: {}", v.out);
            with_vectors += 1;
            continue;
        }
        let b = budget_for("guide.budgets", t.path(), "data<=4294967295");
        let v = harness(&no_tools(), &f, &["--vectors", &f, "--budgets", &path(&b)]);
        let want = format!("\"vector_count\":{n},\"passed\":{n},\"failed\":0,\"mismatch\":null}}");
        assert!(v.out.contains(&want), "block {i}: {}", v.out);
        with_vectors += 1;
    }
    assert!(with_vectors >= 6, "{with_vectors} blocks with run lines");
    println!("AGENT_GUIDE.md: {} recant blocks verified", blocks.len());
}

/// The Stdlib v0 kernels and the budget each meets.
const STDLIB: [(&str, &str); 3] = [
    ("q16_sat.rc", "data<=18 erased_bits<=0"),
    ("bitonic8.rc", "data<=72 control<=99"),
    ("pid_struct.rc", "data<=769 memory<=288 parks<=64"),
];

#[test]
fn stdlib_candidates_pass_every_gate_with_the_same_bytes_twice() {
    for (name, limits) in STDLIB {
        let f = scoped(name);
        let src = std::fs::read_to_string(&f).expect("readable");
        let vec = vectors_of("stdlib.vec", &src);
        let line = format!("spec/lang/examples/scoped/{name} main {limits}\n");
        let b = Temp::with("stdlib.budgets", &line);
        let args = ["--vectors", &path(&vec), "--budgets", &path(&b)];
        let r = harness(&no_tools(), &f, &args);
        assert_eq!(r.code, Exit::Ok, "{name}: {r:?}");
        assert!(r.out.starts_with("{\"ok\":true,"), "{}", r.out);
        assert!(
            r.out.contains("\"failed\":0,\"mismatch\":null}"),
            "{}",
            r.out
        );
        assert!(r.out.contains("\"proofs\":null"), "{}", r.out);
        assert!(
            r.out
                .contains(",\"label\":\"CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: "),
            "{}",
            r.out
        );
        assert!(r.out.ends_with("\"refusals\":[]},\"rejections\":[]}\n"));
        assert!(
            r.out.contains(
                "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L4\",\"L5\",\"L6\",\"L7\",\"L8\",\"L9\",\"L10\",\"L12\"]"
            ),
            "{}",
            r.out
        );
        let again = harness(&no_tools(), &f, &args);
        assert_eq!(again.out, r.out, "{name}: deterministic");
        let h = recant(&[&["harness", &f][..], &args].concat());
        assert_eq!(h.code, Exit::Ok, "{h:?}");
        assert!(h.out.ends_with(
            ": ACCEPTED (laws checked: L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L12)\n"
        ));
    }
}

/// q16_sat.rc with `from` replaced by `to`, and its budget file.
fn q16_mutant(tag: &str, from: &str, to: &str, limits: &str) -> (Temp, Temp) {
    let src = std::fs::read_to_string(scoped("q16_sat.rc")).expect("q16_sat.rc");
    assert!(src.contains(from), "the edit applies: {from}");
    let t = Temp::with(tag, &src.replacen(from, to, 1));
    let b = budget_for("mutant.budgets", t.path(), limits);
    (t, b)
}

fn q16_vectors() -> Temp {
    vectors_of(
        "q16.vec",
        &std::fs::read_to_string(scoped("q16_sat.rc")).expect("q16"),
    )
}

#[test]
fn a_candidate_with_a_charge_error_is_refused_before_any_run() {
    let main = "procedure main\n  call q16_add(x, y, sum);";
    let parked = "procedure main\n  park x;\n  call q16_add(x, y, sum);";
    let (t, b) = q16_mutant("parked.rc", main, parked, "data<=18");
    let v = q16_vectors();
    let r = harness(
        &no_tools(),
        &path(&t),
        &["--vectors", &path(&v), "--budgets", &path(&b), "--prove"],
    );
    rejected(&r, "static");
    assert!(
        r.out.contains("\"diagnostics\":[{\"code\":\"R-CHG-"),
        "{}",
        r.out
    );
    assert!(r.out.contains("\"hint\":\"`wake`"), "{}", r.out);
    assert!(r.out.contains("\"laws\":[\"L2\"]"), "{}", r.out);
    assert!(
        r.out
            .contains("\"vectors\":null,\"proofs\":null,\"budgets\":null"),
        "{}",
        r.out
    );
    assert!(
        r.out.contains(
            "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]"
        )
    );
}

#[test]
fn a_wrong_output_on_a_task_vector_is_refused_whatever_the_candidate_claims() {
    let (t, b) = q16_mutant(
        "wrong.rc",
        "    r.val += a + b\n",
        "    r.val += a + b + 1\n",
        "data<=100",
    );
    let src = std::fs::read_to_string(t.path()).expect("mutant");
    let claimed: String = (src.lines())
        .filter(|l| !l.starts_with("// run:"))
        .map(|l| format!("{l}\n"))
        .collect();
    let claim = "// run: [0x00018000, 0x00028000, 0, 0, 0, 0, 0, 0, 0, 0, 0] -> [0x00018000, 0x00028000, 0x00040001, 0, 0xFFFF0000, 0, 0x0003C000, 0, 0, 0, 0]\n";
    std::fs::write(t.path(), format!("{claim}{claimed}")).expect("write");
    let own = recant(&[
        "run",
        &path(&t),
        "--store",
        "0x00018000,0x00028000,0,0,0,0,0,0,0,0,0",
    ]);
    assert!(own.out.starts_with("[98304, 163840, 262145,"), "{own:?}");
    let v = q16_vectors();
    let r = harness(
        &no_tools(),
        &path(&t),
        &["--vectors", &path(&v), "--budgets", &path(&b)],
    );
    rejected(&r, "vectors");
    let miss = "\"mismatch\":{\"vector\":1,\"engine\":\"r-mir\",\"direction\":\"forward\",\"want\":\"[98304, 163840, 262144,";
    assert!(r.out.contains(miss), "{}", r.out);
    assert!(
        r.out.contains("\"got\":\"[98304, 163840, 262145,"),
        "{}",
        r.out
    );
    assert!(r.out.contains("\"vector_count\":8,"), "{}", r.out);
    let h = recant(&[
        "harness",
        &path(&t),
        "--vectors",
        &path(&v),
        "--budgets",
        &path(&b),
    ]);
    assert_eq!(h.code, Exit::Diagnostics, "{h:?}");
    assert!(h.out.contains("  vectors    FAIL "), "{}", h.out);
    assert!(
        h.out
            .ends_with(": REJECTED (laws checked: L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L12)\n")
    );
}

#[test]
fn a_tight_budget_and_a_budget_that_names_no_entry_point_are_refused() {
    let f = scoped("q16_sat.rc");
    let v = q16_vectors();
    let tight = Temp::with(
        "tight.budgets",
        "spec/lang/examples/scoped/q16_sat.rc main data<=2\n",
    );
    let r = harness(
        &no_tools(),
        &f,
        &["--vectors", &path(&v), "--budgets", &path(&tight)],
    );
    rejected(&r, "budgets");
    assert!(
        r.out
            .contains(",\"ok\":false}],\"refusals\":[{\"code\":\"R-NRG-003\""),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("\"failed\":0,\"mismatch\":null}"),
        "{}",
        r.out
    );
    let other = Temp::with(
        "other.budgets",
        "spec/lang/examples/dot_product.rc main data<=12\n",
    );
    let r = harness(
        &no_tools(),
        &f,
        &["--vectors", &path(&v), "--budgets", &path(&other)],
    );
    rejected(&r, "budgets");
    assert!(
        r.out.contains("\"entries\":[],\"refusals\":[]}"),
        "{}",
        r.out
    );
    assert!(r.out.contains("\"reason\":\"no budget of "), "{}", r.out);
}

#[test]
fn prove_without_the_solver_refuses_the_candidate() {
    let f = scoped("q16_sat.rc");
    let v = q16_vectors();
    let b = Temp::with(
        "q16.budgets",
        "spec/lang/examples/scoped/q16_sat.rc main data<=18\n",
    );
    let r = harness(
        &no_tools(),
        &f,
        &["--vectors", &path(&v), "--budgets", &path(&b), "--prove"],
    );
    rejected(&r, "contracts");
    assert!(
        r.out
            .contains("\"solver\":null,\"error\":\"no Z3, so no contract is proved: ")
    );
    assert!(
        r.out.contains("\"contract_count\":3,\"results\":[]}"),
        "{}",
        r.out
    );
}

#[test]
fn usage_and_input_errors_exit_2_or_7() {
    let f = scoped("q16_sat.rc");
    let v = q16_vectors();
    let b = Temp::with(
        "q16.budgets",
        "spec/lang/examples/scoped/q16_sat.rc main data<=18\n",
    );
    let (vp, bp) = (path(&v), path(&b));
    let empty = Temp::with("empty.vec", "");
    let prose = Temp::with("prose.vec", "x y\n// not a run line\n");
    let stop = Temp::with(
        "stop.vec",
        "// run: [2, 1, 0, 0, 0, 0, 0, 0, 0] -> stop SFuel with fuel 2\n",
    );
    let bad = Temp::with("bad.vec", "// run: [1, 2] => [1, 2]\n");
    let nobudget = Temp::with("bad.budgets", "spec/lang/examples/scoped/q16_sat.rc main\n");
    let usage: [&[&str]; 12] = [
        &["harness", &f, "--budgets", &bp],
        &["harness", &f, "--vectors", &vp],
        &["harness", "--vectors", &vp, "--budgets", &bp],
        &["harness", &f, "--vectors", &path(&empty), "--budgets", &bp],
        &["harness", &f, "--vectors", &path(&prose), "--budgets", &bp],
        &["harness", &f, "--vectors", &path(&stop), "--budgets", &bp],
        &["harness", &f, "--vectors", &path(&bad), "--budgets", &bp],
        &[
            "harness",
            &f,
            "--vectors",
            &vp,
            "--budgets",
            &path(&nobudget),
        ],
        &[
            "harness",
            &f,
            "--vectors",
            &vp,
            "--vectors",
            &vp,
            "--budgets",
            &bp,
        ],
        &["harness", &f, "--vectors", &vp, "--budgets", &bp, "--nope"],
        &["harness", &f, "--vectors", &vp, "--budgets", &bp, &f],
        &["harness", &f, "--vectors", &vp, "--budgets"],
    ];
    for args in usage {
        let r = recant(args);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{args:?}: {r:?}"
        );
        assert_eq!(r.err.lines().count(), 1, "{args:?}: one line: {r:?}");
    }
    let missing = "/nonexistent/recant-harness.rc";
    for args in [
        ["harness", missing, "--vectors", &vp, "--budgets", &bp],
        ["harness", &f, "--vectors", missing, "--budgets", &bp],
        ["harness", &f, "--vectors", &vp, "--budgets", missing],
    ] {
        let r = recant(&args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{args:?}: {r:?}");
    }
    let help = recant(&["--help"]);
    assert!(
        help.out
            .contains("recant harness CANDIDATE.rc --vectors VECTORS.txt")
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant harness --prove on the guide, a Stdlib kernel, a candidate with no contract and a broken one, live"]
fn with_the_solver_harness_proves_and_refuses_on_a_fresh_cache() {
    let t = Temp::new("tools");
    let tools = fresh_tools(&t);
    let mut proved = 0;
    for (i, src) in guide_blocks().iter().enumerate() {
        if !src.contains("  ensures ") {
            continue;
        }
        let c = Temp::with(&format!("guide-{i}.rc"), src);
        let b = budget_for("guide.budgets", c.path(), "data<=4294967295");
        let f = path(&c);
        let r = harness(
            &tools,
            &f,
            &["--vectors", &f, "--budgets", &path(&b), "--prove"],
        );
        assert_eq!(r.code, Exit::Ok, "block {i}: {r:?}");
        assert!(r.out.contains("\"outcome\":\"proved\""), "{}", r.out);
        proved += 1;
    }
    assert!(proved >= 2, "{proved} guide contracts");
    let v = q16_vectors();
    let b = Temp::with(
        "q16.budgets",
        "spec/lang/examples/scoped/q16_sat.rc main data<=18\n",
    );
    let ok = harness(
        &tools,
        &scoped("q16_sat.rc"),
        &["--vectors", &path(&v), "--budgets", &path(&b), "--prove"],
    );
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    assert_eq!(
        ok.out.matches("\"outcome\":\"proved\"").count(),
        3,
        "{}",
        ok.out
    );
    let dot = examples_dir().join("dot_product.rc");
    let src = std::fs::read_to_string(&dot).expect("dot_product.rc");
    let dv = vectors_of("dot.vec", &src);
    let db = Temp::with(
        "dot.budgets",
        "spec/lang/examples/dot_product.rc main data<=12\n",
    );
    let d = dot.display().to_string();
    let none = harness(
        &tools,
        &d,
        &["--vectors", &path(&dv), "--budgets", &path(&db), "--prove"],
    );
    rejected(&none, "contracts");
    assert!(
        none.out
            .contains("\"error\":null,\"contract_count\":0,\"results\":[]}")
    );
    let (m, mb) = q16_mutant(
        "q16_broken.rc",
        "    r.val += I32_MAX + (a >> SIGN)\n  else\n    r.val += a + b",
        "    r.val += I32_MAX + (a >> SIGN) + 1\n  else\n    r.val += a + b",
        "data<=100",
    );
    let r = harness(
        &tools,
        &path(&m),
        &["--vectors", &path(&v), "--budgets", &path(&mb), "--prove"],
    );
    rejected(&r, "contracts");
    rejected(&r, "vectors");
    let refuted =
        "{\"procedure\":\"q16_add\",\"outcome\":\"refuted\",\"detail\":\"counterexample: ";
    assert!(r.out.contains(refuted), "{}", r.out);
    assert!(
        r.out.contains("\"reason\":\"not proved: q16_add\""),
        "{}",
        r.out
    );
    let _ = std::fs::remove_dir_all(t.path());
}
