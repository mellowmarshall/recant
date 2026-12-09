use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const LIBRARY: &str = "edition \"2027\"
enum Mode { A, B }
const M: (Mode, u8) = (Mode::B, 1)
";

const DECLS: &str = "enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { mode: Mode }
struct Cfg { mode: Mode, inner: Inner, n: u32 }
const M: (Mode, u8) = (Mode::B, 1)
mv: Mode
s: Cfg
acc: u32
tagged_v: Tagged
w64: u64
";

const BODY: &str = "lib_mv: lib::Mode
fn step(e: &mut Mode)
  requires e == Mode::A && Mode::A == e && e != M.0
  ensures e == Mode::B && e != old(e) && old(e) == Mode::A
{ retag e: Mode::A -> Mode::B }
fn step_cfg(c: &mut Cfg)
  requires c.mode == Mode::A && c.inner.mode == Mode::A
  ensures c.mode == old(c.mode) && c.inner.mode == old(c.inner.mode)
{ c.n += 1 }
fn main()
  requires mv == Mode::A && (mv) != M.0 && !(mv == Mode::B) && mv.tag == 0 && mv.tag == Mode::A
  requires s.mode == Mode::A && s.inner.mode == Mode::A && s.mode == s.inner.mode
  requires lib_mv == lib::Mode::B || lib_mv != lib::M.0
  ensures mv == Mode::B && mv == M.0 && mv != old(mv) && old(mv) == Mode::A && old(mv.tag) == Mode::A
  ensures s.mode == old(s.mode) && s.inner.mode == old(s.inner.mode) && lib_mv == old(lib_mv)
  ensures mv != old(mv) && w64 == old(w64)
{
  cant step(&mut mv)
  cant step_cfg(&mut s)
  with { let e = mv } do {
    local i: u32 = 0 {
      from i == 0 invariant e == Mode::B invariant s.mode == Mode::A && s.inner.mode == Mode::A && mv == e { acc += 1 } loop { i += 1 } until i == 3
    } delocal i = 3
  }
}
// run: [0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0] -> [1, 0, 0, 1, 4, 0, 0, 0, 0, 1, 0, 0] with fuel 64 with budget 64
";

fn showcase() -> (Temp, Temp) {
    let library = Temp::with("contract-enums-lib.rc", LIBRARY);
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!("edition \"2027\"\nimport \"{name}\" as lib\n{DECLS}{BODY}");
    (library, Temp::with("contract-enums.rc", &source))
}

fn guarded(tag: &str, requires: &str, ensures: &str) -> Temp {
    Temp::with(
        &format!("contract-enums-{tag}.rc"),
        &format!(
            "edition \"2027\"\n{DECLS}fn main()\n  requires {requires}\n  ensures {ensures}\n{{\n  retag mv: Mode::A -> Mode::B\n  s.n += 1\n}}\n"
        ),
    )
}

fn fuzz(file: &Temp, opt: bool) -> crate::support::Ran {
    let mut args = vec!["fuzz", file.path().to_str().unwrap()];
    args.extend(opt.then_some("--opt"));
    recant(&args)
}

