//! Real generators for the 2LAL helper clamps `č` and the data drivers
//! (issue #274), in place of the ideal sources of the cell bench.
//!
//! **Helper clamps.** `č_{a−1}` is `Vdd` minus the input pulse of a stage
//! on phase `a` that is active every cycle ([`crate::lal2::clamp_at`]). A
//! constant-one pipeline produces that pulse at every phase: its stage
//! `S_j` carries the input pulse of phase `j + 1` every cycle. Built in
//! S2LAL (quad-rail, [`Family::S2lal`]), each stage also has the
//! active-low rail `Š_j = Vdd − Ŝ_j`, which is exactly `č_j`, the helper of
//! the stages on phase `j + 1`. With symbol 0 null for good (its rails
//! static), only symbol 1 is built: the generator is a ring of [`STAGES`]
//! S2LAL latch pairs, one per phase (20 transistors each), with no input:
//! it starts from the DC operating point holding the pulses. Each `Š_j`
//! drives [`SHARE`] gates' helper clamps, loaded as the clamp gates of
//! that many 2LAL buffers ([`clamp_gates`]); its active-high rail drives
//! only the ring's own stages. The sharing factor is ZF009's ("shared by
//! up to about 10 gates"), not the result of a load analysis here; the
//! helper's tracking error grows with the load and the clock rate, so the
//! report also runs 2-fin generator devices ([`FINS`]). The energy of the generator (its clocks and the
//! supply) per cycle, divided by the [`STAGES`] × [`SHARE`] gates it
//! serves, is what one gate's helper costs per operation; the ideal
//! helpers of the cell bench deliver and take back the clamp gate charge
//! with no loss of their own.
//!
//! **Data drivers.** In a pipeline a cell's input is the output of a
//! 2LAL latch pair one phase earlier. Its cost is estimated (not bounded:
//! a ring stage, whose neighbours are real, costs more than the pair with
//! ideal neighbours) by the measured latch pair of the #16 sweep at the
//! pick, TT 25 °C, per driven input. It applies only where the driving
//! latch is not already counted as a stage of the datapath, so that no
//! stage is counted twice ([`crate::lal2_clampgen_report`]).

use crate::clocks::{self, TICKS, Timing};
use crate::devices::Pair;
use crate::energy::Flow;
use crate::lal2::{self, Family};
use crate::lal2_ring_run::tmax;
use crate::s2lal::{ACT, Cell};
use crate::s2lal_checks::{self, TRACK_SAMPLES};
use crate::s2lal_gates::{Netlist, Rails};
use crate::s2lal_tran::{col, source_flow, transient};

/// Stages of the generator: one per phase.
pub const STAGES: usize = TICKS;

/// Gates sharing one helper (ZF009: "shared by up to about 10 gates").
pub const SHARE: usize = 10;

/// Generator device fins run by the report: the datapath's 1 fin, and 2.
pub const FINS: [u32; 2] = [1, 2];

/// Cycles measured after the first.
pub const HOLD: usize = 4;

fn sig(j: usize) -> String {
    format!("g{}_", j % STAGES)
}

/// The helper of the stages on phase `j + 1`: `Š_j` of the generator.
pub fn helper(j: usize) -> String {
    Rails::of(&sig(j), 1).cup
}

/// The helper clamp gates of one 2LAL buffer (the devices gated by its
/// helper).
pub fn clamp_gates(pair: &Pair) -> usize {
    let mut n = Netlist::new(pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut n);
    let cl = lal2::clamp(ACT);
    n.devices().iter().filter(|d| d[1] == cl).count()
}

/// The generator ring.
pub fn netlist(pair: &Pair) -> Netlist {
    let mut n = Netlist::new(pair, false).of_family(Family::S2lal);
    for j in 0..STAGES {
        let s = Rails::of(&sig(j), 1);
        let (f, v) = (
            Rails::of(&format!("gf{j}_"), 1),
            Rails::of(&format!("gv{j}_"), 1),
        );
        n.buffer(j, &Rails::of(&sig(j + STAGES - 1), 1), &f);
        n.enable(&Rails::clock(j + TICKS - 1), &f, &s);
        n.buffer(j + 2, &Rails::of(&sig(j + 1), 1), &v);
        n.enable(&Rails::clock(j + 3), &v, &s);
    }
    n
}

/// The expected active-high rail of stage `j` at `x` (from cycle −1).
fn expected(t: &Timing, j: usize, cycles: usize, x: f64) -> f64 {
    t.data_hat(j + 1, &vec![true; cycles + 1], x + t.cycle())
}

/// The generator deck over `cycles` cycles: clocks, ring, the helper loads
/// (`load` farads on each `Š_j`) and the `.nodeset`.
pub fn deck(pair: &Pair, t: &Timing, load: f64, cycles: usize) -> String {
    let knots = t.knots(cycles);
    let out = clocks::sources(&knots, &|i, x| t.hat_at(i, x));
    out + &ring(pair, t, &[load; STAGES], cycles)
}

/// The generator without its clocks: the ring, the helper loads (`loads[j]`
/// farads on `Š_j`) and the `.nodeset` (issue #514: the ring inside a
/// cell bench deck).
pub fn ring(pair: &Pair, t: &Timing, loads: &[f64; STAGES], cycles: usize) -> String {
    let mut out = netlist(pair).text().to_string();
    let mut ns = Vec::new();
    for (j, load) in loads.iter().enumerate() {
        out += &format!("Ch{j} {} 0 {load:e}\n", helper(j));
        let s = Rails::of(&sig(j), 1);
        let h = expected(t, j, cycles, 0.0);
        ns.push(format!("v({})={h}", s.hat));
        ns.push(format!("v({})={}", s.cup, t.vdd - h));
    }
    for chunk in ns.chunks(16) {
        out += &format!(".nodeset {}\n", chunk.join(" "));
    }
    out
}

