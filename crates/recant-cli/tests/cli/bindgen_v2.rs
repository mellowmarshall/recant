use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

const KERNEL: &str = "edition \"2027\"
const LIMIT: u32 = 9
struct Pair { a: u32, b: u32 }
arr: [u32; 4]
p: Pair
total: u32
fn main() { arr[1] += 5; total += arr[1]; p.a += total }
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

fn json(r: &Ran, assertions: &str, extra: &[&str]) {
    let script = format!(
        "import sys, json\ns=json.loads(sys.argv[1])\n\
         assert list(s)==['schema','ok','status','file','lang','name','opt','consts','check','out',\
         'written','drift_line','burn_sites','stats','code','diff'], list(s)\n\
         assert s['schema']=='recant.bindgen.v1'\n\
         assert list(s['stats'])==['procedures','globals','records','arrays','words','memory',\
         'consts','bytes','lines']\n\
         assert s['ok']==(s['status'] in ('generated','written','up-to-date'))\n{assertions}"
    );
    let out = Command::new("python3")
        .args(["-I", "-c", &script, &r.out])
        .args(extra)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(r.out.matches('\n').count(), 1, "{r:?}");
}

fn bindgen(src: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["bindgen", s(src)];
    all.extend_from_slice(args);
    recant(&all)
}

#[test]
fn bindgen_json_covers_every_language() {
    let src = Temp::with("bindgen-v2-langs.rc", KERNEL);
    for (lang, canon) in LANGS {
        let plain = bindgen(src.path(), &["--lang", lang]);
        assert_eq!(plain.code, Exit::Ok, "{lang}: {plain:?}");
        let r = bindgen(src.path(), &["--lang", lang, "--json"]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{lang}: {r:?}");
        json(
            &r,
            &format!(
                "assert s['ok'] and s['status']=='generated' and s['lang']=={canon:?}\n\
                 assert s['code']==sys.argv[2] and s['out'] is None and not s['written']\n\
                 assert s['drift_line'] is None and s['diff'] is None and s['burn_sites']==0\n\
                 assert s['name']=='recant' and not (s['opt'] or s['consts'] or s['check'])\n\
                 t=s['stats']\nassert (t['procedures'],t['globals'],t['records'],t['arrays'])==(1,3,1,1), t\n\
                 assert (t['words'],t['memory'],t['consts'])==(5,4,0), t\n\
                 assert t['bytes']==len(sys.argv[2].encode()) and t['lines']==len(sys.argv[2].splitlines())"
            ),
            &[&plain.out],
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
    json(
        &r,
        &format!(
            "assert s['status']=='written' and s['written'] and s['code'] is None\n\
             assert s['out']=={:?} and s['stats']['bytes']>0",
            s(out.path())
        ),
        &[],
    );
    let plain = bindgen(src.path(), &["--lang", "c"]);
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), plain.out);
}

#[test]
fn bindgen_check_reports_status_and_drift_line() {
    let src = Temp::with("bindgen-v2-check.rc", KERNEL);
    let out = Temp::new("bindgen-v2-check.rs");
    let check = |extra: &[&str]| {
        let mut a = vec!["--lang", "rust", "--out", s(out.path()), "--check"];
        a.extend_from_slice(extra);
        bindgen(src.path(), &a)
    };
    let missing = check(&[]);
    assert_eq!(missing.code, Exit::Diagnostics, "{missing:?}");
    assert!(
        missing.err.contains("binding file is missing"),
        "{missing:?}"
    );
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert s['status']=='missing' and s['drift_line'] is None and s['diff'] is None\n\
         assert s['check'] and not s['written'] and s['code'] is None",
        &[],
    );
    assert!(!out.path().exists());
    assert_eq!(
        bindgen(src.path(), &["--lang", "rust", "--out", s(out.path())]).code,
        Exit::Ok
    );
    let fresh = check(&[]);
    assert_eq!(
        (fresh.code, fresh.out.as_str(), fresh.err.as_str()),
        (Exit::Ok, "", "")
    );
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        "assert s['status']=='up-to-date' and s['drift_line'] is None and not s['written']",
        &[],
    );
    let mut text = std::fs::read_to_string(out.path()).unwrap();
    let third = text.match_indices('\n').nth(1).unwrap().0 + 1;
    text.insert_str(third, "drift\n");
    std::fs::write(out.path(), &text).unwrap();
    let stale = check(&[]);
    assert_eq!(
        (stale.code, stale.out.as_str()),
        (Exit::Diagnostics, ""),
        "{stale:?}"
    );
    assert!(stale.err.contains("out of date from line 3"), "{stale:?}");
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert s['status']=='out-of-date' and s['drift_line']==3 and s['diff'] is None\n\
         assert not s['ok'] and not s['written'] and s['code'] is None",
        &[],
    );
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), text);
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
    json(
        &check(&["--json"]),
        "assert s['status']=='missing' and s['diff'] is None and s['drift_line'] is None",
        &[],
    );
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
    let r = check(&["--json"]);
    assert_eq!(r.code, Exit::Ok);
    json(
        &r,
        "assert s['status']=='up-to-date' and s['diff'] is None",
        &[],
    );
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
    json(
        &r,
        "assert s['status']=='out-of-date' and s['drift_line']==2 and s['diff']==sys.argv[2]\n\
         assert not s['written'] and s['code'] is None",
        &[&human.out],
    );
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
    json(
        &r,
        "assert s['ok'] and s['burn_sites']==0 and s['code']",
        &[],
    );
    let burn = Temp::with("bindgen-v2-burn.rc", BURN);
    let r = bindgen(burn.path(), &["--lang", "c", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(&r, "assert s['ok'] and s['burn_sites']==1", &[]);
    let refused = "assert s['status']=='refused' and not s['ok'] and s['burn_sites']==1\n\
                   assert not s['written'] and s['code'] is None and s['diff'] is None\n\
                   assert s['drift_line'] is None and s['stats']['bytes']==0 and s['stats']['lines']==0";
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
        json(&r, refused, &[]);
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
                json(&r, refused, &[]);
            } else {
                assert!(r.err.contains("was not written"), "{r:?}");
            }
        }
    }
    assert!(!fresh.path().exists());
    assert_eq!(std::fs::read_to_string(pre.path()).unwrap(), "PRE");
}

