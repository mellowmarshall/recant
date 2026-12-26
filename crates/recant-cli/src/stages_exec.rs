#![doc = "Prepared and single-shot execution stages for R-MIR, PISA-T, and native runs."]

use super::{build_mem, checked, say, start};
use crate::args::{Engine, RunOpts};
use crate::exit::Exit;
use crate::native_run::{PreparedBinary, store_memory};
use recant_ast::runs::Outcome;
use recant_backend::Compiled;
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_emu::trace::step_pc;
use recant_mir::interp::{State, Stop, Streams, run_seen_io};
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use std::fmt::Write as _;

#[doc = "Prepared engine artifacts reused across forward and backward legs of a run."]
pub(crate) enum Prepared {
    Mir,
    Emu(Box<Compiled>),
    Native(PreparedBinary),
}

#[doc = "Run `main` of `m` as `o` says. Print the result on stdout as a run line's RESULT (or, on the emulator, the trap, `unclean STORE` or the step limit); the exit says how the run ended."]
pub fn run(m: &Module, o: &RunOpts, input: &[u32]) -> Result<Exit, Exit> {
    let (line, exit, _) = outcome(m, o, input)?;
    say(&format!("{line}\n"))?;
    Ok(exit)
}

pub(crate) type Finished = (String, Exit, Option<Vec<u32>>);

pub(crate) fn outcome(m: &Module, o: &RunOpts, input: &[u32]) -> Result<Finished, Exit> {
    let (line, exit, last, output) = execute(m, o, input)?;
    Ok((format!("{line}{}", output_suffix(&output)), exit, last))
}

#[doc = "A run's line (without its output), exit, final store and output words."]
type Executed = (String, Exit, Option<Vec<u32>>, Vec<u32>);

fn format_words(ws: &[u32]) -> String {
    let mut out = String::with_capacity(ws.len().saturating_mul(6).saturating_add(2));
    out.push('[');
    for (i, w) in ws.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{w}");
    }
    out.push(']');
    out
}

#[doc = "Prepare `engine` for running `c` with `msize` data-memory words."]
pub(crate) fn prepare(c: &wf::Checked, engine: Engine, msize: u32) -> Result<Prepared, Exit> {
    match engine {
        Engine::Mir => Ok(Prepared::Mir),
        Engine::Emu => Ok(Prepared::Emu(Box::new(build_mem(c, msize)?))),
        Engine::Native => {
            let bin = crate::native_run::prepare(c.module(), msize)?;
            Ok(Prepared::Native(bin))
        }
    }
}

#[doc = "Execute `c` using prepared engine artifacts in the direction `backward`."]
pub(crate) fn execute_prepared(
    c: &wf::Checked,
    prep: &mut Prepared,
    o: &RunOpts,
    backward: bool,
    store: &[u32],
    input: &[u32],
) -> Result<Executed, Exit> {
    let mut output = Vec::new();
    let mut last = None;
    let (line, exit) = match prep {
        Prepared::Mir => {
            let dir = [Dir::Forward, Dir::Backward][usize::from(backward)];
            let start = State::flat(c.module().vars.len(), store).ok_or(Exit::Internal)?;
            let mut streams = Streams {
                input: input.iter().copied().collect(),
                output: Vec::new(),
            };
            let run = run_seen_io(c, dir, (o.fuel, o.budget), start, &mut streams, |_| {});
            output = streams.output;
            match run {
                Ok(state) => {
                    let ws = state.words();
                    let text = format_words(&ws);
                    last = Some(ws);
                    (text, Exit::Ok)
                }
                Err(why) => result(Err(why)),
            }
        }
        Prepared::Emu(b) => {
            let dir = [EmuDir::Forward, EmuDir::Backward][usize::from(backward)];
            let mut start = b.load(store, dir);
            start.input.extend(input);
            let run = b.run_observed(start, o.steps, |_| {}, |m| output.clone_from(&m.output));
            match run {
                Emu::Done(ws) => {
                    let text = format_words(&ws);
                    last = Some(ws);
                    (text, Exit::Ok)
                }
                other => emulated(b, other, o.steps),
            }
        }
        Prepared::Native(bin) => {
            let ran = crate::native_run::execute_prepared(bin, backward, store, input)?;
            (last, output) = (ran.2, ran.3);
            (ran.0, ran.1)
        }
    };
    Ok((line, exit, last, output))
}

fn execute(m: &Module, o: &RunOpts, input: &[u32]) -> Result<Executed, Exit> {
    let store = start(m, o)?;
    let msize = store_memory(m, &store);
    checked(m, |c| {
        let mut prep = prepare(c, o.engine, msize)?;
        execute_prepared(c, &mut prep, o, o.backward, &store, input)
    })
}

pub(crate) fn output_suffix(output: &[u32]) -> String {
    if output.is_empty() {
        String::new()
    } else {
        format!(" out {output:?}")
    }
}

#[doc = "An R-MIR result as a run line writes it, and its exit."]
pub fn result(r: Result<Vec<u32>, Stop>) -> (String, Exit) {
    match r {
        Ok(ws) => (format_words(&ws), Exit::Ok),
        Err(why) => (
            Outcome::Stop(why.name().to_string()).to_string(),
            Exit::Stop,
        ),
    }
}

