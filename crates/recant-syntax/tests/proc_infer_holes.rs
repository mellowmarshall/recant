#![doc = "Selective const generic dimension inference with bare unbound underscore holes for cant and recant procedure calls."]
use recant_syntax::parse_checked;
use std::path::Path;

fn check_program(source: &str) -> recant_ast::ast::Program {
    parse_checked(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn check_with_lib(lib: &str, source: &str) -> recant_ast::ast::Program {
    let read = |path: &Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(Path::new("main.rc"), source, &read)
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
        .program
}

#[test]
fn procedure_call_holes_match_explicit_ast_and_deduplicate_cant_recant() {
    let make = |args1: &str, args2: &str, call_kw: &str, uncall_kw: &str| {
        format!(
            r#"edition "2027"
struct Point {{ x: u32, y: u32 }}
struct Frame {{ bins: [u32; 8] }}
a: [[i32; 3]; 2]
b: [[i32; 4]; 3]
out: [[i32; 4]; 2]
pts: [Point; 5]
frame: Frame
fn mul<const R: u32, const K: u32, const C: u32>(x: &[[i32; K]; R], y: &[[i32; C]; K], z: &mut [[i32; C]; R]) {{
  for r in 0..R {{
    for c in 0..C {{
      for k in 0..K {{
        z[r][c] += x[r][k] * y[k][c]
      }}
    }}
  }}
}}
fn shift_pts<const N: u32, const DX: u32>(p: &mut [Point; N]) {{
  for i in 0..N {{
    p[i].x += DX
  }}
}}
fn mix<const N: u32, const Q: u32, const ROOT: u32>(arr: &mut [u32; N]) {{
  for i in 0..N {{
    arr[i] ^= (Q + ROOT)
  }}
}}
fn main() {{
  {call_kw} mul::<{args1}>(&a, &b, &mut out)
  {uncall_kw} mul::<{args2}>(&a, &b, &mut out)
  {call_kw} shift_pts::<_, 7>(&mut pts)
  {uncall_kw} shift_pts::<5, 7>(&mut pts)
  {call_kw} mix::<_, 3329, 749>(&mut frame.bins)
  {uncall_kw} mix::<_, 3329, 749>(&mut frame.bins)
  local tmp: [u32; 8] = [0; 8] {{
    {call_kw} mix::<_, 3329, 749>(&mut tmp)
    {uncall_kw} mix::<8, 3329, 749>(&mut tmp)
  }} delocal tmp = [0; 8]
  local lf: Frame {{
    {call_kw} mix::<_, 3329, 749>(&mut lf.bins)
    {uncall_kw} mix::<8, 3329, 749>(&mut lf.bins)
  }} delocal lf
}}
"#
        )
    };
    let explicit = make("2, 3, 4", "2, 3, 4", "cant", "recant")
        .replace("shift_pts::<_, 7>", "shift_pts::<5, 7>")
        .replace("mix::<_, 3329, 749>", "mix::<8, 3329, 749>");
    let expected = check_program(&explicit);

    for (a1, a2, ckw, ukw) in [
        ("_, 3, 4", "2, _, 4", "cant", "recant"),
        ("2, 3, _", "_, _, 4", "cant", "recant"),
        ("_, 3, _", "2, _, _", "call", "uncall"),
        ("_, _, _", "_, _, _", "cant", "recant"),
    ] {
        let inferred = check_program(&make(a1, a2, ckw, ukw));
        assert_eq!(inferred.unspanned(), expected.unspanned(), "{a1} / {a2}");
    }
    let mul_specs: Vec<_> = expected
        .procs
        .iter()
        .filter(|p| p.name.text.starts_with("mul__const_2_3_4"))
        .collect();
    assert_eq!(mul_specs.len(), 1, "{mul_specs:?}");
}

#[test]
fn forwarding_generics_combined_const_fn_holes_and_wildcards_work() {
    let source = r#"edition "2027"
enum Mode { Idle, Step(u32) }
const fn sum_k<const N: u32, const K: u32>(arr: [u32; N]) -> u32 {
  let mut s: u32 = K
  for i in 0..N { s += arr[i] }
  s
}
const T: [u32; 4] = [1, 2, 3, 4]
bins: [u32; 8]
mode: Mode
k: u32
fn inner<const N: u32, const K: u32>(a: &mut [u32; N]) {
  a[0] += K
}
fn forward<const N: u32, const M: u32>(a: &mut [u32; N]) {
  cant inner::<_, M>(a)
}
fn forward_const_underscore<const _: u32>(a: &mut [u32; _]) {
  cant inner::<_, 3>(a)
}
fn main() {
  cant forward::<_, sum_k::<_, 5>(T)>(&mut bins)
  cant forward_const_underscore::<_>(&mut bins)
  match k {
    0 => {},
    _ => { cant inner::<_, 2>(&mut bins) },
  }
  if let Mode::Step(_) = mode {
    cant inner::<_, 4>(&mut bins)
  }
  local _: u32 = 1 {
  } delocal _ = 1
  for _ in 0..1 {
  }
  with {
    let _: u32 = 1
  } do {
  }
  cant inner::<_, 9>(&mut bins)
}
"#;
    check_program(source);
}

#[test]
fn generic_types_coexist_with_procedure_call_holes() {
    let make = |a1: &str, a2: &str, a3: &str| {
        format!(
            r#"edition "2027"
struct Ring<const N: u32> {{ buf: [u32; N], head: u32 }}
r: Ring<4>
x: [u32; 8]
p: (u32, u32)
impl<const N: u32> Ring<N> {{
  fn feed<const M: u32, const K: u32>(&mut self, src: &[u32; M]) {{
    self.buf[self.head] += src[0] + K
  }}
}}
fn apply<const N: u32, const K: u32>(ring: &mut Ring<N>, src: &[u32; 8]) {{
  cant ring.feed::<{a1}, K>(src)
}}
fn tuple_work<const N: u32, const K: u32>(arr: &mut [u32; N], pair: &(u32, u32)) {{
  arr[0] += pair.0 + K
}}
fn main() {{
  cant apply::<{a2}, 3>(&mut r, &x)
  recant apply::<{a2}, 3>(&mut r, &x)
  cant Ring::<4>::feed::<{a1}, 5>(&mut r, &x)
  cant tuple_work::<{a3}, 2>(&mut x, &p)
}}
"#
        )
    };
    let explicit = check_program(&make("8", "4", "8"));
    let inferred = check_program(&make("_", "_", "_"));
    assert_eq!(inferred.unspanned(), explicit.unspanned());
}

#[test]
fn bound_const_underscore_and_import_isolation() {
    let bound_local = r#"edition "2027"
const _: u32 = 8
x: [u32; 8]
fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }
fn main() {
  cant work::<_, 1>(&mut x)
  cant work::<(_), 1>(&mut x)
  cant work::<_ + 0, 1>(&mut x)
  recant work::<_, 1>(&mut x)
}
"#;
    let explicit = bound_local
        .replace("const _: u32 = 8\n", "")
        .replace("::<_, 1>", "::<8, 1>")
        .replace("::<(_), 1>", "::<8, 1>")
        .replace("::<_ + 0, 1>", "::<8, 1>");
    assert_eq!(
        check_program(bound_local).unspanned(),
        check_program(&explicit).unspanned()
    );

    let lib = r#"edition "2027"
fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }
fn wrap<const N: u32>(a: &mut [u32; N]) { cant work::<_, 2>(a) }
"#;
    check_with_lib(
        lib,
        r#"edition "2027"
import "lib.rc" as lib
const _: u32 = 15
x: [u32; 8]
fn main() {
  cant lib::wrap(&mut x)
}
"#,
    );

    let lib_with_15 = r#"edition "2027"
const _: u32 = 15
fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }
"#;
    check_with_lib(
        lib_with_15,
        r#"edition "2027"
import "lib.rc" as lib
x: [u32; 8]
fn main() {
  cant lib::work::<_, 1>(&mut x)
}
"#,
    );

    let lib_with_8 = r#"edition "2027"
const _: u32 = 8
fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }
"#;
    check_with_lib(
        lib_with_8,
        r#"edition "2027"
import "lib.rc"
x: [u32; 8]
fn main() {
  cant work::<_, 1>(&mut x)
}
"#,
    );

    let with_generic_struct_and_bound = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N] }
const _: u32 = 8
r: Ring<4>
x: [u32; 8]
fn work<const N: u32, const K: u32>(a: &mut [u32; N]) { a[0] += K }
fn main() {
  cant work::<_, 1>(&mut x)
}
"#;
    check_program(with_generic_struct_and_bound);
}