#[test]
fn bindgen_json_consts_and_escaped_paths() {
    let src = Temp::with("bindgen v2 \"quoted\" \\ path.rc", KERNEL);
    let out = Temp::new("bindgen v2 \"out\".h");
    let r = bindgen(src.path(), &["--lang", "c", "--consts", "--opt", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        &format!(
            "assert s['consts'] and s['opt'] and s['stats']['consts']==1\n\
             assert 'LIMIT' in s['code'] and s['file']=={:?}",
            s(src.path())
        ),
        &[],
    );
    let r = bindgen(
        src.path(),
        &["--lang", "c", "--out", s(out.path()), "--json"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        &format!("assert s['written'] and s['out']=={:?}", s(out.path())),
        &[],
    );
}

#[test]
fn bindgen_v2_flags_are_checked() {
    let src = Temp::with("bindgen-v2-flags.rc", KERNEL);
    let out = Temp::new("bindgen-v2-flags.h");
    let o = s(out.path());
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
        (&["--json=1"], "unknown bindgen option `--json=1`"),
        (&["--zero-burn=yes"], "unknown bindgen option"),
        (&["--jsn"], "unknown bindgen option `--jsn`"),
    ] {
        let mut a = vec!["--lang", "c"];
        a.extend_from_slice(args);
        let r = bindgen(src.path(), &a);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{args:?}: {r:?}"
        );
        assert!(r.err.contains(msg), "{args:?}: {r:?}");
    }
    assert!(!out.path().exists());
}

#[test]
fn bindgen_v2_flags_reach_completions_and_man() {
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok);
    for flag in ["\\-\\-json", "\\-\\-zero\\-burn", "\\-\\-diff"] {
        assert!(man.out.contains(&format!(".B {flag}")), "{flag}");
    }
    for (shell, pad) in [("bash", "    "), ("zsh", "        ")] {
        let out = recant(&["completions", shell]).out;
        let at = out.find(&format!("\n{pad}bindgen)")).unwrap();
        let end = at + out[at..].find(&format!("\n{pad}build)")).unwrap();
        for flag in ["--json", "--zero-burn", "--diff"] {
            assert!(out[at..end].contains(flag), "{shell} {flag}");
        }
    }
    let fish = recant(&["completions", "fish"]).out;
    for flag in ["json", "zero-burn", "diff"] {
        assert!(
            fish.contains(&format!("__fish_seen_subcommand_from bindgen' -l {flag} ")),
            "{flag}"
        );
    }
}