#[test]
fn contract_enums_check_test_and_fuzz_pass_on_every_engine() {
    let (_library, file) = showcase();
    let path = file.path().to_str().unwrap();
    let checked = recant(&["check", path]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    for args in [
        vec!["test", path, "--engine", "mir"],
        vec!["test", path, "--engine", "emu"],
        vec!["test", path, "--engine", "both"],
        vec!["test", path, "--engine", "both", "--opt"],
    ] {
        let tested = recant(&args);
        assert_eq!(tested.code, Exit::Ok, "{args:?}: {tested:?}");
        assert!(tested.out.contains("1/1 vectors"), "{args:?}: {tested:?}");
    }
    for opt in [false, true] {
        let fuzzed = fuzz(&file, opt);
        assert_eq!(fuzzed.code, Exit::Ok, "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.starts_with("PASS "), "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.contains("checked=256"), "{opt}: {fuzzed:?}");
        assert!(!fuzzed.out.contains("skipped_requires=0 "), "{fuzzed:?}");
    }
    let formatted = recant(&["fmt", path]);
    assert_eq!(formatted.code, Exit::Ok, "{formatted:?}");
    let again = Temp::with("contract-enums-formatted.rc", &formatted.out);
    let rechecked = recant(&["test", again.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(rechecked.code, Exit::Ok, "{rechecked:?}");
}

#[test]
fn contract_enums_fuzz_checks_enum_state_and_catches_violations() {
    let entry = "mv == Mode::A && s.mode == Mode::B";
    for (requires, ensures) in [
        (entry, "mv == Mode::B && mv != old(mv)"),
        (entry, "old(mv) == Mode::A && mv == M.0"),
        (entry, "s.mode == old(s.mode) && s.mode == Mode::B"),
        (
            "mv != Mode::B",
            "mv != old(mv) && s.inner.mode == old(s.inner.mode)",
        ),
        ("Mode::A == mv && w64 < 9", "mv == M.0 && w64 == old(w64)"),
    ] {
        let file = guarded("holds", requires, ensures);
        for opt in [false, true] {
            let fuzzed = fuzz(&file, opt);
            assert_eq!(fuzzed.code, Exit::Ok, "{ensures}: {fuzzed:?}");
            assert!(fuzzed.out.starts_with("PASS "), "{ensures}: {fuzzed:?}");
            assert!(fuzzed.out.contains("checked=256"), "{ensures}: {fuzzed:?}");
            assert!(
                !fuzzed.out.contains("skipped_requires=0 "),
                "{requires}: {fuzzed:?}"
            );
        }
    }
    for ensures in [
        "mv == old(mv)",
        "mv == Mode::A",
        "old(mv) == M.0",
        "s.mode != old(s.mode)",
        "s.mode == Mode::A",
        "mv == old(mv) && w64 == old(w64)",
    ] {
        let file = guarded("broken", entry, ensures);
        for opt in [false, true] {
            let fuzzed = fuzz(&file, opt);
            assert_eq!(fuzzed.code, Exit::Diagnostics, "{ensures}: {fuzzed:?}");
            let report = format!("{}{}", fuzzed.out, fuzzed.err);
            assert!(report.contains("FAIL "), "{ensures}: {report}");
            assert!(report.contains("ensures"), "{ensures}: {report}");
            assert!(
                report.contains("shrunk start store: [0, 1, 0"),
                "{ensures}: {report}"
            );
        }
    }
    for requires in ["mv == M.0", "mv != Mode::A", "s.mode == Mode::B"] {
        let file = guarded("weak", requires, "mv == Mode::B");
        for opt in [false, true] {
            let fuzzed = fuzz(&file, opt);
            assert_eq!(fuzzed.code, Exit::Diagnostics, "{requires}: {fuzzed:?}");
            let report = format!("{}{}", fuzzed.out, fuzzed.err);
            assert!(report.contains("FAIL "), "{requires}: {report}");
            assert!(report.contains("SAssert"), "{requires}: {report}");
            assert!(
                report.contains("shrunk start store: [1, "),
                "{requires}: {report}"
            );
        }
    }
}

#[test]
fn contract_enums_check_reports_clean_diagnostics() {
    for (proc, code, says) in [
        (
            "fn f() requires mv == Other::X {}",
            "R-WF-027",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "fn f() requires mv == 1 {}",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "fn f() requires mv == w64 {}",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "fn f() requires mv < Mode::B {}",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "fn f() requires mv + 1 == 2 {}",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "fn f() requires mv {}",
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "fn f() ensures old(mv) {}",
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "fn f() ensures old(mv) == 1 {}",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "fn f() ensures old(s.inner.mode) < Mode::B {}",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "fn f() requires tagged_v == Tagged::Off {}",
            "R-WF-020",
            "`tagged_v` is a struct",
        ),
        (
            "fn f() ensures old(tagged_v) == Tagged::Off {}",
            "R-WF-020",
            "`tagged_v` is a struct",
        ),
        (
            "fn f() requires old(mv) == Mode::A {}",
            "R-WF-023",
            "`old` in a `requires` clause",
        ),
        (
            "fn f(v: &mut u32) requires mv == Mode::A {}",
            "R-WF-021",
            "`mv` is a declared word",
        ),
        (
            "fn f(v: &mut u32) ensures old(mv) == Mode::A {}",
            "R-WF-021",
            "`mv` is a declared word",
        ),
    ] {
        let file = Temp::with(
            "contract-enums-bad.rc",
            &format!("edition \"2027\"\n{DECLS}{proc}\nfn main() {{}}\n"),
        );
        let path = file.path().to_str().unwrap();
        for command in ["check", "test", "fuzz"] {
            let ran = recant(&[command, path]);
            assert_eq!(ran.code, Exit::Diagnostics, "{command} {proc}: {ran:?}");
            let report = format!("{}{}", ran.out, ran.err);
            assert!(report.contains(code), "{command} {proc}: {report}");
            assert!(report.contains(says), "{command} {proc}: {report}");
            assert!(!report.contains("panicked"), "{command} {proc}: {report}");
            assert!(
                !report.contains('$') && !report.contains("__"),
                "{command} {proc}: {report}"
            );
        }
    }
}
