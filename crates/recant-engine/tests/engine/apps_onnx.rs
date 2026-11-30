//! App 3 on the real committed ONNX models (#951, #48 slice 2): ONNX
//! Runtime 1.32.0's requantization on one PE (`kernels::requant_ort`),
//! checked on every reachable accumulator of every layer of the digits
//! 1-D CNN, 2-D CNN, residual 1-D CNN and MLP, on the array simulator at
//! every step edge,
//! at every exact tie of the convolution tie probe (where TFLite's
//! half-away rounding differs) and refused by name where no tuple exists;
//! then the three CNNs end to end on the engine against the committed ORT
//! records on every test row (their MaxPools and the residual skip `Add`
//! on the array too), forward and backward, priced by the ledger and the
//! tank of App 3; the residual CNN's `f32` AvgPool on the controller,
//! named, and every stage refused where it differs from ORT's record.

use recant_engine::apps_orbital::mid_eta;
use recant_engine::apps_tank::TankProfile;
use recant_engine::apps_vib::{BASELINE_SUMS, FIR_KERNEL, INFERENCE_HZ, VibRow};
use recant_engine::apps_vib_onnx::{
    self, KERNELS, NOT_PRICED, OnnxInference, OnnxModel, OrtRecord,
};
use recant_engine::apps_vib_onnx_stages::PeStage;
use recant_engine::array::Array;
use recant_engine::baseline::Baseline;
use recant_engine::cases::{self, Case};
use recant_engine::config::{Config, SegmentBuilder, Topology};
use recant_engine::kernels::lanes::{KEPT, TAPS};
use recant_engine::kernels::requant::{ACC, OUT};
use recant_engine::kernels::requant_ort::{self, OrtRequant, Refusal};
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::prices::{Prices, Tables};
use recant_engine::sched::pad;
use recant_engine::tank_trace;
use recant_onnx::graph::{QLayer, Stage};
use recant_onnx::requant::{QMAX, QMIN, acc_range, requant, thresholds};
use recant_workloads::quant::{Activation, Requant, requantize};

const CNN1D: &[u8] = include_bytes!("../../../recant-onnx/data/digits_cnn1d_qdq.onnx");
const CNN1D_ORT: &str = include_str!("../../../recant-onnx/data/digits_cnn1d_qdq_ort.tsv");
const CNN2D: &[u8] = include_bytes!("../../../recant-onnx/data/digits_cnn2d_qdq.onnx");
const CNN2D_ORT: &str = include_str!("../../../recant-onnx/data/digits_cnn2d_qdq_ort.tsv");
const RESNET: &[u8] = include_bytes!("../../../recant-onnx/data/digits_resnet1d_qdq.onnx");
const RESNET_ORT: &str = include_str!("../../../recant-onnx/data/digits_resnet1d_qdq_ort.tsv");
const MLP: &[u8] = include_bytes!("../../../recant-onnx/data/digits_mlp_qdq.onnx");
const CONV_TIE: &[u8] = include_bytes!("../../../recant-onnx/data/conv_tie_probe.onnx");
const CONV_TIE_ORT: &str = include_str!("../../../recant-onnx/data/conv_tie_probe_ort.tsv");

fn records(tsv: &str) -> Vec<OrtRecord> {
    apps_vib_onnx::ort_records(tsv).expect("ORT record")
}

fn layers(bytes: &[u8]) -> Vec<(usize, QLayer)> {
    let m = recant_onnx::import(bytes).expect("import");
    m.net
        .stages
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| match s {
            Stage::Layer(l) => Some((i, l)),
            Stage::MaxPool(_) | Stage::AvgPool(_) | Stage::Add(_) => None,
        })
        .collect()
}

/// The exact rational rounding of `acc · s` (s's own f32 value), half to
/// even, plus zy, clamped: what a PE with the real scale would give.
fn exact_scale(l: &QLayer, acc: i32) -> i32 {
    let bits = l.s_f32.to_bits();
    let mant = i128::from((bits & 0x7F_FFFF) | 0x80_0000);
    let sh = 150 - ((bits >> 23) & 0xFF) as i32;
    let p = i128::from(acc) * mant;
    let (q, half) = (p >> sh, 1i128 << (sh - 1));
    let rem = p - (q << sh);
    let r = q + i128::from(rem > half || (rem == half && q & 1 == 1));
    let lo = if l.relu { l.zy } else { QMIN };
    (r as i32 + l.zy).clamp(lo, QMAX)
}

