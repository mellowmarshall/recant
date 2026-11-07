//! The runs of multi-stage 2LAL decks through the cache (issue #20): the
//! jobs, the cache key with the deck's fingerprint, the numbers stored,
//! and the #17 wire model of a chain.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::energy::Flow;
use crate::lal2_chain::{Chain, Wiring};
use crate::lal2_chain_run::{CycleEnergy, Outcome, Unit, deck, run_deck, unit_names};
use crate::lal2_wire::{Quantile, RAIL_LAYER, WIRE_LIKE};
use crate::lal2_wire_report::{NETS, TAU};
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::{Log, WORKERS};
use crate::vdd_flavor_wire as vfw;
use crate::wire::Rc;
use crate::{wire_nets, wire_preset};

/// The FNV-1a hash of a deck's text: part of every chain run's cache key,
/// so a changed deck (devices, wires, sources, nodeset) never reuses an
/// old result.
pub fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Numbers per cycle of [`CycleEnergy`].
const PER_CYCLE: usize = 6;

/// Numbers before the units.
const HEAD: usize = 15;

/// The numbers of `o` stored in the cache.
pub fn to_numbers(o: &Outcome) -> Vec<f64> {
    let mut v = vec![o.cycles as f64, o.units.len() as f64];
    for f in [o.clocks, o.clamps, o.gated, o.supply, o.extra] {
        v.extend([f.delivered, f.returned]);
    }
    v.extend([o.loads, o.start, o.points as f64]);
    for (_, u) in &o.units {
        v.extend([u.track, u.swing, u.rule, u.energy]);
        v.extend(u.by_cycle.iter().flatten());
    }
    for c in &o.by_cycle {
        v.extend([c.clocks, c.clamps, c.gated, c.extra, c.supply, c.loads]);
    }
    v
}

/// The outcome of the units `names` from cached numbers.
pub fn from_numbers(v: &[f64], names: &[String]) -> Option<Outcome> {
    let (cycles, n) = (*v.first()? as usize, *v.get(1)? as usize);
    let per_unit = 4 + 2 * cycles;
    if n != names.len() || v.len() != HEAD + n * per_unit + PER_CYCLE * cycles {
        return None;
    }
    let f = |k: usize| Flow {
        delivered: v[k],
        returned: v[k + 1],
    };
    let units = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let u = &v[HEAD + per_unit * i..HEAD + per_unit * (i + 1)];
            let unit = Unit {
                track: u[0],
                swing: u[1],
                rule: u[2],
                energy: u[3],
                by_cycle: u[4..].chunks(2).map(|x| [x[0], x[1]]).collect(),
            };
            (name.clone(), unit)
        })
        .collect();
    let by_cycle = v[HEAD + n * per_unit..]
        .chunks(PER_CYCLE)
        .map(|c| CycleEnergy {
            clocks: c[0],
            clamps: c[1],
            gated: c[2],
            extra: c[3],
            supply: c[4],
            loads: c[5],
        })
        .collect();
    Some(Outcome {
        cycles,
        clocks: f(2),
        clamps: f(4),
        gated: f(6),
        supply: f(8),
        extra: f(10),
        loads: v[12],
        start: v[13],
        points: v[14] as usize,
        units,
        by_cycle,
    })
}

/// One chain run to do: its cache key, chain, condition, clocks and wires.
#[derive(Clone)]
pub struct Job<'a> {
    /// The cache key.
    pub key: String,
    /// The chain.
    pub chain: &'a Chain,
    /// Corner and temperature.
    pub cond: Cond,
    /// The clocks.
    pub t: Timing,
    /// The wires.
    pub wiring: Option<Wiring>,
}

