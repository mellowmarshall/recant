//! The elementwise kernels of App 3 (#48) on the array simulator: the
//! signed max of `kernels::pool` on every ordered int8 pair and on wide
//! windows, `AveragePool` and `GlobalAveragePool` on every row of the
//! pool probe and every int8 pair of a 2-tap window, the residual `Add`
//! of `kernels::qadd` on all 65,536 int8 pairs of both real `Add`s (ties
//! included), each run forward and back to its initial state; and the
//! refusals by name: windows past the tap registers, an `Add` whose
//! `f32` chain no constant fits, and the residual CNN's `f32` AvgPool.

use recant_engine::apps_vib::reverses;
use recant_engine::apps_vib_onnx::{OnnxModel, ort_records};
use recant_engine::apps_vib_onnx_stages::{self as stages, PeStage};
use recant_engine::cases;
use recant_engine::kernels::lanes::{self, KEPT, Lane, TAPS};
use recant_engine::kernels::qadd::{self, AddRefusal, AddTuple};
use recant_engine::kernels::{KernelError, Run, pool};
use recant_onnx::graph::{QParams, Stage};
use recant_onnx::pool::AvgPool;
use recant_onnx::requant::{QMAX, QMIN};
use recant_onnx::residual::QAdd;

const RESNET: &[u8] = include_bytes!("../../../recant-onnx/data/digits_resnet1d_qdq.onnx");
const POOLS: &[u8] = include_bytes!("../../../recant-onnx/data/pool_view_probe.onnx");
const POOLS_ORT: &str = include_str!("../../../recant-onnx/data/pool_view_probe_ort.tsv");

/// Every ordered int8 pair, a-major.
fn pairs() -> impl Iterator<Item = (i32, i32)> {
    (QMIN..=QMAX).flat_map(|a| (QMIN..=QMAX).map(move |b| (a, b)))
}

/// Run `lanes` 16 at a time; each run's results, checked to reverse with
/// only its taps, ACC and R left set (every 64th run, and the last).
fn on_array(lanes: &[Lane]) -> Vec<i32> {
    let mut out = Vec::with_capacity(lanes.len());
    let n = lanes.len().div_ceil(16);
    for (k, chunk) in lanes.chunks(16).enumerate() {
        let (y, run) = lanes::run(chunk).expect("lanes run");
        if k % 64 == 0 || k + 1 == n {
            clean(&run);
            assert!(reverses(&run), "run {k}");
        }
        out.extend(y);
    }
    out
}

fn clean(run: &Run) {
    let (end, start) = (run.engine.state(), &run.initial);
    for pe in 0..16 {
        for r in 0..32 {
            let kept = TAPS.iter().chain(&KEPT).any(|k| k.index() == r);
            if !kept {
                assert_eq!(end.regs[pe][r], start.regs[pe][r], "PE {pe} r{r}");
            }
        }
    }
    assert!(end.latches.iter().flatten().all(Option::is_none));
    assert!(end.inputs.iter().all(|i| i.is_empty()));
}

#[test]
fn max_is_the_signed_max_on_every_int8_pair_and_wide_windows() {
    let lanes: Vec<Lane> = pairs()
        .map(|(a, b)| pool::max_lane(&[a, b]).expect("lane"))
        .collect();
    let want: Vec<i32> = pairs().map(|(a, b)| a.max(b)).collect();
    assert_eq!(on_array(&lanes), want, "65,536 pairs, ties included");
    // windows of 1 to 9 taps: extremes, ties, every position of the max
    let mut windows: Vec<Vec<i32>> = (1..=9)
        .flat_map(|k| {
            (0..k).map(move |m| {
                (0..k)
                    .map(|i| if i == m { 127 } else { -128 + i })
                    .collect()
            })
        })
        .collect();
    windows.extend([
        vec![-128; 9],
        vec![5; 4],
        vec![-1, -1, -2, -128],
        vec![0, -1],
    ]);
    let lanes: Vec<Lane> = windows
        .iter()
        .map(|w| pool::max_lane(w).expect("lane"))
        .collect();
    let want: Vec<i32> = windows
        .iter()
        .map(|w| *w.iter().max().expect("taps"))
        .collect();
    assert_eq!(on_array(&lanes), want);
    // refused by name: no taps, past the temporaries, not int8
    for bad in [vec![], vec![0; 10], vec![128]] {
        assert!(
            matches!(pool::max_lane(&bad), Err(KernelError::Map(_))),
            "{bad:?}"
        );
    }
    assert!(matches!(lanes::plan(&[]), Err(KernelError::Map(_))));
}

fn probe() -> OnnxModel {
    OnnxModel::new(POOLS).expect("the pool probe")
}