/// TFLite's requantization of `acc` at the layer's scale.
fn tflite(l: &QLayer, acc: i32) -> i32 {
    let lo = if l.relu { l.zy } else { QMIN };
    let act = Activation {
        min: lo as i8,
        max: QMAX as i8,
    };
    let rq = Requant::from_real(f64::from(l.s_f32));
    i32::from(requantize(acc, rq, l.zy as i8, act))
}

/// `t` on every PE of the array at once, one accumulator per PE; the OUT
/// registers, after checking that the full backward run gives back the
/// initial state.
fn on_array(t: &OrtRequant, accs: &[i32]) -> Vec<i32> {
    let topo = Topology::DEFAULT;
    let mut cfg = Config::new(topo);
    let mut seg = SegmentBuilder::new(topo.pes());
    for (pe, &acc) in accs.iter().enumerate() {
        seg.place_all(pe, 0, &pad(&t.ops()));
        cfg.live.push((pe, ACC, acc as u32));
        for (reg, v, parked) in t.registers() {
            match parked {
                true => cfg.consts.push((pe, reg, v)),
                false => cfg.live.push((pe, reg, v)),
            }
        }
    }
    cfg.segments.push(seg.finish(1));
    let mut a = Array::new(cfg).expect("valid");
    let start = a.state().clone();
    while a.step().expect("no fault") {}
    let out = (0..accs.len())
        .map(|pe| a.state().regs[pe][OUT.index()] as i32)
        .collect();
    // every temporary is uncomputed: only R (r30) and OUT keep a value
    for (pe, (end, begin)) in a.state().regs.iter().zip(&start.regs).enumerate() {
        assert_eq!(end[1..30], begin[1..30], "PE {pe}");
    }
    while a.step_back().expect("no fault") {}
    assert_eq!(a.state(), &start, "backward restores the initial state");
    out
}

/// Check `t` on the array against the golden at `accs`.
fn array_matches(l: &QLayer, t: &OrtRequant, accs: &[i32]) {
    for chunk in accs.chunks(Topology::DEFAULT.pes()) {
        let want: Vec<i32> = chunk
            .iter()
            .map(|&a| requant(a, l.s_f32, l.zy, l.relu))
            .collect();
        assert_eq!(on_array(t, chunk), want, "{t:?} accs {chunk:?}");
    }
}

