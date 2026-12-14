//! The energy ledger: the model's event counts times per-event energies
//! made from the measured tables by the stage-2 composition
//! (`recant_energy::calibrate`), never copied by hand, at each stage-2
//! clock pick. Every figure's label is the stage-2 set's own: CALIBRATED
//! at 10 MHz (#23's gate closed), UNCALIBRATED at 1 MHz (gate open). At a
//! corner set's corner (#2061, UNCALIBRATED) the datapath pass, the held
//! bit and the stop and restart are that corner's runs; r, η, the memory
//! class and E_CMOS stay the TT 25 °C values [I].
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
//! - a MEM access: the set's `memory` class ([`Prices::memory`]), kept
//!   apart: at 10 MHz one measured 32-bit word EXCH of the #740 bank slice
//!   [SIM on I] (`recant_energy::exch`, #996; an MXOR priced as an EXCH, an
//!   upper bound), in joules as measured; at 1 MHz K·E_CMOS [I] (an upper
//!   bound: no EXCH-RAM bank was simulated at that pick);
//! - a ROM word read (an MXOR from the read-only region, #392,
//!   [`crate::mem::Rom`]): the same `memory` class as an IMEM read (no
//!   simulation of a ROM or an IMEM read exists: an EXCH-RAM word EXCH
//!   stands for it [I]), kept apart. The region's words are not held bits
//!   and its leakage is left out (no figure exists); its place in the data
//!   memory is [I].
//!
//! - one logic stage (SE) per cycle, the unit of the front end (#410,
//!   [`crate::front`]): the #20 prefix slice per stage with its copies'
//!   share, (own + copies)/stages, and its clocks' delivered energy per
//!   stage, (S + S_copy)/S² of the slice's [SIM]; what it stands for is [I].
//!   A pass is exactly W·L·stages SE.
//!
//! **The core figure** ([`Ledger::core`]) is the datapath passes and the
//! held bits. **The restated core** ([`Ledger::core_restated`], #410) adds
//! the front end, priced [I] ([`crate::front`]): ID (the decode, every
//! trap check, BGTZ's resolve, the next BR, Δ and PC, and the PC add), the
//! register file's ports (decoders, the barrel's thread select, the read
//! stages of every operand read and uncompute) and the control logic
//! (re-decodes and held control bits), each its own line ([`Lines`]); with
//! dual issue the second lane's front end by the same functions, in place
//! of #404's held-bit proxy. **#413's core figure**
//! ([`Ledger::core_lane2`]) is the core with only that second lane priced
//! the first lane's way: #404's proxy off and the same line on
//! ([`Lines::lane2_added`]), the first lane's front end still left out,
//! so it is the restated core less the first lane's lines
//! ([`Lines::lane1`]).
//!
//! **Not in either figure** (no simulation exists): IF (IMEM read; given
//! apart at the memory class, standing in [I] for an IMEM read), WB un-fetch beyond the word every stage
//! latch holds (the IMEM re-read is not priced), the word and bit lines
//! beyond the slice's stage wire, the write port's switches and the gated
//! clock cells (ideal in the decks), EX's result select and its non-adder
//! units (every pass priced as an adder pass), MEM's sequencer (inside the
//! memory class), and the further read stages at rest beyond the rf row's
//! one per stored bit (bounded by a sensitivity, [`Ledger::core_read_gates`]).
//! IMEM is taken as an unclocked ROM: its
//! words are not held bits (given apart as if they were).
//!
//! **2LAL clocks every held bit and every stage every cycle** (it has no
//! idle state), so the datapath costs one pass per cycle whether a stage
//! holds an instruction or a bubble ([`Gating::Clocked`]). [`Gating::Ideal`]
//! prices only the passes that carry an instruction. Neither is a bound:
//! the held bits are most of the energy, and [`Hold::Live`] holds only the
//! live contexts, with the park and restart cost (#301) excluded.
//! [`Hold::Stopped`] stops the rings of idle contexts whose state is
//! released and pays #301's stop and restart for each such interval at
//! least the break-even long ([`crate::stop`]).
//!
//! **Against Baseline A**, the core figure and the restated core are
//! compared: Baseline A is the PicoRV32 netlist alone (its decoder,
//! register-file access and control included, no memory). The core figure
//! leaves out ID, the ports and the control logic, which favours Recant;
//! the restated core prices them [I] and still leaves out IF. The data
//! banks, the [I] MEM, ROM and IMEM classes and an IMEM held as bits are
//! stated apart, never compared.

