//! The runs of issue #419's decks through the cache: a [`crate::lal2_chain`]
//! run as #20's ([`crate::lal2_chain_jobs`]: its checks, its outcome, the
//! deck and calibrated model fingerprints in the key), and each unit's share
//! of the energy the clocks deliver.
//!
//! **Delivered per unit.** #20's outcome has the clocks' delivered energy
//! only as a total over the sources. The front-end decks need it per block
//! (it is most of a logic stage's price at the top η), so each unit's
//! delivered energy is metered on its own clock taps: the integral of the
//! positive part of `v(rail) · i(tap)`, per cycle, over the 8 clocks and
//! the gated clocks (the clamps apart, as in #20). Two units that trade
//! charge through a rail in one instant each count their part, so the sum
//! over units is at least the sources' delivered energy; the report gives
//! both.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::bank_card_key::model_text;
use crate::clocks::{self, TICKS, Timing};
use crate::devices::Pair;
use crate::energy::{self, Table};
use crate::lal2_chain::{Built, Chain, Kind, Wave, Wiring, load_out};
use crate::lal2_chain_jobs::{from_numbers, run_key, to_numbers};
use crate::lal2_chain_run::{self as cr, Outcome, unit_names};
use crate::ngspice;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_tran::{col, transient};
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::Log;

/// One run to do.
#[derive(Clone)]
pub struct Job<'a> {
    /// The cache key base (the deck and calibrated model fingerprints are appended).
    pub key: String,
    /// The chain.
    pub chain: &'a Chain,
    /// Corner and temperature.
    pub cond: Cond,
    /// The flavor.
    pub flavor: Flavor,
    /// The clocks.
    pub t: Timing,
    /// The wires.
    pub wiring: Wiring,
    /// The run's estimated peak memory, bytes ([`ngspice::sized`]).
    pub bytes: u64,
}

/// A finished run: the outcome and each metered unit's delivered energy
/// per cycle (from cycle 1), in [`metered`] order.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The outcome of #20's checks.
    pub o: Outcome,
    /// Delivered energy per unit per cycle, joules.
    pub dlv: Vec<Vec<f64>>,
}

impl Run {
    /// Unit `name`'s delivered energy in cycle `c` (from 1).
    pub fn dlv_at(&self, chain: &Chain, name: &str, c: usize) -> f64 {
        let i = metered(chain).iter().position(|n| n == name);
        i.map_or(0.0, |i| self.dlv[i][c - 1])
    }
}

/// The units metered for delivered energy: every stage, then every load.
pub fn metered(chain: &Chain) -> Vec<String> {
    let mut v = unit_names(chain);
    v.extend(chain.loads.iter().map(|l| load_out(&l.from)));
    v
}

/// The clock rails of `chain`: the 8 clocks and its gated clocks.
fn clock_rails(chain: &Chain) -> Vec<String> {
    let mut v: Vec<String> = (0..TICKS)
        .map(|i| format!("{}{}", clocks::hat(i), chain.domain))
        .collect();
    let gated = chain
        .extras
        .iter()
        .filter(|e| matches!(e.1, Wave::Gated { .. }));
    v.extend(gated.map(|e| e.0.clone()));
    v
}

/// Each metered unit's delivered energy per cycle on `tab`.
pub fn delivered(
    tab: &Table,
    t: &Timing,
    chain: &Chain,
    built: &Built,
) -> Result<Vec<Vec<f64>>, String> {
    let time = col(tab, "time")?;
    let rails = clock_rails(chain);
    let mut out = Vec::new();
    for u in metered(chain) {
        let mut per = vec![0.0; chain.waves() - 1];
        for (_, rail, m) in built.taps.iter().filter(|x| x.0 == u) {
            if !rails.contains(rail) {
                continue;
            }
            let (v, i) = (
                col(tab, &format!("v({rail})"))?,
                col(tab, &format!("i({m})"))?,
            );
            for (c, e) in per.iter_mut().enumerate() {
                let (a, b) = ((c + 1) as f64 * t.cycle(), (c + 2) as f64 * t.cycle());
                *e += energy::integrate(time, v, i, 1.0, a, b).delivered;
            }
        }
        out.push(per);
    }
    Ok(out)
}

