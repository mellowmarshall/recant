//! A 2LAL retention ring (issue #274): the minimal recirculating store of
//! the 2-wire family of [`crate::lal2`], and the parking scheme it gives
//! #2's Tier 0.
//!
//! # The ring
//!
//! A pipeline stage `S_j` is the latch pair of [`crate::s2lal::Cell::Latch`]:
//! a forward buffer `F_j` on `φ_j` with input `S_{j−1}`, enabled onto
//! `S_j` by `φ_{j−1}`, and a reverse buffer `R_j` on `φ_{j+2}` with input
//! `S_{j+1}`, enabled by `φ_{j+3}` (Frank et al., Figs. 6–7). `S_j` rises
//! in tick `j`, is valid for ticks `j+1 … j+5` and falls in tick `j+6`, so
//! each stage moves the bit one tick, and a stage's input must come from
//! the stage one phase earlier (two phases earlier, the input would fall in
//! the stage's own falling tick). With 8 phases the bit returns to the
//! first stage after [`STAGES`] = 8 stages, one cycle: the minimal ring
//! holds one bit in 8 stages (24 transistors each, 2LAL: 2 wires ×
//! (buffer 4 + enable 2) × 2).
//!
//! **Write.** 2LAL has no null state, so the ring always holds a value and
//! a write must replace the old one without breaking reversibility: the
//! ring is opened at its link `S_7 → S_0` for one cycle. In cycle 0 the
//! input of `F_0` comes from an ideal driver carrying the new value `v`
//! (as `S_7`'s pulse would), and the input of `R_7` (which takes the old
//! `S_7` pulse back to 0) from a driver carrying the old value `¬v` (as
//! `S_0`'s pulse would). Each input is joined to its driver or to its ring
//! node by a T-gate pair whose ideal controls switch in the one tick where
//! both sides rest at 0 (tick 6 for `F_0`'s input, tick 7 for `R_7`'s), so
//! no device switches across a voltage or while carrying current. From
//! cycle 1 on, the drivers rest at 0 behind off T-gates and the controls
//! are constant: the ring runs free. The ring starts from the DC
//! operating point holding `¬v` ([`nodeset`]; checked at `t = 0`), so a
//! ring that holds `v` afterwards was written.
//!
//! **Bench.** Two rings in one deck, written 0 and 1, share the 8 clock
//! sources, the helper clamps `č` and the supply; the netlist is symmetric
//! under the swap of the two wires, so the energy per held bit is the
//! deck's net energy over the window divided by 2 bits and the cycles.
//! There are no load capacitors: each stage's output drives the real
//! input gates of the stages around it (wire capacitance is #17's). The
//! clocks are the trapezoid of the pick rule (#16), without the
//! corner-settling source of the cell bench (it would add about 75 steps
//! per corner for 100 cycles); a short run at TT 25 °C with and without it
//! measures the difference ([`crate::lal2_ring_run::jobs`]).
//!
//! # Parking 2LAL against #2's tiers
//!
//! #2 §4.2's Tier 0 is null parking: a quiet signal sits at its null and
//! only the activity factor α falls; live data is Tier 1, parked at the
//! clock's peak. 2LAL has no null: every signal carries a value as a pulse
//! on one of its two wires every cycle (α = 1), and a stage's output is
//! only valid while its clocks run. So 2LAL has no Tier 0 equivalent, and
//! the retention ring replaces Tier 1 for a live bit:
//!
//! - **What holds the bit:** a ring per live bit, entered by a one-cycle
//!   write as above (a swap: the ring's old value leaves on the other port,
//!   so parking stays reversible).
//! - **What the clocks do:** the 8 phases keep running at the retention
//!   clock (the 1 MHz pick of #16) for the rings and their helper
//!   generator ([`crate::lal2_clampgen`]). Datapath stages behind a parked
//!   bit still cost their clocked energy, which is close to their leakage
//!   only at that slow clock. Stopping a domain's clocks and helpers at the
//!   low level, and restarting it (with both wires of a signal at 0 every
//!   pass PMOS conducts), is **not simulated**.
//! - **The cost** is the ring's energy per held bit per cycle plus its
//!   helpers' generator, times the retention clock
//!   ([`crate::lal2_ring_report`]). At 1 MHz that energy is mostly leakage,
//!   so a slower retention clock lowers the cost per bit per second little.

