//! The convolution slice (#947, #47 slice 2) on the committed ONNX Runtime
//! 1.32.0 records: the real QDQ digits 2-D and 1-D CNNs and the
//! convolution tie probe (`QLinearConv` with and without a bias, a QDQ
//! `Conv` + `Relu`, a QDQ and an int8 `MaxPool`, asymmetric pads).
//!
//! - The Rust golden against every row, bit for bit: the input
//!   quantization, every stage's int8 tensor and the logits.
//! - An independent padded-input convolution in this file: with the pad
//!   value `za` it equals ORT; with the pad value 0, or a misread stride,
//!   the logits differ from ORT's (real near misses).
//! - The exact ties of the probe: ORT's `QLinearConv` rounds each half to
//!   even, as `requant::requant` does, where TFLite's fixed-point rounding
//!   differs.
//! - The step tables against the golden on every reachable accumulator.
//! - The emitted programs on R-MIR, forward and backward.
//! - One-edit refusals by name.

use crate::import::{Msg, Raw, decode, encode, text, varint};
use crate::ort::check_row;
use crate::rmir::{check, module};
use crate::{CNN1D_ORT, CNN2D, CNN2D_ORT, CONV_TIE, CONV_TIE_ORT, Row, layers};
use crate::{cnn1d, cnn2d, conv_tie, rows};
use recant_onnx::graph::{QLayer, Stage};
use recant_onnx::requant::{acc_range, accumulate, requant, stage, step};
use recant_onnx::{ImportError, Imported, import};
use recant_workloads::quant::{Activation, Requant, requantize};

fn argmax(v: &[i32]) -> usize {
    let best = v.iter().max().expect("an output");
    v.iter().position(|x| x == best).expect("present")
}

/// The stages' shapes: `(kind, outputs, inputs)`.
pub(crate) fn shape(m: &Imported) -> Vec<(&'static str, usize, usize)> {
    m.net
        .stages
        .iter()
        .map(|s| {
            let kind = match s {
                Stage::Layer(l) if l.conv.is_some() => "conv",
                Stage::Layer(_) => "dense",
                Stage::MaxPool(_) => "maxpool",
                Stage::AvgPool(p) if p.global => "gap",
                Stage::AvgPool(_) => "avgpool",
                Stage::Add(_) => "add",
            };
            (kind, s.outputs(), s.inputs())
        })
        .collect()
}

/// The 2-D CNN's stage table, ROM, store and source (the Tier 2 test
/// reads it: the 2-D program's toolchain check alone takes seconds).
fn cnn2d_table(m: &Imported) {
    assert_eq!(
        shape(m),
        [("conv", 256, 64), ("maxpool", 64, 256), ("dense", 10, 64)]
    );
    let c = layers(m)[0];
    let w = c.conv.as_ref().expect("a window");
    assert_eq!(
        (&w.input, &w.output, &w.kernel, &w.strides, &w.pads),
        (
            &vec![8, 8],
            &vec![8, 8],
            &vec![3, 3],
            &vec![1, 1],
            &vec![1, 1]
        )
    );
    assert_eq!((c.za, c.zw, c.zy, c.relu), (-128, 0, -128, false));
    assert_eq!(
        m.rom.words.len(),
        (4 * 9 + 256 + 255) + (10 * 64 + 10 + 255)
    );
    assert_eq!(m.layout.vars.len(), 64 + 256 + 64 + 10 + 2);
    assert!(!m.source.contains("<=> m["), "the ROM is never written");
    assert_eq!(m.source.matches("parkz ").count(), 256 + 64 + 2);
    // each 2x2 window: 4 selections of 3 compares, each read twice
    assert_eq!(
        m.source.matches(" >$ ").count() + m.source.matches(" >=$ ").count(),
        64 * 4 * 3 * 2
    );
    describe(m);
}

fn describe(m: &Imported) {
    eprintln!(
        "{:?}: .rc {} bytes, {} lines; ROM {} words; {} store words",
        shape(m),
        m.source.len(),
        m.source.lines().count(),
        m.rom.words.len(),
        m.layout.vars.len()
    );
}

