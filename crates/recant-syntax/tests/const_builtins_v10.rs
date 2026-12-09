#![doc = "Edition 2027 const built-ins v10: the remaining ASCII predicates, signed-only integer methods, Euclidean division, and the split_first and split_last sequence splitters through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Mode { Off, On }\nconst WS: [u32; 3] = [10, 20, 30]\nconst FLAGS: [bool; 2] = [true, false]\nconst BYTES: [u8; 3] = [1, 2, 3]\nconst WIDE: [u64; 2] = [0x100000000, 5]\nconst LONG: [i64; 2] = [-1, 5]\nconst GRID: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\nconst PS: [Point; 3] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]\nconst MODES: [Mode; 2] = [Mode::Off, Mode::On]\nconst PAIRS: [(u8, bool); 2] = [(1, true), (2, false)]\nconst ONE: [u32; 1] = [7]\n";

fn source(declarations: &str) -> String {
    format!("{TYPES}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn accepted(declarations: &str) {
    parse_checked(&source(declarations)).unwrap_or_else(|e| panic!("{declarations}\n{e:?}"));
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
}

fn rejected(declarations: &str, message: &str) {
    let errors = parse_checked(&source(declarations)).expect_err(declarations);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declarations}\n{errors:?}"
    );
}

fn invalid(expression: &str, message: &str) {
    rejected(
        &format!(
            "const fn probe(a: u8, s: i8, w: u64, flag: bool, p: Point) -> u32 {{\n  let value = {expression}\n  1\n}}"
        ),
        message,
    );
}

fn all_hold(ty: &str, terms: &[String]) {
    let declarations: String = terms
        .chunks(16)
        .map(|chunk| format!("const assert {}\n", chunk.join(" && ")))
        .collect();
    parse_checked(&source(&declarations)).unwrap_or_else(|e| panic!("{ty}: {e:?}\n{declarations}"));
}

macro_rules! literal {
    ($t:ty, $value:expr) => {{
        let value: $t = $value;
        if value == <$t>::MIN && <$t>::MIN != 0 {
            format!("{}::MIN", stringify!($t))
        } else if value == <$t>::MAX {
            format!("{}::MAX", stringify!($t))
        } else {
            format!("({value} as {})", stringify!($t))
        }
    }};
}

macro_rules! signed {
    ($(($t:ty, $u:ty)),*) => {$(
        let edges: [$t; 9] = [<$t>::MIN, <$t>::MIN + 1, -5, -1, 0, 1, 5, <$t>::MAX - 1, <$t>::MAX];
        let mut terms = Vec::new();
        for a in edges {
            let x = literal!($t, a);
            terms.push(format!("{x}.is_positive() == {}", a.is_positive()));
            terms.push(format!("{x}.is_negative() == {}", a.is_negative()));
            terms.push(format!("{x}.saturating_abs() == {}", literal!($t, a.saturating_abs())));
            terms.push(format!("{x}.saturating_neg() == {}", literal!($t, a.saturating_neg())));
            terms.push(format!("{x}.unsigned_abs() == {}", literal!($u, a.unsigned_abs())));
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn magnitude(x: {t}) -> {u} {{\n  let size: {u} = x.unsigned_abs()\n  size\n}}\nconst fn sign(x: {t}) -> i32 {{\n  if x.is_negative() {{ -1 }} else if x.is_positive() {{ 1 }} else {{ 0 }}\n}}\nconst fn clamp(x: {t}) -> {t} {{ x.saturating_neg().saturating_abs() }}\nconst M: {u} = {t}::MIN.unsigned_abs()\nconst assert magnitude({t}::MIN) == M && M.count_ones() == 1 && M.is_power_of_two()\nconst assert sign({t}::MIN) == -1 && sign(0) == 0 && sign({t}::MAX) == 1\nconst assert clamp({t}::MIN) == {t}::MAX && clamp(-3) == 3 && clamp(3) == 3",
            t = stringify!($t),
            u = stringify!($u)
        ));
        rejected(
            &format!("const fn bad(x: {}) -> {} {{ x.unsigned_abs() }}", stringify!($t), stringify!($t)),
            "type",
        );
    )*};
}