use crate::clocks::{TICKS, Timing};
use crate::devices::Pair;
use crate::lal2::{self, Family};
use crate::s2lal_gates::{Netlist, Rails};

/// Stages per held bit: one per phase (see the module notes).
pub const STAGES: usize = TICKS;

/// Cycles the ring is checked and measured over after the write cycle.
pub const HOLD_CYCLES: usize = 100;

/// The written values, one ring each.
pub const VALUES: [bool; 2] = [false, true];

/// The control of the T-gates that join `F_0`'s input to its driver
/// (high in the write cycle); its complement joins it to `S_{n−1}`.
pub const WRITE_IN: &str = "wa";

/// The control of the T-gates that join `R_{n−1}`'s input to its driver.
pub const WRITE_OUT: &str = "wb";

/// The tick of the write cycle in which [`WRITE_IN`] switches (`F_0`'s
/// input rests in tick 6) and [`WRITE_OUT`] (`R_{n−1}`'s input, the next
/// stage's signal, rests in tick 7).
pub const SWITCH_TICKS: [usize; 2] = [6, 7];

/// The wires' base name of stage `j`'s signal in ring `k`, `r<k>s<j>_`
/// (wires `r<k>s<j>_<l>h`).
pub fn signal(k: usize, j: usize) -> String {
    format!("r{k}s{j}_")
}

fn node(base: &str, l: u8) -> String {
    Rails::of(base, l).hat
}

/// The ring's nodes: every wire of every stage signal, `(ring, stage,
/// symbol, node)`.
pub fn signal_wires(stages: usize) -> Vec<(usize, usize, u8, String)> {
    let mut v = Vec::new();
    for k in 0..VALUES.len() {
        for j in 0..stages {
            for l in 0..2u8 {
                v.push((k, j, l, node(&signal(k, j), l)));
            }
        }
    }
    v
}

/// The driver wire bases of ring `k`: `F_0`'s (new value) and `R_{n−1}`'s
/// (old value).
pub fn drivers(k: usize) -> [String; 2] {
    [format!("r{k}di_"), format!("r{k}do_")]
}

fn link(k: usize) -> [String; 2] {
    [format!("r{k}in_"), format!("r{k}out_")]
}

/// The helper clamp gates per held bit (devices gated by a helper `č`),
/// counted on the netlist: what a real helper generator must drive.
pub fn clamp_gates_per_bit(pair: &Pair) -> usize {
    let n = netlist(pair, STAGES);
    let cl: Vec<String> = (0..TICKS).map(lal2::clamp).collect();
    n.devices().iter().filter(|d| cl.contains(&d[1])).count() / VALUES.len()
}

/// What drives a ring buffer's input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    /// Stage `j`'s signal.
    Stage(usize),
    /// The link input of `F_0` (its driver in the write cycle, then
    /// `S_{n−1}`).
    In,
    /// The link input of `R_{n−1}` (its driver, then `S_0`).
    Out,
}

/// The inputs of stage `j` of a ring of `stages` stages and the phases of
/// the clocks they gate: `F_j` reads `S_{j−1}` (the link input for `j =
/// 0`) on `φ_j`, `R_j` reads `S_{j+1}` (the link output for the last
/// stage) on `φ_{j+2}`. The one place the ring's wiring is stated.
pub fn feeds(stages: usize, j: usize) -> [(Feed, usize); 2] {
    let prev = if j == 0 { Feed::In } else { Feed::Stage(j - 1) };
    let next = if j + 1 == stages {
        Feed::Out
    } else {
        Feed::Stage(j + 1)
    };
    [(prev, j), (next, j + 2)]
}

fn feed_base(k: usize, f: Feed) -> String {
    match f {
        Feed::Stage(i) => signal(k, i),
        Feed::In => link(k)[0].clone(),
        Feed::Out => link(k)[1].clone(),
    }
}

