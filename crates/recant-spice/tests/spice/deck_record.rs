//! The deck record of the measured ngspice tables (issue #438,
//! `recant_spice::lal2_deck_record`): every recorded fingerprint is the
//! current deck's, so a deck change makes its table a stale measurement
//! (measure it again); every deck the writer reads is recorded (for the
//! front table, every deck that one of its rows comes from); the
//! structural columns (`stages`, `copy_stages`, `se_count`) repeat the
//! code's counts; the benches' devices are the committed extract's; and
//! each writer's header is its table's, byte for byte.
//! No ngspice and no tools: the decks are only built and hashed.

use recant_energy::measured::Table as Tsv;
use recant_spice::asap7::Flavor;
use recant_spice::devices::{self, Pair};
use recant_spice::lal2_deck_record::{Table, cells, front, lines, parse, runs};
use recant_spice::lal2_front_report::{E, Figures, Point, decks};
use recant_spice::lal2_wire::Quantile;
use recant_spice::vdd_flavor::Cond;
use recant_spice::{
    lal2_datapath_tsv, lal2_front_tsv, lal2_prefix, lal2_restart_tsv, lal2_rf, lal2_ring, pex,
};

const PEX: &str = include_str!("../data/invx1_lvt_pex.sp");

fn pair(f: Flavor) -> Result<Pair, String> {
    Ok(cells(f))
}

/// Each recorded fingerprint is the current deck's; `all`: every deck of
/// the table is recorded (its writer needs every planned run).
fn fresh_sampled(table: Table, text: &str, all: bool, step: usize) {
    let record = parse(text).expect("the record parses");
    let now = runs(table);
    if record.is_empty() {
        let every: Vec<String> = now.iter().map(|r| r.label.clone()).collect();
        let current = lines(table, &every, &mut pair).unwrap();
        panic!("{table:?}: no deck record; the current decks:\n{current}");
    }
    let picked: Vec<_> = record
        .iter()
        .enumerate()
        .filter(|(i, _)| step <= 1 || *i == 0 || *i + 1 == record.len() || i % step == 0)
        .map(|(_, r)| r.clone())
        .collect();
    let labels: Vec<String> = picked.iter().map(|r| r.0.clone()).collect();
    let current = lines(table, &labels, &mut pair).unwrap_or_else(|e| panic!("{table:?}: {e}"));
    assert_eq!(
        parse(&current).unwrap(),
        picked,
        "{table:?}: a deck changed since its runs, so the table is a stale \
         measurement: measure it again. The current decks:\n{current}"
    );
    if all {
        let every: Vec<String> = now.iter().map(|r| r.label.clone()).collect();
        assert_eq!(labels, every, "{table:?}: every deck is recorded");
    }
}

fn fresh(table: Table, text: &str, all: bool) {
    fresh_sampled(table, text, all, 1);
}

