#![doc = "End-to-end CLI tests for `.recant/store`, `--no-cache`, `--affected`, `--fast`, and `--trace-phases`."]

use crate::cli_json::{Json, parse, parse_lines};
use crate::support::{Ran, TempDir, no_tools, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\nlib = { path = \"vendor\" }\n";
const LEAF_V1: &str = "edition \"2027\"\nconst DELTA: u32 = 3\n";
const LEAF_V2: &str = "edition \"2027\"\nconst DELTA: u32 = 5\n";
const MID: &str =
    "edition \"2027\"\nimport \"leaf.rc\" as leaf\nconst STEP: u32 = leaf::DELTA + 1\n";
const MAIN_OK: &str = "edition \"2027\"\nimport \"lib/mid.rc\" as mid\nx: u32\nfn main() {\n  x += mid::STEP\n}\n// run: [1] -> [5]\n";
const LINT_FIXABLE: &str = "edition \"2027\"\nimport \"lib/mid.rc\" as mid\nx: u32\nfn main() {\n  x += 0\n  x += mid::STEP\n}\n// run: [1] -> [5]\n";
const STANDALONE_OK: &str =
    "edition \"2027\"\nx: u32\nfn main() {\n  x += 2\n}\n// run: [1] -> [3]\n";
const FAILING_VEC: &str =
    "edition \"2027\"\nx: u32\nfn main() {\n  x += 2\n}\n// run: [1] -> [99]\n";
const CONTRACT_PROG: &str = "edition \"2027\"\nx: u32\nfn main()\n  ensures x == old(x) + 1\n{\n  x += 1\n}\n// run: [2] -> [3]\n";
const BROKEN_REVERSIBILITY: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += x\n}\n";

fn recant_in_tools(dir: &Path, args: &[&str], tools: &Path) -> Ran {
    let out = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir)
        .env("RECANT_TOOLS", tools)
        .args(args)
        .output()
        .expect("run recant with tools");
    let code = match out.status.code() {
        Some(0) => Exit::Ok,
        Some(1) => Exit::Diagnostics,
        Some(2) => Exit::Usage,
        other => panic!("unexpected exit code {other:?}"),
    };
    Ran {
        code,
        out: String::from_utf8(out.stdout).expect("utf8 stdout"),
        err: String::from_utf8(out.stderr).expect("utf8 stderr"),
    }
}

fn setup_project(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    dir.write("recant.toml", MANIFEST);
    dir.write("vendor/leaf.rc", LEAF_V1);
    dir.write("vendor/mid.rc", MID);
    dir.write("src/main.rc", MAIN_OK);
    dir.write("src/solo.rc", STANDALONE_OK);
    dir
}

fn traces(err: &str) -> Vec<Json> {
    let lines: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("{\"schema\":\"recant.trace.v1\""))
        .collect();
    assert!(!lines.is_empty(), "expected trace JSON on stderr: {err:?}");
    parse_lines(&lines.join("\n"))
}

fn assert_trace_shape(t: &Json, cmd: &str, target: &str, want_hit: bool) {
    assert_eq!(t.field("schema").as_str(), "recant.trace.v1");
    assert_eq!(t.field("command").as_str(), cmd);
    assert_eq!(t.field("target").as_str(), target);
    assert_eq!(t.field("cache_hit").as_bool(), want_hit, "{t:?}");
    for key in ["lex_us", "parse_us", "check_us", "mir_us", "total_us"] {
        assert!(t.field(key).as_i64() >= 0, "{key}: {t:?}");
    }
    if want_hit {
        for key in ["lex_us", "parse_us", "check_us", "mir_us"] {
            assert_eq!(t.field(key).as_i64(), 0, "warm {key}: {t:?}");
        }
    }
}

fn store_json_files(root: &Path, sub: &str) -> Vec<PathBuf> {
    let dir = root.join(".recant/store/v1").join(sub);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| {
            let p = e.ok()?.path();
            p.extension().is_some_and(|x| x == "json").then_some(p)
        })
        .collect()
}

