#![doc = "`recant bench --engine native [--against REF.c]` (#1984): runs of a program's native build, timed in CPU time (user plus system, #2122) and wall time, and of a C reference given the same input words as decimal arguments and run alternately with it, whose `out [...]` line must equal the program's output."]

use super::args::{Args, Format};
use super::stats::{Stats, stats};
use crate::cpu_time::{Spent, Timer};
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_mir::ir::Module;
use recant_syntax::render::string;
use std::process::Command;

struct Timed {
    cpu: Stats,
    wall: Stats,
}

impl Timed {
    fn of(spent: &[Spent]) -> Self {
        let ns = |f: fn(&Spent) -> u64| stats(spent.iter().map(f).collect(), 0);
        Timed {
            cpu: ns(|s| s.cpu_ns),
            wall: ns(|s| s.wall_ns),
        }
    }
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

    fn run(&self, timer: &Timer) -> Result<(Vec<u32>, Spent), String> {
        let mut cmd = Command::new(&self.bin);
        cmd.args(&self.argv);
        let (o, spent) = timer
            .output(&cmd)
            .map_err(|e| format!("{}: {e}", self.path))?;
        if !o.status.success() {
            return Err(format!(
                "{}: the reference exited with {}",
                self.path, o.status
            ));
        }
        Ok((self.words(&o.stdout)?, spent))
    }
}

fn reference<'a>(a: &Args, path: &'a str) -> Result<Reference<'a>, Exit> {
    let c = std::fs::read_to_string(path).map_err(|e| fail(Exit::Io, format!("{path}: {e}")))?;
    let bin = crate::native_cache::binary(&c, false)
        .map_err(|e| fail(Exit::Compile, format!("{path}: {e}")))?;
    let argv = a.input.iter().map(u32::to_string).collect();
    Ok(Reference { path, bin, argv })
}

fn ms(ns: u64) -> String {
    format!("{:.3} ms", ns as f64 / 1e6)
}

fn ratio(n: u64, c: u64) -> f64 {
    n as f64 / c.max(1) as f64
}

fn pair(f: impl Fn(&Stats) -> String, t: &Timed) -> String {
    format!("{{\"cpu\":{},\"wall\":{}}}", f(&t.cpu), f(&t.wall))
}

fn json(a: &Args, name: &str, output: &[u32], native: &Timed, reference: Option<&Timed>) -> String {
    let timing = |s: &Stats| {
        format!(
            "{{\"min_ns\":{},\"median_ns\":{},\"mean_ns\":{},\"max_ns\":{}}}",
            s.min_ns, s.median_ns, s.mean_ns, s.max_ns
        )
    };
    let (against, refs, ratios) = match (a.against.as_deref(), reference) {
        (Some(p), Some(r)) => {
            let of = |n: &Stats, c: &Stats| {
                format!(
                    "{{\"min\":{:.4},\"median\":{:.4}}}",
                    ratio(n.min_ns, c.min_ns),
                    ratio(n.median_ns, c.median_ns)
                )
            };
            let ratios = format!(
                "{{\"cpu\":{},\"wall\":{}}}",
                of(&native.cpu, &r.cpu),
                of(&native.wall, &r.wall)
            );
            (string(p), pair(timing, r), ratios)
        }
        _ => ("null".into(), "null".into(), "null".into()),
    };
    let out: Vec<String> = output.iter().map(u32::to_string).collect();
    format!(
        "{{\"schema\":\"recant.bench.native.v2\",\"file\":{},\"against\":{against},\"iterations\":{},\"warmup\":{},\"native\":{},\"reference\":{refs},\"ratio\":{ratios},\"output\":[{}]}}\n",
        string(name),
        a.iterations,
        a.warmup,
        pair(timing, native),
        out.join(",")
    )
}

fn line(t: &Timed) -> String {
    format!(
        "cpu min {}, median {}; wall min {}, median {}",
        ms(t.cpu.min_ns),
        ms(t.cpu.median_ns),
        ms(t.wall.min_ns),
        ms(t.wall.median_ns)
    )
}

fn human(a: &Args, name: &str, native: &Timed, reference: Option<&Timed>) -> String {
    let mut o = format!(
        "native {name}: {} ({} runs after {} warmup)\n",
        line(native),
        a.iterations,
        a.warmup
    );
    if let (Some(p), Some(r)) = (a.against.as_deref(), reference) {
        o += &format!("C {p}: {}\n", line(r));
        for (k, n, c) in [
            ("cpu", &native.cpu, &r.cpu),
            ("wall", &native.wall, &r.wall),
        ] {
            o += &format!(
                "native/C {k}: min {:.3}, median {:.3}\n",
                ratio(n.min_ns, c.min_ns),
                ratio(n.median_ns, c.median_ns)
            );
        }
    }
    o
}

pub(super) fn command(a: &Args, name: &str, m: &Module, start: &[u32]) -> Result<Exit, Exit> {
    stages::checked(m, |_| Ok(()))?;
    let msize = crate::native_run::store_memory(m, start);
    let mut program = crate::native_run::build(m, msize).map_err(|e| fail(Exit::Compile, e))?;
    let reference = a.against.as_deref().map(|p| reference(a, p)).transpose()?;
    let timer = Timer::new().map_err(|e| fail(Exit::Compile, e))?;
    let diag = |e: String| fail(Exit::Diagnostics, format!("{name}: {e}"));
    let mut native = || -> Result<(Vec<u32>, Spent), String> {
        let ((line, exit, _, out), spent) = program.run_timed(&timer, start, &a.input)?;
        match exit {
            Exit::Ok => Ok((out, spent)),
            _ => Err(format!("the native run stopped: {line}")),
        }
    };
    let (want, _) = native().map_err(diag)?;
    if let Some(r) = &reference {
        let (got, _) = r.run(&timer).map_err(diag)?;
        if got != want {
            return Err(diag(format!(
                "the native output {want:?} differs from the reference output {got:?}"
            )));
        }
    }
    let (mut ns, mut cs) = (Vec::new(), Vec::new());
    for i in 0..a.warmup + a.iterations {
        let (out, n) = native().map_err(diag)?;
        let c = reference
            .as_ref()
            .map(|r| r.run(&timer))
            .transpose()
            .map_err(diag)?;
        if out != want || c.as_ref().is_some_and(|(o, _)| *o != want) {
            return Err(diag("a timed run gave a different output".into()));
        }
        if i >= a.warmup {
            ns.push(n);
            cs.extend(c.map(|(_, s)| s));
        }
    }
    let native = Timed::of(&ns);
    let reference = reference.map(|_| Timed::of(&cs));
    let text = match a.format {
        Format::Json => json(a, name, &want, &native, reference.as_ref()),
        _ => human(a, name, &native, reference.as_ref()),
    };
    stages::say(&text)?;
    Ok(Exit::Ok)
}
