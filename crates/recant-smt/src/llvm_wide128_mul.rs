//! Constant multiplication `mul [nuw] [nsw] i128 %a, C` in the checker's
//! independent four-word reading, written apart from
//! `recant_lift::wide128_mul`: each non-zero 32-bit word of `C` multiplies
//! each 32-bit word of `%a` whose column fits in 128 bits, then columns 0..3
//! sum with explicit unsigned carries into the next column.
//! `crate::lift_wide128_mul` proves each group against 128-bit `bvmul`.

use crate::llvm_wide128::{Group, Op, Word};

/// Build the four-word group for `%v = mul [nuw] [nsw] i128 %a, c`.
pub(crate) fn group(v: &str, a: &str, c: u128) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{a}.w{j}"),
            off: j,
            c: (c >> (32 * j)) as u32,
        })
        .collect();
    Group {
        op: Op::Mul(c),
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

/// Emit a 32x32 -> 64 product of `%x` by constant `k >= 2` into `%{p}.lo` / `%{p}.hi`.
fn mul32x32(out: &mut Vec<String>, p: &str, x: &str, k: u32) {
    out.push(format!("  %{p}.x0 = and i32 %{x}, 65535"));
    out.push(format!("  %{p}.x1 = lshr i32 %{x}, 16"));
    if k <= 0xffff {
        out.push(format!("  %{p}.m0 = mul i32 %{p}.x0, {k}"));
        out.push(format!("  %{p}.m1 = mul i32 %{p}.x1, {k}"));
        out.push(format!("  %{p}.c0 = lshr i32 %{p}.m0, 16"));
        out.push(format!("  %{p}.mid = add i32 %{p}.m1, %{p}.c0"));
        out.push(format!("  %{p}.s0 = shl i32 %{p}.mid, 16"));
        out.push(format!("  %{p}.l0 = and i32 %{p}.m0, 65535"));
        out.push(format!("  %{p}.lo = or i32 %{p}.s0, %{p}.l0"));
        out.push(format!("  %{p}.hi = lshr i32 %{p}.mid, 16"));
        return;
    }
    let lo = k & 0xffff;
    let hi = k >> 16;
    out.push(format!("  %{p}.m00 = mul i32 %{p}.x0, {lo}"));
    out.push(format!("  %{p}.m01 = mul i32 %{p}.x0, {hi}"));
    out.push(format!("  %{p}.m10 = mul i32 %{p}.x1, {lo}"));
    out.push(format!("  %{p}.m11 = mul i32 %{p}.x1, {hi}"));
    out.push(format!("  %{p}.c0 = lshr i32 %{p}.m00, 16"));
    out.push(format!("  %{p}.h01 = and i32 %{p}.m01, 65535"));
    out.push(format!("  %{p}.h10 = and i32 %{p}.m10, 65535"));
    out.push(format!("  %{p}.mid0 = add i32 %{p}.c0, %{p}.h01"));
    out.push(format!("  %{p}.mid = add i32 %{p}.mid0, %{p}.h10"));
    out.push(format!("  %{p}.s0 = shl i32 %{p}.mid, 16"));
    out.push(format!("  %{p}.l0 = and i32 %{p}.m00, 65535"));
    out.push(format!("  %{p}.lo = or i32 %{p}.s0, %{p}.l0"));
    out.push(format!("  %{p}.u01 = lshr i32 %{p}.m01, 16"));
    out.push(format!("  %{p}.u10 = lshr i32 %{p}.m10, 16"));
    out.push(format!("  %{p}.u13 = lshr i32 %{p}.mid, 16"));
    out.push(format!("  %{p}.hi0 = add i32 %{p}.m11, %{p}.u01"));
    out.push(format!("  %{p}.hi1 = add i32 %{p}.hi0, %{p}.u10"));
    out.push(format!("  %{p}.hi = add i32 %{p}.hi1, %{p}.u13"));
}

/// The 32-bit lines of an `Op::Mul(c)` group.
pub(crate) fn lines(g: &Group, c: u128) -> Vec<String> {
    let (v, a) = (g.value.as_str(), g.operand.as_str());
    if c == 0 {
        return g
            .words
            .iter()
            .map(|w| format!("  %{} = and i32 %{a}.w0, 0", w.name))
            .collect();
    }
    let mut out = Vec::new();
    let mut cols: [Vec<String>; 4] = Default::default();
    for (j, w) in g.words.iter().enumerate() {
        let k = w.c;
        if k == 0 {
            continue;
        }
        for i in 0..(4 - j) {
            let col = i + j;
            let src = format!("{a}.w{i}");
            if k == 1 {
                cols[col].push(src);
                continue;
            }
            let p = format!("{v}.p{i}{j}");
            if col == 3 {
                out.push(format!("  %{p}.lo = mul i32 %{src}, {}", k as i32));
                cols[3].push(format!("{p}.lo"));
            } else {
                mul32x32(&mut out, &p, &src, k);
                cols[col].push(format!("{p}.lo"));
                cols[col + 1].push(format!("{p}.hi"));
            }
        }
    }
    reduce_cols(&mut out, g, cols);
    out
}

/// Build the four-word group for `%v = mul [nuw] [nsw] i128 %a, %b`.
pub(crate) fn group_pair(v: &str, a: &str, b: &str) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{a}.w{j}"),
            off: j,
            c: j,
        })
        .collect();
    Group {
        op: Op::MulPair(b.to_string()),
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

/// Emit a 32x32 -> 64 product of two locals `%x` and `%y` into `%{p}.lo` / `%{p}.hi`.
fn mul32x32_pair(out: &mut Vec<String>, p: &str, x: &str, y: &str) {
    out.push(format!("  %{p}.x0 = and i32 %{x}, 65535"));
    out.push(format!("  %{p}.x1 = lshr i32 %{x}, 16"));
    out.push(format!("  %{p}.y0 = and i32 %{y}, 65535"));
    out.push(format!("  %{p}.y1 = lshr i32 %{y}, 16"));
    out.push(format!("  %{p}.m00 = mul i32 %{p}.x0, %{p}.y0"));
    out.push(format!("  %{p}.m01 = mul i32 %{p}.x0, %{p}.y1"));
    out.push(format!("  %{p}.m10 = mul i32 %{p}.x1, %{p}.y0"));
    out.push(format!("  %{p}.m11 = mul i32 %{p}.x1, %{p}.y1"));
    out.push(format!("  %{p}.c0 = lshr i32 %{p}.m00, 16"));
    out.push(format!("  %{p}.h01 = and i32 %{p}.m01, 65535"));
    out.push(format!("  %{p}.h10 = and i32 %{p}.m10, 65535"));
    out.push(format!("  %{p}.mid0 = add i32 %{p}.c0, %{p}.h01"));
    out.push(format!("  %{p}.mid = add i32 %{p}.mid0, %{p}.h10"));
    out.push(format!("  %{p}.s0 = shl i32 %{p}.mid, 16"));
    out.push(format!("  %{p}.l0 = and i32 %{p}.m00, 65535"));
    out.push(format!("  %{p}.lo = or i32 %{p}.s0, %{p}.l0"));
    out.push(format!("  %{p}.u01 = lshr i32 %{p}.m01, 16"));
    out.push(format!("  %{p}.u10 = lshr i32 %{p}.m10, 16"));
    out.push(format!("  %{p}.u13 = lshr i32 %{p}.mid, 16"));
    out.push(format!("  %{p}.hi0 = add i32 %{p}.m11, %{p}.u01"));
    out.push(format!("  %{p}.hi1 = add i32 %{p}.hi0, %{p}.u10"));
    out.push(format!("  %{p}.hi = add i32 %{p}.hi1, %{p}.u13"));
}

fn reduce_cols(out: &mut Vec<String>, g: &Group, mut cols: [Vec<String>; 4]) {
    let (v, a) = (g.value.as_str(), g.operand.as_str());
    for col in 0..4 {
        let terms = std::mem::take(&mut cols[col]);
        let dst = &g.words[col].name;
        if terms.is_empty() {
            out.push(format!("  %{dst} = and i32 %{a}.w0, 0"));
        } else if terms.len() == 1 {
            out.push(format!("  %{dst} = freeze i32 %{}", terms[0]));
        } else {
            let mut acc = terms[0].clone();
            let last = terms.len() - 1;
            for (idx, term) in terms.iter().enumerate().skip(1) {
                let sum = if idx == last {
                    dst.clone()
                } else {
                    format!("{v}.c{col}.s{idx}")
                };
                out.push(format!("  %{sum} = add i32 %{acc}, %{term}"));
                if col < 3 {
                    out.push(format!(
                        "  %{v}.c{col}.b{idx} = icmp ult i32 %{sum}, %{acc}"
                    ));
                    out.push(format!(
                        "  %{v}.c{col}.k{idx} = zext i1 %{v}.c{col}.b{idx} to i32"
                    ));
                    cols[col + 1].push(format!("{v}.c{col}.k{idx}"));
                }
                acc = sum;
            }
        }
    }
}

/// The 32-bit lines of an `Op::MulPair(b)` group (both operands `sext i32`).
pub(crate) fn lines_pair(g: &Group, b: &str) -> Vec<String> {
    let (v, a) = (g.value.as_str(), g.operand.as_str());
    let mut out = Vec::new();
    let p = format!("{v}.p");
    let (a0, a1) = (format!("{a}.w0"), format!("{a}.w1"));
    let (b0, b1) = (format!("{b}.w0"), format!("{b}.w1"));
    mul32x32_pair(&mut out, &p, &a0, &b0);
    out.push(format!("  %{v}.sa = and i32 %{a1}, %{b0}"));
    out.push(format!("  %{v}.sb = and i32 %{b1}, %{a0}"));
    out.push(format!("  %{v}.h0 = sub i32 %{p}.hi, %{v}.sa"));
    out.push(format!("  %{v}.w1 = sub i32 %{v}.h0, %{v}.sb"));
    out.push(format!("  %{v}.w0 = freeze i32 %{p}.lo"));
    out.push(format!("  %{v}.w2 = ashr i32 %{v}.w1, 31"));
    out.push(format!("  %{v}.w3 = ashr i32 %{v}.w1, 31"));
    out
}

/// Build the four-word group for `%v = mul [nuw] [nsw] i128 %a, %b` (`zext i64`).
pub(crate) fn group_u64_pair(v: &str, a: &str, b: &str) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{a}.w{j}"),
            off: j,
            c: j,
        })
        .collect();
    Group {
        op: Op::MulU64Pair(b.to_string()),
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

/// The 32-bit lines of an `Op::MulU64Pair(b)` group (both operands `zext i64`).
pub(crate) fn lines_u64_pair(g: &Group, b: &str) -> Vec<String> {
    let (v, a) = (g.value.as_str(), g.operand.as_str());
    let mut out = Vec::new();
    let mut cols: [Vec<String>; 4] = Default::default();
    for i in 0..2u32 {
        for j in 0..2u32 {
            let p = format!("{v}.p{i}{j}");
            let x = format!("{a}.w{i}");
            let y = format!("{b}.w{j}");
            mul32x32_pair(&mut out, &p, &x, &y);
            let col = (i + j) as usize;
            cols[col].push(format!("{p}.lo"));
            cols[col + 1].push(format!("{p}.hi"));
        }
    }
    reduce_cols(&mut out, g, cols);
    out
}

/// Build the four-word group for `%v = mul [nuw] [nsw] i128 %a, %b` of any
/// two values (#1211): word `j`'s `from` is `%a`'s word `j` and its `c`
/// `%b`'s word `j` (the operands' words by column), `off` its column.
pub(crate) fn group_gen(v: &str, a: &str, b: &str) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{a}.w{j}"),
            off: j,
            c: j,
        })
        .collect();
    Group {
        op: Op::MulGen(b.to_string()),
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

/// The 32-bit lines of an `Op::MulGen(b)` group: the low 128 bits of the
/// product, the ten word products `x_i * y_j` with `i + j <= 3` (`i` then
/// `j` ascending; `x_i` word `i`'s `from`, `y_j` `%b`'s word `c` of word
/// `j`), each below column 3 a 32x32 -> 64 product (`p.lo` in column `i +
/// j`, `p.hi` in the next), each in column 3 its low word (`mul i32`),
/// the columns summed with explicit unsigned carries.
pub(crate) fn lines_gen(g: &Group, b: &str) -> Vec<String> {
    let v = g.value.as_str();
    let mut out = Vec::new();
    let mut cols: [Vec<String>; 4] = Default::default();
    for (i, wi) in g.words.iter().enumerate() {
        for (j, wj) in g.words.iter().enumerate().take(4 - i) {
            let p = format!("{v}.p{i}{j}");
            let (x, y) = (wi.from.as_str(), format!("{b}.w{}", wj.c));
            if i + j == 3 {
                out.push(format!("  %{p}.lo = mul i32 %{x}, %{y}"));
                cols[3].push(format!("{p}.lo"));
            } else {
                mul32x32_pair(&mut out, &p, x, &y);
                cols[i + j].push(format!("{p}.lo"));
                cols[i + j + 1].push(format!("{p}.hi"));
            }
        }
    }
    reduce_cols(&mut out, g, cols);
    out
}