#[test]
fn front_decks_sample_are_the_measured_ones() {
    fresh_sampled(Table::Front, recant_energy::FRONT_TSV, false, 20);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic SPICE deck/bank sweep"]
fn front_decks_are_the_measured_ones() {
    fresh(Table::Front, recant_energy::FRONT_TSV, false);
}

/// The front table's writer records the decks of the runs it reads, and
/// each of its rows comes from one deck at one pick and wire (the deck
/// whose rows carry the row's unit): every part of each such deck is
/// recorded, and nothing else is.
#[test]
fn every_front_row_has_its_decks_recorded() {
    let text = recant_energy::FRONT_TSV;
    let rows = Tsv::parse(text, "unit").unwrap();
    let recorded: Vec<String> = parse(text).unwrap().into_iter().map(|r| r.0).collect();
    let all = runs(Table::Front);
    let mut want: Vec<String> = Vec::new();
    for row in rows.select(&[]).unwrap() {
        let unit = row.cell("unit").unwrap();
        let units = |d| lal2_front_tsv::rows_of(d, &zero(d));
        let deck = decks()
            .into_iter()
            .find(|d| units(*d).iter().any(|r| r.0 == unit));
        let deck = deck.unwrap_or_else(|| panic!("no deck has the unit {unit}"));
        let pick = lal2_prefix::PICKS.iter().find(|p| {
            p.flavor.lib() == row.cell("flavor").unwrap()
                && format!("{:.2}", p.vdd) == row.cell("vdd_v").unwrap()
                && p.hz == row.num("clock_hz").unwrap()
        });
        let wire = row.cell("wire").unwrap();
        let q = [Quantile::Median, Quantile::P90]
            .into_iter()
            .find(|q| q.name() == wire);
        let at = Point {
            pick: *pick.expect("the row's pick"),
            cond: Cond::TYPICAL,
            q: q.expect("the row's wire"),
        };
        let stem = front(deck, &at, 0).replace("part0", "");
        let parts: Vec<&String> = all
            .iter()
            .map(|r| &r.label)
            .filter(|l| l.starts_with(&stem))
            .collect();
        assert!(!parts.is_empty(), "{stem}: no deck in the code");
        for l in parts {
            if !want.contains(l) {
                want.push(l.clone());
            }
        }
    }
    for l in &want {
        assert!(
            recorded.contains(l),
            "{l}: a row comes from this deck, but it is not recorded"
        );
    }
    for l in &recorded {
        assert!(want.contains(l), "{l}: recorded, but no row comes from it");
    }
}

#[test]
fn datapath_decks_are_the_measured_ones() {
    fresh(Table::Datapath, recant_energy::DATAPATH_TSV, true);
}

#[test]
fn restart_decks_are_the_measured_ones() {
    fresh(Table::Restart, recant_energy::RESTART_TSV, true);
}

#[test]
fn a_changed_deck_or_hash_is_seen() {
    let r = &runs(Table::Datapath)[0];
    let h = r.hash(&cells(r.flavor)).unwrap();
    let mut other = cells(r.flavor);
    other.nmos.nfin = 2;
    assert_ne!(r.hash(&other).unwrap(), h, "the devices are in the deck");
    let line = format!("# decks: {}={:016x}\n", r.label, h ^ 1);
    let record = parse(&line).unwrap();
    let labels = [record[0].0.clone()];
    let current = lines(Table::Datapath, &labels, &mut pair).unwrap();
    assert_ne!(parse(&current).unwrap(), record);
}

#[test]
fn the_benches_devices_are_the_extracts() {
    let cell = pex::extract(PEX, "INVx1_ASAP7_75t_L").expect("the INVx1 subcircuit");
    let from = devices::from_extract(&cell).expect("its devices");
    assert_eq!(from.with_nfin(1), cells(Flavor::Lvt));
}

/// The values of `column` of `t`'s rows where `key` is `value`.
fn column(t: &Tsv, key: &str, value: &str, column: &str) -> Vec<f64> {
    let rows = t.select(&[(key, value)]).unwrap();
    rows.iter().map(|r| r.num(column).unwrap()).collect()
}

#[test]
fn structural_columns_repeat_the_code() {
    let dp = Tsv::parse(recant_energy::DATAPATH_TSV, "unit").unwrap();
    let ring = lal2_ring::STAGES as f64;
    for (unit, stages, copies) in [
        (
            "prefix",
            lal2_prefix::NAMES.len() as f64,
            lal2_prefix::COPY_STAGES_PER_BIT as f64,
        ),
        ("rf", ring, 0.0),
    ] {
        let (s, c) = (
            column(&dp, "unit", unit, "stages"),
            column(&dp, "unit", unit, "copy_stages"),
        );
        assert!(!s.is_empty(), "datapath: no {unit} row");
        assert!(
            s.iter().all(|x| *x == stages),
            "datapath {unit}: stages {s:?}"
        );
        assert!(
            c.iter().all(|x| *x == copies),
            "datapath {unit}: copy_stages {c:?}"
        );
    }
    let rs = Tsv::parse(recant_energy::RESTART_TSV, "clock_hz").unwrap();
    let s = column(&rs, "flavor", "SRAM", "stages");
    assert_eq!(s.len(), rs.rows.len());
    assert!(
        s.iter().all(|x| *x == lal2_restart_tsv::STAGES as f64),
        "restart: {s:?}"
    );
    let front = Tsv::parse(recant_energy::FRONT_TSV, "unit").unwrap();
    let mut seen = 0;
    for d in decks() {
        for (u, _, _, _, st, cs, _, n) in lal2_front_tsv::rows_of(d, &zero(d)) {
            for (col, want) in [
                ("stages", st),
                ("copy_stages", cs),
                ("se_count", n as usize),
            ] {
                let got = column(&front, "unit", &u, col);
                seen += got.len();
                assert!(
                    got.iter().all(|x| *x == want as f64),
                    "front {u}: {col} {got:?}, code {want}"
                );
            }
        }
    }
    assert_eq!(
        seen,
        3 * front.rows.len(),
        "every front row is one of the decks'"
    );
}

/// Figures of `d`'s kind, all zero: `rows_of`'s counts do not read them.
fn zero(d: recant_spice::lal2_front_report::Deck) -> Figures {
    let z = E::default();
    if d.logic() {
        return Figures::Logic {
            e: [z; 3],
            sel: z,
            fan: z,
        };
    }
    if d.name().starts_with("1b") {
        return Figures::Column {
            sel: [z; 2],
            unsel: [z; 2],
            idle: z,
            read: z,
            short: z,
            sense: [z; 2],
        };
    }
    Figures::Ports {
        hold: [z; 3],
        ops: lal2_rf::Ops {
            hold_bit: 0.0,
            write: [0.0; 2],
            read: [0.0; 2],
            write_groups: [0.0; 5],
            read_groups: [0.0; 5],
            node: [[0.0; 2]; lal2_rf::BITS],
        },
    }
}

/// The comment lines and the column row of `text`, and the comment lines
/// after the record's note (the record, and any line on its provenance).
fn head(text: &str) -> (String, String) {
    let end = text.lines().take_while(|l| l.starts_with('#')).count() + 1;
    let head: String = text.lines().take(end).map(|l| format!("{l}\n")).collect();
    let record = head
        .lines()
        .skip_while(|l| !l.starts_with("# The decks' fingerprints"))
        .skip(1)
        .filter(|l| l.starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect();
    (head, record)
}

#[test]
fn each_writer_writes_its_tables_header() {
    let (h, d) = head(recant_energy::FRONT_TSV);
    assert_eq!(lal2_front_tsv::table_of(&[], "419-cache.tsv", &d), h);
    let (h, d) = head(recant_energy::DATAPATH_TSV);
    assert_eq!(lal2_datapath_tsv::table(&[], &[], "dp-cache.tsv", &d), h);
    let (h, d) = head(recant_energy::RESTART_TSV);
    assert_eq!(lal2_restart_tsv::table(&[], "restart-cache.tsv", &d), h);
}