macro_rules! euclid {
    ($(($t:ty, $edges:expr)),*) => {$(
        let edges: Vec<$t> = $edges;
        let mut terms = Vec::new();
        for a in edges.iter().copied() {
            for b in edges.iter().copied() {
                let (x, y) = (literal!($t, a), literal!($t, b));
                match (a.checked_div_euclid(b), a.checked_rem_euclid(b)) {
                    (Some(q), Some(r)) => {
                        terms.push(format!("{x}.div_euclid({y}) == {}", literal!($t, q)));
                        terms.push(format!("{x}.rem_euclid({y}) == {}", literal!($t, r)));
                    }
                    _ => {
                        let message = if b == 0 { "zero divisor" } else { "overflows the receiver type" };
                        for method in ["div_euclid", "rem_euclid"] {
                            rejected(&format!("const K = {x}.{method}({y})"), message);
                        }
                    }
                }
            }
        }
        all_hold(stringify!($t), &terms);
        accepted(&format!(
            "const fn wrap(x: {t}, n: {t}) -> {t} {{\n  let r: {t} = x.rem_euclid(n)\n  r + x.div_euclid(n) * 0\n}}\nconst assert wrap(7, 4) == 3 && wrap({t}::MAX, {t}::MAX) == 0",
            t = stringify!($t)
        ));
    )*};
}

#[test]
fn ascii_predicates_match_rust_for_every_byte() {
    type Predicate = fn(&u8) -> bool;
    let methods: [(&str, Predicate); 3] = [
        ("is_ascii_control", u8::is_ascii_control),
        ("is_ascii_graphic", u8::is_ascii_graphic),
        ("is_ascii_punctuation", u8::is_ascii_punctuation),
    ];
    for (name, rust) in methods {
        let terms: Vec<String> = (0..=u8::MAX)
            .map(|b| format!("({b} as u8).{name}() == {}", rust(&b)))
            .collect();
        all_hold(name, &terms);
        let hits: Vec<String> = (0..=u8::MAX).filter(rust).map(|b| b.to_string()).collect();
        let all = hits.join(", ");
        accepted(&format!(
            "const HITS: [u8; {n}] = [{all}]\nconst assert HITS.{name}() && !HITS.set(0, 0x80).{name}() && !HITS.concat([0x20]).{name}()\nconst assert b\"\".{name}() && !b\"\\x80\".{name}() && !b\" \".{name}()\nconst fn every<const N: u32>(bytes: [u8; N]) -> bool {{ bytes.{name}() && bytes[0].{name}() }}\nconst assert every(HITS) && !every(HITS.reverse().set(0, 0x20))",
            n = hits.len()
        ));
    }
    for assertion in [
        "b\"\\n\\t\\x00\\x1f\\x7f\".is_ascii_control() && !b\"\\n a\".is_ascii_control()",
        "b\"ab!~09\".is_ascii_graphic() && !b\"a b\".is_ascii_graphic() && !b\"a\\x7f\".is_ascii_graphic()",
        "b\"!\\\"#$%&'()*+,-./:;<=>?@[\\\\]^_`{|}~\".is_ascii_punctuation() && !b\"!a\".is_ascii_punctuation()",
        "BYTES.is_ascii_control() && !BYTES.is_ascii_graphic() && GRID[0][1].is_ascii_control()",
        "BYTES.split_first().1.is_ascii_control() && !b\"a!\".split_last().1.is_ascii_control()",
    ] {
        holds(assertion);
    }
    for name in [
        "is_ascii_control",
        "is_ascii_graphic",
        "is_ascii_punctuation",
    ] {
        let message = format!("`.{name}()` requires a u8, [u8; N], or byte string receiver");
        for receiver in ["flag", "s", "w", "[w, w]", "[flag]", "[s]", "(1 as u16)"] {
            invalid(&format!("{receiver}.{name}()"), &message);
        }
        invalid(&format!("p.{name}()"), "unknown const receiver method");
        invalid(&format!("a.{name}(a)"), "expects 0 argument(s), found 1");
        invalid(&format!("a.{name}::<1>()"), "takes no const arguments");
        for declaration in ["WS", "FLAGS", "LONG", "GRID", "(300 as u16)", "(1 as i8)"] {
            rejected(&format!("const K = {declaration}.{name}()"), &message);
        }
    }
}

