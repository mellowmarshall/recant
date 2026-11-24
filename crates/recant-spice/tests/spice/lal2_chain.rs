//! The complement inputs of the 2LAL chain deck (issue #37): a stage input
//! `~x` reads `x` with its two wires swapped. Its gate-control pair is the
//! other symbol's, the deck of a stage reading `~x` is the deck of the same
//! stage reading `x` with `x`'s two wires exchanged, and the value check
//! takes the complement.

use recant_spice::devices::{Device, Pair};
use recant_spice::lal2_chain::{Chain, Kind, Op, Signal, control, polarity};

fn pair() -> Pair {
    let d = |m: &str| Device {
        model: m.into(),
        l: 2e-8,
        nfin: 1,
    };
    Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    }
}

/// A buffer stage `q_` of level 1 reading `a_` (level 0) and its copy
/// `a2_` (level 2), through `~` when `inv`, with the values `q`.
fn chain(inv: bool, q: &[bool]) -> Chain {
    let a = [true, false, true];
    let vals = |v: &[bool]| v.iter().map(|x| Some(*x)).collect();
    let input = |x: &str| format!("{}{x}", if inv { "~" } else { "" });
    let driven = |name: &str, level| Signal {
        name: name.into(),
        level,
        kind: Kind::Driven,
        values: vals(&a),
    };
    Chain {
        signals: vec![
            driven("a_", 0),
            driven("a2_", 2),
            Signal {
                name: "q_".into(),
                level: 1,
                kind: Kind::Stage {
                    op: Op::Buf,
                    fwd: vec![input("a_")],
                    rev: vec![input("a2_")],
                    gated: None,
                },
                values: vals(q),
            },
        ],
        loads: Vec::new(),
        extras: Vec::new(),
        cycles: 2,
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

/// The netlist text with the two wires of `a_` and of `a2_` exchanged.
fn swapped(text: &str) -> String {
    let swap = |w: &str| match w {
        "a_0h" => "a_1h".to_string(),
        "a_1h" => "a_0h".to_string(),
        "a2_0h" => "a2_1h".to_string(),
        "a2_1h" => "a2_0h".to_string(),
        _ => w.to_string(),
    };
    text.lines()
        .map(|l| l.split(' ').map(swap).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_complement_reads_the_other_wire() {
    assert_eq!(polarity("~x_"), ("x_", true));
    assert_eq!(polarity("x_"), ("x_", false));
    for l in 0..2u8 {
        assert_eq!(control("~x_", l), control("x_", 1 - l));
        assert_ne!(control("~x_", l), control("x_", l));
    }
    let (plain, inv) = (
        chain(false, &[true, false, true]),
        chain(true, &[false, true, false]),
    );
    plain.check().unwrap();
    inv.check().unwrap();
    // the value check takes the complement
    let bad = chain(true, &[true, false, true]);
    assert!(bad.check().unwrap_err().contains("q_: forward value"));
    // the deck reads a_'s other symbol wherever the plain one reads a_
    let (p, i) = (plain.build(&pair(), None), inv.build(&pair(), None));
    assert!(p.netlist.text().contains(" a_0h "));
    assert_ne!(p.netlist.text(), i.netlist.text());
    assert_eq!(
        swapped(p.netlist.text()),
        i.netlist.text().trim_end_matches('\n')
    );
}
