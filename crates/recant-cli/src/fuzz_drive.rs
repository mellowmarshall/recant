use super::report::{Failure, Tally};
use super::{Args, corpus, engine, opt, report, shrink, types};
use crate::args_test::Engines;
use crate::exit::Exit;
use crate::named_runs::Names;
use crate::named_store_render::decode;
use recant_ast::contracts::{Contracted, Side, Subject, Term, Words};
use recant_mir::ir::Module;
use recant_mir::wf;

pub(super) struct Stop(pub Exit, pub String);

pub(super) struct Found {
    pub tally: Tally,
    pub failure: Option<Failure>,
    pub args: Args,
}

pub(super) fn words<'a>(sub: &'a Subject, input: &'a [u32]) -> Words<'a> {
    let n = sub.program.vars.len();
    Words {
        names: &sub.program.vars,
        words: &input[..n],
        mem: &input[n..],
        arrays: &sub.arrays,
    }
}

pub(super) fn requires(sub: &Subject, input: &[u32]) -> bool {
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

fn memory(
    sub: &Subject,
    (file, src): (&str, &str),
    names: Option<&Names>,
    layout_err: Option<&str>,
    used: bool,
) -> Result<u32, String> {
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
    let lines = if !src.lines().any(crate::named_runs::named) {
        recant_ast::runs::runs(src)?
    } else if let Some(names) = names {
        crate::named_runs::runs_with_names(src, names)?
    } else if let Some(err) = layout_err {
        return Err(err.to_owned());
    } else {
        crate::named_runs::runs(file, src)?
    };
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

fn well_formed(m: &Module) -> Result<wf::Checked<'_>, Stop> {
    wf::check(m).map_err(|es| {
        let detail: Vec<String> = es.iter().map(|e| format!("R-MIR: {e}")).collect();
        Stop(
            Exit::Internal,
            format!(
                "the lowered R-MIR is not well formed (a compiler bug): {}",
                detail.join("; ")
            ),
        )
    })
}

fn build(c: &wf::Checked, msize: u32) -> Result<recant_backend::Compiled, Stop> {
    recant_backend::compile_mem(c, msize).map_err(|e| Stop(Exit::Compile, e.to_string()))
}

pub(super) fn run(
    a: &Args,
    src: &str,
    contracted: &Contracted,
    captured_layout: Option<recant_syntax::contracts::CapturedLayout>,
    imports: &recant_syntax::contracts::ImportSnapshot,
    module: &Module,
    optimized: Option<&Module>,
) -> Result<Found, Stop> {
    let usage = |e: String| Stop(Exit::Usage, e);
    let mut sub = contracted.main_subject();
    let uses_memory = crate::stages::uses_memory(module);
    let has_memory = uses_memory || sub.clauses.iter().any(|c| reads_memory(&c.term));
    let needs_names = a.named || !a.sets.is_empty() || a.named_replay.is_some();
    let (names, layout_err) = match captured_layout {
        Some(Ok(layout)) => (
            Some(Names::from_layout(layout, module).with_memory(has_memory)),
            None,
        ),
        Some(Err(ds)) => {
            let err = recant_syntax::render::human_all(&ds, src)
                .trim_end()
                .to_owned();
            if needs_names {
                return Err(Stop(Exit::Diagnostics, err));
            }
            (None, Some(err))
        }
        None => match Names::new_with(a.path(), src, module, &|p| imports.read(p)) {
            Ok(names) => (Some(names.with_memory(has_memory)), None),
            Err(e) if needs_names => return Err(Stop(Exit::Diagnostics, e)),
            Err(e) => (None, Some(e)),
        },
    };
    let msize = memory(
        &sub,
        (a.path(), src),
        names.as_ref(),
        layout_err.as_deref(),
        uses_memory,
    )
    .map_err(usage)?;
    let width = module.vars.len() + msize as usize;
    let layout = names.as_ref().map(|n| &n.layout);
    sub.zero = types::hidden_zero(&sub, layout, width);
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
        return Err(usage(format!(
            "--replay has {} words; expected {width}",
            input.len()
        )));
    }
    let seeds = match &a.corpus {
        Some(dir) => corpus::load(dir, width).map_err(usage)?,
        None => Vec::new(),
    };
    let cap = (a.max_attempts).unwrap_or(u64::from(a.iterations) * 128 + 1024);
    let mut tally = Tally {
        cap,
        ..Tally::default()
    };
    if let Some(f) = opt::zero_burn(a, optimized.unwrap_or(module)) {
        return Ok(Found {
            tally,
            failure: Some(f),
            args: a.clone(),
        });
    }
    let c = well_formed(module)?;
    let oc = well_formed(optimized.unwrap_or(module))?;
    let compiled = match a.engine {
        Engines::Mir => None,
        _ => Some(build(&c, msize)?),
    };
    let runner = engine::Runner::new(&c, compiled.as_ref(), &sub, a, uses_memory);
    let optimized_build = match a.opt && a.engine != Engines::Mir {
        true => Some(build(&oc, msize)?),
        false => None,
    };
    let optimized_runner = a
        .opt
        .then(|| engine::Runner::new(&oc, optimized_build.as_ref(), &sub, a, uses_memory));
    let check = |input: &[u32]| opt::check(&runner, optimized_runner.as_ref(), input);
    let found = |input: Vec<u32>, kind: &'static str, corpus_file| -> Result<Failure, Stop> {
        let fault = check(&input).expect("the failure reproduces");
        let replay_command = opt::replay_command(a, Some(&input));
        let start_slice = match uses_memory {
            true => &input[..],
            false => &input[..module.vars.len()],
        };
        let run_line = match fault.replay_only {
            true => replay_command.clone(),
            false => format!(
                "// run: {} -> {} with fuel {} with budget {}{}",
                report::store(start_slice, module.vars.len()),
                fault.result,
                a.max_steps,
                a.max_steps,
                match fault.horizon && !fault.result.starts_with("stop ") {
                    true => " with horizon",
                    false => "",
                }
            ),
        };
        let named = match (a.named, layout) {
            (true, Some(l)) => Some(
                decode(l, &module.vars, &input)
                    .map_err(|e| Stop(Exit::Internal, format!("--named: {e}")))?,
            ),
            _ => None,
        };
        Ok(Failure {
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
        let input = (a.replay.clone()).unwrap_or_else(|| types.input(&mut generator, attempt));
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
                .map_err(|e| Stop(Exit::Io, format!("--corpus {dir}: {e}")))?;
            tally.saved = Some(saved);
        }
        failure = Some(f);
    }
    if failure.is_none() && tally.checked < a.iterations {
        failure = Some(Failure {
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
    Ok(Found {
        tally,
        failure,
        args: a.clone(),
    })
}
