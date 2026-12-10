#![doc = "Enums carried directly as enum variant payloads and unit-enum operands on payload bindings."]
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Other { X, Y }
enum Inner { Zero, Val(u32), Big(u64) }
enum Outer { Idle, Wrap(Mode), Hold(Inner) }
enum Pair { None, Two(bool, Mode) }
enum Rec { Off, Hold { mode: Mode, inner: Inner } }
enum Top { Off, Nest(Outer) }
struct Moded { mode: Mode, n: u32 }
struct Deep { inner: Moded }
enum Tri { Off, Wrap(Moded), Deep(Deep) }
type M = Mode
type SM = secret Mode
type P = (u32, Mode)
enum Al { Off, X(M), Z(P) }
enum Hid { Off, Wrap(SM) }
const C1: Outer = Outer::Wrap(Mode::B)
const C2: Outer = Outer::Hold(Inner::Val(42))
const C3: Top = Top::Nest(Outer::Hold(Inner::Big(5000000000)))
const fn kind(x: Outer) -> u32 { match x { Outer::Wrap(md) => match md { Mode::A => 1, Mode::B => 2 }, Outer::Hold(e) => match e { Inner::Zero => 3, Inner::Val(v) => v, Inner::Big(b) => 7 }, Outer::Idle => 0 } }
const fn isb(x: Outer) -> bool { if let Outer::Wrap(md) = x { md == Mode::B } else { false } }
const K1: u32 = kind(C1)
const K2: u32 = kind(C2)
const K3: bool = C1 == Outer::Wrap(Mode::B)
const K4: bool = isb(C1)
const assert K1 == 2 && K2 == 42 && K3 && K4 && kind(Outer::Idle) == 0 && !isb(C2)
const assert kind(Outer::Hold(Inner::Big(9))) == 7 && kind(Outer::Hold(Inner::Zero)) == 3 && kind(Outer::Wrap(Mode::A)) == 1
const assert C3 == Top::Nest(Outer::Hold(Inner::Big(5000000000))) && C1 != Outer::Wrap(Mode::A)
o: Outer
os: [Outer; 2]
pr: Pair
rec: Rec
top: Top
tri: Tri
tris: [Tri; 2]
al: Al
hid: Hid
i: u32
out: u32
secret sout: u32
fn rmode(md: &Mode, acc: &mut u32) { match md { Mode::A => { acc += 1 }, Mode::B => { acc += 2 } } }
fn fmode(md: &mut Mode) { retag md : Mode::A -> Mode::B }
fn sinner(e: &mut Inner) { match e { Inner::Val(v) => { v += 1 }, Inner::Big(b) => { b += 1 }, Inner::Zero => {} } }
fn rin(e: &Inner, acc: &mut u32) { match e { Inner::Val(v) => { acc += v }, _ => {} } }
fn two(a: &mut Mode, b: &mut Mode) { retag a : Mode::A -> Mode::B; retag b : Mode::A -> Mode::B }
fn whole(a: &mut Outer, b: &mut Mode) { retag b : Mode::A -> Mode::B }
fn sfm(md: &mut secret Mode) { skip }
";

fn source(body: &str) -> String {
    format!("{HEAD}{body}\n")
}

fn clean(errors: &[Diagnostic], context: &str) {
    for e in errors {
        assert!(
            !e.message.contains('$') && !e.message.contains("__"),
            "{context}\n{e:?}"
        );
    }
}

fn accepts(body: &str) {
    let source = source(body);
    parse_checked(&source).unwrap_or_else(|e| panic!("{body}\n{e:?}"));
}

fn refuses(body: &str, code: Code) {
    let source = source(body);
    let errors = parse_checked(&source).expect_err(body);
    assert!(errors.iter().any(|e| e.code == code), "{body}\n{errors:?}");
    clean(&errors, body);
}

fn main_body(body: &str) -> String {
    format!("fn main() {{ {body} }}")
}

