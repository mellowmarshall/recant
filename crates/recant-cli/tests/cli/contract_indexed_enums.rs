use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;

const LIBRARY: &str = "edition \"2027\"
enum Mode { A, B }
struct Cfg { mode: Mode, n: u32 }
";

const DECLS: &str = "enum Mode { A, B }
enum Tagged { Off, On(u32) }
struct Inner { mode: Mode }
struct Cfg { mode: Mode, inner: Inner, n: u32 }
modes: [Mode; 4]
cfgs: [Cfg; 2]
tagged: [Tagged; 4]
i: u32
out: u32
seen: u32
";

const BODY: &str = "fn flip(ms: &mut [Mode; 4], k: &u32)
  requires ms[k] == Mode::A && ms[0] == Mode::B
  ensures ms[k] == Mode::B && ms[k] != old(ms[k]) && ms[0] == old(ms[0])
{ retag ms[k]: Mode::A -> Mode::B }
fn count(cs: &mut [Cfg; 2], k: &u32)
  requires cs[k].mode == Mode::B && cs[k].inner.mode == Mode::A
  ensures cs[k].mode == old(cs[k].mode) && cs[k].inner.mode == old(cs[k].inner.mode)
{ cs[k].n += 1 }
fn inspect(s: &[Tagged; 4], k: &u32, o: &mut u32) {
  match s[k] { Tagged::On(v) => { o += v }, Tagged::Off => { o += 100 } }
}
fn main()
  requires i == 1 && modes[i] == Mode::A && modes[0] == Mode::B && modes[0] != modes[i]
  requires cfgs[i].mode == Mode::B && cfgs[i].inner.mode == Mode::A
  ensures modes[i] == Mode::B && modes[i] != old(modes[i]) && modes[i] == modes[0]
  ensures cfgs[i].mode == old(cfgs[i].mode) && cfgs[i].inner.mode == old(cfgs[i].inner.mode)
{
  cant flip(&mut modes, &i)
  cant count(&mut cfgs, &i)
  with { let s: [Tagged; 4] = tagged } do {
    match s[i] { Tagged::On(v) => { out += v }, Tagged::Off => { out += 1000 } }
    if let Tagged::On(v) = s[0] { out += v << 8 }
    cant inspect(&s, &i, &mut seen)
    with { let r: [Mode; 4] = modes } do {
      local k: u32 = 0 {
        from k == 0 invariant r[i] == Mode::B && r[0] == modes[0] {
          match s[k] { Tagged::On(v) => { seen += v << 16 }, Tagged::Off => {} }
        } loop { k += 1 } until k == 3
      } delocal k = 3
    }
  }
}
";

const START: &str = "1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1,1,1,0,3,7,5,0,0,0,0,0,0,0,0,0,0,0,0,0";

const END: &str = "1,775,983047,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1,0,0,0,1,0,0,0,1,1,1,1,0,3,7,5,0,0,0,0,0,0,0,0,0,0,0,0,0";

const PINS: [&str; 9] = [
    "i=1",
    "modes[0].tag=1",
    "modes[1].tag=0",
    "cfgs[1].mode.tag=1",
    "cfgs[1].inner.mode.tag=0",
    "tagged[0].tag=1",
    "tagged[1].tag=1",
    "tagged[2].tag=1",
    "tagged[3].tag=0",
];

const ENTRY: &str = "modes[1] == Mode::A";

fn showcase() -> Temp {
    let run = format!(
        "// run: [{}] -> [{}] with fuel 4096 with budget 4096\n",
        START.replace(',', ", "),
        END.replace(',', ", ")
    );
    Temp::with(
        "contract-indexed-enums.rc",
        &format!("edition \"2027\"\n{DECLS}{BODY}{run}"),
    )
}

fn guarded(tag: &str, requires: &str, ensures: &str) -> Temp {
    Temp::with(
        &format!("contract-indexed-enums-{tag}.rc"),
        &format!(
            "edition \"2027\"\n{DECLS}w64: u64\nfn main()\n  requires {requires}\n  ensures {ensures}\n{{\n  retag modes[1]: Mode::A -> Mode::B\n  cfgs[0].n += 1\n}}\n"
        ),
    )
}

