use super::{Metrics, Side, Value, input::Input};
use crate::analyze::{self, Analysis, Counts};
use crate::analyze_sites::{Lines, PcSites};
use crate::args::RunOpts;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_mir::cost::{self, CLASSES};
use std::collections::BTreeMap;

fn count(m: &mut Metrics, key: &str, n: u64) {
    m.insert(key.into(), Value::Count(n));
}

fn status(m: &mut Metrics, key: &str, s: impl Into<String>) {
    m.insert(key.into(), Value::Text(s.into()));
}

pub(super) fn measure(
    i: &Input,
    compiled: &stages::CompiledNative,
    vectors: &[RunOpts],
    opt: bool,
) -> Result<(Side, Vec<Analysis>), Exit> {
    let m = &compiled.module;
    let c = cost::infer(m);
    let mut side = Side::default();
    let names: BTreeMap<_, _> = std::iter::once((None, m.main.name.clone()))
        .chain(
            m.procs
                .iter()
                .enumerate()
                .map(|(k, p)| (Some(k), p.name.clone())),
        )
        .collect();
    let mut total = Some([0u64; cost::CLASS_COUNT]);
    for (id, name) in &names {
        let metrics = side.procedures.entry(name.clone()).or_default();
        for class in CLASSES {
            metrics.insert(format!("cost_{class}"), Value::Missing);
        }
        match c.of(*id) {
            Ok(events) => {
                status(metrics, "cost_status", "bounded");
                for (class, n) in CLASSES.iter().zip(events.0) {
                    count(metrics, &format!("cost_{class}"), n);
                }
                total = total.and_then(|mut sum| {
                    for (s, n) in sum.iter_mut().zip(events.0) {
                        *s = s.checked_add(n)?;
                    }
                    Some(sum)
                });
            }
            Err(u) => {
                status(metrics, "cost_status", "unbounded");
                status(metrics, "cost_reason", u.reason(m));
                total = None;
            }
        }
    }
    status(
        &mut side.totals,
        "cost_status",
        if total.is_some() {
            "bounded"
        } else {
            "unbounded"
        },
    );
    for (k, class) in CLASSES.iter().enumerate() {
        side.totals.insert(
            format!("cost_{class}"),
            total.map_or(Value::Missing, |e| Value::Count(e[k])),
        );
    }
    let mut memory = 0;
    for o in vectors {
        let s = stages::start(m, o)?;
        memory = memory.max((s.len() - m.vars.len()) as u32);
    }
    let b = stages::checked(m, |checked| stages::build_mem(checked, memory))?;
    let sites = PcSites::new(&b, m, &Lines::unmapped(m));
    for metrics in side.procedures.values_mut() {
        count(metrics, "pisa_words", 0);
    }
    for pc in 0..b.program.machine.prog.len() {
        let name = &names[&sites.at(pc as u32).0];
        if let Value::Count(n) = side
            .procedures
            .get_mut(name)
            .unwrap()
            .get_mut("pisa_words")
            .unwrap()
        {
            *n += 1;
        }
    }
    count(
        &mut side.totals,
        "pisa_words",
        b.program.machine.prog.len() as u64,
    );
    count(&mut side.totals, "static_memory_words", u64::from(memory));
    let mut analyses = Vec::new();
    for o in vectors {
        let (a, exit) = analyze::analyze_compiled(&i.display, &i.src, compiled, opt, o)?;
        if !matches!(exit, Exit::Ok | Exit::Stop | Exit::Limit | Exit::Trap) {
            return Err(fail(
                exit,
                format!("{}: execution could not be measured", i.display),
            ));
        }
        analyses.push(a);
    }
    Ok((side, analyses))
}

