#![doc = "Enum payload instances in omitted `fi`, arm guards, `for` bounds and imported checks (#1605)."]
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::{parse_checked, parse_file_checked};
use std::path::PathBuf;

const HEAD: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
struct Inner { a: u32 }
struct Outer { inner: Inner, x: u32 }
struct WideInner { x: u64 }
struct WideI { x: i64 }
enum Nest { Off, Pair(Pt) }
enum Deep { Off, Wrap(Outer) }
enum Wide { Off, Wrap(WideInner) }
enum WideS { Off, Wrap(WideI) }
enum Tagged { Off, On(u32) }
nest: Nest
nests: [Nest; 2]
deeps: [Deep; 2]
wides: [Wide; 2]
ts: [Tagged; 2]
i: u32
out: u32
gw: u64
scratch: u64
fn bp(v: &mut Pt) { v.x += 1 }
fn tw(v: &mut Pt) { cant bp(&mut v) }
fn rd(v: &Pt, o: &mut u32) { o += v.x }
fn bi(v: &mut Inner) { v.a += 1 }
fn ri(v: &Inner, o: &mut u32) { o += v.a }
fn bw(v: &mut WideInner) { v.x += 1 }
fn rw(v: &WideInner, o: &mut u64) { o += v.x }
fn bsi(v: &mut WideI) { v.x += 1 }
";

const LIB: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
struct Inner { a: u32 }
struct Outer { inner: Inner, x: u32 }
struct WideInner { x: u64 }
enum Nest { Off, Pair(Pt) }
enum Deep { Off, Wrap(Outer) }
enum Wide { Off, Wrap(WideInner) }
fn bp(v: &mut Pt) { v.x += v.y }
fn tw(v: &mut Pt) { cant bp(&mut v) }
fn rd(v: &Pt, o: &mut u32) { o += v.x }
fn bi(v: &mut Inner) { v.a += 1 }
fn bw(v: &mut WideInner) { v.x += 1 }
";

const ROOT: &str = "edition \"2027\"
import \"lib.rc\"
import \"mod.rc\"
na: Nest
nb: Nest
ns: [Nest; 2]
da: Deep
wa: Wide
k: u32
out: u32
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

fn refuses(text: &str, code: Code) -> Vec<Diagnostic> {
    let errors = parse_checked(text).expect_err(text);
    assert!(errors.iter().any(|e| e.code == code), "{text}\n{errors:?}");
    clean(&errors, text);
    errors
}

fn message(text: &str, code: Code) -> String {
    refuses(text, code)
        .into_iter()
        .find(|e| e.code == code)
        .unwrap()
        .message
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!(
            "recant-if-exit-payloads-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn imported(tag: &str, module: &str, main: &str) -> Result<(), Vec<Diagnostic>> {
    let dir = Dir::new(tag);
    dir.write("lib.rc", LIB);
    dir.write(
        "mod.rc",
        &format!("edition \"2027\"\nimport \"lib.rc\"\n{module}\n"),
    );
    let text = format!("{ROOT}{main}\n");
    let root = dir.write("main.rc", &text);
    parse_file_checked(&root, &text).map(|_| ())
}

#[test]
fn if_exit_payloads_refuse_mutating_payload_calls_in_conditions() {
    for (body, code) in [
        (
            "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
            Code::IfConditionWrite,
        ),
        (
            "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant tw(&mut p) } }, Nest::Off => {} } }",
            Code::IfConditionWrite,
        ),
        (
            "fn main() { match nests[i] { Nest::Pair(p) if p.x == 1 => { cant tw(&mut p) }, Nest::Pair(p) => {}, Nest::Off => {} } }",
            Code::IfConditionWrite,
        ),
        (
            "fn main() { match nests[i] { Nest::Pair(p) => { for j in 0..p.x { cant bp(&mut p) } }, Nest::Off => {} } }",
            Code::ForBounds,
        ),
        (
            "fn main() { match nest { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
            Code::IfConditionWrite,
        ),
        (
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }\nfn main() {}",
            Code::IfConditionWrite,
        ),
        (
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { if p.x == 1 { cant tw(&mut p) } }, Nest::Off => {} } }\nfn main() {}",
            Code::IfConditionWrite,
        ),
        (
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) if p.x == 1 => { cant bp(&mut p) }, Nest::Pair(p) => {}, Nest::Off => {} } }\nfn main() {}",
            Code::IfConditionWrite,
        ),
        (
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { for j in 0..p.x { cant tw(&mut p) } }, Nest::Off => {} } }\nfn main() {}",
            Code::ForBounds,
        ),
        (
            "fn main() { match deeps[i] { Deep::Wrap(o) => { if o.inner.a == 1 { cant bi(&mut o.inner) } }, Deep::Off => {} } }",
            Code::IfConditionWrite,
        ),
        (
            "fn f(d: &mut Deep) { match d { Deep::Wrap(o) => { if o.inner.a == 1 { cant bi(&mut o.inner) } }, Deep::Off => {} } }\nfn main() {}",
            Code::IfConditionWrite,
        ),
        (
            "fn main() { match wides[i] { Wide::Wrap(w) => { if w.x == 1 { cant bw(&mut w) } }, Wide::Off => {} } }",
            Code::IfConditionWrite,
        ),
        (
            "fn f(x: &mut Wide) { match x { Wide::Wrap(w) => { if w.x == 1 { cant bw(&mut w) } }, Wide::Off => {} } }\nfn main() {}",
            Code::IfConditionWrite,
        ),
        (
            "fn f(x: &mut WideS) { match x { WideS::Wrap(w) => { if w.x == 1 { cant bsi(&mut w) } }, WideS::Off => {} } }\nfn main() {}",
            Code::IfConditionWrite,
        ),
        (
            "fn main() { match nests[i] { Nest::Pair(p) => { with { out += 1 } do { if p.x == 1 { cant bp(&mut p) } } }, Nest::Off => {} } }",
            Code::IfConditionWrite,
        ),
    ] {
        refuses(&source(body), code);
    }
}

