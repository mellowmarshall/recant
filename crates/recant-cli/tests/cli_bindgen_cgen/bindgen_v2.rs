use crate::bindgen_vectors::Dir;
use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

#[path = "bindgen_json_parse.rs"]
mod json_parse;

use json_parse::parse_json;

const KERNEL: &str = "edition \"2027\"
const LIMIT: u32 = 9
struct Pair { a: u32, b: u32 }
arr: [u32; 4]
p: Pair
total: u32
fn main() { arr[1] += 5; total += arr[1]; p.a += total }
";

const DRIFT: &str = "edition \"2027\"
const LIMIT: u32 = 9
x: u32
y: u32
fn main() { x += 3; x += 4; x ^= 0; y += x }
";

const BURN: &str = "edition \"2027\"
x: u32
y: u32
fn main() { x += 1; burn x }
";

const LANGS: [(&str, &str); 11] = [
    ("c", "c"),
    ("rust", "rust"),
    ("python", "python"),
    ("py", "python"),
    ("cpp", "cpp"),
    ("c++", "cpp"),
    ("go", "go"),
    ("ts", "ts"),
    ("typescript", "ts"),
    ("js", "js"),
    ("javascript", "js"),
];

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn bindgen(src: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["bindgen", s(src)];
    all.extend_from_slice(args);
    recant(&all)
}

fn stamp(path: &Path) -> (Vec<u8>, std::time::SystemTime) {
    (
        std::fs::read(path).unwrap(),
        std::fs::metadata(path).unwrap().modified().unwrap(),
    )
}

