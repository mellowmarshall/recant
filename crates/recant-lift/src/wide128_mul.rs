//! Constant multiplication `mul [nuw] [nsw] i128 %a, C` in the four-word
//! reading (`crate::wide128`, `crate::wide128_arith`): schoolbook 32x32
//! partial products of `%a`'s four 32-bit words by the non-zero 32-bit words
//! of `C`, reduced column by column with explicit unsigned carries.
//!
//! recant-smt emits the same lines apart (`llvm_wide128_mul`) and proves them
//! against 128-bit multiplication (`lift_wide128_mul`).

use crate::wide128::word;

/// Emit a 32x32 -> 64 unsigned product of `%x` by constant `k` (`k >= 2`),
/// defining `%{p}.lo` and `%{p}.hi`.
fn emit_mul_u32(out: &mut Vec<String>, p: &str, x: &str, k: u32) {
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
    let (k0, k1) = (k & 0xffff, k >> 16);
    out.push(format!("  %{p}.m00 = mul i32 %{p}.x0, {k0}"));
    out.push(format!("  %{p}.m01 = mul i32 %{p}.x0, {k1}"));
    out.push(format!("  %{p}.m10 = mul i32 %{p}.x1, {k0}"));
    out.push(format!("  %{p}.m11 = mul i32 %{p}.x1, {k1}"));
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

/// The 32-bit lines of `%v = mul [nuw] [nsw] i128 %a, c`.
pub(crate) fn mul(v: &str, a: &str, c: u128) -> Vec<String> {
    if c == 0 {
        return (0..4)
            .map(|j| format!("  %{} = and i32 %{}, 0", word(v, j), word(a, 0)))
            .collect();
    }
    let cs = [
        c as u32,
        (c >> 32) as u32,
        (c >> 64) as u32,
        (c >> 96) as u32,
    ];
    let mut out = Vec::new();
    let mut cols: [Vec<String>; 4] = Default::default();
    for (j, &k) in cs.iter().enumerate() {
        if k == 0 {
            continue;
        }
        for i in 0..(4 - j) {
            let col = i + j;
            let x = word(a, i as u32);
            if k == 1 {
                cols[col].push(x);
                continue;
            }
            let p = format!("{v}.p{i}{j}");
            if col == 3 {
                out.push(format!("  %{p}.lo = mul i32 %{x}, {}", k as i32));
                cols[3].push(format!("{p}.lo"));
            } else {
                emit_mul_u32(&mut out, &p, &x, k);
                cols[col].push(format!("{p}.lo"));
                cols[col + 1].push(format!("{p}.hi"));
            }
        }
    }
    reduce_columns(&mut out, v, a, cols);
    out
}

/// Emit a 32x32 -> 64 unsigned product of two locals `%x` and `%y`,
/// defining `%{p}.lo` and `%{p}.hi`.
fn emit_mul_u32_pair(out: &mut Vec<String>, p: &str, x: &str, y: &str) {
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

/// Reduce partial-product columns `0..4` with explicit unsigned carries.
fn reduce_columns(out: &mut Vec<String>, v: &str, a: &str, mut cols: [Vec<String>; 4]) {
    for col in 0..4 {
        let terms = std::mem::take(&mut cols[col]);
        let dst = word(v, col as u32);
        match terms.as_slice() {
            [] => out.push(format!("  %{dst} = and i32 %{}, 0", word(a, 0))),
            [only] => out.push(format!("  %{dst} = freeze i32 %{only}")),
            _ => {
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
}

/// The 32-bit lines of `%v = mul [nuw] [nsw] i128 %a, %b` where `%a` and `%b`
/// are `sext i32` values (`w0` = source `i32`, `w1..w3` = `ashr w0, 31`):
/// one unsigned 32x32->64 half-word product (`p.lo`, `p.hi`), signed high-word
/// correction `p.hi - (a.w1 & b.w0) - (b.w1 & a.w0)`, and sign extension to
/// words 2 and 3.
pub(crate) fn mul_sext32(v: &str, a: &str, b: &str) -> Vec<String> {
    let mut out = Vec::new();
    let p = format!("{v}.p");
    let (a0, a1) = (word(a, 0), word(a, 1));
    let (b0, b1) = (word(b, 0), word(b, 1));
    emit_mul_u32_pair(&mut out, &p, &a0, &b0);
    out.push(format!("  %{v}.sa = and i32 %{a1}, %{b0}"));
    out.push(format!("  %{v}.sb = and i32 %{b1}, %{a0}"));
    out.push(format!("  %{v}.h0 = sub i32 %{p}.hi, %{v}.sa"));
    out.push(format!("  %{} = sub i32 %{v}.h0, %{v}.sb", word(v, 1)));
    out.push(format!("  %{} = freeze i32 %{p}.lo", word(v, 0)));
    out.push(format!("  %{} = ashr i32 %{}, 31", word(v, 2), word(v, 1)));
    out.push(format!("  %{} = ashr i32 %{}, 31", word(v, 3), word(v, 1)));
    out
}

/// The 32-bit lines of `%v = mul [nuw] [nsw] i128 %a, %b` where `%a` and `%b`
/// are `zext i64` values (`w2 == 0, w3 == 0`): four unsigned 32x32->64
/// half-word products reduced across columns 0..3 with explicit unsigned
/// carries.
pub(crate) fn mul_zext64(v: &str, a: &str, b: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cols: [Vec<String>; 4] = Default::default();
    for i in 0..2u32 {
        for j in 0..2u32 {
            let p = format!("{v}.p{i}{j}");
            let x = word(a, i);
            let y = word(b, j);
            emit_mul_u32_pair(&mut out, &p, &x, &y);
            let col = (i + j) as usize;
            cols[col].push(format!("{p}.lo"));
            cols[col + 1].push(format!("{p}.hi"));
        }
    }
    reduce_columns(&mut out, v, a, cols);
    out
}

/// The 32-bit lines of `%v = mul [nuw] [nsw] i128 %a, %b` for any two
/// values (#1211): the low 128 bits of the product, the ten word products
/// `%a.wi * %b.wj` with `i + j <= 3` (`i` then `j` ascending), each below
/// column 3 a 32x32 -> 64 unsigned product (`p.lo` in column `i + j`,
/// `p.hi` in the next), each in column 3 its low word (`mul i32`),
/// reduced column by column with explicit unsigned carries.
pub(crate) fn mul_pair(v: &str, a: &str, b: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cols: [Vec<String>; 4] = Default::default();
    for i in 0..4u32 {
        for j in 0..(4 - i) {
            let p = format!("{v}.p{i}{j}");
            let (x, y) = (word(a, i), word(b, j));
            let col = (i + j) as usize;
            if col == 3 {
                out.push(format!("  %{p}.lo = mul i32 %{x}, %{y}"));
                cols[3].push(format!("{p}.lo"));
            } else {
                emit_mul_u32_pair(&mut out, &p, &x, &y);
                cols[col].push(format!("{p}.lo"));
                cols[col + 1].push(format!("{p}.hi"));
            }
        }
    }
    reduce_columns(&mut out, v, a, cols);
    out
}