#[test]
fn the_cnn1d_and_the_probe_import_as_their_stage_tables() {
    let one = cnn1d();
    assert_eq!(
        shape(&one),
        [("conv", 128, 64), ("maxpool", 64, 128), ("dense", 10, 64)]
    );
    let w = layers(&one)[0].conv.clone().expect("a window");
    assert_eq!(
        (w.input, w.output, w.kernel, w.strides, w.pads),
        (vec![64], vec![32], vec![5], vec![2], vec![1])
    );
    assert_eq!(one.source.matches("parkz ").count(), 128 + 64 + 2);
    let t = conv_tie();
    assert_eq!(
        shape(&t),
        [
            ("conv", 36, 40),
            ("maxpool", 24, 36),
            ("conv", 12, 24),
            ("maxpool", 12, 12),
            ("conv", 12, 12)
        ]
    );
    let probe: Vec<_> = layers(&t)
        .iter()
        .map(|l| {
            (
                l.za,
                l.zw,
                l.zy,
                l.relu,
                l.s_f32,
                l.bias.iter().any(|b| *b != 0),
            )
        })
        .collect();
    assert_eq!(
        probe,
        [
            (5, 0, -128, true, 0.5, true),
            (-128, 0, 3, false, 0.5, true),
            (3, 2, -7, false, 0.5, false)
        ],
        "the Relu kept (zero point -128), QLinearConv with and without a bias, zw 2"
    );
    for m in [&one, &t] {
        assert!(!m.source.contains("<=> m["), "the ROM is never written");
        describe(m);
    }
}

/// The golden on every row of a CNN record (`conv` values in its
/// convolution output), and ORT's int8 argmax hits on its 100 images.
fn cnn_rows(m: &Imported, tsv: &str, conv: usize) -> usize {
    let rs = rows(tsv);
    assert_eq!(rs.len(), 100);
    let values: usize = rs.iter().map(|r| check_row(m, r)).sum();
    assert_eq!(values, 100 * (64 + conv + 64 + 10));
    rs.iter()
        .filter(|r| r.label.is_some_and(|l| argmax(&r.q[3]) == l))
        .count()
}

#[test]
fn golden_matches_ort_on_every_cnn1d_and_conv_tie_row() {
    assert_eq!(cnn_rows(&cnn1d(), CNN1D_ORT, 128), 94, "ORT's argmax hits");
    let m = conv_tie();
    let rs = rows(CONV_TIE_ORT);
    let values: usize = rs.iter().map(|r| check_row(&m, r)).sum();
    assert_eq!((rs.len(), values), (40, 40 * (40 + 36 + 24 + 12 + 12 + 12)));
}

/// Every requantization scale of the probe is 0.5, so each odd
/// accumulator is an exact half. ORT's `QLinearConv` (MLAS) rounds each to
/// even, as the golden does; TFLite's `MultiplyByQuantizedMultiplier`
/// rounds each half up, so it differs where the half's floor is even and
/// the clamp does not hide it.
#[test]
fn qlinear_conv_ties_round_half_to_even_where_tflite_rounds_up() {
    let m = conv_tie();
    let (mut ties, mut differ) = (0, 0);
    for r in rows(CONV_TIE_ORT) {
        let mut a = r.q[0].clone();
        for (l, s) in m.net.stages.iter().enumerate() {
            if let Stage::Layer(layer) = s {
                let rq = Requant::from_real(f64::from(layer.s_f32));
                let lo = if layer.relu { layer.zy } else { -128 };
                for (acc, ort) in accumulate(layer, &a).into_iter().zip(&r.q[l + 1]) {
                    let even =
                        ((acc as f32 * 0.5).round_ties_even() as i32 + layer.zy).clamp(lo, 127);
                    assert_eq!(*ort, even, "row {} stage {l} acc {acc}", r.id);
                    let tflite =
                        i32::from(requantize(acc as i32, rq, layer.zy as i8, Activation::NONE));
                    if acc % 2 != 0 {
                        ties += 1;
                        differ += usize::from(tflite.clamp(lo, 127) != *ort);
                    } else {
                        assert_eq!(tflite.clamp(lo, 127), *ort, "no tie, both agree");
                    }
                }
            }
            a = stage(s, std::slice::from_ref(&a));
        }
    }
    assert_eq!(
        (ties, differ),
        (986, 215),
        "exact ties in the record; TFLite differs on these"
    );
}

