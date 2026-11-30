//! Pass 2 (`recant_opt::pebble`) priced by the CALIBRATED `stage2-10MHz`
//! set (#1000, closing #26), at every η of the set and both ends of its
//! range (`recant_opt::pebble::calibrated`), on the stdlib v0 kernels
//! (`crate::pebble_fixtures::stdlib`) and the lifted CRC kernels
//! (`crate::pebble_fixtures::{step, two}`):
//! - the price is never worse than all-recant and all-burn;
//! - every result is well formed (the charge checker) and clean under the
//!   park-flag check;
//! - every result runs each stated run forward to its stated result, and
//!   backward from it to its start (or stops with `SHorizon` when the
//!   forward run passed a burn, R-HORIZON).

use super::contract::{samples, want};
use crate::pebble_fixtures::{STEP_ZERO, TWO_ZERO, call_pairs, stdlib, step, two};
use recant_energy::{default_set, parse};
use recant_mir::interp::{Ran, State, Stop, run, run_seen};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Module};
use recant_mir::{park, wf};
use recant_opt::pebble::calibrated::{self, Point, UNIT};
use recant_opt::pebble::{pebble, pebble_with_park};
use recant_syntax::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, Outcome, Run};
use recant_workloads::crc32::{POLY, step as crc_step};

/// The prices of the default set, which is `stage2-10MHz`, CALIBRATED with
/// its gate closed.
fn points() -> Vec<Point> {
    let set = default_set();
    let c = &set.calibration;
    assert_eq!(c.name, "stage2-10MHz");
    assert!(c.calibrated && c.gate_closed, "{c:?}");
    let pts = calibrated::default_points().expect("prices");
    assert_eq!(pts, calibrated::points(&set).expect("prices"));
    assert_eq!(pts.len(), 2 * set.eta.0.len());
    pts
}

/// Each kernel's regions and burns at every calibrated point: a burn (one
/// E_CMOS) costs more than any update tail it would replace, and less than
/// an `uncall`, whose `control` steps cost about one E_CMOS each.
const PICKS: [(&str, usize, usize); 16] = [
    ("crc32_byte", 0, 0),
    ("pid_struct", 0, 0),
    ("siphash_round", 0, 0),
    ("fft_bfly_q15", 0, 0),
    ("iir_biquad_q14", 0, 0),
    ("chacha20_block", 0, 0),
    ("q16_sat", 0, 0),
    ("bitonic8", 0, 0),
    ("ekf_1d_q16", 0, 0),
    ("fir", 0, 0),
    ("fir_array", 0, 0),
    ("dot_product", 1, 1),
    ("nested_locals", 1, 1),
    ("arx_hash", 1, 2),
    ("lifted_crc_step", 7, 0),
    ("lifted_crc_two", 4, 0),
];

/// Did the forward run from `start` run a burn?
fn burned(c: &wf::Checked, r: &Run) -> bool {
    let mut seen = false;
    let st = State::flat(c.module().vars.len(), &r.start).expect("width");
    let _ = run_seen(c, Dir::Forward, r.fuel, r.budget, st, |s| {
        if let Ran::Instr(Oriented::Flag {
            op: FlagOp::Burn, ..
        }) = s.ran
        {
            seen = true;
        }
    });
    seen
}

