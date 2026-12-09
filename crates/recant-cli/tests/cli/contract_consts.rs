use crate::check_gate::proved;
use crate::support::{Temp, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_smt::solver;

const LIBRARY: &str = "edition \"2027\"
struct Config { limit: u32, big: u64 }
const CFG: Config = Config { limit: 100, big: 5000000000 }
const BOUNDS: (u32, u32) = (1, 100)
const TABLE: [u32; 4] = [10, 20, 30, 40]
const fn limit(n: u32) -> u32 { n * 10 }
";

const DECLS: &str = "struct Inner { limit: u32 }
struct Config { limit: u32, small: u8, big: u64, inner: Inner, weights: [u32; 3] }
struct Row { val: u32 }
enum Mode { A, B }
const CFG: Config = Config { limit: 100, small: 7, big: 5000000000, inner: Inner { limit: 9 }, weights: [1, 2, 3] }
const BOUNDS: (u32, u32) = (1, 100)
const TABLE: [u32; 4] = [10, 20, 30, 40]
const MAT: [[u32; 2]; 2] = [[1, 2], [3, 4]]
const ROWS: [Row; 2] = [Row { val: 5 }, Row { val: 6 }]
const WIDE_TBL: [u64; 2] = [5000000000, 6000000000]
const FLAG = true
const M: (Mode, u8) = (Mode::B, 1)
const fn limit(n: u32) -> u32 { n * 10 }
const fn step_const(n: u32) -> u32 { n + 1 }
const fn wide_fn(n: u64) -> u64 { n * 5000000000 }
const fn bad(n: u32) -> u32 { 100 / n }
";

const BODY: &str = "x: u32
acc: u32
b: u8
w: u64
fn bump(v: &mut u32)
  requires FLAG && M.1 == 1 && M.0 == Mode::B
  requires v <= CFG.limit && v < TABLE[3] + limit(7) && v <= lib::CFG.limit && v < lib::TABLE[3] + lib::limit(7)
  ensures v == old(v) + step_const(2)
  ensures v >= BOUNDS.0 + MAT[0][1] && v <= lib::BOUNDS.1 + ROWS[0].val
{ v += 3 }
fn narrow(v: &u8) requires v <= u8::MAX.wrapping_sub(1) && v >= u8::MIN {}
fn wide(v: &u64) requires v <= u64::MAX && v <= CFG.big + WIDE_TBL[1] && v < wide_fn(3) && v <= lib::CFG.big {}
fn scaled<const N: u32>(v: &u32) requires v < TABLE[N - 1] && v <= CFG.limit {}
fn main() {
  cant bump(&mut x)
  cant narrow(&b)
  cant wide(&w)
  cant scaled::<4>(&x)
  local i: u32 = 0 {
    from i == 0 invariant i <= CFG.weights[2] decreases TABLE.len() - 1 - i { acc += TABLE[0] } loop { i += 1 } until i == CFG.weights[2]
  } delocal i = CFG.weights[2]
}
// run: [0, 0, 0, 0, 0, 0] -> [3, 40, 0, 0, 0, 0] with fuel 8 with budget 8
";

const PROCS: [&str; 5] = ["bump", "narrow", "wide", "scaled__const_4_0", "main"];

fn showcase() -> (Temp, Temp) {
    let library = Temp::with("contract-consts-lib.rc", LIBRARY);
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!("edition \"2027\"\nimport \"{name}\" as lib\n{DECLS}{BODY}");
    (library, Temp::with("contract-consts.rc", &source))
}

fn guarded(tag: &str, ensures: &str) -> Temp {
    Temp::with(
        &format!("contract-consts-{tag}.rc"),
        &format!(
            "edition \"2027\"\nstruct Config {{ limit: u32, small: u8 }}\nconst CFG: Config = Config {{ limit: 100, small: 7 }}\nconst TABLE: [u8; 2] = [1, 254]\nb: u8\nfn main()\n  requires b <= u8::MAX.wrapping_sub(1) && b <= TABLE[1]\n  ensures {ensures}\n{{ b += 1 }}\n"
        ),
    )
}

#[test]
fn contract_consts_check_test_and_fuzz_pass_on_every_engine() {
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
    for args in [vec!["fuzz", path], vec!["fuzz", path, "--opt"]] {
        let fuzzed = recant(&args);
        assert_eq!(fuzzed.code, Exit::Ok, "{args:?}: {fuzzed:?}");
        assert!(fuzzed.out.starts_with("PASS "), "{args:?}: {fuzzed:?}");
        assert!(fuzzed.out.contains("checked=256"), "{args:?}: {fuzzed:?}");
    }
    let formatted = recant(&["fmt", path]);
    assert_eq!(formatted.code, Exit::Ok, "{formatted:?}");
    let name = _library.path().file_name().unwrap().to_str().unwrap();
    assert!(formatted.out.contains(name), "{formatted:?}");
    let again = Temp::with("contract-consts-formatted.rc", &formatted.out);
    let rechecked = recant(&["test", again.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(rechecked.code, Exit::Ok, "{rechecked:?}");
}

#[test]
fn contract_consts_fuzz_checks_constant_bounds_and_catches_violations() {
    for ensures in [
        "b >= u8::MIN + TABLE[0]",
        "b <= u8::MAX && b >= TABLE[0]",
        "b != old(b) && b <= TABLE[1] + TABLE[0]",
    ] {
        let file = guarded("holds", ensures);
        for opt in [false, true] {
            let mut args = vec!["fuzz", file.path().to_str().unwrap()];
            args.extend(opt.then_some("--opt"));
            let fuzzed = recant(&args);
            assert_eq!(fuzzed.code, Exit::Ok, "{ensures}: {fuzzed:?}");
            assert!(fuzzed.out.starts_with("PASS "), "{ensures}: {fuzzed:?}");
            assert!(!fuzzed.out.contains("checked=0 "), "{ensures}: {fuzzed:?}");
        }
    }
    for (ensures, start) in [
        ("b <= CFG.small", "[7]"),
        ("b < u8::MAX", "[254]"),
        ("b <= TABLE[1]", "[254]"),
    ] {
        let file = guarded("broken", ensures);
        for opt in [false, true] {
            let mut args = vec!["fuzz", file.path().to_str().unwrap()];
            args.extend(opt.then_some("--opt"));
            let fuzzed = recant(&args);
            assert_eq!(fuzzed.code, Exit::Diagnostics, "{ensures}: {fuzzed:?}");
            let report = format!("{}{}", fuzzed.out, fuzzed.err);
            assert!(report.contains("FAIL "), "{ensures}: {report}");
            assert!(report.contains("ensures"), "{ensures}: {report}");
            assert!(
                report.contains(&format!("shrunk start store: {start}")),
                "{ensures}: {report}"
            );
        }
    }
}

#[test]
fn contract_consts_check_reports_clean_diagnostics() {
    for (proc, code, says) in [
        (
            "fn f(v: &u32) requires v < TABLE[99] {}",
            "R-WF-014",
            "out of bounds",
        ),
        (
            "fn f(v: &u32) requires CFG == 0 {}",
            "R-WF-017",
            "a contract reads a scalar constant, found a constant record or tuple",
        ),
        (
            "fn f(v: &u32, i: &u32) requires v < TABLE[i] {}",
            "R-WF-017",
            "closed constant expression",
        ),
        (
            "fn f(v: &u32) requires v <= CFG.small {}",
            "R-WF-027",
            "cannot compare `u32` and `u8`",
        ),
        (
            "fn f(v: &u32) requires v <= u64::MAX {}",
            "R-WF-027",
            "expected u64",
        ),
        (
            "fn f(v: &i32) requires v >= i32::MIN {}",
            "R-WF-027",
            "signed",
        ),
        (
            "fn f(v: &u32) ensures v <= old(CFG.limit) {}",
            "R-WF-023",
            "`old` of a `const`",
        ),
        (
            "fn f(v: &u32) requires v < bad(0) {}",
            "R-WF-017",
            "division or remainder by zero",
        ),
        (
            "fn f(v: &u64, i: &u32) requires v < WIDE_TBL[i] {}",
            "R-WF-017",
            "closed constant expression",
        ),
    ] {
        let file = Temp::with(
            "contract-consts-bad.rc",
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
        }
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on contracts that read constants, live"]
fn contract_consts_prove_holds_and_refutes_a_broken_constant_bound() {
    let tools = solver::tools_dir();
    let (_library, file) = showcase();
    proved(&tools, file.path().to_str().unwrap(), &PROCS);
    let holds = guarded("proved", "b >= u8::MIN + TABLE[0]");
    proved(&tools, holds.path().to_str().unwrap(), &["main"]);
    for ensures in ["b <= CFG.small", "b < u8::MAX", "b <= TABLE[1]"] {
        let broken = guarded("refuted", ensures);
        let path = broken.path().to_str().unwrap();
        let ran = recant_tools(&["check", path, "--prove", "--json"], &tools);
        assert_eq!(ran.code, Exit::Diagnostics, "{ensures}: {ran:?}");
        assert!(
            ran.out
                .contains("\"procedure\":\"main\",\"outcome\":\"refuted\""),
            "{ensures}: {}",
            ran.out
        );
    }
}
