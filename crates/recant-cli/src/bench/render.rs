use super::stats::Delta;
use super::{Measured, Report, engine_name};
use crate::args::Engine;
use std::fmt::Write as _;

pub(super) fn unit(e: Engine) -> &'static str {
    match e {
        Engine::Mir => "steps",
        Engine::Emu => "cycles",
    }
}

#[doc = "The deterministic counts of `m`, named as the JSON names them."]
pub(super) fn rows(m: &Measured) -> Vec<(String, u64)> {
    let u = unit(m.engine);
    let c = &m.counts;
    let mut rows = vec![
        (format!("forward_{u}"), c.forward),
        (format!("backward_{u}"), c.backward),
        (format!("total_{u}"), c.total()),
    ];
    if m.engine == Engine::Emu {
        rows.push(("code_words".into(), c.code_words));
        rows.push(("ancillas".into(), c.ancillas.into()));
        rows.push(("spills".into(), c.spills.into()));
    }
    rows.push(("burns".into(), c.burns));
    rows
}

fn ns(n: u64) -> String {
    let f = n as f64;
    match n {
        0..1_000 => format!("{n} ns"),
        1_000..1_000_000 => format!("{:.2} us", f / 1e3),
        1_000_000..1_000_000_000 => format!("{:.2} ms", f / 1e6),
        _ => format!("{:.2} s", f / 1e9),
    }
}

fn rate(r: Option<f64>) -> String {
    r.map_or_else(|| "-".into(), |r| format!("{r:.0}"))
}

fn pct(p: Option<f64>) -> String {
    p.map_or_else(|| "-".into(), |p| format!("{p:+.2}%"))
}

fn speedup(s: Option<f64>) -> String {
    s.map_or_else(|| "-".into(), |s| format!("{s:.3}x"))
}

pub(super) fn human(r: &Report<'_>) -> String {
    let a = r.a;
    let mut o = String::new();
    let _ = writeln!(o, "recant bench {}", a.file);
    for (k, v) in [
        ("mode", a.mode().to_string()),
        ("engine", a.engine_name().to_string()),
        ("warmup", a.warmup.to_string()),
        ("iterations", a.iterations.to_string()),
    ] {
        let _ = writeln!(o, "  {k:<12}{v}");
    }
    for m in &r.results {
        let _ = writeln!(o, "\n{} {}", m.variant, engine_name(m.engine));
        for (k, v) in rows(m) {
            let _ = writeln!(o, "  {k:<16}{v}");
        }
        let s = &m.stats;
        let _ = writeln!(
            o,
            "  {:<16}min {}  median {}  mean {}  p95 {}  max {}",
            "latency",
            ns(s.min_ns),
            ns(s.median_ns),
            ns(s.mean_ns),
            ns(s.p95_ns),
            ns(s.max_ns)
        );
        let _ = writeln!(
            o,
            "  {:<16}{} iters/s  {} {}/s",
            "throughput",
            rate(s.iters_per_sec),
            rate(s.steps_per_sec),
            unit(m.engine)
        );
    }
    for (e, d) in &r.deltas {
        let u = unit(*e);
        let _ = writeln!(o, "\ncomparison {} (opt - baseline)", engine_name(*e));
        let _ = writeln!(
            o,
            "  {:<16}{} -> {}  ({:+}, {})",
            format!("total_{u}"),
            d.steps_baseline,
            d.steps_opt,
            d.steps_delta,
            pct(d.steps_delta_pct)
        );
        if let Some((b, op, dd, p)) = d.code_words {
            let _ = writeln!(o, "  {:<16}{b} -> {op}  ({dd:+}, {})", "code_words", pct(p));
        }
        let _ = writeln!(o, "  {:<16}{}", "speedup", speedup(d.speedup));
    }
    o
}

fn cell(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('`', "'")
}

pub(super) fn markdown(r: &Report<'_>) -> String {
    let a = r.a;
    let mut o = format!("## recant bench `{}`\n\n", cell(&a.file));
    let _ = writeln!(
        o,
        "Mode: {} | Engine: {} | Warmup: {} | Iterations: {}\n",
        a.mode(),
        a.engine_name(),
        a.warmup,
        a.iterations
    );
    o += "| Variant | Engine | Forward | Backward | Total | Burns | Code words | Ancillas | Spills | Min | Median | Mean | p95 | Max | Iter/s | Steps/s |\n";
    o += "|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|\n";
    for m in &r.results {
        let (c, s) = (&m.counts, &m.stats);
        let emu = |v: u64| match m.engine {
            Engine::Emu => v.to_string(),
            Engine::Mir => "-".into(),
        };
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            m.variant,
            engine_name(m.engine),
            c.forward,
            c.backward,
            c.total(),
            c.burns,
            emu(c.code_words),
            emu(c.ancillas.into()),
            emu(c.spills.into()),
            ns(s.min_ns),
            ns(s.median_ns),
            ns(s.mean_ns),
            ns(s.p95_ns),
            ns(s.max_ns),
            rate(s.iters_per_sec),
            rate(s.steps_per_sec)
        );
    }
    if !r.deltas.is_empty() {
        o += "\n| Engine | Baseline | Opt | Delta | Delta % | Code words delta | Speedup |\n";
        o += "|---|--:|--:|--:|--:|--:|--:|\n";
        for (e, d) in &r.deltas {
            let _ = writeln!(o, "{}", comparison_row(*e, d));
        }
    }
    o
}

fn comparison_row(e: Engine, d: &Delta) -> String {
    let code = d.code_words.map_or_else(
        || "-".to_string(),
        |(_, _, dd, p)| format!("{dd:+} ({})", pct(p)),
    );
    format!(
        "| {} | {} | {} | {:+} | {} | {code} | {} |",
        engine_name(e),
        d.steps_baseline,
        d.steps_opt,
        d.steps_delta,
        pct(d.steps_delta_pct),
        speedup(d.speedup)
    )
}
