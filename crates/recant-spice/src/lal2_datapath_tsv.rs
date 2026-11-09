//! The measured summary of the 2LAL datapath runs of issue #20 (the prefix
//! bit-slice, [`crate::lal2_prefix_report`], and the register-file row,
//! [`crate::lal2_rf_report`]) as one tab-separated table, the input of the
//! stage-2 energy parameters (issue #23, `recant-calibrate` in
//! crates/recant-energy). `recant-s2lal --datapath-tsv OUT.tsv CACHE.tsv`
//! writes it from the run cache alone (nothing is simulated).
//!
//! One row per run. `unit` is `prefix` (one bit of the slice per operation)
//! or `rf` (one held bit per cycle). Energies are joules:
//! - `own_j`: prefix: the slice's own energy per operation and bit
//!   ([`crate::lal2_prefix_report::Run::per_op`]); rf: the hold energy per
//!   bit per cycle ([`crate::lal2_rf::Ops::hold_bit`]).
//! - `copies_j`: prefix: the [`COPY_STAGES_PER_BIT`] copy stages per bit,
//!   each at the copy stage's energy; rf: 0.
//! - `clocks_delivered_j`: the energy the clock sources delivered, per
//!   operation and bit (prefix, the slice's stages only, no copy stages) or
//!   per held bit per cycle (rf).
//! - `stages`: the slice's measured stages per bit (prefix) or the ring
//!   stages per held bit (rf).

use crate::lal2_prefix::{COPY_STAGES_PER_BIT, NAMES};
use crate::lal2_prefix_report::Run as PrefixRun;
use crate::lal2_rf::{BITS, Ops};
use crate::lal2_rf_report::{Run as RfRun, WIRE};
use crate::lal2_ring::STAGES as RING_STAGES;
use crate::lal2_wire::Quantile;
use crate::vdd_flavor::Cond;

/// The column names, in order.
pub const COLUMNS: [&str; 12] = [
    "unit",
    "clock_hz",
    "flavor",
    "vdd_v",
    "wire",
    "corner",
    "temp_c",
    "own_j",
    "copies_j",
    "clocks_delivered_j",
    "stages",
    "copy_stages",
];

struct Row<'a> {
    unit: &'a str,
    hz: f64,
    flavor: &'a str,
    vdd: f64,
    wire: Quantile,
    cond: Cond,
    own: f64,
    copies: f64,
    delivered: f64,
    stages: usize,
    copy_stages: usize,
}

fn line(r: &Row) -> String {
    format!(
        "{}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{:e}\t{:e}\t{:e}\t{}\t{}\n",
        r.unit,
        r.hz,
        r.flavor,
        r.vdd,
        r.wire.name(),
        r.cond.corner,
        r.cond.temp,
        r.own,
        r.copies,
        r.delivered,
        r.stages,
        r.copy_stages
    )
}

/// The table of `prefix` and `rf` runs, with its header comment naming
/// `cache` (the run cache it was read from).
pub fn table(prefix: &[PrefixRun], rf: &[RfRun], cache: &str, decks: &str) -> String {
    let mut s = format!(
        "# 2LAL datapath runs of issue #20 (PR #294): the measured record of real ngspice runs (the ASAP7 tools of scripts/spice/setup.sh), the source of its facts in the repo.\n\
         # Recorded by `recant-s2lal --datapath-tsv OUT.tsv CACHE.tsv` from the run cache {cache}, which is not committed (the cache keys carry the deck hash): no committed input reproduces this file, so it is not a generated file (PLAYBOOK §4).\n\
         # To measure again: `recant-s2lal --datapath OUT.md CACHE.tsv` from an empty CACHE.tsv, then the command above; review the diff. Columns: crates/recant-spice/src/lal2_datapath_tsv.rs. scripts/generate/all.sh reads this file.\n\
         # The decks' fingerprints, LABEL=HASH as each run's cache key carries them (crates/recant-spice/src/lal2_deck_record.rs): the writer reads each row by such a key, so a record that it writes holds the measured runs' hashes; a test recomputes them, so a deck change marks this table a stale measurement.\n\
         {decks}{}\n",
        COLUMNS.join("\t")
    );
    for r in prefix {
        let cycles = r.o.cycles as f64;
        s += &line(&Row {
            unit: "prefix",
            hz: r.pick.hz,
            flavor: r.pick.flavor.lib(),
            vdd: r.pick.vdd,
            wire: r.q,
            cond: r.cond,
            own: r.per_op(),
            copies: COPY_STAGES_PER_BIT as f64 * r.copy(),
            delivered: r.o.clocks.delivered / cycles,
            stages: NAMES.len(),
            copy_stages: COPY_STAGES_PER_BIT,
        });
    }
    for r in rf {
        let cycles = r.o.cycles as f64;
        s += &line(&Row {
            unit: "rf",
            hz: r.pick.hz,
            flavor: r.pick.flavor.lib(),
            vdd: r.pick.vdd,
            wire: WIRE,
            cond: r.cond,
            own: Ops::of(&r.o).hold_bit,
            copies: 0.0,
            delivered: r.o.clocks.delivered / cycles / BITS as f64,
            stages: RING_STAGES,
            copy_stages: 0,
        });
    }
    s
}
