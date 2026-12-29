//! The emitter's per-output statements: a layer output's MACs over its
//! taps (compile-time im2col for a convolution) and a MaxPool output's
//! reversible selection. [`crate::emit`] assembles them into procedures.
//!
//! **MACs.** Output `j` of a layer reads its taps ([`QLayer::taps`]):
//! fixed store words (Tier 1) times fixed ROM weights (Tier 2). A dense
//! layer reads every input; a convolution reads its window's in-input
//! pixels only. A padded pixel holds the input zero point `za`, so its
//! `(x - za)` is 0 and it adds nothing: it has no MAC, and the folded bias
//! (`crate::requant::folded`) sums only the in-input taps. A zero folded
//! weight has no MAC either, and folded taps (convolutions, linear/RevNet/
//! attention/transformer projections, and TCNs) specialize unit (`±1`) and
//! power-of-two (`±2^k`) coefficients to reversible add/subtract and shift
//! updates without ROM reads.
//!
//! **MaxPool.** The output word `o` is 0 on entry. Of the window's inputs
//! `v_0 .. v_m-1`, exactly one is the first greatest: `v_i` with
//! `v_i >$ v_j` for each `j < i` and `v_i >=$ v_j` for each `j > i`
//! (signed compares, as int8 words are two's complement). For each `i`,
//! `if c_i then o += v_i else skip fi c_i` adds it; `c_i` reads only the
//! inputs, which the stage never writes, so the exit assertion is the
//! entry condition and the statement runs backward as `o -= v_i`. The
//! stage needs no scratch word.

use crate::emit::{Bases, ProcWriter};
use crate::graph::QLayer;
use std::fmt::Write;

/// The MAC statements of output `j` of `layer` (folded weights `w`, ROM
/// bases `b`), reading the input words `ins`: `acc` starts at the folded
/// bias and accumulates `x_i * w'_t` for each nonzero tap. Convolution taps
/// specialize unit (`±1`) and power-of-two (`±2^k`) folded weights to
/// reversible add/subtract and left-shift updates without ROM reads; legacy
/// dense stages keep the ROM MAC form.
pub(crate) fn write_mac(
    pw: &mut ProcWriter<'_>,
    layer: &QLayer,
    j: usize,
    w: &[u32],
    b: Bases,
    ins: &[String],
) {
    pw.stmt(format_args!("acc ^= m[{}]", b.b as usize + j));
    layer.for_each_tap(j, |i, t| {
        let a = b.w as usize + t;
        if layer.conv.is_some() {
            write_folded_tap(pw, &ins[i], a, w[t]);
        } else if w[t] != 0 {
            write_rom_tap(pw, &ins[i], a);
        }
    });
}

pub(crate) fn write_folded_tap(pw: &mut ProcWriter<'_>, x: &str, a: usize, weight: u32) {
    match weight {
        0 => {}
        1 => pw.stmt(format_args!("acc += {x}")),
        u32::MAX => pw.stmt(format_args!("acc -= {x}")),
        w if w.is_power_of_two() => {
            pw.stmt(format_args!("acc += {x} << {}", w.trailing_zeros()));
        }
        w if w.wrapping_neg().is_power_of_two() => {
            pw.stmt(format_args!(
                "acc -= {x} << {}",
                w.wrapping_neg().trailing_zeros()
            ));
        }
        _ => write_rom_tap(pw, x, a),
    }
}

fn write_rom_tap(pw: &mut ProcWriter<'_>, x: &str, a: usize) {
    pw.stmt(format_args!("t ^= m[{a}]; acc += {x} * t; t ^= m[{a}]"));
}

fn write_cond(out: &mut String, v: &[&str], i: usize) {
    let mut first = true;
    for (j, vj) in v.iter().enumerate() {
        if j == i {
            continue;
        }
        if !first {
            out.push_str(" & ");
        }
        first = false;
        let op = if j < i { ">$" } else { ">=$" };
        let _ = write!(out, "({} {op} {vj})", v[i]);
    }
}

/// The selection of the greatest of the words `v` into the zero word `o`.
pub(crate) fn write_select(pw: &mut ProcWriter<'_>, o: &str, v: &[&str], cond: &mut String) {
    if let [only] = v {
        pw.stmt(format_args!("{o} += {only}"));
        return;
    }
    for (i, vi) in v.iter().enumerate() {
        cond.clear();
        write_cond(cond, v, i);
        let out = pw.next_stmt();
        let _ = write!(out, "if {cond} then {o} += {vi} else skip fi {cond}");
    }
}