#[test]
fn ort_requant_is_exact_on_every_reachable_accumulator_of_every_real_layer() {
    // (model, stage, accumulator range, (ℓ, m, r), TFLite differs, the
    // exact f32 scale differs): every count over the whole range.
    type Pin = (&'static str, usize, (i32, i32), (u8, u32, u8), usize, usize);
    let pins: [Pin; 9] = [
        ("cnn1d", 0, (-22927, 49837), (6, 738153, 1), 182, 1),
        ("cnn1d", 2, (-144899, 161325), (6, 451191, 1), 150, 0),
        ("cnn2d", 0, (-45202, 67817), (3, 4359437, 1), 244, 0),
        ("cnn2d", 2, (-177443, 150997), (4, 2683351, 1), 203, 0),
        ("resnet", 0, (-17331, 32279), (4, 4253071, 1), 251, 0),
        ("resnet", 1, (-28372, 42506), (4, 2396945, 1), 215, 0),
        ("resnet", 4, (-151739, 168832), (7, 290695, 1), 218, 0),
        ("mlp", 0, (-187268, 244789), (5, 723063, 1), 186, 0),
        ("mlp", 1, (-130806, 96477), (5, 830311, 1), 157, 0),
    ];
    let mut all = Vec::new();
    let models = [
        ("cnn1d", CNN1D),
        ("cnn2d", CNN2D),
        ("resnet", RESNET),
        ("mlp", MLP),
    ];
    for (name, bytes) in models {
        all.extend(layers(bytes).into_iter().map(|(i, l)| (name, i, l)));
    }
    assert_eq!(all.len(), pins.len(), "every layer of the four models");
    let mut checked = 0usize;
    for ((name, i, l), pin) in all.iter().zip(pins) {
        let t = requant_ort::solve(l, *i).expect("an exact tuple");
        let range = acc_range(l, *i).expect("range");
        let (mut tfl, mut exact, mut edges) = (0, 0, vec![range.0, range.1]);
        for a in range.0..=range.1 {
            let g = requant(a, l.s_f32, l.zy, l.relu);
            assert_eq!(t.eval(a), g, "{name} stage {i} acc {a}");
            if tflite(l, a) != g {
                tfl += 1;
                edges.push(a);
            }
            if exact_scale(l, a) != g {
                exact += 1;
                edges.push(a);
            }
            checked += 1;
        }
        let got = (*name, *i, t.range, (t.shl, t.m, t.r), tfl, exact);
        assert_eq!(got, pin);
        assert_eq!(t.range, range);
        // on the array: both sides of every step, and every accumulator
        // where TFLite or the exact f32 scale goes the other way
        for th in thresholds(l, range) {
            edges.extend(
                [th - 1, th]
                    .into_iter()
                    .filter(|a| (range.0..=range.1).contains(a)),
            );
        }
        edges.sort_unstable();
        edges.dedup();
        array_matches(l, &t, &edges);
    }
    assert_eq!(checked, 1_920_855, "every reachable accumulator");
    // The one accumulator where ORT's f32 product rounds otherwise than
    // the exact product of the f32 scale: the tuple follows ORT.
    let (i, l) = &layers(CNN1D)[0];
    let t = requant_ort::solve(l, *i).expect("tuple");
    let odd: Vec<i32> = (t.range.0..=t.range.1)
        .filter(|&a| exact_scale(l, a) != requant(a, l.s_f32, l.zy, l.relu))
        .collect();
    assert_eq!(odd.len(), 1);
    let a = odd[0];
    assert_eq!(on_array(&t, &[a]), [requant(a, l.s_f32, l.zy, l.relu)]);
    assert_eq!(
        (exact_scale(l, a) - requant(a, l.s_f32, l.zy, l.relu)).abs(),
        1
    );
}

#[test]
fn ort_requant_rounds_every_exact_tie_to_even_where_tflite_rounds_away() {
    // Every scale of the probe is 0.5: each odd accumulator is a half.
    let ls = layers(CONV_TIE);
    let pins = [
        (0, (19, 8192, 1), 254, 128),
        (2, (17, 32768, 1), 254, 127),
        (4, (21, 2048, 1), 254, 127),
    ];
    assert_eq!(ls.len(), pins.len());
    for ((i, l), (pi, tuple, ties, differ)) in ls.iter().zip(pins) {
        assert_eq!((*i, l.s_f32), (pi, 0.5));
        let t = requant_ort::solve(l, *i).expect("an exact tuple");
        assert_eq!((t.shl, t.m, t.r), tuple, "stage {i}");
        let odd: Vec<i32> = (t.range.0..=t.range.1).filter(|a| a % 2 != 0).collect();
        let mut away = 0;
        for &a in &odd {
            let even = ((a as f32 * 0.5).round_ties_even() as i32 + l.zy)
                .clamp(if l.relu { l.zy } else { QMIN }, QMAX);
            assert_eq!(requant(a, 0.5, l.zy, l.relu), even);
            away += usize::from(tflite(l, a) != even);
        }
        for a in t.range.0..=t.range.1 {
            if a % 2 == 0 {
                assert_eq!(tflite(l, a), requant(a, 0.5, l.zy, l.relu), "no tie");
            }
        }
        let inside: Vec<i32> = odd
            .iter()
            .copied()
            .filter(|&a| {
                let v = requant(a, 0.5, l.zy, l.relu);
                v > if l.relu { l.zy } else { QMIN } && v < QMAX
            })
            .collect();
        assert_eq!((inside.len(), away), (ties, differ), "stage {i}");
        array_matches(l, &t, &odd);
    }
    // the whole probe on the engine, against every ORT row
    let cs = cases::all().expect("cases");
    let m = OnnxModel::new(CONV_TIE).expect("model");
    let rs = records(CONV_TIE_ORT);
    assert_eq!(rs.len(), 40);
    for r in &rs {
        let inf = m.infer(&cs, &r.q[0], &r.q[1..]).expect("bit-exact");
        assert_eq!(inf.outputs, r.q[1..]);
    }
}

#[test]
fn ort_requant_refuses_by_name_where_no_exact_tuple_exists() {
    let up = |l: &QLayer, n: u32| QLayer {
        s_f32: f32::from_bits(l.s_f32.to_bits() + n),
        ..l.clone()
    };
    // two ulps above the 1-D CNN's convolution scale (one above is exact):
    // an interval narrower than any 31-bit multiplier resolves
    let (i, conv) = &layers(CNN1D)[0];
    requant_ort::solve(&up(conv, 1), *i).expect("exact");
    let e = requant_ort::solve(&up(conv, 2), *i).expect_err("refused");
    assert_eq!(e, Refusal::NoTuple { from: 18, to: 63 });
    assert_eq!(e.to_string(), "no PE tuple m / 2^E with E in 18..=63 fits");
    // five ulps above the MLP's first scale: no real x at all
    let (i, fc) = &layers(MLP)[0];
    for n in 1..5 {
        requant_ort::solve(&up(fc, n), *i).expect("exact");
    }
    let l = up(fc, 5);
    let e = requant_ort::solve(&l, *i).expect_err("refused");
    let Refusal::Empty { low, high } = e else {
        panic!("{e:?}")
    };
    assert_eq!((low, high), (56244, 18748));
    assert!(
        e.to_string()
            .starts_with("no exact scale: the steps at accumulators")
    );
    // the exact f32 scale itself is not exact there either
    let range = acc_range(&l, *i).expect("range");
    let wrong =
        (range.0..=range.1).filter(|&a| exact_scale(&l, a) != requant(a, l.s_f32, l.zy, l.relu));
    assert!(wrong.count() > 0);
}

struct App {
    prices: Vec<Prices>,
    cases: Vec<Case>,
}

fn app() -> App {
    let t = Tables::committed().expect("tables");
    App {
        prices: Prices::all(&t).expect("prices"),
        cases: cases::all().expect("cases"),
    }
}

/// (name, model, record, tiles, pool and `Add` runs, argmax hits of ORT
/// on its 100 rows).
type Cnn = (
    &'static str,
    &'static [u8],
    &'static str,
    usize,
    usize,
    usize,
);

const CNNS: [Cnn; 3] = [
    ("cnn1d", CNN1D, CNN1D_ORT, 11, 4, 94),
    ("cnn2d", CNN2D, CNN2D_ORT, 19, 4, 97),
    ("resnet", RESNET, RESNET_ORT, 35, 8, 95),
];

#[test]
fn onnx_cnn_inference_is_bit_exact_with_ort_on_every_row_and_reverses() {
    let a = app();
    for (name, bytes, tsv, count, lanes, hits) in CNNS {
        let m = OnnxModel::new(bytes).expect("model");
        let rs = records(tsv);
        assert_eq!(rs.len(), 100);
        let mut right = 0;
        for (n, r) in rs.iter().enumerate() {
            let inf = m.infer(&a.cases, &r.q[0], &r.q[1..]).expect("bit-exact");
            assert_eq!((inf.tiles.len(), inf.lanes.len()), (count, lanes), "{name}");
            assert_eq!(inf.outputs, r.q[1..], "{name} row {n}");
            let logits = inf.outputs.last().expect("logits");
            let top = (0..logits.len()).max_by_key(|&j| (logits[j], -(j as i32)));
            right += usize::from(top == r.label);
            for t in &inf.tiles {
                let y = &r.q[1 + t.stage];
                let rows = match &m.net.stages[t.stage] {
                    Stage::Layer(l) => l.n / channels(l),
                    Stage::MaxPool(_) | Stage::AvgPool(_) | Stage::Add(_) => {
                        unreachable!("a tile is a layer")
                    }
                };
                let (r0, c0) = t.at;
                let mut k = 0;
                for i in 0..4 {
                    for j in 0..4 {
                        let (p, c) = (r0 + i, c0 + j);
                        if p < rows && c * rows + p < y.len() {
                            assert_eq!(i32::from(t.c[i * 4 + j]), y[c * rows + p]);
                            assert_eq!(t.want[k], y[c * rows + p]);
                            k += 1;
                        }
                    }
                }
                assert_eq!(k, t.want.len());
            }
            for t in &inf.lanes {
                let y = &r.q[1 + t.stage][t.at..t.at + t.out.len()];
                assert_eq!(
                    (&t.out[..], &t.want[..]),
                    (y, y),
                    "{name} row {n} stage {}",
                    t.stage
                );
            }
            if n == 0 {
                every_run_reverses(&inf);
            }
        }
        assert_eq!(right, hits, "{name}: ORT's argmax hits");
    }
}

fn channels(l: &QLayer) -> usize {
    l.conv.as_ref().map_or(l.n, |w| w.c_out)
}

/// Forward, back to the initial state, forward again, for every run; the
/// requantizer's temporaries are clean after every tile, and every lane
/// keeps only its taps, ACC and R.
fn every_run_reverses(inf: &OnnxInference) {
    for (name, run) in inf.runs() {
        let lane = matches!(name, "MaxPool" | "AvgPool" | "Add");
        let kept = |r: usize| match lane {
            true => TAPS.iter().chain(&KEPT).any(|k| k.index() == r),
            false => r == ACC.index() || r == 30,
        };
        let mut e = run.engine.clone();
        let fwd = e.state().clone();
        let n = e.counters().cycles;
        assert!(n > 0 && e.counters().backward_cycles == 0, "{name}");
        assert!(run.initial.outputs.iter().all(|o| o.is_empty()), "{name}");
        assert!(fwd.outputs.iter().any(|o| !o.is_empty()), "{name}");
        if name != FIR_KERNEL {
            for pe in 0..fwd.regs.len() {
                for r in (0..32).filter(|&r| !kept(r)) {
                    assert_eq!(
                        fwd.regs[pe][r], run.initial.regs[pe][r],
                        "{name} PE {pe} r{r}"
                    );
                }
            }
        }
        assert_eq!(e.run(n, true), Ok(n), "{name}");
        assert_eq!(e.state(), &run.initial, "{name}: registers, latches, FIFOs");
        let k = e.counters();
        assert_eq!((k.backward_cycles, &k.backward), (n, &k.forward), "{name}");
        assert_eq!(e.run(n, false), Ok(n), "{name}");
        assert_eq!(e.state(), &fwd, "{name}: the same final state");
    }
}

struct Priced {
    inf: OnnxInference,
    rows: Vec<VibRow>,
    tank: Vec<TankProfile>,
}

fn priced(a: &App, bytes: &[u8], tsv: &str, row: usize) -> (OnnxModel, Priced) {
    let m = OnnxModel::new(bytes).expect("model");
    let r = &records(tsv)[row];
    let inf = m.infer(&a.cases, &r.q[0], &r.q[1..]).expect("inference");
    let p = Priced {
        rows: apps_vib_onnx::rows(&inf, &a.prices).expect("rows"),
        tank: apps_vib_onnx::tank(&inf, &a.prices).expect("tank"),
        inf,
    };
    (m, p)
}

fn close(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * b.abs().max(f64::MIN_POSITIVE)
}

fn row<'a>(p: &'a Priced, set: &str, mode: Mode, eta: f64) -> &'a VibRow {
    p.rows
        .iter()
        .find(|r| r.set == set && r.mode == mode && r.eta == eta)
        .expect("row")
}

