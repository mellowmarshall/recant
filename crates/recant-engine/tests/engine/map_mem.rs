//! The automatic mapper (slice 9, issue #878) on bounded register-promoted
//! `EXCH`/`MXOR` data memory (`map_mem`, `map_mem_on`): Wave 3 `.rc` memory
//! and array programs (`memory/memory_xor.rc`, `scoped/fir.rc`,
//! `scoped/fir_array.rc`, `scoped/array_mix_proc.rc`), bounded runtime-indexed
//! `EXCH`/`MXOR`/RMW and guarded accesses, and fail-closed refusals.
//! Lifted C99 RV32IM array and struct kernels live in `map_mem_c99.rs`.

use crate::map::{QR, example};
use crate::map_loop::parse_rc;
use recant_engine::counters::Activity;
use recant_engine::map::{MapError, Mapped, Unsupported, map, map_mem, map_mem_on};
use recant_mir::ir::Dir;
use recant_mir::wf::{self, Checked};
use recant_workloads::qgemm::Lcg;

const FUEL: u32 = 64;
const BUDGET: u32 = 1 << 12;

fn flat_store(total: usize, recv: &[usize], rec: &[u32]) -> Vec<u32> {
    let mut s = vec![0; total];
    for (&i, &w) in recv.iter().zip(rec) {
        s[i] = w;
    }
    s
}