#[test]
fn cold_warm_parity_and_no_cache_across_check_lint_and_test() {
    let dir = setup_project("inc-parity");
    dir.write("src/linty.rc", LINT_FIXABLE);
    dir.write("src/broken.rc", BROKEN_REVERSIBILITY);
    let root = dir.path();

    let nc = recant_in(root, &["check", "--no-cache", "--json", "src/main.rc"]);
    assert_eq!(
        (nc.code, nc.out.as_str(), nc.err.as_str()),
        (Exit::Ok, "[]\n", "")
    );
    assert!(
        !root.join(".recant/store").exists(),
        "--no-cache wrote store"
    );

    for args in [
        &["check", "src/main.rc"][..],
        &["check", "--json", "src/main.rc"],
        &["check", "--format", "sarif", "src/main.rc"],
        &["check", "src/broken.rc"],
        &["check", "--json", "src/broken.rc"],
        &["check", "src/main.rc", "src/solo.rc"],
        &["check", "--json", "src/main.rc", "src/solo.rc"],
        &["check", "--format", "sarif", "src/main.rc", "src/broken.rc"],
    ] {
        let cold = recant_in(root, args);
        let warm = recant_in(root, args);
        assert_eq!(cold, warm, "check parity mismatch for {args:?}");
    }
    assert!(!store_json_files(root, "verdicts").is_empty());
    assert!(!store_json_files(root, "deps").is_empty());

    for args in [
        &["lint", "src/linty.rc"][..],
        &["lint", "--json", "src/linty.rc"],
        &["lint", "--format", "sarif", "src/linty.rc"],
        &["lint", "src/broken.rc"],
    ] {
        let cold = recant_in(root, args);
        let warm = recant_in(root, args);
        assert_eq!(cold, warm, "lint parity mismatch for {args:?}");
    }

    let fix = recant_in(root, &["lint", "--fix", "--json", "src/linty.rc"]);
    assert_eq!(fix.code, Exit::Ok, "{fix:?}");
    assert!(
        !fs::read_to_string(root.join("src/linty.rc"))
            .unwrap()
            .contains("x += 0")
    );
    let post_fix = recant_in(root, &["lint", "--json", "src/linty.rc"]);
    assert_eq!(post_fix.code, Exit::Ok, "{post_fix:?}");
    assert!(parse(&post_fix.out).field("ok").as_bool());

    for args in [
        &["test", "src/main.rc"][..],
        &["test", "--json", "src/main.rc"],
        &["test", "--format", "sarif", "src/main.rc"],
        &["test", "--format", "junit", "src/main.rc"],
        &["test", "--engine", "both", "--opt", "--json", "src/main.rc"],
    ] {
        let cold = recant_in(root, args);
        let warm = recant_in(root, args);
        assert_eq!(cold, warm, "test parity mismatch for {args:?}");
    }

    let bypass = recant_in(
        root,
        &[
            "check",
            "--no-cache",
            "--trace-phases",
            "--json",
            "src/main.rc",
        ],
    );
    assert_eq!(bypass.code, Exit::Ok);
    assert_eq!(bypass.out, "[]\n");
    let ts = traces(&bypass.err);
    assert_eq!(ts.len(), 1);
    assert_trace_shape(&ts[0], "check", "src/main.rc", false);
}

