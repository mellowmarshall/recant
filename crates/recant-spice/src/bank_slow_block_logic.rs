//! The coupled block's logic per segment of the slow loop (issue #754,
//! Criterion 3 Gate 2; the check: [`crate::lal2_chain_logic`]): which
//! columns a segment reads for it, its clock rails, and its lines in a
//! stored segment (`l <unit> <start> <swing> <track> <rule> <used>`, one
//! per stage signal, after the segment's `m`/`f`/`e`/`c` and a ballast's
//! `b` lines).
//!
//! The stage outputs are block nodes, so a segment's deck already keeps
//! them for its restart ([`crate::bank_slow_block_seg::block_states`]):
//! reading them adds columns to the written waveform, not vectors to
//! ngspice's memory.

use crate::clocks::TICKS;
use crate::lal2_chain::{Chain, Kind, wire};
use crate::lal2_chain_logic::{Logic, UnitLogic};

/// The coupled deck's clock rails: `φ_ph` reaches the cells as the node
/// `ph<ph>`, joined to its bank's node `bk<ph>` by a 0 V source
/// ([`crate::bank_cosim_deck::deck`]).
pub const RAILS: [&str; TICKS] = ["bk0", "bk1", "bk2", "bk3", "bk4", "bk5", "bk6", "bk7"];

/// The columns of `chain`'s stage outputs (both wires of every stage
/// signal, `v(<wire>)`, lower case).
pub fn logic_cols(chain: &Chain) -> Vec<String> {
    chain
        .signals
        .iter()
        .filter(|s| matches!(s.kind, Kind::Stage { .. }))
        .flat_map(|s| {
            (0..2u8).map(move |l| format!("v({})", wire(&s.name, l)).to_ascii_lowercase())
        })
        .collect()
}

/// The `l` lines of `logic`.
pub fn encode(logic: &Logic) -> String {
    logic
        .units
        .iter()
        .map(|u| {
            format!(
                "l {} {:e} {:e} {:e} {:e} {:e}\n",
                u.name,
                u.start,
                u.swing,
                u.track,
                u.rule,
                u.used()
            )
        })
        .collect()
}

/// The logic of a stored segment's text: none without `l` lines, an error
/// on a malformed one (or one whose `used` is not its checks').
pub fn parse_lines(text: &str) -> Result<Option<Logic>, String> {
    let mut units = Vec::new();
    for line in text.lines().filter(|l| l.starts_with("l ")) {
        let w: Vec<&str> = line.split(' ').collect();
        if w.len() != 7 {
            return Err(format!("a logic line of {} words: {line}", w.len()));
        }
        let x: Vec<f64> = w[2..]
            .iter()
            .map(|v| v.parse().map_err(|e| format!("{line}: {e}")))
            .collect::<Result<_, _>>()?;
        let u = UnitLogic {
            name: w[1].to_string(),
            start: x[0],
            swing: x[1],
            track: x[2],
            rule: x[3],
        };
        if (u.used() - x[4]).abs() > 1e-9 * u.used().max(1.0) {
            return Err(format!("{line}: used {} is not {}", x[4], u.used()));
        }
        units.push(u);
    }
    Ok((!units.is_empty()).then_some(Logic { units }))
}