#[test]
fn pool_probe_runs_every_avgpool_and_add_on_the_array_on_every_ort_row() {
    let m = probe();
    let kinds: Vec<&str> = m.net.stages.iter().map(stages::part).collect();
    assert_eq!(
        kinds,
        [
            "Conv", "AvgPool", "AvgPool", "Conv", "Add", "AvgPool", "AvgPool", "Gemm"
        ]
    );
    assert!(m.pe.iter().all(|k| !matches!(k, PeStage::Controller(_))));
    // the early zero point of AveragePool, the late one of the global pools
    for (i, early) in [(1, true), (2, true), (5, false), (6, false)] {
        let PeStage::AvgPool(ts) = &m.pe[i] else {
            panic!("stage {i}")
        };
        assert!(ts.iter().all(|t| t.early == early), "stage {i}");
    }
    let cs = cases::all().expect("cases");
    let recs = ort_records(POOLS_ORT).expect("record");
    assert_eq!(recs.len(), 48);
    for (n, r) in recs.iter().enumerate() {
        let inf = m
            .infer(&cs, &r.q[0], &r.q[1..])
            .expect("bit-exact with ORT");
        let mut per = [0usize; 8];
        for t in &inf.lanes {
            per[t.stage] += 1;
            assert_eq!(t.out, r.q[1 + t.stage][t.at..t.at + t.out.len()], "row {n}");
        }
        // 48, 12, 12, 3 and 3 outputs, 16 a run
        assert_eq!(per, [0, 3, 1, 0, 1, 1, 1, 0], "row {n}");
        if n == 0 {
            assert!(inf.lanes.iter().all(|t| reverses(&t.run)));
        }
    }
}

/// ORT's golden of output `j` of `p` when its window's taps are `taps`.
fn golden(p: &AvgPool, j: usize, taps: &[i32]) -> i32 {
    let mut x = vec![0; p.window.inputs()];
    for (&i, &v) in p.taps(j).0.iter().zip(taps) {
        x[i] = v;
    }
    p.forward(&x)[j]
}

#[test]
fn avgpool_two_tap_window_is_exact_on_every_int8_pair_on_the_array() {
    let m = probe();
    let (Stage::AvgPool(p), PeStage::AvgPool(ts)) = (&m.net.stages[1], &m.pe[1]) else {
        panic!("stage 1 is an AveragePool")
    };
    let (keys, at) = p.keys();
    assert_eq!(keys, [(1, 1), (2, 2), (3, 3)]);
    let j = (0..p.window.outputs())
        .find(|&j| keys[at[j]] == (2, 2))
        .expect("a 2-tap window");
    let t = &ts[at[j]];
    let lanes: Vec<Lane> = pairs()
        .map(|(a, b)| pool::avg_lane(&[a, b], p.x.zero, t).expect("lane"))
        .collect();
    let want: Vec<i32> = pairs().map(|(a, b)| golden(p, j, &[a, b])).collect();
    assert_eq!(on_array(&lanes), want, "all 65,536 pairs");
    // half of the odd sums are exact ties of K / 2, rounded to even after zy
    let ties = pairs()
        .filter(|(a, b)| (a + b - 2 * p.x.zero) % 2 != 0)
        .count();
    assert_eq!(ties, 32768);
    // the global pools' tuples on every window sum
    for i in [5, 6] {
        let (Stage::AvgPool(p), PeStage::AvgPool(ts)) = (&m.net.stages[i], &m.pe[i]) else {
            panic!("stage {i}")
        };
        let ((m, c), t) = (p.keys().0[0], &ts[0]);
        for s in QMIN * m as i32..=QMAX * m as i32 {
            assert_eq!(
                t.eval(s - p.x.zero * m as i32),
                p.value((m, c), s),
                "stage {i} sum {s}"
            );
        }
    }
    let x = vec![0; TAPS.len() + 1];
    assert!(matches!(pool::avg_lane(&x, 0, t), Err(KernelError::Map(_))));
}

#[test]
fn resnet_f32_avgpool_stays_on_the_controller_with_its_proof() {
    let m = OnnxModel::new(RESNET).expect("model");
    let (Stage::AvgPool(p), PeStage::Controller(why)) = (&m.net.stages[3], &m.pe[3]) else {
        panic!("stage 3 is the controller-side AvgPool")
    };
    assert!(why.starts_with("key (2, 2): ORT's f32 window sum at input scale 0.03854833"));
    assert!(why.contains("82 of 511 sums give two outputs"));
    let j = 0;
    assert_eq!(p.taps(j).0.len(), 2);
    let (mut split, mut lines) = (0, std::collections::BTreeMap::new());
    for (a, b) in pairs() {
        let y = golden(p, j, &[a, b]);
        assert_eq!(y, golden(p, j, &[b, a]), "ORT's sum is symmetric");
        lines.entry(a + b).or_insert_with(Vec::new).push(y);
    }
    for ys in lines.values() {
        // symmetric and not constant on its line: no monotone map of a
        // linear form α a + β b gives it (apps_vib_onnx_stages docs)
        if ys.iter().any(|&y| y != ys[0]) {
            split += 1;
        }
    }
    assert_eq!((split, lines.len()), (82, 511));
    assert_eq!(golden(p, j, &[-128, 7]), -60);
    assert_eq!(golden(p, j, &[-116, -5]), -61);
}

