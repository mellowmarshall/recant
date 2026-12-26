//! The runs of multi-stage 2LAL decks through the cache (issue #20): the
//! jobs, the cache key with the deck and calibrated model fingerprints
//! ([`run_key`]), the numbers stored, and the #17 wire model of a chain.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::bank_card_key::{bench_suffix, model_text};
use crate::clocks::Timing;
use crate::energy::Flow;
use crate::lal2_chain::{Chain, Wiring};
use crate::lal2_chain_run::{CycleEnergy, Outcome, Unit, deck, run_deck, tmax, unit_names};
use crate::lal2_wire::{Quantile, RAIL_LAYER, WIRE_LIKE};
use crate::lal2_wire_report::{NETS, TAU};
use crate::s2lal_bench;
use crate::s2lal_cache::Cache;
use crate::s2lal_sweep::Bench;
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

/// The cache key of a run with base `base`, deck `body`, and calibrated model
/// text `model` (from [`model_text`]): hashing both keeps `# decks:` hashes
/// topology-only while preventing cache reuse across model-card, `dvtshift`,
/// or `bsimcmg.osdi` changes.
pub fn run_key(base: &str, body: &str, model: &str) -> String {
    format!(
        "{base} deck {:016x} model {:016x}",
        fingerprint(body),
        fingerprint(model)
    )
}

/// The transient step is supplied outside the deck body. Keep the deck
/// fingerprint topology-only and include the exact step in the cache label.
pub(crate) fn transient_key(
    base: &str,
    body: &str,
    model: &str,
    step: f64,
) -> Result<String, String> {
    s2lal_bench::check_step(step)?;
    Ok(run_key(&format!("{base} tmax {step:e}"), body, model))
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
    /// The cache key base (the deck and calibrated model fingerprints are appended).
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

/// Build the body once and key the same body that goes to the simulator.
/// A caller's label need not include the flavor, temperature or supply.
pub(crate) fn plan_job(b: &Bench, f: Flavor, j: &Job) -> Result<(String, String), String> {
    vf::check_bench(b, f, j.cond)?;
    j.cond.check_transient(&j.t, tmax(&j.t))?;
    let body = deck(j.chain, &b.setup.pair, &j.t, j.wiring.as_ref());
    let base = format!(
        "{} {} {} {} {:e}{} {:?}{}",
        j.key,
        f.lib(),
        j.cond.label(),
        j.t.vdd,
        j.t.ramp,
        s2lal_bench::flat_suffix(&j.t),
        j.t.shape,
        bench_suffix(b)
    );
    let key = transient_key(&base, &body, &model_text(b.tools())?, tmax(&j.t))?;
    Ok((key, body))
}

/// Run `jobs` of flavor `f` through the cache, [`WORKERS`] at a time; a
/// run that cannot finish is recorded with its reason and left out. Each
/// job's cache key carries the [`fingerprint`] of its deck and of its
/// calibrated model text ([`run_key`], [`model_text`]). The outcomes come
/// back with their job's index.
pub fn run_jobs(
    tools: &Path,
    cache: &mut Cache,
    f: Flavor,
    jobs: &[Job],
    log: Log,
) -> Result<Vec<(usize, Outcome)>, String> {
    for j in jobs {
        j.cond.check_transient(&j.t, tmax(&j.t))?;
        if j.chain.cycles == 0
            || j.chain.cycles == usize::MAX
            || (j.chain.balanced && j.chain.symtree)
        {
            return Err("invalid chain cycles or gate configuration".into());
        }
        j.chain.check()?;
    }
    let mut out = Vec::new();
    let mut todo = Vec::new();
    let mut keys = Vec::new();
    for (i, j) in jobs.iter().enumerate() {
        let b = vf::bench(tools, cache, f, j.cond)?;
        let (key, body) = plan_job(&b, f, j)?;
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
        assert_ne!(
            fingerprint("N0 a b c 0 nmos"),
            fingerprint("N0 a b d 0 nmos")
        );
        assert_eq!(fingerprint(""), 0xcbf2_9ce4_8422_2325);
    }

    #[test]
    fn run_key_tracks_model_shift_card_osdi_and_cache_misses() {
        use crate::bank_card_key::sample_tools;
        use crate::calibration::{self, Shift};

        let dir = std::env::temp_dir().join(format!(
            "recant-chain-run-key-{}-{}",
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
        let alt_card = ss_card.replace("toxg=1.80e-9", "toxg=1.85e-9");

        let t_tt = sample_tools(&dir, "tt", &tt_card, b"osdi-a");
        let t_tt_same = sample_tools(&dir, "tt_same", &tt_card, b"osdi-a");
        let t_ss = sample_tools(&dir, "ss", &ss_card, b"osdi-a");
        let t_alt = sample_tools(&dir, "alt", &alt_card, b"osdi-a");
        let t_osdi = sample_tools(&dir, "osdi", &ss_card, b"osdi-b");

        let m_tt = model_text(&t_tt).expect("tt model_text");
        let m_tt_same = model_text(&t_tt_same).expect("tt_same model_text");
        let m_ss = model_text(&t_ss).expect("ss model_text");
        let m_alt = model_text(&t_alt).expect("alt model_text");
        let m_osdi = model_text(&t_osdi).expect("osdi model_text");
        let _ = std::fs::remove_dir_all(&dir);

        let base = "prefix SRAM 0.50 100p p50 SS -40";
        let body = "N0 a b c 0 nmos_sram";
        let k_tt = run_key(base, body, &m_tt);
        let k_tt_same = run_key(base, body, &m_tt_same);
        let k_ss = run_key(base, body, &m_ss);
        let k_alt = run_key(base, body, &m_alt);
        let k_osdi = run_key(base, body, &m_osdi);
        let k_body = run_key(base, "N0 a b d 0 nmos_sram", &m_ss);
        let k_legacy = format!("{base} deck {:016x}", fingerprint(body));

        assert_eq!(k_tt, k_tt_same);
        assert_eq!(
            k_tt,
            format!(
                "{base} deck {:016x} model {:016x}",
                fingerprint(body),
                fingerprint(&m_tt)
            )
        );
        let deck_prefix = format!("{base} deck {:016x} model ", fingerprint(body));
        assert!(k_ss.starts_with(&deck_prefix));
        assert_ne!(k_tt, k_ss);
        assert_ne!(k_ss, k_alt);
        assert_ne!(k_ss, k_osdi);
        assert_ne!(k_body, k_ss);
        assert!(k_body.ends_with(&format!(" model {:016x}", fingerprint(&m_ss))));

        let mut cache = Cache::open(None).expect("memory cache");
        cache
            .numbers(&k_legacy, || Ok(vec![0.0]))
            .expect("store legacy entry");
        cache
            .numbers(&k_tt, || Ok(vec![1.0, 2.0]))
            .expect("store tt entry");
        cache.freeze();
        assert_eq!(
            cache.numbers(&k_tt, || Err("miss".into())).expect("tt hit"),
            vec![1.0, 2.0]
        );
        assert!(cache.numbers(&k_ss, || Err("miss".into())).is_err());
    }
}
