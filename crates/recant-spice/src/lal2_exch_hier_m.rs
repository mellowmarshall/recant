//! The post-#737 same-clock-pick `M` of a measured hierarchical EXCH-RAM
//! bank (issue #740), with unstopped banks and with **live-sub-column
//! stopping** (#301). The model is #736's ([`crate::lal2_exch_m`]):
//! `stage2-10MHz` at `ETAS[1]` and `R_CT` (`0.9836` / `3.450..3.731`
//! since #743; `0.9837` / `3.457..3.731` in #740's snapshot below) on a
//! workload's PISA-T counts, the `[I]` memory class replaced by the
//! measured full-hierarchy word EXCH
//! ([`crate::lal2_exch_hier_report::word`]), and a standing bank's hold
//! charged every cycle. **UNCALIBRATED, gate open** (#23).
//!
//! **Counts.** `sha256::compress` after #737's wider spill pool: 11,832
//! memory steps of 43,983 ([`SHA256`]); `crc32::checksum` unchanged
//! ([`CRC32`]: 19,278 of 41,438).
//!
//! **A sub-column** ([`SubColumn`]) is the stop domain: one `N`-word
//! sub-column, 32 bits wide (its rings and its local line stages). Its
//! clocked price per cycle is the measured ring hold times `N` plus its
//! share of the bank's local lines, at `ETAS[1]`. #301's 10 MHz SRAM
//! 0.70 V TT 25 °C row (`recant_energy::RESTART_TSV`) gives the rest,
//! each scaled from #301's 8-stage domain:
//! - stopped residual and restart energy: #301's `stopped_j` and
//!   `restart_j` over its `clocked_j`, times the sub-column's own clocked
//!   energy;
//! - the enable switches' gate energy per stop [I]: #301's `switches_j`
//!   per rail fin (`lal2_enable`: one switch fin per device fin on the
//!   rail) times the sub-column's rail fins in the edited deck
//!   ([`rail_fins`]).
//!
//! The break-even idle length is `(restart + switches) / (clocked −
//! stopped)` cycles.
//!
//! **A stopped bank** of [`BANK`] words runs only its live sub-columns:
//! `L` live words ([`LIVE`]) packed into `⌈L / N⌉` sub-columns; the other
//! sub-columns stop and restart once per call of the workload
//! ([`calls`]). The global lines of every bank keep running. **Not
//! traced:** the live-word counts are scenarios, not a liveness trace of
//! the workload; the packing of live words into whole sub-columns is
//! assumed.
//!
//! # Measured `M` (**UNCALIBRATED, gate open**, η 0.9837, low–high)
//!
//! S4 M8 median (32-word slices, word EXCH 0.322–0.334 pJ, held bit
//! 476–506 aJ per cycle) and S8 M8 16-fin median (64-word, 0.653–0.672 pJ,
//! 471–500 aJ):
//!
//! | workload | CMOS memory | access only | 384 words unstopped | 384 stopped, 16 live | 64 live | 128 live |
//! |---|---|---|---|---|---|---|
//! | `sha256::compress` (S4) | 1.02–1.26 | **8.11–28.3** | 0.91–1.04 | **4.91–8.96** | 3.12–4.50 | 2.09–2.71 |
//! | `sha256::compress` (S8) | 1.02–1.26 | 7.27–20.3 | 0.90–1.04 | 4.56–7.87 | 2.98–4.24 | 2.04–2.62 |
//! | `crc32::checksum` (S4) | 0.11–0.13 | 0.81–1.16 | 0.18–0.21 | 0.63–0.84 | 0.48–0.60 | 0.36–0.44 |
//! | `crc32::checksum` post-#741 (S4) | 0.13–0.15 | 0.83–1.19 | 0.20–0.22 | 0.65–0.88 | 0.50–0.63 | 0.38–0.46 |
//!
//! - A sub-column stop (8 words × 32 bits) costs 7.95 pJ of enable-switch
//!   gate energy [I] (2,624 rail fins per bit in the edited deck — 1,280
//!   ring fins plus 336 × 4-fin local-line terminals — against #301's 160)
//!   and 0.06 fJ of restart; it saves 117–125 fJ per cycle (S4 median), so
//!   it breaks even after **64–68 idle cycles** (44–47 on the p90 wire;
//!   65–69 at S8 median).
//! - On `sha256::compress`, an unstopped 384-word bank takes `M` to parity
//!   (0.91–1.04); stopping every sub-column that holds no live word
//!   recovers 4.91–8.96 with 16 live words, 3.12–4.50 with 64. The access
//!   alone (8.11–28.3) is the bound. `crc32::checksum`, whose `[I]` control
//!   class dominates, stays below 1.2 at best.