#[test]
fn bindgen_json_covers_every_language() {
    let src = Temp::with("bindgen-v2-langs.rc", KERNEL);
    for (lang, canon) in LANGS {
        let plain = bindgen(src.path(), &["--lang", lang]);
        assert_eq!(plain.code, Exit::Ok, "{lang}: {plain:?}");
        let r = bindgen(src.path(), &["--lang", lang, "--json"]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{lang}: {r:?}");
        let v = parse_json(&r);
        assert!(v.get("ok").as_bool());
        assert_eq!(v.get("status").as_str(), "generated");
        assert_eq!(v.get("lang").as_str(), canon);
        assert_eq!(v.get("code").as_str(), plain.out);
        assert!(v.get("out").is_null() && !v.get("written").as_bool());
        assert!(v.get("drift_line").is_null() && v.get("diff").is_null());
        assert_eq!(v.get("burn_sites").as_u64(), 0);
        assert_eq!(v.get("name").as_str(), "recant");
        assert!(!v.get("opt").as_bool() && !v.get("consts").as_bool() && !v.get("check").as_bool());
        let t = v.get("stats");
        assert_eq!(
            (
                t.get("procedures").as_u64(),
                t.get("globals").as_u64(),
                t.get("records").as_u64(),
                t.get("arrays").as_u64(),
                t.get("words").as_u64(),
                t.get("memory").as_u64(),
                t.get("consts").as_u64(),
                t.get("bytes").as_u64(),
                t.get("lines").as_u64(),
            ),
            (
                1,
                3,
                1,
                1,
                5,
                4,
                0,
                plain.out.len() as u64,
                plain.out.lines().count() as u64,
            )
        );
    }
}

#[test]
fn bindgen_json_out_writes_the_file() {
    let src = Temp::with("bindgen-v2-out.rc", KERNEL);
    let out = Temp::new("bindgen-v2-out.h");
    let r = bindgen(
        src.path(),
        &["--lang", "c", "--out", s(out.path()), "--json"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let v = parse_json(&r);
    assert_eq!(v.get("status").as_str(), "written");
    assert!(v.get("written").as_bool() && v.get("code").is_null());
    assert_eq!(v.get("out").as_str(), s(out.path()));
    assert!(v.get("stats").get("bytes").as_u64() > 0);
    let plain = bindgen(src.path(), &["--lang", "c"]);
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), plain.out);
}

#[test]
fn bindgen_check_reports_status_and_drift_line() {
    let dir = Dir::new("bindgen-v2-check");
    let src = dir.write("kernel.rc", KERNEL);
    let out = dir.path().join("kernel.rs");
    let check = |extra: &[&str]| {
        let mut a = vec!["--lang", "rust", "--out", s(&out), "--check"];
        a.extend_from_slice(extra);
        bindgen(&src, &a)
    };
    let missing = check(&[]);
    assert_eq!(missing.code, Exit::Diagnostics, "{missing:?}");
    assert!(
        missing.err.contains("binding file is missing"),
        "{missing:?}"
    );
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let v = parse_json(&r);
    assert_eq!(v.get("status").as_str(), "missing");
    assert!(v.get("drift_line").is_null() && v.get("diff").is_null() && v.get("code").is_null());
    assert!(v.get("check").as_bool() && !v.get("written").as_bool());
    assert!(!out.exists());

    assert_eq!(
        bindgen(&src, &["--lang", "rust", "--out", s(&out)]).code,
        Exit::Ok
    );
    let before = stamp(&out);
    let fresh = check(&[]);
    assert_eq!(
        (fresh.code, fresh.out.as_str(), fresh.err.as_str()),
        (Exit::Ok, "", "")
    );
    assert_eq!(stamp(&out), before);
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let v = parse_json(&r);
    assert_eq!(v.get("status").as_str(), "up-to-date");
    assert!(v.get("drift_line").is_null() && !v.get("written").as_bool());

    let mut text = std::fs::read_to_string(&out).unwrap();
    let third = text.match_indices('\n').nth(1).unwrap().0 + 1;
    text.insert_str(third, "drift\n");
    std::fs::write(&out, &text).unwrap();
    let held = stamp(&out);
    let stale = check(&[]);
    assert_eq!(
        (stale.code, stale.out.as_str()),
        (Exit::Diagnostics, ""),
        "{stale:?}"
    );
    assert!(stale.err.contains("out of date from line 3"), "{stale:?}");
    assert_eq!(stamp(&out), held);
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let v = parse_json(&r);
    assert_eq!(v.get("status").as_str(), "out-of-date");
    assert_eq!(v.get("drift_line").as_u64(), 3);
    assert!(v.get("diff").is_null() && !v.get("ok").as_bool() && !v.get("written").as_bool());
    assert!(v.get("code").is_null());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), text);

    let drift_rc = dir.write("drift.rc", DRIFT);
    for (lang, ext) in [("c", "h"), ("ts", "ts"), ("python", "py")] {
        let p = dir.path().join(format!("drift.{ext}"));
        assert_eq!(
            bindgen(&drift_rc, &["--lang", lang, "--out", s(&p)]).code,
            Exit::Ok
        );
        let kept = stamp(&p);
        let ok = bindgen(&drift_rc, &["--lang", lang, "--out", s(&p), "--check"]);
        assert_eq!((ok.code, ok.out.as_str()), (Exit::Ok, ""), "{lang}: {ok:?}");
        assert_eq!(stamp(&p), kept, "{lang}");
    }
    let ch = dir.path().join("flags.h");
    for (made, checked) in [
        (&[][..], &["--consts"][..]),
        (&[][..], &["--opt"][..]),
        (&["--consts", "--opt"][..], &["--opt"][..]),
    ] {
        let mut a = vec!["--lang", "c", "--out", s(&ch)];
        a.extend_from_slice(made);
        assert_eq!(bindgen(&drift_rc, &a).code, Exit::Ok);
        let kept = stamp(&ch);
        let mut b = vec!["--lang", "c", "--out", s(&ch), "--check"];
        b.extend_from_slice(checked);
        assert_eq!(bindgen(&drift_rc, &b).code, Exit::Diagnostics);
        assert_eq!(stamp(&ch), kept);
        a.push("--check");
        assert_eq!(bindgen(&drift_rc, &a).code, Exit::Ok);
    }
    let usage = bindgen(&drift_rc, &["--lang", "c", "--check"]);
    assert_eq!(usage.code, Exit::Usage, "{usage:?}");
    assert!(
        usage.err.contains("--check requires --out FILE"),
        "{usage:?}"
    );
    let same = bindgen(
        &drift_rc,
        &["--lang", "c", "--out", s(&drift_rc), "--check"],
    );
    assert_eq!(same.code, Exit::Usage, "{same:?}");
    let not_file = bindgen(
        &drift_rc,
        &["--lang", "c", "--out", s(dir.path()), "--check"],
    );
    assert_eq!(not_file.code, Exit::Io, "{not_file:?}");
}

