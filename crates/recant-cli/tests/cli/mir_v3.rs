use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_mir::{invert, parse::parse, print::print};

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

const CLEAN: &str = r###"a b
procedure step
 a += b
procedure main
 call step; uncall step; a ^= 3
"###;

const REC: &str = r###"a b
procedure rec
 if a == 0 then skip else a -= 1; call rec; a += 1 fi a == 0
procedure main
 call rec
"###;

fn mir(file: &Temp, flags: &[&str]) -> Ran {
    let mut args = vec!["mir", file.path().to_str().unwrap()];
    args.extend_from_slice(flags);
    recant_tools(&args, &no_tools())
}

fn ok(file: &Temp, flags: &[&str]) -> String {
    let r = mir(file, flags);
    assert_eq!(r.code, Exit::Ok, "{flags:?}: {r:?}");
    assert!(r.err.is_empty(), "{flags:?}: {r:?}");
    r.out
}

fn refused(file: &Temp, flags: &[&str], count: usize) {
    let out = Temp::new("mir-v3-refused.out");
    let mut with_out = flags.to_vec();
    with_out.extend(["-o", out.path().to_str().unwrap()]);
    for args in [flags, &with_out[..]] {
        let r = mir(file, args);
        assert_eq!(r.code, Exit::Diagnostics, "{args:?}: {r:?}");
        assert!(r.out.is_empty(), "{args:?}: {r:?}");
        assert!(r.err.contains("--zero-burn failed"), "{args:?}: {r:?}");
        assert!(
            r.err
                .contains(&format!("{count} burn/unburn instruction(s)")),
            "{args:?}: {r:?}"
        );
    }
    assert!(!out.path().exists(), "{flags:?}");
    std::fs::write(out.path(), "keep\n").unwrap();
    assert_eq!(mir(file, &with_out).code, Exit::Diagnostics);
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "keep\n");
}

#[test]
fn mir_v3_invert_module_round_trips() {
    let file = Temp::with("mir-v3-invert.rc", PROG);
    let forward = parse(&ok(&file, &[])).expect("forward R-MIR");
    let text = ok(&file, &["--invert"]);
    let inverted = parse(&text).expect("inverted R-MIR");
    assert_eq!(inverted, invert::module(&forward));
    assert_eq!(text, print(&invert::module(&forward)));
    assert_eq!(invert::module(&inverted), forward);
    assert!(
        text.contains("unburn") && text.contains("uncall helper"),
        "{text}"
    );

    let main = ok(&file, &["--invert", "--proc", "main"]);
    let start = text.find("proc main\n").unwrap();
    assert!(main.starts_with("vars a b c\n\nproc main\n"), "{main}");
    assert!(text.ends_with(&main["vars a b c\n\n".len()..]), "{main}");
    assert_eq!(&text[start..], &main["vars a b c\n\n".len()..]);
}