#[test]
fn enum_in_enum_payloads_declarations_and_consts_accept() {
    accepts(
        "fn main() { out += K1; out += K2; if K3 { out += 1 } fi K3; if K4 { out += 1 } fi K4 }",
    );
    for decls in [
        "enum Mode { A, B }\nenum Outer { Idle, Wrap(Mode) }",
        "enum Mode { A, B }\nenum Pair { Two(bool, Mode) }",
        "enum Mode { A, B }\nenum Inner { Zero, Val(u32) }\nenum Rec { Hold { mode: Mode, inner: Inner } }",
        "enum Mode { A, B }\ntype S = secret Mode\nenum Outer { Idle, Wrap(S) }",
        "enum Mode { A, B }\ntype P = (u32, Mode)\nenum Outer { Off, Pair(P) }",
    ] {
        let text = format!("edition \"2027\"\n{decls}\nfn main() {{}}\n");
        parse_checked(&text).unwrap_or_else(|e| panic!("{decls}\n{e:?}"));
    }
}

#[test]
fn enum_in_enum_payloads_cyclic_and_unknown_payloads_refuse() {
    for decls in [
        "enum Bad { Off, Loop(Bad) }",
        "enum Bad { Off, Loop { me: Bad } }",
        "enum Ba { Off, X(Bb) }\nenum Bb { Off, Y(Ba) }",
        "enum Fwd { Off, X(Later) }\nenum Later { A, B }",
        "enum Unk { Off, X(Nope) }",
    ] {
        let text = format!("edition \"2027\"\n{decls}\nfn main() {{}}\n");
        let errors = parse_checked(&text).expect_err(decls);
        assert!(
            errors.iter().any(|e| e.code == Code::UnknownStruct),
            "{decls}\n{errors:?}"
        );
        clean(&errors, decls);
    }
}

#[test]
fn enum_in_enum_payloads_runtime_operations_accept() {
    for body in [
        "match o { Outer::Wrap(md) => { match md { Mode::A => { out += 1 }, Mode::B => { out += 2 } } }, Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, Inner::Big(b) => { b += 1 }, Inner::Zero => {} } }, Outer::Idle => {} }",
        "match os[i] { Outer::Wrap(md) => { match md { Mode::A => { out += 1 }, Mode::B => {} } }, Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, Inner::Big(b) => { b += 1 }, Inner::Zero => {} } }, Outer::Idle => {} }",
        "if let Outer::Hold(e) = o { if let Inner::Val(v) = e { v += 1 } }",
        "if let Outer::Wrap(md) = os[i] { if let Mode::B = md { out += 1 } }",
        "match o { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Val }, Outer::Idle => {} }",
        "match os[i] { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Big }, Outer::Idle => {} }",
        "match o { Outer::Wrap(md) => { cant rmode(&md, &mut out); cant fmode(&mut md) }, Outer::Hold(e) => { cant sinner(&mut e); cant rin(&e, &mut out) }, Outer::Idle => {} }",
        "match os[i] { Outer::Wrap(md) => { cant rmode(&md, &mut out); cant fmode(&mut md) }, Outer::Hold(e) => { cant sinner(&mut e) }, Outer::Idle => {} }",
        "match pr { Pair::Two(b, md) => { match md { Mode::A => { out += 1 }, Mode::B => {} } }, Pair::None => {} }",
        "match rec { Rec::Hold { mode, inner } => { cant fmode(&mut mode); cant sinner(&mut inner) }, Rec::Off => {} }",
        "match top { Top::Nest(x) => { match x { Outer::Hold(e) => { match e { Inner::Big(b) => { b += 1 }, _ => {} } }, Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Idle => {} } }, Top::Off => {} }",
        "match al { Al::X(a) => { retag a : Mode::A -> Mode::B }, Al::Z(p) => { p.0 += 1; if p.1 == Mode::B { p.0 += 1 } fi p.1 == Mode::B }, Al::Off => {} }",
        "match hid { Hid::Wrap(md) => { cant sfm(&mut md) }, Hid::Off => {} }",
        "with { let c: Outer = o } do { match c { Outer::Hold(e) => { match e { Inner::Val(v) => { out += v }, _ => {} } }, Outer::Wrap(md) => { if md == Mode::B { out += 1 } fi md == Mode::B; cant rmode(&md, &mut out) }, _ => {} } }",
        "with { let cs: [Outer; 2] = os } do { match cs[i] { Outer::Wrap(md) => { cant rmode(&md, &mut out) }, _ => {} } }",
    ] {
        accepts(&main_body(body));
    }
    for proc in [
        "fn f(x: &mut Outer) { match x { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Val }, Outer::Idle => {} } }",
        "fn f(xs: &mut [Outer; 2], k: &u32) { match xs[k] { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, Outer::Hold(e) => { cant sinner(&mut e) }, Outer::Idle => {} } }",
        "fn f(x: &mut Outer) { match x { Outer::Wrap(md) => { cant fmode(&mut md) }, Outer::Hold(e) => { cant sinner(&mut e) }, Outer::Idle => {} } }",
        "fn f(x: &Outer, acc: &mut u32) { match x { Outer::Wrap(md) => { if md == Mode::B { acc += 1 } fi md == Mode::B; cant rmode(&md, &mut acc) }, Outer::Hold(e) => { match e { Inner::Val(v) => { acc += v }, _ => {} } }, Outer::Idle => {} } }",
        "fn f(xs: &[Outer; 2], k: &u32, acc: &mut u32) { match xs[k] { Outer::Wrap(md) => { if md == Mode::B { acc += 1 } fi md == Mode::B }, Outer::Hold(e) => { cant rin(&e, &mut acc) }, _ => {} } }",
    ] {
        accepts(&format!("{proc}\nfn main() {{}}"));
    }
}

