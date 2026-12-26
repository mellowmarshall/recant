use std::collections::BTreeSet;
use std::path::Path;

use crate::tier_targets::{ReachableFiles, walk_lines};
use crate::tiers::{Test, tests_of, tier};

pub(crate) const OPT_IN_CFG: &str = "#[cfg(feature = \"opt-in\")]";

pub(crate) fn parse_feature_cfg(file: &str, line_no: usize, line: &str) -> bool {
    if line == OPT_IN_CFG {
        true
    } else if line.contains("feature") {
        panic!("{file}:{line_no}: unrecognized feature cfg on test/mod: {line}");
    } else {
        false
    }
}

pub(crate) fn opt_in_attr(file: &str, attrs: &[(usize, &str)]) -> bool {
    let in_tests = file.contains("/tests/") || file.starts_with("tests/");
    let mut gated = false;
    for (n, a) in attrs {
        if a.starts_with("#[cfg") && a.contains("feature") {
            if *a == OPT_IN_CFG {
                gated = true;
            } else if in_tests || a.contains("\"opt-in\"") {
                gated |= parse_feature_cfg(file, *n, a);
            }
        }
    }
    gated
}

pub(crate) fn assert_opt_in_bijection(
    root: &Path,
    all: &[Test],
    filter: &str,
    reachable: &ReachableFiles,
    tested_bins: &[String],
) {
    let mut missed = Vec::new();
    let mut hidden_ci = Vec::new();
    let mut ungated_opt_in = Vec::new();
    for t in all {
        let file = t.at.rsplit_once(':').map_or(t.at.as_str(), |(f, _)| f);
        let full = root.join("crates").join(file);
        let canon = std::fs::canonicalize(&full).unwrap_or(full);
        let in_ci = reachable.ci.contains(&canon);
        let in_opt = reachable.opt_in.contains(&canon);
        if !in_ci && !in_opt {
            missed.push(t);
            continue;
        }
        match tier(t, filter) {
            Some(1..=3) => {
                if !in_ci || t.opt_in_gated {
                    hidden_ci.push(t);
                }
            }
            Some(0) if !t.opt_in_gated && (in_ci || !in_opt) => {
                ungated_opt_in.push(t);
            }
            _ => {}
        }
    }
    assert!(
        missed.is_empty(),
        "#[test] in files not selected by scripts/ship/par-test.py (TESTED_BINS={tested_bins:?}): {missed:#?}"
    );
    assert!(
        hidden_ci.is_empty(),
        "Tier 1/2/3 tests gated behind `opt-in` or unreachable in default CI: {hidden_ci:#?}"
    );
    assert!(
        ungated_opt_in.is_empty(),
        "Tier 0 opt-in tests compiled in default CI (gate with `opt-in` feature): {ungated_opt_in:#?}"
    );
}