#[test]
fn mir_v3_invert_proc_helper_every_mode() {
    let file = Temp::with("mir-v3-helper.rc", PROG);
    assert_eq!(
        ok(&file, &["--invert", "--proc", "helper"]),
        "vars a b c\n\nproc helper\nbegin(%9, %10, %11)\n  (%6, %7, %8) := call step(%9, %10, %11)\n  (%3, %4, %5) := uncall step(%6, %7, %8)\n  (%0, %1, %2) := uncall step(%3, %4, %5)\n  end(%0, %1, %2)\n"
    );
    let dot = ok(&file, &["--invert", "--proc", "helper", "--dot"]);
    assert!(dot.contains("subgraph cluster_proc_1 {") && !dot.contains("cluster_main"));
    assert_eq!(dot.matches("[style=dashed,label=\"call step\"]").count(), 1);
    assert_eq!(
        dot.matches("[style=dashed,label=\"uncall step\"]").count(),
        2
    );
    let json = ok(&file, &["--invert", "--proc", "helper", "--json"]);
    assert!(
        json.contains(r#""calls":3"#)
            && json.contains(r#""instrs":["(%6, %7, %8) := call step(%9, %10, %11)""#),
        "{json}"
    );

    let row = |s: &str| {
        s.lines()
            .find(|l| l.starts_with("helper"))
            .unwrap()
            .to_string()
    };
    let plain = ok(&file, &["--stats", "--proc", "helper"]);
    let inv = ok(&file, &["--stats", "--proc", "helper", "--invert"]);
    assert_eq!(row(&plain).split_whitespace().nth(6), Some("2"));
    assert_eq!(row(&plain).split_whitespace().nth(7), Some("1"));
    assert_eq!(row(&inv).split_whitespace().nth(6), Some("1"));
    assert_eq!(row(&inv).split_whitespace().nth(7), Some("2"));
    let json = ok(
        &file,
        &["--stats", "--json", "--proc", "helper", "--invert"],
    );
    assert!(json.contains(r#""calls":1,"uncalls":2"#), "{json}");
    assert!(
        json.starts_with(r#"{"schema":"recant.mir.stats.v1","opt":false,"#),
        "{json}"
    );

    assert_eq!(
        ok(&file, &["--callgraph", "--proc", "helper", "--invert"]),
        "procs main step helper\nhelper -> step [call x1]\nhelper -> step [uncall x2]\nmain -> helper [call x1]\n"
    );
    let dot = ok(
        &file,
        &["--callgraph", "--dot", "--proc", "helper", "--invert"],
    );
    assert!(
        dot.contains("\"helper\" -> \"step\" [label=\"call\"];")
            && dot.contains("\"helper\" -> \"step\" [style=dashed,label=\"uncall x2\"];"),
        "{dot}"
    );
    let json = ok(
        &file,
        &["--callgraph", "--json", "--proc", "helper", "--invert"],
    );
    assert!(
        json.contains(r#"{"from":"helper","to":"step","dir":"call","count":1},{"from":"helper","to":"step","dir":"uncall","count":2}"#),
        "{json}"
    );
}

#[test]
fn mir_v3_invert_dot_recursive_and_opt() {
    let file = Temp::with("mir-v3-rec.rc", REC);
    for flags in [
        &["--invert", "--dot"][..],
        &["--invert", "--dot", "--proc", "rec"],
    ] {
        let dot = ok(&file, flags);
        assert!(dot.starts_with("digraph recant_mir {\n") && dot.ends_with("}\n"));
        assert!(dot.contains("label=\"uncall rec\""), "{flags:?}: {dot}");
    }
    for flags in [
        &["--invert"][..],
        &["--invert", "--proc", "rec"],
        &["--invert", "--callgraph"],
    ] {
        ok(&file, flags);
    }

    let path = examples_dir().join("linear_layer.rc");
    let path = path.to_str().unwrap();
    let count = |flags: &[&str]| {
        let mut args = vec!["mir", path, "--invert", "--stats", "--json"];
        args.extend_from_slice(flags);
        let r = recant_tools(&args, &no_tools());
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let start = r.out.find("\"instructions\":").unwrap() + "\"instructions\":".len();
        r.out[start..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    assert!(count(&["--opt"]) < count(&[]));
}

#[test]
fn mir_v3_zero_burn_passes_and_refuses() {
    let clean = Temp::with("mir-v3-clean.rc", CLEAN);
    let file = Temp::with("mir-v3-burn.rc", PROG);
    for flags in [
        &[][..],
        &["--invert"],
        &["--dot"],
        &["--json"],
        &["--stats"],
        &["--callgraph"],
    ] {
        let mut zero = flags.to_vec();
        zero.push("--zero-burn");
        assert_eq!(ok(&clean, &zero), ok(&clean, flags), "{flags:?}");
    }
    for proc in ["helper", "step"] {
        for extra in [&[][..], &["--invert"], &["--json"]] {
            let mut flags = vec!["--zero-burn", "--proc", proc];
            flags.extend_from_slice(extra);
            ok(&file, &flags);
        }
    }
    for mode in [
        &[][..],
        &["--dot"],
        &["--json"],
        &["--stats"],
        &["--stats", "--json"],
        &["--callgraph"],
        &["--callgraph", "--dot"],
    ] {
        for scope in [
            &[][..],
            &["--proc", "main"],
            &["--invert"],
            &["--invert", "--proc", "main"],
        ] {
            let mut flags = vec!["--zero-burn"];
            flags.extend_from_slice(mode);
            flags.extend_from_slice(scope);
            refused(&file, &flags, 1);
        }
    }
    let r = mir(&file, &["--zero-burn", "--proc", "main"]);
    assert!(r.err.contains("procedure `main`"), "{r:?}");
}

#[test]
fn mir_v3_output_file_matches_stdout() {
    let file = Temp::with("mir-v3-out.rc", PROG);
    for flags in [
        &[][..],
        &["--dot"],
        &["--json"],
        &["--stats"],
        &["--stats", "--json"],
        &["--callgraph"],
        &["--callgraph", "--json"],
        &["--invert"],
        &["--invert", "--proc", "helper", "--dot"],
    ] {
        let out = Temp::new("mir-v3.out");
        let mut with_out = flags.to_vec();
        with_out.extend(["-o", out.path().to_str().unwrap()]);
        let r = mir(&file, &with_out);
        assert_eq!(r.code, Exit::Ok, "{flags:?}: {r:?}");
        assert!(r.out.is_empty() && r.err.is_empty(), "{flags:?}: {r:?}");
        assert_eq!(
            std::fs::read_to_string(out.path()).unwrap(),
            ok(&file, flags)
        );
    }
    let out = Temp::new("mir-v3-missing.out");
    std::fs::write(out.path(), "keep\n").unwrap();
    let r = mir(
        &file,
        &["--proc", "missing", "-o", out.path().to_str().unwrap()],
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "keep\n");

    let input = file.path().to_str().unwrap();
    let dir = Temp::new("mir-v3-nodir");
    let nested = dir.path().join("x.out");
    for (flags, code, msg) in [
        (vec!["-o", ""], Exit::Usage, "-o needs a file path"),
        (vec!["-o", input], Exit::Usage, "would overwrite the input"),
        (vec!["-o"], Exit::Usage, "`-o` needs a value"),
        (
            vec!["-o", "a.out", "-o", "b.out"],
            Exit::Usage,
            "`-o` is given twice",
        ),
        (vec!["-o", nested.to_str().unwrap()], Exit::Io, "x.out"),
    ] {
        let r = mir(&file, &flags);
        assert_eq!(r.code, code, "{flags:?}: {r:?}");
        assert!(r.out.is_empty() && r.err.contains(msg), "{flags:?}: {r:?}");
    }
    assert!(!nested.exists());
}

#[test]
fn mir_v3_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(
        help.out.contains("[--invert] [--zero-burn] [-o OUT]"),
        "{}",
        help.out
    );
    for shell in ["bash", "zsh", "fish"] {
        let output = recant(&["completions", shell]);
        assert_eq!(output.code, Exit::Ok, "{output:?}");
        assert!(output.out.contains("invert"), "{shell}");
        assert!(output.out.contains("zero-burn"), "{shell}");
    }
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    for word in [
        "\\-\\-invert",
        "\\-\\-zero\\-burn",
        "R\\-MIR burn or unburn",
    ] {
        assert!(man.out.contains(word), "{word}");
    }
}
