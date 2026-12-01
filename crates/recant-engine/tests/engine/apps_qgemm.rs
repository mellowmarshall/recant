//! Baseline A's `qgemm` (#26) as the report's INT8 GEMM case and in App A
//! (#42) and App B (#43): the array runs the suite's own tile
//! (`GemmInput::tile`, what `recant_baseline::suite` emits), bit-exact
//! with the golden `qgemm` and with Baseline A's result words, runs back
//! to its initial state, and leaves no word in the array (every register
//! as configured, every latch empty, every input consumed). Its App A
//! radiator, mass and LEO upsets and its App B W/cm² and tier counts are
//! pinned at both stage-2 picks against Baseline A's `qgemm` row and
//! Baseline B's SIMD `qgemm` row, both read from their committed tables.

use recant_baseline::suite;
use recant_engine::apps_orbital::{self, OrbitalBaseline, OrbitalRow};
use recant_engine::apps_stack3d::{self, Limit, StackBaseline, StackRow};
use recant_engine::baseline::{self, BASELINE_B_IMAGE};
use recant_engine::cases::{self, Case, gemm_tile};
use recant_engine::config::Topology;
use recant_engine::kernels::{Run, gemm, gemm_clean};
use recant_engine::ledger::Mode;
use recant_engine::op::Dir;
use recant_engine::prices::{Prices, Tables};
use recant_workloads::qgemm::GemmInput;

const GEMM: &str = "INT8 GEMM tile";

fn case() -> Case {
    let cs = cases::all().expect("cases");
    cs.into_iter().find(|c| c.name == GEMM).expect("GEMM case")
}

/// Every register as configured, every link latch empty, every input
/// word consumed.
fn assert_clean(name: &str, run: &Run) {
    let (end, start) = (run.engine.state(), &run.initial);
    assert_eq!(end.regs, start.regs, "{name}: registers as configured");
    assert!(
        end.latches.iter().flatten().all(Option::is_none),
        "{name}: a word left in a latch"
    );
    assert!(
        end.inputs.iter().all(|i| i.is_empty()),
        "{name}: input left"
    );
}

fn assert_reverses(name: &str, run: &Run) {
    let mut e = run.engine.clone();
    let n = e.counters().cycles;
    assert_eq!(e.run(n, true), Ok(n), "{name}: backward run");
    assert_eq!(e.state(), &run.initial, "{name}: initial state restored");
    assert_eq!(e.counters().backward, e.counters().forward, "{name}");
}

#[test]
fn the_case_is_baseline_a_qgemm_bit_exact() {
    let c = case();
    assert!(c.matches_golden);
    assert!(
        c.instance.contains("Baseline A's `qgemm`"),
        "{}",
        c.instance
    );
    let input = GemmInput::tile();
    let (a, w, out) = input.operands();
    let (clean, run) = gemm_clean::run(&a, &w, &input.bias, &out).expect("runs");
    assert_eq!(clean, input.qgemm(), "the golden qgemm");
    // Baseline A's workload emits each int8 result as one word.
    let index = suite::NAMES
        .iter()
        .position(|&n| n == "qgemm")
        .expect("#26");
    let mut emitted = Vec::new();
    suite::run(index, |x| emitted.push(x));
    let words: Vec<u32> = clean.iter().map(|&v| u32::from(v as u8)).collect();
    assert_eq!(words, emitted, "Baseline A's result words");
    // The uncomputed tile returns what the garbage-keeping tile returns.
    let (kept, _) = gemm::run(&a, &w, &input.bias, &out).expect("runs");
    assert_eq!(clean, kept);
    let k = run.engine.counters();
    assert_eq!(k.cycles, 482);
    assert_eq!(c.run.engine.counters().cycles, 482);
}

#[test]
fn the_case_runs_back_and_leaves_no_garbage() {
    let c = case();
    assert_clean(GEMM, &c.run);
    assert_reverses(GEMM, &c.run);
    // The K loop starts from a zero word in every interior latch (12 east,
    // 12 south); the uncompute's drain takes them back.
    let full = c.run.initial.latches.iter().flatten().flatten().count();
    assert_eq!(full, 24);
    // Row i's east port: the a pass, C[i][3..=0], the second a pass.
    let topo = Topology::DEFAULT;
    let iters = gemm::iterations(16);
    let port = topo.port(topo.pe(0, 3), Dir::E).expect("east edge");
    assert_eq!(c.run.engine.output(port).len(), 2 * iters + 4);
    for (seed, k, zw, relu) in [(1, 1, 0, false), (4, 40, -3, true), (9, 5, 7, false)] {
        let (got, want, run) = gemm_tile(&GemmInput::random(seed, k, zw, relu)).expect("runs");
        assert_eq!(got, want, "seed {seed}");
        assert_clean(&format!("seed {seed} K {k}"), &run);
        assert_reverses(&format!("seed {seed} K {k}"), &run);
    }
}