#[test]
fn onnx_inference_is_the_sum_of_its_runs_ledgers_and_the_real_tank() {
    let a = app();
    let base = |w| {
        Baseline::row(recant_energy::BASELINE_A_TSV, w)
            .expect("row")
            .energy
    };
    let sums = [
        base("fir") + base("qcnn"),
        base("fir") + base("qcnn_im2col"),
    ];
    for (_, bytes, tsv, ..) in CNNS {
        let (_, p) = priced(&a, bytes, tsv, 0);
        let (_, last) = priced(&a, bytes, tsv, 99);
        let mut order: Vec<&str> = p.inf.runs().iter().map(|r| r.0).collect();
        order.dedup();
        assert!(order.iter().all(|k| KERNELS.contains(k)), "{order:?}");
        assert_eq!(p.rows, last.rows, "the ledger is the same on every row");
        let points: usize = a.prices.iter().map(|p| p.etas().len()).sum();
        assert_eq!(p.rows.len(), points * Mode::ALL.len());
        for r in &p.rows {
            let pr = a.prices.iter().find(|x| x.name == r.set).expect("set");
            assert!(r.label == crate::want_label(&r.set) && r.label == pr.label());
            let mut want = KERNELS.map(|k| (k, (0.0, 0.0)));
            for (name, run) in p.inf.runs() {
                let e = &run.engine;
                let sh = Shape::of(e.array().config());
                let (lo, hi) = Ledger::of(e.counters(), &sh, pr, r.eta, r.mode).total();
                let x = want.iter_mut().find(|x| x.0 == name).expect("part");
                x.1 = (x.1.0 + lo, x.1.1 + hi);
            }
            assert_eq!(r.parts, want.to_vec());
            let total = want
                .iter()
                .fold((0.0, 0.0), |s, x| (s.0 + x.1.0, s.1 + x.1.1));
            assert_eq!((r.energy_j, r.cycles), (total, p.inf.cycles()));
            for ((b, w), e) in r.baseline.iter().zip(BASELINE_SUMS).zip(sums) {
                assert_eq!(b.workloads, w);
                assert!(close(b.energy_j, e, 1e-12));
                assert!(b.ratio.1 < 1.0 && b.ratio.0 == r.energy_j.0 / b.energy_j);
            }
        }
        assert_eq!(p.tank.len(), a.prices.len() * Mode::ALL.len());
        for t in &p.tank {
            let pr = a.prices.iter().find(|x| x.name == t.set).expect("set");
            let busy: usize = p
                .inf
                .runs()
                .iter()
                .map(|r| {
                    tank_trace::rows(r.1.engine.array().config(), t.mode)
                        .expect("trace")
                        .rows
                        .len()
                })
                .sum();
            assert_eq!(t.busy_cycles, busy as u64);
            assert_eq!(t.period_cycles, (pr.hz / INFERENCE_HZ) as u64);
            assert_eq!(t.eta, mid_eta(pr));
            assert_eq!(t.ledger_j, row(&p, &t.set, t.mode, t.eta).energy_j);
            let idle = (t.period_cycles - t.busy_cycles) as f64;
            assert!(close(
                t.continuous_j,
                idle * t.loss_per_cycle_j + t.enable_j,
                1e-12
            ));
            let burst = t.stored_j + t.startup_cycles * t.loss_per_cycle_j;
            assert!(close(t.burst_j, burst + t.enable_j, 1e-12));
            assert!(t.stored_j > 0.0 && t.tau_cycles > 0.0 && t.burst_fits);
            assert!(t.burst_j < t.continuous_j && t.label == crate::want_label(&t.set));
        }
    }
}