pub(super) fn dynamic(
    side: &mut Side,
    runs: &[Analysis],
    eligible: &[bool],
    ps: &recant_energy::Params,
) -> Result<(), Exit> {
    let tables =
        recant_core_model::energy::Tables::committed().map_err(|e| fail(Exit::Internal, e))?;
    let (lo, hi) = recant_energy::calibrate::span(&tables.baseline, "pj_per_instr", &[])
        .map_err(|e| fail(Exit::Internal, e))?;
    let cmos = (lo * 1e6, hi * 1e6);
    for level in ["rmir", "pisa"] {
        let mut steps = 0;
        let mut stopped = 0;
        let mut total_counts: Counts = [0; crate::profile::CLASS_COUNT];
        let mut own_steps: BTreeMap<String, u64> = BTreeMap::new();
        let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
        for (run, include) in runs.iter().zip(eligible) {
            let (profile, attribution) = if level == "rmir" {
                (&run.profile.rmir, &run.rmir)
            } else {
                (&run.profile.pisa, &run.pisa)
            };
            steps += profile.steps;
            stopped += u64::from(!profile.finished());
            if *include {
                add(&mut total_counts, &profile.classes);
            }
            for (id, name) in &run.names {
                let own = attribution.own.get(id).copied().unwrap_or_default();
                *own_steps.entry(name.clone()).or_default() += own.iter().sum::<u64>();
                if *include {
                    add(counts.entry(name.clone()).or_default(), &own);
                }
            }
        }
        count(&mut side.totals, &format!("{level}_steps"), steps);
        count(&mut side.totals, &format!("{level}_stopped_runs"), stopped);
        energy(
            &mut side.totals,
            level,
            &total_counts,
            ps,
            cmos,
            eligible.contains(&true),
        )?;
        for (name, metrics) in &mut side.procedures {
            count(
                metrics,
                &format!("{level}_steps"),
                own_steps.get(name).copied().unwrap_or(0),
            );
            energy(
                metrics,
                level,
                &counts.get(name).copied().unwrap_or_default(),
                ps,
                cmos,
                eligible.contains(&true),
            )?;
        }
    }
    Ok(())
}

fn add(to: &mut Counts, from: &Counts) {
    for (a, b) in to.iter_mut().zip(from) {
        *a += b;
    }
}

fn energy(
    m: &mut Metrics,
    level: &str,
    counts: &Counts,
    ps: &recant_energy::Params,
    cmos: (f64, f64),
    available: bool,
) -> Result<(), Exit> {
    let classes: Vec<_> = crate::profile::CLASSES
        .iter()
        .zip(counts)
        .map(|((_, n), c)| (*n, *c))
        .collect();
    let figure = recant_energy::estimate(
        ps,
        &classes,
        "forward",
        Some((1, recant_energy::Reference::Given)),
    )
    .map_err(|e| fail(Exit::Usage, e))?;
    let lo = figure
        .at
        .iter()
        .map(|a| a.ratio.lo)
        .fold(f64::INFINITY, f64::min)
        * cmos.0;
    let hi = figure.at.iter().map(|a| a.ratio.hi).fold(0.0, f64::max) * cmos.1;
    for (unit, scale) in [("aj", 1.0), ("nj", 1e-9)] {
        for (end, n) in [("lo", lo), ("hi", hi)] {
            m.insert(
                format!("{level}_energy_{unit}_{end}"),
                if available && n.is_finite() {
                    Value::Number(n * scale)
                } else {
                    Value::Missing
                },
            );
        }
    }
    status(
        m,
        &format!("{level}_calibration"),
        recant_energy::label(ps, &figure),
    );
    let tier = if available && counts[0] > 0 {
        analyze::estimate(ps, counts, None)
            .ok()
            .and_then(|e| analyze::tier(&e))
    } else {
        None
    };
    for (key, val) in [
        ("m_lo", tier.map(|(_, lo, _)| Value::Number(lo))),
        ("m_hi", tier.map(|(_, _, hi)| Value::Number(hi))),
        ("tier", tier.map(|(t, _, _)| Value::Text(t.name().into()))),
    ] {
        m.insert(format!("{level}_{key}"), val.unwrap_or(Value::Missing));
    }
    Ok(())
}