fn fuzz(file: &Temp, pins: &[&str], opt: bool) -> Ran {
    let mut args = vec!["fuzz", file.path().to_str().unwrap()];
    for pin in pins {
        args.extend(["--set", pin]);
    }
    args.extend(opt.then_some("--opt"));
    recant(&args)
}

fn checked(tag: &str, body: &str) -> Ran {
    let file = Temp::with(
        &format!("contract-indexed-enums-{tag}.rc"),
        &format!("edition \"2027\"\n{DECLS}{HELPERS}{body}\n"),
    );
    recant(&["check", file.path().to_str().unwrap()])
}

const HELPERS: &str = "enum Other { X, Y }
mv: Mode
w64: u64
fn bump(v: &mut u32) { v += 1 }
fn mutate(s: &mut [Tagged; 4], k: &u32) { match s[k] { Tagged::On(v) => { v += 1 }, Tagged::Off => {} } }
";

#[test]
fn contract_indexed_enums_check_test_and_fuzz_pass_on_every_engine() {
    let file = showcase();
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
        let fuzzed = fuzz(&file, &PINS, opt);
        assert_eq!(fuzzed.code, Exit::Ok, "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.starts_with("PASS "), "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.contains("checked=256"), "{opt}: {fuzzed:?}");
    }
}

#[test]
fn contract_indexed_enums_with_match_round_trips_forward_and_backward() {
    let file = showcase();
    let path = file.path().to_str().unwrap();
    let shown = |store: &str| format!("[{}]", store.replace(',', ", "));
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut forward = vec!["run", path, "--store", START, "--engine", engine];
            let limits = (engine == "mir").then_some(["--fuel", "4096", "--budget", "4096"]);
            forward.extend(limits.into_iter().flatten());
            forward.extend(opt.then_some("--opt"));
            let ran = recant(&forward);
            assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
            assert_eq!(ran.out.trim(), shown(END), "{engine} {opt}: {ran:?}");
            let mut backward = vec!["run", path, "--store", END, "--engine", engine];
            backward.extend(limits.into_iter().flatten());
            backward.push("--backward");
            backward.extend(opt.then_some("--opt"));
            let ran = recant(&backward);
            assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
            assert_eq!(ran.out.trim(), shown(START), "{engine} {opt}: {ran:?}");
        }
    }
}

#[test]
fn contract_indexed_enums_fuzz_checks_elements_and_catches_violations() {
    let pins = ["modes[1].tag=0", "cfgs[0].mode.tag=1"];
    for (requires, ensures) in [
        (ENTRY, "modes[1] == Mode::B && modes[1] != old(modes[1])"),
        (
            ENTRY,
            "old(modes[1]) == Mode::A && modes[0] == old(modes[0])",
        ),
        (
            "modes[1] == Mode::A && cfgs[0].mode == Mode::B",
            "cfgs[0].mode == old(cfgs[0].mode) && cfgs[0].mode == Mode::B",
        ),
        (
            "modes[1] != Mode::B",
            "modes[1] != old(modes[1]) && cfgs[0].inner.mode == old(cfgs[0].inner.mode)",
        ),
        (
            "Mode::A == modes[1] && w64 < 9",
            "modes[1] == Mode::B && w64 == old(w64)",
        ),
    ] {
        let file = guarded("holds", requires, ensures);
        for opt in [false, true] {
            let mut pinned = pins.to_vec();
            pinned.extend(requires.contains("w64").then_some("w64=5"));
            let fuzzed = fuzz(&file, &pinned, opt);
            assert_eq!(fuzzed.code, Exit::Ok, "{ensures}: {fuzzed:?}");
            assert!(fuzzed.out.starts_with("PASS "), "{ensures}: {fuzzed:?}");
            assert!(fuzzed.out.contains("checked=256"), "{ensures}: {fuzzed:?}");
        }
    }
    for ensures in [
        "modes[1] == old(modes[1])",
        "modes[1] == Mode::A",
        "old(modes[1]) == Mode::B",
        "cfgs[0].mode != old(cfgs[0].mode)",
        "cfgs[0].mode == Mode::A",
        "modes[1] == old(modes[1]) && w64 == old(w64)",
    ] {
        let file = guarded("broken", ENTRY, ensures);
        for opt in [false, true] {
            let fuzzed = fuzz(&file, &pins, opt);
            assert_eq!(fuzzed.code, Exit::Diagnostics, "{ensures}: {fuzzed:?}");
            let report = format!("{}{}", fuzzed.out, fuzzed.err);
            assert!(report.contains("FAIL "), "{ensures}: {report}");
            assert!(report.contains("ensures"), "{ensures}: {report}");
        }
    }
    for requires in ["modes[1] != Mode::A", "modes[0] == Mode::A"] {
        let file = guarded("weak", requires, "modes[1] == Mode::B");
        for opt in [false, true] {
            let fuzzed = fuzz(&file, &[], opt);
            assert_eq!(fuzzed.code, Exit::Diagnostics, "{requires}: {fuzzed:?}");
            let report = format!("{}{}", fuzzed.out, fuzzed.err);
            assert!(report.contains("FAIL "), "{requires}: {report}");
            assert!(report.contains("SAssert"), "{requires}: {report}");
        }
    }
}

