#![doc = "`recant bench --engine native [--against REF.c]` (#1984): wall-clock runs of a program's native build, and of a C reference given the same input words as decimal arguments, whose `out [...]` line must equal the program's output."]

use super::args::{Args, Format};
use super::stats::{Stats, stats};
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_mir::ir::Module;
use recant_syntax::render::string;
use std::process::Command;
use std::time::Instant;

struct Timed {
    stats: Stats,
    output: Vec<u32>,
}

fn timed(a: &Args, mut once: impl FnMut() -> Result<Vec<u32>, String>) -> Result<Timed, String> {
    let mut samples = Vec::new();
    let mut output = Vec::new();
    for i in 0..a.warmup + a.iterations {
        let t = Instant::now();
        let out = once()?;
        let ns = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        if i >= a.warmup {
            samples.push(ns);
        }
        output = out;
    }
    Ok(Timed {
        stats: stats(samples, 0),
        output,
    })
}

fn reference_words(stdout: &[u8]) -> Result<Vec<u32>, String> {
    let text = String::from_utf8_lossy(stdout);
    let line = text.trim_end();
    let list = line
        .strip_prefix("out [")
        .and_then(|l| l.strip_suffix(']'))
        .ok_or_else(|| format!("the reference printed `{line}`, not `out [w, ...]`"))?;
    list.split(", ")
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.parse()
                .map_err(|e| format!("the reference word `{w}`: {e}"))
        })
        .collect()
}

fn reference(a: &Args, path: &str) -> Result<Timed, String> {
    let c = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let bin = crate::native_cache::binary(&c, false)?;
    let argv: Vec<String> = a.input.iter().map(u32::to_string).collect();
    timed(a, || {
        let o = Command::new(&bin)
            .args(&argv)
            .output()
            .map_err(|e| format!("{path}: {e}"))?;
        if !o.status.success() {
            return Err(format!("{path}: the reference exited with {}", o.status));
        }
        reference_words(&o.stdout)
    })
}

fn ms(ns: u64) -> String {
    format!("{:.3} ms", ns as f64 / 1e6)
}

fn ratio(n: u64, c: u64) -> f64 {
    n as f64 / c.max(1) as f64
}

fn json(a: &Args, name: &str, native: &Timed, reference: Option<&Timed>) -> String {
    let timing = |t: &Timed| {
        format!(
            "{{\"min_ns\":{},\"median_ns\":{},\"mean_ns\":{},\"max_ns\":{}}}",
            t.stats.min_ns, t.stats.median_ns, t.stats.mean_ns, t.stats.max_ns
        )
    };
    let (against, refs, ratios) = match (a.against.as_deref(), reference) {
        (Some(p), Some(r)) => (
            string(p),
            timing(r),
            format!(
                "{{\"min\":{:.4},\"median\":{:.4}}}",
                ratio(native.stats.min_ns, r.stats.min_ns),
                ratio(native.stats.median_ns, r.stats.median_ns)
            ),
        ),
        _ => ("null".into(), "null".into(), "null".into()),
    };
    let out: Vec<String> = native.output.iter().map(u32::to_string).collect();
    format!(
        "{{\"schema\":\"recant.bench.native.v1\",\"file\":{},\"against\":{against},\"iterations\":{},\"warmup\":{},\"native\":{},\"reference\":{refs},\"ratio\":{ratios},\"output\":[{}]}}\n",
        string(name),
        a.iterations,
        a.warmup,
        timing(native),
        out.join(",")
    )
}

fn human(a: &Args, name: &str, native: &Timed, reference: Option<&Timed>) -> String {
    let s = &native.stats;
    let mut o = format!(
        "native {name}: min {}, median {} ({} runs after {} warmup)\n",
        ms(s.min_ns),
        ms(s.median_ns),
        a.iterations,
        a.warmup
    );
    if let (Some(p), Some(r)) = (a.against.as_deref(), reference) {
        let c = &r.stats;
        o += &format!("C {p}: min {}, median {}\n", ms(c.min_ns), ms(c.median_ns));
        o += &format!(
            "native/C: min {:.3}, median {:.3}\n",
            ratio(s.min_ns, c.min_ns),
            ratio(s.median_ns, c.median_ns)
        );
    }
    o
}

pub(super) fn command(a: &Args, name: &str, m: &Module, start: &[u32]) -> Result<Exit, Exit> {
    stages::checked(m, |_| Ok(()))?;
    let mut program = crate::native_run::build(m).map_err(|e| fail(Exit::Compile, e))?;
    let native = timed(a, || {
        let (line, exit, _, out) = program.run(false, start, &a.input)?;
        match exit {
            Exit::Ok => Ok(out),
            _ => Err(format!("the native run stopped: {line}")),
        }
    })
    .map_err(|e| fail(Exit::Diagnostics, format!("{name}: {e}")))?;
    let reference = match &a.against {
        Some(p) => Some(reference(a, p).map_err(|e| fail(Exit::Diagnostics, e))?),
        None => None,
    };
    if let Some(r) = &reference
        && r.output != native.output
    {
        let why = format!(
            "{name}: the native output {:?} differs from the reference output {:?}",
            native.output, r.output
        );
        return Err(fail(Exit::Diagnostics, why));
    }
    let text = match a.format {
        Format::Json => json(a, name, &native, reference.as_ref()),
        _ => human(a, name, &native, reference.as_ref()),
    };
    stages::say(&text)?;
    Ok(Exit::Ok)
}