#[test]
fn if_exit_payloads_accept_read_only_payload_calls() {
    for body in [
        "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant rd(&p, &mut out) } }, Nest::Off => {} } }",
        "fn main() { match nests[i] { Nest::Pair(p) if p.x == 1 => { cant rd(&p, &mut out) }, Nest::Pair(p) => {}, Nest::Off => {} } }",
        "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { for j in 0..p.x { cant rd(&p, &mut out) } }, Nest::Off => {} } }\nfn main() {}",
        "fn main() { match deeps[i] { Deep::Wrap(o) => { if o.inner.a == 1 { cant ri(&o.inner, &mut out) } }, Deep::Off => {} } }",
        "fn f(x: &mut Wide) { match x { Wide::Wrap(w) => { if w.x == 1 { cant rw(&w, &mut gw) } }, Wide::Off => {} } }\nfn main() {}",
        "fn main() { match nests[i] { Nest::Pair(p) => { with { scratch += 1 } do { if p.x == 1 { cant rd(&p, &mut out) } } }, Nest::Off => {} } }",
        "fn main() { match nests[i] { Nest::Pair(p) => { if p.y == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
    ] {
        let text = source(body);
        parse_checked(&text).unwrap_or_else(|e| panic!("{body}\n{e:?}"));
    }
}

#[test]
fn if_exit_payloads_keep_struct_parameter_precision_when_shadowing_a_global() {
    let head = "struct Pair { a, b }\nstruct Pair s\nprocedure bump_a(struct Pair q)\n  q.a += 1\n";
    let tail = "    call bump_a(s)\n  fi\nprocedure main\n  call f(s)\n";
    let written = format!("{head}procedure f(struct Pair s)\n  if s.a then\n{tail}");
    let errors = parse_checked(&written).expect_err(&written);
    let hit: Vec<_> = errors
        .iter()
        .filter(|e| e.code == Code::IfConditionWrite)
        .collect();
    assert_eq!(hit.len(), 1, "{errors:?}");
    assert!(hit[0].message.contains("`s.a`"), "{errors:?}");
    let untouched = format!("{head}procedure f(struct Pair s)\n  if s.b then\n{tail}");
    let errors = parse_checked(&untouched).expect_err(&untouched);
    assert!(
        errors.iter().all(|e| e.code != Code::IfConditionWrite),
        "{errors:?}"
    );
}

#[test]
fn if_exit_payloads_name_conditions_cleanly() {
    let said = message(
        &source(
            "fn main() { match ts[i] { Tagged::On(v) if v > 3 => { v += 1 }, Tagged::On(v) => {}, Tagged::Off => {} } }",
        ),
        Code::IfConditionWrite,
    );
    assert!(said.contains("`ts.p0` is modified"), "{said}");
    let said = message(
        &source(
            "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
        ),
        Code::IfConditionWrite,
    );
    assert!(said.contains("`nests.p0` is modified"), "{said}");
    let said = message(
        &source("fn f(w: &mut WideInner) { if w.x == 1 { cant bw(&mut w) } }\nfn main() {}"),
        Code::IfConditionWrite,
    );
    assert!(said.contains("`w.x` is modified"), "{said}");
    assert_eq!(said.matches("`w.x`").count(), 1, "{said}");
    let said = message(
        &source("fn main() { if gw == 1 { gw += 1 } }"),
        Code::IfConditionWrite,
    );
    assert!(said.contains("`gw` is modified"), "{said}");
    assert_eq!(said.matches("`gw`").count(), 1, "{said}");
}

