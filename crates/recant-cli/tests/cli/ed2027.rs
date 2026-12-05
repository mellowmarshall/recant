use crate::bindgen_native::{case, compile_with_c_flags};
use crate::support::{Temp, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

const PIPELINE: &str = include_str!("../../../../spec/lang/ed2027/pipeline.rc");
pub(super) const MIX: &str = r#"//! Reversible word addition.
edition "2027";
struct Word { value: u32, }
slot: Word;
step: u32

/// Add a word while preserving the shared operand.
#[budget(erased_bits <= 0)]
fn add(dst: &mut u32, rhs: &u32)
  ensures dst == old(dst) + rhs {
  dst += rhs
}

fn main() {
  cant add(&mut slot.value, &step)
}

// run: [5, 3] -> [8, 3]
// run: [4294967295, 2] -> [1, 2]
"#;

#[test]
fn cli_runs_the_modern_showcase_and_formats_diagnostics() {
    let program = Temp::with("ed2027-pipeline.rc", PIPELINE);
    let path = program.path().to_str().unwrap();
    let checked = recant(&["check", path, "--json"]);
    assert_eq!(
        (checked.code, checked.out.as_str()),
        (Exit::Ok, "[]\n"),
        "{checked:?}"
    );
    for engine in ["mir", "emu"] {
        let mut args = vec!["run", path, "--engine", engine, "--input", "10"];
        if engine == "mir" {
            args.extend(["--fuel", "16", "--budget", "4"]);
        }
        let run = recant(&args);
        assert_eq!(run.code, Exit::Ok, "{run:?}");
        assert!(run.out.contains("out [13]"), "{run:?}");
    }
    for cmd in ["profile", "analyze"] {
        let result = recant(&[
            cmd, path, "--input", "10", "--fuel", "16", "--budget", "4", "--json",
        ]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(
            result.out.matches("\"output\":[13]").count(),
            2,
            "{result:?}"
        );
    }
    let test = recant(&["test", path, "--engine", "both"]);
    assert_eq!(test.code, Exit::Ok, "{test:?}");

    let bad = PIPELINE.replace("out += k", "k += out");
    let offset = bad.find("k += out").unwrap();
    let file = Temp::with("ed2027-invalid.rc", &bad);
    let checked = recant(&["check", file.path().to_str().unwrap(), "--json"]);
    assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
    assert!(
        checked.out.contains("\"code\":\"R-CHG-009\""),
        "{checked:?}"
    );
    assert!(
        checked.out.contains(&format!(
            "\"span\":{{\"start\":{offset},\"end\":{}}}",
            offset + 1
        )),
        "{checked:?}"
    );
}

#[test]
fn cli_costs_fuzzes_and_documents_a_reversible_modern_kernel() {
    let program = Temp::with("ed2027-mix.rc", MIX);
    let path = program.path().to_str().unwrap();
    for args in [
        vec!["cost", path, "--json"],
        vec!["diff", path, path, "--json"],
        vec![
            "fuzz",
            path,
            "--engine",
            "both",
            "--seed",
            "42",
            "--iterations",
            "8",
            "--json",
        ],
        vec!["test", path, "--engine", "both"],
        vec!["lint", path, "--fix", "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    assert_eq!(std::fs::read_to_string(program.path()).unwrap(), MIX);
    let doc = recant(&["doc", path, "--json"]);
    assert_eq!(doc.code, Exit::Ok, "{doc:?}");
    assert!(
        doc.out.contains("fn add(dst: &mut u32, rhs: &u32)"),
        "{doc:?}"
    );
    assert!(
        doc.out
            .contains("Add a word while preserving the shared operand."),
        "{doc:?}"
    );
    let deny = MIX.replace("fn add(", "#[deny(thermodynamic_loss)]\nfn add(");
    let program = Temp::with("ed2027-deny.rc", &deny);
    let denied = recant(&["check", program.path().to_str().unwrap(), "--json"]);
    assert_eq!(denied.code, Exit::Diagnostics, "{denied:?}");
    assert!(denied.out.contains("R-NRG-004"), "{denied:?}");
}

#[test]
fn lint_fix_preserves_braces_and_handles_an_empty_local_body() {
    let source = r#"edition "2027"
x: u32
fn main() {
  local a: u32 = 0 {} delocal a = 0
  if x == 0 { skip } fi x == 0
  if x == 0 {
    skip
  }
  fi x == 0
}
"#;
    let file = Temp::with("ed2027-lint.rc", source);
    let path = file.path().to_str().unwrap();
    let fixed = recant(&["lint", path, "--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    let edited = std::fs::read_to_string(file.path()).unwrap();
    let want = r#"edition "2027"
x: u32
fn main() {
  local a: u32 = 0 {} delocal a = 0
  if x == 0 { skip }
  if x == 0 {
    skip
  }
}
"#;
    assert_eq!(edited, want.replace("skip", ""));
    let check = recant(&["check", path, "--json"]);
    assert_eq!(
        (check.code, check.out.as_str()),
        (Exit::Ok, "[]\n"),
        "{check:?}"
    );
}

#[test]
fn doc_classifies_modern_local_and_imported_enums() {
    let dir = Temp::new("ed2027-doc-enums");
    std::fs::create_dir_all(dir.path()).unwrap();
    let shared = dir.path().join("shared.rc");
    let main = dir.path().join("main.rc");
    std::fs::write(&shared, "enum Remote { Off, On(u32) }\n").unwrap();
    std::fs::write(
        &main,
        r#"edition "2027"
import "shared.rc"
enum Mode { Idle, Add(u32) }
struct Wrap { local_m: Mode, ext: Remote }
mode: Mode
wrap: Wrap
fn take(mv: &Mode, r: &Remote, w: &Wrap) {
  skip
}
fn main() {
  cant take(&mode, &wrap.ext, &wrap)
}
"#,
    )
    .unwrap();
    let p = main.to_str().unwrap();
    let json = recant(&["doc", p, "--json"]);
    assert_eq!(json.code, Exit::Ok, "{json:?}");
    for want in [
        r#"{"name":"local_m","type":"enum Mode","secret":false}"#,
        r#"{"name":"ext","type":"enum Remote","secret":false}"#,
        r#"{"name":"mode","type":"enum Mode","secret":false"#,
        r#"{"name":"wrap","type":"struct Wrap","secret":false"#,
        r#"{"name":"mv","type":"enum Mode","secret":false}"#,
        r#"{"name":"r","type":"enum Remote","secret":false}"#,
        r#"{"name":"w","type":"struct Wrap","secret":false}"#,
    ] {
        assert!(json.out.contains(want), "missing {want} in {}", json.out);
    }
    let md = recant(&["doc", p, "--format", "md"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(md.out.contains("`enum Mode`"), "{}", md.out);
    assert!(md.out.contains("`enum Remote`"), "{}", md.out);
    assert!(!md.out.contains("struct Mode"), "{}", md.out);
    assert!(!md.out.contains("struct Remote"), "{}", md.out);

    let pipeline = Temp::with("ed2027-doc-pipeline.rc", PIPELINE);
    let pjson = recant(&["doc", pipeline.path().to_str().unwrap(), "--json"]);
    assert_eq!(pjson.code, Exit::Ok, "{pjson:?}");
    assert!(pjson.out.contains(r#""type":"enum Mode""#), "{}", pjson.out);
    assert!(
        !pjson.out.contains(r#""type":"struct Mode""#),
        "{}",
        pjson.out
    );
    let _ = std::fs::remove_dir_all(dir.path());
}

#[test]
fn modern_native_bindings_compile_and_round_trip() {
    let program = Temp::with("ed2027-mix.rc", MIX);
    let path = program.path().to_str().unwrap();
    let fields = ["slot.value", "step"].map(str::to_owned);
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let start = [u32::MAX, 2];
        let end = [1, 2];
        let body = case(lang, &fields, &start, &Outcome::Ok(end.to_vec()), false)
            + &case(lang, &fields, &end, &Outcome::Ok(start.to_vec()), true);
        compile_with_c_flags(
            lang,
            &bindings.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn qualified_alias_modules_execute_on_both_engines_and_document_exports() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/qualified_aliases.rc");
    let path = path.to_str().unwrap();
    for engine in ["mir", "emu"] {
        for direction in ["--forward", "--backward"] {
            let mut args = vec!["run", path, "--engine", engine, "--store", "7,9,0,0,0,0"];
            if engine == "mir" {
                args.extend(["--fuel", "64", "--budget", "16"]);
            }
            if direction == "--backward" {
                args.push(direction);
            }
            let run = recant(&args);
            assert_eq!(run.code, Exit::Ok, "{run:?}");
            assert!(run.out.contains("[7, 9, 0, 0, 0, 0]"), "{run:?}");
        }
    }
    for cmd in ["check", "lint", "cost", "test"] {
        let run = recant(&[cmd, path, "--json"]);
        assert_eq!(run.code, Exit::Ok, "{cmd}: {run:?}");
    }
    let fuzz = recant(&[
        "fuzz",
        path,
        "--engine",
        "both",
        "--seed",
        "42",
        "--iterations",
        "8",
        "--json",
    ]);
    assert_eq!(fuzz.code, Exit::Ok, "{fuzz:?}");
    for format in [
        vec!["--json"],
        vec!["--format", "md"],
        vec!["--format", "html"],
    ] {
        let mut args = vec!["doc", path];
        args.extend(format);
        let doc = recant(&args);
        assert_eq!(doc.code, Exit::Ok, "{doc:?}");
        assert!(
            doc.out.contains("AliasEnum") && doc.out.contains("b::Mode"),
            "{doc:?}"
        );
        assert!(doc.out.contains("enum AliasEnum"), "{doc:?}");
    }
    for lang in ["c", "rust"] {
        let rejected = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(rejected.code, Exit::Diagnostics, "{rejected:?}");
        assert!(
            rejected
                .err
                .contains("bindgen does not support tagged enums"),
            "{rejected:?}"
        );
    }
    let borrowed = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/qualified_types.rc");
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            borrowed.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let mut body = case(lang, &[], &[], &Outcome::Ok(vec![]), false);
        body += &case(lang, &[], &[], &Outcome::Ok(vec![]), true);
        compile_with_c_flags(
            lang,
            &bindings.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn qualified_cross_editions_arrays_constants_and_wide_aliases_run_both_ways() {
    for file in [
        "qualified_cross_edition.rc",
        "qualified_legacy_caller.rc",
        "qualified_types.rc",
        "flat_aliases.rc",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../spec/lang/ed2027")
            .join(file);
        let path = path.to_str().unwrap();
        for engine in ["mir", "emu"] {
            for backward in [false, true] {
                let mut args = vec!["run", path, "--engine", engine];
                if file == "qualified_types.rc" {
                    args.extend(["--store", "0,0,0,0,0,0,0,0,0,0,0 m 0,0"]);
                }
                if engine == "mir" {
                    args.extend(["--fuel", "128", "--budget", "32"]);
                }
                if backward {
                    args.push("--backward");
                }
                let run = recant(&args);
                assert_eq!(run.code, Exit::Ok, "{file} {engine} {backward}: {run:?}");
                let outcome = recant_ast::runs::outcome(run.out.trim()).unwrap();
                assert!(
                    matches!(outcome, Outcome::Ok(ref words) if words.iter().all(|w| *w == 0)),
                    "{run:?}"
                );
            }
        }
    }
}

#[test]
fn secret_aliases_run_with_array_and_enum_payloads_on_both_engines() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/secret_aliases.rc");
    let source = std::fs::read_to_string(&path).unwrap();
    let program = recant_syntax::parse_file_checked(&path, &source).unwrap();
    assert!(
        program.vars.iter().any(|n| n.text == "mode__tag"),
        "{:?}",
        program.vars
    );
    for tag in 0..3 {
        let result = if tag == 0 { 28 } else { 31 };
        for engine in ["mir", "emu"] {
            for backward in [false, true] {
                let words: Vec<u32> = program
                    .vars
                    .iter()
                    .map(|name| match name.text.as_str() {
                        "key" => 5,
                        "mode__tag" => tag,
                        "mode__p0" => 3,
                        "out" => {
                            if backward {
                                result
                            } else {
                                7
                            }
                        }
                        _ => 0,
                    })
                    .collect();
                let store = format!(
                    "{} m 11,0",
                    words
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                );
                let mut args = vec![
                    "run",
                    path.to_str().unwrap(),
                    "--engine",
                    engine,
                    "--store",
                    &store,
                ];
                if engine == "mir" {
                    args.extend(["--fuel", "128", "--budget", "32"]);
                }
                if backward {
                    args.push("--backward");
                }
                let run = recant(&args);
                assert_eq!(run.code, Exit::Ok, "{tag} {engine} {backward}: {run:?}");
                let mut expected = words;
                expected[program.vars.iter().position(|n| n.text == "out").unwrap()] =
                    if backward { 7 } else { result };
                expected.extend([11, 0]);
                assert_eq!(
                    recant_ast::runs::outcome(run.out.trim()).unwrap(),
                    Outcome::Ok(expected),
                    "{run:?}"
                );
            }
        }
    }
}

#[test]
fn doc_preserves_aliased_array_elem_types_and_private_aliases_run_end_to_end() {
    let dir = Temp::new("ed2027-doc-arr-alias");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("leaf1.rc"),
        "edition \"2027\"\nconst N = 2\ntype Word = u32\nstruct Inner { x: Word }\nfn bump(v: &mut Word) { v += N }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("leaf2.rc"),
        "edition \"2027\"\nconst N = 5\ntype Word = u32\nfn bump(v: &mut Word) { v += N }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("a.rc"),
        "edition \"2027\"\nimport \"leaf1.rc\" as leaf\nconst N = 2\ntype Word = u32\nstruct Wrap { inner: leaf::Inner }\nfn add_a(v: &mut Word) { cant leaf::bump(v) }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("b.rc"),
        "edition \"2027\"\nimport \"leaf2.rc\" as leaf\nfn add_b(v: &mut u32) { cant leaf::bump(v) }\n",
    )
    .unwrap();
    let main = dir.path().join("main.rc");
    std::fs::write(
        &main,
        concat!(
            "edition \"2027\"\n",
            "import \"a.rc\" as a\n",
            "import \"a.rc\"\n",
            "import \"b.rc\"\n",
            "type W = a::Word\n",
            "struct Holder { f_arr: [W; a::N], q_arr: [a::Word; a::N], w: a::Wrap }\n",
            "g_arr_alias: [W; a::N]\n",
            "g_arr_qual: [a::Word; a::N]\n",
            "h: Holder\n",
            "out: W\n",
            "fn touch(p_arr: &mut [W; a::N], q_arr: &mut [a::Word; a::N]) {\n",
            "  p_arr[0] += 1\n",
            "  q_arr[0] += 1\n",
            "}\n",
            "fn main() {\n",
            "  cant add_a(&mut out)\n",
            "  cant add_b(&mut out)\n",
            "  cant touch(&mut g_arr_alias, &mut g_arr_qual)\n",
            "  h.w.inner.x += 1\n",
            "}\n",
        ),
    )
    .unwrap();
    let p = main.to_str().unwrap();
    let doc = recant(&["doc", p, "--json"]);
    assert_eq!(doc.code, Exit::Ok, "{doc:?}");
    for want in [
        r#"{"name":"g_arr_alias","elem_type":"W","len":"a::N""#,
        r#"{"name":"g_arr_qual","elem_type":"a::Word","len":"a::N""#,
        r#"{"name":"f_arr","type":"array W[a::N]","secret":false}"#,
        r#"{"name":"q_arr","type":"array a::Word[a::N]","secret":false}"#,
        r#"{"name":"p_arr","type":"array W[a::N]","secret":false}"#,
    ] {
        assert!(doc.out.contains(want), "missing {want} in:\n{}", doc.out);
    }
    for engine in ["mir", "emu"] {
        let mut args = vec![
            "run",
            p,
            "--engine",
            engine,
            "--store",
            "0,0,0,0 m 0,0,0,0,0,0,0,0",
        ];
        if engine == "mir" {
            args.extend(["--fuel", "128", "--budget", "32"]);
        }
        let fwd = recant(&args);
        assert_eq!(fwd.code, Exit::Ok, "{engine} fwd: {fwd:?}");
        assert!(
            fwd.out.contains("[1, 7, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0]"),
            "{fwd:?}"
        );
        let mut back_args = vec![
            "run",
            p,
            "--engine",
            engine,
            "--backward",
            "--store",
            "1,7,0,0 m 1,0,1,0,0,0,0,0",
        ];
        if engine == "mir" {
            back_args.extend(["--fuel", "128", "--budget", "32"]);
        }
        let bwd = recant(&back_args);
        assert_eq!(bwd.code, Exit::Ok, "{engine} bwd: {bwd:?}");
        assert!(
            bwd.out.contains("[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]"),
            "{bwd:?}"
        );
    }
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", p, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{lang}: {bindings:?}");
        let paths = [
            "h.w.inner.x".into(),
            "out".into(),
            "g_arr_alias[0]".into(),
            "g_arr_qual[0]".into(),
        ];
        let body = case(
            lang,
            &paths,
            &[0, 0, 0, 0],
            &Outcome::Ok(vec![1, 7, 1, 1]),
            false,
        ) + &case(
            lang,
            &paths,
            &[1, 7, 1, 1],
            &Outcome::Ok(vec![0, 0, 0, 0]),
            true,
        );
        compile_with_c_flags(
            lang,
            &bindings.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
    let _ = std::fs::remove_dir_all(dir.path());
}
