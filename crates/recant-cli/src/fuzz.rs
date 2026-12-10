#![doc = "Deterministic, bounded contract and reversible execution fuzzing without a solver."]

use crate::args_test::Engines;
use crate::exit::Exit;
use crate::named_runs::Names;
use crate::named_store::Set;
use crate::named_store_render::decode;
use crate::stages;
use recant_ast::contracts::{Side, Subject, Term, Words};
use recant_syntax::contracts;
use std::path::Path;

#[path = "fuzz_corpus.rs"]
mod corpus;
#[path = "fuzz_engine.rs"]
mod engine;
#[path = "fuzz_enums.rs"]
mod enums;
#[path = "fuzz_opt.rs"]
mod opt;
#[path = "fuzz_report.rs"]
mod report;
#[path = "fuzz_shrink.rs"]
mod shrink;
#[path = "fuzz_types.rs"]
mod types;

#[doc = "The fuzz command's input, deterministic seed, bounds and output format."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    file: String,
    iterations: u32,
    seed: u64,
    engine: Engines,
    max_steps: u32,
    json: bool,
    opt: bool,
    replay: Option<Vec<u32>>,
    named_replay: Option<String>,
    sets: Vec<Set>,
    named: bool,
    corpus: Option<String>,
    no_shrink: bool,
    max_attempts: Option<u64>,
    zero_burn: bool,
}

pub(crate) fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        file: String::new(),
        iterations: 256,
        seed: 0x5245_4341_4e54_0001,
        engine: Engines::Both,
        max_steps: 100_000,
        json: false,
        opt: false,
        replay: None,
        named_replay: None,
        sets: Vec::new(),
        named: false,
        corpus: None,
        no_shrink: false,
        max_attempts: None,
        zero_burn: false,
    };
    let mut sets = Vec::new();
    let mut file = None;
    let mut seen = Vec::new();
    let mut files_only = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" && !files_only {
            files_only = true;
            continue;
        }
        if files_only || !a.starts_with('-') || a == "-" {
            if file.replace(a.clone()).is_some() {
                return Err(format!("a second file {a}"));
            }
            continue;
        }
        if a == "--set" {
            sets.push(it.next().ok_or("--set needs a value")?.clone());
            continue;
        }
        if seen.contains(a) {
            return Err(format!("{a} is given twice"));
        }
        seen.push(a.clone());
        if matches!(
            a.as_str(),
            "--json" | "--opt" | "--named" | "--no-shrink" | "--zero-burn"
        ) {
            out.json |= a == "--json";
            out.zero_burn |= a == "--zero-burn";
            out.opt |= a == "--opt";
            out.named |= a == "--named";
            out.no_shrink |= a == "--no-shrink";
            continue;
        }
        if !matches!(
            a.as_str(),
            "--iterations"
                | "--seed"
                | "--engine"
                | "--max-steps"
                | "--replay"
                | "--corpus"
                | "--max-attempts"
        ) {
            return Err(format!("fuzz takes no flag {a}"));
        }
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        if a == "--replay" && v.trim_start().starts_with('{') {
            out.named_replay = Some(v.clone());
            continue;
        }
        if a == "--replay" {
            out.replay = Some(
                v.split(',')
                    .map(recant_ast::runs::word)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("--replay: {e}"))?,
            );
            continue;
        }
        if a == "--corpus" {
            if v.is_empty() {
                return Err("--corpus needs a directory".into());
            }
            out.corpus = Some(v.clone());
            continue;
        }
        if a == "--engine" {
            out.engine = match v.as_str() {
                "mir" => Engines::Mir,
                "emu" => Engines::Emu,
                "both" => Engines::Both,
                _ => return Err(format!("unknown engine {v}: mir, emu or both")),
            };
            continue;
        }
        let n = match v.strip_prefix("0x").or(v.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => v.parse(),
        }
        .map_err(|_| format!("{a} needs an unsigned integer"))?;
        if a == "--seed" {
            out.seed = n;
        } else if a == "--max-attempts" {
            if n == 0 {
                return Err("--max-attempts needs at least 1".into());
            }
            out.max_attempts = Some(n);
        } else {
            let n = u32::try_from(n)
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("{a} needs an integer in 1..=4294967295"))?;
            match a.as_str() {
                "--iterations" => out.iterations = n,
                _ => out.max_steps = n,
            }
        }
    }
    out.file = file.ok_or("no input file")?;
    out.sets = crate::named_store::sets(sets.iter().map(String::as_str), false)?;
    let replay = out.replay.is_some() || out.named_replay.is_some();
    let conflicts = [
        ("--set", !out.sets.is_empty()),
        ("--corpus", out.corpus.is_some()),
        ("--no-shrink", out.no_shrink),
        ("--max-attempts", out.max_attempts.is_some()),
    ];
    if let Some((flag, _)) = conflicts.iter().find(|(_, used)| replay && *used) {
        return Err(format!("{flag} cannot be combined with --replay"));
    }
    if replay {
        out.iterations = 1;
    }
    Ok(out)
}

