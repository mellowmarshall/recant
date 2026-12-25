#![doc = "Shared Recant fixtures and probe helpers for consolidated const-builtin test suites."]

use crate::json::Json;
use crate::protocol::{Client, doc};
use crate::queries::{completion_items, completion_labels};

pub(crate) const SOURCE_V6: &str = r#"edition "2027"
const U: u32 = 81
const S: i16 = -6
const A: [u32; 2] = [1, 2]
const G: [[u8; 2]; 2] = [[1, 2], [3, 4]]
const TILE = A.repeat::<3>()
const fn f(x: u16, y: u16, a: [u32; 2]) -> u32 {
  let b = (x as u16).midpoint(y).to_le_bytes()
  let r = [1 as u8, 2].repeat::<3>()
  let q = G.repeat::<2>()
  let ok = (x as u32).is_multiple_of(4)
  let root = U.isqrt().ilog(3) + U.ilog10() + x.leading_ones() + y.trailing_ones()
  root + a.repeat::<2>().len() + (b[0] as u32) + (r[5] as u32) + (q[3][0] as u32) + (S.midpoint(2) as u32) + b"ab".repeat::<2>().len()
}
out: u32
fn main() { out += f(1, 2, [3, 4]) + TILE[0] }
"#;

pub(crate) const TAIL_V6: &str = "  root + a.repeat";

pub(crate) const SOURCE_MATH: &str = r#"edition "2027"
const U: u32 = 9
const S: i8 = -5
const fn f(x: u16, y: i32, a: [u32; 2]) -> u32 {
  let w = x.wrapping_add(1)
  let le = x.wrapping_add(1).to_le_bytes()
  let be = y.saturating_mul(2).to_be_bytes()
  let up = (x as u32).div_ceil(4).next_multiple_of(8)
  up + a[0] + (w as u32) + (le[0] as u32) + (be[0] as u32) + U.wrapping_neg() + (S.wrapping_sub(1) as u32)
}
out: u32
fn main() { out += f(1, 2, [3, 4]) }
"#;

pub(crate) const TAIL_MATH: &str = "  up + a[0] + (w as u32)";

pub(crate) const SOURCE_V7: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const C: u8 = 0x61
const U16: u16 = 0x61
const BY: [u8; 4] = [0x41, 0x62, 0x80, 0xFF]
const W: [u16; 4] = [1, 2, 3, 4]
const PS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const fn f(c: u8, u: u32, x: word, s: i8, by: [u8; 4], w: [u16; 4], ps: [Point; 2]) -> u32 {
  let put = w.set(0, 9)
  let turn = by.swap(0, 3)
  let flat = w.fill(7)
  let moved = ps.swap(0, 1)
  let spot = ps.set(0, Point { x: 7, y: 8 })
  let plain = by.is_ascii()
  let same = c.eq_ignore_ascii_case('A')
  let up = c.to_ascii_uppercase()
  let low = by.to_ascii_lowercase()
  let msg = b"hi".set(0, 'H').to_ascii_uppercase()
  let n = b"hi".fill('z').to_ascii_lowercase().len()
  let eq = b"hi".eq_ignore_ascii_case(b"HI")
  let chain = by.set(1, c).swap(0, 1).to_ascii_uppercase().reverse()
  let seed = [1, 2].set(0, 5)
  let neg = [1, 2].set(0, -1)
  let mixed = [1, 2].fill(5 as u8)
  let pair = [1, 2].swap(0, 1)
  u + (put[0] as u32) + (turn[0] as u32) + (flat[1] as u32) + moved[0].x + spot[0].y + (up as u32) + (low[0] as u32) + n + (chain[0] as u32) + seed[0] + pair[0] + (mixed[0] as u32) + (s as u32) + x + msg.len()
}
out: u32
fn main() { out += f(C, 1, 2, 3, BY, W, PS) }
"#;

pub(crate) const TAIL_V7: &str = "  u + (put[0] as u32)";