/// Run `jobs` of flavor `f` through the cache, [`WORKERS`] at a time; a
/// run that cannot finish is recorded with its reason and left out. Each
/// job's cache key carries the [`fingerprint`] of its deck. The outcomes
/// come back with their job's index.
pub fn run_jobs(
    tools: &Path,
    cache: &mut Cache,
    f: Flavor,
    jobs: &[Job],
    log: Log,
) -> Result<Vec<(usize, Outcome)>, String> {
    let mut out = Vec::new();
    let mut todo = Vec::new();
    let mut keys = Vec::new();
    for (i, j) in jobs.iter().enumerate() {
        let b = vf::bench(tools, cache, f, j.cond)?;
        let body = deck(j.chain, &b.setup.pair, &j.t, j.wiring.as_ref());
        let key = format!("{} deck {:016x}", j.key, fingerprint(&body));
        keys.push(key.clone());
        if cache.error(&key).is_some() {
            continue;
        }
        let names = unit_names(j.chain);
        match cache.numbers(&key, || Err(String::new())) {
            Ok(v) => out.extend(from_numbers(&v, &names).map(|o| (i, o))),
            Err(_) if !cache.frozen() => todo.push((i, b, body)),
            Err(_) => {}
        }
    }
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| -> Result<(), String> {
        for _ in 0..WORKERS {
            let (tx, next, todo) = (tx.clone(), &next, &todo);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some((i, b, body)) = todo.get(n) else {
                        break;
                    };
                    let j = &jobs[*i];
                    let p = &b.setup.pair;
                    let r = run_deck(
                        b.tools(),
                        p,
                        j.cond.temp,
                        &j.t,
                        (j.chain, j.wiring.as_ref()),
                        body,
                    );
                    if tx.send((*i, r)).is_err() {
                        break;
                    }
                }
            }));
        }
        drop(tx);
        for (i, r) in rx {
            let k = &keys[i];
            match r {
                Ok(o) => {
                    log(&format!(
                        "{k}: own {:.3} aJ/cycle, used {:.3}, start {:.4}, {} points",
                        o.own() / o.cycles as f64 * 1e18,
                        o.used(),
                        o.start,
                        o.points
                    ));
                    cache.numbers(k, || Ok(to_numbers(&o)))?;
                    out.push((i, o));
                }
                Err(e) => {
                    log(&format!("{k}: ERROR {}", e.lines().next().unwrap_or("")));
                    cache.put_error(k, &e)?;
                }
            }
        }
        Ok(())
    })?;
    out.sort_by_key(|x| x.0);
    Ok(out)
}

/// The #17 wires of a chain with quantile `q`: every output takes the
/// AND's stage wire (as the latch pair and the CSWAP do in #290's pick
/// rule) with the #94 in-cell C at its near end; every rail share runs its
/// unit's width.
pub fn wiring(q: Quantile) -> Result<Wiring, String> {
    let rows = wire_nets::parse(NETS)?;
    let row = wire_preset::tau_row(TAU)?;
    let rc = Rc::asap7();
    let l = vfw::load(WIRE_LIKE, vfw::WireOpt::of(q), &row, &rows, &rc)?;
    Ok(Wiring {
        out: l.out,
        cell_c: l.cell_c,
        layer: rc.layer(RAIL_LAYER)?.clone(),
        q,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip_and_fingerprint() {
        let unit = |e: f64| Unit {
            track: 0.01,
            swing: 0.002,
            rule: 0.0003,
            energy: e,
            by_cycle: vec![[0.01, e / 2.0], [0.005, e / 2.0]],
        };
        let flow = |d: f64| Flow {
            delivered: d,
            returned: 0.9 * d,
        };
        let c = CycleEnergy {
            clocks: 1.0,
            clamps: 0.1,
            gated: 0.01,
            extra: 0.001,
            supply: 0.0001,
            loads: 0.2,
        };
        let o = Outcome {
            cycles: 2,
            clocks: flow(5e-15),
            clamps: flow(1e-16),
            gated: flow(1e-17),
            supply: flow(1e-18),
            extra: flow(1e-19),
            loads: 2e-17,
            start: 1e-4,
            points: 1234,
            units: vec![("a_".into(), unit(1e-16)), ("b_".into(), unit(2e-16))],
            by_cycle: vec![c, c],
        };
        let names = ["a_".to_string(), "b_".to_string()];
        assert_eq!(from_numbers(&to_numbers(&o), &names), Some(o.clone()));
        assert!(from_numbers(&to_numbers(&o), &names[..1]).is_none());
        assert!((o.per_cycle()[1] - 1.1111).abs() < 1e-12);
        // one changed character changes the key
        assert_ne!(
            fingerprint("N0 a b c 0 nmos"),
            fingerprint("N0 a b d 0 nmos")
        );
        assert_eq!(fingerprint(""), 0xcbf2_9ce4_8422_2325);
    }
}
