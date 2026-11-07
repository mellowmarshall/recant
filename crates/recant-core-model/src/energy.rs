//! The energy ledger: the model's event counts times per-event energies
//! made from the measured tables by the stage-2 composition
//! (`recant_energy::calibrate`), never copied by hand, at each stage-2
//! clock pick. Every figure is UNCALIBRATED while #23's gate is open; the
//! label is the stage-2 set's own.
//!
//! **Per-event energies** (joules; low end median wire, high end p90 wire,
//! as the stage-2 sets):
//!
//! - one datapath pass, a 32-bit adder pass: the set's E_cell datapath part
//!   W·(E_slice + E_copies)·L [SIM on I] (#20 slice; `levels-7/4`), and
//!   its clocks' delivered energy;
//! - one held bit for one cycle: the #20 register-file row's hold energy
//!   [SIM] (its cells are #274's 2LAL ring), and its clocks' delivered
//!   energy;
//! - the clock loss of each: (1 − η)·r·delivered, with r (C_T·V² per
//!   delivered energy) and η from the #18 bank [SIM on I];
//! - a MEM access: the set's `memory` class, K·E_CMOS [I] (an upper bound:
//!   no simulation of an EXCH-RAM access exists), kept apart.
//!
//! **Not priced** (counted, no simulation exists): IF (IMEM read), ID
//! decode, WB un-fetch, the control logic. The carried un-fetch's own cost
//! is in the held bits (the word in every stage latch); the IMEM re-read's
//! is not priced.
//!
//! **2LAL clocks every held bit and every stage every cycle** (it has no
//! idle state), so the datapath costs one pass per cycle whether a stage
//! holds an instruction or a bubble ([`Gating::Clocked`]). [`Gating::Ideal`]
//! prices only the passes that carry an instruction: a domain stop with no
//! stop or restart cost, a lower bound.

use recant_energy::calibrate::{Inputs, PICKS, Pair, pick, stage2};
use recant_energy::measured::Table;
use recant_energy::{Base, Params, Tag};

use crate::events::Events;

/// How idle datapath stages are priced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gating {
    /// 2LAL as simulated: every EX stage pulses every cycle.
    Clocked,
    /// Only the passes that carry an instruction (a free domain stop).
    Ideal,
}

/// The per-event energies at one clock pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Prices {
    /// The stage-2 set's name, e.g. `stage2-10MHz`.
    pub name: String,
    /// The clock, Hz.
    pub hz: f64,
    /// The stage-2 set the figures carry, parsed.
    pub params: Params,
    /// A datapath pass: own energy.
    pub pass: Pair,
    /// A datapath pass: clocks' delivered energy.
    pub pass_dlv: Pair,
    /// A held bit per cycle: own energy.
    pub hold: f64,
    /// A held bit per cycle: clocks' delivered energy.
    pub hold_dlv: f64,
    /// r, C_T·V² per delivered energy.
    pub r: Pair,
    /// The memory class factor K (on E_CMOS).
    pub memory_k: Pair,
    /// E_CMOS: Baseline A's energy per instruction, lowest and highest.
    pub cmos: Pair,
}

/// The measured tables, parsed.
pub struct Tables {
    /// The #20 datapath runs.
    pub datapath: Table,
    /// Baseline A.
    pub baseline: Table,
    /// The #18 bank.
    pub bank: Table,
}

impl Tables {
    /// The committed tables.
    pub fn committed() -> Result<Tables, String> {
        Ok(Tables {
            datapath: Table::parse(recant_energy::DATAPATH_TSV, "unit")?,
            baseline: Table::parse(recant_energy::BASELINE_A_TSV, "workload")?,
            bank: Table::parse(recant_energy::BANK_ETA_TSV, "kind")?,
        })
    }

    fn inputs(&self) -> Inputs<'_> {
        Inputs {
            datapath: &self.datapath,
            baseline: &self.baseline,
            bank: &self.bank,
            assumed: recant_energy::ASSUMED,
        }
    }
}

impl Prices {
    /// The prices at every stage-2 pick.
    pub fn all(t: &Tables) -> Result<Vec<Prices>, String> {
        PICKS
            .iter()
            .map(|(hz, name, _)| Prices::at(t, *hz, name))
            .collect()
    }

    /// The prices at pick `hz` (set `name`).
    pub fn at(t: &Tables, hz: f64, name: &str) -> Result<Prices, String> {
        let i = t.inputs();
        let p = pick(&i, hz)?;
        let params = recant_energy::parse(&stage2(&i, hz, name)?)?;
        let rf = t.datapath.one(&[
            ("unit", "rf"),
            ("clock_hz", &format!("{hz}")),
            ("wire", "median"),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])?;
        let mem = params
            .costs
            .iter()
            .find(|c| c.class == "memory" && c.base == Base::Cmos)
            .ok_or("the set has no memory class on the cmos base")?;
        Ok(Prices {
            name: name.to_string(),
            hz,
            pass: p.e_dp,
            pass_dlv: p.dlv_dp,
            hold: p.hold_bit,
            hold_dlv: rf.num("clocks_delivered_j")?,
            r: p.r,
            memory_k: (mem.k.lo, mem.k.hi),
            cmos: p.cmos,
            params,
        })
    }