#[test]
fn enum_in_enum_payloads_unit_operands_and_inferred_with_locals_accept() {
    for body in [
        "match o { Outer::Wrap(md) => { if md == Mode::B { out += 1 } fi md == Mode::B }, _ => {} }",
        "match o { Outer::Wrap(md) => { if md != Mode::A { out += 1 } fi md != Mode::A; if Mode::B == md { out += 1 } fi Mode::B == md }, _ => {} }",
        "match os[i] { Outer::Wrap(md) => { if md == Mode::B { out += 1 } fi md == Mode::B }, _ => {} }",
        "match tri { Tri::Wrap(x) => { if x.mode == Mode::B { x.n += 1 } fi x.mode == Mode::B }, _ => {} }",
        "match tris[i] { Tri::Deep(x) => { if x.inner.mode == Mode::B { x.inner.n += 1 } fi x.inner.mode == Mode::B }, _ => {} }",
        "match tri { Tri::Wrap(x) => { match o { Outer::Wrap(md) => { if x.mode == md { out += 1 } fi x.mode == md }, _ => {} } }, _ => {} }",
        "match rec { Rec::Hold { mode, inner } => { if mode == Mode::B { out += 1 } fi mode == Mode::B }, _ => {} }",
        "match o { Outer::Wrap(md) => { with { let e = md } do { match e { Mode::A => { out += 1 }, Mode::B => {} } } }, _ => {} }",
        "match tri { Tri::Wrap(x) => { with { let e = x.mode } do { match e { Mode::A => { out += 1 }, Mode::B => {} } } }, _ => {} }",
        "match tris[i] { Tri::Deep(x) => { with { let e = x.inner.mode } do { if e == Mode::B { out += 1 } fi e == Mode::B } }, _ => {} }",
    ] {
        accepts(&main_body(body));
    }
    accepts(
        "fn f(t: &Tri, acc: &mut u32) { match t { Tri::Wrap(x) => { if x.mode == Mode::B { acc += 1 } fi x.mode == Mode::B; with { let e = x.mode } do { match e { Mode::A => { acc += 1 }, _ => {} } } }, _ => {} } }\nfn main() {}",
    );
}

