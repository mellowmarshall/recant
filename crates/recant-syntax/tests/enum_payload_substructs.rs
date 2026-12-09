#![doc = "Nested sub-struct arguments of enum record payloads and shared-borrow enforcement on match payloads."]
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
struct Inner { a: u32 }
struct Outer { inner: Inner, x: u32 }
struct Pt { x: u32, y: u32 }
struct Leaf { v: u32 }
struct Mid { b: Leaf, w: u32 }
struct Top { a: Mid }
struct WideInner { x: u64 }
struct WideOuter { inner: WideInner, n: u32 }
struct Sides { left: Inner, right: Inner }
struct Moded { mode: Mode, pair: (u32, u32), inner: Inner }
struct Hidden { inner: secret Inner, n: u32 }
enum Deep { Off, Wrap(Outer) }
enum Nest { Off, Pair(Pt) }
enum Tri { Off, Wrap(Top) }
enum Wide { Off, Wrap(WideOuter) }
enum Twin { Off, Wrap(Sides) }
enum Mixed { Off, Wrap(Moded) }
enum Veiled { Off, Wrap(Hidden) }
type Veil = secret Outer
enum Shade { Off, Wrap(Veil) }
g: Deep
deeps: [Deep; 2]
nest: Nest
tri: Tri
tris: [Tri; 2]
wide: Wide
wides: [Wide; 2]
twin: Twin
mixed: Mixed
veiled: Veiled
shade: Shade
i: u32
out: u32
w: u64
secret sout: u32
fn ri(v: &Inner, o: &mut u32) { o += v.a }
fn bi(v: &mut Inner) { v.a += 1 }
fn sri(v: &secret Inner, o: &mut secret u32) { o += v.a }
fn sbi(v: &mut secret Inner) { v.a += 1 }
fn bp(v: &mut Pt) { v.x += 1 }
fn rd(v: &Pt, o: &mut u32) { o += v.x }
fn rl(v: &Leaf, o: &mut u32) { o += v.v }
fn bl(v: &mut Leaf) { v.v += 1 }
fn bm(v: &mut Mid) { v.w += 1 }
fn ml(a: &mut Mid, b: &mut Leaf) { a.w += 1; b.v += 1 }
fn rw(v: &WideInner, o: &mut u64) { o += v.x }
fn bw(v: &mut WideInner) { v.x += 1 }
fn two(a: &mut Inner, b: &mut Inner) { a.a += 1; b.a += 2 }
fn whole(a: &mut Outer, b: &mut Inner) { a.x += 1; b.a += 2 }
fn deep_word(a: &mut Inner, b: &mut u32) { a.a += 1; b += 2 }
fn rm(e: &Mode, o: &mut u32) { match e { Mode::A => { o += 1 }, Mode::B => {} } }
fn bt(t: &mut (u32, u32)) { t.0 += 1 }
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

fn refuses(body: &str, code: Code) -> Vec<Diagnostic> {
    let source = source(body);
    let errors = parse_checked(&source).expect_err(body);
    assert!(errors.iter().any(|e| e.code == code), "{body}\n{errors:?}");
    clean(&errors, body);
    errors
}

fn main_body(body: &str) -> String {
    format!("fn main() {{ {body} }}")
}

#[test]
fn enum_payload_substructs_direct_and_indexed_calls_accept() {
    for body in [
        "match g { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} }",
        "match g { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} }",
        "if let Deep::Wrap(o) = g { cant bi(&mut o.inner); cant ri(&o.inner, &mut out) }",
        "match deeps[i] { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} }",
        "match deeps[i] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} }",
        "if let Deep::Wrap(o) = deeps[1] { cant bi(&mut o.inner) }",
        "match tri { Tri::Wrap(o) => { cant rl(&o.a.b, &mut out); cant bl(&mut o.a.b); cant bm(&mut o.a) }, Tri::Off => {} }",
        "match tris[i] { Tri::Wrap(o) => { cant bl(&mut o.a.b); cant rl(&o.a.b, &mut out) }, Tri::Off => {} }",
        "match wide { Wide::Wrap(o) => { cant rw(&o.inner, &mut w); cant bw(&mut o.inner) }, Wide::Off => {} }",
        "match wides[i] { Wide::Wrap(o) => { cant bw(&mut o.inner); cant rw(&o.inner, &mut w) }, Wide::Off => {} }",
        "match mixed { Mixed::Wrap(o) => { cant rm(&o.mode, &mut out); cant bt(&mut o.pair); cant bi(&mut o.inner) }, Mixed::Off => {} }",
        "match twin { Twin::Wrap(o) => { cant two(&mut o.left, &mut o.right) }, Twin::Off => {} }",
        "match nest { Nest::Pair(p) => { cant bp(&mut p); cant rd(&p, &mut out) }, Nest::Off => {} }",
    ] {
        accepts(&main_body(body));
    }
}

