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

struct Reference<'a> {
    path: &'a str,
    bin: std::path::PathBuf,
    argv: Vec<String>,
}

impl Reference<'_> {
    fn words(&self, stdout: &[u8]) -> Result<Vec<u32>, String> {
        let path = self.path;
        let text = String::from_utf8_lossy(stdout);
        let line = text.lines().next().unwrap_or("");
        let list = line
            .strip_prefix("out [")
            .and_then(|l| l.strip_suffix(']'))
            .filter(|_| text.trim_end().lines().count() == 1)
            .ok_or_else(|| {
                format!("{path}: the reference printed `{line}`, not one `out [w, ...]` line")
            })?;
        list.split(", ")
            .filter(|w| !w.is_empty())
            .map(|w| {
                w.parse()
                    .map_err(|e| format!("{path}: the reference word `{w}`: {e}"))
            })
            .collect()
    }

    fn run(&self) -> Result<Vec<u32>, String> {
        let o = Command::new(&self.bin)
            .args(&self.argv)
            .output()
            .map_err(|e| format!("{}: {e}", self.path))?;
        if !o.status.success() {
            return Err(format!(
                "{}: the reference exited with {}",
                self.path, o.status
            ));
        }
        self.words(&o.stdout)
    }
}

fn reference<'a>(a: &Args, path: &'a str) -> Result<Reference<'a>, Exit> {
    let c = std::fs::read_to_string(path).map_err(|e| fail(Exit::Io, format!("{path}: {e}")))?;
    let bin = crate::native_cache::binary(&c, false)
        .map_err(|e| fail(Exit::Compile, format!("{path}: {e}")))?;
    let argv = a.input.iter().map(u32::to_string).collect();
    Ok(Reference { path, bin, argv })
}

fn sample(
    samples: &mut Vec<u64>,
    keep: bool,
    run: impl FnOnce() -> Result<Vec<u32>, String>,
) -> Result<Vec<u32>, String> {
    let t = Instant::now();
    let out = run()?;
    if keep {
        samples.push(u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
    Ok(out)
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
    let msize = crate::native_run::store_memory(m, start);
    let mut program = crate::native_run::build(m, msize).map_err(|e| fail(Exit::Compile, e))?;
    let reference = a.against.as_deref().map(|p| reference(a, p)).transpose()?;
    let diag = |e: String| fail(Exit::Diagnostics, format!("{name}: {e}"));
    let native = |p: &mut crate::native_run::Native| -> Result<Vec<u32>, String> {
        let (line, exit, _, out) = p.run(false, start, &a.input)?;
        match exit {
            Exit::Ok => Ok(out),
            _ => Err(format!("the native run stopped: {line}")),
        }
    };
    let want = native(&mut program).map_err(diag)?;
    if let Some(r) = &reference {
        let got = r.run().map_err(diag)?;
        if got != want {
            return Err(diag(format!(
                "the native output {want:?} differs from the reference output {got:?}"
            )));
        }
    }
    let (mut ns, mut cs) = (Vec::new(), Vec::new());
    for i in 0..a.warmup + a.iterations {
        let keep = i >= a.warmup;
        let out = sample(&mut ns, keep, || native(&mut program)).map_err(diag)?;
        let reference_out = match &reference {
            Some(r) => Some(sample(&mut cs, keep, || r.run()).map_err(diag)?),
            None => None,
        };
        if out != want || reference_out.is_some_and(|o| o != want) {
            return Err(diag("a timed run gave a different output".into()));
        }
    }
    let timed = |samples: Vec<u64>| Timed {
        stats: stats(samples, 0),
        output: want.clone(),
    };
    let (native, reference) = (timed(ns), reference.map(|_| timed(cs)));
    let text = match a.format {
        Format::Json => json(a, name, &native, reference.as_ref()),
        _ => human(a, name, &native, reference.as_ref()),
    };
    stages::say(&text)?;
    Ok(Exit::Ok)
}
