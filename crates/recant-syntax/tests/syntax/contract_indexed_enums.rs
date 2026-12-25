#![doc = "Indexed unit-enum array elements in contracts, parameter shadowing, and read-only indexed `match` in `with`."]

use recant_ast::ast::BinOp;
use recant_ast::contracts::{Contracted, Term};
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::contracts::{parse, parse_file};
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { mode: Mode }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged, n: u32 }
struct Pt { x: u32, y: u32 }
struct Cell { x: u32, y: u32 }
const M: (Mode, u8) = (Mode::B, 1)
modes: [Mode; 4]
cfgs: [Cfg; 2]
tagged: [Tagged; 4]
pts: [Pt; 2]
cells: [Cell; 4]
a: [u32; 4]
mv: Mode
i: u32
j: u32
out: u32
w64: u64
";

const HELPERS: &str = "fn bump(v: &mut u32) { v += 1 }
fn peek(v: &u32, o: &mut u32) { o += v }
fn inspect(s: &[Tagged; 4], k: &u32, o: &mut u32) { match s[k] { Tagged::On(v) => { o += v }, Tagged::Off => {} } }
fn mutate(s: &mut [Tagged; 4], k: &u32) { match s[k] { Tagged::On(v) => { v += 1 }, Tagged::Off => {} } }
fn read_cell(c: &Cell, o: &mut u32) { o += c.x }
fn write_cell(c: &mut Cell) { c.x += 1 }
";

fn source(proc: &str) -> String {
    format!("{HEAD}{proc}\nfn main() {{}}\n")
}

pub(super) fn read(proc: &str) -> Contracted {
    let source = source(proc);
    parse(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn clause(proc: &str) -> Term {
    read(proc).contracts[0].clauses[0].term.clone()
}

fn var(name: &str) -> Box<Term> {
    Box::new(Term::Var(name.into()))
}

fn lit(word: u32) -> Box<Term> {
    Box::new(Term::Lit(word))
}

fn elem(array: &str, index: Box<Term>) -> Box<Term> {
    Box::new(Term::Elem(array.into(), index))
}

fn old_elem(array: &str, index: Box<Term>) -> Box<Term> {
    Box::new(Term::OldElem(array.into(), index))
}

fn eq(a: Box<Term>, b: Box<Term>) -> Term {
    Term::Bin(BinOp::Eq, a, b)
}

pub(super) fn clean(errors: &[Diagnostic], context: &str) {
    for e in errors {
        assert!(
            !e.message.contains('$') && !e.message.contains("__"),
            "{context}\n{e:?}"
        );
    }
}

pub(super) fn errors(proc: &str) -> Vec<Diagnostic> {
    let source = source(proc);
    let errors = parse(&source).expect_err(&source);
    clean(&errors, &source);
    errors
}

pub(super) fn rejects(proc: &str, code: Code, says: &str) {
    let errors = errors(proc);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(says)),
        "{proc}\n{errors:?}"
    );
}

pub(super) fn body(text: &str) -> String {
    format!("{HEAD}{HELPERS}fn main() {{ {text} }}\n")
}

fn accepted(text: &str) {
    parse_checked(&body(text)).unwrap_or_else(|errors| panic!("{text}: {errors:?}"));
}

pub(super) fn refused(text: &str) -> Vec<Diagnostic> {
    let source = body(text);
    let errors = parse_checked(&source).expect_err(text);
    clean(&errors, text);
    for e in &errors {
        assert!(e.span.start <= e.span.end && e.span.end <= source.len());
    }
    errors
}

pub(super) fn uncompute(text: &str, place: &str) {
    let errors = refused(text);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::WithUncompute && e.message.contains(place)),
        "{text}: {errors:?}"
    );
}

const READS: &str = "Tagged::On(v) => { out += v }, Tagged::Off => {}";