/// Every buffer input wire of the rings and the phase of the clock it
/// gates: `(ring, node, phase)` ([`feeds`]).
pub fn inputs(stages: usize) -> Vec<(usize, String, usize)> {
    let mut v = Vec::new();
    for k in 0..VALUES.len() {
        for j in 0..stages {
            for (f, ph) in feeds(stages, j) {
                for l in 0..2u8 {
                    v.push((k, node(&feed_base(k, f), l), ph));
                }
            }
        }
    }
    v
}

/// Add the rings of `stages` stages (two, written [`VALUES`]) to a 2LAL
/// netlist of `pair`.
pub fn netlist(pair: &Pair, stages: usize) -> Netlist {
    let mut n = Netlist::new(pair, false).of_family(Family::Lal2);
    let fam = Family::Lal2;
    for k in 0..VALUES.len() {
        let [inp, out] = link(k);
        for j in 0..stages {
            let [(fin, fph), (rin, rph)] = feeds(stages, j);
            let (prev, next) = (feed_base(k, fin), feed_base(k, rin));
            let (f, v) = (format!("r{k}f{j}_"), format!("r{k}v{j}_"));
            for l in 0..2u8 {
                let s = Rails::of(&signal(k, j), l);
                let (rf, rv) = (Rails::of(&f, l), Rails::of(&v, l));
                n.buffer(fph, &fam.control(&prev, l), &rf);
                n.enable(&Rails::clock(fph + TICKS - 1), &rf, &s);
                n.buffer(rph, &fam.control(&next, l), &rv);
                n.enable(&Rails::clock(rph + 1), &rv, &s);
            }
        }
        let [di, dout] = drivers(k);
        let last = signal(k, stages - 1);
        let first = signal(k, 0);
        for (sel, (drv, (ring, port))) in [WRITE_IN, WRITE_OUT]
            .iter()
            .zip([(&di, (&last, &inp)), (&dout, (&first, &out))])
        {
            let on = Rails {
                hat: (*sel).to_string(),
                cup: format!("{sel}b"),
            };
            for l in 0..2u8 {
                n.tg(&node(drv, l), &node(port, l), &on);
                n.tg(&node(ring, l), &node(port, l), &on.inactive());
            }
        }
    }
    n
}

/// The steady-state pulse of stage `j`'s signal in the cycles from `c0`
/// on (`c0` may be −1: the pulse present at `t = 0`), at time `x`, volts:
/// the data pulse of a stage on phase `j + 1`.
fn pulses(t: &Timing, j: usize, from: i64, to: i64, x: f64) -> f64 {
    let n = (to - from).max(0) as usize;
    let shift = from as f64 * t.cycle();
    t.data_hat(j + 1, &vec![true; n], x - shift)
}

/// The expected level of wire `l` of stage `j` of the ring written `v`,
/// at time `x` of a run of `cycles` cycles: `¬v` pulses from cycle −1, `v`
/// pulses from cycle 0 on.
pub fn expected(t: &Timing, j: usize, v: bool, l: u8, cycles: usize, x: f64) -> f64 {
    if (l == 1) == v {
        pulses(t, j, 0, cycles as i64, x)
    } else {
        pulses(t, j, -1, 0, x)
    }
}

/// The new-value driver of ring `k` (wire `l`) at `x`: `S_{n−1}`'s pulse
/// of cycle −1 carrying `VALUES[k]`, through tick 5 of cycle 0.
fn driver_in(t: &Timing, stages: usize, k: usize, l: u8, x: f64) -> f64 {
    if (l == 1) == VALUES[k] {
        pulses(t, stages - 1, -1, 0, x)
    } else {
        0.0
    }
}

/// The old-value driver of ring `k` (wire `l`) at `x`: `S_0`'s pulse of
/// cycle 0 carrying `¬VALUES[k]`.
fn driver_out(t: &Timing, k: usize, l: u8, x: f64) -> f64 {
    if (l == 1) != VALUES[k] {
        pulses(t, 0, 0, 1, x)
    } else {
        0.0
    }
}

