//! The automatic mapper (slices 1 to 3, `recant_engine::map`) on real
//! programs: the straight-line examples of spec/lang/examples and kernels
//! lifted from the rustc LLVM IR of `recant-lift-kernels`. For every
//! mapped program each record's output equals the sent variables of
//! `recant_mir::interp::run` on the same store and of the program's golden
//! value, and the interpreter ends every variable not sent at 0; a full
//! backward run gives back the initial state with the forward run's
//! activity; and every register of every PE ends as it started (no
//! garbage). The quarter round maps to exactly the hand-mapped
//! `chacha::quarter_round_plan`; the CRC-32 steps map to `CSWAP`s and
//! shifts, with no multiplier and no adder.

use recant_engine::config::Topology;
use recant_engine::counters::Activity;
use recant_engine::kernels::{Run, chacha};
use recant_engine::map::{Mapped, map};
use recant_engine::op::Class;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_workloads::qgemm::Lcg;
use recant_workloads::{chacha20, crc32};

/// The lifter's fixture, compiled for a 32-bit target.
const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");

/// Fuel for the reference runs: every program here is straight-line.
const FUEL: u32 = 64;

/// The RFC 8439 §2.1.1 quarter-round input.
pub(crate) const QR: [u32; 4] = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];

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
pub(crate) type Golden<'a> = &'a dyn Fn(usize, usize, &[u32]) -> Option<Vec<u32>>;

/// Map, run, and check (a)–(d) on every record of every lane; `golden`
/// gives the expected store of a record when one is known. Returns the
/// mapping and the forward activity.
pub(crate) fn check(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: Golden,
) -> (Mapped, Activity) {
    let m = map(c, recv, lanes).unwrap_or_else(|e| panic!("{name}: {e}"));
    verify(name, c, recv, lanes, golden, m)
}

