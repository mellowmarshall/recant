//! The division of the checker's four-word reading (#1224), written apart
//! from `recant_lift::wide128_div`: `%v = sdiv i128 %n, %d`, `%d` a `zext
//! i32` value of the function (`crate::llvm_wide128_arith` refuses any
//! other divisor by name), the quotient of `q16::div`'s `round_div`.
//! Trusted code: the lines below, and [`stage`], which the lemma
//! (`crate::lift_wide128_div`) also reads as its stage template.
//!
//! The [`Op::Sdiv`] group's words: word `j` is `%v.wj`; its `from` the
//! dividend's word the magnitude's word `j` reads (`%n.wj`), its `off`
//! the quotient word it negates (`j`), and its `c` the divisor's word
//! every stage reads (0: `%d.w0`, `%d`'s other words are 0).
//!
//! The lines (each name after `%v.`): the magnitude `|n|` of words `u0`
//! to `u3` (`s` and `n` the sign as a mask and as a bit, `xj` each word
//! with the mask, then `+ n` with explicit carries `uj.c`, `uj.z`);
//! stages `k` from 0 to 127 of a restoring division, one bit `i = 127 -
//! k` of word `J = i / 32` each, from the top ([`stage`]: `ek` the word
//! shifted to put the bit on top, `yk` the remainder `rk` with the bit
//! shifted in, `hk` its 33rd bit, `gk` whether to subtract, `mk` its
//! mask, `r(k+1)` the next remainder), each stage's quotient bit shifted
//! into `qk` (word `J` of the quotient is `q(127 - 32J)`); then the result
//! words `wj`, each quotient word with the mask, `+ n` with carries.
//! `crate::lift_wide128_div` proves the group by long division of words.

use crate::llvm_wide128::{Group, Op, Word};

/// The group of `%v = sdiv i128 %n, %d` (module docs).
pub(crate) fn group(v: &str, n: &str, d: &str) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{n}.w{j}"),
            off: j,
            c: 0,
        })
        .collect();
    Group {
        op: Op::Sdiv(d.to_string()),
        value: v.to_string(),
        operand: n.to_string(),
        words,
    }
}

/// The lines of stage `k` under prefix `v`: the remainder `r` (none at
/// stage 0, where it is 0), the word `e` whose top bit is the stage's,
/// and the divisor word `d`, each an operand's text.
pub(crate) fn stage(v: &str, k: u32, r: &str, e: &str, d: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(7);
    if k == 0 {
        out.push(format!("  %{v}.y0 = lshr i32 {e}, 31"));
        out.push(format!("  %{v}.g0 = icmp uge i32 %{v}.y0, {d}"));
    } else {
        out.push(format!(
            "  %{v}.y{k} = call i32 @llvm.fshl.i32(i32 {r}, i32 {e}, i32 1)"
        ));
        out.push(format!("  %{v}.h{k} = icmp slt i32 {r}, 0"));
        out.push(format!("  %{v}.a{k} = icmp uge i32 %{v}.y{k}, {d}"));
        out.push(format!("  %{v}.g{k} = or i1 %{v}.h{k}, %{v}.a{k}"));
    }
    out.push(format!("  %{v}.m{k} = sext i1 %{v}.g{k} to i32"));
    out.push(format!("  %{v}.t{k} = and i32 %{v}.m{k}, {d}"));
    out.push(format!("  %{v}.r{} = sub i32 %{v}.y{k}, %{v}.t{k}", k + 1));
    out
}

/// `%v.{to}j = xs[j] + n` for words 0 to 3, with each word's carry out
/// (`.c`, `.z`) the next word's carry in.
fn plus_sign(v: &str, to: &str, xs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cin = format!("%{v}.n");
    for (j, x) in xs.iter().enumerate() {
        let w = format!("%{v}.{to}{j}");
        out.push(format!("  {w} = add i32 {x}, {cin}"));
        if j < 3 {
            out.push(format!("  {w}.c = icmp ult i32 {w}, {cin}"));
            out.push(format!("  {w}.z = zext i1 {w}.c to i32"));
            cin = format!("{w}.z");
        }
    }
    out
}

/// The 32-bit lines of [`Op::Sdiv`] group `g` (module docs).
pub(crate) fn lines(g: &Group) -> Vec<String> {
    let (Op::Sdiv(d), [w0, _, _, w3]) = (&g.op, g.words.as_slice()) else {
        return Vec::new();
    };
    let v = &g.value;
    let dw = format!("%{d}.w{}", w0.c);
    let mut out = vec![
        format!("  %{v}.s = ashr i32 %{}, 31", w3.from),
        format!("  %{v}.n = lshr i32 %{}, 31", w3.from),
    ];
    for (j, w) in g.words.iter().enumerate() {
        out.push(format!("  %{v}.x{j} = xor i32 %{}, %{v}.s", w.from));
    }
    let xs: Vec<String> = (0..4).map(|j| format!("%{v}.x{j}")).collect();
    out.extend(plus_sign(v, "u", &xs));
    for k in 0..128u32 {
        let (word, bit) = ((127 - k) / 32, (127 - k) % 32);
        let e = if bit == 31 {
            format!("%{v}.u{word}")
        } else {
            out.push(format!("  %{v}.e{k} = shl i32 %{v}.u{word}, {}", 31 - bit));
            format!("%{v}.e{k}")
        };
        out.extend(stage(v, k, &format!("%{v}.r{k}"), &e, &dw));
        out.push(if bit == 31 {
            format!("  %{v}.q{k} = lshr i32 %{v}.m{k}, 31")
        } else {
            format!(
                "  %{v}.q{k} = call i32 @llvm.fshl.i32(i32 %{v}.q{}, i32 %{v}.m{k}, i32 1)",
                k - 1
            )
        });
    }
    for (j, w) in g.words.iter().enumerate() {
        out.push(format!(
            "  %{v}.f{j} = xor i32 %{v}.q{}, %{v}.s",
            127 - 32 * w.off.min(3)
        ));
    }
    let fs: Vec<String> = (0..4).map(|j| format!("%{v}.f{j}")).collect();
    out.extend(plus_sign(v, "w", &fs));
    out
}
