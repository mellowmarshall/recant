#![doc = "Inherent methods, Self types, and associated item coverage."]

use recant_syntax::{parse_checked, parse_file_checked};
use std::path::Path;

#[test]
fn impl_methods_showcase_and_receivers() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/impl_methods.rc");
    parse_file_checked(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    for receiver in [
        "&self",
        "&mut self",
        "self",
        "secret &self",
        "secret &mut self",
        "secret self",
        "&secret self",
        "&mut secret self",
    ] {
        let secrecy = if receiver.contains("secret") {
            "secret "
        } else {
            ""
        };
        let src = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\n{secrecy}p: P\nimpl P {{ fn bump({receiver}) {{}} }}\nfn main() {{ cant p.bump(); recant p.bump() }}"
        );
        parse_checked(&src).unwrap_or_else(|d| panic!("{receiver}: {d:?}"));
    }
    parse_checked("edition \"2026\"\nimpl self\nprocedure main\nimpl += self\n").unwrap();
}

#[test]
fn impl_methods_rejections_have_bounded_spans() {
    for (body, needle) in [
        (
            "impl Missing { fn bump(&self) {} }\nfn main() {}",
            "defined in this module",
        ),
        (
            "impl Alias { fn bump(&self) {} }\nfn main() {}",
            "defined in this module",
        ),
        (
            "impl P { fn bump(&self) {} }\nimpl P { fn bump(&mut self) {} }\nfn main() {}",
            "declared twice",
        ),
        ("fn bump(&self) {}\nfn main() {}", "first parameter"),
        (
            "impl P { fn bump(x: &u32, &self) {} }\nfn main() {}",
            "first parameter",
        ),
        (
            "impl P { fn bump(&self) { self.x += 1 } }\nfn main() { cant p.bump() }",
            "shared borrow",
        ),
        (
            "impl P { fn bump(&mut self, x: &u32) { self.x += x } }\nfn main() { cant p.bump(&p.x) }",
            "alias",
        ),
        (
            "impl P { fn bump(&mut self) { self.x += 1 } }\nfn pass(p: &P) { cant p.bump() }\nfn main() { cant pass(&p) }",
            "shared borrow",
        ),
        (
            "impl P { fn bump(p: &mut P) {} }\nfn main() { cant p.bump() }",
            "no self receiver",
        ),
        ("fn main() { cant p.absent() }", "unknown method"),
        ("fn main() { cant n.bump() }", "struct or enum place"),
        ("fn main() { cant a.bump() }", "struct or enum place"),
        ("fn main() { cant missing.bump() }", "struct or enum place"),
        (
            "impl P { fn bump(secret &self, out: &mut u32) { out += self.x } }\nfn main() { cant p.bump(&mut n) }",
            "secret",
        ),
    ] {
        let src = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\ntype Alias = P\np: Alias\nn: u32\na: [u32; 2]\n{body}\n"
        );
        let ds = parse_checked(&src).expect_err(&src);
        assert!(
            ds.iter().any(|d| d.message.contains(needle)),
            "{src}: {ds:?}"
        );
        for d in ds {
            assert!(
                d.span.start <= d.span.end && d.span.end <= src.len(),
                "{d:?}"
            );
        }
    }
}

#[test]
fn impl_methods_aliases_generic_arrays_and_self_calls() {
    let src = "edition \"2027\"\nstruct P { x: u32 }\ntype Alias = P\np: Alias\na: [u32; 4]\nimpl P { fn add(&mut self, x: &u32) { self.x += x } fn sum<const K: u32>(&mut self, buf: &[u32; K]) { local dx: u32 = K { cant self.add(&dx) } delocal dx = K } }\nfn main() { cant p.sum(&a); recant p.sum::<4>(&a) }\n";
    parse_checked(src).unwrap();
}

#[test]
fn self_types_and_associated_calls() {
    for (definition, owner, concrete, field, pattern) in [
        ("struct Point { x: u32 }", "Point", "Point", "x", ""),
        (
            "struct Ring<const N: u32> { x: u32 }",
            "<const N: u32> Ring<N>",
            "Ring<4>",
            "x",
            "",
        ),
        (
            "struct Ring<const N: u32> { x: u32 }",
            "Ring<4>",
            "Ring<4>",
            "x",
            "",
        ),
        (
            "enum State { Idle, Pair { a: u32, b: u32 } }",
            "State",
            "State",
            "tag",
            "assert self.tag == Self::Idle || self.tag == Self::Pair; match self { Self::Idle => {}, Self::Pair { a, b } => { a <=> b } }",
        ),
        (
            "enum Packet<const N: u32> { Idle, Pair { a: u32, b: u32 } }",
            "<const N: u32> Packet<N>",
            "Packet<4>",
            "tag",
            "assert self.tag == Self::Idle || self.tag == Self::Pair; match self { Self::Idle => {}, Self::Pair { a, b } => { a <=> b } }",
        ),
    ] {
        let src = format!(
            r#"edition "2027"
{definition}
type Alias = {concrete}
p: Alias
q: Alias
samples: [Alias; 2]
secret secret_p: Alias
secret secret_q: Alias
impl {owner} {{
  const SIZE = 2
  fn exchange(&mut self, other: &mut Self) {{ self <=> other }}
  fn copy(&mut self, other: &Self) {{ self.{field} ^= other.{field} }}
  fn secret_copy(secret &mut self, secret other: &Self) {{ self.{field} ^= other.{field} }}
  fn scan<const K: u32>(&mut self, items: &[Self; K]) {{ for i in 0..K {{ self.{field} ^= items[i].{field} }} }}
  fn local_swap(&mut self) {{ local tmp: Self {{ tmp <=> self; tmp <=> self }} delocal tmp }}
  fn lets(&mut self) {{ with {{ let tmp: Self; }} do {{ }} }}
  fn run(&mut self, other: &mut Self, items: &[Self; 2]) {{
    cant Self::exchange(&mut self, &mut other)
    recant Self::exchange(&mut self, &mut other)
    cant Self::scan::<2>(&mut self, &items)
    recant Self::scan::<2>(&mut self, &items)
    {pattern}
  }}
}}
fn main() {{
  cant Alias::local_swap(&mut p)
  cant Alias::lets(&mut p)
  cant Alias::copy(&mut p, &q)
  cant Alias::secret_copy(&mut secret_p, &secret_q)
  cant Alias::run(&mut p, &mut q, &samples)
  recant Alias::run(&mut p, &mut q, &samples)
  cant Alias::scan::<2>(&mut p, &samples)
  recant Alias::scan::<2>(&mut p, &samples)
}}
"#
        );
        parse_checked(&src).unwrap_or_else(|errors| panic!("{src}\n{errors:?}"));
    }
}

#[test]
fn self_outside_impl_has_context_diagnostic() {
    for body in [
        "x: Self\nfn main() {}",
        "fn f(a: &Self) {} fn main() {}",
        "fn main() { local t: Self {} delocal t }",
        "x: u32\nfn main() { x += Self::X }",
        "fn main() { cant Self::f() }",
        "enum E { A }\ns: E\nfn main() { match s { Self::A => {} } }",
    ] {
        let errors = parse_checked(&format!("edition \"2027\"\n{body}")).unwrap_err();
        assert!(
            errors.iter().any(|e| e
                .message
                .contains("`Self` is only valid inside an `impl` block")),
            "{body}: {errors:?}"
        );
    }
    parse_checked("edition \"2026\"\nSelf\nprocedure main\nSelf += 1\n").unwrap();
}