#[test]
fn baseline_rows_are_read_from_both_tables() {
    let [a] = &baseline::rows_for(GEMM).expect("A")[..] else {
        panic!("one Baseline A row")
    };
    assert_eq!((a.workload, a.cycles), ("qgemm", 75_145.0));
    assert!((a.energy * 1e9 - 182.821).abs() < 1e-9);
    let [b] = &baseline::rows_b_for(GEMM).expect("B")[..] else {
        panic!("one Baseline B row")
    };
    assert_eq!(
        (BASELINE_B_IMAGE, b.workload, b.cycles),
        ("B-simd", "qgemm", 5_664.0)
    );
    assert!((b.energy * 1e9 - 38.073).abs() < 1e-9 && b.hz == 5e8);
    assert!((b.energy / a.energy - 0.20825).abs() < 1e-5);
    // 4,418 µm² of cells at 27 % utilization.
    let area = baseline::baseline_b_core_area_cm2().expect("area");
    assert!((area / (4418.0 / 0.27 * 1e-8) - 1.0).abs() < 1e-12);
    for other in ["CRC-32", "ChaCha20", "Q15 FIR", "Q15 FFT"] {
        assert!(baseline::rows_b_for(other).expect("none").is_empty());
    }
}

fn close(x: f64, want: f64) -> bool {
    (x / want - 1.0).abs() < 1e-4
}

fn closes(x: (f64, f64), want: (f64, f64)) -> bool {
    close(x.0, want.0) && close(x.1, want.1)
}

struct Apps {
    orbital: Vec<OrbitalRow>,
    stack: Vec<StackRow>,
}

fn apps() -> Apps {
    let t = Tables::committed().expect("tables");
    let prices = Prices::all(&t).expect("prices");
    let cs = vec![case()];
    Apps {
        orbital: apps_orbital::rows(&t, &cs, &prices).expect("App A"),
        stack: apps_stack3d::rows(&cs, &prices).expect("App B"),
    }
}

/// (set, mode, nJ, radiator mg, area ratio vs A, area ratio vs B).
type OrbitalPin = (
    &'static str,
    Mode,
    (f64, f64),
    (f64, f64),
    (f64, f64),
    (f64, f64),
);

const ORBITAL: [OrbitalPin; 4] = [
    (
        "stage2-10MHz",
        Mode::Clocked,
        (18.8457, 25.3985),
        (4.72930, 6.37371),
        (0.103083, 0.138926),
        (0.494990, 0.667101),
    ),
    (
        "stage2-10MHz",
        Mode::Gated,
        (4.90989, 5.61381),
        (1.23213, 1.40877),
        (0.0268563, 0.0307066),
        (0.128960, 0.147449),
    ),
    (
        "stage2-1MHz",
        Mode::Clocked,
        (16.7946, 20.8942),
        (0.421457, 0.524337),
        (0.0918635, 0.114288),
        (0.441115, 0.548794),
    ),
    (
        "stage2-1MHz",
        Mode::Gated,
        (4.39754, 4.86292),
        (0.110355, 0.122034),
        (0.0240538, 0.0265993),
        (0.115503, 0.127726),
    ),
];