#[test]
fn signed_methods_match_rust_on_every_signed_type() {
    signed!((i8, u8), (i16, u16), (i32, u32), (i64, u64));
    for assertion in [
        "i8::MIN.unsigned_abs() == 128 && i64::MIN.unsigned_abs() == 9223372036854775808",
        "(0 as i32).unsigned_abs() == 0 && (-5 as i16).unsigned_abs() == 5",
        "i8::MIN.saturating_abs() == i8::MAX && i8::MIN.saturating_neg() == i8::MAX",
        "i64::MIN.saturating_abs() == i64::MAX && i64::MIN.saturating_neg() == i64::MAX",
        "!(0 as i8).is_positive() && !(0 as i8).is_negative() && LONG[0].is_negative()",
        "i8::MIN.unsigned_abs().leading_zeros() == 0 && i32::MIN.unsigned_abs().ilog2() == 31",
        "(-3 as i8).unsigned_abs().is_ascii_control() && LONG.first().unsigned_abs() == 1",
    ] {
        holds(assertion);
    }
}

#[test]
fn signed_methods_reject_unsigned_untyped_and_bool_receivers() {
    for method in [
        "is_positive",
        "is_negative",
        "saturating_abs",
        "saturating_neg",
        "unsigned_abs",
    ] {
        let signed = format!("`.{method}()` requires a signed i8, i16, i32, or i64 receiver");
        for receiver in ["a", "w", "5", "(-5)", "(1 as u16)", "(1 as u32)"] {
            invalid(&format!("{receiver}.{method}()"), &signed);
        }
        for receiver in ["5", "(-5)", "0x100000000", "(5 as u8)", "u64::MAX", "WS[0]"] {
            rejected(&format!("const K = {receiver}.{method}()"), &signed);
        }
        invalid(&format!("flag.{method}()"), "not bool");
        invalid(&format!("[s].{method}()"), "integer scalar receiver");
        invalid(&format!("p.{method}()"), "unknown const receiver method");
        invalid(&format!("s.{method}(s)"), "expects 0 argument(s), found 1");
        invalid(&format!("s.{method}::<1>()"), "takes no const arguments");
        rejected(
            &format!("const K = LONG.{method}()"),
            "integer scalar receiver",
        );
        rejected(&format!("const K = FLAGS[0].{method}()"), "not bool");
    }
    invalid("s.unsigned_abs().is_negative()", "requires a signed");
    invalid("s.is_positive().is_negative()", "not bool");
}

#[test]
fn euclidean_division_matches_rust_on_every_integer_type() {
    euclid!(
        (u8, vec![0, 1, 2, 7, u8::MAX - 1, u8::MAX]),
        (u16, vec![0, 1, 2, 7, u16::MAX - 1, u16::MAX]),
        (u32, vec![0, 1, 2, 7, u32::MAX - 1, u32::MAX]),
        (u64, vec![0, 1, 2, 7, u64::MAX - 1, u64::MAX]),
        (i8, vec![i8::MIN, i8::MIN + 1, -7, -1, 0, 1, 4, i8::MAX]),
        (i16, vec![i16::MIN, i16::MIN + 1, -7, -1, 0, 1, 4, i16::MAX]),
        (i32, vec![i32::MIN, i32::MIN + 1, -7, -1, 0, 1, 4, i32::MAX]),
        (i64, vec![i64::MIN, i64::MIN + 1, -7, -1, 0, 1, 4, i64::MAX])
    );
    for assertion in [
        "(-7 as i32).div_euclid(4) == -2 && (-7 as i32).rem_euclid(4) == 1",
        "(7 as i32).div_euclid(-4) == -1 && (7 as i32).rem_euclid(-4) == 3",
        "(-7 as i32).div_euclid(-4) == 2 && (-7 as i32).rem_euclid(-4) == 1",
        "7.div_euclid(2) == 3 && 7.rem_euclid(2) == 1 && 0xffffffff.div_euclid(0xffffffff) == 1",
        "0xffffffff.rem_euclid(7) == 3 && 7.div_euclid(2 as u8) == 3 && 7.rem_euclid(4 as i8) == 3",
        "(-7 as i8).rem_euclid(4).is_positive() && WS[2].div_euclid(WS[0]) == 3",
        "i64::MIN.div_euclid(1) == i64::MIN && i64::MIN.rem_euclid(i64::MAX) == i64::MAX - 1",
    ] {
        holds(assertion);
    }
}

