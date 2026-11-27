//! The report of the hierarchical EXCH-RAM bank runs
//! ([`crate::lal2_exch_hier_run`], issue #740): one markdown row per
//! point, and the full-hierarchy 32-bit word EXCH.
//!
//! **A word's EXCH [I]** is 32 bank slices' EXCH (the measured slice's
//! mean EXCH above hold, times 32: global drivers and lines, the selected
//! and unselected sub-columns' local stages, and the rings) and two
//! decoders over the access's 2 cycles, each priced as #419's measured
//! `dec5_31` per stage times its stages ([`crate::lal2_exch_report::per_stage`]):
//! - the local row decoder: #736's 3→8 ([`rep::DEC3_8`]), plus one more
//!   copy stage per line (the level-4 select copies that the local read
//!   copy `rbr` reads);
//! - the upper-level sub-column select decoder ([`upper`]): 3→8 for 8
//!   sub-columns, 4→16 for 16, and 3→8 for 4 (no 2-bit decoder is built
//!   in #419's structure; conservative).
//!
//! **Ideal boundary (not in the price).** The drive of the decoded lines
//! across the 32 slices of a word (the word line of each row's 4 select
//! levels, the sub-column selects and write enables), the rows' write
//! switch controls and the periphery's data are ideal sources, as in #730.
//! The clock loss uses the #18 bank's η and r ([`rep::ETAS`],
//! [`rep::R_CT`]): **UNCALIBRATED, gate open** for this bank.

use crate::lal2_decoder::Spec;
use crate::lal2_exch_hier_run::{Figures, GROUPS, Point};
use crate::lal2_exch_report::{self as rep, DECODE_CYCLES, ETAS, R_CT, price};
use crate::lal2_front_report::E;
use crate::lal2_wire::Quantile;
use crate::tank_schema::WORD_BITS;

/// #736's single-sub-column word EXCH at `ETAS[1]` (low r, high r), pJ:
/// N8 with 4-fin drivers, median and p90 wires (the pins of
/// `tests/spice/lal2_exch.rs`).
pub const SINGLE: [(Quantile, [f64; 2]); 2] = [
    (Quantile::Median, [0.066, 0.068]),
    (Quantile::P90, [0.081, 0.084]),
];

/// #736's single-sub-column word EXCH at `ETAS[1]` (low r, high r) with
/// this bank's accounting ([`crate::lal2_exch_hier_run::access`]: the
/// hold reference from cycles no uncompute reaches): 32 columns' mean
/// EXCH of the run `r` of `p` (#736's N8 point) and its 3→8 decoder over
/// 2 cycles.
pub fn single(
    p: &crate::lal2_exch_run::Point,
    chain: &crate::lal2_chain::Chain,
    r: &crate::lal2_front_jobs::Run,
) -> Result<[f64; 2], String> {
    let [exch, _] = crate::lal2_exch_hier_run::access(chain, r);
    let d = rep::decoder(p)?.ok_or("no decoder")?;
    let e = exch.times(WORD_BITS as f64) + d.times(DECODE_CYCLES);
    Ok([0, 1].map(|i| price(e, ETAS[1], R_CT[i])))
}

/// The upper-level sub-column select decoder of `subs` sub-columns.
pub fn upper(subs: usize) -> Spec {
    if subs > 8 { rep::DEC4_16 } else { rep::DEC3_8 }
}

/// The decoders' stages: the local row decoder with its extra copies, and
/// the upper-level decoder.
pub fn decoder_stages(p: &Point) -> [usize; 2] {
    let local = rep::stages(&rep::DEC3_8) + p.bank.rows;
    [local, rep::stages(&upper(p.bank.subs))]
}

/// The decoders' energy per cycle at `p`: `[local, upper]`.
pub fn decoders(p: &Point) -> Result<[E; 2], String> {
    if p.bank.rows != 8 {
        return Err(format!("no local decoder for {} rows", p.bank.rows));
    }
    let one = rep::per_stage(&p.pick(), p.q)?;
    Ok(decoder_stages(p).map(|n| one.times(n as f64)))
}

/// A word's EXCH at `p` from `f`: the energies (32 slices, the local and
/// the upper decoder over 2 cycles), and the price's range over
/// [`ETAS`] and [`R_CT`] (lowest; `ETAS[1]` with low r; `ETAS[1]` with
/// high r; highest).
pub fn word(p: &Point, f: &Figures) -> Result<([E; 3], [f64; 4]), String> {
    let slices = f.exch_mean().times(WORD_BITS as f64);
    let [l, u] = decoders(p)?.map(|d| d.times(DECODE_CYCLES));
    let e = slices + l + u;
    Ok((
        [slices, l, u],
        [
            price(e, ETAS[2], R_CT[0]),
            price(e, ETAS[1], R_CT[0]),
            price(e, ETAS[1], R_CT[1]),
            price(e, ETAS[0], R_CT[1]),
        ],
    ))
}

fn aj(x: f64) -> String {
    format!("{:.1}", x * 1e18)
}

fn e_aj(e: E) -> String {
    format!("{} / {}", aj(e.own), aj(e.dlv))
}

