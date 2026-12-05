#![doc = "Self type and associated item coverage."]
use recant_syntax::parse_checked;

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
