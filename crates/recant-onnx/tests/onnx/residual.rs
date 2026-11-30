//! The pool, residual and layout slice (#968, #47 slice 3) on the
//! committed ONNX Runtime 1.32.0 records: the real QDQ digits residual
//! 1-D CNN (a Conv output skipped around a Conv into an `Add`, then an
//! `AveragePool` of 2 taps, `Flatten`, `Gemm`) and the pool probe
//! (`AveragePool` and `GlobalAveragePool` 1-D and 2-D, a skip `Add` of
//! distinct scales, `Reshape`, `Squeeze`, `Unsqueeze`, `Flatten`).
//!
//! - The golden and the program's ROM tables against every row, bit for
//!   bit.
//! - The half-way cases: ORT's `QLinearAveragePool` adds the zero point
//!   before it rounds; its `QLinearAdd` and `QLinearGlobalAveragePool`
//!   round half to even.
//! - The emitted programs on R-MIR, forward and backward, back to the
//!   start store with every buffer parked NullZero.
//! - One-edit refusals by name.

use crate::conv::{graph_edit, init_edit, ints, node_edit, packed, refused, shape};
use crate::import::{Msg, Raw, encode, text};
use crate::ort::check_row;
use crate::rmir::{check, module};
use crate::{POOLS, POOLS_ORT, RESNET, RESNET_ORT, Row, lowered, pools, rows};
use recant_onnx::graph::{QParams, Stage};
use recant_onnx::requant::values;
use recant_onnx::{ImportError, Imported, import};

fn argmax(v: &[i32]) -> usize {
    let best = v.iter().max().expect("an output");
    v.iter().position(|x| x == best).expect("present")
}

fn q(scale: f32, zero: i32) -> QParams {
    QParams { scale, zero }
}

#[test]
fn the_pool_probe_and_the_resnet_lower_to_their_stage_tables() {
    let p = pools();
    assert_eq!(
        shape(&p),
        [
            ("conv", 90, 60),
            ("avgpool", 48, 90),
            ("avgpool", 12, 48),
            ("conv", 12, 12),
            ("add", 12, 12),
            ("gap", 3, 12),
            ("gap", 3, 3),
            ("dense", 4, 3)
        ]
    );
    let Stage::Add(a) = &p.net.stages[4] else {
        panic!("an Add")
    };
    // the Add's first input is the Conv (value 4), its second the skip
    // (value 3, the 2-D AveragePool's output, which the Conv reads too)
    assert_eq!(a.inputs, [(4, q(0.125, -5)), (3, q(0.25, 3))]);
    assert_eq!(a.y, q(0.5, 1));
    let r = lowered(RESNET);
    assert_eq!(
        shape(&r),
        [
            ("conv", 128, 64),
            ("conv", 128, 128),
            ("add", 128, 128),
            ("avgpool", 64, 128),
            ("dense", 10, 64)
        ]
    );
    let Stage::Add(a) = &r.net.stages[2] else {
        panic!("an Add")
    };
    assert_eq!(
        a.inputs.map(|(v, p)| (v, p.zero)),
        [(2, -59), (1, -128)],
        "the second Conv's output, then the skip: the first Conv's"
    );
    let Stage::AvgPool(pool) = &r.net.stages[3] else {
        panic!("a pool")
    };
    assert_eq!(pool.x, pool.y, "quantize_static keeps the pool's params");
    assert_eq!(pool.keys().0, [(2, 2)]);
    assert_eq!(pool.lut((2, 2), 3), Ok(true), "2 taps, an inexact scale");
    // the layers' weights, biases and tables, the Add's 65,536-word table
    // and the pool's table of every ordered pair
    let layers = (2 * 3 + 128 + 255) + (2 * 6 + 128 + 255) + (10 * 64 + 10 + 255);
    assert_eq!(r.rom.words.len(), layers + 2 * 65_536);
    // the probe's pools: each input scale a power of 2, so step tables
    let Stage::AvgPool(one) = &p.net.stages[1] else {
        panic!("a pool")
    };
    assert_eq!(one.keys().0, [(1, 1), (2, 2), (3, 3)]);
    for (i, s) in p.net.stages.iter().enumerate() {
        if let Stage::AvgPool(pool) = s {
            for k in pool.keys().0 {
                assert_eq!(pool.lut(k, i), Ok(false), "stage {i} key {k:?}");
            }
        }
    }
    assert!(!p.source.contains("<=> m["), "the ROM is never written");
    assert_eq!(
        p.source.matches(" * 256 + ").count(),
        12,
        "one read per Add output"
    );
    let hidden = 90 + 48 + 12 + 12 + 12 + 3 + 3;
    assert_eq!(p.source.matches("parkz ").count(), hidden + 2);
}

