//! The residual skip connection (#968): `y = Q(DQ(a) + DQ(b))`, where `a`
//! and `b` are both int8 values of the graph, one of them an earlier
//! value read again (the skip), each with its own scale and zero point.
//! ONNX Runtime 1.32.0 runs it as `com.microsoft.QLinearAdd`.
//!
//! **The golden** ([`QAdd::value`]), MLAS's `QLinearAdd`, measured against
//! live ORT on every one of the 65,536 int8 pairs `(a, b)` for 557 sets of
//! scales and zero points with no difference: with `r_a = s_a / s_y` and
//! `r_b = s_b / s_y` in `f32`, the fixed part `f = f32(z_y) - fma(r_a, z_a,
//! f32(r_b * z_b))`, then `t = fma(a, r_a, fma(b, r_b, f))` (`a` the
//! `Add`'s first input), rounded half to even as `cvtps2dq` does (a NaN
//! or a value outside i32 gives `i32::MIN`), and saturated to int8.
//!
//! **The program** reads the output from a 65,536-word ROM table of the
//! golden, indexed by both int8 inputs: `y ^= m[base + 32896 + 256 a +
//! b]` (the private `emit_pool` module), the same statement again to give
//! it back. That is exact for every scale, zero point and half-way case.
//!
//! **The matcher.** The skip is a quantized value with two readers: the
//! next stage and, through a `DequantizeLinear` of the same scale and zero
//! point, the `Add` ([`Skips::scan`]). The chain goes on through the other
//! reader; the `Add`'s edge from the skip is put aside until the chain
//! reaches the `Add` from its other input ([`add`]). Both inputs must have
//! one shape (no broadcast), and a `QuantizeLinear` must follow the `Add`.

use crate::ImportError;
use crate::graph::QParams;
use crate::proto::Node;
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::requant::{QMAX, QMIN};

/// The words of one `Add`'s ROM table: one per int8 pair.
pub const TABLE: usize = 1 << 16;

/// A residual `Add` of two int8 values of `n` elements.
#[derive(Clone, Debug, PartialEq)]
pub struct QAdd {
    /// The `Add`'s inputs in order: each one's value (0 the int8 input,
    /// `v` stage `v - 1`'s output) and its params.
    pub inputs: [(usize, QParams); 2],
    /// The output params.
    pub y: QParams,
    /// The element count of each input and of the output.
    pub n: usize,
}

/// `cvtps2dq`: round half to even; a NaN or a value outside i32 gives
/// `i32::MIN`.
fn cvt(t: f32) -> i32 {
    let r = t.round_ties_even();
    match r >= -(2f32.powi(31)) && r < 2f32.powi(31) {
        true => r as i32,
        false => i32::MIN,
    }
}

impl QAdd {
    fn ratios(&self) -> (f32, f32, f32) {
        let [(_, a), (_, b)] = self.inputs;
        let (ra, rb) = (a.scale / self.y.scale, b.scale / self.y.scale);
        let f = self.y.zero as f32 - ra.mul_add(a.zero as f32, rb * b.zero as f32);
        (ra, rb, f)
    }

    /// The golden of one element: ORT's `QLinearAdd` of the int8 `a` (the
    /// first input) and `b`.
    pub fn value(&self, a: i32, b: i32) -> i32 {
        let (ra, rb, f) = self.ratios();
        let t = (a as f32).mul_add(ra, (b as f32).mul_add(rb, f));
        cvt(t).clamp(QMIN, QMAX)
    }

    /// The ROM table: entry `256 (a + 128) + (b + 128)` is
    /// [`QAdd::value`]`(a, b)`.
    pub fn table(&self) -> Vec<i32> {
        let (ra, rb, f) = self.ratios();
        let mut out = Vec::with_capacity(TABLE);
        for a in QMIN..=QMAX {
            let af = a as f32;
            for b in QMIN..=QMAX {
                let t = af.mul_add(ra, (b as f32).mul_add(rb, f));
                out.push(cvt(t).clamp(QMIN, QMAX));
            }
        }
        out
    }
}

/// An earlier quantized value read again by a residual `Add`.
struct Skip {
    /// The float value the `Add` reads (a `DequantizeLinear`'s output).
    float: String,
    /// The value and its params.
    value: (usize, QParams),
    /// Its shape (dims after the batch).
    dims: Vec<usize>,
}

/// The skips the chain has passed.
#[derive(Default)]
pub(crate) struct Skips(Vec<Skip>);