fn words<'a>(sub: &'a Subject, input: &'a [u32]) -> Words<'a> {
    let n = sub.program.vars.len();
    Words {
        names: &sub.program.vars,
        words: &input[..n],
        mem: &input[n..],
        arrays: &sub.arrays,
    }
}

fn requires(sub: &Subject, input: &[u32]) -> bool {
    let entry = words(sub, input);
    sub.clauses
        .iter()
        .filter(|c| c.side == Side::Requires)
        .all(|c| c.holds(&entry, &entry) == Some(true))
}

fn reads_memory(t: &Term) -> bool {
    match t {
        Term::Mem(_) | Term::Elem(..) | Term::OldElem(..) => true,
        Term::Bin(_, a, b) => reads_memory(a) || reads_memory(b),
        Term::Not(a) | Term::Shift(_, a, _) => reads_memory(a),
        _ => false,
    }
}

fn memory(sub: &Subject, (file, src): (&str, &str), used: bool) -> Result<u32, String> {
    let declared = sub
        .arrays
        .iter()
        .map(|r| r.base.saturating_add(r.len))
        .max();
    if let Some(n) = declared {
        return Ok(n);
    }
    let used = used || sub.clauses.iter().any(|c| reads_memory(&c.term));
    if !used {
        return Ok(0);
    }
    let lines = crate::named_runs::runs(file, src)?;
    lines
        .iter()
        .find_map(|r| {
            r.start
                .len()
                .checked_sub(sub.program.vars.len())
                .filter(|n| *n > 0)
        })
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| "the program uses raw memory: state its size with a // run: line".into())
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let src = stages::read(&a.file)?;
    let contracted = contracts::parse_file(Path::new(&a.file), &src).map_err(|ds| {
        stages::report(&a.file, &ds, &src);
        Exit::Diagnostics
    })?;
    let mut sub = contracted.main_subject();
    let module = stages::module(&a.file, &src, false)?;
    let uses_memory = stages::uses_memory(&module);
    let has_memory = uses_memory || sub.clauses.iter().any(|c| reads_memory(&c.term));
    let msize =
        memory(&sub, (&a.file, &src), uses_memory).map_err(|e| stages::fail(Exit::Usage, e))?;
    let width = module.vars.len() + msize as usize;
    let needs_names = a.named || !a.sets.is_empty() || a.named_replay.is_some();
    let names = match Names::new(&a.file, &src, &module) {
        Ok(names) => Some(names.with_memory(has_memory)),
        Err(e) if needs_names => return Err(stages::fail(Exit::Diagnostics, e)),
        Err(_) => None,
    };
    let layout = names.as_ref().map(|n| &n.layout);
    sub.zero = types::hidden_zero(&sub, layout, width);
    let usage = |e: String| stages::fail(Exit::Usage, e);
    let mut resolved = a.clone();
    if let (Some(spec), Some(names)) = (&a.named_replay, &names) {
        resolved.replay = Some(types::named_replay(names, spec, width).map_err(usage)?);
    }
    let a = &resolved;
    let pins = match layout {
        Some(l) => types::pins(l, &module.vars, &a.sets, has_memory, width)
            .map_err(|e| usage(format!("--set {e}")))?,
        None => Vec::new(),
    };
    let types = types::Types::new(
        width,
        layout,
        &module.vars,
        &sub.zero,
        contracted.enum_tags(),
        pins,
    );
    if let Some(input) = &a.replay
        && input.len() != width
    {
        return Err(stages::fail(
            Exit::Usage,
            format!("--replay has {} words; expected {width}", input.len()),
        ));
    }
    let seeds = match &a.corpus {
        Some(dir) => corpus::load(dir, width).map_err(usage)?,
        None => Vec::new(),
    };
    let optimized = a
        .opt
        .then(|| stages::module(&a.file, &src, true))
        .transpose()?;
    let cap = (a.max_attempts).unwrap_or(u64::from(a.iterations) * 128 + 1024);
    if let Some(f) = opt::zero_burn(a, optimized.as_ref().unwrap_or(&module)) {
        let tally = report::Tally {
            cap,
            ..report::Tally::default()
        };
        stages::say(&report::text(a, &tally, Some(f)))?;
        return Ok(Exit::Diagnostics);
    }
    stages::checked(&module, |c| {
        stages::checked(optimized.as_ref().unwrap_or(&module), |oc| {
            let compiled = if a.engine == Engines::Mir {
                None
            } else {
                Some(stages::build_mem(c, msize)?)
            };
            let runner = engine::Runner::new(c, compiled.as_ref(), &sub, a, uses_memory);
            let optimized_build = if a.opt && a.engine != Engines::Mir {
                Some(stages::build_mem(oc, msize)?)
            } else {
                None
            };
            let optimized_runner = a
                .opt
                .then(|| engine::Runner::new(oc, optimized_build.as_ref(), &sub, a, uses_memory));
            let check = |input: &[u32]| opt::check(&runner, optimized_runner.as_ref(), input);
            let found = |input: Vec<u32>,
                         kind: &'static str,
                         corpus_file|
             -> Result<report::Failure, Exit> {
                let fault = check(&input).expect("the failure reproduces");
                let replay_command = opt::replay_command(a, Some(&input));
                let start_slice = if uses_memory {
                    &input[..]
                } else {
                    &input[..module.vars.len()]
                };
                let run_line = if fault.replay_only {
                    replay_command.clone()
                } else {
                    format!(
                        "// run: {} -> {} with fuel {} with budget {}{}",
                        report::store(start_slice, module.vars.len()),
                        fault.result,
                        a.max_steps,
                        a.max_steps,
                        if fault.horizon && !fault.result.starts_with("stop ") {
                            " with horizon"
                        } else {
                            ""
                        }
                    )
                };
                let named = match (a.named, layout) {
                    (true, Some(l)) => Some(
                        decode(l, &module.vars, &input)
                            .map_err(|e| stages::fail(Exit::Internal, format!("--named: {e}")))?,
                    ),
                    _ => None,
                };
                Ok(report::Failure {
                    replay_command,
                    fault,
                    input,
                    run_line,
                    named,
                    kind,
                    shrunk: kind == "shrunk",
                    corpus_file,
                })
            };
            let mut tally = report::Tally {
                cap,
                ..report::Tally::default()
            };
            let mut failure = None;
            for (path, words) in &seeds {
                if !types.admits(words) {
                    continue;
                }
                if !requires(&sub, words) {
                    tally.skipped += 1;
                    continue;
                }
                tally.replayed += 1;
                if check(words).is_some() {
                    failure = Some(found(words.clone(), "corpus", Some(path.clone()))?);
                    break;
                }
            }
            let mut generator = types::Generator(a.seed);
            for attempt in 0..tally.cap {
                if failure.is_some() || tally.checked == a.iterations {
                    break;
                }
                let input =
                    (a.replay.clone()).unwrap_or_else(|| types.input(&mut generator, attempt));
                if a.replay.is_none() && !requires(&sub, &input) {
                    tally.skipped += 1;
                    continue;
                }
                tally.checked += 1;
                let Some(fault) = check(&input) else {
                    continue;
                };
                let kind = match (a.replay.is_some(), a.no_shrink) {
                    (true, _) => "replay",
                    (false, true) => "raw",
                    (false, false) => "shrunk",
                };
                let input = match kind {
                    "shrunk" => shrink::shrink(input, &types, |candidate| {
                        requires(&sub, candidate)
                            && check(candidate).is_some_and(|f| f.property == fault.property)
                    }),
                    _ => input,
                };
                let f = found(input, kind, None)?;
                if let Some(dir) = &a.corpus {
                    let saved = corpus::save(dir, f.fault.property, a.seed, &f.input)
                        .map_err(|e| stages::fail(Exit::Io, format!("--corpus {dir}: {e}")))?;
                    tally.saved = Some(saved);
                }
                failure = Some(f);
            }
            if failure.is_none() && tally.checked < a.iterations {
                failure = Some(report::Failure {
                    named: None,
                    fault: engine::Fault {
                        property: "requires_exhausted",
                        detail: format!(
                            "attempt cap {} reached; requires admitted {}/{} inputs",
                            tally.cap, tally.checked, a.iterations
                        ),
                        result: String::new(),
                        horizon: false,
                        replay_only: true,
                    },
                    input: Vec::new(),
                    run_line: String::new(),
                    replay_command: opt::replay_command(a, None),
                    kind: "shrunk",
                    shrunk: false,
                    corpus_file: None,
                });
            }
            let passed = failure.is_none();
            stages::say(&report::text(a, &tally, failure))?;
            Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
        })
    })
}
