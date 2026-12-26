use crate::lint_cli_and_gates::{BROKEN, CLEAN, FIXABLE, lint, write_tree};
use crate::lint_json::parse_json;
use crate::support::{Temp, example, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::process::Command;

const FIXED: &str =
    "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  \n  \n}\n// run: [7, 3] -> [7, 3]\n";
const ADVISORY: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += y - y\n}\n";
const MIXED: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() {\n  x += 0\n  x += y - y\n}\n";
const SELF_CANCEL: &str = "LINT-025 self-cancel [L1] (advisory): Subtracting a value from itself is always zero. Use two different values or replace with zero\n";
const FIX_DIFF: &str = "--- a/fix.rc\n+++ b/fix.rc\n@@ -2,8 +2,7 @@\n x: u32\n y: u32\n fn main() {\n-  x += 0\n-  x += y\n-  x -= y\n+  \n+  \n }\n // run: [7, 3] -> [7, 3]\n";

#[test]
fn lint_diff_previews_filters_readonly_and_conflicts() {
    let tree = write_tree(
        "lint-diff",
        &[
            ("fix.rc", FIXABLE),
            ("clean.rc", CLEAN),
            ("adv.rc", ADVISORY),
            ("mix.rc", MIXED),
            ("b/bad.rc", BROKEN),
        ],
    );
    let dir = tree.path();
    let r = recant_in(dir, &["lint", "--diff", "fix.rc"]);
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (Exit::Diagnostics, FIX_DIFF, "")
    );
    assert_eq!(fs::read_to_string(dir.join("fix.rc")).unwrap(), FIXABLE);
    let clean = recant_in(dir, &["lint", "--diff", "clean.rc"]);
    assert_eq!(
        (clean.code, clean.out.as_str(), clean.err.as_str()),
        (Exit::Ok, "", "")
    );
    let adv = recant_in(dir, &["lint", "--diff", "adv.rc"]);
    assert_eq!((adv.code, adv.out.as_str()), (Exit::Diagnostics, ""));
    assert_eq!(adv.err, format!("adv.rc:5:8: {SELF_CANCEL}"));
    let mix = recant_in(dir, &["lint", "--diff", "mix.rc"]);
    assert_eq!(mix.code, Exit::Diagnostics, "{mix:?}");
    assert!(mix.out.contains("-  x += 0\n+  \n"));
    assert_eq!(mix.err, format!("mix.rc:6:8: {SELF_CANCEL}"));
    let excluded = recant_in(
        dir,
        &[
            "lint",
            "--diff",
            "--exclude",
            "zero-update,inverse-pair",
            "fix.rc",
        ],
    );
    assert_eq!((excluded.code, excluded.out.as_str()), (Exit::Ok, ""));
    let only = recant_in(dir, &["lint", "--diff", "--rule", "zero-update", "fix.rc"]);
    assert!(only.out.contains("-  x += 0\n") && !only.out.contains("-  x += y\n"));
    let all = recant_in(dir, &["lint", "--diff", "mix.rc", "b", "fix.rc"]);
    assert_eq!(all.code, Exit::Diagnostics, "{all:?}");
    let p_fix = all.out.find("--- a/fix.rc").unwrap();
    let p_mix = all.out.find("--- a/mix.rc").unwrap();
    assert!(p_fix < p_mix, "{all:?}");
    assert!(all.err.contains("b/bad.rc:3:7: R-SYN-001"));
    assert!(all.err.ends_with(&format!("mix.rc:6:8: {SELF_CANCEL}")));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fix.rc");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let ro = recant_in(dir, &["lint", "--diff", "fix.rc"]);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            (ro.code, ro.out.as_str(), mode),
            (Exit::Diagnostics, FIX_DIFF, 0o444)
        );
    }

    for (flags, msg) in [
        (&["--fix"][..], "--diff and --fix cannot be combined"),
        (
            &["--json"],
            "--diff cannot be combined with --json or --format",
        ),
        (
            &["--format", "sarif"],
            "--diff cannot be combined with --json or --format",
        ),
    ] {
        let mut args = vec!["lint", "--diff"];
        args.extend_from_slice(flags);
        args.push("fix.rc");
        let bad = recant_in(dir, &args);
        assert_eq!((bad.code, bad.out.as_str()), (Exit::Usage, ""), "{flags:?}");
        assert!(bad.err.contains(msg), "{bad:?}");
    }

    let patch_file = Temp::with("lint-diff.patch", &r.out);
    let patched = Command::new("patch")
        .args(["-p1", "-s", "-i", "-"])
        .current_dir(dir)
        .stdin(fs::File::open(patch_file.path()).unwrap())
        .status()
        .expect("run patch");
    assert!(patched.success());
    assert_eq!(fs::read_to_string(dir.join("fix.rc")).unwrap(), FIXED);
    let again = recant_in(dir, &["lint", "--diff", "fix.rc"]);
    assert_eq!(
        (again.code, again.out.as_str(), again.err.as_str()),
        (Exit::Ok, "", "")
    );
}

