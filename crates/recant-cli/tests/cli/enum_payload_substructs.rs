use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;

const DECLS: &str = "edition \"2027\"
struct Inner { a: u32 }
struct Outer { inner: Inner, x: u32 }
struct WideInner { x: u64 }
struct WideOuter { inner: WideInner, n: u32 }
struct Pt { x: u32, y: u32 }
struct Sides { left: Inner, right: Inner }
enum Deep { Off, Wrap(Outer) }
enum Wide { Off, Wrap(WideOuter) }
enum Nest { Off, Pair(Pt) }
enum Twin { Off, Wrap(Sides) }
g: Deep
deeps: [Deep; 2]
wide: Wide
wides: [Wide; 2]
nest: Nest
i: u32
out: u32
w: u64
fn ri(v: &Inner, o: &mut u32) { o += v.a }
fn bi(v: &mut Inner) { v.a += 1 }
fn rw(v: &WideInner, o: &mut u64) { o += v.x }
fn bw(v: &mut WideInner) { v.x += 1 }
fn bp(v: &mut Pt) { v.x += v.y }
fn rd(v: &Pt, o: &mut u32) { o += v.x }
fn whole(a: &mut Outer, b: &mut Inner) { a.x += 1; b.a += 2 }
fn two(a: &mut Inner, b: &mut Inner) { a.a += 1; b.a += 2 }
";