/// The golden and the tables on every row of `tsv`; the rows.
fn every_row(m: &Imported, tsv: &str) -> Vec<Row> {
    let rs = rows(tsv);
    let values: usize = rs.iter().map(|r| check_row(m, r)).sum();
    let width: usize = std::iter::once(m.net.stages[0].inputs())
        .chain(m.net.stages.iter().map(Stage::outputs))
        .sum();
    assert_eq!(values, rs.len() * width);
    rs
}

#[test]
fn golden_and_tables_match_ort_on_every_pool_probe_and_resnet_row() {
    assert_eq!(every_row(&pools(), POOLS_ORT).len(), 48);
    let rs = every_row(&lowered(RESNET), RESNET_ORT);
    let right = rs
        .iter()
        .filter(|r| {
            r.label
                .is_some_and(|l| argmax(r.q.last().expect("yq")) == l)
        })
        .count();
    assert_eq!((rs.len(), right), (100, 95), "ORT's argmax hits");
}

/// The exact real value of each output of stage `l` on each row, from the
/// golden's own inputs, with ORT's output: `(exact, ort)`.
fn exact(
    m: &Imported,
    tsv: &str,
    l: usize,
    f: impl Fn(&[Vec<i32>], usize) -> f64,
) -> Vec<(f64, i32)> {
    let mut out = Vec::new();
    for r in rows(tsv) {
        let vals = values(&m.net, &r.q[0]);
        for (j, ort) in r.q[l + 1].iter().enumerate() {
            out.push((f(&vals[..=l], j), *ort));
        }
    }
    out
}

/// Among the half-way cases `v` of `cases` that are not clamped: `(their
/// count, those where ORT gives round_half_even(v + z), those where it
/// gives round_half_even(v) + z)`, `z` the output zero point.
fn halves(cases: &[(f64, i32)], z: i32) -> (usize, usize, usize) {
    let ties: Vec<_> = cases
        .iter()
        .filter(|(v, ort)| v.fract().abs() == 0.5 && (-127..127).contains(ort))
        .collect();
    let even = |v: f64| v.round_ties_even() as i32;
    let plus = ties
        .iter()
        .filter(|(v, o)| even(*v + f64::from(z)) == *o)
        .count();
    let then = ties.iter().filter(|(v, o)| even(*v) + z == *o).count();
    (ties.len(), plus, then)
}

/// ORT's `QLinearAveragePool` adds the zero point before it rounds:
/// `round_half_even(K / 2 + 3)`, where the ONNX `QuantizeLinear` order,
/// `round_half_even(K / 2) + 3`, differs on every half-way case (the zero
/// point is odd). Its `QLinearAdd` and `QLinearGlobalAveragePool` round
/// half to even.
#[test]
fn half_way_cases_round_as_ort_does() {
    let m = pools();
    let Stage::AvgPool(p) = &m.net.stages[2] else {
        panic!("a pool")
    };
    let pool = exact(&m, POOLS_ORT, 2, |vals, j| {
        let (taps, count) = p.taps(j);
        let k: i32 = taps.iter().map(|i| vals[2][*i] - p.x.zero).sum();
        0.5 * f64::from(k) / (0.25 * count as f64)
    });
    assert_eq!(halves(&pool, 3), (260, 260, 0), "zero point, then rounding");
    let Stage::Add(a) = &m.net.stages[4] else {
        panic!("an Add")
    };
    let add = exact(&m, POOLS_ORT, 4, |vals, j| {
        let [(i, pa), (k, pb)] = a.inputs;
        0.25 * f64::from(vals[i][j] - pa.zero) + 0.5 * f64::from(vals[k][j] - pb.zero)
    });
    assert_eq!(halves(&add, 1), (201, 201, 0), "the fixed part holds z_y");
    let Stage::AvgPool(g) = &m.net.stages[5] else {
        panic!("a pool")
    };
    let gap = exact(&m, POOLS_ORT, 5, |vals, j| {
        let k: i32 = g.taps(j).0.iter().map(|i| vals[5][*i] - g.x.zero).sum();
        0.5 * f64::from(k)
    });
    assert_eq!(halves(&gap, -1), (74, 0, 74), "MLAS: rounding, then z_y");
}

/// The R-MIR forward steps of each row of `picked`, each run forward and
/// back against ORT (`crate::rmir::check`): the output words are ORT's,
/// every buffer (the skip too) and scratch word is 0 again, and the
/// backward run gives back the start store.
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

#[test]
fn every_pool_probe_row_forward_and_back_on_rmir() {
    assert_eq!(on_rmir(&pools(), &rows(POOLS_ORT)).len(), 48);
}

