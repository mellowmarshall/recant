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
//! weight has no MAC either.
//!
//! **MaxPool.** The output word `o` is 0 on entry. Of the window's inputs
//! `v_0 .. v_m-1`, exactly one is the first greatest: `v_i` with
//! `v_i >$ v_j` for each `j < i` and `v_i >=$ v_j` for each `j > i`
//! (signed compares, as int8 words are two's complement). For each `i`,
//! `if c_i then o += v_i else skip fi c_i` adds it; `c_i` reads only the
//! inputs, which the stage never writes, so the exit assertion is the
//! entry condition and the statement runs backward as `o -= v_i`. The
//! stage needs no scratch word.

use crate::emit::Bases;
use crate::graph::QLayer;

/// The MAC statements of output `j` of `layer` (folded weights `w`, ROM
/// bases `b`), reading the input words `ins`: `acc` starts at the folded
/// bias and adds `x_i * w'_t` for each tap with a nonzero weight.
pub(crate) fn mac(layer: &QLayer, j: usize, w: &[i32], b: Bases, ins: &[String]) -> Vec<String> {
    let mut out = vec![format!("acc ^= m[{}]", b.b as usize + j)];
    for (i, t) in layer.taps(j) {
        if w[t] != 0 {
            let a = b.w as usize + t;
            out.push(format!("t ^= m[{a}]; acc += {} * t; t ^= m[{a}]", ins[i]));
        }
    }
    out
}

/// The selection of the greatest of the words `v` into the zero word `o`.
pub(crate) fn select(o: &str, v: &[&str]) -> Vec<String> {
    if let [only] = v {
        return vec![format!("{o} += {only}")];
    }
    (0..v.len())
        .map(|i| {
            let c: Vec<String> = (0..v.len())
                .filter(|j| *j != i)
                .map(|j| match j < i {
                    true => format!("({} >$ {})", v[i], v[j]),
                    false => format!("({} >=$ {})", v[i], v[j]),
                })
                .collect();
            let c = c.join(" & ");
            format!("if {c} then {o} += {} else skip fi {c}", v[i])
        })
        .collect()
}
