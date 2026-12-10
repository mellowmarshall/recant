use crate::retag::raw_engines;
use crate::support::{Ran, Temp, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

const SOURCE: &str = "edition \"2027\"
enum Mode { A, B }
enum Inner { Zero, Val(u32), Big(u64) }
enum Outer { Idle, Wrap(Mode), Hold(Inner) }
struct Moded { mode: Mode, n: u32 }
enum Tri { Off, Wrap(Moded) }
const C1: Outer = Outer::Wrap(Mode::B)
const fn kind(x: Outer) -> u32 { match x { Outer::Wrap(md) => match md { Mode::A => 1, Mode::B => 2 }, Outer::Hold(e) => match e { Inner::Zero => 3, Inner::Val(v) => v, Inner::Big(b) => 7 }, Outer::Idle => 0 } }
const K1: u32 = kind(C1)
o: Outer
os: [Outer; 2]
tri: Tri
i: u32
out: u32
fn rmode(md: &Mode, acc: &mut u32) { match md { Mode::A => { acc += 1 }, Mode::B => { acc += 2 } } }
fn fmode(md: &mut Mode) { retag md : Mode::A -> Mode::B }
fn sinner(e: &mut Inner) { match e { Inner::Val(v) => { v += 1 }, Inner::Big(b) => { b += 1 }, Inner::Zero => {} } }
fn po(x: &mut Outer) { match x { Outer::Hold(e) => { cant sinner(&mut e) }, Outer::Wrap(md) => { cant fmode(&mut md) }, Outer::Idle => {} } }
fn pa(xs: &mut [Outer; 2], k: &u32) { match xs[k] { Outer::Hold(e) => { match e { Inner::Big(b) => { b += 2 }, Inner::Val(v) => { v += 2 }, Inner::Zero => {} } }, _ => {} } }
fn main() {
  match o { Outer::Wrap(md) => { cant rmode(&md, &mut out); if md == Mode::B { out += 10 } fi md == Mode::B }, Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, Inner::Big(b) => { b += 1 }, Inner::Zero => {} } }, Outer::Idle => {} }
  if let Outer::Hold(e) = os[i] { if let Inner::Big(b) = e { b += 3 } }
  match tri { Tri::Wrap(x) => { with { let e = x.mode } do { match e { Mode::A => { out += 100 }, Mode::B => { out += 200 } } }; if x.mode == Mode::B { x.n += 1 } fi x.mode == Mode::B }, Tri::Off => {} }
  cant po(&mut o)
  cant pa(&mut os, &i)
  out += K1
  match os[1] { Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Val }, Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Idle => {} }
}
";

const VECTORS: [(&str, &str); 2] = [
    (
        "2,2,4294967295,0,1,1,7,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,2,2,2,0,5,0,0,0",
        "2,2,1,1,1,1,8,0,202,0,0,0,0,0,0,0,0,0,0,0,0,0,2,2,2,1,10,0,0,0",
    ),
    (
        "1,0,0,0,1,0,3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,0,0,0,0,0",
        "1,1,0,0,1,0,3,1,103,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,1,0,0,0,0",
    ),
];

fn shown(store: &str) -> String {
    format!("[{}]", store.replace(',', ", "))
}

fn csv(words: &[u32]) -> String {
    words
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn checked(tag: &str, body: &str) -> Ran {
    let file = Temp::with(&format!("enum-in-enum-{tag}.rc"), body);
    recant(&["check", file.path().to_str().unwrap()])
}

fn stops(source: &str, start: &[u32], backward: bool) {
    raw_engines(source, start, backward, &Outcome::Stop("SAssert".into()));
    halts(source, start, backward);
}

fn halts(source: &str, start: &[u32], backward: bool) {
    let file = Temp::with("enum-in-enum-stop.rc", source);
    let path = file.path().to_str().unwrap();
    let store = csv(start);
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut args = vec!["run", path, "--engine", engine, "--store", &store];
            args.extend(backward.then_some("--backward"));
            args.extend(opt.then_some("--opt"));
            let ran = recant(&args);
            assert_eq!(ran.code, Exit::Stop, "{engine} {opt}: {ran:?}");
            assert_eq!(ran.out.trim(), "stop SAssert", "{engine} {opt}: {ran:?}");
        }
    }
}