#[test]
fn onnx_tables_are_uncalibrated_and_mark_what_is_not_priced() {
    let a = app();
    let (m, p) = priced(&a, CNN1D, CNN1D_ORT, 0);
    let md = apps_vib_onnx::markdown("digits_cnn1d_qdq.onnx", &m, &p.inf, &p.rows, &p.tank);
    assert!(NOT_PRICED.matches("not priced [I]").count() == 5 && NOT_PRICED.ends_with("[I]"));
    for what in [
        "configuration load",
        "every pool or Add run",
        "im2col",
        "the skip value held off the array between its two readers and the Flatten (a reading order) not priced [I]",
        "each stage the stage table marks controller-side, with its reason, not priced [I]",
        "Tier-2",
        "model-architecture comparison",
    ] {
        assert!(NOT_PRICED.contains(what), "{what}");
    }
    assert!(!NOT_PRICED.contains("controller-side MaxPool"));
    assert!(md.contains(&format!("Not priced: {NOT_PRICED} (660 int8 weight bytes)")));
    assert!(md.contains("Q15 FIR + 11 GEMM tiles + 4 pool and Add runs of the ONNX model"));
    assert!(
        md.contains("| 1 | MaxPool | 64 | 4 | signed max: a biased `SLTUX` and `CSWAP` per tap |")
    );
    assert!(md.contains("| 0 | -22927..=49837 | 6 | 738153 | 1 |"));
    assert!(md.contains("| 2 | -144899..=161325 | 6 | 451191 | 1 |"));
    for pr in &a.prices {
        assert!(md.contains(&format!("### {} ({})", pr.name, pr.label())));
    }
    let ledger = md
        .lines()
        .filter(|l| l.starts_with("| Clocked |") || l.starts_with("| Gated |"));
    assert_eq!(ledger.count(), 2 * p.rows.len());
    let tank = md
        .lines()
        .filter(|l| l.starts_with("| stage2-") && crate::line_has_label(l));
    assert_eq!(tank.count(), p.tank.len());
    assert!(md.contains("one inference at 1 Hz [I]") && md.contains("Ratio [I]"));
    assert_eq!(
        md,
        apps_vib_onnx::markdown("digits_cnn1d_qdq.onnx", &m, &p.inf, &p.rows, &p.tank)
    );
    let (m, p) = priced(&a, RESNET, RESNET_ORT, 0);
    let md = apps_vib_onnx::markdown("digits_resnet1d_qdq.onnx", &m, &p.inf, &p.rows, &p.tank);
    assert!(md.contains(&format!("Not priced: {NOT_PRICED} (658 int8 weight bytes)")));
    assert!(md.contains("Q15 FIR + 35 GEMM tiles + 8 pool and Add runs of the ONNX model"));
    for tuple in [
        "| 0 | -17331..=32279 | 4 | 4253071 | 1 |",
        "| 1 | -28372..=42506 | 4 | 2396945 | 1 |",
        "| 4 | -151739..=168832 | 7 | 290695 | 1 |",
    ] {
        assert!(md.contains(tuple), "{tuple}");
    }
    assert!(md.contains(
        "| 2 | Add | 128 | 8 | ℓ 3 m_a 1094223744 m_b 276362816 c -300042647040 r 1 (all 65,536 pairs) |"
    ));
    assert!(md.contains("| 3 | AvgPool | 64 | 0 | no: controller-side, not priced [I]: key (2, 2): ORT's f32 window sum at input scale 0.03854833 is not a function of the int8 window sum (82 of 511 sums give two outputs, first a + b = -121: (-128, 7) → -60, (-116, -5) → -61)"));
    for pr in &a.prices {
        assert!(md.contains(&format!("### {} ({})", pr.name, pr.label())));
    }
}