/// Run the mapping `m` of `c` and check (a)–(d) as [`check`] does.
pub(crate) fn verify(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: Golden,
    m: Mapped,
) -> (Mapped, Activity) {
    let mut run = m.plan.execute().unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let vars = c.module().vars.len();
    let out = m.outputs(&run);
    assert_eq!(out.len(), lanes.len(), "{name}: lanes");
    assert!(recv.iter().all(|i| m.sent.contains(i)), "{name}: recv sent");
    let sent = |s: &[u32]| m.sent.iter().map(|&i| s[i]).collect::<Vec<u32>>();
    let mut known = 0;
    for (l, (got, recs)) in out.iter().zip(lanes).enumerate() {
        assert_eq!(got.len(), recs.len(), "{name}: lane {l} records");
        for (r, (got, rec)) in got.iter().zip(recs).enumerate() {
            let start = store(vars, recv, rec);
            let want = recant_mir::interp::run(c, Dir::Forward, FUEL, 0, &start)
                .unwrap_or_else(|s| panic!("{name}: interp {s:?}"));
            assert_eq!(got, &sent(&want), "{name}: lane {l} record {r} (a) interp");
            for i in (0..vars).filter(|i| !m.sent.contains(i)) {
                assert_eq!(
                    want[i], 0,
                    "{name}: lane {l} record {r} unsent {i} ends at 0"
                );
            }
            if let Some(g) = golden(l, r, &start) {
                assert_eq!(want, g, "{name}: lane {l} record {r} (b) golden");
                assert_eq!(got, &sent(&g), "{name}: lane {l} record {r} (b) golden");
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
pub(crate) fn records(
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
pub(crate) fn qr_golden(s: &[u32]) -> Vec<u32> {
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
    // three MACs forward, three MSUBs uncalled, per record per lane
    assert_eq!(act.of(Class::Mul), 6 * 4 * 3);
    // 8 RECV, 6 multiplies, XOR, 8 SEND, 10 NOPs: each multiply's result
    // waits 3 cycles before the next read (the SENDs wait for the last
    // MSUB), so back-to-back records ran above without a fault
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
    let pes: Vec<usize> = m.lanes.iter().map(|l| l.sites[0].pe).collect();
    let topo = Topology::DEFAULT;
    assert!(pes.iter().all(|&pe| topo.first_port(pe).is_some()));
    assert_eq!(m.plan.config.cycles(), 20 * 3, "(g) the lanes run at once");
}

/// No multiplier and no adder in the iteration or the run.
fn no_mul_no_adder(name: &str, m: &Mapped, act: &Activity) {
    let bad = |c: Class| matches!(c, Class::Mul | Class::Adder);
    assert!(
        m.iteration.iter().all(|op| !bad(op.class())),
        "{name}: a multiply or an adder op"
    );
    assert_eq!((act.of(Class::Mul), act.of(Class::Adder)), (0, 0), "{name}");
}

/// `lanes` lanes of `recs` records of the lifted CRC-32 kernel `l`: a
/// random register and a random datum (cut to its width) each.
pub(crate) fn crc_records(
    l: &recant_lift::Lifted,
    seed: u32,
    lanes: usize,
    recs: usize,
) -> Vec<Vec<Vec<u32>>> {
    let mut g = Lcg(seed);
    (0..lanes)
        .map(|_| {
            (0..recs)
                .map(|_| {
                    let s = l.store(&[g.next_u32(), g.next_u32()]);
                    vec![s[0], s[1]]
                })
                .collect()
        })
        .collect()
}

#[test]
fn lifted_crc32_step_maps_to_cswaps() {
    let l = lifted("kernels::crc32_step");
    let c = l.checked().expect("well formed");
    let lanes = crc_records(&l, 32, 4, 4);
    let out = l.out();
    let golden = |_: usize, _: usize, s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = crc32::step(s[0], s[1] == 1);
        Some(w)
    };
    let (m, act) = check("kernels::crc32_step", &c, &[0, 1], &lanes, &golden);
    assert_eq!(m.vars, l.module.vars.len());
    assert_eq!(
        m.sent,
        vec![0, 1, out],
        "the two temporaries stay in the PE"
    );
    // 1 and the polynomial; the select's condition and its `x ^ POLY` arm
    assert_eq!((m.consts, m.temps), (2, 2));
    no_mul_no_adder("kernels::crc32_step", &m, &act);
    // 2 RECV, SRLX, two selects of 11 (4 to build the condition and the
    // arm, CSWAP, XOR, CSWAP, 4 to clear), XOR, SRLX, 3 SEND: no NOP
    assert_eq!(m.iteration.len(), 30);
}

#[test]
fn lifted_crc32_byte_maps_on_one_pe() {
    let l = lifted("kernels::crc32_byte");
    let c = l.checked().expect("well formed");
    let lanes = crc_records(&l, 33, 3, 3);
    let out = l.out();
    let golden = |_: usize, _: usize, s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = crc32::update_byte(s[0], s[1] as u8);
        Some(w)
    };
    let (m, act) = check("kernels::crc32_byte", &c, &[0, 1], &lanes, &golden);
    // 25 variables + 1 and the polynomial + 2 temporaries = 29 <= 31: the
    // bit tests need no mask constant
    assert_eq!((m.vars, m.consts, m.temps), (25, 2, 2));
    assert_eq!(m.sent, vec![0, 1, out], "22 temporaries stay in the PE");
    no_mul_no_adder("kernels::crc32_byte", &m, &act);
    assert_eq!(m.iteration.len(), 198);
    // the standard check value: CRC-32 of "123456789", byte by byte
    let mut crc = 0xffff_ffff;
    for &b in b"123456789" {
        let m = map(&c, &[0, 1], &[vec![vec![crc, u32::from(b)]]]).expect("maps");
        let run = m.plan.execute().expect("runs");
        let at = m.sent.iter().position(|&i| i == out).expect("out sent");
        crc = m.outputs(&run)[0][0][at];
    }
    assert_eq!(!crc, 0xCBF4_3926);
}

/// `kernels::ops_compare` (recant-lift-kernels), restated as the golden.
fn ops_compare(a: u32, b: u32, x: i32, y: i32) -> u32 {
    let mut r = a ^ b;
    if (a >= b) | (x <= y) {
        r = r.wrapping_mul(3);
    }
    if (x >= y) | (a < 9) {
        r = r.rotate_left(5);
    }
    if (x <= y) ^ (b >= a) {
        r ^= 0x55;
    }
    r
}

/// A lifted one-output kernel with only its inputs received, on 2 lanes
/// of 3 random records (cut to the inputs' widths); `f` is its golden.
fn lifted_case(name: &str, seed: u32, f: impl Fn(&[u32]) -> u32) -> Mapped {
    let l = lifted(name);
    let c = l.checked().expect("well formed");
    let recv: Vec<usize> = (0..l.inputs.len()).collect();
    let mut g = Lcg(seed);
    let lanes: Vec<Vec<Vec<u32>>> = (0..2)
        .map(|_| {
            (0..3)
                .map(|_| {
                    let args: Vec<u32> = recv.iter().map(|_| g.next_u32()).collect();
                    l.store(&args)[..recv.len()].to_vec()
                })
                .collect()
        })
        .collect();
    let out = l.out();
    let golden = |_: usize, _: usize, s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = f(s);
        Some(w)
    };
    check(name, &c, &recv, &lanes, &golden).0
}

#[test]
fn an_unproved_ancilla_is_still_sent() {
    // Slice 8: `call dot; x7 ^= x6; uncall dot` mirrors `Step::Call`, so
    // `dot_product.rc`'s accumulator `x6` is now proved clean and stays in
    // the PE (`sent` omits 6; `verify` checks the interpreter ends `x6` at 0).
    let (src, m) = example("dot_product");
    let c = wf::check(&m).expect("well formed");
    let runs = run_lines(&src);
    let recv = [0, 1, 2, 3, 4, 5];
    let fixed: Vec<Vec<u32>> = runs.iter().map(|(s, _)| s.clone()).collect();
    let input = records(&mut Lcg(44), &fixed, &recv, 2, 3);
    let golden = |l: usize, r: usize, s: &[u32]| {
        let mut w = s.to_vec();
        w[7] = (0..3).fold(0u32, |a, i| a.wrapping_add(s[i].wrapping_mul(s[i + 3])));
        let run = runs.get(r).filter(|_| l == 0).map(|x| &x.1);
        assert!(run.is_none_or(|want| *want == w), "the run line");
        Some(w)
    };
    let (m, _) = check("dot_product", &c, &recv, &input, &golden);
    assert_eq!(m.sent, vec![0, 1, 2, 3, 4, 5, 7]);
    // A semantically clean ancilla whose undo is not a syntactic mirror
    // (`(0 ^ x) - x == 0`, `^=` vs `-=`) is still sent (the proof fails closed).
    let prog = recant_syntax::parse_checked("x y t\nprocedure main\n  t ^= x; y ^= t; t -= x")
        .expect("parses");
    let um = recant_mir::lower::lower(&prog).expect("lowers");
    let uc = wf::check(&um).expect("well formed");
    let ulanes = vec![vec![vec![0], vec![42]], vec![vec![u32::MAX], vec![7]]];
    let (um, _) = check("unproved_ancilla", &uc, &[0], &ulanes, &|_, _, s| {
        Some(vec![s[0], s[1] ^ s[0], 0])
    });
    assert_eq!(um.sent, vec![0, 1, 2]);
}

#[test]
fn a_rotation_by_an_expression_maps() {
    // t3 rotl= (y - y) + 32: the amount into a temporary, five stages
    let (m, _) = example_case("expressions", 2, 3, 45);
    assert_eq!((m.consts, m.temps), (6, 3));
    assert_eq!(m.iteration.len(), 120);
}

#[test]
fn lifted_operator_kernels_keep_their_clean_ancillas() {
    let m = lifted_case("kernels::ops_minmax", 42, |s| {
        let (a, b) = (s[0] as u8 as i8, s[1] as u8 as i8);
        let (c, d) = (s[2] as u16, s[3] as u16);
        let lo = (a.min(b) ^ (a.max(b) << 1)) as u8;
        let hi = c.min(d) ^ (c.max(d) >> 1);
        u32::from(lo) | (u32::from(hi) << 8)
    });
    assert_eq!((m.vars, m.sent.clone()), (10, vec![0, 1, 2, 3, 4]));
    let m = lifted_case("kernels::ops_sext", 43, |s| {
        let (b, c, x) = (s[0] != 0, s[1] as u8 as i8, s[2] as i32);
        ((-i32::from(b)) ^ i32::from(c).wrapping_mul(x)) as u32
    });
    assert_eq!((m.vars, m.sent), (5, vec![0, 1, 2, 3]));
    // slice 3 mirrors `rotl= 5` with `rotr= 5`: all 7 ancillas proved clean
    let m = lifted_case("kernels::ops_compare", 41, |s| {
        ops_compare(s[0], s[1], s[2] as i32, s[3] as i32)
    });
    assert_eq!((m.vars, m.sent), (12, vec![0, 1, 2, 3, 4]));
}
