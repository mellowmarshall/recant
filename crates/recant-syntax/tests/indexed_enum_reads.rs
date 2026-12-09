#![doc = "Indexed unit-enum reads and indexed record-array field projections."]

use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { w: u64, s: i64, ok: bool, mode: Mode }
struct Twin { w: u64, s: i64, ok: bool, mode: Mode }
struct Cfg { mode: Mode, tagged: Tagged, inner: Inner, n: u32 }
x: u32
i: u32
si: secret u32
sout: secret u32
big: u64
modes: [Mode; 4]
smodes: secret [Mode; 4]
tagged: [Tagged; 4]
stagged: secret [Tagged; 4]
cfgs: [Cfg; 4]
scfgs: secret [Cfg; 4]
fn pick(ms: &[Mode; 4], cs: &[Cfg; 4], k: u32, out: &mut u32) {
  if ms[k] == Mode::B { out += 1 }
  if cs[k].mode == Mode::B { out += 2 }
  with { let e = ms[k]; let d: Mode = cs[k].inner.mode; let n: Inner = cs[k].inner } do {
    if e == Mode::B && d == Mode::B && n.ok { out += 4 }
  }
}
";

fn program(body: &str) -> String {
    format!("{HEAD}fn main() {{ {body} }}\n")
}

fn refused(body: &str, code: Code) -> Vec<String> {
    let source = program(body);
    let errors = parse_checked(&source).expect_err(body);
    assert!(errors.iter().any(|d| d.code == code), "{body}: {errors:?}");
    for error in &errors {
        assert!(error.span.start <= error.span.end && error.span.end <= source.len());
        assert!(!error.message.contains('$'), "{body}: {errors:?}");
        assert!(!error.message.contains("__"), "{body}: {errors:?}");
    }
    errors.into_iter().map(|d| d.message).collect()
}

fn names(cases: &[(&str, Code, &str)]) {
    for (body, code, text) in cases {
        let messages = refused(body, *code);
        assert!(
            messages.iter().any(|m| m.contains(text)),
            "{body}: {messages:?}"
        );
    }
}

#[test]
fn indexed_unit_enums_compare_and_bind() {
    for body in [
        "if modes[i] == Mode::B { x += 1 }",
        "if modes[1] != Mode::A { x += 1 }",
        "if Mode::B == modes[i] { x += 1 }",
        "if modes[i] == modes[0] { x += 1 }",
        "if cfgs[i].mode == Mode::B { x += 1 }",
        "if cfgs[i].inner.mode == Mode::B { x += 1 }",
        "if modes[i] == cfgs[i].mode && cfgs[i].n == 1 { x += 1 }",
        "with { let e = modes[i] } do { if e == Mode::B { x += 1 } }",
        "with { let e = cfgs[i].mode } do { if e == Mode::B { x += 1 } }",
        "with { let e = cfgs[i].inner.mode } do { if e == Mode::B { x += 1 } }",
        "with { let r: [Mode; 4] = modes } do { if r[1] == Mode::B { x += 1 } }",
        "with { let r: [Mode; 4] = modes } do { with { let e = r[i] } do { if e == Mode::B { x += 1 } } }",
        "with { let r: [Cfg; 4] = cfgs } do { if r[i].mode == Mode::B { x += 1 } }",
        "with { let e: secret Mode = smodes[i] } do { sout ^= e.tag }",
        "cant pick(&modes, &cfgs, i, &mut x)",
    ] {
        parse_checked(&program(body)).unwrap_or_else(|errors| panic!("{body}: {errors:?}"));
    }
}

#[test]
fn indexed_field_projections_initialize_typed_locals() {
    for body in [
        "with { let e: Mode = cfgs[i].mode } do { if e == Mode::B { x += 1 } }",
        "with { let e: secret Mode = scfgs[i].mode } do { sout ^= e.tag }",
        "with { let e: secret Mode = cfgs[i].mode } do { sout ^= e.tag }",
        "with { let inner: Inner = cfgs[i].inner } do { big += inner.w; if inner.ok { x += 1 }; if inner.mode == Mode::B { x += 2 } }",
        "with { let inner: secret Inner = scfgs[i].inner } do { sout += 1 }",
        "with { let deep: Mode = cfgs[i].inner.mode } do { if deep == Mode::B { x += 1 } }",
        "with { let t: Tagged = cfgs[i].tagged } do { if let Tagged::On(v) = t { x += v } }",
        "local t: Tagged = cfgs[i].tagged { if let Tagged::On(v) = t { x += v } } delocal t = cfgs[i].tagged",
        "local e: Mode = cfgs[1].mode { if e == Mode::B { x += 1 } } delocal e = cfgs[1].mode",
        "with { let r: [Cfg; 4] = cfgs } do { with { let e: Mode = r[i].mode; let n: Inner = r[i].inner } do { if e == Mode::B { big += n.w } } }",
    ] {
        parse_checked(&program(body)).unwrap_or_else(|errors| panic!("{body}: {errors:?}"));
    }
}