/// The residual CNN imported (its toolchain check takes about three
/// seconds), and every twentieth row (5 real images) on R-MIR forward and
/// back, about 41,000 steps each way: the skip buffer is read by the
/// second Conv and by the Add, and is 0 again at the end. (The golden and
/// the tables check all 100 rows; all 100 pass on R-MIR too, in about 25
/// seconds, which a Tier 2 budget would hold.)
#[test]
fn resnet_rows_forward_and_back_on_rmir() {
    let m = import(RESNET).expect("the committed residual CNN imports");
    assert_eq!(m.net, lowered(RESNET).net);
    assert_eq!(m.source.matches(" * 256 + ").count(), 128 + 64);
    assert_eq!(m.source.matches("parkz ").count(), 128 * 3 + 64 + 2);
    let picked: Vec<Row> = rows(RESNET_ORT).into_iter().step_by(20).collect();
    assert_eq!(on_rmir(&m, &picked).len(), 5);
}

/// The probe `POOLS` with its initializer `name` set to the int64 vector
/// `v`.
fn i64s(name: &str, v: &'static [i64]) -> Vec<u8> {
    init_edit(POOLS, name, |t| {
        t.0.retain(|f| !matches!(f.0, 1 | 7 | 9));
        t.0.insert(0, (1, packed(&[v.len() as u64])));
        t.set(9, Raw::B(v.iter().flat_map(|x| x.to_le_bytes()).collect()));
    })
}

/// The probe with its scale `name` set to `s`.
fn scale(name: &str, s: f32) -> Vec<u8> {
    init_edit(POOLS, name, |t| t.set(9, Raw::B(s.to_le_bytes().to_vec())))
}

/// The probe with node `node`'s attribute `name` set to the int `v`
/// (added when absent).
fn int_attr(node: &str, name: &'static str, v: u64) -> Vec<u8> {
    node_edit(POOLS, node, |n| {
        n.0.retain(|f| {
            !(f.0 == 5 && matches!(&f.1, Raw::B(b) if crate::import::decode(b).is(1, name)))
        });
        let a = Msg(vec![(1, text(name)), (3, Raw::V(v)), (20, Raw::V(2))]);
        n.0.push((5, Raw::B(encode(&a))));
    })
}

/// The probe with node `node`'s inputs set to `ins`.
fn inputs(node: &str, ins: &'static [&'static str]) -> Vec<u8> {
    node_edit(POOLS, node, |n| {
        n.0.retain(|f| f.0 != 1);
        for (k, i) in ins.iter().enumerate() {
            n.0.insert(k, (1, text(i)));
        }
    })
}

fn view_why(e: &ImportError) -> &'static str {
    match e {
        ImportError::View { why, .. } => why,
        e => panic!("{e}"),
    }
}

fn attribute(e: &ImportError) -> (&str, &str) {
    match e {
        ImportError::Attribute { attribute, why, .. } => (attribute, why),
        e => panic!("{e}"),
    }
}

fn graph_why(e: &ImportError) -> &str {
    match e {
        ImportError::Graph(why) => why,
        e => panic!("{e}"),
    }
}

/// Layout ops whose output is not one sample of the same values.
#[test]
fn bad_flatten_reshape_squeeze_and_unsqueeze_are_refused_by_name() {
    let e = refused(&int_attr("f", "axis", 3));
    assert_eq!(attribute(&e).0, "axis", "{e}");
    let e = refused(&int_attr("f", "axis", 2));
    assert_eq!(view_why(&e), "its batch dim is not 1: one sample is read");
    let cases: [(&str, &[i64], &str); 7] = [
        ("r1", &[0, 0, -1, -1], "its shape has more than one -1"),
        (
            "r1",
            &[0, 0, 5, -1],
            "its shape's product is not the input's",
        ),
        ("r1", &[0, 0, 49], "its shape's product is not the input's"),
        ("r1", &[3, -1], "its batch dim is not 1: one sample is read"),
        (
            "r1",
            &[0, 0, 0, 0, 0],
            "a 0 copies a dim the input does not have",
        ),
        ("r1", &[0, -2, 4, -1], "its shape has a dim below -1"),
        ("ax_s", &[1, 3], "it squeezes a dim that is not 1"),
    ];
    for (init, v, why) in cases {
        assert_eq!(view_why(&refused(&i64s(init, v))), why, "{init} {v:?}");
    }
    let more: [(&str, &[i64], &str); 4] = [
        ("ax_s", &[2, -2], "an axis given twice"),
        ("ax_s", &[4], "an axis outside [-rank, rank - 1]"),
        ("ax_u", &[-1, 4], "an axis given twice"),
        ("ax_u", &[0, 1, 2, 3, 4, 5], "its output rank passes 8"),
    ];
    for (init, v, why) in more {
        assert_eq!(view_why(&refused(&i64s(init, v))), why, "{init} {v:?}");
    }
    let e = refused(&int_attr("r1", "allowzero", 1));
    assert_eq!(view_why(&e), "its shape has a zero dim");
    let e = refused(&int_attr("s", "axes", 2));
    assert_eq!(
        attribute(&e),
        ("axes", "opset 13 and later read axes as input 1")
    );
    // no axes: every dim of 1, the batch too
    let e = refused(&inputs("s", &["ud"]));
    assert_eq!(view_why(&e), "its batch dim is not 1: one sample is read");
    let e = refused(&init_edit(POOLS, "r1", |t| t.set(2, Raw::V(6))));
    assert!(
        matches!(e, ImportError::Shape { .. }),
        "an int32 shape: {e}"
    );
}

