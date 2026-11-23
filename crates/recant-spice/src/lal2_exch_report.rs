//! The report of the EXCH-RAM column runs ([`crate::lal2_exch_run`],
//! issue #730): one markdown row per point, and a 32-bit word's EXCH
//! against the `[I]` memory class.
//!
//! **A word's EXCH [I]** is 32 columns' EXCH (the measured column's mean
//! EXCH above hold, times 32) and the local row decoder over the access's
//! 2 cycles: #419's measured `dec5_31` (`lal2_front.tsv`, the same pick
//! and wire) for 31 rows; for 8, 16 and 64 rows a 3→8, 4→16 or 6→64
//! decoder of the same structure ([`DEC3_8`], [`DEC4_16`], [`DEC6_64`],
//! #736), priced as `dec5_31` per stage times its stages (logic and
//! copies; conservative for `DEC3_8` and `DEC4_16`, whose fan-out is 1
//! against `dec5_31`'s 5); none for 155 rows (no decoder is built for
//! it). This prices one local sub-column only: the word line's drive of
//! 32 arms (selects are ideal here), global bit lines or sub-column
//! muxing, and upper-level sub-column select/decode for multi-sub-column
//! banks are not in it.
//!
//! **The clock loss** of each part is `(1 − η)·r·delivered` with the #18
//! bank's `r` (C_T·V² per delivered, [`R_CT`]) and η ([`ETAS`]).

use recant_energy::measured::Table;

use crate::lal2_decoder::{self as dec, Spec};
use crate::lal2_exch_run::{Figures, GROUPS, Point};
use crate::lal2_front_report::E;

/// The η range of the #18 bank at 10 MHz (main runs) and the
/// `stage2-10MHz` value (0.9836 since #743; 0.9837 in #730/#736/#740).
pub const ETAS: [f64; 3] = [0.9768, 0.9836, 0.9884];

/// The #18 bank's C_T·V² per delivered energy (bank-20pF), low and high
/// (`stage2_10mhz.params`: 3.450..3.731 since #743; 3.457..3.731 before).
pub const R_CT: [f64; 2] = [3.450, 3.731];

/// The `[I]` memory class per memory instruction, joules: 1.14 × the
/// lowest and 1.29 × the highest E_CMOS of Baseline A (15.14 and 39.20
/// pJ, `stage2_10mhz.params`).
pub const MEMORY_CLASS: [f64; 2] = [1.14 * 15.14e-12, 1.29 * 39.20e-12];

/// Bits per word.
pub const WORD_BITS: usize = 32;

/// Cycles the decoder holds a line per EXCH.
pub const DECODE_CYCLES: f64 = 2.0;

/// A 3→8 row decoder of #419's structure (one 3-bit half; not run:
/// priced per stage, #736).
pub const DEC3_8: Spec = Spec {
    unit: "dec3_8",
    bits: 3,
    first: 0,
    lines: 8,
    fanout: 1,
    se: 0,
    part: 8,
};

/// A 4→16 row decoder of #419's structure (not run: priced per stage,
/// #736).
pub const DEC4_16: Spec = Spec {
    unit: "dec4_16",
    bits: 4,
    first: 0,
    lines: 16,
    fanout: 1,
    se: 0,
    part: 16,
};

/// A 6→64 row decoder of #419's structure (not run: priced per stage).
pub const DEC6_64: Spec = Spec {
    unit: "dec6_64",
    bits: 6,
    first: 0,
    lines: 64,
    fanout: 1,
    se: 0,
    part: 16,
};

/// A decoder's stages: logic and copies.
pub fn stages(s: &Spec) -> usize {
    s.logic_stages() + s.net().copy_stages()
}

/// The row decoder's energy per cycle at `p` (own: logic and copies),
/// joules; none for a height with no decoder.
pub fn decoder(p: &Point) -> Result<Option<E>, String> {
    let spec = match p.col.rows {
        8 => DEC3_8,
        16 => DEC4_16,
        31 => dec::INDEX,
        64 => DEC6_64,
        _ => return Ok(None),
    };
    per_stage(&p.pick, p.q).map(|e| Some(e.times(stages(&spec) as f64)))
}

/// One decoder stage's energy per cycle at `pick` with wire `q`: #419's
/// measured `dec5_31` (own: logic and copies; `lal2_front.tsv`) over its
/// stages.
pub fn per_stage(
    pick: &crate::lal2_prefix::Pick,
    q: crate::lal2_wire::Quantile,
) -> Result<E, String> {
    let t = Table::parse(recant_energy::FRONT_TSV, "unit")?;
    let row = t.one(&[
        ("unit", dec::INDEX.unit),
        ("clock_hz", &format!("{}", pick.hz)),
        ("flavor", pick.flavor.lib()),
        ("vdd_v", &format!("{:.2}", pick.vdd)),
        ("wire", q.name()),
        ("corner", "TT"),
        ("temp_c", "25"),
    ])?;
    let own = row.num("own_j")? + row.num("copies_j")?;
    let dlv = row.num("clocks_delivered_j")?;
    Ok(E { own, dlv }.times(1.0 / stages(&dec::INDEX) as f64))
}

/// A price at η and r: `own + (1 − η)·r·delivered`.
pub fn price(e: E, eta: f64, r: f64) -> f64 {
    e.own + (1.0 - eta) * r * e.dlv
}

