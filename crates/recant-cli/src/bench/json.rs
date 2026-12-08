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

pub(super) fn json(r: &Report<'_>) -> String {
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
        "{{\"schema\":\"recant.bench.v1\",\"file\":{},\"mode\":{},\"engine\":{},\"variants\":{},\"warmup\":{},\"iterations\":{},\"results\":[{}],\"comparison\":[{}]}}\n",
        string(&a.file),
        string(a.mode()),
        string(a.engine_name()),
        string(variants),
        a.warmup,
        a.iterations,
        results.join(","),
        comparison.join(",")
    )
}