/// One generator run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Generator {
    /// The clocks over the measured cycles.
    pub clocks: Flow,
    /// The supply.
    pub supply: Flow,
    /// Cycles measured.
    pub cycles: usize,
    /// Worst deviation of a helper from `č` over the measured cycles,
    /// fraction of `Vdd`.
    pub track: f64,
}

impl Generator {
    /// Energy per cycle of the whole generator (8 helpers), joules.
    pub fn per_cycle(&self) -> f64 {
        (self.clocks + self.supply).net() / self.cycles as f64
    }

    /// Energy per operation of one gate's helper: per cycle over the
    /// [`STAGES`] × [`SHARE`] gates served, joules.
    pub fn per_gate(&self) -> f64 {
        self.per_cycle() / (STAGES * SHARE) as f64
    }

    /// The cache numbers.
    pub fn to_numbers(self) -> Vec<f64> {
        let f = |x: Flow| [x.delivered, x.returned];
        let mut v = f(self.clocks).to_vec();
        v.extend(f(self.supply));
        v.extend([self.cycles as f64, self.track]);
        v
    }

    /// From [`Generator::to_numbers`].
    pub fn from_numbers(v: &[f64]) -> Option<Generator> {
        (v.len() == 6).then(|| Generator {
            clocks: Flow {
                delivered: v[0],
                returned: v[1],
            },
            supply: Flow {
                delivered: v[2],
                returned: v[3],
            },
            cycles: v[4] as usize,
            track: v[5],
        })
    }
}

/// Run the generator of `fins`-fin devices at `t`, each helper loaded by
/// `share` buffers' clamp gates (of the 1-fin datapath `pair`, `gate_cap`
/// each; [`SHARE`] in the report, 0 for the unloaded check).
#[allow(clippy::too_many_arguments)]
pub fn run(
    tools: &crate::deck::Tools,
    pair: &Pair,
    temp: f64,
    gate_cap: f64,
    t: &Timing,
    fins: u32,
    share: usize,
) -> Result<Generator, String> {
    let cycles = 1 + HOLD;
    let tstop = cycles as f64 * t.cycle();
    let load = (share * clamp_gates(pair)) as f64 * gate_cap;
    let pair = &pair.with_nfin(fins);
    let mut vecs = vec!["v(vdd)".to_string(), "i(vdd)".to_string()];
    for i in 0..TICKS {
        let ph = clocks::hat(i);
        vecs.extend([format!("v({ph})"), format!("i(v{ph})")]);
    }
    vecs.extend((0..STAGES).map(|j| format!("v({})", helper(j))));
    let title = format!("helper generator at {} V, ramp {:e} s", t.vdd, t.ramp);
    let body = deck(pair, t, load, cycles);
    let tab = transient(tools, &title, temp, t.vdd, &body, tstop, tmax(t), &vecs)?;
    s2lal_checks::rails(&tab, t, cycles)?;
    let (t0, t1) = (t.cycle(), tstop);
    let mut clk = Flow::default();
    for i in 0..TICKS {
        let ph = clocks::hat(i);
        clk = clk + source_flow(&tab, &format!("v{ph}"), &ph, t0, t1)?;
    }
    let supply = source_flow(&tab, "vdd", "vdd", t0, t1)?;
    let time = col(&tab, "time")?;
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let mut track = 0.0f64;
    let wave = |i: usize, y: f64| t.hat_at(i, y);
    for j in 0..STAGES {
        let v = col(&tab, &format!("v({})", helper(j)))?;
        for k in TRACK_SAMPLES * TICKS..=TRACK_SAMPLES * TICKS * cycles {
            let x = k as f64 * dt;
            let want = lal2::clamp_at(t, j + 1, cycles, x, &wave);
            track = track.max((crate::energy::interp(time, v, x) - want).abs() / t.vdd);
        }
    }
    Ok(Generator {
        clocks: clk,
        supply,
        cycles: HOLD,
        track,
    })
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
    fn generator_shape() {
        let n = netlist(&pair());
        assert_eq!(n.transistors(), STAGES * 20);
        assert_eq!(clamp_gates(&pair()), 2);
        assert_eq!(helper(0), "g0_1c");
        // Š_j is č of the stages on phase j + 1 at every instant
        let t = Timing::new(0.55, 1e-7);
        let wave = |i: usize, y: f64| t.hat_at(i, y);
        for j in 0..STAGES {
            for k in 0..64 {
                let x = t.cycle() * (1.0 + k as f64 / 32.0);
                let s = t.vdd - expected(&t, j, 3, x);
                assert!((s - lal2::clamp_at(&t, j + 1, 3, x, &wave)).abs() < 1e-12);
            }
        }
        let g = Generator {
            clocks: Flow {
                delivered: 3e-17,
                returned: 1e-17,
            },
            supply: Flow::default(),
            cycles: 4,
            track: 0.01,
        };
        assert_eq!(Generator::from_numbers(&g.to_numbers()), Some(g));
        // the generator's own supply energy counts
        let h = Generator {
            supply: Flow {
                delivered: 4e-17,
                returned: 0.0,
            },
            ..g
        };
        assert!((h.per_cycle() - 1.5e-17).abs() < 1e-30);
        assert!((g.per_gate() - 5e-18 / (STAGES * SHARE) as f64).abs() < 1e-32);
    }
}
