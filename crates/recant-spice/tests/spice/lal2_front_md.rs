//! Issue #419's report layer on synthetic figures (no tools): the blocks'
//! composition, the verdict lines (delivered energy against the SE's
//! delivered energy, functional points only, negative blocks left out)
//! and the comparison table's markers.

use recant_spice::lal2_front_md::{Entry, blocks_of, comparison_of, se, verdicts_of};
use recant_spice::lal2_front_report::{Deck, E, Figures, Point};
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_rf_column::{ARMS, SHORT};
use recant_spice::lal2_wire::Quantile;
use recant_spice::vdd_flavor::Cond;

fn point(pick: usize) -> Point {
    Point {
        pick: PICKS[pick],
        cond: Cond::TYPICAL,
        q: Quantile::Median,
    }
}

fn dlv(x: f64) -> E {
    E { own: 0.0, dlv: x }
}

/// A column whose thread select costs `k` SE per row, whose idle column
/// costs `idle` SE and whose read costs `read` SE per bit, all in
/// delivered energy at `p`'s SE (and own energy 1 aJ each).
fn column(p: &Point, k: f64, idle: f64, read: f64) -> Figures {
    let u = se(p).unwrap().dlv;
    let e = |x: f64| E {
        own: 1e-18,
        dlv: x * u,
    };
    Figures::Column {
        sel: [e(k), E::default()],
        unsel: [e(k), E::default()],
        idle: e(idle),
        read: e(read),
        short: E::default(),
        sense: [E::default(), dlv(0.0)],
    }
}

#[test]
fn a_column_composes_to_a_port() {
    let p = point(0);
    let u = se(&p).unwrap().dlv;
    let b = blocks_of(Deck::Column(ARMS), &column(&p, 2.0, 3.0, 0.5));
    let names: Vec<&str> = b.iter().map(|x| x.name).collect();
    assert_eq!(
        names,
        [
            "thread select per port (155-row column)",
            "unselected rows' clock load per port (155-row column)",
            "operand read (155-row column)"
        ]
    );
    // 155 rows; 34 columns; 34 columns' read
    let near = |x: f64, y: f64| (x / y - 1.0).abs() < 1e-12;
    assert!(near(b[0].e.dlv, 155.0 * 2.0 * u));
    assert!(near(b[1].e.dlv, 34.0 * 3.0 * u));
    assert!(near(b[2].e.dlv, 34.0 * 0.5 * u));
    assert_eq!((b[0].count, b[1].count, b[2].count), (155.0, 0.0, 34.0));
    // the 31-row column: 5 segments of 34 columns
    let s = blocks_of(Deck::Column(SHORT), &column(&p, 2.0, 3.0, 0.5));
    assert!(near(s[1].e.dlv, 5.0 * 34.0 * 3.0 * u));
    assert_eq!(
        s[1].name,
        "unselected rows' clock load per port (31-row column)"
    );
}

#[test]
fn verdicts_read_functional_points_and_delivered_energy() {
    let (a, b) = (point(0), point(1));
    let entry = |at: Point, functional: bool, k: f64| Entry {
        at,
        functional,
        blocks: blocks_of(Deck::Column(ARMS), &column(&at, k, 3.0, 0.5)),
    };
    // a functional point and a failing one with other figures
    let v = verdicts_of(&[entry(a, true, 2.0), entry(b, false, 9.0)]).unwrap();
    assert_eq!(
        v,
        "- **thread select per port (155-row column)** (155 SE [I]; functional points: 10 MHz median): \
2.00–2.00 of #410's count in delivered energy, above the count: the verdicts that rest on it would move against Recant.\n\
- **unselected rows' clock load per port (155-row column)** (0 SE [I]; functional points: 10 MHz median): \
not in #410's counts: at least 102.0–102.0 SE of delivered energy per port per cycle (the second-level select's arms not measured), against Recant.\n\
- **operand read (155-row column)** (34 SE [I]; functional points: 10 MHz median): \
0.50–0.50 of #410's count in delivered energy, below the count: the verdicts that rest on it would move toward Recant.\n"
    );
    // a negative block is no price: left out of the verdicts, marked in
    // the comparison
    let mut neg = entry(a, true, 2.0);
    neg.blocks[2].e = E {
        own: -1e-18,
        dlv: -1e-18,
    };
    let v = verdicts_of(&[neg.clone()]).unwrap();
    assert!(!v.contains("operand read"), "{v}");
    let c = comparison_of(&[neg, entry(b, false, 9.0)]).unwrap();
    assert!(c.contains("| operand read (155-row column) | 10 MHz | SRAM 0.70 V | median | TT 25 °C | yes, **negative** |"), "{c}");
    assert!(c.contains("| thread select per port (155-row column) | 1 MHz | SRAM 0.60 V | median | TT 25 °C | **no** | 155 |"), "{c}");
    assert!(c.contains("| [I] 34 columns of the one measured |"), "{c}");
}
