//! Extreme scales and full-range weights, against ORT 1.32.0's record of
//! three edits of the tie probe model (`data/tie_edges_ort.tsv`): an
//! output scale of 1e-30 (requantization scale 5e29) and of 1e30 (5e-31)
//! import with no panic and match ORT bit for bit, on the golden and on
//! R-MIR; full-range int8 weights follow exact int32 arithmetic, which is
//! ORT's S8S8 kernel, not its AVX2 U8S8 kernel's saturated pair sums.

use crate::import::{Msg, Raw, decode, encode};
use crate::rmir::{check, module};
use crate::{Row, TIE, digits};
use recant_onnx::requant::{
    QMAX, QMIN, acc_range, accumulate, dequantize, forward, quantize, requant, step,
};
use recant_onnx::{Imported, import};

/// ORT 1.32.0 on the three edits.
const EDGES_ORT: &str = include_str!("../../data/tie_edges_ort.tsv");

/// One row of the record: the variant, its row, and ORT's deployed output.
struct Edge {
    variant: String,
    row: Row,
    deployed: Vec<f32>,
}

fn edges() -> Vec<Edge> {
    let floats = |s: &str| {
        s.split(',')
            .map(|v| v.parse::<f32>().expect("f32"))
            .collect::<Vec<_>>()
    };
    let ints = |s: &str| {
        s.split(',')
            .map(|v| v.parse::<i32>().expect("int"))
            .collect::<Vec<_>>()
    };
    let data = EDGES_ORT.lines().filter(|l| !l.starts_with('#')).skip(1);
    data.map(|l| {
        let c: Vec<&str> = l.split('\t').collect();
        let row = Row {
            kind: c[0].to_string(),
            id: c[1].parse().expect("id"),
            label: None,
            x: floats(c[2]),
            q: vec![ints(c[3]), ints(c[4])],
            y: floats(c[5]),
        };
        Edge {
            variant: c[0].to_string(),
            row,
            deployed: floats(c[6]),
        }
    })
    .collect()
}

/// The tie model with initializer `name`'s raw data replaced by `raw`.
fn set_raw(m: &mut Msg, name: &str, raw: Vec<u8>) {
    m.edit(
        7,
        |_| true,
        |g| g.edit(5, |t| t.is(8, name), |t| t.set(9, Raw::B(raw))),
    );
}

/// The record's edit `variant` of the committed tie model, imported.
fn edited(variant: &str) -> Imported {
    let mut m = decode(TIE);
    match variant {
        "tiny" => set_raw(&mut m, "y_scale", 1e-30f32.to_le_bytes().to_vec()),
        "huge" => set_raw(&mut m, "y_scale", 1e30f32.to_le_bytes().to_vec()),
        _ => {
            set_raw(&mut m, "w_q", vec![0x7f; 16]);
            set_raw(&mut m, "b_q", vec![0; 16]);
            set_raw(&mut m, "y_scale", 512f32.to_le_bytes().to_vec());
        }
    }
    import(&encode(&m)).expect("the edit imports")
}

/// The golden of one row: input quantization, layer output, dequantized
/// output (bits), and the step table's output.
fn golden(m: &Imported, r: &Row) -> (Vec<i32>, Vec<i32>, Vec<u32>, Vec<i32>) {
    let (net, l) = (&m.net, &m.net.layers[0]);
    let xq: Vec<i32> =
        r.x.iter()
            .map(|x| quantize(*x, net.input.scale, net.input.zero))
            .collect();
    let yq = forward(l, &xq);
    let table = accumulate(l, &xq)
        .iter()
        .map(|a| step(&m.rom.tables[0], *a as i32))
        .collect();
    let y = yq
        .iter()
        .map(|q| dequantize(*q, net.output.scale, net.output.zero).to_bits())
        .collect();
    (xq, yq, y, table)
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|f| f.to_bits()).collect()
}

