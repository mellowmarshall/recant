//! The numbers the bank co-simulation's runs keep in the run cache
//! ([`crate::bank_cosim_run`]; issue #295): a block run's chain outcome and
//! its cycles, a co-simulation's outcome and its cycles.

use crate::bank::{Cx, ORDER};
use crate::bank_cosim::{BlockCycle, CoCycle};
use crate::lal2_chain_jobs::{from_numbers, to_numbers};
use crate::lal2_chain_run::Outcome;

/// Numbers per block cycle: the harmonics, delivered, recovered.
const BLOCK: usize = 2 * (ORDER + 1) + 2;

/// Numbers per co-simulated cycle: the harmonics and eight energies.
const COSIM: usize = 2 * (ORDER + 1) + 8;

fn head(o: &Outcome) -> Vec<f64> {
    let n = to_numbers(o);
    let mut v = vec![n.len() as f64];
    v.extend(n);
    v
}

/// The outcome (units `names`) and the rest, each of `per` numbers.
fn split<'a>(v: &'a [f64], names: &[String], per: usize) -> Option<(Outcome, Vec<&'a [f64]>)> {
    let n = *v.first()? as usize;
    let o = from_numbers(v.get(1..1 + n)?, names)?;
    let rest = v.get(1 + n..)?;
    (rest.len() % per == 0).then(|| (o, rest.chunks(per).collect()))
}

fn phasors(v: &mut Vec<f64>, x: &[Cx]) {
    v.extend(x.iter().flat_map(|c| [c.re, c.im]));
}

fn unphasors(x: &[f64]) -> Vec<Cx> {
    x.chunks(2).map(|c| Cx::new(c[0], c[1])).collect()
}

/// A block run's numbers.
pub fn block(o: &Outcome, c: &[BlockCycle]) -> Vec<f64> {
    let mut v = head(o);
    for x in c {
        phasors(&mut v, &x.i);
        v.extend([x.delivered, x.recovered]);
    }
    v
}

/// A block run from its numbers.
pub fn unblock(v: &[f64], names: &[String]) -> Option<(Outcome, Vec<BlockCycle>)> {
    let (o, rows) = split(v, names, BLOCK)?;
    let n = 2 * (ORDER + 1);
    let cycles = rows
        .iter()
        .map(|r| BlockCycle {
            i: unphasors(&r[..n]),
            delivered: r[n],
            recovered: r[n + 1],
        })
        .collect();
    Some((o, cycles))
}

/// A co-simulation's numbers.
pub fn cosim(o: &Outcome, c: &[CoCycle]) -> Vec<f64> {
    let mut v = head(o);
    for x in c {
        phasors(&mut v, &x.v);
        v.extend([x.wave, x.band, x.res, x.delivered, x.recovered]);
        v.extend([x.sustained, x.stored.0, x.stored.1]);
    }
    v
}

/// A co-simulation from its numbers.
pub fn uncosim(v: &[f64], names: &[String]) -> Option<(Outcome, Vec<CoCycle>)> {
    let (o, rows) = split(v, names, COSIM)?;
    let n = 2 * (ORDER + 1);
    let cycles = rows
        .iter()
        .map(|r| CoCycle {
            v: unphasors(&r[..n]),
            wave: r[n],
            band: r[n + 1],
            res: r[n + 2],
            delivered: r[n + 3],
            recovered: r[n + 4],
            sustained: r[n + 5],
            stored: (r[n + 6], r[n + 7]),
        })
        .collect();
    Some((o, cycles))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;
    use crate::lal2_chain_run::{CycleEnergy, Unit};

    fn outcome() -> Outcome {
        Outcome {
            cycles: 2,
            clocks: Flow {
                delivered: 1.0,
                returned: 0.5,
            },
            clamps: Flow::default(),
            gated: Flow::default(),
            supply: Flow::default(),
            extra: Flow::default(),
            loads: 0.25,
            start: 0.01,
            points: 100,
            units: vec![(
                "g_".into(),
                Unit {
                    track: 0.02,
                    swing: 0.01,
                    rule: 0.003,
                    energy: 1e-15,
                    by_cycle: vec![[0.01, 5e-16], [0.02, 5e-16]],
                },
            )],
            by_cycle: vec![CycleEnergy::default(); 2],
        }
    }

    #[test]
    fn runs_round_trip() {
        let names = vec!["g_".to_string()];
        let h: Vec<Cx> = (0..=ORDER)
            .map(|k| Cx::new(k as f64, -0.5 * k as f64))
            .collect();
        let b = vec![BlockCycle {
            i: h.clone(),
            delivered: 2e-15,
            recovered: 1.5e-15,
        }];
        let (o, back) = unblock(&block(&outcome(), &b), &names).unwrap();
        assert_eq!((o, back), (outcome(), b));
        let c = vec![CoCycle {
            v: h,
            wave: 0.01,
            band: 0.009,
            res: 6e-14,
            delivered: 4e-12,
            recovered: 3.9e-12,
            sustained: 3e-13,
            stored: (1e-9, 1.1e-9),
        }];
        let (o, back) = uncosim(&cosim(&outcome(), &c), &names).unwrap();
        assert_eq!((o, back), (outcome(), c.clone()));
        // a truncated entry is a miss
        let v = cosim(&outcome(), &c);
        assert!(uncosim(&v[..v.len() - 1], &names).is_none());
        assert!(unblock(&v, &["x".to_string()]).is_none());
    }
}