use std::collections::HashMap;

use recant_energy::WORD_BITS;
use recant_energy::measured::Table;

use crate::asap7::Flavor;
use crate::lal2_chain::Chain;
use crate::lal2_deck_record::cells;
use crate::lal2_exch_hier::{self as h, Bank};
use crate::lal2_exch_hier_run::{self as hr, Figures, Point};
use crate::lal2_exch_m::{BANK_WORDS, CRC32, ETA, Workload};
use crate::lal2_exch_report::{ETAS, R_CT, price};
use crate::lal2_restart::Plan;

/// `sha256::compress` after #737: 43,983 PISA-T steps, 11,832 of them
/// memory steps.
pub const SHA256: Workload = Workload {
    name: "sha256::compress",
    steps: [16368, 15780, 11832, 3, 0],
    n_cmos: 17446,
    e_cmos: 15.98e-12,
};

/// `crc32::checksum` after #741 (its resident count drops the 1/8 bar):
/// 38,366 PISA-T steps, 16,234 of them memory steps. #736's counts
/// ([`CRC32`]) stay the briefed reference.
pub const CRC32_741: Workload = Workload {
    name: "crc32::checksum (post-#741)",
    steps: [9852, 9850, 16234, 2430, 0],
    n_cmos: 3201,
    e_cmos: 19.13e-12,
};

/// The stopped bank's words (#736's largest bank, `sha256::compress`'s
/// 397-variable frame).
pub const BANK: usize = 384;

/// The live-word scenarios of the stopped bank.
pub const LIVE: [usize; 3] = [16, 64, 128];

/// The calls of a workload's run: each stopped sub-column stops and
/// restarts once per call (3 `compress` blocks; 2 `checksum` inputs).
pub fn calls(w: &Workload) -> u64 {
    if w.name == SHA256.name { 3 } else { 2 }
}

/// The device fins on the clock and helper rails of the units of `chain`
/// that `keep` selects: each device terminal weighted by its `nfin` in the
/// edited deck `deck` (or 1 fin per terminal when `None`, as
/// `lal2_enable::rail_loads` counts 1-fin domains).
pub fn rail_fins(chain: &Chain, deck: Option<&str>, keep: &dyn Fn(&str) -> bool) -> usize {
    let b = chain.build(&cells(Flavor::Sram), None);
    let mut on: HashMap<&str, usize> = HashMap::new();
    if let Some(body) = deck {
        for l in body.lines() {
            if !l.starts_with('N') {
                continue;
            }
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() <= 5 {
                continue;
            }
            let nfin: usize = f
                .iter()
                .find_map(|tok| tok.strip_prefix("nfin="))
                .and_then(|v| v.parse().ok())
                .expect("device line with nfin");
            for &n in &f[1..4] {
                *on.entry(n).or_default() += nfin;
            }
        }
    } else {
        for d in b.netlist.devices() {
            for n in &d[..3] {
                *on.entry(n.as_str()).or_default() += 1;
            }
        }
    }
    let taps = b.taps.iter().filter(|t| keep(&t.0));
    taps.map(|(unit, src, _)| {
        let rail = &src[..src.len() - chain.domain.len()];
        on.get(format!("{rail}_{unit}").as_str())
            .copied()
            .unwrap_or(0)
    })
    .sum()
}