#[test]
fn enum_in_enum_payloads_nominal_mismatches_refuse() {
    for body in [
        "match o { Outer::Wrap(md) => { if md == Other::X { out += 1 } fi md == Other::X }, _ => {} }",
        "match tri { Tri::Wrap(x) => { if x.mode == Other::X { out += 1 } fi x.mode == Other::X }, _ => {} }",
        "match o { Outer::Wrap(md) => { if md == 1 { out += 1 } fi md == 1 }, _ => {} }",
        "match tri { Tri::Wrap(x) => { if x.mode == 1 { out += 1 } fi x.mode == 1 }, _ => {} }",
        "match o { Outer::Wrap(md) => { out += md }, _ => {} }",
        "match tri { Tri::Wrap(x) => { out += x.mode }, _ => {} }",
        "match o { Outer::Wrap(md) => { if md < Mode::B { out += 1 } fi md < Mode::B }, _ => {} }",
    ] {
        refuses(&main_body(body), Code::TypeMismatch);
    }
    refuses(
        &main_body(
            "match o { Outer::Hold(e) => { if e == Inner::Zero { out += 1 } fi e == Inner::Zero }, _ => {} }",
        ),
        Code::StructKind,
    );
    refuses(
        &main_body("match o { Outer::Hold(e) => { out += e }, _ => {} }"),
        Code::StructKind,
    );
}

#[test]
fn enum_in_enum_payloads_shared_borrows_refuse_writes() {
    for proc in [
        "fn f(x: &Outer) { match x { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } }",
        "fn f(x: &Outer) { match x { Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, _ => {} } }, _ => {} } }",
        "fn f(x: &Outer) { match x { Outer::Hold(e) => { if let Inner::Val(v) = e { v += 1 } }, _ => {} } }",
        "fn f(x: &Outer) { match x { Outer::Wrap(md) => { cant fmode(&mut md) }, _ => {} } }",
        "fn f(x: &Outer) { match x { Outer::Hold(e) => { cant sinner(&mut e) }, _ => {} } }",
        "fn f(x: &Outer) { match x { Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Val }, _ => {} } }",
        "fn f(xs: &[Outer; 2], k: &u32) { match xs[k] { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } }",
        "fn f(xs: &[Outer; 2], k: &u32) { match xs[k] { Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, _ => {} } }, _ => {} } }",
        "fn f(xs: &[Outer; 2], k: &u32) { match xs[k] { Outer::Wrap(md) => { cant fmode(&mut md) }, _ => {} } }",
        "fn f(xs: &[Outer; 2], k: &u32) { match xs[k] { Outer::Hold(e) => { cant sinner(&mut e) }, _ => {} } }",
    ] {
        refuses(&format!("{proc}\nfn main() {{}}"), Code::BorrowMutation);
    }
}

#[test]
fn enum_in_enum_payloads_with_blocks_refuse_writes() {
    for body in [
        "with { let c: Outer = o } do { match c { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } }",
        "with { let c: Outer = o } do { match c { Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, _ => {} } }, _ => {} } }",
        "with { let c: Outer = o } do { match c { Outer::Wrap(md) => { cant fmode(&mut md) }, _ => {} } }",
        "with { let cs: [Outer; 2] = os } do { match cs[i] { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } }",
        "with { let cs: [Outer; 2] = os } do { match cs[i] { Outer::Hold(e) => { cant sinner(&mut e) }, _ => {} } }",
    ] {
        refuses(&main_body(body), Code::WithUncompute);
    }
}

#[test]
fn enum_in_enum_payloads_if_exit_and_guards_refuse_writes() {
    for body in [
        "match o { Outer::Wrap(md) => { if md == Mode::B { retag md : Mode::B -> Mode::A } }, _ => {} }",
        "match o { Outer::Wrap(md) => { if md == Mode::B { cant fmode(&mut md) } }, _ => {} }",
        "match o { Outer::Wrap(md) if md == Mode::B => { retag md : Mode::B -> Mode::A }, _ => {} }",
        "match o { Outer::Hold(e) => { match e { Inner::Val(v) if v > 3 => { v += 1 }, _ => {} } }, _ => {} }",
        "match os[i] { Outer::Wrap(md) => { if md == Mode::B { retag md : Mode::B -> Mode::A } }, _ => {} }",
    ] {
        refuses(&main_body(body), Code::IfConditionWrite);
    }
}