#[test]
fn resnet_runs_its_skip_add_on_the_array_and_its_f32_avgpool_on_the_controller() {
    let a = app();
    let m = OnnxModel::new(RESNET).expect("model");
    let kinds: Vec<&str> = m
        .net
        .stages
        .iter()
        .map(|s| match s {
            Stage::Layer(l) if l.conv.is_some() => "Conv",
            Stage::Layer(_) => "Gemm",
            Stage::MaxPool(_) => "MaxPool",
            Stage::AvgPool(_) => "AvgPool",
            Stage::Add(_) => "Add",
        })
        .collect();
    assert_eq!(kinds, ["Conv", "Conv", "Add", "AvgPool", "Gemm"]);
    let pe: Vec<&str> =
        m.pe.iter()
            .map(|k| match k {
                PeStage::Layer(_) => "Layer",
                PeStage::MaxPool => "MaxPool",
                PeStage::AvgPool(_) => "AvgPool",
                PeStage::Add(_) => "Add",
                PeStage::Controller(_) => "controller",
            })
            .collect();
    assert_eq!(pe, ["Layer", "Layer", "Add", "controller", "Layer"]);
    let Stage::Add(add) = &m.net.stages[2] else {
        panic!("stage 2 is the skip Add")
    };
    assert_eq!(add.inputs.map(|i| i.0), [2, 1], "c2 + the skip c1");
    let r = &records(RESNET_ORT)[0];
    let inf = m.infer(&a.cases, &r.q[0], &r.q[1..]).expect("bit-exact");
    let (mut per_stage, mut lanes) = ([0usize; 5], [0usize; 5]);
    for t in &inf.tiles {
        per_stage[t.stage] += 1;
    }
    for t in &inf.lanes {
        lanes[t.stage] += 1;
    }
    assert_eq!((per_stage, lanes), ([16, 16, 0, 0, 3], [0, 0, 8, 0, 0]));
    // a one-step change in ORT's record of the Add, the AvgPool or a tile
    // stage is refused at that stage
    for stage in 0..5 {
        let mut ort = r.q[1..].to_vec();
        ort[stage][7] += if ort[stage][7] < 127 { 1 } else { -1 };
        let e = m.infer(&a.cases, &r.q[0], &ort).expect_err("refused");
        assert_eq!(
            e,
            format!("stage {stage}: the golden differs from ORT's record")
        );
    }
}