#[test]
fn lint_symlinks_hidden_and_generated_dirs_excluded() {
    let proj = write_tree(
        "lint-hidden-dirs",
        &[
            ("recant.toml", "[package]\nname = 'app'\nversion = '1'\n"),
            ("src/main.rc", CLEAN),
            (".hidden/bad.rc", BROKEN),
            (".jj/bad.rc", BROKEN),
            (".worktrees/w/bad.rc", BROKEN),
        ],
    );
    let dir = proj.path();
    let l = recant_in(dir, &["lint", "."]);
    assert_eq!(
        (l.code, l.out.as_str(), l.err.as_str()),
        (Exit::Ok, "1 files, 0 unfixed lints, 0 fixed\n", "")
    );
    let c = recant_in(dir, &["check", "."]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    assert!(c.out.contains("Checked 1 file: 1 ok, 0 failed"));
    assert_eq!(recant_in(dir, &["lint", "--diff", "."]).code, Exit::Ok);
    let doc_r = recant_in(
        dir,
        &["doctor", "--project", dir.to_str().unwrap(), "--json"],
    );
    let checks = parse_json(&doc_r.out);
    let src_ver = checks
        .field("checks")
        .as_arr()
        .iter()
        .find(|c| c.field("name").as_str() == "sources")
        .unwrap()
        .field("version")
        .as_str();
    assert_eq!(src_ver, "1 .rc file");
    for hidden in [".hidden", ".jj", ".worktrees"] {
        for cmd in ["lint", "check"] {
            let r = recant_in(dir, &[cmd, hidden]);
            assert_eq!(r.code, Exit::Diagnostics, "{cmd} {hidden}: {r:?}");
            assert!(r.err.contains("bad.rc:3:7: R-SYN-001"), "{r:?}");
        }
    }

    #[cfg(unix)]
    {
        use crate::lint_cli_and_gates::manual_feistel;
        use std::os::unix::fs::symlink;
        let feistel = manual_feistel("f ^= p");
        let target = Temp::with("link-target.rc", &feistel);
        let root = write_tree(
            "lint-symlinks",
            &[
                ("target/skipped.rc", &feistel),
                (".git/skipped.rc", &feistel),
                ("visible.rc", &example("scoped/clamp_if.rc")),
            ],
        );
        let link = root.path().join("linked.rc");
        symlink(target.path(), &link).unwrap();
        let r = lint(root.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let s = parse_json(&r.out);
        assert!(s.field("ok").as_bool() && s.field("files").as_i64() == 1);
        assert!(s.field("lints").as_arr().is_empty());
        let r = lint(&link, &["--fix"]);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.err.contains("symbolic links"), "{r:?}");
        assert_eq!(fs::read_to_string(target.path()).unwrap(), feistel);
        let sym_dir = Temp::new("lint-sym-ancestor");
        symlink(root.path(), sym_dir.path()).unwrap();
        let ok = lint(&sym_dir.path().join("visible.rc"), &["--json"]);
        assert_eq!(ok.code, Exit::Ok, "{ok:?}");
        assert_eq!(parse_json(&ok.out).field("files").as_i64(), 1);
        fs::remove_file(sym_dir.path()).unwrap();
    }
}

#[test]
fn lint_rule_selection_exclusion_and_cli_errors() {
    let file = Temp::with("rule-selection.rc", FIXABLE);
    let combos: &[&[&str]] = &[
        &[
            "--rule",
            "zero-update,inverse-pair",
            "--exclude",
            "inverse-pair",
            "--json",
        ],
        &[
            "--rule",
            "LINT-007",
            "--rule",
            "LINT-008",
            "--exclude",
            "LINT-008",
            "--json",
        ],
        &[
            "--exclude",
            "LINT-008",
            "--exclude",
            "manual-uncompute",
            "--json",
        ],
        &["--exclude", "inverse-pair,manual-uncompute", "--json"],
    ];
    for flags in combos {
        let r = lint(file.path(), flags);
        assert_eq!(r.code, Exit::Diagnostics, "{flags:?}: {r:?}");
        let parsed = parse_json(&r.out);
        let codes: Vec<&str> = parsed
            .field("lints")
            .as_arr()
            .iter()
            .map(|i| i.field("code").as_str())
            .collect();
        assert_eq!(codes, ["LINT-007"], "{flags:?}");
    }
    for flags in [
        &["--rule", "LINT-001"][..],
        &["--rule", "LINT-007", "--exclude", "zero-update"],
    ] {
        assert_eq!(lint(file.path(), flags).code, Exit::Ok);
    }
    let partial = lint(
        file.path(),
        &[
            "--rule",
            "zero-update,inverse-pair",
            "--exclude",
            "inverse-pair",
            "--fix",
            "--json",
        ],
    );
    assert_eq!(partial.code, Exit::Ok, "{partial:?}");
    let s = parse_json(&partial.out);
    assert_eq!(s.field("fixed_count").as_i64(), 1);
    assert_eq!(
        s.field("lints").as_arr()[0].field("code").as_str(),
        "LINT-007"
    );
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(!text.contains("x += 0") && text.contains("x += y") && text.contains("x -= y"));
    let tested = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");

    let invalid = Temp::with("invalid-rules.rc", FIXABLE);
    for flag in ["--rule", "--exclude"] {
        for value in [
            "",
            ",",
            "zero-update,",
            "LINT-000",
            "LINT-028",
            "triple-swap",
            "zero-update,,inverse-pair",
        ] {
            let r = lint(invalid.path(), &[flag, value, "--fix"]);
            assert_eq!(r.code, Exit::Usage, "{flag} {value}: {r:?}");
            assert!(r.err.contains("rule"), "{r:?}");
            assert_eq!(fs::read_to_string(invalid.path()).unwrap(), FIXABLE);
        }
        assert_eq!(lint(invalid.path(), &[flag]).code, Exit::Usage);
    }
    for flags in [
        &["--format", "xml"][..],
        &["--format", ""],
        &["--format"],
        &["--json", "--format", "sarif"],
        &["--format", "human", "--json"],
    ] {
        assert_eq!(lint(invalid.path(), flags).code, Exit::Usage);
    }
    for args in [
        &["lint"][..],
        &["lint", "--bogus"],
        &["lint", "--params", "--json", "."],
        &["lint", "missing.rc"],
        &["lint", "README.md"],
        &["lint", "--json", "--json", "."],
    ] {
        let r = recant_in(&examples_dir(), args);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.err.contains("recant:"), "{r:?}");
    }
    let broken = example("scoped/clamp_if.rc").replace("call clamp_step(s, out)", "call");
    let bad = Temp::with("broken.rc", &broken);
    let park = Temp::with("park-stops.rc", &example("memory/park_stops.rc"));
    let r = recant(&[
        "lint",
        "--fix",
        "--json",
        bad.path().to_str().unwrap(),
        park.path().to_str().unwrap(),
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-SYN-") && r.err.contains("R-CHG-"));
    let s = parse_json(&r.out);
    assert!(!s.field("ok").as_bool());
    assert_eq!(
        (s.field("files").as_i64(), s.field("fixed_count").as_i64()),
        (2, 0)
    );
    assert_eq!(fs::read_to_string(bad.path()).unwrap(), broken);
    assert_eq!(
        fs::read_to_string(park.path()).unwrap(),
        example("memory/park_stops.rc")
    );
}