#[test]
fn contract_indexed_enums_check_reports_clean_diagnostics() {
    let with = "fn main() { with { let s: [Tagged; 4] = tagged } do {";
    for (body, code, says) in [
        (
            "fn main() requires modes[i] == Other::X {}".to_string(),
            "R-WF-027",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "fn main() requires modes[i] == 1 {}".to_string(),
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "fn main() requires w64 == modes[i] {}".to_string(),
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "fn main() requires cfgs[i].inner.mode < Mode::B {}".to_string(),
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "fn main() ensures old(modes[i]) + 1 == 2 {}".to_string(),
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "fn main() requires modes[i] {}".to_string(),
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "fn main() requires modes[mv] == Mode::B {}".to_string(),
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "fn main() requires tagged[i] == Tagged::Off {}".to_string(),
            "R-WF-016",
            "`tagged` is a struct",
        ),
        (
            "fn f(e: &Mode) requires e == modes[0] {}\nfn main() {}".to_string(),
            "R-WF-021",
            "`modes` is a declared word",
        ),
        (
            "fn f(mv: &mut u32) requires mv == 1 { mv += 1 }\nfn main() {}".to_string(),
            "R-WF-007",
            "parameter `mv` has the name of a declared struct",
        ),
        (
            format!(
                "{with} match s[i] {{ Tagged::On(v) => {{ v += 1 }}, Tagged::Off => {{}} }} }} }}"
            ),
            "R-WF-028",
            "writes local `s.p0`",
        ),
        (
            format!("{with} if let Tagged::On(v) = s[i] {{ cant bump(&mut v) }} }} }}"),
            "R-WF-028",
            "writes local `s.p0`",
        ),
        (
            format!("{with} cant mutate(&mut s, &i) }} }}"),
            "R-WF-028",
            "writes local `s.p0`",
        ),
        (
            format!(
                "{with} match s[i] {{ Tagged::On(v) => {{ i += 1 }}, Tagged::Off => {{}} }} }} }}"
            ),
            "R-WF-028",
            "writes local `s.tag`",
        ),
    ] {
        let ran = checked("bad", &body);
        assert_eq!(ran.code, Exit::Diagnostics, "{body}: {ran:?}");
        let report = format!("{}{}", ran.out, ran.err);
        assert!(report.contains(code), "{body}: {report}");
        assert!(report.contains(says), "{body}: {report}");
        assert!(
            !report.contains("$indexed") && !report.contains("__"),
            "{body}: {report}"
        );
        if code == "R-WF-021" || code == "R-WF-007" {
            assert!(!report.contains("R-WF-027"), "{body}: {report}");
        }
    }
}

