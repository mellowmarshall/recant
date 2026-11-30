//! The automatic mapper (slice 7) on real counted fixed-bound reversible
//! loops: `spec/lang/examples/scoped/{popcount,arx_hash,nested_locals}.rc`,
//! lifted RV32IM / rustc loop kernels (`suite::checksum::crc32c_word`,
//! clang C99 `crc32_byte`, `kernels::chacha20::rounds`), standalone counted
//! loops (`lo == hi`, `step > 1`, downward `-=`, nested loops, loops in
//! guarded `if` arms), and fail-closed refusals (unbounded `sum_loop.rc`,
//! `called_loop.rc`, `loop_stops.rc`, `step == 0`, wraparound, body or
//! callee writes index, unproved entry assertion).

use crate::map::{example, lifted};
use crate::map_spread::SUITE;
use recant_engine::counters::Activity;
use recant_engine::map::{MapError, Mapped, Unsupported, map, map_on};
use recant_lift::Lifted;
use recant_lift_suite::checksum;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_workloads::qgemm::Lcg;
use recant_workloads::{chacha20, crc32};

/// Clang-emitted RV32IM C99 kernels fixture (`crates/recant-lift/tests/data/clang_c99/`).
const CLANG_RV32IM: &str =
    include_str!("../../../recant-lift/tests/data/clang_c99/kernels_rv32im.ll");

const FUEL: u32 = 64;
const BUDGET: u32 = 1 << 12;