use recant_energy::calibrate::{Corner, Inputs, PICKS, Pair, TYPICAL, pick, stage2};
use recant_energy::measured::Table;
use recant_energy::{Base, Params, Tag};

use crate::events::{Bits, Events};
use crate::front::{self, Lines, READ_SE};
use crate::stop::{self, Restart, Stopped};

/// How idle datapath stages are priced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gating {
    /// 2LAL as simulated: every EX stage pulses every cycle.
    Clocked,
    /// Only the passes that carry an instruction (a free domain stop of
    /// the datapath; not a bound).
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
    /// One step of the set's memory class, joules: the measured word EXCH
    /// where the pick has an EXCH-RAM bank slice, else K·E_CMOS.
    pub memory: Pair,
    /// The memory class's tag.
    pub memory_tag: Tag,
    /// E_CMOS: Baseline A's energy per instruction, lowest and highest.
    pub cmos: Pair,
    /// #301's domain stop and restart (the switches [I]).
    pub restart: Restart,
    /// A logic stage (SE) per cycle: own energy, the #20 prefix slice per
    /// stage with its copies' share, (own + copies)/stages [SIM].
    pub stage: Pair,
    /// A logic stage per cycle: clocks' delivered energy, the slice's per
    /// stage with its copies', delivered·(S + S_copy)/S² [SIM].
    pub stage_dlv: Pair,
}

/// The measured tables, parsed.
pub struct Tables {
    /// The #20 datapath runs.
    pub datapath: Table,
    /// Baseline A.
    pub baseline: Table,
    /// The #18 bank.
    pub bank: Table,
    /// The #301 domain stop and restart.
    pub restart: Table,
    /// The #419 front-end decks ([`crate::front_measured`]); read only by
    /// [`crate::front_measured::FrontPrices::at`], never by [`Prices::at`].
    pub front: Table,
    /// The #740 EXCH-RAM bank slices.
    pub exch: Table,
}

/// The #18 bank's η per locked run: crates/recant-energy/model/bank_eta.tsv,
/// generated by `recant-bank --tsv` (crates/recant-cli). It is read here and
/// not in recant-energy, which the generator builds on, so that the
/// generator does not need its own output to build (#438).
pub const BANK_ETA_TSV: &str = include_str!("../../recant-energy/model/bank_eta.tsv");

impl Tables {
    /// The committed tables.
    pub fn committed() -> Result<Tables, String> {
        Ok(Tables {
            datapath: Table::parse(recant_energy::DATAPATH_TSV, "unit")?,
            baseline: Table::parse(recant_energy::BASELINE_A_TSV, "workload")?,
            bank: Table::parse(BANK_ETA_TSV, "kind")?,
            restart: Table::parse(recant_energy::RESTART_TSV, "clock_hz")?,
            front: Table::parse(recant_energy::FRONT_TSV, "unit")?,
            exch: Table::parse(recant_energy::EXCH_HIER_TSV, "point")?,
        })
    }

    fn inputs(&self) -> Inputs<'_> {
        Inputs {
            datapath: &self.datapath,
            baseline: &self.baseline,
            bank: &self.bank,
            assumed: recant_energy::ASSUMED,
            exch: &self.exch,
        }
    }
}

impl Prices {
    /// The prices at every stage-2 pick, TT 25 °C.
    pub fn all(t: &Tables) -> Result<Vec<Prices>, String> {
        PICKS
            .iter()
            .map(|(hz, name, _)| Prices::at(t, *hz, TYPICAL, name))
            .collect()
    }

