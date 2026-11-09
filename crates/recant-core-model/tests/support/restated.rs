//! The restated M (#410) beside each Tier 2 test's current pins: core
//! only, with MEM, IMEM and the banks apart as before, and the front end
//! (ID, the register file's ports, the control logic) priced [I].

use recant_core_model::energy::{Baseline, Prices};
use recant_core_model::front::READ_SE;
use recant_core_model::report::{RESTATED, RESTATED_HEAD, Workload, markdown, restated_cells};

/// At one pick and η, by [`RESTATED`]'s columns, each low then high: M
/// as run (clocked, all N), idle stopped and with a full barrel, restated;
/// then the sensitivities [I].
pub type Restated = [f64; 20];

/// By pick and η, low to high: at each, where the low end wins (M > 1),
/// by [`RESTATED`]'s columns.
pub type Wins = [[bool; 10]; 6];

/// One run's restated pins and wins.
pub type Pinned = (&'static [Restated], Wins);

/// The configurations of the core figure.
const CONFIGS: [&str; 3] = ["as run", "idle stopped", "full barrel"];

fn near(a: f64, b: f64) -> bool {
    ((a - b) / b).abs() < 1e-4
}

/// `x` low to high, to 3 places.
fn f(x: (f64, f64)) -> String {
    format!("{:.3}–{:.3}", x.0, x.1)
}

/// `w`'s restated M against `b` at every pick and η of `prices`, printed
/// beside the current M as the report's table rows; checked against `want`
/// (the code's own output, pinned in [`super::restated_pins_crc32`] and [`super::restated_pins_dual`]), and its
/// low-end wins against `wins`. The front end only adds energy, so each
/// restated M is under the current one at both ends; dropping the thread
/// select or stopping the per-context share raises it, the further read
/// gates lower it. Printed: each verdict that flips at the low end and the
/// sensitivities that reverse it, each restated win, and the range of the
/// factor restated over current by configuration.
pub fn check(w: &Workload, b: &Baseline, prices: &[Prices], want: &[Restated], wins: Wins) {
    // the report's paragraph states the counts the ledger prices, each in
    // its place, and the table's head stands right before its rows (#415)
    let (text, fr) = (markdown(w, b, prices), w.bits.front);
    for says in [
        format!("ID ({} logic stages (SE) per cycle", fr.id),
        format!(
            "ports ({} SE per cycle, of them {} the barrel's thread select, and {} SE per operand read",
            fr.ports, fr.rows, READ_SE
        ),
        format!(
            "control logic ({} SE of re-decodes and {} held bits)",
            fr.redecode, fr.bits
        ),
        match fr.lane2 {
            0 => format!("{} held bits).", fr.bits),
            n => format!(
                "{} held bits); the second lane's front end {n} SE and {} bits, in place of #404's {}-bit proxy.",
                fr.bits, fr.lane2_bits, w.bits.lane2_proxy
            ),
        },
        format!(":\n\n{RESTATED_HEAD}| "),
    ] {
        assert!(text.contains(&says), "the restated paragraph: {says:?}");
    }
    let tag = format!("{} against {:.3} nJ", w.name, b.energy * 1e9);
    println!("restated table: {tag}\n| pick {}", &RESTATED_HEAD[2..]);
    let mut got = Vec::new();
    let mut factors = [(f64::INFINITY, f64::NEG_INFINITY); 3];
    for p in prices {
        for &eta in p.etas() {
            let (c, x) = (w.current(b, p, eta), w.restated(b, p, eta));
            println!("| {} | {eta} | {}", p.name, restated_cells(w, b, p, eta));
            for i in 0..3 {
                assert!(x[i].0 < c[i].0 && x[i].1 < c[i].1, "{c:?} {x:?}");
                assert!(x[i + 3].0 > x[i].0 && x[i + 3].1 > x[i].1, "{x:?}");
                assert!(x[i + 7].0 < x[i].0 && x[i + 7].1 < x[i].1, "{x:?}");
                for k in [x[i].0 / c[i].0, x[i].1 / c[i].1] {
                    factors[i] = (factors[i].0.min(k), factors[i].1.max(k));
                }
            }
            assert!(x[6].0 >= x[1].0 && x[6].1 >= x[1].1, "{x:?}");
            for i in 0..3 {
                let at = format!("{} η {eta} {}", p.name, CONFIGS[i]);
                if c[i].0 > 1.0 && x[i].0 <= 1.0 {
                    let back: Vec<&str> = [(i + 3, true), (6, i == 1)]
                        .iter()
                        .filter(|(k, on)| *on && x[*k].0 > 1.0)
                        .map(|(k, _)| RESTATED[*k])
                        .collect();
                    println!(
                        "restated flip: {tag}: {at}: {} → {}; reversed by {back:?}",
                        f(c[i]),
                        f(x[i])
                    );
                }
                if x[i].0 > 1.0 {
                    println!("restated win: {tag}: {at}: {}", f(x[i]));
                }
            }
            got.push(x);
        }
    }
    let r: Vec<String> = factors
        .iter()
        .map(|x| format!("{:.3}–{:.3}", x.0, x.1))
        .collect();
    println!(
        "restated factors: {tag}: as run {}, idle stopped {}, full barrel {}",
        r[0], r[1], r[2]
    );
    let flat: Vec<Restated> = got
        .iter()
        .map(|x| std::array::from_fn(|k| if k % 2 == 0 { x[k / 2].0 } else { x[k / 2].1 }))
        .collect();
    let won: Vec<[bool; 10]> = got.iter().map(|x| x.map(|m| m.0 > 1.0)).collect();
    println!("pinned restated {tag}: {flat:?}");
    println!("restated wins {tag}: {won:?}");
    assert_eq!(flat.len(), want.len(), "{flat:?}");
    for (x, want) in flat.iter().zip(want) {
        assert!(x.iter().zip(want).all(|(a, b)| near(*a, *b)), "{flat:?}");
    }
    assert_eq!(won, wins, "{won:?}");
}