fn adds(bytes: &[u8]) -> Vec<QAdd> {
    let m = recant_onnx::import(bytes).expect("import");
    m.net
        .stages
        .into_iter()
        .filter_map(|s| match s {
            Stage::Add(a) => Some(a),
            _ => None,
        })
        .collect()
}

#[test]
fn qadd_is_exact_on_all_65536_pairs_of_both_real_adds_on_the_array() {
    let tuples = [
        AddTuple {
            shl: 3,
            ma: 1094223744,
            mb: 276362816,
            c: -300042647040,
            r: 1,
        },
        AddTuple {
            shl: 2,
            ma: 1 << 29,
            mb: 1 << 30,
            c: 6442450944,
            r: 1,
        },
    ];
    for (bytes, want) in [RESNET, POOLS].into_iter().zip(tuples) {
        let [add] = &adds(bytes)[..] else {
            panic!("one Add")
        };
        let t = qadd::solve(add).expect("an exact tuple");
        assert_eq!(t, want);
        let lanes: Vec<Lane> = pairs().map(|(a, b)| t.lane(a, b).expect("lane")).collect();
        let golden: Vec<i32> = pairs().map(|(a, b)| add.value(a, b)).collect();
        assert_eq!(on_array(&lanes), golden, "all 65,536 pairs on the array");
    }
    // The resnet Add's exact f32 ratios miss ORT on one pair: its inner
    // f32 fma moves (38, -40) below the tie -6.5; the solved constant
    // follows ORT.
    let [add] = &adds(RESNET)[..] else {
        panic!("one Add")
    };
    let [(_, pa), (_, pb)] = add.inputs;
    let (ra, rb) = (pa.scale / add.y.scale, pb.scale / add.y.scale);
    let f = add.y.zero as f32 - ra.mul_add(pa.zero as f32, rb * pb.zero as f32);
    let exact = |a: i32, b: i32| {
        let v = f64::from(a) * f64::from(ra) + f64::from(b) * f64::from(rb) + f64::from(f);
        (v.round_ties_even() as i32).clamp(QMIN, QMAX)
    };
    let off: Vec<(i32, i32)> = pairs()
        .filter(|&(a, b)| exact(a, b) != add.value(a, b))
        .collect();
    assert_eq!(off, [(38, -40)]);
    assert_eq!((exact(38, -40), add.value(38, -40)), (-6, -7));
    // The probe's Add: r_a = 0.25, r_b = 0.5, f = 0.75: a quarter of the
    // pairs are exact ties, each rounded to even.
    let [add] = &adds(POOLS)[..] else {
        panic!("one Add")
    };
    let ties = pairs()
        .filter(|&(a, b)| (a + 2 * b + 3).rem_euclid(4) == 2)
        .count();
    assert_eq!(ties, 16384);
    assert!(pairs().all(|(a, b)| {
        let v = (a + 2 * b + 3) as f64 / 4.0;
        add.value(a, b) == (v.round_ties_even() as i32).clamp(QMIN, QMAX)
    }));
}

#[test]
fn qadd_refuses_by_name_where_no_constant_or_grid_fits() {
    let p = |scale, zero| QParams { scale, zero };
    let add = QAdd {
        inputs: [(1, p(0.075747, -101)), (2, p(0.062545, -56))],
        y: p(0.145708, -54),
        n: 1,
    };
    let e = qadd::solve(&add).expect_err("no constant");
    assert_eq!(
        e,
        AddRefusal::NoConstant {
            low: (-58, -51),
            high: (114, -31)
        }
    );
    assert_eq!(
        e.to_string(),
        "no exact constant: the pairs (-58, -51) and (114, -31) cross on the f32 ratios' grid"
    );
    let zero = QAdd {
        inputs: [(1, p(0.0, 0)), (2, p(0.5, 0))],
        ..add.clone()
    };
    assert!(matches!(qadd::solve(&zero), Err(AddRefusal::Ratio(_))));
    // and the stage stays on the controller with the reason
    let k = stages::solve(4, &Stage::Add(add)).expect("a stage kernel");
    assert_eq!(k, PeStage::Controller(e.to_string()));
    let t = AddTuple {
        shl: 0,
        ma: 1,
        mb: 1,
        c: 0,
        r: 1,
    };
    assert!(matches!(t.lane(128, 0), Err(KernelError::Map(_))));
}
