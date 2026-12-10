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

/// `%v.{to}j = xs[j] + cin0` for words 0 to 3, with each word's carry out
/// (`.c`, `.z`) the next word's carry in.
fn plus_in(v: &str, to: &str, cin0: &str, xs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cin = format!("%{v}.{cin0}");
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

/// `%v.{to}j = xs[j] + n` for words 0 to 3, with each word's carry out
/// (`.c`, `.z`) the next word's carry in.
fn plus_sign(v: &str, to: &str, xs: &[String]) -> Vec<String> {
    plus_in(v, to, "n", xs)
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

/// The 16 total 32-bit lines of [`Op::Abs`] group `g` (`(a ^ mask) + sign`,
/// zero `select`, #1730).
pub(crate) fn abs_lines(g: &Group) -> Vec<String> {
    let [_, _, _, w3] = g.words.as_slice() else {
        return Vec::new();
    };
    let v = &g.value;
    let mut out = vec![
        format!("  %{v}.s = ashr i32 %{}, 31", w3.from),
        format!("  %{v}.n = lshr i32 %{}, 31", w3.from),
    ];
    for (j, w) in g.words.iter().enumerate() {
        out.push(format!("  %{v}.x{j} = xor i32 %{}, %{v}.s", w.from));
    }
    for (j, w) in g.words.iter().enumerate() {
        let cin = match (j, w.off) {
            (0, 0) => format!("%{v}.n"),
            (1.., 1) => format!("%{v}.w{}.z", j - 1),
            _ => "0".to_string(),
        };
        out.push(format!("  %{} = add i32 %{v}.x{j}, {cin}", w.name));
        if j < 3 {
            out.push(format!("  %{}.c = icmp ult i32 %{}, {cin}", w.name, w.name));
            out.push(format!("  %{}.z = zext i1 %{}.c to i32", w.name, w.name));
        }
    }
    out
}

/// The group of general four-word `%v = sdiv i128 %n, %d` (#1730).
pub(crate) fn group_gen(v: &str, n: &str, d: &str) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{n}.w{j}"),
            off: j,
            c: j,
        })
        .collect();
    Group {
        op: Op::SdivGen(d.to_string()),
        value: v.to_string(),
        operand: n.to_string(),
        words,
    }
}

/// The 20 lines of 4-word unsigned subtraction `y - b` with borrow out `bo{k}`.
pub(crate) fn sub4_lines(v: &str, k: u32, y: &[&str; 4], b: &[&str; 4]) -> Vec<String> {
    let mut out = vec![
        format!("  %{v}.d{k}.0 = sub i32 {}, {}", y[0], b[0]),
        format!("  %{v}.c{k}.0 = icmp ult i32 {}, {}", y[0], b[0]),
        format!("  %{v}.z{k}.0 = zext i1 %{v}.c{k}.0 to i32"),
    ];
    for j in 1..4usize {
        let prev = j - 1;
        out.push(format!("  %{v}.p{k}.{j} = sub i32 {}, {}", y[j], b[j]));
        out.push(format!(
            "  %{v}.d{k}.{j} = sub i32 %{v}.p{k}.{j}, %{v}.z{k}.{prev}"
        ));
        out.push(format!(
            "  %{v}.c{k}.{j}a = icmp ult i32 {}, {}",
            y[j], b[j]
        ));
        out.push(format!(
            "  %{v}.c{k}.{j}b = icmp ult i32 %{v}.p{k}.{j}, %{v}.z{k}.{prev}"
        ));
        if j < 3 {
            out.push(format!(
                "  %{v}.c{k}.{j} = or i1 %{v}.c{k}.{j}a, %{v}.c{k}.{j}b"
            ));
            out.push(format!("  %{v}.z{k}.{j} = zext i1 %{v}.c{k}.{j} to i32"));
        } else {
            out.push(format!("  %{v}.bo{k} = or i1 %{v}.c{k}.3a, %{v}.c{k}.3b"));
        }
    }
    out
}

/// The 40 lines of stage `k` of general 4-word restoring division under prefix
/// `v`: shifts `r` left by 1 with top bit of `e`, subtracts `b` with borrow
/// out, selects `y` or `d` via mask-XOR (zero `select`).
pub(crate) fn stage4_lines(v: &str, k: u32, r: &[&str; 4], e: &str, b: &[&str; 4]) -> Vec<String> {
    let mut out = Vec::with_capacity(40);
    out.push(format!(
        "  %{v}.y{k}.0 = call i32 @llvm.fshl.i32(i32 {}, i32 {e}, i32 1)",
        r[0]
    ));
    for j in 1..4usize {
        out.push(format!(
            "  %{v}.y{k}.{j} = call i32 @llvm.fshl.i32(i32 {}, i32 {}, i32 1)",
            r[j],
            r[j - 1]
        ));
    }
    out.push(format!("  %{v}.h{k} = icmp slt i32 {}, 0", r[3]));
    let ys = [
        format!("%{v}.y{k}.0"),
        format!("%{v}.y{k}.1"),
        format!("%{v}.y{k}.2"),
        format!("%{v}.y{k}.3"),
    ];
    let yrefs = [
        ys[0].as_str(),
        ys[1].as_str(),
        ys[2].as_str(),
        ys[3].as_str(),
    ];
    out.extend(sub4_lines(v, k, &yrefs, b));
    out.push(format!("  %{v}.nb{k} = xor i1 %{v}.bo{k}, true"));
    out.push(format!("  %{v}.g{k} = or i1 %{v}.h{k}, %{v}.nb{k}"));
    out.push(format!("  %{v}.m{k} = sext i1 %{v}.g{k} to i32"));
    for j in 0..4usize {
        out.push(format!(
            "  %{v}.k{k}.{j} = xor i32 %{v}.y{k}.{j}, %{v}.d{k}.{j}"
        ));
        out.push(format!(
            "  %{v}.a{k}.{j} = and i32 %{v}.k{k}.{j}, %{v}.m{k}"
        ));
        out.push(format!(
            "  %{v}.r{}.{j} = xor i32 %{v}.y{k}.{j}, %{v}.a{k}.{j}",
            k + 1
        ));
    }
    out
}

