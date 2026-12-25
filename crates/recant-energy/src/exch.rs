//! The `memory` class of a stage-2 set from the measured EXCH-RAM (issue
//! #996): at a pick with #740's hierarchical bank slices
//! (`data/lal2_exch_hier.tsv`, PR #745), one memory step is priced as one
//! 32-bit word EXCH of [`BANK`]'s slice; at any other pick the set keeps
//! the [I] class of `params/assumed.params`. The 1 MHz pick has none: #730's
//! one 1 MHz point that holds (PR #735) is a flat 31-word column with no
//! global lines, priced with the 10 MHz bank's η and r.
//!
//! **The step.** W = 32 bits:
//!
//! ```text
//! E_word = W·E_exch + E_dec           (own and delivered each)
//! price  = own + (1 − η)·r·delivered
//! K      = price / E_CMOS             (the cmos base: a fixed energy per step)
//! ```
//!
//! - E_exch: the slice's mean EXCH above hold per bit (the global drivers
//!   and lines, every sub-column's local stages, the rings). [SIM]
//! - E_dec: the local 3→8 decoder with its level-4 copies and the upper
//!   3→8 decoder over the access's 2 cycles, each #419's `dec5_31` per
//!   stage times its stages. [SIM on I]
//! - η and r: the set's own, from the #18 bank (`bank-20pF`). [SIM on I]
//! - The ends: the low end takes the median wire, the set's highest η and
//!   low r over the highest E_CMOS; the high end the p90 wire, the set's
//!   lowest η and high r over the lowest E_CMOS. On the cmos base the
//!   class does not follow η, so its range spans every η point.
//! - An MXOR reads only and costs less than an EXCH: priced as an EXCH, an
//!   upper bound.
//! - Not in the price: [`ASSUMPTIONS`]; the bank's standing hold
//!   ([`Word::hold`], the set's `omitted` line).

use crate::WORD_BITS;
use crate::measured::{Row, Table};

/// The bank slice of a memory step, median and p90 wire: 4 sub-columns of
/// 8 rows (32 words), 4-fin local and 8-fin global drivers, global lines
/// on M8, the cheapest slice of #740 that holds on both wires.
pub const BANK: [&str; 2] = ["S4xN8/median/l4g8/M8", "S4xN8/p90/l4g8/M8"];

/// The [I] inputs of a measured memory step: name and source.
pub const ASSUMPTIONS: [(&str, &str); 3] = [
    (
        "exch-bank-slice",
        "one memory step priced as one 32-bit word EXCH of the #740 S4xN8 M8 bank slice (32 words, PR #745): a larger memory is several such slices, its bank select and the routing between slices not measured",
    ),
    (
        "exch-ideal-periphery",
        "the EXCH-RAM decks' ideal sources: the decoded selects' and write enables' drive across a word's 32 slices, the write switches' controls, the periphery's data and the address generation, not counted",
    ),
    (
        "exch-wire-pitch",
        "the global bit lines S·N row pitches long, without each sub-column's local periphery (about 20% more length)",
    ),
];

/// A low–high pair.
type Pair = (f64, f64);

/// The measured memory step at one pick (joules).
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// E_exch per bit, median and p90 wire: (own, delivered).
    pub exch: [Pair; 2],
    /// E_dec per access, median and p90 wire: (own, delivered).
    pub dec: [Pair; 2],
    /// The price of one step, low and high end.
    pub price: Pair,
    /// A held bit with its bank share per cycle, priced at the same ends.
    pub hold: Pair,
}

fn pair(r: &Row, cols: (&str, &str)) -> Result<Pair, String> {
    Ok((r.num(cols.0)?, r.num(cols.1)?))
}

/// The memory step at pick `hz` from `t` (`data/lal2_exch_hier.tsv`) at
/// the set's η ends and r; `None` when the pick has no bank slice.
pub fn word(t: &Table, hz: f64, eta: Pair, r: Pair) -> Result<Option<Word>, String> {
    let h = format!("{hz}");
    if !t.any_match(&[("clock_hz", &h)])? {
        return Ok(None);
    }
    let row = |point: &str| t.one(&[("point", point), ("clock_hz", &h)]);
    let ends = [row(BANK[0])?, row(BANK[1])?];
    let get = |cols: (&str, &str)| -> Result<[Pair; 2], String> {
        Ok([pair(&ends[0], cols)?, pair(&ends[1], cols)?])
    };
    let exch = get(("exch_own_j", "exch_dlv_j"))?;
    let dec = get(("decoders_own_j", "decoders_dlv_j"))?;
    let hold = get(("hold_own_j", "hold_dlv_j"))?;
    let w = WORD_BITS as f64;
    let price = |e: Pair, eta: f64, r: f64| e.0 + (1.0 - eta) * r * e.1;
    let at = |i: usize| (w * exch[i].0 + dec[i].0, w * exch[i].1 + dec[i].1);
    Ok(Some(Word {
        exch,
        dec,
        price: (price(at(0), eta.1, r.0), price(at(1), eta.0, r.1)),
        hold: (price(hold[0], eta.1, r.0), price(hold[1], eta.0, r.1)),
    }))
}

/// The `class memory` line of `w` over E_CMOS `cmos` (J per instruction),
/// at the set's η ends and r, at `mhz`; [SIM on I] in a set at TT 25 °C
/// (`typical`), else [I] as the TT value with no run at the set's corner.
pub fn class_line(w: &Word, cmos: Pair, eta: Pair, r: Pair, mhz: f64, typical: bool) -> String {
    let aj = |e: Pair| format!("{:.1}/{:.1} aJ", e.0 * 1e18, e.1 * 1e18);
    let fj = |e: Pair| format!("{:.2}/{:.2} fJ", e.0 * 1e15, e.1 * 1e15);
    let tag = match typical {
        true => "[SIM on I]  ",
        false => "[I]  TT value, no run at this corner: ",
    };
    format!(
        "class memory  step cmos {:.4e}..{:.4e}  {tag}one memory step (an EXCH; an MXOR priced as one, an upper bound) \
         as one 32-bit word EXCH of the #740 bank slice {} (32 words; PR #745, crates/recant-energy/data/lal2_exch_hier.tsv) \
         at {mhz} MHz, TT 25 °C: W {WORD_BITS} x E_exch {} (median wire) .. {} (p90) per bit + the decoders {} .. {} \
         (own/delivered; the local 3→8 with its level-4 copies and the upper 3→8 over 2 cycles, each #419's dec5_31 per stage), \
         priced own + (1 - eta)·r·delivered = {:.3}..{:.3} pJ (median at eta {} and r {:.3} .. p90 at eta {} and r {:.3}: \
         the cmos base does not follow eta, so the range spans every eta point); over the same E_CMOS (the low end divides \
         by the high E_CMOS); replaces the [I] bound 1.14..1.29 of params/assumed.params; not in it: the bank's standing hold \
         (omitted) and the assume lines exch-bank-slice, exch-ideal-periphery and exch-wire-pitch",
        w.price.0 / cmos.1,
        w.price.1 / cmos.0,
        BANK[0].replace("/median", ""),
        aj(w.exch[0]),
        aj(w.exch[1]),
        fj(w.dec[0]),
        fj(w.dec[1]),
        w.price.0 * 1e12,
        w.price.1 * 1e12,
        eta.1,
        r.0,
        eta.0,
        r.1,
    )
}