    /// The label every figure at these prices carries.
    pub fn label(&self) -> String {
        let c = &self.params.calibration;
        let word = match c.calibrated {
            true => recant_energy::CALIBRATED,
            false => recant_energy::UNCALIBRATED,
        };
        let gate = if c.gate_closed {
            "gate closed"
        } else {
            "gate open"
        };
        let p = &self.params;
        let sim = |v: &recant_energy::Value| matches!(v.tag, Tag::Sim | Tag::SimOnI);
        let inputs = match [&p.e_cell, &p.d, &p.eta.1].into_iter().all(sim) {
            true => "sim inputs",
            false => "assumed inputs",
        };
        format!("{word} ({}, {inputs}; {gate})", c.name)
    }

    /// The η points of the set.
    pub fn etas(&self) -> &[f64] {
        &self.params.eta.0
    }

    /// One datapath pass at `eta`, clock loss included.
    pub fn pass_at(&self, eta: f64) -> Pair {
        let l = 1.0 - eta;
        (
            self.pass.0 + l * self.r.0 * self.pass_dlv.0,
            self.pass.1 + l * self.r.1 * self.pass_dlv.1,
        )
    }

    /// One held bit for one cycle at `eta`, clock loss included.
    pub fn hold_at(&self, eta: f64) -> Pair {
        let l = 1.0 - eta;
        (
            self.hold + l * self.r.0 * self.hold_dlv,
            self.hold + l * self.r.1 * self.hold_dlv,
        )
    }
}

/// A run's energy at one η, by part (joules, low and high).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledger {
    /// The EX datapath passes.
    pub datapath: Pair,
    /// The core's held bits (contexts and stage latches), every cycle.
    pub hold_core: Pair,
    /// The data banks' held bits, every cycle.
    pub hold_mem: Pair,
    /// The MEM accesses at the [I] memory class (upper bound), apart.
    pub memory: Pair,
}

fn scale(x: Pair, n: f64) -> Pair {
    (x.0 * n, x.1 * n)
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

impl Ledger {
    /// The ledger of `ev` with `core_bits` and `mem_bits` held, at `p` and
    /// `eta`, idle stages priced by `gating`.
    pub fn of(
        ev: &Events,
        core_bits: u64,
        mem_bits: u64,
        p: &Prices,
        eta: f64,
        gating: Gating,
    ) -> Ledger {
        let passes = match gating {
            Gating::Clocked => ev.cycles,
            Gating::Ideal => ev.data_passes(),
        };
        let hold = p.hold_at(eta);
        let cycles = ev.cycles as f64;
        Ledger {
            datapath: scale(p.pass_at(eta), passes as f64),
            hold_core: scale(hold, cycles * core_bits as f64),
            hold_mem: scale(hold, cycles * mem_bits as f64),
            memory: (
                ev.mem_accesses as f64 * p.memory_k.0 * p.cmos.0,
                ev.mem_accesses as f64 * p.memory_k.1 * p.cmos.1,
            ),
        }
    }

    /// The simulated part: datapath and core hold ([SIM on I]).
    pub fn core(&self) -> Pair {
        add(self.datapath, self.hold_core)
    }

    /// The core with its data banks' hold.
    pub fn with_banks(&self) -> Pair {
        add(self.core(), self.hold_mem)
    }

    /// Everything, the [I] memory class included.
    pub fn total(&self) -> Pair {
        add(self.with_banks(), self.memory)
    }
}

/// Baseline A's measured run of one workload (#22).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Baseline {
    /// Energy per run, joules.
    pub energy: f64,
    /// Cycles per run.
    pub cycles: f64,
    /// Instructions retired per run.
    pub retired: f64,
    /// Its clock, Hz.
    pub hz: f64,
}

impl Baseline {
    /// Workload `name`'s row of Baseline A.
    pub fn of(t: &Tables, name: &str) -> Result<Baseline, String> {
        let r = t.baseline.one(&[("workload", name)])?;
        Ok(Baseline {
            energy: r.num("energy_nj")? * 1e-9,
            cycles: r.num("cycles")?,
            retired: r.num("retired")?,
            hz: t.baseline.named_num("clock_hz")?,
        })
    }

    /// Energy per cycle.
    pub fn per_cycle(&self) -> f64 {
        self.energy / self.cycles
    }

    /// Energy per instruction.
    pub fn per_instr(&self) -> f64 {
        self.energy / self.retired
    }

    /// Cycles per instruction.
    pub fn cpi(&self) -> f64 {
        self.cycles / self.retired
    }
}