/// Pool attributes and windows the importer does not read, MLAS's global
/// pool limits, and an AveragePool of more than 2 taps with an inexact
/// f32 sum.
#[test]
fn unsupported_pools_are_refused_by_name() {
    for (node, name, v) in [
        ("p2", "ceil_mode", 1),
        ("p2", "count_include_pad", 2),
        ("p2", "storage_order", 0),
        ("gap2", "keepdims", 1),
    ] {
        let e = refused(&int_attr(node, name, v));
        assert_eq!(attribute(&e).0, name, "{e}");
    }
    let same = node_edit(POOLS, "p1", |n| {
        let a = Msg(vec![
            (1, text("auto_pad")),
            (4, text("SAME_UPPER")),
            (20, Raw::V(3)),
        ]);
        n.0.push((5, Raw::B(encode(&a))));
    });
    assert_eq!(
        attribute(&refused(&same)),
        ("auto_pad", "only NOTSET (explicit pads) is read")
    );
    let e = refused(&node_edit(POOLS, "p1", ints("kernel_shape", &[65])));
    assert_eq!(
        attribute(&e),
        ("kernel_shape", "a pooling window of more than 64 inputs")
    );
    let e = refused(&node_edit(POOLS, "p1", |n| ints("pads", &[3, 1])(n)));
    assert!(graph_why(&e).contains("passes the padded input"), "{e}");
    let e = refused(&scale("gs", 1e-12));
    assert!(graph_why(&e).contains("MLAS reads fewer than 2^24"), "{e}");
    // the residual CNN's pool made 3 taps a window (pads [1, 0] keep its
    // 32 outputs) at its inexact scale
    let three = node_edit(RESNET, "/pool/AveragePool", |n| {
        ints("kernel_shape", &[3])(n);
        ints("pads", &[1, 0])(n);
    });
    let e = refused(&three);
    assert!(
        graph_why(&e).contains("can depend on the order of the window's values"),
        "{e}"
    );
}

/// Residual `Add`s that are not a skip of two int8 values of one shape.
#[test]
fn bad_residual_adds_are_refused_by_name() {
    // the Conv made [3, 1, 1]: no longer the skip's [3, 2, 2]
    let e = refused(&node_edit(POOLS, "c2", |n| ints("pads", &[1, 1, 0, 0])(n)));
    assert!(
        graph_why(&e).contains("residual shapes [3, 2, 2] and [3, 1, 1] differ"),
        "{e}"
    );
    let e = refused(&inputs("add", &["c2d", "b2d"]));
    assert!(
        graph_why(&e).contains("is not a DequantizeLinear of an earlier int8 value"),
        "{e}"
    );
    let e = refused(&int_attr("add", "axis", 0));
    assert_eq!(attribute(&e), ("axis", "an Add has no attributes"));
    let e = refused(&scale("as", 1e-45));
    assert!(graph_why(&e).contains("are not finite and positive"), "{e}");
    // the skip read by a third node, the 2-D GlobalAveragePool
    let e = refused(&inputs("gap2", &["p2d"]));
    assert!(
        graph_why(&e).contains("readers that are not a residual Add"),
        "{e}"
    );
    // a Relu between the Add and its QuantizeLinear: ORT does not fuse it
    let relu = graph_edit(&inputs("aq_q", &["rf", "as", "az"]), |g| {
        let n = Msg(vec![
            (1, text("af")),
            (2, text("rf")),
            (3, text("relu")),
            (4, text("Relu")),
        ]);
        g.0.push((1, Raw::B(encode(&n))));
    });
    assert!(graph_why(&refused(&relu)).contains("does not end in QuantizeLinear"));
    let e = refused(&node_edit(POOLS, "add", |n| {
        n.set(3, Raw::B(vec![b'a', 0xff]))
    }));
    assert!(
        matches!(
            e,
            ImportError::Utf8 {
                message: "NodeProto",
                ..
            }
        ),
        "{e}"
    );
}
