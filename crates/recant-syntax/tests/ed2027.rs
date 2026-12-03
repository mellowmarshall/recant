#![doc = "Edition 2027 syntax and original source spans."]

use recant_syntax::diag::Code;
use recant_syntax::edition::{EDITIONS, MODERN_EDITION, is_supported};
use recant_syntax::{contracts, parse_checked};

const HEADER: &str = "edition \"2027\"; // résumé\r\n";

#[test]
fn modern_control_flow_and_typed_parameter_forms_share_legacy_lowering() {
    let modern = r#"edition "2027";
const N = 2
struct Packet { count: u32, values: [u32; N], }
packet: Packet
array u8 data[N]
secret private: u32
out: u32
fn take(src: &[u32; N], dest: &mut [u32; N], q: &Packet, w: &mut Packet,
        secret k: &u32, k2: &secret u32, u32 n, &u32 bias, &mut u32 score) {
  score ^= src[0]
  dest[0] += n
  w.count += q.count +
      bias
  if n == 3 { score ^= 'a' } else if n == 4 {} else { score -= 1 }
  from n == 0 invariant n <= 2 { skip } loop { n += 1 } until n == 2
}
fn main() {
  with { let n: u32 = 1 } do { out += n }
  local v: u32 = 7 { out ^= v; } delocal v = 7
  for i in 0..=N { out += 1 }
  data ^= b"ab"
}
"#;
    let legacy = r#"edition "2026"
const N = 2
struct Packet { u32 count, array u32 values[N] }
struct Packet packet
array u8 data[N]
secret u32 private
u32 out
procedure take(&array u32 src[N], &mut array u32 dest[N], &struct Packet q, &mut struct Packet w,
               secret &u32 k, &secret u32 k2, u32 n, &u32 bias, &mut u32 score)
  score ^= src[0];
  dest[0] += n;
  w.count += q.count + bias;
  if n == 3 then score ^= 'a' else
    if n == 4 then skip else score -= 1 fi
  fi;
  from n == 0 invariant n <= 2 do skip loop n += 1 until n == 2
procedure main
  with let u32 n = 1 do out += n end;
  local u32 v = 7 do out ^= v delocal v = 7;
  for i = 0 to N do out += 1 rof;
  data ^= b"ab"
"#;
    assert!(is_supported(MODERN_EDITION));
    assert_eq!(EDITIONS[1].name, MODERN_EDITION);
    assert_eq!(contracts::parse(modern).unwrap().edition, MODERN_EDITION);
    assert_eq!(
        parse_checked(modern).unwrap().unspanned(),
        parse_checked(legacy).unwrap().unspanned()
    );
}

#[test]
fn diagnostics_cover_the_original_token_bytes() {
    for (body, code, before, token) in [
        ("x: u32\nfn main() { x += }", Code::Syntax, "x += ", "}"),
        (
            "fn main() { local b: bool = 3 {} delocal b = 0 }",
            Code::TypeMismatch,
            "bool = ",
            "3",
        ),
        (
            "fn change(p: &u32) { p += 1 }\nfn main() {}",
            Code::BorrowMutation,
            "{ ",
            "p",
        ),
        (
            "x: u32\nfn mix(p: &u32, q: &mut u32) { q += p }\nfn main() { cant mix(&x, &mut x) }",
            Code::BorrowConflict,
            "&mut ",
            "x",
        ),
        (
            "secret hidden: u32\nfn main() { if hidden == 3 {} }",
            Code::SecretControl,
            "if ",
            "hidden",
        ),
        (
            "fn main() { for i in 0..0 {} }",
            Code::ForBounds,
            " in ",
            "0..0",
        ),
    ] {
        let src = format!("{HEADER}{body}");
        let start = src.rfind(before).unwrap() + before.len();
        let errors = parse_checked(&src).unwrap_err();
        let d = errors
            .iter()
            .find(|d| d.code == code)
            .unwrap_or_else(|| panic!("{errors:#?}"));
        assert_eq!(d.span.start, start, "{src}: {d:?}");
        assert_eq!(&src[d.span.start..d.span.end], token, "{src}: {d:?}");
    }
}

#[test]
fn only_line_breaks_and_semicolons_separate_statements() {
    let good = format!("{HEADER}x: u32; fn main() {{ x +=\n (2 +\n 3); x -= 5\r\n skip; }}");
    parse_checked(&good).unwrap();
    let bad = format!("{HEADER}x: u32\nfn main() {{ x += 1 x -= 1 }}");
    let err = parse_checked(&bad).unwrap_err();
    let offending = bad.find("x -=").unwrap();
    assert_eq!(err[0].span.start, offending);
}

#[test]
fn duplicate_secret_qualifiers_are_rejected_everywhere() {
    for body in [
        "secret x: secret u32\nfn main() {}",
        "struct S { secret x: secret u32 }\nfn main() {}",
        "fn f(secret k: secret u32) {}\nfn main() {}",
        "fn f(secret k: &secret u32) {}\nfn main() {}",
    ] {
        let src = format!("{HEADER}{body}");
        let errs = parse_checked(&src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::Syntax),
            "{body}: {errs:#?}"
        );
    }
}