#[test]
fn extreme_output_scales_match_ort_with_no_panic() {
    let rs = edges();
    for (variant, s) in [("tiny", 5e29f32), ("huge", 5e-31f32)] {
        let m = edited(variant);
        assert_eq!(m.net.layers[0].s_f32, s, "{variant}");
        let md = module(&m.source);
        let c = recant_mir::wf::check(&md).expect("well-formed");
        let mine: Vec<&Edge> = rs.iter().filter(|e| e.variant == variant).collect();
        assert_eq!(mine.len(), 6);
        for e in mine {
            let (xq, yq, y, table) = golden(&m, &e.row);
            assert_eq!(
                (&xq, &yq),
                (&e.row.q[0], &e.row.q[1]),
                "{variant} row {}",
                e.row.id
            );
            assert_eq!(
                (y.clone(), table),
                (bits(&e.row.y), yq),
                "{variant} row {}",
                e.row.id
            );
            assert_eq!(y, bits(&e.deployed), "{variant}: both ORT kernels agree");
            check(&m, &c, &e.row);
        }
        let l = &m.net.layers[0];
        let (lo, hi) = acc_range(l, 0).expect("in range");
        for a in lo..=hi {
            assert_eq!(step(&m.rom.tables[0], a), requant(a, l.s_f32, l.zy, l.relu));
        }
    }
}

/// The golden against an independent reading in i64, over the extremes
/// of the accumulator, the scale and the zero point: no panic, int8 out.
#[test]
fn requant_is_total_over_every_accumulator_and_scale() {
    let scales = [5e29, 5e-31, f32::MAX, f32::MIN_POSITIVE, 1e-45, 0.5, 1.0];
    let accs = [i32::MIN, i32::MIN + 1, -1, 0, 1, 64_516, i32::MAX];
    for s in scales {
        for acc in accs {
            for zy in [-128, 3, 127] {
                for relu in [false, true] {
                    let p = acc as f32 * s;
                    let r = match p.is_infinite() {
                        true if p > 0.0 => i64::MAX,
                        true => i64::MIN,
                        false => f64::from(p).round_ties_even() as i64,
                    };
                    let lo = if relu { zy } else { QMIN };
                    let want = r.saturating_add(zy.into()).clamp(lo.into(), QMAX.into()) as i32;
                    assert_eq!(
                        requant(acc, s, zy, relu),
                        want,
                        "acc {acc} s {s} zy {zy} relu {relu}"
                    );
                }
            }
        }
    }
    assert_eq!(
        (quantize(f32::NAN, 0.5, 3), quantize(1e30, 1e-30, 3)),
        (QMIN, QMAX)
    );
}

/// Weights of 127 take a pair sum of 255 * 127 * 2 past int16: ORT's AVX2
/// U8S8 kernel saturates (rows 0 and 2) while its S8S8 kernel and the
/// importer compute exact int32. The committed digits model keeps every
/// weight in [-64, 64] (`reduce_range=True`), where both kernels agree.
#[test]
fn full_range_weights_follow_exact_int32_not_avx2_saturation() {
    let m = edited("full8");
    assert!(m.net.layers[0].w.iter().all(|w| *w == 127));
    let mut saturated = Vec::new();
    for e in edges().iter().filter(|e| e.variant == "full8") {
        let (xq, yq, y, table) = golden(&m, &e.row);
        assert_eq!(
            (&xq, &yq, &table),
            (&e.row.q[0], &e.row.q[1], &yq),
            "row {}",
            e.row.id
        );
        assert_eq!(y, bits(&e.row.y), "row {}: ORT S8S8 is exact", e.row.id);
        if y != bits(&e.deployed) {
            saturated.push(e.row.id);
        }
    }
    assert_eq!(
        saturated,
        [0, 2],
        "ORT AVX2 U8S8 differs where pair sums saturate"
    );
    assert_eq!(accumulate(&m.net.layers[0], &[127; 4]), [64_516; 4]);
    let digits = digits();
    let all = digits.net.layers.iter().flat_map(|l| &l.w);
    assert!(
        all.into_iter().all(|w| (-64..=64).contains(w)),
        "reduce_range keeps AVX2 pairs in int16"
    );
}