/// A write control at `x`: `Vdd` up to the start of tick `tick` of cycle
/// 0, then down over one ramp, 0 after (the trapezoid's ramp).
pub fn control(t: &Timing, tick: usize, x: f64) -> f64 {
    let t0 = tick as f64 * t.tick();
    t.vdd * (1.0 - ((x - t0) / t.ramp).clamp(0.0, 1.0))
}

/// The ideal sources of the bench besides the clocks: the write controls
/// and their complements, the drivers and the helper clamps, as
/// `(node, waveform)` over `cycles` cycles.
#[allow(clippy::type_complexity)]
pub fn sources(
    t: &Timing,
    stages: usize,
    cycles: usize,
) -> Vec<(String, Box<dyn Fn(f64) -> f64 + '_>)> {
    let mut v: Vec<(String, Box<dyn Fn(f64) -> f64>)> = Vec::new();
    for (sel, tick) in [WRITE_IN, WRITE_OUT].iter().zip(SWITCH_TICKS) {
        v.push((sel.to_string(), Box::new(move |x| control(t, tick, x))));
        v.push((
            format!("{sel}b"),
            Box::new(move |x| t.vdd - control(t, tick, x)),
        ));
    }
    for k in 0..VALUES.len() {
        let [di, dout] = drivers(k);
        for l in 0..2u8 {
            v.push((
                node(&di, l),
                Box::new(move |x| driver_in(t, stages, k, l, x)),
            ));
            v.push((node(&dout, l), Box::new(move |x| driver_out(t, k, l, x))));
        }
    }
    let wave = |i: usize, y: f64| t.hat_at(i, y);
    for a in 0..TICKS {
        v.push((
            lal2::clamp(a),
            Box::new(move |x| lal2::clamp_at(t, a, cycles, x, &wave)),
        ));
    }
    v
}