#[test]
fn onnx_inference_energies_and_tank_are_pinned() {
    let a = app();
    // (model, cycles, the set's middle η: nJ (low, high), UNCALIBRATED)
    type Pin = (
        &'static str,
        &'static [u8],
        &'static str,
        u64,
        [(f64, f64); 4],
    );
    let pins: [Pin; 3] = [
        (
            "cnn1d",
            CNN1D,
            CNN1D_ORT,
            4968 + 4 * 36,
            [
                (199.874, 269.372),
                (31.420, 36.244),
                (178.120, 221.600),
                (27.981, 31.136),
            ],
        ),
        (
            "cnn2d",
            CNN2D,
            CNN2D_ORT,
            6592 + 4 * 68,
            [
                (268.376, 361.692),
                (46.263, 53.349),
                (239.166, 297.548),
                (41.239, 45.879),
            ],
        ),
        (
            "resnet",
            RESNET,
            RESNET_ORT,
            8384 + 8 * 103,
            [
                (360.024, 485.207),
                (68.954, 79.461),
                (320.839, 399.158),
                (61.477, 68.364),
            ],
        ),
    ];
    let at = [
        ("stage2-10MHz", Mode::Clocked, 0.977),
        ("stage2-10MHz", Mode::Gated, 0.977),
        ("stage2-1MHz", Mode::Clocked, 0.9768),
        ("stage2-1MHz", Mode::Gated, 0.9768),
    ];
    for (name, bytes, tsv, cycles, e) in pins {
        let (_, p) = priced(&a, bytes, tsv, 0);
        assert_eq!(p.inf.cycles(), cycles, "{name}");
        for ((set, mode, eta), (lo, hi)) in at.into_iter().zip(e) {
            let r = row(&p, set, mode, eta);
            let got = (r.energy_j.0 * 1e9, r.energy_j.1 * 1e9);
            assert!(
                close(got.0, lo, 2e-5) && close(got.1, hi, 2e-5),
                "{name} {set} {mode:?} {got:?}"
            );
        }
    }
    // against Baseline A's `fir + qcnn` and `fir + qcnn_im2col` [I], and the
    // tank at 10 MHz Clocked and 1 MHz Gated
    // (model, ratios, 10 MHz Clocked continuous, 1 MHz Gated burst, its
    // ballast bits: the residual Add's multipliers need one more)
    let tank_pins = [
        (CNN1D, CNN1D_ORT, (0.018381, 0.025555), 14228.666, 3.127, 14),
        (CNN2D, CNN2D_ORT, (0.024680, 0.034313), 14226.172, 3.199, 14),
        (
            RESNET,
            RESNET_ORT,
            (0.033108, 0.046031),
            14222.835,
            4.023,
            15,
        ),
    ];
    for (bytes, tsv, (q, qi), cont, burst, bits) in tank_pins {
        let (_, p) = priced(&a, bytes, tsv, 0);
        let r = row(&p, "stage2-10MHz", Mode::Clocked, 0.977);
        assert!(
            close(r.baseline[0].ratio.1, q, 1e-4),
            "{:?}",
            r.baseline[0].ratio
        );
        assert!(
            close(r.baseline[1].ratio.1, qi, 1e-4),
            "{:?}",
            r.baseline[1].ratio
        );
        let t = |set: &str, mode| {
            p.tank
                .iter()
                .find(|t| t.set == set && t.mode == mode)
                .expect("profile")
        };
        let ten = t("stage2-10MHz", Mode::Clocked);
        assert!(close(ten.stored_j * 1e12, 524.657, 1e-5));
        assert!(
            close(ten.continuous_j * 1e9, cont, 1e-5),
            "{}",
            ten.continuous_j * 1e9
        );
        assert!(close(ten.burst_j * 1e9, 7.756, 1e-3));
        let one = t("stage2-1MHz", Mode::Gated);
        assert!(
            close(one.burst_j * 1e9, burst, 1e-3),
            "{}",
            one.burst_j * 1e9
        );
        assert_eq!(one.ballast_bits, bits);
    }
}
