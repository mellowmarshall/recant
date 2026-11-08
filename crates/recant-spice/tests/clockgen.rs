//! Power-clock generators on the calibrated ASAP7 cards (issue #105): the
//! gate-driver chain, the flying-inductor cell and the stepwise driver
//! against their closed-form bounds.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test clockgen -- --ignored --nocapture`;
//! no test-thread flag is needed, because `ngspice::run` itself admits
//! each simulator process by the process's memory and thread budget
//! (`ngspice_budget`).

use std::f64::consts::PI;

use recant_spice::asap7;
use recant_spice::clockgen::{Generator, Inductor, Stepwise};
use recant_spice::clockgen_run::{self, Sim};
use recant_spice::clockgen_sweep::{FLAVOR, LOAD, RAMP, TANK_RATIO, VDD};
use recant_spice::clocks::Timing;
use recant_spice::s2lal_bench;
use recant_spice::s2lal_sweep::Bench;

fn bench() -> Bench {
    Bench::load(&asap7::tools_dir(), FLAVOR).expect("bench")
}

fn sim(b: &Bench) -> Sim<'_> {
    Sim {
        tools: b.tools(),
        pair: &b.setup.pair,
        temp: b.setup.temp,
    }
}

/// The chain's energy per pulse grows with the gate it drives (10× the fins,
/// 8–12× the energy: the chain's own stages scale with it) and its edges
/// stay short. Observed 2026-11-02: 3.68, 37.0, 370 fJ for 100, 10³, 10⁴
/// NMOS fins, edges 11.7–12.0 ps.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn chain_scales_with_its_load() {
    let b = bench();
    let s = sim(&b);
    let e: Vec<f64> = [100, 1000]
        .iter()
        .map(|&f| {
            let c = clockgen_run::chain(&s, VDD, f, false).expect("chain");
            println!("{f} fins: {c:?}");
            assert!(c.edge > 0.0 && c.edge < 20e-12, "edge {}", c.edge);
            assert!(c.p_leak > 0.0);
            c.e_pulse
        })
        .collect();
    let ratio = e[1] / e[0];
    assert!((8.0..12.0).contains(&ratio), "ratio {ratio}");
    budget_kept();
}

/// The flying inductor (Q 20, 3000-fin transfer gate, 1000-fin clamps):
/// the calibrated current zero lies near the designed half period, the
/// efficiency is between the cases the sweep shows, the inductor's series
/// resistance dissipates a fraction of the circulated energy below the
/// undamped `π / (2Q)` (the switch resistance lowers the current), and the
/// generator dissipates at least what its resistance and transfer gate
/// take. Observed 2026-11-02: zero at 1.013 ns, η 0.803, R_L loss 6.4% of
/// 9.9 pJ.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn flying_inductor_against_its_bounds() {
    let b = bench();
    let s = sim(&b);
    let t = Timing::new(VDD, RAMP);
    let edge = clockgen_run::chain(&s, VDD, 3000, false)
        .expect("chain")
        .pwl_edge();
    let q = 20.0;
    let g = Inductor {
        c_nom: LOAD,
        q,
        fins_t: 3000,
        fins_c: 1000,
        t_on: RAMP,
    };
    let (cal, r) = clockgen_run::calibrate(&s, &t, g, LOAD, edge).expect("calibrate");
    println!("t_on {:e}: {r:?}", cal.t_on);
    assert!(
        r.i_zero > 0.95 * RAMP && r.i_zero < 1.1 * RAMP,
        "zero {}",
        r.i_zero
    );
    let eta = r.eta(r.gate_ideal);
    assert!((0.7..0.9).contains(&eta), "eta {eta}");
    let frac = r.r_loss / r.circulated;
    assert!(
        frac > 0.5 * PI / (2.0 * q) && frac < PI / (2.0 * q),
        "R_L share {frac}"
    );
    let dissipated = r.supply - r.load_net + r.gate_ideal;
    assert!(
        dissipated >= r.r_loss + r.switch_loss,
        "{dissipated} vs parts"
    );
    // circulated: ½ C V² per rail per cycle
    let ideal = LOAD * VDD * VDD;
    assert!(
        (r.circulated / ideal - 1.0).abs() < 0.05,
        "circulated {}",
        r.circulated
    );
    budget_kept();
}