/// Whether `logic` has one unit per stage signal of `chain`, in order.
pub fn fits(logic: &Logic, chain: &Chain) -> bool {
    let stages = chain
        .signals
        .iter()
        .filter(|s| matches!(s.kind, Kind::Stage { .. }));
    logic
        .units
        .iter()
        .map(|u| &u.name)
        .eq(stages.map(|s| &s.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_cosim::Pattern;
    use crate::bank_slow_block_seg as seg;
    use crate::lal2_prefix as px;

    fn pair() -> crate::devices::Pair {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        crate::devices::Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    fn logic(chain: &Chain) -> Logic {
        let units = chain
            .signals
            .iter()
            .filter(|s| matches!(s.kind, Kind::Stage { .. }))
            .enumerate()
            .map(|(i, s)| UnitLogic {
                name: s.name.clone(),
                start: 1e-4 * i as f64,
                swing: 1.25e-3 + 1e-5 * i as f64,
                track: 0.0123456789012345,
                rule: 3.5e-17,
            })
            .collect();
        Logic { units }
    }

    #[test]
    fn the_stage_columns_are_the_eighteen_stage_wires() {
        let chain = px::chain(&Pattern::Random.waves(16));
        let cols = logic_cols(&chain);
        assert_eq!(cols.len(), 18);
        assert_eq!(cols.first().unwrap(), "v(g_0h)");
        assert_eq!(cols.last().unwrap(), "v(s_1h)");
        // every one a block node the restart keeps (so saved already)
        let body = crate::lal2_chain_run::deck(
            &chain,
            &pair(),
            &crate::bank_cosim::timing(&px::PICKS[0]),
            None,
        );
        let kept = seg::block_states(&body);
        for c in &cols {
            let n = c.trim_start_matches("v(").trim_end_matches(')');
            assert!(kept.iter().any(|k| k == n), "{n}");
        }
    }

    #[test]
    fn the_logic_lines_round_trip() {
        let chain = px::chain(&Pattern::Random.waves(16));
        let g = logic(&chain);
        let text = encode(&g);
        assert_eq!(text.lines().count(), 9);
        let mut stored = String::from("m 1e0 2 3\nb 0 1e0 2e0 3e0 4e0\n");
        stored.push_str(&text);
        let back = parse_lines(&stored).unwrap().unwrap();
        assert_eq!(back, g);
        assert!(fits(&back, &chain));
        assert_eq!(parse_lines("m 1e0 2 3\n").unwrap(), None);
        // a short unit list or a corrupt line
        let short = Logic {
            units: g.units[..8].to_vec(),
        };
        assert!(!fits(&short, &chain));
        assert!(parse_lines("l g_ 0 0 0\n").is_err());
        assert!(parse_lines("l g_ 0 0 0 0 0.5\n").is_err());
        assert!(parse_lines("l g_ 0 x 0 0 0\n").is_err());
    }

    /// Issue #754 A2: every chain of the block's runs (the block job, the
    /// co-simulation job, the even taps, the slow loop's segments) takes
    /// its cells from the context.
    #[test]
    fn every_block_chain_takes_the_contexts_cells() {
        for (file, text, n) in [
            ("bank_cosim_jobs.rs", include_str!("bank_cosim_jobs.rs"), 1),
            (
                "bank_cosim_coupled.rs",
                include_str!("bank_cosim_coupled.rs"),
                1,
            ),
            ("bank_even_taps.rs", include_str!("bank_even_taps.rs"), 1),
            (
                "bank_slow_block_seg.rs",
                include_str!("bank_slow_block_seg.rs"),
                1,
            ),
        ] {
            let code = text.split("#[cfg(test)]").next().unwrap();
            assert_eq!(
                code.matches("cx.apply_cells(&mut chain);").count(),
                n,
                "{file}"
            );
            for set in ["balanced = cx.balanced", "symtree = cx.symtree"] {
                assert!(!code.contains(set), "{file}: {set}");
            }
        }
        // shared trees change the block (balanced: issue #370's dummies)
        let fets = |balanced: bool, symtree: bool| {
            let mut c = px::chain(&Pattern::Random.waves(16));
            (c.balanced, c.symtree) = (balanced, symtree);
            c.build(&pair(), None).netlist.transistors()
        };
        assert!(fets(false, true) < fets(false, false));
        assert!(fets(true, false) > fets(false, false));
    }

    /// Issue #754 A4: the segments of a 1,536-cycle run are the first 96
    /// of a 2,048-cycle run's: the same chain decks (data, sources and
    /// cells) from each first cycle (the rest of a key, the drives, the
    /// ballast plan and the `.ic`, are the run's own and the same in both).
    #[test]
    fn a_1536_cycle_run_is_the_prefix_of_a_2048_cycle_run() {
        let t = crate::bank_cosim::timing(&px::PICKS[0]);
        let pair = pair();
        let chain = |first: usize, total: usize| {
            let mut c = seg::chain(Pattern::Random, false, (first, seg::SEGMENT, total)).unwrap();
            c.symtree = true;
            c
        };
        let deck = |c: &Chain| crate::lal2_chain_run::deck(c, &pair, &t, None);
        let mut n = 0;
        for first in (0..1536).step_by(seg::SEGMENT) {
            assert_eq!(
                chain(first, 1536),
                chain(first, 2048),
                "segment from {first}"
            );
            n += 1;
        }
        assert_eq!(n, 96);
        // the deck is the chain's (its text, at the first, a middle and the
        // last segment: a deck costs ~0.1 s)
        for first in [0, 752, 1520] {
            assert_eq!(deck(&chain(first, 1536)), deck(&chain(first, 2048)));
        }
        // and the data stream is not constant (a real test of the prefix)
        assert_ne!(chain(0, 1536), chain(16, 1536));
        assert!(seg::chain(Pattern::Random, false, (1536, seg::SEGMENT, 1536)).is_err());
    }
}