const BODY: &str = "fn pd(d: &mut Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }
fn pr(ds: &[Deep; 2], k: &u32, o2: &mut u32) { match ds[k] { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} } }
fn pw(ws: &mut [Wide; 2], k: &u32) { match ws[k] { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }
fn pn(n: &mut Nest) { if let Nest::Pair(p) = n { cant bp(&mut p) } }
fn main() {
  match g { Deep::Wrap(o) => { cant bi(&mut o.inner); cant ri(&o.inner, &mut out) }, Deep::Off => {} }
  match deeps[i] { Deep::Wrap(o) => { cant bi(&mut o.inner); cant ri(&o.inner, &mut out) }, Deep::Off => {} }
  match wide { Wide::Wrap(o) => { cant bw(&mut o.inner); cant rw(&o.inner, &mut w) }, Wide::Off => {} }
  match wides[i] { Wide::Wrap(o) => { cant bw(&mut o.inner); cant rw(&o.inner, &mut w) }, Wide::Off => {} }
  cant pd(&mut g)
  cant pr(&deeps, &i, &mut out)
  cant pw(&mut wides, &i)
  cant pn(&mut nest)
}
";

const VECTORS: [(&str, &str); 2] = [
    (
        "1,10,5,1,100,0,9,1,4,3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,20,0,7,0,1,0,4294967294,0,0,0,3",
        "1,12,5,1,101,0,9,1,7,3,1,53,100,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,21,0,7,0,1,0,0,0,1,0,3",
    ),
    (
        "1,10,5,1,4294967295,0,9,1,4,3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,20,0,7,0,1,0,4294967294,0,0,0,3",
        "1,12,5,1,0,1,9,1,7,3,1,53,4294967295,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,21,0,7,0,1,0,0,0,1,0,3",
    ),
];

const PINS: [&str; 8] = [
    "i=1",
    "g.tag=1",
    "wide.tag=1",
    "nest.tag=1",
    "deeps[0].tag=1",
    "deeps[1].tag=1",
    "wides[0].tag=0",
    "wides[1].tag=1",
];

fn shown(store: &str) -> String {
    format!("[{}]", store.replace(',', ", "))
}

fn showcase() -> Temp {
    let runs: String = VECTORS
        .iter()
        .map(|(start, end)| {
            format!(
                "// run: {} -> {} with fuel 4096 with budget 4096\n",
                shown(start),
                shown(end)
            )
        })
        .collect();
    Temp::with(
        "enum-payload-substructs.rc",
        &format!("{DECLS}{BODY}{runs}"),
    )
}

fn checked(tag: &str, body: &str) -> Ran {
    let file = Temp::with(
        &format!("enum-payload-substructs-{tag}.rc"),
        &format!("{DECLS}{body}\n"),
    );
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn enum_payload_substructs_check_test_and_fuzz_pass_on_every_engine() {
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
        assert!(tested.out.contains("2/2 vectors"), "{args:?}: {tested:?}");
    }
    for opt in [false, true] {
        let mut args = vec!["fuzz", path];
        for pin in PINS {
            args.extend(["--set", pin]);
        }
        args.extend(opt.then_some("--opt"));
        let fuzzed = recant(&args);
        assert_eq!(fuzzed.code, Exit::Ok, "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.starts_with("PASS "), "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.contains("checked=256"), "{opt}: {fuzzed:?}");
    }
}

#[test]
fn enum_payload_substructs_round_trip_forward_and_backward() {
    let file = showcase();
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
}

#[test]
fn enum_payload_substructs_check_reports_clean_rejections() {
    for (tag, body, code) in [
        (
            "shared-root",
            "fn f(n: &Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }\nfn main() {}",
            "R-CHG-009",
        ),
        (
            "shared-if-let",
            "fn f(n: &Nest) { if let Nest::Pair(p) = n { cant bp(&mut p) } }\nfn main() {}",
            "R-CHG-009",
        ),
        (
            "shared-sub",
            "fn f(d: &Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }\nfn main() {}",
            "R-CHG-009",
        ),
        (
            "shared-indexed",
            "fn f(ds: &[Deep; 2], k: &u32) { match ds[k] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }\nfn main() {}",
            "R-CHG-009",
        ),
        (
            "shared-wide",
            "fn f(x: &Wide) { match x { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }\nfn main() {}",
            "R-CHG-009",
        ),
        (
            "with-direct",
            "fn main() { with { let d: Deep = g } do { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } } }",
            "R-WF-028",
        ),
        (
            "with-indexed",
            "fn main() { with { let ds: [Deep; 2] = deeps } do { match ds[i] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } } }",
            "R-WF-028",
        ),
        (
            "alias-whole",
            "fn main() { match g { Deep::Wrap(o) => { cant whole(&mut o, &mut o.inner) }, Deep::Off => {} } }",
            "R-CHG-010",
        ),
        (
            "alias-indexed",
            "fn main() { match deeps[i] { Deep::Wrap(o) => { cant two(&mut o.inner, &mut o.inner) }, Deep::Off => {} } }",
            "R-CHG-010",
        ),
    ] {
        let ran = checked(tag, body);
        assert_eq!(ran.code, Exit::Diagnostics, "{tag}: {ran:?}");
        let report = format!("{}{}", ran.out, ran.err);
        assert!(report.contains(code), "{tag}: {report}");
        assert!(
            !report.contains('$') && !report.contains("__") && !report.contains("payload_"),
            "{tag}: {report}"
        );
    }
    for (tag, body) in [
        (
            "read-only",
            "fn f(n: &Nest, d: &Deep, ds: &[Deep; 2], k: &u32, o2: &mut u32) { match n { Nest::Pair(p) => { cant rd(&p, &mut o2) }, Nest::Off => {} }; match d { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} }; match ds[k] { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} } }\nfn main() { cant f(&nest, &g, &deeps, &i, &mut out) }",
        ),
        (
            "with-read",
            "fn main() { with { let d: Deep = g } do { match d { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} } }; with { let ds: [Deep; 2] = deeps } do { match ds[i] { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} } } }",
        ),
        (
            "siblings",
            "fn f(t: &mut Twin) { match t { Twin::Wrap(o) => { cant two(&mut o.left, &mut o.right) }, Twin::Off => {} } }\nfn main() {}",
        ),
    ] {
        let ran = checked(tag, body);
        assert_eq!(ran.code, Exit::Ok, "{tag}: {ran:?}");
    }
}