#[test]
fn orbital_qgemm_radiator_mass_and_seu_are_pinned() {
    let a = apps();
    assert_eq!(a.orbital.len(), ORBITAL.len());
    for (set, mode, nj, mg, vs_a, vs_b) in ORBITAL {
        let r = a
            .orbital
            .iter()
            .find(|r| r.set == set && r.mode == mode)
            .expect("row");
        assert_eq!(r.label, crate::want_label(set));
        assert!(
            closes((r.energy_j.0 * 1e9, r.energy_j.1 * 1e9), nj),
            "{r:?}"
        );
        assert!(
            closes((r.radiator_g.0 * 1e3, r.radiator_g.1 * 1e3), mg),
            "{r:?}"
        );
        assert!(close(r.leo_upsets_per_day, 1.50405e-3), "{r:?}");
        let b: &OrbitalBaseline = r.baseline.as_ref().expect("Baseline A");
        assert_eq!(b.workload, "qgemm");
        assert!(
            closes(b.area_ratio, vs_a),
            "{set} {mode:?} {:?}",
            b.area_ratio
        );
        assert!(close(b.radiator_cm2, 0.0294277) && b.matched_radiator_cm2.1 < b.radiator_cm2);
        let [bb] = &r.baseline_b[..] else {
            panic!("one Baseline B side")
        };
        assert!(
            closes(bb.area_ratio, vs_b),
            "{set} {mode:?} {:?}",
            bb.area_ratio
        );
        assert!(close(bb.radiator_cm2, 0.0813064) && close(bb.energy_j * 1e9, 38.073));
        // The array's radiator over B's is its energy over B's, E / E_B.
        let e = r.energy_j.1 / bb.energy_j;
        assert!((bb.area_ratio.1 / e - 1.0).abs() < 1e-9);
    }
    let md = apps_orbital::markdown(&a.orbital);
    assert!(md.contains("### Baseline B sensitivity (CV32E40P `B-simd`, #49)"));
    assert!(md.contains("| `qgemm` 182.821 | `qgemm` | 38.073 | 0.208 |"));
    assert!(md.contains("is not mapped on the array [I]") && md.contains("`deflate`"));
}

/// (set, interconnect, mode, W/cm² per tier, tiers, limit, ratio vs A,
/// ratio vs B).
type StackPin = (
    &'static str,
    &'static str,
    Mode,
    (f64, f64),
    u32,
    Limit,
    f64,
    f64,
);

const STACK: [StackPin; 4] = [
    (
        "stage2-10MHz",
        "hybrid bonds",
        Mode::Clocked,
        (0.291425, 0.392755),
        75,
        Limit::Skew,
        2.92317,
        0.537440,
    ),
    (
        "stage2-10MHz",
        "TSV array",
        Mode::Gated,
        (0.0759250, 0.0868102),
        23,
        Limit::Skew,
        0.896439,
        0.164815,
    ),
    (
        "stage2-1MHz",
        "hybrid bonds",
        Mode::Gated,
        (0.00680021, 0.00751987),
        256,
        Limit::Cap,
        0.997776,
        0.183446,
    ),
    (
        "stage2-1MHz",
        "TSV array",
        Mode::Clocked,
        (0.0259706, 0.0323102),
        53,
        Limit::Skew,
        0.206571,
        0.0379791,
    ),
];

#[test]
fn stack_qgemm_w_per_cm2_and_tiers_are_pinned() {
    let a = apps();
    assert_eq!(a.stack.len(), 8, "2 picks × 2 interconnects × 2 modes");
    for (set, ic, mode, w, tiers, limit, vs_a, vs_b) in STACK {
        let r = a
            .stack
            .iter()
            .find(|r| r.set == set && r.interconnect == ic && r.mode == mode)
            .expect("row");
        assert_eq!(r.label, crate::want_label(set));
        assert!(closes(r.w_per_cm2_per_tier, w), "{r:?}");
        assert_eq!((r.max_tiers, r.limit), ((tiers, tiers), limit), "{r:?}");
        let b: &StackBaseline = r.baseline.as_ref().expect("Baseline A");
        assert_eq!((b.workload, b.max_tiers), ("qgemm", 2));
        assert!(close(b.w_per_cm2_per_tier, 36.2674));
        assert!(
            close(b.throughput_ratio.1, vs_a),
            "{:?}",
            b.throughput_ratio
        );
        let [bb] = &r.baseline_b[..] else {
            panic!("one Baseline B side")
        };
        assert_eq!((bb.workload, bb.max_tiers), ("qgemm", 4));
        assert!(close(bb.w_per_cm2_per_tier, 20.5401));
        assert!(
            close(bb.throughput_ratio.1, vs_b),
            "{:?}",
            bb.throughput_ratio
        );
    }
    let md = apps_stack3d::markdown(&a.stack);
    assert!(md.contains("### Baseline B sensitivity (CV32E40P `B-simd`, #49)"));
    assert!(md.contains("| `qgemm` | 20.540 | 4 | 2.1580e9 | 0.537..0.537 |"));
}