#[test]
fn indexed_enums_keep_their_nominal_identity() {
    for body in [
        "if modes[i] == Other::X { x += 1 }",
        "if modes[i] == 1 { x += 1 }",
        "if 1 == modes[i] { x += 1 }",
        "x += modes[i] + 1",
        "x += modes[i]",
        "x += cfgs[i].mode",
        "if modes[i] < Mode::B { x += 1 }",
        "if cfgs[i].mode == Other::X { x += 1 }",
        "if cfgs[i].inner.mode == x { x += 1 }",
        "with { let r: [Mode; 4] = modes } do { if r[1] == Other::Y { x += 1 } }",
        "with { let e = modes[i] } do { if e == Other::X { x += 1 } }",
        "with { let e: Other = cfgs[i].mode } do { x += 1 }",
        "with { let e: Mode = cfgs[i].tagged } do { x += 1 }",
        "with { let e: Tagged = cfgs[i].mode } do { x += 1 }",
        "with { let e: Mode = cfgs[i].n } do { x += 1 }",
        "with { let e: Mode = cfgs[i].mode.tag } do { x += 1 }",
        "with { let e: Mode = cfgs[i].absent } do { x += 1 }",
        "with { let e: Inner = cfgs[i].mode } do { x += 1 }",
        "with { let e: Twin = cfgs[i].inner } do { x += 1 }",
        "with { let e: Cfg = cfgs[i].inner } do { x += 1 }",
        "local e: Other = cfgs[i].mode { x += 1 } delocal e = cfgs[i].mode",
    ] {
        refused(body, Code::TypeMismatch);
    }
}

#[test]
fn payload_enums_are_not_scalar_operands() {
    for body in [
        "if tagged[i] == Tagged::Off { x += 1 }",
        "if cfgs[i].tagged == Tagged::Off { x += 1 }",
        "with { let e = tagged[i] } do { x += 1 }",
        "with { let e = cfgs[i].tagged } do { x += 1 }",
        "if cfgs[i] == Mode::B { x += 1 }",
        "if cfgs[i].inner == Mode::B { x += 1 }",
        "x += tagged[i]",
    ] {
        let messages = refused(body, Code::ArrayKind);
        assert_eq!(messages.len(), 1, "{body}: {messages:?}");
    }
}

#[test]
fn secret_indexed_reads_name_the_source() {
    names(&[
        (
            "if modes[si] == Mode::B { x += 1 }",
            Code::SecretAddress,
            "reads secret `si`",
        ),
        (
            "if cfgs[si].mode == Mode::B { x += 1 }",
            Code::SecretAddress,
            "reads secret `si`",
        ),
        (
            "with { let e = modes[si] } do { x += 1 }",
            Code::SecretAddress,
            "reads secret `si`",
        ),
        (
            "with { let e: Mode = cfgs[si].mode } do { x += 1 }",
            Code::SecretAddress,
            "reads secret `si`",
        ),
        (
            "with { let n: Inner = cfgs[si].inner } do { x += 1 }",
            Code::SecretAddress,
            "reads secret `si`",
        ),
        (
            "if smodes[i] == Mode::B { x += 1 }",
            Code::SecretControl,
            "reads secret `smodes`",
        ),
        (
            "if Mode::B != smodes[1] { x += 1 }",
            Code::SecretControl,
            "reads secret `smodes`",
        ),
        (
            "if scfgs[i].mode == Mode::B { x += 1 }",
            Code::SecretControl,
            "reads secret `scfgs.mode`",
        ),
        (
            "if scfgs[i].inner.mode == Mode::B { x += 1 }",
            Code::SecretControl,
            "reads secret `scfgs.inner.mode`",
        ),
        (
            "with { let r: secret [Mode; 4] = modes } do { if r[i] == Mode::B { x += 1 } }",
            Code::SecretControl,
            "reads secret `r`",
        ),
        (
            "with { let e = smodes[i] } do { x += 1 }",
            Code::SecretFlow,
            "public `e` from secret `smodes`",
        ),
        (
            "with { let e = scfgs[i].mode } do { x += 1 }",
            Code::SecretFlow,
            "public `e` from secret `scfgs.mode`",
        ),
        (
            "with { let e: Mode = scfgs[i].mode } do { x += 1 }",
            Code::SecretFlow,
            "public `e` from secret `scfgs.mode.tag`",
        ),
        (
            "with { let n: Inner = scfgs[i].inner } do { x += 1 }",
            Code::SecretFlow,
            "public `n.w` from secret `scfgs.inner.w`",
        ),
        (
            "with { let t: Tagged = scfgs[i].tagged } do { x += 1 }",
            Code::SecretFlow,
            "public `t.p0` from secret `scfgs.tagged.p0`",
        ),
        (
            "with { let e: secret Mode = scfgs[i].mode } do { if e == Mode::B { x += 1 } }",
            Code::SecretControl,
            "reads secret `e`",
        ),
    ]);
}

