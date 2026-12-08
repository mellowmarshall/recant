#![doc = "Deterministic, bounded contract and reversible execution fuzzing without a solver."]

use crate::args_test::Engines;
use crate::exit::Exit;
use crate::stages;
use recant_ast::contracts::{Side, Subject, Term, Words};
use recant_ast::runs::Outcome;
use recant_syntax::contracts;
use recant_syntax::render::string;
use std::path::Path;

#[path = "fuzz_engine.rs"]
mod engine;
#[path = "fuzz_opt.rs"]
mod opt;
#[path = "fuzz_shrink.rs"]
mod shrink;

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
    };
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
        if seen.contains(a) {
            return Err(format!("{a} is given twice"));
        }
        seen.push(a.clone());
        if a == "--json" || a == "--opt" {
            out.json |= a == "--json";
            out.opt |= a == "--opt";
            continue;
        }
        if !matches!(
            a.as_str(),
            "--iterations" | "--seed" | "--engine" | "--max-steps" | "--replay"
        ) {
            return Err(format!("fuzz takes no flag {a}"));
        }
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        if a == "--replay" {
            out.replay = Some(
                v.split(',')
                    .map(recant_ast::runs::word)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("--replay: {e}"))?,
            );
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
    if out.replay.is_some() {
        out.iterations = 1;
    }
    Ok(out)
}

struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as u32
    }

    fn edge(i: u64) -> u32 {
        match i % 52 {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => u32::MAX,
            4 => i32::MIN as u32,
            5 => i32::MAX as u32,
            6..=37 => 1 << (i % 52 - 6),
            k => (k - 35) as u32,
        }
    }

    fn input(&mut self, attempt: u64, words: usize, zero: &[usize]) -> Vec<u32> {
        let mut input: Vec<u32> = (0..words)
            .map(|_| {
                if attempt < 52 {
                    Self::edge(attempt)
                } else if self.next().is_multiple_of(2) {
                    Self::edge(u64::from(self.next()))
                } else {
                    self.next()
                }
            })
            .collect();
        for &i in zero {
            input[i] = 0;
        }
        input
    }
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

fn store(input: &[u32], n: usize) -> String {
    let vars = Outcome::Ok(input[..n].to_vec()).to_string();
    if input.len() == n {
        vars
    } else {
        format!("{vars} m {}", Outcome::Ok(input[n..].to_vec()))
    }
}

struct Failure {
    fault: engine::Fault,
    input: Vec<u32>,
    run_line: String,
    replay_command: String,
}

fn report(a: &Args, checked: u32, skipped: u64, failure: Option<Failure>) -> String {
    let passed = failure.is_none() && checked == a.iterations;
    let engine = a.engine.name();
    if a.json {
        let failure = failure.map_or_else(
            || "null".into(),
            |f| {
                format!(
                    "{{\"property\":{},\"shrunk_input\":{:?},\"run_line\":{},\"detail\":{}}}",
                    string(f.fault.property),
                    f.input,
                    string(&f.run_line),
                    string(&format!("{}; replay: {}", f.fault.detail, f.replay_command))
                )
            },
        );
        format!(
            "{{\"passed\":{passed},\"seed\":{},\"iterations\":{},\"checked\":{checked},\"skipped_requires\":{skipped},\"engine\":\"{engine}\",\"max_steps\":{},\"opt\":{},\"replay\":{},\"failure\":{failure}}}\n",
            a.seed,
            a.iterations,
            a.max_steps,
            a.opt,
            a.replay
                .as_ref()
                .map_or_else(|| "null".into(), |ws| format!("{ws:?}"))
        )
    } else {
        let status = if passed { "PASS" } else { "FAIL" };
        let mut text = format!(
            "{status} seed={} iterations={} checked={checked} skipped_requires={skipped} engine={engine} max_steps={} opt={} replay={:?}\n",
            a.seed, a.iterations, a.max_steps, a.opt, a.replay
        );
        if let Some(f) = failure {
            let kind = if a.replay.is_some() {
                "replay"
            } else {
                "shrunk"
            };
            text += &format!(
                "{}: {}\n{kind} start store: {:?}\n{}\nreplay: {}\n",
                f.fault.property, f.fault.detail, f.input, f.run_line, f.replay_command
            );
        }
        text
    }
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let src = stages::read(&a.file)?;
    let contracted = contracts::parse_file(Path::new(&a.file), &src).map_err(|ds| {
        stages::report(&a.file, &ds, &src);
        Exit::Diagnostics
    })?;
    let sub = contracted.main_subject();
    let module = stages::module(&a.file, &src, false)?;
    let uses_memory = stages::uses_memory(&module);
    let msize =
        memory(&sub, (&a.file, &src), uses_memory).map_err(|e| stages::fail(Exit::Usage, e))?;
    let width = module.vars.len() + msize as usize;
    if let Some(input) = &a.replay
        && input.len() != width
    {
        return Err(stages::fail(
            Exit::Usage,
            format!("--replay has {} words; expected {width}", input.len()),
        ));
    }
    let optimized = a
        .opt
        .then(|| stages::module(&a.file, &src, true))
        .transpose()?;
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
            let mut generator = Generator(a.seed);
            let (mut checked, mut skipped) = (0, 0);
            let cap = u64::from(a.iterations) * 128 + 1024;
            let mut failure = None;
            for attempt in 0..cap {
                let mut input = a
                    .replay
                    .clone()
                    .unwrap_or_else(|| generator.input(attempt, width, &sub.zero));
                if a.replay.is_none() {
                    for &(index, count) in contracted.enum_tags() {
                        input[index] %= count;
                    }
                }
                if a.replay.is_none() && !requires(&sub, &input) {
                    skipped += 1;
                    continue;
                }
                checked += 1;
                if let Some(fault) = check(&input) {
                    let property = fault.property;
                    let input = if a.replay.is_some() {
                        input
                    } else {
                        shrink::shrink(input, |candidate| {
                            requires(&sub, candidate)
                                && check(candidate).is_some_and(|f| f.property == property)
                        })
                    };
                    let fault = check(&input).expect("shrinking preserves the failure");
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
                            store(start_slice, module.vars.len()),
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
                    failure = Some(Failure {
                        replay_command: replay_command.clone(),
                        fault,
                        input,
                        run_line,
                    });
                    break;
                }
                if checked == a.iterations {
                    break;
                }
            }
            if failure.is_none() && checked < a.iterations {
                failure = Some(Failure {
                    fault: engine::Fault {
                        property: "requires_exhausted",
                        detail: format!(
                            "attempt cap {cap} reached; requires admitted {checked}/{} inputs",
                            a.iterations
                        ),
                        result: String::new(),
                        horizon: false,
                        replay_only: true,
                    },
                    input: Vec::new(),
                    run_line: String::new(),
                    replay_command: opt::replay_command(a, None),
                });
            }
            let passed = failure.is_none();
            stages::say(&report(a, checked, skipped, failure))?;
            Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
        })
    })
}
