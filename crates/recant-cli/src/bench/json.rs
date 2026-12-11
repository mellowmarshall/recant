use super::baseline::{Compared, Metric};
use super::render::{rows, unit};
use super::{Measured, Report, engine_name};
use recant_syntax::render::string;

fn num(v: Option<f64>) -> String {
    match v {
        Some(f) if f.is_finite() => format!("{f:.3}"),
        _ => "null".into(),
    }
}

fn result(m: &Measured) -> String {
    let counts: Vec<String> = rows(m)
        .into_iter()
        .map(|(k, v)| format!("{}:{v}", string(&k)))
        .collect();
    let s = &m.stats;
    format!(
        "{{\"variant\":{},\"engine\":{},\"counts\":{{{}}},\"timing\":{{\"min_ns\":{},\"median_ns\":{},\"mean_ns\":{},\"p95_ns\":{},\"max_ns\":{},\"iters_per_sec\":{},\"steps_per_sec\":{}}}}}",
        string(m.variant),
        string(engine_name(m.engine)),
        counts.join(","),
        s.min_ns,
        s.median_ns,
        s.mean_ns,
        s.p95_ns,
        s.max_ns,
        num(s.iters_per_sec),
        num(s.steps_per_sec)
    )
}

#[doc = "The `recant.bench.v1` snapshot `--save-baseline` writes: never a `baseline` field."]
pub(super) fn snapshot(r: &Report<'_>) -> String {
    format!("{}}}\n", object(r))
}

pub(super) fn json(r: &Report<'_>) -> String {
    match &r.baseline {
        None => snapshot(r),
        Some(c) => format!("{},\"baseline\":{}}}\n", object(r), baseline(c)),
    }
}

fn metric(m: &Metric, pct: bool) -> String {
    let p = match pct {
        true => format!(",\"delta_pct\":{}", num(m.delta_pct)),
        false => String::new(),
    };
    format!(
        "{{\"baseline\":{},\"current\":{},\"delta\":{}{p}}}",
        m.baseline, m.current, m.delta
    )
}

fn baseline(c: &Compared) -> String {
    let comparisons: Vec<String> = c
        .comparisons
        .iter()
        .map(|k| {
            let emu = |i: usize, pct: bool| {
                k.emu
                    .as_ref()
                    .map_or_else(|| "null".into(), |e| metric(&e[i], pct))
            };
            format!(
                "{{\"variant\":{},\"engine\":{},\"unit\":{},\"total\":{},\"burns\":{},\"code_words\":{},\"ancillas\":{},\"spills\":{},\"median_ns\":{{\"baseline\":{},\"current\":{},\"speedup\":{}}}}}",
                string(k.variant),
                string(engine_name(k.engine)),
                string(unit(k.engine)),
                metric(&k.total, true),
                metric(&k.burns, true),
                emu(0, true),
                emu(1, false),
                emu(2, false),
                k.median_ns.0,
                k.median_ns.1,
                num(k.speedup)
            )
        })
        .collect();
    let regressions: Vec<String> = c
        .regressions
        .iter()
        .map(|g| {
            format!(
                "{{\"variant\":{},\"engine\":{},\"metric\":{},\"baseline\":{},\"current\":{},\"delta\":{},\"delta_pct\":{}}}",
                string(g.variant),
                string(engine_name(g.engine)),
                string(&g.metric),
                g.baseline,
                g.current,
                g.delta,
                num(g.delta_pct)
            )
        })
        .collect();
    format!(
        "{{\"file\":{},\"threshold_pct\":{},\"passed\":{},\"comparisons\":[{}],\"regressions\":[{}]}}",
        string(&c.file),
        num(c.threshold),
        c.regressions.is_empty(),
        comparisons.join(","),
        regressions.join(",")
    )
}

fn object(r: &Report<'_>) -> String {
    let a = r.a;
    let results: Vec<String> = r.results.iter().map(result).collect();
    let comparison: Vec<String> = r
        .deltas
        .iter()
        .map(|(e, d)| {
            let code = d.code_words.map_or_else(
                || "null".to_string(),
                |(b, o, dd, p)| {
                    format!(
                        "{{\"baseline\":{b},\"opt\":{o},\"delta\":{dd},\"delta_pct\":{}}}",
                        num(p)
                    )
                },
            );
            format!(
                "{{\"engine\":{},\"unit\":{},\"baseline\":{},\"opt\":{},\"delta\":{},\"delta_pct\":{},\"code_words\":{code},\"speedup\":{}}}",
                string(engine_name(*e)),
                string(unit(*e)),
                d.steps_baseline,
                d.steps_opt,
                d.steps_delta,
                num(d.steps_delta_pct),
                num(d.speedup)
            )
        })
        .collect();
    let variants = match a.variants {
        super::Variants::Baseline => "baseline",
        super::Variants::Opt => "opt",
        super::Variants::Compare => "compare",
    };
    format!(
        "{{\"schema\":\"recant.bench.v1\",\"file\":{},\"mode\":{},\"engine\":{},\"variants\":{},\"warmup\":{},\"iterations\":{},\"results\":[{}],\"comparison\":[{}]",
        string(a.path()),
        string(a.mode()),
        string(a.engine_name()),
        string(variants),
        a.warmup,
        a.iterations,
        results.join(","),
        comparison.join(",")
    )
}
