use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

fn repl(flags: &[&str], commands: &str) -> String {
    let r = recant(&[vec!["repl", "--commands", commands], flags.to_vec()].concat());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    r.out
}

fn piped(flags: &[&str], stdin: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args([vec!["repl"], flags.to_vec()].concat())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn json(output: &str, assertions: &str) {
    let code = format!(
        "import json,sys\nr=[json.loads(line) for line in sys.stdin]\nassert r[0]['event']=='start'\n{assertions}\n"
    );
    let mut child = Command::new("python3")
        .args(["-c", &code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(output.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{output}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn lines(out: &str) -> Vec<&str> {
    out.lines().collect()
}

#[test]
fn repl_evaluates_constant_expressions_with_session_definitions() {
    let out = repl(
        &[],
        "1 + 2 * 3; const fn sq(x: u32) -> u32 { x * x }; sq(7); :eval sq(3) + 1; \
         struct Point { x: u32, y: u32 }; const P: Point = Point { x: 3, y: 4 }; P; \
         Point { x: 1, y: 2 }; impl Point { const fn sum(self) -> u32 { self.x + self.y } }; P.sum(); \
         enum Color { Red, Green }; Color::Green; [1, 2, 3]; [7; 2]; (1, 2); \
         import \"std/prng.rc\" as prng; prng::xorshift32(1); prng::WEYL",
    );
    assert_eq!(
        lines(&out),
        [
            "7",
            "defined sq",
            "49",
            "10",
            "defined Point",
            "defined P",
            "Point { x: 3, y: 4 }",
            "Point { x: 1, y: 2 }",
            "defined impl Point { const fn sum(self) -> u32 { self.x + self.y } }",
            "7",
            "defined Color",
            "Color::Green",
            "[1, 2, 3]",
            "[7, 7]",
            "(1, 2)",
            "defined import \"std/prng.rc\" as prng",
            "270369",
            "2654435769",
        ],
        "{out}"
    );
}

#[test]
fn repl_rejects_bad_definitions_and_expressions_without_changing_state() {
    let out = repl(
        &[],
        "const A: u32 = 5; x: u32; :set x 9; const B: u32 = nope; const assert A == 6; \
         fn broken() { y += 1 }; 1 +; missing; :frob; :set x; :set y 1; :set x zz; :eval; :store; A",
    );
    let l = lines(&out);
    assert_eq!(
        l[..3],
        ["defined A", "defined x", "x = 9 (0x00000009)"],
        "{out}"
    );
    for (i, line) in l[3..13].iter().enumerate() {
        assert!(line.starts_with("error: "), "{i}: {out}");
    }
    assert_eq!(l[13..], ["x = 9 (0x00000009)", "5"], "{out}");
}

#[test]
fn repl_sets_runs_and_reverses_the_live_store() {
    let out = repl(
        &[],
        "struct Point { x: u32, y: u32 }; x: u32; arr: [u32; 4]; p: Point; \
         :set x 5; :set p.x 7; :set p__y 0x10; :set arr[2] 3; :set m[1] 4; :set arr[4] 1; :set m[9] 1; \
         :set arr 1; :vars; :run x += 1; :run arr[2] += x; :back; :back; :back x += 5; :store; \
         :run assert x == 1; :back assert x == 1; :store",
    );
    let l = lines(&out);
    assert_eq!(
        l[4..9],
        [
            "x = 5 (0x00000005)",
            "p.x = 7 (0x00000007)",
            "p.y = 16 (0x00000010)",
            "arr[2] = 3 (0x00000003)",
            "arr[1] = 4 (0x00000004)",
        ],
        "{out}"
    );
    assert!(l[9..12].iter().all(|s| s.starts_with("error: ")), "{out}");
    let store = "x = 5 (0x00000005)\np.x = 7 (0x00000007)\np.y = 16 (0x00000010)\narr = [0, 4, 3, 0]\n  arr[1] = 4 (0x00000004)\n  arr[2] = 3 (0x00000003)\n";
    assert!(out.contains(&format!("{store}x: 5 -> 6 (0x00000006)\narr[2]: 3 -> 9 (0x00000009)\narr[2]: 9 -> 3 (0x00000003)\nx: 6 -> 5 (0x00000005)\nx: 5 -> 0 (0x00000000)\n")), "{out}");
    let zero = store.replace("x = 5 (0x00000005)", "x = 0 (0x00000000)");
    assert!(out.ends_with(&format!(
        "error: stop SAssert: the store is unchanged\nerror: stop SAssert: the store is unchanged\n{zero}"
    )), "{out}");
}

#[test]
fn repl_steps_std_prng_forward_and_backward_to_the_exact_seed() {
    for flags in [vec![], vec!["--opt"]] {
        let out = repl(
            &flags,
            "import \"std/prng.rc\" as prng; seed: u32; :set seed 2463534242; \
             :run cant prng::xorshift32_step(&mut seed); seed; :back; seed; \
             :back recant prng::xorshift32_step(&mut seed); seed",
        );
        assert_eq!(
            lines(&out)[3..],
            [
                "seed: 2463534242 -> 723471715 (0x2b1f4d63)",
                "723471715",
                "seed: 723471715 -> 2463534242 (0x92d68ca2)",
                "2463534242",
                "seed: 2463534242 -> 723471715 (0x2b1f4d63)",
                "723471715",
            ],
            "{flags:?} {out}"
        );
    }
}

#[test]
fn repl_prints_mir_and_cost_and_manages_items() {
    let commands = "x: u32; fn main() { x += 1; x += 2 }; :mir; :cost";
    let plain = repl(&[], commands);
    assert!(
        plain.contains("vars x\n") && plain.contains("+= 1") && plain.contains("+= 2"),
        "{plain}"
    );
    assert!(
        plain.contains("main  data 2, erased_bits 0") && plain.contains("aJ "),
        "{plain}"
    );
    let opt = repl(&["--opt"], commands);
    assert!(opt.contains("+= 3") && !opt.contains("+= 1"), "{opt}");
    let out = repl(
        &[],
        ":undo; const A: u32 = 1; const A: u32 = 2; A; y: u32; :items; :undo; :items; A; :undo; A; \
         :reset; :items; :undo; A; :run; :back; :mir extra; :q; 7",
    );
    assert_eq!(
        lines(&out),
        [
            "error: nothing to undo",
            "defined A",
            "defined A",
            "2",
            "defined y",
            "declarations:",
            "  const A: u32 = 2",
            "  y: u32",
            "undone",
            "declarations:",
            "  const A: u32 = 2",
            "2",
            "undone",
            "1",
            "reset",
            "the session is empty",
            "undone",
            "1",
            "error: no `fn main` is defined; give a statement: :run STMT",
            "error: no :run to reverse",
            "error: :mir expects invert, stats or callgraph",
            "bye",
        ],
        "{out}"
    );
}

#[test]
fn repl_loads_files_with_relative_imports_and_main() {
    let dir = Temp::new("repl-project");
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    std::fs::write(
        dir.path().join("lib/helpers.rc"),
        "edition \"2027\"\n\n/// Add three.\nfn add3(v: &mut u32) {\n  v += 3\n}\n",
    )
    .unwrap();
    let main = dir.path().join("main.rc");
    std::fs::write(
        &main,
        "//! Demo.\nedition \"2027\"\n\nimport \"lib/helpers.rc\" as helpers\n\nconst START: u32 = 10\n\n/// The counter.\ncount: u32\nbuf: [u32; 2]\n\n#[budget(erased_bits <= 0)]\nfn bump() {\n  cant helpers::add3(&mut count)\n}\n\nfn main() {\n  cant bump()\n  buf[0] += count\n}\n\n// run: [0] -> [3]\n",
    )
    .unwrap();
    let main = main.to_str().unwrap();
    let out = repl(
        &["--load", main],
        ":items; START + 1; :run; :run cant bump(); :back; :back; :store",
    );
    assert_eq!(
        lines(&out),
        [
            "imports:",
            "  import \"lib/helpers.rc\" as helpers",
            "declarations:",
            "  const START: u32 = 10",
            "  count: u32",
            "  buf: [u32; 2]",
            "items:",
            "  fn bump() {",
            "  fn main() {",
            "11",
            "count: 0 -> 3 (0x00000003)",
            "buf[0]: 0 -> 3 (0x00000003)",
            "count: 3 -> 6 (0x00000006)",
            "count: 6 -> 3 (0x00000003)",
            "count: 3 -> 0 (0x00000000)",
            "buf[0]: 3 -> 0 (0x00000000)",
            "count = 0 (0x00000000)",
            "buf = [0, 0]",
        ],
        "{out}"
    );
    let out = repl(
        &[],
        &format!("x: u32; :load {main}; :store; :load {main}.missing; :undo; :store"),
    );
    assert!(
        out.contains(&format!(
            "loaded {main} (6 items)\ncount = 0 (0x00000000)\nbuf = [0, 0]\nerror: "
        )),
        "{out}"
    );
    assert!(out.ends_with("undone\nx = 0 (0x00000000)\n"), "{out}");
    let _ = std::fs::remove_dir_all(dir.path());
}

#[test]
fn repl_reads_multiline_stdin_and_splits_commands_at_top_level() {
    let out = piped(
        &[],
        "x: u32\nfn twice() {\n  x += 1\n  x += 2\n}\n// a comment\n:run cant twice()\n\n:run with { let t: u32 = 1 } do { x += t; x += t }; x\n",
    );
    assert_eq!(
        lines(&out),
        [
            "defined x",
            "defined twice",
            "x: 0 -> 3 (0x00000003)",
            "x: 3 -> 5 (0x00000005)",
            "5"
        ],
        "{out}"
    );
    let out = repl(
        &[],
        "x: u32; fn f() { x += 1; x += 2 }; b\"a;b\"; ';'; :run cant f(); x // ; c",
    );
    assert_eq!(
        lines(&out),
        [
            "defined x",
            "defined f",
            "[97, 59, 98]",
            "59",
            "x: 0 -> 3 (0x00000003)",
            "3"
        ],
        "{out}"
    );
}

#[test]
fn repl_json_emits_one_parseable_object_per_command() {
    let out = repl(
        &["--json"],
        "x: u32; :set x 3; :run x += 1; x; 1 +; :nope; \"quote\\\"d\"; :q",
    );
    json(
        &out,
        r#"
assert len(r)==9
assert r[0]['opt'] is False and r[0]['loaded'] is None
assert [j['kind'] for j in r[1:]]==['define','set','run','eval','eval','command','eval','quit']
assert [j['ok'] for j in r[1:]]==[True,True,True,True,False,False,False,True]
assert r[3]['store']['vars']['x']==4 and r[4]['value']=='4'
assert all(j['store']['vars']['x']==4 for j in r[3:])
assert r[6]['input']==':nope' and 'unknown command' in r[6]['error']
"#,
    );
    let piped = piped(&["--json"], "arr: [u32; 2]\n:set arr[1] 7\n");
    json(
        &piped,
        "assert r[2]['store']['arrays']['arr']==[0,7]\nassert len(r)==3",
    );
}

#[test]
fn repl_usage_errors_help_completion_and_man() {
    let file = Temp::with("repl-args.rc", "edition \"2027\"\nfn main() {\n}\n");
    let path = file.path().to_str().unwrap();
    for flags in [
        vec!["--bad"],
        vec!["extra.rc"],
        vec!["--load"],
        vec!["--commands"],
        vec!["--fuel", "no"],
        vec!["--budget", "-1"],
        vec!["--json", "--json"],
    ] {
        let r = recant(&[vec!["repl"], flags.clone()].concat());
        assert_eq!(r.code, Exit::Usage, "{flags:?} {r:?}");
    }
    for args in [
        vec!["run", path, "--load", path],
        vec!["debug", path, "--load", path],
        vec!["check", path, "--commands", "1"],
    ] {
        assert_eq!(recant(&args).code, Exit::Usage, "{args:?}");
    }
    let missing = recant(&["repl", "--load", "missing-repl-file.rc"]);
    assert_eq!(missing.code, Exit::Io, "{missing:?}");
    let bad = Temp::with("repl-bad.rc", "edition \"2027\"\nconst A: u32 = nope\n");
    let r = recant(&[
        "repl",
        "--load",
        bad.path().to_str().unwrap(),
        "--commands",
        ":q",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-") && r.out.is_empty(), "{r:?}");
    assert!(repl(&[], ":help").contains(":back [STMT]"));
    for args in [
        vec!["--help"],
        vec!["completions", "bash"],
        vec!["completions", "zsh"],
        vec!["completions", "fish"],
        vec!["man"],
    ] {
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok);
        let out = r.out.replace("\\-", "-");
        assert!(out.contains("repl") && out.contains("load"), "{args:?}");
    }
}

#[test]
fn repl_const_prefix_identifiers_and_ed2027_file_load_forms() {
    let out = repl(
        &[],
        "const fn constrain(v: u32) -> u32 { v + 1 }; constrain(3); const constant: u32 = 4; constant; import \"std/prng.rc\" as constants; constants::WEYL",
    );
    assert!(out.contains("\n4\n"), "{out}");
    assert!(out.contains("2654435769"), "{out}");
    assert!(!out.contains("error:"), "{out}");

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    for rel in [
        "spec/lang/ed2027/scalar_casts.rc",
        "spec/lang/ed2027/range_totals.rc",
        "spec/lang/ed2027/qualified_cross_edition.rc",
    ] {
        let path = root.join(rel);
        let r = recant(&[
            "repl",
            "--load",
            path.to_str().unwrap(),
            "--commands",
            ":store",
        ]);
        assert_eq!(r.code, Exit::Ok, "{rel}: {r:?}");
        assert!(!r.out.contains("error:"), "{rel}: {r:?}");
    }
}