/// Magnitude preamble (`|n|`, `|d|`, and `r0 = 0`) of [`Op::SdivGen`] group `g`.
pub(crate) fn preamble_gen(g: &Group) -> Vec<String> {
    let (Op::SdivGen(d), [_, _, _, w3]) = (&g.op, g.words.as_slice()) else {
        return Vec::new();
    };
    let v = &g.value;
    let mut out = vec![
        format!("  %{v}.sn = ashr i32 %{}, 31", w3.from),
        format!("  %{v}.nn = lshr i32 %{}, 31", w3.from),
    ];
    for (j, w) in g.words.iter().enumerate() {
        out.push(format!("  %{v}.xn{j} = xor i32 %{}, %{v}.sn", w.from));
    }
    let xns: Vec<String> = (0..4).map(|j| format!("%{v}.xn{j}")).collect();
    out.extend(plus_in(v, "u", "nn", &xns));
    let dw = |c: u32| format!("{d}.w{}", c.min(3));
    out.push(format!("  %{v}.sd = ashr i32 %{}, 31", dw(w3.c)));
    out.push(format!("  %{v}.nd = lshr i32 %{}, 31", dw(w3.c)));
    for (j, w) in g.words.iter().enumerate() {
        out.push(format!("  %{v}.xd{j} = xor i32 %{}, %{v}.sd", dw(w.c)));
    }
    let xds: Vec<String> = (0..4).map(|j| format!("%{v}.xd{j}")).collect();
    out.extend(plus_in(v, "b", "nd", &xds));
    for j in 0..4u32 {
        out.push(format!("  %{v}.r0.{j} = and i32 %{v}.u3, 0"));
    }
    out
}

/// Stage `k` (0..128) lines of [`Op::SdivGen`] group `g`: bit extraction,
/// [`stage4_lines`], and quotient shift.
pub(crate) fn stage_lines_gen(g: &Group, k: u32) -> Vec<String> {
    let v = &g.value;
    let (word, bit) = ((127 - k) / 32, (127 - k) % 32);
    let mut out = Vec::with_capacity(42);
    let e = if bit == 31 {
        format!("%{v}.u{word}")
    } else {
        out.push(format!("  %{v}.e{k} = shl i32 %{v}.u{word}, {}", 31 - bit));
        format!("%{v}.e{k}")
    };
    let rs = [
        format!("%{v}.r{k}.0"),
        format!("%{v}.r{k}.1"),
        format!("%{v}.r{k}.2"),
        format!("%{v}.r{k}.3"),
    ];
    let bs = [
        format!("%{v}.b0"),
        format!("%{v}.b1"),
        format!("%{v}.b2"),
        format!("%{v}.b3"),
    ];
    let rrefs = [
        rs[0].as_str(),
        rs[1].as_str(),
        rs[2].as_str(),
        rs[3].as_str(),
    ];
    let brefs = [
        bs[0].as_str(),
        bs[1].as_str(),
        bs[2].as_str(),
        bs[3].as_str(),
    ];
    out.extend(stage4_lines(v, k, &rrefs, &e, &brefs));
    out.push(if bit == 31 {
        format!("  %{v}.q{k} = lshr i32 %{v}.m{k}, 31")
    } else {
        format!(
            "  %{v}.q{k} = call i32 @llvm.fshl.i32(i32 %{v}.q{}, i32 %{v}.m{k}, i32 1)",
            k - 1
        )
    });
    out
}

/// Sign-restoration epilogue of [`Op::SdivGen`] group `g`.
pub(crate) fn epilogue_gen(g: &Group) -> Vec<String> {
    let v = &g.value;
    let mut out = vec![
        format!("  %{v}.sq = xor i32 %{v}.sn, %{v}.sd"),
        format!("  %{v}.nq = xor i32 %{v}.nn, %{v}.nd"),
    ];
    for (j, w) in g.words.iter().enumerate() {
        out.push(format!(
            "  %{v}.f{j} = xor i32 %{v}.q{}, %{v}.sq",
            127 - 32 * w.off.min(3)
        ));
    }
    let fs: Vec<String> = (0..4).map(|j| format!("%{v}.f{j}")).collect();
    out.extend(plus_in(v, "w", "nq", &fs));
    out
}

/// The 32-bit lines of [`Op::SdivGen`] group `g` (#1730).
pub(crate) fn lines_gen(g: &Group) -> Vec<String> {
    let mut out = preamble_gen(g);
    for k in 0..128u32 {
        out.extend(stage_lines_gen(g, k));
    }
    out.extend(epilogue_gen(g));
    out
}
