//! The 10 MHz EXCH-RAM sub-column study (issue #736, after #730): the
//! [`crate::lal2_exch`] column at the 10 MHz SRAM 0.70 V pick with
//! shorter local sub-columns and wider line drivers, and the
//! same-clock-pick `M` of its functional points ([`crate::lal2_exch_m`]).
//!
//! **The points** ([`plan`]): `N` = 8 and 16 rows (all real #274 rings,
//! [`crate::lal2_exch::ACTIVE`] accessed, 4 and 12 victims) with 1-, 4-
//! and 8-fin line drivers, and `N` = 31 with 8-fin drivers, each with the
//! median and the p90 wire (the #17 M2 bit lines `N` row pitches long),
//! TT 25 °C, #20's tolerances unchanged.
//!
//! # Measured (MSIGaming, 2026-11-23, TT 25 °C, ASAP7 SRAM BSIM-CMG)
//!
//! `used`: the worst unit's fraction of #20's tolerances (over 1: not
//! functional); `rbl`: the read line's worst lag in the read cycles;
//! `victims`: the never-selected rings' worst deviation from their bits;
//! `rule`: the worst stage input off its rail while its clock ramps.
//!
//! | point (10 MHz, 0.70 V) | used | rbl, mV | accessed rings, mV | victims, mV | rule, mV | verdict |
//! |---|---|---|---|---|---|---|
//! | N8 median 1-fin | 1.37 | 95.9 | 93.2 | 6.6 | 0.3 | fails |
//! | N8 p90 1-fin | 1.51 | 105.6 | 102.8 | 11.4 | 0.3 | fails |
//! | N8 median 4-fin | 0.48 | 33.8 | 27.8 | 7.7 | 0.6 | **holds** |
//! | N8 p90 4-fin | 0.56 | 38.9 | 32.8 | 12.4 | 0.6 | **holds** |
//! | N8 median 8-fin | 0.31 | 21.4 | 16.7 | 9.1 | 0.9 | **holds** |
//! | N8 p90 8-fin | 0.34 | 23.5 | 18.7 | 13.7 | 0.9 | **holds** |
//! | N16 median 1-fin | 2.10 | 147.0 | 140.2 | 6.6 | 1.1 | fails |
//! | N16 p90 1-fin | 2.40 | 168.0 | 159.7 | 11.4 | 2.7 | fails |
//! | N16 median 4-fin | 0.99 | 69.2 | 57.1 | 7.7 | 0.6 | **holds** (1% margin) |
//! | N16 p90 4-fin | 1.10 | 77.3 | 65.6 | 12.4 | 0.6 | fails |
//! | N16 median 8-fin | 0.66 | 46.1 | 30.4 | 9.1 | 0.9 | **holds** |
//! | N16 p90 8-fin | 0.75 | 52.4 | 36.7 | 13.7 | 0.9 | **holds** |
//! | N31 median 8-fin | 1.32 | 92.2 | 65.1 | 9.1 | 0.9 | fails |
//! | N31 p90 8-fin | 1.48 | 103.6 | 76.5 | 13.6 | 0.9 | fails |
//!
//! - **The 10 MHz envelope**: 8 rows with 4 or 8 fins and 16 rows with
//!   8 fins hold on both wires; 16 rows with 4 fins only on the median
//!   wire, at 0.99 of the tolerances. No 31-row column holds at 10 MHz:
//!   8 fins take its read line from 119.8 mV (#730, 4 fins) to 92.2 mV,
//!   still past the 70 mV limit. Every failure is the bit lines' RC (the
//!   read line worst, the accessed rings' ports following the write
//!   lines); victims stay within 6.6–13.7 mV and the adiabatic rule
//!   within 2.7 mV at every point: no write disturb anywhere.
//! - **Energy per bit above hold**, own / delivered aJ (median; p90 in
//!   [`crate::lal2_exch_report::markdown`]'s rows): EXCH 1046 / 15533
//!   (N8 4-fin), 1002 / 21031 (N8 8-fin), 3948 / 29201 (N16 4-fin),
//!   3238 / 37332 (N16 8-fin); MXOR 517 / 7043, 637 / 10729, 1892 /
//!   13764, 2016 / 20468; the idle column 113 / 4461, 199 / 6066, 164 /
//!   7041, 325 / 9326 per cycle; a ring's hold 72 / 5258, 78 / 5473, 60 /
//!   5252, 68 / 5468 per bit-cycle. Wider drivers cut the lines' own
//!   loss but raise what the clocks deliver to their wider gates. The four
//!   EXCH cases still cost the same within 4% own and 2% delivered. At
//!   N8 and N16 with 4 and 8 fins the ideal sources' share goes negative
//!   (−13 to −68 aJ, coupling back into them; N31 8-fin stays positive,
//!   +6.5 to +30.8 aJ); it stays out of every figure.
//! - **A 32-bit word's EXCH** (**UNCALIBRATED, gate open**; one local
//!   sub-column: 32 columns and its 3→8 or 4→16 decoder over 2 cycles,
//!   excluding global bit lines, sub-column muxing, and upper-level
//!   sub-column select/decode for multi-sub-column banks), in this #736
//!   snapshot at η 0.9837 over r 3.457–3.731 (#743 moved `stage2-10MHz`
//!   to `ETAS[1]` = 0.9836 and `R_CT[0]` = 3.450): **0.066–0.068 pJ** at
//!   N8 median 4-fin (0.081–0.083 pJ p90), 0.074–0.077 (0.083–0.086) with
//!   8 fins, 0.187–0.192 at N16 median 4-fin, 0.179–0.185 (0.216–0.222)
//!   at N16 8-fin; over η 0.9768–0.9884, 0.057–0.082 pJ at N8 median
//!   4-fin. The memory class `[I]` is 17.3–50.6 pJ.
//! - **Standing hold** (**UNCALIBRATED, gate open**, #736 snapshot at η
//!   0.9837 over r 3.457–3.731; #743 moved `stage2-10MHz` to 0.9836 /
//!   3.450). A held bit with its column's share costs 0.414–0.440 fJ per
//!   cycle at N8 median 4-fin (0.607–0.643 p90), 0.391–0.417 at N16
//!   median 4-fin, 0.430–0.457 (0.621–0.657) at N16 8-fin; almost all of
//!   it is the ring's clocks' delivered energy times `(1 − η)·r`.
//!
//! **Same-clock-pick `M`** ([`crate::lal2_exch_m`], **UNCALIBRATED, gate
//! open**, #736 snapshot at η 0.9837 / r 3.457–3.731 — #743 moved
//! `stage2-10MHz` to `ETAS[1]` = 0.9836 and `R_CT[0]` = 3.450; the
//! memory class replaced by the N8 median 4-fin single-sub-column word
//! EXCH; a bank of `w` words held every cycle of the run, unstopped;
//! global bit lines, sub-column muxing, and the 1–6 extra address bits
//! of sub-column select/decode for 2/8/48 eight-word sub-columns are
//! not charged):
//!
//! | workload | CMOS-priced memory | access only | 16 words | 64 words | 384 words | M = 1 at |
//! |---|---|---|---|---|---|---|
//! | `sha256::compress` | 0.81–0.99 | **8.86–39.6** | 6.62–16.3 | 3.76–5.91 | 0.97–1.12 | 11,877–13,868 bits |
//! | `crc32::checksum` | 0.11–0.13 | 0.87–1.28 | 0.77–1.08 | 0.57–0.74 | 0.21–0.24 | 0–773 bits |
//!
//! With the p90 wire (N8 4-fin): `sha256` 8.80–38.4 access only, 5.90–12.7,
//! 2.97–4.21 and 0.69–0.77 with the three banks; `crc32` 0.86–1.27, then
//! 0.72–1.00, 0.49–0.61, 0.15–0.17. The 16-row 8-fin point gives `sha256`
//! 8.39–31.8 access only (0.93–1.08 with 384 words).
//!
//! - **The access is cheap, the hold is not.** At 10 MHz the single-
//!   sub-column word EXCH is 0.4% of the memory class at N8 (1.1% at
//!   N16; bank hierarchy beyond one sub-column is not charged), and
//!   `sha256`'s access-only `M` (8.9–39.6) is above #730's mixed-pick
//!   8.3–30.4. But an unstopped 384-word bank (12,288 bits, sized to
//!   `sha256`'s whole 397-variable frame) held over the run's 47,343
//!   cycles at 0.414–0.440 fJ per bit-cycle takes 0.24–0.26 µJ, against
//!   the CMOS run's 0.28 µJ (17,446 × 15.98 pJ): `M` falls to 0.97–1.12,
//!   parity with CMOS. The bank is charged on top of the core's 992 held
//!   register bits (`r1–r31`, already in `E_cell`/`D`), so the 384-word
//!   figure is slightly pessimistic where resident variables stay in
//!   registers. 64 words keep 3.8–5.9, 16 words 6.6–16.
//! - **Bank stopping recovers the access-only figure**, less the stop
//!   and restart energies (#301, not charged here): only banks that hold
//!   live words may run. `crc32`, whose `[I]` control class is 0.69–0.77
//!   of its E_CMOS, stays near 1 whatever the memory costs.

use crate::lal2_exch::Column;
use crate::lal2_exch_run::Point;
use crate::lal2_prefix::PICKS;
use crate::lal2_wire::Quantile;

/// The study's columns: `(rows, line-driver fins)`.
pub const COLUMNS: [(usize, usize); 7] =
    [(8, 1), (8, 4), (8, 8), (16, 1), (16, 4), (16, 8), (31, 8)];

/// The study's points at 10 MHz SRAM 0.70 V: every column of [`COLUMNS`]
/// with both wires, every row a real ring.
pub fn plan() -> Result<Vec<Point>, String> {
    let mut v = Vec::new();
    for (rows, fins) in COLUMNS {
        for q in Quantile::ALL {
            let col = Column::new(rows, rows)?.driven_by(fins);
            v.push(Point {
                pick: PICKS[0],
                q,
                col,
            });
        }
    }
    Ok(v)
}