/// The step tables of `m` against the golden on every reachable
/// accumulator of every layer: the accumulators swept.
fn sweep(m: &Imported) -> u64 {
    let mut swept = 0u64;
    for (i, s) in m.net.stages.iter().enumerate() {
        let Stage::Layer(l) = s else {
            assert!(m.rom.tables[i].is_empty(), "a MaxPool has no table");
            continue;
        };
        let (lo, hi) = acc_range(l, i).expect("in range");
        let t = &m.rom.tables[i];
        for a in lo..=hi {
            assert_eq!(
                step(t, a),
                requant(a, l.s_f32, l.zy, l.relu),
                "stage {i} acc {a}"
            );
        }
        swept += (hi - lo) as u64 + 1;
    }
    swept
}

#[test]
fn conv_step_tables_equal_the_golden_on_every_reachable_accumulator() {
    assert_eq!(
        (sweep(&cnn1d()), sweep(&conv_tie())),
        (378_990, 22_426),
        "accumulators swept: the 1-D CNN and the probe, every layer"
    );
}

/// A convolution over an explicitly padded input, independent of the
/// importer's taps: `pad` fills the padding and `stride` replaces the
/// window's strides (the output size kept). 1-D is read as 2-D of height 1.
fn padded_conv(l: &QLayer, x: &[i32], pad: i32, stride: Option<&[usize]>) -> Vec<i32> {
    let w = l.conv.as_ref().expect("a convolution");
    let two = |v: &[usize], one: usize| match v {
        [a] => [one, *a],
        [a, b] => [*a, *b],
        _ => panic!("rank"),
    };
    let (inp, out, k) = (two(&w.input, 1), two(&w.output, 1), two(&w.kernel, 1));
    let (s, p) = (two(stride.unwrap_or(&w.strides), 1), two(&w.pads, 0));
    let at = |c: usize, h: isize, v: isize| {
        let inside = (0..inp[0] as isize).contains(&h) && (0..inp[1] as isize).contains(&v);
        match inside {
            true => x[(c * inp[0] + h as usize) * inp[1] + v as usize],
            false => pad,
        }
    };
    let mut y = Vec::new();
    for oc in 0..w.c_out {
        for oh in 0..out[0] {
            for ow in 0..out[1] {
                let j = (oc * out[0] + oh) * out[1] + ow;
                let mut acc = i64::from(l.bias[j]);
                for ic in 0..w.c_in {
                    for kh in 0..k[0] {
                        for kw in 0..k[1] {
                            let h = (oh * s[0] + kh) as isize - p[0] as isize;
                            let v = (ow * s[1] + kw) as isize - p[1] as isize;
                            let wt = l.w[((oc * w.c_in + ic) * k[0] + kh) * k[1] + kw];
                            acc += i64::from(at(ic, h, v) - l.za) * i64::from(wt - l.zw);
                        }
                    }
                }
                y.push(requant(acc as i32, l.s_f32, l.zy, l.relu));
            }
        }
    }
    y
}

/// The rows whose final int8 output differs from ORT's when stage `at`
/// (a convolution) is computed by `f`, and the convolution values that
/// differ.
fn misses(
    m: &Imported,
    rs: &[Row],
    at: usize,
    f: impl Fn(&QLayer, &[i32]) -> Vec<i32>,
) -> (usize, usize) {
    let (mut rows_off, mut values_off) = (0, 0);
    for r in rs {
        let mut a = r.q[0].clone();
        for (l, s) in m.net.stages.iter().enumerate() {
            a = match (l == at, s) {
                (true, Stage::Layer(layer)) => f(layer, &a),
                _ => stage(s, std::slice::from_ref(&a)),
            };
            if l == at {
                values_off += a.iter().zip(&r.q[l + 1]).filter(|(x, y)| x != y).count();
            }
        }
        rows_off += usize::from(&a != r.q.last().expect("output"));
    }
    (rows_off, values_off)
}

/// Padding with the input zero point is ORT's; padding with 0 (the raw
/// int8 zero, `(0 - za) != 0`) or reading the stride as `stride` changes
/// the convolution at stage `at` and the logits on real rows: (rows whose
/// output differs, convolution values that differ) for each.
fn near(m: &Imported, tsv: &str, at: usize, stride: &[usize]) -> [(usize, usize); 2] {
    let rs = rows(tsv);
    let za = |l: &QLayer, x: &[i32]| padded_conv(l, x, l.za, None);
    assert_eq!(misses(m, &rs, at, za), (0, 0), "pad za: ORT exactly");
    let zero = |l: &QLayer, x: &[i32]| padded_conv(l, x, 0, None);
    let wrong = |l: &QLayer, x: &[i32]| padded_conv(l, x, l.za, Some(stride));
    [misses(m, &rs, at, zero), misses(m, &rs, at, wrong)]
}

