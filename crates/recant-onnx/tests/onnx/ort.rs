//! The Rust golden ([`recant_onnx::requant`]) against ONNX Runtime 1.32.0,
//! bit for bit: every committed row's input quantization, every layer's
//! int8 output and the dequantized output; the step tables against the
//! golden over each layer's whole reachable accumulator range; and the
//! exact-tie probe, where ORT rounds half to even and TFLite's fixed-point
//! double rounding (`recant_workloads::quant`) does not.

use crate::{CHAIN_ORT, DIGITS_ORT, Row, TIE_ORT, chain, digits, layers, rows, tie};
use recant_onnx::Imported;
use recant_onnx::graph::Stage;
use recant_onnx::requant::{accumulate, dequantize, quantize, requant, stage, step};
use recant_workloads::quant::{Activation, Requant, requantize};

/// Check one row through the golden and the step tables; the number of
/// int8 values compared.
pub(crate) fn check_row(m: &Imported, r: &Row) -> usize {
    let net = &m.net;
    let xq: Vec<i32> =
        r.x.iter()
            .map(|x| quantize(*x, net.input.scale, net.input.zero))
            .collect();
    assert_eq!(xq, r.q[0], "{} {}: QuantizeLinear", r.kind, r.id);
    let mut a = xq;
    for (l, s) in net.stages.iter().enumerate() {
        let by_table: Option<Vec<i32>> = match s {
            Stage::Layer(layer) => Some(
                accumulate(layer, &a)
                    .iter()
                    .map(|acc| step(&m.rom.tables[l], *acc as i32))
                    .collect(),
            ),
            Stage::MaxPool(_) => None,
        };
        a = stage(s, &a);
        assert_eq!(a, r.q[l + 1], "{} {}: stage {l}", r.kind, r.id);
        if let Some(t) = by_table {
            assert_eq!(t, a, "{} {}: stage {l} step table", r.kind, r.id);
        }
    }
    let y: Vec<u32> = a
        .iter()
        .map(|q| dequantize(*q, net.output.scale, net.output.zero).to_bits())
        .collect();
    let want: Vec<u32> = r.y.iter().map(|v| v.to_bits()).collect();
    assert_eq!(y, want, "{} {}: DequantizeLinear", r.kind, r.id);
    r.q.iter().map(Vec::len).sum()
}

#[test]
fn golden_matches_ort_on_every_digits_row() {
    let m = digits();
    let rs = rows(DIGITS_ORT);
    let tests = rs.iter().filter(|r| r.kind == "test").count();
    assert_eq!(
        (tests, rs.len()),
        (100, 101),
        "100 test images and the QuantizeLinear tie probe"
    );
    let values: usize = rs.iter().map(|r| check_row(&m, r)).sum();
    assert_eq!(values, 101 * (64 + 64 + 32 + 10 - 64));
    // the quantized model's accuracy on the committed images, as ORT's
    let right = rs
        .iter()
        .filter(|r| r.label.is_some_and(|l| argmax(&r.q[2]) == l))
        .count();
    assert_eq!(right, 97, "ORT's argmax on the 100 committed test images");
}

fn argmax(v: &[i32]) -> usize {
    let best = v.iter().max().expect("an output");
    v.iter().position(|x| x == best).expect("present")
}

/// The chain probe: a Reshape, a `DQ -> Flatten -> Q` pair, `MatMul` +
/// `Add` + `Relu` (fused by ORT into `QGemm`) and a `QLinearMatMul`.
#[test]
fn golden_matches_ort_on_every_chain_row() {
    let m = chain();
    let shape: Vec<_> = layers(&m).iter().map(|l| (l.n, l.k, l.relu)).collect();
    assert_eq!(shape, [(5, 6, true), (3, 5, false)]);
    let rs = rows(CHAIN_ORT);
    let values: usize = rs.iter().map(|r| check_row(&m, r)).sum();
    assert_eq!((rs.len(), values), (40, 40 * (6 + 5 + 3)));
}