pub(crate) fn parse_rc(src: &str) -> Module {
    let p = recant_syntax::parse_checked(src).unwrap_or_else(|d| panic!("parse: {d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("lower: {d:?}"))
}

fn store(vars: usize, recv: &[usize], rec: &[u32]) -> Vec<u32> {
    let mut s = vec![0; vars];
    for (&i, &w) in recv.iter().zip(rec) {
        s[i] = w;
    }
    s
}

/// Run `m`, verify bit-exact forward parity against `recant_mir::interp` and
/// `golden`, verify unsent vars end at 0, verify clean registers and empty
/// latches, and verify full backward restoration with matching activity.
pub(crate) fn verify_loop(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Option<Vec<u32>>,
    m: Mapped,
) -> (Mapped, Activity, Vec<Vec<Vec<u32>>>) {
    let mut run = m.plan.execute().unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let vars = c.module().vars.len();
    let out = m.outputs(&run);
    assert_eq!(out.len(), lanes.len(), "{name}: lanes");
    assert!(recv.iter().all(|i| m.sent.contains(i)), "{name}: recv sent");
    let sent = |s: &[u32]| m.sent.iter().map(|&i| s[i]).collect::<Vec<u32>>();
    for (l, (got, recs)) in out.iter().zip(lanes).enumerate() {
        assert_eq!(got.len(), recs.len(), "{name}: lane {l} records");
        for (r, (got, rec)) in got.iter().zip(recs).enumerate() {
            let start = store(vars, recv, rec);
            let want = recant_mir::interp::run(c, Dir::Forward, FUEL, BUDGET, &start)
                .unwrap_or_else(|s| panic!("{name}: interp {s:?}"));
            assert_eq!(got, &sent(&want), "{name}: lane {l} record {r} interp");
            for i in (0..vars).filter(|i| !m.sent.contains(i)) {
                assert_eq!(want[i], 0, "{name}: lane {l} record {r} unsent {i}");
            }
            if let Some(g) = golden(&start) {
                assert_eq!(want, g, "{name}: lane {l} record {r} golden interp");
                assert_eq!(got, &sent(&g), "{name}: lane {l} record {r} golden engine");
            }
        }
    }
    let state = run.engine.state().clone();
    assert_eq!(state.regs, run.initial.regs, "{name}: registers clean");
    assert_eq!(state.latches, run.initial.latches, "{name}: latches clean");
    assert!(
        state.latches.iter().flatten().all(Option::is_none),
        "{name}: latches empty"
    );
    let cycles = run.engine.counters().cycles;
    let ran = run
        .engine
        .run(cycles, true)
        .unwrap_or_else(|f| panic!("{name}: backward {f:?}"));
    assert_eq!(ran, cycles, "{name}: backward cycles");
    assert_eq!(run.engine.state(), &run.initial, "{name}: backward state");
    let k = run.engine.counters();
    assert_eq!(k.backward, k.forward, "{name}: backward activity");
    let ran_act = Activity {
        latch_word_cycles: 0,
        ..k.forward.clone()
    };
    assert_eq!(
        ran_act,
        Activity::of_schedule(&m.plan.config),
        "{name}: schedule activity"
    );
    let fwd = k.forward.clone();
    (m, fwd, out)
}

/// Map on `K = 1` (`map` and `map_on(.., 1)`) and on `K = 2` (`map_on(.., 2)`),
/// verifying identical outputs and full forward/backward parity on both.
pub(crate) fn check_one_and_two(
    name: &str,
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Option<Vec<u32>>,
) -> ((Mapped, Activity), (Mapped, Activity)) {
    let m1 = map(c, recv, lanes).unwrap_or_else(|e| panic!("{name} K=1: {e}"));
    let one = map_on(c, recv, lanes, 1).unwrap_or_else(|e| panic!("{name} map_on 1: {e}"));
    assert_eq!(m1.plan.config, one.plan.config, "{name}: map_on 1 == map");
    let (m1, a1, base_out) = verify_loop(name, c, recv, lanes, golden, m1);

    let m2 = map_on(c, recv, lanes, 2).unwrap_or_else(|e| panic!("{name} K=2: {e}"));
    assert_eq!(m2.sent, m1.sent, "{name}: K=2 sent == K=1 sent");
    let (m2, a2, out2) = verify_loop(name, c, recv, lanes, golden, m2);
    assert_eq!(out2, base_out, "{name}: K=2 outputs == K=1 outputs");
    ((m1, a1), (m2, a2))
}

fn lifted_lanes(l: &Lifted, seed: u32) -> Vec<Vec<Vec<u32>>> {
    let n = l.inputs.len();
    let mut g = Lcg(seed);
    (0..2)
        .map(|li| {
            (0..3)
                .map(|r| {
                    let args: Vec<u32> = match (li, r) {
                        (0, 0) => vec![0; n],
                        (0, 1) => vec![u32::MAX; n],
                        _ => (0..n).map(|_| g.next_u32()).collect(),
                    };
                    l.store(&args)[..n].to_vec()
                })
                .collect()
        })
        .collect()
}

#[test]
fn popcount_example_maps_on_one_pe_and_cluster() {
    let (_, module) = example("scoped/popcount");
    let c = wf::check(&module).expect("well formed");
    let mut g = Lcg(701);
    let lanes = vec![
        vec![
            vec![0xf0f0_f0f0, 0],
            vec![0xffff_ffff, 3],
            vec![0, 0],
            vec![0x8000_0001, 7],
        ],
        vec![
            vec![1, 0],
            vec![0x5555_aaaa, 10],
            vec![g.next_u32(), g.next_u32()],
            vec![g.next_u32(), g.next_u32()],
        ],
    ];
    let golden = |s: &[u32]| Some(vec![s[0], s[1].wrapping_add(s[0].count_ones()), 0]);
    let ((m1, _), (m2, a2)) = check_one_and_two("scoped/popcount", &c, &[0, 1], &lanes, &golden);
    assert_eq!(m1.regs, vec![(3, 2, 1)]);
    assert_eq!(m1.sent, vec![0, 1], "for-index slot stays in PE");
    assert_eq!(m1.iteration.len(), 14);
    assert_eq!(m1.plan.config.cycles(), 656);
    assert_eq!(m1.plan.config.segments.len(), 3);
    assert_eq!(m1.plan.config.repeat, 4);
    // On K=2, site 0 holds (x, c) and site 1 holds index i: zero inter-PE traffic.
    assert_eq!(m2.regs, vec![(2, 1, 1), (1, 2, 0)]);
    assert_eq!(m2.iteration.len(), 12);
    assert_eq!(m2.plan.config.cycles(), 528);
    assert_eq!(m2.plan.config.segments.len(), 3);
    assert_eq!(m2.plan.config.repeat, 4);
    assert_eq!(a2.link_words, 0);
    // Passing the `for` index in `recv` cannot prove entry `i == 0`: refused.
    assert_eq!(
        map(&c, &[0, 1, 2], &[vec![vec![1, 0, 7]]]).unwrap_err(),
        MapError::Assert {
            proc: "main".into()
        }
    );
    // Pin spec/engine/README.md §10 loop-budget note: `popcount.rc` stops with
    // `Fuel` at loop budget 30 and matches the engine at budget 31.
    let start = store(3, &[0, 1], &lanes[0][0]);
    assert_eq!(
        recant_mir::interp::run(&c, Dir::Forward, FUEL, 30, &start),
        Err(recant_mir::interp::Stop::Fuel)
    );
    assert_eq!(
        recant_mir::interp::run(&c, Dir::Forward, FUEL, 31, &start).expect("budget 31"),
        golden(&start).expect("golden")
    );
}

#[test]
fn arx_hash_example_with_uncall_maps_on_one_pe_and_cluster() {
    let (_, module) = example("scoped/arx_hash");
    let c = wf::check(&module).expect("well formed");
    let mut g = Lcg(702);
    let lanes = vec![
        vec![vec![0, 0], vec![1, 2], vec![g.next_u32(), g.next_u32()]],
        vec![
            vec![u32::MAX, 0],
            vec![0x1234_5678, 0x9abc_def0],
            vec![g.next_u32(), g.next_u32()],
        ],
    ];
    let golden = |s: &[u32]| {
        let (mut h, mut k) = (s[0], s[1]);
        for r in 1..=8u32 {
            h = h.wrapping_add((!k) ^ r.wrapping_mul(0x9E37_79B9));
            h = h.rotate_left(7);
            k ^= h >> 3;
        }
        Some(vec![s[0], s[1], s[2] ^ h, 0])
    };
    let ((m1, _), (m2, a2)) = check_one_and_two("scoped/arx_hash", &c, &[0, 1], &lanes, &golden);
    assert_eq!(m1.regs, vec![(4, 4, 2)]);
    assert_eq!(m1.sent, vec![0, 1, 2], "loop index r stays in PE");
    assert_eq!(m1.iteration.len(), 84);
    assert_eq!(m1.plan.config.cycles(), 936);
    assert_eq!(m1.plan.config.segments.len(), 5);
    assert_eq!(m1.plan.config.repeat, 3);
    assert_eq!(m2.regs, vec![(2, 2, 3), (2, 2, 1)]);
    assert_eq!(m2.iteration.len(), 94);
    assert_eq!(m2.plan.config.cycles(), 1056);
    assert_eq!(m2.plan.config.segments.len(), 5);
    assert_eq!(m2.plan.config.repeat, 3);
    assert_eq!(a2.link_words, 204);
    assert_eq!(
        map(&c, &[0, 1, 2, 3], &[vec![vec![1, 2, 0, 5]]]).unwrap_err(),
        MapError::Assert { proc: "mix".into() }
    );
}

#[test]
fn nested_locals_example_maps_on_one_pe_and_cluster() {
    let (_, module) = example("scoped/nested_locals");
    let c = wf::check(&module).expect("well formed");
    let lanes = vec![
        vec![vec![3, 4, 0, 0], vec![3, 4, 7, 1]],
        vec![vec![0x1234, 0x5678, 9, 2], vec![u32::MAX, 2, 0, 0]],
    ];
    let golden = |s: &[u32]| {
        let sum = s[0]
            .wrapping_mul(s[0])
            .wrapping_add(s[1].wrapping_mul(s[1]));
        Some(vec![s[0], s[1], s[2], s[3] ^ s[2].wrapping_add(sum), 0, 0])
    };
    let ((m1, _), (m2, a2)) =
        check_one_and_two("scoped/nested_locals", &c, &[0, 1, 2, 3], &lanes, &golden);
    assert_eq!(m1.regs, vec![(6, 0, 1)]);
    assert_eq!(m1.sent, vec![0, 1, 2, 3], "local slots t and u stay in PE");
    assert_eq!(m1.iteration.len(), 62);
    assert_eq!(m1.plan.config.cycles(), 124);
    assert_eq!(m1.plan.config.segments.len(), 1);
    assert_eq!(m1.plan.config.repeat, 1);
    assert_eq!(m2.regs, vec![(3, 0, 2), (3, 0, 2)]);
    assert_eq!(m2.iteration.len(), 103);
    assert_eq!(m2.plan.config.cycles(), 206);
    assert_eq!(m2.plan.config.segments.len(), 1);
    assert_eq!(m2.plan.config.repeat, 1);
    assert_eq!(a2.link_words, 104);
}

#[test]
fn lifted_suite_crc32c_word_maps_on_one_pe_and_cluster() {
    let l = recant_lift::lift(SUITE, "suite::checksum::crc32c_word").expect("lifts");
    let c = l.checked().expect("well formed");
    let lanes = lifted_lanes(&l, 703);
    let out = l.out();
    let golden = |s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = checksum::crc32c_word(s[0], s[1]);
        Some(w)
    };
    let ((m1, _), (m2, a2)) =
        check_one_and_two("suite::checksum::crc32c_word", &c, &[0, 1], &lanes, &golden);
    assert_eq!(m1.regs, vec![(8, 3, 1)]);
    assert_eq!(m1.sent, vec![0, 1, 2, 4, 7]);
    assert_eq!(m1.iteration.len(), 24);
    assert_eq!(m1.plan.config.cycles(), 816);
    assert_eq!(m1.plan.config.segments.len(), 3);
    assert_eq!(m1.plan.config.repeat, 3);
    assert_eq!(m2.regs, vec![(4, 0, 1), (4, 3, 1)]);
    assert_eq!(m2.iteration.len(), 32);
    assert_eq!(m2.plan.config.cycles(), 840);
    assert_eq!(m2.plan.config.segments.len(), 3);
    assert_eq!(m2.plan.config.repeat, 3);
    assert_eq!(a2.link_words, 36);
}

#[test]
fn lifted_clang_rv32im_crc32_byte_maps_on_one_pe_and_cluster() {
    let l = recant_lift::lift_clang(CLANG_RV32IM, "crc32_byte").expect("lifts clang crc32_byte");
    let c = l.checked().expect("well formed");
    let lanes = lifted_lanes(&l, 704);
    let out = l.out();
    let golden = |s: &[u32]| {
        let mut w = s.to_vec();
        w[out] = crc32::update_byte(s[0], s[1] as u8);
        Some(w)
    };
    let ((m1, _), (m2, a2)) = check_one_and_two("clang::crc32_byte", &c, &[0, 1], &lanes, &golden);
    assert_eq!(m1.regs, vec![(8, 4, 1)]);
    assert_eq!(m1.sent, vec![0, 1, 2, 5, 7]);
    assert_eq!(m1.iteration.len(), 24);
    assert_eq!(m1.plan.config.cycles(), 240);
    assert_eq!(m1.plan.config.segments.len(), 3);
    assert_eq!(m1.plan.config.repeat, 3);
    assert_eq!(m2.regs, vec![(4, 1, 1), (4, 3, 1)]);
    assert_eq!(m2.iteration.len(), 32);
    assert_eq!(m2.plan.config.cycles(), 264);
    assert_eq!(m2.plan.config.segments.len(), 3);
    assert_eq!(m2.plan.config.repeat, 3);
    assert_eq!(a2.link_words, 36);
    // Standard CRC-32 check value for "123456789".
    let mut crc = 0xffff_ffff;
    for &b in b"123456789" {
        let m = map(&c, &[0, 1], &[vec![vec![crc, u32::from(b)]]]).expect("maps");
        let run = m.plan.execute().expect("runs");
        let at = m.sent.iter().position(|&i| i == out).expect("out sent");
        crc = m.outputs(&run)[0][0][at];
    }
    assert_eq!(!crc, 0xCBF4_3926);
    // Clang RV32IM `popcnt` shifts by the loop counter (`lshr %0, %4`), so the
    // lifter expands a 32-way shift chain; the loop itself is accepted and the
    // mapper refuses cleanly on code size (not Control).
    let pop = recant_lift::lift_clang(CLANG_RV32IM, "popcnt").expect("lifts clang popcnt");
    let pc = pop.checked().expect("well formed");
    assert_eq!(
        map(&pc, &[0], &[vec![vec![0xf0f0_f0f0]]]).unwrap_err(),
        MapError::TooLong { ops: 4326 }
    );
}

#[test]
fn lifted_chacha20_rounds_maps_cleanly() {
    let l = lifted("kernels::chacha20::rounds");
    let c = l.checked().expect("well formed");
    let recv: Vec<usize> = (0..16).collect();
    let mut g = Lcg(705);
    let lanes: Vec<Vec<Vec<u32>>> = (0..2)
        .map(|_| {
            (0..2)
                .map(|_| (0..16).map(|_| g.next_u32()).collect())
                .collect()
        })
        .collect();
    let outs = l.outputs.clone();
    let golden = move |s: &[u32]| {
        let mut st: chacha20::State = s[..16].try_into().expect("16 words");
        chacha20::rounds(&mut st);
        let mut w = s.to_vec();
        for (&idx, &word) in outs.iter().zip(&st) {
            w[idx] = word;
        }
        Some(w)
    };
    let m = map(&c, &recv, &lanes).expect("chacha20::rounds auto-clusters");
    let (m, act, _) = verify_loop("kernels::chacha20::rounds", &c, &recv, &lanes, &golden, m);
    assert_eq!(m.vars, 50);
    assert_eq!(m.lanes[0].sites.len(), 2);
    assert_eq!(m.regs, vec![(25, 0, 1), (25, 1, 1)]);
    assert_eq!(m.sent.len(), 32);
    assert_eq!(m.iteration.len(), 449);
    assert_eq!(m.plan.config.cycles(), 4426);
    assert_eq!(m.plan.config.segments.len(), 5);
    assert_eq!(m.plan.config.repeat, 2);
    assert_eq!(act.link_words, 328);
}

#[test]
fn standalone_counted_loops_bounds_and_directions() {
    let check_rc = |name: &str,
                    src: &str,
                    recv: &[usize],
                    lanes: &[Vec<Vec<u32>>],
                    golden: &dyn Fn(&[u32]) -> Option<Vec<u32>>| {
        let m = parse_rc(src);
        let c = wf::check(&m).expect("wf");
        check_one_and_two(name, &c, recv, lanes, golden);
    };
    let lanes = vec![vec![vec![10], vec![0]], vec![vec![u32::MAX], vec![42]]];
    // 1. lo == hi (1 iteration, 0 step increments)
    check_rc(
        "lo==hi",
        "x i\nprocedure main\n  i ^= 5;\n  from i == 5 do x += i loop i += 2 until i == 5;\n  i ^= 5",
        &[0],
        &lanes,
        &|s| Some(vec![s[0].wrapping_add(5), 0]),
    );
    // 2. step > 1 upward: i = 2, 5, 8, 11 (sum = 26)
    check_rc(
        "step_up",
        "x i\nprocedure main\n  i ^= 2;\n  from i == 2 do x += i loop i += 3 until i == 11;\n  i ^= 11",
        &[0],
        &lanes,
        &|s| Some(vec![s[0].wrapping_add(26), 0]),
    );
    // 3. downward i -= 2: i = 10, 8, 6, 4, 2 (sum = 30)
    check_rc(
        "step_down",
        "x i\nprocedure main\n  i ^= 10;\n  from i == 10 do x += i loop i -= 2 until i == 2;\n  i ^= 2",
        &[0],
        &lanes,
        &|s| Some(vec![s[0].wrapping_add(30), 0]),
    );
    // 4. nested counted `for` loops
    let want_sum: u32 = (0..=3).flat_map(|i| (0..=2).map(move |j| i * 4 + j)).sum();
    check_rc(
        "nested_for",
        "acc\nprocedure main\n  for i = 0 to 3 do\n    for j = 0 to 2 do\n      acc += i * 4 + j\n    rof\n  rof",
        &[0],
        &lanes,
        &|s| Some(vec![s[0].wrapping_add(want_sum), 0, 0]),
    );
    // 5. counted `for` inside a guarded `if` arm (both arms exercised)
    let glanes = vec![
        vec![vec![0, 5], vec![1, 5], vec![7, 10]],
        vec![vec![0, 0], vec![2, 0], vec![0, 99]],
    ];
    check_rc(
        "guarded_for",
        "cond x\nprocedure main\n  if cond then\n    for i = 1 to 4 do x += i rof\n  else\n    x ^= 99\n  fi cond",
        &[0, 1],
        &glanes,
        &|s| {
            let x = if s[0] != 0 {
                s[1].wrapping_add(10)
            } else {
                s[1] ^ 99
            };
            Some(vec![s[0], x, 0])
        },
    );
    // 6. body-stepped loop called forward and backward (`call` + `uncall`)
    check_rc(
        "body_step_uncall",
        "x y i k\nprocedure step\n  from k == 0 do x += 3; i += 2; k += 1 loop skip until i == 8\nprocedure main\n  call step;\n  y ^= x;\n  uncall step",
        &[0, 1],
        &glanes,
        &|s| Some(vec![s[0], s[1] ^ s[0].wrapping_add(12), 0, 0]),
    );
}

#[test]
fn unbounded_and_malformed_loops_are_refused() {
    let ref_ex = |name: &str, recv: &[usize]| {
        let (_, m) = example(name);
        let c = wf::check(&m).expect("wf");
        map(&c, recv, &[vec![vec![0; recv.len()]]]).unwrap_err()
    };
    let ctrl = |proc: &str| MapError::Control { proc: proc.into() };
    let asrt = |proc: &str| MapError::Assert { proc: proc.into() };
    assert_eq!(ref_ex("sum_loop", &[0, 1, 2]), ctrl("main"));
    assert_eq!(ref_ex("called_loop", &[0, 1]), ctrl("count"));
    assert_eq!(ref_ex("loop_stops", &[0]), ctrl("main"));
    assert_eq!(
        ref_ex("scoped/fir", &[0]),
        MapError::Unsupported(Unsupported::Memory)
    );

    let ref_rc = |src: &str, recv: &[usize]| {
        let m = parse_rc(src);
        let c = wf::check(&m).expect("wf");
        map(&c, recv, &[vec![vec![0; recv.len()]]]).unwrap_err()
    };
    let bad_control = [
        // step == 0
        "x i\nprocedure main\n  from i == 0 do x += 1 loop i += 0 until i == 0",
        // upward wraparound (lo > hi)
        "x i\nprocedure main\n  i ^= 5; from i == 5 do x += 1 loop i += 1 until i == 3",
        // downward underflow (lo < hi)
        "x i\nprocedure main\n  i ^= 3; from i == 3 do x += 1 loop i -= 1 until i == 5",
        // step does not divide (hi - lo)
        "x i\nprocedure main\n  from i == 0 do x += 1 loop i += 2 until i == 5",
        // body writes loop index `i` directly
        "x i\nprocedure main\n  from i == 0 do i += 1; x += 1 loop i += 1 until i == 4",
        // callee inside loop body writes loop index `i`
        "x i\nprocedure bump\n  i += 1\nprocedure main\n  from i == 0 do call bump loop i += 1 until i == 4",
        // mismatched entry/exit variable with non-empty return
        "x i j\nprocedure main\n  from i == 0 do x += 1 loop i += 1 until j == 4",
        // body-stepped loop where entry counter overflows 32-bit unsigned range
        "x i k\nprocedure main\n  from k == 0 do i += 1; k += 2147483648 loop skip until i == 2",
    ];
    for src in bad_control {
        assert_eq!(ref_rc(src, &[0]), ctrl("main"), "{src}");
    }
    // entry assertion does not match proved starting value
    assert_eq!(
        ref_rc(
            "x i\nprocedure main\n  i ^= 1; from i == 0 do x += 1 loop i += 1 until i == 4",
            &[0]
        ),
        asrt("main")
    );
    // entry assertion unproved because index is received
    assert_eq!(
        ref_rc(
            "x i\nprocedure main\n  from i == 0 do x += 1 loop i += 1 until i == 4",
            &[0, 1]
        ),
        asrt("main")
    );
    // loop body mutates a variable whose zero assertion only holds on pass 1
    assert_eq!(
        ref_rc(
            "x z i\nprocedure main\n  from i == 0 do if 1 then skip else skip fi z == 0; z += 1 loop i += 1 until i == 3",
            &[0]
        ),
        asrt("main")
    );
}
