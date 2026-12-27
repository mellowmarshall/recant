//! `recant diff --zero-burn` (#1724) on the real binary: a `TARGET` whose
//! R-MIR (after `--opt`) holds a burn or unburn is refused before any vector,
//! proof, measurement or report, in every format; `BASE` is never gated.

use crate::cli_json::parse;
use crate::support::{Ran, Temp, examples_dir, no_tools, recant_in, recant_tools};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const CLEAN: &str = "a b\n\nprocedure main\n  b += a\n";

const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";

const TWO: &str = "a b\n\nprocedure main\n  b += a;\n  burn a;\n  burn b\n";

const HELPER: &str =
    "a b\n\nprocedure h\n  burn a;\n  burn b\n\nprocedure main\n  b += a;\n  call h\n";

const UNCALL: &str = "a b\n\nprocedure h\n  burn a\n\nprocedure main\n  b += a;\n  uncall h\n";

const UNUSED: &str = r#"edition "2027"
y: u32
fn unused() {
    burn y
}
fn main() {
    y += 1
}
"#;

const FORMATS: &[&[&str]] = &[&[], &["--markdown"], &["--json"]];

fn suite() -> Temp {
    let dir = Temp::new("diff-zero-burn");
    fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in [
        ("clean.rc", CLEAN),
        ("burn.rc", BURN),
        ("two.rc", TWO),
        ("helper.rc", HELPER),
        ("uncall.rc", UNCALL),
        ("unused.rc", UNUSED),
    ] {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn clear(dir: &Temp) {
    fs::remove_dir_all(dir.path()).unwrap();
}

fn diff(dir: &Path, base: &str, target: &str, extra: &[&str], code: Exit) -> Ran {
    let mut args = vec!["diff", base, target];
    args.extend_from_slice(extra);
    let r = recant_in(dir, &args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

fn refused(dir: &Path, base: &str, target: &str, extra: &[&str], count: usize) {
    let r = diff(dir, base, target, extra, Exit::Diagnostics);
    assert!(r.out.is_empty(), "{base} {target} {extra:?}: {r:?}");
    let want =
        format!("error: --zero-burn failed: {target} contains {count} burn/unburn instruction(s)");
    assert!(r.err.contains(&want), "{base} {target} {extra:?}: {r:?}");
}

fn with<'a>(flags: &[&'a str], format: &[&'a str]) -> Vec<&'a str> {
    let mut all = flags.to_vec();
    all.extend_from_slice(format);
    all
}

#[test]
fn diff_zero_burn_passes_a_clean_target_against_any_base() {
    let dir = suite();
    for base in ["clean.rc", "burn.rc"] {
        for format in FORMATS {
            let r = diff(
                dir.path(),
                base,
                "clean.rc",
                &with(&["--zero-burn"], format),
                Exit::Ok,
            );
            assert!(r.err.is_empty(), "{base} {format:?}: {r:?}");
            let plain = diff(dir.path(), base, "clean.rc", format, Exit::Ok);
            assert_eq!(r.out, plain.out, "{base} {format:?}");
            if format.contains(&"--json") {
                let s = parse(&r.out);
                assert_eq!(s.field("schema").as_str(), "recant.diff.v1");
                assert_eq!(s.field("base").as_str(), base);
                assert_eq!(s.field("target").as_str(), "clean.rc");
                assert!(!s.field("opt").as_bool());
                assert!(s.get("zero_burn").is_none());
                assert!(s.field("regression").is_null());
                assert_eq!(
                    s.field("totals")
                        .field("cost_erased_bits")
                        .field("target")
                        .as_i64(),
                    0
                );
            } else {
                assert!(r.out.contains("cost_erased_bits"), "{base}: {r:?}");
                assert!(r.out.contains("clean.rc"), "{base}: {r:?}");
            }
        }
    }
    let r = diff(
        dir.path(),
        "burn.rc",
        "clean.rc",
        &["--zero-burn", "--json"],
        Exit::Ok,
    );
    let s = parse(&r.out);
    assert_eq!(
        s.field("totals")
            .field("cost_erased_bits")
            .field("base")
            .as_i64(),
        32
    );
    clear(&dir);
}

#[test]
fn diff_zero_burn_refuses_a_burning_target_in_every_format() {
    let dir = suite();
    for base in ["clean.rc", "burn.rc"] {
        for (target, count) in [("burn.rc", 1), ("two.rc", 2)] {
            for format in FORMATS {
                refused(
                    dir.path(),
                    base,
                    target,
                    &with(&["--zero-burn"], format),
                    count,
                );
            }
        }
    }
    clear(&dir);
}

#[test]
fn diff_zero_burn_counts_helper_procedure_burns() {
    let dir = suite();
    for (target, count) in [("helper.rc", 2), ("uncall.rc", 1), ("unused.rc", 1)] {
        for format in [&[][..], &["--json"][..]] {
            refused(
                dir.path(),
                target,
                target,
                &with(&["--zero-burn"], format),
                count,
            );
            refused(
                dir.path(),
                target,
                target,
                &with(&["--opt", "--zero-burn"], format),
                count,
            );
        }
    }
    clear(&dir);
}

#[test]
fn diff_zero_burn_gates_the_optimized_target() {
    let dir = suite();
    let r = diff(
        dir.path(),
        "burn.rc",
        "clean.rc",
        &["--opt", "--zero-burn", "--json"],
        Exit::Ok,
    );
    let s = parse(&r.out);
    assert_eq!(s.field("schema").as_str(), "recant.diff.v1");
    assert!(s.field("opt").as_bool());
    for format in FORMATS {
        refused(
            dir.path(),
            "clean.rc",
            "burn.rc",
            &with(&["--zero-burn", "--opt"], format),
            1,
        );
    }
    clear(&dir);
}

#[test]
fn diff_without_zero_burn_measures_a_burning_target() {
    let dir = suite();
    for format in FORMATS {
        let r = diff(dir.path(), "clean.rc", "burn.rc", format, Exit::Ok);
        assert!(r.out.contains("cost_erased_bits"), "{format:?}: {r:?}");
        assert!(!r.err.contains("--zero-burn"), "{format:?}: {r:?}");
    }
    clear(&dir);
}

#[test]
fn diff_zero_burn_usage_errors() {
    let dir = suite();
    let twice = diff(
        dir.path(),
        "clean.rc",
        "burn.rc",
        &["--zero-burn", "--zero-burn"],
        Exit::Usage,
    );
    assert!(twice.out.is_empty(), "{twice:?}");
    assert!(
        twice.err.contains("`--zero-burn` is given twice"),
        "{twice:?}"
    );
    let valued = diff(
        dir.path(),
        "clean.rc",
        "clean.rc",
        &["--zero-burn=yes"],
        Exit::Usage,
    );
    assert!(valued.out.is_empty(), "{valued:?}");
    clear(&dir);
}

#[test]
fn diff_zero_burn_refuses_before_vectors_regression_and_proofs() {
    let dir = suite();
    let gate = ["--zero-burn", "--fail-on-regression"];
    for format in [&[][..], &["--json"][..]] {
        refused(dir.path(), "clean.rc", "burn.rc", &with(&gate, format), 1);
        refused(
            dir.path(),
            "clean.rc",
            "burn.rc",
            &with(&["--zero-burn", "--store", "1,2,3"], format),
            1,
        );
        let pass = diff(
            dir.path(),
            "clean.rc",
            "clean.rc",
            &with(&gate, format),
            Exit::Ok,
        );
        assert!(pass.out.to_lowercase().contains("regression"), "{pass:?}");
    }
    let pass = diff(
        dir.path(),
        "burn.rc",
        "clean.rc",
        &["--zero-burn", "--fail-on-regression", "--json"],
        Exit::Ok,
    );
    assert!(
        parse(&pass.out)
            .field("regression")
            .field("passed")
            .as_bool()
    );
    let wide = diff(
        dir.path(),
        "clean.rc",
        "clean.rc",
        &["--zero-burn", "--store", "1,2,3"],
        Exit::Usage,
    );
    assert!(!wide.err.contains("--zero-burn failed"), "{wide:?}");
    let grown = diff(
        dir.path(),
        "clean.rc",
        "burn.rc",
        &["--fail-on-regression"],
        Exit::Diagnostics,
    );
    assert!(!grown.out.is_empty(), "{grown:?}");
    assert!(!grown.err.contains("--zero-burn"), "{grown:?}");

    let tools = no_tools();
    let prove = |target: &str| {
        let dir = dir.path().to_str().unwrap();
        let (base, target) = (format!("{dir}/clean.rc"), format!("{dir}/{target}"));
        let args = ["diff", &base, &target, "--zero-burn", "--prove"];
        (recant_tools(&args, &tools), target)
    };
    let (r, target) = prove("burn.rc");
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.is_empty(), "{r:?}");
    assert!(!r.err.contains("--prove"), "{r:?}");
    let want = format!("error: --zero-burn failed: {target} contains 1 burn/unburn instruction(s)");
    assert!(r.err.contains(&want), "{r:?}");
    let (r, _) = prove("clean.rc");
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("--prove: no Z3"), "{r:?}");
    assert!(!r.err.contains("--zero-burn"), "{r:?}");
    clear(&dir);
}

#[test]
fn diff_zero_burn_names_a_git_revision_target_by_its_specifier() {
    let root = examples_dir().join("../../..");
    let spec = "HEAD:spec/lang/examples/memory/burn.rc";
    let clean = Temp::with("diff-zero-burn-rev.rc", CLEAN);
    let clean = clean.path().to_str().unwrap();
    for format in [&[][..], &["--json"][..]] {
        let mut args = vec!["diff", clean, spec, "--zero-burn"];
        args.extend_from_slice(format);
        let r = recant_in(&root, &args);
        assert_eq!(r.code, Exit::Diagnostics, "{args:?}: {r:?}");
        assert!(r.out.is_empty(), "{args:?}: {r:?}");
        let want =
            format!("error: --zero-burn failed: {spec} contains 1 burn/unburn instruction(s)");
        assert!(r.err.contains(&want), "{args:?}: {r:?}");
        assert!(!r.err.contains("recant-diff-"), "{args:?}: {r:?}");
    }
    let r = recant_in(&root, &["diff", spec, clean, "--zero-burn", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s = parse(&r.out);
    assert_eq!(s.field("schema").as_str(), "recant.diff.v1");
    assert_eq!(s.field("base").as_str(), spec);
}