#[test]
fn near_misses_of_pad_value_and_stride_differ_from_ort() {
    assert_eq!(near(&cnn1d(), CNN1D_ORT, 0, &[1]), [(90, 540), (100, 8901)]);
    assert_eq!(
        near(&conv_tie(), CONV_TIE_ORT, 2, &[1, 1]),
        [(40, 223), (40, 171)]
    );
}

/// The R-MIR forward steps of each row of `picked`, each run forward and
/// back against ORT (`crate::rmir::check`).
fn on_rmir(m: &Imported, picked: &[Row]) -> Vec<u64> {
    let md = module(&m.source);
    let c = recant_mir::wf::check(&md).expect("well-formed");
    let steps: Vec<u64> = picked.iter().map(|r| check(m, &c, r)).collect();
    let (lo, hi) = (steps.iter().min(), steps.iter().max());
    eprintln!(
        "{:?}: R-MIR forward steps per row {lo:?}..={hi:?} over {} rows",
        shape(m),
        steps.len()
    );
    steps
}

/// A cheap representative on R-MIR: the first 1-D CNN row, forward and
/// back.
#[test]
fn first_cnn1d_row_forward_and_back_on_rmir() {
    assert_eq!(on_rmir(&cnn1d(), &rows(CNN1D_ORT)[..1]).len(), 1);
}

/// Every probe row on R-MIR, forward and back: QLinearConv with and
/// without a bias, both MaxPool forms, asymmetric pads.
#[test]
fn every_conv_tie_row_forward_and_back_on_rmir() {
    assert_eq!(on_rmir(&conv_tie(), &rows(CONV_TIE_ORT)).len(), 40);
}

