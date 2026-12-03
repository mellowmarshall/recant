//! `recant laws` and the `recant check` gate (#973) on real programs: the
//! law table is spec/lang/laws.json byte for byte; a real mistake's JSON
//! diagnostic carries its fix hint and laws; `--budgets` passes a real
//! budget and refuses a tight one; `--prove` with no Z3 fails, and a program
//! with diagnostics is neither proved nor costed. With the solver, the
//! Stdlib v0 contracts are proved by live Z3 runs (a fresh certificate
//! cache) and a broken contract is refuted.

use crate::support::{Temp, example, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_smt::solver;
use recant_syntax::diag::Code;
use recant_syntax::laws::LAWS;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scoped(name: &str) -> String {
    examples_dir()
        .join("scoped")
        .join(name)
        .display()
        .to_string()
}

#[test]
fn laws_json_is_spec_lang_laws_json() {
    let file = std::fs::read_to_string(root().join("spec/lang/laws.json")).expect("laws.json");
    let r = recant(&["laws", "--json"]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""));
    assert_eq!(r.out, file);
    let t = recant(&["laws"]);
    assert_eq!(t.code, Exit::Ok);
    for l in LAWS {
        let head = format!("{:<4} {:<9} {}", l.id, l.status.as_str(), l.name);
        assert!(t.out.lines().any(|x| x == head), "{head}\n{}", t.out);
    }
    assert_eq!(recant(&["laws", "--json", "--json"]).code, Exit::Usage);
    assert_eq!(recant(&["laws", "x.rc"]).code, Exit::Usage);
}

/// dot_product.rc with its first update made to read its own word.
fn self_update() -> Temp {
    let src = example("dot_product.rc").replacen("x6 += x0 * x3", "x6 += x0 * x6", 1);
    Temp::with("self_update.rc", &src)
}

