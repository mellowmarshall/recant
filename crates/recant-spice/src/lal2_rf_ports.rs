//! Deck 1a of issue #419: the #20 register-file row ([`crate::lal2_rf`])
//! with `P` read-type ports on every stored bit, the load that #410's
//! `rf` hold left out (it has one read port per bit; the design has 5
//! read-type ports per lane, 10 with dual issue).
//!
//! - **The row.** #20's: [`BITS`] rings of #274 with the shared link-swap
//!   write port, [`rf::CYCLES`] cycles, writes and reads as there.
//! - **The ports.** #20's gated read stage is replaced by `P` select-read
//!   arms per bit ([`crate::lal2_select`], a design choice [I]: #20's ideal
//!   per-row gated clocks cannot share a bit line): port `p`'s arm on bit
//!   `k` is `sel_p¹ ∧ S_0` forward on `φ1` and `sel″_p¹ ∧ S_2` reverse on
//!   `φ3`, onto its own bit line `bl<k>p<p>` with one sense stage (a
//!   `Load` on `φ2`). Port 0 reads in [`READS`]; the other ports' selects
//!   stay 0, the state of a stored bit whose row the other ports do not
//!   read. The selects are ideal (deck 1b measures them), and so is each
//!   port's rest signal, which holds a bit line at 0 while its port reads
//!   no row ([`crate::lal2_select`]).
//!
//! The hold per bit is split by unit: the ring stages, the read arms with
//! their bit lines, the sense stages. Its growth with `P` is the read-port
//! load on the ring; the per-bit bit line and sense stage are the deck's,
//! not an array's (an array shares them per column: deck 1b), so they are
//! reported apart.

use crate::clocks::Timing;
use crate::lal2_chain::{Chain, Kind, Load, Op, Signal};
use crate::lal2_rf::{self as rf, BITS, READ_PH, READ_STAGE, READS};

/// The port counts run: one port (#20's, as a select), single issue's 5,
/// dual issue's 10.
pub const PORTS: [usize; 3] = [1, 5, 10];

/// Port `p`'s select and its Bennett copy, and its rest signal (the
/// select's complement here: the port reads no row) and its copy.
pub fn select(p: usize) -> [String; 4] {
    [
        format!("sp{p}_"),
        format!("sp{p}c_"),
        format!("qs{p}_"),
        format!("qs{p}c_"),
    ]
}

/// Bit `k`'s bit line of port `p`.
pub fn bit_line(k: usize, p: usize) -> String {
    format!("bl{k}p{p}_")
}

/// The row with `ports` select-read ports per bit, at `t`.
pub fn chain(t: &Timing, ports: usize) -> Chain {
    let mut c = rf::chain(t);
    c.signals.retain(|s| !s.name.starts_with("bl"));
    c.loads.clear();
    c.extras
        .retain(|e| !rf::READ_CLOCKS.contains(&e.0.as_str()));
    let n = c.signals[0].values.len();
    let read = |w: usize| READS.contains(&w.wrapping_sub(1));
    for p in 0..ports {
        let sel: Vec<Option<bool>> = (0..n).map(|w| Some(p == 0 && read(w))).collect();
        let [s, sc, r, rc] = select(p);
        let rest: Vec<Option<bool>> = sel.iter().map(|x| x.map(|y| !y)).collect();
        for (name, level, v) in [
            (&s, 0, &sel),
            (&sc, 2, &sel),
            (&r, 0, &rest),
            (&rc, 2, &rest),
        ] {
            c.signals.push(Signal {
                name: name.clone(),
                level,
                kind: Kind::Driven,
                values: v.clone(),
            });
        }
        for k in 0..BITS {
            let values = (0..n)
                .map(|w| (p == 0 && read(w)).then(|| rf::held(k, w as isize - 1)))
                .collect();
            c.signals.push(Signal {
                name: bit_line(k, p),
                level: READ_PH as isize,
                kind: Kind::Stage {
                    op: Op::Select(1),
                    fwd: vec![s.clone(), rf::stage(k, READ_STAGE), r.clone()],
                    rev: vec![sc.clone(), rf::stage(k, READ_STAGE + 2), rc.clone()],
                    gated: None,
                },
                values,
            });
            c.loads.push(Load {
                from: bit_line(k, p),
                ph: READ_PH + 1,
            });
        }
    }
    c
}

/// The unit groups of the hold split: the ring stages, the read arms with
/// their bit lines, the sense stages (unit-name prefixes; a sense stage is
/// its bit line's load, `bl…_d`).
pub const GROUPS: [&str; 3] = ["ring stages", "read arms and bit lines", "sense stages"];

/// The group of unit `u`, if any.
pub fn group(u: &str) -> Option<usize> {
    if u.starts_with('r') {
        Some(0)
    } else if u.starts_with("bl") {
        Some(if u.ends_with("_d") { 2 } else { 1 })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_on_every_bit() {
        let t = Timing::new(0.7, 10e-9);
        for p in PORTS {
            let c = chain(&t, p);
            c.check().unwrap();
            assert_eq!(c.loads.len(), p * BITS);
            let reads = c.signals.iter().filter(|s| s.name.starts_with("bl"));
            assert_eq!(reads.count(), p * BITS);
            assert!(c.extras.iter().all(|e| e.0.starts_with('w')));
        }
        let c = chain(&t, 5);
        // port 0 reads both values of every bit; the others never read
        for k in 0..BITS {
            let v = &c.get(&bit_line(k, 0)).unwrap().values;
            let r: Vec<Option<bool>> = READS.iter().map(|&r| v[r + 1]).collect();
            assert_eq!(r, [Some(rf::WRITES[0].1[k]), Some(rf::WRITES[1].1[k])]);
            assert_eq!(v.iter().filter(|x| x.is_some()).count(), READS.len());
            assert!(
                c.get(&bit_line(k, 4))
                    .unwrap()
                    .values
                    .iter()
                    .all(Option::is_none)
            );
        }
        assert_eq!(group("r1s3_"), Some(0));
        assert_eq!(group("bl2p4_"), Some(1));
        assert_eq!(group("bl2p4_d"), Some(2));
        assert_eq!(group("sp0_"), None);
    }
}