/// The `.nodeset` values at `t = 0`: every stage wire, the link inputs and
/// the internal buffer outputs (a buffer output follows its clock where its
/// input symbol is high, else 0).
pub fn nodeset(t: &Timing, stages: usize, cycles: usize) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let half = 0.5 * t.vdd;
    for (k, &v) in VALUES.iter().enumerate() {
        let at = |j: usize, l: u8| expected(t, j, v, l, cycles, 0.0);
        let [inp, port] = link(k);
        let value = |f: Feed, l: u8| match f {
            Feed::Stage(i) => at(i, l),
            Feed::In => driver_in(t, stages, k, l, 0.0),
            Feed::Out => driver_out(t, k, l, 0.0),
        };
        for j in 0..stages {
            let [(fin, fph), (rin, rph)] = feeds(stages, j);
            for l in 0..2u8 {
                out.push((node(&signal(k, j), l), at(j, l)));
                let f = if value(fin, l) > half {
                    t.hat_at(fph, 0.0)
                } else {
                    0.0
                };
                let r = if value(rin, l) > half {
                    t.hat_at(rph, 0.0)
                } else {
                    0.0
                };
                out.push((node(&format!("r{k}f{j}_"), l), f));
                out.push((node(&format!("r{k}v{j}_"), l), r));
            }
        }
        for l in 0..2u8 {
            out.push((node(&inp, l), driver_in(t, stages, k, l, 0.0)));
            out.push((node(&port, l), driver_out(t, k, l, 0.0)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    #[test]
    fn ring_size_and_links() {
        let n = netlist(&pair(), STAGES);
        // 24 per stage and 2 wires × 2 ports × 2 T-gates per ring
        assert_eq!(n.transistors(), VALUES.len() * (STAGES * 24 + 16));
        // one helper clamp per buffer output wire: 2 buffers × 2 wires
        assert_eq!(clamp_gates_per_bit(&pair()), STAGES * 4);
        let text = n.text();
        // F_0 reads the link node, R_7 the other one; S_7 and S_0 reach
        // them through T-gates on the complement of the write controls
        assert!(text.contains(" ph0 r0in_0h r0f0_0h 0 "), "F_0 input");
        assert!(text.contains(" ph1 r0out_0h r0v7_0h 0 "), "R_7 input");
        assert!(text.contains(" r0s7_0h wab r0in_0h 0 "));
        assert!(text.contains(" r1di_1h wa r1in_1h 0 "));
        assert!(text.contains(" r1do_0h wb r1out_0h 0 "));
        // every clamp phase is used
        for a in 0..TICKS {
            assert!(text.contains(&format!(" cl{a} ")), "cl{a}");
        }
    }

    #[test]
    fn signals_follow_the_pipeline_timing() {
        let t = Timing::new(0.55, 100e-9);
        let tick = t.tick();
        let cycles = 3;
        // S_j rises in tick j, valid j+1..j+5, falls in tick j+6
        for j in 0..STAGES {
            let at = |k: f64| expected(&t, j, true, 1, cycles, (j as f64 + k) * tick);
            assert!(at(0.0).abs() < 1e-12 && (at(0.4) - 0.275).abs() < 1e-9);
            for k in [1.0, 3.0, 5.99] {
                assert!((at(k) - 0.55).abs() < 1e-9, "S_{j} valid at {k}");
            }
            assert!(at(6.9).abs() < 1e-12 && at(7.5).abs() < 1e-12);
            // the next cycle's pulse: the bit returns after one cycle
            assert!((at(8.0 + 3.0) - 0.55).abs() < 1e-9);
        }
        // at t = 0 the old value sits on S_2..S_7 (S_2 starting to fall)
        let old: Vec<f64> = (0..STAGES)
            .map(|j| expected(&t, j, true, 0, cycles, 0.0))
            .collect();
        assert_eq!(old, [0.0, 0.0, 0.55, 0.55, 0.55, 0.55, 0.55, 0.55]);
        // the old value is gone after cycle 0; the new one is not there at
        // t = 0
        assert!((0..STAGES).all(|j| expected(&t, j, true, 0, cycles, 8.0 * tick).abs() < 1e-12));
        assert!((0..STAGES).all(|j| expected(&t, j, true, 1, cycles, 0.0).abs() < 1e-12));
        // the write switches while both sides rest
        for (k, &tick_no) in SWITCH_TICKS.iter().enumerate() {
            let j = [STAGES - 1, 0][k];
            for f in [0.0, 0.5, 0.99] {
                let x = (tick_no as f64 + f) * tick;
                for l in 0..2 {
                    assert!(expected(&t, j, true, l, cycles, x).abs() < 1e-12);
                    assert!(expected(&t, j, false, l, cycles, x).abs() < 1e-12);
                }
                let d = [driver_in(&t, STAGES, 1, 1, x), driver_out(&t, 1, 0, x)];
                assert!(d[k].abs() < 1e-12, "driver {k} at tick {tick_no} + {f}");
            }
        }
        assert!((control(&t, 6, 5.9 * tick) - 0.55).abs() < 1e-12);
        assert!(control(&t, 6, 7.0 * tick).abs() < 1e-12);
    }

    #[test]
    fn drivers_rest_after_the_write_cycle() {
        let t = Timing::new(0.55, 100e-9);
        let src = sources(&t, STAGES, 4);
        for (name, f) in &src {
            if name.starts_with('r') || name.starts_with('w') && !name.ends_with('b') {
                for k in 0..200 {
                    let x = t.cycle() * (1.0 + 3.0 * k as f64 / 200.0);
                    assert!(f(x).abs() < 1e-12, "{name} at {x:e}");
                }
            }
        }
        // the new-value driver of the ring written 1 is up at t = 0
        let di = src.iter().find(|s| s.0 == "r1di_1h").unwrap();
        assert!((di.1(0.0) - 0.55).abs() < 1e-12);
        let ns = nodeset(&t, STAGES, 4);
        assert!(ns.contains(&("r1in_1h".into(), 0.55)) && ns.contains(&("r1s5_0h".into(), 0.55)));
        assert!(ns.contains(&("r0s5_1h".into(), 0.55)) && ns.contains(&("r0s5_0h".into(), 0.0)));
    }
}