#[test]
fn a_json_diagnostic_carries_its_hint_and_laws() {
    let t = self_update();
    let r = recant(&["check", &t.path().display().to_string(), "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("[\n{\"code\":\"R-WF-004\""), "{}", r.out);
    let hint = format!(
        "\"hint\":\"{}\",\"laws\":[\"L1\"]}}",
        Code::SelfUpdate.hint()
    );
    assert!(r.out.contains(&hint), "{}", r.out);
}

/// A gate with diagnostics: no proof is tried (so no Z3 is needed), no
/// budget is read, and the verdict fails.
#[test]
fn a_program_with_diagnostics_is_not_proved_or_costed() {
    let t = self_update();
    let f = t.path().display().to_string();
    let args = [
        "check",
        &f,
        "--prove",
        "--budgets",
        "missing.budgets",
        "--json",
    ];
    let r = recant_tools(&args, &no_tools());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    assert!(
        r.out.contains("\"diagnostics\":[{\"code\":\"R-WF-004\""),
        "{}",
        r.out
    );
    assert!(
        r.out.ends_with("\"proofs\":null,\"budgets\":null}\n"),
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
fn prove_without_z3_fails_and_names_why() {
    let f = scoped("q16_sat.rc");
    let r = recant_tools(&["check", &f, "--prove", "--json"], &no_tools());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    assert!(
        r.out
            .contains("\"proofs\":{\"solver\":null,\"error\":\"no Z3, so no contract is proved: "),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("\"contract_count\":3,\"results\":[]}"),
        "{}",
        r.out
    );
    assert!(r.err.contains("--prove: no Z3"), "{}", r.err);
    let h = recant_tools(&["check", &f, "--prove"], &no_tools());
    assert_eq!(h.code, Exit::Diagnostics);
    assert!(
        h.out
            .ends_with(": FAILED (laws checked: L1, L2, L3, L6, L7, L8, L10, L12)\n"),
        "{}",
        h.out
    );
}

fn budget_file(tag: &str, limit: &str) -> Temp {
    let line = format!("spec/lang/examples/dot_product.rc main {limit}\n");
    Temp::with(tag, &line)
}

#[test]
fn budgets_pass_a_real_budget_and_refuse_a_tight_one() {
    let f = examples_dir().join("dot_product.rc").display().to_string();
    let worst = "\"worst\":{\"data\":7,\"erased_bits\":0,\"fanouts\":13,\"parks\":0,\"memory\":0,\"control\":5}";
    let ok = budget_file("ok.budgets", "data<=12 erased_bits<=0");
    let b = ok.path().display().to_string();
    let r = recant(&["check", &f, "--budgets", &b, "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":true,"), "{}", r.out);
    assert!(r.out.contains(
        "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L4\",\"L5\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]"
    ));
    assert!(
        r.out
            .contains("\"program\":\"spec/lang/examples/dot_product.rc\",\"label\":\"CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward")
    );
    let entry =
        format!("{{\"procedure\":\"main\",\"limits\":{{\"data\":12,\"erased_bits\":0}},{worst},");
    assert!(r.out.contains(&entry), "{}", r.out);
    assert!(
        r.out.ends_with(",\"ok\":true}],\"refusals\":[]}}\n"),
        "{}",
        r.out
    );
    let tight = budget_file("tight.budgets", "data<=2");
    let b = tight.path().display().to_string();
    let r = recant(&["check", &f, "--budgets", &b, "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    assert!(
        r.out
            .contains(",\"ok\":false}],\"refusals\":[{\"code\":\"R-NRG-003\""),
        "{}",
        r.out
    );
    let h = recant(&["check", &f, "--budgets", &b]);
    assert_eq!(h.code, Exit::Diagnostics);
    assert!(
        h.out.contains("  main  over its budget: data=7 "),
        "{}",
        h.out
    );
    assert_eq!(
        recant(&["check", &f, "--params", "x.params"]).code,
        Exit::Usage
    );
}

#[test]
fn multiple_budget_rows_for_one_procedure_report_independent_ok_verdicts() {
    let f = examples_dir().join("memory/burn.rc").display().to_string();
    let two = Temp::with(
        "two_rows.budgets",
        "spec/lang/examples/memory/burn.rc main data<=0\nspec/lang/examples/memory/burn.rc main erased_bits<=32\n",
    );
    let b = two.path().display().to_string();
    let r = recant(&["check", &f, "--budgets", &b, "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let entries = r.out.split("\"entries\":[").nth(1).expect("entries");
    assert!(
        entries.contains("\"limits\":{\"data\":0},")
            && entries
                .contains("\"ok\":false},{\"procedure\":\"main\",\"limits\":{\"erased_bits\":32},"),
        "{}",
        r.out
    );
    assert!(
        entries.contains(",\"ok\":true}],\"refusals\":["),
        "{}",
        r.out
    );
}

#[test]
fn check_prove_fails_on_malformed_run_line() {
    let src = format!(
        "{}\n// run: bad\n",
        std::fs::read_to_string(scoped("q16_sat.rc")).unwrap()
    );
    let t = Temp::with("q16_bad_run.rc", &src);
    let f = t.path().display().to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &no_tools());
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.out.is_empty(), "{}", r.out);
    assert!(r.err.contains("START -> RESULT"), "{}", r.err);
}

/// A tools directory whose only entry is the pinned Z3 of the real one:
/// its certificate cache starts empty, so every answer is a live run.
pub(crate) fn fresh_tools(t: &Temp) -> PathBuf {
    let z3 = format!("z3-{}", solver::version());
    std::fs::create_dir_all(t.path()).expect("a tools directory");
    let real = solver::tools_dir().join(&z3);
    assert!(
        real.join("bin/z3").is_file(),
        "no Z3 at {real:?}: scripts/smt/setup.sh"
    );
    std::os::unix::fs::symlink(&real, t.path().join(&z3)).expect("a link to the pinned Z3");
    t.path().to_path_buf()
}

/// `file`'s contracts, of `procs`, are all proved: the JSON verdict.
pub(crate) fn proved(tools: &Path, file: &str, procs: &[&str]) -> String {
    let r = recant_tools(&["check", file, "--prove", "--json"], tools);
    assert_eq!(r.code, Exit::Ok, "{file}: {r:?}");
    assert!(r.out.starts_with("{\"ok\":true,"), "{}", r.out);
    let solver = format!("\"solver\":\"z3 {}\",\"error\":null", solver::version());
    assert!(r.out.contains(&solver), "{}", r.out);
    let count = format!("\"contract_count\":{},", procs.len());
    assert!(r.out.contains(&count), "{}", r.out);
    for p in procs {
        let one = format!("{{\"procedure\":\"{p}\",\"outcome\":\"proved\",\"detail\":null,");
        assert!(r.out.contains(&one), "{file}: {p}: {}", r.out);
    }
    println!("check --prove: {file}: {} proved", procs.len());
    r.out
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on the Stdlib v0 contracts and a broken one, live"]
fn with_the_solver_check_prove_proves_the_stdlib_and_refutes_a_broken_contract() {
    let t = Temp::new("tools");
    let tools = fresh_tools(&t);
    let modern = Temp::with("ed2027-proof.rc", crate::ed2027::MIX);
    proved(&tools, modern.path().to_str().unwrap(), &["add"]);
    proved(
        &tools,
        &scoped("q16_sat.rc"),
        &["q16_add", "q16_sub", "q16_mul"],
    );
    proved(&tools, &scoped("bitonic8.rc"), &["bitonic8"]);
    let fir = proved(&tools, &scoped("fir_array.rc"), &["main"]);
    assert!(
        fir.contains("\"fuel\":[4,3],\"memory\":8,\"clauses\":12}"),
        "{fir}"
    );
    proved(&tools, &scoped("iir_biquad_q14.rc"), &["biquad_q14"]);
    let mix = proved(&tools, &scoped("array_mix_proc.rc"), &["mix"]);
    assert!(
        mix.contains("\"fuel\":[3,3],\"memory\":16,\"clauses\":9}"),
        "{mix}"
    );
    let src = std::fs::read_to_string(scoped("q16_sat.rc")).expect("q16_sat.rc");
    let from = "    r.val += I32_MAX + (a >> SIGN)\n  else\n    r.val += a + b";
    assert!(src.contains(from), "the edit applies");
    let to = "    r.val += I32_MAX + (a >> SIGN) + 1\n  else\n    r.val += a + b";
    let broken = Temp::with("q16_broken.rc", &src.replacen(from, to, 1));
    let f = broken.path().display().to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let refuted =
        "{\"procedure\":\"q16_add\",\"outcome\":\"refuted\",\"detail\":\"counterexample: ";
    assert!(r.out.contains(refuted), "{}", r.out);
    for p in ["q16_sub", "q16_mul"] {
        let one = format!("{{\"procedure\":\"{p}\",\"outcome\":\"proved\",");
        assert!(r.out.contains(&one), "{p}: {}", r.out);
    }
    let _ = std::fs::remove_dir_all(t.path());
}