#[test]
fn euclidean_division_rejects_bad_operands() {
    for method in ["div_euclid", "rem_euclid"] {
        let typed = format!("`.{method}()` needs a typed integer receiver");
        for declaration in [
            format!("const K = (-7).{method}(2)"),
            format!("const K = 7.{method}(-2)"),
            format!("const K = 0x100000000.{method}(2)"),
            format!("const K = 2.{method}(0x100000000)"),
        ] {
            rejected(&declaration, &typed);
        }
        for receiver in ["7", "(7 as u8)", "(7 as i64)", "u64::MAX", "i8::MIN"] {
            rejected(&format!("const K = {receiver}.{method}(0)"), "zero divisor");
        }
        for ty in ["i8", "i16", "i32", "i64"] {
            rejected(
                &format!("const K = {ty}::MIN.{method}(-1)"),
                "overflows the receiver type",
            );
        }
        rejected(
            &format!("const K = (1 as i8).{method}(1 as i16)"),
            "type mismatch",
        );
        rejected(
            &format!("const K = (1 as u8).{method}(256)"),
            "outside the scalar type range",
        );
        rejected(
            &format!("const K = WS.{method}(1)"),
            "integer scalar receiver",
        );
        invalid(&format!("flag.{method}(a)"), "not bool");
        invalid(&format!("a.{method}(flag)"), "not bool");
        invalid(&format!("a.{method}(s)"), "type");
        invalid(&format!("s.{method}(w)"), "type");
        invalid(&format!("a.{method}()"), "expects 1 argument(s), found 0");
        invalid(
            &format!("a.{method}(a, a)"),
            "expects 1 argument(s), found 2",
        );
        invalid(&format!("a.{method}::<1>(a)"), "takes no const arguments");
        invalid(&format!("[a, a].{method}(a)"), "integer scalar receiver");
        invalid(&format!("p.{method}(a)"), "unknown const receiver method");
    }
}

#[test]
fn split_first_and_split_last_cover_every_element_kind() {
    for assertion in [
        "WS.split_first() == (10, [20, 30]) && WS.split_last() == ([10, 20], 30)",
        "FLAGS.split_first() == (true, [false]) && FLAGS.split_last() == ([true], false)",
        "BYTES.split_first() == (1, [2, 3]) && BYTES.split_last() == ([1, 2], 3)",
        "WIDE.split_first() == (0x100000000, [5]) && WIDE.split_last() == ([0x100000000], 5)",
        "LONG.split_first() == (-1, [5]) && LONG.split_last() == ([-1], 5)",
        "GRID.split_first() == ([1, 2], [[3, 4], [5, 6]]) && GRID.split_last() == ([[1, 2], [3, 4]], [5, 6])",
        "PS.split_first().0 == Point { x: 1, y: 2 } && PS.split_first().1 == [Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]",
        "PS.split_last().1 == Point { x: 5, y: 6 } && PS.split_last().0 == [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]",
        "MODES.split_first().0 == Mode::Off && MODES.split_first().1 == [Mode::On]",
        "MODES.split_last().1 == Mode::On && MODES.split_last().0 == [Mode::Off]",
        "PAIRS.split_first() == ((1, true), [(2, false)]) && PAIRS.split_last() == ([(1, true)], (2, false))",
        "[1, 2, 3].split_first() == (1, [2, 3]) && [1, 2, 3].split_last() == ([1, 2], 3)",
        "b\"x\".split_first().0 == 'x' && b\"x\".split_first().1 == b\"\" && b\"x\".split_first().1.len() == 0",
        "b\"x\".split_last().0 == b\"\" && b\"x\".split_last().1 == 'x' && b\"x\".split_last().0.len() == 0",
        "b\"abc\".split_first().0 == 'a' && b\"abc\".split_first().1 == b\"bc\"",
        "b\"abc\".split_last().0 == b\"ab\" && b\"abc\".split_last().1 == 'c'",
        "b\"abc\".split_first().1.split_last().0 == b\"b\" && WS.split_first().1.split_last().0 == [20]",
        "PS.split_first().0.x == 1 && PS.split_first().1.len() == 2",
        "PS.split_last().0.first().x == 1 && PS.split_last().1.x == 5",
        "GRID.split_first().0.len() == 2 && GRID.split_last().0[1][0] == 3 && GRID.split_last().1.sum() == 11",
        "WS.split_first().1.sum() == 50 && WS.split_last().0.concat([WS.split_last().1]) == WS",
        "LONG.split_first().0.unsigned_abs() == 1 && BYTES.split_last().1.is_ascii_control()",
    ] {
        holds(assertion);
    }
}