/// The 2-D CNN: its stage table, the golden on every row, its step tables,
/// its near misses, and every fourth row on R-MIR forward and back (all
/// 100 rows would pass the Tier 2 interpreter limit; the golden checks
/// every row).
#[test]
#[ignore = "tier2"]
fn tier2_cnn2d_matches_ort_on_every_row() {
    let _budget = recant_meter_budgets::budget!();
    let m = cnn2d();
    cnn2d_table(&m);
    assert_eq!(cnn_rows(&m, CNN2D_ORT, 256), 97, "ORT's argmax hits");
    assert_eq!(sweep(&m), 441_461, "accumulators swept");
    assert_eq!(near(&m, CNN2D_ORT, 0, &[2, 1]), [(100, 7253), (100, 14393)]);
    let picked: Vec<Row> = rows(CNN2D_ORT).into_iter().step_by(4).collect();
    assert_eq!(on_rmir(&m, &picked).len(), 25);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic ONNX full-row sweep"]
fn every_cnn1d_row_matches_ort_on_rmir() {
    assert_eq!(on_rmir(&cnn1d(), &rows(CNN1D_ORT)).len(), 100);
}

/// The model `bytes` with its graph edited by `f`.
pub(crate) fn graph_edit(bytes: &[u8], f: impl FnOnce(&mut Msg)) -> Vec<u8> {
    let mut m = decode(bytes);
    m.edit(7, |_| true, f);
    encode(&m)
}

/// The model `bytes` with its node `name` edited.
pub(crate) fn node_edit(bytes: &[u8], name: &str, f: impl FnOnce(&mut Msg)) -> Vec<u8> {
    graph_edit(bytes, |g| g.edit(1, |n| n.is(3, name), f))
}

/// The model `bytes` with its initializer `name` edited.
pub(crate) fn init_edit(bytes: &[u8], name: &str, f: impl FnOnce(&mut Msg)) -> Vec<u8> {
    graph_edit(bytes, |g| g.edit(5, |t| t.is(8, name), f))
}

pub(crate) fn packed(v: &[u64]) -> Raw {
    let mut b = Vec::new();
    for x in v {
        varint(*x, &mut b);
    }
    Raw::B(b)
}

/// Set attribute `name` of a node to the ints `v`.
pub(crate) fn ints(name: &'static str, v: &'static [u64]) -> impl FnOnce(&mut Msg) {
    move |n| {
        n.edit(
            5,
            |a| a.is(1, name),
            |a| {
                a.0.retain(|f| f.0 != 8);
                a.0.push((8, packed(v)));
            },
        )
    }
}

/// Add a new attribute to a node.
pub(crate) fn add_attr(fields: Vec<(u32, Raw)>) -> impl FnOnce(&mut Msg) {
    move |n| n.0.push((5, Raw::B(encode(&Msg(fields)))))
}

pub(crate) fn refused(bytes: &[u8]) -> ImportError {
    import(bytes).expect_err("refused")
}

pub(crate) fn attribute(e: &ImportError) -> &str {
    match e {
        ImportError::Attribute { attribute, .. } => attribute,
        e => panic!("{e}"),
    }
}

pub(crate) fn graph_why(e: &ImportError) -> &str {
    match e {
        ImportError::Graph(why) => why,
        e => panic!("{e}"),
    }
}

#[test]
fn one_edit_conv_and_maxpool_near_misses_are_refused_by_name() {
    let conv = "/0/Conv";
    let pool = "/2/MaxPool";
    let e = refused(&node_edit(CNN2D, conv, |n| {
        n.edit(5, |a| a.is(1, "group"), |a| a.set(3, Raw::V(2)))
    }));
    assert_eq!(attribute(&e), "group", "{e}");
    let e = refused(&node_edit(CNN2D, conv, ints("dilations", &[2, 1])));
    assert_eq!(attribute(&e), "dilations", "{e}");
    let e = refused(&node_edit(CNN2D, pool, ints("dilations", &[1, 2])));
    assert_eq!(attribute(&e), "dilations", "{e}");
    let same = add_attr(vec![
        (1, text("auto_pad")),
        (4, text("SAME_UPPER")),
        (20, Raw::V(3)),
    ]);
    let e = refused(&node_edit(CNN2D, conv, same));
    assert_eq!(attribute(&e), "auto_pad", "{e}");
    let e = refused(&node_edit(CNN2D, pool, |n| {
        n.edit(5, |a| a.is(1, "ceil_mode"), |a| a.set(3, Raw::V(1)))
    }));
    assert_eq!(attribute(&e), "ceil_mode", "{e}");
    let order = add_attr(vec![
        (1, text("storage_order")),
        (3, Raw::V(1)),
        (20, Raw::V(2)),
    ]);
    let e = refused(&node_edit(CNN2D, pool, order));
    assert_eq!(attribute(&e), "storage_order", "{e}");
    let e = refused(&node_edit(CNN2D, conv, ints("kernel_shape", &[3, 2])));
    assert_eq!(attribute(&e), "kernel_shape", "{e}");
    // a pooling window larger than its padded input
    let e = refused(&node_edit(CNN2D, pool, ints("kernel_shape", &[1, 9])));
    assert!(graph_why(&e).contains("passes the padded input"), "{e}");
    // a weight of rank 3 for a 2-D input (the same element count)
    let e = refused(&init_edit(CNN2D, "0.weight_quantized", |t| {
        t.0.retain(|f| f.0 != 1);
        t.0.insert(0, (1, packed(&[4, 1, 9])));
    }));
    assert!(graph_why(&e).contains("weight dims"), "{e}");
    let per_channel = |t: &mut Msg| {
        t.0.retain(|f| f.0 != 1 && f.0 != 4);
        t.0.push((1, Raw::V(4)));
        t.set(9, Raw::B(1.0f32.to_le_bytes().repeat(4)));
    };
    let e = refused(&init_edit(CNN2D, "0.weight_scale", per_channel));
    assert_eq!(
        e,
        ImportError::PerChannel {
            tensor: "0.weight_scale".into(),
            len: 4
        }
    );
    // a requantizing MaxPool: its QuantizeLinear's scale or zero point
    // made another's
    let e = refused(&node_edit(CONV_TIE, "p1_q", |n| {
        n.0.retain(|f| f.0 != 1);
        for i in ["p1_f", "w1_s", "c1_z"] {
            n.0.push((1, text(i)));
        }
    }));
    assert!(graph_why(&e).contains("requantizing MaxPool"), "{e}");
    let e = refused(&node_edit(CONV_TIE, "p1_q", |n| {
        n.0.retain(|f| f.0 != 1);
        for i in ["p1_f", "c1_s", "c3_z"] {
            n.0.push((1, text(i)));
        }
    }));
    assert!(graph_why(&e).contains("requantizing MaxPool"), "{e}");
    // the Relu before zero point -20: ORT 1.32.0 then runs that layer as
    // float FusedConv (data/conv_tie_probe_ort.tsv header)
    let e = refused(&init_edit(CONV_TIE, "c1_z", |t| {
        t.set(9, Raw::B(vec![-20i8 as u8]))
    }));
    assert!(graph_why(&e).contains("Relu before zero point -20"), "{e}");
    // a QLinearConv input of rank 5
    let e = refused(&graph_edit(CONV_TIE, |g| {
        g.edit(
            11,
            |v| v.is(1, "x"),
            |v| {
                v.edit(
                    2,
                    |_| true,
                    |t| {
                        t.edit(
                            1,
                            |_| true,
                            |tt| {
                                tt.edit(
                                    2,
                                    |_| true,
                                    |s| s.0.push((1, Raw::B(encode(&Msg(vec![(1, Raw::V(1))]))))),
                                )
                            },
                        )
                    },
                )
            },
        )
    }));
    assert!(graph_why(&e).contains("rank 5"), "{e}");
}

/// A MaxPool output of `m` inputs emits `m` selections of `m - 1`
/// compares: a window of more than 64 inputs is refused at once, before
/// its work is counted (a 1-D `kernel_shape` of 65 or 512), and so is a
/// stage of more than 2^20 compares in all (the 2-D CNN's input made
/// 64x64 and its MaxPool an 8x8 window at stride 1 with pads 7: 4 x 71 x
/// 71 outputs of up to 64 inputs).
#[test]
fn oversized_maxpool_windows_are_refused_by_name() {
    for k in [65, 512] {
        let wide = |a: &mut Msg| {
            a.0.retain(|f| f.0 != 8);
            a.0.push((8, packed(&[k])));
        };
        let start = std::time::Instant::now();
        let e = refused(&node_edit(crate::CNN1D, "/pool/MaxPool", |n| {
            n.edit(5, |a| a.is(1, "kernel_shape"), wide)
        }));
        assert_eq!(attribute(&e), "kernel_shape", "{e}");
        assert!(e.to_string().contains("more than 64 inputs"), "{e}");
        assert!(start.elapsed().as_secs() < 1, "refused at once");
    }
    let big = graph_edit(CNN2D, |g| {
        g.edit(
            11,
            |v| v.is(1, "x"),
            |v| {
                v.edit(
                    2,
                    |_| true,
                    |t| {
                        t.edit(
                            1,
                            |_| true,
                            |tt| {
                                tt.edit(
                                    2,
                                    |_| true,
                                    |s| {
                                        for (k, f) in s.0.iter_mut().enumerate() {
                                            if k >= 2 {
                                                f.1 = Raw::B(encode(&Msg(vec![(1, Raw::V(64))])));
                                            }
                                        }
                                    },
                                )
                            },
                        )
                    },
                )
            },
        );
        g.edit(
            1,
            |n| n.is(3, "/2/MaxPool"),
            |n| {
                ints("kernel_shape", &[8, 8])(n);
                ints("pads", &[7, 7, 7, 7])(n);
                ints("strides", &[1, 1])(n);
            },
        );
    });
    let e = refused(&big);
    assert!(graph_why(&e).contains("taps or compares"), "{e}");
}

/// A convolution whose accumulator can pass i32, found per output in
/// i64: biases of `i32::MAX`.
#[test]
fn a_conv_accumulator_that_can_pass_i32_is_refused() {
    let e = refused(&init_edit(CNN2D, "0.bias_quantized", |t| {
        t.0.retain(|f| f.0 != 5);
        t.set(9, Raw::B(i32::MAX.to_le_bytes().repeat(4)));
    }));
    assert!(matches!(e, ImportError::Range { layer: 0, .. }), "{e}");
}

fn unit_and_pow2_conv_cases() -> [(&'static str, Vec<u8>, Vec<i32>); 2] {
    use crate::onnx_builder::{
        add_qdq_pair, add_qparams, attr_ints, build_model, node, tensor_i8, tensor_i32, value_info,
    };
    use recant_onnx::tensor::FLOAT;

    let build_conv = |in_dims: &[i64],
                      out_ch: i64,
                      out_elems: i64,
                      w_dims: &[i64],
                      raw_w: &[i8],
                      zw: i8,
                      pads: &[i64],
                      strides: &[i64]| {
        let mut inits = Vec::new();
        let mut nodes = Vec::new();
        add_qdq_pair(&mut nodes, &mut inits, "x", ("x", "xq"), (0.5, -3), true);
        add_qparams(&mut inits, "w", 0.5, zw);
        add_qparams(&mut inits, "y", 0.5, 2);
        inits.push(tensor_i8("wt", w_dims, raw_w));
        inits.push(tensor_i32("b", &[out_ch], &[5, -7]));
        nodes.push(node(
            "QLinearConv",
            "conv0",
            &["xq", "x_s", "x_z", "wt", "w_s", "w_z", "y_s", "y_z", "b"],
            &["yq"],
            vec![attr_ints("pads", pads), attr_ints("strides", strides)],
        ));
        nodes.push(node("Flatten", "flat0", &["yq"], &["yf"], vec![]));
        nodes.push(node(
            "DequantizeLinear",
            "dqy",
            &["yf", "y_s", "y_z"],
            &["y"],
            vec![],
        ));
        build_model(
            vec![value_info("x", FLOAT, in_dims)],
            vec![value_info("y", FLOAT, &[1, out_elems])],
            inits,
            nodes,
        )
    };

    // Folded weights (raw_w - zw) with zw = 2 cover {-4, -2, -1, 0, +1, +2, +4}.
    let conv1d = build_conv(
        &[1, 1, 5],
        2,
        10,
        &[2, 1, 3],
        &[0, 1, 4, -2, 2, 6],
        2,
        &[1, 1],
        &[1],
    );
    let conv2d = build_conv(
        &[1, 1, 3, 3],
        2,
        8,
        &[2, 1, 2, 2],
        &[-2, 0, 1, 3, 2, 4, 6, 1],
        2,
        &[0, 0, 0, 0],
        &[1, 1],
    );
    [
        ("conv1d", conv1d, vec![-12, 7, 0, 19, -5]),
        ("conv2d", conv2d, vec![-10, 4, 8, -3, 15, -7, 2, 11, -6]),
    ]
}

#[test]
fn conv_1d_and_2d_unit_and_pow2_taps_lower_with_zero_mul_and_zero_weight_mxor() {
    use crate::onnx_builder::verify_rmir_and_pisa;
    use recant_mir::ir::{BinOp, Expr, Instr, MemOp, ShiftOp, UpdateOp};

    for (label, bytes, x) in unit_and_pow2_conv_cases() {
        let imported = import(&bytes).expect(label);
        let md = module(&imported.source);
        let mut mac_procs = 0usize;
        let mut unit_taps = 0usize;
        let mut shift_taps = 0usize;
        let mut proj_muls = 0usize;
        let mut weight_mxors = 0usize;
        for proc in &md.procs {
            if !proc.name.starts_with("mac0_") {
                continue;
            }
            mac_procs += 1;
            let [block] = proc.blocks.as_slice() else {
                panic!("{label}: {}", proc.name);
            };
            let Some((
                Instr::Mem {
                    op: MemOp::Xor,
                    addr: Expr::Lit(_),
                    ..
                },
                taps,
            )) = block.body.split_first()
            else {
                panic!("{label}: missing bias MXOR in {}", proc.name);
            };
            for instr in taps {
                match instr {
                    Instr::Mem { op: MemOp::Xor, .. } => weight_mxors += 1,
                    Instr::Update {
                        op: UpdateOp::Add | UpdateOp::Sub,
                        e: Expr::Val(_),
                        ..
                    } => unit_taps += 1,
                    Instr::Update {
                        op: UpdateOp::Add | UpdateOp::Sub,
                        e: Expr::Shift(ShiftOp::Left, inner, k),
                        ..
                    } if matches!(&**inner, Expr::Val(_)) && (1..=31).contains(k) => {
                        shift_taps += 1;
                    }
                    Instr::Update { e, .. } if e.any_bin(|op| op == BinOp::Mul) => {
                        proj_muls += 1;
                    }
                    other => panic!(
                        "{label}: unexpected tap instruction in {}: {other:?}",
                        proc.name
                    ),
                }
            }
        }
        assert!(mac_procs > 0, "{label}: expected mac procs");
        assert!(
            unit_taps > 0 && shift_taps > 0,
            "{label}: expected unit and shift taps"
        );
        assert_eq!(
            proj_muls, 0,
            "{label}: expected 0 lowered R-MIR Mul instructions"
        );
        assert_eq!(
            weight_mxors, 0,
            "{label}: expected 0 weight-ROM MXOR instructions"
        );

        let want = stage(&imported.net.stages[0], std::slice::from_ref(&x));
        let start = imported.layout.store(&x, &imported.rom);
        verify_rmir_and_pisa(
            &imported.source,
            &imported.layout,
            &start,
            &want,
            false,
            true,
        );
    }
}

#[test]
fn spatial_partition_conv_unit_and_pow2_taps_lower_with_zero_mul() {
    use recant_backend::exec::Outcome;
    use recant_emu::machine::Dir;
    use recant_mir::ir::{BinOp, Expr, Instr, ShiftOp, UpdateOp};
    use recant_onnx::spatial_partition::{Network, Policy};

    for (label, bytes, x) in unit_and_pow2_conv_cases() {
        let imported = import(&bytes).expect(label);
        let want = stage(&imported.net.stages[0], std::slice::from_ref(&x));
        let net = Network::qdq(&bytes, &x).expect(label);
        let program = net.emit(1, Policy::default()).expect(label);

        // Inspect emitted Edition 2028 spatial source for Conv0_compute.
        let src = program.source();
        let start_fn = src
            .find("fn Conv0_compute() {")
            .unwrap_or_else(|| panic!("{label}: missing Conv0_compute in spatial source"));
        let rest = &src[start_fn..];
        let end_fn = rest
            .find("\n    }\n")
            .unwrap_or_else(|| panic!("{label}: unterminated Conv0_compute"));
        let conv_src = &rest[..end_fn];
        assert!(
            conv_src.contains("<< 1") && conv_src.contains("<< 2"),
            "{label}: expected power-of-two shifts in spatial Conv0_compute source:\n{conv_src}"
        );
        assert!(
            !conv_src.contains(" * "),
            "{label}: expected 0 projection multiplies in spatial Conv0_compute source:\n{conv_src}"
        );

        // Inspect lowered spatial R-MIR for Island0::Conv0_compute.
        let md = program.module();
        let proc = md
            .procs
            .iter()
            .find(|p| p.name == "Island0::Conv0_compute")
            .unwrap_or_else(|| panic!("{label}: missing Island0::Conv0_compute proc"));
        let mut unit_taps = 0usize;
        let mut shift_taps = 0usize;
        let mut proj_muls = 0usize;
        for blk in &proc.blocks {
            for instr in &blk.body {
                if let Instr::Update { op, e, .. } = instr {
                    if e.any_bin(|b| b == BinOp::Mul) {
                        proj_muls += 1;
                    } else if matches!(op, UpdateOp::Add | UpdateOp::Sub) {
                        match e {
                            Expr::Val(_) => unit_taps += 1,
                            Expr::Shift(ShiftOp::Left, inner, k)
                                if matches!(&**inner, Expr::Val(_)) && (1..=31).contains(k) =>
                            {
                                shift_taps += 1;
                            }
                            Expr::Lit(_) => {}
                            other => panic!(
                                "{label}: unexpected update in Island0::Conv0_compute: {other:?}"
                            ),
                        }
                    }
                }
            }
        }
        assert!(
            unit_taps > 0 && shift_taps > 0,
            "{label}: expected spatial unit ({unit_taps}) and shift ({shift_taps}) taps"
        );
        assert_eq!(
            proj_muls, 0,
            "{label}: expected 0 spatial projection Mul instructions"
        );

        // Verify bit-exact forward and backward execution on R-MIR and PISA-T.
        let run = program.verify(&x).expect(label);
        assert_eq!(run.output, want, "{label}: spatial R-MIR output mismatch");
        assert_eq!(run.forward_steps, run.backward_steps);

        let (start, end_want) = program.stores(&x).expect(label);
        let checked = recant_mir::wf::check(md).expect(label);
        let code =
            recant_backend::compile_mem(&checked, program.memory().len() as u32).expect(label);
        let execute = |s: &[u32], dir| match code.run(code.load(s, dir), 100_000_000) {
            Outcome::Done(words) => words,
            other => panic!("{label}: PISA-T stopped {other:?}"),
        };
        let end = execute(&start, Dir::Forward);
        assert_eq!(end, end_want, "{label}: spatial PISA-T forward mismatch");
        assert_eq!(
            execute(&end, Dir::Backward),
            start,
            "{label}: spatial PISA-T backward mismatch"
        );
    }
}