#[test]
fn opt_in_bijection_catches_near_misses() {
    let root = Path::new("/virtual-recant");
    let mixed = root.join("crates/pkg/tests/mixed.rs");
    let pure_opt = root.join("crates/pkg/tests/pure_opt.rs");
    let reachable = ReachableFiles {
        ci: BTreeSet::from([mixed]),
        opt_in: BTreeSet::from([pure_opt]),
    };

    let good: Vec<_> = [
        tests_of(
            "pkg/tests/mixed.rs",
            "#[test]\nfn t1() {}\n#[test]\n#[ignore = \"tier2\"]\nfn t2_ok() {}\n#[test]\n#[ignore = \"needs Z3\"]\nfn t3() {}\n#[cfg(feature = \"opt-in\")]\n#[test]\n#[ignore = \"needs Bend 2\"]\nfn opt_fn() {}\n",
        ),
        tests_of(
            "pkg/tests/pure_opt.rs",
            "#[test]\n#[ignore = \"needs clang\"]\nfn opt_mod() {}\n",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert_opt_in_bijection(root, &good, "t2_", &reachable, &[]);

    for bad_src in [
        "#[cfg(feature = \"opt-in\")]\n#[test]\nfn t1_gated() {}\n",
        "#[cfg(feature = \"opt-in\")]\n#[test]\n#[ignore = \"tier2\"]\nfn t2_gated() {}\n",
        "#[cfg(feature = \"opt-in\")]\n#[test]\n#[ignore = \"needs Z3\"]\nfn t3_gated() {}\n",
        "#[test]\n#[ignore = \"needs Bend 2\"]\nfn opt_ungated() {}\n",
    ] {
        let ts = tests_of("pkg/tests/mixed.rs", bad_src);
        let res = std::panic::catch_unwind(|| {
            assert_opt_in_bijection(root, &ts, "t2_", &reachable, &[]);
        });
        assert!(res.is_err(), "bijection missed: {bad_src:?}");
    }

    let hidden_in_opt = tests_of("pkg/tests/pure_opt.rs", "#[test]\nfn t1() {}\n");
    assert!(
        std::panic::catch_unwind(|| {
            assert_opt_in_bijection(root, &hidden_in_opt, "t2_", &reachable, &[]);
        })
        .is_err()
    );

    let src_cfg = tests_of(
        "pkg/src/lib.rs",
        "#[cfg(feature = \"std\")]\n#[test]\nfn ok_src_cfg() {}\n",
    );
    assert_eq!(src_cfg.len(), 1);
    assert!(!src_cfg[0].opt_in_gated);

    assert!(
        std::panic::catch_unwind(|| {
            tests_of(
                "pkg/tests/mixed.rs",
                "#[cfg(feature = \"other\")]\n#[test]\nfn bad_cfg() {}\n",
            )
        })
        .is_err()
    );
    for (path, is_test, text) in [
        (
            "pkg/tests/main.rs",
            true,
            "#[cfg(feature = \"other\")]\nmod sub;\n",
        ),
        (
            "pkg/tests/main.rs",
            true,
            "#![cfg(feature = \"opt-in\")]\n#[test]\nfn t() {}\n",
        ),
        (
            "pkg/tests/main.rs",
            true,
            "#![cfg(feature = \"other\")]\n#[test]\nfn t() {}\n",
        ),
        (
            "pkg/src/lib.rs",
            false,
            "#![cfg(feature = \"opt-in\")]\n#[test]\nfn t() {}\n",
        ),
        (
            "pkg/src/lib.rs",
            false,
            "#[cfg(feature = \"opt-in\")]\nmod hidden {\n}\n",
        ),
    ] {
        let res = std::panic::catch_unwind(|| {
            let mut out = ReachableFiles {
                ci: BTreeSet::new(),
                opt_in: BTreeSet::new(),
            };
            let p = Path::new(path);
            walk_lines(p, text, true, is_test, false, &mut out);
        });
        assert!(res.is_err(), "walk_lines missed: {path} {text:?}");
    }

    let p = Path::new("pkg/src/lib.rs");
    let cfg = "#![cfg(feature = \"std\")]\n";
    let mut ok = ReachableFiles {
        ci: BTreeSet::new(),
        opt_in: BTreeSet::new(),
    };
    walk_lines(p, cfg, true, false, false, &mut ok);

    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let tmp = base.join(format!("tier-opt-in-{}", std::process::id()));
    let src_dir = tmp.join("crates/pkg/src");
    std::fs::create_dir_all(&src_dir).expect("create tmp src");
    let lib_rs = src_dir.join("lib.rs");
    let hidden_rs = src_dir.join("hidden.rs");
    let ok_rs = src_dir.join("ok.rs");
    let src = "#[cfg(feature = \"opt-in\")]\nmod hidden;\n#[cfg(feature = \"std\")]\nmod ok;\n";
    let t1 = "#[test]\nfn t1() {}\n";
    std::fs::write(&lib_rs, src).expect("write lib.rs");
    std::fs::write(&hidden_rs, t1).expect("write hidden.rs");
    std::fs::write(&ok_rs, t1).expect("write ok.rs");
    let mut src_out = ReachableFiles {
        ci: BTreeSet::new(),
        opt_in: BTreeSet::new(),
    };
    walk_lines(&lib_rs, src, true, false, false, &mut src_out);
    let hidden_canon = std::fs::canonicalize(&hidden_rs).expect("canon");
    let ok_canon = std::fs::canonicalize(&ok_rs).expect("canon");
    assert!(!src_out.ci.contains(&hidden_canon));
    assert!(src_out.opt_in.contains(&hidden_canon));
    assert!(src_out.ci.contains(&ok_canon));
    assert!(!src_out.opt_in.contains(&ok_canon));
    let ok_ts = tests_of("pkg/src/ok.rs", t1);
    assert_opt_in_bijection(&tmp, &ok_ts, "t2_", &src_out, &[]);
    let hidden_ts = tests_of("pkg/src/hidden.rs", t1);
    let hidden_res = std::panic::catch_unwind(|| {
        assert_opt_in_bijection(&tmp, &hidden_ts, "t2_", &src_out, &[]);
    });
    std::fs::remove_dir_all(&tmp).ok();
    assert!(hidden_res.is_err());
}