#[test]
fn indexed_enum_contracts_lower_elements_to_tag_arrays() {
    let modes = "modes__tag";
    for (cond, want) in [
        ("modes[i] == Mode::B", eq(elem(modes, var("i")), lit(1))),
        ("Mode::B == modes[i]", eq(lit(1), elem(modes, var("i")))),
        ("modes[0] == Mode::A", eq(elem(modes, lit(0)), lit(0))),
        (
            "modes[i] == modes[j]",
            eq(elem(modes, var("i")), elem(modes, var("j"))),
        ),
        ("modes[i] == M.0", eq(elem(modes, var("i")), lit(1))),
        ("modes[i] == mv", eq(elem(modes, var("i")), var("mv__tag"))),
        (
            "cfgs[i].mode == Mode::B",
            eq(elem("cfgs__mode__tag", var("i")), lit(1)),
        ),
        (
            "cfgs[i].inner.mode == Mode::B",
            eq(elem("cfgs__inner__mode__tag", var("i")), lit(1)),
        ),
    ] {
        let term = clause(&format!("fn f() requires {cond} {{}}"));
        assert_eq!(term, want, "{cond}");
    }
    assert_eq!(
        clause("fn f() requires modes[0] != Mode::A {}"),
        clause("fn f() requires modes[0].tag != 0 {}")
    );
    for (cond, want) in [
        (
            "modes[i] == old(modes[i])",
            eq(elem(modes, var("i")), old_elem(modes, var("i"))),
        ),
        (
            "old(modes[i]) == Mode::B",
            eq(old_elem(modes, var("i")), lit(1)),
        ),
        (
            "cfgs[i].mode == old(cfgs[i].mode)",
            eq(
                elem("cfgs__mode__tag", var("i")),
                old_elem("cfgs__mode__tag", var("i")),
            ),
        ),
        (
            "cfgs[i].inner.mode == old(cfgs[i].inner.mode)",
            eq(
                elem("cfgs__inner__mode__tag", var("i")),
                old_elem("cfgs__inner__mode__tag", var("i")),
            ),
        ),
    ] {
        let term = clause(&format!("fn f() ensures {cond} {{}}"));
        assert_eq!(term, want, "{cond}");
    }
    assert_eq!(
        clause("fn f() ensures modes[i] != old(modes[i]) {}"),
        clause("fn f() ensures modes[i].tag != old(modes[i].tag) {}")
    );
}

#[test]
fn indexed_enum_contracts_read_parameters_locals_and_wide_clauses() {
    let read = read(
        "fn f(ms: &[Mode; 4], k: &u32) requires ms[k] == Mode::B && ms[0] != Mode::A ensures ms[k] == old(ms[k]) {}\nfn g(cs: &[Cfg; 2], k: &u32) requires cs[k].mode == Mode::B && cs[k].inner.mode == M.0 ensures cs[k].mode == old(cs[k].mode) && cs[k].inner.mode == old(cs[k].inner.mode) {}",
    );
    assert_eq!(read.contracts.len(), 2);
    assert_eq!(read.contracts[0].clauses.len(), 2);
    assert_eq!(read.contracts[1].clauses.len(), 2);
    for (wide, narrow) in [
        (
            "w64 == 1 && modes[i] == Mode::B",
            "w64 == 1 && modes[i].tag == 1",
        ),
        (
            "w64 == 1 && cfgs[i].inner.mode != Mode::A",
            "w64 == 1 && cfgs[i].inner.mode.tag != 0",
        ),
        (
            "modes[i] == modes[j] && w64 < 9",
            "modes[i].tag == modes[j].tag && w64 < 9",
        ),
    ] {
        assert_eq!(
            clause(&format!("fn f() requires {wide} {{}}")),
            clause(&format!("fn f() requires {narrow} {{}}")),
            "{wide}"
        );
    }
    assert_eq!(
        clause("fn f() ensures w64 == old(w64) && modes[i] == old(modes[i]) {}"),
        clause("fn f() ensures w64 == old(w64) && modes[i].tag == old(modes[i].tag) {}")
    );
    for invariant in [
        "r[k] == Mode::B",
        "r[k] == modes[k] && r[0] != M.0",
        "c[0].mode == Mode::B || c[0].inner.mode == r[k]",
    ] {
        accepted(&format!(
            "with {{ let r: [Mode; 4] = modes; let c: [Cfg; 2] = cfgs }} do {{ local k: u32 = 0 {{ from k == 0 invariant {invariant} {{ out += 1 }} loop {{ k += 1 }} until k == 3 }} delocal k = 3 }}"
        ));
    }
}

