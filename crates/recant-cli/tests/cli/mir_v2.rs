use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;

const PROG: &str = r###"array data[3]
a b c
procedure step
 a += b
procedure helper
 call step; call step; uncall step
procedure main
 a ^= data[1]; call helper; park c; wake c; burn b; uncall step;
 if a == 0 then c += 1 fi a == 0
"###;

const LEGACY_TEXT: &str = r###"vars a b c

proc step
begin(%0, %1, %2)
  %3 := %0 += %1
  end(%3, %1, %2)

proc helper
begin(%0, %1, %2)
  (%3, %4, %5) := call step(%0, %1, %2)
  (%6, %7, %8) := call step(%3, %4, %5)
  (%9, %10, %11) := uncall step(%6, %7, %8)
  end(%9, %10, %11)

proc main
begin(%0, %1, %2)
  %3 := %0 ^= mem 1
  (%4, %5, %6) := call helper(%3, %1, %2)
  %7 := park %6
  %8 := wake %7
  %9 := burn %5
  (%10, %11, %12) := uncall step(%4, %9, %8)
  if (%10 == 0) -> L0 L1 (%10, %11, %12)
L0(%13, %14, %15) <-
  %16 := %15 += 1
  -> L2(%13, %14, %16)
L1(%17, %18, %19) <-
  -> L3(%17, %18, %19)
L2 L3 (%20, %21, %22) <- if (%20 == 0)
  end(%20, %21, %22)
"###;

const LEGACY_DOT: &str = r###"digraph recant_mir {
  node [shape=box];
  subgraph cluster_main {
    label="main";
    main_b0 [label="block 0\nbegin(%0, %1, %2)\n%3 := %0 ^= mem 1\n(%4, %5, %6) := call helper(%3, %1, %2)\n%7 := park %6\n%8 := wake %7\n%9 := burn %5\n(%10, %11, %12) := uncall step(%4, %9, %8)\nif (%10 == 0) -> L0 L1 (%10, %11, %12)"];
    main_b0 -> main_b1 [label="(%10 == 0) = true (L0)"];
    main_b0 -> main_b2 [label="(%10 == 0) = false (L1)"];
    main_b1 [label="block 1\nL0(%13, %14, %15) <-\n%16 := %15 += 1\n-> L2(%13, %14, %16)"];
    main_b1 -> main_b3 [label="jump L2"];
    main_b2 [label="block 2\nL1(%17, %18, %19) <-\n-> L3(%17, %18, %19)"];
    main_b2 -> main_b3 [label="jump L3"];
    main_b3 [label="block 3\nL2 L3 (%20, %21, %22) <- if (%20 == 0)\nend(%20, %21, %22)"];
  }
  subgraph cluster_proc_0 {
    label="step";
    proc_0_b0 [label="block 0\nbegin(%0, %1, %2)\n%3 := %0 += %1\nend(%3, %1, %2)"];
  }
  subgraph cluster_proc_1 {
    label="helper";
    proc_1_b0 [label="block 0\nbegin(%0, %1, %2)\n(%3, %4, %5) := call step(%0, %1, %2)\n(%6, %7, %8) := call step(%3, %4, %5)\n(%9, %10, %11) := uncall step(%6, %7, %8)\nend(%9, %10, %11)"];
  }
  main_b0 -> proc_1_b0 [style=dashed,label="call helper"];
  main_b0 -> proc_0_b0 [style=dashed,label="uncall step"];
  proc_1_b0 -> proc_0_b0 [style=dashed,label="call step"];
  proc_1_b0 -> proc_0_b0 [style=dashed,label="call step"];
  proc_1_b0 -> proc_0_b0 [style=dashed,label="uncall step"];
}
"###;

