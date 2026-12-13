//! The same-clock-pick `M` of a measured EXCH-RAM point (issue #736):
//! `stage2-10MHz`'s model ([`recant_energy::estimate`], at the set's
//! η 0.9836, [`ETA`]; 0.9837 before #743) on a workload's post-#731
//! PISA-T counts, with its
//! `[I]` memory class replaced by the measured 32-bit single-sub-column
//! word EXCH ([`crate::lal2_exch_report::word`]; bank-level hierarchy —
//! global bit lines, sub-column muxing, and extra sub-column select bits
//! — is not charged), and optionally a standing EXCH-RAM bank's hold
//! charged every cycle. **UNCALIBRATED, gate open** (#23): the set's
//! label, and the 10 MHz bank's η applied as it is.
//!
//! `E_sys/E_CMOS = Σ_c count_c·E_c / N_CMOS` and `M = N_CMOS / that`
//! (`recant_energy`'s module doc). The data classes keep the set's
//! E_cell and D (over stage 2's E_CMOS range, 15.14..39.20 pJ); only the
//! memory term and the hold term are divided by the workload's own
//! Baseline A E_CMOS ([`Workload::e_cmos`]). The hold term is
//! `cycles × bits × hold_bit` (every PISA-T step one cycle, every bit of
//! the bank held in each): an unstopped bank. A stopped bank holds
//! nothing (its stop and restart energies, #301, are not charged here),
//! which is the access-only figure.
//!
//! Ranges: the low `M` takes every input's high end (and the high `r`),
//! the high `M` every low end (and the low `r`).

use recant_energy::{Reference, WORD_BITS, default_set, estimate};

/// The η of `stage2-10MHz` the figures are taken at (shared with
/// [`crate::lal2_exch_report::ETAS`]).
pub const ETA: f64 = crate::lal2_exch_report::ETAS[1];

/// A workload's counts (post-#731 PISA-T, the CLI scorecard's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Workload {
    /// Its entry.
    pub name: &'static str,
    /// Steps per class: forward, uncompute, memory, control, burn.
    pub steps: [u64; 5],
    /// N_CMOS (the measured RV32 count of Baseline A's row).
    pub n_cmos: u64,
    /// Baseline A's E_CMOS of the row, joules per instruction.
    pub e_cmos: f64,
}

/// `sha256::compress` on Baseline A's 3 padded blocks.
pub const SHA256: Workload = Workload {
    name: "sha256::compress",
    steps: [16368, 15780, 15192, 3, 0],
    n_cmos: 17446,
    e_cmos: 15.98e-12,
};

/// `crc32::checksum` at cap 43 on Baseline A's two inputs.
pub const CRC32: Workload = Workload {
    name: "crc32::checksum",
    steps: [9852, 9850, 19278, 2458, 0],
    n_cmos: 3201,
    e_cmos: 19.13e-12,
};

/// The pre-#996 CMOS-priced `[I]` memory bound (`1.14..1.29 × E_CMOS`, #730)
/// used as the `"CMOS-priced memory"` comparison baseline when `word` is `None`.
const CMOS_MEMORY_K: [f64; 2] = [1.14, 1.29];

/// The standing banks charged, words: 16, 64 and 384 (12,288 bits,
/// sized to `sha256::compress`'s 397-variable frame). Charged on top of
/// the core's 992 held register bits (`r1–r31`, already in `E_cell`/`D`),
/// so 384 words is slightly pessimistic where resident variables stay in
/// registers.
pub const BANK_WORDS: [usize; 3] = [16, 64, 384];

impl Workload {
    /// Every PISA-T step (one cycle each).
    pub fn cycles(&self) -> u64 {
        self.steps.iter().sum()
    }