#[test]
fn if_exit_payloads_imported_procedures_specialize() {
    for (tag, module, main) in [
        (
            "nest",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
        ),
        (
            "array",
            "fn f(xs: &mut [Nest; 2], j: &u32) { match xs[j] { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { cant f(&mut ns, &k) }",
        ),
        (
            "deep",
            "fn f(d: &mut Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
            "fn main() { cant f(&mut da) }",
        ),
        (
            "wide",
            "fn f(x: &mut Wide) { match x { Wide::Wrap(w) => { cant bw(&mut w) }, Wide::Off => {} } }",
            "fn main() { cant f(&mut wa) }",
        ),
        (
            "read",
            "fn f(n: &Nest, o: &mut u32) { match n { Nest::Pair(p) => { if p.x == 1 { cant rd(&p, &mut o) } }, Nest::Off => {} } }",
            "fn main() { cant f(&na, &mut out) }",
        ),
        (
            "shadow",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { match nb { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} }; cant f(&mut na) }",
        ),
    ] {
        imported(tag, module, main).unwrap_or_else(|e| panic!("{tag}\n{e:?}"));
    }
}

#[test]
fn if_exit_payloads_imported_modules_with_equal_offsets_specialize() {
    let dir = Dir::new("offsets");
    dir.write("lib.rc", LIB);
    let module = |name: &str| {
        format!(
            "edition \"2027\"\nimport \"lib.rc\"\nfn {name}(n: &mut Nest) {{ match n {{ Nest::Pair(p) => {{ cant bp(&mut p) }}, Nest::Off => {{}} }} }}\n"
        )
    };
    dir.write("a.rc", &module("pa"));
    dir.write("b.rc", &module("pb"));
    let text = "edition \"2027\"\nimport \"lib.rc\"\nimport \"a.rc\"\nimport \"b.rc\"\nna: Nest\nnb: Nest\nfn main() { cant pa(&mut na); cant pb(&mut nb) }\n";
    let root = dir.write("main.rc", text);
    parse_file_checked(&root, text).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn if_exit_payloads_imported_procedures_refuse_with_anchored_names() {
    for (tag, module, main, code) in [
        (
            "shared",
            "fn f(n: &Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { cant f(&na) }",
            Code::BorrowMutation,
        ),
        (
            "shared-deep",
            "fn f(d: &Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
            "fn main() { cant f(&da) }",
            Code::BorrowMutation,
        ),
        (
            "shared-array",
            "fn f(xs: &[Nest; 2], j: &u32) { match xs[j] { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { cant f(&ns, &k) }",
            Code::BorrowMutation,
        ),
        (
            "alias",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { cant rd(&p, &mut p.y) }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            Code::BorrowConflict,
        ),
        (
            "omitted",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { if p.x == 1 { cant tw(&mut p) } }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            Code::IfConditionWrite,
        ),
        (
            "guard",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) if p.x == 1 => { cant bp(&mut p) }, Nest::Pair(p) => {}, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            Code::IfConditionWrite,
        ),
        (
            "indexed",
            "fn f(xs: &mut [Nest; 2], j: &u32) { match xs[j] { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
            "fn main() { cant f(&mut ns, &k) }",
            Code::IfConditionWrite,
        ),
        (
            "wide",
            "fn f(x: &mut Wide) { match x { Wide::Wrap(w) => { if w.x == 1 { cant bw(&mut w) } }, Wide::Off => {} } }",
            "fn main() { cant f(&mut wa) }",
            Code::IfConditionWrite,
        ),
        (
            "for",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { for j in 0..p.x { cant bp(&mut p) } }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            Code::ForBounds,
        ),
        (
            "with",
            "fn f(n: &mut Nest) { with { let d: Nest = n } do { match d { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } } }",
            "fn main() { cant f(&mut na) }",
            Code::WithUncompute,
        ),
    ] {
        let errors = imported(tag, module, main).expect_err(tag);
        let hit = errors
            .iter()
            .find(|e| e.code == code)
            .unwrap_or_else(|| panic!("{tag}\n{errors:?}"));
        assert!(hit.message.contains("`mod.rc`"), "{tag}\n{errors:?}");
        clean(&errors, tag);
    }
}