/// The stepwise driver (N = 4, 3000 fins): below the ideal bound
/// `1 − 2/N` (loss C V² / N per rail per cycle against ½ C V²
/// circulated) and within 20% of it, with its tanks in their periodic
/// state (drift under 1% of the loss).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn stepwise_below_its_bound() {
    let b = bench();
    let s = sim(&b);
    let t = Timing::new(VDD, RAMP);
    let edge = clockgen_run::chain(&s, VDD, 3000, false)
        .expect("chain")
        .pwl_edge();
    let n = 4;
    let g = Stepwise {
        steps: n,
        fins: 3000,
        tank: TANK_RATIO * LOAD,
    };
    let st = clockgen_run::standalone(&s, &t, &Generator::Stepwise(g), LOAD, edge).expect("run");
    let (r, rec) = (st.run, st.start.rec);
    println!("{r:?}");
    // the tanks are in their periodic state
    assert!(
        r.tanks.abs() < 0.01 * r.loss(r.gate_ideal),
        "tank drift {}",
        r.tanks
    );
    let eta = r.eta(r.gate_ideal);
    let bound = 1.0 - 2.0 / n as f64;
    assert!(eta < bound && eta > 0.8 * bound, "eta {eta}");
    // the recorded rail reaches both levels
    let (lo, hi) = rec
        .values
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    assert!(
        lo.abs() < 0.01 * VDD && (hi - VDD).abs() < 0.01 * VDD,
        "{lo} {hi}"
    );
    budget_kept();
}

/// The flying inductor driving the buffer with replicas
/// (`clockgen_run::bench`) circulates and loses as on the linear load of
/// the same capacitance (η within 3 points), and the buffer still works.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn replicas_load_like_the_capacitance() {
    let b = bench();
    let s = sim(&b);
    let t = Timing::new(VDD, RAMP);
    let edge = clockgen_run::chain(&s, VDD, 3000, false)
        .expect("chain")
        .pwl_edge();
    let g = Inductor {
        c_nom: LOAD,
        q: 20.0,
        fins_t: 3000,
        fins_c: 1000,
        t_on: RAMP,
    };
    let (cal, _) = clockgen_run::calibrate(&s, &t, g, LOAD, edge).expect("calibrate");
    let generator = Generator::Inductor(cal);
    let st = clockgen_run::standalone(&s, &t, &generator, LOAD, edge).expect("standalone");
    let base = b
        .run(
            recant_spice::s2lal::Cell::Buffer,
            &t,
            recant_spice::s2lal_load::Fanout::Buffer,
            false,
            false,
        )
        .expect("baseline");
    let c_cell = recant_spice::clockgen_results::c_cell(&base, VDD);
    let cells = (LOAD / c_cell).round();
    let (o, r, _) =
        clockgen_run::bench(b.tools(), &b.setup, &t, &generator, cells, &st.start, edge)
            .expect("bench");
    println!(
        "standalone {:?}\nbench {r:?}\ncell {:.3} aJ",
        st.run,
        o.per_op() * 1e18
    );
    let (a, z) = (st.run.eta(st.run.gate_ideal), r.eta(r.gate_ideal));
    assert!((a - z).abs() < 0.03, "eta {a} vs {z}");
    assert!((r.circulated / st.run.circulated - 1.0).abs() < 0.05);
    assert!(o.swing_error <= s2lal_bench::SWING_TOL, "{}", o.worst);
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issue #330).
fn budget_kept() {
    let (made, bad) = recant_spice::ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
