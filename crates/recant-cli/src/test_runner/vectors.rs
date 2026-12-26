use super::FileResult;
use crate::args_test::{Engines, TestCmd, TestFormat};
use crate::exit::Exit;
use crate::named_runs::{self, NO_MAIN, Names};
use crate::native_run::Native;
use crate::sarif;
use crate::stages;
use recant_ast::runs::{IoRun, Outcome, Run, runs_with_io};
use recant_backend::{Compiled, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::interp::{State, Stop, Streams, run_seen_io};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_syntax::contracts::CapturedLayout;
use recant_syntax::host_layout::Layout;
use std::collections::BTreeMap;

type Show<'a> = Option<(&'a Layout, &'a [String])>;

fn shown(show: Show<'_>, o: &Outcome) -> String {
    match (show, o) {
        (Some((layout, vars)), Outcome::Ok(ws)) => {
            crate::named_store_render::decode(layout, vars, ws)
                .map_or_else(|_| o.to_string(), |n| n.line())
        }
        _ => o.to_string(),
    }
}

fn inverse(r: &Run) -> Outcome {
    if r.horizon {
        Outcome::Stop(Stop::Horizon.name().into())
    } else {
        Outcome::Ok(r.start.clone())
    }
}

fn compare(
    show: Show<'_>,
    engine: &str,
    direction: &str,
    want: &Outcome,
    got: String,
) -> Result<(), String> {
    let raw_want = want.to_string();
    if got == raw_want {
        return Ok(());
    }
    let shown_got = match recant_ast::runs::outcome(&got) {
        Ok(o) if show.is_some() => shown(show, &o),
        _ => got.clone(),
    };
    let shown_want = shown(show, want);
    if shown_want == shown_got {
        return Err(format!(
            "{engine} {direction}: want {shown_want} (raw {raw_want}), got {shown_got} (raw {got})"
        ));
    }
    Err(format!(
        "{engine} {direction}: want {shown_want}, got {shown_got}"
    ))
}

pub(super) struct Target<'a> {
    pub checked: &'a Checked<'a>,
    pub compiled: BTreeMap<u32, Result<Compiled, String>>,
    pub native: Option<Result<Native, String>>,
    pub memory: u32,
    pub mir: &'static str,
    pub emu: &'static str,
}

impl<'a> Target<'a> {
    pub fn new(checked: &'a Checked<'a>, opt: bool, memory: u32) -> Self {
        let (mir, emu) = if opt {
            ("mir-opt", "emu-opt")
        } else {
            ("mir", "emu")
        };
        Self {
            checked,
            compiled: BTreeMap::new(),
            native: None,
            memory,
            mir,
            emu,
        }
    }
}

pub(super) fn vector(
    t: &mut Target<'_>,
    v: &IoRun,
    engines: Engines,
    layout: Option<&Layout>,
    failures: &mut Vec<String>,
    stderr: &mut String,
    native_build_error: &mut bool,
) {
    let (checked, mir_name, emu_name) = (t.checked, t.mir, t.emu);
    let r = &v.run;
    let m = checked.module();
    let show = layout.map(|l| (l, m.vars.as_slice()));
    let Some(msize) = r
        .start
        .len()
        .checked_sub(m.vars.len())
        .filter(|&words| words == 0 || m.uses_memory())
        .and_then(|n| u32::try_from(n).ok())
    else {
        failures.push(format!(
            "start store has {} for {} and no data memory",
            recant_ast::runs::count(r.start.len(), "word"),
            recant_ast::runs::count(m.vars.len(), "variable")
        ));
        return;
    };
    let fuel_stop = matches!(&r.want, Outcome::Stop(s) if s == Stop::Fuel.name());
    if !matches!(engines, Engines::Emu | Engines::Native) || fuel_stop {
        let mir = |dir, from: &[u32], input, output: &[u32]| {
            let (got, emitted) = run_mir(checked, dir, (r.fuel, r.budget), from, input);
            compare_output(mir_name, output, &emitted)?;
            Ok(stages::result(got).0)
        };
        let forward = mir(Dir::Forward, &r.start, &v.input, &v.output)
            .and_then(|got| compare(show, mir_name, "forward", &r.want, got));
        if let Err(e) = forward {
            failures.push(e);
        } else if let Outcome::Ok(end) = &r.want
            && let Err(e) = mir(Dir::Backward, end, &[], &[])
                .and_then(|got| compare(show, mir_name, "backward", &inverse(r), got))
        {
            failures.push(e);
        }
    }
    if engines == Engines::Mir {
        return;
    }
    if engines == Engines::Native {
        if !fuel_stop && let Err(e) = native(t, v, show, native_build_error) {
            failures.push(e);
        }
        return;
    }
    let build = t
        .compiled
        .entry(msize)
        .or_insert_with(|| compile_mem(checked, msize).map_err(|e| e.to_string()));
    let b = match build {
        Ok(b) => b,
        Err(e) => {
            failures.push(format!("{emu_name} compile: {e}"));
            return;
        }
    };
    if let Err(e) = emulator(checked, b, v, (fuel_stop, show), emu_name, stderr) {
        failures.push(e);
    }
}