const LEGACY_JSON: &str = r###"{"vars":["a","b","c"],"memory":3,"summary":{"procs":3,"blocks":6,"instructions":11,"updates":2,"swaps":0,"mem":1,"calls":5,"burns":1,"parks":2},"main":{"name":"main","blocks":[{"id":0,"head":"begin(%0, %1, %2)","instrs":["%3 := %0 ^= mem 1","(%4, %5, %6) := call helper(%3, %1, %2)","%7 := park %6","%8 := wake %7","%9 := burn %5","(%10, %11, %12) := uncall step(%4, %9, %8)"],"tail":"if (%10 == 0) -> L0 L1 (%10, %11, %12)"},{"id":1,"head":"L0(%13, %14, %15) <-","instrs":["%16 := %15 += 1"],"tail":"-> L2(%13, %14, %16)"},{"id":2,"head":"L1(%17, %18, %19) <-","instrs":[],"tail":"-> L3(%17, %18, %19)"},{"id":3,"head":"L2 L3 (%20, %21, %22) <- if (%20 == 0)","instrs":[],"tail":"end(%20, %21, %22)"}]},"procs":[{"name":"step","blocks":[{"id":0,"head":"begin(%0, %1, %2)","instrs":["%3 := %0 += %1"],"tail":"end(%3, %1, %2)"}]},{"name":"helper","blocks":[{"id":0,"head":"begin(%0, %1, %2)","instrs":["(%3, %4, %5) := call step(%0, %1, %2)","(%6, %7, %8) := call step(%3, %4, %5)","(%9, %10, %11) := uncall step(%6, %7, %8)"],"tail":"end(%9, %10, %11)"}]}]}
"###;

fn mir(file: &Temp, flags: &[&str]) -> Ran {
    let mut args = vec!["mir", file.path().to_str().unwrap()];
    args.extend_from_slice(flags);
    recant_tools(&args, &no_tools())
}

fn ok(file: &Temp, flags: &[&str]) -> String {
    let r = mir(file, flags);
    assert_eq!(r.code, Exit::Ok, "{flags:?}: {r:?}");
    r.out
}

#[test]
fn mir_v2_legacy_outputs_are_unchanged() {
    let file = Temp::with("mir-v2-legacy.rc", PROG);
    assert_eq!(ok(&file, &[]), LEGACY_TEXT);
    assert_eq!(ok(&file, &["--dot"]), LEGACY_DOT);
    assert_eq!(ok(&file, &["--json"]), LEGACY_JSON);
    assert_eq!(ok(&file, &["--opt"]), LEGACY_TEXT);
}