#[test]
fn indexed_enum_contracts_read_imported_enum_arrays() {
    let dir = std::env::temp_dir().join(format!("recant-indexed-enums-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.rc"),
        "edition \"2027\"\nenum Mode { A, B }\nstruct Cfg { mode: Mode, n: u32 }\n",
    )
    .unwrap();
    let root = dir.join("main.rc");
    let head = "edition \"2027\"\nimport \"lib.rc\" as lib\nenum Mode { A, B }\nlib_modes: [lib::Mode; 4]\nlib_cfgs: [lib::Cfg; 2]\ni: u32\n";
    let check = |clause: &str| {
        let text = format!("{head}fn main() {clause} {{}}\n");
        std::fs::write(&root, &text).unwrap();
        parse_file(&root, &text)
    };
    for clause in [
        "requires lib_modes[i] == lib::Mode::B",
        "requires lib_cfgs[i].mode == lib::Mode::B && lib_modes[0] != lib::Mode::A",
        "ensures lib_modes[i] == old(lib_modes[i]) && lib_cfgs[i].mode == old(lib_cfgs[i].mode)",
    ] {
        check(clause).unwrap_or_else(|e| panic!("{clause}: {e:?}"));
    }
    for clause in [
        "requires lib_modes[i] == Mode::B",
        "requires lib_cfgs[i].mode == Mode::B",
        "ensures old(lib_modes[i]) == Mode::A",
    ] {
        let errors = check(clause).expect_err(clause);
        clean(&errors, clause);
        assert!(
            errors.iter().any(|e| e.code == Code::TypeMismatch
                && e.message
                    .contains("cannot compare enum `lib::Mode` with enum `Mode`")),
            "{clause}: {errors:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn read_only_indexed_match_stands_in_a_with_body() {
    for text in [
        format!("with {{ let s: [Tagged; 4] = tagged }} do {{ match s[i] {{ {READS} }} }}"),
        "with { let s: [Tagged; 4] = tagged } do { if let Tagged::On(v) = s[i] { out += v } }"
            .to_string(),
        format!("with {{ let s: [Tagged; 4] = tagged; let k = i }} do {{ match s[k] {{ {READS} }} }}"),
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { cant peek(&v, &mut out) }, Tagged::Off => {} } }"
            .to_string(),
        format!("with {{ let s: [Tagged; 4] = tagged }} do {{ match s[i] {{ {READS} }}; i += 1 }}"),
        format!("with {{ let s: [Tagged; 4] = tagged }} do {{ for k in 0..4 {{ match s[k] {{ {READS} }} }} }}"),
        format!("with {{ let s: [Tagged; 4] = tagged }} do {{ match s[i] {{ {READS} }}; if let Tagged::On(u) = s[j] {{ out ^= u }} }}"),
        "with { let s: [Tagged; 4] = tagged } do { cant inspect(&s, &i, &mut out) }".to_string(),
        "with { let s: [Tagged; 4] = tagged } do { cant inspect(&s, &i, &mut out); recant inspect(&s, &j, &mut out) }"
            .to_string(),
        "with { let s: [Cell; 4] = cells } do { cant read_cell(&s[i], &mut out) }".to_string(),
    ] {
        accepted(&text);
    }
}

#[test]
fn struct_payload_calls_and_shared_xor_zero_are_checked_soundly() {
    let base = "edition \"2027\"
struct P { x: u32, y: u32 }
struct W { x: u64 }
enum Tagged { Off, On(u32) }
enum Nest { Off, Pair(P) }
enum NestW { Off, Wide(W) }
tagged: [Tagged; 4]
nests: [Nest; 2]
nestsw: [NestW; 2]
i: u32
out: u32
w64: u64
fn bp(c: &mut P) { c.x += 1 }
fn rd(c: &P, o: &mut u32) { o += c.x }
fn bw(c: &mut W) { c.x += 1 }
fn rw(c: &W, o: &mut u64) { o += c.x }
";
    for ok in [
        "fn main() { with { let s: [Nest; 2] = nests } do { match s[i] { Nest::Pair(p) => { call rd(&p, &mut out) }, Nest::Off => {} } } }",
        "fn main() { with { let s: [NestW; 2] = nestsw } do { match s[i] { NestW::Wide(w) => { call rw(&w, &mut w64) }, NestW::Off => {} } } }",
        "fn f(s: &[Nest; 2], k: &u32, o: &mut u32) { match s[k] { Nest::Pair(p) => { call rd(&p, o) }, Nest::Off => {} } }\nfn main() {}",
    ] {
        let src = format!("{base}{ok}\n");
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    }
    for (bad, code, says) in [
        (
            "fn main() { with { let s: [Nest; 2] = nests } do { match s[i] { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} } } }",
            Code::WithUncompute,
            "local `s.p0`",
        ),
        (
            "fn main() { with { let s: [Nest; 2] = nests } do { if let Nest::Pair(p) = s[i] { call bp(&mut p) } } }",
            Code::WithUncompute,
            "local `s.p0`",
        ),
        (
            "fn main() { with { let s: [NestW; 2] = nestsw } do { match s[i] { NestW::Wide(w) => { call bw(&mut w) }, NestW::Off => {} } } }",
            Code::WithUncompute,
            "local `s.p0`",
        ),
        (
            "fn main() { with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { v ^= 0 }, Tagged::Off => {} } } }",
            Code::WithUncompute,
            "local `s.p0`",
        ),
        (
            "fn f(s: &[Tagged; 4], k: &u32) { match s[k] { Tagged::On(v) => { v ^= 0 }, Tagged::Off => {} } }\nfn main() {}",
            Code::BorrowMutation,
            "shared array borrow",
        ),
        (
            "fn f(s: &[Nest; 2], k: &u32) { match s[k] { Nest::Pair(p) => { call bp(&mut p) }, Nest::Off => {} } }\nfn main() {}",
            Code::BorrowMutation,
            "shared array borrow",
        ),
    ] {
        let src = format!("{base}{bad}\n");
        let errs = parse_checked(&src).expect_err(&src);
        clean(&errs, &src);
        let hit = errs
            .iter()
            .find(|e| e.code == code && e.message.contains(says))
            .unwrap_or_else(|| panic!("{bad}\n{errs:?}"));
        if code == Code::WithUncompute {
            let with_pos = src.find("with {").unwrap();
            assert!(
                hit.span.start > with_pos,
                "expected span inside with body, got {:?} (with at {with_pos}): {hit:?}",
                hit.span
            );
        }
    }
}