/// A word's EXCH at `p` from `f`: the energies, and the price's range
/// over [`ETAS`] and [`R_CT`] (lowest, at `stage2-10MHz`'s η with the
/// low r, highest).
pub fn word(p: &Point, f: &Figures) -> Result<(E, [f64; 3]), String> {
    let cols = f.exch_mean().times(WORD_BITS as f64);
    let d = decoder(p)?.map_or(E::default(), |d| d.times(DECODE_CYCLES));
    let e = cols + d;
    let lo = price(e, ETAS[2], R_CT[0]);
    let mid = price(e, ETAS[1], R_CT[0]);
    let hi = price(e, ETAS[0], R_CT[1]);
    Ok((e, [lo, mid, hi]))
}

fn aj(x: f64) -> String {
    format!("{:.1}", x * 1e18)
}

fn e_aj(e: E) -> String {
    format!("{} / {}", aj(e.own), aj(e.dlv))
}

/// The markdown report of `runs` (each point with its figures, or the
/// reason its run did not finish).
pub fn markdown(runs: &[(Point, Result<Figures, String>)]) -> String {
    let mut s = String::from(
        "| point | real rings | functional | worst used (accessed / victims / ideal ports / rbl / wbi / wbo) | read track, mV | EXCH own / dlv, aJ | MXOR own / dlv, aJ | idle column own / dlv, aJ/cycle | ring hold own / dlv, aJ/bit-cycle | hold with column share, aJ/bit-cycle | ideal sources EXCH / MXOR, aJ |\n|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (p, r) in runs {
        match r {
            Ok(f) => {
                let used: Vec<String> =
                    f.margins.iter().map(|m| format!("{:.2}", m.used)).collect();
                s += &format!(
                    "| {} | {} | {} | {} | {:.1} | {} | {} | {} | {} | {} | {} / {} |\n",
                    p.label(),
                    p.col.real,
                    if f.functional { "yes" } else { "**no**" },
                    used.join(" / "),
                    f.read_track * 1e3,
                    e_aj(f.exch_mean()),
                    e_aj(f.mxor_mean()),
                    e_aj(f.idle),
                    e_aj(f.ring),
                    e_aj(f.hold_bit(p.col.rows)),
                    aj(f.ideal[0]),
                    aj(f.ideal[1]),
                );
            }
            Err(e) => {
                let why = e.lines().next().unwrap_or("").replace('|', "/");
                s += &format!(
                    "| {} | {} | **did not finish**: {why} |||||||||\n",
                    p.label(),
                    p.col.real
                );
            }
        }
    }
    s += &format!(
        "\nGroups of `worst used`: {}.\nNote: negative `ideal sources EXCH / MXOR` values reflect capacitive coupling back into ideal select/periphery sources and are excluded from headline figures.\n",
        GROUPS.join(", ")
    );
    s
}

/// The per-case EXCH and MXOR lines and the word's price of each point
/// with figures.
pub fn details(runs: &[(Point, Result<Figures, String>)]) -> Result<String, String> {
    let mut s = format!(
        "UNCALIBRATED (gate open; word EXCH prices apply 10 MHz bank η = {}..{} and {} to all points, including 1 MHz; standing EXCH-RAM hold cost is reported separately).\n",
        ETAS[0], ETAS[2], ETAS[1]
    );
    for (p, r) in runs {
        let Ok(f) = r else { continue };
        let cases: Vec<String> = f.exch.iter().map(|e| e_aj(*e)).collect();
        let reads: Vec<String> = f.mxor.iter().map(|e| e_aj(*e)).collect();
        let (e, [lo, mid_lo, hi]) = word(p, f)?;
        let mid_hi = price(e, ETAS[1], R_CT[1]);
        let m = f.margins;
        s += &format!(
            "- {}: EXCH 0→1, 1→0, 0→0, 1→1 = {} aJ; MXOR = {} aJ; tracks (mV) accessed {:.1}, victims {:.1}, rbl {:.1}, wbi {:.1}, wbo {:.1}; rule (mV) worst {:.1}; word EXCH {} fJ own / {} fJ dlv, price {:.3}..{:.3} pJ ({:.3}..{:.3} at η {}), {:.4}..{:.4} of the memory class {:.1}..{:.1} pJ{}\n",
            p.label(),
            cases.join(", "),
            reads.join(", "),
            m[0].track * 1e3,
            m[1].track * 1e3,
            m[3].track * 1e3,
            m[4].track * 1e3,
            m[5].track * 1e3,
            m.iter().map(|x| x.rule).fold(0.0, f64::max) * 1e3,
            format_args!("{:.2}", e.own * 1e15),
            format_args!("{:.2}", e.dlv * 1e15),
            lo * 1e12,
            hi * 1e12,
            mid_lo * 1e12,
            mid_hi * 1e12,
            ETAS[1],
            lo / MEMORY_CLASS[1],
            hi / MEMORY_CLASS[0],
            MEMORY_CLASS[0] * 1e12,
            MEMORY_CLASS[1] * 1e12,
            if decoder(p)?.is_none() {
                " (no decoder)"
            } else {
                ""
            },
        );
        if f.functional && p.pick.hz == 10e6 {
            let hold = [0, 1].map(|i| price(f.hold_bit(p.col.rows), ETAS[1], R_CT[i]));
            s += &format!(
                "  - held bit with column share at η {}: {:.1}..{:.1} aJ per cycle\n",
                ETAS[1],
                hold[0] * 1e18,
                hold[1] * 1e18
            );
            s += &crate::lal2_exch_m::lines([mid_lo, mid_hi], hold)?;
        }
        for (u, used, c, v) in &f.worst {
            s += &format!(
                "  - past tolerance: `{u}` used {used:.2}, worst in cycle {c} ({:.1} mV)\n",
                v * 1e3
            );
        }
    }
    Ok(s)
}
