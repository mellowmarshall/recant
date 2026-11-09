//! The measured rows of issue #419's decks as one tab-separated table,
//! `crates/recant-energy/data/lal2_front.tsv`, written by
//! `recant-s2lal --front-tsv OUT.tsv CACHE.tsv` from the run cache alone
//! (nothing is simulated), with `lal2_datapath.tsv`'s columns and two more.
//!
//! Units (energies in joules, `per` says per what):
//! - `rf_hold_p<P>_ring`, `_arms`, `_sense` (and `rf_hold_gated_…`): per
//!   held bit per hold cycle, deck 1a (P select-read ports per bit, each
//!   with its own bit line and sense stage) and #20's row, by group: the
//!   ring stages (`stages` 8), the read arms with their bit lines (`stages`
//!   P), the sense stages (`stages` P). The ring row is what #410's
//!   read-gates sensitivity stands against; the arms and bit lines are the
//!   clock load `bl_column_idle` prices per port, so a ledger reads one of
//!   the two, never both.
//! - `ts_row_sel`, `ts_row_unsel`: one thread-select row per cycle, deck
//!   1b; `own_j` its AND, `copies_j` its 2 copies, delivered both.
//! - `bl_column_idle`: one column of 155 arms with no read (the unselected
//!   rows' clock load), per cycle.
//! - `bl_read`: one column's read above its idle cycle with its sense
//!   stage, per read per bit.
//! - the same four with `_a31`: the column of 31 rows (one context's), the
//!   segment of a hierarchical column.
//! - `dec5_31`, `eq5`, `or32_gtz`, `resolve_fanout`, `resolve_bit`: per cycle,
//!   `own_j` the logic stages (the supply in it), `copies_j` the copy
//!   stages, delivered both; `or32_gtz` without the select bit and the
//!   fan-out, `resolve_fanout` the 8 buffers [I] that spread `gtz` to the
//!   select bits, `resolve_bit` the select bit (its mux and copies) alone.
//!
//! `se_count` is #410's count the row stands against (0: none).
//! `negative` is `yes` where an energy of the row is below 0 (`bl_read` at
//! 1 MHz SS 125 °C: the read cycle costs less than the idle one, whose
//! rest hold sinks the clocks' leakage through the off arms): a record,
//! never a price.
//! `functional` is `no` where a run of the point failed a check (the flat
//! 155-row column at 10 MHz and at 1 MHz SS −40 °C, the 31-row column at
//! 100 MHz): such a row is a record, never a figure to quote. The row
//! select in the arm is a design choice [I] (`crate::lal2_select`).

use crate::lal2_front_md::blocks_of;
use crate::lal2_front_report::{Deck, DeckRun, E, Figures, Point, figures};
use crate::lal2_ring::STAGES as RING_STAGES;

/// The column names, in order.
pub const COLUMNS: [&str; 16] = [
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
    "per",
    "se_count",
    "functional",
    "negative",
];