pub(crate) fn emulated_captured(
    b: &Compiled,
    out: Emu,
    steps: u64,
) -> (String, Exit, Option<String>) {
    match out {
        Emu::Done(ws) => {
            let (s, e) = result(Ok(ws));
            (s, e, None)
        }
        Emu::Assert(at) => {
            let msg = format!(
                "recant: TCome at program index {}: an assertion is false (recant-backend README, Stops)",
                step_pc(&at)
            );
            let (s, e) = result(Err(Stop::Assert));
            (s, e, Some(msg))
        }
        Emu::Trap(t, at) => match b.core_stop(t, &at) {
            Some(why) => {
                let msg = format!(
                    "recant: {t} at program index {}: {why} (recant-backend README, Stops)",
                    step_pc(&at)
                );
                let (s, e) = result(Err(why));
                (s, e, Some(msg))
            }
            None => (
                format!("trap {t}"),
                Exit::Trap,
                Some(format!("recant: {t} at program index {}", step_pc(&at))),
            ),
        },
        Emu::Contract(at) => (
            "contract".to_string(),
            Exit::Trap,
            Some(format!(
                "recant: the backward run ended at program index {} with a store that breaks the entry-zero contract",
                step_pc(&at)
            )),
        ),
        Emu::Unclean(at) => (
            format!("unclean {}", Outcome::Ok(b.store(&at))),
            Exit::Internal,
            Some(
                "recant: the run finished with a register, BR or a data word not 0 (a compiler bug)"
                    .to_string(),
            ),
        ),
        Emu::Limit => (format!("limit {steps}"), Exit::Limit, None),
    }
}

#[doc = "An emulator outcome as the driver prints it (recant-backend README, Stops), and its exit; where it stopped goes to stderr."]
pub fn emulated(b: &Compiled, out: Emu, steps: u64) -> (String, Exit) {
    let (text, exit, note) = emulated_captured(b, out, steps);
    if let Some(msg) = note {
        warn!("{msg}");
    }
    (text, exit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stages::diagnose;
    use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
    use recant_emu::step::DEFAULT_STEPS;
    use recant_meter::{Unit, measure};

    const KERNEL: &str = "\
edition \"2027\"
x: u32
y: u32
fn main() { x += 1; y += x }
";

    const MEM_KERNEL: &str = "\
r s t
procedure main
  s ^= m[0];
  t ^= m[2];
  r += s + t;
  t ^= m[2];
  s ^= m[0]
";

    fn parse(src: &str) -> Module {
        let diag = diagnose(src).expect("diagnose");
        diag.expect("valid module")
    }

    fn opts(engine: Engine, store: Option<Vec<u32>>) -> RunOpts {
        RunOpts {
            store,
            backward: false,
            engine,
            fuel: DEFAULT_FUEL,
            budget: DEFAULT_BUDGET,
            steps: DEFAULT_STEPS,
        }
    }

    #[test]
    fn format_words_matches_outcome_display() {
        for ws in [&[][..], &[7][..], &[0, 12, u32::MAX][..]] {
            assert_eq!(format_words(ws), Outcome::Ok(ws.to_vec()).to_string());
        }
    }

    #[test]
    fn prepared_emu_matches_single_shot_and_compiles_once() {
        let m = parse(KERNEL);
        let o = opts(Engine::Emu, Some(vec![4, 0]));
        let single = outcome(&m, &o, &[]).expect("single outcome");
        checked(&m, |c| {
            let (prep, prep_work) = measure(|| prepare(c, Engine::Emu, 0));
            let mut prep = prep?;
            assert!(prep_work.get(Unit::Compile) > 0);
            let (r, w) = measure(|| execute_prepared(c, &mut prep, &o, false, &[4, 0], &[]));
            let (line, exit, end, out) = r?;
            assert_eq!(w.get(Unit::Compile), 0);
            assert_eq!((line, exit, end.clone()), single);
            assert!(out.is_empty());
            let end = end.expect("forward store");
            let (r, w) = measure(|| execute_prepared(c, &mut prep, &o, true, &end, &[]));
            let (back_line, back_exit, restored, back_out) = r?;
            assert_eq!(w.get(Unit::Compile), 0);
            assert_eq!(back_exit, Exit::Ok);
            assert_eq!(back_line, "[4, 0]");
            assert_eq!(restored, Some(vec![4, 0]));
            assert!(back_out.is_empty());
            Ok(())
        })
        .expect("checked execution");
    }

    #[test]
    fn prepared_mir_and_emu_round_trip_with_data_memory() {
        let m = parse(MEM_KERNEL);
        let start = [0, 0, 0, 5, 6, 7];
        let msize = store_memory(&m, &start);
        assert_eq!(msize, 3);
        checked(&m, |c| {
            for engine in [Engine::Mir, Engine::Emu] {
                let mut prep = prepare(c, engine, msize)?;
                let o = opts(engine, None);
                let (r, w) = measure(|| execute_prepared(c, &mut prep, &o, false, &start, &[]));
                let (line, exit, end, out) = r?;
                assert_eq!(w.get(Unit::Compile), 0);
                assert_eq!(exit, Exit::Ok);
                assert_eq!(line, "[12, 0, 0, 5, 6, 7]");
                assert!(out.is_empty());
                let end = end.expect("forward store");
                let (r, w) = measure(|| execute_prepared(c, &mut prep, &o, true, &end, &[]));
                let (back_line, back_exit, restored, back_out) = r?;
                assert_eq!(w.get(Unit::Compile), 0);
                assert_eq!(back_exit, Exit::Ok);
                assert_eq!(back_line, "[0, 0, 0, 5, 6, 7]");
                assert_eq!(restored.as_deref(), Some(start.as_slice()));
                assert!(back_out.is_empty());
            }
            Ok(())
        })
        .expect("checked memory round trip");
    }
}