#[test]
fn enum_payload_substructs_param_backed_calls_accept() {
    for body in [
        "fn f(d: &Deep, o2: &mut u32) { match d { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} } }",
        "fn f(n: &Nest, o2: &mut u32) { match n { Nest::Pair(p) => { cant rd(&p, &mut o2) }, Nest::Off => {} } }",
        "fn f(ds: &[Deep; 2], k: &u32, o2: &mut u32) { match ds[k] { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} } }",
        "fn f(d: &mut Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
        "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
        "fn f(n: &mut Nest) { if let Nest::Pair(p) = n { cant bp(&mut p) } }",
        "fn f(ds: &mut [Deep; 2], k: &u32) { match ds[k] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
        "fn f(t: &mut Tri) { match t { Tri::Wrap(o) => { cant bl(&mut o.a.b) }, Tri::Off => {} } }",
        "fn f(x: &mut Wide, o2: &mut u64) { match x { Wide::Wrap(o) => { cant bw(&mut o.inner); cant rw(&o.inner, &mut o2) }, Wide::Off => {} } }",
        "fn f(x: &mut [Wide; 2], k: &u32) { match x[k] { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }",
        "fn f(x: &mut Twin) { match x { Twin::Wrap(o) => { cant two(&mut o.left, &mut o.right) }, Twin::Off => {} } }",
    ] {
        accepts(&format!("{body}\nfn main() {{}}"));
    }
}

#[test]
fn enum_payload_substructs_shared_borrows_refuse_exclusive_calls() {
    for body in [
        "fn f(n: &Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
        "fn f(n: &Nest) { if let Nest::Pair(p) = n { cant bp(&mut p) } }",
        "fn f(d: &Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
        "fn f(d: &Deep) { if let Deep::Wrap(o) = d { cant bi(&mut o.inner) } }",
        "fn f(ds: &[Deep; 2], k: &u32) { match ds[k] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
        "fn f(t: &Tri) { match t { Tri::Wrap(o) => { cant bl(&mut o.a.b) }, Tri::Off => {} } }",
        "fn f(x: &Wide) { match x { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }",
        "fn f(x: &[Wide; 2], k: &u32) { match x[k] { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }",
    ] {
        let errors = refuses(&format!("{body}\nfn main() {{}}"), Code::BorrowMutation);
        assert!(
            errors.iter().all(|e| e.code == Code::BorrowMutation),
            "{body}\n{errors:?}"
        );
    }
}

#[test]
fn enum_payload_substructs_overlapping_arguments_conflict() {
    for body in [
        "match g { Deep::Wrap(o) => { cant whole(&mut o, &mut o.inner) }, Deep::Off => {} }",
        "match g { Deep::Wrap(o) => { cant deep_word(&mut o.inner, &mut o.inner.a) }, Deep::Off => {} }",
        "match g { Deep::Wrap(o) => { cant two(&mut o.inner, &mut o.inner) }, Deep::Off => {} }",
        "match deeps[i] { Deep::Wrap(o) => { cant whole(&mut o, &mut o.inner) }, Deep::Off => {} }",
        "match tri { Tri::Wrap(o) => { cant ml(&mut o.a, &mut o.a.b) }, Tri::Off => {} }",
        "match tris[i] { Tri::Wrap(o) => { cant ml(&mut o.a, &mut o.a.b) }, Tri::Off => {} }",
        "match twin { Twin::Wrap(o) => { cant two(&mut o.left, &mut o.left) }, Twin::Off => {} }",
    ] {
        refuses(&main_body(body), Code::BorrowConflict);
    }
    accepts(&main_body(
        "match twin { Twin::Wrap(o) => { cant two(&mut o.left, &mut o.right) }, Twin::Off => {} }",
    ));
    refuses(
        "fn f(d: &mut Deep) { match d { Deep::Wrap(o) => { cant whole(&mut o, &mut o.inner) }, Deep::Off => {} } }\nfn main() {}",
        Code::BorrowConflict,
    );
}