    fn counts(&self) -> [(&'static str, u64); 7] {
        let [f, u, m, c, b] = self.steps;
        [
            ("forward", f),
            ("uncompute", u),
            ("burn", b),
            ("park", 0),
            ("memory", m),
            ("control", c),
            ("io", 0),
        ]
    }

    /// E_sys/E_CMOS at [`ETA`] with the #730 CMOS-priced `[I]` memory baseline
    /// (`1.14..1.29 × E_CMOS`, `None`) or replaced by `word` joules per memory
    /// step, and `hold` joules per cycle: `[low, high]`.
    pub fn ratio(&self, word: Option<[f64; 2]>, hold: [f64; 2]) -> Result<[f64; 2], String> {
        let counts = self.counts();
        let e = estimate(
            &default_set(),
            &counts,
            "forward",
            Some((self.n_cmos, Reference::Given)),
        )?;
        let at =
            e.at.iter()
                .find(|a| (a.eta - ETA).abs() < 1e-9)
                .ok_or(format!("no η {ETA} in the set"))?;
        let mem = counts.iter().position(|c| c.0 == "memory").expect("memory");
        let n = self.n_cmos as f64;
        let per = |x: f64| x / self.e_cmos / n;
        let cyc = self.cycles() as f64;
        let end = |i: usize, all: f64, class: f64| {
            let m = word.map_or(self.steps[2] as f64 * CMOS_MEMORY_K[i] / n, |w| {
                per(self.steps[2] as f64 * w[i])
            });
            all - class + m + per(cyc * hold[i])
        };
        let c = at.by_class[mem];
        Ok([end(0, at.ratio.lo, c.lo), end(1, at.ratio.hi, c.hi)])
    }

    /// `M` (`[low, high]`) of [`Workload::ratio`].
    pub fn m(&self, word: Option<[f64; 2]>, hold: [f64; 2]) -> Result<[f64; 2], String> {
        let [lo, hi] = self.ratio(word, hold)?;
        Ok([1.0 / hi, 1.0 / lo])
    }

    /// The held bits at which `M` falls to 1 (`[at the high-M ends, at the
    /// low-M ends]`), with `word` joules per memory step and `hold_bit`
    /// joules per bit-cycle; 0 where the access alone is past it.
    pub fn parity_bits(&self, word: [f64; 2], hold_bit: [f64; 2]) -> Result<[f64; 2], String> {
        let r = self.ratio(Some(word), [0.0; 2])?;
        let per_bit =
            |i: usize| self.cycles() as f64 * hold_bit[i] / self.e_cmos / self.n_cmos as f64;
        Ok([0, 1].map(|i| ((1.0 - r[i]) / per_bit(i)).max(0.0)))
    }
}

/// The `M` lines of one point: `word` its word EXCH price and `hold_bit`
/// its held bit's price per cycle (each `[low, high]`, joules).
pub fn lines(word: [f64; 2], hold_bit: [f64; 2]) -> Result<String, String> {
    let mut s = String::new();
    for w in [SHA256, CRC32] {
        let base = w.m(None, [0.0; 2])?;
        let access = w.m(Some(word), [0.0; 2])?;
        s += &format!(
            "  - `{}` UNCALIBRATED M at η {ETA}: CMOS-priced memory {:.3}..{:.3}; EXCH access only {:.2}..{:.2}",
            w.name, base[0], base[1], access[0], access[1]
        );
        for words in BANK_WORDS {
            let bits = (words as u64 * WORD_BITS) as f64;
            let m = w.m(Some(word), hold_bit.map(|h| h * bits))?;
            s += &format!("; {words}-word bank held {:.2}..{:.2}", m[0], m[1]);
        }
        let p = w.parity_bits(word, hold_bit)?;
        s += &format!("; M = 1 at {:.0}..{:.0} held bits\n", p[1], p[0]);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cmos_priced_memory_gives_730s_figures() {
        // #730's review: sha256 0.811..0.986, crc32 0.112..0.131
        let s = SHA256.m(None, [0.0; 2]).unwrap();
        assert!(
            (s[0] - 0.811).abs() < 1e-3 && (s[1] - 0.986).abs() < 1e-3,
            "{s:?}"
        );
        let c = CRC32.m(None, [0.0; 2]).unwrap();
        assert!(
            (c[0] - 0.112).abs() < 1e-3 && (c[1] - 0.131).abs() < 1e-3,
            "{c:?}"
        );
        // and #730's 1 MHz word price 0.2055..0.2118 pJ: 8.25..30.35,
        // 0.834..1.208 (8.29..30.41 at η 0.9837, before #743's η 0.9836)
        let w = [0.2055e-12, 0.2118e-12];
        let s = SHA256.m(Some(w), [0.0; 2]).unwrap();
        assert!(
            (s[0] - 8.252).abs() < 0.01 && (s[1] - 30.35).abs() < 0.05,
            "{s:?}"
        );
        let c = CRC32.m(Some(w), [0.0; 2]).unwrap();
        assert!(
            (c[0] - 0.834).abs() < 1e-3 && (c[1] - 1.208).abs() < 1e-3,
            "{c:?}"
        );
        assert_eq!((SHA256.cycles(), CRC32.cycles()), (47343, 41438));
    }

    #[test]
    fn standing_hold_lowers_m_and_parity_is_where_it_reaches_one() {
        let (w, h) = ([0.2e-12; 2], [0.4e-15; 2]);
        let a = SHA256.m(Some(w), [0.0; 2]).unwrap();
        let b = SHA256.m(Some(w), h.map(|x| x * 2048.0)).unwrap();
        assert!(b[0] < a[0] && b[1] < a[1]);
        let p = SHA256.parity_bits(w, h).unwrap();
        let at = SHA256.m(Some(w), h.map(|x| x * p[0])).unwrap();
        assert!((at[1] - 1.0).abs() < 1e-9, "{at:?}");
        let out = lines(w, h).unwrap();
        assert!(out.contains(&format!("; 64-word bank held {:.2}..{:.2}", b[0], b[1])));
    }
}
