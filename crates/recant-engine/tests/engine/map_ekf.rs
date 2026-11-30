//! The automatic mapper (#976, #44 Stdlib v0 and #46 App 2) on the native
//! Q16.16 Kalman filter `scoped/ekf_1d_q16.rc`: 12 steps of a steady-state
//! scalar Kalman filter over a stream in data memory (50 promoted words).
//! Every record, each of its `// run:` lines and random words alike, is
//! checked bit for bit against a Rust Q16.16 reference of the filter
//! (`reference`), on `recant_mir::interp` and on the mapping; every
//! register is back at its configured value with empty latches after each
//! record, and a full backward run gives back the initial state. The 60
//! cells pass the 31 registers of one PE and of 2 and 3, so `map_mem`
//! takes `K = 4`, its first cluster that holds them.

use crate::map::example;
use crate::map_fft::check_each_record;
use crate::map_mem::verify_mem;
use recant_engine::counters::Activity;
use recant_engine::map::{MapError, Mapped, map_mem, map_mem_on};
use recant_mir::wf;
use recant_syntax::runs::{Outcome, runs};
use recant_workloads::qgemm::Lcg;

const NAME: &str = "scoped/ekf_1d_q16";
/// Store words: est, nxt (2 each), the slots nu, pp, h, i, u, z.
const VARS: usize = 10;
const STEPS: usize = 12;
/// Data memory: xs[0..13], ps[0..13], us[0..12], zs[0..12].
const MSIZE: usize = 2 * (STEPS + 1) + 2 * STEPS;
const XS: usize = VARS;
const PS: usize = XS + STEPS + 1;
const US: usize = PS + STEPS + 1;
const ZS: usize = US + STEPS;

/// The steady-state gain K of Q = 1/64 and R = 1/4, 1 - K, Q and K^2 R,
/// in Q16.16 (the file's `const` words).
const K: i64 = 14464;
const OMK: u64 = 51072;
const Q: u32 = 1024;
const R: u64 = 16384;

/// floor(c * v / 2^16) for an unsigned Q16.16 v.
fn mulq(c: u64, v: u32) -> u32 {
    ((c * u64::from(v)) >> 16) as u32
}

/// The final store of the filter from the flat start store `s`: each step
/// predicts x + u and p + Q, then adds the gain times the (signed)
/// innovation z - (x + u) to the estimate and gives the Joseph-form
/// variance (1 - K)^2 (p + Q) + K^2 R. Words wrap as i32 and u32 do.
fn reference(s: &[u32]) -> Vec<u32> {
    let kkr = mulq(K as u64, mulq(K as u64, R as u32));
    let mut end = s.to_vec();
    for i in 0..STEPS {
        let (x, p, u, z) = (end[XS + i], end[PS + i], end[US + i], end[ZS + i]);
        let xp = x.wrapping_add(u);
        let nu = i64::from(z.wrapping_sub(xp) as i32);
        end[XS + i + 1] ^= xp.wrapping_add(((K * nu) >> 16) as u32);
        end[PS + i + 1] ^= mulq(OMK, mulq(OMK, p.wrapping_add(Q))).wrapping_add(kkr);
    }
    end
}

/// The received cells: xs[0], ps[0], us and zs.
fn recv() -> Vec<usize> {
    [XS, PS].into_iter().chain(US..ZS + STEPS).collect()
}

/// `(per-site regs, slots, cycles, link words)` of a mapping.
fn shape(m: &Mapped, a: &Activity) -> (Vec<(usize, usize, usize)>, usize, u64, u64) {
    (
        m.regs.clone(),
        m.iteration.len(),
        m.plan.config.cycles(),
        a.link_words,
    )
}

#[test]
fn the_run_lines_are_the_q16_reference() {
    let (src, _) = example(NAME);
    let lines = runs(&src).expect("run lines");
    assert_eq!(lines.len(), 5);
    for r in lines {
        assert_eq!(r.start.len(), VARS + MSIZE);
        let Outcome::Ok(end) = r.want else {
            panic!("a run line that ends: {r:?}")
        };
        assert_eq!(reference(&r.start), end);
    }
    assert_eq!(mulq(K as u64, mulq(K as u64, R as u32)), 798, "KKR");
    assert_eq!(OMK, (1 << 16) - K as u64, "OMK");
}

#[test]
fn ekf_1d_q16_maps_bit_exact_on_four_pes() {
    let (src, m) = example(NAME);
    let c = wf::check(&m).expect("wf");
    let recv = recv();
    let mut recs: Vec<Vec<u32>> = runs(&src)
        .expect("run lines")
        .into_iter()
        .map(|r| {
            let unreceived = (0..r.start.len()).filter(|i| !recv.contains(i));
            assert!(unreceived.into_iter().all(|i| r.start[i] == 0));
            recv.iter().map(|&i| r.start[i]).collect()
        })
        .collect();
    let mut g = Lcg(976);
    while recs.len() < 8 {
        recs.push(recv.iter().map(|_| g.next_u32()).collect());
    }
    let lanes: Vec<Vec<Vec<u32>>> = recs.chunks(4).map(<[_]>::to_vec).collect();
    for (k, vars) in [(1, 60), (2, 30), (3, 20)] {
        let refused = map_mem_on(&c, MSIZE, &recv, &lanes, k).map(|m| m.sent);
        let want = MapError::Registers {
            vars,
            consts: 9,
            temps: 4,
        };
        assert_eq!(refused, Err(want), "K = {k}");
    }
    let auto = map_mem(&c, MSIZE, &recv, &lanes).expect("map_mem");
    let four = map_mem_on(&c, MSIZE, &recv, &lanes, 4).expect("K = 4");
    assert_eq!(auto.plan.config, four.plan.config, "map_mem == K = 4");
    let golden = |s: &[u32]| Some(reference(s));
    let (m4, a4, _) = verify_mem(NAME, &c, MSIZE, &recv, &lanes, &golden, four);
    check_each_record(NAME, &m4);
    let regs = vec![(15, 9, 4), (15, 0, 1), (15, 0, 1), (15, 0, 0)];
    assert_eq!(shape(&m4, &a4), (regs, 2844, 11376, 3200));
}