/// One row: unit, own, copies, delivered, stages, copy stages, per, count.
pub type Row = (String, f64, f64, f64, usize, usize, &'static str, u64);

/// The rows of a point of `deck` with figures `f`.
pub fn rows_of(deck: Deck, f: &Figures) -> Vec<Row> {
    let row = |u: &str, own: E, copies: E, st: usize, cs: usize, per, n| {
        (
            u.to_string(),
            own.own,
            copies.own,
            own.dlv + copies.dlv,
            st,
            cs,
            per,
            n,
        )
    };
    let z = E::default();
    match (deck, f.clone()) {
        (Deck::Ports(_) | Deck::Gated, Figures::Ports { hold, .. }) => {
            let (u, p) = match deck {
                Deck::Ports(p) => (format!("rf_hold_p{p}"), p),
                _ => ("rf_hold_gated".into(), 1),
            };
            vec![
                row(
                    &format!("{u}_ring"),
                    hold[0],
                    z,
                    RING_STAGES,
                    0,
                    "bit-cycle",
                    0,
                ),
                row(&format!("{u}_arms"), hold[1], z, p, 0, "bit-cycle", 0),
                row(&format!("{u}_sense"), hold[2], z, p, 0, "bit-cycle", 0),
            ]
        }
        (
            Deck::Column(arms),
            Figures::Column {
                sel,
                unsel,
                idle,
                read,
                sense,
                ..
            },
        ) => {
            let x = if arms == crate::lal2_rf_column::ARMS {
                String::new()
            } else {
                format!("_a{arms}")
            };
            vec![
                row(&format!("ts_row_sel{x}"), sel[0], sel[1], 1, 2, "cycle", 1),
                row(
                    &format!("ts_row_unsel{x}"),
                    unsel[0],
                    unsel[1],
                    1,
                    2,
                    "cycle",
                    1,
                ),
                row(&format!("bl_column_idle{x}"), idle, z, 1, 0, "cycle", 0),
                row(
                    &format!("bl_read{x}"),
                    read + sense[1],
                    z,
                    1,
                    0,
                    "read-bit",
                    1,
                ),
            ]
        }
        (Deck::Decoder(s), Figures::Logic { e, .. }) => {
            let net = s.net();
            vec![row(
                s.unit,
                e[0],
                e[1],
                net.gates.len(),
                net.copy_stages(),
                "cycle",
                s.se,
            )]
        }
        (Deck::Equality, Figures::Logic { e, .. }) => {
            let net = crate::lal2_compare::equality();
            vec![row(
                "eq5",
                e[0],
                e[1],
                net.gates.len(),
                net.copy_stages(),
                "cycle",
                9,
            )]
        }
        (Deck::Resolve, Figures::Logic { sel, fan, .. }) => {
            let b = blocks_of(deck, f);
            let tree = b[0].e;
            let net = crate::lal2_compare::resolve();
            let nb = crate::lal2_compare::BUFFERS;
            vec![
                row(
                    "or32_gtz",
                    tree,
                    z,
                    net.gates.len() - 1 - nb,
                    net.copy_stages() - 2 - 2 * nb,
                    "cycle",
                    32,
                ),
                row("resolve_fanout", fan, z, nb, 2 * nb, "cycle", 0),
                row("resolve_bit", sel, z, 1, 2, "cycle", 1),
            ]
        }
        _ => Vec::new(),
    }
}

/// The table of `runs`, with its header naming `cache`.
pub fn table(runs: &[DeckRun], cache: &str, decks: &str) -> String {
    let entries: Vec<(Point, bool, Vec<Row>)> = runs
        .iter()
        .map(|d| {
            (
                d.at,
                crate::lal2_front_md::functional(d),
                rows_of(d.deck, &figures(d)),
            )
        })
        .collect();
    table_of(&entries, cache, decks)
}

/// The table of each point's rows and whether it is functional.
pub fn table_of(entries: &[(Point, bool, Vec<Row>)], cache: &str, decks: &str) -> String {
    let mut s = format!(
        "# 2LAL front-end decks of issue #419: the measured record of real ngspice runs (the ASAP7 tools of scripts/spice/setup.sh), the source of its facts in the repo.\n\
         # Recorded by `recant-s2lal --front-tsv OUT.tsv CACHE.tsv` from the run cache {cache}, which is not committed (the cache keys carry the deck hash): no committed input reproduces this file, so it is not a generated file (PLAYBOOK §4).\n\
         # To measure again: from an empty CACHE.tsv, `recant-s2lal --front OUT.md CACHE.tsv DECK` for each deck that `lal2_front_report::decks()` names, then the command above; review the diff. Columns and units: crates/recant-spice/src/lal2_front_tsv.rs. The row select in the arm is a design choice [I].\n\
         # The decks' fingerprints, LABEL=HASH as each run's cache key carries them (crates/recant-spice/src/lal2_deck_record.rs): the writer reads each row by such a key, so a record that it writes holds the measured runs' hashes; a test recomputes them, so a deck change marks this table a stale measurement.\n\
         {decks}{}\n",
        COLUMNS.join("\t")
    );
    for (p, functional, rows) in entries {
        let f = if *functional { "yes" } else { "no" };
        for (u, own, copies, dlv, st, cs, per, n) in rows {
            let neg = if *own < 0.0 || *copies < 0.0 || *dlv < 0.0 {
                "yes"
            } else {
                "no"
            };
            s += &format!(
                "{u}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{own:e}\t{copies:e}\t{dlv:e}\t{st}\t{cs}\t{per}\t{n}\t{f}\t{neg}\n",
                p.pick.hz,
                p.pick.flavor.lib(),
                p.pick.vdd,
                p.q.name(),
                p.cond.corner,
                p.cond.temp
            );
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_prefix::PICKS;
    use crate::lal2_wire::Quantile;
    use crate::vdd_flavor::Cond;
    use recant_energy::measured::Table;

    #[test]
    fn a_table_reads_back() {
        let e = |own: f64, dlv: f64| E { own, dlv };
        let f = Figures::Logic {
            e: [e(1e-16, 2e-15), e(3e-16, 4e-15), e(5e-16, 6e-15)],
            sel: E::default(),
            fan: E::default(),
        };
        let at = Point {
            pick: PICKS[0],
            cond: Cond::TYPICAL,
            q: Quantile::Median,
        };
        let neg = Figures::Column {
            sel: [e(1e-16, 1e-15); 2],
            unsel: [e(1e-16, 1e-15); 2],
            idle: e(2e-15, 3e-14),
            read: e(-4e-16, -5e-16),
            short: E::default(),
            sense: [E::default(); 2],
        };
        let rows = vec![
            (at, true, rows_of(Deck::Equality, &f)),
            (
                at,
                false,
                rows_of(Deck::Column(crate::lal2_rf_column::ARMS), &neg),
            ),
        ];
        let text = table_of(&rows, "c.tsv", "");
        let t = Table::parse(&text, "unit").unwrap();
        let r = t.one(&[("unit", "eq5")]).unwrap();
        // the copies' delivered energy is in the row's delivered energy
        assert_eq!(
            (r.num("own_j").unwrap(), r.num("copies_j").unwrap()),
            (1e-16, 3e-16)
        );
        assert!((r.num("clocks_delivered_j").unwrap() - 6e-15).abs() < 1e-30);
        assert_eq!(
            (r.cell("functional").unwrap(), r.cell("negative").unwrap()),
            ("yes", "no")
        );
        assert_eq!(r.num("se_count").unwrap(), 9.0);
        let b = t.one(&[("unit", "bl_read")]).unwrap();
        assert_eq!(
            (b.cell("functional").unwrap(), b.cell("negative").unwrap()),
            ("no", "yes")
        );
        assert!(
            (t.one(&[("unit", "bl_column_idle")])
                .unwrap()
                .num("clocks_delivered_j")
                .unwrap()
                - 3e-14)
                .abs()
                < 1e-28
        );
        let hold = Figures::Ports {
            hold: [e(1.0, 2.0), e(3.0, 4.0), e(5.0, 6.0)],
            ops: crate::lal2_rf::Ops {
                hold_bit: 0.0,
                write: [0.0; 2],
                read: [0.0; 2],
                write_groups: [0.0; 5],
                read_groups: [0.0; 5],
                node: [[0.0; 2]; crate::lal2_rf::BITS],
            },
        };
        let g: Vec<(String, f64, f64)> = rows_of(Deck::Ports(5), &hold)
            .into_iter()
            .map(|r| (r.0, r.1, r.3))
            .collect();
        assert_eq!(
            g,
            [
                ("rf_hold_p5_ring".to_string(), 1.0, 2.0),
                ("rf_hold_p5_arms".into(), 3.0, 4.0),
                ("rf_hold_p5_sense".into(), 5.0, 6.0)
            ]
        );
    }
}
