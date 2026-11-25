//! The automatic mapper (slice 1, `recant_engine::map`) on real programs:
//! the straight-line examples of spec/lang/examples and kernels lifted
//! from the rustc LLVM IR of `recant-lift-kernels`. For every mapped
//! program each record's output equals `recant_mir::interp::run` on the
//! same store and the program's golden value; a full backward run gives
//! back the initial state with the forward run's activity; and every
//! register of every PE ends as it started (no garbage). The quarter
//! round maps to exactly the hand-mapped `chacha::quarter_round_plan`.

use recant_engine::cases::Lcg;
use recant_engine::config::Topology;
use recant_engine::counters::Activity;
use recant_engine::kernels::{Run, chacha};
use recant_engine::map::{MapError, Mapped, map};
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_workloads::{chacha20, crc32};

/// The lifter's fixture, compiled for a 32-bit target.
const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");

/// Fuel for the reference runs: every program here is straight-line.
const FUEL: u32 = 64;

/// The RFC 8439 §2.1.1 quarter-round input.
const QR: [u32; 4] = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];

/// An example's source and its R-MIR module.
pub(crate) fn example(name: &str) -> (String, Module) {
    let path = format!(
        "{}/../../spec/lang/examples/{name}.rc",
        env!("CARGO_MANIFEST_DIR")
    );
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let p = recant_syntax::parse_checked(&src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    (src, m)
}

/// A kernel lifted from the fixture's IR.
pub(crate) fn lifted(name: &str) -> recant_lift::Lifted {
    recant_lift::lift(KERNELS, name).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// The full store of a record: the received words in place, 0 elsewhere.
fn store(vars: usize, recv: &[usize], rec: &[u32]) -> Vec<u32> {
    let mut s = vec![0; vars];
    for (&i, &w) in recv.iter().zip(rec) {
        s[i] = w;
    }
    s
}

/// The expected store of record (lane, record, start), when known.
type Golden<'a> = &'a dyn Fn(usize, usize, &[u32]) -> Option<Vec<u32>>;

/// Map, run, and check (a)–(d) on every record of every lane; `golden`
/// gives the expected store of a record when one is known. Returns the
/// mapping and the forward activity.
fn check(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: Golden,
) -> (Mapped, Activity) {
    let m = map(c, recv, lanes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut run = m.plan.execute().unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let vars = c.module().vars.len();
    let out = m.outputs(&run);
    assert_eq!(out.len(), lanes.len(), "{name}: lanes");
    let mut known = 0;
    for (l, (got, recs)) in out.iter().zip(lanes).enumerate() {
        assert_eq!(got.len(), recs.len(), "{name}: lane {l} records");
        for (r, (got, rec)) in got.iter().zip(recs).enumerate() {
            let start = store(vars, recv, rec);
            let want = recant_mir::interp::run(c, Dir::Forward, FUEL, 0, &start)
                .unwrap_or_else(|s| panic!("{name}: interp {s:?}"));
            assert_eq!(got, &want, "{name}: lane {l} record {r} (a) interp");
            if let Some(g) = golden(l, r, &start) {
                assert_eq!(got, &g, "{name}: lane {l} record {r} (b) golden");
                known += 1;
            }
        }
    }
    assert!(known > 0, "{name}: some record has a golden value");
    let state = run.engine.state().clone();
    assert_eq!(state.regs, run.initial.regs, "{name}: (d) registers");
    assert_eq!(state.latches, run.initial.latches, "{name}: (d) latches");
    let forward = restore(name, &mut run);
    (m, forward)
}

/// (c): a full backward run gives back the initial state, with the
/// forward run's activity. Returns the forward activity.
fn restore(name: &str, run: &mut Run) -> Activity {
    let e = &mut run.engine;
    let cycles = e.counters().cycles;
    let ran = e
        .run(cycles, true)
        .unwrap_or_else(|f| panic!("{name}: backward {f:?}"));
    assert_eq!(ran, cycles, "{name}: backward cycles");
    assert_eq!(e.state(), &run.initial, "{name}: (c) initial state");
    let k = e.counters();
    assert_eq!(k.backward, k.forward, "{name}: (c) backward activity");
    k.forward.clone()
}

/// `lanes` lanes of `records` records of `recv.len()` words: lane 0 starts
/// with `fixed` (stores of `vars` words), the rest are random.
fn records(
    g: &mut Lcg,
    fixed: &[Vec<u32>],
    recv: &[usize],
    lanes: usize,
    records: usize,
) -> Vec<Vec<Vec<u32>>> {
    (0..lanes)
        .map(|l| {
            (0..records)
                .map(|r| match fixed.get(r).filter(|_| l == 0) {
                    Some(s) => recv.iter().map(|&i| s[i]).collect(),
                    None => recv.iter().map(|_| g.next_u32()).collect(),
                })
                .collect()
        })
        .collect()
}

/// An example's `// run:` stores and results.
fn run_lines(src: &str) -> Vec<(Vec<u32>, Vec<u32>)> {
    recant_syntax::runs::runs(src)
        .expect("run lines")
        .into_iter()
        .map(|r| match r.want {
            recant_syntax::runs::Outcome::Ok(w) => (r.start, w),
            other => panic!("a stop: {other:?}"),
        })
        .collect()
}

/// Map an example on `lanes` lanes with every variable received; lane 0
/// carries the `// run:` lines.
fn example_case(name: &str, lanes: usize, recs: usize, seed: u32) -> (Mapped, Activity) {
    let (src, m) = example(name);
    let c = wf::check(&m).expect("well formed");
    let runs = run_lines(&src);
    let recv: Vec<usize> = (0..m.vars.len()).collect();
    let starts: Vec<Vec<u32>> = runs.iter().map(|(s, _)| s.clone()).collect();
    let input = records(&mut Lcg(seed), &starts, &recv, lanes, recs);
    let golden =
        |l: usize, r: usize, _: &[u32]| (l == 0).then(|| runs.get(r).map(|x| x.1.clone()))?;
    check(name, &c, &recv, &input, &golden)
}

/// The quarter round as a store.
fn qr_golden(s: &[u32]) -> Vec<u32> {
    let (a, b, c, d) = chacha20::quarter_round(s[0], s[1], s[2], s[3]);
    vec![a, b, c, d]
}

#[test]
fn the_chacha_example_maps_to_the_hand_mapped_quarter_round() {
    let (m, _) = example_case("chacha_quarter_round", 1, 1, 1);
    let words = QR;
    let hand = chacha::quarter_round_plan(words);
    assert_eq!(m.plan.config, hand.config, "(e) the same configuration");
    assert_eq!(m.plan.config.cycles(), 20);
    assert_eq!(m.iteration.len(), 20);
    assert_eq!((m.consts, m.temps), (0, 0));
    assert_eq!(m.plan.inputs, hand.inputs);
    let (ours, theirs) = (
        m.plan.execute().expect("runs"),
        hand.execute().expect("runs"),
    );
    assert_eq!(
        ours.engine.counters(),
        theirs.engine.counters(),
        "(e) the same counters"
    );
    assert_eq!(ours.engine.state(), theirs.engine.state());
}

#[test]
fn the_chacha_example_streams_records() {
    let (m, _) = example_case("chacha_quarter_round", 3, 5, 2);
    assert_eq!(m.plan.config.cycles(), 20 * 5);
}

#[test]
fn shift_rotate_maps() {
    let (m, _) = example_case("shift_rotate", 4, 3, 3);
    // XOR-into shifts, XOR, ROTL: no constant, no temporary
    assert_eq!((m.consts, m.temps), (0, 0));
    assert_eq!(m.iteration.len(), 3 + 4 + 3);
}

#[test]
fn dot_product_maps_with_its_multiplier_latency() {
    let (m, act) = example_case("dot_product", 3, 4, 4);
    assert_eq!((m.consts, m.temps), (0, 0));
    use recant_engine::op::Class;
    // three MACs forward, three MSUBs uncalled, per record per lane
    assert_eq!(act.of(Class::Mul), 6 * 4 * 3);
    // 8 RECV, 6 multiplies, XOR, 8 SEND, 10 NOPs: each multiply's
    // result waits 3 cycles before the next read (the SENDs wait for the
    // last MSUB), so
    // back-to-back records ran above without a fault
    assert_eq!(m.iteration.len(), 33);
}

#[test]
fn linear_layer_maps() {
    let (m, _) = example_case("linear_layer", 2, 3, 5);
    // the literal 5 is the one constant; x3 ^= x2 ^ (x0 << 3) needs none
    assert_eq!((m.consts, m.temps), (1, 0));
    assert_eq!(m.iteration.len(), 28);
}

#[test]
fn lifted_qr_matches_the_hand_mapped_quarter_round() {
    let l = lifted("kernels::qr");
    let c = l.checked().expect("well formed");
    let recv = [0, 1, 2, 3];
    let lanes = vec![vec![QR.to_vec()]];
    let golden = |_: usize, _: usize, s: &[u32]| Some(qr_golden(s));
    let (m, act) = check("kernels::qr", &c, &recv, &lanes, &golden);
    assert_eq!(m.plan.config.cycles(), 20, "(f) 20 cycles");
    let hand = chacha::quarter_round_plan(QR).execute().expect("runs");
    assert_eq!(
        act.classes,
        hand.engine.counters().forward.classes,
        "(f) the same op classes"
    );
}

#[test]
fn twelve_lanes_run_the_quarter_round_in_parallel() {
    let (_, m) = example("chacha_quarter_round");
    let c = wf::check(&m).expect("well formed");
    let recv = [0, 1, 2, 3];
    let input = records(&mut Lcg(12), &[], &recv, 12, 3);
    let flat: Vec<&Vec<u32>> = input.iter().flatten().collect();
    for (i, a) in flat.iter().enumerate() {
        assert!(flat[i + 1..].iter().all(|b| a != b), "distinct inputs");
    }
    let golden = |_: usize, _: usize, s: &[u32]| Some(qr_golden(s));
    let (m, _) = check("12-lane quarter round", &c, &recv, &input, &golden);
    assert_eq!(m.lanes.len(), 12);
    let pes: Vec<usize> = m.lanes.iter().map(|l| l.pe).collect();
    let topo = Topology::DEFAULT;
    assert!(pes.iter().all(|&pe| topo.first_port(pe).is_some()));
    assert_eq!(m.plan.config.cycles(), 20 * 3, "(g) the lanes run at once");
}

#[test]
fn lifted_crc32_step_maps() {
    let l = lifted("kernels::crc32_step");
    let c = l.checked().expect("well formed");
    let mut g = Lcg(32);
    let recv = [0, 1];
    let lanes: Vec<Vec<Vec<u32>>> = (0..4)
        .map(|_| {
            (0..4)
                .map(|_| {
                    let s = l.store(&[g.next_u32(), g.next_u32()]);
                    vec![s[0], s[1]]
                })
                .collect()
        })
        .collect();
    let out = l.out();
    let vars = l.module.vars.len();
    let golden = |_: usize, _: usize, s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = crc32::step(s[0], s[1] == 1);
        Some(w)
    };
    let (m, _) = check("kernels::crc32_step", &c, &recv, &lanes, &golden);
    assert_eq!(m.vars, vars);
    assert_eq!((m.consts, m.temps), (2, 4), "1 and the polynomial");
    assert_eq!(m.iteration.len(), 130);
}

#[test]
fn lifted_crc32_byte_needs_more_registers_than_a_pe_has() {
    let l = lifted("kernels::crc32_byte");
    let c = l.checked().expect("well formed");
    let lanes = vec![vec![vec![0xffff_ffff, 0x31]]];
    let r = map(&c, &[0, 1], &lanes).map(|m| m.vars);
    assert_eq!(
        r,
        Err(MapError::Registers {
            vars: 25,
            consts: 8,
            temps: 4
        }),
        "25 variables, 1, the polynomial and the bit masks 2..64, and a temporary stack of 4"
    );
}