#[test]
fn enum_payload_substructs_with_read_only_accepts_and_writes_refuse() {
    for body in [
        "with { let d: Deep = g } do { match d { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} } }",
        "with { let ds: [Deep; 2] = deeps } do { match ds[i] { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} } }",
        "with { let t: Tri = tri } do { match t { Tri::Wrap(o) => { cant rl(&o.a.b, &mut out) }, Tri::Off => {} } }",
        "with { let x: Wide = wide } do { match x { Wide::Wrap(o) => { cant rw(&o.inner, &mut w) }, Wide::Off => {} } }",
    ] {
        accepts(&main_body(body));
    }
    for body in [
        "with { let d: Deep = g } do { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
        "with { let ds: [Deep; 2] = deeps } do { match ds[i] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
        "with { let t: Tri = tri } do { match t { Tri::Wrap(o) => { cant bl(&mut o.a.b) }, Tri::Off => {} } }",
        "with { let x: Wide = wide } do { match x { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }",
    ] {
        refuses(&main_body(body), Code::WithUncompute);
    }
}

#[test]
fn enum_payload_substructs_secret_fields_keep_their_secrecy() {
    accepts(&main_body(
        "match veiled { Veiled::Wrap(o) => { cant sri(&o.inner, &mut sout); cant sbi(&mut o.inner) }, Veiled::Off => {} }",
    ));
    accepts(&main_body(
        "match shade { Shade::Wrap(o) => { cant sri(&o.inner, &mut sout); cant sbi(&mut o.inner) }, Shade::Off => {} }",
    ));
    for body in [
        "match veiled { Veiled::Wrap(o) => { cant ri(&o.inner, &mut out) }, Veiled::Off => {} }",
        "match veiled { Veiled::Wrap(o) => { cant bi(&mut o.inner) }, Veiled::Off => {} }",
        "match shade { Shade::Wrap(o) => { cant bi(&mut o.inner) }, Shade::Off => {} }",
        "match g { Deep::Wrap(o) => { cant sbi(&mut o.inner) }, Deep::Off => {} }",
    ] {
        refuses(&main_body(body), Code::SecretFlow);
    }
    accepts(
        "fn f(d: &mut Shade) { match d { Shade::Wrap(o) => { cant sbi(&mut o.inner) }, Shade::Off => {} } }\nfn main() {}",
    );
    refuses(
        "fn f(d: &mut Shade) { match d { Shade::Wrap(o) => { cant bi(&mut o.inner) }, Shade::Off => {} } }\nfn main() {}",
        Code::SecretFlow,
    );
}

#[test]
fn enum_payload_substructs_diagnostics_hide_internal_names() {
    for body in [
        "match g { Deep::Wrap(o) => { cant ri(&o.missing, &mut out) }, Deep::Off => {} }",
        "match deeps[i] { Deep::Wrap(o) => { cant rl(&o.inner, &mut out) }, Deep::Off => {} }",
        "match g { Deep::Wrap(o) => { cant ri(&o.inner.a, &mut out) }, Deep::Off => {} }",
    ] {
        let source = source(&main_body(body));
        let errors = parse_checked(&source).expect_err(body);
        assert!(
            errors.iter().all(|e| e.code != Code::Syntax),
            "{body}\n{errors:?}"
        );
        clean(&errors, body);
    }
}

#[test]
fn enum_payload_substructs_keep_payload_words_out_of_enum_tags() {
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
        "match mixed { Mixed::Wrap(o) => { cant rm(&o.mode, &mut out); cant bi(&mut o.inner) }, Mixed::Off => {} }",
        "match g { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} }",
        "match tris[i] { Tri::Wrap(o) => { cant bl(&mut o.a.b) }, Tri::Off => {} }",
    ] {
        assert_eq!(tags(body), plain, "{body}");
    }
}