fn native(
    t: &mut Target<'_>,
    v: &IoRun,
    show: Show<'_>,
    native_build_error: &mut bool,
) -> Result<(), String> {
    let name = if t.mir == "mir" {
        "native"
    } else {
        "native-opt"
    };
    let module = t.checked.module();
    let built = t
        .native
        .get_or_insert_with(|| crate::native_run::build(module, t.memory));
    let n = built.as_mut().map_err(|e| {
        *native_build_error = true;
        format!("{name} build: {e}")
    })?;
    let r = &v.run;
    let (got, _, _, emitted) = n.run(false, &r.start, &v.input)?;
    compare_output(name, &v.output, &emitted)?;
    compare(show, name, "forward", &r.want, got)?;
    let Outcome::Ok(end) = &r.want else {
        return Ok(());
    };
    let (back, _, _, _) = n.run(true, end, &[])?;
    compare(show, name, "backward", &inverse(r), back)
}

fn run_mir(
    c: &Checked,
    dir: Dir,
    limits: (u32, u32),
    store: &[u32],
    input: &[u32],
) -> (Result<Vec<u32>, Stop>, Vec<u32>) {
    let Some(start) = State::flat(c.module().vars.len(), store) else {
        return (Err(Stop::Check), Vec::new());
    };
    let mut streams = Streams {
        input: input.iter().copied().collect(),
        output: Vec::new(),
    };
    let result = run_seen_io(c, dir, limits, start, &mut streams, |_| {}).map(|s| s.words());
    (result, streams.output)
}

fn compare_output(engine: &str, want: &[u32], got: &[u32]) -> Result<(), String> {
    (want == got)
        .then_some(())
        .ok_or_else(|| format!("{engine} output: want {want:?}, got {got:?}"))
}

fn run_emu_step(
    b: &Compiled,
    out: recant_backend::exec::Outcome,
    stderr: &mut String,
) -> (String, Exit) {
    let (got, exit, note) = stages::emulated_captured(b, out, DEFAULT_STEPS);
    if let Some(msg) = note {
        warn!("{msg}");
        stderr.push_str(&msg);
        stderr.push('\n');
    }
    (got, exit)
}