#[test]
fn mir_v2_proc_filters_text_dot_and_json() {
    let file = Temp::with("mir-v2-proc.rc", PROG);
    let helper = ok(&file, &["--proc", "helper"]);
    assert_eq!(
        helper,
        "vars a b c\n\nproc helper\nbegin(%0, %1, %2)\n  (%3, %4, %5) := call step(%0, %1, %2)\n  (%6, %7, %8) := call step(%3, %4, %5)\n  (%9, %10, %11) := uncall step(%6, %7, %8)\n  end(%9, %10, %11)\n"
    );
    let main = ok(&file, &["--proc", "main"]);
    assert!(main.starts_with("vars a b c\n\nproc main\n"), "{main}");
    assert!(
        LEGACY_TEXT.ends_with(&main["vars a b c\n".len()..]),
        "{main}"
    );
    assert!(!main.contains("proc step") && !main.contains("proc helper"));

    let dot = ok(&file, &["--proc", "main", "--dot"]);
    assert!(
        dot.starts_with("digraph recant_mir {\n") && dot.ends_with("}\n"),
        "{dot}"
    );
    assert!(dot.contains("subgraph cluster_main {"));
    assert!(!dot.contains("cluster_proc_"), "{dot}");
    for line in [
        "  main_b0 -> proc_1_b0 [style=dashed,label=\"call helper\"];\n",
        "  main_b0 -> proc_0_b0 [style=dashed,label=\"uncall step\"];\n",
        "  proc_1_b0 [label=\"helper\"];\n",
        "  proc_0_b0 [label=\"step\"];\n",
    ] {
        assert!(dot.contains(line), "{line}: {dot}");
    }
    let dot = ok(&file, &["--proc", "helper", "--dot"]);
    assert!(dot.contains("subgraph cluster_proc_1 {") && !dot.contains("cluster_main"));
    assert_eq!(
        dot.matches("  proc_0_b0 [label=\"step\"];\n").count(),
        1,
        "{dot}"
    );
    assert_eq!(
        dot.matches("-> proc_0_b0 [style=dashed").count(),
        3,
        "{dot}"
    );

    let json = ok(&file, &["--proc", "helper", "--json"]);
    assert!(
        json.starts_with(r#"{"vars":["a","b","c"],"memory":3,"summary":{"procs":1,"blocks":1,"instructions":3,"updates":0,"swaps":0,"mem":0,"calls":3,"burns":0,"parks":0},"proc":{"name":"helper","blocks":[{"id":0,"#),
        "{json}"
    );
    assert!(!json.contains("\"main\":") && !json.contains("\"procs\":["));
    let json = ok(&file, &["--proc", "main", "--json"]);
    assert!(json.contains(r#""summary":{"procs":1,"blocks":4,"instructions":7,"updates":1,"swaps":0,"mem":1,"calls":2,"burns":1,"parks":2},"proc":{"name":"main""#), "{json}");
}

#[test]
fn mir_v2_unknown_proc_and_usage_errors() {
    let file = Temp::with("mir-v2-usage.rc", PROG);
    for flags in [
        &["--proc", "missing"][..],
        &["--proc", "missing", "--stats"],
        &["--proc", "missing", "--callgraph", "--json"],
    ] {
        let r = mir(&file, flags);
        assert_eq!(r.code, Exit::Diagnostics, "{flags:?}: {r:?}");
        assert!(r.out.is_empty(), "{r:?}");
        assert!(
            r.err
                .contains("no procedure `missing`; available: main, step, helper"),
            "{r:?}"
        );
    }
    for (flags, msg) in [
        (
            &["--stats", "--dot"][..],
            "--stats and --dot cannot be combined",
        ),
        (
            &["--stats", "--callgraph"],
            "--stats and --callgraph cannot be combined",
        ),
        (&["--dot", "--json"], "--dot and --json cannot be combined"),
        (
            &["--callgraph", "--dot", "--json"],
            "--dot and --json cannot be combined",
        ),
        (&["--proc", ""], "--proc needs a procedure name"),
        (&["--proc"], "`--proc` needs a value"),
        (
            &["--proc", "main", "--proc", "step"],
            "`--proc` is given twice",
        ),
    ] {
        let r = mir(&file, flags);
        assert_eq!(r.code, Exit::Usage, "{flags:?}: {r:?}");
        assert!(r.err.contains(msg), "{flags:?}: {r:?}");
    }
}

#[test]
fn mir_v2_stats_human_json_proc_and_opt() {
    let file = Temp::with("mir-v2-stats.rc", PROG);
    assert_eq!(
        ok(&file, &["--stats"]),
        "vars 3  memory 3  opt false
proc    blocks  instructions  updates  swaps  mem  calls  uncalls  burns  parks  io  forks
main         4             7        1      0    1      1        1      1      2   0      1
step         1             1        1      0    0      0        0      0      0   0      0
helper       1             3        0      0    0      2        1      0      0   0      0
total        6            11        2      0    1      3        2      1      2   0      1
"
    );
    assert_eq!(
        ok(&file, &["--stats", "--proc", "helper"]),
        "vars 3  memory 3  opt false
proc    blocks  instructions  updates  swaps  mem  calls  uncalls  burns  parks  io  forks
helper       1             3        0      0    0      2        1      0      0   0      0
"
    );
    assert_eq!(
        ok(&file, &["--stats", "--json"]),
        concat!(
            r#"{"schema":"recant.mir.stats.v1","opt":false,"vars":3,"memory":3,"#,
            r#""total":{"blocks":6,"instructions":11,"updates":2,"swaps":0,"mem":1,"calls":3,"uncalls":2,"burns":1,"parks":2,"io":0,"forks":1},"procs":["#,
            r#"{"name":"main","blocks":4,"instructions":7,"updates":1,"swaps":0,"mem":1,"calls":1,"uncalls":1,"burns":1,"parks":2,"io":0,"forks":1},"#,
            r#"{"name":"step","blocks":1,"instructions":1,"updates":1,"swaps":0,"mem":0,"calls":0,"uncalls":0,"burns":0,"parks":0,"io":0,"forks":0},"#,
            r#"{"name":"helper","blocks":1,"instructions":3,"updates":0,"swaps":0,"mem":0,"calls":2,"uncalls":1,"burns":0,"parks":0,"io":0,"forks":0}]}"#,
            "\n"
        )
    );
    assert_eq!(
        ok(&file, &["--stats", "--json", "--proc", "main"]),
        concat!(
            r#"{"schema":"recant.mir.stats.v1","opt":false,"vars":3,"memory":3,"#,
            r#""total":{"blocks":4,"instructions":7,"updates":1,"swaps":0,"mem":1,"calls":1,"uncalls":1,"burns":1,"parks":2,"io":0,"forks":1},"procs":["#,
            r#"{"name":"main","blocks":4,"instructions":7,"updates":1,"swaps":0,"mem":1,"calls":1,"uncalls":1,"burns":1,"parks":2,"io":0,"forks":1}]}"#,
            "\n"
        )
    );
    let path = examples_dir().join("linear_layer.rc");
    let path = path.to_str().unwrap();
    let total = |flags: &[&str]| {
        let mut args = vec!["mir", path, "--stats", "--json"];
        args.extend_from_slice(flags);
        let r = recant_tools(&args, &no_tools());
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let opt = r.out.contains("\"opt\":true");
        let start = r.out.find("\"instructions\":").unwrap() + "\"instructions\":".len();
        let n: usize = r.out[start..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap()
            .parse()
            .unwrap();
        (opt, n)
    };
    let (plain_opt, plain) = total(&[]);
    let (opt_opt, opt) = total(&["--opt"]);
    assert!(!plain_opt && opt_opt);
    assert!(opt < plain, "{opt} < {plain}");
    let human = recant_tools(&["mir", path, "--stats", "--opt"], &no_tools());
    assert_eq!(human.code, Exit::Ok, "{human:?}");
    assert!(
        human.out.contains("opt true") && human.out.contains("\ntotal "),
        "{human:?}"
    );
}

#[test]
fn mir_v2_callgraph_human_dot_json_proc_and_leaf() {
    let file = Temp::with("mir-v2-callgraph.rc", PROG);
    assert_eq!(
        ok(&file, &["--callgraph"]),
        "procs main step helper
helper -> step [call x2]
helper -> step [uncall x1]
main -> helper [call x1]
main -> step [uncall x1]
"
    );
    assert_eq!(
        ok(&file, &["--callgraph", "--dot"]),
        r#"digraph recant_callgraph {
  node [shape=box];
  "main";
  "step";
  "helper";
  "helper" -> "step" [label="call x2"];
  "helper" -> "step" [style=dashed,label="uncall"];
  "main" -> "helper" [label="call"];
  "main" -> "step" [style=dashed,label="uncall"];
}
"#
    );
    assert_eq!(
        ok(&file, &["--callgraph", "--json"]),
        concat!(
            r#"{"schema":"recant.mir.callgraph.v1","opt":false,"nodes":["main","step","helper"],"edges":["#,
            r#"{"from":"helper","to":"step","dir":"call","count":2},{"from":"helper","to":"step","dir":"uncall","count":1},"#,
            r#"{"from":"main","to":"helper","dir":"call","count":1},{"from":"main","to":"step","dir":"uncall","count":1}]}"#,
            "\n"
        )
    );
    assert_eq!(
        ok(&file, &["--callgraph", "--proc", "helper"]),
        "procs main step helper
helper -> step [call x2]
helper -> step [uncall x1]
main -> helper [call x1]
"
    );
    assert_eq!(
        ok(&file, &["--callgraph", "--proc", "main", "--json", "--opt"]),
        concat!(
            r#"{"schema":"recant.mir.callgraph.v1","opt":true,"nodes":["main","step","helper"],"edges":["#,
            r#"{"from":"main","to":"helper","dir":"call","count":1},{"from":"main","to":"step","dir":"uncall","count":1}]}"#,
            "\n"
        )
    );
    let dot = ok(&file, &["--callgraph", "--proc", "step", "--dot"]);
    assert!(
        dot.contains("\"helper\" -> \"step\" [label=\"call x2\"];")
            && !dot.contains("\"main\" -> \"helper\""),
        "{dot}"
    );
    let leaf = Temp::with("mir-v2-leaf.rc", "a\nprocedure main\n a += 1\n");
    assert_eq!(ok(&leaf, &["--callgraph"]), "procs main\n(no calls)\n");
    assert_eq!(
        ok(&leaf, &["--callgraph", "--json"]),
        "{\"schema\":\"recant.mir.callgraph.v1\",\"opt\":false,\"nodes\":[\"main\"],\"edges\":[]}\n"
    );
    assert_eq!(
        ok(&leaf, &["--callgraph", "--dot"]),
        "digraph recant_callgraph {\n  node [shape=box];\n  \"main\";\n}\n"
    );
}

#[test]
fn mir_v2_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(help.out.contains(
        "recant mir FILE.rc [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--dot | --json] [--proc NAME] [--stats | --callgraph]"
    ));
    for shell in ["bash", "zsh", "fish"] {
        let output = recant(&["completions", shell]);
        assert_eq!(output.code, Exit::Ok, "{output:?}");
        for word in ["proc", "stats", "callgraph"] {
            assert!(output.out.contains(word), "{shell}: {word}");
        }
    }
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    for word in ["\\-\\-proc", "\\-\\-stats", "\\-\\-callgraph"] {
        assert!(man.out.contains(word), "{word}");
    }
}