#[test]
fn secret_indexed_matches_name_the_source() {
    names(&[
        (
            "match smodes[i] { Mode::A => {}, Mode::B => { sout += 1 } }",
            Code::SecretControl,
            "the tag of this match reads secret `smodes.tag`",
        ),
        (
            "match stagged[i] { Tagged::Off => {}, Tagged::On(v) => { sout += v } }",
            Code::SecretControl,
            "the tag of this match reads secret `stagged.tag`",
        ),
        (
            "if let Tagged::On(v) = stagged[i] { sout += v }",
            Code::SecretControl,
            "the tag of this match reads secret `stagged.tag`",
        ),
        (
            "if let Mode::B = smodes[1] { sout += 1 }",
            Code::SecretControl,
            "the tag of this match reads secret `smodes.tag`",
        ),
        (
            "match scfgs[i].tagged { Tagged::Off => {}, Tagged::On(v) => { sout += v } }",
            Code::SecretControl,
            "the tag of this match reads secret `scfgs.tagged.tag`",
        ),
    ]);
    parse_checked(&program(
        "match cfgs[i].tagged { Tagged::Off => {}, Tagged::On(v) => { x += v } }",
    ))
    .unwrap();
}

#[test]
fn bodies_keep_indexed_setups_restorable() {
    for (body, text) in [
        (
            "with { let e = modes[i] } do { modes[0].tag += 1 }",
            "writes `modes.tag`, which its setup reads",
        ),
        (
            "with { let e = modes[i] } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "with { let e = modes[i] } do { e.tag += 1 }",
            "writes local `e.tag`, which its setup writes",
        ),
        (
            "with { let e = cfgs[i].mode } do { cfgs[0].mode.tag += 1 }",
            "writes `cfgs.mode.tag`, which its setup reads",
        ),
        (
            "with { let e = cfgs[i].mode } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "with { let e: Mode = cfgs[i].mode } do { cfgs[0].mode.tag += 1 }",
            "writes `cfgs.mode.tag`, which its setup reads",
        ),
        (
            "with { let e: Mode = cfgs[i].mode } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "with { let e: Mode = cfgs[i].mode } do { e.tag += 1 }",
            "writes local `e.tag`, which its setup writes",
        ),
        (
            "with { let n: Inner = cfgs[i].inner } do { cfgs[1].inner.w += 1 }",
            "writes `cfgs.inner.w`, which its setup reads",
        ),
        (
            "with { let n: Inner = cfgs[i].inner } do { n.ok ^= 1 }",
            "writes local `n.ok`, which its setup writes",
        ),
        (
            "with { let t: Tagged = cfgs[i].tagged } do { cfgs[2].tagged.tag += 1 }",
            "writes `cfgs.tagged.tag`, which its setup reads",
        ),
    ] {
        let messages = refused(body, Code::WithUncompute);
        assert_eq!(messages.len(), 1, "{body}: {messages:?}");
        assert!(messages[0].contains(text), "{body}: {messages:?}");
    }
    for body in [
        "if modes[i] == Mode::B { modes[0].tag += 1 }",
        "if modes[i] == Mode::B { i += 1 }",
        "if cfgs[i].mode == Mode::B { cfgs[1].mode.tag += 1 }",
    ] {
        refused(body, Code::IfConditionWrite);
    }
}
