use super::*;

fn gen_err(src: &str) -> String {
    let res = generate(src, "I", "Defs", &[]);
    res.expect_err("expected error")
}

#[test]
fn parse_rejects_unterminated_def_header() {
    let err = gen_err("def f(+x: Nat) -> Nat");
    assert!(err.contains("unterminated def header"), "{err}");
    let err = gen_err("def f(\n  +x: Nat\n) -> Nat");
    assert!(err.contains("unterminated def header"), "{err}");
}

#[test]
fn parse_rejects_malformed_type_field_and_missing_params() {
    let bad_field = "type T is Data:\n  C{x}\ndef f(+t: T) -> T:\n  t\n";
    let err = gen_err(bad_field);
    assert!(err.contains("field without a type"), "{err}");
    let empty_type = "type T is Data:\n  C{x:}\ndef f(+t: T) -> T:\n  t\n";
    let err = gen_err(empty_type);
    assert!(err.contains("field without a type"), "{err}");
    let err = gen_err("def f -> Nat:\n  0n\n");
    assert!(err.contains("no parameter list"), "{err}");
    let err = gen_err("def f -> Word(32n):\n  0n\n");
    assert!(err.contains("no parameter list"), "{err}");
    let err = gen_err("def f) -> (Nat):\n  0n\n");
    assert!(err.contains("no parameter list"), "{err}");
    let err = gen_err("def f(+x: Nat):\n  x\n");
    assert!(err.contains("no return type"), "{err}");
    let err = gen_err("def f(+x:) -> Nat:\n  x\n");
    assert!(err.contains("parameter without a type"), "{err}");
    let err = gen_err("def f(: Nat) -> Nat:\n  0n\n");
    assert!(err.contains("parameter without a type"), "{err}");
}

#[test]
fn parse_handles_crlf_types_and_defs() {
    let lf = "\
type Pair is Data:
  Pair{a: Bool, b: Bool}

def first(+p: Pair) -> Bool:
  match p:
    case Pair{a, b}:
      a
";
    let crlf = lf.replace('\n', "\r\n");
    let g_lf = generate(lf, "I", "Defs", &[]).expect("lf generates");
    let g_crlf = generate(&crlf, "I", "Defs", &[]);
    let g_crlf = g_crlf.expect("crlf generates");
    assert_eq!(g_crlf, g_lf);
    assert!(g_crlf.laws.contains("I.Pair"));
}

#[test]
fn walk_rejects_match_without_cases_or_scrutinee() {
    let err = gen_err("def f(+n: Nat) -> Nat:\n  match n:\n");
    assert!(err.contains("match without cases"), "{err}");
    let no_scr = "def f(+n: Nat) -> Nat:\n  match :\n    case 0n:\n      0n\n";
    let err = gen_err(no_scr);
    assert!(err.contains("match without scrutinee"), "{err}");
}

#[test]
fn wcon_on_zero_plus_word_size_returns_err() {
    let src = "\
def bad(+p: Nat, +w: Word(0n+p)) -> Bool:
  match w:
    case WCon{b, t}:
      b
";
    let err = gen_err(src);
    assert!(err.contains("no predecessor"), "{err}");
    assert!(err.contains("0n+p"), "{err}");
}

#[test]
fn fixpoint_converges_skips_key_and_rejects_cycles() {
    let mut sub = BTreeMap::new();
    sub.insert("a".to_string(), "b".to_string());
    sub.insert("b".to_string(), "1n+c".to_string());
    let ok = fixpoint("f", "a", &sub, None).expect("converges");
    assert_eq!(ok, "1n+c");
    let res = fixpoint("f", "a", &sub, Some("a"));
    assert_eq!(res.expect("skip converges"), "a");

    let mut cyc = BTreeMap::new();
    cyc.insert("x".to_string(), "1n+x".to_string());
    let res = fixpoint("f", "x", &cyc, None);
    let err = res.expect_err("non-converging");
    assert!(err.contains("substitution did not converge"), "{err}");

    let mut self_id = BTreeMap::new();
    self_id.insert("x".to_string(), "x".to_string());
    let res = fixpoint("f", "x", &self_id, None);
    assert_eq!(res.expect("identity converges"), "x");
}

#[test]
fn split_pats_handles_tabs_and_unmatched_closers() {
    assert_eq!(split_pats("0n\t1n+q"), ["0n", "1n+q"]);
    let got = split_pats("WCon{x, s}\tWCon{y, t}");
    assert_eq!(got, ["WCon{x, s}", "WCon{y, t}"]);
    assert_eq!(split_pats("a} b"), ["a}", "b"]);
    assert_eq!(split_pats("  0n   1n+q  "), ["0n", "1n+q"]);
}