    /// The prices at pick `hz` and `corner` (set `name`): the datapath
    /// pass, the held bit and the stop and restart from that corner's runs.
    pub fn at(t: &Tables, hz: f64, corner: Corner, name: &str) -> Result<Prices, String> {
        let i = t.inputs();
        let p = pick(&i, hz, corner)?;
        let params = recant_energy::parse(&stage2(&i, hz, corner, name)?)?;
        let row = |unit: &str, wire: &str| {
            t.datapath.one(&[
                ("unit", unit),
                ("clock_hz", &format!("{hz}")),
                ("wire", wire),
                ("corner", corner.0),
                ("temp_c", corner.1),
            ])
        };
        let rf = row("rf", "median")?;
        let prefix = |wire: &str| row("prefix", wire);
        let ends = [
            prefix("median")?,
            prefix("p90").or_else(|_| prefix("median"))?,
        ];
        let mut stage = [(0.0, 0.0); 2];
        for (x, row) in stage.iter_mut().zip(ends) {
            let (s, c) = (row.num("stages")?, row.num("copy_stages")?);
            *x = (
                (row.num("own_j")? + row.num("copies_j")?) / s,
                row.num("clocks_delivered_j")? * (s + c) / (s * s),
            );
        }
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
            memory: match &p.memory {
                Some(w) => w.price,
                None => (mem.k.lo * p.cmos.0, mem.k.hi * p.cmos.1),
            },
            memory_tag: mem.k.tag,
            cmos: p.cmos,
            restart: Restart::at(
                &t.restart,
                hz,
                corner,
                rf.cell("flavor")?,
                rf.cell("vdd_v")?,
                rf.num("stages")?,
            )?,
            stage: (stage[0].0, stage[1].0),
            stage_dlv: (stage[0].1, stage[1].1),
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

    /// One logic stage (SE) for one cycle at `eta`, clock loss included.
    pub fn stage_at(&self, eta: f64) -> Pair {
        let l = 1.0 - eta;
        (
            self.stage.0 + l * self.r.0 * self.stage_dlv.0,
            self.stage.1 + l * self.r.1 * self.stage_dlv.1,
        )
    }

    /// One access at the set's `memory` class ([`Prices::memory`]): a MEM
    /// access, an IMEM read or a ROM word read.
    pub fn memory_class(&self) -> Pair {
        self.memory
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

/// Which thread contexts a run holds every cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// All N contexts, every cycle (2LAL as simulated).
    All,
    /// Only the live contexts (`Events::live_contexts`): an idle context
    /// parked or stopped at no cost. The park and restart energy (#301's
    /// domain stop and restart) is excluded, so this is not a bound.
    Live,
    /// The rings of contexts whose state is released (no thread loaded,
    /// or its result taken by the host) stopped for each such idle
    /// interval at least the break-even long, each paying #301's stop and
    /// restart (the switches [I]) and stopped energy; shorter ones, and
    /// every idle context whose state is still needed, clocked. The stage
    /// latches and the live contexts are held every cycle
    /// ([`crate::stop`]).
    Stopped,
}

/// A run's energy at one η, by part (joules, low and high).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledger {
    /// The EX datapath passes.
    pub datapath: Pair,
    /// The core's held bits (contexts and stage latches).
    pub hold_core: Pair,
    /// The data banks' live words, held every cycle.
    pub hold_mem: Pair,
    /// The MEM accesses at the set's memory class, apart.
    pub memory: Pair,
    /// The ROM word reads (the read-only region, its place [I]) at the
    /// memory class (standing in [I] for a ROM read), apart: not in the core.
    pub rom_reads: Pair,
    /// The IMEM reads (IF) at the memory class (standing in [I] for an
    /// IMEM read), apart: not in the core.
    pub imem_reads: Pair,
    /// The IMEM words if they were held bits (IMEM is taken as an
    /// unclocked ROM), apart.
    pub imem_hold: Pair,
    /// ID's PC add (a separate adder, one pass per decode), apart: not
    /// priced in the core.
    pub pc_add: Pair,
    /// With [`Hold::Stopped`]: the contexts' bits as priced at the low and
    /// the high end (the break-even and the intervals stopped).
    pub stopped: Option<(Stopped, Stopped)>,
    /// The front end's lines (#410, [I]): in the restated core only.
    pub front: Lines,
}

fn scale(x: Pair, n: f64) -> Pair {
    (x.0 * n, x.1 * n)
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

impl Ledger {
    /// The ledger of `ev` holding `bits`, at `p` and `eta`, idle datapath
    /// stages priced by `gating` and contexts held by `hold`.
    pub fn of(
        ev: &Events,
        bits: &Bits,
        p: &Prices,
        eta: f64,
        gating: Gating,
        hold: Hold,
    ) -> Ledger {
        let passes = match gating {
            Gating::Clocked => ev.cycles * bits.lanes(),
            Gating::Ideal => ev.data_passes(),
        };
        let h = p.hold_at(eta);
        let cycles = ev.cycles as f64;
        let latches = scale(h, cycles * (bits.latches + bits.lane2) as f64);
        let stopped = match hold {
            Hold::Stopped => {
                let ctx = |h: f64| stop::contexts(ev, bits, &p.restart, h);
                Some((ctx(h.0), ctx(h.1)))
            }
            Hold::All | Hold::Live => None,
        };
        let hold_core = match (hold, stopped) {
            (Hold::Live, _) => add(latches, scale(h, (ev.live_contexts * bits.context) as f64)),
            (_, Some((lo, hi))) => add(latches, (lo.energy, hi.energy)),
            _ => scale(h, (ev.cycles * bits.core()) as f64),
        };
        let class = |n: u64| scale(p.memory_class(), n as f64);
        let mut front = Lines::of(ev, bits, p, eta, gating);
        if let Some((lo, hi)) = stopped {
            front.stoppable = front::stoppable(bits, p, eta, (lo.stops.cycles, hi.stops.cycles));
        }
        let contexts = (hold_core.0 - latches.0, hold_core.1 - latches.1);
        front.read_gates = front::read_gates(bits, p, contexts);
        Ledger {
            datapath: scale(p.pass_at(eta), passes as f64),
            hold_core,
            hold_mem: scale(h, cycles * bits.mem as f64),
            memory: class(ev.mem_accesses),
            rom_reads: class(ev.rom_reads),
            imem_reads: class(ev.fetches),
            imem_hold: scale(h, cycles * bits.imem as f64),
            pc_add: scale(p.pass_at(eta), ev.decodes as f64),
            stopped,
            front,
        }
    }

    /// The core: datapath and held bits ([SIM on I]). IF, ID and the
    /// control logic are not in it.
    pub fn core(&self) -> Pair {
        add(self.datapath, self.hold_core)
    }

    /// The restated core (#410): the core with the front end priced [I]
    /// (ID, the register file's ports, the control logic; with dual issue
    /// the second lane's in place of #404's proxy). IF is not in it.
    pub fn core_restated(&self) -> Pair {
        add(self.core(), self.front.added())
    }

    /// #413's core figure: the core with the second lane priced the first
    /// lane's way, its front end in place of #404's proxy
    /// ([`Lines::lane2_added`], the restated core's own line); the first
    /// lane's front end left out, as in the core. Single issue: the core.
    pub fn core_lane2(&self) -> Pair {
        add(self.core(), self.front.lane2_added())
    }

    /// Sensitivity [I]: the restated core with the front end's per-context
    /// share stopped with its released contexts ([`front::stoppable`]).
    pub fn core_context_share_stopped(&self) -> Pair {
        let s = self.front.stoppable;
        let r = self.core_restated();
        (r.0 - s.0, r.1 - s.1)
    }

    /// Sensitivity [I]: the restated core with the further read stages'
    /// gate load on the ring nodes, the upper side ([`front::read_gates`]).
    pub fn core_read_gates(&self) -> Pair {
        add(self.core_restated(), self.front.read_gates)
    }

    /// The energy per instruction of a full barrel (every slot issues, CPI
    /// 1): one cycle of the clocked core with every context held.
    pub fn full_barrel(bits: &Bits, p: &Prices, eta: f64) -> Pair {
        Ledger::full_barrel_per_slot(bits, p, eta, 1.0)
    }

    /// The energy per instruction of a full barrel whose slots issue
    /// `per_slot` instructions each (dual issue: up to 2): one cycle of the
    /// clocked core, every lane's datapath and every context held, over
    /// `per_slot`.
    pub fn full_barrel_per_slot(bits: &Bits, p: &Prices, eta: f64, per_slot: f64) -> Pair {
        let cycle = add(
            scale(p.pass_at(eta), bits.lanes() as f64),
            scale(p.hold_at(eta), bits.core() as f64),
        );
        scale(cycle, 1.0 / per_slot)
    }

    /// #413's full barrel per instruction: the clocked cycle with the
    /// second lane's front end in place of #404's proxy, over `per_slot`.
    pub fn full_barrel_lane2(bits: &Bits, p: &Prices, eta: f64, per_slot: f64) -> Pair {
        let one = Events {
            cycles: 1,
            ..Events::default()
        };
        let lane2 = Lines::of(&one, bits, p, eta, Gating::Clocked).lane2_added();
        let cycle = add(Ledger::full_barrel_per_slot(bits, p, eta, 1.0), lane2);
        scale(cycle, 1.0 / per_slot)
    }

    /// The restated full barrel's energy per instruction: the clocked
    /// cycle with its front end over `per_slot`, and `reads` operand reads
    /// and uncomputes per instruction (the run's).
    pub fn full_barrel_restated(
        bits: &Bits,
        p: &Prices,
        eta: f64,
        per_slot: f64,
        reads: f64,
    ) -> Pair {
        let cycle = add(
            Ledger::full_barrel_per_slot(bits, p, eta, 1.0),
            Lines::cycle(bits, p, eta),
        );
        add(
            scale(cycle, 1.0 / per_slot),
            scale(p.stage_at(eta), reads * READ_SE as f64),
        )
    }

    /// Sensitivity [I]: the restated full barrel with the further read
    /// stages' gate load on every context's ring nodes, the upper side.
    pub fn full_barrel_read_gates(
        bits: &Bits,
        p: &Prices,
        eta: f64,
        per_slot: f64,
        reads: f64,
    ) -> Pair {
        let contexts = scale(p.hold_at(eta), (bits.contexts * bits.context) as f64);
        add(
            Ledger::full_barrel_restated(bits, p, eta, per_slot, reads),
            scale(front::read_gates(bits, p, contexts), 1.0 / per_slot),
        )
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
        Baseline::in_table(&t.baseline, name)
    }

    /// Workload `name`'s row of `table`, a table `recant-baseline
    /// energy-tsv` wrote.
    pub fn in_table(table: &Table, name: &str) -> Result<Baseline, String> {
        let r = table.one(&[("workload", name)])?;
        Ok(Baseline {
            energy: r.num("energy_nj")? * 1e-9,
            cycles: r.num("cycles")?,
            retired: r.num("retired")?,
            hz: table.named_num("clock_hz")?,
        })
    }

    /// Baseline A's table-driven crc32, `crc32_table` (#341), from its own
    /// table ([`recant_energy::BASELINE_A_CRC32_TABLE_TSV`]).
    pub fn crc32_table() -> Result<Baseline, String> {
        let t = Table::parse(recant_energy::BASELINE_A_CRC32_TABLE_TSV, "workload")?;
        Baseline::in_table(&t, "crc32_table")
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
