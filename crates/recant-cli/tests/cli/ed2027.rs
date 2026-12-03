use crate::bindgen_native::{case, compile_with_c_flags};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_syntax::runs::Outcome;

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
    assert_eq!(edited, want);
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