/// The markdown table of `runs` (each point with its figures, or the
/// reason its run did not finish).
pub fn markdown(runs: &[(Point, Result<Figures, String>)]) -> String {
    let mut s = String::from(
        "| point | words | functional | worst used (accessed / local victims / remote victims / ideal ports / selected local lines / unselected local lines / global lines) | grbl read track, mV | EXCH own / dlv, aJ | MXOR own / dlv, aJ | bank lines idle (global part) own / dlv, aJ/cycle | ring hold own / dlv, aJ/bit-cycle | hold with bank share, aJ/bit-cycle | ideal sources EXCH / MXOR, aJ |\n|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (p, r) in runs {
        let Ok(f) = r else {
            let why = r
                .as_ref()
                .err()
                .map_or("", |e| e.lines().next().unwrap_or(""));
            s += &format!(
                "| {} | {} | **did not finish**: {} |||||||||\n",
                p.label(),
                p.bank.words(),
                why.replace('|', "/")
            );
            continue;
        };
        let used: Vec<String> = f.margins.iter().map(|m| format!("{:.2}", m.used)).collect();
        s += &format!(
            "| {} | {} | {} | {} | {:.1} | {} | {} | {} ({}) | {} | {} | {} / {} |\n",
            p.label(),
            p.bank.words(),
            if f.functional { "yes" } else { "**no**" },
            used.join(" / "),
            f.read_track * 1e3,
            e_aj(f.exch_mean()),
            e_aj(f.mxor_mean()),
            e_aj(f.idle),
            e_aj(f.global),
            e_aj(f.ring),
            e_aj(f.hold_bit(&p.bank)),
            aj(f.ideal[0]),
            aj(f.ideal[1]),
        );
    }
    s += &format!(
        "\nGroups of `worst used`: {}.\nNegative ideal-source values are coupling back into the ideal sources; they are in no headline figure.\n",
        GROUPS.join(", ")
    );
    s
}

/// The per-case lines, the word EXCH against the single sub-column, and
/// the post-#737 `M` of each functional point.
/// `singles`: #736's single sub-column per wire with this accounting
/// ([`single`]), where its run was read.
pub fn details(
    runs: &[(Point, Result<Figures, String>)],
    singles: &[(Quantile, [f64; 2])],
) -> Result<String, String> {
    let mut s = format!(
        "UNCALIBRATED (gate open): η {}..{} ({}) and r {}..{} of the #18 bank.\n",
        ETAS[0], ETAS[2], ETAS[1], R_CT[0], R_CT[1]
    );
    for (p, r) in runs {
        let Ok(f) = r else { continue };
        let m = f.margins;
        s += &format!(
            "- {}: mean of the 4 EXCHes (0→1, 1→0, 0→0, 1→1) {} aJ; mean MXOR {} aJ; tracks (mV) accessed {:.1}, local victims {:.1}, remote victims {:.1}, selected local lines {:.1}, unselected local lines {:.1}, global lines {:.1}; rule (mV) worst {:.1}\n",
            p.label(),
            e_aj(f.exch),
            e_aj(f.mxor),
            m[0].track * 1e3,
            m[1].track * 1e3,
            m[2].track * 1e3,
            m[4].track * 1e3,
            m[5].track * 1e3,
            m[6].track * 1e3,
            m.iter().map(|y| y.rule).fold(0.0, f64::max) * 1e3,
        );
        let ([sl, l, u], [lo, mid_lo, mid_hi, hi]) = word(p, f)?;
        let single = SINGLE.iter().find(|y| y.0 == p.q).map_or([0.0; 2], |y| y.1);
        s += &format!(
            "  - full-hierarchy word EXCH: slices {:.2} / {:.2} fJ, local decoder {:.2} / {:.2} fJ, upper decoder {:.2} / {:.2} fJ (own / dlv); price {:.3}..{:.3} pJ ({:.3}..{:.3} at η {}), {:.2}..{:.2}× #736's single sub-column {:.3}..{:.3} pJ\n",
            sl.own * 1e15,
            sl.dlv * 1e15,
            l.own * 1e15,
            l.dlv * 1e15,
            u.own * 1e15,
            u.dlv * 1e15,
            lo * 1e12,
            hi * 1e12,
            mid_lo * 1e12,
            mid_hi * 1e12,
            ETAS[1],
            mid_lo * 1e12 / single[0],
            mid_hi * 1e12 / single[1],
            single[0],
            single[1],
        );
        if let Some((_, w)) = singles.iter().find(|y| y.0 == p.q) {
            s += &format!(
                "  - #736's single sub-column with this accounting: {:.3}..{:.3} pJ; the hierarchy adds {:.2}..{:.2}×\n",
                w[0] * 1e12,
                w[1] * 1e12,
                mid_lo / w[0],
                mid_hi / w[1]
            );
        }
        if f.functional {
            let hold = [0, 1].map(|i| price(f.hold_bit(&p.bank), ETAS[1], R_CT[i]));
            s += &format!(
                "  - held bit with bank share at η {}: {:.1}..{:.1} aJ per cycle\n",
                ETAS[1],
                hold[0] * 1e18,
                hold[1] * 1e18
            );
            let sub = crate::lal2_exch_hier_m::SubColumn::of(p, f)?;
            s += &crate::lal2_exch_hier_m::lines(&sub, [mid_lo, mid_hi], hold)?;
        }
        for (unit, used, c, v) in &f.worst {
            s += &format!(
                "  - past tolerance: `{unit}` used {used:.2}, worst in cycle {c} ({:.1} mV)\n",
                v * 1e3
            );
        }
    }
    Ok(s)
}