/// One stop domain: an `N`-word sub-column, 32 bits wide, joules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubColumn {
    /// Words.
    pub words: usize,
    /// The bank's words (its sub-columns' words).
    pub bank_words: usize,
    /// Clocked price per cycle at `ETAS[1]` (low r, high r).
    pub clocked: [f64; 2],
    /// One bank's global lines per cycle at `ETAS[1]` (low r, high r).
    pub global: [f64; 2],
    /// Own energy per cycle, clocked.
    pub own: f64,
    /// Per cycle, stopped.
    pub stopped: f64,
    /// Restart energy per stop.
    pub restart: f64,
    /// The enable switches' gate energy per stop [I].
    pub switches: f64,
    /// Rail fins of one bit of the sub-column, and of #301's domain.
    pub fins: [usize; 2],
}

impl SubColumn {
    /// The sub-column of point `p`'s figures `f` (`p` has a real
    /// sub-column 1).
    pub fn of(p: &Point, f: &Figures) -> Result<SubColumn, String> {
        let b: Bank = p.bank;
        if b.real_subs < 2 {
            return Err("no real unselected sub-column".into());
        }
        let bits = WORD_BITS as f64;
        let local = (f.idle - f.global).times(1.0 / b.subs as f64);
        let sub = f.ring.times(b.rows as f64) + local;
        let t = Table::parse(recant_energy::RESTART_TSV, "clock_hz")?;
        let row = t.one(&[
            ("clock_hz", "10000000"),
            ("flavor", "SRAM"),
            ("vdd_v", "0.70"),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])?;
        let n = |c: &str| row.num(c);
        let lines = h::local_lines(1);
        let mine = |u: &str| lines.iter().any(|l| l == u) || in_sub(&b, u, 1);
        let chain = h::chain(&b, &p.timing());
        let body = hr::body(p, &chain, &cells(Flavor::Sram))?;
        let tb = rail_fins(&chain, Some(&body), &mine);
        let td = rail_fins(&Plan::CHOSEN.chain(&p.timing()), None, &|_| true);
        let own = sub.own * bits;
        Ok(SubColumn {
            words: b.rows,
            bank_words: b.words(),
            clocked: [0, 1].map(|i| price(sub, ETAS[1], R_CT[i]) * bits),
            global: [0, 1].map(|i| price(f.global, ETAS[1], R_CT[i]) * bits),
            own,
            stopped: own * n("stopped_j")? / n("clocked_j")?,
            restart: own * n("restart_j")? / n("clocked_j")?,
            switches: n("switches_j")? * bits * tb as f64 / td as f64,
            fins: [tb, td],
        })
    }

    /// Energy per stop and restart.
    pub fn event(&self) -> f64 {
        self.restart + self.switches
    }

    /// The break-even idle length, cycles (low r, high r).
    pub fn breakeven(&self) -> [f64; 2] {
        self.clocked.map(|c| self.event() / (c - self.stopped))
    }

    /// A stopped bank of [`BANK`] words with `live` live words over `w`'s
    /// run: its standing energy per cycle (low r, high r).
    pub fn stopped_bank(&self, w: &Workload, live: usize) -> [f64; 2] {
        let subs = BANK.div_ceil(self.words);
        let on = live.div_ceil(self.words).min(subs);
        let banks = BANK.div_ceil(self.bank_words) as f64;
        let off = (subs - on) as f64;
        let events = off * calls(w) as f64 * self.event() / w.cycles() as f64;
        [0, 1].map(|i| {
            on as f64 * self.clocked[i] + banks * self.global[i] + off * self.stopped + events
        })
    }
}

/// Whether unit `u` is a ring stage or port of a row of sub-column `s`.
fn in_sub(b: &Bank, u: &str, s: usize) -> bool {
    u.strip_prefix('r')
        .and_then(|y| y.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|y| y.parse::<usize>().ok())
        .is_some_and(|k| u.as_bytes()[1].is_ascii_digit() && b.sub(k) == s)
}

