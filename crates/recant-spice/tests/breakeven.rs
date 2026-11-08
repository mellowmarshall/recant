//! The resonant gate drive of the break-even map (issue #130) on the
//! calibrated ASAP7 cards: the gate capacitance it is sized for, the tank
//! alone, and the clock generator with the tank between its two bounds.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test breakeven -- --ignored --nocapture`;
//! no test-thread flag is needed, because `ngspice::run` itself admits
//! each simulator process by the process's memory and thread budget
//! (`ngspice_budget`).

use recant_spice::asap7;
use recant_spice::breakeven::Tank;
use recant_spice::breakeven_gate::{self, GateTank, TANK_Q};
use recant_spice::clockgen::Inductor;
use recant_spice::clockgen_results::gate_real;
use recant_spice::clockgen_run::{self, Sim};
use recant_spice::clockgen_sweep::{FLAVOR, LOAD, RAMP, VDD};
use recant_spice::clocks::Timing;
use recant_spice::ngspice;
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

/// The estimated peak memory of a run of these tests (the gate
/// capacitance, the drive chains, the tank and the clock generator), bytes:
/// 15% over the largest measured, 35.5 MiB (MSIGaming, 2026-11-08, every
/// ngspice process's `VmHWM` polled every 20 ms: 13.2–35.5 MiB over 22
/// runs; the bench is built outside it).
const RUN: u64 = 41 << 20;

const FINS: u32 = 10000;

const HALF: f64 = 100e-12;

fn tank(c_gate: f64) -> GateTank {
    GateTank {
        cell: Inductor {
            c_nom: c_gate,
            q: TANK_Q,
            fins_t: 300,
            fins_c: 300,
            t_on: HALF,
        },
        half: HALF,
    }
}

/// The gate capacitance grows in proportion to the fins (within 15%).
/// Observed 2026-11-03: 273 fF for 10⁴ fins at 0.7 V, 82 fF for 3000.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn gate_capacitance_scales_with_the_fins() {
    let b = bench();
    let s = sim(&b);
    ngspice::sized(RUN, || {
        let big = breakeven_gate::gate_cap(&s, VDD, FINS).expect("cap");
        let small = breakeven_gate::gate_cap(&s, VDD, 3000).expect("cap");
        println!("{big:e} {small:e}");
        let ratio = big / small / (FINS as f64 / 3000.0);
        assert!((0.85..1.15).contains(&ratio), "ratio {ratio}");
        assert!(big > 1e-13 && big < 1e-12, "{big:e}");
    });
    budget_kept();
}

/// The tank alone: its current's zero lies near its half period, and its
/// loss (supply and its own chains) is below the chains' energy for the
/// same two gates. Observed 2026-11-03: zero 107 ps, loss 0.29 pJ against
/// 1.5 pJ per cycle.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn tank_recovers_most_of_the_gate_charge() {
    let b = bench();
    let s = sim(&b);
    ngspice::sized(RUN, || {
        let t = Timing::new(VDD, RAMP);
        let mut chains = Vec::new();
        for fins in [300, FINS] {
            for pmos in [false, true] {
                chains.push((
                    fins,
                    pmos,
                    clockgen_run::chain(&s, VDD, fins, pmos).expect("chain"),
                ));
            }
        }
        let edge = chains.iter().map(|c| c.2.pwl_edge()).fold(0.0, f64::max);
        let c = breakeven_gate::gate_cap(&s, VDD, FINS).expect("cap");
        let (cal, run) =
            breakeven_gate::calibrate_isolated(&s, &t, tank(c), FINS, edge).expect("tank");
        println!("t_on {:e}: {run:?}", cal.cell.t_on);
        assert!(
            run.i_zero > 0.8 * HALF && run.i_zero < 1.4 * HALF,
            "zero {}",
            run.i_zero
        );
        let loss = run.supply + gate_real(&run.pulses, &chains, t.cycle()).expect("chains");
        // the chains of the transfer gate: two gates, two pulses per cycle each
        let chain = gate_real(&[(FINS, false, 2.0), (FINS, true, 2.0)], &chains, t.cycle())
            .expect("chains");
        assert!(loss > 0.0 && loss < 0.5 * chain, "{loss:e} vs {chain:e}");
    });
    budget_kept();
}

/// The clock generator (Q 50, 10⁴ fins) with the tank: its efficiency lies
/// between the chain drive's and the ideal sources', and it still moves the
/// rails (circulates within 5% of the PWL-driven run). Observed 2026-11-03:
/// η 0.807 between 0.709 and 0.874.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn resonant_drive_between_its_bounds() {
    let b = bench();
    let s = sim(&b);
    ngspice::sized(RUN, || {
        let t = Timing::new(VDD, RAMP);
        let mut chains = Vec::new();
        for fins in [300, 1000, FINS] {
            for pmos in [false, true] {
                chains.push((
                    fins,
                    pmos,
                    clockgen_run::chain(&s, VDD, fins, pmos).expect("chain"),
                ));
            }
        }
        let edge = chains.iter().map(|c| c.2.pwl_edge()).fold(0.0, f64::max);
        let g = Inductor {
            c_nom: LOAD,
            q: 50.0,
            fins_t: FINS,
            fins_c: 1000,
            t_on: RAMP,
        };
        let (_, pwl) = clockgen_run::calibrate(&s, &t, g, LOAD, edge).expect("pwl");
        let ideal = pwl.eta(pwl.gate_ideal);
        let chain = pwl.eta(gate_real(&pwl.pulses, &chains, t.cycle()).expect("chains"));
        let c = breakeven_gate::gate_cap(&s, VDD, FINS).expect("cap");
        let (tk, _) =
            breakeven_gate::calibrate_isolated(&s, &t, tank(c), FINS, edge).expect("tank");
        let (_, _, res) =
            breakeven_gate::calibrate_in_situ(&s, &t, g, &tk, LOAD, edge).expect("in situ");
        let n = breakeven_gate::MAIN_CLAMPS;
        let cycle = t.cycle();
        let tank = Tank {
            half: HALF,
            fins: (300, 300),
            c_gate: c,
            t_on: tk.cell.t_on,
            main_t_on: 0.0,
            isolated_loss: f64::NAN,
            chains: (
                gate_real(&res.run.pulses[..n], &chains, cycle).expect("clamps"),
                gate_real(&res.tank.pulses, &chains, cycle).expect("tank chains"),
            ),
            run: res.run.clone(),
            tank: res.tank.clone(),
        };
        let eta = tank.eta();
        println!("ideal {ideal:.4}, chain {chain:.4}, resonant {eta:.4}\n{res:?}");
        assert!(eta > chain && eta < ideal, "{chain} < {eta} < {ideal}");
        assert!((res.run.circulated / pwl.circulated - 1.0).abs() < 0.05);
    });
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issues #330, #342).
fn budget_kept() {
    let (made, bad) = ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
