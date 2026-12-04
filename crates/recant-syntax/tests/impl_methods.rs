#![doc = "Inherent method language tests."]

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
