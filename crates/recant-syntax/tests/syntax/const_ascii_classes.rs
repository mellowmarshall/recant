#![doc = "Edition 2027 ASCII character-class predicates (v8 and v10)."]

use crate::check_harness::{check_decls, check_holds, check_terms};

const TYPES: &str = concat!(
    "edition \"2027\"\n",
    "const BY: [u8; 4] = [0x41, 0x62, 0x30, 0x20]\n",
    "const BYTES: [u8; 3] = [1, 2, 3]\n",
    "const GRID: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\n",
    "const C: u8 = 0x61\n",
);

type Predicate = (&'static str, fn(&u8) -> bool);

const PREDICATES: [Predicate; 7] = [
    ("is_ascii_digit", u8::is_ascii_digit),
    ("is_ascii_alphabetic", u8::is_ascii_alphabetic),
    ("is_ascii_alphanumeric", u8::is_ascii_alphanumeric),
    ("is_ascii_hexdigit", u8::is_ascii_hexdigit),
    ("is_ascii_uppercase", u8::is_ascii_uppercase),
    ("is_ascii_lowercase", u8::is_ascii_lowercase),
    ("is_ascii_whitespace", u8::is_ascii_whitespace),
];

const BOUNDARIES: [u8; 26] = [
    0x00, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x20, b'/', b'0', b'9', b':', b'@', b'A', b'F', b'G', b'Z',
    b'[', b'`', b'a', b'f', b'g', b'z', b'{', 0x7F, 0x80, 0xFF,
];

fn holds(assertions: &[&str]) {
    check_holds(TYPES, assertions);
}

fn accepted(declaration: &str) {
    check_decls(TYPES, declaration);
}

#[test]
fn ascii_predicates_match_rust_on_every_boundary_byte() {
    for (name, expected) in PREDICATES {
        let scalars: Vec<String> = BOUNDARIES
            .iter()
            .map(|b| format!("({b} as u8).{name}() == {}", expected(b)))
            .collect();
        for group in scalars.chunks(9) {
            holds(&[&group.join(" && ")]);
        }
        let singles: Vec<String> = BOUNDARIES
            .iter()
            .map(|b| format!("[{b} as u8].{name}() == {}", expected(b)))
            .collect();
        for group in singles.chunks(9) {
            holds(&[&group.join(" && ")]);
        }
        let all: Vec<String> = (0u16..=255)
            .filter(|b| expected(&(*b as u8)))
            .map(|b| b.to_string())
            .collect();
        accepted(&format!(
            "const HITS: [u8; {}] = [{}]\nconst assert HITS.{name}()",
            all.len(),
            all.join(", ")
        ));
        holds(&[&format!(
            "b\"\".{name}() && b\"abc\".skip::<3>().{name}() && !b\"a \".{name}() && !b\"\\x0b\".{name}() && !b\"\\xff\".{name}()"
        )]);
    }
}

#[test]
fn ascii_predicates_classify_scalars_arrays_and_byte_strings() {
    holds(&[
        "b\"0123456789\".is_ascii_digit() && !b\"12a\".is_ascii_digit() && ('7' as u8).is_ascii_digit()",
        "b\"azAZ\".is_ascii_alphabetic() && !b\"a1\".is_ascii_alphabetic() && C.is_ascii_alphabetic()",
        "b\"az09AZ\".is_ascii_alphanumeric() && !b\"a_1\".is_ascii_alphanumeric()",
        "b\"09afAF\".is_ascii_hexdigit() && !b\"0g\".is_ascii_hexdigit() && !b\"G\".is_ascii_hexdigit()",
        "b\"AZ\".is_ascii_uppercase() && !b\"Az\".is_ascii_uppercase() && !C.is_ascii_uppercase()",
        "b\"az\".is_ascii_lowercase() && !b\"aZ\".is_ascii_lowercase() && C.is_ascii_lowercase()",
        "b\" \\t\\n\\r\\x0c\".is_ascii_whitespace() && !b\" \\x0b\".is_ascii_whitespace()",
        "!(0x0B as u8).is_ascii_whitespace() && (0x0C as u8).is_ascii_whitespace() && (0x20 as u8).is_ascii_whitespace()",
        "BY.take::<2>().is_ascii_alphabetic() && !BY.is_ascii_alphabetic() && BY.skip::<2>().take::<1>().is_ascii_digit()",
        "BY[0].is_ascii_uppercase() && BY[1].is_ascii_lowercase() && BY[2].is_ascii_digit() && BY[3].is_ascii_whitespace()",
        "BY.first().is_ascii_hexdigit() && BY.to_ascii_uppercase().take::<2>().is_ascii_uppercase()",
        "[0x41 as u8, 0x5A].is_ascii_uppercase() && ![0x41 as u8, 0x5B].is_ascii_uppercase()",
        "C.to_ascii_uppercase().is_ascii_uppercase() && C.is_ascii_hexdigit() && !C.is_ascii_digit()",
    ]);
    accepted(concat!(
        "const fn digits<const N: u32>(a: [u8; N]) -> bool {\n",
        "  a.is_ascii_digit()\n",
        "}\n",
        "const fn class(c: u8) -> u32 {\n",
        "  if c.is_ascii_digit() { 1 } else if c.is_ascii_uppercase() { 2 } else if c.is_ascii_lowercase() { 3 } else if c.is_ascii_whitespace() { 4 } else { 0 }\n",
        "}\n",
        "const fn word(c: u8) -> bool {\n",
        "  let ok: bool = c.is_ascii_alphanumeric()\n",
        "  ok && c.is_ascii_hexdigit() == c.is_ascii_hexdigit() && c.is_ascii_alphabetic()\n",
        "}\n",
        "const assert digits::<3>([0x30, 0x35, 0x39]) && !digits::<2>([0x30, 0x2F])\n",
        "const assert class('5') == 1 && class('Q') == 2 && class('q') == 3 && class(' ') == 4 && class(0x0B) == 0\n",
        "const assert word('k') && !word('5') && !word('-')",
    ));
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
        check_terms(TYPES, name, &terms);
        let hits: Vec<String> = (0..=u8::MAX).filter(rust).map(|b| b.to_string()).collect();
        let all = hits.join(", ");
        accepted(&format!(
            "const HITS: [u8; {n}] = [{all}]\nconst assert HITS.{name}() && !HITS.set(0, 0x80).{name}() && !HITS.concat([0x20]).{name}()\nconst assert b\"\".{name}() && !b\"\\x80\".{name}() && !b\" \".{name}()\nconst fn every<const N: u32>(bytes: [u8; N]) -> bool {{ bytes.{name}() && bytes[0].{name}() }}\nconst assert every(HITS) && !every(HITS.reverse().set(0, 0x20))",
            n = hits.len()
        ));
    }
    holds(&[
        "b\"\\n\\t\\x00\\x1f\\x7f\".is_ascii_control() && !b\"\\n a\".is_ascii_control()",
        "b\"ab!~09\".is_ascii_graphic() && !b\"a b\".is_ascii_graphic() && !b\"a\\x7f\".is_ascii_graphic()",
        "b\"!\\\"#$%&'()*+,-./:;<=>?@[\\\\]^_`{|}~\".is_ascii_punctuation() && !b\"!a\".is_ascii_punctuation()",
        "BYTES.is_ascii_control() && !BYTES.is_ascii_graphic() && GRID[0][1].is_ascii_control()",
        "BYTES.split_first().1.is_ascii_control() && !b\"a!\".split_last().1.is_ascii_control()",
    ]);
}