#[test]
fn transitive_import_and_manifest_edits_invalidate_cache() {
    let dir = setup_project("inc-invalidate");
    let root = dir.path();

    let c1 = recant_in(root, &["check", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!((c1.code, c1.out.as_str()), (Exit::Ok, "[]\n"));
    assert_trace_shape(&traces(&c1.err)[0], "check", "src/main.rc", false);

    let c2 = recant_in(root, &["check", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!((c2.code, c2.out.as_str()), (Exit::Ok, "[]\n"));
    assert_trace_shape(&traces(&c2.err)[0], "check", "src/main.rc", true);

    let t1 = recant_in(root, &["test", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(t1.code, Exit::Ok, "{t1:?}");
    assert!(parse(&t1.out).field("passed").as_bool());
    assert_trace_shape(&traces(&t1.err)[0], "test", "src/main.rc", false);

    let t2 = recant_in(root, &["test", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(t2.code, Exit::Ok);
    assert_eq!(t1.out, t2.out);
    assert_trace_shape(&traces(&t2.err)[0], "test", "src/main.rc", true);

    dir.write("vendor/leaf.rc", LEAF_V2);
    let t_edit = recant_in(root, &["test", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(t_edit.code, Exit::Diagnostics, "{t_edit:?}");
    assert!(!parse(&t_edit.out).field("passed").as_bool());
    assert_trace_shape(&traces(&t_edit.err)[0], "test", "src/main.rc", false);

    let c_edit = recant_in(root, &["check", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(c_edit.code, Exit::Ok);
    assert_trace_shape(&traces(&c_edit.err)[0], "check", "src/main.rc", false);

    dir.write("vendor/leaf.rc", LEAF_V1);
    let t_revert = recant_in(root, &["test", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(t_revert.code, Exit::Ok);
    assert_trace_shape(&traces(&t_revert.err)[0], "test", "src/main.rc", true);

    dir.write("vendor2/leaf.rc", LEAF_V2);
    dir.write("vendor2/mid.rc", MID);
    dir.write(
        "recant.toml",
        &MANIFEST.replace("path = \"vendor\"", "path = \"vendor2\""),
    );
    let t_man = recant_in(root, &["test", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(t_man.code, Exit::Diagnostics, "{t_man:?}");
    assert!(!parse(&t_man.out).field("passed").as_bool());
    assert_trace_shape(&traces(&t_man.err)[0], "test", "src/main.rc", false);

    dir.write("recant.toml", "[package\nbroken");
    let bad_c1 = recant_in(root, &["check", "--trace-phases", "src/solo.rc"]);
    assert_eq!(bad_c1.code, Exit::Diagnostics, "{bad_c1:?}");
    let bad_l = recant_in(root, &["lint", "src/solo.rc"]);
    assert_eq!(bad_l.code, Exit::Diagnostics, "{bad_l:?}");
    dir.write(
        "recant.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"9999\"\n",
    );
    let bad_c2 = recant_in(root, &["check", "--trace-phases", "src/solo.rc"]);
    assert_eq!(bad_c2.code, Exit::Diagnostics, "{bad_c2:?}");
    assert!(bad_c2.err.contains("9999"), "{bad_c2:?}");
    assert_trace_shape(&traces(&bad_c2.err)[0], "check", "src/solo.rc", false);
    dir.write("recant.toml", MANIFEST);
    let fixed_c = recant_in(root, &["check", "src/solo.rc"]);
    assert_eq!(fixed_c.code, Exit::Ok, "{fixed_c:?}");
    let fixed_l = recant_in(root, &["lint", "src/solo.rc"]);
    assert_eq!(fixed_l.code, Exit::Ok, "{fixed_l:?}");
}

#[test]
fn affected_skips_passing_targets_and_reruns_on_edit_or_failure() {
    let dir = setup_project("inc-affected");
    dir.write("src/fail.rc", FAILING_VEC);
    let root = dir.path();

    let warm = recant_in(root, &["test", "src/main.rc", "src/solo.rc"]);
    assert_eq!(warm.code, Exit::Ok, "{warm:?}");

    let skip_txt = recant_in(root, &["test", "--affected", "src/main.rc", "src/solo.rc"]);
    assert_eq!(skip_txt.code, Exit::Ok, "{skip_txt:?}");
    assert!(
        skip_txt
            .out
            .contains("SKIP src/main.rc  cached (unchanged)"),
        "{}",
        skip_txt.out
    );
    assert!(
        skip_txt
            .out
            .contains("SKIP src/solo.rc  cached (unchanged)"),
        "{}",
        skip_txt.out
    );
    assert!(
        skip_txt
            .out
            .contains("2 files (0 run, 2 skipped, 0 failed)"),
        "{}",
        skip_txt.out
    );

    let skip_json = recant_in(
        root,
        &["test", "--affected", "--json", "src/main.rc", "src/solo.rc"],
    );
    assert_eq!(skip_json.code, Exit::Ok, "{skip_json:?}");
    let sj = parse(&skip_json.out);
    assert!(sj.field("passed").as_bool());
    assert!(sj.field("affected").as_bool());
    assert_eq!(sj.field("files_total").as_i64(), 2);
    assert_eq!(sj.field("files_run").as_i64(), 0);
    assert_eq!(sj.field("files_skipped").as_i64(), 2);
    assert!(
        sj.field("files")
            .as_arr()
            .iter()
            .all(|f| f.field("skipped").as_bool())
    );

    dir.write("vendor/leaf.rc", LEAF_V2);
    let partial = recant_in(
        root,
        &["test", "--affected", "--json", "src/main.rc", "src/solo.rc"],
    );
    assert_eq!(partial.code, Exit::Diagnostics, "{partial:?}");
    let pj = parse(&partial.out);
    assert!(!pj.field("passed").as_bool());
    assert_eq!(pj.field("files_total").as_i64(), 2);
    assert_eq!(pj.field("files_run").as_i64(), 1);
    assert_eq!(pj.field("files_skipped").as_i64(), 1);
    assert_eq!(pj.field("files_failed").as_i64(), 1);
    let files = pj.field("files").as_arr();
    assert!(!files[0].field("skipped").as_bool() && !files[0].field("passed").as_bool());
    assert!(files[1].field("skipped").as_bool() && files[1].field("passed").as_bool());

    let fail_first = recant_in(root, &["test", "src/fail.rc"]);
    assert_eq!(fail_first.code, Exit::Diagnostics);
    let fail_aff = recant_in(root, &["test", "--affected", "--json", "src/fail.rc"]);
    assert_eq!(fail_aff.code, Exit::Diagnostics);
    let fj = parse(&fail_aff.out);
    assert_eq!(fj.field("files_run").as_i64(), 1);
    assert_eq!(fj.field("files_skipped").as_i64(), 0);
}

#[test]
fn fast_mode_skips_heavy_passes_and_isolates_cache_keys() {
    let dir = TempDir::new("inc-fast");
    dir.write("recant.toml", MANIFEST);
    dir.write("contract.rc", CONTRACT_PROG);
    dir.write("broken.rc", BROKEN_REVERSIBILITY);
    let root = dir.path();
    let tools = no_tools();

    let fast_broken = recant_in(root, &["check", "--fast", "--json", "broken.rc"]);
    assert_eq!(fast_broken.code, Exit::Diagnostics, "{fast_broken:?}");
    assert!(fast_broken.out.contains("R-WF-004"), "{}", fast_broken.out);

    let fast_chk1 = recant_in_tools(
        root,
        &[
            "check",
            "--prove",
            "--fast",
            "--json",
            "--trace-phases",
            "contract.rc",
        ],
        &tools,
    );
    assert_eq!(
        (fast_chk1.code, fast_chk1.out.as_str()),
        (Exit::Ok, "[]\n"),
        "{fast_chk1:?}"
    );
    assert_trace_shape(&traces(&fast_chk1.err)[0], "check", "contract.rc", false);

    let fast_chk2 = recant_in_tools(
        root,
        &[
            "check",
            "--prove",
            "--fast",
            "--json",
            "--trace-phases",
            "contract.rc",
        ],
        &tools,
    );
    assert_eq!((fast_chk2.code, fast_chk2.out.as_str()), (Exit::Ok, "[]\n"));
    assert_trace_shape(&traces(&fast_chk2.err)[0], "check", "contract.rc", true);

    let full_chk = recant_in_tools(
        root,
        &[
            "check",
            "--prove",
            "--json",
            "--trace-phases",
            "contract.rc",
        ],
        &tools,
    );
    assert_eq!(full_chk.code, Exit::Diagnostics, "{full_chk:?}");
    assert!(full_chk.out.contains("no Z3"), "{}", full_chk.out);
    assert_trace_shape(&traces(&full_chk.err)[0], "check", "contract.rc", false);

    let fast_test = recant_in_tools(
        root,
        &[
            "test",
            "--prove",
            "--opt",
            "--fast",
            "--json",
            "--trace-phases",
            "contract.rc",
        ],
        &tools,
    );
    assert_eq!(fast_test.code, Exit::Ok, "{fast_test:?}");
    assert!(parse(&fast_test.out).field("passed").as_bool());
    assert_trace_shape(&traces(&fast_test.err)[0], "test", "contract.rc", false);

    let full_prove_test = recant_in_tools(
        root,
        &[
            "test",
            "--prove",
            "--opt",
            "--json",
            "--trace-phases",
            "contract.rc",
        ],
        &tools,
    );
    assert_eq!(
        full_prove_test.code,
        Exit::Diagnostics,
        "{full_prove_test:?}"
    );
    assert!(
        full_prove_test.out.contains("no Z3"),
        "{}",
        full_prove_test.out
    );
    assert_trace_shape(
        &traces(&full_prove_test.err)[0],
        "test",
        "contract.rc",
        false,
    );

    let fast_plain = recant_in(root, &["test", "--fast", "contract.rc"]);
    assert_eq!(fast_plain.code, Exit::Ok, "{fast_plain:?}");

    let full_aff = recant_in(root, &["test", "--affected", "--json", "contract.rc"]);
    assert_eq!(full_aff.code, Exit::Ok, "{full_aff:?}");
    let faj = parse(&full_aff.out);
    assert_eq!(
        faj.field("files_run").as_i64(),
        1,
        "fast pass must not poison full --affected"
    );
    assert_eq!(faj.field("files_skipped").as_i64(), 0);

    let deny_src = "edition \"2027\"\na: u32\nb: u32\n#[deny(thermodynamic_loss)]\nfn main() {\n  b += a\n  burn a\n}\n// run: [3, 0] -> [0, 3] with horizon\n";
    dir.write("deny_loss.rc", deny_src);
    let fast_deny = recant_in(
        root,
        &[
            "check",
            "--fast",
            "--json",
            "--trace-phases",
            "deny_loss.rc",
        ],
    );
    assert_eq!(
        (fast_deny.code, fast_deny.out.as_str()),
        (Exit::Ok, "[]\n"),
        "{fast_deny:?}"
    );
    assert_trace_shape(&traces(&fast_deny.err)[0], "check", "deny_loss.rc", false);
    let full_deny = recant_in(root, &["check", "--json", "--trace-phases", "deny_loss.rc"]);
    assert_eq!(full_deny.code, Exit::Diagnostics, "{full_deny:?}");
    assert!(full_deny.out.contains("R-NRG-004"), "{}", full_deny.out);
    assert_trace_shape(&traces(&full_deny.err)[0], "check", "deny_loss.rc", false);
}

#[test]
fn batch_trace_absent_deps_and_manifest_creation_invalidate_cleanly() {
    let dir = TempDir::new("inc-batch-absent");
    dir.write("a.rc", STANDALONE_OK);
    dir.write("b.rc", STANDALONE_OK);
    let root = dir.path();

    let b1 = recant_in(root, &["check", "--json", "--trace-phases", "a.rc", "b.rc"]);
    assert_eq!(b1.code, Exit::Ok, "{b1:?}");
    let j1 = parse(&b1.out);
    assert!(j1.field("ok").as_bool() && j1.field("files_checked").as_i64() == 2);
    let t1 = traces(&b1.err);
    assert_eq!(t1.len(), 2);
    assert_trace_shape(&t1[0], "check", "a.rc", false);
    assert_trace_shape(&t1[1], "check", "b.rc", false);

    let b2 = recant_in(root, &["check", "--json", "--trace-phases", "a.rc", "b.rc"]);
    assert_eq!((b2.code, b2.out.as_str()), (Exit::Ok, b1.out.as_str()));
    let t2 = traces(&b2.err);
    assert_eq!(t2.len(), 2);
    assert_trace_shape(&t2[0], "check", "a.rc", true);
    assert_trace_shape(&t2[1], "check", "b.rc", true);

    dir.write(
        "a.rc",
        "edition \"2027\"\nx: u32\nfn main() {\n  x += 7\n}\n",
    );
    let b3 = recant_in(root, &["check", "--json", "--trace-phases", "a.rc", "b.rc"]);
    assert_eq!(b3.code, Exit::Ok, "{b3:?}");
    let t3 = traces(&b3.err);
    assert_eq!(t3.len(), 2);
    assert_trace_shape(&t3[0], "check", "a.rc", false);
    assert_trace_shape(&t3[1], "check", "b.rc", true);

    dir.write(
        "recant.toml",
        "[package]\nname = \"strict\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    );
    let after_man = recant_in(root, &["check", "--json", "--trace-phases", "b.rc"]);
    assert_eq!(after_man.code, Exit::Diagnostics, "{after_man:?}");
    assert_trace_shape(&traces(&after_man.err)[0], "check", "b.rc", false);

    let miss_dir = TempDir::new("inc-absent-import");
    miss_dir.write(
        "use_dep.rc",
        "edition \"2027\"\nimport \"later.rc\" as l\nx: u32\nfn main() {\n  x += l::DELTA\n}\n",
    );
    let mroot = miss_dir.path();
    let m1 = recant_in(mroot, &["check", "--json", "--trace-phases", "use_dep.rc"]);
    assert_eq!(m1.code, Exit::Diagnostics, "{m1:?}");
    assert_trace_shape(&traces(&m1.err)[0], "check", "use_dep.rc", false);
    let m2 = recant_in(mroot, &["check", "--json", "--trace-phases", "use_dep.rc"]);
    assert_eq!(
        (m2.code, m2.out.as_str()),
        (Exit::Diagnostics, m1.out.as_str())
    );
    assert_trace_shape(&traces(&m2.err)[0], "check", "use_dep.rc", true);
    miss_dir.write("later.rc", LEAF_V1);
    let m3 = recant_in(mroot, &["check", "--json", "--trace-phases", "use_dep.rc"]);
    assert_eq!((m3.code, m3.out.as_str()), (Exit::Ok, "[]\n"), "{m3:?}");
    assert_trace_shape(&traces(&m3.err)[0], "check", "use_dep.rc", false);
}

#[test]
fn corrupt_and_stale_store_entries_recover_safely_and_concurrently() {
    let dir = setup_project("inc-corrupt");
    let root = dir.path();

    assert_eq!(
        recant_in(root, &["check", "--json", "src/main.rc"]).code,
        Exit::Ok
    );
    assert_eq!(
        recant_in(root, &["lint", "--json", "src/main.rc"]).code,
        Exit::Ok
    );
    assert_eq!(
        recant_in(root, &["test", "--json", "src/main.rc"]).code,
        Exit::Ok
    );

    for p in store_json_files(root, "verdicts") {
        fs::write(&p, "{truncated corrupt json").expect("corrupt verdict");
    }
    let chk = recant_in(root, &["check", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!((chk.code, chk.out.as_str()), (Exit::Ok, "[]\n"), "{chk:?}");
    assert_trace_shape(&traces(&chk.err)[0], "check", "src/main.rc", false);

    let chk_rebuilt = recant_in(root, &["check", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(
        (chk_rebuilt.code, chk_rebuilt.out.as_str()),
        (Exit::Ok, "[]\n")
    );
    assert_trace_shape(&traces(&chk_rebuilt.err)[0], "check", "src/main.rc", true);

    let tst = recant_in(root, &["test", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!(tst.code, Exit::Ok, "{tst:?}");
    assert_trace_shape(&traces(&tst.err)[0], "test", "src/main.rc", false);

    let lnt = recant_in(root, &["lint", "--json", "src/main.rc"]);
    assert_eq!(lnt.code, Exit::Ok, "{lnt:?}");
    assert!(parse(&lnt.out).field("ok").as_bool());

    for sub in ["deps", "verdicts"] {
        for p in store_json_files(root, sub) {
            let text = fs::read_to_string(&p).expect("read cached entry");
            let bumped = text.replace("\"version\":1", "\"version\":999");
            assert_ne!(text, bumped, "expected version field in {}", p.display());
            fs::write(&p, bumped).expect("write stale version");
        }
    }
    let stale = recant_in(root, &["check", "--json", "--trace-phases", "src/main.rc"]);
    assert_eq!((stale.code, stale.out.as_str()), (Exit::Ok, "[]\n"));
    assert_trace_shape(&traces(&stale.err)[0], "check", "src/main.rc", false);

    let mut handles = Vec::new();
    for _ in 0..4 {
        let p = root.to_path_buf();
        handles.push(std::thread::spawn(recant_meter::carry(move || {
            let c = recant_in(&p, &["check", "--json", "src/main.rc", "src/solo.rc"]);
            let t = recant_in(&p, &["test", "--json", "src/main.rc", "src/solo.rc"]);
            (c, t)
        })));
    }
    for h in handles {
        let (c, t) = h.join().expect("join worker");
        assert_eq!(c.code, Exit::Ok, "{c:?}");
        assert!(parse(&c.out).field("ok").as_bool());
        assert_eq!(t.code, Exit::Ok, "{t:?}");
        assert!(parse(&t.out).field("passed").as_bool());
    }
}

fn recant_in_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Ran {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
    cmd.current_dir(dir).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run recant with env");
    let code = match out.status.code() {
        Some(0) => Exit::Ok,
        Some(1) => Exit::Diagnostics,
        Some(2) => Exit::Usage,
        other => panic!("unexpected exit code {other:?}"),
    };
    Ran {
        code,
        out: String::from_utf8(out.stdout).expect("utf8 stdout"),
        err: String::from_utf8(out.stderr).expect("utf8 stderr"),
    }
}

#[test]
fn named_import_missing_shadowing_and_stdlib_invalidate_cleanly() {
    let dir = TempDir::new("inc-named-imports");
    dir.write("recant.toml", MANIFEST);
    dir.write("vendor/placeholder.rc", LEAF_V1);
    dir.write(
        "src/dep_miss.rc",
        "edition \"2027\"\nimport \"lib/later.rc\" as later\nx: u32\nfn main() {\n  x += later::DELTA\n}\n// run: [1] -> [4]\n",
    );
    let root = dir.path();

    let m1 = recant_in(
        root,
        &["check", "--json", "--trace-phases", "src/dep_miss.rc"],
    );
    assert_eq!(m1.code, Exit::Diagnostics, "{m1:?}");
    assert_trace_shape(&traces(&m1.err)[0], "check", "src/dep_miss.rc", false);
    dir.write("vendor/later.rc", LEAF_V1);
    let m2 = recant_in(
        root,
        &["check", "--json", "--trace-phases", "src/dep_miss.rc"],
    );
    assert_eq!((m2.code, m2.out.as_str()), (Exit::Ok, "[]\n"), "{m2:?}");
    assert_trace_shape(&traces(&m2.err)[0], "check", "src/dep_miss.rc", false);

    dir.write("vendor/src/shadow.rc", LEAF_V1);
    dir.write(
        "src/use_shadow.rc",
        "edition \"2027\"\nimport \"lib/shadow.rc\" as sh\nx: u32\nfn main() {\n  x += sh::DELTA\n}\n// run: [1] -> [4]\n",
    );
    let s1 = recant_in(root, &["test", "--json", "src/use_shadow.rc"]);
    assert_eq!(s1.code, Exit::Ok, "{s1:?}");
    dir.write("vendor/shadow.rc", LEAF_V2);
    let s2 = recant_in(root, &["test", "--affected", "--json", "src/use_shadow.rc"]);
    assert_eq!(s2.code, Exit::Diagnostics, "{s2:?}");
    let sj = parse(&s2.out);
    assert_eq!(sj.field("files_run").as_i64(), 1);
    assert_eq!(sj.field("files_skipped").as_i64(), 0);

    dir.write(
        "src/use_sub.rc",
        "edition \"2027\"\nimport \"sub/helper.rc\" as h\nx: u32\nfn main() {\n  x += h::DELTA\n}\n",
    );
    let sub1 = recant_in(
        root,
        &["check", "--json", "--trace-phases", "src/use_sub.rc"],
    );
    assert_eq!(sub1.code, Exit::Diagnostics, "{sub1:?}");
    dir.write("src/sub/helper.rc", LEAF_V1);
    let sub2 = recant_in(
        root,
        &["check", "--json", "--trace-phases", "src/use_sub.rc"],
    );
    assert_eq!(
        (sub2.code, sub2.out.as_str()),
        (Exit::Ok, "[]\n"),
        "{sub2:?}"
    );
    assert_trace_shape(&traces(&sub2.err)[0], "check", "src/use_sub.rc", false);

    dir.write(
        "src/use_std.rc",
        "edition \"2027\"\nimport \"std/mod_a.rc\" as mod_a\nx: u32\nfn main() {\n  x += mod_a::DELTA\n}\n// run: [1] -> [4]\n",
    );
    let std_a = root.join("std_missing");
    let std_a_str = std_a.to_str().unwrap();
    let st1 = recant_in_env(
        root,
        &["check", "--json", "--trace-phases", "src/use_std.rc"],
        &[("RECANT_STDLIB", std_a_str)],
    );
    assert_eq!(st1.code, Exit::Diagnostics, "{st1:?}");
    fs::create_dir_all(&std_a).unwrap();
    fs::write(std_a.join("mod_a.rc"), LEAF_V1).unwrap();
    let st2 = recant_in_env(
        root,
        &["test", "--json", "--trace-phases", "src/use_std.rc"],
        &[("RECANT_STDLIB", std_a_str)],
    );
    assert_eq!(st2.code, Exit::Ok, "{st2:?}");
    assert_trace_shape(&traces(&st2.err)[0], "test", "src/use_std.rc", false);

    let std_b = root.join("std_b");
    fs::create_dir_all(&std_b).unwrap();
    fs::write(std_b.join("mod_a.rc"), LEAF_V2).unwrap();
    let std_b_str = std_b.to_str().unwrap();
    let st3 = recant_in_env(
        root,
        &["test", "--json", "--trace-phases", "src/use_std.rc"],
        &[("RECANT_STDLIB", std_b_str)],
    );
    assert_eq!(st3.code, Exit::Diagnostics, "{st3:?}");
    assert_trace_shape(&traces(&st3.err)[0], "test", "src/use_std.rc", false);
}

#[test]
fn cross_cwd_budgets_symlinks_and_legacy_root_isolate_cache() {
    let dir = TempDir::new("inc-cwd-links");
    dir.write("proj/recant.toml", MANIFEST);
    dir.write("proj/vendor/leaf.rc", LEAF_V1);
    dir.write("proj/vendor/mid.rc", MID);
    dir.write("proj/src/main.rc", MAIN_OK);
    dir.write("cwd1/b.txt", "src/main.rc main data<=1000\n");
    dir.write("cwd2/b.txt", "src/main.rc main data<=0\n");
    let root = dir.path();
    let main_abs = root.join("proj/src/main.rc");
    let main_str = main_abs.to_str().unwrap();

    let c1 = recant_in(
        &root.join("cwd1"),
        &["check", "--budgets", "b.txt", "--json", main_str],
    );
    assert_eq!(c1.code, Exit::Ok, "{c1:?}");
    let c2 = recant_in(
        &root.join("cwd2"),
        &["check", "--budgets", "b.txt", "--json", main_str],
    );
    assert_eq!(c2.code, Exit::Diagnostics, "{c2:?}");

    let t1 = recant_in(
        &root.join("cwd1"),
        &["test", "--budgets", "b.txt", "--json", main_str],
    );
    assert_eq!(t1.code, Exit::Ok, "{t1:?}");
    let t2 = recant_in(
        &root.join("cwd2"),
        &[
            "test",
            "--affected",
            "--budgets",
            "b.txt",
            "--json",
            main_str,
        ],
    );
    assert_eq!(t2.code, Exit::Diagnostics, "{t2:?}");
    assert_eq!(parse(&t2.out).field("files_run").as_i64(), 1);

    dir.write("cwd1/b.txt", "src/main.rc main data<=0\n");
    let c1_edited = recant_in(
        &root.join("cwd1"),
        &["check", "--budgets", "b.txt", "--json", main_str],
    );
    assert_eq!(c1_edited.code, Exit::Diagnostics, "{c1_edited:?}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_dir = TempDir::new("inc-symlinks");
        let sr = sym_dir.path();
        sym_dir.write("m1.toml", MANIFEST);
        sym_dir.write(
            "m2.toml",
            &MANIFEST.replace("path = \"vendor\"", "path = \"vendor_v2\""),
        );
        sym_dir.write("vendor_v1/leaf.rc", LEAF_V1);
        sym_dir.write("vendor_v1/mid.rc", MID);
        sym_dir.write("vendor_v2/leaf.rc", LEAF_V2);
        sym_dir.write("vendor_v2/mid.rc", MID);
        sym_dir.write("src/main.rc", MAIN_OK);
        symlink(sr.join("m1.toml"), sr.join("recant.toml")).unwrap();
        symlink(sr.join("vendor_v1"), sr.join("vendor")).unwrap();

        let s1 = recant_in(sr, &["test", "--json", "src/main.rc"]);
        assert_eq!(s1.code, Exit::Ok, "{s1:?}");

        fs::remove_file(sr.join("vendor")).unwrap();
        symlink(sr.join("vendor_v2"), sr.join("vendor")).unwrap();
        let s2 = recant_in(sr, &["test", "--affected", "--json", "src/main.rc"]);
        assert_eq!(s2.code, Exit::Diagnostics, "{s2:?}");
        assert_eq!(parse(&s2.out).field("files_run").as_i64(), 1);

        fs::remove_file(sr.join("vendor")).unwrap();
        symlink(sr.join("vendor_v1"), sr.join("vendor")).unwrap();
        let s3 = recant_in(sr, &["test", "--json", "src/main.rc"]);
        assert_eq!(s3.code, Exit::Ok, "{s3:?}");

        fs::remove_file(sr.join("recant.toml")).unwrap();
        symlink(sr.join("m2.toml"), sr.join("recant.toml")).unwrap();
        let s4 = recant_in(sr, &["test", "--affected", "--json", "src/main.rc"]);
        assert_eq!(s4.code, Exit::Diagnostics, "{s4:?}");
        assert_eq!(parse(&s4.out).field("files_run").as_i64(), 1);

        sym_dir.write("h1.rc", LEAF_V1);
        sym_dir.write("h2.rc", LEAF_V2);
        sym_dir.write(
            "src/rel.rc",
            "edition \"2027\"\nimport \"helper.rc\" as h\nx: u32\nfn main() {\n  x += h::DELTA\n}\n// run: [1] -> [4]\n",
        );
        symlink(sr.join("h1.rc"), sr.join("src/helper.rc")).unwrap();
        assert_eq!(
            recant_in(sr, &["test", "--json", "src/rel.rc"]).code,
            Exit::Ok
        );
        fs::remove_file(sr.join("src/helper.rc")).unwrap();
        symlink(sr.join("h2.rc"), sr.join("src/helper.rc")).unwrap();
        let r2 = recant_in(sr, &["test", "--affected", "--json", "src/rel.rc"]);
        assert_eq!(r2.code, Exit::Diagnostics, "{r2:?}");
        assert_eq!(parse(&r2.out).field("files_run").as_i64(), 1);
    }

    let legacy = TempDir::new("inc-legacy-budget");
    let lr = legacy.path();
    legacy.write("sub/p.rc", STANDALONE_OK);
    legacy.write("b.txt", "sub/p.rc main data<=0\n");
    let l1 = recant_in(lr, &["check", "--budgets", "b.txt", "sub/p.rc"]);
    assert_eq!(l1.code, Exit::Ok, "{l1:?}");
    legacy.write("config/energy.budgets", "");
    let l2 = recant_in(lr, &["check", "--budgets", "b.txt", "sub/p.rc"]);
    assert_eq!(l2.code, Exit::Diagnostics, "{l2:?}");

    legacy.write(
        "b_unmatched.txt",
        "sub/p.rc main data<=1000\nmissing/ghost.rc main data<=10\n",
    );
    let u1 = recant_in(lr, &["check", "--budgets", "b_unmatched.txt", "sub/p.rc"]);
    let u2 = recant_in(lr, &["check", "--budgets", "b_unmatched.txt", "sub/p.rc"]);
    assert_eq!(u1, u2, "unmatched budget warning parity mismatch");
    assert!(u1.err.contains("missing/ghost.rc"), "{}", u1.err);
}

#[test]
fn cli_parity_doc_flags_junit_affected_zero_burn_git_root_and_corrupt_lint() {
    let dir = setup_project("inc-parity-extra");
    let root = dir.path();

    assert_eq!(
        recant_in(root, &["test", "src/main.rc", "src/solo.rc"]).code,
        Exit::Ok
    );
    let ju = recant_in(
        root,
        &[
            "test",
            "--affected",
            "--format",
            "junit",
            "src/main.rc",
            "src/solo.rc",
        ],
    );
    assert_eq!(ju.code, Exit::Ok, "{ju:?}");
    assert!(ju.out.contains("skipped=\"2\""), "{}", ju.out);
    assert!(
        ju.out
            .contains("<skipped message=\"unchanged (cached PASS)\"/>"),
        "{}",
        ju.out
    );

    let doc_aff = recant_in(root, &["test", "--doc", "--affected", "src/solo.rc"]);
    assert_eq!(doc_aff.code, Exit::Usage, "{doc_aff:?}");
    let doc_tr = recant_in(root, &["test", "--doc", "--trace-phases", "src/solo.rc"]);
    assert_eq!(doc_tr.code, Exit::Usage, "{doc_tr:?}");

    let fix_dir = TempDir::new("inc-lint-fix-fresh");
    fix_dir.write("recant.toml", MANIFEST);
    fix_dir.write("vendor/leaf.rc", LEAF_V1);
    fix_dir.write("vendor/mid.rc", MID);
    fix_dir.write("src/linty.rc", LINT_FIXABLE);
    let fx = recant_in(fix_dir.path(), &["lint", "--fix", "src/linty.rc"]);
    assert_eq!(fx.code, Exit::Ok, "{fx:?}");
    assert!(
        !fix_dir.path().join(".recant/store").exists(),
        "lint --fix must not create .recant/store"
    );

    let burn_src =
        "edition \"2027\"\nx: u32\nfn main() {\n  burn x\n}\n// run: [3] -> [0] with horizon\n";
    dir.write("src/burn.rc", burn_src);
    assert_eq!(
        recant_in(root, &["check", "--json", "src/burn.rc"]).code,
        Exit::Ok
    );
    assert_eq!(
        recant_in(root, &["check", "--zero-burn", "--json", "src/burn.rc"]).code,
        Exit::Diagnostics
    );
    assert_eq!(
        recant_in(root, &["test", "--json", "src/burn.rc"]).code,
        Exit::Ok
    );
    assert_eq!(
        recant_in(root, &["test", "--zero-burn", "--json", "src/burn.rc"]).code,
        Exit::Diagnostics
    );

    let bdir = TempDir::new("inc-manifest-budget-flag");
    bdir.write(
        "recant.toml",
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[energy]\nbudgets = \"b.txt\"\n",
    );
    bdir.write("b.txt", "other.rc main data<=100\n");
    bdir.write("src/solo.rc", STANDALONE_OK);
    let m_only = recant_in(bdir.path(), &["test", "src/solo.rc"]);
    let m_cli = recant_in(bdir.path(), &["test", "--budgets", "b.txt", "src/solo.rc"]);
    assert_eq!((m_only.code, m_cli.code), (Exit::Ok, Exit::Ok));
    assert!(!m_only.out.contains("budget not run"), "{}", m_only.out);
    assert!(m_cli.out.contains("budget not run"), "{}", m_cli.out);

    let git_dir = TempDir::new("inc-git-stop");
    git_dir.write("recant.toml", MANIFEST);
    fs::create_dir_all(git_dir.path().join("inner/.git")).unwrap();
    git_dir.write("inner/p.rc", STANDALONE_OK);
    let gchk = recant_in(&git_dir.path().join("inner"), &["check", "p.rc"]);
    assert_eq!(gchk.code, Exit::Ok, "{gchk:?}");
    assert!(git_dir.path().join("inner/.recant/store").exists());
    assert!(!git_dir.path().join(".recant/store").exists());

    let ldir = TempDir::new("inc-corrupt-lint-rule");
    ldir.write(
        "p.rc",
        "edition \"2027\"\nx: u32\nfn main() {\n  x += 0\n}\n",
    );
    let lr = ldir.path();
    let l1 = recant_in(lr, &["lint", "--json", "p.rc"]);
    assert_eq!(l1.code, Exit::Diagnostics, "{l1:?}");
    let mut mutated_lint = 0usize;
    for p in store_json_files(lr, "verdicts") {
        let text = fs::read_to_string(&p).unwrap();
        if text.contains("\"code\":\"LINT-") {
            fs::write(&p, text.replace("\"code\":\"LINT-", "\"code\":\"LINT-999-")).unwrap();
            mutated_lint += 1;
        }
    }
    assert!(
        mutated_lint > 0,
        "expected cached lint verdict with LINT- code"
    );
    let l2 = recant_in(lr, &["lint", "--json", "p.rc"]);
    assert_eq!(l2, l1, "corrupt lint rule code must cleanly rebuild");

    let ndir = TempDir::new("inc-native-path");
    ndir.write("p.rc", STANDALONE_OK);
    let nr = ndir.path();
    let n_fail = recant_in_env(
        nr,
        &["test", "--engine", "native", "--json", "p.rc"],
        &[("CC", "/bin/false")],
    );
    assert_eq!(n_fail.code, Exit::Diagnostics, "{n_fail:?}");
    assert!(
        store_json_files(nr, "verdicts").is_empty(),
        "transient native build failure must not be cached"
    );
    let n1 = recant_in(
        nr,
        &[
            "test",
            "--engine",
            "native",
            "--json",
            "--trace-phases",
            "p.rc",
        ],
    );
    if n1.code == Exit::Ok {
        assert_trace_shape(&traces(&n1.err)[0], "test", "p.rc", false);
        let n1_warm = recant_in(
            nr,
            &[
                "test",
                "--engine",
                "native",
                "--json",
                "--trace-phases",
                "p.rc",
            ],
        );
        assert_eq!(n1_warm.code, Exit::Ok, "{n1_warm:?}");
        assert_trace_shape(&traces(&n1_warm.err)[0], "test", "p.rc", true);
        let n2 = recant_in_env(
            nr,
            &[
                "test",
                "--engine",
                "native",
                "--json",
                "--trace-phases",
                "p.rc",
            ],
            &[("PATH", ""), ("CC", "")],
        );
        assert_trace_shape(&traces(&n2.err)[0], "test", "p.rc", false);
    }
}