/// Run `m`, verifying forward parity against `recant_mir::interp` and `golden`,
/// unsent cells ending at 0, clean registers and empty latches, backward exact
/// restoration, and `Activity::of_schedule` equality.
pub(crate) fn verify_mem(
    name: &str,
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Option<Vec<u32>>,
    m: Mapped,
) -> (Mapped, Activity, Vec<Vec<Vec<u32>>>) {
    assert_eq!(m.msize, msize, "{name}: msize");
    let mut run = m.plan.execute().unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let total = c.module().vars.len() + msize;
    let out = m.outputs(&run);
    assert_eq!(out.len(), lanes.len(), "{name}: lanes");
    assert!(recv.iter().all(|i| m.sent.contains(i)), "{name}: recv sent");
    let sent = |s: &[u32]| m.sent.iter().map(|&i| s[i]).collect::<Vec<u32>>();
    for (l, (got, recs)) in out.iter().zip(lanes).enumerate() {
        assert_eq!(got.len(), recs.len(), "{name}: lane {l} records");
        for (r, (got, rec)) in got.iter().zip(recs).enumerate() {
            let start = flat_store(total, recv, rec);
            let want = recant_mir::interp::run(c, Dir::Forward, FUEL, BUDGET, &start)
                .unwrap_or_else(|s| panic!("{name}: interp {s:?}"));
            assert_eq!(got, &sent(&want), "{name}: lane {l} record {r} interp");
            for i in (0..total).filter(|i| !m.sent.contains(i)) {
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

pub(crate) fn check_one_and_two_mem(
    name: &str,
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    golden: &dyn Fn(&[u32]) -> Option<Vec<u32>>,
) -> ((Mapped, Activity), (Mapped, Activity)) {
    let m1 = map_mem(c, msize, recv, lanes).unwrap_or_else(|e| panic!("{name} K=1: {e}"));
    let one = map_mem_on(c, msize, recv, lanes, 1).unwrap_or_else(|e| panic!("{name} on 1: {e}"));
    assert_eq!(m1.plan.config, one.plan.config, "{name}: on 1 == map_mem");
    let (m1, a1, out1) = verify_mem(name, c, msize, recv, lanes, golden, m1);

    let m2 = map_mem_on(c, msize, recv, lanes, 2).unwrap_or_else(|e| panic!("{name} K=2: {e}"));
    assert_eq!(m2.sent, m1.sent, "{name}: K=2 sent == K=1 sent");
    let (m2, a2, out2) = verify_mem(name, c, msize, recv, lanes, golden, m2);
    assert_eq!(out2, out1, "{name}: K=2 outputs == K=1 outputs");
    ((m1, a1), (m2, a2))
}

fn assert_k1_k2(
    m1: &Mapped,
    m2: &Mapped,
    a2: &Activity,
    k1: (&[(usize, usize, usize)], usize, u64),
    k2: (&[(usize, usize, usize)], usize, u64, u64),
) {
    assert_eq!(
        (
            m1.regs.as_slice(),
            m1.iteration.len(),
            m1.plan.config.cycles()
        ),
        k1
    );
    assert_eq!(
        (
            m2.regs.as_slice(),
            m2.iteration.len(),
            m2.plan.config.cycles(),
            a2.link_words
        ),
        k2
    );
}

#[test]
fn native_rc_memory_and_array_examples_map_on_one_pe_and_cluster() {
    // 1. memory/memory_xor.rc: constant MXOR, ancillas s and t stay in PE.
    let (_, m) = example("memory/memory_xor");
    let c = wf::check(&m).expect("wf");
    let mut g = Lcg(901);
    let lanes = vec![
        vec![
            vec![5, 6, 7],
            vec![0, 99, 0],
            vec![g.next_u32(), g.next_u32(), g.next_u32()],
        ],
        vec![
            vec![u32::MAX, 1, 2],
            vec![10, 20, 30],
            vec![g.next_u32(), g.next_u32(), g.next_u32()],
        ],
    ];
    let golden = |s: &[u32]| {
        Some(vec![
            s[0].wrapping_add(s[3].wrapping_add(s[5])),
            0,
            0,
            s[3],
            s[4],
            s[5],
        ])
    };
    let ((m1, _), (m2, a2)) =
        check_one_and_two_mem("memory/memory_xor", &c, 3, &[3, 4, 5], &lanes, &golden);
    assert_eq!(m1.sent, vec![0, 3, 4, 5], "s and t stay in PE");
    assert_k1_k2(
        &m1,
        &m2,
        &a2,
        (&[(6, 0, 0)], 13, 39),
        (&[(3, 0, 1), (3, 0, 0)], 26, 78, 48),
    );

    // 2. scoped/fir.rc: counted-loop EXCH unrolling; i and t stay in PE.
    let (_, m) = example("scoped/fir");
    let c = wf::check(&m).expect("wf");
    let lanes = vec![
        vec![
            vec![0, 1, 2, 3, 4],
            vec![5, 10, 0, 0, 1],
            (0..5).map(|_| g.next_u32()).collect(),
        ],
        vec![
            vec![0, 0, 0, 0, 0],
            vec![u32::MAX, 7, 8, 9, 10],
            (0..5).map(|_| g.next_u32()).collect(),
        ],
    ];
    let golden = |s: &[u32]| {
        let mut y = s[0];
        for i in 0..4usize {
            y = y.wrapping_add(s[3 + i].wrapping_mul(i as u32 + 1));
        }
        Some(vec![y, 0, 0, s[3], s[4], s[5], s[6]])
    };
    let ((m1, _), (m2, a2)) =
        check_one_and_two_mem("scoped/fir", &c, 4, &[0, 3, 4, 5, 6], &lanes, &golden);
    assert_eq!(m1.sent, vec![0, 3, 4, 5, 6], "i and t stay in PE");
    assert_k1_k2(
        &m1,
        &m2,
        &a2,
        (&[(7, 2, 1)], 42, 126),
        (&[(4, 2, 1), (3, 0, 0)], 51, 153, 72),
    );

    // 3. scoped/fir_array.rc: named arrays x[4], h[4] + bounds checks (tap = 0).
    let (_, m) = example("scoped/fir_array");
    let c = wf::check(&m).expect("wf");
    let recv = [0, 2, 6, 7, 8, 9, 10, 11, 12, 13];
    let lanes = vec![
        vec![
            vec![5, 0, 7, 0, 2, 5, 3, 9, 4, 6],
            vec![0, 9, 1, 2, 3, 4, 10, 20, 30, 40],
            (0..10).map(|_| g.next_u32()).collect(),
        ],
        vec![
            vec![0; 10],
            vec![u32::MAX, 3, 1, 1, 1, 1, 2, 2, 2, 2],
            (0..10).map(|_| g.next_u32()).collect(),
        ],
    ];
    let golden = |s: &[u32]| {
        let mut y = s[0];
        for i in 0..4usize {
            y = y.wrapping_add(s[6 + i].wrapping_mul(s[10 + i]));
        }
        let mut w = s.to_vec();
        w[0] = y;
        w[2] ^= s[6];
        Some(w)
    };
    let ((m1, _), (m2, a2)) =
        check_one_and_two_mem("scoped/fir_array", &c, 8, &recv, &lanes, &golden);
    assert_eq!(m1.sent, recv.to_vec(), "tap, i, sx, sh stay in PE");
    assert_k1_k2(
        &m1,
        &m2,
        &a2,
        (&[(14, 2, 0)], 45, 135),
        (&[(7, 2, 1), (7, 0, 0)], 84, 252, 168),
    );

    // 4. scoped/array_mix_proc.rc: parameterized array procedures + call/uncall.
    let (_, m) = example("scoped/array_mix_proc");
    let c = wf::check(&m).expect("wf");
    let recv = [0, 2, 7, 8, 9, 10, 11, 12, 13, 14];
    let lanes = vec![
        vec![
            vec![5, 9, 0x8000_0001, 7, 0, 100, 3, 4, 5, 6],
            vec![0x1234_5678, 0, 1, 2, 3, 4, 10, 20, 30, 40],
            (0..10).map(|_| g.next_u32()).collect(),
        ],
        vec![
            vec![0; 10],
            vec![u32::MAX, 1, 9, 8, 7, 6, 5, 4, 3, 2],
            (0..10).map(|_| g.next_u32()).collect(),
        ],
    ];
    let mix_ref = |dst: &mut [u32; 4], src: &[u32; 4], key: u32| {
        for i in 0..4 {
            dst[i] = dst[i]
                .wrapping_add((src[i] ^ key).wrapping_add(i as u32))
                .rotate_left(3);
        }
    };
    let golden = move |s: &[u32]| {
        let mut a: [u32; 4] = s[7..11].try_into().expect("a");
        let mut b: [u32; 4] = s[11..15].try_into().expect("b");
        let a_orig = a;
        mix_ref(&mut a, &b, s[0]);
        let tag = s[2] ^ a[0];
        a = a_orig;
        mix_ref(&mut b, &a, s[0]);
        let mut w = s.to_vec();
        w[2] = tag;
        w[7..11].copy_from_slice(&a);
        w[11..15].copy_from_slice(&b);
        Some(w)
    };
    let ((m1, _), (m2, a2)) =
        check_one_and_two_mem("scoped/array_mix_proc", &c, 8, &recv, &lanes, &golden);
    assert_eq!(m1.sent, recv.to_vec(), "idx, i, t, _arr, _arr_1 stay in PE");
    assert_k1_k2(
        &m1,
        &m2,
        &a2,
        (&[(15, 2, 1)], 189, 567),
        (&[(8, 2, 1), (7, 0, 0)], 383, 1149, 744),
    );
}

#[test]
fn bounded_runtime_index_exch_mxor_rmw_and_guarded_map_on_one_pe_and_cluster() {
    let src = "\
cond idx val out
array a[4]
array b[4]

procedure main
  out ^= a[idx & 3];
  b[idx & 3] += val;
  if cond then
    val <=> a[cond & 3]
  else
    out ^= b[idx & 3]
  fi cond";
    let m = parse_rc(src);
    let c = wf::check(&m).expect("wf");
    let vars = m.vars.len();
    let recv: Vec<usize> = [0, 1, 2, 3].into_iter().chain(vars..vars + 8).collect();
    let mut g = Lcg(902);
    let lanes = vec![
        vec![
            vec![1, 0, 10, 0, 11, 22, 33, 44, 100, 200, 300, 400],
            vec![0, 3, 7, 5, 11, 22, 33, 44, 100, 200, 300, 400],
            vec![3, 0xffff_fffe, 99, 1, 1, 2, 3, 4, 5, 6, 7, 8],
        ],
        vec![
            vec![0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![2, 0x8000_0001, u32::MAX, 42, 9, 8, 7, 6, 5, 4, 3, 2],
            (0..12).map(|_| g.next_u32()).collect(),
        ],
    ];
    let golden = move |s: &[u32]| {
        let mut w = s.to_vec();
        let i = (w[1] & 3) as usize;
        w[3] ^= w[vars + i];
        w[vars + 4 + i] = w[vars + 4 + i].wrapping_add(w[2]);
        if w[0] != 0 {
            let ci = (w[0] & 3) as usize;
            w.swap(2, vars + ci);
        } else {
            w[3] ^= w[vars + 4 + i];
        }
        Some(w)
    };
    let ((m1, _), (m2, a2)) = check_one_and_two_mem("dyn_mem_mix", &c, 8, &recv, &lanes, &golden);
    assert_eq!(m1.sent, recv, "internal _arr zero slot stays in PE");
    assert!(a2.link_words > 0 && m2.regs.len() == 2);

    let gsrc = "\
cond y
procedure main
  if cond then
    for i = 0 to 3 do
      local t = 0 do
        t <=> m[i];
        y += t * (i + 1);
        t <=> m[i]
      delocal t = 0
    rof
  else
    y ^= m[0]
  fi cond";
    let gm = parse_rc(gsrc);
    let gc = wf::check(&gm).expect("wf");
    let grecv = [0, 1, 4, 5, 6, 7];
    let glanes = vec![
        vec![
            vec![1, 0, 1, 2, 3, 4],
            vec![0, 0, 1, 2, 3, 4],
            vec![5, 10, 2, 3, 4, 5],
        ],
        vec![
            vec![0, u32::MAX, 9, 8, 7, 6],
            vec![1, 7, 0, 0, 0, 1],
            (0..6).map(|_| g.next_u32()).collect(),
        ],
    ];
    let ggolden = |s: &[u32]| {
        let mut w = s.to_vec();
        if w[0] != 0 {
            for i in 0..4usize {
                w[1] = w[1].wrapping_add(w[4 + i].wrapping_mul(i as u32 + 1));
            }
        } else {
            w[1] ^= w[4];
        }
        Some(w)
    };
    let ((gm1, _), (gm2, ga2)) =
        check_one_and_two_mem("guarded_loop_mem", &gc, 4, &grecv, &glanes, &ggolden);
    assert_eq!(gm1.sent, grecv.to_vec(), "for index and local stay in PE");
    assert_k1_k2(
        &gm1,
        &gm2,
        &ga2,
        (&[(8, 2, 2)], 95, 285),
        (&[(4, 2, 2), (4, 0, 0)], 111, 333, 108),
    );
}

#[test]
fn memory_refusals_and_msize_zero_identity_fail_closed() {
    let asrt = |proc: &str| MapError::Assert { proc: proc.into() };
    let (_, mxor) = example("memory/memory_xor");
    let cmx = wf::check(&mxor).expect("wf");
    assert_eq!(
        map_mem(&cmx, 0, &[0, 1, 2], &[vec![vec![0, 0, 0]]]).unwrap_err(),
        MapError::Unsupported(Unsupported::Memory)
    );
    let (_, qr) = example("chacha_quarter_round");
    let cqr = wf::check(&qr).expect("wf");
    let qlanes = vec![vec![QR.to_vec()]];
    assert_eq!(
        map(&cqr, &[0, 1, 2, 3], &qlanes).expect("map").plan.config,
        map_mem(&cqr, 0, &[0, 1, 2, 3], &qlanes)
            .expect("map_mem 0")
            .plan
            .config
    );
    let err_mem = |src: &str, msize: usize, recv: &[usize]| {
        let m = parse_rc(src);
        let c = wf::check(&m).expect("wf");
        map_mem(&c, msize, recv, &[vec![vec![0; recv.len()]]]).unwrap_err()
    };
    assert_eq!(
        err_mem("x\nprocedure main\n  x ^= m[4]", 4, &[0]),
        asrt("main")
    );
    assert_eq!(
        err_mem(
            "x\nprocedure main\n  for i = 0 to 4 do x ^= m[i] rof",
            4,
            &[0]
        ),
        asrt("main")
    );
    assert_eq!(
        err_mem("x idx\nprocedure main\n  x ^= m[idx]", 4, &[0, 1]),
        asrt("main")
    );
    assert_eq!(
        err_mem("x idx\nprocedure main\n  x <=> m[idx & 7]", 4, &[0, 1]),
        asrt("main")
    );
    let (_, fir_arr) = example("scoped/fir_array");
    let c_fa = wf::check(&fir_arr).expect("wf");
    assert_eq!(
        map_mem(
            &c_fa,
            8,
            &[0, 1, 2, 6, 7, 8, 9, 10, 11, 12, 13],
            &[vec![vec![0; 11]]]
        )
        .unwrap_err(),
        asrt("main")
    );
    let (_, mix_arr) = example("scoped/array_mix_proc");
    let c_ma = wf::check(&mix_arr).expect("wf");
    assert_eq!(
        map_mem(
            &c_ma,
            8,
            &[0, 1, 2, 7, 8, 9, 10, 11, 12, 13, 14],
            &[vec![vec![0; 11]]]
        )
        .unwrap_err(),
        asrt("main")
    );
    assert_eq!(
        err_mem("x idx\nprocedure main\n  x ^= m[idx & 3]", 17, &[0, 1]),
        MapError::Unsupported(Unsupported::Memory)
    );
    let simple = parse_rc("x\nprocedure main\n  x ^= m[0]");
    let c_s = wf::check(&simple).expect("wf");
    assert!(matches!(
        map_mem_on(&c_s, 32, &[0], &[vec![vec![0]]], 1),
        Err(MapError::Registers { .. })
    ));
    assert!(matches!(
        map_mem(&c_s, 130, &[0], &[vec![vec![0]]]),
        Err(MapError::Registers { .. })
    ));
    assert!(matches!(
        map_mem(&c_s, 10_000, &[0], &[vec![vec![0]]]),
        Err(MapError::Shape(_))
    ));
    // N4: native .rc runtime-index `<` bounds assertion proved via `state.rs` `Lt` range check.
    let lt_rc = parse_rc(
        "x idx\nprocedure main\n  if 1 then skip else skip fi (idx & 3) < 4;\n  x ^= m[idx & 3]",
    );
    let c_lt = wf::check(&lt_rc).expect("wf");
    let lt_lanes = [
        vec![vec![0, 0, 11, 22, 33, 44], vec![5, 3, 11, 22, 33, 44]],
        vec![vec![9, 1, 55, 66, 77, 88], vec![2, 6, 55, 66, 77, 88]],
    ];
    let lt_m = map_mem(&c_lt, 4, &[0, 1, 2, 3, 4, 5], &lt_lanes).expect("maps lt");
    verify_mem(
        "lt_bounds_rc",
        &c_lt,
        4,
        &[0, 1, 2, 3, 4, 5],
        &lt_lanes,
        &|_| None,
        lt_m,
    );
    assert_eq!(
        err_mem(
            "c\nprocedure main\n  if c then c <=> m[0] else skip fi c",
            2,
            &[0, 1, 2]
        ),
        asrt("main")
    );
    assert_eq!(
        err_mem(
            "c idx\nprocedure main\n  if c then c ^= m[idx & 3] else skip fi c",
            4,
            &[0, 1]
        ),
        asrt("main")
    );
}