#[test]
fn bindgen_check_diff_prints_unified_drift() {
    let src = Temp::with("bindgen-v2-diff.rc", KERNEL);
    let out = Temp::new("bindgen-v2-diff.py");
    let check = |extra: &[&str]| {
        let mut a = vec!["--lang", "py", "--out", s(out.path()), "--check", "--diff"];
        a.extend_from_slice(extra);
        bindgen(src.path(), &a)
    };
    let missing = check(&[]);
    assert_eq!(
        (missing.code, missing.out.as_str()),
        (Exit::Diagnostics, "")
    );
    assert!(
        missing.err.contains("binding file is missing"),
        "{missing:?}"
    );
    let v = parse_json(&check(&["--json"]));
    assert_eq!(v.get("status").as_str(), "missing");
    assert!(v.get("diff").is_null() && v.get("drift_line").is_null());

    assert_eq!(
        bindgen(src.path(), &["--lang", "py", "--out", s(out.path())]).code,
        Exit::Ok
    );
    let fresh = check(&[]);
    assert_eq!(
        (fresh.code, fresh.out.as_str()),
        (Exit::Ok, ""),
        "{fresh:?}"
    );
    let v = parse_json(&check(&["--json"]));
    assert_eq!(v.get("status").as_str(), "up-to-date");
    assert!(v.get("diff").is_null());

    let good = std::fs::read_to_string(out.path()).unwrap();
    let stale = good.replacen('\n', "\nstale line\n", 1);
    std::fs::write(out.path(), &stale).unwrap();
    let p = s(out.path());
    let human = check(&[]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(
        human
            .out
            .starts_with(&format!("--- a/{p}\n+++ b/{p}\n@@ -1,5 +1,4 @@\n")),
        "{human:?}"
    );
    assert!(
        human.out.contains("\n-stale line\n") && human.out.matches("\n+").count() == 1,
        "{human:?}"
    );
    assert!(human.err.contains("out of date from line 2"), "{human:?}");
    let r = check(&["--json"]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Diagnostics, ""), "{r:?}");
    let v = parse_json(&r);
    assert_eq!(v.get("status").as_str(), "out-of-date");
    assert_eq!(v.get("drift_line").as_u64(), 2);
    assert_eq!(v.get("diff").as_str(), human.out);
    assert!(!v.get("written").as_bool() && v.get("code").is_null());

    std::fs::write(out.path(), good.replacen("import", "imports", 1)).unwrap();
    let swapped = check(&[]);
    assert!(
        swapped.out.contains("\n-") && swapped.out.contains("\n+") && swapped.out.contains("\n "),
        "{swapped:?}"
    );
}