/// `m` is well formed and clean under the park-flag check, and runs each
/// of `runs` forward to its stated result and back.
fn holds(name: &str, m: &Module, runs: &[Run]) {
    let c = wf::check(m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    park::check(&c).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    for r in runs {
        let fwd = run(&c, Dir::Forward, r.fuel, r.budget, &r.start);
        let got = match &fwd {
            Ok(ws) => Outcome::Ok(ws.clone()),
            Err(s) => Outcome::Stop(s.name().to_string()),
        };
        assert_eq!(got, r.want, "{name}: forward from {:?}", r.start);
        let Ok(end) = fwd else { continue };
        let back = run(&c, Dir::Backward, r.fuel, r.budget, &end);
        match burned(&c, r) {
            true => assert_eq!(back, Err(Stop::Horizon), "{name}: {:?}", r.start),
            false => assert_eq!(back, Ok(r.start.clone()), "{name}: {:?}", r.start),
        }
    }
}

/// A run of the lifted fixtures from `start` to the reference's `end`.
fn golden(start: Vec<u32>, end: Vec<u32>) -> Run {
    Run {
        start,
        want: Outcome::Ok(end),
        fuel: DEFAULT_FUEL,
        budget: DEFAULT_BUDGET,
        horizon: false,
    }
}

/// The lifted CRC kernels, their contracts and their runs, each end from
/// `recant_workloads::crc32`.
fn lifted() -> Vec<(&'static str, Module, Vec<u32>, Vec<Run>)> {
    let step_runs = samples().into_iter().map(|[crc, w]| {
        let mut st = vec![0; 10];
        (st[0], st[1]) = (crc, w & 0xff);
        let mut end = st.clone();
        end[2] = want(crc, w & 0xff);
        golden(st, end)
    });
    let two_runs = samples().into_iter().map(|[crc, a]| {
        let once = crc_step(crc, false);
        let end = vec![crc, crc_step(once, false) ^ once, 0, 0, a.wrapping_add(6)];
        golden(vec![crc, 0, 0, 0, a], end)
    });
    let parse = |s: String| recant_mir::parse::parse(&s).expect("parses");
    vec![
        (
            "lifted_crc_step",
            parse(step(POLY)),
            STEP_ZERO.to_vec(),
            step_runs.collect(),
        ),
        (
            "lifted_crc_two",
            parse(two(POLY, POLY)),
            TWO_ZERO.to_vec(),
            two_runs.collect(),
        ),
    ]
}

/// Every kernel: the stdlib's, the call pairs', then the lifted ones.
fn corpus() -> Vec<(&'static str, Module, Vec<u32>, Vec<Run>)> {
    let ks = stdlib().into_iter().chain(call_pairs());
    let ks = ks.map(|k| (k.name, k.module, k.zero, k.runs));
    ks.chain(lifted()).collect()
}

#[test]
fn the_calibrated_price_is_the_sets_class_costs_at_every_point() {
    let set = default_set();
    let pts = points();
    for pt in &pts {
        let e = |name: &str| {
            let c = set.costs.iter().find(|c| c.class == name).expect("class");
            recant_energy::per_step(&set, c, pt.eta, pt.hi) / UNIT
        };
        assert_eq!(pt.cost.op, e("forward").round() as u64, "{pt:?}");
        assert_eq!(pt.cost.op, e("uncompute").round() as u64, "{pt:?}");
        assert_eq!(pt.cost.bit, (e("burn") / 32.0).round() as u64, "{pt:?}");
        assert_eq!(pt.cost.memory, e("memory").round() as u64, "{pt:?}");
        assert_eq!(pt.cost.control, e("control").round() as u64, "{pt:?}");
        assert_eq!(pt.park.park_cost, e("park").round() as u64, "{pt:?}");
        assert_eq!(pt.park.idle_step, 0, "{pt:?}");
        assert!(pt.cost.op > 0 && pt.cost.bit > 0, "{pt:?}");
    }
    let one = parse(include_str!(
        "../../../recant-energy/params/stage2_1mhz.params"
    ))
    .expect("parses");
    let err = calibrated::points(&one).expect_err("UNCALIBRATED is refused");
    assert!(err.contains("stage2-1MHz"), "{err}");
}

#[test]
fn calibrated_pass_2_is_never_worse_and_keeps_every_stated_run() {
    let pts = points();
    println!("kernel\teta\tend\tregions\tburns\tremoved\tall_recant\tall_burn\tsolver\tpark");
    let ks = corpus();
    assert_eq!(ks.len(), PICKS.len());
    for ((name, m, zero, runs), (want, regions, burns)) in ks.into_iter().zip(PICKS) {
        assert_eq!(name, want);
        holds(name, &m, &runs);
        for pt in &pts {
            let (o, r) = pebble(&m, &zero, &pt.cost);
            assert_eq!((r.regions, r.burns), (regions, burns), "{name}: {r:?}");
            assert!(r.cost <= r.all_recant.min(r.all_burn), "{name}: {r:?}");
            holds(name, &o, &runs);
            let (q, p) = pebble_with_park(&m, &zero, &pt.cost, &pt.park);
            assert!(p.cost <= p.all_recant.min(p.all_burn), "{name}: {p:?}");
            assert!(p.cost <= p.cost_without_park, "{name}: {p:?}");
            assert_eq!(p.peak_parks + p.zero_parks, 0, "{name}: idle_step 0");
            assert_eq!((p.cost, p.burns), (r.cost, r.burns), "{name}: {p:?}");
            holds(name, &q, &runs);
            let end = if pt.hi { "hi" } else { "lo" };
            println!(
                "{name}\t{}\t{end}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                pt.eta,
                r.regions,
                r.burns,
                r.removed,
                r.all_recant,
                r.all_burn,
                r.cost,
                p.spans_found
            );
        }
    }
}
