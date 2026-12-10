#![doc = "`recant bench`: verified, timed executions of a program on R-MIR and PISA-T, with an optional optimizer comparison."]

use crate::args::{Engine, RunOpts};
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_mir::ir::Module;
use recant_mir::wf;

#[doc = "The command line of `recant bench`."]
pub mod args;
mod baseline;
mod baseline_json;
mod json;
mod render;
mod run;
mod stats;

use args::{Args, Format, Variants};
use run::{Bench, Counts, Pass};
use stats::{Delta, Stats};

pub(crate) struct Measured {
    variant: &'static str,
    engine: Engine,
    counts: Counts,
    stats: Stats,
}

pub(crate) struct Report<'a> {
    a: &'a Args,
    results: Vec<Measured>,
    deltas: Vec<(Engine, Delta)>,
    baseline: Option<baseline::Compared>,
}

pub(crate) fn engine_name(e: Engine) -> &'static str {
    match e {
        Engine::Mir => "mir",
        Engine::Emu => "emu",
    }
}

#[doc = "Run `recant bench` as `a` says."]
pub fn command(a: &Args) -> Result<Exit, Exit> {
    let loaded = load_baseline(a)?;
    let src = stages::read(&a.file)?;
    let base = stages::module(&a.file, &src, a.variants == Variants::Opt)?;
    let named = |o: &RunOpts| crate::named_store::resolve(&a.file, &base, &a.sets, o);
    let start = stages::start(
        &base,
        &named(&RunOpts {
            store: a.store.clone(),
            backward: false,
            engine: Engine::Mir,
            fuel: a.fuel,
            budget: a.budget,
            steps: a.steps,
        })?,
    )?;
    let mut variants: Vec<(&'static str, Module)> = Vec::new();
    match a.variants {
        Variants::Baseline => variants.push(("baseline", base)),
        Variants::Opt => variants.push(("opt", base)),
        Variants::Compare => {
            let opt = crate::certify::optimized(&base);
            variants.push(("baseline", base));
            variants.push(("opt", opt));
        }
    }
    let checked = variants
        .iter()
        .map(|(_, m)| wf::check(m))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| {
            fail(
                Exit::Internal,
                "the lowered R-MIR is not well formed (a compiler bug)",
            )
        })?;
    if a.zero_burn {
        for (name, module) in &variants {
            let place = if a.variants == Variants::Compare {
                format!("{} ({name})", a.file)
            } else {
                a.file.clone()
            };
            crate::zero_burn_gate::refuse(&place, module)?;
        }
    }
    let mut benches = Vec::new();
    for ((name, _), c) in variants.iter().zip(&checked) {
        for &e in &a.engines {
            benches.push((*name, e, Bench::new(c, e, a, start.clone())?));
        }
    }
    let mut passes: Vec<Pass> = Vec::new();
    for (name, e, b) in &benches {
        let pass = b.exec().map_err(|why| {
            let at = format!("{} ({name}, {})", a.file, engine_name(*e));
            fail(Exit::Diagnostics, format!("{at}: {why}"))
        })?;
        passes.push(pass);
    }
    let engines = a.engines.len();
    if a.variants == Variants::Compare {
        for (i, e) in a.engines.iter().enumerate() {
            let (b, o) = (&passes[i], &passes[i + engines]);
            if b.forward != o.forward || b.output != o.output {
                let why = format!(
                    "{} ({}): the optimized run differs: baseline {:?} out {:?}, optimized {:?} out {:?}",
                    a.file,
                    engine_name(*e),
                    b.forward,
                    b.output,
                    o.forward,
                    o.output
                );
                return Err(fail(Exit::Diagnostics, why));
            }
        }
    }
    let results: Vec<Measured> = benches
        .iter()
        .zip(passes)
        .map(|((variant, engine, b), p)| {
            let samples = stats::time(b, a.warmup, a.iterations);
            Measured {
                variant,
                engine: *engine,
                stats: stats::stats(samples, p.counts.total()),
                counts: p.counts,
            }
        })
        .collect();
    let deltas = match a.variants {
        Variants::Compare => (0..engines)
            .map(|i| {
                let (b, o) = (&results[i], &results[i + engines]);
                let emu = b.engine == Engine::Emu;
                let d = stats::delta((&b.counts, &b.stats), (&o.counts, &o.stats), emu);
                (b.engine, d)
            })
            .collect(),
        _ => Vec::new(),
    };
    let threshold = a.fail_on_regression.map(|p| p.0);
    let baseline = loaded
        .map(|l| l.compare(&results, threshold))
        .transpose()
        .map_err(|why| fail(Exit::Diagnostics, why))?;
    let report = Report {
        a,
        results,
        deltas,
        baseline,
    };
    let text = match a.format {
        Format::Human => render::human(&report),
        Format::Markdown => render::markdown(&report),
        Format::Json => json::json(&report),
    };
    stages::say(&text)?;
    if let Some(c) = &report.baseline
        && c.threshold.is_some()
        && !c.regressions.is_empty()
    {
        let why = format!(
            "{} deterministic regression(s) against baseline {}",
            c.regressions.len(),
            c.file
        );
        return Ok(fail(Exit::Diagnostics, why));
    }
    if let Some(out) = &a.save_baseline {
        std::fs::write(out, json::snapshot(&report))
            .map_err(|e| fail(Exit::Io, format!("{out}: {e}")))?;
    }
    Ok(Exit::Ok)
}

fn load_baseline(a: &Args) -> Result<Option<baseline::Loaded>, Exit> {
    let Some(file) = &a.baseline else {
        return Ok(None);
    };
    let text = stages::read(file)?;
    let loaded =
        baseline::load(file, &text, a.mode()).map_err(|why| fail(Exit::Diagnostics, why))?;
    let names: &[&str] = match a.variants {
        Variants::Baseline => &["baseline"],
        Variants::Opt => &["opt"],
        Variants::Compare => &["baseline", "opt"],
    };
    let planned: Vec<(&str, Engine)> = names
        .iter()
        .flat_map(|v| a.engines.iter().map(move |e| (*v, *e)))
        .collect();
    loaded
        .require(&planned)
        .map_err(|why| fail(Exit::Diagnostics, why))?;
    Ok(Some(loaded))
}