#[test]
fn contract_indexed_enums_check_imported_enum_arrays() {
    let library = Temp::with("contract-indexed-enums-lib.rc", LIBRARY);
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let head = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nenum Mode {{ A, B }}\nlib_modes: [lib::Mode; 4]\nlib_cfgs: [lib::Cfg; 2]\ni: u32\n"
    );
    let good = Temp::with(
        "contract-indexed-enums-import.rc",
        &format!(
            "{head}fn main()\n  requires lib_modes[i] == lib::Mode::B && lib_cfgs[i].mode == lib::Mode::B\n  ensures lib_modes[i] == old(lib_modes[i]) && lib_cfgs[i].mode == old(lib_cfgs[i].mode)\n{{ lib_cfgs[i].n += 1 }}\n"
        ),
    );
    let ran = recant(&["check", good.path().to_str().unwrap()]);
    assert_eq!(ran.code, Exit::Ok, "{ran:?}");
    let bad = Temp::with(
        "contract-indexed-enums-foreign.rc",
        &format!("{head}fn main() requires lib_modes[i] == Mode::B {{}}\n"),
    );
    let ran = recant(&["check", bad.path().to_str().unwrap()]);
    assert_eq!(ran.code, Exit::Diagnostics, "{ran:?}");
    let report = format!("{}{}", ran.out, ran.err);
    assert!(report.contains("R-WF-027"), "{report}");
    assert!(
        report.contains("cannot compare enum `lib::Mode` with enum `Mode`"),
        "{report}"
    );
}

#[test]
fn contract_indexed_enums_struct_payload_and_shared_xor_zero() {
    let head = "edition \"2027\"
struct P { x: u32, y: u32 }
enum Tagged { Off, On(u32) }
enum Nest { Off, Pair(P) }
tagged: [Tagged; 4]
nests: [Nest; 2]
i: u32
out: u32
fn bp(c: &mut P) { c.x += 1 }
fn rd(c: &P, o: &mut u32) { o += c.x }
";
    for (body, code) in [
        (
            "fn main() { with { let s: [Nest; 2] = nests } do { match s[i] { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} } } }",
            "R-WF-028",
        ),
        (
            "fn main() { with { let s: [Nest; 2] = nests } do { if let Nest::Pair(p) = s[i] { call bp(&mut p) } } }",
            "R-WF-028",
        ),
        (
            "fn f(s: &[Tagged; 4], k: &u32) { match s[k] { Tagged::On(v) => { v ^= 0 }, Tagged::Off => {} } }\nfn main() {}",
            "R-CHG-009",
        ),
        (
            "fn f(s: &[Nest; 2], k: &u32) { match s[k] { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} } }\nfn main() {}",
            "R-CHG-009",
        ),
    ] {
        let file = Temp::with(
            "contract-indexed-enums-sound.rc",
            &format!("{head}{body}\n"),
        );
        let ran = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(ran.code, Exit::Diagnostics, "{body}: {ran:?}");
        let report = format!("{}{}", ran.out, ran.err);
        assert!(report.contains(code), "{body}: {report}");
    }
    let good = Temp::with(
        "contract-indexed-enums-nest-ok.rc",
        &format!(
            "{head}fn main() requires i < 2 {{ with {{ let s: [Nest; 2] = nests }} do {{ match s[i] {{ Nest::Pair(p) => {{ call rd(&p, &mut out) }}, Nest::Off => {{}} }} }} }}\n// run: {{ i = 0, nests[0].tag = 1, nests[0].p0 = 7, nests[0].p1 = 3 }} -> {{ i = 0, nests[0].tag = 1, nests[0].p0 = 7, nests[0].p1 = 3, out = 7 }} with fuel 4096 with budget 4096\n"
        ),
    );
    let path = good.path().to_str().unwrap();
    for args in [
        &["test", path, "--engine", "both"][..],
        &["test", path, "--engine", "both", "--opt"][..],
        &[
            "fuzz",
            path,
            "--set",
            "i=0",
            "--set",
            "nests[0].tag=1",
            "--set",
            "nests[1].tag=0",
        ][..],
    ] {
        let ran = recant(args);
        assert_eq!(ran.code, Exit::Ok, "{args:?}: {ran:?}");
    }
}