/// The `M` lines of one point: `sub` its stop domain, `word` its word
/// EXCH price and `hold_bit` its held bit's price per cycle (each `[low,
/// high]`, joules).
pub fn lines(sub: &SubColumn, word: [f64; 2], hold_bit: [f64; 2]) -> Result<String, String> {
    let be = sub.breakeven();
    let mut s = format!(
        "  - #301 sub-column stop ({} words × {WORD_BITS} bits, {} rail fins per bit against #301's {}): clocked {:.1}..{:.1} fJ/cycle, stopped {:.3} fJ/cycle, restart {:.3} fJ + switches {:.2} pJ [I] per stop; break-even {:.0}..{:.0} idle cycles\n",
        sub.words,
        sub.fins[0],
        sub.fins[1],
        sub.clocked[0] * 1e15,
        sub.clocked[1] * 1e15,
        sub.stopped * 1e15,
        sub.restart * 1e15,
        sub.switches * 1e12,
        be[1],
        be[0],
    );
    for w in [SHA256, CRC32, CRC32_741] {
        let base = w.m(None, [0.0; 2])?;
        let access = w.m(Some(word), [0.0; 2])?;
        s += &format!(
            "  - `{}` UNCALIBRATED M at η {ETA} ({} memory of {} steps): CMOS-priced memory {:.3}..{:.3}; EXCH access only {:.2}..{:.2}",
            w.name,
            w.steps[2],
            w.cycles(),
            base[0],
            base[1],
            access[0],
            access[1]
        );
        for words in BANK_WORDS {
            let m = w.m(
                Some(word),
                hold_bit.map(|x| x * (words as u64 * WORD_BITS) as f64),
            )?;
            s += &format!("; {words}-word bank unstopped {:.2}..{:.2}", m[0], m[1]);
        }
        for live in LIVE {
            let m = w.m(Some(word), sub.stopped_bank(&w, live))?;
            s += &format!(
                "; {BANK}-word bank stopped, {live} live {:.2}..{:.2}",
                m[0], m[1]
            );
        }
        s += "\n";
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_737_counts_and_cmos_priced_m() {
        assert_eq!(SHA256.cycles(), 43983);
        assert_eq!((CRC32.steps[2], CRC32.cycles()), (19278, 41438));
        assert_eq!((CRC32_741.steps[2], CRC32_741.cycles()), (16234, 38366));
        // fewer memory steps raise the CMOS-priced M above #736's 0.81..0.99
        let m = SHA256.m(None, [0.0; 2]).unwrap();
        let old = crate::lal2_exch_m::SHA256.m(None, [0.0; 2]).unwrap();
        assert!(m[0] > old[0] && m[1] > old[1], "{m:?} {old:?}");
        assert!(m[0] > 1.0 && m[1] < 1.3, "{m:?}");
    }

    #[test]
    fn a_stopped_bank_pays_live_sub_columns_and_its_events() {
        let sub = SubColumn {
            words: 8,
            bank_words: 128,
            clocked: [100e-15; 2],
            global: [10e-15; 2],
            own: 50e-15,
            stopped: 1e-15,
            restart: 1e-15,
            switches: 4e-12,
            fins: [1000, 160],
        };
        let all = sub.stopped_bank(&SHA256, BANK);
        assert!((all[0] - (48.0 * 100e-15 + 3.0 * 10e-15)).abs() < 1e-24);
        let some = sub.stopped_bank(&SHA256, 16);
        let events = 46.0 * 3.0 * (4e-12 + 1e-15) / 43983.0;
        let want = 2.0 * 100e-15 + 3.0 * 10e-15 + 46.0 * 1e-15 + events;
        assert!((some[0] - want).abs() < 1e-24, "{some:?}");
        assert!((sub.breakeven()[0] - 4.001e-12 / 99e-15).abs() < 1e-9);
        let out = lines(&sub, [0.3e-12; 2], [480e-18; 2]).unwrap();
        assert!(out.contains(&format!(
            "(8 words × {WORD_BITS} bits, 1000 rail fins per bit"
        )));
        let m16 = SHA256.m(Some([0.3e-12; 2]), [480e-18 * 512.0; 2]).unwrap();
        assert!(out.contains(&format!(
            "; 16-word bank unstopped {:.2}..{:.2}",
            m16[0], m16[1]
        )));
    }
}