#[test]
fn enum_in_enum_payloads_aliasing_and_secrecy_hold() {
    for body in [
        "match pr { Pair::Two(b, md) => { cant two(&mut md, &mut md) }, _ => {} }",
        "match o { Outer::Wrap(md) => { cant whole(&mut o, &mut md) }, _ => {} }",
    ] {
        refuses(&main_body(body), Code::BorrowConflict);
    }
    for body in [
        "match hid { Hid::Wrap(md) => { if md == Mode::B { out += 1 } fi md == Mode::B }, _ => {} }",
        "match hid { Hid::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} }",
    ] {
        refuses(&main_body(body), Code::SecretControl);
    }
    for body in [
        "match hid { Hid::Wrap(md) => { cant rmode(&md, &mut out) }, _ => {} }",
        "match hid { Hid::Wrap(md) => { cant fmode(&mut md) }, _ => {} }",
        "match o { Outer::Wrap(md) => { cant sfm(&mut md) }, _ => {} }",
        "match hid { Hid::Wrap(md) => { with { let e = md } do { match e { Mode::A => { out += 1 }, _ => {} } } }, _ => {} }",
    ] {
        refuses(&main_body(body), Code::SecretFlow);
    }
}

#[test]
fn enum_in_enum_payloads_keep_payload_words_out_of_enum_tags() {
    let tags = |body: &str| {
        let source = source(&main_body(body));
        recant_syntax::contracts::parse(&source)
            .unwrap_or_else(|e| panic!("{body}\n{e:?}"))
            .enum_tags()
            .to_vec()
    };
    let plain = tags("skip");
    assert!(!plain.is_empty());
    for body in [
        "match o { Outer::Wrap(md) => { cant fmode(&mut md) }, Outer::Hold(e) => { cant sinner(&mut e) }, _ => {} }",
        "match os[i] { Outer::Hold(e) => { retag e : Inner::Zero -> Inner::Val }, _ => {} }",
        "match top { Top::Nest(x) => { match x { Outer::Wrap(md) => { if md == Mode::B { out += 1 } fi md == Mode::B }, _ => {} } }, _ => {} }",
    ] {
        assert_eq!(tags(body), plain, "{body}");
    }
}

#[test]
fn enum_in_enum_payloads_imported_enum_payloads_accept() {
    let dir = std::env::temp_dir().join(format!("enum-in-enum-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = dir.join("lib.rc");
    std::fs::write(
        &lib,
        "edition \"2027\"\nenum Mode { A, B }\nenum Inner { Zero, Val(u32) }\n",
    )
    .unwrap();
    let main = dir.join("main.rc");
    let text = "edition \"2027\"
import \"lib.rc\" as lib
type LM = lib::Mode
enum Outer { Idle, Wrap(lib::Mode), Hold(lib::Inner), Alias(LM) }
o: Outer
out: u32
fn main() {
  match o { Outer::Wrap(md) => { if md == lib::Mode::B { out += 1 } fi md == lib::Mode::B; retag md : lib::Mode::A -> lib::Mode::B }, Outer::Hold(e) => { match e { lib::Inner::Val(v) => { v += 1 }, lib::Inner::Zero => {} } }, Outer::Alias(a) => { match a { lib::Mode::A => { out += 1 }, lib::Mode::B => {} } }, Outer::Idle => {} }
}
";
    std::fs::write(&main, text).unwrap();
    let parsed = recant_syntax::contracts::parse_file(&main, text);
    std::fs::remove_dir_all(&dir).unwrap();
    parsed.unwrap_or_else(|e| panic!("{e:?}"));
}