#[test]
fn bindgen_zero_burn_refuses_before_writing() {
    let clean = Temp::with("bindgen-v2-clean.rc", KERNEL);
    let r = bindgen(clean.path(), &["--lang", "c", "--zero-burn", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let v = parse_json(&r);
    assert!(v.get("ok").as_bool() && v.get("burn_sites").as_u64() == 0);
    assert!(!v.get("code").as_str().is_empty());

    let burn = Temp::with("bindgen-v2-burn.rc", BURN);
    let r = bindgen(burn.path(), &["--lang", "c", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let v = parse_json(&r);
    assert!(v.get("ok").as_bool() && v.get("burn_sites").as_u64() == 1);

    let assert_refused = |r: &Ran| {
        let v = parse_json(r);
        assert_eq!(v.get("status").as_str(), "refused");
        assert!(!v.get("ok").as_bool() && v.get("burn_sites").as_u64() == 1);
        assert!(!v.get("written").as_bool() && v.get("code").is_null() && v.get("diff").is_null());
        assert!(v.get("drift_line").is_null());
        assert_eq!(v.get("stats").get("bytes").as_u64(), 0);
        assert_eq!(v.get("stats").get("lines").as_u64(), 0);
    };
    for extra in [&[][..], &["--opt"]] {
        let mut a = vec!["--lang", "go", "--zero-burn"];
        a.extend_from_slice(extra);
        let human = bindgen(burn.path(), &a);
        assert_eq!(
            (human.code, human.out.as_str()),
            (Exit::Diagnostics, ""),
            "{human:?}"
        );
        assert!(
            human.err.contains("--zero-burn failed")
                && human.err.contains(s(burn.path()))
                && human.err.contains("1 burn site(s)"),
            "{human:?}"
        );
        a.push("--json");
        let r = bindgen(burn.path(), &a);
        assert_eq!((r.code, r.err.as_str()), (Exit::Diagnostics, ""), "{r:?}");
        assert_refused(&r);
    }
    let fresh = Temp::new("bindgen-v2-burn-new.ts");
    let pre = Temp::with("bindgen-v2-burn-pre.ts", "PRE");
    for out in [&fresh, &pre] {
        for mode in [
            &[][..],
            &["--json"],
            &["--check"],
            &["--check", "--diff", "--json"],
        ] {
            let mut a = vec!["--lang", "ts", "--zero-burn", "--out", s(out.path())];
            a.extend_from_slice(mode);
            let r = bindgen(burn.path(), &a);
            assert_eq!(r.code, Exit::Diagnostics, "{mode:?}: {r:?}");
            if mode.contains(&"--json") {
                assert_refused(&r);
            } else {
                assert!(r.err.contains("was not written"), "{r:?}");
            }
        }
    }
    assert!(!fresh.path().exists());
    assert_eq!(std::fs::read_to_string(pre.path()).unwrap(), "PRE");
}

#[test]
fn bindgen_json_consts_escaped_paths_and_flags() {
    let src = Temp::with("bindgen v2 \"quoted\" \\ path.rc", KERNEL);
    let out = Temp::new("bindgen v2 \"out\".h");
    let r = bindgen(src.path(), &["--lang", "c", "--consts", "--opt", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let v = parse_json(&r);
    assert!(v.get("consts").as_bool() && v.get("opt").as_bool());
    assert_eq!(v.get("stats").get("consts").as_u64(), 1);
    assert!(v.get("code").as_str().contains("LIMIT"));
    assert_eq!(v.get("file").as_str(), s(src.path()));
    let r = bindgen(
        src.path(),
        &["--lang", "c", "--out", s(out.path()), "--json"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let v = parse_json(&r);
    assert!(v.get("written").as_bool());
    assert_eq!(v.get("out").as_str(), s(out.path()));

    let flag_src = Temp::with("bindgen-v2-flags.rc", KERNEL);
    let flag_out = Temp::new("bindgen-v2-flags.h");
    let o = s(flag_out.path());
    for (args, msg) in [
        (&["--diff"][..], "--diff requires --check"),
        (&["--out", o, "--diff"], "--diff requires --check"),
        (&["--json", "--json"], "duplicate option --json"),
        (
            &["--zero-burn", "--zero-burn"],
            "duplicate option --zero-burn",
        ),
        (
            &["--out", o, "--check", "--diff", "--diff"],
            "duplicate option --diff",
        ),
        (&["--opt", "--opt"], "duplicate option --opt"),
        (&["--consts", "--consts"], "duplicate option --consts"),
        (&["--json=1"], "unknown bindgen option `--json=1`"),
        (&["--zero-burn=yes"], "unknown bindgen option"),
        (&["--jsn"], "unknown bindgen option `--jsn`"),
    ] {
        let mut a = vec!["--lang", "c"];
        a.extend_from_slice(args);
        let r = bindgen(flag_src.path(), &a);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{args:?}: {r:?}"
        );
        assert!(r.err.contains(msg), "{args:?}: {r:?}");
    }
    assert!(!flag_out.path().exists());

    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok);
    for needle in [
        "c|rust|python|py|cpp|c++|go|ts|typescript|js|javascript",
        "[--opt] [--consts]",
    ] {
        assert!(help.out.contains(needle), "{needle}");
    }
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok);
    for needle in [
        "python or py",
        "cpp or c++, go",
        "ts or typescript, js or javascript",
        ".B \\-\\-check",
        ".B \\-\\-consts",
        ".B \\-\\-json",
        ".B \\-\\-zero\\-burn",
        ".B \\-\\-diff",
    ] {
        assert!(man.out.contains(needle), "{needle}");
    }
}