impl Skips {
    /// Put aside each residual `Add` that reads the quantized value `q`
    /// (value `value`, params `p`, shape `dims`) through a
    /// `DequantizeLinear`, when `q` has more than one reader: each one but
    /// the chain's own. A value read twice but not by an `Add` is refused.
    pub(crate) fn scan<'g>(
        &mut self,
        mt: &mut Matcher<'g>,
        q: &'g str,
        (value, p): (usize, QParams),
        dims: &[usize],
    ) -> Result<(), ImportError> {
        let g = mt.g;
        let mut uses: Vec<(Option<usize>, usize)> = Vec::new();
        for r in mt.live(q) {
            let n = &g.nodes[r];
            let readers = match (n.op == "DequantizeLinear", n.outputs.first()) {
                (true, Some(f)) => mt.live(f),
                _ => Vec::new(),
            };
            match readers.is_empty() {
                true => uses.push((None, r)),
                false => uses.extend(readers.into_iter().map(|u| (Some(r), u))),
            }
        }
        if uses.len() < 2 {
            return Ok(());
        }
        let is_add = |(d, u): &(Option<usize>, usize)| d.is_some() && g.nodes[*u].op == "Add";
        let (adds, chain): (Vec<_>, Vec<_>) = uses.into_iter().partition(is_add);
        let [(chain_dq, _)] = chain.as_slice() else {
            return refuse(format!(
                "{q:?} has {} readers that are not a residual Add, not one",
                chain.len()
            ));
        };
        for (d, add) in adds {
            let d = d.unwrap_or_default();
            let dq = &g.nodes[d];
            if mt.qdq(dq)? != p {
                return refuse(format!(
                    "{} params differ from its QuantizeLinear's",
                    label(dq)
                ));
            }
            let f = output(dq)?;
            match *chain_dq == Some(d) {
                true => mt.defer(f, add),
                false => {
                    mt.defer(q, d);
                    mt.used[d] = true;
                }
            }
            self.0.push(Skip {
                float: f.to_string(),
                value: (value, p),
                dims: dims.to_vec(),
            });
        }
        Ok(())
    }
}

/// The residual `Add` `n`, reached from the chain's float value `f` (of
/// value `v` with params `a` and shape `dims`): the stage, its output's
/// `QuantizeLinear` and the output params.
pub(crate) fn add<'g>(
    mt: &mut Matcher<'g>,
    skips: &Skips,
    n: &'g Node,
    (f, v, a): (&str, usize, QParams),
    dims: &[usize],
) -> Result<(QAdd, &'g Node), ImportError> {
    if let Some(at) = n.attrs.first() {
        return Err(attr(n, &at.name, "an Add has no attributes"));
    }
    let [i0, i1] = [&n.inputs[0], &n.inputs[1]];
    if i0 == i1 {
        return refuse(format!("{} adds a value to itself", label(n)));
    }
    let other = if i0 == f { i1 } else { i0 };
    let Some(skip) = skips.0.iter().find(|s| s.float == *other) else {
        return refuse(format!(
            "{}: {other:?} is not a DequantizeLinear of an earlier int8 value",
            label(n)
        ));
    };
    if skip.dims != dims {
        return refuse(format!(
            "{}: residual shapes {:?} and {dims:?} differ",
            label(n),
            skip.dims
        ));
    }
    let inputs = match i0 == f {
        true => [(v, a), skip.value],
        false => [skip.value, (v, a)],
    };
    let q = mt.sole(output(n)?)?;
    if q.op != "QuantizeLinear" {
        return refuse(format!("{} does not end in QuantizeLinear", label(n)));
    }
    let y = mt.qdq(q)?;
    let t = QAdd {
        inputs,
        y,
        n: dims.iter().product(),
    };
    let (ra, rb, fixed) = t.ratios();
    if ![ra, rb].iter().all(|r| r.is_finite() && *r > 0.0) || !fixed.is_finite() {
        return refuse(format!(
            "{}: requantization ratios {ra} and {rb} are not finite and positive",
            label(n)
        ));
    }
    Ok((t, q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qp(scale: f32, zero: i32) -> QParams {
        QParams { scale, zero }
    }

    #[test]
    fn table_matches_value_for_all_int8_pairs() {
        let add = QAdd {
            inputs: [(0, qp(0.125, -5)), (1, qp(0.375, 11))],
            y: qp(0.25, -3),
            n: 4,
        };
        let table = add.table();
        assert_eq!(table.len(), TABLE);
        for a in QMIN..=QMAX {
            for b in QMIN..=QMAX {
                let idx = ((a - QMIN) * 256 + (b - QMIN)) as usize;
                assert_eq!(table[idx], add.value(a, b));
            }
        }
    }
}