#[test]
fn enum_in_enum_payloads_check_and_test_pass_on_every_engine() {
    let runs: String = VECTORS
        .iter()
        .map(|(start, end)| format!("// run: {} -> {}\n", shown(start), shown(end)))
        .collect();
    let file = Temp::with("enum-in-enum.rc", &format!("{SOURCE}{runs}"));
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
        assert!(tested.out.contains("2/2 vectors"), "{args:?}: {tested:?}");
    }
}

#[test]
fn enum_in_enum_payloads_round_trip_forward_and_backward() {
    let file = Temp::with("enum-in-enum-run.rc", SOURCE);
    let path = file.path().to_str().unwrap();
    for (start, end) in VECTORS {
        for engine in ["mir", "emu"] {
            for opt in [false, true] {
                let mut forward = vec!["run", path, "--store", start, "--engine", engine];
                forward.extend(opt.then_some("--opt"));
                let ran = recant(&forward);
                assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
                assert_eq!(ran.out.trim(), shown(end), "{engine} {opt}: {ran:?}");
                let mut backward = vec!["run", path, "--store", end, "--engine", engine];
                backward.push("--backward");
                backward.extend(opt.then_some("--opt"));
                let ran = recant(&backward);
                assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
                assert_eq!(ran.out.trim(), shown(start), "{engine} {opt}: {ran:?}");
            }
        }
    }
    let named = recant(&[
        "run",
        path,
        "--named",
        "--set",
        "o.tag=1",
        "--set",
        "os[1].tag=1",
        "--set",
        "tri.tag=1",
        "--set",
        "tri.p1=3",
        "--set",
        "i=1",
    ]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    for says in [
        "o = { tag: 1, p0: 1, p1: 0, p2: 0 }",
        "os = [{ tag: 0, p0: 0, p1: 0, p2: 0 }, { tag: 1, p0: 1, p1: 0, p2: 0 }]",
        "out = 103",
    ] {
        assert!(named.out.contains(says), "{says}: {named:?}");
    }
}

#[test]
fn enum_in_enum_payloads_retag_stops_on_bad_payloads_and_tags() {
    let head = SOURCE.split("fn main()").next().unwrap();
    let arms = "Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Val }, Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Idle => {}";
    let direct = format!("{head}fn main() {{ match o {{ {arms} }} }}\n");
    let indexed = format!("{head}fn main() {{ match os[i] {{ {arms} }} }}\n");
    let param = format!(
        "{head}fn pr(xs: &mut [Outer; 2], k: &u32) {{ match xs[k] {{ {arms} }} }}\nfn main() {{ cant pr(&mut os, &i) }}\n"
    );
    let layout = |source: &str, words: &[(usize, u32)], memory: &[(usize, u32)]| {
        let vars = recant_syntax::parse_checked(source).unwrap().vars.len();
        let mut store = vec![0; vars + if memory.is_empty() { 0 } else { 8 }];
        for &(at, value) in words {
            store[at] = value;
        }
        for &(at, value) in memory {
            store[vars + at] = value;
        }
        store
    };
    let start = layout(&direct, &[(0, 2)], &[]);
    let mut end = start.clone();
    end[1] = 1;
    raw_engines(&direct, &start, false, &Outcome::Ok(end.clone()));
    raw_engines(&direct, &end, true, &Outcome::Ok(start.clone()));
    let mut dirty = start.clone();
    dirty[3] = 4;
    stops(&direct, &dirty, false);
    let mut dirty = end.clone();
    dirty[2] = 4;
    stops(&direct, &dirty, true);
    let mut wrong = start.clone();
    wrong[0] = 1;
    wrong[1] = 1;
    stops(&direct, &wrong, false);
    let mut invalid = start;
    invalid[0] = 4;
    stops(&direct, &invalid, false);
    for source in [&indexed, &param] {
        let i = recant_syntax::parse_checked(source)
            .unwrap()
            .vars
            .iter()
            .position(|v| v.text == "i")
            .unwrap();
        let start = layout(source, &[(i, 1)], &[(0, 2), (1, 2), (2, 1), (4, 7)]);
        let mut end = start.clone();
        let inner = end.len() - 8 + 3;
        end[inner] = 1;
        raw_engines(source, &start, false, &Outcome::Ok(end.clone()));
        raw_engines(source, &end, true, &Outcome::Ok(start.clone()));
        let mut dirty = start.clone();
        dirty[inner + 2] = 9;
        halts(source, &dirty, false);
        let mut dirty = end.clone();
        dirty[inner + 4] = 9;
        halts(source, &dirty, true);
        let unit = layout(source, &[(i, 1)], &[(1, 1), (3, 1)]);
        halts(source, &unit, false);
        let mut bounds = start.clone();
        bounds[i] = 2;
        stops(source, &bounds, false);
    }
}

#[test]
fn enum_in_enum_payloads_refusals_have_clean_diagnostics() {
    let head = SOURCE.split("fn main()").next().unwrap();
    for (tag, body, code) in [
        (
            "shared-retag",
            "fn f(x: &Outer) { match x { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } }",
            "R-CHG-009",
        ),
        (
            "shared-nested",
            "fn f(xs: &[Outer; 2], k: &u32) { match xs[k] { Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, _ => {} } }, _ => {} } }",
            "R-CHG-009",
        ),
        (
            "with-call",
            "fn f() { with { let c: Outer = o } do { match c { Outer::Wrap(md) => { cant fmode(&mut md) }, _ => {} } } }",
            "R-WF-028",
        ),
        (
            "omitted-fi",
            "fn f() { match o { Outer::Wrap(md) => { if md == Mode::B { retag md : Mode::B -> Mode::A } }, _ => {} } }",
            "R-WF-026",
        ),
        (
            "guarded",
            "fn f() { match o { Outer::Hold(e) => { match e { Inner::Val(v) if v > 3 => { v += 1 }, _ => {} } }, _ => {} } }",
            "R-WF-026",
        ),
        (
            "nominal",
            "fn f() { match o { Outer::Wrap(md) => { if md == 1 { out += 1 } fi md == 1 }, _ => {} } }",
            "R-WF-027",
        ),
        (
            "tagged-compare",
            "fn f() { match o { Outer::Hold(e) => { if e == Inner::Zero { out += 1 } fi e == Inner::Zero }, _ => {} } }",
            "R-WF-020",
        ),
        (
            "aliasing",
            "fn g(a: &mut Outer, b: &mut Mode) { skip }\nfn h() { match o { Outer::Wrap(md) => { cant g(&mut o, &mut md) }, _ => {} } }",
            "R-CHG-010",
        ),
    ] {
        let ran = checked(tag, &format!("{head}{body}\nfn main() {{}}\n"));
        assert_eq!(ran.code, Exit::Diagnostics, "{tag}: {ran:?}");
        let report = format!("{}{}", ran.out, ran.err);
        assert!(report.contains(code), "{tag}: {report}");
        assert!(
            !report.contains('$') && !report.contains("__") && !report.contains("payload_"),
            "{tag}: {report}"
        );
    }
    let cyclic = checked(
        "cyclic",
        "edition \"2027\"\nenum Bad { Off, Loop(Bad) }\nfn main() {}\n",
    );
    assert_eq!(cyclic.code, Exit::Diagnostics, "{cyclic:?}");
    assert!(cyclic.err.contains("R-WF-018") || cyclic.out.contains("R-WF-018"));
}