/// The probe row: x / x_scale is an exact half for every element, so ORT's
/// `QuantizeLinear` rounds each to even.
#[test]
fn quantize_linear_ties_round_half_to_even_as_ort() {
    let m = digits();
    let probe = rows(DIGITS_ORT)
        .into_iter()
        .find(|r| r.kind == "probe")
        .expect("probe row");
    let net = &m.net;
    for (k, (x, q)) in probe.x.iter().zip(&probe.q[0]).enumerate() {
        assert_eq!(
            x / net.input.scale,
            k as f32 + 0.5,
            "element {k} is an exact half"
        );
        let even = 2 * ((k as i32 + 1) / 2);
        assert_eq!(
            *q,
            even + net.input.zero,
            "ORT rounds element {k} half to even"
        );
        assert_eq!(quantize(*x, net.input.scale, net.input.zero), *q);
    }
}

/// Each threshold is the least reachable accumulator of its step, so with
/// the golden's monotonicity the table equals the golden on the whole
/// range; and a sweep of the whole range confirms it.
#[test]
fn step_tables_equal_the_golden_on_every_reachable_accumulator() {
    let mut swept = 0u64;
    for m in [digits(), tie(), chain()] {
        for (i, l) in layers(&m).into_iter().enumerate() {
            let (lo, hi) = recant_onnx::requant::acc_range(l, i).expect("in range");
            let t = &m.rom.tables[i];
            let g = |a: i32| requant(a, l.s_f32, l.zy, l.relu);
            assert!(t.windows(2).all(|w| w[0] <= w[1]), "ascending");
            for (k, tk) in t.iter().enumerate() {
                let want = -128 + k as i32 + 1;
                match *tk {
                    i32::MIN => assert!(g(lo) >= want),
                    v if v == hi + 1 => assert!(g(hi) < want),
                    v => assert!(
                        v > lo && g(v) >= want && g(v - 1) < want,
                        "layer {i} step {k}"
                    ),
                }
            }
            for a in lo..=hi {
                assert_eq!(step(t, a), g(a), "layer {i} acc {a}");
            }
            swept += (hi - lo) as u64 + 1;
        }
    }
    assert_eq!(
        swept, 765_425,
        "accumulators swept: three models, every layer"
    );
}

/// The tie model's requantization scale is 0.5, so every odd accumulator
/// is an exact half. ORT rounds each half to even; TFLite's
/// `MultiplyByQuantizedMultiplier` (gemmlowp's doubling high multiply with
/// its round-half-up nudge, M = 0.5 being 2^30 * 2^-31) rounds every half
/// up, so it differs from ORT exactly where the half's floor is even.
#[test]
fn exact_ties_follow_ort_half_even_where_tflite_rounds_away() {
    let m = tie();
    let l = layers(&m)[0];
    assert_eq!((l.s_f32, l.zy, l.n, l.k), (0.5, 3, 4, 4));
    let rq = Requant::from_real(f64::from(l.s_f32));
    let (mut ties, mut differ) = (0, 0);
    for r in rows(TIE_ORT) {
        assert_eq!(check_row(&m, &r), 8);
        for (acc, ort) in accumulate(l, &r.q[0]).into_iter().zip(&r.q[1]) {
            let tflite = i32::from(requantize(acc as i32, rq, l.zy as i8, Activation::NONE));
            if acc % 2 != 0 {
                ties += 1;
                let half_even = (acc as f32 * 0.5).round_ties_even() as i32 + 3;
                assert_eq!(*ort, half_even, "row {} acc {acc}", r.id);
                let floor_even = (acc as f32 * 0.5).floor() as i32 % 2 == 0;
                assert_eq!(
                    tflite,
                    half_even + i32::from(floor_even),
                    "row {} acc {acc}: TFLite rounds up",
                    r.id
                );
                differ += usize::from(tflite != *ort);
            } else {
                assert_eq!(tflite, *ort, "row {} acc {acc}: no tie, both agree", r.id);
            }
        }
    }
    assert_eq!(
        (ties, differ),
        (16, 8),
        "16 exact ties in the record; TFLite differs on 8"
    );
}