fn emulator(
    c: &Checked,
    b: &Compiled,
    v: &IoRun,
    (fuel_stop, show): (bool, Show<'_>),
    emu: &str,
    stderr: &mut String,
) -> Result<(), String> {
    let r = &v.run;
    let mut start = b.load(&r.start, EmuDir::Forward);
    start.input.extend(&v.input);
    let mut output = Vec::new();
    if fuel_stop {
        let mut steps = 1u32;
        let out = b.run_observed(
            start,
            DEFAULT_STEPS,
            |_| steps += 1,
            |m| output.clone_from(&m.output),
        );
        let (got, exit) = run_emu_step(b, out, stderr);
        if !matches!(exit, Exit::Ok | Exit::Stop) {
            return Err(format!(
                "{emu} forward: could not verify SFuel parity: {got}"
            ));
        }
        let (reference, emitted) = run_mir(c, Dir::Forward, (steps, steps), &r.start, &v.input);
        compare_output(emu, &emitted, &output)?;
        let want = match reference {
            Ok(end) => Outcome::Ok(end),
            Err(Stop::Fuel) => {
                return Err(format!(
                    "{emu} forward: MIR reference still stops with SFuel"
                ));
            }
            Err(stop) => Outcome::Stop(stop.name().into()),
        };
        return compare(show, emu, "forward", &want, got);
    }
    let out = b.run_observed(
        start,
        DEFAULT_STEPS,
        |_| {},
        |m| output.clone_from(&m.output),
    );
    compare_output(emu, &v.output, &output)?;
    compare(
        show,
        emu,
        "forward",
        &r.want,
        run_emu_step(b, out, stderr).0,
    )?;
    if let Outcome::Ok(end) = &r.want {
        let out = b.run_observed(
            b.load(end, EmuDir::Backward),
            DEFAULT_STEPS,
            |_| {},
            |m| output.clone_from(&m.output),
        );
        compare_output(&format!("{emu} backward"), &[], &output)?;
        compare(
            show,
            emu,
            "backward",
            &inverse(r),
            run_emu_step(b, out, stderr).0,
        )?;
    }
    Ok(())
}

pub(super) fn run_all(
    c: &TestCmd,
    file: &mut FileResult,
    src: &str,
    checked: &Checked<'_>,
    optimized: Option<&Checked<'_>>,
    memory: usize,
    captured_layout: Option<&CapturedLayout>,
) -> Vec<Run> {
    let words = u32::try_from(memory).unwrap_or(u32::MAX);
    let mut targets = vec![Target::new(checked, false, words)];
    targets.extend(optimized.map(|o| Target::new(o, true, words)));
    let mut names: Option<Result<Names, String>> = None;
    let mut lines = Vec::new();
    let path = file.path.clone();
    for (line_no, line) in src
        .lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with("// run:"))
    {
        file.vectors_total += 1;
        let mut failures = Vec::new();
        let named = named_runs::named(line);
        let names = match (named, file.library) {
            (true, false) => Some(
                names
                    .get_or_insert_with(|| match captured_layout {
                        Some(Ok(layout)) => {
                            Ok(Names::from_layout(layout.clone(), checked.module()))
                        }
                        Some(Err(ds)) => Err(recant_syntax::render::human_all(ds, src)
                            .trim_end()
                            .to_owned()),
                        None => Names::new(&path, src, checked.module()),
                    })
                    .as_ref()
                    .map_err(Clone::clone),
            ),
            _ => None,
        };
        let parsed = match (named, file.library, names.clone()) {
            (true, true, _) => Err(NO_MAIN.into()),
            (_, _, Some(n)) => n.and_then(|n| named_runs::line(line, n)),
            _ => runs_with_io(line),
        };
        let layout = names.and_then(Result::ok).map(|n| &n.layout);
        match parsed {
            Err(e) => failures.push(e),
            Ok(parsed) => {
                for mut r in parsed {
                    if file.library {
                        failures.push(NO_MAIN.into());
                    } else {
                        match r.run.filled(&checked.module().vars, memory) {
                            Err(e) => failures.push(e),
                            Ok(run) => {
                                r.run = run;
                                for target in &mut targets {
                                    vector(
                                        target,
                                        &r,
                                        c.engine,
                                        layout,
                                        &mut failures,
                                        &mut file.stderr,
                                        &mut file.native_build_error,
                                    );
                                }
                            }
                        }
                    }
                    lines.push(r.run);
                }
            }
        }
        if failures.is_empty() {
            file.vectors_passed += 1;
        }
        for error in failures {
            if c.format == TestFormat::Sarif {
                let end_col = u32::try_from(line.chars().count() + 1).unwrap_or(u32::MAX);
                file.sarif_results.push(sarif::test_failure(
                    Some(&path),
                    Some(u32::try_from(line_no + 1).unwrap_or(u32::MAX)),
                    Some(end_col),
                    format!("vector {}: {error}", file.vectors_total),
                ));
            }
            file.errors.push(format!(
                "line {} vector {}: {error}",
                line_no + 1,
                file.vectors_total
            ));
        }
    }
    lines
}