pub(crate) const SOURCE_V8: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const C: u8 = 0x61
const U16: u16 = 0x61
const BY: [u8; 4] = [0x41, 0x62, 0x30, 0x20]
const W: [u16; 4] = [1, 2, 3, 4]
const PS: [Point; 3] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]
const fn f(c: u8, u: u32, x: word, s: i8, by: [u8; 4], w: [u16; 4], ps: [Point; 3]) -> u32 {
  let bits = u64::BITS
  let low = u8::BITS.trailing_zeros()
  let rest = w.skip::<1>()
  let all = by.skip::<0>()
  let tail = ps.skip::<2>()
  let halves = w.split_at::<1>()
  let pair = ps.split_at::<2>()
  let digit = c.is_ascii_digit()
  let alpha = by.is_ascii_alphabetic()
  let alnum = b"a1".is_ascii_alphanumeric()
  let hex = c.is_ascii_hexdigit()
  let upper = by.is_ascii_uppercase()
  let lower = b"hi".is_ascii_lowercase()
  let space = c.is_ascii_whitespace()
  let cut = b"hello".skip::<2>()
  let parts = b"hello".split_at::<2>()
  let chain = by.skip::<1>().to_ascii_uppercase()
  let seed = [1, 2, 3].skip::<1>()
  let (lo, hi) = w.split_at::<2>()
  u + bits + low + (rest[0] as u32) + (all[0] as u32) + tail[0].x + (halves.1[0] as u32) + pair.0[1].y + cut.len() + (parts.0[0] as u32) + (chain[0] as u32) + seed[0] + (lo[0] as u32) + (hi[1] as u32) + (s as u32) + x
}
out: u32
fn main() { out += f(C, 1, 2, 3, BY, W, PS) }
"#;

pub(crate) const TAIL_V8: &str = "  u + bits + low";

pub(crate) const PREDICATES: [&str; 7] = [
    "is_ascii_digit",
    "is_ascii_alphabetic",
    "is_ascii_alphanumeric",
    "is_ascii_hexdigit",
    "is_ascii_uppercase",
    "is_ascii_lowercase",
    "is_ascii_whitespace",
];

pub(crate) const DIVIDERS: [&str; 2] = ["skip", "split_at"];

pub(crate) fn probed_in(source: &str, tail: &str, statement: &str) -> String {
    source.replacen(tail, &format!("  let probe = {statement}\n{tail}"), 1)
}

pub(crate) fn items_in(
    c: &mut Client,
    uri: &str,
    source: &str,
    tail: &str,
    expr: &str,
    separator: &str,
) -> Vec<(String, String)> {
    let text = probed_in(source, tail, &format!("{expr}{separator}"));
    let offset = text.find("  let probe = ").unwrap()
        + "  let probe = ".len()
        + expr.len()
        + separator.len();
    c.open(uri, &text);
    completion_items(c, uri, &text, offset)
}

pub(crate) fn labels_in(
    c: &mut Client,
    uri: &str,
    source: &str,
    tail: &str,
    expr: &str,
) -> Vec<String> {
    let text = probed_in(source, tail, &format!("{expr}."));
    let offset = text.find("  let probe = ").unwrap() + "  let probe = ".len() + expr.len() + 1;
    c.open(uri, &text);
    completion_labels(c, uri, &text, offset)
}

pub(crate) fn accepted_in(
    c: &mut Client,
    uri: &str,
    source: &str,
    tail: &str,
    statement: &str,
) -> bool {
    let text = probed_in(source, tail, statement);
    c.open(uri, &text);
    c.result("textDocument/documentSymbol", doc(uri));
    c.diagnostics[uri] == Json::Array(vec![]) && recant_syntax::parse_checked(&text).is_ok()
}

pub(crate) fn v8_call(expr: &str, name: &str) -> String {
    match name {
        "skip" | "split_at" => format!("{expr}.{name}::<1>()"),
        _ => format!("{expr}.{name}()"),
    }
}
