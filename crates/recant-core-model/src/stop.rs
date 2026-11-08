//! Stopping idle barrel contexts (#363) with the 2LAL domain stop and
//! restart of #301 ([`crate::energy::Hold::Stopped`]).
//!
//! **What a context is, in the ledger.** Everything an idle context costs
//! is its held bits: the model gives a context no stage of its own (IF,
//! ID, EX, MEM, WB and their latches are shared by the N contexts), and
//! each held bit is priced as one 8-stage 2LAL ring (the #20 register-file
//! row, `stages` 8, whose cells are #274's ring).
//!
//! - **With its state kept**, an idle context's bits are rings that keep
//!   running (#274 and #301's working decision), at the price they have
//!   clocked, and nothing of its own is left to stop: the row is the
//!   clocked row ([`crate::energy::Hold::All`]). Its slot in the shared
//!   stages is a bubble of one cycle (N − 1 with one live thread), shorter
//!   than every break-even #301 measured, so those stay clocked too.
//! - **With its state not needed** (a context with no thread loaded, or
//!   whose thread stopped and whose result the host has read: every idle
//!   interval of crc32 as run, whose host reads each byte's result and
//!   loads the next byte's start), its rings stop. This is the row.
//!
//! **Mapping [I].** One held bit is one ring of 8 latch-pair stages, one
//! per phase; #301's domain is 8 latch-pair stages on all 8 phases (two
//! chains of 4). The row takes one ring as one #301 domain: its stopped
//! energy per cycle, its restart energy and its enable switches' gate
//! energy per stop [I] (sized to the device terminals on its rails, so they
//! scale with the stages switched). The stage counts are checked equal
//! ([`Restart::at`]). The ring's rewrite at the restart is the host's load
//! of the next start, which the model does not price, clocked or stopped.
//!
//! **The charge.** Each idle interval a context stops for pays, per bit,
//! one stop and restart ([`Restart::charge`]: the own stages' restart and
//! the switches [I]) and #301's stopped energy per cycle; it saves the
//! held bit's price per cycle (its own energy and its clock loss: a domain
//! stopped at the low level does not load the bank). An interval shorter
//! than the break-even ([`breakeven`]: the charge over that saving) stays
//! clocked.
//!
//! **Left out:** the switches' series resistance (a loss in every clocked
//! cycle), their leakage while stopped and the control that sequences
//! them (#301's limits); the bank's detuning when a load leaves it; the
//! helper generator and the master bank's load step (ideal in #301); and
//! #301's domain is a buffer chain, not a ring with its write port.

use recant_energy::measured::Table;

use crate::events::{Bits, Events};

/// #301's 2LAL domain stop and restart at one pick, TT 25 °C, joules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Restart {
    /// The domain's stages.
    pub stages: u64,
    /// Its energy per cycle, clocked (no bank loss) [SIM].
    pub clocked: f64,
    /// Its energy per cycle, stopped [SIM].
    pub stopped: f64,
    /// Its own stages' restart, above an ideal stop and start [SIM].
    pub restart: f64,
    /// The enable switches' gate energy per stop [I].
    pub switches: f64,
}

impl Restart {
    /// The figures at clock `hz` from the committed table `t`
    /// (`recant_energy::RESTART_TSV`), checked to be a domain of `stages`
    /// stages (one held bit's ring).
    pub fn at(t: &Table, hz: f64, stages: f64) -> Result<Restart, String> {
        let r = t.one(&[
            ("clock_hz", &format!("{hz}")),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])?;
        if r.num("stages")? != stages {
            return Err(format!(
                "#301's domain has {} stages, a held bit's ring {stages}",
                r.num("stages")?
            ));
        }
        Ok(Restart {
            stages: stages as u64,
            clocked: r.num("clocked_j")?,
            stopped: r.num("stopped_j")?,
            restart: r.num("restart_j")?,
            switches: r.num("switches_j")?,
        })
    }

    /// One stop and restart of one domain: its own stages' restart and the
    /// enable switches [I].
    pub fn charge(&self) -> f64 {
        self.restart + self.switches
    }

    /// #301's own break-even idle length (cycles): the charge over the
    /// domain's clocked less stopped energy, with no bank loss.
    pub fn breakeven_own(&self) -> f64 {
        self.charge() / (self.clocked - self.stopped)
    }
}

/// One held bit's break-even idle length (cycles) when a held bit costs
/// `hold` per cycle: the charge over the saving per idle cycle.
pub fn breakeven(r: &Restart, hold: f64) -> f64 {
    r.charge() / (hold - r.stopped)
}

/// The idle intervals the contexts stop for and the cycles they cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stops {
    /// Intervals stopped (one stop and restart each).
    pub stops: u64,
    /// Context-cycles stopped.
    pub cycles: u64,
}

impl Stops {
    /// The idle intervals of `ev` no shorter than `breakeven` cycles.
    pub fn of(ev: &Events, breakeven: f64) -> Stops {
        let long = ev.idle_intervals().filter(|n| *n as f64 >= breakeven);
        long.fold(Stops::default(), |s, n| Stops {
            stops: s.stops + 1,
            cycles: s.cycles + n,
        })
    }
}

/// The N contexts' bits over the run `ev` (joules) with idle contexts
/// stopped, a held bit costing `hold` per cycle.
pub fn contexts(ev: &Events, bits: &Bits, r: &Restart, hold: f64) -> f64 {
    let s = Stops::of(ev, breakeven(r, hold));
    let clocked = (ev.cycles * bits.contexts - s.cycles) as f64;
    let stopped = s.cycles as f64 * r.stopped + s.stops as f64 * r.charge();
    bits.context as f64 * (clocked * hold + stopped)
}
