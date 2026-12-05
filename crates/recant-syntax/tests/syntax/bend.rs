//! The stated results of the examples, checked with the real core
//! semantics: each `// run:` line of an example in spec/lang/examples
//! ([`recant_ast::runs`]) is run in Bend 2 on core.bend's own `exec`
//! ([`recant_ast::corebend`]), with the example lowered to core terms.
//! The forward run must give RESULT (a store, or `stop REASON`), and when it
//! finishes, the inverse (`inv`) run after it must give back START.
//!
//! Ignored by default: it needs Bend 2 (`corebend` says where it looks).
//! Run it with `cargo test -p recant-syntax --test bend -- --ignored`.

use recant_ast::corebend::{Exec, exec_all};
use recant_ast::lower::lower;
use recant_ast::runs::{Outcome, Run, runs};
use recant_syntax::parse_file;
use std::path::{Path, PathBuf};

/// The run lines of every example, with the example's name and core terms.
fn examples(dir: &Path) -> Vec<(String, Run, Exec)> {
    // the examples, memory/ (#315), and scoped/ (derived forms)
    let mut files: Vec<PathBuf> = [dir.to_path_buf(), dir.join("memory"), dir.join("scoped")]
        .iter()
        .flat_map(|d| std::fs::read_dir(d).expect("examples"))
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let file = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let src =
            crate::examples::executable(&path, std::fs::read_to_string(&path).expect("readable"));
        let p = parse_file(&path, &src).unwrap_or_else(|d| panic!("{file}: {d:?}"));
        let t = lower(&p).unwrap_or_else(|ds| panic!("{file}: {ds:?}"));
        for r in runs(&src).unwrap_or_else(|e| panic!("{file}: {e}")) {
            let x = Exec {
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                inverse: false,
                and_back: true,
                fuel: r.fuel,
                budget: r.budget,
                start: r.start.clone(),
                vars: t.vars,
            };
            out.push((file.clone(), r, x));
        }
    }
    out
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn stated_results_hold_on_core_bend() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let all = examples(&root.join("spec/lang/examples"));
    assert!(
        all.len() >= 17,
        "every example states a result: {}",
        all.len()
    );
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    let execs: Vec<Exec> = all.iter().map(|(_, _, x)| x.clone()).collect();
    let got = exec_all(&core, &execs, "recant-syntax-bend").unwrap_or_else(|e| panic!("{e}"));
    for ((file, r, _), got) in all.iter().zip(&got) {
        let (fwd, back) = (&got[0], &got[1]);
        assert_eq!(fwd, &r.want, "{file}: forward run from {:?}", r.start);
        // past a burn the inverse stops at its horizon (R-HORIZON)
        let want_back = match fwd {
            Outcome::Ok(_) if r.horizon => Outcome::Stop("SHorizon".to_string()),
            Outcome::Ok(_) => Outcome::Ok(r.start.clone()),
            Outcome::Stop(why) => Outcome::Stop(why.clone()),
        };
        assert_eq!(
            back, &want_back,
            "{file}: the inverse after the forward run"
        );
        println!("{file}: {:?} -> {fwd:?}, inverse back: ok", r.start);
    }
}