/// Run `body` (the deck of `j`'s chain, possibly edited) on the bench
/// `b` and check it against `j`'s chain.
pub fn simulate(
    b: &crate::s2lal_sweep::Bench,
    pair: &Pair,
    j: &Job,
    body: &str,
) -> Result<Run, String> {
    let cycles = j.chain.waves();
    let built = j.chain.build(pair, Some(&j.wiring));
    let v = cr::vectors(j.chain, &j.t, &built.taps);
    let title = format!(
        "2LAL front-end deck at {} V, ramp {:e} s",
        j.t.vdd, j.t.ramp
    );
    let tstop = cycles as f64 * j.t.cycle();
    let tab = ngspice::sized(j.bytes, || {
        transient(
            b.tools(),
            &title,
            j.cond.temp,
            j.t.vdd,
            body,
            tstop,
            cr::tmax(&j.t),
            &v,
        )
    })?;
    s2lal_checks::rails(&tab, &j.t, cycles)?;
    let o = cr::check(&tab, &j.t, j.chain, &built)?;
    let dlv = delivered(&tab, &j.t, j.chain, &built)?;
    Ok(Run { o, dlv })
}

/// Run `jobs` through `cache`, `workers` at a time, at most `limit` that
/// are not in the cache (a batch: the rest wait for the next call); a run
/// that cannot finish is recorded with its reason and left out. Each job's
/// primary key and `{key} dlv` sidecar carry the deck and calibrated model
/// fingerprints ([`run_key`], [`model_text`]). The runs come back with their
/// job's index.
pub fn run_jobs(
    tools: &Path,
    cache: &mut Cache,
    jobs: &[Job],
    workers: usize,
    limit: usize,
    log: Log,
) -> Result<Vec<(usize, Run)>, String> {
    let mut out = Vec::new();
    let mut todo = Vec::new();
    let mut keys = Vec::new();
    for (i, j) in jobs.iter().enumerate() {
        let b = vf::bench(tools, cache, j.flavor, j.cond)?;
        let body = cr::deck(j.chain, &b.setup.pair, &j.t, Some(&j.wiring));
        let model = model_text(b.tools())?;
        let key = run_key(&j.key, &body, &model);
        keys.push(key.clone());
        if cache.error(&key).is_some() {
            continue;
        }
        let (names, n) = (unit_names(j.chain), metered(j.chain).len());
        let o = cache.numbers(&key, || Err(String::new()));
        let d = cache.numbers(&format!("{key} dlv"), || Err(String::new()));
        match (o, d) {
            (Ok(o), Ok(d)) => {
                let o = from_numbers(&o, &names);
                let per = j.chain.waves() - 1;
                if let (Some(o), true) = (o, d.len() == n * per) {
                    let dlv = d.chunks(per).map(<[f64]>::to_vec).collect();
                    out.push((i, Run { o, dlv }));
                }
            }
            _ if !cache.frozen() => todo.push((i, b, body)),
            _ => {}
        }
    }
    todo.truncate(limit);
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| -> Result<(), String> {
        for _ in 0..workers {
            let (tx, next, todo) = (tx.clone(), &next, &todo);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some((i, b, body)) = todo.get(n) else {
                        break;
                    };
                    let r = simulate(b, &b.setup.pair, &jobs[*i], body);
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
                Ok(r) => {
                    log(&format!(
                        "{k}: own {:.3} aJ/cycle, used {:.3}, {} points",
                        r.o.own() / r.o.cycles as f64 * 1e18,
                        r.o.used(),
                        r.o.points
                    ));
                    cache.numbers(k, || Ok(to_numbers(&r.o)))?;
                    let flat: Vec<f64> = r.dlv.iter().flatten().copied().collect();
                    cache.numbers(&format!("{k} dlv"), || Ok(flat))?;
                    out.push((i, r));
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

/// The units of `chain` whose names start with any of `prefixes`, stages
/// and loads.
pub fn units_with(chain: &Chain, prefixes: &[&str]) -> Vec<String> {
    metered(chain)
        .into_iter()
        .filter(|n| prefixes.iter().any(|p| n.starts_with(p)))
        .collect()
}

/// Whether `s` is a stage of `chain` (not ideal).
pub fn is_stage(chain: &Chain, s: &str) -> bool {
    chain
        .get(s)
        .is_some_and(|x| matches!(x.kind, Kind::Stage { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_chain::{Load, Op, Signal};

    #[test]
    fn metered_units_and_clock_rails() {
        let sig = |name: &str, kind: Kind| Signal {
            name: name.into(),
            level: 1,
            kind,
            values: vec![Some(true); 3],
        };
        let stage = Kind::Stage {
            op: Op::Buf,
            fwd: vec!["a_".into()],
            rev: vec!["a2_".into()],
            gated: None,
        };
        let c = Chain {
            signals: vec![sig("a_", Kind::Driven), sig("q_", stage)],
            loads: vec![Load {
                from: "q_".into(),
                ph: 2,
            }],
            extras: vec![(
                "rd1".into(),
                Wave::Gated {
                    ph: 1,
                    cycles: vec![1],
                },
            )],
            cycles: 2,
            ..Chain::default()
        };
        assert_eq!(metered(&c), ["q_", "q_d"]);
        assert_eq!(clock_rails(&c)[7], "ph7");
        assert_eq!(clock_rails(&c)[8], "rd1");
        assert_eq!(units_with(&c, &["q"]), ["q_", "q_d"]);
        assert!(is_stage(&c, "q_") && !is_stage(&c, "a_"));
    }

    #[test]
    fn front_keys_and_dlv_sidecar_track_model_changes() {
        use crate::bank_card_key::sample_tools;
        use crate::calibration::{self, Shift};

        let dir = std::env::temp_dir().join(format!(
            "recant-front-run-key-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let base_card = ".model nmos_sram bsimcmg_va type=1\n+ toxg=1.80e-9\n+ dvtshift=0\n.model pmos_sram bsimcmg_va type=-1\n+ toxg=1.80e-9\n+ dvtshift=0\n";
        let tt_card = calibration::apply(
            base_card,
            &[
                Shift {
                    model: "nmos_sram",
                    dvtshift: 0.00028,
                },
                Shift {
                    model: "pmos_sram",
                    dvtshift: -0.00813,
                },
            ],
        )
        .expect("apply tt shift");
        let ss_card = calibration::apply(
            base_card,
            &[
                Shift {
                    model: "nmos_sram",
                    dvtshift: -0.01690,
                },
                Shift {
                    model: "pmos_sram",
                    dvtshift: -0.00483,
                },
            ],
        )
        .expect("apply ss shift");

        let t_tt = sample_tools(&dir, "tt", &tt_card, b"osdi-a");
        let t_ss = sample_tools(&dir, "ss", &ss_card, b"osdi-a");
        let t_osdi = sample_tools(&dir, "osdi", &ss_card, b"osdi-b");
        let m_tt = model_text(&t_tt).expect("tt model_text");
        let m_ss = model_text(&t_ss).expect("ss model_text");
        let m_osdi = model_text(&t_osdi).expect("osdi model_text");
        let _ = std::fs::remove_dir_all(&dir);

        let base = "front core SRAM 0.50 100p p50 SS -40 part0";
        let body = "N0 a b c 0 nmos_sram";
        let k_tt = run_key(base, body, &m_tt);
        let k_ss = run_key(base, body, &m_ss);
        let k_osdi = run_key(base, body, &m_osdi);
        let dlv_tt = format!("{k_tt} dlv");
        let dlv_ss = format!("{k_ss} dlv");
        let dlv_osdi = format!("{k_osdi} dlv");

        assert_ne!(k_tt, k_ss);
        assert_ne!(k_ss, k_osdi);
        assert_ne!(dlv_tt, dlv_ss);
        assert_ne!(dlv_ss, dlv_osdi);

        let mut cache = Cache::open(None).expect("memory cache");
        cache
            .numbers(&k_tt, || Ok(vec![1.0]))
            .expect("store tt outcome");
        cache
            .numbers(&dlv_tt, || Ok(vec![2.0]))
            .expect("store tt dlv");
        cache.freeze();
        assert_eq!(
            cache.numbers(&k_tt, || Err("miss".into())).expect("tt hit"),
            vec![1.0]
        );
        assert_eq!(
            cache
                .numbers(&dlv_tt, || Err("miss".into()))
                .expect("tt dlv hit"),
            vec![2.0]
        );
        assert!(cache.numbers(&k_ss, || Err("miss".into())).is_err());
        assert!(cache.numbers(&dlv_ss, || Err("miss".into())).is_err());
    }
}