#[test]
fn split_results_compose_in_const_fn_bodies() {
    accepted(
        "const fn head<const N: u32>(items: [u32; N]) -> u32 {\n  let (first, rest) = items.split_first()\n  first + rest.len()\n}\nconst fn tail<const N: u32>(items: [u32; N]) -> u32 {\n  let (rest, last) = items.split_last()\n  last + rest.first()\n}\nconst fn generic<const N: u32>(ps: [Point; N]) -> Point { ps.split_last().1 }\nconst fn fixed(items: [u32; 3]) -> ([u32; 2], u32) {\n  let pair: (u32, [u32; 2]) = items.split_first()\n  let ends: ([u32; 2], u32) = items.split_last()\n  (pair.1, pair.0 + ends.1 + ends.0.len())\n}\nconst fn points(ps: [Point; 3]) -> u32 {\n  let (first, rest) = ps.split_first()\n  let (lead, last) = ps.split_last()\n  first.x + rest[1].y + lead.first().y + last.x + ps.split_first().0.y + ps.split_last().0.len()\n}\nconst fn text<const N: u32>(bytes: [u8; N]) -> u8 { bytes.split_first().0 + bytes.split_last().1 }\nconst fn sign(bytes: [u8; 2]) -> bool {\n  let (mark, digits) = bytes.split_first()\n  mark.is_ascii_punctuation() && digits.is_ascii_graphic() && !digits.is_ascii_control()\n}\nconst fn folded(items: [u32; 3]) -> u32 {\n  let mut total = 0\n  for item in items.split_first().1 { total += item }\n  total\n}\nconst assert head(WS) == 12 && tail(WS) == 40 && generic(PS).x == 5 && generic(PS.split_first().1).y == 6\nconst assert fixed(WS) == ([20, 30], 42) && points(PS) == 1 + 6 + 2 + 5 + 2 + 2\nconst assert text([1, 2, 3]) == 4 && sign([45, 49]) && !sign([49, 49]) && folded(WS) == 50\nconst HEAD: u32 = WS.split_first().0\nconst REST: [u32; 2] = WS.split_first().1\nconst BOTH: ([u32; 2], u32) = WS.split_last()\nconst assert HEAD == 10 && REST == [20, 30] && BOTH.0 == [10, 20] && BOTH.1 == 30\nbuffer: [u8; WS.split_first().1.len()]",
    );
}

#[test]
fn split_first_and_split_last_reject_bad_receivers() {
    for method in ["split_first", "split_last"] {
        let zero = format!("`.{method}()` would produce a zero-length array");
        let empty = format!("`.{method}()` cannot take an empty byte string");
        let sequence = format!("`.{method}()` requires a constant array or byte string receiver");
        rejected(&format!("const K = ONE.{method}()"), &zero);
        rejected(&format!("const K = [1].{method}()"), &zero);
        rejected(&format!("const K = [[1, 2]].{method}()"), &zero);
        rejected(&format!("const K = PS.take::<1>().{method}()"), &zero);
        rejected(&format!("const K = b\"\".{method}()"), &empty);
        rejected(
            &format!("const K = b\"x\".{method}().{}.{method}()", {
                if method == "split_first" { 1 } else { 0 }
            }),
            &empty,
        );
        rejected(
            &format!(
                "const fn each<const N: u32>(items: [u32; N]) -> u32 {{ items.{method}().0.len() + 1 }}\nconst K = each([1])"
            ),
            &zero,
        );
        invalid(&format!("[a].{method}()"), &zero);
        for receiver in ["a", "s", "w", "flag", "5"] {
            invalid(&format!("{receiver}.{method}()"), &sequence);
        }
        for receiver in ["5", "(5 as u8)", "WS[0]", "FLAGS[0]", "i8::MIN"] {
            rejected(&format!("const K = {receiver}.{method}()"), &sequence);
        }
        invalid(&format!("p.{method}()"), "unknown const receiver method");
        invalid(
            &format!("(a, flag).{method}()"),
            "unknown const receiver method",
        );
        invalid(
            &format!("[a, a].{method}(a)"),
            "expects 0 argument(s), found 1",
        );
        invalid(
            &format!("[a, a].{method}::<1>()"),
            "takes no const arguments",
        );
        rejected(
            &format!("const K = WS.{method}(1)"),
            "expects 0 argument(s), found 1",
        );
        rejected(
            &format!("const K = WS.{method}::<1>()"),
            "takes no const arguments",
        );
        rejected(
            &format!("const fn bad(items: [u32; 3]) -> [u32; 3] {{ items.{method}() }}"),
            "",
        );
        rejected(
            &format!(
                "const fn bad(items: [u32; 3]) -> u32 {{\n  let pair: (u32, [u32; 3]) = items.{method}()\n  1\n}}"
            ),
            "",
        );
    }
}
