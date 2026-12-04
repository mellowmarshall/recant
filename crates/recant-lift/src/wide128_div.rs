//! The four-word reading's division (#1224, `crate::wide128_arith`):
//! `%v = sdiv i128 %n, %d` with `%d` a `zext i32` value, `q16::div`'s
//! `round_div(a << 16, |b|)` quotient (`div_euclid` of a positive
//! divisor, inlined). The divisor is one word, `%d.w0` (`%d`'s words 1 to
//! 3 are 0); LLVM's `sdiv` by 0 is undefined behaviour, so the lines need
//! no meaning there.
//!
//! A restoring division of the magnitude `|n|`, one bit per stage, from
//! bit 127 down, all 32-bit lines (`%v.` prefixes each name):
//!
//! ```text
//! |n|:     s = ashr n.w3, 31;  n = lshr n.w3, 31;  xj = xor n.wj, s
//!          u0 = add x0, n;  then for j = 0 to 2:
//!          uj.c = icmp ult uj, C (C = n for j = 0, else u(j-1).z)
//!          uj.z = zext uj.c;  u(j+1) = add x(j+1), uj.z
//! stage k = 0 to 127, bit i = 127 - k of word J = i / 32 (b = i % 32):
//!          E = uJ (b = 31), else ek = shl uJ, 31 - b
//!   k = 0: y0 = lshr E, 31;  g0 = icmp uge y0, d.w0
//!   k > 0: yk = fshl rk, E, 1;  hk = icmp slt rk, 0
//!          ak = icmp uge yk, d.w0;  gk = or hk, ak
//!          mk = sext gk;  tk = and mk, d.w0;  r(k+1) = sub yk, tk
//!          qk = lshr mk, 31 (b = 31), else fshl q(k-1), mk, 1
//! sign:    fj = xor q(127 - 32j), s;  w0 = add f0, n;  then for j = 0
//!          to 2: wj.c = icmp ult wj, C (n, else w(j-1).z);
//!          wj.z = zext wj.c;  w(j+1) = add f(j+1), wj.z
//! ```
//!
//! The remainder `rk` of each stage is below `d.w0`, so `2 rk + 1` has 33
//! bits: `hk`, the top bit of `rk`, is the 33rd bit of `yk`, and then the
//! stage subtracts (`2 rk + 1 - d.w0` fits a word). The word `qk` of
//! stage `k` is bits `i` to `i + 31 - b` of the quotient of `|n|`; word
//! `J` is `q(127 - 32J)`. `sdiv` rounds toward zero: the quotient of the
//! magnitude, negated when `n < 0` (`i128::MIN` is `2^127` unsigned, and
//! a positive divisor cannot overflow). recant-smt writes the same lines
//! apart (`llvm_wide128_div`) and proves them by word-wise long division
//! (`lift_wide128_div`).

use crate::wide128::word;

/// The four lines of a carry chain `z = x + carry`, words 0 to 3 named
/// `%{v}.{out}j`, from words `x(j)` and the carry in `%{v}.n`.
fn carry(v: &str, out: &str, x: impl Fn(u32) -> String) -> Vec<String> {
    let mut ls = vec![format!("  %{v}.{out}0 = add i32 {}, %{v}.n", x(0))];
    for j in 0..3 {
        let cin = match j {
            0 => format!("%{v}.n"),
            _ => format!("%{v}.{out}{}.z", j - 1),
        };
        ls.push(format!(
            "  %{v}.{out}{j}.c = icmp ult i32 %{v}.{out}{j}, {cin}"
        ));
        ls.push(format!(
            "  %{v}.{out}{j}.z = zext i1 %{v}.{out}{j}.c to i32"
        ));
        ls.push(format!(
            "  %{v}.{out}{} = add i32 {}, %{v}.{out}{j}.z",
            j + 1,
            x(j + 1)
        ));
    }
    ls
}

/// The 32-bit lines of `%v = sdiv i128 %n, %d`, `%d` a `zext i32` value
/// (module docs).
pub(crate) fn sdiv(v: &str, n: &str, d: &str) -> Vec<String> {
    let dw = format!("%{}", word(d, 0));
    let mut out = vec![
        format!("  %{v}.s = ashr i32 %{}, 31", word(n, 3)),
        format!("  %{v}.n = lshr i32 %{}, 31", word(n, 3)),
    ];
    out.extend((0..4).map(|j| format!("  %{v}.x{j} = xor i32 %{}, %{v}.s", word(n, j))));
    out.extend(carry(v, "u", |j| format!("%{v}.x{j}")));
    for k in 0..128u32 {
        let i = 127 - k;
        let (big, b) = (i / 32, i % 32);
        let e = match b {
            31 => format!("%{v}.u{big}"),
            _ => {
                out.push(format!("  %{v}.e{k} = shl i32 %{v}.u{big}, {}", 31 - b));
                format!("%{v}.e{k}")
            }
        };
        if k == 0 {
            out.push(format!("  %{v}.y0 = lshr i32 {e}, 31"));
            out.push(format!("  %{v}.g0 = icmp uge i32 %{v}.y0, {dw}"));
        } else {
            out.push(format!(
                "  %{v}.y{k} = call i32 @llvm.fshl.i32(i32 %{v}.r{k}, i32 {e}, i32 1)"
            ));
            out.push(format!("  %{v}.h{k} = icmp slt i32 %{v}.r{k}, 0"));
            out.push(format!("  %{v}.a{k} = icmp uge i32 %{v}.y{k}, {dw}"));
            out.push(format!("  %{v}.g{k} = or i1 %{v}.h{k}, %{v}.a{k}"));
        }
        out.push(format!("  %{v}.m{k} = sext i1 %{v}.g{k} to i32"));
        out.push(format!("  %{v}.t{k} = and i32 %{v}.m{k}, {dw}"));
        out.push(format!("  %{v}.r{} = sub i32 %{v}.y{k}, %{v}.t{k}", k + 1));
        out.push(match b {
            31 => format!("  %{v}.q{k} = lshr i32 %{v}.m{k}, 31"),
            _ => format!(
                "  %{v}.q{k} = call i32 @llvm.fshl.i32(i32 %{v}.q{}, i32 %{v}.m{k}, i32 1)",
                k - 1
            ),
        });
    }
    out.extend((0..4).map(|j| format!("  %{v}.f{j} = xor i32 %{v}.q{}, %{v}.s", 127 - 32 * j)));
    out.extend(carry(v, "w", |j| format!("%{v}.f{j}")));
    out
}
